//! Stem recording (the standalone app): next to the stereo mix, each
//! channel (post fader, its old patch's tail included), PULSE (post
//! fader, whatever its Output says) and the master's FX return (the delay
//! and reverb returns with Shimmer Down and a reverb Freeze, before the
//! master bus stages) go to their own stereo WAV files in a session
//! folder, with a `session.txt` that says how to place them.
//!
//! Every file starts on the same sample: the first bar line after RECORD
//! (the app's clock), so the takes drop onto a bar at the session's tempo.
//! The master bus stages (distortion, modulation, Space, sweep, tremolo,
//! tape, wow and flutter, hiss, Darkness, width and the limiter) are in the
//! mix only, so the stems do not sum to the mix exactly.
//!
//! The audio thread's half ([`StemTap`]) costs a flag test while nothing
//! records. While a take runs it copies each block, interleaved (the mix,
//! then the eight stems: 18 samples a frame), into a preallocated
//! lock-free ring (about ten seconds) and never blocks or allocates: a
//! block that does not fit is dropped and counted. A writer thread
//! ([`StemRecorder`]) does all the file work, the 24-bit conversion
//! included, and writes the sizes into the headers when the take stops.
//! A full disk (or any write error) ends the take cleanly; the files keep
//! what was written.
use crate::params::CHANNELS;
use niruio::ring::{ring, Consumer, Producer};
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The stems: channels 1 to 6, PULSE, the FX return.
pub const STEMS: usize = CHANNELS + 2;
pub const PULSE_STEM: usize = CHANNELS;
pub const FX_STEM: usize = CHANNELS + 1;
/// The files of a take: the mix and the stems.
pub const FILES: usize = STEMS + 1;
/// Samples a frame in the ring (every file stereo).
const WIDTH: usize = 2 * FILES;
/// The largest block the engine's stem buffers hold (larger blocks are
/// dropped and counted).
pub const MAX_BLOCK: usize = 8192;
const RING_SECONDS: f32 = 10.0;
/// Data bytes a plain WAV can describe.
const MAX_DATA: u64 = 0xFFFF_FF00;
const HEADER: u64 = 44;

/// The engine's stem buffers for one block (made by the app, filled by
/// `Damb::render_chunk` while `on`).
pub struct StemBufs {
    /// A take is armed: the engine fills the buffers.
    pub on: bool,
    pub l: [Vec<f32>; STEMS],
    pub r: [Vec<f32>; STEMS],
}

impl Default for StemBufs {
    fn default() -> Self {
        Self::new()
    }
}

impl StemBufs {
    pub fn new() -> StemBufs {
        StemBufs {
            on: false,
            l: std::array::from_fn(|_| vec![0.0; MAX_BLOCK]),
            r: std::array::from_fn(|_| vec![0.0; MAX_BLOCK]),
        }
    }

    /// Frames a block may have.
    pub fn cap(&self) -> usize {
        self.l[0].len()
    }
}

/// The sample format of a take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StemFormat {
    Pcm24,
    Float32,
}

impl StemFormat {
    pub fn name(self) -> &'static str {
        match self {
            StemFormat::Pcm24 => "24-bit PCM",
            StemFormat::Float32 => "32-bit float",
        }
    }

    fn bytes(self) -> u64 {
        match self {
            StemFormat::Pcm24 => 3,
            StemFormat::Float32 => 4,
        }
    }
}

struct State {
    /// The tap copies blocks while this is set.
    armed: AtomicBool,
    /// The take found its bar line and runs.
    started: AtomicBool,
    pushing: AtomicU32,
    /// Frames lost (ring full, a block too large).
    dropped: AtomicU64,
    /// Frames the tap handed over and the writer wrote.
    pushed: AtomicU64,
    written: AtomicU64,
    /// The tempo at the take's start (BPM x 1000) and whether it moved.
    bpm_start: AtomicU32,
    bpm_moved: AtomicBool,
    /// The writer stopped on an error (a full disk) or the WAV size limit.
    failed: AtomicBool,
    full: AtomicBool,
}

/// The audio thread's half.
pub struct StemTap {
    state: Arc<State>,
    prod: Producer<f32>,
}

impl StemTap {
    /// A take is armed (the engine should fill its stem buffers).
    #[inline]
    pub fn armed(&self) -> bool {
        self.state.armed.load(Ordering::Acquire)
    }

    /// Hands over a block: the mix (`l`, `r`), the engine's stems and the
    /// first bar line in the block (samples in), at tempo `bpm`. Waits for
    /// a bar line before the first frame. Real-time safe.
    pub fn push(&mut self, l: &[f32], r: &[f32], s: &StemBufs, bar: Option<usize>, bpm: f32) {
        if !self.state.armed.load(Ordering::Acquire) {
            return;
        }
        self.state.pushing.fetch_add(1, Ordering::AcqRel);
        if self.state.armed.load(Ordering::Acquire) {
            self.push_inner(l, r, s, bar, bpm);
        }
        self.state.pushing.fetch_sub(1, Ordering::AcqRel);
    }

    fn push_inner(&mut self, l: &[f32], r: &[f32], s: &StemBufs, bar: Option<usize>, bpm: f32) {
        let n = l.len().min(r.len());
        let st = &self.state;
        if !s.on && !st.started.load(Ordering::Relaxed) {
            // Armed while the engine was in this block: its stem buffers
            // were not filled. Start on a later bar.
            return;
        }
        let from = if st.started.load(Ordering::Relaxed) {
            0
        } else {
            match bar {
                Some(b) if b < n => {
                    st.started.store(true, Ordering::Release);
                    st.bpm_start
                        .store((bpm * 1000.0).round() as u32, Ordering::Relaxed);
                    b
                }
                _ => return,
            }
        };
        let was = st.bpm_start.load(Ordering::Relaxed) as f32 / 1000.0;
        if (bpm - was).abs() > 0.05 {
            st.bpm_moved.store(true, Ordering::Relaxed);
        }
        let m = n - from;
        if m == 0 {
            return;
        }
        if n > s.cap() || !s.on {
            // Too large a block, or (armed again in a race) unfilled.
            st.dropped.fetch_add(m as u64, Ordering::Relaxed);
            return;
        }
        let ok = self.prod.push_with(m * WIDTH, |k| {
            let f = from + k / WIDTH;
            let c = k % WIDTH;
            let (file, right) = (c / 2, c & 1 == 1);
            match (file, right) {
                (0, false) => l[f],
                (0, true) => r[f],
                (k, false) => s.l[k - 1][f],
                (k, true) => s.r[k - 1][f],
            }
        });
        if ok {
            st.pushed.fetch_add(m as u64, Ordering::Relaxed);
        } else {
            st.dropped.fetch_add(m as u64, Ordering::Relaxed);
        }
    }
}

/// What a take is about (for `session.txt`).
#[derive(Clone, Debug, Default)]
pub struct SessionInfo {
    pub patch: String,
    pub set: String,
    pub tempo: f32,
    pub meter: (u32, u32),
    /// "D Phrygian", or "free" (KEY off).
    pub key: String,
    pub rate: u32,
    /// Local time the take was started, "2026-12-12 01:30:00".
    pub started: String,
}

/// A finished take.
#[derive(Clone, Debug)]
pub struct StemTake {
    pub dir: PathBuf,
    pub files: Vec<String>,
    pub frames: u64,
    pub dropped: u64,
    /// The tempo moved during the take.
    pub tempo_moved: bool,
    /// The take ended by itself (disk full or a write error).
    pub error: Option<String>,
}

struct Running {
    dir: PathBuf,
    files: Vec<String>,
    info: SessionInfo,
    format: StemFormat,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Result<(), String>>,
}

/// The app's half: start and stop takes.
pub struct StemRecorder {
    state: Arc<State>,
    rate: u32,
    cons: Arc<Mutex<Option<Consumer<f32>>>>,
    run: Option<Running>,
}

impl StemRecorder {
    /// The two halves for a stream at `rate` (the ring is allocated here).
    pub fn new(rate: u32) -> (StemRecorder, StemTap) {
        Self::with_ring(rate, RING_SECONDS)
    }

    pub fn with_ring(rate: u32, seconds: f32) -> (StemRecorder, StemTap) {
        let rate = rate.max(1);
        let (prod, cons) = ring::<f32>(((rate as f32 * seconds) as usize).max(1024) * WIDTH);
        let state = Arc::new(State {
            armed: AtomicBool::new(false),
            started: AtomicBool::new(false),
            pushing: AtomicU32::new(0),
            dropped: AtomicU64::new(0),
            pushed: AtomicU64::new(0),
            written: AtomicU64::new(0),
            bpm_start: AtomicU32::new(0),
            bpm_moved: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            full: AtomicBool::new(false),
        });
        (
            StemRecorder {
                state: state.clone(),
                rate,
                cons: Arc::new(Mutex::new(Some(cons))),
                run: None,
            },
            StemTap { state, prod },
        )
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn recording(&self) -> bool {
        self.run.is_some()
    }

    /// Armed but still waiting for the bar line.
    pub fn waiting(&self) -> bool {
        self.run.is_some() && !self.state.started.load(Ordering::Acquire)
    }

    pub fn frames(&self) -> u64 {
        self.state.written.load(Ordering::Relaxed)
    }

    pub fn dropped(&self) -> u64 {
        self.state.dropped.load(Ordering::Relaxed)
    }

    /// The writer stopped by itself (a full disk, a write error, the WAV
    /// size limit): call `stop` to close the take.
    pub fn failed(&self) -> bool {
        self.state.failed.load(Ordering::Relaxed) || self.state.full.load(Ordering::Relaxed)
    }

    pub fn dir(&self) -> Option<&Path> {
        self.run.as_ref().map(|r| r.dir.as_path())
    }

    pub fn file_count(&self) -> usize {
        self.run.as_ref().map_or(0, |r| r.files.len())
    }

    /// Creates `dir` with the take's files (`names`: the mix first, then
    /// the eight stems) and `session.txt`, and arms the tap: the take
    /// starts on the next bar line.
    pub fn start(
        &mut self,
        dir: &Path,
        names: &[String; FILES],
        format: StemFormat,
        info: SessionInfo,
    ) -> Result<(), String> {
        if self.run.is_some() {
            self.stop()?;
        }
        let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        std::fs::create_dir_all(dir).map_err(|e| err(dir, e))?;
        let mut files = Vec::with_capacity(FILES);
        for n in names.iter() {
            let p = dir.join(n);
            let mut f = File::create(&p).map_err(|e| err(&p, e))?;
            f.write_all(&header(self.rate, format, 0))
                .map_err(|e| err(&p, e))?;
            files.push(f);
        }
        let info = SessionInfo {
            rate: self.rate,
            ..info
        };
        let text = session_text(&info, format, names, None);
        std::fs::write(dir.join("session.txt"), text).map_err(|e| err(dir, e))?;
        let cons = self
            .cons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or("stems: the ring is in use")?;
        let st = &self.state;
        for a in [&st.dropped, &st.pushed, &st.written] {
            a.store(0, Ordering::Relaxed);
        }
        st.started.store(false, Ordering::Relaxed);
        st.bpm_moved.store(false, Ordering::Relaxed);
        st.failed.store(false, Ordering::Relaxed);
        st.full.store(false, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let (stop2, state, back, rate) = (
            stop.clone(),
            self.state.clone(),
            self.cons.clone(),
            self.rate,
        );
        let d = dir.to_path_buf();
        let thread = std::thread::Builder::new()
            .name("nirudamb-stems".into())
            .spawn(move || writer(files, cons, state, stop2, back, rate, format, &d))
            .map_err(|e| format!("stems: cannot start the writer: {e}"))?;
        self.state.armed.store(true, Ordering::Release);
        self.run = Some(Running {
            dir: dir.to_path_buf(),
            files: names.to_vec(),
            info,
            format,
            stop,
            thread,
        });
        Ok(())
    }

    /// Ends the take: the rest of the ring is written, the headers get
    /// their sizes and `session.txt` its final words.
    pub fn stop(&mut self) -> Result<StemTake, String> {
        let Some(run) = self.run.take() else {
            return Err("not recording".into());
        };
        self.state.armed.store(false, Ordering::Release);
        run.stop.store(true, Ordering::Release);
        let res = run
            .thread
            .join()
            .map_err(|_| "stems: the writer thread panicked".to_string())?;
        let st = &self.state;
        let take = StemTake {
            dir: run.dir.clone(),
            files: run.files.clone(),
            frames: self.frames(),
            dropped: self.dropped(),
            tempo_moved: st.bpm_moved.load(Ordering::Relaxed),
            error: res.err().or_else(|| {
                st.full
                    .load(Ordering::Relaxed)
                    .then(|| "the WAV size limit was reached".to_string())
            }),
        };
        let mut info = run.info;
        let b = st.bpm_start.load(Ordering::Relaxed);
        if b > 0 {
            info.tempo = b as f32 / 1000.0;
        }
        let names: [String; FILES] = std::array::from_fn(|k| run.files[k].clone());
        let text = session_text(&info, run.format, &names, Some(&take));
        let _ = std::fs::write(run.dir.join("session.txt"), text);
        Ok(take)
    }
}

impl Drop for StemRecorder {
    fn drop(&mut self) {
        if self.run.is_some() {
            let _ = self.stop();
        }
    }
}

/// `session.txt`: what the take is and how to place it (`take`: after
/// the stop).
pub fn session_text(
    info: &SessionInfo,
    format: StemFormat,
    names: &[String; FILES],
    take: Option<&StemTake>,
) -> String {
    let mut t = String::new();
    t.push_str("NIRUDAMB stem session\n\n");
    t.push_str(&format!("Patch: {}\n", info.patch));
    t.push_str(&format!(
        "Set: {}\n",
        if info.set.is_empty() {
            "factory patches"
        } else {
            &info.set
        }
    ));
    let tempo = format!("{:.2}", info.tempo);
    let tempo = tempo.trim_end_matches('0').trim_end_matches('.');
    t.push_str(&format!("Tempo: {tempo} BPM"));
    if take.is_some_and(|k| k.tempo_moved) {
        t.push_str(" at the start (the tempo changed during the take)");
    }
    t.push('\n');
    t.push_str(&format!(
        "Time signature: {}/{}\n",
        info.meter.0, info.meter.1
    ));
    t.push_str(&format!("Key: {}\n", info.key));
    t.push_str(&format!("Sample rate: {} Hz\n", info.rate));
    t.push_str(&format!("Format: {}, stereo WAV\n", format.name()));
    t.push_str(&format!("Recorded: {}\n", info.started));
    if let Some(k) = take {
        let secs = k.frames as f64 / info.rate.max(1) as f64;
        t.push_str(&format!(
            "Length: {}:{:05.2} ({} frames)\n",
            (secs / 60.0) as u64,
            secs % 60.0,
            k.frames
        ));
        if k.dropped > 0 {
            t.push_str(&format!(
                "Dropped: {} frames (the disk could not keep up)\n",
                k.dropped
            ));
        }
        if let Some(e) = &k.error {
            t.push_str(&format!("Stopped early: {e}\n"));
        }
    }
    t.push_str(
        "\nEvery file starts on the same sample, on a bar line. In REAPER: set the\n\
         project tempo and time signature above, put the cursor on a bar and\n\
         insert all files at once as new tracks.\n\
         The channel and PULSE stems are post fader; FX Return is the master's\n\
         delay and reverb returns (with Shimmer Down and a reverb Freeze). The\n\
         master bus (distortion, modulation, Space, sweep, tremolo, tape, wow and\n\
         flutter, hiss, Darkness, width, limiter) is in the mix only, so the\n\
         stems do not sum to the mix exactly.\n\nFiles:\n",
    );
    for n in names.iter() {
        t.push_str(&format!("  {n}\n"));
    }
    t
}

/// The 44-byte header of a stereo WAV with `frames` frames.
fn header(rate: u32, format: StemFormat, frames: u64) -> Vec<u8> {
    let bytes = format.bytes();
    let data = (frames * 2 * bytes).min(MAX_DATA) as u32;
    let (tag, bits) = match format {
        StemFormat::Pcm24 => (1u16, 24u16),
        StemFormat::Float32 => (3, 32),
    };
    let mut h = Vec::with_capacity(HEADER as usize);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&((HEADER as u32 - 8) + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&tag.to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * 2 * bytes as u32).to_le_bytes());
    h.extend_from_slice(&((2 * bytes) as u16).to_le_bytes());
    h.extend_from_slice(&bits.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

#[inline]
fn put(out: &mut Vec<u8>, v: f32, format: StemFormat) {
    let v = if v.is_finite() { v } else { 0.0 };
    match format {
        StemFormat::Float32 => out.extend_from_slice(&v.to_le_bytes()),
        StemFormat::Pcm24 => {
            let i = (v.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
            out.extend_from_slice(&i.to_le_bytes()[..3]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn writer(
    mut files: Vec<File>,
    mut cons: Consumer<f32>,
    state: Arc<State>,
    stop: Arc<AtomicBool>,
    back: Arc<Mutex<Option<Consumer<f32>>>>,
    rate: u32,
    format: StemFormat,
    dir: &Path,
) -> Result<(), String> {
    let frames_per_pass = 4096;
    let mut buf = vec![0f32; frames_per_pass * WIDTH];
    let mut bytes: Vec<Vec<u8>> = (0..FILES)
        .map(|_| Vec::with_capacity(frames_per_pass * 2 * format.bytes() as usize))
        .collect();
    let mut frames: u64 = 0;
    let max_frames = MAX_DATA / (2 * format.bytes());
    let mut result = Ok(());
    loop {
        let stopping = stop.load(Ordering::Acquire);
        if stopping {
            while state.pushing.load(Ordering::Acquire) != 0 {
                std::thread::yield_now();
            }
        }
        let mut got_any = false;
        loop {
            let want = (cons.len() / WIDTH * WIDTH).min(buf.len());
            if want == 0 {
                break;
            }
            let n = cons.pop_into(&mut buf[..want]);
            got_any = true;
            if result.is_err() || state.full.load(Ordering::Relaxed) {
                continue;
            }
            let mut take = n / WIDTH;
            if frames + take as u64 >= max_frames {
                take = (max_frames - frames) as usize;
                state.full.store(true, Ordering::Relaxed);
                state.armed.store(false, Ordering::Release);
            }
            for b in bytes.iter_mut() {
                b.clear();
            }
            for f in 0..take {
                let fr = &buf[f * WIDTH..(f + 1) * WIDTH];
                for (k, b) in bytes.iter_mut().enumerate() {
                    put(b, fr[2 * k], format);
                    put(b, fr[2 * k + 1], format);
                }
            }
            for (k, f) in files.iter_mut().enumerate() {
                if let Err(e) = f.write_all(&bytes[k]) {
                    result = Err(format!("{}: {e}", dir.display()));
                    state.failed.store(true, Ordering::Relaxed);
                    state.armed.store(false, Ordering::Release);
                    break;
                }
            }
            if result.is_ok() {
                frames += take as u64;
                state.written.store(frames, Ordering::Relaxed);
            }
        }
        if stopping {
            break;
        }
        if !got_any {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    // Every file gets the frames all of them hold (a failed write may
    // have left some a little longer).
    for f in files.iter_mut() {
        let fix = (|| {
            f.flush()?;
            let len = f.seek(SeekFrom::End(0))?;
            let have = len.saturating_sub(HEADER) / (2 * format.bytes());
            f.set_len(HEADER + have.min(frames) * 2 * format.bytes())?;
            f.seek(SeekFrom::Start(0))?;
            f.write_all(&header(rate, format, frames))?;
            f.sync_all()
        })();
        if let (Ok(()), Err(e)) = (&result, fix) {
            result = Err(format!("{}: {e}", dir.display()));
        }
    }
    while cons.pop().is_some() {}
    *back.lock().unwrap_or_else(|e| e.into_inner()) = Some(cons);
    result
}

/// A file name part from a patch or source name (no slashes or control
/// characters).
pub fn clean_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() || c == ':' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = t.chars().take(48).collect();
    if t.is_empty() {
        "Untitled".into()
    } else {
        t
    }
}

/// The take's file names: "00 Mix.wav", "01 Ch1 Drone.wav" ...
/// "07 PULSE.wav", "08 FX Return.wav" (`sources`: each channel's source).
pub fn file_names(sources: &[&str; CHANNELS]) -> [String; FILES] {
    std::array::from_fn(|k| match k {
        0 => "00 Mix.wav".to_string(),
        k if k <= CHANNELS => format!("{k:02} Ch{k} {}.wav", clean_name(sources[k - 1])),
        k if k == PULSE_STEM + 1 => format!("{k:02} PULSE.wav"),
        k => format!("{k:02} FX Return.wav"),
    })
}

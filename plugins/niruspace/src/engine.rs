//! Everything off the audio thread: a loader thread reads impulse response
//! files, generates the built-in spaces, shapes them and prepares the FFT
//! spectra, then hands a finished convolver over in a slot the audio thread
//! opens with `try_lock`. Old convolvers come back the same way and are
//! freed here. Captures (play a sweep, record the room) are set up here,
//! run on the audio thread and come back here to become an impulse
//! response file.
use crate::conv::Convolver;
use crate::ir::{self, Ir, Shaping};
use crate::params::*;
use crate::{resample, sweep, wav};
use niruaudio::shared::{Gesture, Shared};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// Slots of `Shared::scope`.
/// Moves when the response picture changes.
pub const S_GEN: usize = 0;
/// 0 none, 1 a file, 2 built in, 3 the file failed.
pub const S_SRC: usize = 1;
/// The shaped response: seconds, channels (1, 2, 4), RT60 in seconds.
pub const S_LEN: usize = 2;
pub const S_CH: usize = 3;
pub const S_RT: usize = 4;
/// The file's own rate (0 built in).
pub const S_RATE: usize = 5;
/// The capture: state (`CAP_*`), countdown seconds, progress 0..1, input
/// peak in dBFS.
pub const S_CAP: usize = 6;
pub const S_COUNT: usize = 7;
pub const S_PROG: usize = 8;
pub const S_PEAK: usize = 9;
/// A command from the editor (`CMD_*`); the loader sets it back to 0.
pub const S_CMD: usize = 10;
pub const S_WAVE: usize = 12;
pub const BINS: usize = 180;
pub const S_EDC: usize = S_WAVE + BINS;
pub const SCOPE_LEN: usize = S_EDC + BINS;

pub const CAP_IDLE: f32 = 0.0;
/// The level warning is up, waiting for START.
pub const CAP_WARN: f32 = 1.0;
pub const CAP_COUNTDOWN: f32 = 2.0;
pub const CAP_SWEEP: f32 = 3.0;
pub const CAP_TAIL: f32 = 4.0;
pub const CAP_WORK: f32 = 5.0;
pub const CAP_DONE: f32 = 6.0;
pub const CAP_FAILED: f32 = 7.0;

pub const CMD_START: f32 = 1.0;
pub const CMD_CANCEL: f32 = 2.0;
pub const CMD_SAVE_SWEEP: f32 = 3.0;

// Words of `Shared::data` (saved with the project): capture settings.
pub const D_SWEEP: usize = 0;
pub const D_LEVEL: usize = 1;
pub const D_TAIL: usize = 2;
pub const DATA_LEN: usize = 3;

pub const SWEEP_CHOICES: [u32; 5] = [4, 8, 12, 20, 2];
pub const LEVEL_CHOICES: [u32; 5] = [18, 12, 6, 30, 24];
pub const TAIL_CHOICES: [u32; 4] = [4, 8, 12, 2];

/// The sweep length in seconds, from the saved word (0: the default).
pub fn sweep_seconds(shared: &Shared) -> u32 {
    pick(shared.data_get(D_SWEEP), &SWEEP_CHOICES)
}
/// The sweep level in dB below full scale.
pub fn sweep_level(shared: &Shared) -> u32 {
    pick(shared.data_get(D_LEVEL), &LEVEL_CHOICES)
}
/// Seconds recorded after the sweep, for the room to ring out.
pub fn tail_seconds(shared: &Shared) -> u32 {
    pick(shared.data_get(D_TAIL), &TAIL_CHOICES)
}

fn pick(v: u32, choices: &[u32]) -> u32 {
    if choices.contains(&v) {
        v
    } else {
        choices[0]
    }
}

/// The next choice after the saved one (the editor's buttons).
pub fn cycle(shared: &Shared, word: usize, choices: &[u32]) {
    let cur = pick(shared.data_get(word), choices);
    let i = choices.iter().position(|c| *c == cur).unwrap_or(0);
    shared.data_set(word, choices[(i + 1) % choices.len()]);
}

/// A box handed between threads; the audio thread only ever uses
/// `try_lock` and never frees what it holds.
pub struct Slot<T> {
    v: Mutex<Option<Box<T>>>,
    full: AtomicBool,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Slot {
            v: Mutex::new(None),
            full: AtomicBool::new(false),
        }
    }
}

impl<T> Slot<T> {
    /// Loader: put `v` in, returning what was there (to drop here).
    pub fn put(&self, v: Box<T>) -> Option<Box<T>> {
        let old = self.v.lock().unwrap_or_else(|e| e.into_inner()).replace(v);
        self.full.store(true, Ordering::Release);
        old
    }

    /// Audio thread: move `v` in if the slot is free. False: try later.
    pub fn give(&self, v: &mut Option<Box<T>>) -> bool {
        if v.is_none() {
            return true;
        }
        if self.full.load(Ordering::Acquire) {
            return false;
        }
        let Ok(mut s) = self.v.try_lock() else {
            return false;
        };
        if s.is_some() {
            return false;
        }
        *s = v.take();
        self.full.store(true, Ordering::Release);
        true
    }

    pub fn is_full(&self) -> bool {
        self.full.load(Ordering::Acquire)
    }

    /// Either side: take what is there (the audio thread never blocks).
    pub fn take(&self, blocking: bool) -> Option<Box<T>> {
        if !self.is_full() {
            return None;
        }
        let mut s = if blocking {
            self.v.lock().unwrap_or_else(|e| e.into_inner())
        } else {
            self.v.try_lock().ok()?
        };
        let v = s.take();
        self.full.store(false, Ordering::Release);
        v
    }
}

/// A prepared response for the audio thread.
pub struct Engine {
    pub conv: Convolver,
}

/// A capture in progress: the sweep, the countdown and the recording,
/// all allocated before the audio thread sees it.
pub struct Capture {
    pub sweep: Vec<f32>,
    pub gain: f32,
    pub rate: f32,
    /// Samples of countdown left, and its length.
    pub countdown: usize,
    pub countdown_len: usize,
    pub rec: [Vec<f32>; 2],
    pub pos: usize,
    pub peak: f32,
    pub cancelled: bool,
}

impl Capture {
    pub fn new(rate: f32, seconds: f32, level_db: f32, tail: f32) -> Capture {
        let sweep = sweep::sweep(rate, seconds);
        let n = sweep.len() + (tail * rate) as usize;
        let countdown = (3.0 * rate) as usize;
        Capture {
            sweep,
            gain: niruaudio::dsp::db_to_gain(-level_db.abs()),
            rate,
            countdown,
            countdown_len: countdown,
            rec: [vec![0.0; n], vec![0.0; n]],
            pos: 0,
            peak: 0.0,
            cancelled: false,
        }
    }

    pub fn done(&self) -> bool {
        self.cancelled || self.pos >= self.rec[0].len()
    }

    /// Audio thread: record the input, replace the output with the
    /// countdown beeps, then the sweep, then silence while the room rings.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], shared: &Shared) {
        let sr = self.rate;
        for i in 0..l.len() {
            let (xl, xr) = (l[i], r[i]);
            let mut y = 0.0;
            if self.countdown > 0 {
                // A short quiet beep at each second; the last one higher.
                let t = self.countdown_len - self.countdown;
                let sec = (sr as usize).max(1);
                let in_sec = t % sec;
                if in_sec < (0.06 * sr) as usize {
                    let last = t / sec == 2;
                    let f = if last { 1320.0 } else { 880.0 };
                    let env = (std::f32::consts::PI * in_sec as f32 / (0.06 * sr)).sin();
                    y = 0.03 * env * (std::f32::consts::TAU * f * in_sec as f32 / sr).sin();
                }
                self.countdown -= 1;
            } else if self.pos < self.rec[0].len() {
                y = self.sweep.get(self.pos).copied().unwrap_or(0.0) * self.gain;
                self.rec[0][self.pos] = xl;
                self.rec[1][self.pos] = xr;
                self.peak = self.peak.max(xl.abs()).max(xr.abs());
                self.pos += 1;
            }
            l[i] = y;
            r[i] = y;
        }
        let sc = &shared.scope;
        if self.countdown > 0 {
            sc[S_CAP].set(CAP_COUNTDOWN);
            sc[S_COUNT].set((self.countdown as f32 / sr).ceil());
            sc[S_PROG].set(0.0);
        } else {
            let tail = self.pos >= self.sweep.len();
            sc[S_CAP].set(if tail { CAP_TAIL } else { CAP_SWEEP });
            sc[S_PROG].set(self.pos as f32 / self.rec[0].len().max(1) as f32);
            sc[S_PEAK].set(niruaudio::dsp::gain_to_db(self.peak).max(-120.0));
        }
    }
}

/// What the plugin and its loader share.
#[derive(Default)]
pub struct Link {
    pub fresh: Slot<Engine>,
    pub spent: Slot<Engine>,
    pub cap_go: Slot<Capture>,
    pub cap_back: Slot<Capture>,
    pub cancel: AtomicBool,
    pub quit: AtomicBool,
    /// The `fingerprint` of the settings the loader has finished with
    /// (its response for them handed over); `u64::MAX` before the first.
    /// An offline render waits for it, so the response is the same at the
    /// same sample in every render.
    pub settled: AtomicU64,
}

/// What a response is built from: the space, its shaping and the file
/// (the strings' generation). Cheap and allocation free (audio thread).
pub fn fingerprint(shared: &Shared) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for k in [SPACE, TRIM, LENGTH, DECAY, REVERSE, SPREAD] {
        mix(shared.get(k).to_bits() as u64);
    }
    mix(shared.strings_gen.load(Ordering::Acquire));
    // Never the "nothing yet" mark.
    h.min(u64::MAX - 1)
}

/// Stops the loader when the plugin goes.
pub struct Loader {
    link: Arc<Link>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.link.quit.store(true, Ordering::Release);
    }
}

fn bump(shared: &Shared) {
    let g = &shared.scope[S_GEN];
    g.set((g.get() + 1.0) % 1e6);
}

fn short(e: &str) -> String {
    let e = e.trim();
    if e.chars().count() > 36 {
        let s: String = e.chars().take(35).collect();
        format!("{s}.")
    } else {
        e.to_string()
    }
}

/// Read a WAV file and bring it to `host` Hz.
pub fn read_wav(path: &Path, host: f32) -> Result<(Ir, u32), String> {
    let bytes = std::fs::read(path).map_err(|_| "cannot read the file".to_string())?;
    let w = wav::parse(&bytes)?;
    let rate = host.round() as u32;
    // Read at most what will be kept (plus the resampler's margin).
    let max = (ir::MAX_SECONDS as f64 * w.sample_rate as f64) as usize + 64;
    let ch = w
        .channels
        .iter()
        .map(|c| resample::offline(&c[..c.len().min(max)], w.sample_rate, rate))
        .collect();
    let mut ir = Ir { ch };
    ir.tidy(host);
    Ok((ir, w.sample_rate))
}

/// A WAV file of 32-bit float samples.
pub fn write_wav(path: &Path, rate: u32, ch: &[Vec<f32>]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, wav::write(rate, 32, true, ch))
}

/// "2026-11-28 14.05.09" (UTC) for file names.
pub fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}.{:02}.{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Turn a recording of the sweep into a response file in the library.
/// Returns the file and its length in seconds.
pub fn make_ir(
    rec: &[Vec<f32>],
    rate: f32,
    sweep_seconds: f32,
    dir: &Path,
    name: &str,
) -> Result<(PathBuf, f32), String> {
    let sw = sweep::sweep(rate, sweep_seconds);
    if rec.iter().map(|c| c.len()).max().unwrap_or(0) < sw.len() / 2 {
        return Err("the recording is shorter than the sweep".into());
    }
    let raw = sweep::deconvolve(rec, &sw, rate);
    let (ch, _) = sweep::finish(raw, rate, ir::MAX_SECONDS);
    if ch.is_empty() || ch[0].len() < 16 || ch.iter().flatten().any(|v| !v.is_finite()) {
        return Err("no response found in the recording".into());
    }
    let path = dir.join(format!("{name}.wav"));
    write_wav(&path, rate.round() as u32, &ch).map_err(|e| short(&e.to_string()))?;
    Ok((path, ch[0].len() as f32 / rate))
}

/// The library of responses (`~/.local/share/nirux-audio/spaces`).
pub const LIBRARY: &str = "spaces";
/// Recordings of the sweep to turn into responses.
pub const RECORDINGS: &str = "space-recordings";
/// Saved sweeps to play from another player.
pub const SWEEPS: &str = "space-sweeps";

/// The shaping as set now.
fn shaping(shared: &Shared) -> Shaping {
    Shaping {
        trim_ms: shared.get(TRIM),
        length_pct: shared.get(LENGTH),
        decay_pct: shared.get(DECAY),
        reverse: shared.get(REVERSE) >= 0.5,
        spread_pct: shared.get(SPREAD),
    }
}

/// Start the loader thread for an instance at `host` Hz.
pub fn spawn(shared: Arc<Shared>, host: f32, link: Arc<Link>) -> Loader {
    link.settled.store(u64::MAX, Ordering::Release);
    let l2 = link.clone();
    let run = move || Worker::new(shared, host, l2).run();
    if std::thread::Builder::new()
        .name("niruspace-loader".into())
        .spawn(run)
        .is_err()
    {
        link.quit.store(true, Ordering::Release);
    }
    Loader { link }
}

struct Worker {
    shared: Arc<Shared>,
    host: f32,
    link: Arc<Link>,
    born: Instant,
    seen_strings: u64,
    file_path: String,
    file: Option<(Ir, u32)>,
    file_failed: bool,
    builtins: Vec<Option<Ir>>,
    /// What the playing convolver was built from.
    built: Option<(usize, Shaping, u64)>,
    file_gen: u64,
    want_since: Option<Instant>,
    last_build: Instant,
}

impl Worker {
    fn new(shared: Arc<Shared>, host: f32, link: Arc<Link>) -> Worker {
        Worker {
            shared,
            host,
            link,
            born: Instant::now(),
            seen_strings: u64::MAX,
            file_path: String::new(),
            file: None,
            file_failed: false,
            builtins: vec![None; ir::BUILTINS],
            built: None,
            file_gen: 0,
            want_since: None,
            last_build: Instant::now() - Duration::from_secs(1),
        }
    }

    fn run(mut self) {
        let mut rest = niruaudio::idle::Backoff::new(Duration::from_millis(15));
        while !self.link.quit.load(Ordering::Acquire) {
            let before = (self.seen_strings, self.built, self.want_since);
            self.tick();
            let busy = self.want_since.is_some()
                || before != (self.seen_strings, self.built, self.want_since);
            rest.pause(busy);
        }
    }

    /// One look at everything (also called directly by tests).
    fn tick(&mut self) {
        drop(self.link.spent.take(true));
        // Read before looking, so a change made meanwhile is never marked
        // as done.
        let fp = fingerprint(&self.shared);
        self.strings();
        self.commands();
        if let Some(cap) = self.link.cap_back.take(true) {
            self.captured(*cap);
        }
        self.rebuild();
        if self.want_since.is_none() && self.built.is_some() && fingerprint(&self.shared) == fp {
            self.link.settled.store(fp, Ordering::Release);
        }
    }

    fn strings(&mut self) {
        let g = self.shared.strings_gen.load(Ordering::Acquire);
        if g == self.seen_strings {
            return;
        }
        self.seen_strings = g;
        let path = self.shared.string(0);
        if path != self.file_path {
            self.file_path = path.clone();
            self.file_gen += 1;
            self.file = None;
            self.file_failed = false;
            if !path.is_empty() {
                match read_wav(Path::new(&path), self.host) {
                    Ok(f) => {
                        self.file = Some(f);
                        // A file picked now (not a project being opened)
                        // is meant to be heard.
                        if self.born.elapsed() > Duration::from_millis(1500) {
                            self.use_file();
                        }
                    }
                    Err(e) => {
                        self.file_failed = true;
                        self.shared.set_status(&short(&e));
                    }
                }
            }
        }
        let rec = self.shared.string(1);
        if !rec.is_empty() {
            self.shared.set_string(1, "");
            self.seen_strings = self.shared.strings_gen.load(Ordering::Acquire);
            self.ir_from_recording(&rec);
        }
    }

    fn use_file(&self) {
        if self.shared.get(SPACE) != 0.0 {
            self.shared.edit(SPACE, 0.0, Gesture::Single);
        }
    }

    /// "Make IR from recording": a WAV of the sweep recorded elsewhere.
    fn ir_from_recording(&mut self, path: &str) {
        let shared = self.shared.clone();
        let sc = &shared.scope;
        sc[S_CAP].set(CAP_WORK);
        let secs = sweep_seconds(&self.shared) as f32;
        let result = std::fs::read(path)
            .map_err(|_| "cannot read the recording".to_string())
            .and_then(|b| wav::parse(&b))
            .and_then(|w| {
                let stem = Path::new(path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Recording".into());
                let dir = niruaudio::files::library_dir(LIBRARY)
                    .ok_or("no home folder")?
                    .join("Captures");
                let max = (60.0 * w.sample_rate as f32) as usize;
                let rec: Vec<Vec<f32>> = w
                    .channels
                    .iter()
                    .take(2)
                    .map(|c| c[..c.len().min(max)].to_vec())
                    .collect();
                make_ir(
                    &rec,
                    w.sample_rate as f32,
                    secs,
                    &dir,
                    &format!("{stem} IR"),
                )
            });
        self.finish_capture(result);
    }

    fn finish_capture(&mut self, result: Result<(PathBuf, f32), String>) {
        let shared = self.shared.clone();
        let sc = &shared.scope;
        match result {
            Ok((path, secs)) => {
                let p = path.to_string_lossy().into_owned();
                self.shared.set_string(0, &p);
                self.shared.set_status(&format!("IR saved, {secs:.1} s"));
                // Load it now and make sure it is the one heard.
                self.seen_strings = u64::MAX;
                self.born = Instant::now() - Duration::from_secs(10);
                self.strings();
                self.use_file();
                sc[S_CAP].set(CAP_DONE);
            }
            Err(e) => {
                sc[S_CAP].set(CAP_FAILED);
                self.shared.set_status(&short(&e));
            }
        }
    }

    fn commands(&mut self) {
        let shared = self.shared.clone();
        let sc = &shared.scope;
        let cmd = sc[S_CMD].get();
        if cmd == 0.0 {
            return;
        }
        sc[S_CMD].set(0.0);
        if cmd == CMD_START {
            if self.link.cap_go.is_full()
                || matches!(sc[S_CAP].get(), x if (2.0..=5.0).contains(&x))
            {
                return;
            }
            self.link.cancel.store(false, Ordering::Release);
            let cap = Capture::new(
                self.host,
                sweep_seconds(&self.shared) as f32,
                sweep_level(&self.shared) as f32,
                tail_seconds(&self.shared) as f32,
            );
            sc[S_PEAK].set(-120.0);
            sc[S_CAP].set(CAP_COUNTDOWN);
            sc[S_COUNT].set(3.0);
            drop(self.link.cap_go.put(Box::new(cap)));
        } else if cmd == CMD_CANCEL {
            self.link.cancel.store(true, Ordering::Release);
            // Not started yet: take it back here.
            if self.link.cap_go.take(true).is_some() {
                sc[S_CAP].set(CAP_IDLE);
            }
            if sc[S_CAP].get() == CAP_WARN {
                sc[S_CAP].set(CAP_IDLE);
            }
        } else if cmd == CMD_SAVE_SWEEP {
            let secs = sweep_seconds(&self.shared);
            let level = sweep_level(&self.shared);
            let rate = self.host.round() as u32;
            let g = niruaudio::dsp::db_to_gain(-(level as f32));
            let mut s: Vec<f32> = sweep::sweep(self.host, secs as f32)
                .iter()
                .map(|v| v * g)
                .collect();
            s.extend(std::iter::repeat_n(0.0, (self.host * 0.5) as usize));
            let name = format!(
                "NIRUSPACE sweep {secs} s {} kHz -{level} dB.wav",
                rate as f32 / 1000.0
            );
            let res = niruaudio::files::library_dir(SWEEPS)
                .ok_or_else(|| "no home folder".to_string())
                .and_then(|d| write_wav(&d.join(&name), rate, &[s]).map_err(|e| e.to_string()));
            match res {
                Ok(()) => self.shared.set_status(&format!("Sweep saved in {SWEEPS}")),
                Err(e) => self.shared.set_status(&short(&e)),
            }
        }
    }

    fn captured(&mut self, cap: Capture) {
        let shared = self.shared.clone();
        let sc = &shared.scope;
        if cap.cancelled {
            sc[S_CAP].set(CAP_IDLE);
            self.shared.set_status("Capture cancelled");
            return;
        }
        sc[S_CAP].set(CAP_WORK);
        let peak_db = niruaudio::dsp::gain_to_db(cap.peak);
        if cap.peak < 1e-4 {
            sc[S_CAP].set(CAP_FAILED);
            self.shared
                .set_status("Nothing recorded: check the mic input");
            return;
        }
        let secs = cap.sweep.len() as f32 / cap.rate;
        let result = niruaudio::files::library_dir(LIBRARY)
            .ok_or_else(|| "no home folder".to_string())
            .and_then(|d| {
                make_ir(
                    &cap.rec,
                    cap.rate,
                    secs,
                    &d.join("Captures"),
                    &format!("Capture {}", stamp()),
                )
            });
        let clipped = peak_db > -0.5;
        self.finish_capture(result);
        if clipped {
            self.shared
                .set_status("Saved, but the mic clipped: lower it");
        } else if peak_db < -50.0 {
            self.shared.set_status("Saved, but the mic was very quiet");
        }
    }

    /// The response to play, or None.
    fn source(&mut self, space: usize) -> Option<(Ir, f32)> {
        if space == 0 {
            return self.file.as_ref().map(|(ir, r)| (ir.clone(), *r as f32));
        }
        let i = space - 1;
        if i >= self.builtins.len() {
            return None;
        }
        if self.builtins[i].is_none() {
            self.builtins[i] = Some(ir::builtin(i, self.host));
        }
        self.builtins[i].clone().map(|ir| (ir, 0.0))
    }

    fn rebuild(&mut self) {
        let space = (self.shared.get(SPACE).round() as usize).min(SPACES.len() - 1);
        let s = shaping(&self.shared);
        let key = (space, s, if space == 0 { self.file_gen } else { 0 });
        if self.built == Some(key) {
            self.want_since = None;
            return;
        }
        // While a knob moves: rebuild at most every 150 ms; settle 40 ms.
        let now = Instant::now();
        let since = *self.want_since.get_or_insert(now);
        if now.duration_since(since) < Duration::from_millis(40)
            && now.duration_since(self.last_build) < Duration::from_millis(150)
        {
            return;
        }
        self.want_since = None;
        self.last_build = now;
        self.built = Some(key);
        self.build(space, &s);
    }

    fn build(&mut self, space: usize, s: &Shaping) {
        let shared = self.shared.clone();
        let sc = &shared.scope;
        let Some((raw, file_rate)) = self.source(space) else {
            drop(self.link.fresh.put(Box::new(Engine {
                conv: Convolver::new(&[]),
            })));
            sc[S_SRC].set(if self.file_failed { 3.0 } else { 0.0 });
            sc[S_LEN].set(0.0);
            sc[S_CH].set(0.0);
            sc[S_RT].set(0.0);
            for k in 0..BINS {
                sc[S_WAVE + k].set(-120.0);
                sc[S_EDC + k].set(-120.0);
            }
            bump(&self.shared);
            return;
        };
        let shaped = ir::shape(&raw, self.host, s);
        let conv = Convolver::new(&shaped.ch);
        drop(self.link.fresh.put(Box::new(Engine { conv })));
        sc[S_SRC].set(if space == 0 { 1.0 } else { 2.0 });
        sc[S_LEN].set(shaped.len() as f32 / self.host);
        // 3: a mono response made stereo by Mono Spread.
        let spread = s.spread_pct > 0.05 && ir::is_mono(&raw);
        sc[S_CH].set(if spread { 3.0 } else { shaped.ch.len() as f32 });
        sc[S_RT].set(ir::rt60(&shaped, self.host));
        sc[S_RATE].set(file_rate);
        for (k, v) in ir::wave_db(&shaped, BINS).iter().enumerate() {
            sc[S_WAVE + k].set(*v);
        }
        for (k, v) in ir::edc_db(&shaped, BINS).iter().enumerate() {
            sc[S_EDC + k].set(*v);
        }
        bump(&self.shared);
    }
}

#[cfg(test)]
pub(crate) fn test_worker(shared: Arc<Shared>, host: f32, link: Arc<Link>) -> impl FnMut() {
    let mut w = Worker::new(shared, host, link);
    move || {
        w.last_build = Instant::now() - Duration::from_secs(1);
        w.want_since = Some(Instant::now() - Duration::from_secs(1));
        w.tick()
    }
}

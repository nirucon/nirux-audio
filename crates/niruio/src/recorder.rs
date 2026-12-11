//! Recording the stereo output to a WAV file while the app plays.
//!
//! [`Recorder::new`] makes the two halves once, when the audio side is set
//! up: the [`RecordTap`] goes to the audio thread, the [`Recorder`] stays
//! with the app. The tap's [`RecordTap::push`] costs a flag test while no
//! recording runs; while one runs it copies the block into a preallocated
//! lock-free ring (about ten seconds) and never blocks: a block that does
//! not fit is dropped and counted. [`Recorder::start`] (a normal thread)
//! creates the file and a writer thread that drains the ring to disk;
//! [`Recorder::stop`] lets the writer take the rest, fixes the header sizes
//! and closes the file.
//!
//! The file is 32-bit float stereo WAV (format 3, with a `fact` chunk) at
//! the rate given to `new`. A plain WAV holds at most 4 GiB of data (about
//! 3 hours at 48 kHz); a recording stops there by itself ([`Recorder::full`]).

use crate::ring::{ring, Consumer, Producer};
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Seconds of audio the ring holds while the disk is slow.
const RING_SECONDS: f32 = 10.0;
/// Data bytes a plain WAV can describe, with room for the header.
const MAX_DATA: u64 = 0xFFFF_FF00;
/// Header bytes before the samples (RIFF, fmt 16, fact, data).
const HEADER: u64 = 12 + 8 + 16 + 12 + 8;

struct State {
    /// The tap copies blocks while this is set.
    armed: AtomicBool,
    /// The tap is inside `push` (the writer waits for 0 after disarming).
    pushing: AtomicU32,
    /// Frames lost because the ring was full.
    dropped: AtomicU64,
    /// Frames written to the file so far.
    written: AtomicU64,
    /// The file reached the WAV size limit.
    full: AtomicBool,
}

/// The audio thread's half: give it every output block.
pub struct RecordTap {
    state: Arc<State>,
    prod: Producer<f32>,
}

/// The app's half: start and stop recordings.
pub struct Recorder {
    state: Arc<State>,
    rate: u32,
    cons: Arc<Mutex<Option<Consumer<f32>>>>,
    run: Option<Running>,
}

struct Running {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Result<(), String>>,
}

/// What a finished recording was.
#[derive(Clone, Debug)]
pub struct Recording {
    pub path: PathBuf,
    /// Frames in the file.
    pub frames: u64,
    /// Frames lost because the disk could not keep up.
    pub dropped: u64,
}

impl RecordTap {
    /// Copies a block (both slices the same length) into the recording,
    /// when one runs. Real-time safe: no allocation, lock or I/O.
    #[inline]
    pub fn push(&mut self, l: &[f32], r: &[f32]) {
        if !self.state.armed.load(Ordering::Acquire) {
            return;
        }
        self.state.pushing.fetch_add(1, Ordering::AcqRel);
        // Disarmed in between: the writer may already be draining.
        if self.state.armed.load(Ordering::Acquire) {
            let n = l.len().min(r.len());
            if !self
                .prod
                .push_with(2 * n, |k| if k & 1 == 0 { l[k >> 1] } else { r[k >> 1] })
            {
                self.state.dropped.fetch_add(n as u64, Ordering::Relaxed);
            }
        }
        self.state.pushing.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Recorder {
    /// The two halves for a stream at `rate`. Allocates the ring (about
    /// ten seconds of stereo float) here, once.
    pub fn new(rate: u32) -> (Recorder, RecordTap) {
        let rate = rate.max(1);
        let (prod, cons) = ring::<f32>((rate as f32 * RING_SECONDS) as usize * 2);
        let state = Arc::new(State {
            armed: AtomicBool::new(false),
            pushing: AtomicU32::new(0),
            dropped: AtomicU64::new(0),
            written: AtomicU64::new(0),
            full: AtomicBool::new(false),
        });
        (
            Recorder {
                state: state.clone(),
                rate,
                cons: Arc::new(Mutex::new(Some(cons))),
                run: None,
            },
            RecordTap { state, prod },
        )
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// True while a recording runs.
    pub fn recording(&self) -> bool {
        self.run.is_some()
    }

    /// The file of the running recording.
    pub fn path(&self) -> Option<&Path> {
        self.run.as_ref().map(|r| r.path.as_path())
    }

    /// Frames written so far in the running (or last) recording.
    pub fn frames(&self) -> u64 {
        self.state.written.load(Ordering::Relaxed)
    }

    /// Frames lost so far because the disk could not keep up.
    pub fn dropped(&self) -> u64 {
        self.state.dropped.load(Ordering::Relaxed)
    }

    /// True when the file reached the WAV size limit and stopped growing.
    pub fn full(&self) -> bool {
        self.state.full.load(Ordering::Relaxed)
    }

    /// Creates `path` (replacing a file there) and starts recording. A
    /// running recording is stopped first.
    pub fn start(&mut self, path: &Path) -> Result<(), String> {
        if self.run.is_some() {
            self.stop()?;
        }
        let mut file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        file.write_all(&header(self.rate, 0))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let cons = self
            .cons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or("recorder: the ring is in use")?;
        let state = self.state.clone();
        state.dropped.store(0, Ordering::Relaxed);
        state.written.store(0, Ordering::Relaxed);
        state.full.store(false, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        let (stop2, back, rate) = (stop.clone(), self.cons.clone(), self.rate);
        let p = path.to_path_buf();
        let thread = std::thread::Builder::new()
            .name("niruio-recorder".into())
            .spawn(move || writer(file, cons, state, stop2, back, rate, &p))
            .map_err(|e| format!("recorder: cannot start thread: {e}"))?;
        self.state.armed.store(true, Ordering::Release);
        self.run = Some(Running {
            path: path.to_path_buf(),
            stop,
            thread,
        });
        Ok(())
    }

    /// Stops the running recording: the rest of the ring is written, the
    /// header gets its sizes and the file is closed.
    pub fn stop(&mut self) -> Result<Recording, String> {
        let Some(run) = self.run.take() else {
            return Err("not recording".into());
        };
        self.state.armed.store(false, Ordering::Release);
        run.stop.store(true, Ordering::Release);
        let res = run
            .thread
            .join()
            .map_err(|_| "recorder: the writer thread panicked".to_string())?;
        res?;
        Ok(Recording {
            path: run.path,
            frames: self.frames(),
            dropped: self.dropped(),
        })
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if self.run.is_some() {
            let _ = self.stop();
        }
    }
}

/// The 56-byte header of a float stereo WAV with `frames` frames.
fn header(rate: u32, frames: u64) -> Vec<u8> {
    let data = (frames * 8).min(MAX_DATA) as u32;
    let mut h = Vec::with_capacity(HEADER as usize);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&((HEADER as u32 - 8) + data).to_le_bytes());
    h.extend_from_slice(b"WAVE");
    h.extend_from_slice(b"fmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * 8).to_le_bytes());
    h.extend_from_slice(&8u16.to_le_bytes());
    h.extend_from_slice(&32u16.to_le_bytes());
    h.extend_from_slice(b"fact");
    h.extend_from_slice(&4u32.to_le_bytes());
    h.extend_from_slice(&(frames.min(u32::MAX as u64) as u32).to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

fn writer(
    mut file: File,
    mut cons: Consumer<f32>,
    state: Arc<State>,
    stop: Arc<AtomicBool>,
    back: Arc<Mutex<Option<Consumer<f32>>>>,
    rate: u32,
    path: &Path,
) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut buf = vec![0f32; 16384];
    let mut bytes = Vec::with_capacity(buf.len() * 4);
    let mut frames: u64 = 0;
    let mut result = Ok(());
    loop {
        let stopping = stop.load(Ordering::Acquire);
        if stopping {
            // The tap may be in the middle of a block: let it finish.
            while state.pushing.load(Ordering::Acquire) != 0 {
                std::thread::yield_now();
            }
        }
        let mut got_any = false;
        loop {
            // Whole frames only.
            let want = (cons.len() & !1).min(buf.len());
            if want == 0 {
                break;
            }
            let n = cons.pop_into(&mut buf[..want]);
            got_any = true;
            if state.full.load(Ordering::Relaxed) || result.is_err() {
                continue;
            }
            let room = (MAX_DATA - frames * 8) / 4;
            let take = (n as u64).min(room) as usize & !1;
            bytes.clear();
            for s in &buf[..take] {
                bytes.extend_from_slice(&s.to_le_bytes());
            }
            if let Err(e) = file.write_all(&bytes) {
                result = Err(err(e));
                state.armed.store(false, Ordering::Release);
                continue;
            }
            frames += take as u64 / 2;
            state.written.store(frames, Ordering::Relaxed);
            if take < n {
                state.full.store(true, Ordering::Relaxed);
                state.armed.store(false, Ordering::Release);
            }
        }
        if stopping {
            break;
        }
        if !got_any {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let fix = (|| {
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header(rate, frames))?;
        file.sync_all()
    })();
    if result.is_ok() {
        result = fix.map_err(err);
    }
    // Leftovers of a block pushed in a race are dropped with the ring's
    // next use: empty it, then hand it back for the next recording.
    while cons.pop().is_some() {}
    *back.lock().unwrap_or_else(|e| e.into_inner()) = Some(cons);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_wav(p: &Path) -> (u32, Vec<f32>) {
        let b = std::fs::read(p).unwrap();
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(&b[8..12], b"WAVE");
        let riff = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        assert_eq!(riff + 8, b.len(), "RIFF size");
        let mut at = 12;
        let mut rate = 0;
        loop {
            let id = &b[at..at + 4];
            let size = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
            let body = &b[at + 8..at + 8 + size];
            if id == b"fmt " {
                assert_eq!(u16::from_le_bytes([body[0], body[1]]), 3);
                assert_eq!(u16::from_le_bytes([body[2], body[3]]), 2);
                rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                assert_eq!(u16::from_le_bytes([body[14], body[15]]), 32);
            }
            if id == b"data" {
                let s = body
                    .chunks_exact(4)
                    .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                    .collect();
                return (rate, s);
            }
            at += 8 + size;
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("niruio-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.join(name)
    }

    #[test]
    fn records_the_exact_samples() {
        let (mut rec, mut tap) = Recorder::new(48_000);
        let path = tmp("rec.wav");
        // Not recording: nothing is kept.
        tap.push(&[9.0; 64], &[9.0; 64]);
        rec.start(&path).unwrap();
        assert!(rec.recording());
        let mut want = Vec::new();
        let audio = std::thread::spawn(move || {
            let mut k = 0u32;
            for block in 0..400 {
                let n = 32 + (block % 7) * 50;
                let l: Vec<f32> = (0..n)
                    .map(|i| ((k + i as u32) as f32 * 0.001).sin())
                    .collect();
                let r: Vec<f32> = l.iter().map(|x| -x * 0.5).collect();
                tap.push(&l, &r);
                for i in 0..n {
                    want.push(l[i]);
                    want.push(r[i]);
                }
                k += n as u32;
                if block % 50 == 0 {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            (tap, want)
        });
        let (mut tap, want) = audio.join().unwrap();
        let done = rec.stop().unwrap();
        assert_eq!(done.dropped, 0);
        assert_eq!(done.frames as usize * 2, want.len());
        let (rate, got) = read_wav(&path);
        assert_eq!(rate, 48_000);
        assert_eq!(got, want, "exact samples");
        // After stop nothing more is kept, and a second recording works.
        tap.push(&[1.0; 16], &[1.0; 16]);
        let path2 = tmp("rec2.wav");
        rec.start(&path2).unwrap();
        tap.push(&[0.25; 10], &[0.5; 10]);
        let done = rec.stop().unwrap();
        assert_eq!(done.frames, 10);
        let (_, got) = read_wav(&path2);
        assert_eq!(got.len(), 20);
        assert_eq!(&got[..2], &[0.25, 0.5]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_full_ring_drops_and_counts() {
        let (mut rec, mut tap) = Recorder::new(100);
        let path = tmp("drop.wav");
        rec.start(&path).unwrap();
        // The ring holds about 10 s (1024 frames at 100 Hz rounded up to
        // 2048 floats): a burst of 5000 frames at once cannot all fit.
        let block = vec![0.1f32; 100];
        for _ in 0..50 {
            tap.push(&block, &block);
        }
        let done = rec.stop().unwrap();
        assert!(done.dropped > 0);
        assert_eq!(done.frames + done.dropped, 5000);
        let (_, got) = read_wav(&path);
        assert_eq!(got.len() as u64, done.frames * 2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn push_does_not_allocate() {
        let (mut rec, mut tap) = Recorder::new(48_000);
        let path = tmp("alloc.wav");
        rec.start(&path).unwrap();
        let l = vec![0.5f32; 256];
        let before = crate::alloc_count::this_thread();
        for _ in 0..100 {
            tap.push(&l, &l);
        }
        assert_eq!(crate::alloc_count::this_thread(), before);
        rec.stop().unwrap();
        let _ = std::fs::remove_file(&path);
    }
}

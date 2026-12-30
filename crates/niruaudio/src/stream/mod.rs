//! Samples that play from disk: WAV and FLAC headers and ranges of frames,
//! a sinc rate converter that gives the same frames whole or a chunk at a
//! time, and a pool of stream buffers that a streamer thread fills while
//! the audio thread reads them without locks. Moved here from NIRUDRUMS
//! (0.12), which streams its drum kits with it; NIRUSAMPLE's MULTI mode
//! streams its instrument packs with it too.
//!
//! A sample that streams keeps its head in RAM. When a voice plays past
//! the head it reads the rest from a slot of the pool: `K` chunks of
//! `CHUNK` frames for every channel, chunk `seq` (frames `head_len + seq *
//! CHUNK` on) in buffer `seq % K`. Everything between the audio thread and
//! the streamer is atomics:
//!
//! - `req` = generation << 32 | (sample + 1), or 0 when the slot is idle;
//! - `want[k]` = generation << 32 | seq the voice needs in buffer k next;
//! - `ready[k]` = the same value once the streamer has filled it.
//!
//! The audio thread reads a chunk only when `ready[k]` equals what it
//! needs (Acquire), and asks for `seq + K` only after it is done with
//! `seq`. The streamer fills a buffer only while `want != ready`, checks
//! that `req` did not change while it read, and publishes with Release.
//! A new note in a slot gets a new generation, so a late fill for the old
//! one never matches. No locks, no allocation on the audio thread.
pub mod flac;
pub mod resample;
pub mod wav;

use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const CHUNK: usize = 4096;
pub const K: usize = 3;

// ------------------------------------------------------------- files

/// A sample file: where it is, its header, and (FLAC files that stream)
/// the index of its frames.
#[derive(Clone, Debug, PartialEq)]
pub struct FileInfo {
    pub path: PathBuf,
    pub header: wav::Header,
    /// Where the FLAC frames start (FLAC files that stream).
    pub index: Option<flac::Index>,
}

/// Scratch for reading WAV and FLAC frames (reused).
#[derive(Default)]
pub struct ReadBufs {
    pub bytes: Vec<u8>,
    pub flac: flac::Scratch,
}

impl FileInfo {
    /// Read `count` frames from `start` of the wanted file channels:
    /// `out(index_in_wanted, frame, value)`. Returns the frames read.
    pub fn read(
        &self,
        f: &File,
        start: usize,
        count: usize,
        wanted: &[usize],
        bufs: &mut ReadBufs,
        out: impl FnMut(usize, usize, f32),
    ) -> usize {
        if self.header.flac.is_some() {
            flac::read_frames(
                f,
                &self.header,
                self.index.as_ref(),
                start,
                count,
                wanted,
                &mut bufs.flac,
                out,
            )
            .unwrap_or(0)
        } else {
            wav::read_frames(f, &self.header, start, count, wanted, &mut bufs.bytes, out)
                .unwrap_or(0)
        }
    }
}

/// The header of a WAV or FLAC file, with the length counted for a FLAC
/// file that does not say it in STREAMINFO.
pub fn header_counted(path: &Path) -> Result<wav::Header, String> {
    let h = wav::header_of(path)?;
    if h.flac.is_some() && h.frames == 0 {
        let n = File::open(path)
            .ok()
            .and_then(|f| flac::index(&f, &h).ok())
            .map(|ix| ix.total as usize)
            .unwrap_or(0);
        if n == 0 {
            return Err("the FLAC file is empty".into());
        }
        return Ok(wav::Header { frames: n, ..h });
    }
    Ok(h)
}

/// Open files of a streamer (or a loader), by (source id, file).
#[derive(Default)]
pub struct FileCache {
    open: HashMap<(u32, u32), File>,
}

impl FileCache {
    pub fn get(&mut self, source: u32, file: u32, path: &Path) -> Option<&File> {
        let k = (source, file);
        if !self.open.contains_key(&k) {
            if self.open.len() >= 96 {
                self.open.clear();
            }
            let f = File::open(path).ok()?;
            self.open.insert(k, f);
        }
        self.open.get(&k)
    }
}

/// Scratch for filling: file buffers and the input window.
#[derive(Default)]
pub struct Scratch {
    pub io: ReadBufs,
    pub win: Vec<f32>,
}

/// One file's channels, frames `start..start + count` at the rate the
/// sample plays, into `buf` (planar, `stride` frames per channel; channel
/// `c` of the output is file channel `wanted[c]`). With a converter the
/// input frames the filter needs are read and resampled, so any range
/// equals the same frames of the whole file.
#[allow(clippy::too_many_arguments)]
pub fn fill_file(
    info: &FileInfo,
    file: &File,
    rs: Option<&resample::Resampler>,
    wanted: &[usize],
    start: usize,
    count: usize,
    buf: &mut [f32],
    stride: usize,
    sc: &mut Scratch,
) {
    let nch = wanted.len();
    let (x0, xlen) = match rs {
        Some(r) => r.in_range(start, count),
        None => (start as i64, count),
    };
    let src_frames = info.header.frames;
    let mut win = std::mem::take(&mut sc.win);
    win.clear();
    win.resize(nch * xlen, 0.0);
    let a = x0.max(0) as usize;
    let b = ((x0 + xlen as i64).max(0) as usize).min(src_frames);
    let skip = (a as i64 - x0) as usize;
    if a < b {
        info.read(file, a, b - a, wanted, &mut sc.io, |k, fr, v| {
            win[k * xlen + skip + fr] = v;
        });
    }
    for c in 0..nch {
        let x = &win[c * xlen..(c + 1) * xlen];
        let o = &mut buf[c * stride..c * stride + count];
        match rs {
            Some(r) => r.render(x, x0, start, o),
            None => o.copy_from_slice(x),
        }
    }
    sc.win = win;
}

// ------------------------------------------------------------- the pool

/// What a pool streams from: a loaded kit or instrument. Immutable once
/// loaded, shared by the audio thread, the loader and the streamer.
pub trait Source: Send + Sync + 'static {
    /// A unique number (for the file cache).
    fn id(&self) -> u32;
    /// `(head_len, frames)` of a sample: where streaming starts and ends.
    fn extent(&self, sample: usize) -> Option<(usize, usize)>;
    /// Frames `start..start + count` of every channel of `sample` into
    /// `buf` (planar, `stride` frames per channel).
    fn fill(
        &self,
        sample: usize,
        start: usize,
        count: usize,
        buf: &mut [f32],
        stride: usize,
        files: &mut FileCache,
        scratch: &mut Scratch,
    );
}

pub struct Slot {
    req: AtomicU64,
    want: [AtomicU64; K],
    ready: [AtomicU64; K],
    buf: UnsafeCell<Box<[f32]>>,
}

// The buffer is shared by the protocol above: one writer (the streamer)
// while `want != ready`, readers (the audio thread) only once equal.
unsafe impl Sync for Slot {}
unsafe impl Send for Slot {}

pub struct Pool {
    slots: Box<[Slot]>,
    pub chans: usize,
    pub underruns: AtomicU32,
    /// Chunks read from disk.
    pub reads: AtomicU64,
}

#[inline]
fn key(gen: u32, seq: u32) -> u64 {
    (gen as u64) << 32 | seq as u64
}

impl Pool {
    pub fn new(slots: usize, chans: usize) -> Pool {
        Pool {
            slots: (0..slots)
                .map(|_| Slot {
                    req: AtomicU64::new(0),
                    want: std::array::from_fn(|_| AtomicU64::new(0)),
                    ready: std::array::from_fn(|_| AtomicU64::new(u64::MAX)),
                    buf: UnsafeCell::new(vec![0.0f32; K * chans * CHUNK].into_boxed_slice()),
                })
                .collect(),
            chans,
            underruns: AtomicU32::new(0),
            reads: AtomicU64::new(0),
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.slots.len() * K * self.chans * CHUNK * 4
    }

    /// Audio thread: start streaming `sample` in `slot` (from chunk 0).
    pub fn start(&self, slot: usize, gen: u32, sample: u32) {
        let s = &self.slots[slot];
        for (k, w) in s.want.iter().enumerate() {
            w.store(key(gen, k as u32), Ordering::Release);
        }
        s.req
            .store(key(gen, sample.wrapping_add(1)), Ordering::Release);
    }

    /// Audio thread: the note ended.
    pub fn stop(&self, slot: usize) {
        self.slots[slot].req.store(0, Ordering::Release);
    }

    /// Audio thread: done with chunk `seq`; buffer it for `seq + K`.
    pub fn done(&self, slot: usize, gen: u32, seq: u32) {
        let s = &self.slots[slot];
        s.want[seq as usize % K].store(key(gen, seq + K as u32), Ordering::Release);
    }

    /// Audio thread: chunk `seq`, if it is there (planar, `chans` blocks
    /// of `CHUNK` frames).
    #[inline]
    pub fn chunk(&self, slot: usize, gen: u32, seq: u32) -> Option<&[f32]> {
        let s = &self.slots[slot];
        let k = seq as usize % K;
        if s.ready[k].load(Ordering::Acquire) != key(gen, seq) {
            return None;
        }
        // Safety: ready == want for this chunk, so the streamer does not
        // write it until the audio thread moves `want` on.
        let buf: &[f32] = unsafe { &*s.buf.get() };
        let n = self.chans * CHUNK;
        Some(&buf[k * n..(k + 1) * n])
    }

    /// Chunks wanted and not filled yet (tests and offline renders wait).
    pub fn pending(&self) -> bool {
        self.slots.iter().any(|s| {
            let r = s.req.load(Ordering::Acquire);
            r != 0
                && (0..K).any(|k| {
                    let w = s.want[k].load(Ordering::Acquire);
                    w >> 32 == r >> 32 && s.ready[k].load(Ordering::Acquire) != w
                })
        })
    }

    pub fn active(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| s.req.load(Ordering::Relaxed) != 0)
            .count()
    }

    /// Streamer: fill what is wanted. Returns whether anything was read.
    pub fn service<S: Source + ?Sized>(
        &self,
        src: &S,
        files: &mut FileCache,
        scratch: &mut Scratch,
    ) -> bool {
        let mut worked = false;
        for s in self.slots.iter() {
            let r = s.req.load(Ordering::Acquire);
            if r == 0 {
                continue;
            }
            let gen = r >> 32;
            let Some(sample) = ((r & 0xffff_ffff) as usize).checked_sub(1) else {
                continue;
            };
            let Some((head_len, frames)) = src.extent(sample) else {
                continue;
            };
            for k in 0..K {
                let w = s.want[k].load(Ordering::Acquire);
                if w >> 32 != gen || s.ready[k].load(Ordering::Acquire) == w {
                    continue;
                }
                let seq = (w & 0xffff_ffff) as usize;
                let n = self.chans * CHUNK;
                // Safety: want != ready, so the audio thread does not read
                // this buffer now (see the module comment).
                let buf: &mut [f32] = unsafe { &mut (&mut *s.buf.get())[k * n..(k + 1) * n] };
                let start = head_len + seq * CHUNK;
                buf.fill(0.0);
                if start < frames {
                    let count = CHUNK.min(frames - start);
                    src.fill(sample, start, count, buf, CHUNK, files, scratch);
                    self.reads.fetch_add(1, Ordering::Relaxed);
                }
                worked = true;
                // The note may have ended or changed while reading.
                if s.req.load(Ordering::Acquire) == r && s.want[k].load(Ordering::Acquire) == w {
                    s.ready[k].store(w, Ordering::Release);
                }
            }
        }
        worked
    }
}

// ------------------------------------------------------------- the streamer

/// The streamer thread of an instance: serves the pools of the sources
/// the loader registers.
pub struct Streamer<S: Source> {
    pub sources: Mutex<Vec<(Arc<S>, Arc<Pool>)>>,
    pub quit: AtomicBool,
    /// Set by the audio thread when a note starts streaming.
    pub kick: AtomicBool,
}

impl<S: Source> Streamer<S> {
    /// Start the thread (named `name`).
    pub fn spawn(name: &str) -> Arc<Streamer<S>> {
        let s = Arc::new(Streamer {
            sources: Mutex::new(Vec::new()),
            quit: AtomicBool::new(false),
            kick: AtomicBool::new(false),
        });
        let me = s.clone();
        let run = move || {
            let mut files = FileCache::default();
            let mut scratch = Scratch::default();
            let mut list: Vec<(Arc<S>, Arc<Pool>)> = Vec::new();
            let mut busy = false;
            while !me.quit.load(Ordering::Acquire) {
                list.clear();
                if let Ok(k) = me.sources.lock() {
                    list.extend(k.iter().cloned());
                }
                let mut worked = false;
                let mut active = false;
                for (src, pool) in &list {
                    worked |= pool.service(&**src, &mut files, &mut scratch);
                    active |= pool.active() > 0;
                }
                list.clear();
                if worked {
                    busy = true;
                    continue;
                }
                busy = busy && active;
                // Quick while notes stream, slower when idle.
                let idle = if busy || me.kick.swap(false, Ordering::AcqRel) {
                    1
                } else {
                    4
                };
                std::thread::sleep(Duration::from_millis(idle));
                if active {
                    busy = true;
                }
            }
        };
        if std::thread::Builder::new()
            .name(name.into())
            .spawn(run)
            .is_err()
        {
            s.quit.store(true, Ordering::Release);
        }
        s
    }

    /// Serve `pool` for `src` (the last two registered stay: the audio
    /// thread may still play the previous one for a block).
    pub fn register(&self, src: Arc<S>, pool: Arc<Pool>) {
        let mut k = self.sources.lock().unwrap_or_else(|e| e.into_inner());
        let id = src.id();
        k.retain(|(d, _)| d.id() != id);
        k.push((src, pool));
        while k.len() > 2 {
            k.remove(0);
        }
    }

    /// Stop serving everything (the instance unloads its source).
    pub fn clear(&self) {
        self.sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

/// Wait until every wanted chunk is filled (tests and offline renders).
pub fn wait_filled(pool: &Pool, limit: Duration) -> bool {
    let t = std::time::Instant::now();
    while pool.pending() {
        if t.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    true
}

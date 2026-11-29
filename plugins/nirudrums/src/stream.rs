//! Disk streaming for big kits. Each sample keeps its head in RAM; when a
//! hit plays past it, the voice reads the rest from a slot of a pool of
//! preallocated buffers that the streamer thread fills from the WAV or
//! FLAC file (converted to the host rate when the kit is at another).
//!
//! A slot has `K` chunks of `CHUNK` frames for every mic channel. Chunk
//! `seq` (frames `head_len + seq * CHUNK` on) lives in buffer `seq % K`.
//! Everything between the audio thread and the streamer is atomics:
//!
//! - `req` = generation << 32 | (sample + 1), or 0 when the slot is idle;
//! - `want[k]` = generation << 32 | seq the voice needs in buffer k next;
//! - `ready[k]` = the same value once the streamer has filled it.
//!
//! The audio thread reads a chunk only when `ready[k]` equals what it
//! needs (Acquire), and asks for `seq + K` only after it is done with
//! `seq`. The streamer fills a buffer only while `want != ready`, checks
//! that `req` did not change while it read, and publishes with Release.
//! A new hit in a slot gets a new generation, so a late fill for the old
//! hit never matches. No locks, no allocation on the audio thread.
use crate::kit::{KitData, ReadBufs};
use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const CHUNK: usize = 4096;
pub const K: usize = 3;
/// Hits that can stream at once (more play their head and fade).
pub const SLOTS: usize = 32;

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

    /// Audio thread: the hit ended.
    pub fn stop(&self, slot: usize) {
        self.slots[slot].req.store(0, Ordering::Release);
    }

    /// Audio thread: done with chunk `seq`; buffer it for `seq + K`.
    pub fn done(&self, slot: usize, gen: u32, seq: u32) {
        let s = &self.slots[slot];
        s.want[seq as usize % K].store(key(gen, seq + K as u32), Ordering::Release);
    }

    /// Audio thread: chunk `seq` of the hit, if it is there (planar,
    /// `chans` blocks of `CHUNK` frames).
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

    /// Chunks wanted and not filled yet (tests wait on this).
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
    pub fn service(&self, kit: &KitData, files: &mut FileCache, scratch: &mut Scratch) -> bool {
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
            let Some(smp) = kit.samples.get(sample) else {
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
                let start = smp.head_len + seq * CHUNK;
                buf.fill(0.0);
                if start < smp.frames {
                    let count = CHUNK.min(smp.frames - start);
                    fill(kit, smp, start, count, buf, CHUNK, files, scratch);
                    self.reads.fetch_add(1, Ordering::Relaxed);
                }
                worked = true;
                // The hit may have ended or changed while reading.
                if s.req.load(Ordering::Acquire) == r && s.want[k].load(Ordering::Acquire) == w {
                    s.ready[k].store(w, Ordering::Release);
                }
            }
        }
        worked
    }
}

/// Open files of the streamer (and the loader), by (kit id, file).
#[derive(Default)]
pub struct FileCache {
    open: HashMap<(u32, u32), File>,
}

impl FileCache {
    pub fn get(&mut self, kit: &KitData, file: u32) -> Option<&File> {
        let k = (kit.id, file);
        if !self.open.contains_key(&k) {
            if self.open.len() >= 96 {
                self.open.clear();
            }
            let f = File::open(&kit.files.get(file as usize)?.path).ok()?;
            self.open.insert(k, f);
        }
        self.open.get(&k)
    }
}

/// Scratch for `fill`: file buffers and the input window.
#[derive(Default)]
pub struct Scratch {
    pub io: ReadBufs,
    pub win: Vec<f32>,
}

/// Frames `start..start + count` (at the rate the sample plays) of every
/// mic channel of `smp` into `buf`, planar with `stride` frames per
/// channel. Converted samples read the input frames the filter needs and
/// resample them (see `resample.rs`), so any range equals the same frames
/// of the whole sample. The loader reads heads and whole samples with this
/// too.
#[allow(clippy::too_many_arguments)]
pub fn fill(
    kit: &KitData,
    smp: &crate::kit::Sample,
    start: usize,
    count: usize,
    buf: &mut [f32],
    stride: usize,
    files: &mut FileCache,
    sc: &mut Scratch,
) {
    let nch = smp.chans.len().min(crate::kit::MAX_CH);
    let rs = kit.resampler(smp);
    let (x0, xlen) = match rs {
        Some(r) => r.in_range(start, count),
        None => (start as i64, count),
    };
    let src_frames = if rs.is_some() {
        smp.src_frames
    } else {
        smp.frames
    };
    let mut win = std::mem::take(&mut sc.win);
    win.clear();
    win.resize(nch * xlen, 0.0);
    // Input frames a..b exist; the rest of the window stays silent.
    let a = x0.max(0) as usize;
    let b = ((x0 + xlen as i64).max(0) as usize).min(src_frames);
    let skip = (a as i64 - x0) as usize;
    let mut done = [false; crate::kit::MAX_CH];
    for c0 in 0..nch {
        if done[c0] || a >= b {
            continue;
        }
        let sc0 = smp.chans[c0];
        // Every channel of this sample from the same file in one read.
        let mut wanted = [0usize; crate::kit::MAX_CH];
        let mut dest = [0usize; crate::kit::MAX_CH];
        let mut n = 0;
        for (c, o) in smp.chans.iter().enumerate().take(nch).skip(c0) {
            if o.file == sc0.file && !done[c] {
                done[c] = true;
                wanted[n] = o.file_ch as usize;
                dest[n] = c;
                n += 1;
            }
        }
        let Some(info) = kit.files.get(sc0.file as usize) else {
            continue;
        };
        if let Some(f) = files.get(kit, sc0.file) {
            info.read(f, a, b - a, &wanted[..n], &mut sc.io, |k, fr, v| {
                win[dest[k] * xlen + skip + fr] = v;
            });
        }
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

/// The streamer thread of an instance: serves the pools of the kits the
/// loader registers.
pub struct Streamer {
    pub kits: Mutex<Vec<(Arc<KitData>, Arc<Pool>)>>,
    pub quit: AtomicBool,
    /// Set by the audio thread when a hit starts streaming.
    pub kick: AtomicBool,
}

impl Streamer {
    pub fn spawn() -> Arc<Streamer> {
        let s = Arc::new(Streamer {
            kits: Mutex::new(Vec::new()),
            quit: AtomicBool::new(false),
            kick: AtomicBool::new(false),
        });
        let me = s.clone();
        let run = move || {
            let mut files = FileCache::default();
            let mut scratch = Scratch::default();
            let mut list: Vec<(Arc<KitData>, Arc<Pool>)> = Vec::new();
            let mut busy = false;
            while !me.quit.load(Ordering::Acquire) {
                list.clear();
                if let Ok(k) = me.kits.lock() {
                    list.extend(k.iter().cloned());
                }
                let mut worked = false;
                let mut active = false;
                for (kit, pool) in &list {
                    worked |= pool.service(kit, &mut files, &mut scratch);
                    active |= pool.active() > 0;
                }
                list.clear();
                if worked {
                    busy = true;
                    continue;
                }
                busy = busy && active;
                // Quick while hits stream, slower when idle.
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
            .name("nirudrums-stream".into())
            .spawn(run)
            .is_err()
        {
            s.quit.store(true, Ordering::Release);
        }
        s
    }

    pub fn register(&self, kit: Arc<KitData>, pool: Arc<Pool>) {
        let mut k = self.kits.lock().unwrap_or_else(|e| e.into_inner());
        k.retain(|(d, _)| d.id != kit.id);
        k.push((kit, pool));
        // The audio thread may still play the previous kit for a block.
        while k.len() > 2 {
            k.remove(0);
        }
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

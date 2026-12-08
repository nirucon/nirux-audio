//! Grand (sampled): the Salamander Grand Piano (Alexander Holm, CC BY 3.0)
//! played from disk, when its sample pack is installed
//! (`nirux-audio piano install`). Without the pack the instrument plays
//! the modelled grand.
//!
//! The pack (`tools/piano-pack.sh`) is 30 notes (every minor third from
//! A0) in 8 velocity layers and 88 release noises, 48 kHz 16 bit stereo
//! FLAC, listed in `pack.txt`. One set is loaded per process and shared
//! by every instance (it is never freed): the worker thread of the first
//! instance that plays the instrument decodes each file once, keeps the
//! first half second of every note in RAM (16 bit) with the file's frame
//! index, and the release noises whole: about 31 MB.
//!
//! The rest of a note streams. Each instance has a pool with one slot per
//! voice: `K` chunks of `CHUNK` frames (both channels, f32) that its
//! worker fills from the FLAC file while the head plays. The protocol is
//! NIRUDRUMS' (`stream.rs`), atomics only:
//!
//! - `req` = generation << 32 | (note + 1), or 0 when the slot is idle;
//! - `want[k]` = generation << 32 | seq the voice needs in buffer k next;
//! - `ready[k]` = the same value once the worker has filled it.
//!
//! The audio thread reads a chunk only when `ready[k]` equals what it
//! needs (Acquire) and asks for `seq + K` only after it is done with
//! `seq`. The worker fills a buffer only while `want != ready`, checks
//! that `req` did not change while it read, and publishes with Release.
//! No locks, no allocation, no system calls on the audio thread: the
//! worker polls (every 2 ms while notes stream, 100 ms otherwise; the
//! head covers 0.5 s).
use crate::flac;
use std::cell::UnsafeCell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The pack's folder name (and release tag suffix).
pub const PACK: &str = "nirukeys-salamander-1";
/// Frames of every note kept in RAM.
pub const HEAD: usize = 24_000;
/// Longest release noise kept (frames).
pub const REL_MAX: usize = 96_000;
pub const CHUNK: usize = 4096;
pub const K: usize = 3;
pub const MAX_LAYERS: usize = 16;
const NONE: u16 = u16::MAX;

/// What the worker is doing (the screen shows it).
pub const ST_IDLE: u8 = 0;
pub const ST_LOADING: u8 = 1;
pub const ST_READY: u8 = 2;
pub const ST_MISSING: u8 = 3;
pub const ST_BROKEN: u8 = 4;

pub struct Sample {
    /// The key it was recorded at.
    pub root: u8,
    /// Tuning of the recording in cents (added when it plays).
    pub tune: f32,
    pub frames: usize,
    pub head_len: usize,
    /// The head, interleaved stereo.
    pub head: Box<[i16]>,
    /// Level that makes every layer of a note as loud as its top layer.
    pub gain: f32,
    pub file: PathBuf,
    pub index: flac::Index,
    pub bits: u32,
    pub channels: usize,
    /// RMS of the first 0.4 s (for `gain`).
    rms: f32,
    layer: usize,
}

pub struct Set {
    pub dir: PathBuf,
    pub name: String,
    pub rate: f32,
    pub layers: usize,
    /// The highest velocity (0..1) each layer plays.
    pub hivel: [f32; MAX_LAYERS],
    pub notes: Vec<Sample>,
    pub releases: Vec<Sample>,
    by_key: Box<[[u16; MAX_LAYERS]; 128]>,
    rel_by_key: [u16; 128],
    /// RAM held by the heads.
    pub ram_bytes: usize,
}

impl Set {
    /// The layer a (curved) velocity 0..1 plays.
    pub fn layer_for(&self, vel: f32) -> usize {
        (0..self.layers)
            .find(|&l| vel <= self.hivel[l] + 1e-6)
            .unwrap_or(self.layers.saturating_sub(1))
    }

    /// The note sample for a key and layer (the nearest recorded key).
    pub fn note(&self, key: u8, layer: usize) -> Option<usize> {
        let i = self.by_key[key as usize & 127][layer.min(MAX_LAYERS - 1)];
        (i != NONE).then_some(i as usize)
    }

    pub fn release(&self, key: u8) -> Option<usize> {
        let i = self.rel_by_key[key as usize & 127];
        (i != NONE).then_some(i as usize)
    }

    /// One frame of a note's head (no bounds beyond the head).
    #[inline]
    pub fn head(&self, s: &Sample, i: usize) -> (f32, f32) {
        let h = &s.head[2 * i..2 * i + 2];
        (h[0] as f32 * (1.0 / 32768.0), h[1] as f32 * (1.0 / 32768.0))
    }
}

/// Where the pack lives: `$XDG_DATA_HOME/nirux-audio/pianos/PACK`.
pub fn default_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|s| !s.is_empty())
                .map(|h| PathBuf::from(h).join(".local/share"))
        })?;
    Some(data.join("nirux-audio").join("pianos").join(PACK))
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoadError {
    /// No pack installed.
    Missing,
    /// A pack that does not read.
    Broken(String),
    /// The instance closed while loading.
    Stopped,
}

struct Entry {
    key: u8,
    layer: usize,
    tune: f32,
    file: String,
    release: bool,
}

fn parse_pack(text: &str) -> Result<(String, f32, Vec<f32>, Vec<Entry>), String> {
    let mut format = false;
    let mut name = String::new();
    let mut rate = 0.0f32;
    let mut hivel: Vec<(usize, f32)> = Vec::new();
    let mut entries = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let bad = || format!("pack.txt: {line}");
        let file_ok = |s: &str| {
            !s.is_empty() && !s.contains('/') && !s.contains("..") && s.ends_with(".flac")
        };
        match f[0] {
            "format" => format = f.get(1..) == Some(&["nirukeys-piano", "1"][..]),
            "name" => name = f[1..].join(" "),
            "rate" => rate = f.get(1).and_then(|s| s.parse().ok()).ok_or_else(bad)?,
            "layer" => {
                let l: usize = f.get(1).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                let v: f32 = f.get(2).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                if !(1..=MAX_LAYERS).contains(&l) {
                    return Err(bad());
                }
                hivel.push((l, (v / 127.0).clamp(0.0, 1.0)));
            }
            "note" => {
                let key: u8 = f.get(1).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                let layer: usize = f.get(2).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                let tune: f32 = f.get(3).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                let file = f.get(4).filter(|s| file_ok(s)).ok_or_else(bad)?;
                if key > 127 || !(1..=MAX_LAYERS).contains(&layer) || tune.abs() > 100.0 {
                    return Err(bad());
                }
                entries.push(Entry {
                    key,
                    layer: layer - 1,
                    tune,
                    file: file.to_string(),
                    release: false,
                });
            }
            "release" => {
                let key: u8 = f.get(1).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
                let file = f.get(2).filter(|s| file_ok(s)).ok_or_else(bad)?;
                if key > 127 {
                    return Err(bad());
                }
                entries.push(Entry {
                    key,
                    layer: 0,
                    tune: 0.0,
                    file: file.to_string(),
                    release: true,
                });
            }
            _ => {}
        }
    }
    if !format {
        return Err("pack.txt: not a nirukeys-piano 1 pack".into());
    }
    if !(8000.0..=192_000.0).contains(&rate) {
        return Err("pack.txt: no rate".into());
    }
    hivel.sort_by_key(|x| x.0);
    if hivel.is_empty() || hivel.iter().enumerate().any(|(i, x)| x.0 != i + 1) {
        return Err("pack.txt: layers 1.. are not all listed".into());
    }
    let layers: Vec<f32> = hivel.into_iter().map(|x| x.1).collect();
    if entries
        .iter()
        .any(|e| !e.release && e.layer >= layers.len())
    {
        return Err("pack.txt: a note in a layer that is not listed".into());
    }
    Ok((name, rate, layers, entries))
}

fn load_one(dir: &Path, e: &Entry, rate: f32) -> Result<Sample, String> {
    let path = dir.join(&e.file);
    let f = File::open(&path).map_err(|err| format!("{}: {err}", e.file))?;
    let h = flac::read_header(&f).map_err(|err| format!("{}: {err}", e.file))?;
    if h.rate as f32 != rate || !(1..=2).contains(&h.channels) || h.bits > 24 {
        return Err(format!("{}: not {rate} Hz mono or stereo", e.file));
    }
    let keep = if e.release { REL_MAX } else { HEAD };
    let mut head = vec![0i16; 2 * keep];
    let shift = h.bits as i32 - 16;
    let mono = h.channels == 1;
    let index = flac::index(&f, &h, keep, |c, i, v| {
        let x = if shift >= 0 { v >> shift } else { v << -shift };
        let x = x.clamp(-32768, 32767) as i16;
        head[2 * i + c] = x;
        if mono {
            head[2 * i + 1] = x;
        }
    })
    .map_err(|err| format!("{}: {err}", e.file))?;
    let frames = index.total as usize;
    if frames == 0 {
        return Err(format!("{}: empty", e.file));
    }
    let head_len = frames.min(keep);
    head.truncate(2 * head_len);
    head.shrink_to_fit();
    let n = head_len.min((rate * 0.4) as usize).max(1);
    let mut acc = 0.0f64;
    for x in &head[..2 * n] {
        let v = *x as f64 / 32768.0;
        acc += v * v;
    }
    let rms = (acc / (2 * n) as f64).sqrt() as f32;
    Ok(Sample {
        root: e.key,
        tune: e.tune,
        frames: if e.release { head_len } else { frames },
        head_len,
        head: head.into_boxed_slice(),
        gain: 1.0,
        file: path,
        index,
        bits: h.bits,
        channels: h.channels,
        rms,
        layer: e.layer,
    })
}

/// Read a pack (worker thread): parse, decode every file once (in up to
/// four threads), index, keep the heads.
pub fn load(dir: &Path, stop: &AtomicBool) -> Result<Set, LoadError> {
    let text = match std::fs::read_to_string(dir.join("pack.txt")) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(LoadError::Missing),
        Err(e) => return Err(LoadError::Broken(e.to_string())),
    };
    let (name, rate, layers, entries) = parse_pack(&text).map_err(LoadError::Broken)?;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 4);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Result<Sample, String>>>> =
        Mutex::new((0..entries.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::AcqRel);
                let Some(e) = entries.get(i) else {
                    break;
                };
                let r = load_one(dir, e, rate);
                if let Ok(mut v) = results.lock() {
                    v[i] = Some(r);
                }
            });
        }
    });
    if stop.load(Ordering::Acquire) {
        return Err(LoadError::Stopped);
    }
    let results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    let mut notes = Vec::new();
    let mut releases = Vec::new();
    for (e, r) in entries.iter().zip(results) {
        match r {
            Some(Ok(s)) if e.release => releases.push(s),
            Some(Ok(s)) => notes.push(s),
            Some(Err(err)) => return Err(LoadError::Broken(err)),
            None => return Err(LoadError::Stopped),
        }
    }
    if notes.is_empty() {
        return Err(LoadError::Broken("pack.txt lists no notes".into()));
    }
    // Every layer of a note as loud as its top layer: velocity sets the
    // level (Dynamics), the layer the colour.
    for i in 0..notes.len() {
        let top = notes
            .iter()
            .filter(|s| s.root == notes[i].root)
            .max_by_key(|s| s.layer)
            .map(|s| s.rms)
            .unwrap_or(notes[i].rms);
        notes[i].gain = (top / notes[i].rms.max(1e-6)).clamp(0.25, 64.0);
    }
    let mut hv = [1.0f32; MAX_LAYERS];
    hv[..layers.len()].copy_from_slice(&layers);
    // Each key and layer: the nearest recorded key of that layer (a
    // higher one on a tie, shifting down sounds more natural).
    let mut by_key = Box::new([[NONE; MAX_LAYERS]; 128]);
    for (key, row) in by_key.iter_mut().enumerate() {
        for (layer, slot) in row.iter_mut().enumerate().take(layers.len()) {
            let best = notes
                .iter()
                .enumerate()
                .filter(|(_, s)| s.layer == layer)
                .min_by_key(|(_, s)| {
                    let d = s.root as i32 - key as i32;
                    (d.abs(), d < 0)
                })
                .map(|(i, _)| i as u16);
            *slot = best.unwrap_or(NONE);
        }
    }
    let mut rel_by_key = [NONE; 128];
    for (i, s) in releases.iter().enumerate() {
        rel_by_key[s.root as usize] = i as u16;
    }
    let ram_bytes = notes
        .iter()
        .chain(&releases)
        .map(|s| s.head.len() * 2 + s.index.frames.len() * 16)
        .sum();
    Ok(Set {
        dir: dir.to_path_buf(),
        name,
        rate,
        layers: layers.len(),
        hivel: hv,
        notes,
        releases,
        by_key,
        rel_by_key,
        ram_bytes,
    })
}

/// Sets loaded in this process, by folder: loaded once, shared by every
/// instance, never freed (the audio threads hold plain references).
static SETS: Mutex<Vec<(PathBuf, &'static Set)>> = Mutex::new(Vec::new());

fn shared_set(dir: &Path, stop: &AtomicBool) -> Result<&'static Set, LoadError> {
    let mut sets = SETS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, s)) = sets.iter().find(|(d, _)| d == dir) {
        return Ok(s);
    }
    let set: &'static Set = Box::leak(Box::new(load(dir, stop)?));
    sets.push((dir.to_path_buf(), set));
    Ok(set)
}

// ------------------------------------------------------------ streaming

pub struct Slot {
    req: AtomicU64,
    want: [AtomicU64; K],
    ready: [AtomicU64; K],
    buf: UnsafeCell<Box<[f32]>>,
}

// The buffer is shared by the protocol in the module comment: one writer
// (the worker) while `want != ready`, the reader (the audio thread) only
// once they are equal.
unsafe impl Sync for Slot {}
unsafe impl Send for Slot {}

pub struct Pool {
    slots: Box<[Slot]>,
    pub underruns: AtomicU32,
    pub reads: AtomicU64,
}

#[inline]
fn key(gen: u32, seq: u32) -> u64 {
    (gen as u64) << 32 | seq as u64
}

impl Pool {
    /// `slots` voices; the buffers are zeroed pages until a note streams.
    pub fn new(slots: usize) -> Pool {
        Pool {
            slots: (0..slots)
                .map(|_| Slot {
                    req: AtomicU64::new(0),
                    want: std::array::from_fn(|_| AtomicU64::new(0)),
                    ready: std::array::from_fn(|_| AtomicU64::new(u64::MAX)),
                    buf: UnsafeCell::new(vec![0.0f32; K * 2 * CHUNK].into_boxed_slice()),
                })
                .collect(),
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

    /// Audio thread: stream `note` in `slot` from chunk 0.
    pub fn start(&self, slot: usize, gen: u32, note: usize) {
        let Some(s) = self.slots.get(slot) else {
            return;
        };
        for (k, w) in s.want.iter().enumerate() {
            w.store(key(gen, k as u32), Ordering::Release);
        }
        s.req.store(key(gen, note as u32 + 1), Ordering::Release);
    }

    /// Audio thread: the note ended.
    pub fn stop(&self, slot: usize) {
        if let Some(s) = self.slots.get(slot) {
            s.req.store(0, Ordering::Release);
        }
    }

    /// Audio thread: done with chunk `seq`; buffer it for `seq + K`.
    pub fn done(&self, slot: usize, gen: u32, seq: u32) {
        if let Some(s) = self.slots.get(slot) {
            s.want[seq as usize % K].store(key(gen, seq + K as u32), Ordering::Release);
        }
    }

    /// Audio thread: chunk `seq` (planar: left, then right), if it is there.
    #[inline]
    pub fn chunk(&self, slot: usize, gen: u32, seq: u32) -> Option<&[f32]> {
        let s = self.slots.get(slot)?;
        let k = seq as usize % K;
        if s.ready[k].load(Ordering::Acquire) != key(gen, seq) {
            return None;
        }
        // Safety: ready == want for this chunk, so the worker does not
        // write it until the audio thread moves `want` on.
        let buf: &[f32] = unsafe { &*s.buf.get() };
        Some(&buf[k * 2 * CHUNK..(k + 1) * 2 * CHUNK])
    }

    /// Chunks wanted and not filled yet.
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

    /// Worker: fill what is wanted. Returns whether anything was read.
    pub fn service(&self, set: &Set, files: &mut Files, sc: &mut flac::Scratch) -> bool {
        let mut worked = false;
        for s in self.slots.iter() {
            let r = s.req.load(Ordering::Acquire);
            if r == 0 {
                continue;
            }
            let gen = r >> 32;
            let Some(note) = ((r & 0xffff_ffff) as usize).checked_sub(1) else {
                continue;
            };
            let Some(smp) = set.notes.get(note) else {
                continue;
            };
            for k in 0..K {
                let w = s.want[k].load(Ordering::Acquire);
                if w >> 32 != gen || s.ready[k].load(Ordering::Acquire) == w {
                    continue;
                }
                let seq = (w & 0xffff_ffff) as usize;
                // Safety: want != ready, so the audio thread does not read
                // this buffer now (see the module comment).
                let buf: &mut [f32] =
                    unsafe { &mut (&mut *s.buf.get())[k * 2 * CHUNK..(k + 1) * 2 * CHUNK] };
                buf.fill(0.0);
                let start = smp.head_len + seq * CHUNK;
                if start < smp.frames {
                    let count = CHUNK.min(smp.frames - start);
                    let scale = 1.0 / (1u64 << (smp.bits - 1)) as f32;
                    let mono = smp.channels == 1;
                    if let Some(f) = files.get(note, &smp.file) {
                        let _ = flac::read_frames(f, &smp.index, start, count, sc, |c, i, v| {
                            let x = v as f32 * scale;
                            buf[c * CHUNK + i] = x;
                            if mono {
                                buf[CHUNK + i] = x;
                            }
                        });
                    }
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

/// Open files of a worker (the most recent 48).
#[derive(Default)]
pub struct Files {
    open: Vec<(usize, File)>,
}

impl Files {
    fn get(&mut self, note: usize, path: &Path) -> Option<&File> {
        if let Some(i) = self.open.iter().position(|(n, _)| *n == note) {
            let e = self.open.remove(i);
            self.open.push(e);
        } else {
            let f = File::open(path).ok()?;
            if self.open.len() >= 48 {
                self.open.remove(0);
            }
            self.open.push((note, f));
        }
        self.open.last().map(|(_, f)| f)
    }
}

// ------------------------------------------------------------ the link

/// What an instance's audio thread and its worker share.
pub struct Link {
    pub pool: Pool,
    set: OnceLock<&'static Set>,
    /// The audio thread plays Grand (sampled) now.
    want: AtomicBool,
    pub status: AtomicU8,
    quit: AtomicBool,
    dir: Option<PathBuf>,
}

impl Link {
    pub fn new(voices: usize, dir: Option<PathBuf>) -> Link {
        Link {
            pool: Pool::new(voices),
            set: OnceLock::new(),
            want: AtomicBool::new(false),
            status: AtomicU8::new(ST_IDLE),
            quit: AtomicBool::new(false),
            dir,
        }
    }

    /// The loaded set (an atomic load).
    #[inline]
    pub fn set(&self) -> Option<&'static Set> {
        self.set.get().copied()
    }

    /// Audio thread: whether Grand (sampled) is the instrument (a store).
    #[inline]
    pub fn want(&self, on: bool) {
        if self.want.load(Ordering::Relaxed) != on {
            self.want.store(on, Ordering::Release);
        }
    }

    pub fn wanted(&self) -> bool {
        self.want.load(Ordering::Acquire)
    }

    pub fn status(&self) -> u8 {
        self.status.load(Ordering::Acquire)
    }

    /// Load the set now on this thread (tests, offline tools).
    pub fn load_now(&self) -> Result<&'static Set, LoadError> {
        if let Some(s) = self.set() {
            return Ok(s);
        }
        let dir = self.dir.as_deref().ok_or(LoadError::Missing)?;
        self.status.store(ST_LOADING, Ordering::Release);
        match shared_set(dir, &self.quit) {
            Ok(s) => {
                let _ = self.set.set(s);
                self.status.store(ST_READY, Ordering::Release);
                Ok(s)
            }
            Err(e) => {
                self.status.store(
                    if e == LoadError::Missing {
                        ST_MISSING
                    } else {
                        ST_BROKEN
                    },
                    Ordering::Release,
                );
                Err(e)
            }
        }
    }

    /// Fill every wanted chunk on this thread (tests and offline waits).
    pub fn service_now(&self, files: &mut Files, sc: &mut flac::Scratch) -> bool {
        match self.set() {
            Some(s) => self.pool.service(s, files, sc),
            None => false,
        }
    }
}

/// The worker thread of an instance: loads the set when the instrument
/// is chosen, then streams. Stopped and joined when the instance goes
/// (a thread must not outlive the library).
pub struct Worker {
    pub link: Arc<Link>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub fn spawn(link: Arc<Link>) -> Worker {
        let me = link.clone();
        let handle = std::thread::Builder::new()
            .name("nirukeys-piano".into())
            .spawn(move || run(me))
            .ok();
        Worker { link, handle }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.link.quit.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

fn run(link: Arc<Link>) {
    let mut files = Files::default();
    let mut sc = flac::Scratch::default();
    let mut retry = Instant::now();
    while !link.quit.load(Ordering::Acquire) {
        let Some(set) = link.set() else {
            if link.wanted() && Instant::now() >= retry {
                // Not installed: look again every 3 s while the
                // instrument is chosen (installing needs no restart).
                if link.load_now().is_err() {
                    retry = Instant::now() + Duration::from_secs(3);
                }
                continue;
            }
            // Two looks a second until the instrument is chosen.
            std::thread::park_timeout(Duration::from_millis(500));
            continue;
        };
        if link.pool.service(set, &mut files, &mut sc) {
            continue;
        }
        let ms = if link.pool.active() > 0 { 2 } else { 100 };
        std::thread::park_timeout(Duration::from_millis(ms));
    }
}

// ------------------------------------------------------------ a voice

/// The playback state of one sampled note (part of a `Voice`).
pub struct SVoice {
    pub on: bool,
    note: usize,
    frames: usize,
    head_len: usize,
    /// Next source frame to read.
    next: usize,
    /// x[-1], x0, x1, x2 of each channel (4-point Hermite).
    hist: [[f32; 4]; 2],
    frac: f64,
    base_step: f64,
    step: f64,
    gen: u32,
    seq: u32,
    streaming: bool,
    /// The chunk could not be read in time: fade out on the last frame.
    pub underrun: bool,
    /// Sample gain (layers matched).
    pub gain: f32,
    env: f32,
    env_k: f32,
    decay_k: f32,
    lp: [f32; 2],
    lp_a: f32,
    rel: usize,
    rel_pos: f64,
    rel_step: f64,
    rel_gain: f32,
    rel_on: bool,
    rel_amp: f32,
    pub done: bool,
}

/// One-pole low-pass coefficient.
fn lp_coef(sr: f32, hz: f32) -> f32 {
    1.0 - (-std::f32::consts::TAU * hz / sr).exp()
}

/// The multiplier per sample that decays by 60 dB in `t60` seconds.
pub fn t60_k(sr: f32, t60: f32) -> f32 {
    (-6.907_755 / (t60.max(1e-3) * sr)).exp()
}

impl Default for SVoice {
    fn default() -> Self {
        SVoice {
            on: false,
            note: 0,
            frames: 0,
            head_len: 0,
            next: 0,
            hist: [[0.0; 4]; 2],
            frac: 0.0,
            base_step: 1.0,
            step: 1.0,
            gen: 0,
            seq: u32::MAX,
            streaming: false,
            underrun: false,
            gain: 1.0,
            env: 1.0,
            env_k: 1.0,
            decay_k: 1.0,
            lp: [0.0; 2],
            lp_a: 1.0,
            rel: 0,
            rel_pos: 0.0,
            rel_step: 1.0,
            rel_gain: 0.0,
            rel_on: false,
            rel_amp: 0.0,
            done: false,
        }
    }
}

/// How a sampled note starts (from the engine's note setup).
pub struct Start {
    pub sr: f32,
    pub key: u8,
    /// Curved velocity 0..1.
    pub vel: f32,
    /// Detune in cents (Stretch).
    pub cents: f32,
    pub a4: f32,
    pub pitch: f32,
    pub hammer: f32,
    pub felt: f32,
    pub soft: f32,
    pub decay: f32,
    pub release_noise: f32,
}

impl SVoice {
    /// Start a note in `slot` of the pool; false when the set has no note
    /// for the key.
    pub fn start(&mut self, set: &Set, pool: &Pool, slot: usize, s: &Start) -> bool {
        // Hammer picks a harder or softer layer at the same level; felt
        // and the soft pedal a softer one.
        let lv = (s.vel + 0.35 * (s.hammer - 0.5) - 0.25 * s.felt - 0.15 * s.soft).clamp(0.0, 1.0);
        let layer = set.layer_for(lv);
        let Some(note) = set.note(s.key, layer) else {
            return false;
        };
        let smp = &set.notes[note];
        self.on = true;
        self.done = false;
        self.underrun = false;
        self.note = note;
        self.frames = smp.frames;
        self.head_len = smp.head_len;
        self.gain = smp.gain;
        let semis = s.key as f64 - smp.root as f64 + (smp.tune + s.cents) as f64 / 100.0;
        self.base_step =
            set.rate as f64 / s.sr as f64 * (semis / 12.0).exp2() * (s.a4 as f64 / 440.0);
        self.step = self.base_step * s.pitch as f64;
        self.frac = 0.0;
        self.next = 0;
        self.hist = [[0.0; 4]; 2];
        self.seq = u32::MAX;
        self.gen = self.gen.wrapping_add(1).max(1);
        self.streaming = smp.frames > smp.head_len;
        if self.streaming {
            pool.start(slot, self.gen, note);
        }
        // Prime x0, x1, x2 (x[-1] is silence).
        for _ in 0..3 {
            self.push(set, pool, slot, false);
        }
        self.env = 1.0;
        self.env_k = 1.0;
        self.decay_k = if s.decay < 0.5 {
            // Shorter than the recording: 1.2 s at 0 to about 36 s at 50 %.
            t60_k(s.sr, 1.2 * 30f32.powf(2.0 * s.decay))
        } else {
            1.0
        };
        let fc = 19_000.0 * 2f32.powf(-4.2 * s.felt - 1.2 * s.soft);
        self.lp_a = if fc >= 18_000.0 {
            1.0
        } else {
            lp_coef(s.sr, fc)
        };
        self.lp = [0.0; 2];
        self.rel_on = false;
        self.rel = set.release(s.key).unwrap_or(usize::MAX);
        self.rel_step = set.rate as f64 / s.sr as f64;
        // The hammer and damper noise of the key (the pack's level is
        // -37 dB under the note, as in the Salamander SFZ), 2.5 times
        // louder at 100 % Release noise.
        self.rel_amp = 0.0141 * 2.5 * s.release_noise * (0.35 + 0.65 * s.vel);
        true
    }

    /// Bend or tuning moved.
    pub fn retune(&mut self, pitch: f32) {
        self.step = self.base_step * pitch as f64;
    }

    /// The damper fell (`t60` seconds) or lifted (None).
    pub fn damp(&mut self, sr: f32, t60: Option<f32>) {
        self.env_k = match t60 {
            Some(t) => t60_k(sr, t),
            None => 1.0,
        };
    }

    /// The key went up with the dampers down: the release noise.
    pub fn release_noise(&mut self) {
        if self.rel != usize::MAX && self.rel_amp > 0.0 {
            self.rel_on = true;
            self.rel_pos = 0.0;
            self.rel_gain = self.rel_amp;
        }
    }

    /// Stop streaming (the voice ended or was taken).
    pub fn stop(&mut self, pool: &Pool, slot: usize) {
        if self.streaming {
            pool.stop(slot);
            self.streaming = false;
        }
        self.on = false;
    }

    pub fn is_streaming(&self) -> bool {
        self.streaming
    }

    /// Read the next source frame into the history.
    #[inline]
    fn push(&mut self, set: &Set, pool: &Pool, slot: usize, offline: bool) {
        let i = self.next;
        self.next += 1;
        let (a, b) = if i < self.head_len {
            set.head(&set.notes[self.note], i)
        } else if i < self.frames {
            let off = i - self.head_len;
            let seq = (off / CHUNK) as u32;
            let at = off % CHUNK;
            if seq != self.seq {
                if self.seq != u32::MAX {
                    pool.done(slot, self.gen, self.seq);
                }
                self.seq = seq;
            }
            let mut got = pool.chunk(slot, self.gen, seq);
            if got.is_none() && offline {
                // Rendering faster than real time: wait for the worker.
                let t = Instant::now();
                while got.is_none() && t.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_micros(200));
                    got = pool.chunk(slot, self.gen, seq);
                }
            }
            match got {
                Some(c) => (c[at], c[CHUNK + at]),
                None => {
                    if !self.underrun {
                        self.underrun = true;
                        pool.underruns.fetch_add(1, Ordering::Relaxed);
                    }
                    (self.hist[0][3], self.hist[1][3])
                }
            }
        } else {
            if i >= self.frames + 2 {
                self.done = true;
            }
            (0.0, 0.0)
        };
        for (c, x) in [a, b].into_iter().enumerate() {
            let h = &mut self.hist[c];
            h[0] = h[1];
            h[1] = h[2];
            h[2] = h[3];
            h[3] = x;
        }
    }

    /// The next output frame at the host rate.
    #[inline]
    pub fn tick(&mut self, set: &Set, pool: &Pool, slot: usize, offline: bool) -> (f32, f32) {
        let t = self.frac as f32;
        let mut out = [0.0f32; 2];
        for (c, o) in out.iter_mut().enumerate() {
            let [xm, x0, x1, x2] = self.hist[c];
            let c1 = 0.5 * (x1 - xm);
            let c2 = xm - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
            let c3 = 0.5 * (x2 - xm) + 1.5 * (x0 - x1);
            let y = ((c3 * t + c2) * t + c1) * t + x0;
            if self.lp_a < 1.0 {
                self.lp[c] += self.lp_a * (y - self.lp[c]);
                *o = self.lp[c];
            } else {
                *o = y;
            }
        }
        self.frac += self.step;
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            self.push(set, pool, slot, offline);
        }
        self.env *= self.env_k * self.decay_k;
        let g = self.env * self.gain;
        let mut l = out[0] * g;
        let mut r = out[1] * g;
        if self.rel_on {
            let smp = &set.releases[self.rel];
            let p = self.rel_pos as usize;
            if p + 1 < smp.head_len {
                let f = (self.rel_pos - p as f64) as f32;
                let (a0, b0) = set.head(smp, p);
                let (a1, b1) = set.head(smp, p + 1);
                l += (a0 + (a1 - a0) * f) * self.rel_gain;
                r += (b0 + (b1 - b0) * f) * self.rel_gain;
                self.rel_pos += self.rel_step;
            } else {
                self.rel_on = false;
            }
        }
        (l, r)
    }

    /// Nothing more to hear.
    pub fn finished(&self) -> bool {
        (self.done || self.env < 1e-5) && !self.rel_on
    }
}

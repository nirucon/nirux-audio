//! Loading a kit on a background thread: parse, read WAV headers, decide
//! on streaming, read the heads (or everything), measure the hits, build
//! the selection tables, and hand the kit to the audio thread through a
//! mailbox. Progress goes to the LCD and the KIT view.
use crate::formats::{self, Desc, Spec};
use crate::kit::*;
use crate::params::STREAM;
use crate::stream::{Pool, Streamer, SLOTS};
use crate::wav;
use niruaudio::shared::Shared;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Kits up to this size load whole (Disk streaming: Auto).
pub const FULL_LIMIT: usize = 640 << 20;
/// The RAM the heads of a streamed kit may take.
pub const HEAD_BUDGET: usize = 320 << 20;
/// 2.0: NIRU-DS kits stream above this (Auto), with this much for heads.
pub const PACK_FULL_LIMIT: usize = 96 << 20;
pub const PACK_HEAD_BUDGET: usize = 128 << 20;

static IDS: AtomicU32 = AtomicU32::new(1);
pub fn next_id() -> u32 {
    IDS.fetch_add(1, Ordering::Relaxed)
}

/// Peak of the first 30 ms of the loudest channel, in dB.
pub fn measure_level(head: &[f32], chans: usize, head_len: usize, rate: f32) -> f32 {
    let n = ((0.03 * rate) as usize).min(head_len);
    let mut peak = 0.0f32;
    for c in 0..chans {
        for v in &head[c * head_len..c * head_len + n] {
            peak = peak.max(v.abs());
        }
    }
    20.0 * peak.max(1e-6).log10()
}

/// 2.0: the peak (dB) of a hit's close mic channels in its head, at
/// their channel gains (mic layers left out).
pub fn close_level(kit: &KitData, s: &Sample) -> f32 {
    let n = ((0.03 * s.rate) as usize).min(s.head_len);
    let mut peak = 0.0f32;
    for (c, sc) in s.chans.iter().enumerate() {
        let Some(ch) = kit.channels.get(sc.kit_ch as usize) else {
            continue;
        };
        if ch.kind == ChanKind::Room {
            continue;
        }
        let g = ch.gl.max(ch.gr);
        let Some(seg) = s.head.get(c * s.head_len..c * s.head_len + n) else {
            continue;
        };
        for v in seg {
            peak = peak.max(v.abs() * g);
        }
    }
    20.0 * peak.max(1e-6).log10()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Always,
    Never,
}

impl Mode {
    pub fn from_param(v: f32) -> Mode {
        match v.round() as i32 {
            1 => Mode::Always,
            2 => Mode::Never,
            _ => Mode::Auto,
        }
    }
}

/// Build a kit from a description. `progress(fraction, phase)` returns
/// false to give up (a newer kit was chosen).
pub fn build(
    mut d: Desc,
    mode: Mode,
    host_rate: f32,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<KitData, String> {
    let host = host_rate.round().max(8000.0) as u32;
    let mut kit = std::mem::replace(&mut d.kit, KitData::empty(""));
    // Unique files and their headers.
    let mut index: HashMap<PathBuf, u32> = HashMap::new();
    let mut order: Vec<PathBuf> = Vec::new();
    for (_, s) in &d.specs {
        let mut add = |p: &PathBuf| {
            if !index.contains_key(p) {
                index.insert(p.clone(), order.len() as u32);
                order.push(p.clone());
            }
        };
        match s {
            Spec::Direct { path, .. } => add(path),
            Spec::Mics(m) => m.iter().for_each(|(p, _, _)| add(p)),
        }
    }
    let mut headers: Vec<Option<wav::Header>> = Vec::with_capacity(order.len());
    let mut missing = 0;
    for (k, p) in order.iter().enumerate() {
        if k % 64 == 0 && !progress(0.1 * k as f32 / order.len().max(1) as f32, "Reading") {
            return Err("cancelled".into());
        }
        match wav::header_of(p) {
            Ok(h) if h.flac.is_some() && h.frames == 0 => {
                // FLAC without its length in STREAMINFO: count the frames.
                let n = std::fs::File::open(p)
                    .ok()
                    .and_then(|f| crate::flac::index(&f, &h).ok())
                    .map(|ix| ix.total as usize)
                    .unwrap_or(0);
                if n > 0 {
                    headers.push(Some(wav::Header { frames: n, ..h }));
                } else {
                    missing += 1;
                    headers.push(None);
                }
            }
            Ok(h) => headers.push(Some(h)),
            Err(_) => {
                missing += 1;
                headers.push(None);
            }
        }
    }
    if missing > 0 {
        kit.warnings
            .push(format!("{missing} files missing or not WAV or FLAC"));
    }
    kit.files = order
        .iter()
        .zip(&headers)
        .map(|(p, h)| FileInfo {
            index: None,
            path: p.clone(),
            header: h.unwrap_or(wav::Header {
                rate: 48000,
                channels: 1,
                format: wav::Format::Pcm16,
                data_offset: 0,
                frames: 0,
                flac: None,
            }),
        })
        .collect();
    // Channels for direct (mono or stereo) samples, by mixer channel.
    let mut direct: HashMap<(usize, u8), u16> = HashMap::new();
    let mut chan = |kit: &mut KitData, bus: usize, side: u8| -> u16 {
        *direct.entry((bus, side)).or_insert_with(|| {
            let (gl, gr, sfx) = match side {
                0 => {
                    let (a, b) = pan_gains(0.0);
                    (a, b, "")
                }
                1 => (1.0, 0.0, " L"),
                _ => (0.0, 1.0, " R"),
            };
            kit.channels.push(KitChannel {
                name: format!("{}{sfx}", crate::params::BUS_NAMES[bus]),
                bus,
                gl,
                gr,
                kind: ChanKind::Direct,
                home: 0,
            });
            (kit.channels.len() - 1) as u16
        })
    };
    let mut rates: HashMap<u32, usize> = HashMap::new();
    for (name, s) in &d.specs {
        let mut smp = Sample {
            name: name.clone(),
            ..Default::default()
        };
        let mut frames = usize::MAX;
        let mut rate = 0;
        match s {
            Spec::Direct { path, piece } => {
                let f = index[path];
                if let Some(h) = headers[f as usize] {
                    let bus = piece_bus(*piece);
                    if h.channels == 1 {
                        smp.chans.push(SampleChan {
                            kit_ch: chan(&mut kit, bus, 0),
                            file: f,
                            file_ch: 0,
                        });
                    } else {
                        for side in 0..2u8 {
                            smp.chans.push(SampleChan {
                                kit_ch: chan(&mut kit, bus, side + 1),
                                file: f,
                                file_ch: side as u16,
                            });
                        }
                    }
                    frames = h.frames;
                    rate = h.rate;
                }
            }
            Spec::Mics(m) => {
                for (p, fch, kch) in m {
                    let f = index[p];
                    if let Some(h) = headers[f as usize] {
                        if (*fch as usize) < h.channels && smp.chans.len() < MAX_CH {
                            smp.chans.push(SampleChan {
                                kit_ch: *kch,
                                file: f,
                                file_ch: *fch,
                            });
                            // The longest file: a shorter one is silent
                            // after its end (`stream::fill`).
                            frames = if frames == usize::MAX {
                                h.frames
                            } else {
                                frames.max(h.frames)
                            };
                            rate = h.rate;
                        }
                    }
                }
            }
        }
        if smp.chans.is_empty() {
            frames = 0;
        }
        smp.frames = if frames == usize::MAX { 0 } else { frames };
        smp.rate = if rate > 0 { rate as f32 } else { kit.rate };
        *rates.entry(rate).or_default() += 1;
        kit.samples.push(smp);
    }
    if let Some((&r, _)) = rates
        .iter()
        .filter(|(r, _)| **r > 0)
        .max_by_key(|(_, n)| **n)
    {
        kit.rate = r as f32;
    }
    // Samples at another rate than the host's are converted on reading.
    for smp in kit.samples.iter_mut() {
        let r = smp.rate.round() as u32;
        if r == host || smp.frames == 0 {
            smp.rate = host as f32;
            continue;
        }
        let rs = match kit.resamplers.iter().find(|(k, _)| *k == r) {
            Some((_, rs)) => rs.clone(),
            None => {
                let rs = Arc::new(crate::resample::Resampler::new(r, host));
                kit.resamplers.push((r, rs.clone()));
                rs
            }
        };
        smp.src_rate = r;
        smp.src_frames = smp.frames;
        smp.frames = rs.out_len(smp.frames);
        smp.rate = host as f32;
    }
    for ins in kit.instruments.iter_mut() {
        for reg in ins.regions.iter_mut() {
            if let Some(smp) = kit.samples.get(reg.sample as usize) {
                if let Some((_, rs)) = kit.resamplers.iter().find(|(k, _)| *k == smp.src_rate) {
                    reg.offset = rs.out_pos(reg.offset);
                }
            }
        }
    }
    kit.max_chans = kit.samples.iter().map(|s| s.chans.len()).max().unwrap_or(0);
    // Stream or not, and how long the heads are.
    let full: usize = kit
        .samples
        .iter()
        .map(|s| s.frames * s.chans.len() * 4)
        .sum();
    kit.full_bytes = full;
    let per_sec: f64 = kit
        .samples
        .iter()
        .map(|s| (s.chans.len() * 4) as f64 * s.rate as f64)
        .sum();
    // 2.0: a NIRU-DS kit streams in Auto from a smaller size, with
    // smaller heads (a pack of several GB is never read whole; only the
    // drums, layers and mic layers the kit plays are read at all).
    let pack = kit.format == crate::pack::FORMAT;
    let stream = match mode {
        Mode::Never => false,
        Mode::Always => true,
        Mode::Auto => full > if pack { PACK_FULL_LIMIT } else { FULL_LIMIT },
    };
    let head_secs = if !stream {
        f64::INFINITY
    } else if mode == Mode::Always {
        0.1
    } else if pack {
        (PACK_HEAD_BUDGET as f64 / per_sec.max(1.0)).clamp(0.1, 0.25)
    } else {
        (HEAD_BUDGET as f64 / per_sec.max(1.0)).clamp(0.1, 0.5)
    };
    for s in kit.samples.iter_mut() {
        let want = if head_secs.is_finite() {
            ((head_secs * s.rate as f64).ceil() as usize).max(crate::stream::CHUNK / 2)
        } else {
            s.frames
        };
        s.head_len = want.min(s.frames);
    }
    kit.streaming = kit.samples.iter().any(|s| s.streamed());
    kit.head_frames = if kit.streaming {
        (head_secs * host as f64) as usize
    } else {
        0
    };
    // FLAC files that stream need their frame index.
    if kit.streaming {
        let mut need = vec![false; kit.files.len()];
        for smp in kit.samples.iter().filter(|s| s.streamed()) {
            for c in &smp.chans {
                if kit.files[c.file as usize].header.flac.is_some() {
                    need[c.file as usize] = true;
                }
            }
        }
        let count = need.iter().filter(|n| **n).count().max(1);
        let mut k = 0;
        for (f, info) in kit.files.iter_mut().enumerate() {
            if !need[f] {
                continue;
            }
            k += 1;
            if k % 16 == 0 && !progress(0.1 + 0.2 * k as f32 / count as f32, "Indexing") {
                return Err("cancelled".into());
            }
            info.index = std::fs::File::open(&info.path)
                .ok()
                .and_then(|fh| crate::flac::index(&fh, &info.header).ok());
        }
    }
    // Read the heads (or everything).
    let total: usize = kit
        .samples
        .iter()
        .map(|s| s.head_len * s.chans.len())
        .sum::<usize>()
        .max(1);
    let mut done = 0usize;
    let mut files = crate::stream::FileCache::default();
    let mut scratch = crate::stream::Scratch::default();
    let mut last = 0.0;
    for k in 0..kit.samples.len() {
        let (head_len, nch) = (kit.samples[k].head_len, kit.samples[k].chans.len());
        let mut head = vec![0.0f32; head_len * nch];
        if head_len > 0 && nch > 0 {
            crate::stream::fill(
                &kit,
                &kit.samples[k],
                0,
                head_len,
                &mut head,
                head_len,
                &mut files,
                &mut scratch,
            );
        }
        done += head_len * nch;
        let frac = 0.1 + 0.88 * done as f32 / total as f32;
        if frac - last > 0.01 || k + 1 == kit.samples.len() {
            last = frac;
            // 1.17 (NIRUDAW's LOADING): how many samples, too.
            if !progress(
                frac,
                &format!("Loading {}/{} samples", k + 1, kit.samples.len()),
            ) {
                return Err("cancelled".into());
            }
        }
        let s = &mut kit.samples[k];
        s.level_db = measure_level(&head, nch, head_len, s.rate);
        s.head = head;
    }
    // 2.0: each kit drum's loudness (its close mic, the hardest layer of
    // its first articulation), and MATCH LEVEL to the drum it replaced.
    if !kit.loudness.is_empty() {
        let n = kit.loudness.len();
        let mut seen = vec![false; n];
        for ins in &kit.instruments {
            let t = ins.trim as usize;
            if t >= n || seen[t] {
                continue;
            }
            seen[t] = true;
            let Some(top) = ins.layers.iter().max_by(|a, b| a.hi.total_cmp(&b.hi)) else {
                continue;
            };
            let mut db = -120.0f32;
            for &r in &top.rr {
                let reg = &ins.regions[r as usize];
                if let Some(s) = kit.samples.get(reg.sample as usize) {
                    db = db.max(close_level(&kit, s) + 20.0 * reg.gain.max(1e-6).log10());
                }
            }
            kit.loudness[t] = db;
        }
        for &(t, want) in &d.match_levels {
            let t = t as usize;
            if t >= n || !seen[t] || kit.loudness[t] <= -119.0 {
                continue;
            }
            let off = (want - kit.loudness[t]).clamp(-24.0, 24.0);
            let g = niruaudio::dsp::db_to_gain(off);
            for ins in kit.instruments.iter_mut().filter(|i| i.trim as usize == t) {
                for r in ins.regions.iter_mut() {
                    r.gain *= g;
                }
            }
            kit.loudness[t] += off;
        }
    }
    // Drop hits that could not be read; build the selection tables.
    for (k, ins) in kit.instruments.iter_mut().enumerate() {
        let ok: Vec<bool> = ins
            .regions
            .iter()
            .map(|r| {
                kit.samples
                    .get(r.sample as usize)
                    .is_some_and(|s| s.frames > 0)
            })
            .collect();
        if d.by_level.contains(&k) {
            let regions: Vec<Region> = ins
                .regions
                .iter()
                .zip(&ok)
                .filter(|(_, o)| **o)
                .map(|(r, _)| *r)
                .collect();
            ins.regions = regions;
            level_layers(ins, &kit.samples);
        } else {
            for l in ins.layers.iter_mut() {
                l.rr.retain(|&r| ok[r as usize]);
            }
            ins.layers.retain(|l| !l.rr.is_empty());
        }
    }
    kit.build_art_map();
    kit.chokes = d
        .chokes
        .iter()
        .map(|&(a, b)| (a as u16, b as u16))
        .collect();
    kit.self_choke = d.self_choke;
    kit.ram_bytes = kit.samples.iter().map(|s| s.head.len() * 4).sum();
    kit.id = next_id();
    progress(1.0, "Loaded");
    Ok(kit)
}

/// Load a kit from a path (a file or a folder).
pub fn load_path(
    path: &Path,
    mode: Mode,
    host_rate: f32,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<KitData, String> {
    let (kind, p) = formats::detect(path).ok_or("no kit found there")?;
    let d = formats::parse(kind, &p)?;
    build(d, mode, host_rate, progress)
}

// ------------------------------------------------------------- mailbox

/// A kit as the audio thread holds it.
pub struct Loaded {
    pub data: Arc<KitData>,
    pub pool: Arc<Pool>,
    /// 2.0: the kit drums' live level, tune, pan and curve.
    pub trims: Arc<Trims>,
}

impl Loaded {
    pub fn new(data: Arc<KitData>) -> Loaded {
        Loaded::with_trims(data, Arc::new(Trims::default()))
    }
    pub fn with_trims(data: Arc<KitData>, trims: Arc<Trims>) -> Loaded {
        let pool = if data.streaming {
            Pool::new(SLOTS, data.max_chans.max(1))
        } else {
            Pool::new(0, 0)
        };
        Loaded {
            data,
            pool: Arc::new(pool),
            trims,
        }
    }
    pub fn ram(&self) -> usize {
        self.data.ram_bytes + self.pool.bytes()
    }
}

struct Swap<T> {
    new: Option<Box<T>>,
    old: Option<Box<T>>,
}

/// One-way delivery to the audio thread (as in NIRUNAM and NIRUSAMPLE):
/// the audio thread swaps with `try_lock` and hands the old one back for
/// the loader to drop.
pub struct Mailbox<T> {
    slot: Mutex<Swap<T>>,
    pending: AtomicBool,
    /// The text-slot generation the loader has finished with (offline
    /// renders wait until it reaches `Shared::strings_gen`).
    pub done_gen: std::sync::atomic::AtomicU64,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Mailbox {
            slot: Mutex::new(Swap {
                new: None,
                old: None,
            }),
            pending: AtomicBool::new(false),
            done_gen: std::sync::atomic::AtomicU64::new(u64::MAX),
        }
    }
}

impl<T> Mailbox<T> {
    pub fn post(&self, v: Box<T>) {
        let (stale, trash) = {
            let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            (s.new.replace(v), s.old.take())
        };
        self.pending.store(true, Ordering::Release);
        drop(stale);
        drop(trash);
    }

    /// Loader: drop what the audio thread handed back.
    pub fn collect(&self) -> Option<Box<T>> {
        self.slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .old
            .take()
    }

    pub fn pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// `take` that waits (a second at most) while the loader holds the
    /// slot or has not collected the last one: offline renders only, so
    /// a delivery is taken in the block it is first seen (1.6.3).
    pub fn take_wait(&self, cur: &mut Option<Box<T>>) -> bool {
        let mut took = false;
        niruaudio::settle::wait_for(std::time::Duration::from_secs(1), || {
            if !self.pending() {
                return true;
            }
            took = self.take(cur);
            took
        });
        took
    }

    /// Audio thread: swap in a delivery, never blocking or freeing.
    pub fn take(&self, cur: &mut Option<Box<T>>) -> bool {
        if !self.pending() {
            return false;
        }
        let Ok(mut s) = self.slot.try_lock() else {
            return false;
        };
        if s.old.is_some() {
            return false;
        }
        match s.new.take() {
            Some(v) => {
                s.old = cur.replace(v);
                self.pending.store(false, Ordering::Release);
                true
            }
            None => {
                self.pending.store(false, Ordering::Release);
                false
            }
        }
    }
}

// ------------------------------------------------------ what the editor sees

/// A summary of the loaded kit for the editor.
#[derive(Clone, Debug, Default)]
pub struct KitInfo {
    pub name: String,
    pub format: String,
    pub path: String,
    /// The kit's recorded rate, and the host rate it is converted to (0
    /// when it plays at its own rate).
    pub rate: f32,
    pub to_rate: f32,
    pub samples: usize,
    pub files: usize,
    pub mics: Vec<(String, usize)>,
    /// Per piece: (instrument names, hits, velocity layers, round robins, mics).
    pub pieces: Vec<PieceInfo>,
    pub instruments: Vec<(String, Option<u8>)>,
    pub ram: usize,
    pub full: usize,
    pub streaming: bool,
    pub head_ms: f32,
    pub warnings: Vec<String>,
    pub error: String,
    /// The kit's own note map (for the MAPPING view).
    pub key_map: Vec<(u8, String)>,
    /// Which articulations the kit has (directly).
    pub arts: Vec<bool>,
    pub room_mics: bool,
    /// 2.0: a NIRU-DS kit: its drums (the spec it was loaded from), each
    /// drum's loudness after MATCH LEVEL, and the drums that did not load
    /// (their pack is not on this computer).
    pub spec: Option<crate::pack::KitSpec>,
    pub loudness: Vec<f32>,
    pub missing: String,
    /// The mixer channels the kit plays into (aux output indices).
    pub outputs: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct PieceInfo {
    pub names: Vec<String>,
    pub hits: usize,
    pub layers: usize,
    pub rr: usize,
    pub mics: usize,
    pub seconds: f32,
}

impl KitInfo {
    pub fn of(k: &KitData, ram: usize) -> KitInfo {
        let mut pieces = vec![PieceInfo::default(); crate::params::PIECES];
        for ins in &k.instruments {
            let p = &mut pieces[ins.piece];
            if p.names.len() < 6 {
                p.names.push(ins.name.clone());
            }
            p.hits += ins.regions.len();
            p.layers = p.layers.max(match ins.select {
                Select::Level => ins.layers.len(),
                Select::Ranged => ins.layers.len(),
            });
            p.rr = p.rr.max(ins.round_robins());
            for r in &ins.regions {
                if let Some(s) = k.samples.get(r.sample as usize) {
                    p.mics = p.mics.max(s.chans.len());
                    p.seconds = p.seconds.max(s.frames as f32 / s.rate.max(1.0));
                }
            }
        }
        let play = k.samples.first().map(|s| s.rate).unwrap_or(k.rate);
        KitInfo {
            name: k.name.clone(),
            format: k.format.to_string(),
            path: k.path.clone(),
            rate: k.rate,
            to_rate: if k.resamplers.is_empty() { 0.0 } else { play },
            samples: k.samples.len(),
            files: k.files.len(),
            mics: k.channels.iter().map(|c| (c.name.clone(), c.bus)).collect(),
            pieces,
            instruments: k
                .instruments
                .iter()
                .map(|i| (i.name.clone(), i.art))
                .collect(),
            ram,
            full: k.full_bytes,
            streaming: k.streaming,
            head_ms: k.head_frames as f32 * 1000.0 / play.max(1.0),
            warnings: k.warnings.clone(),
            error: String::new(),
            key_map: (0..128u8)
                .filter(|&n| k.key_map[n as usize] != NONE)
                .map(|n| {
                    (
                        n,
                        k.instruments[k.key_map[n as usize] as usize].name.clone(),
                    )
                })
                .collect(),
            arts: (0..ART_COUNT).map(|a| k.art_map[a] != NONE).collect(),
            room_mics: k.channels.iter().any(|c| c.kind == ChanKind::Room),
            spec: None,
            loudness: k.loudness.clone(),
            missing: String::new(),
            outputs: outputs_of(k),
        }
    }
}

/// The mixer channels a kit plays into, in order (aux output indices:
/// 0 is Kick, the plugin's second output). The synthetic room counts for
/// kits that have it.
pub fn outputs_of(k: &KitData) -> Vec<usize> {
    let mut used = [false; crate::params::BUSES];
    for ins in &k.instruments {
        for r in &ins.regions {
            if let Some(s) = k.samples.get(r.sample as usize) {
                for c in &s.chans {
                    if let Some(ch) = k.channels.get(c.kit_ch as usize) {
                        if let Some(u) = used.get_mut(ch.bus) {
                            *u = true;
                        }
                    }
                }
            }
        }
    }
    if !k.no_synth_room
        && !k.channels.iter().any(|c| c.kind == ChanKind::Room)
        && !k.instruments.is_empty()
    {
        used[B_ROOM] = true;
    }
    (0..used.len()).filter(|&b| used[b]).collect()
}

/// `outputs_used`: "0,2,12".
pub fn outputs_text(v: &[usize]) -> String {
    v.iter()
        .map(|b| b.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

type Registry = Mutex<Vec<(usize, Arc<Mutex<KitInfo>>)>>;
static INFOS: Registry = Mutex::new(Vec::new());

fn key_of(shared: &Shared) -> usize {
    shared as *const Shared as usize
}

/// The kit summary of the instance that owns `shared`.
pub fn info(shared: &Shared) -> Option<Arc<Mutex<KitInfo>>> {
    let k = key_of(shared);
    INFOS
        .lock()
        .ok()?
        .iter()
        .find(|(a, _)| *a == k)
        .map(|(_, i)| i.clone())
}

pub fn register(shared: &Shared, info: Arc<Mutex<KitInfo>>) {
    if let Ok(mut v) = INFOS.lock() {
        let k = key_of(shared);
        v.retain(|(a, _)| *a != k);
        v.push((k, info));
    }
}

pub fn unregister(shared: &Shared) {
    if let Ok(mut v) = INFOS.lock() {
        let k = key_of(shared);
        v.retain(|(a, _)| *a != k);
    }
}

// ------------------------------------------------------------ the thread

pub struct Loader {
    pub quit: Arc<AtomicBool>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

/// Scope slots the loader writes (see `lib.rs`).
pub struct Slots {
    pub state: usize,
    pub progress: usize,
    pub gen: usize,
    /// The host's sample rate (kits are converted to it).
    pub rate: f32,
}

fn short(e: &str) -> String {
    let e = e.trim();
    if e.chars().count() > 34 {
        let s: String = e.chars().take(33).collect();
        format!("{s}.")
    } else {
        e.to_string()
    }
}

fn bump(shared: &Shared, slot: usize) {
    let g = &shared.scope[slot];
    g.set((g.get() + 1.0) % 1.0e6);
}

/// Start the loader thread: it watches text slot 0 (the kit path) and
/// the streaming mode, loads, and posts kits.
pub fn spawn(
    shared: Arc<Shared>,
    mail: Arc<Mailbox<Loaded>>,
    streamer: Arc<Streamer>,
    info: Arc<Mutex<KitInfo>>,
    slots: Slots,
) -> Loader {
    let quit = Arc::new(AtomicBool::new(false));
    let q = quit.clone();
    // The first pass (the project's kit) counts as loading from the start,
    // so a host never sees the instance ready before its loader looked.
    shared.watch_loading();
    let run = move || {
        let mut seen = u64::MAX;
        let mut loaded = String::new();
        let mut mode = Mode::from_param(shared.get(STREAM));
        let mut packs = crate::pack::Packs::default();
        let mut picked = String::new();
        let mut trims: Arc<Trims> = Arc::new(Trims::default());
        while !q.load(Ordering::Acquire) {
            let g = shared.strings_gen.load(Ordering::Acquire);
            let m = Mode::from_param(shared.get(STREAM));
            let changed_mode = m != mode;
            if g != seen || changed_mode {
                seen = g;
                mode = m;
                let path = shared.string(S_KIT);
                let kitmap = shared.string(S_KITMAP);
                let character = shared.string(S_CHARACTER);
                let spec_text = shared.string(S_KITSPEC);
                // A pack chosen again (or synced) is read again.
                let pick = format!("{path}\n{kitmap}\n{character}");
                if pick != picked {
                    picked = pick;
                    packs = crate::pack::Packs::default();
                }
                if !spec_text.is_empty() || !kitmap.is_empty() {
                    // 2.0: a NIRU-DS kit.
                    let spec = if spec_text.is_empty() {
                        crate::pack::spec_from_slots(&mut packs, &path, &kitmap, &character)
                    } else {
                        Ok(crate::pack::KitSpec::parse(&spec_text))
                    };
                    match spec {
                        Ok(spec) => {
                            let key = format!("{mode:?}\n{}", spec.load_key());
                            if key == loaded && !changed_mode {
                                if let Ok(mut i) = info.lock() {
                                    let mut spec = spec;
                                    if let Some(cur) = &i.spec {
                                        spec.fill_mics(cur);
                                    }
                                    set_trims(&trims, &spec);
                                    i.spec = Some(spec);
                                }
                            } else {
                                loaded = key;
                                if let Some(t) = load_spec(
                                    &shared, &spec, mode, &mut packs, &mail, &streamer, &info,
                                    &slots, &q,
                                ) {
                                    trims = t;
                                }
                            }
                        }
                        Err(e) => {
                            loaded.clear();
                            fail(&shared, &info, &slots, &e);
                        }
                    }
                } else if path != loaded || (changed_mode && !path.is_empty()) {
                    loaded = path.clone();
                    load_into(&shared, &path, mode, &mail, &streamer, &info, &slots, &q);
                }
                mail.done_gen.store(g, Ordering::Release);
                shared.settle_loading(g);
            }
            if let Some(old) = mail.collect() {
                drop(old);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    if std::thread::Builder::new()
        .name("nirudrums-loader".into())
        .spawn(run)
        .is_err()
    {
        quit.store(true, Ordering::Release);
    }
    Loader { quit }
}

/// Text slots (see `lib.rs::STRINGS`).
pub const S_KIT: usize = 0;
pub const S_KITMAP: usize = 1;
pub const S_CHARACTER: usize = 2;
pub const S_OUTPUTS: usize = 3;
pub const S_KITSPEC: usize = 4;
/// 2.0.1: the kit view's choices (`match=off`); the loader ignores it.
pub const S_KITPREFS: usize = 5;

fn set_trims(t: &Trims, spec: &crate::pack::KitSpec) {
    for i in 0..MAX_TRIMS {
        for (f, v) in spec.trims_of(i).iter().enumerate() {
            t.set(i, f, *v);
        }
    }
}

fn fail(shared: &Shared, info: &Mutex<KitInfo>, slots: &Slots, e: &str) {
    shared.end_loading(Some(e));
    shared.scope[slots.state].set(3.0);
    bump(shared, slots.gen);
    let mut i = info.lock().unwrap_or_else(|e| e.into_inner());
    i.error = e.to_string();
    shared.set_status(&short(e));
}

/// Load a NIRU-DS kit (2.0); returns its trims table.
#[allow(clippy::too_many_arguments)]
fn load_spec(
    shared: &Arc<Shared>,
    spec: &crate::pack::KitSpec,
    mode: Mode,
    packs: &mut crate::pack::Packs,
    mail: &Mailbox<Loaded>,
    streamer: &Streamer,
    info: &Mutex<KitInfo>,
    slots: &Slots,
    quit: &AtomicBool,
) -> Option<Arc<Trims>> {
    let sc = &shared.scope;
    sc[slots.state].set(1.0);
    sc[slots.progress].set(0.0);
    bump(shared, slots.gen);
    shared.set_status(&format!("Loading {}", short(&spec.name)));
    let load_name = spec.name.clone();
    shared.set_loading(&short(&load_name), 0.0);
    let gen0 = shared.strings_gen.load(Ordering::Acquire);
    let (d, made) = match crate::pack::desc(spec, packs, None) {
        Ok(x) => x,
        Err(e) => {
            fail(shared, info, slots, &e);
            return None;
        }
    };
    let mut last_pct = -1;
    let mut progress = |f: f32, phase: &str| -> bool {
        sc[slots.progress].set(f);
        shared.set_loading(&format!("{}: {phase}", short(&load_name)), f);
        let pct = (f * 100.0) as i32;
        if pct / 10 != last_pct / 10 && pct < 100 {
            last_pct = pct;
            shared.set_status(&format!("{phase} {pct} %"));
            bump(shared, slots.gen);
        }
        // A change of the drums' trims only does not stop a load.
        !quit.load(Ordering::Acquire) && {
            let g = shared.strings_gen.load(Ordering::Acquire);
            g == gen0 || {
                let t = shared.string(S_KITSPEC);
                !t.is_empty() && crate::pack::KitSpec::parse(&t).load_key() == spec.load_key()
            }
        }
    };
    match build(d, mode, slots.rate, &mut progress) {
        Ok(mut k) => {
            let missing = crate::pack::missing_text(&made);
            if !missing.is_empty() {
                k.warnings.insert(0, missing.clone());
            }
            let k = Arc::new(k);
            let spec = &made.spec;
            let trims = Arc::new(Trims::default());
            set_trims(&trims, spec);
            let l = Loaded::with_trims(k.clone(), trims.clone());
            if k.streaming {
                streamer.register(k.clone(), l.pool.clone());
            }
            let ram = l.ram();
            let mut ki = KitInfo::of(&k, ram);
            ki.spec = Some(spec.clone());
            ki.missing = missing.clone();
            let outs = outputs_text(&ki.outputs);
            *info.lock().unwrap_or_else(|e| e.into_inner()) = ki;
            mail.post(Box::new(l));
            sc[slots.state].set(2.0);
            sc[slots.progress].set(1.0);
            shared.set_string(S_OUTPUTS, &outs);
            bump(shared, slots.gen);
            shared.set_status(&if missing.is_empty() {
                format!(
                    "{} loaded, {} MB{}",
                    short(&k.name),
                    (ram + (1 << 19)) >> 20,
                    if k.streaming { " (streaming)" } else { "" }
                )
            } else {
                format!(
                    "{} loaded, {} drums missing",
                    short(&k.name),
                    made.missing.len()
                )
            });
            Some(trims)
        }
        Err(e) if e == "cancelled" => None,
        Err(e) => {
            fail(shared, info, slots, &e);
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn load_into(
    shared: &Arc<Shared>,
    path: &str,
    mode: Mode,
    mail: &Mailbox<Loaded>,
    streamer: &Streamer,
    info: &Mutex<KitInfo>,
    slots: &Slots,
    quit: &AtomicBool,
) {
    let sc = &shared.scope;
    if path.is_empty() {
        let k = crate::builtin::kit_at(slots.rate);
        let l = Loaded::new(k.clone());
        let ki = KitInfo::of(&k, l.ram());
        let outs = outputs_text(&ki.outputs);
        *info.lock().unwrap_or_else(|e| e.into_inner()) = ki;
        mail.post(Box::new(l));
        shared.set_string(S_OUTPUTS, &outs);
        sc[slots.state].set(2.0);
        sc[slots.progress].set(1.0);
        bump(shared, slots.gen);
        return;
    }
    sc[slots.state].set(1.0);
    sc[slots.progress].set(0.0);
    bump(shared, slots.gen);
    let name = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    shared.set_status(&format!("Loading {}", short(&name)));
    let load_name = name.clone();
    shared.set_loading(&short(&load_name), 0.0);
    let gen0 = shared.strings_gen.load(Ordering::Acquire);
    let mut last_pct = -1;
    let mut progress = |f: f32, phase: &str| -> bool {
        sc[slots.progress].set(f);
        shared.set_loading(&format!("{}: {phase}", short(&load_name)), f);
        let pct = (f * 100.0) as i32;
        if pct / 10 != last_pct / 10 && pct < 100 {
            last_pct = pct;
            shared.set_status(&format!("{phase} {pct} %"));
            bump(shared, slots.gen);
        }
        !quit.load(Ordering::Acquire) && shared.strings_gen.load(Ordering::Acquire) == gen0
    };
    match load_path(Path::new(path), mode, slots.rate, &mut progress) {
        Ok(k) => {
            let k = Arc::new(k);
            let l = Loaded::new(k.clone());
            if k.streaming {
                streamer.register(k.clone(), l.pool.clone());
            }
            let ram = l.ram();
            let ki = KitInfo::of(&k, ram);
            let outs = outputs_text(&ki.outputs);
            *info.lock().unwrap_or_else(|e| e.into_inner()) = ki;
            mail.post(Box::new(l));
            shared.set_string(S_OUTPUTS, &outs);
            sc[slots.state].set(2.0);
            sc[slots.progress].set(1.0);
            bump(shared, slots.gen);
            shared.set_status(&format!(
                "{} loaded, {} MB{}",
                short(&k.name),
                (ram + (1 << 19)) >> 20,
                if k.streaming { " (streaming)" } else { "" }
            ));
        }
        Err(e) if e == "cancelled" => {}
        Err(e) => {
            shared.end_loading(Some(&e));
            sc[slots.state].set(3.0);
            bump(shared, slots.gen);
            let mut i = info.lock().unwrap_or_else(|e| e.into_inner());
            i.error = e.clone();
            shared.set_status(&short(&e));
        }
    }
}

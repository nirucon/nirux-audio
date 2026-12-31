//! A loaded instrument: its samples at the host rate (heads in RAM, the
//! rest streamed when the pack is big), its zones, and for every
//! articulation which zones each key can play. Built on the loader
//! thread from a `PackDesc`; immutable afterwards and shared with the
//! audio thread and the streamer. Choosing the zones of a note
//! (`select`) runs on the audio thread and does not allocate.
use super::autoloop;
use super::pack::{LoopMode, PackDesc, SustainMode, ZoneLoop};
use niruaudio::stream::resample::Resampler;
use niruaudio::stream::{self, wav, FileCache, FileInfo, Scratch, Source, CHUNK};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

/// Articulations one can choose (the Articulation parameter's choices).
pub const MAX_CHOICES: usize = 16;
/// Articulations played together (mod wheel layers).
pub const MAX_XF: usize = 4;
/// Zones one note plays at most (layers of every articulation it plays).
pub const MAX_LAYERS: usize = 4;
/// Notes that can stream at once (more play their head and fade).
pub const SLOTS: usize = 64;
/// Packs up to this size (as 32-bit floats at the host rate) load whole.
pub const FULL_LIMIT: usize = 512 << 20;
/// The RAM the heads of a streamed pack may take (looped samples keep
/// everything up to their loop end on top of it).
pub const HEAD_BUDGET: usize = 256 << 20;

/// Whether to stream (tests force it either way).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamMode {
    Auto,
    Always,
    Never,
}

/// A sample's sustain loop now: none, found automatically, the file's,
/// set by hand, or turned off.
pub const L_NONE: u8 = 0;
pub const L_AUTO: u8 = 1;
pub const L_FILE: u8 = 2;
pub const L_USER: u8 = 3;
pub const L_OFF: u8 = 4;

/// The loop a sample's Held zones play (frames at the host rate), set by
/// the loader and the editor, read by the audio thread.
#[derive(Debug, Default)]
pub struct LoopCell {
    pub kind: AtomicU8,
    l0: AtomicU64,
    l1: AtomicU64,
    xf: AtomicU64,
}

impl LoopCell {
    pub fn set(&self, kind: u8, l: (f64, f64, f64)) {
        self.l0.store(l.0.to_bits(), Ordering::Relaxed);
        self.l1.store(l.1.to_bits(), Ordering::Relaxed);
        self.xf.store(l.2.to_bits(), Ordering::Relaxed);
        self.kind.store(kind, Ordering::Release);
    }
    /// The loop when one plays (kind auto, file or user).
    #[inline]
    pub fn get(&self) -> Option<(f64, f64, f64)> {
        match self.kind.load(Ordering::Acquire) {
            L_AUTO | L_FILE | L_USER => Some((
                f64::from_bits(self.l0.load(Ordering::Relaxed)),
                f64::from_bits(self.l1.load(Ordering::Relaxed)),
                f64::from_bits(self.xf.load(Ordering::Relaxed)),
            )),
            _ => None,
        }
    }
    /// The points even when the loop is off (for the editor).
    pub fn points(&self) -> (f64, f64, f64) {
        (
            f64::from_bits(self.l0.load(Ordering::Relaxed)),
            f64::from_bits(self.l1.load(Ordering::Relaxed)),
            f64::from_bits(self.xf.load(Ordering::Relaxed)),
        )
    }
}

/// One sample file at the host rate.
#[derive(Debug, Default)]
pub struct Smp {
    pub file: u32,
    /// 1 or 2.
    pub chans: usize,
    /// All frames at the host rate.
    pub frames: usize,
    /// Frames in RAM (from the start).
    pub head_len: usize,
    /// Planar: `chans` blocks of `head_len` frames.
    pub head: Vec<f32>,
    /// The file's rate when it is converted (0: it is at the host rate).
    pub src_rate: u32,
    /// Its path in the pack (the key of its loop in the project).
    pub rel: String,
    /// The loop its Held zones play now, and the ones it can go back to.
    pub cell: LoopCell,
    pub auto: Option<(f64, f64, f64)>,
    pub file_loop: Option<(f64, f64, f64)>,
    /// Where it starts falling for good (frames), and whether it ends loud.
    pub decay: f64,
    pub end_loud: bool,
    /// Peaks for the editor's loop view (256 of them, 0..255).
    pub peaks: Vec<u8>,
}

impl Smp {
    pub fn streamed(&self) -> bool {
        self.head_len < self.frames
    }
}

/// A zone ready to play (positions in frames at the host rate).
#[derive(Clone, Copy, Debug)]
pub struct Zone {
    pub sample: u32,
    pub lokey: u8,
    pub hikey: u8,
    pub lovel: u8,
    pub hivel: u8,
    pub seq_len: u8,
    pub seq_pos: u8,
    pub center: f32,
    pub keytrack: f32,
    pub gain: f32,
    /// None, OneShot, Continuous or Sustain (the last two only with a loop).
    pub looping: ZoneLoop,
    pub l0: f64,
    pub l1: f64,
    pub xf: f64,
    pub offset: f64,
    pub group: u32,
    pub off_by: u32,
}

impl Zone {
    pub fn loops(&self) -> bool {
        matches!(self.looping, ZoneLoop::Continuous | ZoneLoop::Sustain)
    }
}

/// One articulation: the zones each key can play.
#[derive(Debug)]
pub struct Art {
    pub name: String,
    /// (first, count) in `list` for every key.
    pub keys: [(u32, u16); 128],
    pub list: Vec<u32>,
    /// Keys with a sample of their own (for the display).
    pub sampled: [bool; 128],
    /// Velocity layers and round robins at most on one key.
    pub layers: usize,
    pub takes: usize,
}

/// What the Articulation parameter chooses: one articulation, or the mod
/// wheel set of pack.toml.
#[derive(Clone, Debug)]
pub struct Choice {
    pub name: String,
    pub arts: Vec<u16>,
}

static IDS: AtomicU32 = AtomicU32::new(1);

#[derive(Debug, Default)]
pub struct Inst {
    pub id: u32,
    pub name: String,
    pub source: String,
    pub description: String,
    pub format: &'static str,
    pub dir: PathBuf,
    pub files: Vec<FileInfo>,
    pub samples: Vec<Smp>,
    pub zones: Vec<Zone>,
    pub arts: Vec<Art>,
    pub choices: Vec<Choice>,
    /// The mod wheel crossfade over the articulations in folder order
    /// (Wheel X-Fade on, for packs whose pack.toml names none).
    pub wheel_all: Vec<u16>,
    /// pack.toml names a mod wheel set (choice 0).
    pub has_modwheel: bool,
    pub resamplers: Vec<(u32, Arc<Resampler>)>,
    pub streaming: bool,
    /// The widest sample (1 or 2).
    pub chans: usize,
    pub ram_bytes: usize,
    pub full_bytes: usize,
    pub warnings: Vec<String>,
    pub release_ms: Option<f32>,
    pub glide_ms: f32,
    pub mono: bool,
    pub sustain: SustainMode,
    pub rate: f32,
    /// A drum piece (`drumpack`): its articulations by key, CC4's ladder.
    pub drum: Option<Drum>,
}

/// No articulation on this key (`Drum::key_art`).
pub const NO_ART: u8 = u8::MAX;

/// What a drum piece plays besides its zones (all in zone 0's
/// articulation, `arts[0]`).
#[derive(Debug)]
pub struct Drum {
    pub desc: super::drumpack::DrumDesc,
    /// The articulation (index into `desc.arts`) each key plays.
    pub key_art: [u8; 128],
    /// CC4 openness: (openness, key) of the articulations that have one,
    /// most closed first.
    pub ladder: Vec<(f32, u8)>,
    /// Per articulation: it rings (a closing hi-hat chokes it).
    pub rings: Vec<bool>,
}

impl Drum {
    pub fn new(desc: super::drumpack::DrumDesc) -> Drum {
        let mut key_art = [NO_ART; 128];
        let mut ladder = Vec::new();
        for (ai, (_, keys, open, _)) in desc.arts.iter().enumerate() {
            if keys.is_empty() {
                for k in key_art.iter_mut().filter(|k| **k == NO_ART) {
                    *k = ai as u8;
                }
            }
            for &k in keys {
                key_art[(k & 127) as usize] = ai as u8;
            }
            if let (Some(o), Some(&k)) = (open, keys.first()) {
                ladder.push((*o, k));
            }
        }
        ladder.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rings = desc
            .arts
            .iter()
            .map(|a| a.3 == super::drumpack::HatRole::Rings)
            .collect();
        Drum {
            desc,
            key_art,
            ladder,
            rings,
        }
    }

    /// The key whose articulation is nearest to `open` (0 closed, 1 open)
    /// on the CC4 ladder.
    pub fn key_for_open(&self, open: f32) -> Option<u8> {
        self.ladder
            .iter()
            .min_by(|a, b| (a.0 - open).abs().total_cmp(&(b.0 - open).abs()))
            .map(|x| x.1)
    }
}

impl Inst {
    /// The loop a sample's Held zones may have at most (its head).
    fn clamp_loop(&self, si: usize, l: (f64, f64, f64)) -> (f64, f64, f64) {
        let s = &self.samples[si];
        let top = (s.head_len as f64 - 4.0).max(0.0);
        let min = (0.05 * self.rate as f64).max(64.0);
        let l1 = l.1.clamp(min, top.max(min));
        let l0 = l.0.clamp(0.0, (l1 - min).max(0.0));
        let xf = l.2.clamp(0.0, (0.5 * (l1 - l0)).min(l0));
        (l0, l1, xf)
    }

    /// Set a sample's loop by hand (frames at the host rate).
    pub fn set_user_loop(&self, si: usize, l: (f64, f64, f64)) {
        if si < self.samples.len() {
            let l = self.clamp_loop(si, l);
            self.samples[si].cell.set(L_USER, l);
        }
    }

    /// Back to what the pack gives: the file's loop, else the automatic.
    pub fn reset_loop(&self, si: usize) {
        let Some(s) = self.samples.get(si) else {
            return;
        };
        match (s.file_loop, s.auto) {
            (Some(l), _) => s.cell.set(L_FILE, l),
            (None, Some(l)) => s.cell.set(L_AUTO, l),
            _ => s.cell.set(L_NONE, (0.0, 0.0, 0.0)),
        }
    }

    pub fn loop_off(&self, si: usize) {
        if let Some(s) = self.samples.get(si) {
            let p = s.cell.points();
            s.cell.set(L_OFF, p);
        }
    }

    /// The project's loop settings (the `loops` text slot): a line per
    /// changed sample, `path<TAB>off` or `path<TAB>start<TAB>end<TAB>xfade`
    /// in seconds. Samples not named go back to the pack's loops.
    pub fn apply_loops(&self, text: &str) {
        for si in 0..self.samples.len() {
            self.reset_loop(si);
        }
        let r = self.rate as f64;
        for line in text.lines() {
            let w: Vec<&str> = line.split('\t').collect();
            let Some(si) = self.samples.iter().position(|s| s.rel == w[0]) else {
                continue;
            };
            match w.as_slice() {
                [_, "off"] => self.loop_off(si),
                [_, a, b, x] => {
                    if let (Ok(a), Ok(b), Ok(x)) =
                        (a.parse::<f64>(), b.parse::<f64>(), x.parse::<f64>())
                    {
                        self.set_user_loop(si, (a * r, b * r, x * r));
                    }
                }
                _ => {}
            }
        }
    }

    /// The `loops` text for the samples set by hand or turned off.
    pub fn loops_text(&self) -> String {
        let r = self.rate as f64;
        let mut out = String::new();
        for s in &self.samples {
            match s.cell.kind.load(Ordering::Acquire) {
                L_OFF => out.push_str(&format!("{}\toff\n", s.rel)),
                L_USER => {
                    let (a, b, x) = s.cell.points();
                    out.push_str(&format!(
                        "{}\t{:.6}\t{:.6}\t{:.6}\n",
                        s.rel,
                        a / r,
                        b / r,
                        x / r
                    ));
                }
                _ => {}
            }
        }
        out
    }

    fn resampler(&self, rate: u32) -> Option<&Resampler> {
        if rate == 0 {
            return None;
        }
        self.resamplers
            .iter()
            .find(|(r, _)| *r == rate)
            .map(|(_, r)| &**r)
    }

    /// The articulations a note plays: the chosen one (`choice`), or with
    /// `wheel` every articulation crossfaded (when pack.toml names no
    /// set of its own).
    pub fn playing(&self, choice: usize, wheel: bool) -> &[u16] {
        if wheel && !self.has_modwheel && self.wheel_all.len() >= 2 {
            return &self.wheel_all;
        }
        match self
            .choices
            .get(choice.min(self.choices.len().saturating_sub(1)))
        {
            Some(c) => &c.arts,
            None => &[],
        }
    }

    /// The zones `key` at velocity `vel` (1..127) plays in articulation
    /// `art`, round robin turn `turn`, into `out`; returns how many. The
    /// velocity layer is the one whose range holds `vel` (else the
    /// nearest); of round robin zones the one whose position is the turn.
    pub fn select(&self, art: usize, key: u8, vel: u8, turn: u32, out: &mut [u32]) -> usize {
        let Some(a) = self.arts.get(art) else {
            return 0;
        };
        let (first, count) = a.keys[(key & 127) as usize];
        let list = &a.list[first as usize..first as usize + count as usize];
        let dist = |z: &Zone| -> u32 {
            if vel < z.lovel {
                (z.lovel - vel) as u32
            } else if vel > z.hivel {
                (vel - z.hivel) as u32
            } else {
                0
            }
        };
        let Some(best) = list.iter().map(|&z| dist(&self.zones[z as usize])).min() else {
            return 0;
        };
        let mut n = 0;
        for &zi in list {
            let z = &self.zones[zi as usize];
            if dist(z) != best {
                continue;
            }
            if z.seq_len > 1 && (turn % z.seq_len as u32) + 1 != z.seq_pos as u32 {
                continue;
            }
            if n < out.len() {
                out[n] = zi;
                n += 1;
            }
        }
        n
    }
}

impl Inst {
    /// Drum pieces: the velocity layer `key` plays at `vel` (1..127, the
    /// nearest when none holds it): (lovel, hivel, round robins).
    pub fn drum_layer(&self, key: u8, vel: u8) -> Option<(u8, u8, u8)> {
        let a = self.arts.first()?;
        let (first, count) = a.keys[(key & 127) as usize];
        let list = &a.list[first as usize..first as usize + count as usize];
        let mut best: Option<(u32, u8, u8, u8)> = None;
        for &zi in list {
            let z = &self.zones[zi as usize];
            let d = if vel < z.lovel {
                (z.lovel - vel) as u32
            } else if vel > z.hivel {
                (vel - z.hivel) as u32
            } else {
                0
            };
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, z.lovel, z.hivel, z.seq_len));
            }
        }
        best.map(|b| (b.1, b.2, b.3))
    }

    /// Drum pieces: the zones `key` plays at velocity `vel` (1..127, may be
    /// fractional) with their gains, into `out`: the layer that holds it,
    /// and within `xf` velocity steps of a layer boundary also the layer
    /// on the other side (equal power over the `xf` steps around the
    /// boundary). Round robin `turn` of each layer. Does not allocate.
    pub fn select_drum(
        &self,
        key: u8,
        vel: f32,
        xf: f32,
        turn: u32,
        out: &mut [(u32, f32)],
    ) -> usize {
        let Some(a) = self.arts.first() else {
            return 0;
        };
        let v8 = vel.round().clamp(1.0, 127.0) as u8;
        let Some((lo, hi, _)) = self.drum_layer(key, v8) else {
            return 0;
        };
        let (first, count) = a.keys[(key & 127) as usize];
        let list = &a.list[first as usize..first as usize + count as usize];
        // The neighbour across the nearer boundary, and the two weights.
        let mut other: Option<(u8, u8, f32)> = None;
        let mut mine = 1.0f32;
        if xf > 0.0 {
            let up = hi as f32 + 0.5;
            let down = lo as f32 - 0.5;
            let find = |want_lo: Option<u8>, want_hi: Option<u8>| {
                list.iter().map(|&z| &self.zones[z as usize]).find(|z| {
                    want_lo.is_none_or(|l| z.lovel == l) && want_hi.is_none_or(|h| z.hivel == h)
                })
            };
            let half = 0.5 * xf;
            if vel > up - half && hi < 127 {
                if let Some(z) = find(Some(hi + 1), None) {
                    // u: 0 at the start of the fade, 0.5 at the boundary.
                    let u = ((vel - (up - half)) / xf).clamp(0.0, 1.0);
                    let th = u * std::f32::consts::FRAC_PI_2;
                    mine = th.cos();
                    other = Some((z.lovel, z.hivel, th.sin()));
                }
            } else if vel < down + half && lo > 1 {
                if let Some(z) = find(None, Some(lo - 1)) {
                    let u = (((down + half) - vel) / xf).clamp(0.0, 1.0);
                    let th = u * std::f32::consts::FRAC_PI_2;
                    mine = th.cos();
                    other = Some((z.lovel, z.hivel, th.sin()));
                }
            }
        }
        let mut n = 0;
        let mut emit = |lo: u8, hi: u8, g: f32, n: &mut usize| {
            if g < 1e-4 {
                return;
            }
            for &zi in list {
                let z = &self.zones[zi as usize];
                if z.lovel != lo || z.hivel != hi {
                    continue;
                }
                if z.seq_len > 1 && (turn % z.seq_len as u32) + 1 != z.seq_pos as u32 {
                    continue;
                }
                if *n < out.len() {
                    out[*n] = (zi, g);
                    *n += 1;
                }
            }
        };
        emit(lo, hi, mine, &mut n);
        if let Some((l, h, g)) = other {
            emit(l, h, g, &mut n);
        }
        n
    }
}

impl Source for Inst {
    fn id(&self) -> u32 {
        self.id
    }

    fn extent(&self, sample: usize) -> Option<(usize, usize)> {
        self.samples.get(sample).map(|s| (s.head_len, s.frames))
    }

    fn fill(
        &self,
        sample: usize,
        start: usize,
        count: usize,
        buf: &mut [f32],
        stride: usize,
        files: &mut FileCache,
        scratch: &mut Scratch,
    ) {
        let Some(s) = self.samples.get(sample) else {
            return;
        };
        let Some(info) = self.files.get(s.file as usize) else {
            return;
        };
        let wanted: &[usize] = if s.chans > 1 { &[0, 1] } else { &[0] };
        let rs = self.resampler(s.src_rate);
        if let Some(f) = files.get(self.id, s.file, &info.path) {
            stream::fill_file(info, f, rs, wanted, start, count, buf, stride, scratch);
        }
    }
}

/// Build an instrument from a pack description at `host` Hz.
/// `progress(fraction, phase)` returns false to give up.
pub fn build(
    d: PackDesc,
    host_rate: f32,
    mode: StreamMode,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Inst, String> {
    let host = host_rate.round().max(8000.0) as u32;
    let drum = d.drum.clone();
    let mut inst = Inst {
        id: IDS.fetch_add(1, Ordering::Relaxed),
        name: d.name.clone(),
        source: d.toml.source.clone(),
        description: d.toml.description.clone(),
        format: d.format,
        dir: d.dir.clone(),
        release_ms: d.toml.release_ms,
        glide_ms: d.toml.glide_ms,
        mono: d.toml.mono,
        sustain: d.toml.sustain,
        rate: host as f32,
        warnings: d.warnings.clone(),
        ..Default::default()
    };
    // Unique files and their headers.
    let mut order: Vec<PathBuf> = Vec::new();
    let mut index = std::collections::HashMap::new();
    for z in d.arts.iter().flat_map(|a| a.zones.iter()) {
        if !index.contains_key(&z.path) {
            index.insert(z.path.clone(), order.len());
            order.push(z.path.clone());
        }
    }
    let mut headers: Vec<Option<wav::Header>> = Vec::with_capacity(order.len());
    let mut bad = 0;
    for (k, p) in order.iter().enumerate() {
        if k % 32 == 0 && !progress(0.1 * k as f32 / order.len().max(1) as f32, "Reading") {
            return Err("cancelled".into());
        }
        match stream::header_counted(p) {
            Ok(h) => headers.push(Some(h)),
            Err(_) => {
                bad += 1;
                headers.push(None);
            }
        }
    }
    if bad > 0 {
        inst.warnings
            .push(format!("{bad} files missing or not WAV or FLAC"));
    }
    // A sample per readable file, at the host rate.
    let mut sample_of: Vec<Option<u32>> = vec![None; order.len()];
    for (k, (p, h)) in order.iter().zip(&headers).enumerate() {
        let Some(h) = h else { continue };
        let file = inst.files.len() as u32;
        inst.files.push(FileInfo {
            path: p.clone(),
            header: *h,
            index: None,
        });
        let mut s = Smp {
            file,
            chans: h.channels.clamp(1, 2),
            frames: h.frames,
            rel: p
                .strip_prefix(&d.dir)
                .unwrap_or(p)
                .to_string_lossy()
                .into_owned(),
            ..Default::default()
        };
        if h.rate != host {
            let rs = match inst.resamplers.iter().find(|(r, _)| *r == h.rate) {
                Some((_, rs)) => rs.clone(),
                None => {
                    let rs = Arc::new(Resampler::new(h.rate, host));
                    inst.resamplers.push((h.rate, rs.clone()));
                    rs
                }
            };
            s.src_rate = h.rate;
            s.frames = rs.out_len(h.frames);
        }
        sample_of[k] = Some(inst.samples.len() as u32);
        inst.samples.push(s);
    }
    let channels: std::collections::HashSet<usize> = inst.samples.iter().map(|s| s.chans).collect();
    if channels.len() > 1 {
        inst.warnings
            .push("mono and stereo samples mixed: mono ones play in the middle".into());
    }
    inst.chans = inst.samples.iter().map(|s| s.chans).max().unwrap_or(1);
    // Frames of a file to frames at the host rate.
    let to_host = |s: &Smp, x: u64| -> f64 {
        if s.src_rate == 0 {
            x as f64
        } else {
            x as f64 * host as f64 / s.src_rate as f64
        }
    };
    // The file's own loops, read once per file that needs one.
    let mut smpl: Vec<Option<Option<(u64, u64)>>> = vec![None; order.len()];
    let mut zone_of_desc: Vec<Vec<Option<u32>>> = Vec::new();
    let mut held_of = vec![false; inst.samples.len()];
    for a in &d.arts {
        let mut ids = Vec::with_capacity(a.zones.len());
        for z in &a.zones {
            let fi = index[&z.path];
            let Some(si) = sample_of[fi] else {
                ids.push(None);
                continue;
            };
            let s = &inst.samples[si as usize];
            let mut looping = z.looping;
            let mut pts = z.loop_pts;
            let held = looping == ZoneLoop::Held;
            let wants_loop = matches!(
                looping,
                ZoneLoop::Continuous | ZoneLoop::Sustain | ZoneLoop::Held
            );
            if wants_loop && pts.is_none() {
                let flac = inst.files[s.file as usize].header.flac.is_some();
                let got = smpl[fi].get_or_insert_with(|| {
                    if flac {
                        None
                    } else {
                        wav::read_smpl(&z.path).and_then(|m| m.looped)
                    }
                });
                pts = *got;
            }
            let (mut l0, mut l1) = (0.0, 0.0);
            let mut own = None;
            match pts {
                Some((a0, b0)) if held => {
                    // The sample's own loop (the cell plays it).
                    let a = to_host(s, a0).min(s.frames as f64);
                    let b = to_host(s, b0).min(s.frames as f64);
                    if b - a >= 32.0 {
                        let xf = if z.xfade_s > 0.0 {
                            z.xfade_s as f64 * host as f64
                        } else {
                            0.1 * host as f64
                        };
                        let xf = xf.min(0.5 * (b - a)).min(a);
                        own = Some((a, b, xf));
                    }
                }
                _ if held => {}
                Some((a0, b0)) if wants_loop => {
                    l0 = to_host(s, a0).min(s.frames as f64);
                    l1 = to_host(s, b0).min(s.frames as f64);
                    if l1 - l0 < 32.0 {
                        looping = ZoneLoop::None;
                    }
                }
                _ => {
                    if looping != ZoneLoop::OneShot {
                        looping = ZoneLoop::None;
                    }
                }
            }
            let xf = (z.xfade_s as f64 * host as f64)
                .min(0.5 * (l1 - l0))
                .max(0.0);
            ids.push(Some(inst.zones.len() as u32));
            inst.zones.push(Zone {
                sample: si,
                lokey: z.lokey,
                hikey: z.hikey,
                lovel: z.lovel.max(1),
                hivel: z.hivel.max(z.lovel.max(1)),
                seq_len: z.seq_len.max(1),
                seq_pos: z.seq_pos.max(1),
                center: z.center,
                keytrack: z.keytrack,
                gain: z.gain,
                looping,
                l0,
                l1,
                xf,
                offset: to_host(s, z.offset).min(s.frames.saturating_sub(1) as f64),
                group: z.group,
                off_by: z.off_by,
            });
            let smp = &mut inst.samples[si as usize];
            if held {
                held_of[si as usize] = true;
            }
            if own.is_some() && smp.file_loop.is_none() {
                smp.file_loop = own;
            }
        }
        zone_of_desc.push(ids);
    }
    if inst.zones.is_empty() {
        return Err("none of the pack's samples could be read".into());
    }
    // Automatic sustain loops for the Held samples without one of their
    // own (cached per file; finding one reads the whole file once).
    let auto = d.toml.loop_mode == LoopMode::Auto;
    let want: Vec<usize> = (0..inst.samples.len())
        .filter(|&k| auto && held_of[k] && inst.samples[k].file_loop.is_none())
        .collect();
    {
        let mut files = FileCache::default();
        let mut scratch = Scratch::default();
        for (j, &k) in want.iter().enumerate() {
            if !progress(
                0.02 + 0.08 * j as f32 / want.len().max(1) as f32,
                "Finding loops",
            ) {
                return Err("cancelled".into());
            }
            let path = inst.files[inst.samples[k].file as usize].path.clone();
            let found = match autoloop::cached(&path) {
                Some(f) => f,
                None => {
                    let (frames, nch) = (inst.samples[k].frames, inst.samples[k].chans);
                    let mut buf = vec![0.0f32; frames * nch];
                    inst.fill(k, 0, frames, &mut buf, frames, &mut files, &mut scratch);
                    let mono: Vec<f32> = if nch > 1 {
                        (0..frames)
                            .map(|i| 0.5 * (buf[i] + buf[frames + i]))
                            .collect()
                    } else {
                        buf
                    };
                    let f = autoloop::find(&mono, host as f32);
                    autoloop::store(&path, f);
                    f
                }
            };
            let r = host as f64;
            let smp = &mut inst.samples[k];
            if let Some(f) = found {
                let top = smp.frames as f64 - 4.0;
                let l1 = (f.l1 * r).min(top);
                let l0 = (f.l0 * r).min(l1);
                smp.auto = Some((l0, l1, (f.xf * r).min(l0).min(0.5 * (l1 - l0))));
                smp.decay = f.decay * r;
                smp.end_loud = f.end_loud;
            } else {
                smp.decay = smp.frames as f64;
            }
        }
    }
    for k in 0..inst.samples.len() {
        if !held_of[k] {
            continue;
        }
        let smp = &mut inst.samples[k];
        if smp.decay <= 0.0 {
            smp.decay = smp.frames as f64;
        }
    }
    // Stream or not, and the heads.
    let full: usize = inst.samples.iter().map(|s| s.frames * s.chans * 4).sum();
    inst.full_bytes = full;
    let per_sec: f64 = inst
        .samples
        .iter()
        .map(|s| (s.chans * 4) as f64 * host as f64)
        .sum();
    let stream = match mode {
        StreamMode::Never => false,
        StreamMode::Always => true,
        StreamMode::Auto => full > FULL_LIMIT,
    };
    let head_secs = if !stream {
        f64::INFINITY
    } else if mode == StreamMode::Always {
        0.1
    } else {
        (HEAD_BUDGET as f64 / per_sec.max(1.0)).clamp(0.15, 0.5)
    };
    let mut need = vec![0usize; inst.samples.len()];
    for z in &inst.zones {
        let n = &mut need[z.sample as usize];
        // The whole loop in RAM (the voice wraps inside the head), and
        // a start offset with room after it.
        if z.loops() {
            *n = (*n).max(z.l1.ceil() as usize + 4);
        }
        if z.looping == ZoneLoop::Held {
            let s = &inst.samples[z.sample as usize];
            for l in [s.file_loop, s.auto].into_iter().flatten() {
                *n = (*n).max(l.1.ceil() as usize + 4);
            }
        }
        *n = (*n).max(z.offset as usize + CHUNK / 2);
    }
    for (s, n) in inst.samples.iter_mut().zip(&need) {
        let want = if head_secs.is_finite() {
            ((head_secs * host as f64).ceil() as usize)
                .max(CHUNK / 2)
                .max(*n)
        } else {
            s.frames
        };
        s.head_len = want.min(s.frames);
    }
    inst.streaming = inst.samples.iter().any(|s| s.streamed());
    // FLAC files that stream need their frame index.
    if inst.streaming {
        let count = inst.samples.iter().filter(|s| s.streamed()).count().max(1);
        let mut k = 0;
        for si in 0..inst.samples.len() {
            if !inst.samples[si].streamed() {
                continue;
            }
            let f = inst.samples[si].file as usize;
            let info = &mut inst.files[f];
            if info.header.flac.is_none() || info.index.is_some() {
                continue;
            }
            k += 1;
            if k % 16 == 0 && !progress(0.1 + 0.2 * k as f32 / count as f32, "Indexing") {
                return Err("cancelled".into());
            }
            info.index = std::fs::File::open(&info.path)
                .ok()
                .and_then(|fh| stream::flac::index(&fh, &info.header).ok());
        }
    }
    // Read the heads (or everything).
    let total: usize = inst
        .samples
        .iter()
        .map(|s| s.head_len * s.chans)
        .sum::<usize>()
        .max(1);
    let mut done = 0usize;
    let mut files = FileCache::default();
    let mut scratch = Scratch::default();
    let mut last = 0.0;
    for k in 0..inst.samples.len() {
        let (head_len, nch) = (inst.samples[k].head_len, inst.samples[k].chans);
        let mut head = vec![0.0f32; head_len * nch];
        if head_len > 0 {
            inst.fill(
                k,
                0,
                head_len,
                &mut head,
                head_len,
                &mut files,
                &mut scratch,
            );
        }
        done += head_len * nch;
        let frac = 0.3 + 0.68 * done as f32 / total as f32;
        if frac - last > 0.01 || k + 1 == inst.samples.len() {
            last = frac;
            if !progress(frac, "Loading") {
                return Err("cancelled".into());
            }
        }
        inst.samples[k].head = head;
    }
    inst.ram_bytes = inst.samples.iter().map(|s| s.head.len() * 4).sum();
    for k in 0..inst.samples.len() {
        inst.reset_loop(k);
        let s = &mut inst.samples[k];
        let mut peaks = vec![0u8; 256];
        let frames = s.frames.max(1);
        {
            for c in 0..s.chans {
                let h = &s.head[c * s.head_len..(c + 1) * s.head_len];
                for (i, v) in h.iter().enumerate() {
                    let b = (i * 256 / frames).min(255);
                    let a = (v.abs().min(1.0) * 255.0) as u8;
                    peaks[b] = peaks[b].max(a);
                }
            }
        }
        s.peaks = peaks;
    }
    // The key maps.
    for (a, ids) in d.arts.iter().zip(&zone_of_desc) {
        let mut per_key: Vec<Vec<u32>> = vec![Vec::new(); 128];
        let mut sampled = [false; 128];
        for (z, id) in a.zones.iter().zip(ids) {
            let Some(id) = *id else { continue };
            let center = z.center.round().clamp(0.0, 127.0) as usize;
            if (z.lokey as usize..=z.hikey as usize).contains(&center) {
                sampled[center] = true;
            }
            for k in z.lokey..=z.hikey {
                per_key[k as usize].push(id);
            }
        }
        let mut list = Vec::new();
        let mut keys = [(0u32, 0u16); 128];
        let mut layers = 0;
        let mut takes = 0;
        for (k, zs) in per_key.iter().enumerate() {
            let zs = &zs[..zs.len().min(u16::MAX as usize)];
            keys[k] = (list.len() as u32, zs.len() as u16);
            list.extend_from_slice(zs);
            let mut ranges: Vec<(u8, u8)> = zs
                .iter()
                .map(|&z| (inst.zones[z as usize].lovel, inst.zones[z as usize].hivel))
                .collect();
            ranges.sort_unstable();
            ranges.dedup();
            layers = layers.max(ranges.len());
            takes = takes.max(
                zs.iter()
                    .map(|&z| inst.zones[z as usize].seq_len as usize)
                    .max()
                    .unwrap_or(0),
            );
        }
        inst.arts.push(Art {
            name: a.name.clone(),
            keys,
            list,
            sampled,
            layers,
            takes,
        });
    }
    let choices = d.choices();
    if choices.len() > MAX_CHOICES {
        inst.warnings.push(format!(
            "only the first {MAX_CHOICES} articulations are used"
        ));
    }
    inst.has_modwheel = d.modwheel.len() >= 2;
    for (name, arts) in choices.into_iter().take(MAX_CHOICES) {
        inst.choices.push(Choice {
            name,
            arts: arts.into_iter().take(MAX_XF).map(|a| a as u16).collect(),
        });
    }
    inst.wheel_all = (0..inst.arts.len().min(MAX_XF)).map(|a| a as u16).collect();
    inst.drum = drum.map(Drum::new);
    progress(1.0, "Loaded");
    Ok(inst)
}

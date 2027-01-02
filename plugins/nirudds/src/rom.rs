//! The ROM: every factory voice is a short looped multisample that NIRUDDS
//! makes itself, offline, from the suite's own engines (NIRUSYNTH's
//! oscillators and filters, NIRUSOUNDSCAPES' choirs, strings and brass,
//! NIRUKEYS' organs and keys). Nothing here was ever recorded from a
//! keyboard or copied from a vendor ROM.
//!
//! A voice is rendered once, note by note (a root every few semitones,
//! one to three velocity layers), at the ROM rate, 16 bit, the way a
//! factory made its sample ROM: the steady part of a held note is cut to
//! a loop with a crossfade, decaying sounds are kept whole. The result is
//! the same bit for bit every time (the engines are seeded and run alone,
//! in a fixed order), it is kept in memory for every instance of the
//! process and cached on disk (`~/.cache/nirux-audio/nirudds/`), so the
//! next time it loads at once.
//!
//! User samples (SFZ, SF2, WAV, FLAC: `user`) become a `Rom` too, so the
//! same voice plays both.
use crate::bank::{Src, VoiceDef};
use niruaudio::plugin::{Note, NoteKind, Transport};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

/// The rate every factory voice is rendered at: a 90s sample ROM's.
pub const ROM_RATE: f32 = 32000.0;
/// Bump when the rendering changes: old cache files are not read again.
pub const ROM_FORMAT: u32 = 1;

/// One sample of a multisample: where it sits on the keyboard and in the
/// velocity range, where its frames are and how it loops.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zone {
    /// The key the sample sounds at its own rate (fractional for tuned
    /// user samples: 60.3 is C4 a little sharp).
    pub root: f32,
    pub lo: u8,
    pub hi: u8,
    /// Velocities 1..127 this layer answers (inclusive).
    pub vel_lo: u8,
    pub vel_hi: u8,
    /// Frames in `Rom::pcm` (per channel).
    pub start: u32,
    pub len: u32,
    /// The loop, in frames from `start` (`looped` false: one-shot).
    pub loop_start: u32,
    pub loop_end: u32,
    pub looped: bool,
    /// The sample's own rate.
    pub rate: f32,
    /// Level of this zone (user samples: the SFZ volume).
    pub gain: f32,
    /// Pan of this zone, -1..1 (user samples).
    pub pan: f32,
}

/// A multisample: 16-bit frames (mono or interleaved stereo) and zones.
#[derive(Default)]
pub struct Rom {
    pub name: String,
    /// 1 or 2 channels.
    pub channels: usize,
    pub pcm: Vec<i16>,
    pub zones: Vec<Zone>,
    /// Loudness match: the gain that brings a held middle note to the
    /// bank's level.
    pub gain: f32,
    /// An own sample's release after note off in seconds, as its pack
    /// says (`pack.toml` `release_ms`); None: the patch's.
    pub release_s: Option<f32>,
}

impl Rom {
    /// The zone for `key` and velocity `vel` (1..127): the one whose key
    /// and velocity range hold them, else the nearest by key.
    pub fn zone(&self, key: u8, vel: u8) -> Option<&Zone> {
        let mut best: Option<(&Zone, i32)> = None;
        for z in &self.zones {
            if vel < z.vel_lo || vel > z.vel_hi {
                continue;
            }
            let d = if key < z.lo {
                z.lo as i32 - key as i32
            } else if key > z.hi {
                key as i32 - z.hi as i32
            } else {
                0
            };
            if d == 0 {
                return Some(z);
            }
            if best.is_none_or(|(_, b)| d < b) {
                best = Some((z, d));
            }
        }
        best.map(|(z, _)| z).or_else(|| self.zones.first())
    }

    /// Frames (per channel) in the ROM.
    pub fn frames(&self) -> usize {
        self.pcm.len() / self.channels.max(1)
    }

    /// Bytes in memory.
    pub fn bytes(&self) -> usize {
        self.pcm.len() * 2 + self.zones.len() * std::mem::size_of::<Zone>()
    }
}

// ---- rendering ------------------------------------------------------------

/// Velocities the layers are rendered at (1, 2 or 3 layers) and the
/// velocity ranges they answer.
fn layers(n: u8) -> &'static [(f32, u8, u8)] {
    match n {
        0 | 1 => &[(0.8, 1, 127)],
        2 => &[(0.5, 1, 84), (1.0, 85, 127)],
        _ => &[(0.35, 1, 60), (0.7, 61, 100), (1.0, 101, 127)],
    }
}

/// The engine that renders a voice.
enum Engine {
    Synth(Box<niruaudio::engines::synth::synth::Synth>),
    Ensemble(Box<niruaudio::engines::ensemble::engine::Engine>),
    Keys(Box<niruaudio::engines::keys::engine::Engine>),
}

/// Lines every NIRUSYNTH recipe starts from and ends with: no reverb,
/// delay, limiter or arpeggiator in the ROM (the plugin has its own).
const SYNTH_FORCE: &str = "reverb_mix = 0\ndelay_mix = 0\nlimiter = Off\narp_mode = Off\nsw_on = Off\nhold = Off\nvoices = \"16\"\nvoice_mode = \"Poly\"\n";
/// A held voice's NIRUSYNTH starts open and at full sustain (the patch
/// shapes it), a struck one decays on its own.
const SYNTH_HELD: &str = "amp_attack = 8\namp_decay = 400\namp_sustain = 100\namp_release = 200\nf1_type = \"Low\"\nf1_cutoff = 9000\nf1_reso = 0\nf1_drive = 0\nf1_env = 0\nf1_key = 0\ndrift = 12\nvelocity = 0\n";
const SYNTH_STRUCK: &str = "amp_attack = 0.5\namp_sustain = 0\namp_release = 300\nf1_type = \"Low\"\nf1_cutoff = 9000\nf1_reso = 0\nf1_drive = 0\nf1_env = 0\nf1_key = 0\ndrift = 5\nvelocity = 60\n";

/// A recipe's `;`-separated lines.
fn lines(r: &str) -> String {
    r.split(';').map(str::trim).collect::<Vec<_>>().join("\n")
}

/// NIRUKEYS: never the sampled grand (no files in the ROM).
const KEYS_BASE: &str = "instrument = \"Organ\"\n";

fn engine_values(def: &VoiceDef) -> (Engine, Vec<f32>) {
    use niruaudio::engines::{ensemble, keys, synth};
    use niruaudio::preset::parse;
    match def.src {
        Src::Synth => {
            let base = if def.looped { SYNTH_HELD } else { SYNTH_STRUCK };
            let velo = if def.layers > 1 {
                "velocity = 60\n"
            } else {
                ""
            };
            let text = format!("[params]\n{base}{velo}{}\n{SYNTH_FORCE}", lines(def.recipe));
            let (_, v) = parse(&synth::params::PARAMS, &text);
            (
                Engine::Synth(Box::new(synth::synth::Synth::new(ROM_RATE))),
                v,
            )
        }
        Src::Ensemble => {
            let text = format!("[params]\nchoir = 0\nstrings = 0\nbrass = 0\ntexture = 0\nmode = \"Poly\"\nhold = Off\nchord = \"Off\"\nattack = 120\nrelease = 800\nvelocity = 30\n{}", lines(def.recipe));
            let (_, v) = parse(&ensemble::params::PARAMS, &text);
            (
                Engine::Ensemble(Box::new(ensemble::engine::Engine::new_dry(ROM_RATE))),
                v,
            )
        }
        Src::Keys => {
            let text = format!("[params]\n{KEYS_BASE}{}", lines(def.recipe));
            let (_, mut v) = parse(&keys::params::PARAMS, &text);
            // Never the sampled grand, whatever the recipe says.
            if v[keys::params::INSTRUMENT] as usize == keys::params::SAMPLED {
                v[keys::params::INSTRUMENT] = 4.0;
            }
            (
                Engine::Keys(Box::new(keys::engine::Engine::new(ROM_RATE))),
                v,
            )
        }
    }
}

impl Engine {
    fn reset(&mut self) {
        match self {
            Engine::Synth(s) => s.reset(),
            Engine::Ensemble(e) => e.reset(),
            Engine::Keys(k) => k.reset(),
        }
    }
    fn block(&mut self, v: &[f32], notes: &[Note], l: &mut [f32], r: &mut [f32]) {
        let t = Transport {
            tempo: 90.0,
            ..Default::default()
        };
        match self {
            Engine::Synth(s) => s.process(v, &t, 0, notes, l, r),
            Engine::Ensemble(e) => e.process(v, notes, l, r),
            Engine::Keys(k) => k.process(v, &t, notes, l, r),
        }
    }
}

/// Render one note: held `hold` s, then `tail` s after the key is let go.
fn render_note(
    eng: &mut Engine,
    v: &[f32],
    key: u8,
    vel: f32,
    hold: f32,
    tail: f32,
) -> (Vec<f32>, Vec<f32>) {
    const B: usize = 256;
    eng.reset();
    // A short warm-up of silence so every engine starts from a settled state.
    let (mut l, mut r) = (vec![0.0f32; B], vec![0.0f32; B]);
    for _ in 0..4 {
        l.fill(0.0);
        r.fill(0.0);
        eng.block(v, &[], &mut l, &mut r);
    }
    let on_frames = (hold * ROM_RATE) as usize;
    let total = on_frames + (tail * ROM_RATE) as usize;
    let mut out_l = Vec::with_capacity(total + B);
    let mut out_r = Vec::with_capacity(total + B);
    let mut pos = 0usize;
    while pos < total {
        let mut notes: Vec<Note> = Vec::new();
        if pos == 0 {
            notes.push(Note {
                offset: 0,
                kind: NoteKind::On { key, velocity: vel },
                channel: 0,
            });
        }
        if on_frames >= pos && on_frames < pos + B {
            notes.push(Note {
                offset: (on_frames - pos) as u32,
                kind: NoteKind::Off { key, velocity: 0.5 },
                channel: 0,
            });
        }
        l.fill(0.0);
        r.fill(0.0);
        eng.block(v, &notes, &mut l, &mut r);
        out_l.extend_from_slice(&l);
        out_r.extend_from_slice(&r);
        pos += B;
    }
    out_l.truncate(total);
    out_r.truncate(total);
    (out_l, out_r)
}

/// A loop in the steady part of a held note: (start, end) with the end
/// crossfaded into the frames before the start, so playing on from the
/// start after the end is seamless. Snapped to whole periods of the note.
fn make_loop(x: &mut [Vec<f32>], hold_frames: usize, loop_s: f32, f0: f32) -> (usize, usize) {
    let n = x[0].len().min(hold_frames);
    let end = n.saturating_sub((0.04 * ROM_RATE) as usize).max(16);
    let period = (ROM_RATE / f0.max(8.0)).max(1.0);
    let want = (loop_s * ROM_RATE).min(end as f32 * 0.6);
    let periods = (want / period).round().max(1.0);
    let len = ((periods * period).round() as usize).clamp(8, end - 4);
    let start = end - len;
    let xf = (len / 2).min((0.25 * ROM_RATE) as usize).min(start);
    for ch in x.iter_mut() {
        for i in 0..xf {
            let t = (i as f32 + 0.5) / xf as f32;
            // Equal gain for the tonal part; a little more in the middle
            // keeps noisy voices (choirs, wind) from dipping.
            let (a, b) = ((1.0 - t), t);
            let bump = 1.0 + 0.25 * (std::f32::consts::PI * t).sin();
            let at = end - xf + i;
            ch[at] = (a * ch[at] + b * ch[start - xf + i]) * bump.min(1.0 / (a * a + b * b).sqrt());
        }
    }
    (start, end)
}

/// Render a factory voice into its ROM.
pub fn render(def: &VoiceDef) -> Rom {
    let (mut eng, v) = engine_values(def);
    let step = def.step.max(1);
    let mut roots: Vec<u8> = Vec::new();
    let mut k = def.lo;
    while k <= def.hi {
        roots.push(k);
        k = k.saturating_add(step);
        if k == 255 {
            break;
        }
    }
    if roots.is_empty() {
        roots.push(60);
    }
    let lays = layers(def.layers);
    let channels = if def.stereo { 2 } else { 1 };
    // Float frames first (normalised at the end), zones with offsets.
    let mut pcm: Vec<f32> = Vec::new();
    let mut zones: Vec<Zone> = Vec::new();
    let mut loud_at: Option<(usize, usize)> = None;
    for (ri, &root) in roots.iter().enumerate() {
        let lo = if ri == 0 {
            0
        } else {
            (roots[ri - 1] as u16 + root as u16).div_ceil(2) as u8
        };
        let hi = if ri + 1 == roots.len() {
            127
        } else {
            ((root as u16 + roots[ri + 1] as u16).div_ceil(2) - 1) as u8
        };
        for &(vel, vlo, vhi) in lays {
            let (l, r) = render_note(&mut eng, &v, root, vel, def.hold, def.tail);
            let mut chans = if channels == 2 {
                vec![l, r]
            } else {
                vec![l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect()]
            };
            // Remove DC.
            for ch in chans.iter_mut() {
                let mut y = 0.0f32;
                let mut xp = 0.0f32;
                let c = 1.0 - 2.0 * std::f32::consts::PI * 12.0 / ROM_RATE;
                for s in ch.iter_mut() {
                    let x = *s;
                    y = x - xp + c * y;
                    xp = x;
                    *s = y;
                }
            }
            let hold_frames = (def.hold * ROM_RATE) as usize;
            let f0 = 440.0 * 2f32.powf((root as f32 - 69.0) / 12.0);
            let (ls, le, len) = if def.looped {
                let (s, e) = make_loop(&mut chans, hold_frames, def.loop_s, f0);
                (s, e, e)
            } else {
                // One-shot: trim the silent end and fade the last 20 ms.
                let n = chans[0].len();
                let thr = 10f32.powf(-80.0 / 20.0);
                let mut last = n;
                while last > 1 && chans.iter().all(|c| c[last - 1].abs() < thr) {
                    last -= 1;
                }
                let fade = ((0.02 * ROM_RATE) as usize).min(last);
                for c in chans.iter_mut() {
                    for i in 0..fade {
                        c[last - fade + i] *= 1.0 - (i as f32 + 0.5) / fade as f32;
                    }
                }
                (0, last, last)
            };
            let start = pcm.len() / channels;
            for i in 0..len {
                for c in &chans {
                    pcm.push(c[i]);
                }
            }
            if root >= 57 && loud_at.is_none() {
                loud_at = Some((zones.len(), 0));
            }
            zones.push(Zone {
                root: root as f32,
                lo,
                hi,
                vel_lo: vlo,
                vel_hi: vhi,
                start: start as u32,
                len: len as u32,
                loop_start: ls as u32,
                loop_end: le as u32,
                looped: def.looped,
                rate: ROM_RATE,
                gain: 1.0,
                pan: 0.0,
            });
        }
    }
    finish(
        def.name,
        channels,
        pcm,
        zones,
        loud_at.map(|x| x.0),
        def.looped,
    )
}

/// Normalise float frames to 16 bit and measure the loudness match.
pub fn finish(
    name: &str,
    channels: usize,
    pcm: Vec<f32>,
    zones: Vec<Zone>,
    loud_zone: Option<usize>,
    sustained: bool,
) -> Rom {
    let peak = pcm.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-9);
    let scale = 0.89 / peak;
    let pcm16: Vec<i16> = pcm
        .iter()
        .map(|x| (x * scale * 32767.0).round().clamp(-32767.0, 32767.0) as i16)
        .collect();
    // Loudness: RMS of the middle zone (a held note's steady part, or a
    // struck sound's first 0.4 s).
    let gain = loud_zone
        .or_else(|| (!zones.is_empty()).then_some(zones.len() / 2))
        .and_then(|zi| zones.get(zi))
        .map(|z| {
            let (a, b) = if sustained && z.looped {
                (z.loop_start as usize, z.loop_end as usize)
            } else {
                (0, (z.len as usize).min((0.4 * z.rate) as usize))
            };
            let mut sq = 0.0f64;
            let mut n = 0usize;
            for i in a..b.max(a + 1) {
                for c in 0..channels {
                    let at = (z.start as usize + i) * channels + c;
                    if let Some(s) = pcm16.get(at) {
                        let x = *s as f64 / 32768.0;
                        sq += x * x;
                        n += 1;
                    }
                }
            }
            let rms = (sq / n.max(1) as f64).sqrt() as f32;
            // A held note lands at about -20 dBFS RMS, a struck one a
            // little louder at its start.
            let target = if sustained { 0.1 } else { 0.16 };
            (target / rms.max(1e-5)).clamp(0.05, 20.0)
        })
        .unwrap_or(1.0);
    Rom {
        name: name.to_string(),
        channels,
        pcm: pcm16,
        zones,
        gain,
        release_s: None,
    }
}

// ---- the cache --------------------------------------------------------------

/// Every voice loaded in this process, shared by its instances.
static LIVE: Mutex<Vec<(usize, Weak<Rom>)>> = Mutex::new(Vec::new());
/// One voice is rendered at a time in the process (instances that want
/// the same voice wait for the first one and take its result).
static RENDERING: Mutex<()> = Mutex::new(());

/// Tests put the cache in a folder of their own.
pub static CACHE_OVERRIDE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The disk cache folder for this version of the ROM.
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = CACHE_OVERRIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        return Some(d);
    }
    niruaudio::packs::cache_root().map(|d| {
        d.join("nirudds")
            .join(format!("rom-{}-{}", env!("CARGO_PKG_VERSION"), ROM_FORMAT))
    })
}

fn live_get(idx: usize) -> Option<Arc<Rom>> {
    let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.iter()
        .find(|(i, _)| *i == idx)
        .and_then(|(_, w)| w.upgrade())
}

fn live_put(idx: usize, rom: &Arc<Rom>) {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    live.retain(|(_, w)| w.strong_count() > 0);
    live.retain(|(i, _)| *i != idx);
    live.push((idx, Arc::downgrade(rom)));
}

/// A fingerprint of a voice's recipe (the cache file's name carries it, so
/// an edited recipe is rendered again).
pub fn recipe_print(def: &VoiceDef) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| {
        for x in b {
            h ^= *x as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(def.key.as_bytes());
    eat(def.recipe.as_bytes());
    eat(&[
        def.src as u8,
        def.lo,
        def.hi,
        def.step,
        def.layers,
        def.looped as u8,
        def.stereo as u8,
    ]);
    eat(&def.hold.to_bits().to_le_bytes());
    eat(&def.tail.to_bits().to_le_bytes());
    eat(&def.loop_s.to_bits().to_le_bytes());
    h
}

fn cache_file(def: &VoiceDef) -> Option<PathBuf> {
    cache_dir().map(|d| d.join(format!("{}-{:016x}.rom", def.key, recipe_print(def))))
}

/// Whether voice `idx` is at hand without rendering (in memory or in
/// the disk cache).
pub fn cached(idx: usize) -> bool {
    let Some(def) = crate::bank::VOICES.get(idx) else {
        return false;
    };
    live_get(idx).is_some() || cache_file(def).is_some_and(|f| f.exists())
}

/// The factory voice `idx`: from memory, the disk cache, or rendered now
/// (on the caller's thread: a loader, never the audio thread).
pub fn factory(idx: usize) -> Option<Arc<Rom>> {
    let def = crate::bank::VOICES.get(idx)?;
    if let Some(r) = live_get(idx) {
        return Some(r);
    }
    let _g = RENDERING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = live_get(idx) {
        return Some(r);
    }
    let file = cache_file(def);
    let rom = file
        .as_ref()
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| decode(&b))
        .map(|mut r| {
            r.name = def.name.to_string();
            r
        })
        .unwrap_or_else(|| {
            let rom = render(def);
            if let Some(f) = &file {
                if let Some(d) = f.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                // Written next to it and renamed: a reader never sees half a file.
                let tmp = f.with_extension(format!("tmp{}", std::process::id()));
                if std::fs::write(&tmp, encode(&rom)).is_ok() {
                    let _ = std::fs::rename(&tmp, f);
                }
            }
            rom
        });
    let rom = Arc::new(rom);
    live_put(idx, &rom);
    Some(rom)
}

const MAGIC: &[u8; 8] = b"NIRUDDS1";

/// The cache file: magic, format, channels, gain, zone count, zones, frames.
pub fn encode(r: &Rom) -> Vec<u8> {
    let mut b = Vec::with_capacity(r.pcm.len() * 2 + 64 + r.zones.len() * 48);
    b.extend_from_slice(MAGIC);
    let u = |b: &mut Vec<u8>, x: u32| b.extend_from_slice(&x.to_le_bytes());
    let f = |b: &mut Vec<u8>, x: f32| b.extend_from_slice(&x.to_le_bytes());
    u(&mut b, ROM_FORMAT);
    u(&mut b, r.channels as u32);
    f(&mut b, r.gain);
    u(&mut b, r.zones.len() as u32);
    for z in &r.zones {
        f(&mut b, z.root);
        b.extend_from_slice(&[z.lo, z.hi, z.vel_lo, z.vel_hi]);
        u(&mut b, z.start);
        u(&mut b, z.len);
        u(&mut b, z.loop_start);
        u(&mut b, z.loop_end);
        u(&mut b, z.looped as u32);
        f(&mut b, z.rate);
        f(&mut b, z.gain);
        f(&mut b, z.pan);
    }
    u(&mut b, r.pcm.len() as u32);
    for s in &r.pcm {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

pub fn decode(b: &[u8]) -> Option<Rom> {
    if b.len() < 24 || &b[..8] != MAGIC {
        return None;
    }
    let mut at = 8usize;
    let mut u = || -> Option<u32> {
        let x = u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?);
        at += 4;
        Some(x)
    };
    if u()? != ROM_FORMAT {
        return None;
    }
    let channels = u()? as usize;
    let gain = f32::from_bits(u()?);
    let nz = u()? as usize;
    if !(1..=2).contains(&channels) || nz > 4096 {
        return None;
    }
    let mut zones = Vec::with_capacity(nz);
    for _ in 0..nz {
        let root = f32::from_bits(u()?);
        let k = u()?.to_le_bytes();
        let start = u()?;
        let len = u()?;
        let loop_start = u()?;
        let loop_end = u()?;
        let looped = u()? != 0;
        let rate = f32::from_bits(u()?);
        let gain = f32::from_bits(u()?);
        let pan = f32::from_bits(u()?);
        zones.push(Zone {
            root,
            lo: k[0],
            hi: k[1],
            vel_lo: k[2],
            vel_hi: k[3],
            start,
            len,
            loop_start,
            loop_end,
            looped,
            rate,
            gain,
            pan,
        });
    }
    let n = u()? as usize;
    let data = b.get(at..at + n * 2)?;
    let pcm: Vec<i16> = data
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect();
    let frames = pcm.len() / channels;
    if zones
        .iter()
        .any(|z| (z.start + z.len) as usize > frames || z.loop_end > z.len)
    {
        return None;
    }
    Some(Rom {
        name: String::new(),
        channels,
        pcm,
        zones,
        gain,
        release_s: None,
    })
}

//! Loaded samples: reading, resampling to the host rate, the waveform the
//! editor draws, transient candidates for slicing, and the loader thread.
//!
//! The loader watches the text slot (`Shared::strings_gen`) from its own
//! thread, builds a `Sample` and posts it in a mailbox the audio thread
//! opens with `try_lock`; the replaced sample goes back to the loader,
//! which drops it. The mailbox and the loader loop are copied from NIRUNAM
//! (crates/niruaudio/src/engines/nam/engine.rs).
use crate::params::{MODE, M_CLASSIC, START, TRIGGER, T_DRUM, T_KEYS};
use crate::resample;
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The longest sample kept, in frames at the host rate (8 minutes at 48 kHz).
pub const MAX_FRAMES: usize = 23_040_000;
/// Transient candidates kept per sample.
pub const MAX_ONSETS: usize = 4096;

// Scope slots (`Shared::scope`).
pub const S_STATE: usize = 0; // 0 none, 1 loading, 2 loaded, 3 failed
pub const S_SECONDS: usize = 1;
pub const S_RATE: usize = 2; // the file's rate
pub const S_CHANNELS: usize = 3;
pub const S_GEN: usize = 4; // moves on every load
pub const S_NSLICES: usize = 5; // written by the audio thread
pub const S_SLICE_GEN: usize = 6;
pub const S_GRAB: usize = 7; // the editor: the marker being dragged
pub const S_HEADS: usize = 8;
pub const HEADS: usize = 16;
pub const S_SLICES: usize = S_HEADS + HEADS;
pub const MAX_SLICES: usize = 64;
pub const S_WAVE: usize = S_SLICES + MAX_SLICES + 1;
pub const WAVE_BINS: usize = 400;
/// The editor page shown (the kit's tabs read and write it).
pub const S_PAGE: usize = S_WAVE + 2 * WAVE_BINS;
// 1.7.0 timing
/// Where the sound starts (a fraction of the sample, `trim_point`): what
/// TRIM sets the start marker to.
pub const S_TRIM: usize = S_PAGE + 1;
pub const SCOPE_LEN: usize = S_TRIM + 1;

// 1.7.0 timing
/// TRIM's threshold under the sample's peak (dB) and the pre-roll kept
/// before the first sample over it (seconds), so the transient stays.
pub const TRIM_DB: f32 = -30.0;
pub const TRIM_PRE_ROLL: f32 = 0.0002;
/// A sample shorter than this (seconds) is a hit: loaded on the default
/// trigger it plays as a drum (`auto_drum`).
pub const SHORT_HIT_SECS: f32 = 2.0;
/// The text slot that says the trigger was chosen by hand ("1"), so a
/// short sample loaded later keeps it.
pub const STR_TRIGGER_SET: usize = 7;

/// The first frame of `s` over `TRIM_DB` of its peak, less the pre-roll,
/// as a fraction of its length (0 for silence).
pub fn trim_point(s: &Sample, rate: f32) -> f32 {
    if s.len == 0 {
        return 0.0;
    }
    let mut peak = 0.0f32;
    for i in 0..s.len {
        let (l, r) = s.frame(i);
        peak = peak.max(l.abs().max(r.abs()));
    }
    if peak <= 0.0 {
        return 0.0;
    }
    let floor = peak * 10f32.powf(TRIM_DB / 20.0);
    let first = (0..s.len)
        .find(|&i| {
            let (l, r) = s.frame(i);
            l.abs().max(r.abs()) >= floor
        })
        .unwrap_or(0);
    let pre = (TRIM_PRE_ROLL * rate).round() as usize;
    first.saturating_sub(pre) as f32 / s.len as f32
}

/// After a sample was loaded by hand (not the one the instance was made
/// with): a short one on the trigger as it was by default (KEYS, never
/// chosen) becomes a drum one-shot from its start, at its own pitch on
/// every key. True when it changed something.
pub fn auto_drum(shared: &Shared) -> bool {
    use niruaudio::shared::Gesture;
    let sc = &shared.scope;
    let secs = sc[S_SECONDS].get();
    if sc[S_STATE].get() as u32 != 2
        || secs <= 0.0
        || secs >= SHORT_HIT_SECS
        || shared.get(TRIGGER) as usize != T_KEYS
        || shared.get(MODE) as usize != M_CLASSIC
        || shared.string(STR_TRIGGER_SET) == "1"
    {
        return false;
    }
    shared.edit(TRIGGER, T_DRUM as f32, Gesture::Single);
    shared.edit(START, 0.0, Gesture::Single);
    shared.set_status("Short hit: plays as a drum one-shot (TRIGGER KEYS to pitch it)");
    true
}

/// A sample at the host rate.
pub struct Sample {
    /// Interleaved when stereo.
    pub data: Vec<f32>,
    pub channels: usize,
    pub len: usize,
    /// The gain that brings the peak to -1 dBFS (Normalize).
    pub norm: f32,
    /// Transient candidates in time order: (frame, strength in dB).
    pub onsets: Vec<(u32, f32)>,
    /// Band-limited copies for playing far above the root: level k + 1 is
    /// level k low-passed below half its Nyquist frequency and decimated
    /// by two (so frame j of level k sits at frame j * 2^k of the sample).
    pub mips: Vec<Mip>,
}

/// One band-limited, decimated copy (same channel layout as the sample).
pub struct Mip {
    pub data: Vec<f32>,
    pub len: usize,
}

/// Band-limited copies kept: factors 2 to 32 (the playback limit).
pub const MIP_LEVELS: usize = 5;
/// Half the decimation filter, in taps of the finer level.
const MIP_HALF: usize = 48;

/// Which copies a read blends: `(1 - w) x level k + w x level k + 1`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lod {
    pub k: usize,
    pub w: f32,
    /// 2^-k and 2^-(k+1): level positions per sample frame.
    pub s0: f64,
    pub s1: f64,
}

impl Lod {
    pub const BASE: Lod = Lod {
        k: 0,
        w: 0.0,
        s0: 1.0,
        s1: 0.5,
    };
}

/// The decimation filter: Kaiser-windowed sinc, cut at 0.225 of the finer
/// rate (pass band to about 0.2, at least 80 dB down from 0.25), unity at
/// DC; `MIP_HALF + 1` taps of the symmetric half.
fn mip_taps() -> &'static [f32] {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let fc = 0.225f64;
        let beta = 8.0;
        let i0 = |x: f64| {
            let (mut sum, mut term, q) = (1.0f64, 1.0f64, x * x / 4.0);
            for k in 1..60 {
                term *= q / (k * k) as f64;
                sum += term;
            }
            sum
        };
        let mut h: Vec<f64> = (0..=MIP_HALF)
            .map(|m| {
                let x = m as f64;
                let t = x / (MIP_HALF as f64 + 1.0);
                let win = i0(beta * (1.0 - t * t).sqrt()) / i0(beta);
                let a = std::f64::consts::PI * 2.0 * fc * x;
                let sinc = if m == 0 { 1.0 } else { a.sin() / a };
                2.0 * fc * sinc * win
            })
            .collect();
        let sum = h[0] + 2.0 * h[1..].iter().sum::<f64>();
        for v in h.iter_mut() {
            *v /= sum;
        }
        h.iter().map(|v| *v as f32).collect()
    })
}

/// Low-pass and decimate by two (zero phase: output j sits at input 2j).
fn decimate(src: &[f32], len: usize, ch: usize) -> Mip {
    let h = mip_taps();
    let out_len = len.div_ceil(2);
    let mut data = vec![0.0f32; out_len * ch];
    let at = |i: i64, c: usize| -> f32 {
        if i < 0 || i >= len as i64 {
            0.0
        } else {
            src[i as usize * ch + c]
        }
    };
    for j in 0..out_len {
        let centre = 2 * j;
        let inside = centre >= MIP_HALF && centre + MIP_HALF < len;
        for c in 0..ch {
            let mut acc = h[0] * src[centre * ch + c];
            if inside {
                for (m, hm) in h.iter().enumerate().skip(1) {
                    acc += hm * (src[(centre - m) * ch + c] + src[(centre + m) * ch + c]);
                }
            } else {
                for (m, hm) in h.iter().enumerate().skip(1) {
                    let i = centre as i64;
                    acc += hm * (at(i - m as i64, c) + at(i + m as i64, c));
                }
            }
            data[j * ch + c] = acc;
        }
    }
    Mip { data, len: out_len }
}

/// 4-point Hermite read of interleaved `data` (`len` frames, `ch`
/// channels) at a fractional frame, silence outside.
#[inline]
fn read_in(data: &[f32], len: usize, ch: usize, pos: f64) -> (f32, f32) {
    let mut i = pos as i64;
    if pos < i as f64 {
        i -= 1;
    }
    let t = (pos - i as f64) as f32;
    if i >= 1 && i + 2 < len as i64 {
        let i = i as usize;
        if ch == 2 {
            let d = &data[2 * (i - 1)..2 * (i + 3)];
            (
                herm(d[0], d[2], d[4], d[6], t),
                herm(d[1], d[3], d[5], d[7], t),
            )
        } else {
            let d = &data[i - 1..i + 3];
            let v = herm(d[0], d[1], d[2], d[3], t);
            (v, v)
        }
    } else {
        let at = |i: i64| -> (f32, f32) {
            if i < 0 || i >= len as i64 {
                (0.0, 0.0)
            } else if ch == 2 {
                (data[2 * i as usize], data[2 * i as usize + 1])
            } else {
                let v = data[i as usize];
                (v, v)
            }
        };
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        (herm(a.0, b.0, c.0, d.0, t), herm(a.1, b.1, c.1, d.1, t))
    }
}

impl Sample {
    /// Build from one or two channels at the host rate.
    pub fn new(chans: &[Vec<f32>], host: f32) -> Sample {
        let len = chans[0].len().min(MAX_FRAMES);
        let stereo = chans.len() > 1;
        let data = if stereo {
            let mut d = Vec::with_capacity(len * 2);
            for i in 0..len {
                d.push(chans[0][i]);
                d.push(chans[1].get(i).copied().unwrap_or(0.0));
            }
            d
        } else {
            chans[0][..len].to_vec()
        };
        let peak = data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let norm = if peak > 1e-6 {
            (0.891 / peak).min(31.6)
        } else {
            1.0
        };
        let mut s = Sample {
            data,
            channels: if stereo { 2 } else { 1 },
            len,
            norm,
            onsets: Vec::new(),
            mips: Vec::new(),
        };
        s.onsets = find_onsets(&s, host);
        s.build_mips();
        s
    }

    /// Build the band-limited copies (on the loader thread).
    fn build_mips(&mut self) {
        let ch = self.channels;
        let mut mips: Vec<Mip> = Vec::with_capacity(MIP_LEVELS);
        for _ in 0..MIP_LEVELS {
            let (src, len) = match mips.last() {
                Some(m) => (&m.data[..], m.len),
                None => (&self.data[..], self.len),
            };
            if len < 64 {
                break;
            }
            let next = decimate(src, len, ch);
            mips.push(next);
        }
        self.mips = mips;
    }

    /// The copies to read when playing at `inc` frames per sample.
    ///
    /// In the first octave above the root the sample itself up to half an
    /// octave, then a blend that reaches the first copy at exactly twice
    /// the speed (the highs stay, as before). From there on, within each
    /// octave the copy of that octave plays up to 0.4 of it and the next
    /// copy (alias free there, its top at 14 kHz or more at 48 kHz) from
    /// 0.6 on, blended between. Downward: the sample as is.
    #[inline]
    pub fn lod(&self, inc: f64) -> Lod {
        let a = inc.abs();
        if a <= std::f64::consts::SQRT_2 || self.mips.is_empty() {
            return Lod::BASE;
        }
        let l = a.log2();
        let mut k = l.floor() as usize;
        let t = l - k as f64;
        let (t0, t1) = if k == 0 { (0.5, 1.0) } else { (0.4, 0.6) };
        let mut w = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32;
        if w >= 1.0 {
            k += 1;
            w = 0.0;
        }
        let top = self.mips.len();
        if k >= top {
            k = top;
            w = 0.0;
        }
        let s0 = (-(k as f64)).exp2();
        Lod {
            k,
            w,
            s0,
            s1: 0.5 * s0,
        }
    }

    /// The single copy a grain at `inc` reads (grains are short, so one
    /// copy each): the sample up to 3/4 octave above the root, then from
    /// half way through each octave the next copy.
    #[inline]
    pub fn grain_level(&self, inc: f64) -> usize {
        let a = inc.abs();
        if a <= 1.6818 || self.mips.is_empty() {
            0
        } else {
            ((a.log2() + 0.5).floor() as usize).min(self.mips.len())
        }
    }

    /// Level `k` (0: the sample) at a position in that level's frames.
    #[inline]
    pub fn read_level(&self, k: usize, pos: f64) -> (f32, f32) {
        if k == 0 {
            read_in(&self.data, self.len, self.channels, pos)
        } else {
            let m = &self.mips[k - 1];
            read_in(&m.data, m.len, self.channels, pos)
        }
    }

    /// Level `k`'s data and length in frames.
    #[inline]
    pub fn level(&self, k: usize) -> (&[f32], usize) {
        if k == 0 {
            (&self.data, self.len)
        } else {
            let m = &self.mips[k - 1];
            (&m.data, m.len)
        }
    }

    /// A band-limited read at a sample frame for the copies in `lod`.
    #[inline]
    pub fn read_bl(&self, pos: f64, lod: &Lod) -> (f32, f32) {
        if lod.k == 0 && lod.w == 0.0 {
            return self.read(pos);
        }
        let a = self.read_level(lod.k, pos * lod.s0);
        if lod.w <= 0.0 {
            return a;
        }
        let b = self.read_level(lod.k + 1, pos * lod.s1);
        let w = lod.w;
        (a.0 + (b.0 - a.0) * w, a.1 + (b.1 - a.1) * w)
    }

    /// Frame `i` (must be < len).
    #[inline]
    pub fn frame(&self, i: usize) -> (f32, f32) {
        if self.channels == 2 {
            (self.data[2 * i], self.data[2 * i + 1])
        } else {
            let v = self.data[i];
            (v, v)
        }
    }

    /// The sample at a fractional position (cubic Hermite), silence outside.
    #[inline]
    pub fn read(&self, pos: f64) -> (f32, f32) {
        read_in(&self.data, self.len, self.channels, pos)
    }

    /// Mono, for analysis.
    fn mono(&self, i: usize) -> f32 {
        let (l, r) = self.frame(i);
        0.5 * (l + r)
    }
}

/// 4-point cubic Hermite (Catmull-Rom) at `t` between `x0` and `x1`, in
/// Laurent de Soras' form (fewer operations than the textbook one).
#[inline]
pub fn herm(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
    let c = (x1 - xm1) * 0.5;
    let v = x0 - x1;
    let w = c + v;
    let a = w + v + (x2 - x0) * 0.5;
    let b = w + a;
    ((a * t - b) * t + c) * t + x0
}

/// The level of each hop in dB, of the signal and of its first
/// difference (which leans to the highs, where hits stand out over a drone).
fn hop_levels(s: &Sample, hop: usize, hops: usize) -> (Vec<f32>, Vec<f32>) {
    let mut full = Vec::with_capacity(hops);
    let mut high = Vec::with_capacity(hops);
    let mut prev = 0.0f32;
    for h in 0..hops {
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for i in h * hop..(h + 1) * hop {
            let v = s.mono(i);
            let d = v - prev;
            prev = v;
            a += (v * v) as f64;
            b += (d * d) as f64;
        }
        full.push((10.0 * (a / hop as f64 + 1e-14).log10()) as f32);
        high.push((10.0 * (b / hop as f64 + 1e-14).log10()) as f32);
    }
    (full, high)
}

/// How much each hop rises over the quietest of the three before it (dB),
/// counting only hops within 50 dB of the loudest.
fn rises(db: &[f32]) -> Vec<f32> {
    let top = db.iter().fold(-140.0f32, |m, v| m.max(*v));
    let gate = top - 50.0;
    (0..db.len())
        .map(|h| {
            let now = db[h].max(db.get(h + 1).copied().unwrap_or(db[h]));
            let before = (1..=3)
                .map(|k| if h >= k { db[h - k] } else { -140.0 })
                .fold(f32::MAX, f32::min);
            if now < gate {
                0.0
            } else {
                (now - before.max(gate - 10.0)).clamp(0.0, 60.0)
            }
        })
        .collect()
}

/// Transient candidates: the rise of the level in 2.5 ms hops (broadband
/// and in the highs, whichever is larger), local peaks of the rise, each
/// placed at the first sample of the hit (minus a short pre-roll).
pub fn find_onsets(s: &Sample, host: f32) -> Vec<(u32, f32)> {
    let hop = ((host * 0.0025) as usize).max(16);
    let hops = s.len / hop;
    if hops < 4 {
        return Vec::new();
    }
    let (full, high) = hop_levels(s, hop, hops);
    let rise: Vec<f32> = rises(&full)
        .iter()
        .zip(rises(&high))
        .map(|(a, b)| a.max(b))
        .collect();
    let mut out: Vec<(u32, f32)> = Vec::new();
    let gap = (0.03 * host) as u32;
    for h in 1..hops {
        let v = rise[h];
        if v < 2.0 {
            continue;
        }
        let lo = h.saturating_sub(4);
        let hi = (h + 4).min(hops - 1);
        // A local peak (the first of equal ones).
        if (lo..h).any(|k| rise[k] >= v) || (h + 1..=hi).any(|k| rise[k] > v) {
            continue;
        }
        // The first sample above a quarter of the hit's peak.
        let a = h.saturating_sub(1) * hop;
        let b = ((h + 2) * hop).min(s.len);
        let peak = (a..b).fold(0.0f32, |m, i| m.max(s.mono(i).abs()));
        let first = (a..b)
            .find(|&i| s.mono(i).abs() >= 0.25 * peak)
            .unwrap_or(h * hop);
        let at = first.saturating_sub((0.0005 * host) as usize) as u32;
        if let Some(last) = out.last_mut() {
            if at < last.0 + gap {
                if v > last.1 {
                    *last = (at, v);
                }
                continue;
            }
        }
        out.push((at, v));
        if out.len() >= MAX_ONSETS {
            break;
        }
    }
    out
}

/// What a file held: its rate, channels and whether it was cut.
pub struct Loaded {
    pub rate: u32,
    pub file_channels: usize,
    pub trimmed: bool,
    /// The audio at the host rate (one or two channels).
    pub chans: Vec<Vec<f32>>,
}

/// Read, convert and analyse a sample file (on the loader thread): WAV,
/// FLAC, Ogg Vorbis, MP3 and AIFF (and more through ffmpeg).
pub fn load_file(path: &str, host: f32) -> Result<(Loaded, Sample), String> {
    let host_rate = host.round() as u32;
    // Decode a little more than the limit (at the file's rate it is not
    // known yet: allow up to 192 kHz files), then trim exactly.
    let limit = (MAX_FRAMES as f64 * 192_000.0 / host as f64) as usize + 64;
    let d = crate::decode::decode_file(std::path::Path::new(path), limit)?;
    let keep =
        ((MAX_FRAMES as f64 * d.rate as f64 / host as f64) as usize + 64).min(d.channels[0].len());
    let trimmed = keep < d.channels[0].len();
    let mut chans: Vec<Vec<f32>> = d
        .channels
        .iter()
        .map(|c| {
            if d.rate == host_rate {
                c[..keep].to_vec()
            } else {
                resample::offline(&c[..keep], d.rate, host_rate)
            }
        })
        .collect();
    for c in chans.iter_mut() {
        c.truncate(MAX_FRAMES);
    }
    let s = Sample::new(&chans, host);
    Ok((
        Loaded {
            rate: d.rate,
            file_channels: d.file_channels,
            trimmed,
            chans,
        },
        s,
    ))
}

/// Show and post a sample made in the studio (an edit, a recording).
pub fn publish(shared: &Shared, s: Sample, host: f32, file_rate: f32, mail: &Mailbox<Sample>) {
    let sc = &shared.scope;
    sc[S_SECONDS].set(s.len as f32 / host);
    sc[S_RATE].set(file_rate);
    sc[S_CHANNELS].set(s.channels as f32);
    write_wave(shared, &s);
    mail.post(Some(Box::new(s)));
    sc[S_STATE].set(2.0);
    bump(shared, S_GEN);
}

/// Min and max of each waveform bin, scaled to the peak, into the scope.
fn write_wave(shared: &Shared, s: &Sample) {
    let sc = &shared.scope;
    // (S_SECONDS is set first: the host rate is the length over it.)
    let secs = sc[S_SECONDS].get();
    let rate = if secs > 0.0 {
        s.len as f32 / secs
    } else {
        48000.0
    };
    sc[S_TRIM].set(trim_point(s, rate));
    let peak = s.data.iter().fold(1e-9f32, |m, v| m.max(v.abs()));
    for b in 0..WAVE_BINS {
        let a = b * s.len / WAVE_BINS;
        let e = ((b + 1) * s.len / WAVE_BINS).max(a + 1).min(s.len);
        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        // Long bins: a stride keeps it quick, the picture stays the same.
        let step = ((e - a) / 2048).max(1);
        let mut i = a;
        while i < e {
            let (l, r) = s.frame(i);
            lo = lo.min(l.min(r));
            hi = hi.max(l.max(r));
            i += step;
        }
        sc[S_WAVE + 2 * b].set(lo / peak);
        sc[S_WAVE + 2 * b + 1].set(hi / peak);
    }
}

// ------------------------------------------------------------ the mailbox

struct Swap<T> {
    new: Option<Option<Box<T>>>,
    old: Option<Box<T>>,
}

/// One-way delivery to the audio thread (from NIRUNAM).
pub struct Mailbox<T> {
    slot: Mutex<Swap<T>>,
    pending: AtomicBool,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Mailbox {
            slot: Mutex::new(Swap {
                new: None,
                old: None,
            }),
            pending: AtomicBool::new(false),
        }
    }
}

impl<T> Mailbox<T> {
    /// Loader: deliver `v` (None: remove), replacing anything undelivered.
    pub fn post(&self, v: Option<Box<T>>) {
        let (stale, trash) = {
            let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            let stale = s.new.replace(v);
            (stale, s.old.take())
        };
        self.pending.store(true, Ordering::Release);
        drop(stale);
        drop(trash);
    }

    /// Loader: drop what the audio thread handed back.
    pub fn collect(&self) {
        let trash = self
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .old
            .take();
        drop(trash);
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
    /// Returns whether `cur` changed.
    pub fn take(&self, cur: &mut Option<Box<T>>) -> bool {
        if !self.pending() {
            return false;
        }
        let Ok(mut s) = self.slot.try_lock() else {
            return false;
        };
        if s.old.is_some() {
            return false; // the loader has not collected the last one yet
        }
        match s.new.take() {
            Some(v) => {
                s.old = std::mem::replace(cur, v);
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

// ------------------------------------------------------------ the loader

pub struct Loader {
    pub quit: Arc<AtomicBool>,
    /// The text-slot generation the loader has finished with (offline
    /// renders wait for it).
    pub done: Arc<std::sync::atomic::AtomicU64>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

fn bump(shared: &Shared, slot: usize) {
    let g = &shared.scope[slot];
    g.set((g.get() + 1.0) % 1.0e6);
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

fn rate_text(r: u32) -> String {
    let k = r as f64 / 1000.0;
    if (k - k.round()).abs() < 0.01 {
        format!("{} kHz", k.round())
    } else {
        format!("{k:.1} kHz")
    }
}

/// The built-in sound played until a sample is loaded (so a new NIRUSAMPLE
/// sounds at once): seven seconds of struck metal (inharmonic partials)
/// over a low drone, generated at the host rate.
pub fn builtin_demo(host: f32) -> Sample {
    let rate = host.max(8000.0);
    let n = (rate * 7.0) as usize;
    let mut noise = niruaudio::dsp::Noise::new(7);
    let hits = [0.15f32, 0.9, 1.4, 2.35, 2.6, 3.5, 4.4, 4.75, 5.6, 6.3];
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / rate;
        lp += 0.02 * (noise.next() - lp);
        let drone = 0.25 * (std::f32::consts::TAU * 55.0 * t).sin() * (0.6 + 0.4 * (t * 0.7).sin())
            + 0.8 * lp;
        l[i] = drone;
        r[i] = drone * 0.9;
    }
    for (k, &h) in hits.iter().enumerate() {
        let base = 180.0 + 97.0 * k as f32;
        let at = (h * rate) as usize;
        for i in at..n.min(at + (rate * 1.2) as usize) {
            let t = (i - at) as f32 / rate;
            let env = (-t / 0.18).exp();
            let mut v = 0.0;
            for (m, ratio) in [1.0f32, 2.76, 5.4, 8.93].iter().enumerate() {
                v += (std::f32::consts::TAU * base * ratio * t).sin() / (m as f32 + 1.0);
            }
            let click = if t < 0.003 { noise.next() } else { 0.0 };
            l[i] += 0.5 * env * v + 0.4 * click;
            r[i] += 0.45 * env * v + 0.4 * click;
        }
    }
    let peak = l
        .iter()
        .chain(&r)
        .fold(0.0f32, |a, v| a.max(v.abs()))
        .max(1e-6);
    for v in l.iter_mut().chain(r.iter_mut()) {
        *v *= 0.89 / peak;
    }
    Sample::new(&[l, r], host)
}

/// Load the sample in text slot 0 (or the built-in sound) and post it;
/// the studio gets the audio to edit.
pub fn load_slot(
    shared: &Shared,
    path: &str,
    host: f32,
    mail: &Mailbox<Sample>,
    studio: Option<&crate::studio::Studio>,
) {
    let sc = &shared.scope;
    // (The crate's own tests inject their recordings directly, so they
    // keep the empty state.)
    if path.is_empty() && cfg!(test) {
        mail.post(None);
        sc[S_STATE].set(0.0);
        bump(shared, S_GEN);
        return;
    }
    if path.is_empty() {
        // No sample chosen: the built-in sound, so the instrument plays.
        let s = builtin_demo(host);
        if let Some(st) = studio {
            st.adopt(sample_audio(&s, host), "");
        }
        sc[S_SECONDS].set(s.len as f32 / host);
        sc[S_RATE].set(host);
        sc[S_CHANNELS].set(s.channels as f32);
        write_wave(shared, &s);
        mail.post(Some(Box::new(s)));
        sc[S_STATE].set(2.0);
        bump(shared, S_GEN);
        return;
    }
    // 1.17 (NIRUDAW's LOADING): the file being read.
    let file = std::path::Path::new(path)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    shared.set_loading(&file, -1.0);
    sc[S_STATE].set(1.0);
    bump(shared, S_GEN);
    shared.set_status("Loading sample...");
    match load_file(path, host) {
        Ok((mut w, s)) => {
            let secs = s.len as f32 / host;
            let trimmed = w.trimmed;
            let frames = s.len;
            if let Some(st) = studio {
                st.adopt(
                    crate::audio::Audio::new(host, std::mem::take(&mut w.chans)),
                    path,
                );
            }
            sc[S_SECONDS].set(secs);
            sc[S_RATE].set(w.rate as f32);
            sc[S_CHANNELS].set(s.channels as f32);
            write_wave(shared, &s);
            mail.post(Some(Box::new(s)));
            sc[S_STATE].set(2.0);
            bump(shared, S_GEN);
            let ch = if w.file_channels > 1 {
                "stereo"
            } else {
                "mono"
            };
            if trimmed {
                shared.set_status(&format!("Loaded the first {:.0} s", secs));
            } else {
                shared.set_status(&format!("{secs:.1} s, {} {ch} loaded", rate_text(w.rate)));
            }
            if let Some(st) = studio {
                st.apply_meta(path, frames);
            }
        }
        Err(e) => {
            shared.end_loading(Some(&e));
            mail.post(None);
            sc[S_STATE].set(3.0);
            bump(shared, S_GEN);
            shared.set_status(&short(&e));
        }
    }
}

/// The sample's audio as planar channels (the built-in sound for the editor).
fn sample_audio(s: &Sample, host: f32) -> crate::audio::Audio {
    let ch = (0..s.channels)
        .map(|c| (0..s.len).map(|i| s.data[i * s.channels + c]).collect())
        .collect();
    crate::audio::Audio::new(host, ch)
}

/// Start the loader thread for an instance at `host` Hz.
pub fn spawn(
    shared: Arc<Shared>,
    host: f32,
    mail: Arc<Mailbox<Sample>>,
    studio: Option<Arc<crate::studio::Studio>>,
) -> Loader {
    let quit = Arc::new(AtomicBool::new(false));
    let q = quit.clone();
    let done = Arc::new(std::sync::atomic::AtomicU64::new(u64::MAX));
    let done_w = done.clone();
    // 1.17: loading until the loader's first pass is done (a host never
    // sees the instance ready before its sample was read).
    shared.watch_loading();
    // 1.7.0 timing: the sample the instance was made with (a project's,
    // a preset's) keeps its trigger; one loaded later may become a drum
    // (`auto_drum`). Read here, not in the thread: a thread that starts
    // late on a busy machine would take a sample set after `new` for the
    // one it was made with.
    let made_with = shared.string(0);
    let trigger0 = shared.get(TRIGGER);
    let run = move || {
        let mut seen = u64::MAX;
        // Not a possible path: the first pass always loads (the built-in
        // sound when no sample is set).
        let mut loaded = if cfg!(test) {
            String::new()
        } else {
            String::from("\0")
        };
        let mut rest = niruaudio::idle::Backoff::new(Duration::from_millis(20));
        // A trigger changed while it runs was chosen.
        let mut trigger = trigger0;
        while !q.load(Ordering::Acquire) {
            let t = shared.get(TRIGGER);
            if t != trigger {
                trigger = t;
                if shared.string(STR_TRIGGER_SET) != "1" {
                    shared.set_string(STR_TRIGGER_SET, "1");
                }
            }
            let g = shared.strings_gen.load(Ordering::Acquire);
            let busy = g != seen;
            if g != seen {
                seen = g;
                let path = shared.string(0);
                if path != loaded {
                    loaded = path.clone();
                    // The studio put its own file there (an edit written,
                    // a save): it already plays.
                    let own = studio.as_ref().is_some_and(|s| {
                        let mut p = s.posted_path.lock().unwrap_or_else(|e| e.into_inner());
                        if *p == path {
                            p.clear();
                            true
                        } else {
                            false
                        }
                    });
                    if !own {
                        load_slot(&shared, &path, host, &mail, studio.as_deref());
                        if path != made_with && auto_drum(&shared) {
                            trigger = shared.get(TRIGGER);
                        }
                    }
                }
                done_w.store(seen, Ordering::Release);
                shared.settle_loading(g);
            }
            mail.collect();
            rest.pause(busy);
        }
    };
    if std::thread::Builder::new()
        .name("nirusample-loader".into())
        .spawn(run)
        .is_err()
    {
        quit.store(true, Ordering::Release);
    }
    Loader { quit, done }
}

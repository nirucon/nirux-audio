// 1.10.0 texture
//! Texture clip effects: REVERSE REVERB, TAPE STOP, TAPE START, VARISPEED,
//! FREEZE and LOFI. Like the other clip effects (`clipfx`) they render
//! offline into a new take of a clip or of a selection; this file is only
//! the sound.
//!
//! - Reverse reverb: the audio backwards through NIRUVERB's reverb (wet
//!   only), the result backwards again, so every sound gets a swell into
//!   it. The swell starts before the audio: `pre` is what lies there
//!   (silence before a clip, the clip's own audio before a selection).
//! - Tape stop and tape start: the speed ramps down to a stop at the end
//!   (or up from a stop at the start) along a motor curve, read with a
//!   band-limited windowed-sinc interpolator, so pitch and speed move
//!   together without zipper noise.
//! - Varispeed: pitch and length together like a tape machine, through
//!   the clip effects' windowed-sinc resampler (anti-aliased when faster).
//! - Freeze: a moment held as an endless texture: its spectrum (averaged
//!   and slowly wandering through the moment) with random phases, or a
//!   dense cloud of grains read from it, with a slow pitch drift.
//! - Lofi: NIRUTAPE's tape (wow and flutter, hiss, wear), NIRULOFI's old
//!   sampler (bits, rate, anti-alias) and media, and a dull top.
//!
//! Everything random is seeded, so a render repeats bit for bit; no result
//! has a NaN, a denormal or a click where it starts or ends abruptly.
use crate::clipfx::{hann, ClipFx, Rng, MAX_MINUTES};
use niruaudio::dsp::fft::{Complex, Fft};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

/// REVERSE REVERB's spaces: the names and NIRUVERB's space index.
pub const SPACES: [(&str, usize); 5] = [
    ("PLATE", 2),
    ("HALL", 3),
    ("CATHEDRAL", 4),
    ("CAVE", 5),
    ("ABYSS", 6),
];

/// TAPE STOP and TAPE START's speed curves.
pub const CURVES: [&str; 3] = ["INERTIA", "LINEAR", "QUICK"];

/// LOFI's settings (one dialog). The percentages are 0..100.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lofi {
    /// Bit depth (4 to 16; 0 leaves it).
    pub bits: u8,
    /// The sample rate in kHz (`RATE_OFF_KHZ` and up leaves it).
    pub khz: f32,
    /// The filters round the rate: 0 none (grit, it aliases), 1 vintage,
    /// 2 clean (NIRULOFI's anti-alias).
    pub aa: u8,
    /// NIRULOFI's medium (its index; 0 none).
    pub medium: u8,
    /// Wow and flutter, hiss and wear (a dull, unsteady top) of NIRUTAPE.
    pub wow: f32,
    pub hiss: f32,
    pub wear: f32,
    /// A low pass in kHz (`TOP_OPEN_KHZ` and up: none).
    pub top_khz: f32,
    /// The lofi sound against the dry one.
    pub mix: f32,
}

pub const RATE_OFF_KHZ: f32 = 44.0;
pub const TOP_OPEN_KHZ: f32 = 20.0;
/// The bit depths offered (0: off).
pub const BITS: [u8; 9] = [0, 16, 14, 12, 10, 8, 6, 5, 4];
/// The anti-alias choices.
pub const AAS: [&str; 3] = ["GRIT", "VINTAGE", "CLEAN"];
/// The media offered: the names and NIRULOFI's index.
pub const MEDIA: [(&str, u8); 5] = [
    ("OFF", 0),
    ("VINYL", 1),
    ("AM RADIO", 3),
    ("VHS", 7),
    ("FILM", 6),
];

#[allow(clippy::too_many_arguments)]
const fn lofi(
    bits: u8,
    khz: f32,
    aa: u8,
    medium: u8,
    wow: f32,
    hiss: f32,
    wear: f32,
    top_khz: f32,
) -> Lofi {
    Lofi {
        bits,
        khz,
        aa,
        medium,
        wow,
        hiss,
        wear,
        top_khz,
        mix: 100.0,
    }
}

/// LOFI's presets.
pub const PRESETS: [(&str, Lofi); 5] = [
    (
        "CASSETTE DUB",
        lofi(0, RATE_OFF_KHZ, 1, 0, 35.0, 30.0, 45.0, 9.0),
    ),
    ("8-BIT", lofi(8, 11.0, 0, 0, 0.0, 0.0, 0.0, TOP_OPEN_KHZ)),
    (
        "WORN VHS",
        lofi(12, RATE_OFF_KHZ, 1, 7, 45.0, 30.0, 60.0, TOP_OPEN_KHZ),
    ),
    ("RADIO", lofi(0, 22.0, 1, 3, 10.0, 20.0, 30.0, TOP_OPEN_KHZ)),
    ("DEMO TAPE", lofi(12, 22.0, 1, 0, 25.0, 45.0, 55.0, 7.0)),
];

impl Default for Lofi {
    fn default() -> Self {
        PRESETS[0].1
    }
}

impl Lofi {
    /// Every stage off (the dry sound).
    pub fn is_empty(&self) -> bool {
        self.mix <= 0.0
            || (self.bits == 0
                && self.khz >= RATE_OFF_KHZ
                && self.medium == 0
                && self.wow <= 0.0
                && self.hiss <= 0.0
                && self.wear <= 0.0
                && self.top_khz >= TOP_OPEN_KHZ)
    }
}

/// The speed at `u` (0..1 along a TAPE STOP ramp): 1 at its start, 0 at
/// its end. INERTIA eases out of the speed and into the stop (a heavy
/// reel), LINEAR brakes evenly, QUICK drops at once and growls low.
pub fn stop_speed(curve: u8, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    match curve {
        1 => 1.0 - u,
        2 => (1.0 - u) * (1.0 - u),
        _ => 0.5 * (1.0 + (PI * u).cos()),
    }
}

/// The level at speed `s` (a stopped tape goes quiet, so the last
/// sub-audio growl and its DC fade out).
fn ramp_gain(s: f64) -> f32 {
    let x = (s / 0.12).clamp(0.0, 1.0);
    (x * x * (3.0 - 2.0 * x)) as f32
}

/// The speed varispeed plays at (semitones, clamped to -24..+12).
pub fn speed_of(semitones: f32) -> f64 {
    2f64.powf(semitones.clamp(-24.0, 12.0) as f64 / 12.0)
}

/// The frames a TAPE START ramp of `t` frames delays the rest by when it
/// starts from the very first frame (AFTER THE RAMP: DELAYED).
pub fn start_delay(curve: u8, t: usize) -> usize {
    let area: f64 = (0..t)
        .map(|k| stop_speed(curve, 1.0 - (k as f64 + 0.5) / t as f64))
        .sum();
    (t as f64 - area).round().max(0.0) as usize
}

/// The length of the result for `fx` on `n` frames with `pre` frames
/// before it (None: not a texture effect).
pub fn out_len(fx: ClipFx, n: usize, pre: usize, rate: u32) -> Option<usize> {
    let r = rate as f64;
    Some(match fx {
        ClipFx::RevVerb { .. } => n + pre,
        ClipFx::TapeStop { .. } | ClipFx::Lofi(_) => n,
        ClipFx::TapeStart {
            secs,
            curve,
            in_time,
        } => {
            if in_time {
                n
            } else {
                let t = ramp_len(secs, rate, n);
                n + start_delay(curve, t)
            }
        }
        ClipFx::Varispeed { semitones } => (n as f64 / speed_of(semitones)).round() as usize,
        ClipFx::Freeze { secs, .. } => (secs.max(0.05) as f64 * r).round() as usize,
        _ => return None,
    })
}

fn ramp_len(secs: f32, rate: u32, n: usize) -> usize {
    ((secs.max(0.0) as f64 * rate as f64).round() as usize)
        .max(2)
        .min(n.max(2))
}

/// Render texture effect `fx` over `main` (one or two channels of equal
/// length) at `rate`, `pre` the audio before it (REVERSE REVERB's swell
/// lies there; empty or silence for a clip). `whole`: a whole clip (its
/// edges fade), else a selection (an edge that runs on into the clip's
/// own audio is left as it is).
pub fn render(
    fx: ClipFx,
    main: &[Vec<f32>],
    pre: &[Vec<f32>],
    rate: u32,
    whole: bool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<Vec<f32>>, String> {
    let n = main.first().map(|c| c.len()).unwrap_or(0);
    if n == 0 || main.len() > 2 || main.iter().any(|c| c.len() != n) {
        return Err("the take is empty".into());
    }
    let rate = rate.max(8000);
    let pre_len = pre.first().map(|c| c.len()).unwrap_or(0);
    let Some(len) = out_len(fx, n, pre_len, rate) else {
        return Err("not a texture effect".into());
    };
    if len as f64 > MAX_MINUTES * 60.0 * rate as f64 {
        return Err(format!(
            "the result would be longer than {MAX_MINUTES:.0} minutes"
        ));
    }
    let fade = (rate as usize / 500).max(1);
    // Which ends fade (frames; 0: none).
    let (mut f_in, mut f_out) = (fade, fade);
    let mut out = match fx {
        ClipFx::RevVerb {
            secs,
            space,
            tone,
            dry,
        } => {
            if !whole {
                f_in = 0;
            }
            rev_verb(main, pre, rate, secs, space, tone, dry, progress)
        }
        ClipFx::TapeStop { secs, curve } => {
            if !whole {
                f_in = 0;
            }
            tape(main, rate, secs, curve, true, true, progress)
        }
        ClipFx::TapeStart {
            secs,
            curve,
            in_time,
        } => {
            if !whole && in_time {
                f_out = 0;
            }
            tape(main, rate, secs, curve, false, in_time, progress)
        }
        ClipFx::Varispeed { semitones } => {
            let ratio = 1.0 / speed_of(semitones);
            let k = main.len() as f32;
            let o = main
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut sub = |f: f32| progress((i as f32 + f) / k);
                    crate::clipfx::resample_with(c, ratio, &mut sub)
                })
                .collect();
            limit_peak(o, peak(main) * DB3)
        }
        ClipFx::Freeze {
            smear,
            drift,
            grains,
            ..
        } => {
            if n < 64 {
                return Err("the moment is too short".into());
            }
            f_in = rate as usize / 100;
            f_out = rate as usize / 10;
            let len = out_len(fx, n, 0, rate).unwrap_or(0).max(1);
            let o = if grains {
                freeze_grains(main, rate, len, smear, drift, progress)
            } else {
                freeze_spectral(main, rate, len, smear, drift, progress)
            };
            level_to(o, main)
        }
        ClipFx::Lofi(l) => {
            let o = lofi_chain(main, rate, &l, progress);
            limit_peak(o, peak(main) * DB3)
        }
        _ => return Err("not a texture effect".into()),
    };
    progress(1.0);
    for c in out.iter_mut() {
        for s in c.iter_mut() {
            if !s.is_finite() || s.abs() < 1e-30 {
                *s = 0.0;
            }
        }
        fades(c, f_in, f_out);
    }
    Ok(out)
}

/// +3 dB.
const DB3: f32 = 1.412_537_5;

fn peak(ch: &[Vec<f32>]) -> f32 {
    ch.iter().flat_map(|c| c.iter()).fold(
        0.0f32,
        |m, v| if v.is_finite() { m.max(v.abs()) } else { m },
    )
}

fn rms(ch: &[Vec<f32>]) -> f64 {
    let (mut s, mut n) = (0.0f64, 0usize);
    for c in ch {
        for v in c {
            if v.is_finite() {
                s += (*v as f64) * (*v as f64);
            }
        }
        n += c.len();
    }
    (s / n.max(1) as f64).sqrt()
}

/// The whole result turned down so its peak is at most `lim`.
fn limit_peak(mut o: Vec<Vec<f32>>, lim: f32) -> Vec<Vec<f32>> {
    let p = peak(&o);
    if p > lim && lim > 0.0 {
        let g = lim / p;
        o.iter_mut().flatten().for_each(|v| *v *= g);
    }
    o
}

/// A texture brought to the loudness of the moment it came from (its
/// peak no more than 3 dB over the moment's).
fn level_to(mut o: Vec<Vec<f32>>, from: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let (a, b) = (rms(from), rms(&o));
    if b > 1e-12 {
        let g = (a / b) as f32;
        o.iter_mut().flatten().for_each(|v| *v *= g);
    }
    limit_peak(o, peak(from) * DB3)
}

/// Fades over the first `a` and the last `b` frames (raised cosine).
fn fades(x: &mut [f32], a: usize, b: usize) {
    let len = x.len();
    let a = a.min(len / 2);
    let b = b.min(len / 2);
    for (k, v) in x.iter_mut().take(a).enumerate() {
        *v *= (0.5 - 0.5 * (PI * k as f64 / a as f64).cos()) as f32;
    }
    for (k, v) in x.iter_mut().rev().take(b).enumerate() {
        *v *= (0.5 - 0.5 * (PI * k as f64 / b as f64).cos()) as f32;
    }
}

// ------------------------------------------------------------ interpolation

/// A band-limited interpolator: a Hann-windowed sinc, 16 taps a side,
/// tabled at 1024 fractional positions (linear between them).
struct Sinc {
    table: Vec<f32>,
}

const TAPS: usize = 16;
const PHASES: usize = 1024;

impl Sinc {
    fn new() -> Sinc {
        let w = 2 * TAPS;
        let mut table = vec![0.0f32; (PHASES + 1) * w];
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            for k in 0..w {
                let d = frac - (k as f64 - TAPS as f64 + 1.0);
                let win = 0.5 + 0.5 * (PI * d / TAPS as f64).cos();
                let s = if d.abs() < 1e-12 {
                    1.0
                } else {
                    (PI * d).sin() / (PI * d)
                };
                table[p * w + k] = (s * win) as f32;
            }
        }
        Sinc { table }
    }

    /// `x` at the fractional frame `t` (outside it: silence).
    fn at(&self, x: &[f32], t: f64) -> f32 {
        let w = 2 * TAPS;
        let c = t.floor();
        let frac = t - c;
        let fp = frac * PHASES as f64;
        let p = (fp as usize).min(PHASES - 1);
        let a = (fp - p as f64) as f32;
        let r0 = &self.table[p * w..p * w + w];
        let r1 = &self.table[(p + 1) * w..(p + 1) * w + w];
        let start = c as i64 - TAPS as i64 + 1;
        let mut acc = 0.0f32;
        if start >= 0 && (start as usize + w) <= x.len() {
            let s = &x[start as usize..start as usize + w];
            for k in 0..w {
                acc += s[k] * (r0[k] + a * (r1[k] - r0[k]));
            }
        } else {
            for k in 0..w {
                let i = start + k as i64;
                if i >= 0 && (i as usize) < x.len() {
                    acc += x[i as usize] * (r0[k] + a * (r1[k] - r0[k]));
                }
            }
        }
        acc
    }
}

/// Cubic (Hermite) interpolation of `x` at `t` (grains: cheap, and their
/// pitch moves only by cents).
fn hermite(x: &[f32], t: f64) -> f32 {
    let i = t.floor() as i64;
    let f = (t - i as f64) as f32;
    let g = |k: i64| -> f32 {
        if k >= 0 && (k as usize) < x.len() {
            x[k as usize]
        } else {
            0.0
        }
    };
    let (xm, x0, x1, x2) = (g(i - 1), g(i), g(i + 1), g(i + 2));
    let c1 = 0.5 * (x1 - xm);
    let c2 = xm - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm) + 1.5 * (x0 - x1);
    ((c3 * f + c2) * f + c1) * f + x0
}

// ------------------------------------------------------------ tape

/// TAPE STOP (`stop`) or TAPE START over the channels: the ramp is `secs`
/// long (at most the whole take). A stop keeps the length (what the slower
/// tape no longer reaches is gone); a start `in_time` reaches the audio's
/// own timing at the ramp's end (it starts a little into the audio), else
/// it starts at the very first frame and the rest comes that much later.
fn tape(
    main: &[Vec<f32>],
    rate: u32,
    secs: f32,
    curve: u8,
    stop: bool,
    in_time: bool,
    progress: &mut dyn FnMut(f32),
) -> Vec<Vec<f32>> {
    let n = main[0].len();
    let t = ramp_len(secs, rate, n);
    let speeds: Vec<f64> = (0..t)
        .map(|k| {
            let u = (k as f64 + 0.5) / t as f64;
            stop_speed(curve, if stop { u } else { 1.0 - u })
        })
        .collect();
    let area: f64 = speeds.iter().sum();
    let sinc = Sinc::new();
    let k = main.len() as f32;
    let mut out = Vec::new();
    for (ci, x) in main.iter().enumerate() {
        let y = if stop {
            let mut y = x.clone();
            let i0 = n - t;
            let mut p = i0 as f64;
            for (j, s) in speeds.iter().enumerate() {
                y[i0 + j] = sinc.at(x, p) * ramp_gain(*s);
                p += s;
            }
            y
        } else if in_time {
            let mut y = x.clone();
            let mut p = t as f64 - area;
            for (j, s) in speeds.iter().enumerate() {
                y[j] = sinc.at(x, p) * ramp_gain(*s);
                p += s;
            }
            y
        } else {
            let d = start_delay(curve, t);
            let scale = (t - d) as f64 / area.max(1e-9);
            let mut y = vec![0.0f32; n + d];
            let mut p = 0.0f64;
            for (j, s) in speeds.iter().enumerate() {
                y[j] = sinc.at(x, p) * ramp_gain(*s);
                p += s * scale;
            }
            let from = t - d;
            y[t..].copy_from_slice(&x[from..]);
            y
        };
        out.push(y);
        progress((ci + 1) as f32 / k);
    }
    out
}

// ------------------------------------------------------------ reverse reverb

/// REVERSE REVERB: `secs` of swell into every sound of `main`, laid over
/// the last frames of `pre` (up to `secs` of it is used) and the start of
/// `main`. `space` indexes `SPACES`, `tone` 0 dark to 1 bright, `dry` the
/// level of `main` itself (0..1). The swell is normalized to the audio's
/// peak (-3 dB), and the sum kept within 3 dB over it.
#[allow(clippy::too_many_arguments)]
fn rev_verb(
    main: &[Vec<f32>],
    pre: &[Vec<f32>],
    rate: u32,
    secs: f32,
    space: u8,
    tone: f32,
    dry: f32,
    progress: &mut dyn FnMut(f32),
) -> Vec<Vec<f32>> {
    use niruaudio::engines::verb::params as vp;
    use niruaudio::engines::verb::reverb::Reverb;
    let nch = main.len();
    let n = main[0].len();
    let l = ((secs.clamp(0.1, 30.0) as f64 * rate as f64).round() as usize).max(1);
    let pre_all = pre.first().map(|c| c.len()).unwrap_or(0);
    let p = pre_all.min(l);
    let tone = tone.clamp(0.0, 1.0);
    let dry = dry.clamp(0.0, 1.0);
    let mut v = vp::defaults();
    v[vp::SPACE] = SPACES[(space as usize).min(SPACES.len() - 1)].1 as f32;
    v[vp::DECAY] = (secs * 1000.0).clamp(200.0, 60000.0);
    v[vp::SIZE] = 70.0;
    v[vp::PREDELAY] = 0.0;
    v[vp::LOW_DECAY] = 100.0;
    v[vp::HIGH_DECAY] = 25.0 + 55.0 * tone;
    v[vp::EARLY] = 35.0;
    v[vp::MODULATION] = 40.0;
    v[vp::PITCH] = 0.0;
    v[vp::FREEZE] = 0.0;
    v[vp::DUCKING] = 0.0;
    v[vp::DRIVE] = 0.0;
    v[vp::WIDTH] = 100.0;
    v[vp::LOW_CUT] = 90.0;
    v[vp::HIGH_CUT] = 2000.0 * 6f32.powf(tone);
    v[vp::MIX] = 100.0;
    v[vp::OUTPUT] = 0.0;
    v[vp::SWELL] = 0.0;
    let mut rv = Reverb::new(rate as f32);
    // Settle the reverb's controls on silence first.
    let mut zl = vec![0.0f32; 512];
    let mut zr = vec![0.0f32; 512];
    for _ in 0..(rate as usize / 4).div_ceil(512) {
        rv.process(&v, None, &mut zl, &mut zr);
        zl.fill(0.0);
        zr.fill(0.0);
    }
    // The audio backwards, then silence for the tail.
    let total = n + l;
    let mut wl = vec![0.0f32; total];
    let mut wr = vec![0.0f32; total];
    let right = &main[nch.min(2) - 1];
    for i in 0..n {
        wl[i] = main[0][n - 1 - i];
        wr[i] = right[n - 1 - i];
    }
    let blocks = total.div_ceil(512);
    for (b, (a, c)) in wl.chunks_mut(512).zip(wr.chunks_mut(512)).enumerate() {
        rv.process(&v, None, a, c);
        if b % 64 == 0 {
            progress(0.9 * b as f32 / blocks as f32);
        }
    }
    wl.reverse();
    wr.reverse();
    // Frame j of the result is time j - p of `main`: the wet's l + j - p.
    let out_len = p + n;
    let off = l - p;
    let wet: Vec<Vec<f32>> = if nch == 1 {
        vec![(0..out_len)
            .map(|j| 0.5 * (wl[off + j] + wr[off + j]))
            .collect()]
    } else {
        vec![
            wl[off..off + out_len].to_vec(),
            wr[off..off + out_len].to_vec(),
        ]
    };
    let dry_of = |c: usize, j: usize| -> f32 {
        if j < p {
            pre.get(c)
                .or(pre.first())
                .map(|x| x[pre_all - p + j])
                .unwrap_or(0.0)
        } else {
            main[c][j - p] * dry
        }
    };
    let in_peak = peak(main);
    let all_peak = in_peak.max(if p > 0 { peak(pre) } else { 0.0 });
    let wet_peak = peak(&wet);
    let mut g = if wet_peak > 1e-9 {
        0.7 * in_peak / wet_peak
    } else {
        0.0
    };
    let lim = (all_peak * DB3).min(1.0).max(all_peak);
    // A swell cut short (the project's or the clip's start) fades in.
    let fin = (rate as usize / 50).min(out_len);
    let wet_gain = |j: usize| -> f32 {
        if j < fin {
            (0.5 - 0.5 * (PI * j as f64 / fin as f64).cos()) as f32
        } else {
            1.0
        }
    };
    for _ in 0..12 {
        let mut pk = 0.0f32;
        for (c, w) in wet.iter().enumerate() {
            for (j, s) in w.iter().enumerate() {
                pk = pk.max((dry_of(c, j) + g * wet_gain(j) * s).abs());
            }
        }
        if pk <= lim || g <= 0.0 {
            break;
        }
        g *= 0.97 * (lim / pk).max(0.25);
    }
    progress(0.98);
    wet.iter()
        .enumerate()
        .map(|(c, w)| {
            w.iter()
                .enumerate()
                .map(|(j, s)| dry_of(c, j) + g * wet_gain(j) * s)
                .collect()
        })
        .collect()
}

// ------------------------------------------------------------ freeze

/// The pitch drift in cents at output time `t` (seconds): two slow
/// waves with seeded phases, within +-`cents`.
fn drift_at(cents: f32, t: f64, ph: (f64, f64)) -> f64 {
    cents as f64 * (0.65 * (TAU * t / 7.3 + ph.0).sin() + 0.35 * (TAU * t / 2.9 + ph.1).sin())
}

/// SPECTRAL FREEZE: the moment's spectrum (per frame, and its power
/// average) held for `len` frames with random phases shared by the
/// channels (the image stays). `smear` 0..1 blends from a slow walk
/// through the moment's frames to the still average and blurs the bins;
/// `drift` moves the pitch by up to that many cents.
fn freeze_spectral(
    moment: &[Vec<f32>],
    rate: u32,
    len: usize,
    smear: f32,
    drift: f32,
    progress: &mut dyn FnMut(f32),
) -> Vec<Vec<f32>> {
    let smear = smear.clamp(0.0, 1.0);
    let w = ((rate as f64 * 0.1) as usize)
        .next_power_of_two()
        .clamp(2048, 16384);
    let half = w / 2;
    let bins = half + 1;
    let m = moment[0].len();
    let g = m.min(w).max(64);
    let mut hop_a = (g / 4).max(1);
    if m > g && (m - g) / hop_a + 1 > 400 {
        hop_a = (m - g) / 399 + 1;
    }
    let nf = if m <= g { 1 } else { (m - g) / hop_a + 1 };
    let ww = hann(w);
    let wg = hann(g);
    let e_w: f64 = ww.iter().map(|v| (*v as f64).powi(2)).sum();
    let e_g: f64 = wg.iter().map(|v| (*v as f64).powi(2)).sum();
    let norm_a = (e_w / e_g.max(1e-9)).sqrt() as f32;
    let fft = Fft::new(w);
    let mut buf = vec![Complex::ZERO; w];
    let nch = moment.len();
    // [frame][channel][bin] magnitudes.
    let mut frames = vec![vec![vec![0.0f32; bins]; nch]; nf];
    let lead = (w - g) / 2;
    for (fi, fr) in frames.iter_mut().enumerate() {
        let s0 = fi * hop_a;
        for (c, x) in moment.iter().enumerate() {
            buf.fill(Complex::ZERO);
            for k in 0..g {
                let v = x.get(s0 + k).copied().unwrap_or(0.0);
                buf[lead + k] = Complex::new(v * wg[k], 0.0);
            }
            fft.forward(&mut buf);
            for k in 0..bins {
                fr[c][k] = buf[k].norm_sqr().sqrt() * norm_a;
            }
        }
    }
    // The bins blurred (in power) as far as the smear goes.
    let radius = (smear * 6.0).round() as usize;
    let blur = |x: &mut Vec<f32>| {
        if radius == 0 {
            return;
        }
        let p: Vec<f64> = x.iter().map(|v| (*v as f64).powi(2)).collect();
        let mut pre = vec![0.0f64; p.len() + 1];
        for (i, v) in p.iter().enumerate() {
            pre[i + 1] = pre[i] + v;
        }
        for (k, o) in x.iter_mut().enumerate() {
            let a = k.saturating_sub(radius);
            let b = (k + radius + 1).min(p.len());
            *o = ((pre[b] - pre[a]) / (b - a) as f64).sqrt() as f32;
        }
    };
    for fr in frames.iter_mut() {
        for c in fr.iter_mut() {
            blur(c);
        }
    }
    let avg: Vec<Vec<f32>> = (0..nch)
        .map(|c| {
            (0..bins)
                .map(|k| {
                    let s: f64 = frames.iter().map(|f| (f[c][k] as f64).powi(2)).sum();
                    (s / nf as f64).sqrt() as f32
                })
                .collect()
        })
        .collect();
    let hop = w / 4;
    // Frame j starts at j * hop - (w - hop): sample 0 is fully covered.
    let back = w - hop;
    let nout = (len + back).div_ceil(hop) + 1;
    let mut out = vec![vec![0.0f32; len + 2 * w]; nch];
    let mut rng = Rng(0x5eed_f00d_d1ce_b00c);
    let ph = (TAU * rng.next() as f64, TAU * rng.next() as f64);
    let mut phases = vec![Complex::ZERO; bins];
    let mut mag = vec![0.0f32; bins];
    let period = 8.0 * rate as f64;
    for j in 0..nout {
        let o = j * hop;
        let t_out = o as f64 - back as f64 + half as f64;
        // Where in the moment (a slow walk there and back).
        let pos = (nf - 1) as f64 * 0.5 * (1.0 - (TAU * t_out.max(0.0) / period).cos());
        let (fa, fb) = (pos.floor() as usize, (pos.ceil() as usize).min(nf - 1));
        let fw = (pos - fa as f64) as f32;
        let ratio = 2f64.powf(drift_at(drift, t_out / rate as f64, ph) / 1200.0);
        for p in phases.iter_mut() {
            let a = std::f32::consts::TAU * rng.next();
            *p = Complex::new(a.cos(), a.sin());
        }
        for c in 0..nch {
            for k in 0..bins {
                let a = frames[fa][c][k];
                let b = frames[fb][c][k];
                let f = a + (b - a) * fw;
                mag[k] = ((1.0 - smear) * f * f + smear * avg[c][k] * avg[c][k]).sqrt();
            }
            for k in 0..=half {
                // The pitch drift: bin k reads the bin k / ratio.
                let src = k as f64 / ratio;
                let i = src.floor() as usize;
                let m = if i + 1 < bins {
                    let fr = (src - i as f64) as f32;
                    mag[i] + (mag[i + 1] - mag[i]) * fr
                } else {
                    0.0
                };
                let v = Complex::new(m * phases[k].re, m * phases[k].im);
                buf[k] = v;
                if k > 0 && k < half {
                    buf[w - k] = v.conj();
                }
            }
            buf[0] = Complex::ZERO;
            buf[half].im = 0.0;
            fft.inverse(&mut buf);
            let dst = &mut out[c];
            for k in 0..w {
                dst[o + k] += buf[k].re * ww[k] / 1.5;
            }
        }
        if j % 32 == 0 {
            progress(j as f32 / nout as f32);
        }
    }
    for c in out.iter_mut() {
        c.drain(..back);
        c.truncate(len);
    }
    out
}

/// GRAIN CLOUD: about 14 overlapping grains at a time read from random
/// places in the moment (40 to 250 ms long as `smear` goes up), each a
/// few cents off within `drift`, for `len` frames.
fn freeze_grains(
    moment: &[Vec<f32>],
    rate: u32,
    len: usize,
    smear: f32,
    drift: f32,
    progress: &mut dyn FnMut(f32),
) -> Vec<Vec<f32>> {
    let m = moment[0].len();
    let gl = (((0.04 + 0.21 * smear.clamp(0.0, 1.0) as f64) * rate as f64) as usize)
        .min(m)
        .max(32);
    let win = hann(gl);
    let spacing = gl as f64 / 14.0;
    let mut rng = Rng(0x0ddb_a11c_1a55_1c00);
    let mut out = vec![vec![0.0f32; len]; moment.len()];
    let mut t = -(gl as f64);
    let mut next_report = 0.0;
    while t < len as f64 {
        let cents = drift as f64 * (2.0 * rng.next() as f64 - 1.0);
        let ratio = 2f64.powf(cents / 1200.0);
        let span = (gl as f64 * ratio).ceil() + 2.0;
        let room = (m as f64 - span).max(0.0);
        let s0 = room * rng.next() as f64;
        let onset = t.round() as i64;
        for (c, x) in moment.iter().enumerate() {
            let dst = &mut out[c];
            for (i, wv) in win.iter().enumerate() {
                let o = onset + i as i64;
                if o < 0 {
                    continue;
                }
                if o as usize >= len {
                    break;
                }
                dst[o as usize] += wv * hermite(x, s0 + i as f64 * ratio);
            }
        }
        t += spacing * (0.5 + rng.next() as f64);
        if t > next_report {
            progress((t / len as f64).clamp(0.0, 1.0) as f32);
            next_report = t + len as f64 / 50.0;
        }
    }
    out
}

// ------------------------------------------------------------ lofi

/// LOFI: tape, sampler, medium and top, the dry sound mixed back as
/// `mix` says, lined up to the frame (the chain's delay measured first
/// on a probe and taken out).
fn lofi_chain(
    main: &[Vec<f32>],
    rate: u32,
    f: &Lofi,
    progress: &mut dyn FnMut(f32),
) -> Vec<Vec<f32>> {
    let n = main[0].len();
    let mix = (f.mix / 100.0).clamp(0.0, 1.0);
    if mix <= 0.0 || f.is_empty() {
        return main.to_vec();
    }
    let lat = lofi_latency(rate, f);
    let mut l = main[0].clone();
    let mut r = main[main.len().min(2) - 1].clone();
    l.resize(n + lat, 0.0);
    r.resize(n + lat, 0.0);
    lofi_run(rate, f, true, &mut l, &mut r, progress);
    let wet = [&l[lat..lat + n], &r[lat..lat + n]];
    main.iter()
        .enumerate()
        .map(|(c, d)| {
            (0..n)
                .map(|i| {
                    let w = if main.len() == 1 {
                        0.5 * (wet[0][i] + wet[1][i])
                    } else {
                        wet[c][i]
                    };
                    d[i] * (1.0 - mix) + w * mix
                })
                .collect()
        })
        .collect()
}

/// The frames the chain delays a sound by (cross-correlation of a short
/// pulse through it, with no noise).
fn lofi_latency(rate: u32, f: &Lofi) -> usize {
    let n = 16384usize;
    let at = 8192usize;
    let sigma = rate as f64 * 0.0007;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let d = (i as f64 - at as f64) / sigma;
            (0.5 * (-0.5 * d * d).exp()) as f32
        })
        .collect();
    let (mut l, mut r) = (x.clone(), x.clone());
    lofi_run(rate, f, false, &mut l, &mut r, &mut |_| {});
    let reach = (6.0 * sigma) as usize;
    let (a, b) = (at - reach, at + reach);
    let mut best = (0usize, f64::MIN);
    for lag in 0..2048usize {
        let s: f64 = (a..b)
            .map(|i| x[i] as f64 * (l.get(i + lag).copied().unwrap_or(0.0) as f64))
            .sum();
        if s > best.1 {
            best = (lag, s);
        }
    }
    best.0
}

/// The lofi chain in place over a stereo pair. `noise` false leaves the
/// hiss and the media's noise out (the latency probe).
fn lofi_run(
    rate: u32,
    f: &Lofi,
    noise: bool,
    l: &mut [f32],
    r: &mut [f32],
    progress: &mut dyn FnMut(f32),
) {
    let sr = rate as f32;
    let n = l.len();
    let block = 512;
    // NIRUTAPE: wow and flutter, hiss, wear.
    if f.wow > 0.0 || f.hiss > 0.0 || f.wear > 0.0 {
        use niruaudio::engines::tape::params as tp;
        let mut v: Vec<f32> = tp::PARAMS.iter().map(|p| p.default).collect();
        v[tp::INPUT] = 0.0;
        v[tp::DRIVE] = 20.0 + 0.4 * f.wear.clamp(0.0, 100.0);
        v[tp::TAPE] = 0.0;
        v[tp::SPEED] = 0.0;
        v[tp::AGE] = f.wear.clamp(0.0, 100.0);
        v[tp::WOW] = f.wow.clamp(0.0, 100.0);
        v[tp::HISS] = if noise { f.hiss.clamp(0.0, 100.0) } else { 0.0 };
        v[tp::MIX] = 100.0;
        v[tp::OUTPUT] = 0.0;
        v[tp::AUTO_GAIN] = 1.0;
        let mut t = niruaudio::engines::tape::tape::Tape::new(sr);
        let blocks = n.div_ceil(block).max(1);
        for (b, (a, c)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
            t.process(&v, 2, a, c);
            if b % 256 == 0 {
                progress(0.6 * b as f32 / blocks as f32);
            }
        }
    }
    // NIRULOFI's sampler: bits and rate.
    if f.bits > 0 || f.khz < RATE_OFF_KHZ {
        let mut s = nirulofi::sampler::Sampler::new(sr);
        let rate_hz = if f.khz < RATE_OFF_KHZ {
            f.khz.clamp(2.0, 48.0) * 1000.0
        } else {
            sr
        };
        let bits = if f.bits == 0 {
            24.0
        } else {
            f.bits.clamp(2, 16) as f32
        };
        s.set(rate_hz, bits, (f.aa as usize).min(2));
        s.process(l, r);
    }
    progress(0.7);
    // NIRULOFI's medium.
    if f.medium != 0 {
        use nirulofi::params as lp;
        let mut v: Vec<f32> = lp::PARAMS.iter().map(|p| p.default).collect();
        v[lp::MEDIUM] = f.medium as f32;
        v[lp::AGE] = f.wear.clamp(0.0, 100.0);
        v[lp::DRIFT] = 0.6 * f.wow.clamp(0.0, 100.0);
        v[lp::SPEAKER] = 0.0;
        v[lp::BITS] = 0.0;
        v[lp::RATE] = lp::RATE_OFF;
        v[lp::DROPOUT] = 0.0;
        v[lp::STUTTER] = 0.0;
        v[lp::STRETCH] = 0.0;
        v[lp::NOISE] = if noise && f.hiss > 0.0 {
            -30.0 + 0.3 * f.hiss.clamp(0.0, 100.0)
        } else {
            lp::PARAMS[lp::NOISE].min
        };
        v[lp::MIX] = 100.0;
        v[lp::OUTPUT] = 0.0;
        v[lp::NOISE_MODE] = lp::NM_ALWAYS as f32;
        let mut e = nirulofi::engine::Engine::new(sr.max(8000.0));
        let tr = niruaudio::plugin::Transport::default();
        let mut at = 0usize;
        let blocks = n.div_ceil(block).max(1);
        for (b, (a, c)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
            e.process(&v, &tr, at, a, c, None);
            at += a.len();
            if b % 256 == 0 {
                progress(0.7 + 0.25 * b as f32 / blocks as f32);
            }
        }
    }
    // A dull top.
    if f.top_khz < TOP_OPEN_KHZ {
        use niruaudio::dsp::{Biquad, Shape};
        let fc = (f.top_khz.max(1.0) * 1000.0).min(sr * 0.45);
        for x in [&mut *l, &mut *r] {
            let mut a = Biquad::default();
            let mut b = Biquad::default();
            a.design(Shape::LowPass, sr, fc, 0.54, 0.0);
            b.design(Shape::LowPass, sr, fc, 1.31, 0.0);
            for v in x.iter_mut() {
                *v = b.tick(a.tick(*v));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [u32; 3] = [44_100, 48_000, 96_000];

    fn sine(f: f64, secs: f64, rate: u32, amp: f32) -> Vec<f32> {
        (0..(secs * rate as f64) as usize)
            .map(|i| amp * (TAU * f * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    /// A guitar-like pluck train (decaying harmonics), a bass-like low
    /// note and drum-like hits (noise bursts with a pitched thump), mixed.
    fn material(rate: u32, secs: f64, seed: u64) -> Vec<f32> {
        let n = (secs * rate as f64) as usize;
        let r = rate as f64;
        let mut rng = Rng(seed | 1);
        let mut x = vec![0.0f32; n];
        let beat = (0.5 * r) as usize;
        let mut at = 0;
        let notes = [110.0, 146.8, 164.8, 98.0];
        let mut k = 0;
        while at < n {
            let f0 = notes[k % notes.len()];
            for i in 0..(beat * 2).min(n - at) {
                let t = i as f64 / r;
                let e = (-t * 3.0).exp();
                let mut s = 0.0;
                for h in 1..6 {
                    s += (TAU * f0 * 2.0 * h as f64 * t).sin() / h as f64;
                }
                x[at + i] += (0.18 * e * s) as f32;
                // The bass under it.
                x[at + i] += (0.15 * (-t * 1.2).exp() * (TAU * f0 * 0.5 * t).sin()) as f32;
            }
            // A hit on every beat.
            for i in 0..(0.12 * r) as usize {
                if at + i >= n {
                    break;
                }
                let t = i as f64 / r;
                let e = (-t * 40.0).exp();
                let noise = 2.0 * rng.next() as f64 - 1.0;
                x[at + i] +=
                    (0.25 * e * (noise * 0.6 + (TAU * 60.0 * t * (1.0 + 2.0 * e)).sin())) as f32;
            }
            at += beat;
            k += 1;
        }
        x
    }

    /// The largest sample-to-sample step against the signal's own
    /// largest step (a click is a step far above the material's own).
    fn worst_jump(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    }

    fn hash(ch: &[Vec<f32>]) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for c in ch {
            for v in c {
                for b in v.to_bits().to_le_bytes() {
                    h ^= b as u64;
                    h = h.wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        h
    }

    fn clean(ch: &[Vec<f32>]) {
        for c in ch {
            for v in c {
                assert!(v.is_finite(), "a NaN");
                assert!(*v == 0.0 || v.abs() >= 1e-30, "a denormal");
            }
        }
    }

    /// The frequency over x[a..b] from its zero crossings (rising).
    fn freq(x: &[f32], a: usize, b: usize, rate: u32) -> f64 {
        let ups: Vec<f64> = (a.max(1)..b.min(x.len()))
            .filter(|&i| x[i - 1] <= 0.0 && x[i] > 0.0)
            .map(|i| {
                let (p, q) = (x[i - 1] as f64, x[i] as f64);
                i as f64 - 1.0 + p.abs() / (p.abs() + q.abs())
            })
            .collect();
        if ups.len() < 2 {
            return 0.0;
        }
        (ups.len() - 1) as f64 * rate as f64 / (ups[ups.len() - 1] - ups[0])
    }

    fn all() -> Vec<ClipFx> {
        vec![
            ClipFx::RevVerb {
                secs: 2.0,
                space: 1,
                tone: 0.3,
                dry: 1.0,
            },
            ClipFx::TapeStop {
                secs: 1.0,
                curve: 0,
            },
            ClipFx::TapeStart {
                secs: 0.5,
                curve: 0,
                in_time: true,
            },
            ClipFx::TapeStart {
                secs: 0.5,
                curve: 1,
                in_time: false,
            },
            ClipFx::Varispeed { semitones: -5.0 },
            ClipFx::Varispeed { semitones: 7.3 },
            ClipFx::Freeze {
                at: 0,
                grab_ms: 300.0,
                secs: 3.0,
                smear: 0.5,
                drift: 15.0,
                grains: false,
            },
            ClipFx::Freeze {
                at: 0,
                grab_ms: 300.0,
                secs: 3.0,
                smear: 0.5,
                drift: 15.0,
                grains: true,
            },
            ClipFx::Lofi(PRESETS[0].1),
            ClipFx::Lofi(PRESETS[1].1),
            ClipFx::Lofi(PRESETS[2].1),
            ClipFx::Lofi(PRESETS[3].1),
            ClipFx::Lofi(PRESETS[4].1),
        ]
    }

    /// Every effect at every rate, mono and stereo: the length it says,
    /// no NaN or denormal, no click (no step over the material's own
    /// largest step plus a margin; the ends fade from and to silence),
    /// the peak at most 3 dB over the input's, and the same render twice.
    #[test]
    fn every_texture_is_clean_sane_and_repeatable() {
        for rate in RATES {
            let x = material(rate, 4.0, 7);
            let y: Vec<f32> = material(rate, 4.0, 11).iter().map(|v| v * 0.8).collect();
            let own = worst_jump(&x).max(worst_jump(&y));
            let in_peak = peak(&[x.clone(), y.clone()]);
            for chans in [vec![x.clone()], vec![x.clone(), y.clone()]] {
                for fx in all() {
                    let src: Vec<Vec<f32>> = if matches!(fx, ClipFx::Freeze { .. }) {
                        chans
                            .iter()
                            .map(|c| c[..(0.3 * rate as f64) as usize].to_vec())
                            .collect()
                    } else {
                        chans.clone()
                    };
                    let a = render(fx, &src, &[], rate, true, &mut |_| {}).unwrap();
                    let b = render(fx, &src, &[], rate, true, &mut |_| {}).unwrap();
                    assert_eq!(hash(&a), hash(&b), "{fx:?} at {rate}: not repeatable");
                    assert_eq!(a.len(), chans.len(), "{fx:?}");
                    let want = out_len(fx, src[0].len(), 0, rate).unwrap();
                    assert_eq!(a[0].len(), want, "{fx:?} at {rate}");
                    clean(&a);
                    let pk = peak(&a);
                    assert!(
                        pk <= in_peak * DB3 * 1.001,
                        "{fx:?} at {rate}: peak {pk} vs {in_peak}"
                    );
                    assert!(pk > in_peak * 0.1, "{fx:?} at {rate}: nearly silent ({pk})");
                    for c in &a {
                        assert!(
                            c[0].abs() < 0.01 && c[c.len() - 1].abs() < 0.01,
                            "{fx:?}: ends"
                        );
                        // Hiss and bit steps are not clicks: lofi's own
                        // grit gets a bigger margin.
                        let margin = if matches!(fx, ClipFx::Lofi(_)) {
                            2.5
                        } else {
                            1.6
                        };
                        let j = worst_jump(c);
                        assert!(
                            j <= own * margin,
                            "{fx:?} at {rate}: a step of {j} (own {own})"
                        );
                    }
                }
            }
        }
    }

    /// TAPE STOP: the pitch follows the speed curve down (440 Hz at half
    /// speed reads 220 Hz where the curve says 0.5), the part before the
    /// ramp is untouched, the length kept, the end silent.
    #[test]
    fn tape_stop_bends_the_pitch_down_along_the_curve() {
        for rate in RATES {
            let x = sine(440.0, 3.0, rate, 0.5);
            let n = x.len();
            for curve in 0..3u8 {
                let fx = ClipFx::TapeStop { secs: 2.0, curve };
                let y =
                    render(fx, std::slice::from_ref(&x), &[], rate, false, &mut |_| {}).unwrap();
                let y = &y[0];
                assert_eq!(y.len(), n);
                let t = 2 * rate as usize;
                let i0 = n - t;
                assert!(
                    y[..i0].iter().zip(&x).all(|(a, b)| a == b),
                    "untouched before"
                );
                // The output position where the speed is `s`, read over
                // a short window round it.
                for u in [0.2f64, 0.4, 0.6] {
                    let at = i0 + (u * t as f64) as usize;
                    let w = rate as usize / 40;
                    let got = freq(y, at - w / 2, at + w / 2, rate);
                    let want = 440.0 * stop_speed(curve, u);
                    let cents = 1200.0 * (got / want).log2();
                    assert!(
                        cents.abs() < 25.0,
                        "curve {curve} u {u}: {got:.1} Hz, want {want:.1}"
                    );
                }
                assert!(y[n - 1].abs() < 1e-4);
                // No zipper: the step between samples never jumps over a
                // full-speed sine's own.
                let own = worst_jump(&x);
                assert!(worst_jump(y) <= own * 1.05, "{}", worst_jump(y));
            }
        }
    }

    /// TAPE START in time: the audio after the ramp is the original to
    /// the sample (the timing kept); delayed: it is the original moved by
    /// the frames the ramp lost, and the pitch rises along the curve.
    #[test]
    fn tape_start_reaches_the_audio_in_time_or_delayed() {
        let rate = 48_000;
        let x = sine(330.0, 2.0, rate, 0.5);
        let t = rate as usize / 2;
        let y = render(
            ClipFx::TapeStart {
                secs: 0.5,
                curve: 0,
                in_time: true,
            },
            std::slice::from_ref(&x),
            &[],
            rate,
            false,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(y[0].len(), x.len());
        assert!(y[0][t..].iter().zip(&x[t..]).all(|(a, b)| a == b));
        let got = freq(&y[0], t / 2 - 600, t / 2 + 600, rate);
        let want = 330.0 * stop_speed(0, 0.5);
        assert!((1200.0 * (got / want).log2()).abs() < 25.0, "{got}");
        let fx = ClipFx::TapeStart {
            secs: 0.5,
            curve: 1,
            in_time: false,
        };
        let y = render(fx, std::slice::from_ref(&x), &[], rate, false, &mut |_| {}).unwrap();
        let d = start_delay(1, t);
        assert!(
            (d as f64 - t as f64 / 2.0).abs() < 2.0,
            "linear: half the ramp, {d}"
        );
        assert_eq!(y[0].len(), x.len() + d);
        assert!(y[0][t..y[0].len() - 200]
            .iter()
            .zip(&x[t - d..])
            .all(|(a, b)| a == b));
    }

    /// VARISPEED: pitch and length together (tape style), -24 to +12.
    #[test]
    fn varispeed_moves_pitch_and_length_together() {
        for rate in RATES {
            let x = sine(440.0, 1.0, rate, 0.5);
            for st in [-24.0f32, -12.0, -5.0, -0.3, 3.5, 12.0] {
                let s = speed_of(st);
                let y = render(
                    ClipFx::Varispeed { semitones: st },
                    std::slice::from_ref(&x),
                    &[],
                    rate,
                    true,
                    &mut |_| {},
                )
                .unwrap();
                let want_len = (x.len() as f64 / s).round() as usize;
                assert_eq!(y[0].len(), want_len, "{st}");
                let m = y[0].len();
                let got = freq(&y[0], m / 4, 3 * m / 4, rate);
                let cents = 1200.0 * (got / (440.0 * s)).log2();
                assert!(
                    cents.abs() < 3.0,
                    "{st} at {rate}: {got} ({cents:.1} cents)"
                );
            }
        }
    }

    /// REVERSE REVERB: the swell comes before the hit and grows into it,
    /// the hit itself stays where it was (the dry part follows on time),
    /// nothing after the audio; at DRY 0 only the swell is left.
    #[test]
    fn reverse_reverb_swells_into_the_hit_on_time() {
        let rate = 48_000;
        let l = 2 * rate as usize;
        let mut x = vec![0.0f32; rate as usize];
        for (i, v) in x.iter_mut().take(4800).enumerate() {
            let t = i as f64 / rate as f64;
            *v = (0.8 * (-t * 30.0).exp() * (TAU * 220.0 * t).sin()) as f32;
        }
        let pre = vec![vec![0.0f32; l]];
        let fx = ClipFx::RevVerb {
            secs: 2.0,
            space: 2,
            tone: 0.2,
            dry: 1.0,
        };
        let y = render(fx, std::slice::from_ref(&x), &pre, rate, true, &mut |_| {}).unwrap();
        let y = &y[0];
        assert_eq!(y.len(), l + x.len());
        let e = |a: usize, b: usize| {
            (y[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32).sqrt()
        };
        // It grows: each quarter of the swell louder than the one before.
        let q = l / 4;
        let parts: Vec<f32> = (0..4).map(|k| e(k * q, (k + 1) * q)).collect();
        assert!(parts.windows(2).all(|w| w[1] > w[0]), "{parts:?}");
        assert!(parts[3] > 0.005, "{parts:?}");
        // The hit is on time: what DRY adds (DRY 100 % less DRY 0 %, the
        // swell itself mostly cancels) lines up with the dry hit at
        // frame l: the cross-correlation round it peaks at lag 0.
        let fx0 = ClipFx::RevVerb {
            secs: 2.0,
            space: 2,
            tone: 0.2,
            dry: 0.0,
        };
        let y0 = render(fx0, std::slice::from_ref(&x), &pre, rate, true, &mut |_| {}).unwrap();
        let d: Vec<f32> = y.iter().zip(&y0[0]).map(|(a, b)| a - b).collect();
        let mut best = (0i64, f64::MIN);
        for lag in -50i64..=50 {
            let c: f64 = (0..4800)
                .map(|i| x[i] as f64 * d[(l as i64 + i as i64 + lag) as usize] as f64)
                .sum();
            if c > best.1 {
                best = (lag, c);
            }
        }
        assert_eq!(best.0, 0, "the hit moved");
        // After the hit's tail it is quiet (no reverb after the sound).
        assert!(e(l + 20_000, y.len()) < 0.01 * parts[3].max(1e-3) + 1e-4);
        // Only the swell.
        let fx = ClipFx::RevVerb {
            secs: 2.0,
            space: 2,
            tone: 0.2,
            dry: 0.0,
        };
        let z = render(fx, std::slice::from_ref(&x), &pre, rate, true, &mut |_| {}).unwrap();
        assert!(peak(&z) > 0.1 && peak(&z) <= 0.8 * DB3);
        assert!(z[0][l + 2000..].iter().all(|v| v.abs() < 0.2));
    }

    /// In a selection the audio before it stays as it was under the swell
    /// (no fade where it runs on), the swell is laid on it.
    #[test]
    fn reverse_reverb_in_a_selection_keeps_the_audio_before() {
        let rate = 48_000;
        let before = sine(150.0, 1.0, rate, 0.3);
        let x = material(rate, 1.0, 3);
        let fx = ClipFx::RevVerb {
            secs: 1.0,
            space: 0,
            tone: 0.5,
            dry: 1.0,
        };
        let y = render(
            fx,
            std::slice::from_ref(&x),
            std::slice::from_ref(&before),
            rate,
            false,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(y[0].len(), before.len() + x.len());
        // The first sample is the audio before's own (the swell starts at
        // -60 dB and fades in): no dip to silence where it joins.
        assert!((y[0][0] - before[0]).abs() < 1e-3);
        assert!((y[0][10] - before[10]).abs() < 1e-2);
    }

    /// FREEZE: a 300 ms moment of a chord becomes a steady 10 s texture:
    /// about the moment's level all the way (no gaps or swells), its
    /// spectrum still the chord's (the strongest partial where it was).
    #[test]
    fn freeze_holds_the_moment_steady() {
        let rate = 48_000;
        let m: Vec<f32> = (0..(0.3 * rate as f64) as usize)
            .map(|i| {
                let t = i as f64 / rate as f64;
                (0.3 * (TAU * 220.0 * t).sin() + 0.15 * (TAU * 330.0 * t).sin()) as f32
            })
            .collect();
        for grains in [false, true] {
            let fx = ClipFx::Freeze {
                at: 0,
                grab_ms: 300.0,
                secs: 10.0,
                smear: 0.4,
                drift: 0.0,
                grains,
            };
            let y = render(fx, std::slice::from_ref(&m), &[], rate, true, &mut |_| {}).unwrap();
            let y = &y[0];
            assert_eq!(y.len(), 10 * rate as usize);
            let win = rate as usize / 2;
            let rm =
                |a: usize| (y[a..a + win].iter().map(|v| v * v).sum::<f32>() / win as f32).sqrt();
            let levels: Vec<f32> = (1..18).map(|k| rm(k * win)).collect();
            let (lo, hi) = levels
                .iter()
                .fold((f32::MAX, 0.0f32), |(a, b), v| (a.min(*v), b.max(*v)));
            let mrms = rms(std::slice::from_ref(&m)) as f32;
            // Grains of one chord beat a little against each other.
            let most = if grains { 2.0 } else { 1.6 };
            assert!(hi / lo < most, "grains {grains}: {levels:?}");
            // (A cloud's peaks are higher: kept within 3 dB of the
            // moment's, it is a little quieter.)
            let floor = if grains { 0.35 } else { 0.5 };
            assert!(
                lo > mrms * floor && hi < mrms * 1.6,
                "grains {grains}: {lo} {hi} vs {mrms}"
            );
            // The 220 Hz partial is the strongest (a DFT probe).
            let probe = |f: f64| {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (i, v) in y[rate as usize..3 * rate as usize].iter().enumerate() {
                    let a = TAU * f * i as f64 / rate as f64;
                    re += *v as f64 * a.cos();
                    im += *v as f64 * a.sin();
                }
                (re * re + im * im).sqrt()
            };
            let (p220, p330, p500) = (probe(220.0), probe(330.0), probe(500.0));
            assert!(
                p220 > p330 && p330 > 3.0 * p500,
                "grains {grains}: {p220} {p330} {p500}"
            );
        }
    }

    /// LOFI: lined up with the dry sound (a mix of both does not comb):
    /// a hit lands on the same frame, within a millisecond.
    #[test]
    fn lofi_stays_on_time() {
        let rate = 48_000;
        let mut x = vec![0.0f32; rate as usize];
        for i in 0..2400 {
            let t = i as f64 / rate as f64;
            x[20_000 + i] = (0.7 * (-t * 60.0).exp() * (TAU * 180.0 * t).sin()) as f32;
        }
        for (name, p) in PRESETS {
            let y = render(
                ClipFx::Lofi(p),
                std::slice::from_ref(&x),
                &[],
                rate,
                true,
                &mut |_| {},
            )
            .unwrap();
            // Cross-correlate round the hit.
            let mut best = (0i64, f64::MIN);
            for lag in -480i64..=480 {
                let s: f64 = (20_000..22_400)
                    .map(|i| x[i] as f64 * y[0][(i as i64 + lag) as usize] as f64)
                    .sum();
                if s > best.1 {
                    best = (lag, s);
                }
            }
            assert!(best.0.abs() <= 48, "{name}: {} frames off", best.0);
        }
        // 8-BIT is audibly rougher: its error is far over the dry sound's
        // floor.
        let x = sine(200.0, 0.5, rate, 0.9);
        let y = render(
            ClipFx::Lofi(PRESETS[1].1),
            std::slice::from_ref(&x),
            &[],
            rate,
            true,
            &mut |_| {},
        )
        .unwrap();
        let err: f32 = x
            .iter()
            .zip(&y[0])
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>()
            / x.len() as f32;
        assert!(err.sqrt() > 1e-3, "{}", err.sqrt());
    }
}

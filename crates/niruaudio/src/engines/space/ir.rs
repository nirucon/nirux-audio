//! Impulse responses: shaping (start trim, decay, length, reverse),
//! loudness, analysis for the display (waveform, energy decay, RT60) and
//! the built-in spaces, generated from seeds.
use crate::dsp::{Biquad, Noise, Shape as Filter};

/// The longest response kept, in seconds.
pub const MAX_SECONDS: f32 = 20.0;
/// -60 dB in nepers: an amplitude falls by exp(-LN_1000 t / RT60).
const LN_1000: f32 = 6.907_755;

/// One (mono), two (stereo) or four (true stereo: L to L, L to R, R to L,
/// R to R) channels at one rate.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ir {
    pub ch: Vec<Vec<f32>>,
}

impl Ir {
    pub fn len(&self) -> usize {
        self.ch.iter().map(|c| c.len()).max().unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The energy of all channels at each sample.
    fn energy(&self) -> Vec<f32> {
        let mut e = vec![0.0f32; self.len()];
        for c in &self.ch {
            for (a, v) in e.iter_mut().zip(c) {
                *a += v * v;
            }
        }
        e
    }

    fn peak(&self) -> f32 {
        self.ch.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    /// Equal lengths, at most `MAX_SECONDS`, the last 10 ms faded if cut.
    pub fn tidy(&mut self, rate: f32) {
        let max = (MAX_SECONDS * rate) as usize;
        let n = self.len().min(max);
        for c in self.ch.iter_mut() {
            let cut = c.len() > n;
            c.resize(n, 0.0);
            if cut {
                fade_out(c, (0.01 * rate) as usize);
            }
            for v in c.iter_mut() {
                if !v.is_finite() {
                    *v = 0.0;
                }
            }
        }
    }

    /// Scale to unit loudness: pink noise through the response comes out
    /// at the level it went in (averaged over the outputs), so the reverb
    /// is as loud whatever the response, its colour and its shaping.
    pub fn normalise(&mut self, rate: f32) {
        let e = loudness(self, rate);
        let g = if e > 1e-20 {
            (1.0 / e.sqrt()) as f32
        } else {
            0.0
        };
        for v in self.ch.iter_mut().flatten() {
            *v *= g;
        }
    }

    /// Drop trailing samples more than 120 dB below the peak (they cost
    /// CPU and add nothing).
    pub fn strip(&mut self) {
        let floor = self.peak() * 1e-6;
        let keep = (0..self.len())
            .rev()
            .find(|&i| {
                self.ch
                    .iter()
                    .any(|c| c.get(i).is_some_and(|v| v.abs() > floor))
            })
            .map(|i| i + 1)
            .unwrap_or(1);
        for c in self.ch.iter_mut() {
            c.truncate(keep);
        }
    }
}

/// The power gain of the response for pink noise (20 Hz to 20 kHz),
/// averaged over the outputs: the energy in three bands, each weighted by
/// its share of pink noise over its share of white noise.
pub fn loudness(ir: &Ir, rate: f32) -> f64 {
    let nyq = 0.5 * rate;
    let top = 20000.0f32.min(nyq * 0.98);
    let edges = [20.0f32, 250.0, 4000.0, top];
    let total = (top / 20.0).ln();
    let outputs = if ir.ch.len() == 4 {
        2.0
    } else {
        ir.ch.len().max(1) as f64
    };
    let mut sum = 0.0f64;
    for b in 0..3 {
        let (lo, hi) = (edges[b], edges[b + 1]);
        if hi <= lo {
            continue;
        }
        let weight = ((hi / lo).ln() / total) as f64 * (nyq / (hi - lo)) as f64;
        for c in &ir.ch {
            let mut f: [Biquad; 4] = [Biquad::default(); 4];
            f[0].design(Filter::HighPass, rate, lo, 0.707, 0.0);
            f[1].design(Filter::HighPass, rate, lo, 0.707, 0.0);
            f[2].design(Filter::LowPass, rate, hi, 0.707, 0.0);
            f[3].design(Filter::LowPass, rate, hi, 0.707, 0.0);
            let lowest = b == 0;
            let highest = b == 2;
            let mut e = 0.0f64;
            // Run on past the end so the filters' own ringing is counted.
            let pad = (0.05 * rate) as usize;
            for i in 0..c.len() + pad {
                let mut x = c.get(i).copied().unwrap_or(0.0);
                if !lowest {
                    let y = f[0].tick(x);
                    x = f[1].tick(y);
                } else {
                    x = f[0].tick(x);
                }
                if !highest {
                    let y = f[2].tick(x);
                    x = f[3].tick(y);
                }
                e += (x as f64) * (x as f64);
            }
            sum += e * weight;
        }
    }
    sum / outputs
}

fn fade_out(c: &mut [f32], len: usize) {
    let n = c.len();
    let len = len.min(n).max(1);
    for (k, v) in c[n - len..].iter_mut().enumerate() {
        let t = (k as f32 + 1.0) / len as f32;
        *v *= 0.5 + 0.5 * (std::f32::consts::PI * t).cos();
    }
}

fn fade_in(c: &mut [f32], len: usize) {
    let len = len.min(c.len()).max(1);
    for (k, v) in c[..len].iter_mut().enumerate() {
        let t = k as f32 / len as f32;
        *v *= 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
    }
}

/// The shaping controls, in their parameter units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shaping {
    pub trim_ms: f32,
    pub length_pct: f32,
    pub decay_pct: f32,
    pub reverse: bool,
    /// Mono Spread: 0 to 100 %.
    pub spread_pct: f32,
}

impl Default for Shaping {
    fn default() -> Self {
        Shaping {
            trim_ms: 0.0,
            length_pct: 100.0,
            decay_pct: 100.0,
            reverse: false,
            spread_pct: 0.0,
        }
    }
}

/// The response as it plays: trimmed, its decay reshaped, shortened with a
/// faded tail, maybe reversed, then normalised.
pub fn shape(raw: &Ir, rate: f32, s: &Shaping) -> Ir {
    let mut ir = raw.clone();
    ir.tidy(rate);
    // Start: skip the direct sound or the first reflections.
    let trim = ((s.trim_ms.max(0.0) * 0.001 * rate) as usize).min(ir.len().saturating_sub(1));
    if trim > 0 {
        for c in ir.ch.iter_mut() {
            c.drain(..trim.min(c.len()));
            fade_in(c, (0.001 * rate) as usize);
        }
    }
    let f = (s.decay_pct / 100.0).clamp(0.1, 10.0);
    if (f - 1.0).abs() > 1e-3 && !ir.is_empty() {
        reshape_decay(&mut ir, rate, f);
    }
    // Length: keep the first part, fade its end.
    if s.length_pct < 99.95 {
        let n = ir.len();
        let keep = ((n as f32 * s.length_pct / 100.0) as usize)
            .max((0.01 * rate) as usize)
            .min(n);
        for c in ir.ch.iter_mut() {
            c.truncate(keep);
            let fade = ((keep as f32 * 0.3) as usize).max((0.01 * rate) as usize);
            fade_out(c, fade);
        }
    }
    // Mono Spread: a mono response (or two identical channels) made stereo
    // before a reverse, so a reversed swell still ends on a centred hit.
    if s.spread_pct > 0.05 {
        spread(&mut ir, rate, (s.spread_pct / 100.0).min(1.0));
    }
    if s.reverse {
        for c in ir.ch.iter_mut() {
            c.reverse();
            fade_out(c, (0.002 * rate) as usize);
        }
    }
    ir.strip();
    ir.normalise(rate);
    ir
}

/// Whether the response is mono: one channel, or two that are the same
/// (a mono recording saved as stereo).
pub fn is_mono(ir: &Ir) -> bool {
    match ir.ch.len() {
        1 => true,
        2 => {
            let (a, b) = (&ir.ch[0], &ir.ch[1]);
            let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
            for (x, y) in a.iter().zip(b) {
                let (x, y) = (*x as f64, *y as f64);
                ab += x * y;
                aa += x * x;
                bb += y * y;
            }
            aa > 0.0 && bb > 0.0 && ab / (aa * bb).sqrt() > 0.999 && (aa / bb - 1.0).abs() < 0.01
        }
        _ => false,
    }
}

/// The velvet-noise decorrelator: sparse signed pulses (about 1500 a
/// second) over 30 ms, falling by 20 dB, unit energy (Alary, Politis and
/// Valimaki, 2017). Its spectrum is flat on average, so the side it makes
/// has the colour of the response itself. Fixed seed: a project always
/// gets the same stereo picture.
fn velvet(rate: f32) -> Vec<(usize, f32)> {
    let mut noise = Noise::new(0x5eed_5ace);
    let seg = (rate / 1500.0).max(2.0);
    let span = 0.03 * rate;
    let mut out = Vec::new();
    let mut at = 0.0f32;
    while at < span {
        let pos = (at + (0.5 + 0.5 * noise.next()) * (seg - 1.0)) as usize;
        let sign = if noise.next() >= 0.0 { 1.0 } else { -1.0 };
        let fall = (-std::f32::consts::LN_10 * pos as f32 / span).exp(); // -20 dB at the end
        out.push((pos, sign * fall));
        at += seg;
    }
    let e: f32 = out.iter().map(|(_, w)| w * w).sum::<f32>().max(1e-12);
    for (_, w) in out.iter_mut() {
        *w /= e.sqrt();
    }
    out
}

/// Make a mono response stereo: mid = the response, side = `amount` x the
/// response through the velvet-noise decorrelator, high-passed at 180 Hz
/// (the bass stays in the middle, so left and right keep the same low
/// end) and faded in over the 15 ms after the direct sound (which stays
/// centred). The mono sum is exactly the original response.
fn spread(ir: &mut Ir, rate: f32, amount: f32) {
    if !is_mono(ir) || ir.is_empty() {
        return;
    }
    let h = std::mem::take(&mut ir.ch[0]);
    let n = h.len();
    let mut side = vec![0.0f32; n];
    for (pos, w) in velvet(rate) {
        if pos >= n {
            continue;
        }
        for (d, x) in side[pos..].iter_mut().zip(&h) {
            *d += w * x;
        }
    }
    let mut hp = [Biquad::default(); 2];
    for f in hp.iter_mut() {
        f.design(Filter::HighPass, rate, 180.0, 0.707, 0.0);
    }
    let peak = h
        .iter()
        .enumerate()
        .fold(
            (0, 0.0f32),
            |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
        )
        .0;
    let ramp = (0.015 * rate).max(1.0);
    for (i, d) in side.iter_mut().enumerate() {
        let a = hp[0].tick(*d);
        let y = hp[1].tick(a);
        let t = ((i as f32 - peak as f32) / ramp).clamp(0.0, 1.0);
        *d = y * amount * t * t * (3.0 - 2.0 * t);
    }
    let l: Vec<f32> = h.iter().zip(&side).map(|(m, s)| m + s).collect();
    let r: Vec<f32> = h.iter().zip(&side).map(|(m, s)| m - s).collect();
    ir.ch = vec![l, r];
}

/// The correlation of a stereo response's two channels after `skip`
/// samples (1 for mono).
pub fn correlation(ir: &Ir, skip: usize) -> f32 {
    if ir.ch.len() < 2 {
        return 1.0;
    }
    let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in ir.ch[0].iter().zip(&ir.ch[1]).skip(skip) {
        let (x, y) = (*x as f64, *y as f64);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    (ab / (aa * bb).sqrt().max(1e-30)) as f32
}

/// Where the response sinks into its noise floor (or its end).
fn useful_len(ir: &Ir, rate: f32) -> usize {
    let e = ir.energy();
    let w = ((0.02 * rate) as usize).max(1);
    let wins: Vec<f32> = e
        .chunks(w)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    if wins.len() < 10 {
        return ir.len();
    }
    let peak = wins.iter().cloned().fold(0.0f32, f32::max).max(1e-30);
    let tail = &wins[wins.len() * 9 / 10..];
    let floor = tail.iter().sum::<f32>() / tail.len() as f32;
    // Only a real floor (a recording): more than 50 dB under the peak is
    // clean enough to use all of it.
    let limit = (floor * 4.0).max(peak * 1e-7);
    if floor < peak * 1e-5 {
        return ir.len();
    }
    let last = wins
        .iter()
        .rposition(|v| *v > limit)
        .unwrap_or(wins.len() - 1);
    ((last + 1) * w).min(ir.len()).max(w)
}

/// Make the decay `f` times as long. Shorter: a falling envelope. Longer:
/// the decay is taken out, the late sound is continued with grains of
/// itself (random positions and signs, constant power), and the slower
/// decay is put back in.
fn reshape_decay(ir: &mut Ir, rate: f32, f: f32) {
    let t60 = rt60(ir, rate).clamp(0.03, 60.0);
    let a = LN_1000 / t60;
    if f < 1.0 {
        let k = a * (1.0 / f - 1.0) / rate;
        for c in ir.ch.iter_mut() {
            for (i, v) in c.iter_mut().enumerate() {
                *v *= (-k * i as f32).exp();
            }
        }
        return;
    }
    // The part to keep: above the noise floor and less than 54 dB down
    // (so taking the decay out lifts it by at most that).
    let n_eff = useful_len(ir, rate).min((0.9 * t60 * rate) as usize).max(2);
    let max = (MAX_SECONDS * rate) as usize;
    let new_n = ((ir.len() as f32 * f) as usize).clamp(n_eff, max.max(n_eff));
    let grain = (((0.04 * rate) as usize).next_power_of_two()).clamp(256, 8192);
    let cap = 1000.0f32; // at most +60 dB taken out of the decay
    let lift = |i: usize| (a * i as f32 / rate).exp().min(cap);
    let window: Vec<f32> = (0..grain)
        .map(|k| (std::f32::consts::PI * (k as f32 + 0.5) / grain as f32).sin())
        .collect();
    let half = grain / 2;
    let src_lo = if n_eff > 4 * grain { n_eff / 2 } else { 0 };
    let src_hi = n_eff.saturating_sub(grain).max(src_lo + 1);
    let mut rng = Noise::new(0x5eed_1234);
    for _ in 0..8 {
        rng.next();
    }
    // The same grain positions for every channel keep the stereo image.
    let mut picks = Vec::new();
    let mut start = n_eff.saturating_sub(half);
    while start < new_n {
        let u = 0.5 + 0.5 * rng.next();
        let pos = src_lo + ((src_hi - src_lo) as f32 * u) as usize;
        let sign = if rng.next() >= 0.0 { 1.0 } else { -1.0 };
        picks.push((start, pos.min(src_hi), sign));
        start += half;
    }
    for c in ir.ch.iter_mut() {
        let flat: Vec<f32> = (0..n_eff)
            .map(|i| c.get(i).copied().unwrap_or(0.0) * lift(i))
            .collect();
        let mut out = vec![0.0f32; new_n + grain];
        out[..n_eff].copy_from_slice(&flat);
        if new_n > n_eff {
            let mut cont = vec![0.0f32; new_n + grain];
            for &(at, pos, sign) in &picks {
                for k in 0..grain {
                    if at + k < cont.len() {
                        cont[at + k] += sign * window[k] * flat[(pos + k).min(n_eff - 1)];
                    }
                }
            }
            // Power-preserving crossfade over one grain at the end.
            let x0 = n_eff.saturating_sub(grain);
            for i in x0..new_n {
                let t = if i >= n_eff {
                    1.0
                } else {
                    (i - x0) as f32 / (n_eff - x0).max(1) as f32
                };
                let (s, co) = (t * std::f32::consts::FRAC_PI_2).sin_cos();
                let known = if i < n_eff { out[i] } else { 0.0 };
                out[i] = known * co + cont[i] * s;
            }
        }
        out.truncate(new_n);
        let k = a / f / rate;
        for (i, v) in out.iter_mut().enumerate() {
            *v *= (-k * i as f32).exp();
        }
        if new_n > n_eff {
            fade_out(&mut out, (0.05 * rate) as usize);
        }
        *c = out;
    }
}

/// The energy decay curve (Schroeder), in dB from 0 down, at `bins`
/// points from the start to the end.
pub fn edc_db(ir: &Ir, bins: usize) -> Vec<f32> {
    let e = ir.energy();
    let n = e.len();
    if n == 0 || bins == 0 {
        return vec![-120.0; bins];
    }
    let mut back = vec![0.0f64; n + 1];
    for i in (0..n).rev() {
        back[i] = back[i + 1] + e[i] as f64;
    }
    let total = back[0].max(1e-30);
    (0..bins)
        .map(|b| {
            let i = b * n / bins;
            (10.0 * (back[i] / total).max(1e-12).log10()) as f32
        })
        .collect()
}

/// The waveform's peak in `bins` slices, in dB under the overall peak.
pub fn wave_db(ir: &Ir, bins: usize) -> Vec<f32> {
    let n = ir.len();
    let peak = ir.peak().max(1e-12);
    (0..bins)
        .map(|b| {
            let (s, e) = (b * n / bins, ((b + 1) * n / bins).max(b * n / bins + 1));
            let m = ir
                .ch
                .iter()
                .map(|c| {
                    c[s.min(c.len())..e.min(c.len())]
                        .iter()
                        .fold(0.0f32, |m, v| m.max(v.abs()))
                })
                .fold(0.0f32, f32::max);
            (20.0 * (m / peak).max(1e-6).log10()).max(-120.0)
        })
        .collect()
}

/// The reverberation time in seconds, from the energy decay between -5
/// and -25 dB (T20), or -5 and -15 dB when it is short of range.
pub fn rt60(ir: &Ir, rate: f32) -> f32 {
    let e = ir.energy();
    let n = e.len();
    if n < 2 {
        return 0.0;
    }
    let mut back = vec![0.0f64; n + 1];
    for i in (0..n).rev() {
        back[i] = back[i + 1] + e[i] as f64;
    }
    let total = back[0].max(1e-30);
    let at = |db: f64| {
        let lim = total * 10f64.powf(db / 10.0);
        back[..n].iter().position(|v| *v <= lim)
    };
    let t = |i: usize| i as f32 / rate;
    match (at(-5.0), at(-25.0), at(-15.0)) {
        (Some(a), Some(b), _) if b > a => 3.0 * (t(b) - t(a)),
        (Some(a), _, Some(b)) if b > a => 6.0 * (t(b) - t(a)),
        _ => n as f32 / rate,
    }
}

/// A built-in space: how it decays and what it is made of.
struct Recipe {
    seed: u32,
    /// RT60 of the low (< 250 Hz), mid and high (> 4 kHz) bands, seconds.
    rt: [f32; 3],
    /// Amplitude of each band (white noise is mostly high band).
    band: [f32; 3],
    /// How long the diffuse sound takes to build up, ms.
    build_ms: f32,
    /// Early reflections: count, first and last time in ms, level.
    early: (usize, f32, f32, f32),
    /// Flutter echo between parallel walls: period in ms, level.
    flutter: (f32, f32),
    /// Ringing modes: frequency, RT60, level.
    modes: &'static [(f32, f32, f32)],
    seconds: f32,
}

const RECIPES: [Recipe; 6] = [
    // Stone Hall: a big hall of stone, warm and long, clear reflections.
    Recipe {
        seed: 101,
        rt: [3.0, 2.5, 1.4],
        band: [3.0, 1.0, 0.32],
        build_ms: 25.0,
        early: (14, 9.0, 75.0, 0.55),
        flutter: (0.0, 0.0),
        modes: &[],
        seconds: 4.2,
    },
    // Iron Tank: an empty water tank, metallic modes and a flutter.
    Recipe {
        seed: 202,
        rt: [4.6, 4.0, 2.4],
        band: [2.6, 1.2, 0.42],
        build_ms: 8.0,
        early: (26, 2.0, 32.0, 0.45),
        flutter: (11.0, 0.22),
        modes: &[
            (73.0, 5.0, 0.22),
            (119.0, 4.6, 0.2),
            (187.0, 4.2, 0.18),
            (263.0, 3.8, 0.15),
            (402.0, 3.4, 0.13),
            (611.0, 3.0, 0.11),
            (937.0, 2.5, 0.09),
            (1433.0, 2.0, 0.07),
            (2207.0, 1.6, 0.05),
        ],
        seconds: 6.0,
    },
    // Tunnel: a long concrete tunnel, dark, with a flutter between the walls.
    Recipe {
        seed: 303,
        rt: [5.2, 3.8, 1.3],
        band: [4.0, 1.0, 0.2],
        build_ms: 40.0,
        early: (10, 14.0, 220.0, 0.35),
        flutter: (27.0, 0.32),
        modes: &[],
        seconds: 6.0,
    },
    // Chamber: a small stone chamber, dense and short.
    Recipe {
        seed: 404,
        rt: [0.85, 0.7, 0.45],
        band: [2.4, 1.0, 0.36],
        build_ms: 4.0,
        early: (30, 1.5, 24.0, 0.6),
        flutter: (0.0, 0.0),
        modes: &[],
        seconds: 1.3,
    },
    // Cathedral: huge, slow and dark.
    Recipe {
        seed: 505,
        rt: [8.5, 6.8, 3.1],
        band: [3.4, 1.0, 0.22],
        build_ms: 60.0,
        early: (12, 24.0, 160.0, 0.3),
        flutter: (0.0, 0.0),
        modes: &[],
        seconds: 9.0,
    },
    // Bunker: a concrete shelter, boomy room modes and a hard flutter.
    Recipe {
        seed: 606,
        rt: [1.9, 1.7, 0.8],
        band: [3.4, 1.0, 0.26],
        build_ms: 6.0,
        early: (18, 3.0, 40.0, 0.55),
        flutter: (15.0, 0.28),
        modes: &[
            (43.0, 2.2, 0.3),
            (57.0, 2.0, 0.26),
            (71.0, 1.8, 0.2),
            (96.0, 1.6, 0.15),
        ],
        seconds: 2.6,
    },
];

/// The number of built-in spaces (Space choices 1 ..= this).
pub const BUILTINS: usize = RECIPES.len();

fn warm(seed: u32) -> Noise {
    let mut n = Noise::new(seed.wrapping_mul(2_654_435_761).max(1));
    for _ in 0..16 {
        n.next();
    }
    n
}

/// Built-in space `index` (0-based) at `rate`, stereo.
pub fn builtin(index: usize, rate: f32) -> Ir {
    generate(&RECIPES[index.min(RECIPES.len() - 1)], rate)
}

/// The dark spaces NIRUDAMB's master offers (`dark_space`). Two are
/// NIRUSPACE's own built-ins, two are made only for it (NIRUSPACE's Space
/// list is unchanged).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DarkSpace {
    /// A large underground water cistern: a slow build, sparse early
    /// reflections off water and stone, low watery modes, a long dark tail.
    Cistern,
    /// A small, low stone crypt: close, dense and dark.
    Crypt,
    /// NIRUSPACE's Iron Tank.
    IronTank,
    /// NIRUSPACE's Cathedral.
    Cathedral,
}

impl DarkSpace {
    pub const ALL: [DarkSpace; 4] = [
        DarkSpace::Cistern,
        DarkSpace::Crypt,
        DarkSpace::IronTank,
        DarkSpace::Cathedral,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DarkSpace::Cistern => "Cistern",
            DarkSpace::Crypt => "Crypt",
            DarkSpace::IronTank => "Iron Tank",
            DarkSpace::Cathedral => "Cathedral",
        }
    }
}

const CISTERN: Recipe = Recipe {
    seed: 707,
    rt: [8.6, 6.4, 2.2],
    band: [3.6, 1.0, 0.16],
    build_ms: 90.0,
    early: (7, 30.0, 260.0, 0.28),
    flutter: (0.0, 0.0),
    modes: &[
        (38.0, 7.5, 0.2),
        (51.0, 6.8, 0.18),
        (67.0, 6.0, 0.15),
        (89.0, 5.0, 0.12),
    ],
    seconds: 9.0,
};

const CRYPT: Recipe = Recipe {
    seed: 808,
    rt: [2.6, 2.0, 0.7],
    band: [3.2, 1.0, 0.18],
    build_ms: 6.0,
    early: (34, 1.5, 28.0, 0.5),
    flutter: (0.0, 0.0),
    modes: &[(62.0, 2.4, 0.18), (88.0, 2.1, 0.14), (131.0, 1.8, 0.1)],
    seconds: 3.2,
};

/// A dark space at `rate`: stereo and normalised to unit loudness, ready
/// for `Convolver::new(&ir.ch)`. Made on a loader thread (it allocates).
pub fn dark_space(kind: DarkSpace, rate: f32) -> Ir {
    match kind {
        DarkSpace::Cistern => generate(&CISTERN, rate),
        DarkSpace::Crypt => generate(&CRYPT, rate),
        DarkSpace::IronTank => builtin(1, rate),
        DarkSpace::Cathedral => builtin(4, rate),
    }
}

fn generate(r: &Recipe, rate: f32) -> Ir {
    let n = (r.seconds * rate) as usize;
    let mut ch = Vec::with_capacity(2);
    for c in 0..2u32 {
        let mut out = vec![0.0f32; n];
        let build = (r.build_ms * 0.001).max(1e-4);
        // The diffuse tail: three bands of noise, each with its own decay.
        for (b, (&rt, &gain)) in r.rt.iter().zip(&r.band).enumerate() {
            let mut g = warm(r.seed * 31 + c * 7 + b as u32 * 1013);
            let mut f1 = Biquad::default();
            let mut f2 = Biquad::default();
            let mut f3 = Biquad::default();
            match b {
                0 => {
                    f1.design(Filter::LowPass, rate, 250.0, 0.707, 0.0);
                    f2.design(Filter::LowPass, rate, 250.0, 0.707, 0.0);
                }
                1 => {
                    f1.design(Filter::HighPass, rate, 250.0, 0.707, 0.0);
                    f2.design(Filter::LowPass, rate, 4000.0, 0.707, 0.0);
                }
                _ => {
                    f1.design(Filter::HighPass, rate, 4000.0, 0.707, 0.0);
                    f2.design(Filter::LowPass, rate, 14000.0, 0.707, 0.0);
                }
            }
            f3.design(Filter::HighPass, rate, 30.0, 0.707, 0.0);
            let k = LN_1000 / rt / rate;
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 / rate;
                let env = (-k * i as f32).exp() * (1.0 - (-t / build).exp());
                *o += gain * env * f3.tick(f2.tick(f1.tick(g.next())));
            }
        }
        // Ringing modes.
        let mut g = warm(r.seed * 17 + c * 3 + 5);
        for &(freq, rt, level) in r.modes {
            let w = std::f32::consts::TAU * freq * (1.0 + 0.004 * g.next()) / rate;
            let phase = std::f32::consts::PI * g.next();
            let k = LN_1000 / rt / rate;
            for (i, o) in out.iter_mut().enumerate() {
                let t = i as f32 / rate;
                let env = (-k * i as f32).exp() * (1.0 - (-t / build).exp());
                *o += level * 0.25 * env * (w * i as f32 + phase).sin();
            }
        }
        // Early reflections and flutter, softened by a low-pass.
        let mut taps = vec![0.0f32; n];
        let (count, from, to, level) = r.early;
        for k in 0..count {
            let u = 0.5 + 0.5 * g.next();
            let ms = from + (to - from) * u * u;
            let at = (ms * 0.001 * rate) as usize;
            let fall = 1.0 - 0.6 * (ms - from) / (to - from).max(1.0);
            let sign = if g.next() >= 0.0 { 1.0 } else { -1.0 };
            if at < n {
                taps[at] +=
                    sign * level * fall * (0.7 + 0.3 * g.next()) * if k == 0 { 1.4 } else { 1.0 };
            }
        }
        let (period, level) = r.flutter;
        if period > 0.0 {
            let k = LN_1000 / r.rt[1];
            let mut t = period * 0.001 * (1.0 + 0.1 * c as f32);
            while t < r.seconds {
                let at = (t * rate) as usize;
                if at < n {
                    taps[at] += level * (-k * t).exp() * if (at / 3) % 2 == 0 { 1.0 } else { -1.0 };
                }
                t += period * 0.001 * (1.0 + 0.01 * g.next());
            }
        }
        let mut lp = Biquad::default();
        lp.design(Filter::LowPass, rate, 7000.0, 0.707, 0.0);
        for (o, t) in out.iter_mut().zip(taps) {
            *o += lp.tick(t) * 6.0;
        }
        fade_out(&mut out, (n / 10).max(1));
        ch.push(out);
    }
    let mut ir = Ir { ch };
    ir.normalise(rate);
    ir
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decaying(rate: f32, rt: f32, seconds: f32) -> Ir {
        let mut g = warm(9);
        let n = (seconds * rate) as usize;
        let k = LN_1000 / rt / rate;
        Ir {
            ch: vec![(0..n).map(|i| g.next() * (-k * i as f32).exp()).collect()],
        }
    }

    /// Energy of `x` below (`low`) or above 180 Hz, by a 4th-order filter.
    fn band_energy(x: &[f32], rate: f32, low: bool, cut: f32) -> f64 {
        let mut f = [Biquad::default(); 2];
        let shape = if low {
            Filter::LowPass
        } else {
            Filter::HighPass
        };
        for b in f.iter_mut() {
            b.design(shape, rate, cut, 0.707, 0.0);
        }
        x.iter()
            .map(|v| {
                let a = f[0].tick(*v);
                let y = f[1].tick(a) as f64;
                y * y
            })
            .sum()
    }

    #[test]
    fn mono_spread_makes_a_stereo_space() {
        let rate = 48000.0;
        let mut raw = decaying(rate, 1.8, 2.5);
        // A direct sound first.
        raw.ch[0][0] = 4.0;
        let plain = shape(&raw, rate, &Shaping::default());
        assert_eq!(plain.ch.len(), 1, "no spread: unchanged, mono");
        for (pct, most) in [(50.0f32, 0.65f32), (100.0, 0.1)] {
            let s = Shaping {
                spread_pct: pct,
                ..Default::default()
            };
            let w = shape(&raw, rate, &s);
            assert_eq!(w.ch.len(), 2);
            // The tail is decorrelated (after 50 ms), above the bass.
            let c = correlation(&w, (0.05 * rate) as usize);
            let hi = |x: &[f32]| {
                let mut f = [Biquad::default(); 2];
                for b in f.iter_mut() {
                    b.design(Filter::HighPass, rate, 400.0, 0.707, 0.0);
                }
                x.iter()
                    .map(|v| {
                        let a = f[0].tick(*v);
                        f[1].tick(a)
                    })
                    .collect::<Vec<f32>>()
            };
            let hi_ir = Ir {
                ch: vec![hi(&w.ch[0]), hi(&w.ch[1])],
            };
            let ch = correlation(&hi_ir, (0.05 * rate) as usize);
            eprintln!("spread {pct} %: correlation {c:.3}, above 400 Hz {ch:.3}");
            assert!(ch < most, "{pct}: {ch}");
            // The mono sum is the response (up to the loudness scaling).
            let sum: Vec<f32> = w.ch[0]
                .iter()
                .zip(&w.ch[1])
                .map(|(a, b)| 0.5 * (a + b))
                .collect();
            let g = plain.ch[0]
                .iter()
                .zip(&sum)
                .map(|(a, b)| a * b)
                .sum::<f32>()
                / plain.ch[0].iter().map(|a| a * a).sum::<f32>();
            let err = plain.ch[0]
                .iter()
                .zip(&sum)
                .map(|(a, b)| (a * g - b).powi(2))
                .sum::<f32>()
                / sum.iter().map(|b| b * b).sum::<f32>();
            assert!(err < 1e-6, "{pct}: mono sum error {err}");
            // Left and right keep the same bass, and the same level.
            let (bl, br) = (
                band_energy(&w.ch[0], rate, true, 80.0),
                band_energy(&w.ch[1], rate, true, 80.0),
            );
            let db = 10.0 * (bl / br).log10();
            assert!(db.abs() < 0.5, "{pct}: bass L/R {db} dB");
            let (el, er) = (
                band_energy(&w.ch[0], rate, false, 20.0),
                band_energy(&w.ch[1], rate, false, 20.0),
            );
            let db = 10.0 * (el / er).log10();
            assert!(db.abs() < 1.0, "{pct}: L/R {db} dB");
            // The direct sound stays in the middle.
            assert!((w.ch[0][0] - w.ch[1][0]).abs() < 1e-6);
            // Loudness is still unity.
            assert!((loudness(&w, rate) - 1.0).abs() < 1e-3);
        }
        // A stereo file whose channels are the same counts as mono; a real
        // stereo response is left alone.
        let twin = Ir {
            ch: vec![raw.ch[0].clone(), raw.ch[0].clone()],
        };
        assert!(is_mono(&twin));
        let s = Shaping {
            spread_pct: 100.0,
            ..Default::default()
        };
        assert!(correlation(&shape(&twin, rate, &s), 2400) < 0.5);
        let st = builtin(0, rate);
        assert!(!is_mono(&st));
        let a = shape(&st, rate, &Shaping::default());
        let b = shape(&st, rate, &s);
        assert_eq!(a, b);
    }

    #[test]
    fn rt60_is_measured() {
        let ir = decaying(48000.0, 1.5, 3.0);
        let t = rt60(&ir, 48000.0);
        assert!((t - 1.5).abs() < 0.1, "{t}");
        let e = edc_db(&ir, 100);
        assert_eq!(e.len(), 100);
        assert!(e[0].abs() < 1e-3);
        assert!(e.windows(2).all(|w| w[1] <= w[0] + 1e-4));
    }

    #[test]
    fn shaping_does_what_it_says() {
        let rate = 48000.0;
        let raw = decaying(rate, 1.2, 2.5);
        let base = shape(&raw, rate, &Shaping::default());
        let t0 = rt60(&base, rate);
        assert!((t0 - 1.2).abs() < 0.1, "{t0}");
        let e = loudness(&base, rate);
        assert!((e - 1.0).abs() < 1e-3, "normalised {e}");

        // Decay: half and double the RT60.
        for (pct, want) in [(50.0, 0.6), (200.0, 2.4), (300.0, 3.6)] {
            let s = Shaping {
                decay_pct: pct,
                ..Default::default()
            };
            let t = rt60(&shape(&raw, rate, &s), rate);
            eprintln!("decay {pct} %: RT60 {t:.2} s (want {want})");
            assert!((t / want - 1.0).abs() < 0.15, "{pct}: {t}");
        }
        let long = shape(
            &raw,
            rate,
            &Shaping {
                decay_pct: 200.0,
                ..Default::default()
            },
        );
        assert!(long.len() > raw.len() * 3 / 2, "stretched {}", long.len());

        // Length: 40 % of the samples, the end faded to silence.
        let s = Shaping {
            length_pct: 40.0,
            ..Default::default()
        };
        let cut = shape(&raw, rate, &s);
        let want = (raw.len() as f32 * 0.4) as usize;
        assert!(
            cut.len() <= want && cut.len() > want * 97 / 100,
            "{} {want}",
            cut.len()
        );
        assert!(cut.ch[0].last().unwrap().abs() < 1e-3);

        // Trim: the first 100 ms are gone.
        let mut marked = raw.clone();
        marked.ch[0][4800 + 480] = 50.0;
        let s = Shaping {
            trim_ms: 100.0,
            ..Default::default()
        };
        let t = shape(&marked, rate, &s);
        let peak_at = t.ch[0]
            .iter()
            .enumerate()
            .fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            )
            .0;
        assert_eq!(peak_at, 480);

        // Reverse: the energy now rises to the end.
        let s = Shaping {
            reverse: true,
            ..Default::default()
        };
        let rv = shape(&raw, rate, &s);
        let n = rv.len();
        let e = |a: usize, b: usize| rv.ch[0][a..b].iter().map(|v| v * v).sum::<f32>();
        assert!(e(n - n / 10, n) > 100.0 * e(0, n / 10));
    }

    #[test]
    fn builtins_are_distinct_and_sane() {
        let rate = 48000.0;
        let mut rts = Vec::new();
        for i in 0..BUILTINS {
            let ir = builtin(i, rate);
            assert_eq!(ir.ch.len(), 2);
            assert!(ir.ch.iter().flatten().all(|v| v.is_finite()));
            let t = rt60(&ir, rate);
            eprintln!(
                "built-in {i}: {:.2} s, RT60 {t:.2} s",
                ir.len() as f32 / rate
            );
            assert!(t > 0.3 && t < 9.0, "{i}: {t}");
            // The two channels differ (a stereo space).
            let c: f32 = ir.ch[0].iter().zip(&ir.ch[1]).map(|(a, b)| a * b).sum();
            assert!(c.abs() < 0.6, "{i}: correlation {c}");
            rts.push(t);
        }
        for i in 0..rts.len() {
            for j in i + 1..rts.len() {
                assert!((rts[i] - rts[j]).abs() > 0.05, "{i} {j}");
            }
        }
    }

    #[test]
    fn dark_spaces_are_sane() {
        let rate = 48000.0;
        for kind in DarkSpace::ALL {
            let ir = dark_space(kind, rate);
            assert_eq!(ir.ch.len(), 2, "{kind:?}: stereo");
            assert!(ir.ch.iter().flatten().all(|v| v.is_finite()));
            let peak = ir.ch.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 1e-4, "{kind:?}: not silent");
            let t = rt60(&ir, rate);
            let len = ir.len() as f32 / rate;
            eprintln!("{}: {len:.2} s, RT60 {t:.2} s", kind.name());
            let (lo, hi) = match kind {
                DarkSpace::Crypt => (1.0, 4.0),
                DarkSpace::Cistern => (4.0, 11.0),
                _ => (2.0, 11.0),
            };
            assert!(t > lo && t < hi, "{kind:?}: RT60 {t}");
            // It decays: the last tenth is far below the first.
            let e = |a: usize, b: usize| -> f32 {
                ir.ch
                    .iter()
                    .map(|c| c[a..b].iter().map(|v| v * v).sum::<f32>())
                    .sum()
            };
            let n = ir.len();
            assert!(e(n * 9 / 10, n) < 1e-3 * e(0, n / 10), "{kind:?}: decays");
            assert!(
                (loudness(&ir, rate) - 1.0).abs() < 0.05,
                "{kind:?}: normalised"
            );
        }
    }
}

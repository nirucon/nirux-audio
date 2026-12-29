//! What a hit sounds like, as a few numbers: the energy in six bands, the
//! spectral centroid, how fast it decays, its pitch and its level, all
//! measured over the first `FEATURE_MS` after the onset. The classifier
//! (`classify`) sorts hits by these; TOM TONE follows the pitch.
//!
//! Everything here is plain arithmetic on a short window (biquads and a
//! small YIN pitch search), so the real-time plugin can measure a hit on
//! the audio thread without allocating.
use niruaudio::dsp::{Biquad, Shape};

/// The window measured after the onset (milliseconds).
pub const FEATURE_MS: f32 = 25.0;
/// The number of values in `Features::vector`.
pub const DIMS: usize = 10;
/// The band edges (Hz): six bands, below 120 Hz to above 4 kHz.
pub const BAND_EDGES: [f32; 5] = [120.0, 300.0, 700.0, 1600.0, 4000.0];
/// A frequency in each band, for the centroid.
pub const BAND_CENTERS: [f32; 6] = [70.0, 190.0, 460.0, 1060.0, 2530.0, 8000.0];
/// The pitch search range (Hz).
pub const PITCH_MIN: f32 = 70.0;
pub const PITCH_MAX: f32 = 1000.0;
/// The longest window `extract` reads at 192 kHz, for preallocated
/// buffers (samples).
pub const MAX_WINDOW: usize = (FEATURE_MS as usize + 1) * 192;
/// Below this the level counts as silence (dBFS).
pub const FLOOR_DB: f32 = -120.0;

/// The measured character of one hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Features {
    /// Energy per band in dB relative to the hit's total energy (0 or
    /// below; -60 at the lowest). Bands as `BAND_EDGES` split them.
    pub bands: [f32; 6],
    /// The spectral centroid (Hz), from the band energies.
    pub centroid: f32,
    /// How far the level falls from just after the strike (5 to 10 ms, past
    /// the stick's click) to the end of the window (20 to 25 ms), in dB:
    /// small for an open, ringing hit, large for a muted one.
    pub decay_db: f32,
    /// The pitch (Hz), 0 when the hit has no clear pitch.
    pub pitch: f32,
    /// How clear the pitch is, 0..1 (YIN's 1 minus its dip).
    pub clarity: f32,
    /// The hit's peak level in the window (dBFS).
    pub level_db: f32,
}

impl Default for Features {
    fn default() -> Self {
        Features {
            bands: [-60.0; 6],
            centroid: 1000.0,
            decay_db: 0.0,
            pitch: 0.0,
            clarity: 0.0,
            level_db: FLOOR_DB,
        }
    }
}

/// The scale below which a feature's spread is not trusted (one unit of
/// `vector` each): 1.5 dB per band, a tenth of an octave for the centroid,
/// 1 dB of decay, a twentieth of an octave of pitch, 3 dB of level.
pub const SCALE_FLOOR: [f32; DIMS] = [1.5, 1.5, 1.5, 1.5, 1.5, 1.5, 0.1, 1.0, 0.05, 3.0];
/// How much each feature counts after scaling: the level counts half, so
/// a soft and a hard hit of the same sound stay one class.
pub const WEIGHTS: [f32; DIMS] = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.2];

impl Features {
    /// The features as one vector for the classifier: the six band
    /// levels (dB), the centroid (octaves), the decay (dB), the pitch
    /// (octaves; the centroid for a hit with no clear pitch) and the
    /// level (dB).
    pub fn vector(&self) -> [f32; DIMS] {
        let oct = |hz: f32| (hz.max(10.0) / 1000.0).log2();
        let pitch = if self.pitch > 0.0 {
            self.pitch
        } else {
            self.centroid
        };
        [
            self.bands[0],
            self.bands[1],
            self.bands[2],
            self.bands[3],
            self.bands[4],
            self.bands[5],
            oct(self.centroid),
            self.decay_db,
            oct(pitch),
            self.level_db.max(-90.0),
        ]
    }
}

/// Scratch space for `extract`, made once (no allocation per hit).
pub struct Scratch {
    win: Vec<f32>,
    half: Vec<f32>,
    diff: Vec<f32>,
}

impl Default for Scratch {
    fn default() -> Self {
        Self::new()
    }
}

impl Scratch {
    pub fn new() -> Self {
        Scratch {
            win: Vec::with_capacity(MAX_WINDOW),
            half: Vec::with_capacity(MAX_WINDOW / 2 + 1),
            diff: Vec::with_capacity(MAX_WINDOW / 2 + 1),
        }
    }
}

/// The window length at `sr` (samples).
/// The span before the onset whose peak is the ring `pre` (ms).
pub const PRE_RING_MS: f32 = 5.0;
const RING_OUT: bool = false;

pub fn window_len(sr: f32) -> usize {
    ((FEATURE_MS * 0.001 * sr) as usize).clamp(16, MAX_WINDOW)
}

/// Measure a hit through `get(i)`, `get(0)` being the sample at the
/// onset, over the window or the `avail` samples there are (a live hit
/// measured early: a shorter window, never padded with silence). `pre` is
/// the peak of what rang in the 5 ms before the onset (the ring of an
/// earlier hit), taken out of the decay.
pub fn extract_with(
    get: impl Fn(usize) -> f32,
    avail: usize,
    pre: f32,
    sr: f32,
    s: &mut Scratch,
) -> Features {
    let n = window_len(sr).min(avail);
    s.win.clear();
    for i in 0..n {
        s.win.push(get(i));
    }
    if n < 16 {
        let peak = s.win.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        return Features {
            level_db: crate::detect::lin_db(peak),
            ..Features::default()
        };
    }
    measure(&s.win[..], pre, sr, &mut s.half, &mut s.diff)
}

/// Measure a hit in a mono signal from the (fractional) onset `pos`.
pub fn extract(x: &[f32], pos: f64, sr: f32) -> Features {
    let start = pos.max(0.0).floor() as usize;
    let mut s = Scratch::new();
    // Past the end is silence (a hit at the very end of a file).
    let n = window_len(sr);
    let pre = x[start.saturating_sub((PRE_RING_MS * 0.001 * sr) as usize)..start.min(x.len())]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    extract_with(
        |i| x.get(start + i).copied().unwrap_or(0.0),
        n,
        pre,
        sr,
        &mut s,
    )
}

fn measure(w: &[f32], pre: f32, sr: f32, half: &mut Vec<f32>, diff: &mut Vec<f32>) -> Features {
    let n = w.len();
    // Band energies: low-passes at the edges, a band is the difference of
    // two neighbours.
    let mut lps = [Biquad::default(); 5];
    for (f, e) in lps.iter_mut().zip(BAND_EDGES) {
        f.design(Shape::LowPass, sr, e, std::f32::consts::FRAC_1_SQRT_2, 0.0);
    }
    let mut en = [0.0f64; 6];
    let mut total = 0.0f64;
    let mut first = 0.0f64;
    let mut second = 0.0f64;
    let mut peak = 0.0f32;
    for (i, &x) in w.iter().enumerate() {
        let mut lo = [0.0f32; 5];
        for k in 0..5 {
            lo[k] = lps[k].tick(x);
        }
        let b = [
            lo[0],
            lo[1] - lo[0],
            lo[2] - lo[1],
            lo[3] - lo[2],
            lo[4] - lo[3],
            x - lo[4],
        ];
        for k in 0..6 {
            en[k] += (b[k] as f64) * (b[k] as f64);
        }
        let e = (x as f64) * (x as f64);
        total += e;
        if i >= n / 5 && i < 2 * n / 5 {
            first += e;
        } else if i >= n - n / 5 {
            second += e;
        }
        peak = peak.max(x.abs());
    }
    let sum: f64 = en.iter().sum::<f64>().max(1e-30);
    let mut bands = [-60.0f32; 6];
    let mut wsum = 0.0f64;
    for k in 0..6 {
        bands[k] = (10.0 * (en[k] / sum).max(1e-6).log10()) as f32;
        wsum += en[k] * BAND_CENTERS[k] as f64;
    }
    let centroid = if total > 1e-20 {
        (wsum / sum) as f32
    } else {
        1000.0
    };
    let decay_db = if total > 1e-20 {
        // What is this hit's own: the ring before it (its energy, as if it
        // went on unchanged) taken out of both parts; at most 30 dB.
        let seg = (n / 5).max(1) as f64;
        let ring = if RING_OUT {
            (pre as f64) * (pre as f64) * 0.5 * seg
        } else {
            0.0
        };
        let a = (first - ring).max(0.1 * first) + 1e-20;
        let b = (second - ring).max(1e-3 * a) + 1e-20;
        (10.0 * (a / b).log10()).clamp(-30.0, 30.0) as f32
    } else {
        0.0
    };
    let level_db = if peak > 1e-6 {
        20.0 * peak.log10()
    } else {
        FLOOR_DB
    };
    let (pitch, clarity) = if total > 1e-14 {
        pitch_yin(w, sr, half, diff)
    } else {
        (0.0, 0.0)
    };
    Features {
        bands,
        centroid,
        decay_db,
        pitch,
        clarity,
        level_db,
    }
}

/// A small YIN over the window after its first 2 ms (the strike), at half
/// the rate: (pitch Hz or 0, clarity).
fn pitch_yin(w: &[f32], sr: f32, half: &mut Vec<f32>, diff: &mut Vec<f32>) -> (f32, f32) {
    let skip = ((0.002 * sr) as usize).min(w.len());
    half.clear();
    let body = &w[skip..];
    let mut i = 0;
    while i + 1 < body.len() {
        half.push(0.5 * (body[i] + body[i + 1]));
        i += 2;
    }
    let sr2 = sr * 0.5;
    let tmin = ((sr2 / PITCH_MAX).floor() as usize).max(2);
    let tmax = (sr2 / PITCH_MIN).ceil() as usize;
    let len = half.len();
    if len < tmin * 3 {
        return (0.0, 0.0);
    }
    let tmax = tmax.min(len * 2 / 3);
    let wl = len - tmax;
    if wl < 8 || tmax <= tmin + 2 {
        return (0.0, 0.0);
    }
    diff.clear();
    diff.push(0.0);
    let mut run = 0.0f64;
    for t in 1..=tmax {
        let mut d = 0.0f64;
        for j in 0..wl {
            let e = (half[j] - half[j + t]) as f64;
            d += e * e;
        }
        run += d;
        let c = if run > 0.0 { d * t as f64 / run } else { 1.0 };
        diff.push(c as f32);
    }
    // The first dip under the threshold, followed to its bottom; else the
    // deepest dip.
    let mut best = None;
    let mut t = tmin;
    while t < tmax {
        if diff[t] < 0.2 {
            while t + 1 < tmax && diff[t + 1] < diff[t] {
                t += 1;
            }
            best = Some(t);
            break;
        }
        t += 1;
    }
    let t = best.unwrap_or_else(|| {
        (tmin..tmax)
            .min_by(|&a, &b| diff[a].total_cmp(&diff[b]))
            .unwrap_or(tmin)
    });
    let clarity = (1.0 - diff[t]).clamp(0.0, 1.0);
    if clarity < 0.55 {
        return (0.0, clarity);
    }
    // Parabolic refinement.
    let (a, b, c) = (diff[t - 1], diff[t], diff[(t + 1).min(tmax)]);
    let den = a - 2.0 * b + c;
    let off = if den.abs() > 1e-9 {
        (0.5 * (a - c) / den).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    (sr2 / (t as f32 + off), clarity)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(sr: f32, f: f32, decay_ms: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f32 / sr;
                (2.0 * std::f32::consts::PI * f * t).sin() * (-t * 1000.0 / decay_ms).exp()
            })
            .collect()
    }

    #[test]
    fn pitch_of_a_tom() {
        let sr = 48000.0;
        for f in [95.0, 140.0, 330.0, 620.0] {
            let x = tone(sr, f, 200.0, 4800);
            let ft = extract(&x, 0.0, sr);
            assert!((ft.pitch / f - 1.0).abs() < 0.02, "{f}: {}", ft.pitch);
            assert!(ft.clarity > 0.8);
        }
    }

    #[test]
    fn noise_has_no_pitch_and_a_high_centroid() {
        let sr = 48000.0;
        let mut n = niruaudio::dsp::Noise::new(7);
        let x: Vec<f32> = (0..4800).map(|_| n.next() * 0.5).collect();
        let ft = extract(&x, 0.0, sr);
        assert_eq!(ft.pitch, 0.0);
        assert!(ft.centroid > 2500.0, "{}", ft.centroid);
    }

    #[test]
    fn decay_tells_open_from_muted() {
        let sr = 48000.0;
        let open = extract(&tone(sr, 330.0, 200.0, 4800), 0.0, sr);
        let muted = extract(&tone(sr, 330.0, 8.0, 4800), 0.0, sr);
        assert!(muted.decay_db > open.decay_db + 10.0);
    }
}

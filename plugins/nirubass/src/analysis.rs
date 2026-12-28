//! Measurements of plucked bass notes: the partials and their
//! inharmonicity, the decay and the spectral envelope. The tests use them
//! on the model, and `examples/compare.rs` on the CC0 DI recordings the
//! model is checked against (NOTES.md has the numbers).
use niruaudio::dsp::fft::{Complex, Fft};

/// The first sample within 40 dB of the peak (the note's start).
pub fn onset(x: &[f32]) -> usize {
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let th = peak * 0.01;
    x.iter().position(|v| v.abs() >= th).unwrap_or(0)
}

/// A Hann-windowed power spectrum of `x[start..start + len]`, zero-padded
/// to `n` points (a power of two). Returns `n / 2` powers.
pub fn power_spectrum(x: &[f32], start: usize, len: usize, n: usize) -> Vec<f32> {
    let fft = Fft::new(n);
    let end = (start + len).min(x.len());
    let len = end.saturating_sub(start).min(n);
    let mut buf = vec![Complex::ZERO; n];
    for i in 0..len {
        let w = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / len as f32).cos();
        buf[i].re = x[start + i] * w;
    }
    fft.forward(&mut buf);
    buf[..n / 2].iter().map(|c| c.norm_sqr()).collect()
}

/// The measured partials of a note.
#[derive(Clone, Debug, Default)]
pub struct Partials {
    /// The fitted fundamental (Hz).
    pub f0: f64,
    /// The fitted inharmonicity: f_n = n f0 sqrt(1 + B n^2).
    pub b: f64,
    /// (n, frequency in Hz, level in dB) of each partial found.
    pub found: Vec<(usize, f64, f32)>,
}

fn fit_b(found: &[(usize, f64, f32)]) -> (f64, f64) {
    // (f_n / n)^2 = f0^2 + f0^2 B n^2: a straight line in n^2.
    let pts: Vec<(f64, f64)> = found
        .iter()
        .map(|&(n, f, _)| ((n * n) as f64, (f / n as f64).powi(2)))
        .collect();
    let m = pts.len() as f64;
    if m < 2.0 {
        return (found.first().map(|p| p.1).unwrap_or(0.0), 0.0);
    }
    let sx: f64 = pts.iter().map(|p| p.0).sum();
    let sy: f64 = pts.iter().map(|p| p.1).sum();
    let sxx: f64 = pts.iter().map(|p| p.0 * p.0).sum();
    let sxy: f64 = pts.iter().map(|p| p.0 * p.1).sum();
    let slope = (m * sxy - sx * sy) / (m * sxx - sx * sx).max(1e-12);
    let icpt = (sy - slope * sx) / m;
    let f0 = icpt.max(1e-6).sqrt();
    (f0, (slope / icpt.max(1e-6)).max(0.0))
}

/// Find up to `n_max` partials of a note near `f0_nominal` Hz in
/// `x[start..start + len]` and fit the inharmonicity.
pub fn partials(
    x: &[f32],
    sr: f32,
    f0_nominal: f64,
    n_max: usize,
    start: usize,
    len: usize,
) -> Partials {
    let n = 1 << 18;
    let p = power_spectrum(x, start, len, n);
    let bin = sr as f64 / n as f64;
    let db = |i: usize| 10.0 * (p[i].max(1e-30) as f64).log10();
    let peak_near = |f: f64, half: f64| -> Option<(f64, f32)> {
        let lo = ((f - half) / bin).floor().max(1.0) as usize;
        let hi = (((f + half) / bin).ceil() as usize).min(p.len() - 2);
        if lo + 2 >= hi {
            return None;
        }
        let mut best = lo;
        for i in lo..=hi {
            if p[i] > p[best] {
                best = i;
            }
        }
        if best == lo || best == hi {
            return None;
        }
        // The peak must stand out of the band around it.
        let floor: f64 = {
            let mut v: Vec<f64> = (lo..=hi).map(db).collect();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v[v.len() / 2]
        };
        if db(best) - floor < 12.0 {
            return None;
        }
        let (a, b, c) = (db(best - 1), db(best), db(best + 1));
        let d = 0.5 * (a - c) / (a - 2.0 * b + c);
        Some(((best as f64 + d) * bin, (b - 0.25 * (a - c) * d) as f32))
    };
    let mut out = Partials {
        f0: f0_nominal,
        ..Default::default()
    };
    if let Some((f, l)) = peak_near(f0_nominal, f0_nominal * 0.06) {
        out.found.push((1, f, l));
        out.f0 = f;
    }
    let mut misses = 0;
    for k in 2..=n_max {
        let kf = k as f64;
        let pred = kf * out.f0 * (1.0 + out.b * kf * kf).sqrt();
        if pred > sr as f64 * 0.45 {
            break;
        }
        match peak_near(pred, (out.f0 * 0.25).min(pred * 0.02).max(bin * 3.0)) {
            Some((f, l)) => {
                out.found.push((k, f, l));
                misses = 0;
                if out.found.len() >= 3 {
                    let (f0, b) = fit_b(&out.found);
                    out.f0 = f0;
                    out.b = b;
                }
            }
            None => {
                misses += 1;
                if misses > 4 {
                    break;
                }
            }
        }
    }
    out
}

/// Levels in dB every 10 ms: RMS over the 50 ms from there (two periods
/// of the lowest notes, so a peaky waveform does not seem to beat).
pub fn frames_db(x: &[f32], sr: f32) -> Vec<f32> {
    let hop = ((sr * 0.01) as usize).max(1);
    let win = (sr * 0.05) as usize;
    (0..x.len().div_ceil(hop))
        .map(|k| {
            let c = &x[k * hop..(k * hop + win).min(x.len())];
            let e = c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32;
            10.0 * e.max(1e-20).log10()
        })
        .collect()
}

/// Least-squares slope of y over x.
fn slope(pts: &[(f32, f32)]) -> f32 {
    let m = pts.len() as f32;
    if m < 2.0 {
        return 0.0;
    }
    let sx: f32 = pts.iter().map(|p| p.0).sum();
    let sy: f32 = pts.iter().map(|p| p.1).sum();
    let sxx: f32 = pts.iter().map(|p| p.0 * p.0).sum();
    let sxy: f32 = pts.iter().map(|p| p.0 * p.1).sum();
    (m * sxy - sx * sy) / (m * sxx - sx * sx).max(1e-9)
}

/// The decay of the whole note in dB per second (negative), fitted from
/// 50 ms after the peak down to 30 dB below it (or the end).
pub fn decay_db_s(x: &[f32], sr: f32) -> f32 {
    let f = frames_db(x, sr);
    let (pk, &top) = f
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .unwrap_or((0, &0.0));
    let pts: Vec<(f32, f32)> = f
        .iter()
        .enumerate()
        .skip(pk + 5)
        .take_while(|(_, v)| **v > top - 30.0)
        .map(|(i, v)| (i as f32 * 0.01, *v))
        .collect();
    slope(&pts)
}

/// The level of one frequency over time (Goertzel in 46 ms frames, 10 ms
/// apart), in dB.
pub fn track_db(x: &[f32], sr: f32, freq: f64) -> Vec<f32> {
    let len = (sr * 0.046) as usize;
    let hop = (sr * 0.01) as usize;
    let w = 2.0 * std::f64::consts::PI * freq / sr as f64;
    let coef = 2.0 * w.cos();
    let mut out = Vec::new();
    let mut s = 0;
    while s + len <= x.len() {
        let (mut q1, mut q2) = (0.0f64, 0.0f64);
        for i in 0..len {
            let win = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / len as f64).cos();
            let q0 = coef * q1 - q2 + x[s + i] as f64 * win;
            q2 = q1;
            q1 = q0;
        }
        let pw = q1 * q1 + q2 * q2 - coef * q1 * q2;
        out.push((10.0 * (pw.max(1e-30)).log10()) as f32);
        s += hop;
    }
    out
}

/// The decay of one partial in dB per second, from its peak down 30 dB.
pub fn partial_decay_db_s(x: &[f32], sr: f32, freq: f64) -> f32 {
    let t = track_db(x, sr, freq);
    let (pk, &top) = t
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .unwrap_or((0, &0.0));
    let pts: Vec<(f32, f32)> = t
        .iter()
        .enumerate()
        .skip(pk + 3)
        .take_while(|(_, v)| **v > top - 30.0)
        .map(|(i, v)| (i as f32 * 0.01, *v))
        .collect();
    slope(&pts)
}

/// Third-octave band centres from 31.5 Hz to 10 kHz.
pub fn third_octaves() -> Vec<f64> {
    (0..26).map(|i| 31.5 * 2f64.powf(i as f64 / 3.0)).collect()
}

/// The spectral envelope: the power in each third-octave band over
/// `len` samples from `start`, in dB relative to the whole.
pub fn bands_db(x: &[f32], sr: f32, start: usize, len: usize) -> Vec<f32> {
    let n = 1 << 16;
    let p = power_spectrum(x, start, len.min(n), n);
    let bin = sr as f64 / n as f64;
    let total: f64 = p.iter().map(|v| *v as f64).sum::<f64>().max(1e-30);
    third_octaves()
        .iter()
        .map(|&c| {
            let lo = (c * 2f64.powf(-1.0 / 6.0) / bin) as usize;
            let hi = ((c * 2f64.powf(1.0 / 6.0) / bin) as usize).min(p.len() - 1);
            let e: f64 = p[lo.min(hi)..=hi].iter().map(|v| *v as f64).sum();
            (10.0 * (e / total).max(1e-12).log10()) as f32
        })
        .collect()
}

/// The mean absolute difference in dB between two spectral envelopes over
/// the bands from `f_lo` to `f_hi`. Bands more than 60 dB under the whole
/// count as at -60 dB (inaudible next to the note, and where recordings
/// have their noise floor).
pub fn envelope_distance(a: &[f32], b: &[f32], f_lo: f64, f_hi: f64) -> f32 {
    let a: Vec<f32> = a.iter().map(|v| v.max(-60.0)).collect();
    let b: Vec<f32> = b.iter().map(|v| v.max(-60.0)).collect();
    let c = third_octaves();
    let idx: Vec<usize> = (0..c.len())
        .filter(|&i| c[i] >= f_lo && c[i] <= f_hi)
        .collect();
    if idx.is_empty() {
        return 0.0;
    }
    // Align the levels first (the mean difference is a gain, not a shape).
    let mean: f32 = idx.iter().map(|&i| a[i] - b[i]).sum::<f32>() / idx.len() as f32;
    idx.iter().map(|&i| (a[i] - b[i] - mean).abs()).sum::<f32>() / idx.len() as f32
}

/// The spectral centroid in Hz over `len` samples from `start`.
pub fn centroid(x: &[f32], sr: f32, start: usize, len: usize) -> f32 {
    let n = 1 << 15;
    let p = power_spectrum(x, start, len.min(n), n);
    let bin = sr / n as f32;
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for (i, v) in p.iter().enumerate() {
        num += i as f64 * bin as f64 * *v as f64;
        den += *v as f64;
    }
    (num / den.max(1e-30)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_inharmonicity_of_a_stiff_string() {
        let sr = 48000.0;
        let (f0, b) = (41.2f64, 3e-4f64);
        let x: Vec<f32> = (0..96000)
            .map(|i| {
                let t = i as f64 / sr as f64;
                (1..30)
                    .map(|n| {
                        let n = n as f64;
                        let f = n * f0 * (1.0 + b * n * n).sqrt();
                        (2.0 * std::f64::consts::PI * f * t).sin() / n
                    })
                    .sum::<f64>() as f32
                    * (-t * 2.0).exp() as f32
            })
            .collect();
        let p = partials(&x, sr, 41.2, 30, 0, 48000);
        assert!(p.found.len() > 20, "{}", p.found.len());
        assert!((p.f0 - f0).abs() < 0.05, "{}", p.f0);
        assert!((p.b - b).abs() < 2e-5, "{}", p.b);
        let d = decay_db_s(&x, sr);
        // exp(-2t) is 17.4 dB/s.
        assert!((d + 17.4).abs() < 1.0, "{d}");
    }
}

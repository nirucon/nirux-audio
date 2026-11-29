//! Offline repair on the worker thread: spectral noise reduction from a
//! learned noise profile, a hum filter (and a test for mains hum), and a
//! de-clicker for vinyl. Every function returns new audio with the same
//! channels and length. A cancelled job returns early with a copy of the
//! input (what it returns is thrown away).
use crate::audio::{Audio, Job};
use niruaudio::dsp::db_to_gain;
use niruaudio::dsp::fft::{hann, Complex, Fft};
use std::f64::consts::PI;

/// The noise of a recording, learned from a selection that holds only noise.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseProfile {
    /// The rate it was learned at.
    pub rate: f32,
    /// The FFT size (a power of two); `fft / 2 + 1` bins.
    pub fft: usize,
    /// RMS magnitude per bin of Hann-windowed frames, one row per channel.
    pub mag: Vec<Vec<f32>>,
}

impl NoiseProfile {
    pub fn bins(&self) -> usize {
        self.fft / 2 + 1
    }

    /// The noise level per bin in dB (the mean of the channels, 0 dB is a
    /// full-scale sine), for drawing the profile.
    pub fn db(&self) -> Vec<f32> {
        let rows = self.mag.len().max(1) as f32;
        let full = self.fft as f32 / 4.0;
        (0..self.bins())
            .map(|k| {
                let m: f32 = self.mag.iter().filter_map(|r| r.get(k)).sum::<f32>() / rows;
                20.0 * (m / full).max(1e-9).log10()
            })
            .collect()
    }
}

/// The FFT size for a rate: about 43 ms (2048 at 44.1 and 48 kHz).
pub fn fft_size(rate: f32) -> usize {
    if rate > 60000.0 {
        4096
    } else if rate > 30000.0 {
        2048
    } else if rate > 15000.0 {
        1024
    } else {
        512
    }
}

fn usable_rate(rate: f32) -> bool {
    rate.is_finite() && rate >= 1000.0
}

/// Learn the noise from a selection that holds only noise (at least 0.1 s
/// and one FFT frame; None if shorter).
pub fn learn_noise(a: &Audio) -> Option<NoiseProfile> {
    let rate = a.rate;
    if !usable_rate(rate) {
        return None;
    }
    let n = fft_size(rate);
    let len = a.len();
    if len < n || (len as f32) < 0.1 * rate {
        return None;
    }
    let fft = Fft::new(n);
    let win = hann(n);
    let hop = n / 4;
    let bins = n / 2 + 1;
    let mut buf = vec![Complex::ZERO; n];
    let mut mag = Vec::with_capacity(a.channels());
    for ch in &a.ch {
        let mut acc = vec![0.0f64; bins];
        let mut frames = 0usize;
        let mut s = 0;
        while s + n <= len {
            for (i, b) in buf.iter_mut().enumerate() {
                *b = Complex::new(ch[s + i] * win[i], 0.0);
            }
            fft.forward(&mut buf);
            for (k, v) in acc.iter_mut().enumerate() {
                *v += buf[k].norm_sqr() as f64;
            }
            frames += 1;
            s += hop;
        }
        let row = acc
            .iter()
            .map(|v| {
                let m = (v / frames as f64).sqrt() as f32;
                if m.is_finite() {
                    m
                } else {
                    0.0
                }
            })
            .collect();
        mag.push(row);
    }
    Some(NoiseProfile { rate, fft: n, mag })
}

/// Spectral noise reduction. An STFT (the profile's size, a hop of a
/// quarter, Hann analysis and synthesis, overlap-add) with the input
/// padded by one frame at both ends, so the output is aligned with the
/// input and has the same length. The power of each bin is smoothed over
/// the neighbouring frames and bins (against musical noise), compared with
/// the noise power raised by the sensitivity (0..100: 0 to 12 dB above
/// the profile), and turned into a Wiener-like gain no lower than
/// `-reduction_db` (0..40). Gains open at once and close over about 40 ms.
pub fn denoise(
    a: &Audio,
    p: &NoiseProfile,
    reduction_db: f32,
    sensitivity: f32,
    job: &Job,
) -> Audio {
    let n = p.fft;
    let len = a.len();
    let reduction = if reduction_db.is_finite() {
        reduction_db.clamp(0.0, 40.0)
    } else {
        0.0
    };
    if len == 0
        || reduction <= 0.0
        || n < 16
        || !n.is_power_of_two()
        || p.mag.is_empty()
        || !usable_rate(a.rate)
        || !usable_rate(p.rate)
    {
        return a.clone();
    }
    let sens = if sensitivity.is_finite() {
        sensitivity.clamp(0.0, 100.0)
    } else {
        50.0
    };
    let hop = n / 4;
    let bins = n / 2 + 1;
    let floor = db_to_gain(-reduction);
    // The threshold in power: (sens * 0.12 dB) squared.
    let over = db_to_gain(sens * 0.24);
    let release = (-(hop as f32) / (0.04 * a.rate)).exp();
    let fft = Fft::new(n);
    let win = hann(n);
    let norm = hop as f32 / win.iter().map(|w| w * w).sum::<f32>();
    // Frame f starts at f * hop in the padded signal; the frames cover
    // every input sample four times.
    let frames = (len + n).div_ceil(hop);
    let plen = (frames - 1) * hop + n;
    let total = (frames * a.channels()) as f32;
    let mut out = Audio {
        rate: a.rate,
        ch: Vec::with_capacity(a.channels()),
    };
    let analyse = |x: &[f32], f: usize, buf: &mut [Complex], pw: &mut [f32]| {
        let s = f * hop;
        for (i, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(x[s + i] * win[i], 0.0);
        }
        fft.forward(buf);
        for (k, v) in pw.iter_mut().enumerate() {
            *v = buf[k].norm_sqr();
        }
    };
    for (c, ch) in a.ch.iter().enumerate() {
        let row = &p.mag[c.min(p.mag.len() - 1)];
        let ratio = a.rate as f64 / p.rate as f64;
        let noise: Vec<f32> = (0..bins)
            .map(|k| {
                let pk = ((k as f64 * ratio).round() as usize).min(row.len().saturating_sub(1));
                let m = row.get(pk).copied().unwrap_or(0.0);
                m * m * over
            })
            .collect();
        let mut x = vec![0.0f32; plen];
        x[n..n + len].copy_from_slice(ch);
        let mut y = vec![0.0f32; plen];
        let mut cur = vec![Complex::ZERO; n];
        let mut next = vec![Complex::ZERO; n];
        let mut p_prev = vec![0.0f32; bins];
        let mut p_cur = vec![0.0f32; bins];
        let mut p_next = vec![0.0f32; bins];
        let mut p_time = vec![0.0f32; bins];
        let mut gs = vec![floor; bins];
        analyse(&x, 0, &mut cur, &mut p_cur);
        p_prev.copy_from_slice(&p_cur);
        if frames > 1 {
            analyse(&x, 1, &mut next, &mut p_next);
        }
        for f in 0..frames {
            if f % 32 == 0 {
                if job.cancelled() {
                    return a.clone();
                }
                job.set((c * frames + f) as f32 / total);
            }
            let pn = if f + 1 < frames { &p_next } else { &p_cur };
            for k in 0..bins {
                p_time[k] = 0.25 * (p_prev[k] + pn[k]) + 0.5 * p_cur[k];
            }
            for k in 0..bins {
                let lo = p_time[k.saturating_sub(1)];
                let hi = p_time[(k + 1).min(bins - 1)];
                let ps = 0.25 * (lo + hi) + 0.5 * p_time[k];
                let nk = noise[k];
                let g = if nk <= 1e-30 {
                    1.0
                } else if ps > nk {
                    (1.0 - nk / ps).sqrt().max(floor)
                } else {
                    floor
                };
                let s = if g >= gs[k] {
                    g
                } else {
                    g + release * (gs[k] - g)
                };
                gs[k] = s;
            }
            cur[0].re *= gs[0];
            cur[0].im *= gs[0];
            for k in 1..bins {
                let g = gs[k];
                cur[k].re *= g;
                cur[k].im *= g;
                if k < n - k {
                    cur[n - k].re *= g;
                    cur[n - k].im *= g;
                }
            }
            fft.inverse(&mut cur);
            let s = f * hop;
            for i in 0..n {
                y[s + i] += cur[i].re * win[i] * norm;
            }
            // Move on one frame.
            std::mem::swap(&mut p_prev, &mut p_cur);
            std::mem::swap(&mut p_cur, &mut p_next);
            std::mem::swap(&mut cur, &mut next);
            if f + 2 < frames {
                analyse(&x, f + 2, &mut next, &mut p_next);
            }
        }
        out.ch.push(y[n..n + len].to_vec());
    }
    job.set(1.0);
    out
}

/// A notch biquad in double precision (the poles of a narrow notch sit
/// very close to the unit circle).
#[derive(Clone, Copy, Debug)]
struct Notch {
    b0: f64,
    b1: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Notch {
    /// A notch at `f` Hz, `bw` Hz wide (-3 dB).
    fn new(rate: f64, f: f64, bw: f64) -> Notch {
        let w = 2.0 * PI * f / rate;
        let q = f / bw.max(0.01);
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Notch {
            b0: 1.0 / a0,
            b1: -2.0 * w.cos() / a0,
            a1: -2.0 * w.cos() / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b0 * x - self.a2 * y;
        y
    }
}

/// The notch width in Hz for the width control (0..100): 0.5 Hz to 20 Hz,
/// about 3 Hz at 50.
pub fn hum_bandwidth(width: f32) -> f32 {
    let w = if width.is_finite() {
        width.clamp(0.0, 100.0)
    } else {
        50.0
    };
    0.5 * 40f32.powf(w / 100.0)
}

/// A whole number of hum periods (as close to whole samples as possible)
/// that fits in `avail` samples; 0 when not even one fits.
fn periodic_chunk(period: f64, avail: usize) -> usize {
    let kmax = (avail as f64 / period).floor() as usize;
    if kmax == 0 {
        return 0;
    }
    let mut best = (kmax, f64::MAX);
    for k in (kmax / 2).max(1)..=kmax {
        let l = k as f64 * period;
        let e = (l - l.round()).abs();
        if e < best.1 - 1e-9 {
            best = (k, e);
        }
    }
    ((best.0 as f64 * period).round() as usize).clamp(1, avail)
}

/// Hum filter: notches at `base_hz` and its multiples up to `harmonics`
/// (1..16, those below 0.45 of the rate), `width` 0..100 (narrow..wide).
/// The filters run forward and backward (zero phase). Both ends are
/// padded with whole hum periods copied from the audio, so the filters
/// are settled on the hum when the audio starts and no click or burst of
/// hum appears at either end.
pub fn dehum(a: &Audio, base_hz: f32, harmonics: usize, width: f32, job: &Job) -> Audio {
    let len = a.len();
    if len == 0 || !usable_rate(a.rate) || !base_hz.is_finite() || base_hz < 10.0 {
        return a.clone();
    }
    let rate = a.rate as f64;
    let base = base_hz as f64;
    let bw = hum_bandwidth(width) as f64;
    let proto: Vec<Notch> = (1..=harmonics.clamp(1, 16))
        .map(|h| h as f64 * base)
        .filter(|f| *f < 0.45 * rate)
        .map(|f| Notch::new(rate, f, bw))
        .collect();
    if proto.is_empty() {
        return a.clone();
    }
    // Long enough for the narrowest notch to settle (5 time constants).
    let pad = ((5.0 * rate / (PI * bw)).ceil() as usize).max((0.05 * rate) as usize);
    let period = rate / base;
    let lc = periodic_chunk(period, len.min(pad));
    let chans = a.channels() as f32;
    let mut out = Audio {
        rate: a.rate,
        ch: Vec::with_capacity(a.channels()),
    };
    for (c, ch) in a.ch.iter().enumerate() {
        if job.cancelled() {
            return a.clone();
        }
        let mut ext = vec![0.0f64; len + 2 * pad];
        for (e, x) in ext[pad..pad + len].iter_mut().zip(ch) {
            *e = *x as f64;
        }
        if lc > 0 {
            for m in 0..pad {
                ext[pad - 1 - m] = ch[lc - 1 - (m % lc)] as f64;
                ext[pad + len + m] = ch[len - lc + (m % lc)] as f64;
            }
        }
        let total = ext.len();
        let step = (total / 16).max(1);
        let mut f = proto.clone();
        for (i, v) in ext.iter_mut().enumerate() {
            let mut s = *v;
            for nf in f.iter_mut() {
                s = nf.tick(s);
            }
            *v = s;
            if i % step == 0 {
                if job.cancelled() {
                    return a.clone();
                }
                job.set((c as f32 + 0.5 * i as f32 / total as f32) / chans);
            }
        }
        let mut f = proto.clone();
        for (i, v) in ext.iter_mut().rev().enumerate() {
            let mut s = *v;
            for nf in f.iter_mut() {
                s = nf.tick(s);
            }
            *v = s;
            if i % step == 0 {
                if job.cancelled() {
                    return a.clone();
                }
                job.set((c as f32 + 0.5 + 0.5 * i as f32 / total as f32) / chans);
            }
        }
        out.ch
            .push(ext[pad..pad + len].iter().map(|v| *v as f32).collect());
    }
    job.set(1.0);
    out
}

/// 50 or 60 when a mains hum is clearly present, else None. Looks at the
/// averaged spectrum of up to eight frames of about 1.4 s (0.7 Hz
/// resolution at 48 kHz) for narrow peaks at the first eight multiples of
/// 50 and 60 Hz, at least 15 dB above the spectrum 5 to 25 Hz around
/// them. A grid counts when two or more of its peaks are present (one of
/// them an odd multiple, as hum has) and the strongest one stays within
/// 6 dB from frame to frame (a played note does not).
pub fn detect_hum(a: &Audio) -> Option<f32> {
    let rate = a.rate;
    if !usable_rate(rate) {
        return None;
    }
    let m = a.mono();
    let len = m.len();
    let cap = (1.4 * rate) as usize;
    let mut n = 1usize;
    while n * 2 <= len.min(cap.max(64)) {
        n *= 2;
    }
    if (n as f32) < 0.25 * rate {
        return None;
    }
    let count = if len - n == 0 {
        1
    } else {
        ((len - n) / (n / 2) + 1).min(8)
    };
    let fft = Fft::new(n);
    let win = hann(n);
    let bins = n / 2 + 1;
    let mut buf = vec![Complex::ZERO; n];
    let mut frames: Vec<Vec<f32>> = Vec::with_capacity(count);
    for j in 0..count {
        let s = if count > 1 {
            (len - n) * j / (count - 1)
        } else {
            0
        };
        for (i, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(m[s + i] * win[i], 0.0);
        }
        fft.forward(&mut buf);
        frames.push(buf[..bins].iter().map(|v| v.norm_sqr()).collect());
    }
    let mean: Vec<f32> = (0..bins)
        .map(|k| frames.iter().map(|f| f[k]).sum::<f32>() / count as f32)
        .collect();
    let total: f32 = mean.iter().sum();
    if !total.is_finite() || total <= 1e-20 {
        return None;
    }
    let hz_bin = rate / n as f32;
    let bin = |f: f32| (f / hz_bin).round() as isize;
    // The strongest bin near `f` (hum drifts a little).
    let peak_at = |spec: &[f32], f: f32| -> (usize, f32) {
        let k0 = bin(f);
        let r = ((0.004 * f / hz_bin).ceil() as isize).max(1);
        let mut best = (0usize, 0.0f32);
        for k in (k0 - r)..=(k0 + r) {
            if k >= 1 && (k as usize) < bins && spec[k as usize] > best.1 {
                best = (k as usize, spec[k as usize]);
            }
        }
        best
    };
    let mut results: Vec<(f32, usize, f32)> = Vec::new();
    for base in [50.0f32, 60.0] {
        let mut score = 0usize;
        let mut odd = false;
        let mut strength = 0.0f32;
        let mut strongest = (0usize, 0.0f32);
        for h in 1..=8usize {
            let f = base * h as f32;
            if f + 25.0 > 0.45 * rate {
                break;
            }
            let (k, pk) = peak_at(&mean, f);
            let mut around: Vec<f32> = Vec::new();
            for kk in bin(f - 25.0).max(1)..=bin(f + 25.0) {
                let d = (kk as f32 * hz_bin - f).abs();
                if d >= 5.0 && (kk as usize) < bins {
                    around.push(mean[kk as usize]);
                }
            }
            if around.is_empty() {
                continue;
            }
            let mid = around.len() / 2;
            around.select_nth_unstable_by(mid, |x, y| x.total_cmp(y));
            let floor = around[mid].max(total * 1e-14);
            let ratio = pk / floor;
            // Loud enough to matter: above -90 dB of the whole spectrum.
            if ratio > 31.6 && pk > total * 1e-9 {
                score += 1;
                strength += ratio.log10();
                if h % 2 == 1 {
                    odd = true;
                }
                if pk > strongest.1 {
                    strongest = (k, pk);
                }
            }
        }
        if score >= 2 && odd {
            let k = strongest.0;
            let levels: Vec<f32> = frames
                .iter()
                .map(|f| f[k.saturating_sub(1)..=(k + 1).min(bins - 1)].iter().sum())
                .collect();
            let hi = levels.iter().fold(0.0f32, |x, v| x.max(*v));
            let lo = levels.iter().fold(f32::MAX, |x, v| x.min(*v));
            if lo > 0.0 && hi / lo < 4.0 {
                results.push((base, score, strength));
            }
        }
    }
    results
        .into_iter()
        .max_by(|x, y| x.1.cmp(&y.1).then(x.2.total_cmp(&y.2)))
        .map(|r| r.0)
}

/// The order of the linear predictor of the de-clicker.
const AR: usize = 20;
/// Blocks with their own predictor.
const BLOCK: usize = 1024;
/// Blocks for the residual level.
const SUB: usize = 256;
/// Detections closer than this merge into one click.
const JOIN: usize = 8;

/// Predictor coefficients from autocorrelation (Levinson-Durbin):
/// x[n] is predicted as the sum of c[k] x[n - k], k = 1..=order.
fn levinson(r: &[f64], order: usize) -> [f64; AR + 1] {
    let mut a = [0.0f64; AR + 1];
    let mut e = r[0];
    if e.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || !e.is_finite() {
        return a;
    }
    let mut prev = [0.0f64; AR + 1];
    for i in 1..=order.min(AR) {
        let mut acc = r[i];
        for j in 1..i {
            acc -= a[j] * r[i - j];
        }
        let k = acc / e;
        if !k.is_finite() || k.abs() >= 1.0 {
            break;
        }
        prev[..i].copy_from_slice(&a[..i]);
        a[i] = k;
        for j in 1..i {
            a[j] = prev[j] - k * prev[i - j];
        }
        e *= 1.0 - k * k;
        if e <= 0.0 {
            break;
        }
    }
    a
}

/// The autocorrelation (lags 0..=AR) of `x[a..b]`, added to `r`.
fn autocorr_add(x: &[f64], a: usize, b: usize, r: &mut [f64; AR + 1]) {
    for lag in 0..=AR {
        let mut s = 0.0;
        for i in a + lag..b {
            s += x[i] * x[i - lag];
        }
        r[lag] += s;
    }
}

/// Solve `m u = rhs` for a symmetric positive definite `m` (n by n, row
/// major) with a Cholesky factorisation in place; false if it is not.
fn cholesky_solve(m: &mut [f64], rhs: &mut [f64], n: usize) -> bool {
    for j in 0..n {
        let mut d = m[j * n + j];
        for k in 0..j {
            d -= m[j * n + k] * m[j * n + k];
        }
        if d <= 1e-300 || !d.is_finite() {
            return false;
        }
        let d = d.sqrt();
        m[j * n + j] = d;
        for i in j + 1..n {
            let mut s = m[i * n + j];
            for k in 0..j {
                s -= m[i * n + k] * m[j * n + k];
            }
            m[i * n + j] = s / d;
        }
    }
    for i in 0..n {
        let mut s = rhs[i];
        for k in 0..i {
            s -= m[i * n + k] * rhs[k];
        }
        rhs[i] = s / m[i * n + i];
    }
    for i in (0..n).rev() {
        let mut s = rhs[i];
        for k in i + 1..n {
            s -= m[k * n + i] * rhs[k];
        }
        rhs[i] = s / m[i * n + i];
    }
    rhs.iter().all(|v| v.is_finite())
}

/// Predictor coefficients by the covariance method (least squares over
/// the samples of `ranges`, no window): exact for sums of steady tones,
/// which the windowed autocorrelation is not. Falls back to the
/// autocorrelation method when the system is singular.
fn covariance_lpc(y: &[f64], ranges: &[(usize, usize)]) -> [f64; AR + 1] {
    let mut phi = vec![0.0f64; AR * AR];
    let mut psi = vec![0.0f64; AR];
    let mut r = [0.0f64; AR + 1];
    for &(a, b) in ranges {
        autocorr_add(y, a, b, &mut r);
        for t in a + AR..b {
            for i in 0..AR {
                let xi = y[t - 1 - i];
                psi[i] += y[t] * xi;
                for j in 0..=i {
                    phi[i * AR + j] += xi * y[t - 1 - j];
                }
            }
        }
    }
    for i in 0..AR {
        for j in 0..i {
            phi[j * AR + i] = phi[i * AR + j];
        }
    }
    let tr: f64 = (0..AR).map(|i| phi[i * AR + i]).sum::<f64>() / AR as f64;
    for i in 0..AR {
        phi[i * AR + i] += 1e-9 * tr + 1e-30;
    }
    let mut out = [0.0f64; AR + 1];
    if tr > 0.0 && cholesky_solve(&mut phi, &mut psi, AR) {
        out[1..].copy_from_slice(&psi);
        return out;
    }
    r[0] *= 1.0 + 1e-5;
    levinson(&r, AR)
}

/// Fill `y[s..e]` from its surroundings: least-squares AR interpolation
/// (the samples that make the prediction error of the gap and the AR
/// samples after it smallest), with a predictor learned (covariance method) from up to
/// 1024 samples on both sides. Falls back to a straight line near the ends.
fn fill_gap(y: &mut [f64], s: usize, e: usize) {
    let n = y.len();
    let l = e - s;
    let linear = |y: &mut [f64]| {
        let a = if s > 0 { y[s - 1] } else { 0.0 };
        let b = if e < n { y[e] } else { a };
        let a = if s > 0 { a } else { b };
        for i in 0..l {
            let t = (i + 1) as f64 / (l + 1) as f64;
            y[s + i] = a + (b - a) * t;
        }
    };
    if s < AR + 1 || e + AR + 1 > n {
        linear(y);
        return;
    }
    let a = covariance_lpc(y, &[(s.saturating_sub(BLOCK), s), (e, (e + BLOCK).min(n))]);
    // The prediction error filter: c[0] = 1, c[k] = -a[k].
    let mut c = [0.0f64; AR + 1];
    c[0] = 1.0;
    for k in 1..=AR {
        c[k] = -a[k];
    }
    let mut rc = [0.0f64; AR + 1];
    for d in 0..=AR {
        rc[d] = (0..=AR - d).map(|t| c[t] * c[t + d]).sum();
    }
    // The error of rows s..e + AR with the gap set to zero.
    let saved: Vec<f64> = y[s..e].to_vec();
    y[s..e].fill(0.0);
    let rows = l + AR;
    let b: Vec<f64> = (0..rows)
        .map(|j| {
            let t = s + j;
            (0..=AR).map(|k| c[k] * y[t - k]).sum()
        })
        .collect();
    let mut m = vec![0.0f64; l * l];
    for i in 0..l {
        for j in 0..l {
            let d = i.abs_diff(j);
            m[i * l + j] = if d <= AR { rc[d] } else { 0.0 };
        }
    }
    let mut rhs: Vec<f64> = (0..l)
        .map(|j| {
            // Rows t = s + j + k for k = 0..=AR hold unknown j with c[k].
            -(0..=AR).map(|k| c[k] * b[j + k]).sum::<f64>()
        })
        .collect();
    if cholesky_solve(&mut m, &mut rhs, l) {
        y[s..e].copy_from_slice(&rhs);
    } else {
        y[s..e].copy_from_slice(&saved);
        linear(y);
    }
}

/// The median of a slice (reorders it).
fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    v[mid]
}

/// One pass of the de-clicker over `y`: a predictor per block, the
/// forward and backward prediction errors against their local level, and
/// the outliers rebuilt. Returns the repaired ranges; None when cancelled.
fn declick_pass(y: &mut [f64], k: f32, max_gap: usize, job: &Job) -> Option<Vec<(usize, usize)>> {
    let n = y.len();
    // A predictor per block from a Hann window twice the block.
    let nb = n.div_ceil(BLOCK);
    let win: Vec<f64> = hann(2 * BLOCK).iter().map(|v| *v as f64).collect();
    let mut seg = vec![0.0f64; 2 * BLOCK];
    let mut coefs: Vec<[f64; AR + 1]> = Vec::with_capacity(nb);
    for b in 0..nb {
        let start = (b * BLOCK + BLOCK / 2) as isize - BLOCK as isize;
        for (i, s) in seg.iter_mut().enumerate() {
            let t = start + i as isize;
            *s = if t >= 0 && (t as usize) < n {
                y[t as usize] * win[i]
            } else {
                0.0
            };
        }
        let mut r = [0.0f64; AR + 1];
        autocorr_add(&seg, 0, seg.len(), &mut r);
        r[0] *= 1.0 + 1e-5;
        coefs.push(levinson(&r, AR));
        if b % 256 == 0 && job.cancelled() {
            return None;
        }
    }
    // The forward error jumps at the first sample of a click (and rings
    // for AR samples after it), the backward error at the last one (and
    // rings before it).
    let mut ef = vec![0.0f32; n];
    let mut eb = vec![0.0f32; n];
    for i in AR..n - AR {
        let a = &coefs[i / BLOCK];
        let (mut f, mut b) = (y[i], y[i]);
        for kk in 1..=AR {
            f -= a[kk] * y[i - kk];
            b -= a[kk] * y[i + kk];
        }
        ef[i] = f.abs() as f32;
        eb[i] = b.abs() as f32;
    }
    if job.cancelled() {
        return None;
    }
    // The local level: the median of the smaller error per sub-block, the
    // largest of five neighbours (a drum hit raises its own blocks, a
    // click does not).
    let ns = n.div_ceil(SUB);
    let mut tmp: Vec<f32> = Vec::with_capacity(SUB);
    let med: Vec<f32> = (0..ns)
        .map(|s| {
            tmp.clear();
            tmp.extend((s * SUB..((s + 1) * SUB).min(n)).map(|i| ef[i].min(eb[i])));
            median(&mut tmp)
        })
        .collect();
    let level: Vec<f32> = (0..ns)
        .map(|s| {
            let lo = s.saturating_sub(2);
            let hi = (s + 2).min(ns - 1);
            k * med[lo..=hi].iter().fold(1e-9f32, |m, v| m.max(*v))
        })
        .collect();
    let fwd = |i: usize| ef[i] > level[i / SUB];
    let bwd = |i: usize| eb[i] > level[i / SUB];
    let mut fixed = Vec::new();
    let mut i = AR;
    while i < n - AR {
        if !fwd(i) && !bwd(i) {
            i += 1;
            continue;
        }
        // A group of outliers no more than JOIN apart; the click runs from
        // its first forward to its last backward outlier.
        let (mut first_f, mut last_b) = (None, None);
        let mut last = i;
        let mut j = i;
        while j < n - AR && j <= last + JOIN {
            let (f, b) = (fwd(j), bwd(j));
            if f || b {
                last = j;
            }
            if f && first_f.is_none() {
                first_f = Some(j);
            }
            if b {
                last_b = Some(j);
            }
            j += 1;
        }
        // Only the ringing of one error (no click of its own) is skipped.
        if let (Some(a0), Some(b0)) = (first_f, last_b) {
            let s = a0.min(b0).saturating_sub(2);
            let e = (a0.max(b0) + 3).min(n);
            if e - s <= max_gap + 5 {
                fill_gap(y, s, e);
                fixed.push((s, e));
            }
        }
        i = j;
    }
    Some(fixed)
}

/// One channel of the de-clicker (two passes: the second, with
/// predictors learned from the repaired audio, catches what the clicks
/// hid in the first); None when cancelled.
fn declick_channel(
    x: &[f32],
    k: f32,
    max_gap: usize,
    job: &Job,
    part: (f32, f32),
) -> Option<(Vec<f32>, usize)> {
    let n = x.len();
    if n < 4 * AR + 2 * JOIN + 8 {
        return Some((x.to_vec(), 0));
    }
    let mut y: Vec<f64> = x
        .iter()
        .map(|v| if v.is_finite() { *v as f64 } else { 0.0 })
        .collect();
    let first = declick_pass(&mut y, k, max_gap, job)?;
    job.set(part.0 + 0.5 * part.1);
    let mut count = first.len();
    if !first.is_empty() {
        let second = declick_pass(&mut y, k, max_gap, job)?;
        // Count only clicks the first pass did not touch.
        count += second
            .iter()
            .filter(|(s, e)| {
                !first
                    .iter()
                    .any(|(a, b)| *s < b + max_gap && a < &(e + max_gap))
            })
            .count();
    }
    Some((y.iter().map(|v| *v as f32).collect(), count))
}

/// De-clicker for vinyl. A linear predictor (order 20, learned per block
/// of 1024 samples) runs forward and backward. A click is where the
/// forward error jumps far above its local level and the backward error
/// does too, at most 2 ms later: the level is the largest median of the
/// surrounding 256-sample blocks, times 40 at sensitivity 0 down to 4 at
/// 100 (about 12.6 at 50). Its samples are rebuilt by least-squares AR
/// interpolation. Longer bursts (drum hits, noise) raise the level or run
/// past 2 ms and are left alone. A second pass with predictors learned
/// from the repaired audio catches what the clicks hid in the first.
/// Returns the audio and how many clicks were fixed.
pub fn declick(a: &Audio, sensitivity: f32, job: &Job) -> (Audio, usize) {
    if a.is_empty() || !usable_rate(a.rate) {
        return (a.clone(), 0);
    }
    let s = if sensitivity.is_finite() {
        sensitivity.clamp(0.0, 100.0)
    } else {
        50.0
    };
    let k = 40.0 * 0.1f32.powf(s / 100.0);
    let max_gap = ((0.002 * a.rate).round() as usize).max(2);
    let chans = a.channels() as f32;
    let mut out = Audio {
        rate: a.rate,
        ch: Vec::with_capacity(a.channels()),
    };
    let mut fixed = 0;
    for (c, ch) in a.ch.iter().enumerate() {
        match declick_channel(ch, k, max_gap, job, (c as f32 / chans, 1.0 / chans)) {
            Some((y, nfix)) => {
                out.ch.push(y);
                fixed += nfix;
            }
            None => return (a.clone(), 0),
        }
    }
    job.set(1.0);
    (out, fixed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::Noise;
    use std::f32::consts::TAU;

    const SR: f32 = 48000.0;

    fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU * f * i as f32 / SR).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        if x.is_empty() {
            return 0.0;
        }
        (x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len() as f64).sqrt() as f32
    }

    fn db(x: f32) -> f32 {
        20.0 * x.max(1e-12).log10()
    }

    /// The amplitude of the `f` Hz component (least squares over whole cycles).
    fn tone_amp(x: &[f32], f: f32) -> f32 {
        let (mut s, mut c) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let ph = (TAU as f64) * f as f64 * i as f64 / SR as f64;
            s += *v as f64 * ph.sin();
            c += *v as f64 * ph.cos();
        }
        (2.0 * (s * s + c * c).sqrt() / x.len() as f64) as f32
    }

    #[test]
    fn denoise_pulls_the_floor_down_and_keeps_the_tone() {
        let n = (1.5 * SR) as usize;
        let quiet = (0.5 * SR) as usize;
        let mut rng = Noise::new(7);
        let noise: Vec<f32> = (0..n).map(|_| 0.03 * rng.next()).collect();
        let tone = sine(1000.0, 0.3, n);
        let mut mix = noise.clone();
        for (m, t) in mix[quiet..].iter_mut().zip(&tone[quiet..]) {
            *m += t;
        }
        let a = Audio::new(SR, vec![mix.clone(), mix.clone()]);
        let p = learn_noise(&a.slice(0, quiet)).expect("profile");
        let job = Job::new();
        let out = denoise(&a, &p, 24.0, 50.0, &job);
        assert_eq!(out.len(), a.len());
        assert_eq!(out.channels(), 2);
        // The noise-only part (away from the edge and the tone).
        let before = rms(&mix[4800..quiet - 4800]);
        let after = rms(&out.ch[0][4800..quiet - 4800]);
        assert!(
            db(before) - db(after) >= 12.0,
            "{} {}",
            db(before),
            db(after)
        );
        // The noise under the tone.
        let seg = quiet + 4800..n - 4800;
        let res_in: Vec<f32> = seg.clone().map(|i| mix[i] - tone[i]).collect();
        let t_out = tone_amp(&out.ch[1][seg.clone()], 1000.0);
        assert!((db(t_out) - db(0.3)).abs() < 1.0, "tone {}", db(t_out));
        let res_out: Vec<f32> = seg
            .clone()
            .map(|i| out.ch[1][i] - t_out / 0.3 * tone[i])
            .collect();
        assert!(db(rms(&res_in)) - db(rms(&res_out)) >= 12.0);
        assert_eq!(job.progress(), 1.0);
        // Silence stays silence.
        let s = Audio::silence(SR, 1, 20000);
        let o = denoise(&s, &p, 24.0, 50.0, &job);
        assert!(o.ch[0].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn learn_noise_needs_enough() {
        assert!(learn_noise(&Audio::silence(SR, 1, 1000)).is_none());
        assert!(learn_noise(&Audio::silence(SR, 2, 4800)).is_some());
        assert!(learn_noise(&Audio::new(0.0, vec![vec![0.0; 9000]])).is_none());
        let p = learn_noise(&Audio::silence(SR, 1, 4800)).unwrap();
        assert_eq!(p.bins(), 1025);
        assert!(p.db().iter().all(|v| v.is_finite()));
    }

    fn hum(base: f32, n: usize) -> Vec<f32> {
        let amps = [0.1f32, 0.05, 0.04, 0.02, 0.015, 0.01];
        (0..n)
            .map(|i| {
                amps.iter()
                    .enumerate()
                    .map(|(h, a)| {
                        a * (TAU * base * (h + 1) as f32 * i as f32 / SR + 0.3 * h as f32).sin()
                    })
                    .sum()
            })
            .collect()
    }

    #[test]
    fn dehum_removes_hum_and_keeps_the_tone() {
        let n = SR as usize;
        let tone = sine(1000.0, 0.3, n);
        let h = hum(50.0, n);
        let mix: Vec<f32> = tone.iter().zip(&h).map(|(a, b)| a + b).collect();
        let a = Audio::new(SR, vec![mix]);
        let out = dehum(&a, 50.0, 8, 50.0, &Job::new());
        assert_eq!(out.len(), n);
        let res: Vec<f32> = out.ch[0].iter().zip(&tone).map(|(o, t)| o - t).collect();
        // Over the whole length, edges included.
        let down = db(rms(&h)) - db(rms(&res));
        assert!(down > 30.0, "hum down {down}");
        let t = tone_amp(&out.ch[0], 1000.0);
        assert!((db(t) - db(0.3)).abs() < 0.5, "tone {}", db(t));
    }

    #[test]
    fn detect_hum_finds_50_and_60() {
        let n = SR as usize;
        let tone = sine(1000.0, 0.3, n);
        let mut rng = Noise::new(3);
        for base in [50.0f32, 60.0] {
            let h = hum(base, n);
            let mix: Vec<f32> = tone
                .iter()
                .zip(&h)
                .map(|(a, b)| a + 0.05 * b + 0.001 * rng.next())
                .collect();
            assert_eq!(detect_hum(&Audio::new(SR, vec![mix])), Some(base));
        }
        assert_eq!(detect_hum(&Audio::new(SR, vec![tone])), None);
        let noise: Vec<f32> = (0..n).map(|_| 0.1 * rng.next()).collect();
        assert_eq!(detect_hum(&Audio::new(SR, vec![noise])), None);
    }

    #[test]
    fn declick_fixes_clicks_and_leaves_music_alone() {
        let n = SR as usize;
        let clean: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                0.4 * (TAU * 440.0 * t).sin() + 0.15 * (TAU * 1250.0 * t).sin()
            })
            .collect();
        let mut x = clean.clone();
        let mut rng = Noise::new(11);
        let mut clicks = Vec::new();
        for c in 0..20 {
            let at = 1500 + c * 2300 + (rng.next().abs() * 400.0) as usize;
            let len = 1 + (rng.next().abs() * 40.0) as usize;
            let amp = 0.3 + 0.5 * rng.next().abs();
            for k in 0..len {
                let env = 1.0 - k as f32 / len as f32;
                x[at + k] += amp * env * if rng.next() > 0.0 { 1.0 } else { -1.0 };
            }
            clicks.push((at, len));
        }
        let (out, fixed) = declick(&Audio::new(SR, vec![x.clone()]), 50.0, &Job::new());
        assert!((18..=21).contains(&fixed), "fixed {fixed}");
        let mut repaired = 0;
        for (at, len) in &clicks {
            let e: f32 = (*at..at + len)
                .map(|i| (out.ch[0][i] - clean[i]).abs())
                .fold(0.0, f32::max);
            if e < 0.05 {
                repaired += 1;
            }
        }
        assert!(repaired >= 18, "repaired {repaired}");
        let err: Vec<f32> = out.ch[0].iter().zip(&clean).map(|(a, b)| a - b).collect();
        assert!(db(rms(&err)) - db(rms(&clean)) < -40.0);

        // Music: tones with a slow swell and a drum hit.
        let mut rng = Noise::new(5);
        let music: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let swell = 0.6 + 0.4 * (TAU * 0.7 * t).sin();
                let mut v = swell
                    * (0.2 * (TAU * 220.0 * t).sin()
                        + 0.12 * (TAU * 330.0 * t + 0.5).sin()
                        + 0.08 * (TAU * 554.4 * t + 1.0).sin());
                let d = t - 0.5;
                if d >= 0.0 {
                    let env = (-d / 0.06).exp();
                    v += env * (0.5 * (TAU * 60.0 * d).sin() + 0.3 * rng.next());
                }
                v
            })
            .collect();
        let (out, fixed) = declick(&Audio::new(SR, vec![music.clone()]), 50.0, &Job::new());
        assert!(fixed <= 2, "changed {fixed}");
        let err: Vec<f32> = out.ch[0].iter().zip(&music).map(|(a, b)| a - b).collect();
        assert!(db(rms(&err)) - db(rms(&music)) < -40.0);
    }

    #[test]
    fn a_gap_of_tones_is_rebuilt() {
        let n = 8000;
        let clean: Vec<f64> = (0..n)
            .map(|i| {
                let t = i as f64 / 48000.0;
                0.4 * (std::f64::consts::TAU * 440.0 * t).sin()
                    + 0.15 * (std::f64::consts::TAU * 1250.0 * t).sin()
            })
            .collect();
        for l in [5usize, 20, 40, 60] {
            let mut y = clean.clone();
            for v in y[4000..4000 + l].iter_mut() {
                *v += 0.5;
            }
            fill_gap(&mut y, 4000, 4000 + l);
            let e = (4000..4000 + l)
                .map(|i| (y[i] - clean[i]).abs())
                .fold(0.0, f64::max);
            assert!(e < 1e-6, "gap {l} err {e}");
        }
    }

    #[test]
    fn nothing_breaks_on_odd_input() {
        let job = Job::new();
        let p = learn_noise(&Audio::silence(SR, 1, 4800)).unwrap();
        let inputs = [
            Audio::new(SR, vec![]),
            Audio::new(SR, vec![vec![0.5]]),
            Audio::new(SR, vec![vec![0.1, -0.2, 0.3], vec![0.0, 0.0, 0.0]]),
            Audio::silence(SR, 2, 3000),
            Audio::new(0.0, vec![vec![0.3; 100]]),
            Audio::new(8000.0, vec![sine(50.0, 0.5, 200)]),
        ];
        for a in &inputs {
            let o = denoise(a, &p, 24.0, 50.0, &job);
            assert_eq!(o.len(), a.len());
            assert!(o.ch.iter().flatten().all(|v| v.is_finite()));
            let o = dehum(a, 50.0, 16, 100.0, &job);
            assert_eq!(o.len(), a.len());
            assert!(o.ch.iter().flatten().all(|v| v.is_finite()));
            let (o, _) = declick(a, 100.0, &job);
            assert_eq!(o.len(), a.len());
            assert!(o.ch.iter().flatten().all(|v| v.is_finite()));
            assert!(detect_hum(a).is_none());
        }
        // Silence gets no clicks.
        assert_eq!(declick(&Audio::silence(SR, 1, 20000), 100.0, &job).1, 0);
        // A cancelled job returns the input.
        let a = Audio::new(SR, vec![sine(440.0, 0.5, 20000)]);
        job.cancel();
        assert_eq!(dehum(&a, 50.0, 4, 50.0, &job), a);
    }
}

//! Measuring a space: an exponential sine sweep (Farina) is played into
//! the room and recorded; dividing the recording's spectrum by the sweep's
//! (regularised outside the swept band) gives the room's impulse response.
//! Harmonic distortion of the speaker lands at negative times and falls
//! away when the response is cut at its start.
use niruaudio::dsp::fft::{Complex, Fft};

/// The lowest swept frequency, Hz.
pub const F1: f32 = 20.0;

/// The highest swept frequency at `rate` (the same at 44.1 kHz and above,
/// so a sweep saved at one rate and recorded at another still matches).
pub fn f2(rate: f32) -> f32 {
    if rate >= 44100.0 {
        19800.0
    } else {
        0.45 * rate
    }
}

/// The sweep, `seconds` long at `rate`, peak 1, with short fades.
pub fn sweep(rate: f32, seconds: f32) -> Vec<f32> {
    let n = (seconds.max(0.5) * rate) as usize;
    let t_len = n as f64 / rate as f64;
    let (f1, f2) = (F1 as f64, f2(rate) as f64);
    let k = (f2 / f1).ln();
    let fade_in = (0.05 * rate) as usize;
    let fade_out = (0.01 * rate) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / rate as f64;
            let ph = std::f64::consts::TAU * f1 * t_len / k * ((t / t_len * k).exp() - 1.0);
            let mut g = 1.0;
            if i < fade_in {
                g = 0.5 - 0.5 * (std::f64::consts::PI * i as f64 / fade_in as f64).cos();
            }
            if i + fade_out > n {
                let j = (n - i) as f64 / fade_out as f64;
                g *= 0.5 - 0.5 * (std::f64::consts::PI * j).cos();
            }
            (g * ph.sin()) as f32
        })
        .collect()
}

/// The raw impulse responses (one per recorded channel) of `rec` made
/// with `sweep` at `rate`: the response starts at index 0 plus whatever
/// delay the playback and recording added. As long as the recording
/// after the sweep.
pub fn deconvolve(rec: &[Vec<f32>], sweep: &[f32], rate: f32) -> Vec<Vec<f32>> {
    let len = rec.iter().map(|c| c.len()).max().unwrap_or(0);
    if len == 0 || sweep.is_empty() {
        return vec![Vec::new(); rec.len()];
    }
    let n = (len + sweep.len()).next_power_of_two().max(1024);
    let fft = Fft::new(n);
    let mut x: Vec<Complex> = (0..n)
        .map(|i| Complex::new(sweep.get(i).copied().unwrap_or(0.0), 0.0))
        .collect();
    fft.forward(&mut x);
    // The inverse filter X* / (|X|^2 + eps): eps is tiny inside the swept
    // band and large outside it, with smooth edges.
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.norm_sqr())).max(1e-30);
    let (lo, hi) = (F1, f2(rate));
    let inv: Vec<Complex> = (0..n)
        .map(|k| {
            let kk = k.min(n - k);
            let f = kk as f32 * rate / n as f32;
            let band = if f < lo {
                (f / lo).powi(2)
            } else if f > hi {
                ((rate * 0.5 - f) / (rate * 0.5 - hi).max(1.0))
                    .clamp(0.0, 1.0)
                    .powi(2)
            } else {
                1.0
            };
            let eps = peak * (1e-6 + 0.1 * (1.0 - band));
            let v = x[k];
            let d = v.norm_sqr() + eps;
            Complex::new(v.re / d, -v.im / d)
        })
        .collect();
    // Past the recording's length minus the sweep's, fewer and fewer
    // recorded samples add up (the noise falls away): not a response.
    let keep = len.saturating_sub(sweep.len()).max(len / 4).max(1);
    let mut out = Vec::with_capacity(rec.len());
    // Two recorded channels per transform (real and imaginary parts).
    for pair in rec.chunks(2) {
        let mut y: Vec<Complex> = (0..n)
            .map(|i| {
                Complex::new(
                    pair[0].get(i).copied().unwrap_or(0.0),
                    pair.get(1).and_then(|c| c.get(i)).copied().unwrap_or(0.0),
                )
            })
            .collect();
        fft.forward(&mut y);
        for (v, g) in y.iter_mut().zip(&inv) {
            *v = v.mul(*g);
        }
        fft.inverse(&mut y);
        out.push(y[..keep].iter().map(|v| v.re).collect());
        if pair.len() > 1 {
            out.push(y[..keep].iter().map(|v| v.im).collect());
        }
    }
    out
}

/// Cut a raw response to what matters: from 2 ms before its first peak
/// to where it sinks into the noise, faded at both ends, and peak
/// normalised to -1 dBFS. Channels that are copies of the first become
/// one. Returns the channels and where the cut started.
pub fn finish(mut raw: Vec<Vec<f32>>, rate: f32, max_seconds: f32) -> (Vec<Vec<f32>>, usize) {
    if raw.len() == 2 {
        let peak = raw[0].iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-20);
        let diff = raw[0]
            .iter()
            .zip(&raw[1])
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        if diff < peak * 1e-4 {
            raw.truncate(1);
        }
    }
    let n = raw.iter().map(|c| c.len()).max().unwrap_or(0);
    if n == 0 {
        return (raw, 0);
    }
    let e: Vec<f32> = (0..n)
        .map(|i| {
            raw.iter()
                .map(|c| c.get(i).map(|v| v * v).unwrap_or(0.0))
                .sum()
        })
        .collect();
    let peak_at = e
        .iter()
        .enumerate()
        .fold((0, 0.0f32), |m, (i, v)| if *v > m.1 { (i, *v) } else { m })
        .0;
    let start = peak_at.saturating_sub((0.002 * rate) as usize);
    // The noise floor: the quietest stretch after the peak, in 20 ms windows.
    let w = ((0.02 * rate) as usize).max(16);
    let wins: Vec<f32> = e[start..]
        .chunks(w)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    let floor = if wins.len() > 8 {
        let tail = &wins[wins.len() * 3 / 4..];
        tail.iter().sum::<f32>() / tail.len() as f32
    } else {
        0.0
    };
    let limit = floor * 4.0; // 6 dB above the floor
    let last = wins
        .iter()
        .rposition(|v| *v > limit)
        .unwrap_or(wins.len() - 1);
    let mut end = (start + (last + 1) * w).min(n);
    end = end
        .min(start + (max_seconds * rate) as usize)
        .max(start + 16.min(n - start));
    let len = end - start;
    let gmax = raw
        .iter()
        .flat_map(|c| c[start.min(c.len())..end.min(c.len())].iter())
        .fold(0.0f32, |m, v| m.max(v.abs()))
        .max(1e-20);
    let g = 0.891 / gmax;
    let fade_in = ((0.001 * rate) as usize).min(len / 4);
    let fade_out = ((len as f32 * 0.1) as usize)
        .max((0.01 * rate) as usize)
        .min(len / 2);
    let out = raw
        .iter()
        .map(|c| {
            let mut v: Vec<f32> = (start..end)
                .map(|i| c.get(i).copied().unwrap_or(0.0) * g)
                .collect();
            for (k, s) in v.iter_mut().take(fade_in).enumerate() {
                *s *= k as f32 / fade_in.max(1) as f32;
            }
            let m = v.len();
            for k in 0..fade_out.min(m) {
                let t = (k + 1) as f32 / fade_out as f32;
                v[m - 1 - k] *= 1.0 - (0.5 + 0.5 * (std::f32::consts::PI * t).cos());
            }
            v
        })
        .collect();
    (out, start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::{Biquad, Noise, Shape};

    /// A known room: a delay, a strong first arrival and a band-limited
    /// decaying tail, in two different channels.
    fn room(rate: f32, delay: usize, seed: u32) -> Vec<f32> {
        let n = (0.6 * rate) as usize;
        let mut g = Noise::new(seed);
        for _ in 0..10 {
            g.next();
        }
        let mut lp = Biquad::default();
        lp.design(Shape::LowPass, rate, 8000.0, 0.707, 0.0);
        let mut lp2 = Biquad::default();
        lp2.design(Shape::LowPass, rate, 8000.0, 0.707, 0.0);
        let mut hp = Biquad::default();
        hp.design(Shape::HighPass, rate, 60.0, 0.707, 0.0);
        let mut h = vec![0.0f32; delay + n];
        for i in 0..n {
            let mut v = 0.3 * g.next() * (-(i as f32) / (0.08 * rate)).exp();
            if i == 0 {
                v += 1.0;
            }
            h[delay + i] = hp.tick(lp2.tick(lp.tick(v)));
        }
        h
    }

    fn convolve(x: &[f32], h: &[f32]) -> Vec<f32> {
        // Through the FFT (the direct sum would be slow in debug builds).
        let n = (x.len() + h.len()).next_power_of_two();
        let fft = Fft::new(n);
        let mut a: Vec<Complex> = (0..n)
            .map(|i| Complex::new(x.get(i).copied().unwrap_or(0.0), 0.0))
            .collect();
        let mut b: Vec<Complex> = (0..n)
            .map(|i| Complex::new(h.get(i).copied().unwrap_or(0.0), 0.0))
            .collect();
        fft.forward(&mut a);
        fft.forward(&mut b);
        for (p, q) in a.iter_mut().zip(&b) {
            *p = p.mul(*q);
        }
        fft.inverse(&mut a);
        a[..x.len() + h.len() - 1].iter().map(|v| v.re).collect()
    }

    #[test]
    fn the_sweep_is_clean() {
        let s = sweep(48000.0, 2.0);
        assert_eq!(s.len(), 96000);
        assert!(s.iter().all(|v| v.abs() <= 1.0));
        assert!(s[0].abs() < 1e-6 && s.last().unwrap().abs() < 1e-3);
    }

    #[test]
    fn deconvolution_recovers_a_known_room_from_a_noisy_recording() {
        let rate = 48000.0;
        let sw = sweep(rate, 3.0);
        let level = 0.25;
        let delay = 700; // the round trip through the interface and the air
        let truth = [room(rate, delay, 3), room(rate, delay, 8)];
        let tail = (1.0 * rate) as usize;
        let mut noise = Noise::new(77);
        let rec: Vec<Vec<f32>> = truth
            .iter()
            .map(|h| {
                let mut y = convolve(&sw, h);
                y.resize(sw.len() + tail, 0.0);
                for v in y.iter_mut() {
                    *v = *v * level + 1e-4 * noise.next(); // -80 dB noise
                }
                y
            })
            .collect();
        let got = deconvolve(&rec, &sw, rate);
        assert_eq!(got.len(), 2);
        for (h, g) in truth.iter().zip(&got) {
            let mut err = 0.0f64;
            let mut sig = 0.0f64;
            for i in 0..h.len() {
                let want = h[i] as f64 * level as f64;
                err += (g[i] as f64 - want).powi(2);
                sig += want * want;
            }
            let db = 10.0 * (err / sig).log10();
            eprintln!("deconvolution error {db:.1} dB");
            assert!(db < -30.0, "{db}");
        }
        // Cut and normalised: it starts 2 ms before the first arrival.
        let (ir, start) = finish(got, rate, 20.0);
        assert_eq!(ir.len(), 2);
        assert!((start as i64 - (delay as i64 - 96)).abs() <= 6, "{start}");
        let peak = ir.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.891).abs() < 1e-3);
        // Cut near where the tail meets the noise (about 0.6 s here).
        let secs = ir[0].len() as f32 / rate;
        assert!(secs > 0.3 && secs < 1.0, "{secs}");
    }

    #[test]
    fn a_mono_recording_gives_a_mono_response() {
        let rate = 44100.0;
        let sw = sweep(rate, 1.0);
        let h = room(rate, 100, 4);
        let mut y = convolve(&sw, &h);
        y.resize(sw.len() + 30000, 0.0);
        let got = deconvolve(&[y.clone(), y], &sw, rate);
        let (ir, _) = finish(got, rate, 20.0);
        assert_eq!(ir.len(), 1);
    }
}

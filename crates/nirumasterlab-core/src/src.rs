//! Offline sample rate conversion for mastering.
//!
//! Based on the Kaiser windowed-sinc polyphase resampler of NIRUNAM (as
//! copied into NIRUSAMPLE, plugins/nirusample/src/resample.rs), improved
//! for masters:
//!
//! * The filter is designed from the lower of the two rates: the passband
//!   reaches 0.4536 of it (20.0 kHz at 44.1 kHz, 21.8 kHz at 48 kHz) and
//!   the stopband starts at its Nyquist frequency, so nothing aliases or
//!   images anywhere. Kaiser window for 125 dB (beta 12.8), 96 taps each
//!   side in samples of the lower rate (the Kaiser estimate asks for
//!   176 in all): ripple about 1e-6
//!   (far below 0.01 dB) and the stopband more than 120 dB down.
//! * Coefficients and accumulation in f64, and no normalisation per
//!   phase (that would add errors of the size of the ripple).
//! * Exact rational positions: output `m` sits at input position
//!   `m * from / to` (no delay, a centred filter), and the output has
//!   `round(len * to / from)` samples. Ratios whose reduced output rate
//!   has up to 4096 phases (every pair of 44.1, 48, 88.2, 96, 176.4 and
//!   192 kHz) use an exact phase table; other ratios evaluate the kernel
//!   from a table of 512 points per sample with cubic Lagrange
//!   interpolation (error below 1e-10).
//! * The output is split over threads.

use std::f64::consts::PI;

/// The passband edge and the cutoff relative to the lower rate.
const PASS: f64 = 0.4536;
const CUTOFF: f64 = (PASS + 0.5) * 0.5;
/// Half the filter length in samples of the lower rate.
pub const HALF_LOW: usize = 96;
/// Kaiser beta for about 125 dB.
const BETA: f64 = 12.8;
/// The most phases of an exact table.
const MAX_PHASES: usize = 4096;
/// Kernel points per input sample for other ratios.
const FINE: usize = 512;

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..200 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// A conversion `from -> to`: its filter, ready to render any range of
/// output samples.
pub struct Plan {
    /// The reduced ratio: output m sits at input position m * a / b.
    a: u64,
    b: u64,
    /// Half the filter length in input samples.
    half: usize,
    kernel: Kernel,
}

enum Kernel {
    /// `b` rows of `2 * half` taps; row p is for position fraction p / b.
    Exact(Vec<f64>),
    /// The kernel at `FINE` points per sample from -half - 2 to half + 2.
    Fine(Vec<f64>),
}

impl Plan {
    pub fn new(from: u32, to: u32) -> Plan {
        assert!(from > 0 && to > 0, "sample rates must be positive");
        let g = gcd(from as u64, to as u64);
        let (a, b) = (from as u64 / g, to as u64 / g);
        let low = from.min(to) as f64;
        let ratio = from as f64 / low;
        let half = (HALF_LOW as f64 * ratio).ceil() as usize;
        // Cutoff in cycles per input sample.
        let fc = CUTOFF * low / from as f64;
        let i0b = bessel_i0(BETA);
        let h = move |x: f64| -> f64 {
            let t = x / half as f64;
            if t.abs() >= 1.0 {
                return 0.0;
            }
            let win = bessel_i0(BETA * (1.0 - t * t).sqrt()) / i0b;
            let arg = 2.0 * fc * x;
            let sinc = if arg.abs() < 1e-12 {
                1.0
            } else {
                (PI * arg).sin() / (PI * arg)
            };
            2.0 * fc * sinc * win
        };
        let taps = 2 * half;
        let kernel = if (b as usize) <= MAX_PHASES {
            let mut t = vec![0.0f64; b as usize * taps];
            for p in 0..b as usize {
                let frac = p as f64 / b as f64;
                for j in 0..taps {
                    // Tap j reads input floor(u) - half + 1 + j.
                    t[p * taps + j] = h(frac + half as f64 - 1.0 - j as f64);
                }
            }
            Kernel::Exact(t)
        } else {
            let n = (taps + 4) * FINE + 1;
            let t = (0..n)
                .map(|k| h(k as f64 / FINE as f64 - half as f64 - 2.0))
                .collect();
            Kernel::Fine(t)
        };
        Plan { a, b, half, kernel }
    }

    /// Half the filter length in input samples.
    pub fn half(&self) -> usize {
        self.half
    }

    /// The output length for `len` input samples: round(len * to / from).
    pub fn out_len(&self, len: usize) -> usize {
        ((len as u128 * self.b as u128 + self.a as u128 / 2) / self.a as u128) as usize
    }

    /// Render outputs `m0 .. m0 + out.len()` from input `xp`, which holds
    /// the signal with `half` zeros before it and `half + 1` after it.
    pub fn render(&self, xp: &[f64], m0: usize, out: &mut [f32]) {
        let taps = 2 * self.half;
        let mut row = vec![0.0f64; taps];
        for (k, o) in out.iter_mut().enumerate() {
            let num = (m0 + k) as u64 * self.a;
            let i0 = (num / self.b) as usize;
            let rem = num % self.b;
            // Input i0 - half + 1 + j sits at xp[i0 + 1 + j].
            let x = &xp[i0 + 1..i0 + 1 + taps];
            let v = match &self.kernel {
                Kernel::Exact(t) => {
                    let p = rem as usize;
                    dot(x, &t[p * taps..(p + 1) * taps])
                }
                Kernel::Fine(t) => {
                    let frac = rem as f64 / self.b as f64;
                    for (j, r) in row.iter_mut().enumerate() {
                        let d = frac + self.half as f64 - 1.0 - j as f64;
                        *r = lagrange(t, (d + self.half as f64 + 2.0) * FINE as f64);
                    }
                    dot(x, &row)
                }
            };
            *o = v as f32;
        }
    }
}

/// Cubic Lagrange interpolation of `t` at fractional index `pos`.
#[inline]
fn lagrange(t: &[f64], pos: f64) -> f64 {
    let i = pos.floor() as usize;
    let f = pos - i as f64;
    let (y0, y1, y2, y3) = (t[i - 1], t[i], t[i + 1], t[i + 2]);
    let c0 = -f * (f - 1.0) * (f - 2.0) / 6.0;
    let c1 = (f + 1.0) * (f - 1.0) * (f - 2.0) / 2.0;
    let c2 = -(f + 1.0) * f * (f - 2.0) / 2.0;
    let c3 = (f + 1.0) * f * (f - 1.0) / 6.0;
    c0 * y0 + c1 * y1 + c2 * y2 + c3 * y3
}

#[inline]
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut acc = [0.0f64; 8];
    let mut ca = a.chunks_exact(8);
    let mut cb = b.chunks_exact(8);
    for (x, y) in (&mut ca).zip(&mut cb) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    let mut s = ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7]));
    for (x, y) in ca.remainder().iter().zip(cb.remainder()) {
        s += x * y;
    }
    s
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 32)
}

/// The padded f64 copy of the input `render` reads.
fn pad(x: &[f32], half: usize) -> Vec<f64> {
    let mut p = vec![0.0f64; x.len() + 2 * half + 2];
    for (d, &s) in p[half..].iter_mut().zip(x) {
        *d = s as f64;
    }
    p
}

fn convert_with(plan: &Plan, xs: &[&[f32]], workers: usize) -> Vec<Vec<f32>> {
    let padded: Vec<Vec<f64>> = xs.iter().map(|x| pad(x, plan.half)).collect();
    let mut outs: Vec<Vec<f32>> = xs
        .iter()
        .map(|x| vec![0.0; plan.out_len(x.len())])
        .collect();
    let per = workers.div_ceil(xs.len().max(1)).max(1);
    std::thread::scope(|s| {
        for (xp, out) in padded.iter().zip(outs.iter_mut()) {
            let chunk = out.len().div_ceil(per).max(4096);
            for (c, part) in out.chunks_mut(chunk).enumerate() {
                s.spawn(move || plan.render(xp, c * chunk, part));
            }
        }
    });
    outs
}

/// Convert one channel from rate `from` to rate `to`.
pub fn convert(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let plan = Plan::new(from, to);
    convert_with(&plan, &[x], threads())
        .pop()
        .unwrap_or_default()
}

/// Convert a stereo pair (both channels and parts of each in parallel).
pub fn convert_stereo(l: &[f32], r: &[f32], from: u32, to: u32) -> (Vec<f32>, Vec<f32>) {
    if from == to {
        return (l.to_vec(), r.to_vec());
    }
    let plan = Plan::new(from, to);
    let mut v = convert_with(&plan, &[l, r], threads());
    let r = v.pop().unwrap_or_default();
    let l = v.pop().unwrap_or_default();
    (l, r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: f64, f: f64, n: usize, amp: f64) -> Vec<f32> {
        (0..n)
            .map(|i| (amp * (2.0 * PI * f * i as f64 / rate).sin()) as f32)
            .collect()
    }

    /// Least squares fit of a sine at `f` to `y[from..to]` (positions in
    /// samples of `rate`): amplitude, phase and the residual's RMS.
    fn fit(y: &[f32], rate: f64, f: f64, from: usize, to: usize) -> (f64, f64, f64) {
        let w = 2.0 * PI * f / rate;
        let (mut ss, mut sc, mut cc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in from..to {
            let (s, c) = (w * i as f64).sin_cos();
            let v = y[i] as f64;
            ss += s * s;
            sc += s * c;
            cc += c * c;
            ys += v * s;
            yc += v * c;
        }
        let det = ss * cc - sc * sc;
        let a = (ys * cc - yc * sc) / det;
        let b = (yc * ss - ys * sc) / det;
        let mut res = 0.0;
        for i in from..to {
            let (s, c) = (w * i as f64).sin_cos();
            let e = y[i] as f64 - a * s - b * c;
            res += e * e;
        }
        (
            (a * a + b * b).sqrt(),
            b.atan2(a),
            (res / (to - from) as f64).sqrt(),
        )
    }

    fn secs() -> f64 {
        if cfg!(debug_assertions) {
            0.15
        } else {
            0.5
        }
    }

    #[test]
    fn passband_is_flat_and_images_are_gone() {
        for &(from, to) in &[
            (96000u32, 44100u32),
            (88200, 44100),
            (44100, 48000),
            (44100, 96000),
        ] {
            let n = (from as f64 * secs()) as usize;
            let mut worst = 0.0f64;
            let mut worst_res = -400.0f64;
            for &f in &[100.0, 1000.0, 10000.0, 19500.0, 20000.0] {
                let x = sine(from as f64, f, n, 0.5);
                let y = convert(&x, from, to);
                let m = y.len();
                // Away from the ends by more than the filter.
                let (a, phase, res) = fit(&y, to as f64, f, m / 4, 3 * m / 4);
                let db = 20.0 * (a / 0.5).log10();
                worst = worst.max(db.abs());
                assert!(phase.abs() < 1e-5, "{from}->{to} {f}: phase {phase}");
                // What is not the tone: images, aliases, ripple (and the
                // f32 output's rounding, about -150 dB).
                worst_res = worst_res.max(20.0 * (res / (0.5 / 2f64.sqrt())).log10());
            }
            eprintln!("{from} -> {to}: passband within {worst:.6} dB, residual {worst_res:.1} dB");
            assert!(worst < 0.01, "{from}->{to}: {worst}");
            assert!(worst_res < -120.0, "{from}->{to}: {worst_res}");
        }
    }

    #[test]
    fn aliasing_is_120_db_down() {
        for &(from, to, f) in &[
            (96000u32, 44100u32, 30000.0),
            (96000, 44100, 22500.0),
            (48000, 44100, 23000.0),
            (192000, 44100, 60000.0),
        ] {
            let n = (from as f64 * secs()) as usize;
            let x = sine(from as f64, f, n, 0.5);
            let y = convert(&x, from, to);
            let m = y.len();
            let rms = (y[m / 4..3 * m / 4]
                .iter()
                .map(|v| (*v as f64).powi(2))
                .sum::<f64>()
                / (m / 2) as f64)
                .sqrt();
            let db = 20.0 * (rms / (0.5 / 2f64.sqrt())).log10();
            eprintln!("{from} -> {to}: {f} Hz comes out at {db:.1} dB");
            assert!(db < -120.0, "{from}->{to} {f}: {db}");
        }
    }

    #[test]
    fn lengths_delay_and_a_centred_impulse() {
        let rates = [44100u32, 48000, 88200, 96000, 176400, 192000];
        for &a in &rates {
            for &b in &rates {
                for len in [0usize, 1, 1000, 4411, 12345] {
                    let x = vec![0.1f32; len];
                    let want = ((len as u64 * b as u64 + a as u64 / 2) / a as u64) as usize;
                    assert_eq!(convert(&x, a, b).len(), want, "{a}->{b} {len}");
                }
            }
        }
        // An impulse at an input position that maps to a whole output
        // sample comes out centred there and symmetric.
        for &(a, b, at) in &[
            (96000u32, 48000u32, 1000usize),
            (96000, 44100, 3200),
            (44100, 48000, 2205),
        ] {
            let mut x = vec![0.0f32; 6400];
            x[at] = 1.0;
            let y = convert(&x, a, b);
            let c = at * b as usize / a as usize;
            let peak = (0..y.len())
                .max_by(|&i, &j| y[i].abs().total_cmp(&y[j].abs()))
                .unwrap();
            assert_eq!(peak, c, "{a}->{b}");
            for k in 1..200 {
                assert!((y[c + k] - y[c - k]).abs() < 1e-7, "{a}->{b} {k}");
            }
        }
        // A generic ratio (no exact table) keeps tone and phase.
        let x = sine(44100.0, 1000.0, 22050, 0.5);
        let y = convert(&x, 44100, 37013);
        let m = y.len();
        assert_eq!(m, 18507);
        let (amp, phase, res) = fit(&y, 37013.0, 1000.0, m / 4, 3 * m / 4);
        assert!((20.0 * (amp / 0.5).log10()).abs() < 0.001, "{amp}");
        assert!(phase.abs() < 1e-5 && res < 1e-6, "{phase} {res}");
        // Stereo gives the same as two mono conversions.
        let r = sine(96000.0, 440.0, 9600, 0.3);
        let (l2, r2) = convert_stereo(&x, &r, 96000, 44100);
        assert_eq!(l2, convert(&x, 96000, 44100));
        assert_eq!(r2, convert(&r, 96000, 44100));
    }

    #[test]
    #[ignore]
    fn speed() {
        let n = 96000 * 60;
        let l = sine(96000.0, 1000.0, n, 0.5);
        let r = sine(96000.0, 1500.0, n, 0.5);
        let t = std::time::Instant::now();
        let (a, _) = convert_stereo(&l, &r, 96000, 44100);
        let s = t.elapsed().as_secs_f64();
        eprintln!("96k -> 44.1k stereo: {:.0}x realtime", 60.0 / s);
        assert_eq!(a.len(), 44100 * 60);
    }
}

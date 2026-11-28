//! Pitch detection for the tuner, in two stages.
//!
//! The coarse stage finds the period: YIN (the cumulative mean normalised
//! difference) on a low-passed copy decimated to 11 to 12 kHz, with octave
//! protection, continuity with the last period and a voicing decision.
//! It is adapted from NIRUTUNE's detector (plugins/nirutune/src/detect.rs):
//! the same threshold search, octave check and continuity rule, without the
//! full-rate refinement, with a wider range (down to 24 Hz for a 5-string
//! bass tuned to A) and summed in eight lanes so that it vectorises.
//!
//! The fine stage measures the period to a small fraction of a cent: the
//! normalised cross-correlation of the newest window with the signal one
//! period back, then 4, 16 ... periods back, each step predicted from the
//! last, up to a lag of 0.06 to 0.17 s. A peak interpolated at a lag of
//! hundreds of samples is hundreds of times more precise than one at a
//! single period, and the normalisation by both windows' energy makes a
//! decaying (plucked) note read as true as a steady one.
use niruaudio::dsp::{Biquad, Shape};

/// The lowest and highest fundamentals the tuner reads.
pub const FMIN: f32 = 24.0;
pub const FMAX: f32 = 1700.0;

/// The decimated ring (a power of two).
const RING: usize = 4096;
/// The longest fine window and lag (decimated samples).
const W_MAX: usize = 1024;
const W_MIN: usize = 384;
const L_MAX: usize = 2048;
const L_MIN: usize = 768;
/// What one analysis looks at.
/// Samples before the oldest fine window that let the fine low-pass settle.
const WARM: usize = 256;
const SPAN: usize = W_MAX + L_MAX + 8 + WARM;

/// One reading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub voiced: bool,
    /// The fundamental in Hz (0 when unvoiced).
    pub hz: f64,
    /// How periodic the signal is at the measured lag (1 is perfect).
    pub clarity: f32,
    /// The level of the analysed span (linear RMS).
    pub rms: f32,
}

pub struct Detector {
    d: usize,
    /// The decimated rate.
    rd: f64,
    dc_x: f32,
    dc_y: f32,
    dc_r: f32,
    lp: [Biquad; 2],
    phase: usize,
    ring: Vec<f32>,
    count: usize,
    hop: usize,
    hop_left: usize,
    buf: Vec<f32>,
    /// `buf` low-passed for the fine stage.
    fbuf: Vec<f32>,
    w: usize,
    tau_min: usize,
    tau_max: usize,
    cmnd: Vec<f32>,
    thr: f32,
    peak: f32,
    peak_fall: f32,
    run_v: u32,
    run_u: u32,
    state: bool,
    /// The last voiced period (decimated samples).
    last_period: f64,
    candidate: f64,
    pub out: Reading,
}

impl Detector {
    pub fn new(sr: f32) -> Self {
        let sr = sr.max(8000.0);
        let d = ((sr / 11000.0).floor() as usize).max(1);
        let rd = sr / d as f32;
        let mut lp = [Biquad::default(); 2];
        // A 4th-order Butterworth low-pass under the decimated Nyquist.
        let fc = (rd * 0.36).min(sr * 0.45);
        lp[0].design(Shape::LowPass, sr, fc, 0.541, 0.0);
        lp[1].design(Shape::LowPass, sr, fc, 1.307, 0.0);
        let tau_max = (rd / FMIN).ceil() as usize + 2;
        let tau_min = ((rd / FMAX).floor() as usize).max(2);
        let w = tau_max;
        // About 50 readings a second.
        let hop = ((0.02 * rd).round() as usize).max(16);
        Detector {
            d,
            rd: rd as f64,
            dc_x: 0.0,
            dc_y: 0.0,
            dc_r: (-std::f32::consts::TAU * 12.0 / sr).exp(),
            lp,
            phase: 0,
            ring: vec![0.0; RING],
            count: 0,
            hop,
            hop_left: hop,
            buf: vec![0.0; SPAN],
            fbuf: vec![0.0; SPAN],
            w,
            tau_min,
            tau_max,
            cmnd: vec![1.0; tau_max + 2],
            thr: 0.2,
            peak: 0.0,
            peak_fall: (-(hop as f32) / (3.0 * rd)).exp(),
            run_v: 0,
            run_u: 0,
            state: false,
            last_period: 0.0,
            candidate: 0.0,
            out: Reading::default(),
        }
    }

    pub fn reset(&mut self) {
        for b in self.lp.iter_mut() {
            b.reset();
        }
        self.dc_x = 0.0;
        self.dc_y = 0.0;
        self.ring.fill(0.0);
        self.count = 0;
        self.phase = 0;
        self.hop_left = self.hop;
        self.peak = 0.0;
        self.run_v = 0;
        self.run_u = 0;
        self.state = false;
        self.last_period = 0.0;
        self.candidate = 0.0;
        self.out = Reading::default();
    }

    /// Seconds between readings.
    pub fn hop_seconds(&self) -> f64 {
        self.hop as f64 / self.rd
    }

    /// Feed one sample; true when a new reading is in `out`.
    #[inline]
    pub fn push(&mut self, x: f32) -> bool {
        // DC blocker, then the anti-alias low-pass.
        let y = x - self.dc_x + self.dc_r * self.dc_y;
        self.dc_x = x;
        self.dc_y = y;
        let y0 = self.lp[0].tick(y);
        let y = self.lp[1].tick(y0);
        self.phase += 1;
        if self.phase < self.d {
            return false;
        }
        self.phase = 0;
        self.ring[self.count & (RING - 1)] = y;
        self.count += 1;
        self.hop_left -= 1;
        if self.hop_left == 0 {
            self.hop_left = self.hop;
            self.analyze();
            return true;
        }
        false
    }

    fn analyze(&mut self) {
        if self.count < SPAN {
            self.out = Reading::default();
            return;
        }
        // The newest SPAN samples, oldest first.
        let start = self.count - SPAN;
        let (a, b) = (start & (RING - 1), self.count & (RING - 1));
        if a < b {
            self.buf.copy_from_slice(&self.ring[a..b]);
        } else {
            let first = RING - a;
            self.buf[..first].copy_from_slice(&self.ring[a..]);
            self.buf[first..].copy_from_slice(&self.ring[..b]);
        }
        let n = self.w + self.tau_max;
        let energy = sum_sq(&self.buf[SPAN - n..]);
        let rms = (energy / n as f32).sqrt();
        self.peak = (self.peak * self.peak_fall).max(rms);
        let (periodic, t0, _) = self.yin();
        // Level gates: absolute (about -74 dBFS) and against the recent peak
        // (a fading note stays readable down to about -40 dB).
        let loud = rms > 2e-4 && rms > self.peak * 0.01;
        let mut period = 0.0f64;
        let mut clarity = 0.0f32;
        let mut v = false;
        if periodic && loud {
            if let Some((p, rho)) = self.refine(t0 as f64) {
                let hz = self.rd / p;
                if rho > 0.75 && hz >= FMIN as f64 * 0.97 && hz <= FMAX as f64 * 1.03 {
                    period = p;
                    clarity = rho as f32;
                    v = true;
                }
            }
        }
        if v {
            self.run_v += 1;
            self.run_u = 0;
        } else {
            self.run_u += 1;
            self.run_v = 0;
        }
        if !loud {
            self.state = false;
        } else if v && (self.run_v >= 2 || self.state) {
            self.state = true;
        } else if !v && self.run_u >= 2 {
            self.state = false;
        }
        let voiced = self.state && v;
        if voiced {
            // A big jump must be seen twice before it is believed; once, it
            // is more likely an attack or a release read wrong.
            let jump = self.out.voiced
                && self.last_period > 0.0
                && (12.0 * (period / self.last_period).log2()).abs() > 4.0;
            if jump {
                let again =
                    self.candidate > 0.0 && (12.0 * (period / self.candidate).log2()).abs() < 1.0;
                if again {
                    self.candidate = 0.0;
                } else {
                    self.candidate = period;
                    period = 0.0;
                }
            } else {
                self.candidate = 0.0;
            }
            if period > 0.0 {
                self.last_period = period;
            }
        } else if self.run_u > 12 {
            self.last_period = 0.0;
        }
        self.out = Reading {
            voiced: voiced && period > 0.0,
            hz: if voiced && period > 0.0 {
                self.rd / period
            } else {
                0.0
            },
            clarity,
            rms,
        };
    }

    /// YIN on the newest `w + tau_max` samples: (periodic enough, period
    /// in decimated samples, clarity).
    fn yin(&mut self) -> (bool, f32, f32) {
        let (w, tmax, tmin) = (self.w, self.tau_max, self.tau_min);
        let x = &self.buf[SPAN - w - tmax..];
        self.cmnd[0] = 1.0;
        let mut run = 0.0f32;
        for tau in 1..=tmax {
            let s = sq_diff(&x[..w], &x[tau..tau + w]);
            run += s;
            self.cmnd[tau] = if run > 1e-20 {
                s * tau as f32 / run
            } else {
                1.0
            };
        }
        let c = &self.cmnd;
        let local_min = |mut t: usize| {
            while t < tmax && c[t + 1] < c[t] {
                t += 1;
            }
            t
        };
        // The first dip under the threshold, else the deepest one.
        let mut best = c[tmin..=tmax]
            .iter()
            .position(|&v| v < self.thr)
            .map_or(0, |k| local_min(tmin + k));
        if best == 0 {
            best = tmin;
            for t in tmin..=tmax {
                if c[t] < c[best] {
                    best = t;
                }
            }
        }
        // Octave protection: a much deeper dip at twice the lag means the
        // first dip was the second harmonic.
        let twice = best * 2;
        if twice + 2 <= tmax {
            let lo = twice - 2;
            let mut t2 = lo;
            for t in lo..=twice + 2 {
                if c[t] < c[t2] {
                    t2 = t;
                }
            }
            let dip = |t: usize| {
                if t == 0 || t >= tmax {
                    return c[t];
                }
                let (a, b, cc) = (c[t - 1], c[t], c[t + 1]);
                let den = a - 2.0 * b + cc;
                if den > 1e-9 {
                    (b - (a - cc) * (a - cc) / (8.0 * den)).max(0.0)
                } else {
                    b
                }
            };
            let (d1, d2) = (dip(best), dip(t2));
            if d1 > 0.1 && d2 < 0.5 * d1 {
                best = t2;
            }
        }
        // Continuity: stay with the last period when it is nearly as good.
        if self.last_period > 0.0 && self.run_v >= 3 {
            let tp = self.last_period as f32;
            let lo = ((tp * 0.93).floor() as usize).max(tmin);
            let hi = ((tp * 1.07).ceil() as usize).min(tmax);
            if lo < hi && (best < lo || best > hi) {
                let mut tc = lo;
                for t in lo..=hi {
                    if c[t] < c[tc] {
                        tc = t;
                    }
                }
                let jump = (best as f32 / tp).log2().abs();
                if jump > 0.4
                    && tc > lo
                    && tc < hi
                    && c[tc] < c[best] + 0.1
                    && c[tc] < self.thr * 1.5
                {
                    best = tc;
                }
            }
        }
        let cl = 1.0 - c[best].clamp(0.0, 1.0);
        let periodic = c[best] < self.thr * 1.5;
        let mut tf = best as f32;
        if best > 1 && best < tmax {
            let (a, b, cc) = (c[best - 1], c[best], c[best + 1]);
            let den = a - 2.0 * b + cc;
            if den > 1e-9 {
                tf += (0.5 * (a - cc) / den).clamp(-0.5, 0.5);
            }
        }
        (periodic, tf, cl)
    }

    /// The normalised correlation of the newest `w` samples with the `w`
    /// samples `lag` earlier.
    fn rho(&self, lag: usize, w: usize, eb: f64) -> f64 {
        let b = &self.fbuf[SPAN - w..];
        let a = &self.fbuf[SPAN - w - lag..SPAN - lag];
        let (ab, aa) = dot_and_energy(a, b);
        let den = (aa * eb).sqrt();
        if den > 1e-30 {
            ab / den
        } else {
            0.0
        }
    }

    /// Measure the period near `t0` (decimated samples) at a long lag:
    /// (period, correlation at the final lag).
    fn refine(&mut self, t0: f64) -> Option<(f64, f64)> {
        if t0.is_nan() || t0 < 2.0 {
            return None;
        }
        // Keep the first few partials: a string's upper partials run a
        // little sharp (inharmonicity) and would pull the reading up.
        lowpass(&self.buf, &mut self.fbuf, 3.0 / t0);
        let w = ((6.0 * t0).round() as usize).clamp(W_MIN, W_MAX);
        let l_cap = ((32.0 * t0) as usize).clamp(L_MIN, L_MAX);
        let eb = dot_and_energy(&self.fbuf[SPAN - w..], &self.fbuf[SPAN - w..]).0;
        if eb < 1e-24 {
            return None;
        }
        let mut t = t0;
        let mut m = 1usize;
        let mut rho_at = 0.0;
        loop {
            let centre = (m as f64 * t).round() as usize;
            let lo = centre.saturating_sub(3).max(1);
            let hi = (centre + 3).min(L_MAX + 4);
            let mut vals = [0.0f64; 8];
            let mut best = lo;
            for lag in lo..=hi {
                let v = self.rho(lag, w, eb);
                vals[lag - lo] = v;
                if v > vals[best - lo] {
                    best = lag;
                }
            }
            if best == lo || best == hi {
                // No peak where one was expected: keep the last level.
                if m == 1 {
                    return None;
                }
                break;
            }
            let k = best - lo;
            let (a, b, c) = (vals[k - 1], vals[k], vals[k + 1]);
            let den = a - 2.0 * b + c;
            let off = if den < -1e-15 {
                (0.5 * (a - c) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            t = (best as f64 + off) / m as f64;
            rho_at = b;
            let m_max = (l_cap as f64 / t).floor() as usize;
            if m_max <= m {
                break;
            }
            m = (m * 4).min(m_max);
        }
        Some((t, rho_at))
    }
}

/// A Butterworth low-pass (RBJ, double precision) at `fc` (cycles per
/// sample), from `x` into `y`; capped at 0.3 where it would do nothing.
fn lowpass(x: &[f32], y: &mut [f32], fc: f64) {
    let fc = fc.clamp(0.002, 0.3);
    let w = std::f64::consts::TAU * fc;
    let alpha = w.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2);
    let cw = w.cos();
    let a0 = 1.0 + alpha;
    let b1 = (1.0 - cw) / a0;
    let b0 = 0.5 * b1;
    let a1 = -2.0 * cw / a0;
    let a2 = (1.0 - alpha) / a0;
    // Start settled on the first sample.
    let first = x.first().copied().unwrap_or(0.0) as f64;
    let (mut x1, mut x2, mut y1, mut y2) = (first, first, first, first);
    for (o, &v) in y.iter_mut().zip(x) {
        let v = v as f64;
        let out = b0 * v + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = v;
        y2 = y1;
        y1 = out;
        *o = out as f32;
    }
}

/// Sum of squared differences, in eight lanes (vectorises).
#[inline]
fn sq_diff(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let mut acc = [0.0f32; 8];
    let mut ca = a.chunks_exact(8);
    let mut cb = b.chunks_exact(8);
    for (x, y) in (&mut ca).zip(&mut cb) {
        for k in 0..8 {
            let d = x[k] - y[k];
            acc[k] += d * d;
        }
    }
    let mut s: f32 = acc.iter().sum();
    for (x, y) in ca.remainder().iter().zip(cb.remainder()) {
        let d = x - y;
        s += d * d;
    }
    s
}

#[inline]
fn sum_sq(a: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let mut ca = a.chunks_exact(8);
    for x in &mut ca {
        for k in 0..8 {
            acc[k] += x[k] * x[k];
        }
    }
    let s: f32 = acc.iter().sum();
    s + ca.remainder().iter().map(|x| x * x).sum::<f32>()
}

/// (sum of a*b, sum of a*a) in double precision, in four lanes.
#[inline]
fn dot_and_energy(a: &[f32], b: &[f32]) -> (f64, f64) {
    let n = a.len().min(b.len());
    let (a, b) = (&a[..n], &b[..n]);
    let mut ab = [0.0f64; 4];
    let mut aa = [0.0f64; 4];
    let mut ca = a.chunks_exact(4);
    let mut cb = b.chunks_exact(4);
    for (x, y) in (&mut ca).zip(&mut cb) {
        for k in 0..4 {
            let (p, q) = (x[k] as f64, y[k] as f64);
            ab[k] += p * q;
            aa[k] += p * p;
        }
    }
    let mut s_ab: f64 = ab.iter().sum();
    let mut s_aa: f64 = aa.iter().sum();
    for (x, y) in ca.remainder().iter().zip(cb.remainder()) {
        s_ab += *x as f64 * *y as f64;
        s_aa += *x as f64 * *x as f64;
    }
    (s_ab, s_aa)
}

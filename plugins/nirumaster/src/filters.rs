//! Second-order sections in f64 and a few fast approximations.
//!
//! `Coefs` (RBJ designs, first-order sections and the magnitude helper)
//! is copied from NIRUEQ's `design.rs`, with an all-pass added; the fast
//! log and exp come from NIRUVOC's `chain.rs`.
use std::f64::consts::PI;

/// Normalised coefficients of one section (a0 = 1). A first-order section
/// has b2 = a2 = 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Coefs {
    pub const IDENTITY: Coefs = Coefs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    fn norm(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Coefs {
        Coefs {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    fn omega(sr: f32, f: f32) -> f64 {
        let sr = sr as f64;
        let f = (f as f64).clamp(2.0, sr * 0.49);
        2.0 * PI * f / sr
    }

    pub fn low_shelf(sr: f32, f: f32, q: f32, db: f32) -> Coefs {
        if db == 0.0 {
            return Coefs::IDENTITY;
        }
        let w = Self::omega(sr, f);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * (q as f64).max(0.05));
        let a = 10f64.powf(db as f64 / 40.0);
        let sq = 2.0 * a.sqrt() * alpha;
        Self::norm(
            a * ((a + 1.0) - (a - 1.0) * c + sq),
            2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - sq),
            (a + 1.0) + (a - 1.0) * c + sq,
            -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - sq,
        )
    }

    pub fn high_shelf(sr: f32, f: f32, q: f32, db: f32) -> Coefs {
        if db == 0.0 {
            return Coefs::IDENTITY;
        }
        let w = Self::omega(sr, f);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * (q as f64).max(0.05));
        let a = 10f64.powf(db as f64 / 40.0);
        let sq = 2.0 * a.sqrt() * alpha;
        Self::norm(
            a * ((a + 1.0) + (a - 1.0) * c + sq),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
            a * ((a + 1.0) + (a - 1.0) * c - sq),
            (a + 1.0) - (a - 1.0) * c + sq,
            2.0 * ((a - 1.0) - (a + 1.0) * c),
            (a + 1.0) - (a - 1.0) * c - sq,
        )
    }

    pub fn high_pass(sr: f32, f: f32, q: f64) -> Coefs {
        let w = Self::omega(sr, f);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        Self::norm(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    pub fn low_pass(sr: f32, f: f32, q: f64) -> Coefs {
        let w = Self::omega(sr, f);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        Self::norm(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    /// A second-order all-pass (RBJ). With Q = 1/sqrt(2) it equals the sum
    /// of a Linkwitz-Riley 4th order low-pass and high-pass at `f`.
    pub fn all_pass(sr: f32, f: f32, q: f64) -> Coefs {
        let w = Self::omega(sr, f);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        Self::norm(
            1.0 - alpha,
            -2.0 * c,
            1.0 + alpha,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    /// First-order high-pass (bilinear, prewarped).
    pub fn high_pass1(sr: f32, f: f32) -> Coefs {
        let k = (Self::omega(sr, f) * 0.5).tan();
        let a0 = 1.0 + k;
        Coefs {
            b0: 1.0 / a0,
            b1: -1.0 / a0,
            b2: 0.0,
            a1: (k - 1.0) / a0,
            a2: 0.0,
        }
    }

    /// |H|^2 given cos(w) and cos(2w) (cheap when those are tabulated).
    #[inline]
    pub fn mag2_cos(&self, c1: f64, c2: f64) -> f64 {
        let n = self.b0 * self.b0
            + self.b1 * self.b1
            + self.b2 * self.b2
            + 2.0 * (self.b0 * self.b1 + self.b1 * self.b2) * c1
            + 2.0 * self.b0 * self.b2 * c2;
        let d = 1.0
            + self.a1 * self.a1
            + self.a2 * self.a2
            + 2.0 * (self.a1 + self.a1 * self.a2) * c1
            + 2.0 * self.a2 * c2;
        (n / d.max(1e-300)).max(0.0)
    }

    pub fn mag2(&self, sr: f32, f: f32) -> f64 {
        let w = 2.0 * PI * f as f64 / sr as f64;
        self.mag2_cos(w.cos(), (2.0 * w).cos())
    }
}

/// Butterworth section Qs for an even order.
pub fn butterworth_qs(order: usize) -> &'static [f64] {
    match order {
        2 => &[std::f64::consts::FRAC_1_SQRT_2],
        4 => &[0.541_196_1, 1.306_563],
        8 => &[0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4],
        _ => &[],
    }
}

#[derive(Clone, Copy, Debug)]
/// A second-order section in direct form I: its state is the last two
/// inputs and outputs, the signal itself, so coefficients that move while
/// a setting glides leave no steps (a transposed form zipped: a High gain
/// jump of 24 dB measured 0.029 in the second difference of a 150 Hz tone,
/// now 0.0005).
pub struct Section {
    pub c: Coefs,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Default for Section {
    fn default() -> Self {
        Section {
            c: Coefs::IDENTITY,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }
}

impl Section {
    pub fn new(c: Coefs) -> Self {
        Section {
            c,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        let c = &self.c;
        let y = c.b0 * x + c.b1 * self.x1 + c.b2 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// Run `x` through sections in series.
#[inline]
pub fn cascade(s: &mut [Section], x: f64) -> f64 {
    s.iter_mut().fold(x, |v, sec| sec.tick(v))
}

/// log2 with a small error (about 1e-4), for detectors. (NIRUVOC's copy
/// lacks the factor log2(e) on the mantissa polynomial.)
#[inline]
pub fn fast_log2(x: f32) -> f32 {
    let x = x.max(1e-30);
    let bits = x.to_bits();
    let e = ((bits >> 23) & 255) as i32 - 127;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    let p = -1.741_793_9
        + (2.821_202_6 + (-1.469_956_8 + (0.447_179_55 - 0.056_570_85 * m) * m) * m) * m;
    // The polynomial is ln(m) on 1..2.
    e as f32 + p * std::f32::consts::LOG2_E
}

/// 2^x with a small error, for gains.
#[inline]
pub fn fast_exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 126.0);
    let i = x.floor();
    let f = x - i;
    let p = 1.0 + f * (0.695_976_1 + f * (0.224_554_5 + f * 0.079_440_24));
    f32::from_bits(((i as i32 + 127) as u32) << 23) * p
}

/// Level in dB (fast).
#[inline]
pub fn db_fast(x: f32) -> f32 {
    6.020_6 * fast_log2(x)
}

/// Gain from dB (fast).
#[inline]
pub fn gain_fast(db: f32) -> f32 {
    fast_exp2(db * (1.0 / 6.020_6))
}

/// The per-sample coefficient of a one-pole with time constant `ms`.
#[inline]
pub fn coef(sr: f32, ms: f32) -> f32 {
    niruaudio::dsp::time_coef(sr, ms)
}

/// A gain that glides linearly to its target (per sample), for bypass
/// crossfades and switches.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    pub v: f32,
    step: f32,
}

impl Fade {
    pub fn new(v: f32, sr: f32, ms: f32) -> Self {
        Fade {
            v,
            step: 1.0 / (ms * 0.001 * sr).max(1.0),
        }
    }
    /// Move towards `target` (0 or 1) by one sample.
    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        if self.v < target {
            self.v = (self.v + self.step).min(target);
        } else if self.v > target {
            self.v = (self.v - self.step).max(target);
        }
        self.v
    }
    pub fn set(&mut self, v: f32) {
        self.v = v;
    }
}

/// A one-pole smoother for a continuous control value.
#[derive(Clone, Copy, Debug)]
pub struct Smooth {
    pub v: f32,
    a: f32,
}

impl Smooth {
    pub fn new(v: f32, a: f32) -> Self {
        Smooth { v, a }
    }
    /// Move towards `target`; snaps when close so a still value stays exact.
    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        let d = target - self.v;
        if d.abs() <= 1e-6 * (1.0 + target.abs()) {
            self.v = target;
        } else {
            self.v += self.a * d;
        }
        self.v
    }
    pub fn moving(&self, target: f32) -> bool {
        self.v != target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossover_parts_sum_to_the_all_pass() {
        let sr = 48000.0;
        let f = 300.0;
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let ap = Coefs::all_pass(sr, f, q);
        for k in 0..60 {
            let ff = 20.0 * 1000f32.powf(k as f32 / 59.0);
            assert!((ap.mag2(sr, ff) - 1.0).abs() < 1e-9);
        }
        // Run LR4 low + high and the all-pass on an impulse: equal.
        let mut lp = [Section::new(Coefs::low_pass(sr, f, q)); 2];
        let mut hp = [Section::new(Coefs::high_pass(sr, f, q)); 2];
        let mut a = Section::new(ap);
        for i in 0..2000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let l = cascade(&mut lp, x);
            let h = cascade(&mut hp, x);
            let y = a.tick(x);
            assert!((l + h - y).abs() < 1e-9, "{i}: {} vs {y}", l + h);
        }
    }

    #[test]
    fn fast_math_is_close() {
        for k in 0..140 {
            let db = -100.0 + k as f32;
            let g = gain_fast(db);
            assert!((db_fast(g) - db).abs() < 0.02, "{db}: {}", db_fast(g));
            assert!(
                (g / niruaudio::dsp::db_to_gain(db) - 1.0).abs() < 3e-3,
                "{db}"
            );
        }
    }
}

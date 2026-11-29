//! Small building blocks: biquad coefficients (RBJ designs, first-order
//! sections) with their magnitude, a stereo biquad, the saturation curves
//! and a per-sample linear interpolator for values set per slice.
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Default for Coefs {
    fn default() -> Self {
        Coefs::IDENTITY
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    LowPass,
    HighPass,
    /// First-order high-pass (`q` unused).
    HighPass1,
    Peak,
    LowShelf,
    HighShelf,
}

impl Coefs {
    pub const IDENTITY: Coefs = Coefs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    pub fn design(kind: Kind, sr: f32, freq: f32, q: f32, gain_db: f32) -> Coefs {
        let sr = sr as f64;
        let f = (freq as f64).clamp(5.0, sr * 0.48);
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let q = (q as f64).max(0.05);
        let alpha = s / (2.0 * q);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            Kind::LowPass => (
                (1.0 - c) / 2.0,
                1.0 - c,
                (1.0 - c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            Kind::HighPass => (
                (1.0 + c) / 2.0,
                -(1.0 + c),
                (1.0 + c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            Kind::HighPass1 => {
                // Bilinear one-pole high-pass.
                let k = (w * 0.5).tan();
                (1.0, -1.0, 0.0, 1.0 + k, k - 1.0, 0.0)
            }
            Kind::Peak => (
                1.0 + alpha * a,
                -2.0 * c,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * c,
                1.0 - alpha / a,
            ),
            Kind::LowShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * c + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                    a * ((a + 1.0) - (a - 1.0) * c - sq),
                    (a + 1.0) + (a - 1.0) * c + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * c),
                    (a + 1.0) + (a - 1.0) * c - sq,
                )
            }
            Kind::HighShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * c + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                    a * ((a + 1.0) + (a - 1.0) * c - sq),
                    (a + 1.0) - (a - 1.0) * c + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * c),
                    (a + 1.0) - (a - 1.0) * c - sq,
                )
            }
        };
        Coefs {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
        }
    }

    pub fn is_identity(&self) -> bool {
        *self == Coefs::IDENTITY
    }

    /// The magnitude response at `freq` (linear).
    pub fn magnitude(&self, sr: f32, freq: f32) -> f32 {
        let w = 2.0 * PI * freq as f64 / sr as f64;
        let (c1, s1) = (w.cos(), -w.sin());
        let (c2, s2) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = self.b0 as f64 + self.b1 as f64 * c1 + self.b2 as f64 * c2;
        let ni = self.b1 as f64 * s1 + self.b2 as f64 * s2;
        let dr = 1.0 + self.a1 as f64 * c1 + self.a2 as f64 * c2;
        let di = self.a1 as f64 * s1 + self.a2 as f64 * s2;
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt() as f32
    }
}

/// A transposed direct form II biquad for two channels with their own
/// coefficients (the analog tolerance differs per side).
#[derive(Clone, Copy, Debug, Default)]
pub struct Bq2 {
    pub c: [Coefs; 2],
    z1: [f32; 2],
    z2: [f32; 2],
}

impl Bq2 {
    pub fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }

    #[inline]
    pub fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let c = &self.c[ch];
        let y = c.b0 * x + self.z1[ch];
        self.z1[ch] = c.b1 * x - c.a1 * y + self.z2[ch];
        self.z2[ch] = c.b2 * x - c.a2 * y;
        y
    }

    pub fn is_identity(&self) -> bool {
        self.c[0].is_identity() && self.c[1].is_identity()
    }
}

/// A value set once per slice and walked there linearly, sample by sample.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lerp {
    pub v: f32,
    step: f32,
}

impl Lerp {
    pub fn new(v: f32) -> Self {
        Lerp { v, step: 0.0 }
    }
    /// Head for `target` over `n` samples.
    pub fn to(&mut self, target: f32, n: usize) {
        self.step = (target - self.v) / n.max(1) as f32;
    }
    pub fn jump(&mut self, v: f32) {
        self.v = v;
        self.step = 0.0;
    }
    #[inline]
    pub fn advance(&mut self) -> f32 {
        self.v += self.step;
        self.v
    }
}

/// A rational tanh: exact slope 1 at 0, flat at +-3 and beyond.
#[inline]
pub fn tanh_r(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// The algebraic sigmoid, softer than tanh (more gradual knee).
#[inline]
pub fn alg(x: f32) -> f32 {
    x / (1.0 + x * x).sqrt()
}

/// The stage curve: a blend of the soft and the rounder curve,
/// `(1 - hard) * alg(x) + hard * tanh_r(x)`, over one common denominator
/// (one division and one square root).
#[inline]
pub fn shape(x: f32, hard: f32) -> f32 {
    let s = (1.0 + x * x).sqrt();
    let c = x.clamp(-3.0, 3.0);
    let c2 = c * c;
    let d = 27.0 + 9.0 * c2;
    ((1.0 - hard) * x * d + hard * c * (27.0 + c2) * s) / (s * d)
}

/// Fast 2^x for gains (after NIRUCOMP's; about 1e-4 relative error).
#[inline]
pub fn fast_exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 126.0);
    let t = x as i32;
    let i = if (t as f32) > x { t - 1 } else { t };
    let f = x - i as f32;
    let p = 1.0 + f * (0.695_976_1 + f * (0.224_554_5 + f * 0.079_440_24));
    f32::from_bits(((i + 127) as u32) << 23) * p
}

/// dB to gain with `fast_exp2`.
#[inline]
pub fn fast_db(db: f32) -> f32 {
    fast_exp2(db * 0.166_096_4)
}

/// Fast log2 (after NIRUCOMP's; about 1e-3).
#[inline]
pub fn fast_log2(x: f32) -> f32 {
    let x = x.max(1e-30);
    let bits = x.to_bits();
    let e = ((bits >> 23) & 255) as i32 - 127;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    let t = m - 1.0;
    e as f32
        + t * (1.441_825_1
            + t * (-0.708_674_9 + t * (0.415_397_8 + t * (-0.194_390_4 + t * 0.045_870_75))))
}

/// Gain (linear) to dB with `fast_log2`.
#[inline]
pub fn fast_gain_db(g: f32) -> f32 {
    6.020_6 * fast_log2(g)
}

/// A deterministic hash to -1..1 (splitmix32 style), for the tolerances.
pub fn hash_unit(seed: u32, k: u32) -> f32 {
    let mut z = seed
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(k.wrapping_mul(0x85eb_ca6b))
        .wrapping_add(0x6a09_e667);
    z ^= z >> 16;
    z = z.wrapping_mul(0x7feb_352d);
    z ^= z >> 15;
    z = z.wrapping_mul(0x846c_a68b);
    z ^= z >> 16;
    (z as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_math_is_close() {
        for k in -400..400 {
            let x = k as f32 * 0.1;
            let e = (fast_db(x) / 10f32.powf(x / 20.0) - 1.0).abs();
            assert!(e < 2e-4, "{x} {e}");
        }
        for k in 1..4000 {
            let x = k as f32 * 0.0137;
            assert!((fast_log2(x) - x.log2()).abs() < 2e-3, "{x}");
        }
    }

    #[test]
    fn shape_is_the_blend() {
        for h in [0.0, 0.3, 1.0] {
            for k in -80..80 {
                let x = k as f32 * 0.1;
                let want = alg(x) + h * (tanh_r(x) - alg(x));
                assert!((shape(x, h) - want).abs() < 1e-6, "{x} {h}");
            }
        }
    }

    #[test]
    fn curves_are_unity_at_zero_and_bounded() {
        for h in [0.0, 0.5, 1.0] {
            let d = (shape(1e-3, h) - shape(-1e-3, h)) / 2e-3;
            assert!((d - 1.0).abs() < 1e-3);
            for k in -100..100 {
                assert!(shape(k as f32 * 0.5, h).abs() <= 1.0);
            }
        }
    }

    #[test]
    fn hash_is_spread() {
        let mut s = 0.0;
        for k in 0..1000 {
            let v = hash_unit(7, k);
            assert!((-1.0..=1.0).contains(&v));
            s += v;
        }
        assert!((s / 1000.0f32).abs() < 0.1);
        assert_ne!(hash_unit(1, 0), hash_unit(2, 0));
    }
}

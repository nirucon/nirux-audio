//! Second-order sections in f64 with the coefficients in the open: bells
//! and shelves matched to their analog prototypes (Vicanek), Butterworth
//! cuts, first-order sections and a cheap magnitude. NIRUEQ's filters
//! since 0.5; shared with NIRUSMARTEQ (0.70), which builds its bands from
//! the same sections. The kit's `Biquad` keeps its coefficients private.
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

    /// A second-order section matched to an analog prototype
    /// `(n[0] s^2 + n[1] s + n[2]) / (d[0] s^2 + d[1] s + d[2])`, with s
    /// in units of the corner `w0` (radians per sample). The poles come
    /// from impulse invariance and the zeros are chosen so the magnitude
    /// equals the analog one at DC, at the corner and at Nyquist (after
    /// M. Vicanek, "Matched Second Order Digital Filters", 2016). Unlike
    /// the bilinear cookbook it does not squeeze curves towards Nyquist:
    /// a high bell or shelf keeps its analog width and level at the top.
    fn matched(w0: f64, n: [f64; 3], d: [f64; 3]) -> Coefs {
        let h2 = |o: f64| {
            let (nr, ni) = (n[2] - n[0] * o * o, n[1] * o);
            let (dr, di) = (d[2] - d[0] * o * o, d[1] * o);
            (nr * nr + ni * ni) / (dr * dr + di * di).max(1e-300)
        };
        let wp = (w0 * (d[2] / d[0]).sqrt()).min(0.98 * PI);
        let zeta = d[1] / (2.0 * (d[0] * d[2]).sqrt());
        let e = (-zeta * wp).exp();
        let a1 = if zeta <= 1.0 {
            -2.0 * e * ((1.0 - zeta * zeta).sqrt() * wp).cos()
        } else {
            -2.0 * e * ((zeta * zeta - 1.0).sqrt() * wp).cosh()
        };
        let a2 = (-2.0 * zeta * wp).exp();
        let big_a0 = (1.0 + a1 + a2).powi(2);
        let big_a1 = (1.0 - a1 + a2).powi(2);
        let big_a2 = -4.0 * a2;
        let p1 = (w0 * 0.5).sin().powi(2);
        let p0 = 1.0 - p1;
        let p2 = 4.0 * p0 * p1;
        let b_0 = big_a0 * h2(0.0);
        let b_1 = big_a1 * h2(PI / w0);
        let b_2 = if p2 > 1e-12 {
            (h2(1.0) * (big_a0 * p0 + big_a1 * p1 + big_a2 * p2) - b_0 * p0 - b_1 * p1) / p2
        } else {
            0.0
        };
        let (r0, r1) = (b_0.sqrt(), b_1.sqrt());
        let w = 0.5 * (r0 + r1);
        let b0 = 0.5 * (w + (w * w + b_2).max(0.0).sqrt());
        Coefs {
            b0,
            b1: 0.5 * (r0 - r1),
            b2: -b_2 / (4.0 * b0),
            a1,
            a2,
        }
    }

    /// A bell: the analog peaking EQ (RBJ prototype), matched.
    pub fn peak(sr: f32, f: f32, q: f32, db: f32) -> Coefs {
        if db == 0.0 {
            return Coefs::IDENTITY;
        }
        if db < 0.0 {
            // A cut is the inverse of the boost: its narrow feature (the
            // zeros) then comes from the accurate pole match.
            return Self::peak(sr, f, q, -db).inverse();
        }
        let q = (q as f64).max(0.05);
        let a = 10f64.powf(db as f64 / 40.0);
        Self::matched(
            Self::omega(sr, f),
            [1.0, a / q, 1.0],
            [1.0, 1.0 / (a * q), 1.0],
        )
    }

    /// 1 / H (the matched numerators are minimum phase, so it is stable).
    fn inverse(&self) -> Coefs {
        Coefs {
            b0: 1.0 / self.b0,
            b1: self.a1 / self.b0,
            b2: self.a2 / self.b0,
            a1: self.b1 / self.b0,
            a2: self.b2 / self.b0,
        }
    }

    /// A low shelf: `db` below `f`, half of it (in dB) at `f`.
    pub fn low_shelf(sr: f32, f: f32, q: f32, db: f32) -> Coefs {
        if db == 0.0 {
            return Coefs::IDENTITY;
        }
        let q = (q as f64).max(0.05);
        let a = 10f64.powf(db as f64 / 40.0);
        let k = a.sqrt() / q;
        Self::matched(Self::omega(sr, f), [a, a * k, a * a], [a, k, 1.0])
    }

    pub fn high_shelf(sr: f32, f: f32, q: f32, db: f32) -> Coefs {
        if db == 0.0 {
            return Coefs::IDENTITY;
        }
        let q = (q as f64).max(0.05);
        let a = 10f64.powf(db as f64 / 40.0);
        let k = a.sqrt() / q;
        Self::matched(Self::omega(sr, f), [a * a, a * k, a], [1.0, k, a])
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

    pub fn low_pass1(sr: f32, f: f32) -> Coefs {
        let k = (Self::omega(sr, f) * 0.5).tan();
        let a0 = 1.0 + k;
        Coefs {
            b0: k / a0,
            b1: k / a0,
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

/// Butterworth section Qs for an order (the first-order section, if any,
/// is added separately).
pub fn butterworth_qs(order: usize) -> &'static [f64] {
    match order {
        2 => &[std::f64::consts::FRAC_1_SQRT_2],
        3 => &[1.0],
        4 => &[0.541_196_1, 1.306_563],
        6 => &[0.517_638_1, std::f64::consts::FRAC_1_SQRT_2, 1.931_851_7],
        8 => &[0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4],
        _ => &[],
    }
}

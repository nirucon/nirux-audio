//! The split-band de-esser of the chain, on its own so NIRUDAW's TAME
//! ESSES (PROCESS) runs the very same detector and shelf offline.
//!
//! The detector is a 4th-order high-pass at the frequency on the
//! undelayed signal, compared with the whole signal (an S is where the
//! band carries the sound, not the bright edge of a loud vowel), over a
//! soft-knee threshold. The reduction drives a state-variable high shelf
//! (Simper's) on the delayed signal: only the band where the S sits goes
//! down, and with nothing reduced the shelf passes its input exactly.
use crate::chain::{coef, db_fast, gain_fast, smoothstep};
use crate::filter::Biquad;
use niruaudio::dsp::Shape;

/// The detector's and the reduction's attack and release coefficients.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    pub det_att: f32,
    pub det_rel: f32,
    pub att: f32,
    pub rel: f32,
}

impl Times {
    pub fn new(sr: f32) -> Times {
        Times {
            det_att: coef(sr, 0.3),
            det_rel: coef(sr, 25.0),
            att: coef(sr, 0.5),
            rel: coef(sr, 40.0),
        }
    }
}

/// The shelf's coefficients for the reduction now (both channels).
#[derive(Clone, Copy, Debug)]
pub struct Shelf {
    a1: f32,
    a2: f32,
    a3: f32,
    m0: f32,
    m1: f32,
    m2: f32,
}

/// Detector and shelf state for two channels.
#[derive(Clone, Copy, Debug)]
pub struct DeEss {
    det: [[Biquad; 2]; 2],
    g0: f32,
    ic: [[f32; 2]; 2],
    band: f32,
    full: f32,
    /// The smoothed reduction (dB, positive).
    pub red: f32,
}

impl Default for DeEss {
    fn default() -> Self {
        DeEss {
            det: [[Biquad::default(); 2]; 2],
            g0: 0.5,
            ic: [[0.0; 2]; 2],
            band: 0.0,
            full: 0.0,
            red: 0.0,
        }
    }
}

impl DeEss {
    /// The detector's and the shelf's frequency.
    pub fn design(&mut self, sr: f32, f: f32) {
        for ch in 0..2 {
            self.det[0][ch].design(Shape::HighPass, sr, f, 0.541_2, 0.0);
            self.det[1][ch].design(Shape::HighPass, sr, f, 1.306_6, 0.0);
        }
        // The shelf's midpoint sits a little below the frequency so the
        // full range is reached at it.
        let fc = (0.75 * f).min(0.45 * sr);
        self.g0 = (std::f32::consts::PI * fc / sr).tan();
    }

    pub fn reset(&mut self) {
        for st in self.det.iter_mut() {
            for b in st.iter_mut() {
                b.reset();
            }
        }
        self.band = 0.0;
        self.full = 0.0;
        self.red = 0.0;
        self.ic = [[0.0; 2]; 2];
    }

    /// The detector band of channel `ch` (the undelayed sample `x`).
    #[inline]
    pub fn high(&mut self, ch: usize, x: f32) -> f32 {
        let t = self.det[0][ch].tick(x);
        self.det[1][ch].tick(t)
    }

    /// One detector step: `hi` from [`DeEss::high`], `x` the whole
    /// signal; the reduction follows `thr` (dBFS) up to `range` dB.
    #[inline]
    pub fn detect(&mut self, hi: [f32; 2], x: [f32; 2], thr: f32, range: f32, t: &Times) {
        let band = (hi[0] * hi[0]).max(hi[1] * hi[1]);
        let full = (x[0] * x[0]).max(x[1] * x[1]);
        self.band += if band > self.band {
            t.det_att
        } else {
            t.det_rel
        } * (band - self.band);
        self.full += if full > self.full {
            t.det_att
        } else {
            t.det_rel
        } * (full - self.full);
        let target = self.target(thr, range);
        self.red += if target > self.red { t.att } else { t.rel } * (target - self.red);
    }

    /// The reduction the detector asks for now (dB, before smoothing).
    #[inline]
    fn target(&self, thr: f32, range: f32) -> f32 {
        if range <= 0.01 {
            return 0.0;
        }
        let band_db = 0.5 * db_fast(self.band + 1e-20);
        let full_db = 0.5 * db_fast(self.full + 1e-20);
        // Only when the band carries the sound (an S), not when it is
        // the bright edge of a loud vowel.
        let w = smoothstep(-15.0, -6.0, band_db - full_db);
        let over = band_db - thr;
        let soft = if over <= -3.0 {
            0.0
        } else if over < 3.0 {
            (over + 3.0) * (over + 3.0) / 12.0
        } else {
            over
        };
        (0.8 * soft).min(range) * w
    }

    /// The shelf for the reduction `self.red` (Simper's high shelf, A =
    /// 10^(-red/40); exactly the input when nothing is reduced).
    #[inline]
    pub fn shelf(&self) -> Shelf {
        let sqa = gain_fast(-0.25 * self.red);
        let a = sqa * sqa;
        const K: f32 = std::f32::consts::SQRT_2;
        let g = self.g0 * sqa;
        let a1 = 1.0 / (1.0 + g * (g + K));
        let a2 = g * a1;
        let a3 = g * a2;
        let (m0, m1, m2) = (a * a, K * (1.0 - a) * a, 1.0 - a * a);
        Shelf {
            a1,
            a2,
            a3,
            m0,
            m1,
            m2,
        }
    }

    /// Channel `ch`'s delayed sample `v0` through the shelf.
    #[inline]
    pub fn tick(&mut self, ch: usize, v0: f32, s: &Shelf) -> f32 {
        let ic = &mut self.ic[ch];
        let v3 = v0 - ic[1];
        let v1 = s.a1 * ic[0] + s.a2 * v3;
        let v2 = ic[1] + s.a2 * ic[0] + s.a3 * v3;
        ic[0] = 2.0 * v1 - ic[0];
        ic[1] = 2.0 * v2 - ic[1];
        s.m0 * v0 + s.m1 * v1 + s.m2 * v2
    }
}

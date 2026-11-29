//! The desk's filters and EQ as biquad coefficients, designed from the
//! (smoothed) settings, the model and the channel's tolerances. The same
//! design draws the curve in the display and is measured by the tests.
//!
//! Console mode: a low shelf, two bells and a high shelf (a bell on desks
//! that had one) with the model's slopes: resonant shelves dip before they
//! boost (Q above 0.707), proportional-Q bells narrow as they boost,
//! inductor bells cut wider than they boost. Program mode: the low band
//! boosts with a resonant shelf while Atten cuts with a broad shelf a
//! little higher (the bump below, the dip above), and the high band is a
//! broad boost bell or a cut shelf.
use crate::dsp::{Coefs, Kind};
use crate::models::{nearest, snap_gain, Model};
use crate::params::*;

/// Sections in order: high-pass (2nd and 1st order), low-pass, low,
/// atten, low-mid, high-mid, high.
pub const SECTIONS: usize = 8;
pub const S_HPF2: usize = 0;
pub const S_HPF1: usize = 1;
pub const S_LPF: usize = 2;
pub const S_LOW: usize = 3;
pub const S_ATTEN: usize = 4;
pub const S_LM: usize = 5;
pub const S_HM: usize = 6;
pub const S_HIGH: usize = 7;

/// The EQ's settings after smoothing (frequencies in Hz, gains in dB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub eq_in: bool,
    pub program: bool,
    pub stepped: bool,
    pub hpf: f32,
    pub lpf: f32,
    pub low_g: f32,
    pub low_f: f32,
    pub lm_g: f32,
    pub lm_f: f32,
    pub lm_q: f32,
    pub hm_g: f32,
    pub hm_f: f32,
    pub hm_q: f32,
    pub high_g: f32,
    pub high_f: f32,
    pub atten: f32,
}

impl Settings {
    pub fn from_values(v: &[f32]) -> Settings {
        Settings {
            eq_in: v[EQ_IN] >= 0.5,
            program: v[EQ_MODE] as usize == EQ_PROGRAM,
            stepped: v[STEPPED] >= 0.5,
            hpf: v[HPF],
            lpf: v[LPF],
            low_g: v[LOW_GAIN],
            low_f: v[LOW_FREQ],
            lm_g: v[LM_GAIN],
            lm_f: v[LM_FREQ],
            lm_q: v[LM_Q],
            hm_g: v[HM_GAIN],
            hm_f: v[HM_FREQ],
            hm_q: v[HM_Q],
            high_g: v[HIGH_GAIN],
            high_f: v[HIGH_FREQ],
            atten: v[ATTEN],
        }
    }

    /// The frequencies and gains the desk really uses: snapped to its
    /// switch positions when Stepped is on.
    pub fn effective(&self, m: &Model) -> Settings {
        let mut s = *self;
        if self.stepped {
            s.low_f = nearest(m.eq.low_steps, s.low_f);
            s.lm_f = nearest(m.eq.lm_steps, s.lm_f);
            s.hm_f = nearest(m.eq.hm_steps, s.hm_f);
            s.high_f = nearest(m.eq.high_steps, s.high_f);
            if !self.program {
                s.low_g = snap_gain(m.eq.gain_steps, s.low_g);
                s.lm_g = snap_gain(m.eq.gain_steps, s.lm_g);
                s.hm_g = snap_gain(m.eq.gain_steps, s.hm_g);
                s.high_g = snap_gain(m.eq.gain_steps, s.high_g);
            }
        }
        s
    }
}

/// A channel's tolerances: frequency factors and gain scales per band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tol {
    /// hpf, lpf, low, lm, hm, high
    pub f: [f32; 6],
    pub g: [f32; 6],
}

impl Default for Tol {
    fn default() -> Self {
        Tol {
            f: [1.0; 6],
            g: [1.0; 6],
        }
    }
}

/// The Q of a bell from the knob, the model and the gain.
pub fn bell_q(m: &Model, q: f32, gain: f32) -> f32 {
    let mut q = q * m.eq.q_scale * (1.0 + m.eq.prop * gain.abs());
    if gain < 0.0 {
        q /= m.eq.cut_wide;
    }
    q.clamp(0.2, 12.0)
}

/// Design every section for one channel. `s` is already effective.
pub fn design(m: &Model, s: &Settings, sr: f32, t: &Tol) -> [Coefs; SECTIONS] {
    let mut c = [Coefs::IDENTITY; SECTIONS];
    // Filters (on even with the EQ out, as on most desks).
    if s.hpf > HPF_OFF + 0.01 {
        let f = s.hpf * t.f[0];
        if m.eq.hpf_order >= 3 {
            // Third order: a resonant second-order section and a first.
            c[S_HPF2] = Coefs::design(Kind::HighPass, sr, f, m.eq.hpf_q * 1.414, 0.0);
            c[S_HPF1] = Coefs::design(Kind::HighPass1, sr, f, 0.707, 0.0);
        } else {
            c[S_HPF2] = Coefs::design(Kind::HighPass, sr, f, m.eq.hpf_q, 0.0);
        }
    }
    if s.lpf < LPF_OFF - 1.0 {
        c[S_LPF] = Coefs::design(Kind::LowPass, sr, s.lpf * t.f[1], 0.707, 0.0);
    }
    if !s.eq_in {
        return c;
    }
    let lg = s.low_g * t.g[2];
    let lf = s.low_f * t.f[2];
    if s.program {
        if lg > 0.0 {
            c[S_LOW] = Coefs::design(Kind::LowShelf, sr, lf, 1.1, lg);
        } else if lg < 0.0 {
            c[S_LOW] = Coefs::design(Kind::LowShelf, sr, lf, 0.6, lg);
        }
        if s.atten > 0.0 {
            c[S_ATTEN] =
                Coefs::design(Kind::LowShelf, sr, lf * 1.4, 0.45, -0.75 * s.atten * t.g[2]);
        }
    } else if lg != 0.0 {
        // Resonant shelves dip before they boost; the dip is a boost's.
        let q = if lg > 0.0 {
            m.eq.low_q
        } else {
            m.eq.low_q.min(0.8)
        };
        c[S_LOW] = Coefs::design(Kind::LowShelf, sr, lf, q, lg);
    }
    let lmg = s.lm_g * t.g[3];
    if lmg != 0.0 {
        let q = bell_q(m, s.lm_q, lmg);
        c[S_LM] = Coefs::design(Kind::Peak, sr, s.lm_f * t.f[3], q, lmg);
    }
    let hmg = s.hm_g * t.g[4];
    if hmg != 0.0 {
        let q = bell_q(m, s.hm_q, hmg);
        c[S_HM] = Coefs::design(Kind::Peak, sr, s.hm_f * t.f[4], q, hmg);
    }
    let hg = s.high_g * t.g[5];
    let hf = s.high_f * t.f[5];
    if hg != 0.0 {
        c[S_HIGH] = if s.program {
            if hg > 0.0 {
                Coefs::design(Kind::Peak, sr, hf, 0.7, hg)
            } else {
                Coefs::design(Kind::HighShelf, sr, hf, 0.6, hg)
            }
        } else if m.eq.high_bell {
            Coefs::design(Kind::Peak, sr, hf, 0.9, hg)
        } else {
            let q = if hg > 0.0 {
                m.eq.high_q
            } else {
                m.eq.high_q.min(0.8)
            };
            Coefs::design(Kind::HighShelf, sr, hf, q, hg)
        };
    }
    c
}

/// The whole response in dB at `freq`.
pub fn response_db(c: &[Coefs; SECTIONS], sr: f32, freq: f32) -> f32 {
    let mut g = 1.0f32;
    for s in c {
        if !s.is_identity() {
            g *= s.magnitude(sr, freq);
        }
    }
    20.0 * g.max(1e-9).log10()
}

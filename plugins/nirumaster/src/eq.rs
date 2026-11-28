//! Section 1, the EQ: tilt around 700 Hz, a Butterworth low cut (12, 24
//! or 48 dB/oct), a low shelf and a high shelf for air.
//!
//! The design is shared by the minimum phase path (these sections, run in
//! f64), the linear phase path (the same magnitude as a symmetric FIR,
//! see `linear.rs`) and the tests.
use crate::filters::{butterworth_qs, Coefs, Section, Smooth};
use crate::params::*;

pub const TILT_HZ: f32 = 700.0;
const TILT_Q: f32 = 0.5;
const SHELF_Q: f32 = 0.6;
/// Sections: tilt, four for the low cut, low shelf, high shelf.
pub const N_SECTIONS: usize = 7;
const LC0: usize = 1;
const LOW: usize = 5;
const HIGH: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqSettings {
    pub tilt: f32,
    /// 0 when the low cut is off.
    pub lowcut_order: usize,
    pub lowcut_freq: f32,
    pub low_freq: f32,
    pub low_gain: f32,
    pub high_freq: f32,
    pub high_gain: f32,
}

fn idx(v: f32, n: usize) -> usize {
    (v.max(0.0).round() as usize).min(n - 1)
}

impl EqSettings {
    pub const FLAT: EqSettings = EqSettings {
        tilt: 0.0,
        lowcut_order: 0,
        lowcut_freq: 10.0,
        low_freq: 80.0,
        low_gain: 0.0,
        high_freq: 12000.0,
        high_gain: 0.0,
    };

    pub fn from_values(v: &[f32]) -> EqSettings {
        let lc_on = v[EQ_LOWCUT] > PARAMS[EQ_LOWCUT].min + 0.01;
        EqSettings {
            tilt: v[EQ_TILT],
            lowcut_order: if lc_on {
                LOWCUT_ORDERS[idx(v[EQ_LOWCUT_SLOPE], LOWCUT_ORDERS.len())]
            } else {
                0
            },
            lowcut_freq: v[EQ_LOWCUT],
            low_freq: v[EQ_LOW_FREQ],
            low_gain: v[EQ_LOW_GAIN],
            high_freq: v[EQ_HIGH_FREQ],
            high_gain: v[EQ_HIGH_GAIN],
        }
    }

    pub fn is_flat(&self) -> bool {
        self.tilt == 0.0 && self.lowcut_order == 0 && self.low_gain == 0.0 && self.high_gain == 0.0
    }
}

/// The sections and the overall gain (the tilt's level offset).
pub fn design(s: &EqSettings, sr: f32) -> ([Coefs; N_SECTIONS], f64) {
    let mut c = [Coefs::IDENTITY; N_SECTIONS];
    // Tilt: a broad high shelf of `tilt` dB, brought down by half, so the
    // lows move by -tilt/2 and the highs by +tilt/2 around 700 Hz.
    c[0] = Coefs::high_shelf(sr, TILT_HZ, TILT_Q, s.tilt);
    let gain = 10f64.powf(-s.tilt as f64 / 40.0);
    for (k, q) in butterworth_qs(s.lowcut_order).iter().enumerate() {
        c[LC0 + k] = Coefs::high_pass(sr, s.lowcut_freq, *q);
    }
    c[LOW] = Coefs::low_shelf(sr, s.low_freq, SHELF_Q, s.low_gain);
    c[HIGH] = Coefs::high_shelf(sr, s.high_freq.min(sr * 0.45), SHELF_Q, s.high_gain);
    (c, gain)
}

/// The response in dB at `f`.
pub fn response_db(c: &[Coefs; N_SECTIONS], gain: f64, sr: f32, f: f32) -> f32 {
    let m2: f64 = c.iter().map(|s| s.mag2(sr, f)).product();
    (10.0 * (m2 * gain * gain).max(1e-30).log10()) as f32
}

/// One complete chain (both channels).
#[derive(Clone, Copy)]
struct Engine {
    sec: [[Section; N_SECTIONS]; 2],
    active: [bool; N_SECTIONS],
    /// The tilt's level offset, ramped per sample across a chunk.
    gain: f64,
    gain_step: f64,
    gain_left: u32,
}

impl Engine {
    fn new() -> Self {
        Engine {
            sec: [[Section::default(); N_SECTIONS]; 2],
            active: [false; N_SECTIONS],
            gain: 1.0,
            gain_step: 0.0,
            gain_left: 0,
        }
    }

    /// New coefficients for the next chunk. `glide`: the level offset
    /// ramps over 32 samples and a section that passes the identity on its
    /// way (a tilt through 0 dB) keeps running, so nothing restarts.
    fn set(&mut self, c: &[Coefs; N_SECTIONS], gain: f64, glide: bool) {
        for k in 0..N_SECTIONS {
            let on = c[k] != Coefs::IDENTITY;
            if on && !self.active[k] {
                self.sec[0][k].reset();
                self.sec[1][k].reset();
            }
            self.active[k] = on || (glide && self.active[k]);
            self.sec[0][k].c = c[k];
            self.sec[1][k].c = c[k];
        }
        if glide {
            self.gain_step = (gain - self.gain) / 32.0;
            self.gain_left = 32;
        } else {
            self.gain = gain;
            self.gain_left = 0;
        }
    }

    /// The level offset for this sample (once per stereo frame).
    #[inline]
    fn gain_next(&mut self) -> f64 {
        if self.gain_left > 0 {
            self.gain_left -= 1;
            self.gain += self.gain_step;
        }
        self.gain
    }

    #[inline]
    fn run(&mut self, ch: usize, x: f64) -> f64 {
        let mut y = x;
        for k in 0..N_SECTIONS {
            if self.active[k] {
                y = self.sec[ch][k].tick(y);
            }
        }
        y
    }

    fn reset(&mut self) {
        for ch in self.sec.iter_mut() {
            for s in ch.iter_mut() {
                s.reset();
            }
        }
    }
}

/// The minimum phase EQ with smoothed settings. Changes of the low cut's
/// structure (on, off, slope) crossfade from a copy of the old chain.
pub struct MinEq {
    sr: f32,
    cur: Engine,
    old: Engine,
    /// Crossfade position (1 = only `cur`).
    xf: f32,
    xf_step: f32,
    order: usize,
    tilt: Smooth,
    lc: Smooth,
    lf: Smooth,
    lg: Smooth,
    hf: Smooth,
    hg: Smooth,
    designed: Option<EqSettings>,
}

impl MinEq {
    pub fn new(sr: f32) -> Self {
        // Per chunk of 32 samples: about 25 ms to settle.
        let a = 1.0 - (-32.0 / (0.008 * sr)).exp();
        MinEq {
            sr,
            cur: Engine::new(),
            old: Engine::new(),
            xf: 1.0,
            xf_step: 1.0 / (0.010 * sr),
            order: 0,
            tilt: Smooth::new(0.0, a),
            lc: Smooth::new(10f32.ln(), a),
            lf: Smooth::new(80f32.ln(), a),
            lg: Smooth::new(0.0, a),
            hf: Smooth::new(12000f32.ln(), a),
            hg: Smooth::new(0.0, a),
            designed: None,
        }
    }

    pub fn reset(&mut self) {
        self.cur.reset();
        self.old.reset();
        self.xf = 1.0;
    }

    /// Jump to the settings without gliding (at start and after reset).
    pub fn jump(&mut self, s: &EqSettings) {
        self.tilt.v = s.tilt;
        self.lc.v = s.lowcut_freq.ln();
        self.lf.v = s.low_freq.ln();
        self.lg.v = s.low_gain;
        self.hf.v = s.high_freq.ln();
        self.hg.v = s.high_gain;
        self.order = s.lowcut_order;
        self.designed = None;
        self.update(s);
    }

    /// Once per chunk: glide towards `s` and redesign while moving.
    pub fn update(&mut self, s: &EqSettings) {
        if s.lowcut_order != self.order {
            self.old = self.cur;
            self.xf = 0.0;
            self.order = s.lowcut_order;
        }
        let cur = EqSettings {
            tilt: self.tilt.next(s.tilt),
            lowcut_order: self.order,
            lowcut_freq: self.lc.next(s.lowcut_freq.ln()).exp(),
            low_freq: self.lf.next(s.low_freq.ln()).exp(),
            low_gain: self.lg.next(s.low_gain),
            high_freq: self.hf.next(s.high_freq.ln()).exp(),
            high_gain: self.hg.next(s.high_gain),
        };
        // Snap the frequencies exactly once they have arrived.
        let cur = if self.lc.v == s.lowcut_freq.ln()
            && self.lf.v == s.low_freq.ln()
            && self.hf.v == s.high_freq.ln()
        {
            EqSettings {
                lowcut_freq: s.lowcut_freq,
                low_freq: s.low_freq,
                high_freq: s.high_freq,
                ..cur
            }
        } else {
            cur
        };
        if self.designed != Some(cur) {
            let (c, g) = design(&cur, self.sr);
            // Still moving: glide. Arrived (or a jump): settle exactly, and
            // sections that ended at the identity stop running.
            let moving = cur != *s && self.designed.is_some();
            self.cur.set(&c, g, moving);
            self.designed = Some(cur);
        }
    }

    #[inline]
    pub fn tick(&mut self, l: f64, r: f64) -> (f64, f64) {
        let g = self.cur.gain_next();
        let (a, b) = (self.cur.run(0, l) * g, self.cur.run(1, r) * g);
        if self.xf >= 1.0 {
            return (a, b);
        }
        let og = self.old.gain_next();
        let (oa, ob) = (self.old.run(0, l) * og, self.old.run(1, r) * og);
        self.xf = (self.xf + self.xf_step).min(1.0);
        let t = self.xf as f64;
        (oa + (a - oa) * t, ob + (b - ob) * t)
    }
}

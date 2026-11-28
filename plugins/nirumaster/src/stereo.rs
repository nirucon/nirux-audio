//! Section 5, stereo: width in mid/side, mono below a frequency for the
//! bass, and balance.
//!
//! Mono below: the side signal goes through a Linkwitz-Riley 4th order
//! high-pass and the mid through the matching all-pass, so above the
//! frequency mid and side keep the same phase and the image is unchanged.
use crate::filters::{cascade, Coefs, Fade, Section, Smooth};
use crate::params::*;
use std::f64::consts::FRAC_1_SQRT_2;

pub struct Stereo {
    sr: f32,
    hp: [Section; 2],
    ap: Section,
    mono_on: Fade,
    mono_target: f32,
    mono_f: Smooth,
    freq: f32,
    width: Smooth,
    width_t: f32,
    bal: Smooth,
    bal_t: f32,
}

impl Stereo {
    pub fn new(sr: f32) -> Self {
        let g = 1.0 - (-1.0 / (0.01 * sr)).exp();
        let mut s = Stereo {
            sr,
            hp: [Section::default(); 2],
            ap: Section::default(),
            mono_on: Fade::new(0.0, sr, 30.0),
            mono_target: 0.0,
            mono_f: Smooth::new(80f32.ln(), 1.0 - (-32.0 / (0.008 * sr)).exp()),
            freq: 0.0,
            width: Smooth::new(1.0, g),
            width_t: 1.0,
            bal: Smooth::new(0.0, g),
            bal_t: 0.0,
        };
        s.design(80.0);
        s
    }

    fn design(&mut self, f: f32) {
        if f != self.freq {
            let c = Coefs::high_pass(self.sr, f, FRAC_1_SQRT_2);
            self.hp[0].c = c;
            self.hp[1].c = c;
            self.ap.c = Coefs::all_pass(self.sr, f, FRAC_1_SQRT_2);
            self.freq = f;
        }
    }

    pub fn reset(&mut self) {
        self.hp[0].reset();
        self.hp[1].reset();
        self.ap.reset();
    }

    pub fn update(&mut self, v: &[f32]) {
        let mono = v[ST_MONO] > PARAMS[ST_MONO].min + 0.01;
        if mono {
            // Glide the frequency (in octaves) while it moves.
            let f = self.mono_f.next(v[ST_MONO].ln()).exp();
            self.design(f);
        }
        self.mono_target = if mono { 1.0 } else { 0.0 };
        self.width_t = v[ST_WIDTH] * 0.01;
        self.bal_t = v[ST_BALANCE] * 0.01;
    }

    pub fn jump(&mut self, v: &[f32]) {
        self.update(v);
        self.width.v = self.width_t;
        self.bal.v = self.bal_t;
        self.mono_f.v = v[ST_MONO].ln();
        if self.mono_target > 0.0 {
            self.design(v[ST_MONO]);
        }
        self.mono_on.set(self.mono_target);
    }

    #[inline]
    pub fn tick(&mut self, l: f64, r: f64) -> (f64, f64) {
        let mut m = (l + r) * 0.5;
        let mut s = (l - r) * 0.5;
        let was = self.mono_on.v;
        let w = self.mono_on.next(self.mono_target);
        if w > 0.0 {
            if was == 0.0 {
                self.reset();
            }
            let mf = self.ap.tick(m);
            let sf = cascade(&mut self.hp, s);
            let w = w as f64;
            m += (mf - m) * w;
            s += (sf - s) * w;
        }
        s *= self.width.next(self.width_t) as f64;
        let b = self.bal.next(self.bal_t) as f64;
        let gl = (1.0 - b).min(1.0);
        let gr = (1.0 + b).min(1.0);
        ((m + s) * gl, (m - s) * gr)
    }
}

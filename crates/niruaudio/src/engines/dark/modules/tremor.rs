//! Tremor: a slow throb, a sub octave that tracks the input's lowest note
//! (an octave divider on the low band, like the old analogue boxes) and a
//! rumble of low noise that swells with the input.
//!
//! A: rate (0.1 .. 12 Hz), B: depth (of the throb), C: sub (the octave
//! below), D: rumble (low noise following the input's envelope).
use super::{Ctl, Module};
use crate::dsp::Noise;
use crate::engines::dark::params::{sync_note, tremor_rate_hz};
use crate::engines::dark::util::{Env, Lp1, Svf};

pub struct Tremor {
    sr: f32,
    phase: f32,
    rate: f32,
    depth: f32,
    sub: f32,
    rumble: f32,
    low: Svf,
    low2: Svf,
    sub_lp: Svf,
    low_env: Env,
    env: Env,
    flip: f32,
    armed: bool,
    noise: [Noise; 2],
    rum: [[Lp1; 2]; 2],
}

impl Tremor {
    pub fn new(sr: f32, seed: u32) -> Self {
        let mut low = Svf::default();
        low.set(sr, 160.0, 0.6);
        let mut low2 = Svf::default();
        low2.set(sr, 160.0, 0.6);
        let mut sub_lp = Svf::default();
        sub_lp.set(sr, 110.0, 0.7);
        let mut rum = [[Lp1::default(); 2]; 2];
        for side in rum.iter_mut() {
            for f in side.iter_mut() {
                f.set(sr, 45.0);
            }
        }
        Tremor {
            sr,
            phase: 0.0,
            rate: 1.0,
            depth: 0.0,
            sub: 0.0,
            rumble: 0.0,
            low,
            low2,
            sub_lp,
            low_env: Env::new(sr, 8.0, 120.0),
            env: Env::new(sr, 10.0, 250.0),
            flip: 1.0,
            armed: true,
            noise: [Noise::new(seed ^ 0x3131), Noise::new(seed ^ 0x4242)],
            rum,
        }
    }

    /// The throb's gain at LFO phase `p` (0..1) for `depth`.
    #[inline]
    pub fn throb(p: f32, depth: f32) -> f32 {
        let c = 0.5 + 0.5 * (std::f32::consts::TAU * p).cos();
        1.0 - depth * (1.0 - c * c.sqrt())
    }
}

impl Module for Tremor {
    fn set(&mut self, c: &Ctl) {
        self.rate = match c.tempo {
            Some(t) => {
                let (rate, fix) = t.lfo(sync_note(c.a).1, self.phase, c.len, self.sr);
                self.phase = (self.phase + fix).rem_euclid(1.0);
                rate
            }
            None => tremor_rate_hz(c.a),
        };
        self.depth = c.b;
        self.sub = c.c * (1.0 + 0.4 * c.dark);
        self.rumble = c.d;
        let f = 45.0 * (1.0 - 0.3 * c.dark);
        for side in self.rum.iter_mut() {
            for lp in side.iter_mut() {
                lp.set(self.sr, f);
            }
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let step = self.rate / self.sr;
        for i in 0..l.len() {
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            let g = Self::throb(self.phase, self.depth);
            let m = 0.5 * (l[i] + r[i]);
            let e = self.env.tick(m);
            let mut add = [0.0f32; 2];
            if self.sub > 0.0 {
                // The divider flips on every rising zero crossing of the
                // low band (with hysteresis), so it runs an octave down.
                let lo = self.low2.lp(self.low.lp(m));
                let le = self.low_env.tick(lo);
                let hyst = le * 0.15;
                if self.armed && lo > hyst {
                    self.flip = -self.flip;
                    self.armed = false;
                } else if lo < -hyst {
                    self.armed = true;
                }
                let s = self.sub_lp.lp(self.flip * le) * self.sub * 1.6;
                add = [s, s];
            }
            if self.rumble > 0.0 && e > 0.0 {
                for (ch, a) in add.iter_mut().enumerate() {
                    let n = self.noise[ch].next();
                    let v0 = self.rum[ch][0].tick(n);
                    let v = self.rum[ch][1].tick(v0);
                    *a += v * e * self.rumble * 14.0;
                }
            }
            l[i] = (l[i] + add[0]) * g;
            r[i] = (r[i] + add[1]) * g;
        }
    }

    fn reset(&mut self) {
        self.low.reset();
        self.low2.reset();
        self.sub_lp.reset();
        self.low_env.v = 0.0;
        self.env.v = 0.0;
        self.phase = 0.0;
        for side in self.rum.iter_mut() {
            for f in side.iter_mut() {
                f.z = 0.0;
            }
        }
    }

    fn tail(&self) -> f32 {
        0.4
    }
}

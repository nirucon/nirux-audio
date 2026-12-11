//! Metal: twelve tuned two-pole resonators per side, rung by the input.
//! Body morphs the partial ratios from a pipe (harmonic) through a hanging
//! chain (a struck bar's stretched partials) and a church bell (hum, prime,
//! tierce, quint, nominal) to a tank (dense and irregular).
//!
//! A: root (30 Hz .. 810 Hz), B: decay (T60 0.2 .. 25 s), C: body (pipe,
//! chain, bell, tank), D: tone (dark: high partials die fast; bright: they
//! ring as long as the root).
use super::{Ctl, Module};
use crate::engines::dark::params::{metal_decay_s, metal_root_hz};
use crate::engines::dark::util::{soft_limit, Lp1};

pub const MODES: usize = 12;

/// Partial ratios of the four bodies.
pub const RATIOS: [[f32; MODES]; 4] = [
    // Pipe: harmonic, slightly stretched.
    [
        1.0, 2.001, 3.003, 4.006, 5.01, 6.015, 7.021, 8.028, 9.036, 10.045, 11.055, 12.066,
    ],
    // Chain: bar-like, stretched and clangy.
    [
        1.0, 1.47, 2.09, 2.76, 3.52, 4.41, 5.40, 6.27, 7.26, 8.93, 10.7, 13.34,
    ],
    // Bell: hum, prime, tierce, quint, nominal and the upper partials.
    [
        0.5, 1.0, 1.183, 1.506, 2.0, 2.514, 2.662, 3.011, 4.166, 5.433, 6.796, 8.215,
    ],
    // Tank: dense, irregular plate and boiler modes.
    [
        1.0, 1.33, 1.71, 2.12, 2.43, 2.97, 3.38, 3.89, 4.56, 5.21, 5.93, 6.85,
    ],
];

const AMPS: [[f32; MODES]; 4] = [
    [
        1.0, 0.62, 0.46, 0.38, 0.32, 0.28, 0.25, 0.23, 0.21, 0.19, 0.18, 0.17,
    ],
    [
        1.0, 0.8, 0.67, 0.57, 0.5, 0.44, 0.4, 0.36, 0.33, 0.31, 0.29, 0.27,
    ],
    [
        0.7, 1.0, 0.8, 0.5, 0.9, 0.4, 0.35, 0.3, 0.25, 0.2, 0.15, 0.1,
    ],
    [0.7; MODES],
];

/// The ratio and amplitude of partial `i` for a body position 0..1.
pub fn partial(body: f32, i: usize) -> (f32, f32) {
    let p = body.clamp(0.0, 1.0) * 3.0;
    let s = (p as usize).min(2);
    let t = p - s as f32;
    let (r0, r1) = (RATIOS[s][i], RATIOS[s + 1][i]);
    let ratio = (r0.ln() + (r1.ln() - r0.ln()) * t).exp();
    let amp = AMPS[s][i] + (AMPS[s + 1][i] - AMPS[s][i]) * t;
    (ratio, amp)
}

#[derive(Clone, Copy, Default)]
struct Res {
    b: f32,
    c1: f32,
    c2: f32,
    y1: f32,
    y2: f32,
}

pub struct Metal {
    sr: f32,
    res: [[Res; MODES]; 2],
    hp: [Lp1; 2],
    root: f32,
    root_target: f32,
    decay: f32,
    body: f32,
    tone: f32,
    fresh: bool,
    /// The settings the coefficients were last designed for.
    designed: [f32; 4],
}

impl Metal {
    pub fn new(sr: f32) -> Self {
        Metal {
            sr,
            res: [[Res::default(); MODES]; 2],
            hp: [Lp1::default(); 2],
            root: 110.0,
            root_target: 110.0,
            decay: 2.0,
            body: 0.0,
            tone: 0.5,
            fresh: true,
            designed: [-1.0; 4],
        }
    }

    fn design(&mut self) {
        let now = [self.root, self.decay, self.body, self.tone];
        if now == self.designed {
            return;
        }
        self.designed = now;
        let sr = self.sr;
        for ch in 0..2 {
            for i in 0..MODES {
                let (ratio, amp) = partial(self.body, i);
                // The sides are detuned a little against each other.
                let detune = if (i + ch) % 2 == 0 { 1.0015 } else { 0.9985 };
                let f = self.root * ratio * detune;
                let r = &mut self.res[ch][i];
                if f >= sr * 0.45 {
                    r.b = 0.0;
                    continue;
                }
                let dark = 1.0 - self.tone;
                let t60 = self.decay / (1.0 + (ratio - 0.5).max(0.0) * dark * 0.9);
                let rr = (-6.9078 / (t60 * sr)).exp();
                let th = std::f32::consts::TAU * f / sr;
                let tilt = ratio.max(0.5).powf(-dark * 0.9);
                // Unit noise gain per mode (independent of the decay), made
                // a little louder for long decays so struck metal sings.
                let g = 0.2
                    * (1.0 + self.decay).powf(0.2)
                    * (self.root / 100.0).powf(0.3).clamp(0.7, 2.0);
                r.b = 2.0 * th.sin() * (1.0 - rr).sqrt() * g * amp * tilt;
                r.c1 = 2.0 * rr * th.cos();
                r.c2 = rr * rr;
            }
        }
    }
}

impl Module for Metal {
    fn set(&mut self, c: &Ctl) {
        self.root_target = metal_root_hz(c.a);
        self.decay = metal_decay_s(c.b);
        self.body = c.c;
        self.tone = c.d * (1.0 - 0.5 * c.dark);
        if self.fresh {
            self.root = self.root_target;
            self.fresh = false;
        } else {
            // Glide the tuning per sub-block (about 30 ms).
            let k = 1.0 - (-(crate::engines::dark::util::SUB as f32) / (0.03 * self.sr)).exp();
            let q = self.root_target / self.root;
            if (q - 1.0).abs() < 1e-4 {
                self.root = self.root_target;
            } else {
                self.root *= q.powf(k);
            }
        }
        if self.root != self.designed[0] {
            let hp = self.root * 0.6;
            for h in self.hp.iter_mut() {
                h.set(self.sr, hp);
            }
        }
        self.design();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (ch, buf) in [l, r].into_iter().enumerate() {
            let bank = &mut self.res[ch];
            let hp = &mut self.hp[ch];
            for s in buf.iter_mut() {
                let x = hp.hp(*s);
                let mut y = 0.0;
                for m in bank.iter_mut() {
                    let v = m.b * x + m.c1 * m.y1 - m.c2 * m.y2;
                    m.y2 = m.y1;
                    m.y1 = v;
                    y += v;
                }
                // A little of the strike itself keeps the hit's attack.
                *s = soft_limit(y + 0.25 * x, 0.9);
            }
        }
    }

    fn reset(&mut self) {
        for bank in self.res.iter_mut() {
            for m in bank.iter_mut() {
                m.y1 = 0.0;
                m.y2 = 0.0;
            }
        }
        for h in self.hp.iter_mut() {
            h.z = 0.0;
        }
        self.fresh = true;
    }

    fn tail(&self) -> f32 {
        self.decay * 1.1
    }
}

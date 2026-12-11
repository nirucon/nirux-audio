//! Grain Cloud: grains read from the last three seconds of input, scattered
//! in time, pitch and the stereo field. Freeze stops recording, so the
//! cloud keeps playing what it holds for ever.
//!
//! A: size (20 .. 600 ms), B: density (1 .. 16 grains overlapping),
//! C: scatter (position spray, octaves and fifths, detune, stereo spread),
//! D: freeze (below 100 % the buffer keeps part of what it had, so hits
//! sustain into drones; at 100 % recording stops).
use super::{Ctl, Module};
use crate::dsp::Noise;
use crate::engines::dark::params::{grain_overlap, grain_size_ms};
use crate::engines::dark::util::{clear_some, rand01, soft_limit};

const MAX_GRAINS: usize = 24;
const BUFFER_S: f32 = 3.0;
const WIN: usize = 512;

#[derive(Clone, Copy, Default)]
struct G {
    /// Read position in the buffer (samples, fractional).
    pos: f64,
    rate: f64,
    len: f32,
    t: f32,
    gl: f32,
    gr: f32,
    on: bool,
}

pub struct GrainCloud {
    sr: f32,
    bl: Vec<f32>,
    br: Vec<f32>,
    w: usize,
    /// Samples recorded since the last clear (grains stay inside them).
    filled: usize,
    grains: [G; MAX_GRAINS],
    until_next: f32,
    noise: Noise,
    win: Vec<f32>,
    size: f32,
    overlap: f32,
    scatter: f32,
    freeze: f32,
    dark: f32,
}

impl GrainCloud {
    pub fn new(sr: f32, seed: u32) -> Self {
        let n = (BUFFER_S * sr) as usize;
        let win = (0..=WIN)
            .map(|i| {
                let x = i as f32 / WIN as f32;
                (std::f32::consts::PI * x).sin().powi(2)
            })
            .collect();
        GrainCloud {
            sr,
            bl: vec![0.0; n],
            br: vec![0.0; n],
            w: 0,
            filled: 0,
            grains: [G::default(); MAX_GRAINS],
            until_next: 0.0,
            noise: Noise::new(seed.wrapping_mul(2654435761).max(1)),
            win,
            size: 0.1,
            overlap: 4.0,
            scatter: 0.0,
            freeze: 0.0,
            dark: 0.0,
        }
    }

    fn frozen(&self) -> bool {
        self.freeze >= 0.999
    }

    /// A pitch for a new grain: mostly unison, with octaves and fifths
    /// (more of them below as Darkness rises) as Scatter grows.
    fn pick_rate(&mut self) -> f64 {
        let s = self.scatter;
        let dark = self.dark;
        let mut semis = 0.0f32;
        if rand01(&mut self.noise) < s * 0.55 {
            let r = rand01(&mut self.noise);
            // Weights: -12, +12, -24, +7, -5.
            let w = [
                0.35 + 0.2 * dark,
                0.2 * (1.0 - 0.75 * dark),
                0.1 + 0.15 * dark,
                0.15 * (1.0 - 0.5 * dark),
                0.2,
            ];
            let total: f32 = w.iter().sum();
            let steps = [-12.0, 12.0, -24.0, 7.0, -5.0];
            let mut acc = 0.0;
            for (k, wk) in w.iter().enumerate() {
                acc += wk / total;
                if r <= acc {
                    semis = steps[k];
                    break;
                }
            }
        }
        let cents = (rand01(&mut self.noise) - 0.5) * 2.0 * s * 22.0;
        2f64.powf((semis / 12.0 + cents / 1200.0) as f64)
    }

    fn spawn(&mut self) {
        let Some(slot) = self.grains.iter().position(|g| !g.on) else {
            return;
        };
        let n = self.bl.len();
        let rate = self.pick_rate();
        let jitter = 1.0 + (rand01(&mut self.noise) - 0.5) * 0.4 * self.scatter;
        let len = (self.size * self.sr * jitter).max(64.0);
        // Start far enough back that a faster grain never overtakes the
        // write head (or, frozen, the stopped head); spray reaches up to a
        // second further back.
        let room = (self.filled.min(n) as f32 - 4.0).max(0.0);
        let margin = 0.002 * self.sr;
        let (need, back) = if self.frozen() {
            let span = len * (rate as f32).max(1.0);
            let spray = rand01(&mut self.noise) * (0.3 + self.scatter) * self.sr;
            (span + margin, span + margin + spray)
        } else {
            let ahead = ((rate - 1.0).max(0.0) * len as f64) as f32;
            let spray = rand01(&mut self.noise) * self.scatter * self.sr;
            (ahead + margin, ahead + margin + spray)
        };
        if room < need {
            return;
        }
        // A slow grain falls further behind; keep it off the newest audio.
        let back = back.min(room).min(n as f32 - len - 8.0).max(0.0);
        let mut pos = self.w as f64 - back as f64;
        while pos < 0.0 {
            pos += n as f64;
        }
        let spread = (0.25 + 0.75 * self.scatter).min(1.0);
        let pan = 0.5 + (rand01(&mut self.noise) - 0.5) * spread;
        let a = pan * std::f32::consts::FRAC_PI_2;
        self.grains[slot] = G {
            pos,
            rate,
            len,
            t: 0.0,
            gl: a.cos() * std::f32::consts::SQRT_2,
            gr: a.sin() * std::f32::consts::SQRT_2,
            on: true,
        };
    }

    #[inline]
    fn read(buf: &[f32], pos: f64) -> f32 {
        let n = buf.len();
        let i = pos as usize % n;
        let f = (pos - pos.floor()) as f32;
        let j = if i + 1 >= n { 0 } else { i + 1 };
        buf[i] + (buf[j] - buf[i]) * f
    }
}

impl Module for GrainCloud {
    fn set(&mut self, c: &Ctl) {
        self.size = grain_size_ms(c.a) * 0.001;
        self.overlap = grain_overlap(c.b);
        self.scatter = c.c;
        self.freeze = c.d;
        self.dark = c.dark;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = self.bl.len();
        let f = self.freeze;
        let frozen = self.frozen();
        // Below 100 % freeze the buffer keeps a share `f` of what it had;
        // the input comes in a little softer so the sum stays in range.
        let gin = (1.0 - 0.6 * f) * ((1.0 - f) * 25.0).clamp(0.0, 1.0);
        let norm = 1.0 / (0.375 * self.overlap).sqrt().max(0.6);
        let interval = (self.size * self.sr / self.overlap).max(16.0);
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            let (x, y) = (*a, *b);
            if !frozen {
                self.w += 1;
                if self.w >= n {
                    self.w = 0;
                }
                let k = self.w;
                self.bl[k] = soft_limit(self.bl[k] * f + x * gin, 1.2);
                self.br[k] = soft_limit(self.br[k] * f + y * gin, 1.2);
                if self.filled < n {
                    self.filled += 1;
                }
            }
            self.until_next -= 1.0;
            if self.until_next <= 0.0 {
                self.spawn();
                let j = 1.0 + (rand01(&mut self.noise) - 0.5) * self.scatter;
                self.until_next += interval * j;
            }
            let (mut ol, mut or) = (0.0, 0.0);
            for g in self.grains.iter_mut().filter(|g| g.on) {
                let p = g.t / g.len * WIN as f32;
                let i = p as usize;
                let e = if i >= WIN {
                    0.0
                } else {
                    let fr = p - i as f32;
                    self.win[i] + (self.win[i + 1] - self.win[i]) * fr
                };
                ol += Self::read(&self.bl, g.pos) * e * g.gl;
                or += Self::read(&self.br, g.pos) * e * g.gr;
                g.pos += g.rate;
                if g.pos >= n as f64 {
                    g.pos -= n as f64;
                }
                g.t += 1.0;
                if g.t >= g.len {
                    g.on = false;
                }
            }
            *a = ol * norm;
            *b = or * norm;
        }
    }

    fn reset(&mut self) {
        for g in self.grains.iter_mut() {
            g.on = false;
        }
        self.until_next = 0.0;
        self.w = 0;
        self.filled = 0;
    }

    fn clear(&mut self, pos: &mut usize, budget: usize) -> bool {
        clear_some(
            [&mut self.bl[..], &mut self.br[..]].into_iter(),
            pos,
            budget,
        )
    }

    fn tail(&self) -> f32 {
        if self.frozen() {
            return f32::INFINITY;
        }
        let base = self.size * 2.0 + self.scatter * 1.2 + 0.05;
        if self.freeze > 0.01 {
            // Each pass round the buffer keeps `freeze` of the level.
            let passes = (1000f32.ln() / -self.freeze.ln()).min(20.0);
            base + passes * BUFFER_S
        } else {
            base
        }
    }
}

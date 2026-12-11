//! Reverse Swell: two read heads play the last chunk of input backwards,
//! each through a window that can swell slowly and cut off, so every hit
//! comes back as a rising ghost. Repeats feed the reversed sound back; the
//! decay control ages them like old tape (duller, wobbling, dropping out).
//!
//! A: length (80 ms .. 2 s), B: repeats (feedback up to 90 %), C: swell
//! (from smooth reversed audio to rising swells that cut off), D: decay
//! (tape age: dropouts, wow and dullness in the repeats).
use super::{Ctl, Module};
use crate::dsp::Noise;
use crate::engines::dark::params::{reverse_feedback, reverse_len_ms};
use crate::engines::dark::util::{clear_some, rand01, soft_limit, Line, Lp1};

#[derive(Clone, Copy)]
struct Head {
    phase: f32,
    /// The chunk length (samples) this head latched at its last wrap.
    len: f32,
}

pub struct Reverse {
    sr: f32,
    lines: [Line; 2],
    heads: [Head; 2],
    len: f32,
    fb: f32,
    swell: f32,
    age: f32,
    tone: [Lp1; 2],
    out: [f32; 2],
    drop_gain: f32,
    drop_target: f32,
    drop_left: u32,
    wow: f32,
    noise: Noise,
}

impl Reverse {
    pub fn new(sr: f32, seed: u32) -> Self {
        let n = (4.2 * sr) as usize;
        Reverse {
            sr,
            lines: [Line::new(n), Line::new(n)],
            heads: [
                Head {
                    phase: 0.0,
                    len: 0.3 * sr,
                },
                Head {
                    phase: 0.5,
                    len: 0.3 * sr,
                },
            ],
            len: 0.3 * sr,
            fb: 0.0,
            swell: 0.0,
            age: 0.0,
            tone: [Lp1::default(); 2],
            out: [0.0; 2],
            drop_gain: 1.0,
            drop_target: 1.0,
            drop_left: 0,
            wow: 0.0,
            noise: Noise::new(seed ^ 0x2545),
        }
    }

    /// The window of a head at phase `p`: smooth (sums to one over the two
    /// heads) blended with a swell that rises and then cuts off.
    #[inline]
    pub fn window(p: f32, swell: f32) -> f32 {
        let smooth = (std::f32::consts::PI * p).sin().powi(2);
        let cut = if p > 0.88 { (1.0 - p) / 0.12 } else { 1.0 };
        let rise = p * p * cut * 1.9;
        smooth + (rise - smooth) * swell
    }
}

impl Module for Reverse {
    fn set(&mut self, c: &Ctl) {
        self.len = reverse_len_ms(c.a) * 0.001 * self.sr;
        self.fb = reverse_feedback(c.b);
        self.swell = c.c;
        self.age = c.d;
        let cut = 14000.0 * (1500.0f32 / 14000.0).powf(c.d * 0.8 + c.dark * 0.3);
        for t in self.tone.iter_mut() {
            t.set(self.sr, cut);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        let age = self.age;
        let wow_step = std::f32::consts::TAU * 0.6 / sr;
        let wow_depth = age * 0.0025 * sr;
        for i in 0..l.len() {
            // Tape dropouts: now and then the level dips for a moment.
            if self.drop_left == 0 {
                if age > 0.0 && rand01(&mut self.noise) < age * 2.0 / sr {
                    self.drop_target = 1.0 - age * (0.5 + 0.45 * rand01(&mut self.noise));
                    self.drop_left = ((0.03 + 0.17 * rand01(&mut self.noise)) * sr) as u32;
                } else {
                    self.drop_target = 1.0;
                }
            } else {
                self.drop_left -= 1;
            }
            self.drop_gain += (self.drop_target - self.drop_gain) * (200.0 / sr);
            self.wow += wow_step;
            if self.wow > std::f32::consts::TAU {
                self.wow -= std::f32::consts::TAU;
            }
            let wow = wow_depth * (1.0 + self.wow.sin());
            let x = [l[i], r[i]];
            for ch in 0..2 {
                let back = soft_limit(self.tone[ch].tick(self.out[ch]), 1.0);
                self.lines[ch].push(x[ch] + self.fb * back);
            }
            let mut y = [0.0f32; 2];
            for h in self.heads.iter_mut() {
                // Reading backwards: the delay grows by two samples a sample.
                let d = 1.0 + 2.0 * h.phase * h.len + wow;
                let w = Self::window(h.phase, self.swell);
                for (ch, out) in y.iter_mut().enumerate() {
                    *out += self.lines[ch].read(d) * w;
                }
                h.phase += 1.0 / h.len;
                if h.phase >= 1.0 {
                    h.phase -= 1.0;
                    h.len = self.len;
                }
            }
            self.out = y;
            l[i] = y[0] * self.drop_gain;
            r[i] = y[1] * self.drop_gain;
        }
    }

    fn reset(&mut self) {
        self.heads[0] = Head {
            phase: 0.0,
            len: self.len,
        };
        self.heads[1] = Head {
            phase: 0.5,
            len: self.len,
        };
        self.out = [0.0; 2];
        self.drop_gain = 1.0;
        self.drop_left = 0;
        for t in self.tone.iter_mut() {
            t.z = 0.0;
        }
    }

    fn clear(&mut self, pos: &mut usize, budget: usize) -> bool {
        let [a, b] = &mut self.lines;
        clear_some([&mut a.buf[..], &mut b.buf[..]].into_iter(), pos, budget)
    }

    fn tail(&self) -> f32 {
        let chunk = 2.0 * self.len / self.sr;
        if self.fb > 0.01 {
            chunk * (1.0 + 1000f32.ln() / -self.fb.ln())
        } else {
            chunk + 0.05
        }
    }
}

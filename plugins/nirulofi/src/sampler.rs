//! The old sampler: sample and hold at a lower rate (with no, vintage or
//! clean anti-alias filters around it) and truncation to fewer bits
//! without dither, like the early 12-bit and 8-bit drum samplers.
//!
//! None: no filter in or out, so the input aliases and the held steps
//! image (the gritty, metallic kind). Vintage: a gentle 12 dB/oct filter
//! in and out at about half the rate, so some alias gets through and the
//! top is soft. Clean: 24 dB/oct Butterworth in and out at 0.45 of the
//! rate. The quantiser is mid-tread, so silence stays silent.
use crate::dsp::Edge;
use crate::params::*;
use niruaudio::dsp::Shape;

pub struct Sampler {
    sr: f32,
    pre: [Edge; 2],
    post: [Edge; 2],
    phase: f32,
    held: [f32; 2],
    designed: (f32, usize),
    pub rate: f32,
    pub bits: f32,
    aa: usize,
}

impl Sampler {
    pub fn new(sr: f32) -> Self {
        Sampler {
            sr,
            pre: [Edge::default(); 2],
            post: [Edge::default(); 2],
            phase: 0.0,
            held: [0.0; 2],
            designed: (0.0, usize::MAX),
            rate: sr,
            bits: 24.0,
            aa: AA_VINTAGE,
        }
    }

    pub fn reset(&mut self) {
        for e in self.pre.iter_mut().chain(self.post.iter_mut()) {
            e.reset();
        }
        self.phase = 0.0;
        self.held = [0.0; 2];
    }

    /// `rate` in Hz (the host rate or above: no hold), `bits` (24: off).
    pub fn set(&mut self, rate: f32, bits: f32, aa: usize) {
        self.rate = rate.clamp(200.0, self.sr * 2.0);
        self.bits = bits.clamp(1.0, 24.0);
        self.aa = aa;
        let holding = self.rate < self.sr * 0.98;
        let key = (if holding { self.rate } else { 0.0 }, aa);
        if key == self.designed {
            return;
        }
        // Redesign only when the rate moved more than a hair.
        if key.1 == self.designed.1 && (key.0 - self.designed.0).abs() < self.designed.0 * 0.002 {
            return;
        }
        self.designed = key;
        let (stages, fin, fout) = match (holding, aa) {
            (false, _) | (_, AA_NONE) => (0, 0.0, 0.0),
            (_, AA_VINTAGE) => (1, self.rate * 0.5, self.rate * 0.42),
            _ => (2, self.rate * 0.45, self.rate * 0.45),
        };
        for c in 0..2 {
            self.pre[c].design(Shape::LowPass, self.sr, fin.min(self.sr * 0.45), stages);
            self.post[c].design(Shape::LowPass, self.sr, fout.min(self.sr * 0.45), stages);
        }
    }

    pub fn active(&self) -> bool {
        self.rate < self.sr * 0.98 || self.bits < 23.9
    }

    #[inline]
    fn quantise(x: f32, bits: f32) -> f32 {
        if bits >= 23.9 {
            return x;
        }
        // Old converters clip at full scale.
        let x = x.clamp(-1.0, 1.0);
        let steps = (bits - 1.0).exp2();
        (x * steps).round() / steps
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !self.active() {
            return;
        }
        let hold = self.rate < self.sr * 0.98;
        let step = self.rate / self.sr;
        let bits = self.bits;
        for i in 0..l.len() {
            let mut x = [l[i], r[i]];
            for (c, v) in x.iter_mut().enumerate() {
                *v = self.pre[c].tick(*v);
            }
            if hold {
                self.phase += step;
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                    self.held = [Self::quantise(x[0], bits), Self::quantise(x[1], bits)];
                }
            } else {
                self.held = [Self::quantise(x[0], bits), Self::quantise(x[1], bits)];
            }
            l[i] = self.post[0].tick(self.held[0]);
            r[i] = self.post[1].tick(self.held[1]);
        }
    }
}

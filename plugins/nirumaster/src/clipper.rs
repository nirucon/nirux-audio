//! The clipper before the limiter (0.16): it shaves the sharpest peaks
//! (snare and kick transients) so the limiter has less to do and pumps
//! less. Clip sets how much of the work it takes: at 100 % it clips at
//! the ceiling and the limiter only catches what lies between the
//! samples; at 50 % it clips 3 dB above the ceiling; at 0 it is off.
//!
//! It runs at twice the sample rate with the kit's oversampler (less
//! aliasing from the clipped tops) and a soft knee from 1.9 dB below its
//! level. Like the saturation, its oversampler's few samples of group
//! delay are always reported, with a plain delay standing in while it is
//! off: a project that never uses it sounds as before, OS_DELAY samples
//! later (which hosts compensate).
use crate::filters::{Fade, Smooth};
use crate::params::*;
use crate::saturation::OS_DELAY;
use niruaudio::dsp::oversample::Oversampler;

/// How far above the ceiling the clipper sits at the smallest Clip (dB).
const RANGE_DB: f32 = 6.0;
/// The knee starts at this fraction of the clip level.
const KNEE: f32 = 0.8;

#[inline]
fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Linear to `KNEE * t`, then bending smoothly (first derivative
/// continuous) to `t`, never above it.
#[inline]
pub fn clip(x: f32, t: f32) -> f32 {
    let k = KNEE * t;
    let a = x.abs();
    if a <= k {
        return x;
    }
    let room = t - k;
    let y = k + room * soft((a - k) / room).min(1.0);
    y.min(t).copysign(x)
}

pub struct Clipper {
    os: [Oversampler; 2],
    delay: [[f32; OS_DELAY]; 2],
    dpos: usize,
    on: Fade,
    level: Smooth,
    level_t: f32,
    on_t: f32,
}

impl Clipper {
    pub fn new(sr: f32) -> Self {
        let mut os = Oversampler::new();
        os.set_factor(2);
        Clipper {
            os: [os, os],
            delay: [[0.0; OS_DELAY]; 2],
            dpos: 0,
            on: Fade::new(0.0, sr, 20.0),
            level: Smooth::new(1.0, 1.0 - (-1.0 / (0.02 * sr)).exp()),
            level_t: 1.0,
            on_t: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.delay = [[0.0; OS_DELAY]; 2];
        for o in self.os.iter_mut() {
            o.reset();
        }
    }

    pub fn update(&mut self, v: &[f32]) {
        let a = (v[LIM_CLIP] * 0.01).clamp(0.0, 1.0);
        self.on_t = if a > 0.0 { 1.0 } else { 0.0 };
        if a > 0.0 {
            self.level_t = niruaudio::dsp::db_to_gain(RANGE_DB * (1.0 - a));
        }
    }

    pub fn jump(&mut self, v: &[f32]) {
        self.update(v);
        self.level.v = self.level_t;
        self.on.set(self.on_t);
    }

    /// One stereo sample; `ceiling` is the limiter's (linear).
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32, ceiling: f32) -> (f32, f32) {
        let p = self.dpos;
        let dl = self.delay[0][p];
        let dr = self.delay[1][p];
        self.delay[0][p] = l;
        self.delay[1][p] = r;
        self.dpos = (p + 1) % OS_DELAY;
        let was_off = self.on.v == 0.0;
        let w = self.on.next(self.on_t);
        if w == 0.0 {
            return (dl, dr);
        }
        if was_off {
            for o in self.os.iter_mut() {
                o.reset();
            }
        }
        let t = ceiling * self.level.next(self.level_t);
        let a = self.os[0].process(l, |s| clip(s, t));
        let b = self.os[1].process(r, |s| clip(s, t));
        (dl + (a - dl) * w, dr + (b - dr) * w)
    }
}

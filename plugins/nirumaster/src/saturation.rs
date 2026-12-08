//! Section 4, saturation: Tape (soft, symmetric, odd harmonics, highs
//! saturate a little earlier) or Tube (asymmetric, adds even harmonics),
//! run at twice the sample rate with the kit's oversampler. Drive pushes
//! up to 15 dB into the curve and takes the same back out, so quiet
//! material keeps its level; Auto gain also makes up the level the curve
//! takes off loud material (measured, slow).
//!
//! The oversampler's group delay is about four samples; the plugin
//! always reports it, and a plain four sample delay stands in for the
//! stage while it is off, so switching it costs nothing in alignment.
use crate::filters::{coef, Coefs, Fade, Section, Smooth};
use crate::params::*;
use niruaudio::dsp::oversample::Oversampler;

pub const OS_DELAY: usize = 4;
const MAX_DRIVE_DB: f32 = 15.0;

/// A rational tanh (from NIRUVOC's chain.rs), exact enough and cheap.
#[inline]
fn soft_tanh(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

#[inline]
fn shape(flavour: usize, x: f32, bias: f32) -> f32 {
    if flavour == 0 {
        // Tape: a gentle knee that tightens with level.
        soft_tanh(x)
    } else {
        // Tube: an offset curve (the offset is taken back out), so the
        // positive half rounds off sooner than the negative.
        soft_tanh(x + bias) - soft_tanh(bias)
    }
}

pub struct Saturation {
    os: [Oversampler; 2],
    delay: [[f32; OS_DELAY]; 2],
    dpos: usize,
    /// Tape's emphasis: highs are lifted into the curve and taken down after.
    pre: [Section; 2],
    de: [Section; 2],
    dc: [Section; 2],
    pub on: Fade,
    flavour: usize,
    drive: Smooth,
    drive_t: f32,
    auto: bool,
    pre_ms: f32,
    post_ms: f32,
    avg_a: f32,
    makeup: Smooth,
}

impl Saturation {
    pub fn new(sr: f32) -> Self {
        let mut os = Oversampler::new();
        os.set_factor(2);
        let g = 1.0 - (-1.0 / (0.02 * sr)).exp();
        Saturation {
            os: [os; 2],
            delay: [[0.0; OS_DELAY]; 2],
            dpos: 0,
            pre: [Section::new(Coefs::high_shelf(sr, 6000.0, 0.6, 3.0)); 2],
            de: [Section::new(Coefs::high_shelf(sr, 6000.0, 0.6, -3.0)); 2],
            dc: [Section::new(Coefs::high_pass1(sr, 8.0)); 2],
            on: Fade::new(0.0, sr, 20.0),
            flavour: 0,
            drive: Smooth::new(1.0, g),
            drive_t: 1.0,
            auto: true,
            pre_ms: 1e-6,
            post_ms: 1e-6,
            avg_a: coef(sr, 400.0),
            makeup: Smooth::new(1.0, 1.0 - (-1.0 / (0.2 * sr)).exp()),
        }
    }

    pub fn reset(&mut self) {
        self.delay = [[0.0; OS_DELAY]; 2];
        self.reset_wet();
    }

    /// Clear the saturated path only. Switching the section on must not
    /// clear the dry delay too: that dropped OS_DELAY samples (a click).
    fn reset_wet(&mut self) {
        for c in 0..2 {
            self.os[c].reset();
            self.pre[c].reset();
            self.de[c].reset();
            self.dc[c].reset();
        }
        self.pre_ms = 1e-6;
        self.post_ms = 1e-6;
        self.makeup.v = 1.0;
    }

    pub fn update(&mut self, v: &[f32]) {
        self.flavour = (v[SAT_FLAVOUR].round() as usize).min(1);
        self.drive_t = niruaudio::dsp::db_to_gain(v[SAT_DRIVE] * 0.01 * MAX_DRIVE_DB);
        self.auto = v[SAT_AUTO] >= 0.5;
    }

    pub fn jump(&mut self, v: &[f32]) {
        self.update(v);
        self.drive.v = self.drive_t;
        let on = if v[SAT_ON] >= 0.5 { 1.0 } else { 0.0 };
        self.on.set(on);
    }

    #[inline]
    pub fn tick(&mut self, on: bool, l: f32, r: f32) -> (f32, f32) {
        // The dry path: a plain delay of the oversampler's latency.
        let p = self.dpos;
        let dl = self.delay[0][p];
        let dr = self.delay[1][p];
        self.delay[0][p] = l;
        self.delay[1][p] = r;
        self.dpos = (p + 1) % OS_DELAY;
        let was_off = self.on.v == 0.0;
        let w = self.on.next(if on { 1.0 } else { 0.0 });
        if w == 0.0 {
            return (dl, dr);
        }
        if was_off {
            self.reset_wet();
        }
        let drive = self.drive.next(self.drive_t);
        let inv = 1.0 / drive;
        let bias = 0.12 + 0.1 * (drive - 1.0) / 4.6;
        let flavour = self.flavour;
        let mut out = [0.0f32; 2];
        for (c, x) in [l, r].into_iter().enumerate() {
            let x = if flavour == 0 {
                self.pre[c].tick(x as f64) as f32
            } else {
                x
            };
            let y = self.os[c].process(x, |s| shape(flavour, s * drive, bias) * inv);
            let y = if flavour == 0 {
                self.de[c].tick(y as f64)
            } else {
                self.dc[c].tick(y as f64)
            };
            out[c] = y as f32;
        }
        // Auto gain: bring the level back to what went in.
        let mk = if self.auto {
            self.pre_ms += self.avg_a * ((dl * dl + dr * dr) - self.pre_ms);
            self.post_ms += self.avg_a * ((out[0] * out[0] + out[1] * out[1]) - self.post_ms);
            let t = if self.pre_ms > 1e-9 && self.post_ms > 1e-12 {
                (self.pre_ms / self.post_ms).sqrt().clamp(0.7, 2.0)
            } else {
                self.makeup.v
            };
            self.makeup.next(t)
        } else {
            self.makeup.next(1.0)
        };
        let (a, b) = (out[0] * mk, out[1] * mk);
        (dl + (a - dl) * w, dr + (b - dr) * w)
    }
}

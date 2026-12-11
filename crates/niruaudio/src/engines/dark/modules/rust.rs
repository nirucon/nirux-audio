//! Rust: a fuzz at twice the sample rate, a starved, broken transistor
//! (bias shift, sputtering gate, sagging supply), then sample-rate and
//! bit-depth reduction, which alias and step on purpose.
//!
//! A: fuzz (0 .. 40 dB of drive), B: starve (the dying transistor),
//! C: bits (Off, then 16 down to 2 bits), D: rate (Off, then 20 kHz down to
//! 400 Hz, held samples with no anti-alias filter).
use super::{Ctl, Module};
use crate::dsp::oversample::Oversampler;
use crate::dsp::{db_to_gain, Noise};
use crate::engines::dark::params::{rust_bits, rust_fuzz_db, rust_rate_hz};
use crate::engines::dark::util::{rand01, tanh_fast, Env, Lp1};

struct Side {
    os: Oversampler,
    env: Env,
    gate: f32,
    tone: Lp1,
    dc: Lp1,
    hold: f32,
    phase: f32,
    misfire: f32,
}

pub struct Rust {
    sr: f32,
    side: [Side; 2],
    noise: Noise,
    gain: f32,
    fuzz_mix: f32,
    bias: f32,
    starve: f32,
    step: Option<f32>,
    rate: Option<f32>,
    gate_k: f32,
}

impl Rust {
    pub fn new(sr: f32, seed: u32) -> Self {
        let side = || {
            let mut os = Oversampler::new();
            os.set_factor(2);
            let mut dc = Lp1::default();
            dc.set(sr, 12.0);
            Side {
                os,
                env: Env::new(sr, 1.0, 40.0),
                gate: 1.0,
                tone: Lp1::default(),
                dc,
                hold: 0.0,
                phase: 1.0,
                misfire: 1.0,
            }
        };
        Rust {
            sr,
            side: [side(), side()],
            noise: Noise::new(seed ^ 0x7777),
            gain: 1.0,
            fuzz_mix: 0.0,
            bias: 0.0,
            starve: 0.0,
            step: None,
            rate: None,
            gate_k: crate::dsp::time_coef(sr, 2.0),
        }
    }

    /// The quantiser step for a bit depth: levels at multiples of it
    /// (mid-tread, so silence stays silent).
    pub fn step_for(bits: f32) -> f32 {
        2.0 * 2f32.powf(-bits)
    }
}

impl Module for Rust {
    fn set(&mut self, c: &Ctl) {
        self.gain = db_to_gain(rust_fuzz_db(c.a) + 6.0 * c.dark * c.a);
        self.fuzz_mix = (c.a * 12.0).min(1.0);
        self.starve = c.b;
        self.bias = 0.45 * c.b;
        self.step = rust_bits(c.c).map(Self::step_for);
        self.rate = rust_rate_hz(c.d).map(|f| (f / self.sr).min(1.0));
        let tone = 9000.0 * (1.0 - 0.55 * c.dark) * (1.0 - 0.35 * c.b);
        for s in self.side.iter_mut() {
            s.tone.set(self.sr, tone);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let g = self.gain;
        let bias = self.bias;
        let tb = tanh_fast(bias);
        // Loud fuzz comes back near the input's level.
        let comp = 1.0 / g.sqrt();
        let fm = self.fuzz_mix;
        let starve = self.starve;
        let th = starve * 0.06;
        let gk = self.gate_k;
        for (ch, buf) in [l, r].into_iter().enumerate() {
            for x in buf.iter_mut() {
                let s = &mut self.side[ch];
                let dry = *x;
                let mut y = dry;
                if fm > 0.0 || starve > 0.0 {
                    let e = s.env.tick(dry);
                    // A starved supply sags under load.
                    let sag = 1.0 / (1.0 + starve * e * 6.0);
                    let gg = g * sag;
                    let f = s.os.process(dry, |v| tanh_fast(v * gg + bias) - tb);
                    let f = s.tone.tick(s.dc.hp(f)) * comp;
                    y = dry + (f - dry) * fm.max(starve.min(1.0) * 0.8);
                    if starve > 0.0 {
                        // The gate sputters open and shut around a threshold,
                        // and now and then the transistor misfires.
                        let open = if e > th * 1.3 {
                            1.0
                        } else if e < th {
                            0.0
                        } else {
                            s.gate
                        };
                        s.gate += gk * (open - s.gate);
                        if rand01(&mut self.noise) < starve * starve * 0.0008 {
                            s.misfire = 0.0;
                        }
                        s.misfire += 0.004 * (1.0 - s.misfire);
                        y *= s.gate * s.misfire;
                    }
                }
                if let Some(rate) = self.rate {
                    s.phase += rate;
                    if s.phase >= 1.0 {
                        s.phase -= 1.0;
                        s.hold = y;
                    }
                    y = s.hold;
                }
                if let Some(step) = self.step {
                    y = (y / step).round() * step;
                }
                *x = y;
            }
        }
    }

    fn reset(&mut self) {
        for s in self.side.iter_mut() {
            s.os.reset();
            s.env.v = 0.0;
            s.gate = 1.0;
            s.tone.z = 0.0;
            s.dc.z = 0.0;
            s.hold = 0.0;
            s.phase = 1.0;
            s.misfire = 1.0;
        }
    }
}

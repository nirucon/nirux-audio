//! Ritual Voice: four formant band-passes (bass voice tables for U, O, A,
//! E and I) that morph between vowels, moved by a slow LFO and by the
//! input's loudness, so drums, drones and noise chant.
//!
//! A: vowel (U, O, A, E, I), B: rate (LFO 0.02 .. 6 Hz), C: depth (how far
//! the LFO and the loudness move the vowel), D: throat (a bigger, lower,
//! narrower and hoarser throat).
use super::{Ctl, Module};
use crate::engines::dark::params::{sync_note, voice_rate_hz};
use crate::engines::dark::util::{tanh_fast, Env, Svf};

/// (frequency Hz, bandwidth Hz, gain dB) of four formants per vowel.
pub const FORMANTS: [[(f32, f32, f32); 4]; 5] = [
    // U
    [
        (350.0, 40.0, 0.0),
        (600.0, 80.0, -20.0),
        (2400.0, 100.0, -32.0),
        (2675.0, 120.0, -28.0),
    ],
    // O
    [
        (400.0, 40.0, 0.0),
        (750.0, 80.0, -11.0),
        (2400.0, 100.0, -21.0),
        (2600.0, 120.0, -20.0),
    ],
    // A
    [
        (600.0, 60.0, 0.0),
        (1040.0, 70.0, -7.0),
        (2250.0, 110.0, -9.0),
        (2450.0, 120.0, -9.0),
    ],
    // E
    [
        (400.0, 40.0, 0.0),
        (1620.0, 80.0, -12.0),
        (2400.0, 100.0, -9.0),
        (2800.0, 120.0, -12.0),
    ],
    // I
    [
        (250.0, 60.0, 0.0),
        (1750.0, 90.0, -30.0),
        (2600.0, 100.0, -16.0),
        (3050.0, 120.0, -22.0),
    ],
];

/// Formant `k` at vowel position `v` (0 = U .. 4 = I).
pub fn formant(v: f32, k: usize) -> (f32, f32, f32) {
    let v = v.clamp(0.0, 4.0);
    let i = (v as usize).min(3);
    let t = v - i as f32;
    let (f0, b0, g0) = FORMANTS[i][k];
    let (f1, b1, g1) = FORMANTS[i + 1][k];
    (
        (f0.ln() + (f1.ln() - f0.ln()) * t).exp(),
        b0 + (b1 - b0) * t,
        g0 + (g1 - g0) * t,
    )
}

/// Filters are redesigned every this many samples.
const STEP: usize = 8;

pub struct Voice {
    sr: f32,
    f: [[Svf; 4]; 2],
    /// The chest: the lows under the formants, so drums keep their body.
    chest: [Svf; 2],
    gains: [[f32; 4]; 2],
    env: Env,
    phase: f32,
    vowel: f32,
    rate: f32,
    depth: f32,
    throat: f32,
    dark: f32,
    count: usize,
}

impl Voice {
    pub fn new(sr: f32) -> Self {
        Voice {
            sr,
            f: [[Svf::default(); 4]; 2],
            chest: [Svf::default(); 2],
            gains: [[0.0; 4]; 2],
            env: Env::new(sr, 15.0, 250.0),
            phase: 0.0,
            vowel: 2.0,
            rate: 0.2,
            depth: 0.0,
            throat: 0.0,
            dark: 0.0,
            count: 0,
        }
    }

    fn design(&mut self) {
        let e = (self.env.v * 4.0).min(1.0);
        let scale = 1.0 - 0.22 * self.throat - 0.1 * self.dark;
        let qmul = 1.0 + 1.5 * self.throat;
        for c in self.chest.iter_mut() {
            c.set(self.sr, 190.0 * scale, 0.7);
        }
        for ch in 0..2 {
            let ph = self.phase + ch as f32 * 0.12;
            let lfo = (std::f32::consts::TAU * ph).sin();
            let v = self.vowel + self.depth * (2.0 * lfo + 1.2 * e);
            for k in 0..4 {
                let (f, bw, g) = formant(v, k);
                let f = f * scale;
                self.f[ch][k].set(self.sr, f, (f / bw * 0.5 * qmul).clamp(0.7, 40.0));
                self.gains[ch][k] = crate::dsp::db_to_gain(g);
            }
        }
    }
}

impl Module for Voice {
    fn set(&mut self, c: &Ctl) {
        self.vowel = c.a * 4.0;
        self.rate = match c.tempo {
            Some(t) => {
                let (rate, fix) = t.lfo(sync_note(c.b).1, self.phase, c.len, self.sr);
                self.phase = (self.phase + fix).rem_euclid(1.0);
                rate
            }
            None => voice_rate_hz(c.b),
        };
        self.depth = c.c;
        self.throat = c.d;
        self.dark = c.dark;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let drive = 1.0 + 3.0 * self.throat;
        let makeup = 2.6 / drive.sqrt() * (1.0 + 0.5 * self.throat);
        let step = self.rate / self.sr;
        let chest = (0.75 + 0.35 * self.throat) / drive.sqrt();
        for i in 0..l.len() {
            if self.count == 0 {
                self.design();
                self.count = STEP;
            }
            self.count -= 1;
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            self.env.tick(0.5 * (l[i] + r[i]));
            for ch in 0..2 {
                let x = if ch == 0 { l[i] } else { r[i] };
                let x = if self.throat > 0.0 {
                    tanh_fast(x * drive)
                } else {
                    x
                };
                let mut y = 0.0;
                for k in 0..4 {
                    y += self.f[ch][k].bp(x) * self.gains[ch][k];
                }
                let y = y * makeup + self.chest[ch].lp(x) * chest;
                if ch == 0 {
                    l[i] = y;
                } else {
                    r[i] = y;
                }
            }
        }
    }

    fn reset(&mut self) {
        for side in self.f.iter_mut() {
            for f in side.iter_mut() {
                f.reset();
            }
        }
        for c in self.chest.iter_mut() {
            c.reset();
        }
        self.env.v = 0.0;
        self.count = 0;
    }
}

//! The ERA engine: the machine the ROM plays on. Each era sets the rate
//! the voices run at (their pitch-shifted ROM is read at that rate, with
//! that machine's interpolation and sample words), the DAC that brings it
//! out (a zero-order hold and its reconstruction filter), the noise floor
//! and how hard the output stage is hit.
//!
//! | Era | Voice rate | ROM words | Interpolation | DAC filter | Noise |
//! | --- | --- | --- | --- | --- | --- |
//! | HOME KEYBOARD 85 | 22.05 kHz | 8 bit, companded | none (drop sample) | 6.5 kHz, soft | -58 dB |
//! | ROMPLER 91 | 32 kHz | 12 bit | linear | 11 kHz | -70 dB |
//! | GM MODULE 95 | 32 kHz | 16 bit | 4 point | 13.5 kHz, steep | -84 dB |
//! | CLEAN | the host's | float | 4 point | none | none |
use crate::params::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EraSpec {
    pub rate: f32,
    /// ROM word bits (0: float).
    pub bits: u32,
    /// The 8-bit keyboards' companding (finer steps near zero).
    pub companded: bool,
    /// 0 drop sample, 1 linear, 3 four point.
    pub interp: u8,
    /// DAC reconstruction low-pass (Hz, 0: none) and its poles (2 or 4).
    pub dac_hz: f32,
    pub dac_poles: u8,
    /// Noise floor (dBFS) at Era Noise 50 %.
    pub noise_db: f32,
    /// Output stage drive at Era Output 50 %.
    pub drive: f32,
}

pub const SPECS: [EraSpec; 4] = [
    EraSpec {
        rate: 22050.0,
        bits: 8,
        companded: true,
        interp: 0,
        dac_hz: 6500.0,
        dac_poles: 2,
        noise_db: -58.0,
        drive: 0.55,
    },
    EraSpec {
        rate: 32000.0,
        bits: 12,
        companded: false,
        interp: 1,
        dac_hz: 11000.0,
        dac_poles: 2,
        noise_db: -70.0,
        drive: 0.35,
    },
    EraSpec {
        rate: 32000.0,
        bits: 16,
        companded: false,
        interp: 3,
        dac_hz: 13500.0,
        dac_poles: 4,
        noise_db: -84.0,
        drive: 0.2,
    },
    EraSpec {
        rate: 0.0,
        bits: 0,
        companded: false,
        interp: 3,
        dac_hz: 0.0,
        dac_poles: 0,
        noise_db: -200.0,
        drive: 0.0,
    },
];

/// The era a part plays in: its own, else the instance's.
pub fn part_era(values: &[f32], p: usize) -> usize {
    let own = values[pp(p, P_ERA)] as usize;
    if own == 0 {
        (values[ERA] as usize).min(ERA_CLEAN)
    } else {
        (own - 1).min(ERA_CLEAN)
    }
}

/// Quantise a ROM word to the era's bits (`bits` 0: as it is).
#[inline]
pub fn word(s: i16, bits: u32, companded: bool) -> f32 {
    const K: f32 = 1.0 / 32768.0;
    if bits == 0 || bits >= 16 {
        return s as f32 * K;
    }
    if companded {
        // Square-law companding: 8 bits with finer steps for quiet
        // sounds, as the cheap keyboards' DACs had.
        let x = s as f32 * K;
        let m = x.abs().sqrt();
        let steps = ((1u32 << (bits - 1)) - 1) as f32;
        let q = (m * steps).round() / steps;
        return (q * q).copysign(x);
    }
    let shift = 16 - bits;
    (((s as i32) >> shift) << shift) as f32 * K
}

/// A 2-pole low-pass (RBJ), for the DAC.
#[derive(Clone, Copy, Default)]
pub struct Lp2 {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl Lp2 {
    pub fn design(&mut self, sr: f32, hz: f32, q: f32) {
        let w = 2.0 * std::f32::consts::PI * (hz / sr).min(0.49);
        let (s, c) = w.sin_cos();
        let a = s / (2.0 * q);
        let a0 = 1.0 + a;
        self.b0 = (1.0 - c) * 0.5 / a0;
        self.b1 = (1.0 - c) / a0;
        self.b2 = self.b0;
        self.a1 = -2.0 * c / a0;
        self.a2 = (1.0 - a) / a0;
    }
    #[inline]
    pub fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let y = self.b0 * x + self.z1[ch];
        self.z1[ch] = self.b1 * x - self.a1 * y + self.z2[ch];
        self.z2[ch] = self.b2 * x - self.a2 * y;
        y
    }
    pub fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }
}

/// The DAC and output stage of one part: holds the voices' samples (at
/// the era rate) for the host's samples, filters, adds the floor noise
/// while the part sounds, and drives the output op-amp.
pub struct Stage {
    pub era: usize,
    sr: f32,
    lp: [Lp2; 2],
    poles: u8,
    noise: f32,
    drive: f32,
    rng: u32,
    /// Follows the part's level: the floor noise is there only while it
    /// plays (a machine that is off makes no hiss).
    env: f32,
    env_fall: f32,
}

impl Stage {
    pub fn new(sr: f32) -> Stage {
        Stage {
            era: usize::MAX,
            sr,
            lp: [Lp2::default(); 2],
            poles: 0,
            noise: 0.0,
            drive: 0.0,
            rng: 0x2545_f491,
            env: 0.0,
            env_fall: (-1.0 / (0.35 * sr)).exp(),
        }
    }

    /// The voice rate of `era` at host rate `sr`.
    pub fn rate_of(era: usize, sr: f32) -> f32 {
        let r = SPECS[era.min(ERA_CLEAN)].rate;
        if r <= 0.0 {
            sr
        } else {
            r.min(sr)
        }
    }

    /// Settings for this block: the era and the Era Noise / Era Output
    /// knobs (0..1), Age raising the noise.
    pub fn set(&mut self, era: usize, noise: f32, drive: f32, age: f32) {
        let spec = SPECS[era.min(ERA_CLEAN)];
        if era != self.era {
            self.era = era;
            self.poles = spec.dac_poles;
            if spec.dac_hz > 0.0 {
                let hz = spec.dac_hz.min(self.sr * 0.45);
                if spec.dac_poles >= 4 {
                    self.lp[0].design(self.sr, hz, 0.54);
                    self.lp[1].design(self.sr, hz, 1.31);
                } else {
                    self.lp[0].design(self.sr, hz, 0.62);
                }
            }
            self.lp[0].reset();
            self.lp[1].reset();
        }
        let age_db = 10.0 * (age - 0.25);
        self.noise = if spec.noise_db < -150.0 || noise <= 0.0 {
            0.0
        } else {
            10f32.powf((spec.noise_db + age_db) / 20.0) * noise * 2.0
        };
        self.drive = spec.drive * drive * 2.0;
    }

    #[inline]
    fn white(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// Expand `m` voice samples (`el`, `er`, at the era rate) to the
    /// host's `l`, `r`: `steps[i]` says whether host sample `i` takes the
    /// next era sample. Adds into `l`, `r`.
    pub fn expand(&mut self, el: &[f32], er: &[f32], steps: &[bool], l: &mut [f32], r: &mut [f32]) {
        let mut at = 0usize;
        let mut hold = (0.0f32, 0.0f32);
        let n = l.len().min(r.len()).min(steps.len());
        let clean = self.poles == 0;
        let drive = self.drive;
        let dn = 1.0 / (1.0 + drive);
        for i in 0..n {
            if steps[i] {
                if at < el.len() {
                    hold = (el[at], er[at]);
                }
                at += 1;
            }
            let (mut a, mut b) = hold;
            if !clean {
                a = self.lp[0].tick(0, a);
                b = self.lp[0].tick(1, b);
                if self.poles >= 4 {
                    a = self.lp[1].tick(0, a);
                    b = self.lp[1].tick(1, b);
                }
            }
            let lvl = a.abs().max(b.abs());
            self.env = if lvl > self.env {
                lvl
            } else {
                self.env * self.env_fall
            };
            if self.noise > 0.0 {
                let g = self.noise * (self.env * 8.0).min(1.0);
                let nz = self.white() * g;
                a += nz;
                b += nz * 0.7 + self.white() * g * 0.3;
            }
            if drive > 0.0 {
                // A cheap op-amp: soft, a little asymmetric.
                a = (a * (1.0 + drive) + 0.05 * drive * a * a).tanh() * dn * (1.0 + 0.25 * drive);
                b = (b * (1.0 + drive) + 0.05 * drive * b * b).tanh() * dn * (1.0 + 0.25 * drive);
            }
            l[i] += a;
            r[i] += b;
        }
    }

    pub fn reset(&mut self) {
        self.lp[0].reset();
        self.lp[1].reset();
        self.env = 0.0;
    }

    /// Whether the stage still rings (its filter).
    pub fn quiet(&self) -> bool {
        self.env < 1e-6
    }
}

/// Which host samples of a block take a new era sample: a phase that
/// steps by `ratio` (era rate / host rate, at most 1). Returns how many
/// era samples the block needs.
pub fn plan(phase: &mut f64, ratio: f64, steps: &mut [bool]) -> usize {
    let mut m = 0;
    for s in steps.iter_mut() {
        *phase += ratio;
        if *phase >= 1.0 {
            *phase -= 1.0;
            *s = true;
            m += 1;
        } else {
            *s = false;
        }
    }
    m
}

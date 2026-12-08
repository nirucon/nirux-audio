//! Mains hum: two banks of narrow notches (50 Hz and 60 Hz, each with up
//! to 12 harmonics), faded in and out per harmonic so a change never
//! clicks, and a detector that listens for which mains is there.
use crate::params::MAX_HARMONICS;
use niruaudio::dsp::Ramp;

const BASES: [f32; 2] = [50.0, 60.0];
/// The width of a notch in Hz: mains drifts by a fraction of a hertz,
/// and the harmonics by that times their number.
fn width_hz(harmonic: usize) -> f64 {
    3.0 + 0.5 * harmonic as f64
}

/// A true notch (zeros on the unit circle, poles just inside), in f64:
/// the poles sit very close to the circle. Away from the notch it passes
/// the signal with next to no change in level or phase.
#[derive(Clone, Copy, Debug, Default)]
struct Notch {
    b1: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Notch {
    fn new(sr: f64, f0: f64, bw: f64) -> Self {
        let c = (std::f64::consts::TAU * f0 / sr).cos();
        let r = 1.0 - std::f64::consts::PI * bw / sr;
        // (1 + allpass) / 2: exactly unity at DC and Nyquist, and the
        // zeros scaled by (1 + r^2) / 2.
        Notch {
            b1: -2.0 * c,
            a1: -(1.0 + r * r) * c,
            a2: r * r,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        // Transposed direct form II with b0 = b2 = g.
        let x = x as f64;
        let g = 0.5 * (1.0 + self.a2);
        let y = g * x + self.z1;
        self.z1 = g * self.b1 * x - self.a1 * y + self.z2;
        self.z2 = g * x - self.a2 * y;
        y as f32
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

pub struct Hum {
    /// [bank][channel][harmonic].
    notch: [[[Notch; MAX_HARMONICS]; 2]; 2],
    wet: [[Ramp; MAX_HARMONICS]; 2],
    usable: [usize; 2],
    pub detector: Detector,
}

impl Hum {
    pub fn new(sr: f32) -> Self {
        let mut notch = [[[Notch::default(); MAX_HARMONICS]; 2]; 2];
        let mut usable = [0; 2];
        for (b, bank) in notch.iter_mut().enumerate() {
            for ch in bank.iter_mut() {
                for (h, f) in ch.iter_mut().enumerate() {
                    let hz = BASES[b] * (h + 1) as f32;
                    if hz < 0.45 * sr {
                        *f = Notch::new(sr as f64, hz as f64, width_hz(h + 1));
                        usable[b] = h + 1;
                    }
                }
            }
        }
        let ramp = || {
            let mut r = Ramp::new(0.0);
            r.set_len((0.05 * sr) as u32);
            r
        };
        Hum {
            notch,
            wet: [
                std::array::from_fn(|_| ramp()),
                std::array::from_fn(|_| ramp()),
            ],
            usable,
            detector: Detector::new(sr),
        }
    }

    pub fn reset(&mut self) {
        for bank in self.notch.iter_mut() {
            for ch in bank.iter_mut() {
                for f in ch.iter_mut() {
                    f.reset();
                }
            }
        }
        for bank in self.wet.iter_mut() {
            for r in bank.iter_mut() {
                r.reset(0.0);
            }
        }
        self.detector.reset();
    }

    /// `bank`: 0 for 50 Hz, 1 for 60 Hz, None for no hum filter.
    pub fn set(&mut self, bank: Option<usize>, harmonics: usize) {
        for (b, ramps) in self.wet.iter_mut().enumerate() {
            for (h, r) in ramps.iter_mut().enumerate() {
                let on = bank == Some(b) && h < harmonics.min(self.usable[b]);
                r.set(if on { 1.0 } else { 0.0 });
            }
        }
    }

    pub fn idle(&self) -> bool {
        self.wet
            .iter()
            .all(|b| b.iter().all(|r| r.value() == 0.0 && !r.is_moving()))
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut x = [l, r];
        for b in 0..2 {
            for h in 0..MAX_HARMONICS {
                let ramp = &mut self.wet[b][h];
                if ramp.value() == 0.0 && !ramp.is_moving() {
                    continue;
                }
                let w = ramp.next();
                for (c, v) in x.iter_mut().enumerate() {
                    let y = self.notch[b][c][h].tick(*v);
                    *v += w * (y - *v);
                }
            }
        }
        (x[0], x[1])
    }
}

/// Listens to one second at a time for 50 Hz or 60 Hz and their first
/// harmonics, against the spectrum 5 Hz either side. The answer changes
/// only after two seconds that agree.
pub struct Detector {
    len: usize,
    n: usize,
    /// Goertzel states: [base][harmonic][centre, below, above].
    coef: [[[f64; 3]; 4]; 2],
    s: [[[(f64, f64); 3]; 4]; 2],
    candidate: Option<usize>,
    pub found: Option<usize>,
}

impl Detector {
    pub fn new(sr: f32) -> Self {
        let mut coef = [[[0.0; 3]; 4]; 2];
        for (b, base) in coef.iter_mut().enumerate() {
            for (h, harm) in base.iter_mut().enumerate() {
                let f = BASES[b] * (h + 1) as f32;
                for (k, off) in [0.0f32, -5.0, 5.0].iter().enumerate() {
                    let w = std::f64::consts::TAU * (f + off) as f64 / sr as f64;
                    harm[k] = 2.0 * w.cos();
                }
            }
        }
        Detector {
            len: sr as usize,
            n: 0,
            coef,
            s: [[[(0.0, 0.0); 3]; 4]; 2],
            candidate: None,
            found: None,
        }
    }

    pub fn reset(&mut self) {
        self.n = 0;
        self.s = [[[(0.0, 0.0); 3]; 4]; 2];
        self.candidate = None;
        self.found = None;
    }

    #[inline]
    pub fn tick(&mut self, x: f32) {
        let x = x as f64;
        for b in 0..2 {
            for h in 0..4 {
                for k in 0..3 {
                    let (s1, s2) = self.s[b][h][k];
                    let s0 = x + self.coef[b][h][k] * s1 - s2;
                    self.s[b][h][k] = (s0, s1);
                }
            }
        }
        self.n += 1;
        if self.n >= self.len {
            self.decide();
        }
    }

    fn decide(&mut self) {
        let mut score = [0.0f64; 2];
        for (b, sc) in score.iter_mut().enumerate() {
            let (mut on, mut off) = (0.0, 1e-24);
            for h in 0..4 {
                for k in 0..3 {
                    let (s1, s2) = self.s[b][h][k];
                    let p = s1 * s1 + s2 * s2 - self.coef[b][h][k] * s1 * s2;
                    if k == 0 {
                        on += p;
                    } else {
                        off += 0.5 * p;
                    }
                }
            }
            // Something must be there: -90 dBFS at least.
            let level = on / (self.len as f64 * self.len as f64 / 4.0);
            *sc = if level > 1e-9 { on / off } else { 0.0 };
        }
        let pick = if score[0] > 8.0 && score[0] > 2.0 * score[1] {
            Some(0)
        } else if score[1] > 8.0 && score[1] > 2.0 * score[0] {
            Some(1)
        } else {
            None
        };
        if pick == self.candidate {
            self.found = pick;
        }
        self.candidate = pick;
        self.n = 0;
        self.s = [[[(0.0, 0.0); 3]; 4]; 2];
    }
}

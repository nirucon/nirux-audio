//! Abyss Pitch: two crossfading read heads on a short delay line shift
//! the pitch (zero latency, the classic rotating-tape method), a second
//! voice an octave further down opens the abyss, and a 16-band vocoder can
//! put the original formants back on the shifted sound so a voice stays a
//! voice, only bigger.
//!
//! A: pitch (-24, -19, -17, -12, -7, -5, 0, +5, +7, +12 semitones),
//! B: formant (0 % formants move with the pitch, a monster; 100 % they
//! stay where the input had them), C: abyss (the second voice, one octave
//! below the first), D: growl (rough, throaty amplitude flutter and drive).
use super::{Ctl, Module};
use crate::dsp::Noise;
use crate::engines::dark::params::abyss_semitones;
use crate::engines::dark::util::{tanh_fast, Line, Lp1, Svf};

const BANDS: usize = 16;

struct Shifter {
    line: Line,
    phase: f32,
}

impl Shifter {
    fn new(sr: f32) -> Self {
        Shifter {
            line: Line::new((0.12 * sr) as usize),
            phase: 0.0,
        }
    }

    /// One sample through the shifter at `ratio`, window `win` samples.
    #[inline]
    fn tick(&mut self, x: f32, ratio: f32, win: f32) -> f32 {
        self.line.push(x);
        self.phase += (1.0 - ratio) / win;
        self.phase -= self.phase.floor();
        let p2 = if self.phase >= 0.5 {
            self.phase - 0.5
        } else {
            self.phase + 0.5
        };
        let g1 = (std::f32::consts::PI * self.phase).sin();
        let g1 = g1 * g1;
        let a = self.line.read_cubic(self.phase * win + 2.0);
        let b = self.line.read_cubic(p2 * win + 2.0);
        a * g1 + b * (1.0 - g1)
    }
}

#[derive(Default, Clone, Copy)]
struct Band {
    ana: Svf,
    car: Svf,
    ea: f32,
    ec: f32,
}

struct Side {
    s1: Shifter,
    s2: Shifter,
    bands: [Band; BANDS],
    rough: Lp1,
    noise: Noise,
}

pub struct Abyss {
    sr: f32,
    side: [Side; 2],
    ratio: f32,
    target: f32,
    formant: f32,
    abyss: f32,
    growl: f32,
    env_k: f32,
    fresh: bool,
}

impl Abyss {
    pub fn new(sr: f32, seed: u32) -> Self {
        let mk = |s: u32| {
            let mut bands = [Band::default(); BANDS];
            for (k, b) in bands.iter_mut().enumerate() {
                let f = 90.0 * (8000.0f32 / 90.0).powf(k as f32 / (BANDS - 1) as f32);
                b.ana.set(sr, f, 3.2);
                b.car.set(sr, f, 3.2);
            }
            let mut rough = Lp1::default();
            rough.set(sr, 35.0);
            Side {
                s1: Shifter::new(sr),
                s2: Shifter::new(sr),
                bands,
                rough,
                noise: Noise::new(s),
            }
        };
        Abyss {
            sr,
            side: [mk(seed ^ 0x51), mk(seed ^ 0x9e3)],
            ratio: 0.5,
            target: 0.5,
            formant: 0.0,
            abyss: 0.0,
            growl: 0.0,
            env_k: crate::dsp::time_coef(sr, 6.0),
            fresh: true,
        }
    }
}

impl Module for Abyss {
    fn set(&mut self, c: &Ctl) {
        self.target = 2f32.powf(abyss_semitones(c.a) / 12.0);
        self.formant = c.b;
        self.abyss = c.c;
        self.growl = c.d + 0.15 * c.dark * c.d;
        if self.fresh {
            self.ratio = self.target;
            self.fresh = false;
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let sr = self.sr;
        // Glide to a new pitch in about 40 ms.
        let glide = 1.0 - (-1.0 / (0.04 * sr)).exp();
        let formant = self.formant;
        let abyss = self.abyss;
        let growl = self.growl;
        let ek = self.env_k;
        let use_voc = formant > 0.001;
        let use_abyss = abyss > 0.001;
        let n = l.len();
        for i in 0..n {
            self.ratio += glide * (self.target - self.ratio);
            let ratio = self.ratio;
            // Longer windows for deep shifts: smoother, less flutter.
            let win = sr * if ratio < 1.0 { 0.07 } else { 0.045 };
            for (ch, s) in self.side.iter_mut().enumerate() {
                let x = if ch == 0 { l[i] } else { r[i] };
                let mut y = s.s1.tick(x, ratio, win);
                if use_abyss {
                    y += abyss * 0.9 * s.s2.tick(x, ratio * 0.5, win * 1.3);
                }
                if use_voc {
                    // Impose the input's band envelopes on the shifted sound.
                    let mut v = 0.0;
                    for b in s.bands.iter_mut() {
                        let a = b.ana.bp(x);
                        let c = b.car.bp(y);
                        b.ea += ek * (a.abs() - b.ea);
                        b.ec += ek * (c.abs() - b.ec);
                        v += c * (b.ea / (b.ec + 1e-4)).min(8.0);
                    }
                    y += formant * (v * 0.62 - y);
                }
                if growl > 0.0 {
                    let rough = s.rough.tick(s.noise.next());
                    y *= 1.0 + growl * 9.0 * rough;
                    let drive = 1.0 + 4.0 * growl;
                    y = tanh_fast(y * drive) / drive.sqrt();
                }
                if ch == 0 {
                    l[i] = y;
                } else {
                    r[i] = y;
                }
            }
        }
    }

    fn reset(&mut self) {
        for s in self.side.iter_mut() {
            s.s1.line.clear();
            s.s2.line.clear();
            s.s1.phase = 0.0;
            s.s2.phase = 0.25;
            for b in s.bands.iter_mut() {
                b.ana.reset();
                b.car.reset();
                b.ea = 0.0;
                b.ec = 0.0;
            }
            s.rough.z = 0.0;
        }
        self.fresh = true;
    }

    fn tail(&self) -> f32 {
        0.2
    }
}

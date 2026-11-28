//! Sections 2 and 3: the three band compressor and the glue compressor.
//!
//! The bands are split with Linkwitz-Riley 4th order crossovers: low =
//! LR4 low-pass at the low crossover, then the rest is split again at the
//! high crossover; the low band goes through the all-pass of the high
//! crossover so that all three bands have the same phase and sum to an
//! all-pass (flat magnitude).
//!
//! Both compressors are stereo linked (the louder channel drives the
//! gain), with a soft knee, and smooth the gain reduction itself in dB
//! with the attack and release times.
use crate::filters::{cascade, coef, db_fast, gain_fast, Coefs, Section, Smooth};
use crate::params::*;
use std::f64::consts::FRAC_1_SQRT_2;

/// Gain reduction in dB for a level with a soft knee.
#[inline]
pub fn reduction(level_db: f32, thresh: f32, ratio: f32, knee: f32) -> f32 {
    let over = level_db - thresh;
    let slope = 1.0 - 1.0 / ratio.max(1.0);
    if over <= -knee * 0.5 {
        0.0
    } else if over >= knee * 0.5 {
        over * slope
    } else {
        let t = over + knee * 0.5;
        slope * t * t / (2.0 * knee)
    }
}

/// The three-way split of one channel.
#[derive(Clone, Copy, Default)]
struct Split {
    lp1: [Section; 2],
    hp1: [Section; 2],
    lp2: [Section; 2],
    hp2: [Section; 2],
    ap2: Section,
}

impl Split {
    fn design(&mut self, sr: f32, f1: f32, f2: f32) {
        let q = FRAC_1_SQRT_2;
        let (l1, h1) = (Coefs::low_pass(sr, f1, q), Coefs::high_pass(sr, f1, q));
        let (l2, h2) = (Coefs::low_pass(sr, f2, q), Coefs::high_pass(sr, f2, q));
        for k in 0..2 {
            self.lp1[k].c = l1;
            self.hp1[k].c = h1;
            self.lp2[k].c = l2;
            self.hp2[k].c = h2;
        }
        self.ap2.c = Coefs::all_pass(sr, f2, q);
    }

    #[inline]
    fn tick(&mut self, x: f64) -> [f64; 3] {
        let low = cascade(&mut self.lp1, x);
        let rest = cascade(&mut self.hp1, x);
        let mid = cascade(&mut self.lp2, rest);
        let high = cascade(&mut self.hp2, rest);
        [self.ap2.tick(low), mid, high]
    }

    fn reset(&mut self) {
        for s in self
            .lp1
            .iter_mut()
            .chain(self.hp1.iter_mut())
            .chain(self.lp2.iter_mut())
            .chain(self.hp2.iter_mut())
        {
            s.reset();
        }
        self.ap2.reset();
    }
}

/// Attack and release scale per band: the low band is slower, the high
/// band quicker, so one pair of knobs suits all three.
const BAND_TIME: [f32; 3] = [1.6, 1.0, 0.6];
const MB_KNEE: f32 = 6.0;

pub struct Multiband {
    sr: f32,
    split: [Split; 2],
    gr: [f32; 3],
    att: [f32; 3],
    rel: [f32; 3],
    thresh: [f32; 3],
    ratio: [f32; 3],
    /// Per band output gain (makeup and solo), smoothed per sample.
    gain: [Smooth; 3],
    gain_target: [f32; 3],
    f1: Smooth,
    f2: Smooth,
    designed: (f32, f32),
    /// Largest reduction per band since the meter read it.
    pub peak_gr: [f32; 3],
}

impl Multiband {
    pub fn new(sr: f32) -> Self {
        let a = 1.0 - (-32.0 / (0.008 * sr)).exp();
        let g = 1.0 - (-1.0 / (0.005 * sr)).exp();
        let mut m = Multiband {
            sr,
            split: [Split::default(); 2],
            gr: [0.0; 3],
            att: [0.0; 3],
            rel: [0.0; 3],
            thresh: [0.0; 3],
            ratio: [1.0; 3],
            gain: [Smooth::new(1.0, g); 3],
            gain_target: [1.0; 3],
            f1: Smooth::new(150f32.ln(), a),
            f2: Smooth::new(3000f32.ln(), a),
            designed: (0.0, 0.0),
            peak_gr: [0.0; 3],
        };
        m.redesign(150.0, 3000.0);
        m
    }

    pub fn reset(&mut self) {
        for s in self.split.iter_mut() {
            s.reset();
        }
        self.gr = [0.0; 3];
    }

    fn redesign(&mut self, f1: f32, f2: f32) {
        if self.designed != (f1, f2) {
            for s in self.split.iter_mut() {
                s.design(self.sr, f1, f2);
            }
            self.designed = (f1, f2);
        }
    }

    pub fn jump(&mut self, v: &[f32]) {
        self.f1.v = v[MB_XLOW].ln();
        self.f2.v = v[MB_XHIGH].ln();
        self.update(v);
        for k in 0..3 {
            self.gain[k].v = self.gain_target[k];
        }
    }

    /// Once per chunk.
    pub fn update(&mut self, v: &[f32]) {
        let f1 = self.f1.next(v[MB_XLOW].ln()).exp();
        // Keep the high crossover at least an octave above the low one.
        let f2 = self.f2.next(v[MB_XHIGH].ln()).exp().max(f1 * 2.0);
        self.redesign(f1, f2);
        let any_solo = MB_BAND.iter().any(|&b| v[b + B_SOLO] >= 0.5);
        for k in 0..3 {
            let b = MB_BAND[k];
            self.thresh[k] = v[b + B_THRESH];
            self.ratio[k] = v[b + B_RATIO];
            self.att[k] = coef(self.sr, v[MB_ATTACK] * BAND_TIME[k]);
            self.rel[k] = coef(self.sr, v[MB_RELEASE] * BAND_TIME[k]);
            let solo = !any_solo || v[b + B_SOLO] >= 0.5;
            self.gain_target[k] = if solo {
                niruaudio::dsp::db_to_gain(v[b + B_GAIN])
            } else {
                0.0
            };
        }
    }

    #[inline]
    pub fn tick(&mut self, l: f64, r: f64) -> (f64, f64) {
        let bl = self.split[0].tick(l);
        let br = self.split[1].tick(r);
        let (mut ol, mut or) = (0.0, 0.0);
        for k in 0..3 {
            let lvl = (bl[k].abs().max(br[k].abs())) as f32;
            let target = reduction(
                db_fast(lvl).max(-120.0),
                self.thresh[k],
                self.ratio[k],
                MB_KNEE,
            );
            let a = if target > self.gr[k] {
                self.att[k]
            } else {
                self.rel[k]
            };
            self.gr[k] += a * (target - self.gr[k]);
            if self.gr[k] > self.peak_gr[k] {
                self.peak_gr[k] = self.gr[k];
            }
            let g = (gain_fast(-self.gr[k]) * self.gain[k].next(self.gain_target[k])) as f64;
            ol += bl[k] * g;
            or += br[k] * g;
        }
        (ol, or)
    }
}

/// The glue compressor (a bus compressor in the classic style: stepped
/// ratio, attack and release, an auto release, a sidechain high-pass and
/// a parallel mix).
pub struct Glue {
    sr: f32,
    hpf: [Section; 2],
    hpf_on: bool,
    hpf_freq: f32,
    gr: f32,
    /// A slow average of the reduction, for the auto release.
    avg: f32,
    avg_a: f32,
    att: f32,
    rel: f32,
    auto: bool,
    thresh: f32,
    ratio: f32,
    mix: Smooth,
    makeup: Smooth,
    mix_t: f32,
    makeup_t: f32,
    pub peak_gr: f32,
}

const GLUE_KNEE: f32 = 4.0;

impl Glue {
    pub fn new(sr: f32) -> Self {
        let g = 1.0 - (-1.0 / (0.01 * sr)).exp();
        Glue {
            sr,
            hpf: [Section::default(); 2],
            hpf_on: false,
            hpf_freq: 0.0,
            gr: 0.0,
            avg: 0.0,
            avg_a: coef(sr, 1500.0),
            att: 1.0,
            rel: 1.0,
            auto: true,
            thresh: 0.0,
            ratio: 2.0,
            mix: Smooth::new(1.0, g),
            makeup: Smooth::new(1.0, g),
            mix_t: 1.0,
            makeup_t: 1.0,
            peak_gr: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.hpf[0].reset();
        self.hpf[1].reset();
        self.gr = 0.0;
        self.avg = 0.0;
    }

    pub fn jump(&mut self, v: &[f32]) {
        self.update(v);
        self.mix.v = self.mix_t;
        self.makeup.v = self.makeup_t;
    }

    pub fn update(&mut self, v: &[f32]) {
        let on = v[GLUE_SC_HPF] > PARAMS[GLUE_SC_HPF].min + 0.01;
        if on != self.hpf_on || (on && v[GLUE_SC_HPF] != self.hpf_freq) {
            if !self.hpf_on {
                self.hpf[0].reset();
                self.hpf[1].reset();
            }
            let c = Coefs::high_pass(self.sr, v[GLUE_SC_HPF], FRAC_1_SQRT_2);
            self.hpf[0].c = c;
            self.hpf[1].c = c;
            self.hpf_on = on;
            self.hpf_freq = v[GLUE_SC_HPF];
        }
        let i = |x: f32, n: usize| (x.max(0.0).round() as usize).min(n - 1);
        self.thresh = v[GLUE_THRESH];
        self.ratio = GLUE_RATIO_VALUES[i(v[GLUE_RATIO], 3)];
        self.att = coef(self.sr, GLUE_ATTACK_MS[i(v[GLUE_ATTACK], 6)]);
        let rel = i(v[GLUE_RELEASE], 5);
        self.auto = rel == 4;
        if self.auto {
            // Program dependent: a short peak lets go in about 100 ms,
            // reduction that has lasted a while takes over a second.
            let sustained = (self.avg / self.gr.max(0.1)).clamp(0.0, 1.0);
            self.rel = coef(self.sr, 100.0 + 1100.0 * sustained * sustained);
        } else {
            self.rel = coef(self.sr, GLUE_RELEASE_MS[rel]);
        }
        self.mix_t = v[GLUE_MIX] * 0.01;
        self.makeup_t = niruaudio::dsp::db_to_gain(v[GLUE_MAKEUP]);
    }

    #[inline]
    pub fn tick(&mut self, l: f64, r: f64) -> (f64, f64) {
        let (sl, sr) = if self.hpf_on {
            (self.hpf[0].tick(l), self.hpf[1].tick(r))
        } else {
            (l, r)
        };
        let lvl = sl.abs().max(sr.abs()) as f32;
        let target = reduction(db_fast(lvl).max(-120.0), self.thresh, self.ratio, GLUE_KNEE);
        let a = if target > self.gr { self.att } else { self.rel };
        self.gr += a * (target - self.gr);
        self.avg += self.avg_a * (self.gr - self.avg);
        if self.gr > self.peak_gr {
            self.peak_gr = self.gr;
        }
        let mix = self.mix.next(self.mix_t);
        let wet = gain_fast(-self.gr) * self.makeup.next(self.makeup_t);
        let g = (1.0 - mix + mix * wet) as f64;
        (l * g, r * g)
    }
}

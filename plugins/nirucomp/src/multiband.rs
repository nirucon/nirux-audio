//! Multiband mode (0.16): the signal is split into low, mid and high with
//! Linkwitz-Riley crossovers (24 dB/oct, the bands sum flat in level), and
//! each band runs its own compressor with the same settings, its
//! threshold moved by Low, Mid and High Thr. Every band is a full
//! `Engine` (character, ballistics, punch, makeup, colour, mix), so the
//! mode is the same compressor three times; only the split is new.
//!
//! Single (the default, and every project made before 0.16) runs the one
//! engine exactly as before. Switching crosses over in 20 ms; the
//! multiband sum is an all-pass of the input (the price of any
//! phase-coherent crossover), so the two modes do not null.
use crate::engine::Engine;
use crate::filter::Biquad;
use crate::params::*;
use niruaudio::dsp::Shape;
use niruaudio::shared::AtomicF32;

/// Samples per inner block.
pub const CHUNK: usize = 64;
const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// A fourth-order Linkwitz-Riley section: two Butterworth biquads.
#[derive(Clone, Copy, Default)]
struct Lr4 {
    a: Biquad,
    b: Biquad,
}

impl Lr4 {
    fn design(&mut self, shape: Shape, sr: f32, f: f32) {
        self.a.design(shape, sr, f, Q, 0.0);
        self.b.design(shape, sr, f, Q, 0.0);
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        self.b.tick(self.a.tick(x))
    }
    fn reset(&mut self) {
        self.a.reset();
        self.b.reset();
    }
}

/// One channel's three-way split. The low band also passes the upper
/// crossover's all-pass (its low plus high part) so the three sum flat.
#[derive(Clone, Copy, Default)]
struct Split {
    lo1: Lr4,
    hi1: Lr4,
    lo2: Lr4,
    hi2: Lr4,
    ap_lo: Lr4,
    ap_hi: Lr4,
}

impl Split {
    fn design(&mut self, sr: f32, f1: f32, f2: f32) {
        self.lo1.design(Shape::LowPass, sr, f1);
        self.hi1.design(Shape::HighPass, sr, f1);
        self.lo2.design(Shape::LowPass, sr, f2);
        self.hi2.design(Shape::HighPass, sr, f2);
        self.ap_lo.design(Shape::LowPass, sr, f2);
        self.ap_hi.design(Shape::HighPass, sr, f2);
    }
    fn reset(&mut self) {
        for s in [
            &mut self.lo1,
            &mut self.hi1,
            &mut self.lo2,
            &mut self.hi2,
            &mut self.ap_lo,
            &mut self.ap_hi,
        ] {
            s.reset();
        }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> [f32; 3] {
        let low = self.lo1.tick(x);
        let rest = self.hi1.tick(x);
        let low = self.ap_lo.tick(low) + self.ap_hi.tick(low);
        [low, self.lo2.tick(rest), self.hi2.tick(rest)]
    }
}

/// The crossover frequencies a set of values asks for (the high one at
/// least an octave above the low one, both below Nyquist).
pub fn crossovers(v: &[f32], sr: f32) -> (f32, f32) {
    let top = 0.45 * sr;
    let f1 = v[X_LOW].clamp(20.0, top * 0.5);
    let f2 = v[X_HIGH].max(2.0 * f1).min(top);
    (f1, f2)
}

pub struct Multiband {
    sr: f32,
    pub bands: [Engine; 3],
    split: [Split; 2],
    f: (f32, f32),
    vals: [Vec<f32>; 3],
    buf: [[[f32; CHUNK]; 2]; 3],
    one: [[f32; CHUNK]; 2],
    /// 0: the single engine, 1: the bands.
    fade: f32,
    out_peak: f32,
    /// The deepest reduction of the last block over every band (dB).
    pub reduction_db: f32,
}

impl Multiband {
    pub fn new(sr: f32, look: usize) -> Self {
        Multiband {
            sr,
            bands: [
                Engine::new(sr, look),
                Engine::new(sr, look),
                Engine::new(sr, look),
            ],
            split: [Split::default(); 2],
            f: (0.0, 0.0),
            vals: [vec![0.0; COUNT], vec![0.0; COUNT], vec![0.0; COUNT]],
            buf: [[[0.0; CHUNK]; 2]; 3],
            one: [[0.0; CHUNK]; 2],
            fade: 0.0,
            out_peak: 0.0,
            reduction_db: 0.0,
        }
    }

    pub fn set_look(&mut self, choice: usize) {
        for b in self.bands.iter_mut() {
            b.set_look(choice);
        }
    }

    pub fn reset(&mut self) {
        for b in self.bands.iter_mut() {
            b.reset();
        }
        for s in self.split.iter_mut() {
            s.reset();
        }
        self.f = (0.0, 0.0);
        self.fade = 0.0;
        self.out_peak = 0.0;
        self.reduction_db = 0.0;
    }

    /// Whether the bands are sounding (or fading).
    pub fn active(&self) -> bool {
        self.fade > 0.0
    }

    /// Process a block in place with `single` (the plugin's own engine)
    /// or the bands, as the Bands setting says.
    pub fn process(
        &mut self,
        single: &mut Engine,
        v: &[f32],
        sidechain: Option<(&[f32], &[f32])>,
        l: &mut [f32],
        r: &mut [f32],
        scope: Option<&[AtomicF32]>,
    ) {
        let want = if v[BANDS] >= 0.5 { 1.0 } else { 0.0 };
        if want == 0.0 && self.fade == 0.0 {
            single.ext = [0.0; 3];
            single.process(v, sidechain, l, r, scope);
            self.reduction_db = single.reduction_db;
            return;
        }
        if self.fade == 0.0 {
            // Coming in: the bands start clean, from the single engine's
            // reduction.
            for b in self.bands.iter_mut() {
                b.reset();
                b.take_state(single);
            }
            for s in self.split.iter_mut() {
                s.reset();
            }
            self.f = (0.0, 0.0);
        }
        if want == 0.0 && self.fade >= 1.0 {
            // Going out: the single engine (idle while the bands ran)
            // starts from the band working hardest.
            let k = (0..3)
                .max_by(|&a, &b| self.bands[a].gr[0].total_cmp(&self.bands[b].gr[0]))
                .unwrap_or(1);
            single.reset();
            single.take_state(&self.bands[k]);
        }
        let n = l.len().min(r.len());
        let sc = sidechain.filter(|(a, b)| a.len() >= n && b.len() >= n);
        for (b, vals) in self.vals.iter_mut().enumerate() {
            vals.copy_from_slice(&v[..COUNT]);
            vals[THRESHOLD] = v[THRESHOLD] + v[LOW_THR + b];
        }
        let step = 1.0 / (0.02 * self.sr);
        let target = crossovers(v, self.sr);
        let mut red = 0.0f32;
        let mut o = 0;
        while o < n {
            let m = (n - o).min(CHUNK);
            // The crossovers glide (a quarter of the way per 64 samples).
            let (f1, f2) = if self.f.0 == 0.0 {
                target
            } else {
                let g = |a: f32, b: f32| a * (b / a).powf(0.25);
                (g(self.f.0, target.0), g(self.f.1, target.1))
            };
            if (f1 - self.f.0).abs() > 1e-3 * f1 || (f2 - self.f.1).abs() > 1e-3 * f2 {
                let (f1, f2) =
                    if (f1 / target.0 - 1.0).abs() < 1e-3 && (f2 / target.1 - 1.0).abs() < 1e-3 {
                        target
                    } else {
                        (f1, f2)
                    };
                for s in self.split.iter_mut() {
                    s.design(self.sr, f1, f2);
                }
                self.f = (f1, f2);
            }
            let mut in_peak = 0.0f32;
            for i in 0..m {
                let (x, y) = (l[o + i], r[o + i]);
                in_peak = in_peak.max(x.abs().max(y.abs()));
                let a = self.split[0].tick(x);
                let b = self.split[1].tick(y);
                for k in 0..3 {
                    self.buf[k][0][i] = a[k];
                    self.buf[k][1][i] = b[k];
                }
            }
            let scc = sc.map(|(a, b)| (&a[o..o + m], &b[o..o + m]));
            let bands_scope = if want == 1.0 { scope } else { None };
            let mut lh = 0.0f32;
            for k in [0, 2, 1] {
                let [bl, br] = &mut self.buf[k];
                if k == 1 {
                    // The display follows the middle band, with the other
                    // bands' reduction and the whole signal's levels.
                    self.bands[1].ext = [in_peak, self.out_peak, lh];
                    self.bands[1].process(
                        &self.vals[1],
                        scc,
                        &mut bl[..m],
                        &mut br[..m],
                        bands_scope,
                    );
                } else {
                    self.bands[k].process(&self.vals[k], scc, &mut bl[..m], &mut br[..m], None);
                    lh = lh.max(self.bands[k].reduction_db);
                }
                red = red.max(self.bands[k].reduction_db);
            }
            let fading = self.fade < 1.0 || want < 1.0;
            if fading {
                let [ol, or] = &mut self.one;
                ol[..m].copy_from_slice(&l[o..o + m]);
                or[..m].copy_from_slice(&r[o..o + m]);
                single.ext = [0.0; 3];
                let single_scope = if want == 1.0 { None } else { scope };
                single.process(v, scc, &mut ol[..m], &mut or[..m], single_scope);
                red = red.max(single.reduction_db);
            }
            let mut out_peak = 0.0f32;
            for i in 0..m {
                let ml = self.buf[0][0][i] + self.buf[1][0][i] + self.buf[2][0][i];
                let mr = self.buf[0][1][i] + self.buf[1][1][i] + self.buf[2][1][i];
                let (a, b) = if fading {
                    if want > self.fade {
                        self.fade = (self.fade + step).min(1.0);
                    } else if want < self.fade {
                        self.fade = (self.fade - step).max(0.0);
                    }
                    let w = self.fade;
                    let (sl, sr) = (self.one[0][i], self.one[1][i]);
                    (sl + w * (ml - sl), sr + w * (mr - sr))
                } else {
                    (ml, mr)
                };
                l[o + i] = a;
                r[o + i] = b;
                out_peak = out_peak.max(a.abs().max(b.abs()));
            }
            self.out_peak = out_peak;
            o += m;
        }
        self.reduction_db = red;
    }
}

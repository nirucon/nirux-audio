//! A colour stage: a transformer and an amplifier, oversampled.
//!
//! The transformer: a low shelf lifts the bass by the model's amount
//! before the curve and the exact inverse shelf takes it back after it
//! (RBJ shelves of +G and -G cancel exactly), so a quiet signal comes out
//! flat while loud bass reaches the curve first: the core saturates on
//! low notes, compresses them and makes the highs riding on them denser.
//! A little of the previous sample's saturation error feeds into the
//! next (zero at rest): the iron's memory, a hint of hysteresis.
//!
//! The amplifier: a curve with a bias (even harmonics), normalised to a
//! slope of 1 at rest, so a quiet signal passes at unity and the
//! harmonics grow with the level, as on a real desk. The curve runs at 2x
//! or 4x the sample rate (both channels in one oversampler).
//!
//! After the down-sampler: the de-emphasis (which also carries the static
//! bass bloom), a DC blocker (the bias makes a little DC with signal), the
//! high softening (high shelf) and the desk's band limit, all scaled by
//! Drive.
//!
//! At Drive 0 the stage is skipped (a clean wire, so the strip nulls);
//! switching it on or off crossfades over 5 ms.
use crate::dsp::{fast_db, shape, Bq2, Coefs, Kind};
use crate::models::Stage as Spec;
use crate::os::{Os, V, V4};

/// The longest slice `process` takes.
pub const MAX_SLICE: usize = 32;

/// The gain into the curve at Drive 0 (dB): the knee far above full scale.
pub const HEADROOM_DB: f32 = -18.0;

/// Per channel, per slice values of the curve.
#[derive(Clone, Copy, Debug, Default)]
pub struct Curve {
    /// Gain into the curve (linear) and the inverse of gain times slope.
    pub g: f32,
    pub norm: f32,
    /// The curve's bias and its output at rest.
    pub bias: f32,
    pub rest: f32,
    pub hyst: f32,
}

/// The most extra gain the upper half of Drive pushes into the curve (dB).
pub const PUSH_DB: f32 = 10.0;

/// Extra gain into the curve for `amount` (0..1 of Drive), in dB: none up
/// to 30 % (the default stays the gentle desk colour), then a growing
/// push, so the top half of the knob is a colour that is clearly heard.
pub fn push_db(amount: f32) -> f32 {
    let t = ((amount - 0.3) / 0.7).clamp(0.0, 1.0);
    PUSH_DB * t.powf(1.3)
}

impl Curve {
    /// The curve for `amount` (0..1 of Drive) with per-channel offsets:
    /// `drive_off` dB and `bias_scale`.
    pub fn new(spec: &Spec, amount: f32, drive_off: f32, bias_scale: f32) -> Curve {
        Curve::pushed(spec, amount, drive_off, bias_scale, 0.0)
    }

    /// `new` with `push` dB more into the curve (see `push_db`).
    pub fn pushed(spec: &Spec, amount: f32, drive_off: f32, bias_scale: f32, push: f32) -> Curve {
        let a = amount.clamp(0.0, 1.0);
        // Headroom: at Drive 0 the curve's knee is 18 dB above full
        // scale (clean), at 100 % it is `drive_db` below it.
        let g = fast_db(HEADROOM_DB + (spec.drive_db - HEADROOM_DB) * a + drive_off * a + push);
        let bias = spec.bias * a.sqrt() * bias_scale;
        let rest = shape(bias, spec.hard);
        let e = 1e-3;
        let slope = (shape(bias + e, spec.hard) - shape(bias - e, spec.hard)) / (2.0 * e);
        Curve {
            g,
            norm: 1.0 / (g * slope.max(0.05)),
            bias,
            rest,
            hyst: spec.hyst * a,
        }
    }

    /// The static curve (for Auto Gain and the tests).
    pub fn apply(&self, x: f32, hard: f32) -> f32 {
        (shape(self.g * x + self.bias, hard) - self.rest) * self.norm
    }
}

/// Stereo values walked linearly through a slice.
#[derive(Clone, Copy, Debug, Default)]
struct Lerp2 {
    v: V,
    step: V,
}

impl Lerp2 {
    fn set(&mut self, t: V, n: usize, jump: bool) {
        if jump {
            self.v = t;
            self.step = [0.0; 2];
        } else {
            let k = 1.0 / n.max(1) as f32;
            self.step = [(t[0] - self.v[0]) * k, (t[1] - self.v[1]) * k];
        }
    }
    #[inline]
    fn next(&mut self) -> V {
        self.v = [self.v[0] + self.step[0], self.v[1] + self.step[1]];
        self.v
    }
}

pub struct ColorStage {
    os: Os,
    hard: f32,
    g: Lerp2,
    norm: Lerp2,
    bias: Lerp2,
    rest: Lerp2,
    hyst: Lerp2,
    /// The previous pair's saturation error, rest point taken out (the
    /// iron's memory; 0 at rest).
    mem: V4,
    dc_x: V,
    dc_y: V,
    dc_r: f32,
    /// Emphasis and de-emphasis (the transformer's low band).
    emph: Bq2,
    deemph: Bq2,
    /// Softening (high shelf), band limit (low-pass).
    soft: Bq2,
    band: Bq2,
    band_amt: f32,
    band_step: f32,
    /// Which of emphasis, bloom, softening run (identity ones are skipped)
    /// and whether the iron's memory is on.
    use_emph: bool,
    use_deemph: bool,
    use_soft: bool,
    use_hyst: bool,
    /// The crossfade between the clean wire and the stage, and whether
    /// the stage runs.
    blend: f32,
    blend_step: f32,
    on: bool,
    sr: f32,
    /// What the filters were designed for.
    filter_key: [u32; 11],
    /// What the curve added and the signal energy, this slice (inside
    /// the oversampled loop: the harmonics, for the display).
    pub harm: f32,
    pub sig: f32,
}

impl ColorStage {
    pub fn new(sr: f32) -> Self {
        ColorStage {
            os: Os::new(2),
            hard: 0.5,
            g: Lerp2::default(),
            norm: Lerp2::default(),
            bias: Lerp2::default(),
            rest: Lerp2::default(),
            hyst: Lerp2::default(),
            mem: [0.0; 4],
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            dc_r: 1.0 - 2.0 * std::f32::consts::PI * 8.0 / sr,
            emph: Bq2::default(),
            deemph: Bq2::default(),
            soft: Bq2::default(),
            band: Bq2::default(),
            band_amt: 0.0,
            band_step: 0.0,
            use_emph: false,
            use_deemph: false,
            use_soft: false,
            use_hyst: false,
            blend: 0.0,
            blend_step: 1.0 / (0.005 * sr),
            on: false,
            sr,
            filter_key: [u32::MAX; 11],
            harm: 0.0,
            sig: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.os.reset();
        self.mem = [0.0; 4];
        self.dc_x = [0.0; 2];
        self.dc_y = [0.0; 2];
        self.emph.reset();
        self.deemph.reset();
        self.soft.reset();
        self.band.reset();
    }

    pub fn set_factor(&mut self, f: usize) {
        if f != self.os.factor() {
            self.os.set_factor(f);
            self.reset();
        }
    }

    /// Whether the stage is running (Drive above 0 or fading).
    pub fn active(&self) -> bool {
        self.on || self.blend > 0.0
    }

    /// Set up a slice of `n` samples: the curves per channel, the filters
    /// from `spec` scaled by `amount`, the desk's band limit (Hz, 0 none).
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        spec: &Spec,
        amount: f32,
        curves: [Curve; 2],
        tol_hz: [f32; 2],
        band_hz: f32,
        n: usize,
        first: bool,
    ) {
        let want = amount > 0.0;
        if want && !self.active() {
            self.reset();
        }
        let jump = first || !self.active();
        self.on = want;
        self.hard = spec.hard;
        let pick = |f: fn(&Curve) -> f32| [f(&curves[0]), f(&curves[1])];
        self.g.set(pick(|c| c.g), n, jump);
        self.norm.set(pick(|c| c.norm), n, jump);
        self.bias.set(pick(|c| c.bias), n, jump);
        self.rest.set(pick(|c| c.rest), n, jump);
        self.hyst.set(pick(|c| c.hyst), n, jump);
        let a = amount.clamp(0.0, 1.0);
        let lf_db = spec.lf_db * (0.5 + 0.5 * a);
        let key = [
            a.to_bits(),
            spec.bloom_db.to_bits(),
            0,
            spec.soft_db.to_bits(),
            spec.soft_hz.to_bits(),
            spec.lf_hz.to_bits(),
            lf_db.to_bits(),
            tol_hz[0].to_bits(),
            tol_hz[1].to_bits(),
            band_hz.to_bits(),
            self.sr.to_bits(),
        ];
        if key != self.filter_key {
            self.filter_key = key;
            let sr = self.sr;
            for c in 0..2 {
                let t = tol_hz[c];
                // The de-emphasis also carries the bass bloom (at the
                // transformer's corner): one shelf less in series.
                let bloom = spec.bloom_db * a;
                let e = if lf_db != 0.0 {
                    Coefs::design(Kind::LowShelf, sr, spec.lf_hz * t, 0.5, lf_db)
                } else {
                    Coefs::IDENTITY
                };
                let d = if lf_db != 0.0 || bloom != 0.0 {
                    Coefs::design(Kind::LowShelf, sr, spec.lf_hz * t, 0.5, bloom - lf_db)
                } else {
                    Coefs::IDENTITY
                };
                self.emph.c[c] = e;
                self.deemph.c[c] = d;
                self.soft.c[c] = if spec.soft_db != 0.0 {
                    Coefs::design(Kind::HighShelf, sr, spec.soft_hz * t, 0.6, spec.soft_db * a)
                } else {
                    Coefs::IDENTITY
                };
                self.band.c[c] = if band_hz > 0.0 {
                    Coefs::design(Kind::LowPass, sr, band_hz * t, 0.6, 0.0)
                } else {
                    Coefs::IDENTITY
                };
            }
        }
        self.use_emph = !self.emph.is_identity();
        self.use_deemph = !self.deemph.is_identity();
        self.use_soft = !self.soft.is_identity();
        self.use_hyst = spec.hyst > 0.0;
        let band_target = if band_hz > 0.0 { a } else { 0.0 };
        if jump {
            self.band_amt = band_target;
            self.band_step = 0.0;
        } else {
            self.band_step = (band_target - self.band_amt) / n.max(1) as f32;
        }
        self.harm = 0.0;
        self.sig = 0.0;
    }

    /// A slice of at most `MAX_SLICE` stereo samples, in place, in three
    /// passes (emphasis and up-sampling, the curve on every oversampled
    /// sample, down-sampling and the filters) so the processor can work
    /// on several samples at once.
    pub fn process(&mut self, x: &mut [V]) {
        let n = x.len().min(MAX_SLICE);
        if !self.on && self.blend <= 0.0 {
            return;
        }
        let x = &mut x[..n];
        // Pass 1: emphasis, up-sampling.
        let mut e = [[0.0f32; 2]; MAX_SLICE];
        for (o, v) in e.iter_mut().zip(x.iter()) {
            *o = if self.use_emph {
                [self.emph.tick(0, v[0]), self.emph.tick(1, v[1])]
            } else {
                *v
            };
        }
        let per = self.os.factor() / 2;
        let m = n * per;
        let mut up = [[0.0f32; 4]; MAX_SLICE * 2];
        self.os.up_block(&e[..n], &mut up[..m]);
        // Pass 2: the curve, two oversampled stereo samples [L0, R0, L1,
        // R1] at a time. The iron's memory is the saturation error (0 at
        // rest) two oversampled samples back, the same lag for every lane.
        let w4 = |a: V| [a[0], a[1], a[0], a[1]];
        let hard = self.hard;
        let use_hyst = self.use_hyst;
        let mut mem = self.mem;
        let (mut h, mut sg) = (0.0f32, 0.0f32);
        for k in 0..n {
            let (g, bias, rest, norm, hyst) = (
                w4(self.g.next()),
                w4(self.bias.next()),
                w4(self.rest.next()),
                w4(self.norm.next()),
                w4(self.hyst.next()),
            );
            for v in up[k * per..(k + 1) * per].iter_mut() {
                let mut y = [0.0; 4];
                let mut err = [0.0; 4];
                for l in 0..4 {
                    let lin = g[l] * v[l] + bias[l];
                    let u = if use_hyst {
                        lin + hyst[l] * mem[l]
                    } else {
                        lin
                    };
                    let sv = shape(u, hard);
                    err[l] = (sv - rest[l]) - (lin - bias[l]);
                    y[l] = (sv - rest[l]) * norm[l];
                    let d = y[l] - v[l];
                    h += d * d;
                    sg += v[l] * v[l];
                }
                if use_hyst {
                    mem = err;
                }
                *v = y;
            }
        }
        self.mem = mem;
        self.harm += h;
        self.sig += sg;
        // Pass 3: down-sampling, de-emphasis, DC blocker, softening, band
        // limit, and the crossfade with the clean input.
        let mut wet = [[0.0f32; 2]; MAX_SLICE];
        self.os.down_block(&up[..m], &mut wet[..n]);
        for (i, xv) in x.iter_mut().enumerate() {
            if !self.on {
                self.blend = (self.blend - self.blend_step).max(0.0);
            } else if self.blend < 1.0 {
                self.blend = (self.blend + self.blend_step).min(1.0);
            }
            self.band_amt += self.band_step;
            for c in 0..2 {
                let w = if self.use_deemph {
                    self.deemph.tick(c, wet[i][c])
                } else {
                    wet[i][c]
                };
                let mut y = w - self.dc_x[c] + self.dc_r * self.dc_y[c];
                self.dc_x[c] = w;
                self.dc_y[c] = y;
                if self.use_soft {
                    y = self.soft.tick(c, y);
                }
                if self.band_amt > 0.0 {
                    let b = self.band.tick(c, y);
                    y += self.band_amt * (b - y);
                }
                xv[c] += self.blend * (y - xv[c]);
            }
        }
    }
}

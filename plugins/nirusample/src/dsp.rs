//! Small building blocks: curves, the ADSR, the LFO and the voice filters.
//! Copied from NIRUSYNTH (plugins/nirusynth/src/dsp.rs) and trimmed to what
//! a sampler voice needs.

/// A soft clipper with slope 1 at zero, limited to +-1 (from NIRUTAPE).
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Linear below `knee * c`, then a soft knee that never passes `c`
/// (from NIRUDELAY).
#[inline]
pub fn ceiling(x: f32, c: f32, knee: f32) -> f32 {
    let k = knee * c;
    let a = x.abs();
    if a <= k {
        x
    } else {
        let room = c - k;
        (k + room * soft((a - k) / room)).copysign(x)
    }
}

/// The fractional part (0..1) without a libm call (from NIRUFX).
#[inline]
pub fn fract(p: f32) -> f32 {
    let f = p - (p as i32) as f32;
    if f < 0.0 {
        f + 1.0
    } else {
        f
    }
}

/// sin(2 pi p), a fast polynomial (error about 0.001), any p (from NIRUFX).
#[inline]
pub fn sin_t(p: f32) -> f32 {
    let x = fract(p);
    let t = 2.0 * x - 1.0;
    let y = 4.0 * t * (1.0 - t.abs());
    let y = 0.225 * (y * y.abs() - y) + y;
    -y
}

/// A hash to -1..1 (from NIRUFX).
#[inline]
pub fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// A small random generator (xorshift32): 0..1 and -1..1.
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);

impl Rng {
    #[inline]
    pub fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }
    #[inline]
    pub fn bi(&mut self) -> f32 {
        2.0 * self.unit() - 1.0
    }
}

// ------------------------------------------------------------ envelopes

/// Coefficients of an ADSR with exponential segments (after Nigel
/// Redmon's design): each segment aims past its end by a small ratio, so
/// the time to cover the full range is exact and the curve is set by the
/// ratio. f64, so minute-long segments stay accurate at 192 kHz.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EnvCoefs {
    a_coef: f64,
    a_base: f64,
    d_coef: f64,
    d_base: f64,
    r_coef: f64,
    r_base: f64,
    pub sustain: f64,
}

fn seg(samples: f64, ratio: f64) -> f64 {
    (-((1.0 + ratio) / ratio).ln() / samples.max(1.0)).exp()
}

impl EnvCoefs {
    /// Times in ms, sustain 0..1, curve 0 (straight) .. 1 (strongly exponential).
    pub fn new(sr: f32, a_ms: f32, d_ms: f32, sustain: f32, r_ms: f32, curve: f32) -> Self {
        let sr = sr as f64;
        let c = curve.clamp(0.0, 1.0) as f64;
        let ra = 10f64.powf(2.0 - 2.5 * c);
        let rd = 10f64.powf(2.0 - 6.0 * c);
        let n = |ms: f32| ms.max(0.0) as f64 * 0.001 * sr;
        let a_coef = seg(n(a_ms), ra);
        let d_coef = seg(n(d_ms), rd);
        let r_coef = seg(n(r_ms), rd);
        let s = sustain.clamp(0.0, 1.0) as f64;
        EnvCoefs {
            a_coef,
            a_base: (1.0 + ra) * (1.0 - a_coef),
            d_coef,
            d_base: (s - rd) * (1.0 - d_coef),
            r_coef,
            r_base: -rd * (1.0 - r_coef),
            sustain: s,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy, Debug)]
pub struct Env {
    pub stage: Stage,
    pub out: f64,
}

impl Default for Env {
    fn default() -> Self {
        Env {
            stage: Stage::Idle,
            out: 0.0,
        }
    }
}

impl Env {
    /// Start (or restart from the current level: no click).
    pub fn gate_on(&mut self) {
        self.stage = Stage::Attack;
    }

    pub fn gate_off(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
        }
    }

    #[inline]
    pub fn tick(&mut self, c: &EnvCoefs) -> f32 {
        match self.stage {
            Stage::Idle => {}
            Stage::Attack => {
                self.out = c.a_base + self.out * c.a_coef;
                if self.out >= 1.0 {
                    self.out = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                self.out = c.d_base + self.out * c.d_coef;
                if self.out <= c.sustain {
                    self.out = c.sustain;
                    self.stage = Stage::Sustain;
                }
            }
            Stage::Sustain => {
                // Follow a moving sustain knob smoothly.
                self.out += (c.sustain - self.out) * 0.002;
            }
            Stage::Release => {
                self.out = c.r_base + self.out * c.r_coef;
                if self.out <= 0.0 {
                    self.out = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.out as f32
    }

    /// Finished: silent and not coming back without a new gate.
    pub fn done(&self) -> bool {
        self.stage == Stage::Idle || (self.stage == Stage::Sustain && self.out <= 1e-7)
    }
}

// ------------------------------------------------------------ the LFO

pub const SHAPE_SINE: usize = 0;
pub const SHAPE_TRI: usize = 1;
pub const SHAPE_SH: usize = 2;

/// A free-running LFO (phase in cycles, f64 for slow rates); random
/// shapes draw a new value each cycle.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lfo {
    pub phase: f64,
    held: f32,
    next: f32,
    seed: u32,
}

impl Lfo {
    pub fn new(seed: u32) -> Self {
        Lfo {
            phase: 0.0,
            held: hash(seed),
            next: hash(seed.wrapping_add(1)),
            seed,
        }
    }

    pub fn advance(&mut self, dt: f64) {
        self.phase += dt;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.seed = self.seed.wrapping_add(0x9E37);
            self.held = self.next;
            self.next = hash(self.seed);
        }
    }

    /// The value, -1..1.
    pub fn value(&self, shape: usize) -> f32 {
        let p = self.phase as f32;
        match shape {
            SHAPE_SINE => sin_t(p),
            SHAPE_TRI => 1.0 - 4.0 * (p - 0.5).abs(),
            SHAPE_SH => self.held,
            _ => {
                let t = p * p * (3.0 - 2.0 * p);
                self.held + (self.next - self.held) * t
            }
        }
    }
}

// ------------------------------------------------------------ filters

pub const F_OFF: usize = 0;
pub const F_LADDER: usize = 1;
pub const F_LOW: usize = 2;
pub const F_BAND: usize = 3;
pub const F_HIGH: usize = 4;

/// Coefficients of one filter for one control slice: 0 drive, 1 make-up,
/// ladder 2 G, 3 1/(1+g), 4 1/(1+k G^4), 5 k; SVF 2 a1, 3 a2, 4 a3, 5 k.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterCoefs {
    pub v: [f32; 6],
}

impl Default for FilterCoefs {
    fn default() -> Self {
        FilterCoefs {
            v: [1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        }
    }
}

#[inline]
fn tan_g(fc: f32, sr: f32) -> f32 {
    (std::f32::consts::PI * fc.clamp(10.0, 0.45 * sr) / sr).tan()
}

/// The coefficients for filter `ty` at cutoff `fc` and resonance 0..1.
pub fn design(ty: usize, sr: f32, fc: f32, reso: f32) -> FilterCoefs {
    let reso = reso.clamp(0.0, 1.0);
    let mut c = FilterCoefs::default();
    let v = &mut c.v;
    match ty {
        F_LADDER => {
            let g = tan_g(fc, sr);
            let k = 4.0 * reso;
            let gg = g / (1.0 + g);
            let g4 = gg * gg * gg * gg;
            v[2] = gg;
            v[3] = 1.0 / (1.0 + g);
            v[4] = 1.0 / (1.0 + k * g4);
            v[5] = k;
            // Keep some of the bass a resonant ladder loses.
            v[1] = 1.0 + 0.35 * k;
        }
        F_LOW | F_BAND | F_HIGH => {
            let g = tan_g(fc, sr);
            let k = 1.414 * (1.0 - reso) + 0.04;
            let a1 = 1.0 / (1.0 + g * (g + k));
            let a2 = g * a1;
            v[2] = a1;
            v[3] = a2;
            v[4] = g * a2;
            v[5] = k;
            if ty == F_BAND {
                v[1] = k.max(0.2);
            }
        }
        _ => {}
    }
    c
}

/// One channel of a voice filter: a zero-delay-feedback ladder (four TPT
/// one-poles with a saturated feedback sum) or a topology-preserving SVF
/// (Andrew Simper's form).
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    s: [f32; 4],
    ic1: f32,
    ic2: f32,
}

impl Filter {
    pub fn reset(&mut self) {
        *self = Filter::default();
    }

    #[inline]
    pub fn tick(&mut self, ty: usize, x: f32, c: &FilterCoefs) -> f32 {
        let v = &c.v;
        match ty {
            F_LADDER => {
                let (gg, inv, den, k) = (v[2], v[3], v[4], v[5]);
                let s = &mut self.s;
                let g2 = gg * gg;
                let g3 = g2 * gg;
                let g4 = g2 * g2;
                let sigma = (g3 * s[0] + g2 * s[1] + gg * s[2] + s[3]) * inv;
                let y4 = (g4 * x + sigma) * den;
                let u = 1.6 * soft((x - k * y4) * (1.0 / 1.6));
                let mut y = u;
                for st in s.iter_mut() {
                    let w = (y - *st) * gg;
                    let o = w + *st;
                    *st = o + w;
                    y = o;
                }
                y * v[1]
            }
            F_LOW | F_BAND | F_HIGH => {
                let (a1, a2, a3, k) = (v[2], v[3], v[4], v[5]);
                let v3 = x - self.ic2;
                let v1 = a1 * self.ic1 + a2 * v3;
                let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
                self.ic1 = 2.0 * v1 - self.ic1;
                self.ic2 = 2.0 * v2 - self.ic2;
                let y = match ty {
                    F_LOW => v2,
                    F_BAND => v1,
                    _ => x - k * v1 - v2,
                };
                y * v[1]
            }
            _ => x,
        }
    }
}

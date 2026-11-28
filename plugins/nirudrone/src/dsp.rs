//! Small building blocks: curves, random sources, slow random walks, the
//! state-variable filter and a modal resonator. `soft`, `ceiling`,
//! `fract`, `sin_t`, `hash` and `Rng` are copied from NIRUSAMPLE
//! (plugins/nirusample/src/dsp.rs, itself from NIRUSYNTH, NIRUTAPE,
//! NIRUDELAY and NIRUFX); the SVF is NIRUSYNTH's (Andrew Simper's form).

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

/// sin(2 pi p) for p in 0..1, a fast polynomial (error about 0.001)
/// (from NIRUFX).
#[inline]
pub fn sin01(x: f32) -> f32 {
    let t = 2.0 * x - 1.0;
    let y = 4.0 * t * (1.0 - t.abs());
    let y = 0.225 * (y * y.abs() - y) + y;
    -y
}

/// sin(2 pi p) for any p.
#[inline]
pub fn sin_t(p: f32) -> f32 {
    sin01(fract(p))
}

/// A hash of a number to a well mixed 32-bit word (from NIRUFX).
#[inline]
pub fn hash32(n: u32) -> u32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    x
}

/// A small random generator (xorshift32): 0..1 and -1..1.
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);

impl Rng {
    /// A generator from any seed (never the stuck zero state).
    pub fn new(seed: u32) -> Self {
        Rng(hash32(seed).max(1))
    }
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
    /// A time with an exponential spread around `mean` (Poisson events).
    pub fn exp_time(&mut self, mean: f32) -> f32 {
        -mean * (1.0 - self.unit()).max(1e-4).ln()
    }
}

/// A slow random walk in 0..1: smooth (smoothstep) glides between random
/// points, each glide taking a random time around `period`. Never
/// periodic, so a drone never shows an obvious loop.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    a: f32,
    b: f32,
    t: f32,
    /// Fraction of a glide per second.
    rate: f32,
    pub v: f32,
}

impl Walk {
    pub fn new(rng: &mut Rng) -> Self {
        let a = rng.unit();
        let b = rng.unit();
        let t = rng.unit();
        let mut w = Walk {
            a,
            b,
            t,
            rate: 0.1,
            v: 0.5,
        };
        w.v = w.value();
        w
    }

    #[inline]
    fn value(&self) -> f32 {
        let s = self.t * self.t * (3.0 - 2.0 * self.t);
        self.a + (self.b - self.a) * s
    }

    /// Advance `dt` seconds; `period` is the mean glide time in seconds.
    #[inline]
    pub fn step(&mut self, rng: &mut Rng, dt: f32, period: f32) -> f32 {
        self.t += dt * self.rate;
        if self.t >= 1.0 {
            self.t = (self.t - 1.0).min(1.0);
            self.a = self.b;
            self.b = rng.unit();
            // 0.4 to 1.6 times the period, so glides never line up.
            self.rate = 1.0 / (period.max(0.05) * (0.4 + 1.2 * rng.unit()));
        }
        self.v = self.value();
        self.v
    }
}

/// The SVF coefficients (a1, a2, a3, k) for cutoff `fc` and damping `k`
/// (from NIRUSYNTH).
#[inline]
pub fn svf_coefs(sr: f32, fc: f32, k: f32) -> [f32; 4] {
    let g = (std::f32::consts::PI * fc.clamp(5.0, 0.45 * sr) / sr).tan();
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    [a1, a2, g * a2, k]
}

/// A topology-preserving SVF (Andrew Simper's form), from NIRUSYNTH.
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// Returns (low, band).
    #[inline]
    pub fn tick(&mut self, x: f32, c: &[f32; 4]) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = c[0] * self.ic1 + c[1] * v3;
        let v2 = self.ic2 + c[1] * self.ic1 + c[2] * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1)
    }
    pub fn reset(&mut self) {
        *self = Svf::default();
    }
}

/// A two-pole resonator (one mode of a bowed or struck object).
/// `b` scales the input so white noise of unit power comes out at unit
/// power, whatever the frequency and decay; a strike sets the state so
/// the ring starts at the given amplitude.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mode {
    y1: f32,
    y2: f32,
    pub c1: f32,
    pub c2: f32,
    pub b: f32,
    pub sin_w: f32,
}

impl Mode {
    /// Tune to `f` Hz with a 60 dB decay of `t60` seconds.
    pub fn tune(&mut self, sr: f32, f: f32, t60: f32) {
        let w = std::f32::consts::TAU * f.clamp(10.0, 0.45 * sr) / sr;
        let r = 10f32.powf(-3.0 / (t60.max(0.01) * sr));
        let cw = w.cos();
        self.c1 = 2.0 * r * cw;
        self.c2 = -r * r;
        let r2 = r * r;
        // Exact white-noise power gain of 1 / (1 - 2r cos w z^-1 + r^2 z^-2).
        let g = (1.0 + r2) / ((1.0 - r2) * ((1.0 + r2) * (1.0 + r2) - 4.0 * r2 * cw * cw));
        self.b = 1.0 / g.max(1e-12).sqrt();
        self.sin_w = w.sin();
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = self.b * x + self.c1 * self.y1 + self.c2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    /// Strike: add a ring of amplitude `a`.
    pub fn strike(&mut self, a: f32) {
        self.y1 += a * self.sin_w;
    }

    pub fn reset(&mut self) {
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    /// Roughly how loud it rings now.
    pub fn level(&self) -> f32 {
        self.y1.abs().max(self.y2.abs())
    }
}

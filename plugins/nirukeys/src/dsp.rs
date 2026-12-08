//! Small DSP parts shared by the engines.

pub const TAU: f32 = std::f32::consts::TAU;

/// A cheap, smooth soft clipper (a rational tanh, exact slope 1 at 0,
/// bounded by +-1).
#[inline]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// A deterministic random generator (xorshift).
#[derive(Clone, Copy, Debug)]
pub struct Rng(pub u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed.wrapping_mul(2654435761).max(1))
    }
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// -1..1
    #[inline]
    pub fn bi(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }
    /// 0..1
    #[inline]
    pub fn uni(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }
}

/// A one-pole smoother toward a target (per sample).
#[derive(Clone, Copy, Debug)]
pub struct Smooth {
    pub v: f32,
    k: f32,
}

impl Smooth {
    pub fn new(v: f32, sr: f32, ms: f32) -> Self {
        Smooth {
            v,
            k: 1.0 - (-1.0 / (ms * 0.001 * sr)).exp(),
        }
    }
    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        self.v += (target - self.v) * self.k;
        self.v
    }
}

/// A one-pole low-pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lp1 {
    pub z: f32,
    pub a: f32,
}

impl Lp1 {
    pub fn coef(sr: f32, hz: f32) -> f32 {
        1.0 - (-TAU * hz.min(sr * 0.49) / sr).exp()
    }
    pub fn set(&mut self, sr: f32, hz: f32) {
        self.a = Self::coef(sr, hz);
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.z += (x - self.z) * self.a;
        self.z
    }
}

/// A DC blocker (high-pass at about 10 Hz).
#[derive(Clone, Copy, Debug, Default)]
pub struct DcBlock {
    x1: f32,
    y1: f32,
    r: f32,
}

impl DcBlock {
    pub fn new(sr: f32, hz: f32) -> Self {
        DcBlock {
            x1: 0.0,
            y1: 0.0,
            r: (-TAU * hz / sr).exp(),
        }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + self.r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// A topology-preserving state variable filter (Simper), band-pass and
/// low-pass outputs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

impl Svf {
    pub fn set(&mut self, sr: f32, hz: f32, q: f32) {
        let g = (std::f32::consts::PI * hz.clamp(10.0, sr * 0.45) / sr).tan();
        self.k = 1.0 / q.max(0.1);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    /// (low, band)
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1)
    }
    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

/// A delay line with a power-of-two buffer and linear interpolation.
pub struct Delay {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}

impl Delay {
    pub fn new(min_len: usize) -> Self {
        let n = min_len.next_power_of_two().max(4);
        Delay {
            buf: vec![0.0; n],
            mask: n - 1,
            w: 0,
        }
    }
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.w = (self.w + 1) & self.mask;
        self.buf[self.w] = x;
    }
    /// The sample `d` samples ago (0: the last pushed), fractional.
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let d = d.clamp(0.0, (self.mask - 1) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.buf[(self.w.wrapping_sub(i)) & self.mask];
        let b = self.buf[(self.w.wrapping_sub(i + 1)) & self.mask];
        a + (b - a) * f
    }
    #[inline]
    pub fn tap(&self, d: usize) -> f32 {
        self.buf[(self.w.wrapping_sub(d)) & self.mask]
    }
    pub fn clear(&mut self) {
        self.buf.iter_mut().for_each(|x| *x = 0.0);
    }
}

/// PolyBLEP residual for a discontinuity at phase 0 (t in 0..1, dt the
/// phase step).
#[inline]
pub fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// A band-limited sawtooth.
#[derive(Clone, Copy, Debug, Default)]
pub struct Saw {
    pub phase: f32,
}

impl Saw {
    #[inline]
    pub fn tick(&mut self, dt: f32) -> f32 {
        let dt = dt.min(0.45);
        let t = self.phase;
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        2.0 * t - 1.0 - blep(t, dt)
    }
}

/// Equal-tempered frequency of a (fractional) MIDI key.
#[inline]
pub fn key_hz(key: f32, a4: f32) -> f32 {
    a4 * ((key - 69.0) / 12.0).exp2()
}

/// Time constant for a 60 dB decay in `t60` seconds: the per-sample gain.
#[inline]
pub fn t60_gain(sr: f32, t60: f32) -> f32 {
    (-6.907_755 / (t60.max(1e-4) * sr)).exp()
}

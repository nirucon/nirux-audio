//! Small building blocks: a state-variable filter (trapezoidal, smooth
//! under modulation), one-poles, a fast sine, delay lines with fractional
//! reads, a two-tap pitch shifter and the seeded hash. Everything is
//! allocated in `new` and never on the audio thread.
use std::f32::consts::{PI, TAU};

pub use niruaudio::dsp::Noise;

/// A 0..1 value from the seed and a counter (reproducible).
pub fn unit(seed: u32, j: u64) -> f32 {
    niruaudio::music::unit(seed, j)
}

/// A fast sine of a phase in turns (0..1), error below 0.1 %.
#[inline]
pub fn sin_turns(p: f32) -> f32 {
    // Bhaskara-like parabola with a correction, on -0.5..0.5.
    let x = p - p.floor() - 0.5;
    let y = 8.0 * x * (2.0 * x.abs() - 1.0);
    0.225 * (y * y.abs() - y) + y
}

#[inline]
pub fn soft(x: f32) -> f32 {
    // A cheap tanh (Pade), exact enough below |x| 3 and bounded.
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// The final ceiling: linear below 0.7, then bending to 0.98.
#[inline]
pub fn ceiling(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.7 {
        return x;
    }
    let over = a - 0.7;
    let y = 0.7 + 0.28 * (over / 0.28) / (1.0 + over / 0.28);
    y.copysign(x)
}

pub fn db(d: f32) -> f32 {
    10f32.powf(d / 20.0)
}

pub fn midi_hz(n: f32) -> f32 {
    440.0 * ((n - 69.0) / 12.0).exp2()
}

/// A one-pole lowpass with its coefficient set from a frequency.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lp1 {
    pub y: f32,
    pub a: f32,
}

impl Lp1 {
    pub fn set(&mut self, sr: f32, hz: f32) {
        self.a = 1.0 - (-TAU * hz.clamp(1.0, sr * 0.45) / sr).exp();
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.y += (x - self.y) * self.a;
        self.y
    }
}

/// A coefficient for a one-pole that moves in `secs`.
pub fn coef(sr: f32, secs: f32) -> f32 {
    1.0 - (-1.0 / (secs.max(1e-4) * sr)).exp()
}

/// A state-variable filter (topology-preserving transform): low, band
/// (unity at its centre when taken as `k * band`) and notch outputs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    pub k: f32,
}

impl Svf {
    pub fn set(&mut self, sr: f32, hz: f32, q: f32) {
        let g = (PI * hz.clamp(10.0, sr * 0.45) / sr).tan();
        self.k = 1.0 / q.max(0.3);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }
    /// (low, band) for one sample.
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

/// A second-order highpass (two cascaded for the infrasound guard).
#[derive(Clone, Copy, Debug, Default)]
pub struct Hp2 {
    svf: Svf,
}

impl Hp2 {
    pub fn set(&mut self, sr: f32, hz: f32) {
        self.svf.set(sr, hz, std::f32::consts::FRAC_1_SQRT_2);
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let (lo, band) = self.svf.tick(x);
        x - lo - self.svf.k * band
    }
}

/// A delay line with a power-of-two buffer and fractional reads.
#[derive(Clone, Debug, Default)]
pub struct Delay {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}

impl Delay {
    pub fn new(max: usize) -> Self {
        let n = (max + 4).next_power_of_two();
        Delay {
            buf: vec![0.0; n],
            mask: n - 1,
            w: 0,
        }
    }
    pub fn len(&self) -> usize {
        self.buf.len()
    }
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.w = (self.w + 1) & self.mask;
        // Feedback tails end in true zeros, never in denormals.
        self.buf[self.w] = if x.abs() < 1e-20 { 0.0 } else { x };
    }
    /// The sample written `d` samples ago (d >= 1 after a push; linear).
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let d = d.clamp(0.0, (self.mask - 2) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.buf[(self.w.wrapping_sub(i)) & self.mask];
        let b = self.buf[(self.w.wrapping_sub(i + 1)) & self.mask];
        a + (b - a) * f
    }
    #[inline]
    pub fn read_int(&self, d: usize) -> f32 {
        self.buf[(self.w.wrapping_sub(d.min(self.mask))) & self.mask]
    }
    pub fn clear(&mut self) {
        self.buf.iter_mut().for_each(|v| *v = 0.0);
    }
}

/// A Schroeder allpass on its own short line.
#[derive(Clone, Debug, Default)]
pub struct Allpass {
    d: Delay,
    pub len: f32,
    pub g: f32,
}

impl Allpass {
    pub fn new(max: usize, g: f32) -> Self {
        Allpass {
            d: Delay::new(max),
            len: max as f32 * 0.5,
            g,
        }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let z = self.d.read(self.len - 1.0);
        let v = x + self.g * z;
        self.d.push(v);
        z - self.g * v
    }
    pub fn clear(&mut self) {
        self.d.clear();
    }
}

/// A two-tap pitch shifter: two reads sweeping through a window, faded
/// by a raised cosine so the seams never click.
#[derive(Clone, Debug, Default)]
pub struct Shifter {
    d: Delay,
    phase: f32,
    win: f32,
}

impl Shifter {
    pub fn new(win: usize) -> Self {
        Shifter {
            d: Delay::new(win * 2 + 8),
            phase: 0.0,
            win: win as f32,
        }
    }
    /// One sample shifted by `ratio` (below 1: lower).
    #[inline]
    pub fn tick(&mut self, x: f32, ratio: f32) -> f32 {
        self.d.push(x);
        // The read slides back through the window at (1 - ratio).
        self.phase = (self.phase + (1.0 - ratio) / self.win).rem_euclid(1.0);
        let p2 = (self.phase + 0.5).rem_euclid(1.0);
        let a = self.d.read(2.0 + self.phase * self.win);
        let b = self.d.read(2.0 + p2 * self.win);
        let wa = 0.5 - 0.5 * (TAU * self.phase).cos();
        let wb = 0.5 - 0.5 * (TAU * p2).cos();
        a * wa + b * wb
    }
    pub fn clear(&mut self) {
        self.d.clear();
    }
}

/// A slow smooth random walk (0..1 around a centre), seeded.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drift {
    pub v: f32,
    target: f32,
    seed: u32,
    n: u64,
}

impl Drift {
    pub fn new(seed: u32) -> Self {
        Drift {
            v: 0.0,
            target: 0.0,
            seed,
            n: 0,
        }
    }
    /// One control step of `dt` seconds at about `hz` changes a second;
    /// returns -1..1.
    pub fn step(&mut self, dt: f32, hz: f32) -> f32 {
        let a = (dt * hz * 3.0).min(1.0);
        self.v += (self.target - self.v) * a;
        if (self.v - self.target).abs() < 0.05 {
            self.n += 1;
            self.target = unit(self.seed, self.n) * 2.0 - 1.0;
        }
        self.v
    }
}

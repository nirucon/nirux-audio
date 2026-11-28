//! Small DSP pieces: delay lines, a TPT state-variable filter, one-poles,
//! slow random movement and soft limiting (copied from NIRUDARK's
//! `util.rs`), plus what NIRULOFI adds: a Hilbert pair for frequency
//! shifting, generated crackle, and filter helpers that open up as the
//! Amount macro goes to zero.
use niruaudio::dsp::{Biquad, Noise, Shape};

/// The engine works in sub-blocks of this many samples: controls are
/// smoothed and filters designed once per sub-block.
pub const SUB: usize = 32;

/// A rational tanh, exact at 0 and within 2 % up to |x| = 3 (NIRUDARK).
#[inline]
pub fn tanh_fast(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// Linear up to `knee`, then bends smoothly towards `knee + 0.5` (NIRUDARK).
#[inline]
pub fn soft_limit(x: f32, knee: f32) -> f32 {
    let a = x.abs();
    if a <= knee {
        x
    } else {
        let over = (a - knee) * 2.0;
        (knee + 0.5 * tanh_fast(over)).copysign(x)
    }
}

/// A uniform random number in 0..1 from the kit's noise.
#[inline]
pub fn rand01(n: &mut Noise) -> f32 {
    0.5 + 0.5 * n.next()
}

/// Log-frequency interpolation: `open` at `a` = 0, `target` at `a` = 1.
#[inline]
pub fn toward(open: f32, target: f32, a: f32) -> f32 {
    (open.ln() + (target.ln() - open.ln()) * a.clamp(0.0, 1.0)).exp()
}

/// A delay line of any length; `tap(0)` is the sample pushed last (NIRUDARK).
pub struct Line {
    pub buf: Vec<f32>,
    w: usize,
}

impl Line {
    pub fn new(len: usize) -> Self {
        Line {
            buf: vec![0.0; len.max(4)],
            w: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        self.w += 1;
        if self.w >= self.buf.len() {
            self.w = 0;
        }
        self.buf[self.w] = x;
    }

    #[inline]
    pub fn tap(&self, d: usize) -> f32 {
        let n = self.buf.len();
        let d = d.min(n - 1);
        let i = if d <= self.w {
            self.w - d
        } else {
            self.w + n - d
        };
        self.buf[i]
    }

    /// A fractional delay, linear interpolation.
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let d = d.clamp(0.0, (self.buf.len() - 3) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.tap(i);
        let b = self.tap(i + 1);
        a + (b - a) * f
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
        self.w = 0;
    }
}

/// A state-variable filter in the topology-preserving form (NIRUDARK).
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    pub k: f32,
    pub(crate) a1: f32,
    pub(crate) a2: f32,
    pub(crate) a3: f32,
    ic1: f32,
    ic2: f32,
}

impl Svf {
    pub fn set(&mut self, sr: f32, f: f32, q: f32) {
        let g = (std::f32::consts::PI * f.clamp(5.0, sr * 0.45) / sr).tan();
        self.k = 1.0 / q.max(0.05);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// Low-pass, band-pass (peak 1/k) and high-pass outputs.
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - self.k * v1 - v2)
    }

    /// The band-pass with 0 dB at its centre.
    #[inline]
    pub fn bp(&mut self, x: f32) -> f32 {
        let k = self.k;
        self.tick(x).1 * k
    }

    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

/// Eight TPT band-passes side by side (structure of arrays, so the
/// compiler can run them as vectors): the codec's sub-bands.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bank8 {
    a1: [f32; 8],
    a2: [f32; 8],
    a3: [f32; 8],
    k: [f32; 8],
    ic1: [f32; 8],
    ic2: [f32; 8],
}

impl Bank8 {
    pub fn set(&mut self, sr: f32, freqs: &[f32; 8], q: f32) {
        for (i, f) in freqs.iter().enumerate() {
            let mut s = Svf::default();
            s.set(sr, *f, q);
            self.a1[i] = s.a1;
            self.a2[i] = s.a2;
            self.a3[i] = s.a3;
            self.k[i] = s.k;
        }
    }

    /// The band-pass outputs (0 dB at each centre) for one sample.
    #[inline]
    pub fn bp(&mut self, x: f32, out: &mut [f32; 8]) {
        for i in 0..8 {
            let v3 = x - self.ic2[i];
            let v1 = self.a1[i] * self.ic1[i] + self.a2[i] * v3;
            let v2 = self.ic2[i] + self.a2[i] * self.ic1[i] + self.a3[i] * v3;
            self.ic1[i] = 2.0 * v1 - self.ic1[i];
            self.ic2[i] = 2.0 * v2 - self.ic2[i];
            out[i] = v1 * self.k[i];
        }
    }

    pub fn reset(&mut self) {
        self.ic1 = [0.0; 8];
        self.ic2 = [0.0; 8];
    }
}

/// A one-pole low-pass with a cutoff in Hz (NIRUDARK).
#[derive(Clone, Copy, Debug, Default)]
pub struct Lp1 {
    a: f32,
    pub z: f32,
}

impl Lp1 {
    pub fn set(&mut self, sr: f32, f: f32) {
        let f = f.clamp(1.0, sr * 0.49);
        self.a = 1.0 - (-std::f32::consts::TAU * f / sr).exp();
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }
    /// The high-pass that is left over.
    #[inline]
    pub fn hp(&mut self, x: f32) -> f32 {
        x - self.tick(x)
    }
}

/// A peak follower with attack and release times (NIRUDARK).
#[derive(Clone, Copy, Debug, Default)]
pub struct Env {
    att: f32,
    rel: f32,
    pub v: f32,
}

impl Env {
    pub fn new(sr: f32, attack_ms: f32, release_ms: f32) -> Self {
        Env {
            att: niruaudio::dsp::time_coef(sr, attack_ms),
            rel: niruaudio::dsp::time_coef(sr, release_ms),
            v: 0.0,
        }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let a = x.abs();
        let k = if a > self.v { self.att } else { self.rel };
        self.v += k * (a - self.v);
        if self.v < 1e-9 {
            self.v = 0.0;
        }
        self.v
    }
}

/// A slow random value (smoothed sample and hold) in -1..1 (NIRUDARK).
#[derive(Clone, Copy, Debug)]
pub struct Drift {
    noise: Noise,
    target: f32,
    pub v: f32,
    count: u32,
}

impl Drift {
    pub fn new(seed: u32) -> Self {
        Drift {
            noise: Noise::new(seed),
            target: 0.0,
            v: 0.0,
            count: 0,
        }
    }
    /// Advance by `n` samples at once (called per sub-block): a new target
    /// every `period` samples, reached with the one-pole coefficient `k`
    /// (per sub-block).
    #[inline]
    pub fn tick_n(&mut self, n: u32, period: u32, k: f32) -> f32 {
        if self.count <= n {
            self.target = self.noise.next();
            self.count = period.max(n + 1);
        }
        self.count -= n;
        self.v += k * (self.target - self.v);
        self.v
    }
}

/// Two chains of all-passes whose outputs are 90 degrees apart over most
/// of the band (Olli Niemitalo's polyphase IIR Hilbert pair): `I` and `Q`
/// for single-sideband frequency shifting.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hilbert {
    x1: [f32; 8],
    x2: [f32; 8],
    y1: [f32; 8],
    y2: [f32; 8],
    q_delay: f32,
}

const HIL_A: [f32; 4] = [0.692_387_8, 0.936_065_43, 0.988_229_5, 0.998_748_84];
const HIL_B: [f32; 4] = [0.402_192_12, 0.856_171_1, 0.972_290_95, 0.995_288_5];

impl Hilbert {
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32) {
        let mut a = x;
        for (k, c) in HIL_A.iter().enumerate() {
            let c2 = c * c;
            let y = c2 * (a + self.y2[k]) - self.x2[k];
            self.x2[k] = self.x1[k];
            self.x1[k] = a;
            self.y2[k] = self.y1[k];
            self.y1[k] = y;
            a = y;
        }
        let mut b = x;
        for (k, c) in HIL_B.iter().enumerate() {
            let j = k + 4;
            let c2 = c * c;
            let y = c2 * (b + self.y2[j]) - self.x2[j];
            self.x2[j] = self.x1[j];
            self.x1[j] = b;
            self.y2[j] = self.y1[j];
            self.y1[j] = y;
            b = y;
        }
        // The first chain is the one delayed by a sample.
        let i = self.q_delay;
        self.q_delay = a;
        (i, b)
    }

    pub fn reset(&mut self) {
        *self = Hilbert::default();
    }
}

/// Generated surface noise: ticks (many small, a few big: the size is
/// drawn from a power law) and pops (rare, low and round). Driven by a
/// xorshift generator, so it never repeats audibly.
#[derive(Clone, Copy, Debug)]
pub struct Crackle {
    pub rng: Noise,
    tick: f32,
    pop: f32,
    shape: Lp1,
    low: Lp1,
    pop_lp: Lp1,
    pop_dc: Lp1,
    tick_decay: f32,
    pop_decay: f32,
    /// The largest event of the last stretch (for the display).
    pub spark: f32,
}

impl Crackle {
    pub fn new(sr: f32, seed: u32) -> Self {
        let mut shape = Lp1::default();
        shape.set(sr, 7000.0);
        let mut low = Lp1::default();
        low.set(sr, 700.0);
        let mut pop_lp = Lp1::default();
        pop_lp.set(sr, 1600.0);
        let mut pop_dc = Lp1::default();
        pop_dc.set(sr, 60.0);
        Crackle {
            rng: Noise::new(seed),
            tick: 0.0,
            pop: 0.0,
            shape,
            low,
            pop_lp,
            pop_dc,
            tick_decay: (-1.0 / (0.00007 * sr)).exp(),
            pop_decay: (-1.0 / (0.0009 * sr)).exp(),
            spark: 0.0,
        }
    }

    /// One sample. `p_tick` and `p_pop` are chances per sample, `amp` the
    /// level of the biggest tick, `pop_amp` of the biggest pop.
    #[inline]
    pub fn next(&mut self, p_tick: f32, amp: f32, p_pop: f32, pop_amp: f32) -> f32 {
        let u = rand01(&mut self.rng);
        if u < p_tick {
            // Reuse the draw: below p_tick it is uniform in 0..p_tick.
            let v = rand01(&mut self.rng);
            let size = v * v * v * amp;
            let s = if self.rng.next() > 0.0 { size } else { -size };
            self.tick += s;
            self.spark = self.spark.max(size / amp.max(1e-9));
        } else if u > 1.0 - p_pop {
            let v = rand01(&mut self.rng);
            let size = (0.3 + 0.7 * v) * pop_amp;
            self.pop += if self.rng.next() > 0.0 { size } else { -size };
            self.spark = 1.0;
        }
        self.tick *= self.tick_decay;
        self.pop *= self.pop_decay;
        // Keep the decays out of the denormal range.
        if self.tick.abs() < 1e-12 {
            self.tick = 0.0;
        }
        if self.pop.abs() < 1e-12 {
            self.pop = 0.0;
        }
        let t = self.shape.tick(self.tick);
        let t = t - self.low.tick(t);
        let p = self.pop_lp.tick(self.pop);
        t + p - self.pop_dc.tick(p)
    }

    pub fn reset(&mut self) {
        self.tick = 0.0;
        self.pop = 0.0;
        self.shape.z = 0.0;
        self.low.z = 0.0;
        self.pop_lp.z = 0.0;
        self.pop_dc.z = 0.0;
        self.spark = 0.0;
    }
}

/// A chain of up to two biquads designed together (a 12 or 24 dB/oct
/// edge), skipped when it is wide open.
#[derive(Clone, Copy, Debug, Default)]
pub struct Edge {
    f: [Biquad; 2],
    pub stages: u8,
}

impl Edge {
    /// `stages` 0 bypasses. Butterworth Qs for two stages.
    pub fn design(&mut self, shape: Shape, sr: f32, freq: f32, stages: u8) {
        self.stages = stages;
        match stages {
            1 => self.f[0].design(shape, sr, freq, 0.707, 0.0),
            2 => {
                self.f[0].design(shape, sr, freq, 0.541, 0.0);
                self.f[1].design(shape, sr, freq, 1.307, 0.0);
            }
            _ => {}
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        match self.stages {
            1 => self.f[0].tick(x),
            2 => {
                let y = self.f[0].tick(x);
                self.f[1].tick(y)
            }
            _ => x,
        }
    }

    pub fn reset(&mut self) {
        self.f[0].reset();
        self.f[1].reset();
    }
}

/// A peaking bell that is skipped at 0 dB.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bell {
    f: Biquad,
    on: bool,
}

impl Bell {
    pub fn design(&mut self, sr: f32, freq: f32, q: f32, db: f32) {
        self.on = db.abs() > 0.05;
        if self.on {
            self.f.design(Shape::Peak, sr, freq, q, db);
        }
    }

    pub fn design_shape(&mut self, shape: Shape, sr: f32, freq: f32, q: f32, db: f32) {
        self.on = db.abs() > 0.05;
        if self.on {
            self.f.design(shape, sr, freq, q, db);
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        if self.on {
            self.f.tick(x)
        } else {
            x
        }
    }

    pub fn reset(&mut self) {
        self.f.reset();
    }
}

/// A small integer hash (for repeatable random choices from a seed and a
/// position).
#[inline]
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// A hash as a number in 0..1.
#[inline]
pub fn hash01(x: u32) -> f32 {
    (hash(x) >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_delay_exactly() {
        let mut l = Line::new(10);
        for i in 0..20 {
            l.push(i as f32);
        }
        assert_eq!(l.tap(0), 19.0);
        assert_eq!(l.tap(3), 16.0);
        assert!((l.read(2.5) - 16.5).abs() < 1e-6);
    }

    #[test]
    fn hilbert_outputs_are_in_quadrature() {
        let sr = 48000.0;
        for f in [300.0f32, 1000.0, 3000.0, 8000.0] {
            let mut h = Hilbert::default();
            let (mut ii, mut qq, mut iq) = (0.0f64, 0.0f64, 0.0f64);
            for n in 0..48000 {
                let x = (std::f32::consts::TAU * f * n as f32 / sr).sin();
                let (i, q) = h.tick(x);
                if n > 4800 {
                    ii += (i * i) as f64;
                    qq += (q * q) as f64;
                    iq += (i * q) as f64;
                }
            }
            // Equal level and no correlation: 90 degrees apart.
            assert!((ii / qq - 1.0).abs() < 0.02, "{f}: {}", ii / qq);
            assert!((iq / ii).abs() < 0.03, "{f}: {}", iq / ii);
        }
    }

    #[test]
    fn crackle_is_bounded_and_sparse() {
        let mut c = Crackle::new(48000.0, 5);
        let mut peak = 0.0f32;
        let mut sum = 0.0f64;
        for _ in 0..96000 {
            let x = c.next(20.0 / 48000.0, 0.5, 0.5 / 48000.0, 0.5);
            peak = peak.max(x.abs());
            sum += (x * x) as f64;
        }
        assert!(peak < 1.5 && peak > 0.01, "{peak}");
        assert!((sum / 96000.0).sqrt() < 0.05);
    }

    #[test]
    fn hashes_spread() {
        let mean: f32 = (0..10000).map(hash01).sum::<f32>() / 10000.0;
        assert!((mean - 0.5).abs() < 0.02);
    }
}

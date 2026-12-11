//! Small building blocks: curves, random sources, slow random walks, the
//! state-variable filter, a band-limited sawtooth and the resonator bank
//! that gives the choir its vowels and the strings their bodies.
//! `soft`, `ceiling`, `fract`, `sin01`, `sin_t`, `hash32`, `Rng` and `Walk`
//! are copied from NIRUDRONE (plugins/nirudrone/src/dsp.rs, itself from
//! NIRUSAMPLE, NIRUSYNTH, NIRUTAPE, NIRUDELAY and NIRUFX); the SVF is
//! NIRUSYNTH's (Andrew Simper's form).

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
}

/// A slow random walk in 0..1: smooth (smoothstep) glides between random
/// points, each glide taking a random time around `period`.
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

    /// The walk as -1..1.
    #[inline]
    pub fn bi(&self) -> f32 {
        2.0 * self.v - 1.0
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
    /// Returns (low, band). The band output peaks at 1 / k.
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
    pub fn energy(&self) -> f32 {
        self.ic1.abs() + self.ic2.abs()
    }
}

/// The PolyBLEP correction for a sawtooth at phase `t` (0..1) with phase
/// step `dt` (Valimaki and Huovilainen): it rounds off the jump so the
/// wave is nearly free of aliasing.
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

/// The one-pole low-pass coefficient for `fc` Hz (a cheap form of
/// 1 - exp(-2 pi fc / sr), exact enough below a quarter of the rate).
#[inline]
pub fn one_pole(sr: f32, fc: f32) -> f32 {
    let w = std::f32::consts::TAU * fc.clamp(1.0, 0.24 * sr) / sr;
    w / (1.0 + w)
}

/// The most bands a resonator bank has.
pub const NBAND: usize = 6;

/// One band: centre (Hz), bandwidth (Hz), linear gain.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Band {
    pub f: f32,
    pub bw: f32,
    pub g: f32,
}

/// Parallel band-passes and a direct path, each band normalised to its
/// gain at the centre: the vowel of one group of singers, or the body of
/// one desk of strings. Linear, so every note of a section shares it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bank {
    svf: [Svf; NBAND],
    c: [[f32; 4]; NBAND],
    g: [f32; NBAND],
    pub bands: usize,
    pub direct: f32,
    /// The input low-pass state (the voice's spectral tilt).
    lp: f32,
    pub lp_a: f32,
    /// A high-pass branch (sul ponticello): coefficients, state and mix.
    hp: Svf,
    hp_c: [f32; 4],
    pub hp_mix: f32,
    pub bands_now: [Band; NBAND],
}

impl Bank {
    /// Set the bands (call at control rate).
    pub fn set(&mut self, sr: f32, bands: &[Band]) {
        let n = bands.len().min(NBAND);
        self.bands = n;
        for (i, b) in bands.iter().take(n).enumerate() {
            let f = b.f.clamp(30.0, 0.42 * sr);
            let k = (b.bw.max(8.0) / f).clamp(0.004, 2.0);
            self.c[i] = svf_coefs(sr, f, k);
            // The band output peaks at 1/k: normalise to the gain. Every
            // other band is inverted, so neighbours add between their
            // centres instead of cancelling (as in Klatt's parallel
            // formant synthesizer).
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            self.g[i] = b.g * k * sign;
            self.bands_now[i] = Band {
                f,
                bw: b.bw,
                g: b.g,
            };
        }
    }

    pub fn set_hp(&mut self, sr: f32, fc: f32, mix: f32) {
        self.hp_c = svf_coefs(sr, fc, 0.9);
        self.hp_mix = mix;
    }

    pub fn reset(&mut self) {
        for s in self.svf.iter_mut() {
            s.reset();
        }
        self.hp.reset();
        self.lp = 0.0;
    }

    /// Nearly silent inside.
    pub fn quiet(&self) -> bool {
        self.svf[..self.bands].iter().all(|s| s.energy() < 1e-7)
            && self.hp.energy() < 1e-7
            && self.lp.abs() < 1e-7
    }

    /// Filter `x` and add it to `l`, `r` with the gains `gl`, `gr`.
    #[inline]
    pub fn process(&mut self, x: &[f32], gl: f32, gr: f32, l: &mut [f32], r: &mut [f32]) {
        let n = x.len().min(l.len()).min(r.len());
        let bands = self.bands;
        for i in 0..n {
            self.lp += self.lp_a * (x[i] - self.lp);
            let s = self.lp;
            let mut y = s * self.direct;
            for b in 0..bands {
                let (_, bp) = self.svf[b].tick(s, &self.c[b]);
                y += bp * self.g[b];
            }
            if self.hp_mix > 0.0 {
                let (lo, bp) = self.hp.tick(s, &self.hp_c);
                let hi = s - lo - 0.9 * bp;
                y += (hi * 2.2 - y) * self.hp_mix;
            }
            l[i] += y * gl;
            r[i] += y * gr;
        }
    }

    /// The bank's gain at `f` Hz (for the display), without the tilt.
    pub fn response(bands: &[Band], direct: f32, f: f32) -> f32 {
        let mut re = direct;
        let mut im = 0.0;
        for (i, b) in bands.iter().enumerate() {
            let g = if i % 2 == 0 { b.g } else { -b.g };
            // A band-pass normalised to its centre: 1 / (1 + jQ(f/fc - fc/f)).
            let q = b.f / b.bw.max(8.0);
            let d = q * (f / b.f - b.f / f);
            let den = 1.0 + d * d;
            re += g / den;
            im -= g * d / den;
        }
        (re * re + im * im).sqrt()
    }
}

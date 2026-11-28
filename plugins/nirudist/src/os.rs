//! 2x, 4x and 8x oversampling for the clipping stages, four lanes at once
//! (wet left and right, dry left and right), so the dry path runs through
//! exactly the same filters as the wet one and stays phase aligned, and the
//! compiler can run the lanes side by side.
//!
//! The filters are the kit's polyphase IIR half-bands
//! (`niruaudio::dsp::oversample`, after Laurent de Soras' HIIR: two chains
//! of first-order all-passes), with the kit's coefficient design; this file
//! only adds the lanes and a third stage for 8x. Minimum phase: nothing is
//! delayed on purpose (see `tests::latency_is_zero_and_group_delay_small`).
//!
//! Also here: stereo biquads (the kit's RBJ designs, two channels sharing
//! the coefficients) and first-order antiderivative anti-aliasing (ADAA).
use niruaudio::dsp::oversample::halfband_coefs;
use niruaudio::dsp::Shape;

pub const LANES: usize = 4;
pub type V = [f32; LANES];

/// One all-pass chain of the polyphase pair, `N` sections.
#[derive(Clone, Copy, Debug)]
struct Chain<const N: usize> {
    c: [f32; N],
    x: [V; N],
    y: [V; N],
}

impl<const N: usize> Chain<N> {
    fn new(coefs: &[f64]) -> Self {
        let mut c = [0.0; N];
        for (d, s) in c.iter_mut().zip(coefs) {
            *d = *s as f32;
        }
        Chain {
            c,
            x: [[0.0; LANES]; N],
            y: [[0.0; LANES]; N],
        }
    }

    #[inline]
    fn tick(&mut self, mut v: V) -> V {
        for i in 0..N {
            let c = self.c[i];
            let mut y = [0.0; LANES];
            for l in 0..LANES {
                y[l] = (v[l] - self.y[i][l]) * c + self.x[i][l];
            }
            self.x[i] = v;
            self.y[i] = y;
            v = y;
        }
        v
    }

    fn reset(&mut self) {
        self.x = [[0.0; LANES]; N];
        self.y = [[0.0; LANES]; N];
    }
}

/// A 2x half-band stage with `N` all-passes per chain (2N coefficients).
#[derive(Clone, Copy, Debug)]
struct Half<const N: usize> {
    up_a: Chain<N>,
    up_b: Chain<N>,
    dn_a: Chain<N>,
    dn_b: Chain<N>,
}

impl<const N: usize> Half<N> {
    fn new(transition: f64) -> Self {
        let coefs = halfband_coefs(2 * N, transition);
        let even: Vec<f64> = coefs.iter().step_by(2).copied().collect();
        let odd: Vec<f64> = coefs.iter().skip(1).step_by(2).copied().collect();
        Half {
            up_a: Chain::new(&even),
            up_b: Chain::new(&odd),
            dn_a: Chain::new(&even),
            dn_b: Chain::new(&odd),
        }
    }

    #[inline]
    fn up(&mut self, x: V) -> [V; 2] {
        [self.up_a.tick(x), self.up_b.tick(x)]
    }

    #[inline]
    fn down(&mut self, s: [V; 2]) -> V {
        let a = self.dn_a.tick(s[1]);
        let b = self.dn_b.tick(s[0]);
        let mut y = [0.0; LANES];
        for l in 0..LANES {
            y[l] = 0.5 * (a[l] + b[l]);
        }
        y
    }

    fn reset(&mut self) {
        self.up_a.reset();
        self.up_b.reset();
        self.dn_a.reset();
        self.dn_b.reset();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Os {
    factor: usize,
    // The first stage is steep (passband to ~20 kHz at 44.1/48 k), the
    // later ones only clear the stop band of the one before (as in the
    // kit's `Oversampler`).
    s1: Half<5>,
    s2: Half<3>,
    s3: Half<2>,
}

impl Os {
    pub fn new(factor: usize) -> Self {
        let mut o = Os {
            factor: 2,
            s1: Half::new(0.04),
            s2: Half::new(0.2),
            s3: Half::new(0.3),
        };
        o.set_factor(factor);
        o
    }

    pub fn set_factor(&mut self, f: usize) {
        let f = match f {
            0..=2 => 2,
            3..=5 => 4,
            _ => 8,
        };
        if f != self.factor {
            self.factor = f;
            self.reset();
        }
    }

    pub fn factor(&self) -> usize {
        self.factor
    }

    pub fn reset(&mut self) {
        self.s1.reset();
        self.s2.reset();
        self.s3.reset();
    }

    /// One frame through `f`, which runs `factor` times at the high rate.
    #[inline]
    pub fn process(&mut self, x: V, mut f: impl FnMut(V) -> V) -> V {
        let [a, b] = self.s1.up(x);
        match self.factor {
            2 => self.s1.down([f(a), f(b)]),
            4 => {
                let [a0, a1] = self.s2.up(a);
                let [b0, b1] = self.s2.up(b);
                let ya = self.s2.down([f(a0), f(a1)]);
                let yb = self.s2.down([f(b0), f(b1)]);
                self.s1.down([ya, yb])
            }
            _ => {
                let mut half = |s: V, s2: &mut Half<3>, s3: &mut Half<2>| {
                    let [p, q] = s2.up(s);
                    let [p0, p1] = s3.up(p);
                    let [q0, q1] = s3.up(q);
                    let yp = s3.down([f(p0), f(p1)]);
                    let yq = s3.down([f(q0), f(q1)]);
                    s2.down([yp, yq])
                };
                let ya = half(a, &mut self.s2, &mut self.s3);
                let yb = half(b, &mut self.s2, &mut self.s3);
                self.s1.down([ya, yb])
            }
        }
    }
}

/// A stereo biquad (transposed direct form II): one design, two channels.
/// The designs are the kit's (`niruaudio::dsp::Biquad`, RBJ cookbook).
#[derive(Clone, Copy, Debug)]
pub struct Bq2 {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl Default for Bq2 {
    fn default() -> Self {
        Bq2 {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }
}

impl Bq2 {
    pub fn design(&mut self, shape: Shape, sr: f32, freq: f32, q: f32, gain_db: f32) {
        use std::f64::consts::PI;
        let sr = sr as f64;
        let f = (freq as f64).clamp(5.0, sr * 0.49);
        let w = 2.0 * PI * f / sr;
        let (s, c) = w.sin_cos();
        let q = (q as f64).max(0.05);
        let alpha = s / (2.0 * q);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::LowPass => (
                (1.0 - c) / 2.0,
                1.0 - c,
                (1.0 - c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            Shape::HighPass => (
                (1.0 + c) / 2.0,
                -(1.0 + c),
                (1.0 + c) / 2.0,
                1.0 + alpha,
                -2.0 * c,
                1.0 - alpha,
            ),
            Shape::Peak => (
                1.0 + alpha * a,
                -2.0 * c,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * c,
                1.0 - alpha / a,
            ),
            Shape::LowShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * c + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                    a * ((a + 1.0) - (a - 1.0) * c - sq),
                    (a + 1.0) + (a - 1.0) * c + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * c),
                    (a + 1.0) + (a - 1.0) * c - sq,
                )
            }
            Shape::HighShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * c + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                    a * ((a + 1.0) + (a - 1.0) * c - sq),
                    (a + 1.0) - (a - 1.0) * c + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * c),
                    (a + 1.0) - (a - 1.0) * c - sq,
                )
            }
        };
        self.b0 = (b0 / a0) as f32;
        self.b1 = (b1 / a0) as f32;
        self.b2 = (b2 / a0) as f32;
        self.a1 = (a1 / a0) as f32;
        self.a2 = (a2 / a0) as f32;
    }

    pub fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }

    #[inline]
    pub fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        let mut y = [0.0; 2];
        for k in 0..2 {
            y[k] = self.b0 * x[k] + self.z1[k];
            self.z1[k] = self.b1 * x[k] - self.a1 * y[k] + self.z2[k];
            self.z2[k] = self.b2 * x[k] - self.a2 * y[k];
        }
        y
    }
}

/// A stereo one-pole low-pass with a shared coefficient.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lp2 {
    pub a: f32,
    pub z: [f32; 2],
}

impl Lp2 {
    pub fn set_freq(&mut self, sr: f32, f: f32) {
        let f = f.clamp(1.0, sr * 0.45);
        self.a = 1.0 - (-std::f32::consts::TAU * f / sr).exp();
    }

    #[inline]
    pub fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        for k in 0..2 {
            self.z[k] += self.a * (x[k] - self.z[k]);
        }
        self.z
    }
}

/// First-order antiderivative anti-aliasing: the clipper's output is the
/// mean of the curve between two input samples, (F(x1) - F(x0)) / (x1 - x0),
/// which removes much of what would fold back (Parker, Zavalishin, Le
/// Bivic: "Reducing the aliasing of nonlinear waveshaping using continuous-
/// time convolution", DAFx 2016). Half a sample (at the high rate) of delay.
#[derive(Clone, Copy, Debug, Default)]
pub struct Adaa {
    x: f64,
    f: f64,
    primed: bool,
}

impl Adaa {
    /// `big_f` is the antiderivative of `f`.
    #[inline]
    pub fn run(&mut self, x: f32, big_f: impl Fn(f64) -> f64, f: impl Fn(f64) -> f64) -> f32 {
        let x = x as f64;
        let fx = big_f(x);
        let dx = x - self.x;
        let y = if !self.primed {
            self.primed = true;
            f(x)
        } else if dx.abs() > 1e-7 {
            (fx - self.f) / dx
        } else {
            f(0.5 * (x + self.x))
        };
        self.x = x;
        self.f = fx;
        y as f32
    }

    pub fn reset(&mut self) {
        *self = Adaa::default();
    }
}

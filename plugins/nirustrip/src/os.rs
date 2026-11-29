//! 2x and 4x oversampling for both channels at once. The filters are the
//! kit's polyphase IIR half-bands (`niruaudio::dsp::oversample`, after
//! Laurent de Soras' HIIR) with the kit's coefficient design and the same
//! two stages as the kit's `Oversampler`: minimum phase, no added latency.
//!
//! The two all-pass chains of a half-band run as four lanes (left and
//! right of each chain, each lane with its own coefficients), and the
//! non-linear function gets two oversampled samples of both channels at
//! once, `[L0, R0, L1, R1]`, so the compiler can use 4-wide vectors.
use niruaudio::dsp::oversample::halfband_coefs;

pub type V = [f32; 2];
pub type V4 = [f32; 4];

#[derive(Clone, Copy, Debug)]
struct Chain4<const N: usize> {
    c: [V4; N],
    x: [V4; N],
    y: [V4; N],
}

impl<const N: usize> Chain4<N> {
    /// Lanes 0 and 1 use `a`, lanes 2 and 3 use `b`.
    fn new(a: &[f64], b: &[f64]) -> Self {
        let mut c = [[0.0; 4]; N];
        for i in 0..N {
            c[i] = [a[i] as f32, a[i] as f32, b[i] as f32, b[i] as f32];
        }
        Chain4 {
            c,
            x: [[0.0; 4]; N],
            y: [[0.0; 4]; N],
        }
    }

    #[inline]
    fn tick(&mut self, mut v: V4) -> V4 {
        // y = (v - y1) * c + x1 = c * v + (x1 - c * y1): the part in
        // brackets needs only the old state, so it is computed first and
        // a single multiply-add per section stays on the signal's path.
        let mut t = [[0.0; 4]; N];
        for i in 0..N {
            for l in 0..4 {
                t[i][l] = self.x[i][l] - self.c[i][l] * self.y[i][l];
            }
        }
        for i in 0..N {
            let mut y = [0.0; 4];
            for l in 0..4 {
                y[l] = self.c[i][l] * v[l] + t[i][l];
            }
            self.x[i] = v;
            self.y[i] = y;
            v = y;
        }
        v
    }

    fn reset(&mut self) {
        self.x = [[0.0; 4]; N];
        self.y = [[0.0; 4]; N];
    }
}

/// One 2x half-band stage with `N` coefficients per all-pass chain.
#[derive(Clone, Copy, Debug)]
struct Half<const N: usize> {
    up: Chain4<N>,
    down: Chain4<N>,
}

impl<const N: usize> Half<N> {
    fn new(transition: f64) -> Self {
        let coefs = halfband_coefs(N * 2, transition);
        let even: Vec<f64> = coefs.iter().step_by(2).copied().collect();
        let odd: Vec<f64> = coefs.iter().skip(1).step_by(2).copied().collect();
        Half {
            up: Chain4::new(&even, &odd),
            down: Chain4::new(&even, &odd),
        }
    }

    /// One stereo sample in, two out: `[L0, R0, L1, R1]`.
    #[inline]
    fn up(&mut self, x: V) -> V4 {
        self.up.tick([x[0], x[1], x[0], x[1]])
    }

    /// Two stereo samples `[L0, R0, L1, R1]` in, one out.
    #[inline]
    fn down(&mut self, s: V4) -> V {
        let y = self.down.tick([s[2], s[3], s[0], s[1]]);
        [0.5 * (y[0] + y[2]), 0.5 * (y[1] + y[3])]
    }

    fn reset(&mut self) {
        self.up.reset();
        self.down.reset();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Os {
    factor: usize,
    // As the kit: a steep first stage, a light second one.
    s1: Half<5>,
    s2: Half<2>,
}

impl Os {
    pub fn new(factor: usize) -> Self {
        let mut o = Os {
            factor: 2,
            s1: Half::new(0.04),
            s2: Half::new(0.25),
        };
        o.set_factor(factor);
        o
    }

    pub fn set_factor(&mut self, f: usize) {
        let f = if f >= 4 { 4 } else { 2 };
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
    }

    /// One stereo sample through `f`, which gets two oversampled stereo
    /// samples at a time (`factor / 2` calls).
    #[inline]
    pub fn process(&mut self, x: V, mut f: impl FnMut(V4) -> V4) -> V {
        let u = self.s1.up(x);
        if self.factor == 2 {
            self.s1.down(f(u))
        } else {
            let a = self.s2.up([u[0], u[1]]);
            let ya = self.s2.down(f(a));
            let b = self.s2.up([u[2], u[3]]);
            let yb = self.s2.down(f(b));
            self.s1.down([ya[0], ya[1], yb[0], yb[1]])
        }
    }

    /// Block form, for running a slice in passes: up-sample `x` into
    /// `out` (`factor / 2` stereo pairs per input sample).
    #[inline]
    pub fn up_block(&mut self, x: &[V], out: &mut [V4]) {
        if self.factor == 2 {
            for (o, v) in out.iter_mut().zip(x) {
                *o = self.s1.up(*v);
            }
        } else {
            for (k, v) in x.iter().enumerate() {
                let u = self.s1.up(*v);
                out[2 * k] = self.s2.up([u[0], u[1]]);
                out[2 * k + 1] = self.s2.up([u[2], u[3]]);
            }
        }
    }

    /// Block form: down-sample the pairs of `up_block` back into `out`.
    #[inline]
    pub fn down_block(&mut self, x: &[V4], out: &mut [V]) {
        if self.factor == 2 {
            for (o, v) in out.iter_mut().zip(x) {
                *o = self.s1.down(*v);
            }
        } else {
            for (k, o) in out.iter_mut().enumerate() {
                let a = self.s2.down(x[2 * k]);
                let b = self.s2.down(x[2 * k + 1]);
                *o = self.s1.down([a[0], a[1], b[0], b[1]]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::oversample::Oversampler;

    /// The same filters as the kit's oversampler: the same output.
    #[test]
    fn matches_the_kit() {
        for factor in [2, 4] {
            let mut kit = [Oversampler::new(), Oversampler::new()];
            for k in kit.iter_mut() {
                k.set_factor(factor);
            }
            let mut os = Os::new(factor);
            let mut worst = 0.0f32;
            for i in 0..4000 {
                let x = [
                    (i as f32 * 0.37).sin() * 0.7,
                    (i as f32 * 0.051).cos() * 0.5,
                ];
                let f = |v: f32| (v * 3.0).tanh();
                let a = [kit[0].process(x[0], f), kit[1].process(x[1], f)];
                let b = os.process(x, |v| v.map(f));
                worst = worst.max((a[0] - b[0]).abs()).max((a[1] - b[1]).abs());
            }
            assert!(worst < 1e-5, "{factor}x differs by {worst}");
        }
    }

    /// The block form gives the same as the sample form.
    #[test]
    fn blocks_match_samples() {
        for factor in [2, 4] {
            let mut a = Os::new(factor);
            let mut b = Os::new(factor);
            let x: Vec<V> = (0..64)
                .map(|i| [(i as f32 * 0.3).sin(), (i as f32 * 0.07).cos()])
                .collect();
            let f = |v: V4| v.map(|s| (s * 2.0).tanh());
            let ya: Vec<V> = x.iter().map(|v| a.process(*v, f)).collect();
            let mut up = vec![[0.0; 4]; 64 * factor / 2];
            b.up_block(&x, &mut up);
            for u in up.iter_mut() {
                *u = f(*u);
            }
            let mut yb = vec![[0.0; 2]; 64];
            b.down_block(&up, &mut yb);
            for (p, q) in ya.iter().zip(&yb) {
                assert!((p[0] - q[0]).abs() < 1e-6 && (p[1] - q[1]).abs() < 1e-6);
            }
        }
    }
}

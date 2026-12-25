//! 2x and 4x oversampling with polyphase IIR half-band filters (two chains
//! of first-order all-pass sections, after Laurent de Soras' HIIR design).
//! Minimum phase and only a few samples of group delay, so the plugins can
//! report zero latency in every quality mode.
use std::f64::consts::PI;

/// All-pass coefficients for a half-band filter with `n` coefficients and
/// the given transition bandwidth (fraction of the sample rate, < 0.5).
pub fn halfband_coefs(n: usize, transition: f64) -> Vec<f64> {
    let mut k = ((1.0 - transition * 2.0) * PI / 4.0).tan();
    k *= k;
    let kksqrt = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - kksqrt) / (1.0 + kksqrt);
    let e2 = e * e;
    let e4 = e2 * e2;
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let order = (n * 2 + 1) as f64;
    (0..n)
        .map(|index| {
            let c = (index + 1) as f64;
            let mut num = 0.0;
            let mut i = 0i32;
            let mut sign = 1.0;
            loop {
                let t = q.powi(i * (i + 1)) * ((i * 2 + 1) as f64 * c * PI / order).sin() * sign;
                num += t;
                sign = -sign;
                i += 1;
                if t.abs() <= 1e-100 || i > 200 {
                    break;
                }
            }
            num *= q.powf(0.25);
            let mut den = 0.0;
            let mut i = 1i32;
            let mut sign = -1.0;
            loop {
                let t = q.powi(i * i) * ((i * 2) as f64 * c * PI / order).cos() * sign;
                den += t;
                sign = -sign;
                i += 1;
                if t.abs() <= 1e-100 || i > 200 {
                    break;
                }
            }
            den = den * 2.0 + 1.0;
            let ww = num / den * 2.0;
            let wwsq = ww * ww;
            let x = ((1.0 - wwsq * k) * (1.0 - wwsq / k)).sqrt() / (1.0 + wwsq);
            (1.0 - x) / (1.0 + x)
        })
        .collect()
}

const MAX_COEFS: usize = 12;

/// One all-pass chain of the polyphase pair.
#[derive(Clone, Copy, Debug)]
struct Chain {
    c: [f32; MAX_COEFS / 2],
    x: [f32; MAX_COEFS / 2],
    y: [f32; MAX_COEFS / 2],
    n: usize,
}

impl Chain {
    fn new(coefs: &[f32]) -> Self {
        let mut c = [0.0; MAX_COEFS / 2];
        c[..coefs.len()].copy_from_slice(coefs);
        Chain {
            c,
            x: [0.0; MAX_COEFS / 2],
            y: [0.0; MAX_COEFS / 2],
            n: coefs.len(),
        }
    }

    /// The sections in order. The oversampler's lengths (5 in the first
    /// stage, 2 in the second) run unrolled: the same sums, no loop.
    #[inline]
    fn tick(&mut self, v: f32) -> f32 {
        match self.n {
            5 => self.tick_n::<5>(v),
            2 => self.tick_n::<2>(v),
            _ => self.tick_any(v),
        }
    }

    #[inline(always)]
    fn tick_n<const N: usize>(&mut self, mut v: f32) -> f32 {
        for i in 0..N {
            let y = (v - self.y[i]) * self.c[i] + self.x[i];
            self.x[i] = v;
            self.y[i] = y;
            v = y;
        }
        v
    }

    #[inline]
    fn tick_any(&mut self, mut v: f32) -> f32 {
        for i in 0..self.n.min(MAX_COEFS / 2) {
            let y = (v - self.y[i]) * self.c[i] + self.x[i];
            self.x[i] = v;
            self.y[i] = y;
            v = y;
        }
        v
    }

    fn reset(&mut self) {
        self.x = [0.0; MAX_COEFS / 2];
        self.y = [0.0; MAX_COEFS / 2];
    }
}

/// A 2x half-band stage: up (one sample in, two out) and down (two in, one out).
#[derive(Clone, Copy, Debug)]
pub struct HalfBand {
    up_a: Chain,
    up_b: Chain,
    dn_a: Chain,
    dn_b: Chain,
}

impl HalfBand {
    pub fn new(n: usize, transition: f64) -> Self {
        let n = n.clamp(2, MAX_COEFS) & !1;
        let coefs = halfband_coefs(n, transition);
        let even: Vec<f32> = coefs.iter().step_by(2).map(|&c| c as f32).collect();
        let odd: Vec<f32> = coefs.iter().skip(1).step_by(2).map(|&c| c as f32).collect();
        HalfBand {
            up_a: Chain::new(&even),
            up_b: Chain::new(&odd),
            dn_a: Chain::new(&even),
            dn_b: Chain::new(&odd),
        }
    }

    #[inline]
    pub fn up(&mut self, x: f32) -> [f32; 2] {
        [self.up_a.tick(x), self.up_b.tick(x)]
    }

    #[inline]
    pub fn down(&mut self, s: [f32; 2]) -> f32 {
        0.5 * (self.dn_a.tick(s[1]) + self.dn_b.tick(s[0]))
    }

    pub fn reset(&mut self) {
        self.up_a.reset();
        self.up_b.reset();
        self.dn_a.reset();
        self.dn_b.reset();
    }
}

/// Run a non-linear function at 1x, 2x or 4x the sample rate.
#[derive(Clone, Copy, Debug)]
pub struct Oversampler {
    factor: usize,
    s1: HalfBand,
    s2: HalfBand,
}

impl Oversampler {
    pub fn new() -> Self {
        Oversampler {
            factor: 1,
            // The first stage is steep (passband to ~20 kHz at 44.1/48 k),
            // the second only needs to clear the first's stop band.
            s1: HalfBand::new(10, 0.04),
            s2: HalfBand::new(4, 0.25),
        }
    }

    pub fn set_factor(&mut self, f: usize) {
        let f = match f {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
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
    }

    /// Process one sample through `f`, which is called `factor` times.
    #[inline]
    pub fn process(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        match self.factor {
            1 => f(x),
            2 => {
                let [a, b] = self.s1.up(x);
                self.s1.down([f(a), f(b)])
            }
            _ => {
                let [a, b] = self.s1.up(x);
                let [a0, a1] = self.s2.up(a);
                let [b0, b1] = self.s2.up(b);
                let ya = self.s2.down([f(a0), f(a1)]);
                let yb = self.s2.down([f(b0), f(b1)]);
                self.s1.down([ya, yb])
            }
        }
    }

    /// `process` split in two for work done a block at a time: `up`
    /// writes `factor` samples per input sample into `out` (in the order
    /// `process` calls its function), `down` takes them back. The same
    /// samples to the bit as `process`.
    #[inline]
    pub fn up_block(&mut self, x: &[f32], out: &mut [f32]) {
        match self.factor {
            1 => out[..x.len()].copy_from_slice(x),
            2 => {
                for (v, o) in x.iter().zip(out.chunks_exact_mut(2)) {
                    let [a, b] = self.s1.up(*v);
                    o[0] = a;
                    o[1] = b;
                }
            }
            _ => {
                for (v, o) in x.iter().zip(out.chunks_exact_mut(4)) {
                    let [a, b] = self.s1.up(*v);
                    let [a0, a1] = self.s2.up(a);
                    let [b0, b1] = self.s2.up(b);
                    o[0] = a0;
                    o[1] = a1;
                    o[2] = b0;
                    o[3] = b1;
                }
            }
        }
    }

    /// See `up_block`: `inp` holds `factor` samples per output sample.
    #[inline]
    pub fn down_block(&mut self, inp: &[f32], out: &mut [f32]) {
        match self.factor {
            1 => {
                let n = out.len();
                out.copy_from_slice(&inp[..n]);
            }
            2 => {
                for (o, s) in out.iter_mut().zip(inp.chunks_exact(2)) {
                    *o = self.s1.down([s[0], s[1]]);
                }
            }
            _ => {
                for (o, s) in out.iter_mut().zip(inp.chunks_exact(4)) {
                    let ya = self.s2.down([s[0], s[1]]);
                    let yb = self.s2.down([s[2], s[3]]);
                    *o = self.s1.down([ya, yb]);
                }
            }
        }
    }
}

/// Four all-pass chains run side by side (one SIMD lane each): the two
/// chains of a half-band stage for the left and the right channel.
#[derive(Clone, Copy, Debug)]
struct Quad {
    c: [[f32; 4]; MAX_COEFS / 2],
    x: [[f32; 4]; MAX_COEFS / 2],
    y: [[f32; 4]; MAX_COEFS / 2],
    n: usize,
}

impl Quad {
    /// Lanes `a, b, a, b` (the chains must be the same length).
    fn new(a: &Chain, b: &Chain) -> Self {
        debug_assert_eq!(a.n, b.n);
        let mut c = [[0.0; 4]; MAX_COEFS / 2];
        for (i, ci) in c.iter_mut().enumerate() {
            *ci = [a.c[i], b.c[i], a.c[i], b.c[i]];
        }
        Quad {
            c,
            x: [[0.0; 4]; MAX_COEFS / 2],
            y: [[0.0; 4]; MAX_COEFS / 2],
            n: a.n.min(b.n),
        }
    }

    /// `Chain::tick` in every lane: the same sums lane by lane.
    #[inline]
    fn tick(&mut self, v: [f32; 4]) -> [f32; 4] {
        match self.n {
            5 => self.tick_n::<5>(v),
            2 => self.tick_n::<2>(v),
            _ => self.tick_any(v),
        }
    }

    #[inline(always)]
    fn tick_n<const N: usize>(&mut self, mut v: [f32; 4]) -> [f32; 4] {
        for i in 0..N {
            let mut y = [0.0f32; 4];
            for k in 0..4 {
                y[k] = (v[k] - self.y[i][k]) * self.c[i][k] + self.x[i][k];
            }
            self.x[i] = v;
            self.y[i] = y;
            v = y;
        }
        v
    }

    #[inline]
    fn tick_any(&mut self, mut v: [f32; 4]) -> [f32; 4] {
        for i in 0..self.n.min(MAX_COEFS / 2) {
            let mut y = [0.0f32; 4];
            for k in 0..4 {
                y[k] = (v[k] - self.y[i][k]) * self.c[i][k] + self.x[i][k];
            }
            self.x[i] = v;
            self.y[i] = y;
            v = y;
        }
        v
    }

    fn reset(&mut self) {
        self.x = [[0.0; 4]; MAX_COEFS / 2];
        self.y = [[0.0; 4]; MAX_COEFS / 2];
    }
}

/// A `HalfBand` for both channels at once.
#[derive(Clone, Copy, Debug)]
struct HalfBand2 {
    up: Quad,
    dn: Quad,
}

impl HalfBand2 {
    fn new(n: usize, transition: f64) -> Self {
        let h = HalfBand::new(n, transition);
        HalfBand2 {
            up: Quad::new(&h.up_a, &h.up_b),
            dn: Quad::new(&h.dn_a, &h.dn_b),
        }
    }

    /// Left's two samples, then right's.
    #[inline]
    fn up(&mut self, x: [f32; 2]) -> [f32; 4] {
        self.up.tick([x[0], x[0], x[1], x[1]])
    }

    #[inline]
    fn down(&mut self, s: [f32; 4]) -> [f32; 2] {
        let y = self.dn.tick([s[1], s[0], s[3], s[2]]);
        [0.5 * (y[0] + y[1]), 0.5 * (y[2] + y[3])]
    }

    fn reset(&mut self) {
        self.up.reset();
        self.dn.reset();
    }
}

/// Two `Oversampler`s (left and right) run as one: the same samples to
/// the bit, with the two channels' filters in SIMD lanes side by side
/// instead of one long chain after another.
#[derive(Clone, Copy, Debug)]
pub struct Oversampler2 {
    factor: usize,
    s1: HalfBand2,
    s2: HalfBand2,
}

impl Oversampler2 {
    pub fn new() -> Self {
        Oversampler2 {
            factor: 1,
            s1: HalfBand2::new(10, 0.04),
            s2: HalfBand2::new(4, 0.25),
        }
    }

    pub fn set_factor(&mut self, f: usize) {
        let f = match f {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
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
    }

    /// `Oversampler::process` for both channels: `f(channel, v)` is called
    /// in the order each channel's own oversampler would call it.
    #[inline]
    pub fn process(&mut self, x: [f32; 2], mut f: impl FnMut(usize, f32) -> f32) -> [f32; 2] {
        match self.factor {
            1 => [f(0, x[0]), f(1, x[1])],
            2 => {
                let u = self.s1.up(x);
                let y = [f(0, u[0]), f(0, u[1]), f(1, u[2]), f(1, u[3])];
                self.s1.down(y)
            }
            _ => {
                // u = [a, b] of the left, then of the right.
                let u = self.s1.up(x);
                let ua = self.s2.up([u[0], u[2]]);
                let ub = self.s2.up([u[1], u[3]]);
                let fa = [f(0, ua[0]), f(0, ua[1])];
                let fb = [f(0, ub[0]), f(0, ub[1])];
                let ga = [f(1, ua[2]), f(1, ua[3])];
                let gb = [f(1, ub[2]), f(1, ub[3])];
                let ya = self.s2.down([fa[0], fa[1], ga[0], ga[1]]);
                let yb = self.s2.down([fb[0], fb[1], gb[0], gb[1]]);
                self.s1.down([ya[0], yb[0], ya[1], yb[1]])
            }
        }
    }

    /// `Oversampler::up_block` for both channels: `factor` samples per
    /// input sample into `ol` and `or`, the same samples to the bit as
    /// `process` hands its function.
    #[inline]
    pub fn up_block(&mut self, l: &[f32], r: &[f32], ol: &mut [f32], or: &mut [f32]) {
        let f = self.factor;
        for k in 0..l.len().min(r.len()) {
            let x = [l[k], r[k]];
            match f {
                1 => {
                    ol[k] = x[0];
                    or[k] = x[1];
                }
                2 => {
                    let u = self.s1.up(x);
                    ol[2 * k] = u[0];
                    ol[2 * k + 1] = u[1];
                    or[2 * k] = u[2];
                    or[2 * k + 1] = u[3];
                }
                _ => {
                    let u = self.s1.up(x);
                    let ua = self.s2.up([u[0], u[2]]);
                    let ub = self.s2.up([u[1], u[3]]);
                    ol[4 * k..4 * k + 4].copy_from_slice(&[ua[0], ua[1], ub[0], ub[1]]);
                    or[4 * k..4 * k + 4].copy_from_slice(&[ua[2], ua[3], ub[2], ub[3]]);
                }
            }
        }
    }

    /// See `up_block`.
    #[inline]
    pub fn down_block(&mut self, il: &[f32], ir: &[f32], l: &mut [f32], r: &mut [f32]) {
        let f = self.factor;
        for k in 0..l.len().min(r.len()) {
            let y = match f {
                1 => [il[k], ir[k]],
                2 => self
                    .s1
                    .down([il[2 * k], il[2 * k + 1], ir[2 * k], ir[2 * k + 1]]),
                _ => {
                    let (a, b) = (&il[4 * k..4 * k + 4], &ir[4 * k..4 * k + 4]);
                    let ya = self.s2.down([a[0], a[1], b[0], b[1]]);
                    let yb = self.s2.down([a[2], a[3], b[2], b[3]]);
                    self.s1.down([ya[0], yb[0], ya[1], yb[1]])
                }
            };
            l[k] = y[0];
            r[k] = y[1];
        }
    }
}

impl Default for Oversampler2 {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for Oversampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn blocks_match_process_to_the_bit() {
        let x: Vec<f32> = (0..300).map(|i| ((i as f32) * 0.37).sin() * 0.8).collect();
        let shape = |v: f32| (2.0 * v).tanh();
        for factor in [1, 2, 4] {
            let mut a = Oversampler::new();
            let mut b = Oversampler::new();
            a.set_factor(factor);
            b.set_factor(factor);
            let want: Vec<f32> = x.iter().map(|v| a.process(*v, shape)).collect();
            let mut up = vec![0.0; x.len() * factor];
            b.up_block(&x, &mut up);
            for v in &mut up {
                *v = shape(*v);
            }
            let mut got = vec![0.0; x.len()];
            b.down_block(&up, &mut got);
            assert_eq!(want, got, "factor {factor}");
            let mut c = Oversampler2::new();
            let mut d = Oversampler2::new();
            c.set_factor(factor);
            d.set_factor(factor);
            let r: Vec<f32> = x.iter().map(|v| -0.5 * v).collect();
            let want2: Vec<[f32; 2]> = x
                .iter()
                .zip(&r)
                .map(|(l, r)| c.process([*l, *r], |_, v| shape(v)))
                .collect();
            let (mut ul, mut ur) = (vec![0.0; x.len() * factor], vec![0.0; x.len() * factor]);
            d.up_block(&x, &r, &mut ul, &mut ur);
            for v in ul.iter_mut().chain(ur.iter_mut()) {
                *v = shape(*v);
            }
            let (mut gl, mut gr) = (vec![0.0; x.len()], vec![0.0; x.len()]);
            d.down_block(&ul, &ur, &mut gl, &mut gr);
            let got2: Vec<[f32; 2]> = gl.iter().zip(&gr).map(|(a, b)| [*a, *b]).collect();
            assert_eq!(want2, got2, "factor {factor} (two channels)");
        }
    }

    #[test]
    fn coefficients_are_stable_allpasses() {
        let c = halfband_coefs(10, 0.04);
        assert_eq!(c.len(), 10);
        for w in c.windows(2) {
            assert!(w[0] < w[1], "{c:?}");
        }
        assert!(c.iter().all(|&x| x > 0.0 && x < 1.0), "{c:?}");
    }

    /// A low tone passes through up/down unchanged in level.
    #[test]
    fn passband_is_flat() {
        for factor in [2, 4] {
            let mut os = Oversampler::new();
            os.set_factor(factor);
            for freq in [100.0, 1000.0, 10000.0, 18000.0] {
                let sr = 48000.0;
                let n = 9600;
                let input: Vec<f32> = (0..n)
                    .map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sr).sin() * 0.5)
                    .collect();
                let out: Vec<f32> = input.iter().map(|&x| os.process(x, |v| v)).collect();
                let g = rms(&out[4800..]) / rms(&input[4800..]);
                assert!((g - 1.0).abs() < 0.03, "{factor}x {freq} Hz gain {g}");
            }
        }
    }

    /// The stereo oversampler gives each channel's own samples to the bit.
    #[test]
    fn stereo_matches_two_monos() {
        let curve = |v: f32| (v * 1.7).clamp(-1.0, 1.0) - 0.1 * v * v;
        for factor in [1, 2, 4] {
            let mut m = [Oversampler::new(), Oversampler::new()];
            let mut st = Oversampler2::new();
            for o in m.iter_mut() {
                o.set_factor(factor);
            }
            st.set_factor(factor);
            // A stateful f: its calls must come in each channel's order.
            let mut acc = [0.0f32; 2];
            let mut acc2 = [0.0f32; 2];
            for i in 0..5000 {
                let x = [(i as f32 * 0.37).sin(), (i as f32 * 0.051).cos() * 1.3];
                let want = [
                    m[0].process(x[0], |v| {
                        acc[0] = 0.9 * acc[0] + v;
                        curve(v + 0.01 * acc[0])
                    }),
                    m[1].process(x[1], |v| {
                        acc[1] = 0.9 * acc[1] + v;
                        curve(v + 0.01 * acc[1])
                    }),
                ];
                let got = st.process(x, |c, v| {
                    acc2[c] = 0.9 * acc2[c] + v;
                    curve(v + 0.01 * acc2[c])
                });
                assert_eq!(
                    want.map(f32::to_bits),
                    got.map(f32::to_bits),
                    "{factor}x at {i}"
                );
            }
        }
    }

    /// A tone made above the original Nyquist inside the oversampled
    /// domain must not fold back: the down filter removes it.
    #[test]
    fn stopband_rejects_images() {
        let mut hb = HalfBand::new(10, 0.04);
        let sr2 = 96000.0;
        let freq = 36000.0; // above 24 kHz: would alias to 12 kHz
        let n = 20000;
        let mut out = Vec::new();
        for i in 0..n {
            let t0 = (2 * i) as f32 / sr2;
            let t1 = (2 * i + 1) as f32 / sr2;
            let s = [
                (2.0 * std::f32::consts::PI * freq * t0).sin(),
                (2.0 * std::f32::consts::PI * freq * t1).sin(),
            ];
            out.push(hb.down(s));
        }
        let r = rms(&out[2000..]);
        assert!(r < 0.003, "image rms {r}");
    }
}

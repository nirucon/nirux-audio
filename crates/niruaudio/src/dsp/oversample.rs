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

    #[inline]
    fn tick(&mut self, mut v: f32) -> f32 {
        for i in 0..self.n {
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

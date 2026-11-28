//! A small radix-2 FFT for analysers, spectral processing and convolution.
//! Plan once per size (twiddles and bit reversal are precomputed), then
//! transform without allocating.
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    pub const ZERO: Complex = Complex { re: 0.0, im: 0.0 };

    pub fn new(re: f32, im: f32) -> Self {
        Complex { re, im }
    }

    #[inline]
    pub fn mul(self, o: Complex) -> Complex {
        Complex {
            re: self.re * o.re - self.im * o.im,
            im: self.re * o.im + self.im * o.re,
        }
    }

    #[inline]
    pub fn norm_sqr(self) -> f32 {
        self.re * self.re + self.im * self.im
    }

    #[inline]
    pub fn conj(self) -> Complex {
        Complex {
            re: self.re,
            im: -self.im,
        }
    }
}

pub struct Fft {
    n: usize,
    twiddles: Vec<Complex>,
    rev: Vec<u32>,
}

impl Fft {
    /// `n` must be a power of two (at least 2).
    pub fn new(n: usize) -> Self {
        assert!(
            n >= 2 && n.is_power_of_two(),
            "FFT size must be a power of two"
        );
        let bits = n.trailing_zeros();
        let rev = (0..n as u32)
            .map(|i| i.reverse_bits() >> (32 - bits))
            .collect();
        let twiddles = (0..n / 2)
            .map(|k| {
                let a = -2.0 * PI * k as f64 / n as f64;
                Complex::new(a.cos() as f32, a.sin() as f32)
            })
            .collect();
        Fft { n, twiddles, rev }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// In-place forward transform (no scaling).
    pub fn forward(&self, x: &mut [Complex]) {
        self.run(x, false);
    }

    /// In-place inverse transform, scaled by 1/n so inverse(forward(x)) == x.
    pub fn inverse(&self, x: &mut [Complex]) {
        self.run(x, true);
        let k = 1.0 / self.n as f32;
        for v in x.iter_mut() {
            v.re *= k;
            v.im *= k;
        }
    }

    fn run(&self, x: &mut [Complex], inverse: bool) {
        let n = self.n;
        assert_eq!(x.len(), n);
        for (i, &r) in self.rev.iter().enumerate() {
            let j = r as usize;
            if j > i {
                x.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let mut w = self.twiddles[k * step];
                    if inverse {
                        w = w.conj();
                    }
                    let a = x[start + k];
                    let b = x[start + k + half].mul(w);
                    x[start + k] = Complex::new(a.re + b.re, a.im + b.im);
                    x[start + k + half] = Complex::new(a.re - b.re, a.im - b.im);
                }
            }
            len *= 2;
        }
    }
}

/// A Hann window of length `n` (periodic, for overlap-add at 50 or 75 %).
pub fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()) as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_a_single_tone() {
        let n = 256;
        let fft = Fft::new(n);
        let mut x: Vec<Complex> = (0..n)
            .map(|i| {
                Complex::new(
                    (2.0 * std::f32::consts::PI * 8.0 * i as f32 / n as f32).cos(),
                    0.0,
                )
            })
            .collect();
        let orig = x.clone();
        fft.forward(&mut x);
        // All energy in bins 8 and n-8.
        for (k, v) in x.iter().enumerate() {
            let m = v.norm_sqr().sqrt();
            if k == 8 || k == n - 8 {
                assert!((m - n as f32 / 2.0).abs() < 1e-2, "{k} {m}");
            } else {
                assert!(m < 1e-2, "{k} {m}");
            }
        }
        fft.inverse(&mut x);
        for (a, b) in x.iter().zip(&orig) {
            assert!((a.re - b.re).abs() < 1e-4 && a.im.abs() < 1e-4);
        }
    }
}

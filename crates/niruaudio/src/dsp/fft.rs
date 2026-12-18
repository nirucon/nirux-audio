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

    /// Half of a transform, for work spread over audio blocks: `second`
    /// false does the bit reversal and the first half of the butterfly
    /// passes, true the rest (and the 1/n scaling of an inverse). Both
    /// halves in order are exactly `forward` or `inverse`, bit for bit.
    pub fn run_half(&self, x: &mut [Complex], inverse: bool, second: bool) {
        let n = self.n;
        assert_eq!(x.len(), n);
        let split = 1usize << (n.trailing_zeros() / 2 + 1);
        if second {
            self.passes(x, inverse, split, n);
            if inverse {
                let k = 1.0 / self.n as f32;
                for v in x.iter_mut() {
                    v.re *= k;
                    v.im *= k;
                }
            }
        } else {
            self.bit_reverse(x);
            self.passes(x, inverse, 2, split / 2);
        }
    }

    fn bit_reverse(&self, x: &mut [Complex]) {
        for (i, &r) in self.rev.iter().enumerate() {
            let j = r as usize;
            if j > i {
                x.swap(i, j);
            }
        }
    }

    fn run(&self, x: &mut [Complex], inverse: bool) {
        assert_eq!(x.len(), self.n);
        self.bit_reverse(x);
        self.passes(x, inverse, 2, self.n);
    }

    /// The butterfly passes of lengths `from` to `to` (powers of two).
    fn passes(&self, x: &mut [Complex], inverse: bool, from: usize, to: usize) {
        if inverse {
            self.passes_dir::<true>(x, from, to);
        } else {
            self.passes_dir::<false>(x, from, to);
        }
    }

    /// `passes` for one direction: each block split into its two halves,
    /// so the butterflies run without index checks (the same arithmetic in
    /// the same order: bit for bit the plain loop).
    #[inline(always)]
    fn passes_dir<const INV: bool>(&self, x: &mut [Complex], from: usize, to: usize) {
        let n = self.n;
        let tw = &self.twiddles[..];
        let mut len = from;
        while len <= to {
            let half = len / 2;
            let step = n / len;
            for block in x[..n].chunks_exact_mut(len) {
                let (lo, hi) = block.split_at_mut(half);
                for (k, (a, b)) in lo.iter_mut().zip(hi.iter_mut()).enumerate() {
                    let mut w = tw[k * step];
                    if INV {
                        w = w.conj();
                    }
                    let av = *a;
                    let bv = b.mul(w);
                    *a = Complex::new(av.re + bv.re, av.im + bv.im);
                    *b = Complex::new(av.re - bv.re, av.im - bv.im);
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

    #[test]
    fn halves_are_the_whole_transform_bit_for_bit() {
        for n in [2usize, 4, 8, 64, 256, 2048] {
            let fft = Fft::new(n);
            let x: Vec<Complex> = (0..n)
                .map(|i| Complex::new((i as f32 * 0.37).sin(), (i as f32 * 0.11).cos()))
                .collect();
            for inverse in [false, true] {
                let mut whole = x.clone();
                if inverse {
                    fft.inverse(&mut whole);
                } else {
                    fft.forward(&mut whole);
                }
                let mut halves = x.clone();
                fft.run_half(&mut halves, inverse, false);
                fft.run_half(&mut halves, inverse, true);
                for (a, b) in whole.iter().zip(&halves) {
                    assert_eq!(
                        (a.re.to_bits(), a.im.to_bits()),
                        (b.re.to_bits(), b.im.to_bits()),
                        "n {n} inverse {inverse}"
                    );
                }
            }
        }
    }
}

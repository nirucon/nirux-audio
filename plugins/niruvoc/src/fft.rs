//! A radix-2 FFT on split real and imaginary arrays with contiguous
//! twiddles per stage, so the inner loops vectorise. (The kit's `Fft`
//! keeps interleaved complex values and strided twiddles; this one is
//! about twice as fast for the suppressor's frame sizes.)
use std::f64::consts::PI;

pub struct SplitFft {
    n: usize,
    rev: Vec<u32>,
    /// Twiddles of all stages, concatenated: the stage with half length
    /// `h` starts at `h - 1`.
    wr: Vec<f32>,
    wi: Vec<f32>,
}

impl SplitFft {
    pub fn new(n: usize) -> Self {
        assert!(n >= 4 && n.is_power_of_two());
        let bits = n.trailing_zeros();
        let rev = (0..n as u32)
            .map(|i| i.reverse_bits() >> (32 - bits))
            .collect();
        let mut wr = Vec::with_capacity(n);
        let mut wi = Vec::with_capacity(n);
        let mut h = 1;
        while h < n {
            for k in 0..h {
                let a = -PI * k as f64 / h as f64;
                wr.push(a.cos() as f32);
                wi.push(a.sin() as f32);
            }
            h *= 2;
        }
        SplitFft { n, rev, wr, wi }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// In-place forward transform (no scaling).
    pub fn forward(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        let (re, im) = (&mut re[..n], &mut im[..n]);
        for i in 0..n {
            let j = self.rev[i] as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        // First stage (length 2): no multiplications.
        for s in (0..n).step_by(2) {
            let (ar, ai, br, bi) = (re[s], im[s], re[s + 1], im[s + 1]);
            re[s] = ar + br;
            im[s] = ai + bi;
            re[s + 1] = ar - br;
            im[s + 1] = ai - bi;
        }
        let mut h = 2;
        while h < n {
            let wr = &self.wr[h - 1..2 * h - 1];
            let wi = &self.wi[h - 1..2 * h - 1];
            for s in (0..n).step_by(2 * h) {
                let (lr, hr) = re[s..s + 2 * h].split_at_mut(h);
                let (li, hi) = im[s..s + 2 * h].split_at_mut(h);
                for k in 0..h {
                    let tr = hr[k] * wr[k] - hi[k] * wi[k];
                    let ti = hr[k] * wi[k] + hi[k] * wr[k];
                    hr[k] = lr[k] - tr;
                    hi[k] = li[k] - ti;
                    lr[k] += tr;
                    li[k] += ti;
                }
            }
            h *= 2;
        }
    }

    /// In-place inverse transform without the 1/n scaling (the forward
    /// transform with real and imaginary parts swapped).
    pub fn inverse_unscaled(&self, re: &mut [f32], im: &mut [f32]) {
        self.forward(im, re);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::fft::{Complex, Fft};

    #[test]
    fn matches_the_kit_fft_and_round_trips() {
        let n = 256;
        let mut seed = 1u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32) - 0.5
        };
        let x: Vec<Complex> = (0..n).map(|_| Complex::new(rnd(), rnd())).collect();
        let mut a = x.clone();
        Fft::new(n).forward(&mut a);
        let f = SplitFft::new(n);
        let mut re: Vec<f32> = x.iter().map(|c| c.re).collect();
        let mut im: Vec<f32> = x.iter().map(|c| c.im).collect();
        f.forward(&mut re, &mut im);
        for k in 0..n {
            assert!((a[k].re - re[k]).abs() < 1e-3 && (a[k].im - im[k]).abs() < 1e-3);
        }
        f.inverse_unscaled(&mut re, &mut im);
        for k in 0..n {
            assert!((re[k] / n as f32 - x[k].re).abs() < 1e-5);
            assert!((im[k] / n as f32 - x[k].im).abs() < 1e-5);
        }
    }
}

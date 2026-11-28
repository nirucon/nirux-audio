//! A faster radix-2 FFT for the convolver than the kit's general one:
//! the twiddles of each stage are stored one after the other (contiguous
//! loads), the first two stages need no multiplications, and the inverse
//! has its own table instead of conjugating in the loop. Same interface as
//! `niruaudio::dsp::fft::Fft` (forward unscaled, inverse scaled by 1/n).
use niruaudio::dsp::fft::Complex;
use std::f64::consts::PI;

pub struct Fft {
    n: usize,
    rev: Vec<u32>,
    /// Stage tables: for a stage of span `len`, `len / 2` twiddles at
    /// offset `len / 2 - 1` (stages from span 8 up).
    fwd: Vec<Complex>,
    inv: Vec<Complex>,
}

impl Fft {
    /// `n` must be a power of two, at least 4.
    pub fn new(n: usize) -> Fft {
        assert!(n >= 4 && n.is_power_of_two(), "FFT size");
        let bits = n.trailing_zeros();
        let rev = (0..n as u32)
            .map(|i| i.reverse_bits() >> (32 - bits))
            .collect();
        let mut fwd = vec![Complex::ZERO; n];
        let mut inv = vec![Complex::ZERO; n];
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            for k in 0..half {
                let a = -2.0 * PI * k as f64 / len as f64;
                fwd[half - 1 + k] = Complex::new(a.cos() as f32, a.sin() as f32);
                inv[half - 1 + k] = Complex::new(a.cos() as f32, -a.sin() as f32);
            }
            len *= 2;
        }
        Fft { n, rev, fwd, inv }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn forward(&self, x: &mut [Complex]) {
        self.run(x, false);
    }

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
        // Spans 2 and 4 together: twiddles 1 and -i (or +i).
        let s = if inverse { -1.0 } else { 1.0 };
        for q in x.chunks_exact_mut(4) {
            let (a0, a1, a2, a3) = (q[0], q[1], q[2], q[3]);
            let b0 = Complex::new(a0.re + a1.re, a0.im + a1.im);
            let b1 = Complex::new(a0.re - a1.re, a0.im - a1.im);
            let b2 = Complex::new(a2.re + a3.re, a2.im + a3.im);
            let b3 = Complex::new(a2.re - a3.re, a2.im - a3.im);
            // b3 * (-i) forward: (im, -re); inverse * (+i): (-im, re).
            let t = Complex::new(s * b3.im, -s * b3.re);
            q[0] = Complex::new(b0.re + b2.re, b0.im + b2.im);
            q[2] = Complex::new(b0.re - b2.re, b0.im - b2.im);
            q[1] = Complex::new(b1.re + t.re, b1.im + t.im);
            q[3] = Complex::new(b1.re - t.re, b1.im - t.im);
        }
        let table = if inverse { &self.inv } else { &self.fwd };
        let mut len = 8;
        while len <= n {
            let half = len / 2;
            let tw = &table[half - 1..len - 1];
            for block in x.chunks_exact_mut(len) {
                let (lo, hi) = block.split_at_mut(half);
                for ((a, b), w) in lo.iter_mut().zip(hi.iter_mut()).zip(tw) {
                    let t = Complex::new(b.re * w.re - b.im * w.im, b.re * w.im + b.im * w.re);
                    let u = *a;
                    *a = Complex::new(u.re + t.re, u.im + t.im);
                    *b = Complex::new(u.re - t.re, u.im - t.im);
                }
            }
            len *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_kit_fft() {
        for n in [4usize, 8, 256, 2048] {
            let kit = niruaudio::dsp::fft::Fft::new(n);
            let ours = Fft::new(n);
            let mut g = niruaudio::dsp::Noise::new(7);
            let x: Vec<Complex> = (0..n).map(|_| Complex::new(g.next(), g.next())).collect();
            let (mut a, mut b) = (x.clone(), x.clone());
            kit.forward(&mut a);
            ours.forward(&mut b);
            for (p, q) in a.iter().zip(&b) {
                assert!(
                    (p.re - q.re).abs() < 1e-3 && (p.im - q.im).abs() < 1e-3,
                    "{n}"
                );
            }
            ours.inverse(&mut b);
            for (p, q) in x.iter().zip(&b) {
                assert!(
                    (p.re - q.re).abs() < 1e-5 && (p.im - q.im).abs() < 1e-5,
                    "{n}"
                );
            }
        }
    }
}

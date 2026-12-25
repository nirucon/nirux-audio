//! Cabinet impulse responses: a uniformly partitioned FFT convolver with a
//! zero-latency head. The first partition is convolved directly, sample by
//! sample; the rest run in the frequency domain once per partition, and
//! their output is ready before it is needed, so nothing is delayed.
//!
//! Both channels share one complex FFT (left in the real part, right in
//! the imaginary part), split apart after the transform.
use crate::dsp::fft::{Complex, Fft};

/// Partition size (the direct head is this long).
pub const B: usize = 128;
const N: usize = 2 * B;
const BINS: usize = B + 1;
/// The longest impulse response kept, in seconds.
pub const MAX_SECONDS: f32 = 5.0;

/// An impulse response at the host rate, normalised.
#[derive(Clone, Debug)]
pub struct Ir {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub stereo: bool,
}

impl Ir {
    /// From one or two channels at the host rate: truncated to
    /// `MAX_SECONDS` (with a short fade) and scaled to unity energy, so
    /// white noise keeps its level and a cab changes the tone, not the level.
    pub fn new(mut channels: Vec<Vec<f32>>, rate: f32) -> Ir {
        let max = (MAX_SECONDS * rate) as usize;
        for c in &mut channels {
            if c.len() > max {
                c.truncate(max);
                let fade = ((0.01 * rate) as usize).min(c.len());
                let n = c.len();
                for (k, v) in c[n - fade..].iter_mut().enumerate() {
                    *v *= 1.0 - (k as f32 + 1.0) / fade as f32;
                }
            }
            // Trailing silence costs CPU and adds nothing.
            let keep = c
                .iter()
                .rposition(|v| v.abs() > 1e-6)
                .map(|i| i + 1)
                .unwrap_or(1);
            c.truncate(keep);
        }
        let energy: f64 = channels
            .iter()
            .map(|c| c.iter().map(|v| (*v as f64).powi(2)).sum::<f64>())
            .sum::<f64>()
            / channels.len() as f64;
        let g = if energy > 1e-12 {
            (1.0 / energy.sqrt()) as f32
        } else {
            0.0
        };
        let stereo = channels.len() > 1;
        let left: Vec<f32> = channels[0].iter().map(|v| v * g).collect();
        let right: Vec<f32> = if stereo {
            channels[1].iter().map(|v| v * g).collect()
        } else {
            left.clone()
        };
        Ir {
            left,
            right,
            stereo,
        }
    }

    pub fn len(&self) -> usize {
        self.left.len().max(self.right.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub struct Convolver {
    /// The first partition, reversed, per channel.
    head: [Vec<f32>; 2],
    /// Recent input twice over, so a window is always contiguous.
    hist: [Vec<f32>; 2],
    hpos: usize,
    /// Spectra of partitions 1.. (BINS each), per channel.
    spec: [Vec<Complex>; 2],
    parts: usize,
    /// Spectra of past input blocks, newest at `fdl_pos`.
    fdl: [Vec<Complex>; 2],
    fdl_pos: usize,
    /// The previous and the current input block.
    prev: [Vec<f32>; 2],
    cur: [Vec<f32>; 2],
    fill: usize,
    /// The tail's output for the current block.
    tail: [Vec<f32>; 2],
    fft: Fft,
    work: Vec<Complex>,
    acc: [Vec<Complex>; 2],
}

impl Convolver {
    pub fn new(ir: &Ir) -> Convolver {
        let len = ir.len().max(1);
        let total = len.div_ceil(B);
        let parts = total.saturating_sub(1);
        let fft = Fft::new(N);
        let mut head = [vec![0.0; B], vec![0.0; B]];
        let mut spec = [
            vec![Complex::ZERO; parts * BINS],
            vec![Complex::ZERO; parts * BINS],
        ];
        let mut buf = vec![Complex::ZERO; N];
        for (c, h) in [&ir.left, &ir.right].into_iter().enumerate() {
            for k in 0..B.min(h.len()) {
                head[c][B - 1 - k] = h[k];
            }
            for p in 0..parts {
                buf.fill(Complex::ZERO);
                let start = (p + 1) * B;
                for (b, v) in buf.iter_mut().zip(h.iter().skip(start).take(B)) {
                    b.re = *v;
                }
                fft.forward(&mut buf);
                spec[c][p * BINS..(p + 1) * BINS].copy_from_slice(&buf[..BINS]);
            }
        }
        Convolver {
            head,
            hist: [vec![0.0; 2 * B], vec![0.0; 2 * B]],
            hpos: 0,
            spec,
            parts,
            fdl: [
                vec![Complex::ZERO; parts.max(1) * BINS],
                vec![Complex::ZERO; parts.max(1) * BINS],
            ],
            fdl_pos: 0,
            prev: [vec![0.0; B], vec![0.0; B]],
            cur: [vec![0.0; B], vec![0.0; B]],
            fill: 0,
            tail: [vec![0.0; B], vec![0.0; B]],
            fft,
            work: vec![Complex::ZERO; N],
            acc: [vec![Complex::ZERO; BINS], vec![Complex::ZERO; BINS]],
        }
    }

    pub fn reset(&mut self) {
        for c in 0..2 {
            self.hist[c].fill(0.0);
            self.fdl[c].fill(Complex::ZERO);
            self.prev[c].fill(0.0);
            self.cur[c].fill(0.0);
            self.tail[c].fill(0.0);
        }
        self.hpos = 0;
        self.fill = 0;
        self.fdl_pos = 0;
    }

    /// Convolve in place; with `mono` only the left channel is used.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], mono: bool) {
        let chans = if mono { 1 } else { 2 };
        for i in 0..l.len() {
            let x = [l[i], if mono { 0.0 } else { r[i] }];
            let t = self.fill;
            let mut y = [0.0f32; 2];
            for c in 0..chans {
                let h = &mut self.hist[c];
                h[self.hpos] = x[c];
                h[self.hpos + B] = x[c];
                self.cur[c][t] = x[c];
                let win = &h[self.hpos + 1..self.hpos + 1 + B];
                y[c] = dot(win, &self.head[c]) + self.tail[c][t];
            }
            self.hpos = (self.hpos + 1) % B;
            l[i] = y[0];
            if !mono {
                r[i] = y[1];
            }
            self.fill += 1;
            if self.fill == B {
                self.fill = 0;
                self.block(mono);
            }
        }
    }

    /// A block is complete: transform it and prepare the tail of the next.
    fn block(&mut self, mono: bool) {
        if self.parts == 0 {
            for c in 0..2 {
                std::mem::swap(&mut self.prev[c], &mut self.cur[c]);
            }
            return;
        }
        let w = &mut self.work;
        for k in 0..B {
            w[k] = Complex::new(self.prev[0][k], self.prev[1][k]);
            w[B + k] = Complex::new(self.cur[0][k], self.cur[1][k]);
        }
        self.fft.forward(w);
        // Split the packed spectrum into the two channels' spectra.
        self.fdl_pos = (self.fdl_pos + self.parts - 1) % self.parts;
        let at = self.fdl_pos * BINS;
        for k in 0..BINS {
            let z = w[k];
            let zn = w[(N - k) % N];
            self.fdl[0][at + k] = Complex::new(0.5 * (z.re + zn.re), 0.5 * (z.im - zn.im));
            self.fdl[1][at + k] = Complex::new(0.5 * (z.im + zn.im), -0.5 * (z.re - zn.re));
        }
        // The next block's tail: partition p meets the input p blocks ago
        // (the block just finished is one block ago for the next block).
        let chans = if mono { 1 } else { 2 };
        for c in 0..chans {
            let acc = &mut self.acc[c];
            acc.fill(Complex::ZERO);
            for p in 0..self.parts {
                let slot = (self.fdl_pos + p) % self.parts;
                let x = &self.fdl[c][slot * BINS..(slot + 1) * BINS];
                let h = &self.spec[c][p * BINS..(p + 1) * BINS];
                for k in 0..BINS {
                    let (a, b) = (x[k], h[k]);
                    acc[k].re += a.re * b.re - a.im * b.im;
                    acc[k].im += a.re * b.im + a.im * b.re;
                }
            }
        }
        if mono {
            self.acc[1].fill(Complex::ZERO);
        }
        let (a, b) = (&self.acc[0], &self.acc[1]);
        for k in 0..BINS {
            w[k] = Complex::new(a[k].re - b[k].im, a[k].im + b[k].re);
            if k > 0 && k < B {
                w[N - k] = Complex::new(a[k].re + b[k].im, -a[k].im + b[k].re);
            }
        }
        self.fft.inverse(w);
        for k in 0..B {
            self.tail[0][k] = w[B + k].re;
            self.tail[1][k] = w[B + k].im;
        }
        for c in 0..2 {
            std::mem::swap(&mut self.prev[c], &mut self.cur[c]);
        }
    }
}

#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    acc.iter().sum()
}

/// A small picture of the response: the peak of |h| in `bins` slices of
/// the first `seconds`, relative to the overall peak (0..1).
pub fn envelope(ir: &Ir, rate: f32, bins: usize, seconds: f32) -> Vec<f32> {
    let n = ((seconds * rate) as usize).min(ir.len()).max(bins);
    let peak = ir
        .left
        .iter()
        .chain(&ir.right)
        .fold(0.0f32, |m, v| m.max(v.abs()))
        .max(1e-9);
    (0..bins)
        .map(|b| {
            let (s, e) = (b * n / bins, ((b + 1) * n / bins).max(b * n / bins + 1));
            let m = (s..e)
                .map(|i| {
                    ir.left
                        .get(i)
                        .map(|v| v.abs())
                        .unwrap_or(0.0)
                        .max(ir.right.get(i).map(|v| v.abs()).unwrap_or(0.0))
                })
                .fold(0.0f32, f32::max);
            m / peak
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(h: &[f32], x: &[f32]) -> Vec<f32> {
        (0..x.len())
            .map(|n| {
                (0..h.len())
                    .filter(|k| *k <= n)
                    .map(|k| h[k] as f64 * x[n - k] as f64)
                    .sum::<f64>() as f32
            })
            .collect()
    }

    #[test]
    fn equals_direct_convolution_without_latency() {
        let mut rng = crate::engines::nam::model::tests::Rng::new(4);
        for (len, stereo) in [
            (50usize, false),
            (128, true),
            (129, false),
            (1000, true),
            (3001, true),
        ] {
            let hl: Vec<f32> = (0..len)
                .map(|k| rng.uniform() as f32 * (-(k as f32) / 300.0).exp())
                .collect();
            let hr: Vec<f32> = (0..len)
                .map(|k| rng.uniform() as f32 * (-(k as f32) / 200.0).exp())
                .collect();
            let ir = Ir {
                left: hl.clone(),
                right: if stereo { hr.clone() } else { hl.clone() },
                stereo,
            };
            let mut conv = Convolver::new(&ir);
            let n = 5000;
            let xl: Vec<f32> = (0..n).map(|_| rng.uniform() as f32).collect();
            let xr: Vec<f32> = (0..n).map(|_| rng.uniform() as f32).collect();
            let (mut l, mut r) = (xl.clone(), xr.clone());
            let mut at = 0;
            for (k, size) in [1usize, 77, 128, 500, 3].iter().cycle().enumerate() {
                if at >= n || k > 10_000 {
                    break;
                }
                let e = (at + size).min(n);
                conv.process(&mut l[at..e], &mut r[at..e], false);
                at = e;
            }
            let wl = direct(&ir.left, &xl);
            let wr = direct(&ir.right, &xr);
            let err = l
                .iter()
                .zip(&wl)
                .chain(r.iter().zip(&wr))
                .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(err < 1e-4, "{len} {stereo}: {err}");
            // Mono: only the left channel, same result.
            let mut conv = Convolver::new(&ir);
            let mut l = xl.clone();
            let mut r = vec![0.0; n];
            conv.process(&mut l, &mut r, true);
            let err = l
                .iter()
                .zip(&wl)
                .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(err < 1e-4, "mono {len}: {err}");
        }
    }

    #[test]
    fn normalises_and_truncates() {
        let ir = Ir::new(vec![vec![0.5, 0.5, 0.0, 0.0]], 48000.0);
        assert_eq!(ir.len(), 2);
        let e: f32 = ir.left.iter().map(|v| v * v).sum();
        assert!((e - 1.0).abs() < 1e-6);
        let long = Ir::new(vec![vec![0.1; 48000 * 7]], 48000.0);
        assert_eq!(long.len(), 48000 * 5 - 1);
        let env = envelope(&long, 48000.0, 32, 0.5);
        assert_eq!(env.len(), 32);
        assert!(env.iter().all(|v| (*v - 1.0).abs() < 1e-3));
    }
}

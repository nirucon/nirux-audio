//! The separation network: one U-Net per source over the mix's
//! magnitude spectrogram (Spleeter's, Deezer Research, MIT): six
//! 5x5 stride-2 convolutions with batch norm and ELU down, six 5x5
//! stride-2 transposed convolutions up with the skips, then a 4x4
//! dilated convolution to a mask per channel. Tensors are
//! (frames, bins, channels), as TensorFlow keeps them.
use super::ckpt::Ckpt;
use super::gemm::{gemm_rows, Mat};

/// Channels of the six levels.
const FILTERS: [usize; 6] = [16, 32, 64, 128, 256, 512];
/// Keras' BatchNormalization epsilon.
const BN_EPS: f32 = 1e-3;

/// A (frames, bins, channels) tensor.
#[derive(Clone, Debug, PartialEq)]
pub struct Tensor {
    pub t: usize,
    pub f: usize,
    pub c: usize,
    pub d: Vec<f32>,
}

impl Tensor {
    pub fn zeros(t: usize, f: usize, c: usize) -> Tensor {
        Tensor {
            t,
            f,
            c,
            d: vec![0.0; t * f * c],
        }
    }
}

/// A 5x5 stride-2 "same" convolution: (kt, kf, cin) x cout weights.
struct Conv {
    cin: usize,
    cout: usize,
    w: Vec<f32>,
    b: Vec<f32>,
}

/// A 5x5 stride-2 "same" transposed convolution split in its four
/// output phases (even/odd frame, even/odd bin): each a small plain
/// convolution over the input grid with its taps' weights.
struct ConvT {
    cin: usize,
    cout: usize,
    /// Per phase (pt * 2 + pf): the taps (input offset in frames, in
    /// bins) and their (taps * cin) x cout weights.
    phases: [Phase; 4],
    b: Vec<f32>,
}

/// A phase's taps (input offset in frames, in bins) and weights.
type Phase = (Vec<(i64, i64)>, Vec<f32>);

/// Batch norm folded to a scale and a shift per channel.
struct Norm {
    scale: Vec<f32>,
    shift: Vec<f32>,
}

/// The mask-making last layer: 4x4, dilation 2, one channel in.
struct Last {
    cout: usize,
    w: Vec<f32>,
    b: Vec<f32>,
}

/// One source's U-Net.
pub struct UNet {
    down: Vec<Conv>,
    down_norm: Vec<Norm>,
    up: Vec<ConvT>,
    up_norm: Vec<Norm>,
    last: Last,
}

fn name(base: &str, n: usize) -> String {
    if n == 0 {
        base.to_string()
    } else {
        format!("{base}_{n}")
    }
}

fn norm(ck: &Ckpt, n: usize, ch: usize) -> Result<Norm, String> {
    let p = name("batch_normalization", n);
    let g = ck.tensor(&format!("{p}/gamma"), &[ch])?;
    let b = ck.tensor(&format!("{p}/beta"), &[ch])?;
    let m = ck.tensor(&format!("{p}/moving_mean"), &[ch])?;
    let v = ck.tensor(&format!("{p}/moving_variance"), &[ch])?;
    let scale: Vec<f32> = g
        .iter()
        .zip(&v)
        .map(|(g, v)| g / (v + BN_EPS).sqrt())
        .collect();
    let shift = b
        .iter()
        .zip(&m)
        .zip(&scale)
        .map(|((b, m), s)| b - m * s)
        .collect();
    Ok(Norm { scale, shift })
}

impl UNet {
    /// Net `j` of a checkpoint (Keras numbers its layers in the order
    /// they were made: 7 convolutions, 6 transposed and 12 norms a net).
    pub fn load(ck: &Ckpt, j: usize) -> Result<UNet, String> {
        let mut down = Vec::new();
        let mut cin = 2;
        for (i, &cout) in FILTERS.iter().enumerate() {
            let n = name("conv2d", 7 * j + i);
            down.push(Conv {
                cin,
                cout,
                w: ck.tensor(&format!("{n}/kernel"), &[5, 5, cin, cout])?,
                b: ck.tensor(&format!("{n}/bias"), &[cout])?,
            });
            cin = cout;
        }
        let down_norm = (0..6)
            .map(|i| norm(ck, 12 * j + i, FILTERS[i]))
            .collect::<Result<Vec<_>, _>>()?;
        // Up: 512 -> 256, then (skip + up) -> the level below; the last
        // to one channel.
        let outs = [256, 128, 64, 32, 16, 1];
        let ins = [512, 512, 256, 128, 64, 32];
        let mut up = Vec::new();
        for i in 0..6 {
            let n = name("conv2d_transpose", 6 * j + i);
            let (ci, co) = (ins[i], outs[i]);
            let w = ck.tensor(&format!("{n}/kernel"), &[5, 5, co, ci])?;
            up.push(ConvT::new(
                ci,
                co,
                &w,
                ck.tensor(&format!("{n}/bias"), &[co])?,
            ));
        }
        let up_norm = (0..6)
            .map(|i| norm(ck, 12 * j + 6 + i, outs[i]))
            .collect::<Result<Vec<_>, _>>()?;
        let n = name("conv2d", 7 * j + 6);
        let last = Last {
            cout: 2,
            w: ck.tensor(&format!("{n}/kernel"), &[4, 4, 1, 2])?,
            b: ck.tensor(&format!("{n}/bias"), &[2])?,
        };
        Ok(UNet {
            down,
            down_norm,
            up,
            up_norm,
            last,
        })
    }

    /// The last layer's output for `x` (frames a multiple of 64, bins a
    /// multiple of 64, two channels): logits per channel. `step` is
    /// called between layers (false stops).
    pub fn logits(
        &self,
        x: &Tensor,
        threads: usize,
        step: &mut dyn FnMut() -> bool,
    ) -> Option<Tensor> {
        let mut skips: Vec<Tensor> = Vec::new();
        let mut h = x.clone();
        for (i, (conv, nm)) in self.down.iter().zip(&self.down_norm).enumerate() {
            let c = conv.run(&h, threads);
            if !step() {
                return None;
            }
            if i < 5 {
                let mut a = c.clone();
                bn_elu(&mut a, nm, true);
                h = a;
            }
            skips.push(c);
        }
        // The deepest level goes up as it came out of its convolution.
        let mut h = skips.pop()?;
        for (i, (ct, nm)) in self.up.iter().zip(&self.up_norm).enumerate() {
            let mut u = ct.run(&h, threads);
            if !step() {
                return None;
            }
            elu(&mut u);
            bn_elu(&mut u, nm, false);
            h = if i < 5 { concat(&skips[4 - i], &u) } else { u };
        }
        Some(self.last.run(&h))
    }
}

fn elu(x: &mut Tensor) {
    for v in x.d.iter_mut() {
        if *v < 0.0 {
            *v = v.exp_m1();
        }
    }
}

/// Batch norm, then ELU when `act`.
fn bn_elu(x: &mut Tensor, n: &Norm, act: bool) {
    let c = x.c;
    for px in x.d.chunks_exact_mut(c) {
        for (k, v) in px.iter_mut().enumerate() {
            let y = *v * n.scale[k] + n.shift[k];
            *v = if act && y < 0.0 { y.exp_m1() } else { y };
        }
    }
}

/// `a` and `b` side by side on the channel axis (a first).
fn concat(a: &Tensor, b: &Tensor) -> Tensor {
    assert_eq!((a.t, a.f), (b.t, b.f));
    let c = a.c + b.c;
    let mut d = Vec::with_capacity(a.t * a.f * c);
    for (pa, pb) in a.d.chunks_exact(a.c).zip(b.d.chunks_exact(b.c)) {
        d.extend_from_slice(pa);
        d.extend_from_slice(pb);
    }
    Tensor {
        t: a.t,
        f: a.f,
        c,
        d,
    }
}

/// `f(rows, out)` for the output frames split over `threads`; each
/// output frame is `row` floats.
fn par_frames(
    frames: usize,
    row: usize,
    threads: usize,
    out: &mut [f32],
    f: &(dyn Fn(usize, &mut [f32]) + Sync),
) {
    let t = threads.clamp(1, 16).min(frames).max(1);
    let per = frames.div_ceil(t);
    if t == 1 {
        f(0, out);
        return;
    }
    std::thread::scope(|s| {
        for (i, part) in out.chunks_mut(per * row).enumerate() {
            s.spawn(move || {
                super::worker::lower_priority();
                f(i * per, part)
            });
        }
    });
}

/// Output pixels done per matrix product (the im2col block; a multiple
/// of the matrix product's 6 rows).
const BLOCK: usize = 96;

impl Conv {
    fn run(&self, x: &Tensor, threads: usize) -> Tensor {
        assert_eq!(x.c, self.cin);
        let (to, fo) = (x.t.div_ceil(2), x.f.div_ceil(2));
        let mut out = Tensor::zeros(to, fo, self.cout);
        let k = 25 * self.cin;
        let (cin, cout) = (self.cin, self.cout);
        par_frames(to, fo * cout, threads, &mut out.d, &|t0, part| {
            let frames = part.len() / (fo * cout);
            let pixels = frames * fo;
            let mut cols = vec![0f32; BLOCK * k];
            let mut p0 = 0;
            while p0 < pixels {
                let n = BLOCK.min(pixels - p0);
                for r in 0..n {
                    let p = p0 + r;
                    let (ot, of) = (t0 + p / fo, p % fo);
                    let row = &mut cols[r * k..(r + 1) * k];
                    for kt in 0..5 {
                        let it = (2 * ot + kt) as i64 - 1;
                        for kf in 0..5 {
                            let dst = &mut row[(kt * 5 + kf) * cin..(kt * 5 + kf + 1) * cin];
                            let inf = (2 * of + kf) as i64 - 1;
                            if it < 0 || it >= x.t as i64 || inf < 0 || inf >= x.f as i64 {
                                dst.fill(0.0);
                            } else {
                                let s = (it as usize * x.f + inf as usize) * cin;
                                dst.copy_from_slice(&x.d[s..s + cin]);
                            }
                        }
                    }
                }
                let c = &mut part[p0 * cout..(p0 + n) * cout];
                for px in c.chunks_exact_mut(cout) {
                    px.copy_from_slice(&self.b);
                }
                gemm_rows(
                    &Mat {
                        a: &cols,
                        lda: k,
                        b: &self.w,
                        ldb: cout,
                    },
                    k,
                    cout,
                    c,
                    cout,
                    true,
                );
                p0 += n;
            }
        });
        out
    }
}

impl ConvT {
    /// From TensorFlow's (kt, kf, cout, cin) kernel.
    fn new(cin: usize, cout: usize, w: &[f32], b: Vec<f32>) -> ConvT {
        let phase = |pt: usize, pf: usize| {
            // Output 2m + p takes kernel tap k from input m + (p + 1 - k) / 2
            // where p + 1 - k is even.
            let taps_of = |p: usize| -> Vec<(usize, i64)> {
                (0..5)
                    .filter(|k| (p + 1 + 4 - k) % 2 == 0)
                    .map(|k| (k, (p as i64 + 1 - k as i64) / 2))
                    .collect()
            };
            let mut taps = Vec::new();
            let mut wm = Vec::new();
            for (kt, dt) in taps_of(pt) {
                for (kf, df) in taps_of(pf) {
                    taps.push((dt, df));
                    for ci in 0..cin {
                        for co in 0..cout {
                            wm.push(w[((kt * 5 + kf) * cout + co) * cin + ci]);
                        }
                    }
                }
            }
            (taps, wm)
        };
        ConvT {
            cin,
            cout,
            phases: [phase(0, 0), phase(0, 1), phase(1, 0), phase(1, 1)],
            b,
        }
    }

    fn run(&self, x: &Tensor, threads: usize) -> Tensor {
        assert_eq!(x.c, self.cin);
        let (to, fo) = (2 * x.t, 2 * x.f);
        let mut out = Tensor::zeros(to, fo, self.cout);
        let (cin, cout) = (self.cin, self.cout);
        // Threads take input frames m (output frames 2m and 2m + 1).
        par_frames(x.t, 2 * fo * cout, threads, &mut out.d, &|m0, part| {
            let frames = part.len() / (2 * fo * cout);
            let pixels = frames * x.f;
            let maxk = 9 * cin;
            let mut cols = vec![0f32; BLOCK * maxk];
            let mut res = vec![0f32; BLOCK * cout];
            for (ph, (taps, wm)) in self.phases.iter().enumerate() {
                let (pt, pf) = (ph / 2, ph % 2);
                let k = taps.len() * cin;
                let mut p0 = 0;
                while p0 < pixels {
                    let n = BLOCK.min(pixels - p0);
                    for r in 0..n {
                        let p = p0 + r;
                        let (m, q) = ((m0 + p / x.f) as i64, (p % x.f) as i64);
                        let row = &mut cols[r * k..(r + 1) * k];
                        for (ti, (dt, df)) in taps.iter().enumerate() {
                            let dst = &mut row[ti * cin..(ti + 1) * cin];
                            let (it, inf) = (m + dt, q + df);
                            if it < 0 || it >= x.t as i64 || inf < 0 || inf >= x.f as i64 {
                                dst.fill(0.0);
                            } else {
                                let s = (it as usize * x.f + inf as usize) * cin;
                                dst.copy_from_slice(&x.d[s..s + cin]);
                            }
                        }
                    }
                    let c = &mut res[..n * cout];
                    gemm_rows(
                        &Mat {
                            a: &cols,
                            lda: k,
                            b: wm,
                            ldb: cout,
                        },
                        k,
                        cout,
                        c,
                        cout,
                        false,
                    );
                    for r in 0..n {
                        let p = p0 + r;
                        let (lm, q) = (p / x.f, p % x.f);
                        let (ot, of) = (2 * lm + pt, 2 * q + pf);
                        let dst = &mut part[(ot * fo + of) * cout..(ot * fo + of + 1) * cout];
                        for ((d, v), b) in dst
                            .iter_mut()
                            .zip(&c[r * cout..(r + 1) * cout])
                            .zip(&self.b)
                        {
                            *d = v + b;
                        }
                    }
                    p0 += n;
                }
            }
        });
        out
    }
}

impl Last {
    fn run(&self, x: &Tensor) -> Tensor {
        assert_eq!(x.c, 1);
        let mut out = Tensor::zeros(x.t, x.f, self.cout);
        for t in 0..x.t {
            for f in 0..x.f {
                let o = &mut out.d[(t * x.f + f) * self.cout..(t * x.f + f + 1) * self.cout];
                o.copy_from_slice(&self.b);
                for kt in 0..4 {
                    let it = t as i64 + 2 * kt as i64 - 3;
                    if it < 0 || it >= x.t as i64 {
                        continue;
                    }
                    for kf in 0..4 {
                        let inf = f as i64 + 2 * kf as i64 - 3;
                        if inf < 0 || inf >= x.f as i64 {
                            continue;
                        }
                        let v = x.d[it as usize * x.f + inf as usize];
                        for (co, oo) in o.iter_mut().enumerate() {
                            *oo += v * self.w[(kt * 4 + kf) * self.cout + co];
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The transposed convolution by its definition (scatter).
    fn convt_naive(x: &Tensor, w: &[f32], b: &[f32], cout: usize) -> Tensor {
        let mut out = Tensor::zeros(2 * x.t, 2 * x.f, cout);
        for (px, c) in out.d.chunks_exact_mut(cout).zip(std::iter::repeat(b)) {
            px.copy_from_slice(c);
        }
        for it in 0..x.t {
            for inf in 0..x.f {
                for kt in 0..5 {
                    for kf in 0..5 {
                        let ot = (2 * it + kt) as i64 - 1;
                        let of = (2 * inf + kf) as i64 - 1;
                        if ot < 0 || of < 0 || ot >= out.t as i64 || of >= out.f as i64 {
                            continue;
                        }
                        for ci in 0..x.c {
                            let v = x.d[(it * x.f + inf) * x.c + ci];
                            for co in 0..cout {
                                out.d[(ot as usize * out.f + of as usize) * cout + co] +=
                                    v * w[((kt * 5 + kf) * cout + co) * x.c + ci];
                            }
                        }
                    }
                }
            }
        }
        out
    }

    fn conv_naive(x: &Tensor, w: &[f32], b: &[f32], cout: usize) -> Tensor {
        let mut out = Tensor::zeros(x.t / 2, x.f / 2, cout);
        for ot in 0..out.t {
            for of in 0..out.f {
                for co in 0..cout {
                    let mut s = b[co];
                    for kt in 0..5 {
                        for kf in 0..5 {
                            let it = (2 * ot + kt) as i64 - 1;
                            let inf = (2 * of + kf) as i64 - 1;
                            if it < 0 || inf < 0 || it >= x.t as i64 || inf >= x.f as i64 {
                                continue;
                            }
                            for ci in 0..x.c {
                                s += x.d[(it as usize * x.f + inf as usize) * x.c + ci]
                                    * w[((kt * 5 + kf) * x.c + ci) * cout + co];
                            }
                        }
                    }
                    out.d[(ot * out.f + of) * cout + co] = s;
                }
            }
        }
        out
    }

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    }

    fn close(a: &Tensor, b: &Tensor) {
        assert_eq!((a.t, a.f, a.c), (b.t, b.f, b.c));
        for (x, y) in a.d.iter().zip(&b.d) {
            assert!((x - y).abs() < 1e-4, "{x} {y}");
        }
    }

    #[test]
    fn convolutions_match_their_definitions() {
        let (cin, cout) = (3, 5);
        let x = Tensor {
            t: 6,
            f: 10,
            c: cin,
            d: noise(6 * 10 * cin, 1),
        };
        let w = noise(25 * cin * cout, 2);
        let b = noise(cout, 3);
        let conv = Conv {
            cin,
            cout,
            w: w.clone(),
            b: b.clone(),
        };
        for threads in [1, 2] {
            close(&conv.run(&x, threads), &conv_naive(&x, &w, &b, cout));
        }
        let wt = noise(25 * cin * cout, 4);
        let ct = ConvT::new(cin, cout, &wt, b.clone());
        for threads in [1, 3] {
            close(&ct.run(&x, threads), &convt_naive(&x, &wt, &b, cout));
        }
    }
}

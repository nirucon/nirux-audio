//! The separation itself: the recording at 44.1 kHz, its short-time
//! spectrum (4096 points, hop 1024, Hann), one U-Net per source giving
//! each source's magnitude, soft masks that add up to one (Wiener-like,
//! squared), the masked spectra back to sound. Long recordings go in
//! pieces of 512 frames (11.9 s) that overlap by 128 frames, crossfaded.
//!
//! The last source (OTHER) is the rest: the recording minus the other
//! stems at the recording's own rate, so the stems always add up to the
//! recording exactly, whatever the model or the resampling did.
use super::net::Tensor;
use niruaudio::dsp::fft::{hann, Complex, Fft};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub const RATE: u32 = 44100;
const N: usize = 4096;
const HOP: usize = 1024;
/// Frames and bins the network sees.
const T: usize = 512;
const F: usize = 1024;
/// Frames two pieces share.
const OVERLAP: usize = 128;
/// Bins the mask above the network's range is copied from (its top).
const EXT_FROM: usize = 960;

/// The separating model: its sources and their nets.
pub struct Model {
    pub sources: Vec<&'static str>,
    /// One softmax over the sources' outputs (5 stems) instead of a
    /// sigmoid per source (4 stems).
    pub softmax: bool,
    pub nets: Vec<Box<dyn Net>>,
}

/// A source's network: the mix's magnitudes (T, F, 2) in, its last
/// layer's output (logits, the same shape) out. `step` is called between
/// layers; false stops (None).
pub trait Net: Send + Sync {
    fn logits(&self, x: &Tensor, threads: usize, step: &mut dyn FnMut() -> bool) -> Option<Tensor>;
}

impl Net for super::net::UNet {
    fn logits(&self, x: &Tensor, threads: usize, step: &mut dyn FnMut() -> bool) -> Option<Tensor> {
        super::net::UNet::logits(self, x, threads, step)
    }
}

/// What a running split reads and tells.
#[derive(Default)]
pub struct Control {
    /// 0..1000.
    pub progress: AtomicU32,
    pub cancel: AtomicBool,
    /// Held while the project records (the split waits).
    pub pause: AtomicBool,
    pub threads: AtomicU32,
}

impl Control {
    fn threads(&self) -> usize {
        (self.threads.load(Ordering::Relaxed) as usize).max(1)
    }

    /// Waits out a pause; false when cancelled.
    pub fn go_on(&self) -> bool {
        while self.pause.load(Ordering::Relaxed) && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        !self.cancel.load(Ordering::Relaxed)
    }

    fn set(&self, f: f64) {
        self.progress
            .store((f.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
    }
}

/// `xs` from `from` to `to` Hz, the channels spread over `threads`.
fn resample_all(xs: Vec<&[f32]>, from: u32, to: u32, threads: usize) -> Vec<Vec<f32>> {
    if from == to {
        return xs.into_iter().map(|x| x.to_vec()).collect();
    }
    let table = Phases::new(from, to);
    let mut out: Vec<Vec<f32>> = vec![Vec::new(); xs.len()];
    let per = xs.len().div_ceil(threads.max(1)).max(1);
    std::thread::scope(|sc| {
        for (o, x) in out.chunks_mut(per).zip(xs.chunks(per)) {
            let table = &table;
            sc.spawn(move || {
                super::lower_priority();
                for (o, x) in o.iter_mut().zip(x) {
                    *o = match table {
                        Some(t) => t.run(x),
                        None => crate::engine::media::resample(x, from, to),
                    };
                }
            });
        }
    });
    out
}

/// `engine::media::resample`'s windowed sinc (32 taps, Hann, the same
/// cutoff) with its taps worked out once per phase of the rate ratio:
/// the same sound, without a sine and a cosine per tap.
struct Phases {
    /// Phases p and input step q: output i reads input i * q / p.
    p: u64,
    q: u64,
    taps: Vec<[f32; 32]>,
}

impl Phases {
    fn new(from: u32, to: u32) -> Option<Phases> {
        let g = gcd(from as u64, to as u64).max(1);
        let (p, q) = (to as u64 / g, from as u64 / g);
        if p > 8192 {
            return None;
        }
        let ratio = to as f64 / from as f64;
        let cutoff = ratio.min(1.0);
        let half = 16i64;
        let taps = (0..p)
            .map(|ph| {
                let mut t = [0f32; 32];
                for (j, v) in t.iter_mut().enumerate() {
                    // Tap k = c - 15 + j, d = t - k.
                    let d = ph as f64 / p as f64 + 15.0 - j as f64;
                    let w = 0.5 + 0.5 * (std::f64::consts::PI * d / half as f64).cos();
                    let s = if d.abs() < 1e-12 {
                        cutoff
                    } else {
                        (std::f64::consts::PI * d * cutoff).sin() / (std::f64::consts::PI * d)
                    };
                    *v = (s * w) as f32;
                }
                t
            })
            .collect();
        Some(Phases { p, q, taps })
    }

    fn run(&self, x: &[f32]) -> Vec<f32> {
        if x.is_empty() {
            return Vec::new();
        }
        let n = (x.len() as f64 * self.p as f64 / self.q as f64).round() as usize;
        (0..n as u64)
            .map(|i| {
                let c = (i * self.q / self.p) as i64;
                let taps = &self.taps[((i * self.q) % self.p) as usize];
                let k0 = c - 15;
                let mut acc = 0f64;
                if k0 >= 0 && ((k0 + 32) as usize) <= x.len() {
                    let xs = &x[k0 as usize..k0 as usize + 32];
                    let mut a = [0f32; 8];
                    for (ch_x, ch_t) in xs.chunks_exact(8).zip(taps.chunks_exact(8)) {
                        for l in 0..8 {
                            a[l] += ch_x[l] * ch_t[l];
                        }
                    }
                    acc = a.iter().map(|v| *v as f64).sum();
                } else {
                    for (j, t) in taps.iter().enumerate() {
                        let k = k0 + j as i64;
                        if k >= 0 && (k as usize) < x.len() {
                            acc += x[k as usize] as f64 * *t as f64;
                        }
                    }
                }
                acc as f32
            })
            .collect()
    }
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The pieces (first frame, frames) for `frames` spectrum frames.
pub fn pieces(frames: usize) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut s = 0;
    loop {
        let n = T.min(frames.saturating_sub(s));
        v.push((s, n));
        if s + T >= frames {
            return v;
        }
        s += T - OVERLAP;
    }
}

/// Weight of frame `l` of a piece (crossfades add up to one).
fn weight(l: usize, first: bool, last: bool) -> f32 {
    if !first && l < OVERLAP {
        return (l as f32 + 0.5) / OVERLAP as f32;
    }
    if !last && l >= T - OVERLAP {
        return 1.0 - (l - (T - OVERLAP)) as f32 / OVERLAP as f32 - 0.5 / OVERLAP as f32;
    }
    1.0
}

/// The sources' masks for one piece's magnitudes: `outs` are the nets'
/// last-layer outputs (logits); returns per source (T, F, 2) masks that
/// add up to one.
pub fn masks(input: &Tensor, outs: &[Tensor], softmax: bool) -> Vec<Vec<f32>> {
    let s = outs.len();
    let n = input.d.len();
    let mut est: Vec<Vec<f32>> = vec![vec![0.0; n]; s];
    if softmax {
        for i in 0..n {
            let m = outs.iter().map(|o| o.d[i]).fold(f32::MIN, f32::max);
            let sum: f32 = outs.iter().map(|o| (o.d[i] - m).exp()).sum();
            for (k, o) in outs.iter().enumerate() {
                est[k][i] = (o.d[i] - m).exp() / sum * input.d[i];
            }
        }
    } else {
        for (k, o) in outs.iter().enumerate() {
            for i in 0..n {
                est[k][i] = input.d[i] / (1.0 + (-o.d[i]).exp());
            }
        }
    }
    const EPS: f32 = 1e-10;
    for i in 0..n {
        let sum: f32 = est.iter().map(|e| e[i] * e[i]).sum::<f32>() + EPS;
        for e in est.iter_mut() {
            e[i] = (e[i] * e[i] + EPS / s as f32) / sum;
        }
    }
    est
}

/// Separate `chans` (one or two channels at `rate`) into the model's
/// sources, each as many channels and frames as the input. None:
/// cancelled.
pub fn separate(
    model: &Model,
    chans: &[Vec<f32>],
    rate: u32,
    ctl: &Control,
) -> Result<Option<Vec<Vec<Vec<f32>>>>, String> {
    let s = model.sources.len();
    if chans.is_empty() || chans.len() > 2 || s < 2 || model.nets.len() != s {
        return Err("STEM SPLIT: one or two channels".into());
    }
    let len = chans[0].len();
    if chans.iter().any(|c| c.len() != len) {
        return Err("STEM SPLIT: the channels differ in length".into());
    }
    ctl.set(0.0);
    // Stereo at the model's rate.
    let threads = ctl.threads();
    let mut at44 = resample_all(
        chans.iter().map(|c| c.as_slice()).collect(),
        rate,
        RATE,
        threads,
    );
    let l = at44.remove(0);
    let r = if at44.is_empty() {
        l.clone()
    } else {
        at44.remove(0)
    };
    let n44 = l.len();
    let frames = n44.div_ceil(HOP) + 3;
    let win = hann(N);
    let fft = Fft::new(N);
    // The stems but the last (it is the rest), two channels each.
    let mut out: Vec<[Vec<f32>; 2]> = (0..s - 1)
        .map(|_| [vec![0.0; n44], vec![0.0; n44]])
        .collect();
    let all = pieces(frames);
    let steps = (all.len() * s * 12) as f64;
    let mut done = 0.0f64;
    let mut buf = vec![Complex::ZERO; N];
    for (pi, &(p0, pn)) in all.iter().enumerate() {
        if !ctl.go_on() {
            return Ok(None);
        }
        let (first, last) = (pi == 0, pi + 1 == all.len());
        // The piece's spectra (both channels at once: L + iR).
        let mut spec: Vec<[Vec<Complex>; 2]> = Vec::with_capacity(pn);
        let mut input = Tensor::zeros(T, F, 2);
        let mut peak = 0f32;
        for li in 0..pn {
            let start = (p0 + li) as i64 * HOP as i64 - 3 * HOP as i64;
            for (k, b) in buf.iter_mut().enumerate() {
                let at = start + k as i64;
                *b = if at >= 0 && (at as usize) < n44 {
                    Complex::new(l[at as usize] * win[k], r[at as usize] * win[k])
                } else {
                    Complex::ZERO
                };
            }
            fft.forward(&mut buf);
            let mut sl = vec![Complex::ZERO; N / 2 + 1];
            let mut sr = vec![Complex::ZERO; N / 2 + 1];
            for k in 0..=N / 2 {
                let a = buf[k];
                let b = buf[(N - k) % N].conj();
                sl[k] = Complex::new((a.re + b.re) * 0.5, (a.im + b.im) * 0.5);
                // (a - b) / 2i
                sr[k] = Complex::new((a.im - b.im) * 0.5, -(a.re - b.re) * 0.5);
            }
            for k in 0..F {
                let ml = sl[k].norm_sqr().sqrt();
                let mr = sr[k].norm_sqr().sqrt();
                input.d[(li * F + k) * 2] = ml;
                input.d[(li * F + k) * 2 + 1] = mr;
                peak = peak.max(ml).max(mr);
            }
            spec.push([sl, sr]);
        }
        // Silence: nothing to give out (the rest keeps it all).
        if peak < 1e-7 {
            done += (s * 12) as f64;
            ctl.set(done / steps * 0.97);
            continue;
        }
        let mut outs = Vec::with_capacity(s);
        for net in &model.nets {
            let mut step = || {
                done += 1.0;
                ctl.set(done / steps * 0.97);
                ctl.go_on()
            };
            match net.logits(&input, threads, &mut step) {
                Some(o) => outs.push(o),
                None => return Ok(None),
            }
        }
        let m = masks(&input, &outs, model.softmax);
        drop(outs);
        // Each stem's frames back to sound, weighted for the crossfades.
        for (mask, o) in m.iter().zip(out.iter_mut()) {
            for (li, sp) in spec.iter().enumerate() {
                let w = weight(li, first, last);
                let ext = |ch: usize| -> f32 {
                    let mut a = 0.0;
                    for k in EXT_FROM..F {
                        a += mask[(li * F + k) * 2 + ch];
                    }
                    a / (F - EXT_FROM) as f32
                };
                let (el, er) = (ext(0), ext(1));
                let gain = |k: usize, ch: usize| -> f32 {
                    w * if k < F {
                        mask[(li * F + k) * 2 + ch]
                    } else if ch == 0 {
                        el
                    } else {
                        er
                    }
                };
                for k in 0..=N / 2 {
                    let (gl, gr) = (gain(k, 0), gain(k, 1));
                    let yl = Complex::new(sp[0][k].re * gl, sp[0][k].im * gl);
                    let yr = Complex::new(sp[1][k].re * gr, sp[1][k].im * gr);
                    // YL + i YR, and its mirror from the conjugates.
                    buf[k] = Complex::new(yl.re - yr.im, yl.im + yr.re);
                    if k > 0 && k < N / 2 {
                        buf[N - k] = Complex::new(yl.re + yr.im, -yl.im + yr.re);
                    }
                }
                fft.inverse(&mut buf);
                let start = (p0 + li) as i64 * HOP as i64 - 3 * HOP as i64;
                for (k, b) in buf.iter().enumerate() {
                    let at = start + k as i64;
                    if at >= 0 && (at as usize) < n44 {
                        o[0][at as usize] += b.re * win[k] / 1.5;
                        o[1][at as usize] += b.im * win[k] / 1.5;
                    }
                }
            }
        }
    }
    if !ctl.go_on() {
        return Ok(None);
    }
    // Back to the recording's rate and channels; the last stem is the rest.
    let mut stems: Vec<Vec<Vec<f32>>> = Vec::with_capacity(s);
    let flat: Vec<&[f32]> = out
        .iter()
        .flat_map(|[a, b]| [a.as_slice(), b.as_slice()])
        .collect();
    let mut back = resample_all(flat, RATE, rate, threads).into_iter();
    drop(out);
    while let (Some(mut a), Some(mut b)) = (back.next(), back.next()) {
        a.resize(len, 0.0);
        b.resize(len, 0.0);
        stems.push(if chans.len() == 1 {
            vec![a.iter().zip(&b).map(|(x, y)| 0.5 * (x + y)).collect()]
        } else {
            vec![a, b]
        });
    }
    let rest: Vec<Vec<f32>> = chans
        .iter()
        .enumerate()
        .map(|(ch, x)| {
            let mut y = x.clone();
            for st in &stems {
                for (v, d) in y.iter_mut().zip(&st[ch]) {
                    *v -= d;
                }
            }
            y
        })
        .collect();
    stems.push(rest);
    ctl.set(1.0);
    Ok(Some(stems))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phase_table_resamples_like_the_import() {
        let x: Vec<f32> = (0..20000)
            .map(|i| ((i as f32 * 0.013).sin() + (i as f32 * 0.31).sin() * 0.3) * 0.5)
            .collect();
        for (a, b) in [
            (48000, 44100),
            (44100, 48000),
            (96000, 44100),
            (22050, 44100),
        ] {
            let want = crate::engine::media::resample(&x, a, b);
            let got = Phases::new(a, b).unwrap().run(&x);
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(&want) {
                assert!((g - w).abs() < 1e-5, "{a}->{b}: {g} {w}");
            }
        }
    }

    #[test]
    fn pieces_cover_every_frame_and_the_crossfades_add_to_one() {
        for frames in [1, 100, 512, 513, 896, 897, 3000] {
            let p = pieces(frames);
            let mut cover = vec![0f32; frames];
            for (i, &(s, n)) in p.iter().enumerate() {
                for l in 0..n {
                    cover[s + l] += weight(l, i == 0, i + 1 == p.len());
                }
            }
            for (f, c) in cover.iter().enumerate() {
                assert!((c - 1.0).abs() < 1e-5, "{frames}: frame {f} weighs {c}");
            }
        }
    }

    #[test]
    fn masks_add_up_to_one() {
        let input = Tensor {
            t: 1,
            f: 3,
            c: 2,
            d: vec![0.0, 1.0, 2.0, 0.5, 3.0, 1e-3],
        };
        let outs: Vec<Tensor> = (0..4)
            .map(|k| Tensor {
                d: input
                    .d
                    .iter()
                    .enumerate()
                    .map(|(i, _)| (i + k) as f32 * 0.7 - 2.0)
                    .collect(),
                ..input.clone()
            })
            .collect();
        for softmax in [false, true] {
            let m = masks(&input, &outs, softmax);
            for i in 0..input.d.len() {
                let s: f32 = m.iter().map(|x| x[i]).sum();
                assert!((s - 1.0).abs() < 1e-4, "{s}");
            }
        }
    }
}

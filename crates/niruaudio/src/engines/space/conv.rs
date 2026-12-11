//! A non-uniformly partitioned convolver with no latency.
//!
//! The first `HEAD` taps of the impulse response are convolved directly,
//! sample by sample. The rest is cut into partitions of three sizes, each
//! run in the frequency domain (overlap-save, FFT of twice the partition):
//!
//! | level | block | IR samples        | when the block's work is done        |
//! | ----- | ----- | ----------------- | ------------------------------------ |
//! | 0     | 128   | 128 .. 2048       | at once, at the end of each block    |
//! | 1     | 1024  | 2048 .. 16384     | spread over the next 1024 samples    |
//! | 2     | 8192  | 16384 .. the end  | spread over the next 8192 samples    |
//!
//! A level whose partitions start two of its blocks into the response has
//! one block of slack: the output it computes from an input block is first
//! needed a whole block later, so its FFTs and multiply-adds are spread in
//! small steps over that block instead of landing on one sample. Nothing
//! is delayed, so the reported latency is 0.
//!
//! Both input channels share one complex FFT (left in the real part, right
//! in the imaginary part), and so do both outputs. Routes say which input
//! feeds which output through which filter: mono (one filter for both),
//! stereo (left to left, right to right) or true stereo (four filters).
//!
//! The structure follows NIRUNAM's cabinet convolver
//! (plugins/nirunam/src/cab.rs), which has a direct head and one level.
use crate::dsp::fft::Complex;
use crate::engines::space::fft::Fft;

/// The directly convolved head, in samples.
pub const HEAD: usize = 128;
/// (block size, first IR sample, end) of each FFT level.
const LEVELS: [(usize, usize, usize); 3] = [
    (128, 128, 2048),
    (1024, 2048, 16384),
    (8192, 16384, usize::MAX),
];
/// The largest FFT block (silence must last this long, plus the response,
/// before the convolver may skip work).
const MAX_BLOCK: usize = 8192;

/// One input channel to one output channel through one filter.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Route {
    input: usize,
    output: usize,
    filter: usize,
}

struct Level {
    l: usize,
    bins: usize,
    parts: usize,
    /// Done at the block's end (level 0) or spread over the next block.
    sync: bool,
    fft: Fft,
    /// Spectra of the partitions, `parts * bins` per filter (real and
    /// imaginary parts apart, so the multiply-adds vectorise).
    spec: Vec<[Vec<f32>; 2]>,
    /// Spectra of past input blocks per input channel, newest at `fdl_pos`.
    fdl: [[Vec<f32>; 2]; 2],
    fdl_pos: usize,
    prev: [Vec<f32>; 2],
    cur: [Vec<f32>; 2],
    /// The input window, then the output, of the job in progress.
    work: Vec<Complex>,
    acc: [[Vec<f32>; 2]; 2],
    /// The output playing now and the one being computed.
    out_cur: [Vec<f32>; 2],
    out_next: [Vec<f32>; 2],
    /// The next step of the job (`parts + 2` steps; idle when done).
    step: usize,
}

/// A zeroed buffer with every page written, so the audio thread never
/// takes a page fault on first use.
fn zeros<T: Copy>(n: usize, zero: T) -> Vec<T> {
    let mut v = vec![zero; n];
    for x in v.iter_mut().step_by(256) {
        // SAFETY: a valid, aligned element of `v`.
        unsafe { std::ptr::write_volatile(x, zero) };
    }
    v
}

fn pair(n: usize) -> [Vec<f32>; 2] {
    [zeros(n, 0.0f32), zeros(n, 0.0f32)]
}

impl Level {
    fn new(l: usize, parts: usize, sync: bool, filters: &[&[f32]], start: usize) -> Level {
        let n = 2 * l;
        let bins = l + 1;
        let fft = Fft::new(n);
        let mut spec: Vec<[Vec<f32>; 2]> = (0..filters.len()).map(|_| pair(parts * bins)).collect();
        let mut buf = vec![Complex::ZERO; n];
        // Two filters per FFT: one in the real part, one in the imaginary.
        let mut f = 0;
        while f < filters.len() {
            let other = (f + 1 < filters.len()).then_some(f + 1);
            for p in 0..parts {
                buf.fill(Complex::ZERO);
                let at = start + p * l;
                for (k, b) in buf.iter_mut().take(l).enumerate() {
                    b.re = filters[f].get(at + k).copied().unwrap_or(0.0);
                    if let Some(g) = other {
                        b.im = filters[g].get(at + k).copied().unwrap_or(0.0);
                    }
                }
                fft.forward(&mut buf);
                for k in 0..bins {
                    let z = buf[k];
                    let zn = buf[(n - k) % n];
                    let i = p * bins + k;
                    spec[f][0][i] = 0.5 * (z.re + zn.re);
                    spec[f][1][i] = 0.5 * (z.im - zn.im);
                    if let Some(g) = other {
                        spec[g][0][i] = 0.5 * (z.im + zn.im);
                        spec[g][1][i] = -0.5 * (z.re - zn.re);
                    }
                }
            }
            f += 2;
        }
        Level {
            l,
            bins,
            parts,
            sync,
            fft,
            spec,
            fdl: [pair(parts * bins), pair(parts * bins)],
            fdl_pos: 0,
            prev: pair(l),
            cur: pair(l),
            work: zeros(n, Complex::ZERO),
            acc: [pair(bins), pair(bins)],
            out_cur: pair(l),
            out_next: pair(l),
            step: parts + 2,
        }
    }

    fn steps(&self) -> usize {
        self.parts + 2
    }

    fn reset(&mut self) {
        for c in 0..2 {
            for k in 0..2 {
                self.fdl[c][k].fill(0.0);
                self.acc[c][k].fill(0.0);
            }
            self.prev[c].fill(0.0);
            self.cur[c].fill(0.0);
            self.out_cur[c].fill(0.0);
            self.out_next[c].fill(0.0);
        }
        self.work.fill(Complex::ZERO);
        self.fdl_pos = 0;
        self.step = self.steps();
    }

    /// An input block is complete: start the job that turns it into output.
    fn boundary(&mut self, routes: &[Route]) {
        if !self.sync {
            self.finish(routes);
            std::mem::swap(&mut self.out_cur, &mut self.out_next);
        }
        let l = self.l;
        for k in 0..l {
            self.work[k] = Complex::new(self.prev[0][k], self.prev[1][k]);
            self.work[l + k] = Complex::new(self.cur[0][k], self.cur[1][k]);
        }
        for c in 0..2 {
            std::mem::swap(&mut self.prev[c], &mut self.cur[c]);
        }
        self.step = 0;
        if self.sync {
            self.finish(routes);
            std::mem::swap(&mut self.out_cur, &mut self.out_next);
        }
    }

    fn finish(&mut self, routes: &[Route]) {
        while self.step < self.steps() {
            self.run_step(routes);
        }
    }

    /// Run steps until `target` of them are done.
    fn advance(&mut self, target: usize, routes: &[Route]) {
        let target = target.min(self.steps());
        while self.step < target {
            self.run_step(routes);
        }
    }

    fn run_step(&mut self, routes: &[Route]) {
        let (l, bins, parts) = (self.l, self.bins, self.parts);
        let n = 2 * l;
        match self.step {
            0 => {
                self.fft.forward(&mut self.work);
                self.fdl_pos = (self.fdl_pos + parts - 1) % parts;
                let at = self.fdl_pos * bins;
                let w = &self.work;
                let [f0, f1] = &mut self.fdl;
                for k in 0..bins {
                    let z = w[k];
                    let zn = w[(n - k) % n];
                    f0[0][at + k] = 0.5 * (z.re + zn.re);
                    f0[1][at + k] = 0.5 * (z.im - zn.im);
                    f1[0][at + k] = 0.5 * (z.im + zn.im);
                    f1[1][at + k] = -0.5 * (z.re - zn.re);
                }
                for a in self.acc.iter_mut().flatten() {
                    a.fill(0.0);
                }
            }
            s if s <= parts => {
                // Partition p meets the input p blocks before the newest.
                let p = s - 1;
                let slot = (self.fdl_pos + p) % parts;
                let xs = slot * bins..(slot + 1) * bins;
                let hs = p * bins..(p + 1) * bins;
                for r in routes {
                    let x = &self.fdl[r.input];
                    let h = &self.spec[r.filter];
                    let [ar, ai] = &mut self.acc[r.output];
                    cmac(
                        ar,
                        ai,
                        &x[0][xs.clone()],
                        &x[1][xs.clone()],
                        &h[0][hs.clone()],
                        &h[1][hs.clone()],
                    );
                }
            }
            _ => {
                let ([ar, ai], [br, bi]) = (&self.acc[0], &self.acc[1]);
                let w = &mut self.work;
                for k in 0..bins {
                    w[k] = Complex::new(ar[k] - bi[k], ai[k] + br[k]);
                    if k > 0 && k < l {
                        w[n - k] = Complex::new(ar[k] + bi[k], -ai[k] + br[k]);
                    }
                }
                self.fft.inverse(w);
                for k in 0..l {
                    self.out_next[0][k] = w[l + k].re;
                    self.out_next[1][k] = w[l + k].im;
                }
            }
        }
        self.step += 1;
    }
}

/// acc += x * h, bin by bin (real and imaginary parts apart).
#[inline]
fn cmac(ar: &mut [f32], ai: &mut [f32], xr: &[f32], xi: &[f32], hr: &[f32], hi: &[f32]) {
    let n = ar
        .len()
        .min(ai.len())
        .min(xr.len())
        .min(xi.len())
        .min(hr.len())
        .min(hi.len());
    let (ar, ai) = (&mut ar[..n], &mut ai[..n]);
    let (xr, xi, hr, hi) = (&xr[..n], &xi[..n], &hr[..n], &hi[..n]);
    for k in 0..n {
        ar[k] += xr[k] * hr[k] - xi[k] * hi[k];
        ai[k] += xr[k] * hi[k] + xi[k] * hr[k];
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

pub struct Convolver {
    routes: [Route; 4],
    nroutes: usize,
    /// The head of each filter, reversed.
    head: Vec<Vec<f32>>,
    /// Recent input twice over, so a window is always contiguous.
    hist: [Vec<f32>; 2],
    hpos: usize,
    levels: Vec<Level>,
    /// Samples processed (the levels' clock).
    count: u64,
    /// Input samples in a row that were silent, and how many it takes
    /// before every buffer is zero and the work can be skipped.
    quiet: u64,
    flush: u64,
    len: usize,
    empty: bool,
}

impl Convolver {
    /// From one (mono), two (stereo) or four (true stereo: L to L, L to R,
    /// R to L, R to R) filters at the host rate.
    pub fn new(filters: &[Vec<f32>]) -> Convolver {
        let nothing = [0.0f32];
        let empty = filters.is_empty();
        let filters: Vec<&[f32]> = if empty {
            vec![&nothing[..]]
        } else {
            filters.iter().take(4).map(|f| f.as_slice()).collect()
        };
        let (routes, nroutes) = match filters.len() {
            1 => (
                [
                    Route {
                        input: 0,
                        output: 0,
                        filter: 0,
                    },
                    Route {
                        input: 1,
                        output: 1,
                        filter: 0,
                    },
                    Route {
                        input: 0,
                        output: 0,
                        filter: 0,
                    },
                    Route {
                        input: 0,
                        output: 0,
                        filter: 0,
                    },
                ],
                2,
            ),
            4 => (
                [
                    Route {
                        input: 0,
                        output: 0,
                        filter: 0,
                    },
                    Route {
                        input: 0,
                        output: 1,
                        filter: 1,
                    },
                    Route {
                        input: 1,
                        output: 0,
                        filter: 2,
                    },
                    Route {
                        input: 1,
                        output: 1,
                        filter: 3,
                    },
                ],
                4,
            ),
            _ => (
                [
                    Route {
                        input: 0,
                        output: 0,
                        filter: 0,
                    },
                    Route {
                        input: 1,
                        output: 1,
                        filter: 1,
                    },
                    Route {
                        input: 0,
                        output: 0,
                        filter: 0,
                    },
                    Route {
                        input: 0,
                        output: 0,
                        filter: 0,
                    },
                ],
                2,
            ),
        };
        let filters = if filters.len() == 3 {
            &filters[..2]
        } else {
            &filters[..]
        };
        let len = filters.iter().map(|f| f.len()).max().unwrap_or(1).max(1);
        let head = filters
            .iter()
            .map(|f| {
                let mut h = vec![0.0f32; HEAD];
                for (k, v) in f.iter().take(HEAD).enumerate() {
                    h[HEAD - 1 - k] = *v;
                }
                h
            })
            .collect();
        let mut levels = Vec::new();
        for (l, start, end) in LEVELS {
            if len <= start {
                break;
            }
            let parts = (len.min(end) - start).div_ceil(l);
            levels.push(Level::new(l, parts, l == LEVELS[0].0, filters, start));
        }
        let flush = (len + 3 * MAX_BLOCK + 2 * HEAD) as u64;
        Convolver {
            routes,
            nroutes,
            head,
            hist: pair(2 * HEAD),
            hpos: 0,
            levels,
            count: 0,
            quiet: flush,
            flush,
            len,
            empty,
        }
    }

    /// The impulse response's length in samples.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Made without a response (it plays nothing).
    pub fn is_empty(&self) -> bool {
        self.empty
    }

    /// Input to output, in samples (none).
    pub fn latency(&self) -> usize {
        0
    }

    pub fn reset(&mut self) {
        for h in self.hist.iter_mut() {
            h.fill(0.0);
        }
        for lv in self.levels.iter_mut() {
            lv.reset();
        }
        self.hpos = 0;
        self.count = 0;
        self.quiet = self.flush;
    }

    /// Whether the last block did no work (long silence in and out).
    pub fn idle(&self) -> bool {
        self.quiet >= self.flush
    }

    /// Convolve a stereo block in place.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let mut at = 0;
        while at < n {
            let phase = (self.count % HEAD as u64) as usize;
            let len = (HEAD - phase).min(n - at);
            let (cl, cr) = (&mut l[at..at + len], &mut r[at..at + len]);
            // Long silence: every buffer is zero, so is the output.
            let silent = cl.iter().chain(cr.iter()).all(|v| v.abs() < 1e-30);
            if silent {
                self.quiet = self.quiet.saturating_add(len as u64);
                if self.quiet >= self.flush {
                    cl.fill(0.0);
                    cr.fill(0.0);
                    at += len;
                    continue;
                }
            } else {
                self.quiet = 0;
            }
            self.chunk(cl, cr);
            at += len;
        }
    }

    /// A piece that does not cross a 128-sample boundary.
    fn chunk(&mut self, l: &mut [f32], r: &mut [f32]) {
        let len = l.len();
        let routes = &self.routes[..self.nroutes];
        for lv in self.levels.iter_mut() {
            let pos = (self.count % lv.l as u64) as usize;
            lv.cur[0][pos..pos + len].copy_from_slice(l);
            lv.cur[1][pos..pos + len].copy_from_slice(r);
        }
        for i in 0..len {
            let x = [l[i], r[i]];
            for (c, h) in self.hist.iter_mut().enumerate() {
                h[self.hpos] = x[c];
                h[self.hpos + HEAD] = x[c];
            }
            let mut y = [0.0f32; 2];
            for rt in routes {
                let win = &self.hist[rt.input][self.hpos + 1..self.hpos + 1 + HEAD];
                y[rt.output] += dot(win, &self.head[rt.filter]);
            }
            self.hpos = (self.hpos + 1) % HEAD;
            l[i] = y[0];
            r[i] = y[1];
        }
        for lv in self.levels.iter() {
            let pos = (self.count % lv.l as u64) as usize;
            for (o, s) in l.iter_mut().zip(&lv.out_cur[0][pos..pos + len]) {
                *o += s;
            }
            for (o, s) in r.iter_mut().zip(&lv.out_cur[1][pos..pos + len]) {
                *o += s;
            }
        }
        self.count += len as u64;
        for lv in self.levels.iter_mut() {
            let phase = (self.count % lv.l as u64) as usize;
            if phase == 0 {
                lv.boundary(routes);
            } else if !lv.sync {
                // Spread the job evenly, done a little before it is needed.
                let span = lv.l - HEAD;
                let target = (lv.steps() * phase.min(span)).div_ceil(span);
                lv.advance(target, routes);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::Noise;

    fn direct(h: &[f32], x: &[f32]) -> Vec<f64> {
        (0..x.len())
            .map(|n| {
                (0..h.len().min(n + 1))
                    .map(|k| h[k] as f64 * x[n - k] as f64)
                    .sum::<f64>()
            })
            .collect()
    }

    fn noise(seed: u32, n: usize, decay: f32) -> Vec<f32> {
        let mut g = Noise::new(seed);
        (0..n)
            .map(|k| g.next() * (-(k as f32) / decay).exp())
            .collect()
    }

    /// Process in blocks of awkward sizes.
    fn run(conv: &mut Convolver, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut at = 0;
        for size in [1usize, 77, 128, 500, 3, 1024, 64].iter().cycle() {
            if at >= n {
                break;
            }
            let e = (at + size).min(n);
            conv.process(&mut l[at..e], &mut r[at..e]);
            at = e;
        }
    }

    #[test]
    fn equals_direct_convolution_for_every_layout() {
        for (len, layout) in [
            (50usize, 1usize),
            (128, 2),
            (129, 1),
            (2047, 2),
            (2049, 4),
            (5000, 2),
            (16385, 4),
            (30000, 2),
        ] {
            let filters: Vec<Vec<f32>> = (0..layout)
                .map(|c| noise(10 + c as u32, len, len as f32 / 3.0))
                .collect();
            let n = len + 20000;
            let xl = noise(1, n, 1e9);
            let xr = noise(2, n, 1e9);
            let mut conv = Convolver::new(&filters);
            assert_eq!(conv.latency(), 0);
            let (mut l, mut r) = (xl.clone(), xr.clone());
            run(&mut conv, &mut l, &mut r);
            let (wl, wr) = match layout {
                1 => (direct(&filters[0], &xl), direct(&filters[0], &xr)),
                2 => (direct(&filters[0], &xl), direct(&filters[1], &xr)),
                _ => {
                    let add = |a: Vec<f64>, b: Vec<f64>| -> Vec<f64> {
                        a.iter().zip(&b).map(|(x, y)| x + y).collect()
                    };
                    (
                        add(direct(&filters[0], &xl), direct(&filters[2], &xr)),
                        add(direct(&filters[1], &xl), direct(&filters[3], &xr)),
                    )
                }
            };
            let peak = wl.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let err = l
                .iter()
                .zip(&wl)
                .chain(r.iter().zip(&wr))
                .fold(0.0f64, |m, (a, b)| m.max((*a as f64 - b).abs()));
            eprintln!("len {len} layout {layout}: error {:.1e} of {peak:.1}", err);
            assert!(err < 2e-5 * peak.max(1.0), "{len} {layout}: {err}");
        }
    }

    #[test]
    fn silence_is_skipped_and_the_tail_resumes_exactly() {
        let h = noise(5, 20000, 4000.0);
        let mut a = Convolver::new(std::slice::from_ref(&h));
        let mut b = Convolver::new(std::slice::from_ref(&h));
        // a: a burst, a long silence (skipped), another burst.
        let gap = 100_000;
        let mut x = noise(6, 3000, 1e9);
        x.extend(std::iter::repeat_n(0.0, gap));
        x.extend(noise(7, 3000, 1e9));
        x.extend(std::iter::repeat_n(0.0, 30000));
        let (mut l, mut r) = (x.clone(), x.clone());
        run(&mut a, &mut l, &mut r);
        let want = direct(&h, &x);
        let err = l
            .iter()
            .zip(&want)
            .fold(0.0f64, |m, (p, q)| m.max((*p as f64 - q).abs()));
        assert!(err < 1e-4, "{err}");
        // b never skipped a block it needed.
        let mut z = vec![0.0f32; 1000];
        let mut z2 = z.clone();
        b.process(&mut z, &mut z2);
        assert!(z.iter().all(|v| *v == 0.0));
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    #[test]
    #[ignore]
    fn cost_by_length() {
        let mut g = crate::dsp::Noise::new(3);
        for len in [128usize, 2048, 16384, 100_000, 288_000, 960_000] {
            let f: Vec<Vec<f32>> = (0..2)
                .map(|_| (0..len).map(|_| g.next()).collect())
                .collect();
            let mut c = Convolver::new(&f);
            let n = 48000 * 5;
            let mut l: Vec<f32> = (0..n).map(|_| g.next()).collect();
            let mut r = l.clone();
            let t = std::time::Instant::now();
            let mut worst = std::time::Duration::ZERO;
            for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
                let s = std::time::Instant::now();
                c.process(a, b);
                worst = worst.max(s.elapsed());
            }
            eprintln!(
                "{len}: {:.2} % worst {:?}",
                t.elapsed().as_secs_f64() / 5.0 * 100.0,
                worst
            );
        }
        let fft = crate::engines::space::fft::Fft::new(16384);
        let mut x = vec![Complex::new(1.0, 0.5); 16384];
        let t = std::time::Instant::now();
        for _ in 0..100 {
            fft.forward(&mut x);
        }
        eprintln!("fft 16384: {:?}", t.elapsed() / 100);
    }
}

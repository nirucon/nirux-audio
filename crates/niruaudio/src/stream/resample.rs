//! Rate conversion of kit samples to the host rate, on the loader and
//! streamer threads (never on the audio thread).
//!
//! A polyphase windowed-sinc filter (Kaiser window, beta 9) with the
//! cutoff below the lower of the two Nyquist frequencies, so a 96 kHz kit
//! in a 48 kHz project loses what it cannot carry instead of folding it
//! back. Output frame `n` sits at input position `n * rin / rout`; its
//! phase is exact for every common pair of rates (the table has one row
//! per phase, `rout / gcd` rows, up to 4096; odder pairs round the phase
//! to 1/4096 of an input frame). Each output frame depends only on its
//! position and the input, and the dot product has a fixed order, so a
//! sample resampled whole (RAM) and the same sample resampled a chunk at
//! a time (streaming) are bit-identical.
//!
//! Tuning (per-piece Tune) still uses the voice's Hermite interpolator,
//! now on data that is already band-limited at the host rate.

/// Zero crossings of the sinc on each side.
const ZEROS: f64 = 40.0;
/// Kaiser beta: about 90 dB stopband.
const BETA: f64 = 9.0;
/// The largest phase table.
const MAX_PHASES: u64 = 4096;

pub struct Resampler {
    rin: u64,
    rout: u64,
    phases: u64,
    /// Taps on each side; a row has `2 * half` taps.
    half: usize,
    /// `phases` rows of `2 * half` taps.
    table: Vec<f32>,
}

impl std::fmt::Debug for Resampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Resampler({} -> {}, {} taps)",
            self.rin,
            self.rout,
            self.taps()
        )
    }
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// Modified Bessel function of the first kind, order 0.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..200 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

impl Resampler {
    /// A converter from `rin` to `rout` frames per second.
    pub fn new(rin: u32, rout: u32) -> Resampler {
        let (rin, rout) = (rin.max(1) as u64, rout.max(1) as u64);
        let g = gcd(rin, rout);
        let phases = (rout / g).min(MAX_PHASES);
        // Cutoff (cycles per input frame): the transition band ends at the
        // lower Nyquist frequency.
        let m = (rout as f64 / rin as f64).min(1.0);
        // Kaiser's estimate of the transition width, relative to fc.
        let atten = BETA / 0.1102 + 8.7;
        let width = 2.0 * (atten - 8.0) / (28.71 * ZEROS);
        let fc = 0.5 * m / (1.0 + width * 0.5);
        let t = ZEROS / (2.0 * fc);
        let half = t.ceil() as usize + 1;
        let taps = 2 * half;
        let i0b = bessel_i0(BETA);
        let mut table = vec![0.0f32; phases as usize * taps];
        for ph in 0..phases as usize {
            let frac = ph as f64 / phases as f64;
            let row = &mut table[ph * taps..(ph + 1) * taps];
            let mut sum = 0.0f64;
            let mut vals = vec![0.0f64; taps];
            for (k, v) in vals.iter_mut().enumerate() {
                let x = (k as f64 - half as f64 + 1.0) - frac;
                if x.abs() >= t {
                    continue;
                }
                let a = 2.0 * fc * x;
                let sinc = if a.abs() < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * a).sin() / (std::f64::consts::PI * a)
                };
                let r = x / t;
                let w = bessel_i0(BETA * (1.0 - r * r).max(0.0).sqrt()) / i0b;
                *v = 2.0 * fc * sinc * w;
                sum += *v;
            }
            // Unity gain at DC for every phase.
            for (o, v) in row.iter_mut().zip(&vals) {
                *o = (v / sum) as f32;
            }
        }
        Resampler {
            rin,
            rout,
            phases,
            half,
            table,
        }
    }

    pub fn taps(&self) -> usize {
        2 * self.half
    }

    /// Output frames for `nin` input frames.
    pub fn out_len(&self, nin: usize) -> usize {
        ((nin as u64 * self.rout).div_ceil(self.rin)) as usize
    }

    /// Output frames for an input offset (SFZ `offset`), rounded.
    pub fn out_pos(&self, nin: usize) -> usize {
        ((nin as u64 * self.rout + self.rin / 2) / self.rin) as usize
    }

    /// The input frame and phase of output frame `n`.
    #[inline]
    fn locate(&self, n: usize) -> (i64, usize) {
        let num = n as u64 * self.rin;
        let mut i = num / self.rout;
        let rem = num % self.rout;
        let mut ph = (rem * self.phases + self.rout / 2) / self.rout;
        if ph == self.phases {
            ph = 0;
            i += 1;
        }
        (i as i64, ph as usize)
    }

    /// The input frames output frames `start..start + count` read:
    /// (first input frame, number of frames).
    pub fn in_range(&self, start: usize, count: usize) -> (i64, usize) {
        let (a, _) = self.locate(start);
        let (b, _) = self.locate(start + count.max(1) - 1);
        let first = a - self.half as i64 + 1;
        let last = b + self.half as i64;
        (first, (last - first + 1) as usize)
    }

    /// Output frames `start..start + out.len()` from input window `x`,
    /// which holds input frames `x0..x0 + x.len()` (zeros outside the
    /// file, see `in_range`).
    pub fn render(&self, x: &[f32], x0: i64, start: usize, out: &mut [f32]) {
        let taps = 2 * self.half;
        for (j, o) in out.iter_mut().enumerate() {
            let (i, ph) = self.locate(start + j);
            let b = (i - self.half as i64 + 1 - x0) as usize;
            let h = &self.table[ph * taps..(ph + 1) * taps];
            *o = dot(&x[b..b + taps], h);
        }
    }
}

/// A dot product in a fixed order (eight lanes, then the lanes summed),
/// fast and the same wherever it is called.
#[inline]
fn dot(x: &[f32], h: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let xs = x.chunks_exact(8);
    let hs = h.chunks_exact(8);
    let (xr, hr) = (xs.remainder(), hs.remainder());
    for (a, b) in xs.zip(hs) {
        for l in 0..8 {
            acc[l] += a[l] * b[l];
        }
    }
    let mut s = ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7]));
    for (a, b) in xr.iter().zip(hr) {
        s += a * b;
    }
    s
}

/// Resample a whole planar block (`chans` blocks of `nin` frames) at once.
pub fn whole(r: &Resampler, input: &[f32], chans: usize, nin: usize) -> (Vec<f32>, usize) {
    let nout = r.out_len(nin);
    let mut out = vec![0.0f32; nout * chans];
    let (x0, len) = r.in_range(0, nout);
    let mut win = vec![0.0f32; len];
    for c in 0..chans {
        window(&input[c * nin..(c + 1) * nin], x0, &mut win);
        r.render(&win, x0, 0, &mut out[c * nout..(c + 1) * nout]);
    }
    (out, nout)
}

/// Copy input frames `x0..x0 + win.len()` of `src` into `win`, zeros
/// outside.
pub fn window(src: &[f32], x0: i64, win: &mut [f32]) {
    for (k, w) in win.iter_mut().enumerate() {
        let i = x0 + k as i64;
        *w = if i >= 0 && (i as usize) < src.len() {
            src[i as usize]
        } else {
            0.0
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Level of a sine at `f` Hz in `x` (rate `sr`), dB re amplitude 1,
    /// by correlation over the middle of the signal.
    fn level(x: &[f32], sr: f64, f: f64) -> f64 {
        let n = x.len();
        let (a, b) = (n / 4, 3 * n / 4);
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in x[a..b].iter().enumerate() {
            let w = (std::f64::consts::PI * i as f64 / (b - a) as f64)
                .sin()
                .powi(2);
            let p = 2.0 * std::f64::consts::PI * f * (i + a) as f64 / sr;
            re += *v as f64 * p.cos() * w;
            im += *v as f64 * p.sin() * w;
        }
        let amp = 2.0 * (re * re + im * im).sqrt() / ((b - a) as f64 * 0.5);
        20.0 * amp.max(1e-12).log10()
    }

    fn sine(n: usize, sr: f64, f: f64) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / sr).sin() as f32 * 0.5)
            .collect()
    }

    #[test]
    fn rejects_aliases_and_keeps_the_band() {
        let mut report = Vec::new();
        for (rin, rout, high, pass) in [
            (96000u32, 48000u32, 30000.0, 15000.0),
            (96000, 44100, 26000.0, 15000.0),
            (88200, 48000, 25000.0, 15000.0),
            (48000, 44100, 23000.0, 15000.0),
            (44100, 48000, 0.0, 15000.0),
        ] {
            let r = Resampler::new(rin, rout);
            let n = rin as usize;
            let t = std::time::Instant::now();
            let (y, _) = whole(&r, &sine(n, rin as f64, pass), 1, n);
            let secs = t.elapsed().as_secs_f64();
            let g = level(&y, rout as f64, pass) - 20.0 * 0.5f64.log10();
            assert!(g.abs() < 0.05, "{rin}->{rout} passband {g:.3} dB");
            let mut alias_db = f64::NEG_INFINITY;
            if high > 0.0 {
                let (y, _) = whole(&r, &sine(n, rin as f64, high), 1, n);
                let alias = rout as f64 - high;
                alias_db = level(&y, rout as f64, alias) - 20.0 * 0.5f64.log10();
                assert!(alias_db < -60.0, "{rin}->{rout}: alias {alias_db:.1} dB");
            }
            report.push(format!(
                "{rin}->{rout}: {} taps, alias {alias_db:.1} dB, {:.1} ns per output frame",
                r.taps(),
                secs * 1e9 / y.len() as f64
            ));
        }
        for l in &report {
            println!("{l}");
        }
    }

    #[test]
    fn chunks_equal_whole() {
        for (rin, rout) in [
            (96000u32, 48000u32),
            (44100, 48000),
            (48000, 44100),
            (44100, 47999),
        ] {
            let r = Resampler::new(rin, rout);
            let x: Vec<f32> = (0..20_000)
                .map(|i| ((i as f32 * 0.013).sin() + (i as f32 * 0.9).cos() * 0.3) * 0.5)
                .collect();
            let (all, nout) = whole(&r, &x, 1, x.len());
            let mut at = 0;
            let mut step = 777;
            while at < nout {
                let n = step.min(nout - at);
                let (x0, len) = r.in_range(at, n);
                let mut win = vec![0.0; len];
                window(&x, x0, &mut win);
                let mut out = vec![0.0; n];
                r.render(&win, x0, at, &mut out);
                assert_eq!(&out[..], &all[at..at + n], "{rin}->{rout} at {at}");
                at += n;
                step = step * 3 % 4096 + 1;
            }
        }
    }
}

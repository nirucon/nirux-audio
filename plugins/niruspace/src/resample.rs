//! Copied from crates/niruaudio/src/engines/nam/resample.rs (NIRUSPACE uses `offline`
//! to bring impulse responses and recordings to the host rate).
//!
//! Sample rate conversion for models trained at another rate than the host
//! runs, and for impulse responses: a windowed-sinc (Kaiser) polyphase
//! resampler with exact rational positions, so a pair of them (host to
//! model rate and back) delays by exactly a whole number of host samples.
//!
//! Each output sample at input position u = (m * a - off) / b is the sum
//! of `2 * half` input samples around u. The filter cuts at 90 % of the
//! lower rate's Nyquist frequency.

/// Half the filter length in samples of the lower rate.
pub const HALF: usize = 32;
const BETA: f64 = 8.6;
/// Phase tables with more phases than this interpolate between phases.
const MAX_PHASES: usize = 1024;

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..60 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// Half the filter length in input samples for a conversion a -> b.
pub fn half_width(a: u32, b: u32) -> usize {
    let r = (a as f64 / b as f64).max(1.0);
    (HALF as f64 * r).ceil() as usize
}

/// A streaming converter from rate `a` to rate `b`.
pub struct Stream {
    a: i64,
    b: i64,
    half: usize,
    /// Phases in the table and whether every position hits one exactly.
    phases: usize,
    exact: bool,
    g: i64,
    /// (phases + 1) rows of 2 * half taps.
    table: Vec<f32>,
    /// Input samples with absolute indices base .. base + len.
    buf: Vec<f32>,
    base: i64,
    len: usize,
    /// The next output's position times b.
    num: i64,
}

impl Stream {
    /// Output m sits at input position (m * a - off) / b. `max_push` is
    /// the most input pushed between pulls.
    pub fn new(a: u32, b: u32, off: i64, max_push: usize) -> Stream {
        let (a64, b64) = (a as i64, b as i64);
        let half = half_width(a, b);
        let g = gcd(a as u64, b as u64) as i64;
        let exact_phases = (b64 / g) as usize;
        let exact = exact_phases <= MAX_PHASES && off % g == 0;
        let phases = if exact { exact_phases } else { MAX_PHASES };
        // Cutoff in cycles per input sample.
        let fc = 0.45 * (b as f64 / a as f64).min(1.0);
        let taps = 2 * half;
        let mut table = vec![0.0f32; (phases + 1) * taps];
        for p in 0..=phases {
            let frac = p as f64 / phases as f64;
            let row = &mut table[p * taps..(p + 1) * taps];
            let mut sum = 0.0;
            let mut vals = vec![0.0f64; taps];
            for (j, v) in vals.iter_mut().enumerate() {
                // Tap j reads input floor(u) - half + 1 + j.
                let x = frac + half as f64 - 1.0 - j as f64;
                let t = x / half as f64;
                let win = if t.abs() >= 1.0 {
                    0.0
                } else {
                    bessel_i0(BETA * (1.0 - t * t).sqrt()) / bessel_i0(BETA)
                };
                let arg = 2.0 * fc * x;
                let sinc = if arg.abs() < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * arg).sin() / (std::f64::consts::PI * arg)
                };
                *v = 2.0 * fc * sinc * win;
                sum += *v;
            }
            for (r, v) in row.iter_mut().zip(&vals) {
                *r = (v / sum) as f32;
            }
        }
        // Silence before the start, back to the first output's window.
        let first = (-off).div_euclid(b64) - half as i64 + 1;
        let base = first.min(-(taps as i64));
        let cap = 4 * taps + (-base) as usize + 2 * max_push + 64;
        Stream {
            a: a64,
            b: b64,
            half,
            phases,
            exact,
            g,
            table,
            buf: vec![0.0; cap],
            base,
            len: (-base) as usize,
            num: -off,
        }
    }

    pub fn reset(&mut self, off: i64) {
        let taps = 2 * self.half;
        let first = (-off).div_euclid(self.b) - self.half as i64 + 1;
        self.base = first.min(-(taps as i64));
        self.buf.fill(0.0);
        self.len = (-self.base) as usize;
        self.num = -off;
    }

    /// Add input (keeps only what later outputs still need).
    pub fn push(&mut self, x: &[f32]) {
        if self.len + x.len() > self.buf.len() {
            let need = self.num.div_euclid(self.b) - self.half as i64 + 1;
            let drop = (need - self.base).clamp(0, self.len as i64) as usize;
            self.buf.copy_within(drop..self.len, 0);
            self.len -= drop;
            self.base += drop as i64;
        }
        let room = (self.buf.len() - self.len).min(x.len());
        self.buf[self.len..self.len + room].copy_from_slice(&x[..room]);
        self.len += room;
    }

    /// Write as many outputs as the input allows (up to `out.len()`).
    pub fn pull(&mut self, out: &mut [f32]) -> usize {
        let taps = 2 * self.half;
        let end = self.base + self.len as i64;
        let mut k = 0;
        while k < out.len() {
            let i0 = self.num.div_euclid(self.b);
            let rem = self.num.rem_euclid(self.b);
            if i0 + self.half as i64 >= end {
                break;
            }
            let start = (i0 - self.half as i64 + 1 - self.base) as usize;
            let x = &self.buf[start..start + taps];
            let v = if self.exact {
                let p = (rem / self.g) as usize;
                dot(x, &self.table[p * taps..(p + 1) * taps])
            } else {
                let pf = rem as f64 / self.b as f64 * self.phases as f64;
                let p = (pf as usize).min(self.phases - 1);
                let t = (pf - p as f64) as f32;
                let lo = dot(x, &self.table[p * taps..(p + 1) * taps]);
                let hi = dot(x, &self.table[(p + 1) * taps..(p + 2) * taps]);
                lo + t * (hi - lo)
            };
            out[k] = v;
            k += 1;
            self.num += self.a;
        }
        k
    }
}

#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let mut ca = a.chunks_exact(8);
    let mut cb = b.chunks_exact(8);
    for (x, y) in (&mut ca).zip(&mut cb) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    let mut s: f32 = acc.iter().sum();
    for (x, y) in ca.remainder().iter().zip(cb.remainder()) {
        s += x * y;
    }
    s
}

/// Convert a whole signal (no delay: output m is input position m * a / b).
pub fn offline(x: &[f32], a: u32, b: u32) -> Vec<f32> {
    if a == b {
        return x.to_vec();
    }
    let n_out = ((x.len() as u64 * b as u64).div_ceil(a as u64)) as usize;
    let half = half_width(a, b);
    let mut s = Stream::new(a, b, 0, x.len() + 2 * half + 8);
    s.push(x);
    s.push(&vec![0.0; half + 2]);
    let mut out = vec![0.0; n_out];
    let got = s.pull(&mut out);
    out.truncate(got);
    out
}

/// Running a model at `model` Hz inside a host at `host` Hz: input to the
/// model rate, the model, back to the host rate, with a fixed delay of
/// `latency` host samples.
pub struct Pair {
    down: Stream,
    up: Stream,
    pub latency: usize,
    w1: usize,
    model_rate: u32,
    /// The model's input and output for one host block.
    pub mid_in: Vec<f32>,
    pub mid_out: Vec<f32>,
}

/// The delay of a host -> model -> host conversion, in host samples.
pub fn pair_latency(host: u32, model: u32) -> usize {
    if host == model {
        return 0;
    }
    let w1 = half_width(host, model);
    let w2 = half_width(model, host);
    w1 + (w2 as u64 * host as u64).div_ceil(model as u64) as usize
}

impl Pair {
    pub fn new(host: u32, model: u32, max_block: usize) -> Pair {
        let w1 = half_width(host, model);
        let latency = pair_latency(host, model);
        let mid = (max_block as u64 * model as u64).div_ceil(host as u64) as usize + 8;
        Pair {
            down: Stream::new(host, model, (w1 as i64) * model as i64, max_block),
            up: Stream::new(model, host, (latency - w1) as i64 * model as i64, mid),
            latency,
            w1,
            model_rate: model,
            mid_in: vec![0.0; mid],
            mid_out: vec![0.0; mid],
        }
    }

    pub fn reset(&mut self) {
        let m = self.model_rate as i64;
        self.down.reset(self.w1 as i64 * m);
        self.up.reset((self.latency - self.w1) as i64 * m);
    }

    /// Convert `x` (at most `max_block` samples) down; returns how many
    /// model-rate samples are now in `mid_in`.
    pub fn down(&mut self, x: &[f32]) -> usize {
        self.down.push(x);
        self.down.pull(&mut self.mid_in)
    }

    /// Hand the model's `k` outputs (in `mid_out`) back up into `out`.
    pub fn up(&mut self, k: usize, out: &mut [f32]) {
        self.up.push(&self.mid_out[..k]);
        let got = self.up.pull(out);
        out[got..].fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: f64, f: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (0.5 * (2.0 * std::f64::consts::PI * f * i as f64 / rate).sin()) as f32)
            .collect()
    }

    #[test]
    fn round_trip_keeps_level_and_has_the_reported_latency() {
        for (host, model) in [
            (44100, 48000),
            (96000, 48000),
            (88200, 48000),
            (22050, 48000),
            (48000, 44100),
        ] {
            let n = host as usize;
            let x = sine(host as f64, 997.0, n);
            let mut p = Pair::new(host, model, 512);
            let l = p.latency;
            assert_eq!(l, pair_latency(host, model));
            let mut y = vec![0.0; n];
            let blocks = [512usize, 64, 1, 300, 17];
            let (mut at, mut b) = (0, 0);
            while at < n {
                let len = blocks[b % blocks.len()].min(n - at);
                let k = p.down(&x[at..at + len]);
                let (mi, mo) = (&p.mid_in, &mut p.mid_out);
                mo[..k].copy_from_slice(&mi[..k]); // the identity model
                p.up(k, &mut y[at..at + len]);
                at += len;
                b += 1;
            }
            // y[m] == x[m - latency], after the start.
            let mut err = 0.0f32;
            let (mut ex, mut ey) = (0.0f64, 0.0f64);
            for m in l + 4000..n {
                err = err.max((y[m] - x[m - l]).abs());
                ex += (x[m - l] as f64).powi(2);
                ey += (y[m] as f64).powi(2);
            }
            let db = 10.0 * (ey / ex).log10();
            eprintln!("{host} -> {model}: latency {l}, error {err:.1e}, level {db:+.4} dB");
            assert!(err < 1e-3, "{host}: {err}");
            assert!(db.abs() < 0.01, "{host}: {db}");
        }
        assert_eq!(pair_latency(48000, 48000), 0);
    }

    #[test]
    fn offline_conversion_keeps_a_tone() {
        let x = sine(96000.0, 1000.0, 9600);
        let y = offline(&x, 96000, 48000);
        assert_eq!(y.len(), 4800);
        let want = sine(48000.0, 1000.0, 4800);
        for m in 100..4700 {
            assert!((y[m] - want[m]).abs() < 1e-3, "{m}: {} {}", y[m], want[m]);
        }
        // Above the new Nyquist frequency: gone.
        let x = sine(96000.0, 30000.0, 9600);
        let y = offline(&x, 96000, 48000);
        let peak = y[100..4700].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 1e-3, "{peak}");
        let odd = offline(&sine(44100.0, 500.0, 4410), 44100, 47999);
        assert!((odd.len() as i64 - 4800).abs() <= 1);
    }
}

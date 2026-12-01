//! 2x oversampling with a linear phase half-band FIR, for the chain's
//! non-linear stages (warmth, tape, soft clip).
//!
//! The kit's oversampler uses IIR all-pass half-bands: cheap, but their
//! phase is not linear, so a stage that is "off" still smears transients
//! slightly. A mastering chain must be transparent at neutral settings,
//! so this one is a 63 tap Kaiser windowed half-band (about 90 dB of
//! image rejection, flat within 0.01 dB to 0.42 of the base rate). Its
//! delay is an exact whole number of base rate samples (`DELAY`) and its
//! phase is linear, so a stage that is off (the identity at the high
//! rate) is a pure delay, and switching it on crossfades between two
//! time aligned signals.

/// Taps of the half-band (4m + 3, so the centre is a whole sample).
pub const TAPS: usize = 63;
/// The up and down filters' combined delay in base rate samples.
pub const DELAY: usize = (TAPS - 1) / 2;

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

/// The half-band's odd-phase taps (the even phase is the centre tap 0.5).
fn design() -> Vec<f32> {
    let beta = 8.6;
    let c = (TAPS / 2) as f64;
    let mut h = vec![0.0f64; TAPS];
    for (i, v) in h.iter_mut().enumerate() {
        let n = i as f64 - c;
        let sinc = if n == 0.0 {
            0.5
        } else {
            (std::f64::consts::PI * n * 0.5).sin() / (std::f64::consts::PI * n)
        };
        let r = n / c;
        let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(beta);
        *v = sinc * w;
    }
    // Normalise the odd phase to a gain of exactly 0.5 at DC.
    let odd: Vec<f64> = (0..TAPS)
        .filter(|i| (i + TAPS / 2) % 2 == 1)
        .map(|i| h[i])
        .collect();
    let s: f64 = odd.iter().sum();
    odd.iter().map(|v| (v * 0.5 / s) as f32).collect()
}

fn taps() -> &'static [f32] {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(design)
}

/// One channel of 2x up, a function at the high rate, 2x down.
#[derive(Clone)]
pub struct Os2 {
    h: &'static [f32],
    /// The last 2n inputs, written twice so a window is one slice.
    up: Vec<f32>,
    up_pos: usize,
    /// High rate history of the odd phase input (one per base sample).
    dn_a: Vec<f32>,
    dn_b: Vec<f32>,
    dn_pos: usize,
    /// `idle` ran since the last `process`: the down history is rebuilt
    /// from the inputs before the next `process`.
    stale: bool,
}

impl Default for Os2 {
    fn default() -> Self {
        Self::new()
    }
}

impl Os2 {
    pub fn new() -> Self {
        let h = taps();
        let n = h.len();
        Os2 {
            h,
            up: vec![0.0; 4 * n],
            up_pos: 0,
            dn_a: vec![0.0; 2 * n],
            dn_b: vec![0.0; 2 * n],
            dn_pos: 0,
            stale: false,
        }
    }

    pub fn reset(&mut self) {
        self.up.fill(0.0);
        self.dn_a.fill(0.0);
        self.dn_b.fill(0.0);
        self.up_pos = 0;
        self.dn_pos = 0;
        self.stale = false;
    }

    #[inline]
    fn dot(h: &[f32], x: &[f32]) -> f32 {
        let mut acc = [0.0f32; 8];
        let n = h.len() / 8 * 8;
        for (a, b) in h[..n].chunks_exact(8).zip(x[..n].chunks_exact(8)) {
            for k in 0..8 {
                acc[k] += a[k] * b[k];
            }
        }
        let mut s = (acc[0] + acc[4]) + (acc[1] + acc[5]) + ((acc[2] + acc[6]) + (acc[3] + acc[7]));
        for i in n..h.len() {
            s += h[i] * x[i];
        }
        s
    }

    #[inline]
    fn push(&mut self, x: f32) {
        let w = self.h.len() * 2;
        self.up[self.up_pos] = x;
        self.up[self.up_pos + w] = x;
        self.up_pos = (self.up_pos + 1) % w;
    }

    #[inline]
    fn push_down(&mut self, ya: f32, yb: f32) {
        let n = self.h.len();
        self.dn_a[self.dn_pos] = ya;
        self.dn_a[self.dn_pos + n] = ya;
        self.dn_b[self.dn_pos] = yb;
        self.dn_b[self.dn_pos + n] = yb;
        self.dn_pos = (self.dn_pos + 1) % n;
    }

    /// The stage is off: a plain delay of `DELAY` samples (the same delay
    /// as the filters), cheap. The inputs are kept, so `process` can
    /// start again seamlessly.
    #[inline]
    pub fn bypass(&mut self, x: f32) -> f32 {
        self.push(x);
        self.stale = true;
        let w = self.h.len() * 2;
        // The newest sample sits at up_pos + w - 1.
        self.up[self.up_pos + w - 1 - DELAY]
    }

    /// Fill the down history with what the identity would have made.
    fn rebuild(&mut self) {
        let n = self.h.len();
        for j in 0..n {
            let s = self.up_pos + j + 1;
            let win = &self.up[s..s + n];
            let ya = 2.0 * Self::dot(self.h, win);
            let yb = win[n / 2];
            self.push_down(ya, yb);
        }
        self.stale = false;
    }

    /// Process one base rate sample through `f` at twice the rate.
    #[inline]
    pub fn process(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        if self.stale {
            self.rebuild();
        }
        let n = self.h.len();
        self.push(x);
        // The last n inputs, oldest first.
        let s = self.up_pos + n;
        let hist = &self.up[s..s + n];
        // The centre tap sits n/2 samples back.
        let even = hist[n / 2];
        let odd = 2.0 * Self::dot(self.h, hist);
        // `odd` is the earlier high rate sample, `even` the later one.
        let ya = f(odd);
        let yb = f(even);
        // Down: the same half-band at the high rate, keeping every
        // second output.
        self.push_down(ya, yb);
        let a = &self.dn_a[self.dn_pos..self.dn_pos + n];
        let b = &self.dn_b[self.dn_pos..self.dn_pos + n];
        0.5 * b[n / 2 - 1] + Self::dot(self.h, a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(f: f32, sr: f32, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut os = Os2::new();
        let x: Vec<f32> = (0..n)
            .map(|i| (std::f32::consts::TAU * f * i as f32 / sr).sin() * 0.5)
            .collect();
        let y: Vec<f32> = x.iter().map(|&v| os.process(v, |u| u)).collect();
        (x, y)
    }

    #[test]
    fn delay_is_exact_and_impulse_is_symmetric() {
        let mut os = Os2::new();
        let mut y = Vec::new();
        for i in 0..200 {
            y.push(os.process(if i == 10 { 1.0 } else { 0.0 }, |u| u));
        }
        let (pos, peak) =
            y.iter().enumerate().fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            );
        assert_eq!(pos, 10 + DELAY);
        assert!(peak > 0.95, "{peak}");
        for k in 1..20 {
            assert!((y[pos - k] - y[pos + k]).abs() < 1e-5, "{k}");
        }
    }

    #[test]
    fn bypass_and_process_join_seamlessly() {
        let mut a = Os2::new();
        let mut b = Os2::new();
        let x = |i: usize| (i as f32 * 0.05).sin() * 0.5;
        let mut worst = 0.0f32;
        for i in 0..2000 {
            let ya = a.process(x(i), |u| u);
            let yb = if (500..1200).contains(&i) {
                b.bypass(x(i))
            } else {
                b.process(x(i), |u| u)
            };
            worst = worst.max((ya - yb).abs());
        }
        assert!(worst < 1e-4, "{worst}");
    }

    #[test]
    fn passband_is_flat() {
        for f in [100.0, 1000.0, 10000.0, 18000.0, 20000.0] {
            let (x, y) = run(f, 48000.0, 9600);
            let rx: f32 = x[4800..9000].iter().map(|v| v * v).sum();
            let ry: f32 = y[4800 + DELAY..9000 + DELAY].iter().map(|v| v * v).sum();
            let db = 10.0 * (ry / rx).log10();
            assert!(db.abs() < 0.02, "{f}: {db}");
        }
    }

    #[test]
    fn images_are_rejected() {
        // A tone at the high rate above the base Nyquist must vanish.
        let mut os = Os2::new();
        let mut k = 0usize;
        let mut out = Vec::new();
        for _ in 0..8000 {
            let y = os.process(0.0, |_| {
                k += 1;
                (std::f32::consts::TAU * 30000.0 * k as f32 / 96000.0).sin()
            });
            out.push(y);
        }
        let r = (out[1000..].iter().map(|v| v * v).sum::<f32>() / 7000.0).sqrt();
        assert!(r < 1e-3, "{r}");
    }
}

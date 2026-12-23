//! The engine's own DSP: the master limiter, true peak, loudness (BS.1770
//! K weighting), the click, pan laws. Everything allocates in `new` only.

/// Constant-power pan for a mono source: (left, right) gains, -3 dB in
/// the middle.
#[inline]
pub fn pan_mono(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (a.cos(), a.sin())
}

/// Balance for a stereo source: the far side goes down, the near side
/// stays at unity.
#[inline]
pub fn pan_stereo(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    if p <= 0.0 {
        (1.0, 1.0 + p)
    } else {
        (1.0 - p, 1.0)
    }
}

/// The limiter's look-ahead at `rate` (frames): the master output is this
/// late.
pub fn limiter_look(rate: f32) -> usize {
    ((rate * 0.0015) as usize).max(8)
}

/// A peak limiter with a short look-ahead: a gain that never lets the
/// delayed signal over the ceiling, attacking over the look-ahead and
/// releasing smoothly.
pub struct Limiter {
    look: usize,
    buf: [Vec<f32>; 2],
    pos: usize,
    /// Peak of the window ahead (a running max over `look` samples).
    win: Vec<f32>,
    gain: f32,
    release: f32,
    pub reduction_db: f32,
}

impl Limiter {
    pub fn new(rate: f32) -> Limiter {
        let look = limiter_look(rate);
        Limiter {
            look,
            buf: [vec![0.0; look], vec![0.0; look]],
            pos: 0,
            win: vec![0.0; look],
            gain: 1.0,
            release: 1.0 - (-1.0 / (0.08 * rate)).exp(),
            reduction_db: 0.0,
        }
    }

    /// Latency in samples.
    pub fn latency(&self) -> usize {
        self.look
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], ceiling: f32, on: bool) {
        let mut most = 0.0f32;
        for i in 0..l.len().min(r.len()) {
            let (x, y) = (l[i], r[i]);
            let peak = x.abs().max(y.abs());
            self.win[self.pos] = peak;
            // The largest peak in the look-ahead window (short: a scan).
            let mut ahead = 0.0f32;
            for &v in self.win.iter() {
                ahead = ahead.max(v);
            }
            let want = if on && ahead > ceiling {
                ceiling / ahead
            } else {
                1.0
            };
            if want < self.gain {
                // Reach the needed gain within the look-ahead.
                self.gain += (want - self.gain) * (4.0 / self.look as f32).min(1.0);
            } else {
                self.gain += (want - self.gain) * self.release;
            }
            let dl = self.buf[0][self.pos];
            let dr = self.buf[1][self.pos];
            self.buf[0][self.pos] = x;
            self.buf[1][self.pos] = y;
            self.pos = (self.pos + 1) % self.look;
            let mut ol = dl * self.gain;
            let mut or = dr * self.gain;
            if on {
                // A safety clip for what the smooth gain missed.
                ol = ol.clamp(-ceiling, ceiling);
                or = or.clamp(-ceiling, ceiling);
            }
            l[i] = ol;
            r[i] = or;
            most = most.max(1.0 - self.gain);
        }
        self.reduction_db = -20.0 * (1.0 - most).max(1e-6).log10();
    }

    pub fn reset(&mut self) {
        for b in &mut self.buf {
            b.fill(0.0);
        }
        self.win.fill(0.0);
        self.gain = 1.0;
    }
}

/// 4x oversampled true peak (BS.1770 annex 2 style: a 48-tap polyphase
/// interpolator), per channel.
pub struct TruePeak {
    hist: [[f32; 12]; 2],
    taps: [[f32; 12]; 4],
    pub peak: f32,
}

impl TruePeak {
    pub fn new() -> TruePeak {
        let mut taps = [[0.0f32; 12]; 4];
        let n = 48;
        for (k, t) in (0..n).map(|k| {
            let x = (k as f64 - (n as f64 - 1.0) / 2.0) / 4.0;
            let s = if x.abs() < 1e-9 {
                1.0
            } else {
                (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
            };
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / (n as f64 - 1.0)).cos();
            (k, s * w)
        }) {
            taps[k % 4][k / 4] = t as f32;
        }
        TruePeak {
            hist: [[0.0; 12]; 2],
            taps,
            peak: 0.0,
        }
    }

    pub fn process(&mut self, l: &[f32], r: &[f32]) {
        for i in 0..l.len().min(r.len()) {
            for (c, x) in [l[i], r[i]].into_iter().enumerate() {
                let h = &mut self.hist[c];
                h.copy_within(0..11, 1);
                h[0] = x;
                for ph in &self.taps {
                    let mut acc = 0.0f32;
                    for k in 0..12 {
                        acc += ph[k] * h[k];
                    }
                    self.peak = self.peak.max(acc.abs());
                }
                self.peak = self.peak.max(x.abs());
            }
        }
    }
}

impl Default for TruePeak {
    fn default() -> Self {
        Self::new()
    }
}

/// A biquad in direct form I (f64 state).
#[derive(Clone, Copy, Default)]
struct Bq {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Bq {
    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// BS.1770 K weighting coefficients for `rate` (the two stages).
fn k_filters(rate: f64) -> [Bq; 2] {
    // Stage 1: high shelf (+4 dB at high frequencies).
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let s1 = Bq {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        ..Bq::default()
    };
    // Stage 2: high pass at 38 Hz.
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (std::f64::consts::PI * f0 / rate).tan();
    let a0 = 1.0 + k / q + k * k;
    let s2 = Bq {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        ..Bq::default()
    };
    [s1, s2]
}

/// Momentary (400 ms) and short-term (3 s) loudness, and the 100 ms
/// block energies for the integrated loudness (gated in the control
/// thread). Allocates in `new` only.
pub struct Loudness {
    f: [[Bq; 2]; 2],
    hop: usize,
    acc: f64,
    count: usize,
    /// The last 30 hops (3 s) of mean square.
    hops: [f64; 30],
    at: usize,
    filled: usize,
    pub momentary: f32,
    pub short: f32,
    /// Hops finished since the last `take_hop` (the newest energy).
    pub new_hop: Option<f64>,
}

impl Loudness {
    pub fn new(rate: f32) -> Loudness {
        let k = k_filters(rate as f64);
        Loudness {
            f: [k, k],
            hop: (rate as usize / 10).max(1),
            acc: 0.0,
            count: 0,
            hops: [0.0; 30],
            at: 0,
            filled: 0,
            momentary: -144.0,
            short: -144.0,
            new_hop: None,
        }
    }

    pub fn process(&mut self, l: &[f32], r: &[f32]) {
        for i in 0..l.len().min(r.len()) {
            let [fa, fb] = &mut self.f;
            let a = {
                let [s1, s2] = fa;
                s2.run(s1.run(l[i] as f64))
            };
            let b = {
                let [s1, s2] = fb;
                s2.run(s1.run(r[i] as f64))
            };
            self.acc += a * a + b * b;
            self.count += 1;
            if self.count >= self.hop {
                let ms = self.acc / self.count as f64;
                self.acc = 0.0;
                self.count = 0;
                self.hops[self.at] = ms;
                self.at = (self.at + 1) % 30;
                self.filled = (self.filled + 1).min(30);
                self.new_hop = Some(ms);
                let mean = |n: usize| -> f64 {
                    let n = n.min(self.filled).max(1);
                    (0..n)
                        .map(|k| self.hops[(self.at + 30 - 1 - k) % 30])
                        .sum::<f64>()
                        / n as f64
                };
                self.momentary = lufs(mean(4));
                self.short = lufs(mean(30));
            }
        }
    }
}

/// Loudness of a mean square (two channels summed) in LUFS.
pub fn lufs(ms: f64) -> f32 {
    if ms <= 1e-15 {
        -144.0
    } else {
        (-0.691 + 10.0 * ms.log10()) as f32
    }
}

/// Integrated loudness of 100 ms hop energies (BS.1770: 400 ms blocks
/// with 75 % overlap, absolute gate -70 LUFS, relative gate -10 LU).
pub fn integrated(hops: &[f64]) -> f32 {
    if hops.len() < 4 {
        return -144.0;
    }
    let blocks: Vec<f64> = hops
        .windows(4)
        .map(|w| w.iter().sum::<f64>() / 4.0)
        .collect();
    let abs: Vec<f64> = blocks.into_iter().filter(|&b| lufs(b) > -70.0).collect();
    if abs.is_empty() {
        return -144.0;
    }
    let mean = abs.iter().sum::<f64>() / abs.len() as f64;
    let gate = lufs(mean) - 10.0;
    let rel: Vec<f64> = abs.into_iter().filter(|&b| lufs(b) > gate).collect();
    if rel.is_empty() {
        return -144.0;
    }
    lufs(rel.iter().sum::<f64>() / rel.len() as f64)
}

/// The metronome: a short sine burst, higher on the first count of a bar.
pub struct Click {
    phase: f32,
    inc: f32,
    env: f32,
    decay: f32,
    rate: f32,
}

impl Click {
    pub fn new(rate: f32) -> Click {
        Click {
            phase: 0.0,
            inc: 0.0,
            env: 0.0,
            decay: (-1.0 / (0.012 * rate)).exp(),
            rate,
        }
    }

    pub fn trigger(&mut self, accent: bool) {
        self.inc = if accent { 1760.0 } else { 1320.0 } / self.rate;
        self.env = if accent { 1.0 } else { 0.6 };
        self.phase = 0.0;
    }

    /// The click's next sample.
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f32 {
        if self.env < 1e-4 {
            return 0.0;
        }
        let v = (self.phase * std::f32::consts::TAU).sin() * self.env;
        self.phase = (self.phase + self.inc).fract();
        self.env *= self.decay;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limiter_holds_the_ceiling() {
        let mut lim = Limiter::new(48000.0);
        let mut l: Vec<f32> = (0..48000)
            .map(|i| (i as f32 * 0.05).sin() * if i > 10000 { 3.0 } else { 0.3 })
            .collect();
        let mut r = l.clone();
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            lim.process(a, b, 0.891, true);
        }
        assert!(l.iter().all(|v| v.abs() <= 0.8911));
        // Quiet material passes untouched (delayed by the look-ahead).
        let d = lim.latency();
        let src = (500f32 * 0.05).sin() * 0.3;
        assert!((l[500 + d] - src).abs() < 1e-6);
    }

    #[test]
    fn loudness_of_a_full_scale_sine_is_known() {
        // A 1 kHz sine at -20 dBFS in both channels reads about -20 LUFS
        // (BS.1770: -3.01 + 3.01 for two channels, K weighting ~ +0.7 dB).
        let rate = 48000.0;
        let mut m = Loudness::new(rate);
        let a = 10f32.powf(-20.0 / 20.0);
        let x: Vec<f32> = (0..(rate as usize * 4))
            .map(|i| (i as f32 * 1000.0 / rate * std::f32::consts::TAU).sin() * a)
            .collect();
        let mut hops = Vec::new();
        for c in x.chunks(512) {
            m.process(c, c);
            if let Some(h) = m.new_hop.take() {
                hops.push(h);
            }
        }
        assert!((m.short - -20.0).abs() < 0.8, "{}", m.short);
        assert!((integrated(&hops) - -20.0).abs() < 0.8);
    }

    #[test]
    fn true_peak_sees_between_samples() {
        // A sine at fs/4 sampled at 45 degrees: samples at 0.707, true 1.0.
        let x: Vec<f32> = (0..400)
            .map(|i| (i as f32 * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_4).sin())
            .collect();
        let mut tp = TruePeak::new();
        tp.process(&x, &x);
        assert!(tp.peak > 0.95, "{}", tp.peak);
    }
}

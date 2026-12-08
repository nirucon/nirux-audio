//! Test signals and measurements.

/// A small deterministic generator (xorshift64*).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [0, 1).
    pub fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Uniform in [-1, 1).
    pub fn bi(&mut self) -> f32 {
        (self.f() * 2.0 - 1.0) as f32
    }
    pub fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + (self.next() as usize) % (hi - lo + 1)
    }
}

pub fn db(x: f64) -> f64 {
    if x <= 1e-12 {
        -240.0
    } else {
        20.0 * x.log10()
    }
}

/// The program every effect hears: noise, a log sweep, drum-like bursts,
/// a steady tone, each half a second, stereo with differences between
/// the sides, then `tail` seconds of silence.
pub fn program(sr: f64, tail: f64) -> (Vec<f32>, Vec<f32>) {
    let seg = (sr * 0.5) as usize;
    let n = seg * 4 + (sr * tail) as usize;
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut rng = Rng::new(7);
    // Pinkish noise at about -18 dBFS (a three-pole approximation).
    let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
    for i in 0..seg {
        let w = rng.bi();
        b0 = 0.99765 * b0 + w * 0.0990460;
        b1 = 0.96300 * b1 + w * 0.2965164;
        b2 = 0.57000 * b2 + w * 1.0526913;
        let p = (b0 + b1 + b2 + w * 0.1848) * 0.05;
        let fade = (i.min(seg - i) as f32 / 480.0).min(1.0);
        l[i] = p * fade;
        r[i] = (0.8 * p + 0.2 * rng.bi() * 0.06) * fade;
    }
    // A log sweep 20 Hz to 20 kHz at -12 dBFS.
    let f0: f64 = 20.0;
    let f1: f64 = (20000.0f64).min(sr * 0.45);
    let t = 0.5;
    let k = (f1 / f0).ln();
    for i in 0..seg {
        let x = i as f64 / sr;
        let ph = std::f64::consts::TAU * f0 * t / k * ((x / t * k).exp() - 1.0);
        let fade = (i.min(seg - i) as f64 / 480.0).min(1.0);
        let v = (0.25 * ph.sin() * fade) as f32;
        l[seg + i] = v;
        r[seg + i] = v * 0.9;
    }
    // Bursts: decaying noise and a low thump, four per segment.
    for b in 0..4 {
        let start = seg * 2 + b * seg / 4;
        for i in 0..seg / 4 {
            let x = i as f64 / sr;
            let env = (-x * 30.0).exp();
            let thump = (std::f64::consts::TAU * 60.0 * x).sin() * (-x * 12.0).exp();
            let v = (0.5 * env * rng.bi() as f64 + 0.6 * thump) as f32;
            l[start + i] = v;
            r[start + i] = v * if b % 2 == 0 { 1.0 } else { 0.7 };
        }
    }
    // A steady 1 kHz tone at -6 dBFS, the right side a quarter turn later.
    for i in 0..seg {
        let x = i as f64 / sr;
        let fade = (i.min(seg - i) as f64 / 480.0).min(1.0);
        let ph = std::f64::consts::TAU * 1000.0 * x;
        l[seg * 3 + i] = (0.5 * ph.sin() * fade) as f32;
        r[seg * 3 + i] = (0.5 * ph.cos() * fade) as f32;
    }
    (l, r)
}

/// Notes for instruments over two seconds: a chord, low and high single
/// notes and soft and hard hits across the drum keys. (frame, key, velocity, length)
pub fn melody(sr: f64) -> Vec<(usize, i16, f64, usize)> {
    let s = |t: f64| (t * sr) as usize;
    let mut v = vec![
        (s(0.0), 48, 0.8, s(0.9)),
        (s(0.0), 55, 0.7, s(0.9)),
        (s(0.0), 60, 0.7, s(0.9)),
        (s(0.0), 63, 0.6, s(0.9)),
        (s(1.0), 36, 1.0, s(0.4)),
        (s(1.25), 84, 0.4, s(0.3)),
        (s(1.5), 96, 0.9, s(0.2)),
    ];
    for (k, key) in (36..52).enumerate() {
        v.push((
            s(1.6) + k * s(0.022),
            key,
            if k % 2 == 0 { 0.3 } else { 1.0 },
            s(0.05),
        ));
    }
    v
}

/// The program as events (note on and off) for instruments.
pub fn melody_events(sr: f64) -> Vec<(usize, crate::host::Ev)> {
    use crate::host::Ev;
    let mut e = Vec::new();
    for (at, key, vel, len) in melody(sr) {
        e.push((at, Ev::NoteOn(key, vel)));
        e.push((at + len, Ev::NoteOff(key)));
    }
    e.sort_by_key(|x| x.0);
    e
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

pub fn finite(x: &[f32]) -> bool {
    x.iter().all(|v| v.is_finite())
}

pub fn subnormals(x: &[f32]) -> usize {
    x.iter().filter(|v| v.is_subnormal()).count()
}

pub fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// The largest second difference: what a click looks like.
pub fn max_d2(x: &[f32]) -> f64 {
    x.windows(3)
        .map(|w| (w[0] as f64 - 2.0 * w[1] as f64 + w[2] as f64).abs())
        .fold(0.0, f64::max)
}

/// The largest second difference and where it is.
pub fn max_d2_at(x: &[f32]) -> (f64, usize) {
    let mut best = (0.0, 0);
    for (i, w) in x.windows(3).enumerate() {
        let d = (w[0] as f64 - 2.0 * w[1] as f64 + w[2] as f64).abs();
        if d > best.0 {
            best = (d, i + 1);
        }
    }
    best
}

/// A level fingerprint: per segment the RMS (dB) of each side and of its
/// first difference (the top of the spectrum), floored at -90 dB.
pub fn fingerprint(l: &[f32], r: &[f32], segs: usize) -> Vec<f64> {
    let n = l.len();
    let mut out = Vec::with_capacity(segs * 4);
    for s in 0..segs {
        let a = s * n / segs;
        let b = ((s + 1) * n / segs).max(a + 2);
        for side in [&l[a..b.min(n)], &r[a..b.min(n)]] {
            out.push(db(rms(side)).max(-90.0));
            let d: Vec<f32> = side.windows(2).map(|w| w[1] - w[0]).collect();
            out.push(db(rms(&d)).max(-90.0));
        }
    }
    out
}

/// The lag (0..max) where `y` correlates best with `x`, and that normalised
/// correlation.
pub fn best_lag(x: &[f32], y: &[f32], max: usize) -> (usize, f64) {
    let n = x.len().min(y.len());
    let ex: f64 = x[..n].iter().map(|v| (*v as f64).powi(2)).sum();
    let mut best = (0, 0.0);
    for lag in 0..max.min(n / 2) {
        let mut c = 0.0f64;
        let mut ey = 0.0f64;
        for i in 0..n - lag {
            c += x[i] as f64 * y[i + lag] as f64;
            ey += (y[i + lag] as f64).powi(2);
        }
        let norm = c / (ex * ey).sqrt().max(1e-20);
        if norm.abs() > best.1 {
            best = (lag, norm.abs());
        }
    }
    best
}

//! Loudness (ITU-R BS.1770-4 / EBU R128): momentary (400 ms), short-term
//! (3 s) and integrated (gated) loudness, true peak with a 4x interpolator,
//! and the phase correlation. Everything is preallocated: `tick` runs on
//! the audio thread.

/// One biquad in f64 (transposed direct form II).
#[derive(Clone, Copy, Debug, Default)]
struct Bq {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Bq {
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The K-weighting of BS.1770 at any rate (the analog prototypes, as
/// libebur128 designs them): a high shelf near 1.7 kHz, then a high-pass
/// near 38 Hz.
fn k_weighting(sr: f64) -> [Bq; 2] {
    use std::f64::consts::PI;
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (PI * f0 / sr).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Bq {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (PI * f0 / sr).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Bq {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        z: [0.0; 2],
    };
    [shelf, hp]
}

/// Loudness of a mean square.
#[inline]
pub fn lufs(ms: f64) -> f32 {
    if ms <= 1e-20 {
        -120.0
    } else {
        (-0.691 + 10.0 * ms.log10()) as f32
    }
}

const HOPS: usize = 30;
/// Histogram of gated blocks: 0.1 LU from -70 to +5 LUFS.
const BINS: usize = 751;

/// The 4x true-peak interpolator: 48 taps, 12 per phase.
const TP_TAPS: usize = 12;

pub struct Meter {
    k: [[Bq; 2]; 2],
    hop: usize,
    fill: usize,
    acc: f64,
    hops: [f64; HOPS],
    pos: usize,
    seen: usize,
    hist_n: [u32; BINS],
    hist_e: [f64; BINS],
    tp_h: [[f32; TP_TAPS]; 4],
    tp_x: [[f32; TP_TAPS]; 2],
    tp_i: usize,
    corr_a: f64,
    sll: f64,
    srr: f64,
    slr: f64,
    pub momentary: f32,
    pub short_term: f32,
    pub integrated: f32,
    pub true_peak: f32,
    pub correlation: f32,
}

impl Meter {
    pub fn new(sr: f32) -> Self {
        let sr64 = sr as f64;
        let k = k_weighting(sr64);
        // A windowed sinc at the original Nyquist, split into 4 phases.
        let n = TP_TAPS * 4;
        let mut tp_h = [[0.0f32; TP_TAPS]; 4];
        for (i, phase) in tp_h.iter_mut().enumerate() {
            for (j, h) in phase.iter_mut().enumerate() {
                let m = j * 4 + i;
                let t = m as f64 - (n as f64 - 1.0) / 2.0;
                let x = t / 4.0;
                let sinc = if x.abs() < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                };
                let w =
                    0.5 - 0.5 * (2.0 * std::f64::consts::PI * (m as f64 + 0.5) / n as f64).cos();
                *h = (sinc * w) as f32;
            }
        }
        // Each phase sums to 1 (DC passes at unity).
        for phase in tp_h.iter_mut() {
            let s: f32 = phase.iter().sum();
            for h in phase.iter_mut() {
                *h /= s;
            }
        }
        Meter {
            k: [k, k],
            hop: ((sr64 * 0.1).round() as usize).max(1),
            fill: 0,
            acc: 0.0,
            hops: [0.0; HOPS],
            pos: 0,
            seen: 0,
            hist_n: [0; BINS],
            hist_e: [0.0; BINS],
            tp_h,
            tp_x: [[0.0; TP_TAPS]; 2],
            tp_i: 0,
            corr_a: 1.0 - (-1.0 / (0.3 * sr64)).exp(),
            sll: 0.0,
            srr: 0.0,
            slr: 0.0,
            momentary: -120.0,
            short_term: -120.0,
            integrated: -120.0,
            true_peak: -120.0,
            correlation: 0.0,
        }
    }

    /// Start a new measurement (integrated and the true peak maximum).
    pub fn reset(&mut self) {
        for ch in self.k.iter_mut() {
            for s in ch.iter_mut() {
                s.z = [0.0; 2];
            }
        }
        self.fill = 0;
        self.acc = 0.0;
        self.hops = [0.0; HOPS];
        self.pos = 0;
        self.seen = 0;
        self.hist_n = [0; BINS];
        self.hist_e = [0.0; BINS];
        self.tp_x = [[0.0; TP_TAPS]; 2];
        self.sll = 0.0;
        self.srr = 0.0;
        self.slr = 0.0;
        self.momentary = -120.0;
        self.short_term = -120.0;
        self.integrated = -120.0;
        self.true_peak = -120.0;
        self.correlation = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) {
        // Loudness.
        let kl = self.k[0][0].tick(l as f64);
        let kl = self.k[0][1].tick(kl);
        let kr = self.k[1][0].tick(r as f64);
        let kr = self.k[1][1].tick(kr);
        self.acc += kl * kl + kr * kr;
        self.fill += 1;
        if self.fill >= self.hop {
            self.end_hop();
        }
        // True peak: the samples and three points between each pair.
        let i = self.tp_i;
        self.tp_x[0][i] = l;
        self.tp_x[1][i] = r;
        self.tp_i = (i + 1) % TP_TAPS;
        let mut peak = l.abs().max(r.abs());
        for x in self.tp_x.iter() {
            for h in self.tp_h.iter() {
                let mut y = 0.0;
                for (j, c) in h.iter().enumerate() {
                    y += c * x[(self.tp_i + j) % TP_TAPS];
                }
                peak = peak.max(y.abs());
            }
        }
        let db = if peak > 1e-9 {
            20.0 * peak.log10()
        } else {
            -120.0
        };
        if db > self.true_peak {
            self.true_peak = db;
        }
        // Correlation.
        let (l, r) = (l as f64, r as f64);
        let a = self.corr_a;
        self.sll += a * (l * l - self.sll);
        self.srr += a * (r * r - self.srr);
        self.slr += a * (l * r - self.slr);
    }

    fn end_hop(&mut self) {
        let ms = self.acc / self.fill as f64;
        self.acc = 0.0;
        self.fill = 0;
        self.hops[self.pos] = ms;
        self.pos = (self.pos + 1) % HOPS;
        self.seen += 1;
        let mean = |n: usize| -> f64 {
            let n = n.min(self.seen).max(1);
            (0..n)
                .map(|k| self.hops[(self.pos + HOPS - 1 - k) % HOPS])
                .sum::<f64>()
                / n as f64
        };
        let m = mean(4);
        self.momentary = lufs(m);
        self.short_term = lufs(mean(HOPS));
        // Gated blocks: each 400 ms block, every 100 ms.
        if self.seen >= 4 {
            let l = lufs(m);
            if l > -70.0 {
                let b = (((l + 70.0) * 10.0) as usize).min(BINS - 1);
                self.hist_n[b] += 1;
                self.hist_e[b] += m;
            }
            self.integrated = self.gated();
        }
        let p = self.sll * self.srr;
        self.correlation = if p > 1e-14 {
            (self.slr / p.sqrt()).clamp(-1.0, 1.0) as f32
        } else {
            0.0
        };
    }

    /// The integrated loudness: blocks above -70 LUFS, then above the
    /// mean of those less 10 LU.
    fn gated(&self) -> f32 {
        let (n, e) = self
            .hist_n
            .iter()
            .zip(self.hist_e.iter())
            .fold((0u64, 0.0f64), |(n, e), (a, b)| (n + *a as u64, e + b));
        if n == 0 {
            return -120.0;
        }
        let rel = lufs(e / n as f64) - 10.0;
        let from = (((rel + 70.0) * 10.0).max(0.0) as usize).min(BINS - 1);
        let (n, e) = self.hist_n[from..]
            .iter()
            .zip(self.hist_e[from..].iter())
            .fold((0u64, 0.0f64), |(n, e), (a, b)| (n + *a as u64, e + b));
        if n == 0 {
            -120.0
        } else {
            lufs(e / n as f64)
        }
    }
}

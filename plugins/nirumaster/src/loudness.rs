//! Section 8, metering after ITU-R BS.1770-4 and EBU Tech 3341/3342:
//! K-weighting, momentary (400 ms), short-term (3 s) and integrated
//! loudness (absolute gate -70 LUFS, relative gate -10 LU), loudness range
//! (LRA: short-term values, -70 LUFS and -20 LU gates, 10th to 95th
//! percentile), true peak (4x) and stereo correlation.
//!
//! The audio is summed in 100 ms steps; gating blocks are the momentary
//! blocks (400 ms, 75 % overlap). Integrated loudness and LRA keep
//! histograms (0.02 LU bins, with the exact energy of every block in each
//! bin), so they need no memory that grows with time.
use crate::filters::{cascade, Coefs, Section};
use crate::limiter::{interp_table, interval_peak, History, METER_PHASES, PHASES, TAPS};

/// The K-weighting filter (two stages) for a sample rate, as in
/// libebur128: the shelf and the high-pass of BS.1770 re-derived for any
/// rate (at 48 kHz they equal the standard's coefficients).
pub fn k_weighting(sr: f32) -> [Coefs; 2] {
    let fs = sr as f64;
    let pi = std::f64::consts::PI;
    // Stage 1: the head's high shelf.
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (pi * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Coefs {
        b0: (vh + vb * k / q + k * k) / a0,
        b1: 2.0 * (k * k - vh) / a0,
        b2: (vh - vb * k / q + k * k) / a0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
    };
    // Stage 2: the RLB high-pass.
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (pi * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Coefs {
        b0: 1.0,
        b1: -2.0,
        b2: 1.0,
        a1: 2.0 * (k * k - 1.0) / a0,
        a2: (1.0 - k / q + k * k) / a0,
    };
    [shelf, hp]
}

/// Loudness (LUFS) of a mean square sum.
#[inline]
pub fn lufs(ms: f64) -> f32 {
    if ms <= 1e-20 {
        -200.0
    } else {
        (-0.691 + 10.0 * ms.log10()) as f32
    }
}

/// Mean square for a loudness (the inverse of `lufs`).
pub fn energy(lufs: f64) -> f64 {
    10f64.powf((lufs + 0.691) / 10.0)
}

const BIN_LU: f64 = 0.02;
const HIST_LO: f64 = -70.0;
const HIST_HI: f64 = 10.0;
const BINS: usize = ((HIST_HI - HIST_LO) / BIN_LU) as usize;

/// Blocks by loudness: count and summed energy per bin.
struct Histogram {
    count: Vec<u32>,
    sum: Vec<f64>,
    total: u64,
}

impl Histogram {
    fn new() -> Self {
        Histogram {
            count: vec![0; BINS],
            sum: vec![0.0; BINS],
            total: 0,
        }
    }

    fn clear(&mut self) {
        self.count.fill(0);
        self.sum.fill(0.0);
        self.total = 0;
    }

    fn bin(l: f64) -> usize {
        (((l - HIST_LO) / BIN_LU).floor().max(0.0) as usize).min(BINS - 1)
    }

    /// Add a block (only above the absolute gate).
    fn add(&mut self, ms: f64) {
        let l = lufs(ms) as f64;
        if l <= HIST_LO {
            return;
        }
        let b = Self::bin(l);
        self.count[b] += 1;
        self.sum[b] += ms;
        self.total += 1;
    }

    /// Mean energy and count of the blocks above `gate` (LUFS).
    fn mean_above(&self, gate: f64) -> (f64, u64) {
        let from = if gate <= HIST_LO { 0 } else { Self::bin(gate) };
        let mut s = 0.0;
        let mut n = 0u64;
        for b in from..BINS {
            if b == from && gate > HIST_LO {
                // The bin holding the gate: its blocks are spread over the
                // bin; take the share above the gate.
                let lo = HIST_LO + b as f64 * BIN_LU;
                let share = ((lo + BIN_LU - gate) / BIN_LU).clamp(0.0, 1.0);
                s += self.sum[b] * share;
                n += (self.count[b] as f64 * share).round() as u64;
                continue;
            }
            s += self.sum[b];
            n += self.count[b] as u64;
        }
        if n == 0 {
            (0.0, 0)
        } else {
            (s / n as f64, n)
        }
    }

    /// The loudness at which `p` (0..1) of the blocks above `gate` lie below.
    fn percentile(&self, gate: f64, p: f64) -> f64 {
        let from = Self::bin(gate.max(HIST_LO));
        let n: u64 = self.count[from..].iter().map(|&c| c as u64).sum();
        if n == 0 {
            return HIST_LO;
        }
        let want = (p * (n - 1) as f64).round() as u64;
        let mut seen = 0u64;
        for b in from..BINS {
            seen += self.count[b] as u64;
            if seen > want {
                // The mean loudness of the bin.
                return lufs(self.sum[b] / self.count[b].max(1) as f64) as f64;
            }
        }
        HIST_HI
    }
}

/// Everything the meter shows, updated every 100 ms.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    pub momentary: f32,
    pub short_term: f32,
    /// -200 until the first gated block.
    pub integrated: f32,
    pub lra: f32,
    /// The highest true peak since reset and of the last 100 ms (dBTP).
    pub true_peak_max: f32,
    pub true_peak: f32,
    pub correlation: f32,
    /// Seconds measured since reset.
    pub seconds: f32,
}

pub struct Meter {
    channels: usize,
    k: [[Section; 2]; 2],
    hop: usize,
    hop_fill: usize,
    acc: f64,
    /// The last 30 steps (3 s) of K-weighted energy sums.
    steps: [f64; 30],
    step_pos: usize,
    steps_seen: usize,
    blocks: Histogram,
    shorts: Histogram,
    table: [[f32; TAPS]; PHASES],
    tp_hist: [History; 2],
    tp_hop: f32,
    tp_max: f32,
    corr: [f64; 3],
    corr_hop: [f64; 3],
    pub reading: Reading,
    /// Set when a new reading is ready (every 100 ms).
    pub fresh: bool,
}

impl Meter {
    pub fn new(sr: f32, channels: usize) -> Self {
        let k = k_weighting(sr);
        Meter {
            channels: channels.clamp(1, 2),
            k: [[Section::new(k[0]), Section::new(k[1])]; 2],
            hop: (sr as f64 * 0.1).round() as usize,
            hop_fill: 0,
            acc: 0.0,
            steps: [0.0; 30],
            step_pos: 0,
            steps_seen: 0,
            blocks: Histogram::new(),
            shorts: Histogram::new(),
            table: interp_table(),
            tp_hist: [History::default(), History::default()],
            tp_hop: 0.0,
            tp_max: 0.0,
            corr: [0.0; 3],
            corr_hop: [0.0; 3],
            reading: Reading {
                momentary: -200.0,
                short_term: -200.0,
                integrated: -200.0,
                lra: 0.0,
                true_peak_max: -200.0,
                true_peak: -200.0,
                correlation: 0.0,
                seconds: 0.0,
            },
            fresh: false,
        }
    }

    /// Forget the integrated loudness, LRA and peaks (the windows too).
    pub fn reset(&mut self) {
        for ch in self.k.iter_mut() {
            for s in ch.iter_mut() {
                s.reset();
            }
        }
        self.hop_fill = 0;
        self.acc = 0.0;
        self.steps = [0.0; 30];
        self.steps_seen = 0;
        self.blocks.clear();
        self.shorts.clear();
        self.tp_hist[0].reset();
        self.tp_hist[1].reset();
        self.tp_hop = 0.0;
        self.tp_max = 0.0;
        self.corr = [0.0; 3];
        self.corr_hop = [0.0; 3];
        self.reading.integrated = -200.0;
        self.reading.lra = 0.0;
        self.reading.true_peak_max = -200.0;
        self.reading.seconds = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) {
        let a = cascade(&mut self.k[0], l as f64);
        let mut e = a * a;
        if self.channels == 2 {
            let b = cascade(&mut self.k[1], r as f64);
            e += b * b;
            let (l, r) = (l as f64, r as f64);
            self.corr_hop[0] += l * r;
            self.corr_hop[1] += l * l;
            self.corr_hop[2] += r * r;
        }
        self.acc += e;
        let pa = interval_peak(&self.table, self.tp_hist[0].push(l), &METER_PHASES);
        let pb = if self.channels == 2 {
            interval_peak(&self.table, self.tp_hist[1].push(r), &METER_PHASES)
        } else {
            0.0
        };
        self.tp_hop = self.tp_hop.max(pa).max(pb);
        self.hop_fill += 1;
        if self.hop_fill >= self.hop {
            self.step();
        }
    }

    fn step(&mut self) {
        let hop = self.hop as f64;
        self.steps[self.step_pos] = self.acc;
        self.step_pos = (self.step_pos + 1) % 30;
        self.steps_seen += 1;
        self.acc = 0.0;
        self.hop_fill = 0;
        let sum_last = |n: usize| -> f64 {
            (0..n)
                .map(|k| self.steps[(self.step_pos + 30 - 1 - k) % 30])
                .sum::<f64>()
        };
        let rd = &mut self.reading;
        rd.seconds += 0.1;
        if self.steps_seen >= 4 {
            let ms = sum_last(4) / (4.0 * hop);
            rd.momentary = lufs(ms);
            self.blocks.add(ms);
        } else {
            rd.momentary = lufs(sum_last(self.steps_seen) / (self.steps_seen as f64 * hop));
        }
        let n = self.steps_seen.min(30);
        let st_ms = sum_last(n) / (n as f64 * hop);
        rd.short_term = lufs(st_ms);
        if self.steps_seen >= 30 {
            self.shorts.add(st_ms);
        }
        // Integrated: absolute gate, then the relative gate 10 LU below.
        let (m, cnt) = self.blocks.mean_above(-70.0);
        if cnt > 0 {
            let gate = lufs(m) as f64 - 10.0;
            let (m2, c2) = self.blocks.mean_above(gate);
            rd.integrated = if c2 > 0 { lufs(m2) } else { -200.0 };
        }
        // LRA: relative gate 20 LU below the mean short-term loudness.
        let (m, cnt) = self.shorts.mean_above(-70.0);
        if cnt > 1 {
            let gate = lufs(m) as f64 - 20.0;
            let lo = self.shorts.percentile(gate, 0.10);
            let hi = self.shorts.percentile(gate, 0.95);
            rd.lra = (hi - lo).max(0.0) as f32;
        }
        // Peaks.
        self.tp_max = self.tp_max.max(self.tp_hop);
        rd.true_peak = niruaudio::dsp::gain_to_db(self.tp_hop);
        rd.true_peak_max = niruaudio::dsp::gain_to_db(self.tp_max);
        self.tp_hop = 0.0;
        // Correlation over about the last 300 ms.
        for k in 0..3 {
            self.corr[k] = self.corr[k] * 0.7 + self.corr_hop[k];
            self.corr_hop[k] = 0.0;
        }
        let d = (self.corr[1] * self.corr[2]).sqrt();
        rd.correlation = if d > 1e-12 {
            (self.corr[0] / d).clamp(-1.0, 1.0) as f32
        } else {
            0.0
        };
        self.fresh = true;
    }
}

/// The K-weighted level of a stereo signal over a few seconds (for the
/// level matched compare), as mean square.
pub struct Level {
    k: [[Section; 2]; 2],
    a: f64,
    pub ms: f64,
}

impl Level {
    pub fn new(sr: f32, seconds: f32) -> Self {
        let k = k_weighting(sr);
        Level {
            k: [[Section::new(k[0]), Section::new(k[1])]; 2],
            a: 1.0 - (-1.0 / (seconds as f64 * sr as f64)).exp(),
            ms: 0.0,
        }
    }

    pub fn reset(&mut self) {
        for ch in self.k.iter_mut() {
            for s in ch.iter_mut() {
                s.reset();
            }
        }
        self.ms = 0.0;
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) {
        let a = cascade(&mut self.k[0], l as f64);
        let b = cascade(&mut self.k[1], r as f64);
        self.ms += self.a * (a * a + b * b - self.ms);
    }
}

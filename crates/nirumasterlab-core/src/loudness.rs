//! Loudness after ITU-R BS.1770-4 and EBU R128 (Tech 3341, Tech 3342):
//! K-weighting re-derived for any sample rate, momentary (400 ms),
//! short-term (3 s) and integrated loudness (absolute gate -70 LUFS,
//! relative gate -10 LU), loudness range (LRA: short-term values, gates
//! -70 LUFS and -20 LU, 10th to 95th percentile), the maxima of momentary
//! and short-term loudness, 4x true peak and stereo correlation.
//!
//! Copied from NIRUMASTER's meter (plugins/nirumaster/src/loudness.rs)
//! and adapted: true peak through `crate::truepeak::TruePeak` (and
//! optional, so the offline analysis can measure it in parallel), maxima
//! of momentary and short-term loudness, and integrated loudness and LRA
//! computed when they are read instead of every 100 ms.
//!
//! The audio is summed in 100 ms steps; the gating blocks are the
//! momentary blocks (400 ms, 75 % overlap) and the LRA uses the short-term
//! values every 100 ms once 3 s have passed. Integrated loudness and LRA
//! keep histograms (0.02 LU bins holding the exact energy of the blocks
//! in each), so memory does not grow with time: everything is allocated
//! in `new`, and `tick`, `process` and the readings never allocate.
use crate::filters::{cascade, Coefs, Section};
use crate::truepeak::TruePeak;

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

/// The reading for silence (and before there is anything to read).
pub const SILENCE: f32 = -200.0;

/// Loudness (LUFS) of a mean square sum.
#[inline]
pub fn lufs(ms: f64) -> f32 {
    if ms <= 1e-20 {
        SILENCE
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
#[derive(Clone)]
struct Histogram {
    count: Vec<u32>,
    sum: Vec<f64>,
}

impl Histogram {
    fn new() -> Self {
        Histogram {
            count: vec![0; BINS],
            sum: vec![0.0; BINS],
        }
    }

    fn clear(&mut self) {
        self.count.fill(0);
        self.sum.fill(0.0);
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

    /// The loudness at which `p` (0..1) of the blocks above `gate` lie
    /// below (the index rounded as libebur128 does).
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

    /// Integrated loudness: absolute gate, then the relative gate.
    fn gated(&self, relative: f64) -> Option<f64> {
        let (m, cnt) = self.mean_above(HIST_LO);
        if cnt == 0 {
            return None;
        }
        let gate = lufs(m) as f64 + relative;
        let (m2, c2) = self.mean_above(gate);
        (c2 > 0).then_some(m2)
    }
}

/// A snapshot of every reading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub momentary: f32,
    pub short_term: f32,
    /// -200 until the first gated block.
    pub integrated: f32,
    pub lra: f32,
    pub max_momentary: f32,
    pub max_short_term: f32,
    /// The highest true peak since reset and of the last 100 ms (dBTP).
    pub true_peak: f32,
    pub true_peak_recent: f32,
    pub correlation: f32,
    /// Seconds measured since reset.
    pub seconds: f32,
}

/// The loudness meter. Readings are -200 for silence or before there is
/// enough audio (momentary needs 100 ms, maxima need full windows).
#[derive(Clone)]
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
    tp_on: bool,
    tp: TruePeak,
    tp_hop: f32,
    corr: [f64; 3],
    corr_hop: [f64; 3],
    momentary: f32,
    short_term: f32,
    max_m: f32,
    max_s: f32,
    tp_recent: f32,
    correlation: f32,
}

impl Meter {
    /// A meter for one or two channels (more are clamped to two).
    pub fn new(sr: f32, channels: usize) -> Self {
        let k = k_weighting(sr);
        Meter {
            channels: channels.clamp(1, 2),
            k: [[Section::new(k[0]), Section::new(k[1])]; 2],
            hop: ((sr as f64 * 0.1).round() as usize).max(1),
            hop_fill: 0,
            acc: 0.0,
            steps: [0.0; 30],
            step_pos: 0,
            steps_seen: 0,
            blocks: Histogram::new(),
            shorts: Histogram::new(),
            tp_on: true,
            tp: TruePeak::new(),
            tp_hop: 0.0,
            corr: [0.0; 3],
            corr_hop: [0.0; 3],
            momentary: SILENCE,
            short_term: SILENCE,
            max_m: SILENCE,
            max_s: SILENCE,
            tp_recent: SILENCE,
            correlation: 0.0,
        }
    }

    /// True peak costs most of the meter's time; switch it off when it
    /// is measured elsewhere (it then reads -180).
    pub fn set_true_peak(&mut self, on: bool) {
        self.tp_on = on;
    }

    /// The samples per 100 ms step.
    pub fn hop(&self) -> usize {
        self.hop
    }

    /// Forget everything (windows, gating, maxima and peaks).
    pub fn reset(&mut self) {
        for ch in self.k.iter_mut() {
            for s in ch.iter_mut() {
                s.reset();
            }
        }
        self.hop_fill = 0;
        self.acc = 0.0;
        self.steps = [0.0; 30];
        self.step_pos = 0;
        self.steps_seen = 0;
        self.blocks.clear();
        self.shorts.clear();
        self.tp.reset();
        self.tp_hop = 0.0;
        self.corr = [0.0; 3];
        self.corr_hop = [0.0; 3];
        self.momentary = SILENCE;
        self.short_term = SILENCE;
        self.max_m = SILENCE;
        self.max_s = SILENCE;
        self.tp_recent = SILENCE;
        self.correlation = 0.0;
    }

    /// One frame (`r` is ignored by a mono meter). True when a 100 ms
    /// step completed and the readings changed.
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> bool {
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
        if self.tp_on {
            let p = if self.channels == 2 {
                self.tp.tick(l, r)
            } else {
                self.tp.tick_mono(l)
            };
            self.tp_hop = self.tp_hop.max(p);
        }
        self.hop_fill += 1;
        if self.hop_fill >= self.hop {
            self.step();
            true
        } else {
            false
        }
    }

    /// A block of frames (the shorter length counts; a mono meter reads
    /// only `l`). True when at least one 100 ms step completed.
    pub fn process(&mut self, l: &[f32], r: &[f32]) -> bool {
        let mut fresh = false;
        if self.channels == 2 {
            for (&a, &b) in l.iter().zip(r) {
                fresh |= self.tick(a, b);
            }
        } else {
            for &a in l {
                fresh |= self.tick(a, 0.0);
            }
        }
        fresh
    }

    fn sum_last(&self, n: usize) -> f64 {
        (0..n)
            .map(|k| self.steps[(self.step_pos + 30 - 1 - k) % 30])
            .sum::<f64>()
    }

    fn step(&mut self) {
        let hop = self.hop as f64;
        self.steps[self.step_pos] = self.acc;
        self.step_pos = (self.step_pos + 1) % 30;
        self.steps_seen += 1;
        self.acc = 0.0;
        self.hop_fill = 0;
        if self.steps_seen >= 4 {
            let ms = self.sum_last(4) / (4.0 * hop);
            self.momentary = lufs(ms);
            self.max_m = self.max_m.max(self.momentary);
            self.blocks.add(ms);
        } else {
            self.momentary = lufs(self.sum_last(self.steps_seen) / (self.steps_seen as f64 * hop));
        }
        let n = self.steps_seen.min(30);
        let st_ms = self.sum_last(n) / (n as f64 * hop);
        self.short_term = lufs(st_ms);
        if self.steps_seen >= 30 {
            self.max_s = self.max_s.max(self.short_term);
            self.shorts.add(st_ms);
        }
        self.tp_recent = niruaudio::dsp::gain_to_db(self.tp_hop);
        self.tp_hop = 0.0;
        // Correlation over about the last 300 ms.
        for k in 0..3 {
            self.corr[k] = self.corr[k] * 0.7 + self.corr_hop[k];
            self.corr_hop[k] = 0.0;
        }
        let d = (self.corr[1] * self.corr[2]).sqrt();
        self.correlation = if d > 1e-12 {
            (self.corr[0] / d).clamp(-1.0, 1.0) as f32
        } else {
            0.0
        };
    }

    /// Momentary loudness (the last 400 ms, LUFS).
    pub fn momentary(&self) -> f32 {
        self.momentary
    }

    /// Short-term loudness (the last 3 s, LUFS; less while starting).
    pub fn short_term(&self) -> f32 {
        self.short_term
    }

    /// Integrated (gated) loudness since reset (LUFS).
    pub fn integrated(&self) -> f32 {
        self.blocks.gated(-10.0).map_or(SILENCE, lufs)
    }

    /// Loudness range (LU) after EBU Tech 3342.
    pub fn lra(&self) -> f32 {
        let (m, cnt) = self.shorts.mean_above(HIST_LO);
        if cnt < 2 {
            return 0.0;
        }
        let gate = lufs(m) as f64 - 20.0;
        let lo = self.shorts.percentile(gate, 0.10);
        let hi = self.shorts.percentile(gate, 0.95);
        (hi - lo).max(0.0) as f32
    }

    /// The highest momentary loudness since reset (full 400 ms windows).
    pub fn max_momentary(&self) -> f32 {
        self.max_m
    }

    /// The highest short-term loudness since reset (full 3 s windows).
    pub fn max_short_term(&self) -> f32 {
        self.max_s
    }

    /// The highest 4x true peak since reset (dBTP).
    pub fn true_peak(&self) -> f32 {
        self.tp.max_db()
    }

    /// The highest true peak of each channel since reset (linear).
    pub fn true_peak_channels(&self) -> [f32; 2] {
        self.tp.channel_max()
    }

    /// The true peak of the last 100 ms step (dBTP).
    pub fn true_peak_recent(&self) -> f32 {
        self.tp_recent
    }

    /// Stereo correlation over about the last 300 ms (0 for silence).
    pub fn correlation(&self) -> f32 {
        self.correlation
    }

    /// Seconds measured since reset (in whole 100 ms steps).
    pub fn seconds(&self) -> f32 {
        self.steps_seen as f32 * 0.1
    }

    /// Everything at once.
    pub fn reading(&self) -> Reading {
        Reading {
            momentary: self.momentary,
            short_term: self.short_term,
            integrated: self.integrated(),
            lra: self.lra(),
            max_momentary: self.max_m,
            max_short_term: self.max_s,
            true_peak: self.true_peak(),
            true_peak_recent: self.tp_recent,
            correlation: self.correlation,
            seconds: self.seconds(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// Segments of a stereo 1 kHz sine: (seconds, dBFS peak per channel).
    fn sines(sr: f64, segs: &[(f64, f64)]) -> Vec<f32> {
        let mut v = Vec::new();
        let mut i = 0usize;
        for &(sec, db) in segs {
            let a = 10f64.powf(db / 20.0);
            let n = (sec * sr).round() as usize;
            for _ in 0..n {
                v.push((a * (2.0 * PI * 1000.0 * i as f64 / sr).sin()) as f32);
                i += 1;
            }
        }
        v
    }

    fn meter(sr: f64, x: &[f32], stereo: bool) -> Meter {
        let mut m = Meter::new(sr as f32, if stereo { 2 } else { 1 });
        m.set_true_peak(false);
        m.process(x, x);
        m
    }

    fn rates() -> &'static [f64] {
        if cfg!(debug_assertions) {
            &[48000.0]
        } else {
            &[44100.0, 48000.0, 96000.0]
        }
    }

    fn near(a: f32, b: f32, tol: f32, what: &str) {
        assert!((a - b).abs() <= tol, "{what}: {a} want {b}");
    }

    #[test]
    fn k_weighting_matches_bs1770_at_48k() {
        let k = k_weighting(48000.0);
        let want = [
            [
                1.53512485958697,
                -2.69169618940638,
                1.19839281085285,
                -1.69065929318241,
                0.73248077421585,
            ],
            [1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621],
        ];
        for (c, w) in k.iter().zip(&want) {
            let got = [c.b0, c.b1, c.b2, c.a1, c.a2];
            for (g, w) in got.iter().zip(w) {
                assert!((g - w).abs() < 1e-7, "{g} {w}");
            }
        }
    }

    #[test]
    fn tech_3341_cases_1_to_5_and_mono() {
        for &sr in &[44100.0, 48000.0, 96000.0] {
            // Case 1: stereo -23 dBFS, 20 s: M, S and I read -23.0.
            let secs = if cfg!(debug_assertions) { 5.0 } else { 20.0 };
            let x = sines(sr, &[(secs, -23.0)]);
            let m = meter(sr, &x, true);
            near(m.integrated(), -23.0, 0.1, "case 1 I");
            near(m.momentary(), -23.0, 0.1, "case 1 M");
            near(m.short_term(), -23.0, 0.1, "case 1 S");
            near(m.max_momentary(), -23.0, 0.1, "case 1 max M");
            // BS.1770: the same sine in one channel reads 3 dB lower.
            let mono = meter(sr, &x, false);
            near(mono.integrated(), -26.01, 0.05, "mono");
            // Case 2: stereo -33 dBFS.
            let x = sines(sr, &[(secs, -33.0)]);
            near(meter(sr, &x, true).integrated(), -33.0, 0.1, "case 2");
        }
        for &sr in rates() {
            // Case 3: -36 / -23 / -36 dBFS for 10 / 60 / 10 s.
            let x = sines(sr, &[(10.0, -36.0), (60.0, -23.0), (10.0, -36.0)]);
            near(meter(sr, &x, true).integrated(), -23.0, 0.1, "case 3");
            // Case 4: -72 / -36 / -23 / -36 / -72 dBFS, 10 / 10 / 60 / 10 / 10 s.
            let x = sines(
                sr,
                &[
                    (10.0, -72.0),
                    (10.0, -36.0),
                    (60.0, -23.0),
                    (10.0, -36.0),
                    (10.0, -72.0),
                ],
            );
            near(meter(sr, &x, true).integrated(), -23.0, 0.1, "case 4");
            // Case 5: -26 / -20 / -26 dBFS for 20 / 20.1 / 20 s.
            let x = sines(sr, &[(20.0, -26.0), (20.1, -20.0), (20.0, -26.0)]);
            near(meter(sr, &x, true).integrated(), -23.0, 0.1, "case 5");
        }
    }

    #[test]
    fn tech_3341_short_term_and_momentary_cases() {
        for &sr in rates() {
            // Case 9 style: 1.34 s at -20 and 1.66 s at -30 dBFS repeated:
            // short-term stays at -23.0 +-0.1 once 3 s are in.
            let mut segs = Vec::new();
            for _ in 0..5 {
                segs.push((1.34, -20.0));
                segs.push((1.66, -30.0));
            }
            let x = sines(sr, &segs);
            let mut m = Meter::new(sr as f32, 2);
            m.set_true_peak(false);
            let hop = m.hop();
            let mut st = Vec::new();
            for (i, c) in x.chunks(hop).enumerate() {
                m.process(c, c);
                if i >= 30 {
                    st.push(m.short_term());
                }
            }
            for s in &st {
                near(*s, -23.0, 0.1, "case 9 short-term");
            }
            near(m.max_short_term(), -23.0, 0.1, "case 9 max S");
            // Case 13 style: 0.18 s at -20 and 0.22 s at -30 dBFS repeated:
            // momentary -23.0 +-0.1 once 400 ms are in.
            let mut segs = Vec::new();
            for _ in 0..25 {
                segs.push((0.18, -20.0));
                segs.push((0.22, -30.0));
            }
            let x = sines(sr, &segs);
            let mut m = Meter::new(sr as f32, 2);
            m.set_true_peak(false);
            for (i, c) in x.chunks(hop).enumerate() {
                m.process(c, c);
                if i >= 4 && c.len() == hop {
                    near(m.momentary(), -23.0, 0.1, "case 13 momentary");
                }
            }
        }
    }

    #[test]
    fn tech_3342_lra_cases_1_to_4() {
        let cases: [(&[(f64, f64)], f32); 4] = [
            (&[(20.0, -20.0), (20.0, -30.0)], 10.0),
            (&[(20.0, -20.0), (20.0, -15.0)], 5.0),
            (&[(20.0, -40.0), (20.0, -20.0)], 20.0),
            (
                &[
                    (20.0, -50.0),
                    (20.0, -35.0),
                    (20.0, -20.0),
                    (20.0, -35.0),
                    (20.0, -50.0),
                ],
                15.0,
            ),
        ];
        for &sr in rates() {
            for (segs, want) in &cases {
                let x = sines(sr, segs);
                let m = meter(sr, &x, true);
                let lra = m.lra();
                eprintln!("LRA at {sr}: {lra:.2} (want {want})");
                near(lra, *want, 1.0, "LRA");
            }
        }
    }

    #[test]
    fn true_peak_and_correlation() {
        let sr = 48000.0;
        let n = 48000;
        // fs/4 at 45 degrees with samples at -6.02 dBFS: true peak -3.01
        // dBTP (faded in, so the switch on does not ring).
        let a = 0.5 * 2f64.sqrt();
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let fade = (i as f64 / 64.0).min(1.0);
                (fade * a * (PI / 2.0 * i as f64 + PI / 4.0).sin()) as f32
            })
            .collect();
        let mut m = Meter::new(sr, 2);
        m.process(&x, &x);
        near(m.true_peak(), -3.01, 0.02, "true peak");
        near(m.correlation(), 1.0, 1e-4, "correlation");
        let neg: Vec<f32> = x.iter().map(|v| -v).collect();
        m.reset();
        m.process(&x, &neg);
        near(m.correlation(), -1.0, 1e-4, "anti-correlation");
        m.reset();
        assert_eq!(m.true_peak(), -180.0);
        assert_eq!(m.integrated(), SILENCE);
        assert_eq!(m.lra(), 0.0);
    }
}

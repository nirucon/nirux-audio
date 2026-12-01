//! True peak after ITU-R BS.1770-4 (annex 2): 4x oversampling with a
//! windowed-sinc interpolator, the largest absolute value of the samples
//! and the three points between each pair of them.
//!
//! The interpolator (`interp_table`, `dot`, `interval_peak`, `vertex`,
//! `PeakDetector`, `History` and the `PHASES`, `TAPS`, `K`,
//! `METER_PHASES` constants) is copied from NIRUMASTER's limiter
//! (plugins/nirumaster/src/limiter.rs) without its parameter handling:
//! 8 phases of a 48 tap Kaiser windowed sinc (beta 6), flat within
//! 0.01 dB up to 0.46 of the sample rate. The BS.1770 meter uses every
//! second phase (4x); `PeakDetector` uses all eight and refines the
//! largest point with a parabola (for limiters).
//!
//! New here: `TruePeak` (a streaming per-channel meter, maximum since
//! reset), `true_peak_db` and `count_overs` for whole signals, and
//! `scan`, a slice based version of the same detection that the offline
//! analysis splits over threads.

/// Interpolation: phases per sample and taps per phase.
pub const PHASES: usize = 8;
pub const TAPS: usize = 48;
/// The interpolator looks this far ahead.
pub const K: usize = TAPS / 2;
/// The 4x points (BS.1770 true peak) are every second 8x point.
pub const METER_PHASES: [usize; 3] = [2, 4, 6];

/// The interpolation table type.
pub type Table = [[f32; TAPS]; PHASES];

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let h = x * 0.5;
    for k in 1..50 {
        term *= (h / k as f64) * (h / k as f64);
        sum += term;
        if term < 1e-14 * sum {
            break;
        }
    }
    sum
}

/// Windowed-sinc coefficients: `table[j][i]` is the weight of sample
/// `t - (K - 1) + i` for the point `t + j / PHASES` (j = 1 .. PHASES-1).
pub fn interp_table() -> Table {
    let mut t = [[0.0f32; TAPS]; PHASES];
    let beta = 6.0;
    let half = K as f64;
    for (j, row) in t.iter_mut().enumerate().skip(1) {
        let frac = j as f64 / PHASES as f64;
        let mut sum = 0.0;
        let mut w = [0.0f64; TAPS];
        for (i, wi) in w.iter_mut().enumerate() {
            // Distance from the point to the sample.
            let d = frac - (i as f64 - (K as f64 - 1.0));
            let x = std::f64::consts::PI * d;
            let sinc = if d.abs() < 1e-12 { 1.0 } else { x.sin() / x };
            let r = (d / half).clamp(-1.0, 1.0);
            let win = bessel_i0(beta * (1.0 - r * r).sqrt()) / bessel_i0(beta);
            *wi = sinc * win;
            sum += *wi;
        }
        for i in 0..TAPS {
            row[i] = (w[i] / sum) as f32;
        }
    }
    t
}

/// A dot product written so that it vectorises (eight lanes).
#[inline(always)]
pub fn dot(row: &[f32; TAPS], x: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (r, v) in row.chunks_exact(8).zip(x[..TAPS].chunks_exact(8)) {
        for k in 0..8 {
            acc[k] += r[k] * v[k];
        }
    }
    (acc[0] + acc[4]) + (acc[1] + acc[5]) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}

/// The largest absolute value in the interval after the sample at `K - 1`
/// of `x` (which holds `TAPS` samples) at the given phases, with the
/// samples at both ends (the 4x true peak of BS.1770 with `METER_PHASES`).
#[inline(always)]
pub fn interval_peak(table: &Table, x: &[f32], phases: &[usize]) -> f32 {
    let mut m = x[K - 1].abs().max(x[K].abs());
    for &j in phases {
        m = m.max(dot(&table[j], x).abs());
    }
    m
}

/// The vertex of a parabola through three points a peak's height lies in
/// (`b` the largest), or `b` when they do not form a peak.
#[inline]
fn vertex(a: f32, b: f32, c: f32) -> f32 {
    let curv = 0.5 * (a + c) - b;
    if curv >= -1e-12 {
        return b;
    }
    let slope = 0.5 * (c - a);
    let x = (-slope / (2.0 * curv)).clamp(-1.0, 1.0);
    b + slope * x + curv * x * x
}

/// The 8x detector of one channel: interval peaks refined between the
/// grid points (what NIRUMASTER's limiter uses).
#[derive(Clone)]
pub struct PeakDetector {
    hist: History,
    prev7: f32,
}

impl Default for PeakDetector {
    fn default() -> Self {
        PeakDetector {
            hist: History::default(),
            prev7: 0.0,
        }
    }
}

impl PeakDetector {
    pub fn reset(&mut self) {
        self.hist.reset();
        self.prev7 = 0.0;
    }

    /// Push a sample; the peak of the interval `K` samples back.
    #[inline]
    pub fn push(&mut self, table: &Table, x: f32) -> f32 {
        let h = self.hist.push(x);
        // v[0] is the previous interval's last point, v[1] the sample,
        // v[2..9] the points between, v[9] the next sample.
        let mut v = [0.0f32; PHASES + 2];
        v[0] = self.prev7;
        v[1] = h[K - 1];
        for j in 1..PHASES {
            v[j + 1] = dot(&table[j], h);
        }
        v[PHASES + 1] = h[K];
        self.prev7 = v[PHASES];
        let mut best = 1;
        for j in 2..=PHASES {
            if v[j].abs() > v[best].abs() {
                best = j;
            }
        }
        let raw = v[best].abs().max(v[PHASES + 1].abs());
        let s = if v[best] < 0.0 { -1.0 } else { 1.0 };
        raw.max(vertex(s * v[best - 1], s * v[best], s * v[best + 1]))
    }
}

/// A short history of one channel with contiguous reads of `TAPS`.
#[derive(Clone)]
pub struct History {
    buf: [f32; 2 * TAPS],
    pos: usize,
}

impl Default for History {
    fn default() -> Self {
        History {
            buf: [0.0; 2 * TAPS],
            pos: 0,
        }
    }
}

impl History {
    /// Push a sample; the last `TAPS` samples, oldest first.
    #[inline]
    pub fn push(&mut self, x: f32) -> &[f32] {
        self.buf[self.pos] = x;
        self.buf[self.pos + TAPS] = x;
        self.pos = (self.pos + 1) % TAPS;
        &self.buf[self.pos..self.pos + TAPS]
    }

    pub fn reset(&mut self) {
        self.buf = [0.0; 2 * TAPS];
        self.pos = 0;
    }
}

/// A streaming 4x true-peak meter (BS.1770), up to two channels, keeping
/// the maximum since reset per channel. The detection runs `K - 1`
/// samples behind the input (the interpolator looks ahead); call `flush`
/// at the end of a signal to see its last samples. No allocation.
#[derive(Clone)]
pub struct TruePeak {
    table: Table,
    hist: [History; 2],
    max: [f32; 2],
}

impl Default for TruePeak {
    fn default() -> Self {
        Self::new()
    }
}

impl TruePeak {
    pub fn new() -> Self {
        TruePeak {
            table: interp_table(),
            hist: [History::default(), History::default()],
            max: [0.0; 2],
        }
    }

    pub fn reset(&mut self) {
        self.hist[0].reset();
        self.hist[1].reset();
        self.max = [0.0; 2];
    }

    /// Push one frame; returns the larger interval peak of the two
    /// channels (linear) for the interval `K - 1` samples back.
    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> f32 {
        #[cfg(target_arch = "x86_64")]
        {
            if crate::limiter::have_avx() {
                // SAFETY: the CPU has AVX (checked above).
                return unsafe { self.tick_avx(l, r) };
            }
        }
        self.tick_body(l, r)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx")]
    unsafe fn tick_avx(&mut self, l: f32, r: f32) -> f32 {
        self.tick_body(l, r)
    }

    #[inline(always)]
    fn tick_body(&mut self, l: f32, r: f32) -> f32 {
        let a = interval_peak(&self.table, self.hist[0].push(l), &METER_PHASES);
        let b = interval_peak(&self.table, self.hist[1].push(r), &METER_PHASES);
        self.max[0] = self.max[0].max(a);
        self.max[1] = self.max[1].max(b);
        a.max(b)
    }

    /// Push one mono sample (into channel 0).
    #[inline]
    pub fn tick_mono(&mut self, x: f32) -> f32 {
        let a = interval_peak(&self.table, self.hist[0].push(x), &METER_PHASES);
        self.max[0] = self.max[0].max(a);
        a
    }

    /// Push a block of frames (the shorter length counts).
    pub fn process(&mut self, l: &[f32], r: &[f32]) {
        for (&a, &b) in l.iter().zip(r) {
            self.tick(a, b);
        }
    }

    /// Push `TAPS` zeros so that the end of the signal is measured.
    pub fn flush(&mut self) {
        for _ in 0..TAPS {
            self.tick(0.0, 0.0);
        }
    }

    /// The maximum of each channel since reset (linear).
    pub fn channel_max(&self) -> [f32; 2] {
        self.max
    }

    /// The maximum of both channels since reset in dBTP (-180 for silence).
    pub fn max_db(&self) -> f32 {
        niruaudio::dsp::gain_to_db(self.max[0].max(self.max[1]))
    }
}

/// A copy of `x` with `TAPS` zeros on both sides, as `scan` reads it.
pub fn padded(x: &[f32]) -> Vec<f32> {
    let mut p = vec![0.0f32; x.len() + 2 * TAPS];
    p[TAPS..TAPS + x.len()].copy_from_slice(x);
    p
}

/// The number of intervals `scan` can look at in a padded signal.
pub fn intervals(padded_len: usize) -> usize {
    padded_len + 1 - TAPS
}

/// The 4x peak of intervals `from..to` of a signal padded by `padded`
/// (interval `i` lies between padded samples `i + K - 1` and `i + K`),
/// calling `each` with every interval peak. Returns the largest.
///
/// Eight neighbouring intervals are computed together (each tap times
/// eight consecutive samples), which vectorises better than one dot
/// product per interval; the sums are the same up to rounding.
#[inline]
pub fn scan(
    table: &Table,
    p: &[f32],
    from: usize,
    to: usize,
    mut each: impl FnMut(usize, f32),
) -> f32 {
    let mut m = 0.0f32;
    let mut i = from;
    while i + 8 <= to && i + 8 + TAPS <= p.len() {
        let mut v = [0.0f32; 8];
        for t in 0..8 {
            v[t] = p[i + t + K - 1].abs().max(p[i + t + K].abs());
        }
        for &j in &METER_PHASES {
            let row = &table[j];
            let mut acc = [0.0f32; 8];
            for k in 0..TAPS {
                let c = row[k];
                let x: &[f32; 8] = p[i + k..i + k + 8].try_into().unwrap();
                for t in 0..8 {
                    acc[t] += c * x[t];
                }
            }
            for t in 0..8 {
                v[t] = v[t].max(acc[t].abs());
            }
        }
        for t in 0..8 {
            each(i + t, v[t]);
            m = m.max(v[t]);
        }
        i += 8;
    }
    while i < to {
        let v = interval_peak(table, &p[i..i + TAPS], &METER_PHASES);
        each(i, v);
        m = m.max(v);
        i += 1;
    }
    m
}

/// The 4x true peak (BS.1770) of a stereo signal in dBTP, the ringing
/// before the first and after the last sample included. -180 for
/// silence.
pub fn true_peak_db(l: &[f32], r: &[f32]) -> f32 {
    let table = interp_table();
    let m = [l, r]
        .iter()
        .map(|x| {
            let p = padded(x);
            scan(&table, &p, 0, intervals(p.len()), |_, _| {})
        })
        .fold(0.0f32, f32::max);
    niruaudio::dsp::gain_to_db(m)
}

/// The number of sample intervals whose 4x true peak lies above
/// `ceiling_dbtp` (an interval counts once when either channel is over;
/// the ends of the signal count too).
pub fn count_overs(l: &[f32], r: &[f32], ceiling_dbtp: f32) -> usize {
    let table = interp_table();
    let c = niruaudio::dsp::db_to_gain(ceiling_dbtp);
    let n = l.len().max(r.len());
    let mut lp = vec![0.0f32; n + 2 * TAPS];
    let mut rp = vec![0.0f32; n + 2 * TAPS];
    lp[TAPS..TAPS + l.len()].copy_from_slice(l);
    rp[TAPS..TAPS + r.len()].copy_from_slice(r);
    let total = intervals(lp.len());
    let mut over = vec![false; total];
    scan(&table, &lp, 0, total, |i, v| over[i] = v > c);
    scan(&table, &rp, 0, total, |i, v| over[i] |= v > c);
    over.iter().filter(|&&o| o).count()
}

#[cfg(test)]
pub(crate) mod tests {

    /// The AVX paths give exactly the plain paths' results.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn avx_paths_are_bit_exact() {
        if !std::is_x86_feature_detected!("avx") {
            return;
        }
        let (l, r) = crate::presets::test_mix(48000.0, 2.0);
        let mut a = TruePeak::new();
        let mut b = TruePeak::new();
        let table = crate::limiter::interp_table();
        let mut da = crate::limiter::PeakDetector::default();
        let mut db = crate::limiter::PeakDetector::default();
        for (x, y) in l.iter().zip(&r) {
            let p = a.tick_body(*x * 1.7, *y * 1.7);
            let q = unsafe { b.tick_avx(*x * 1.7, *y * 1.7) };
            assert_eq!(p.to_bits(), q.to_bits());
            let p = da.push_plain(&table, *x * 1.9);
            let q = unsafe { db.push_avx_for_test(&table, *x * 1.9) };
            assert_eq!(p.to_bits(), q.to_bits());
        }
    }
    use super::*;
    use std::f64::consts::PI;

    /// An independent reference: 32x oversampling with a long Kaiser
    /// windowed sinc (512 samples each side, beta 12), every interval.
    pub(crate) fn reference_peak(x: &[f32]) -> f32 {
        const OS: usize = 32;
        const H: i64 = 512;
        let beta = 12.0;
        let i0b = bessel_i0(beta);
        // Kernel per phase.
        let kern: Vec<Vec<f64>> = (1..OS)
            .map(|j| {
                let frac = j as f64 / OS as f64;
                (-H + 1..=H)
                    .map(|k| {
                        let d = frac - k as f64;
                        let s = if d.abs() < 1e-12 {
                            1.0
                        } else {
                            (PI * d).sin() / (PI * d)
                        };
                        let r = (d / H as f64).clamp(-1.0, 1.0);
                        s * bessel_i0(beta * (1.0 - r * r).sqrt()) / i0b
                    })
                    .collect()
            })
            .collect();
        let n = x.len() as i64;
        let at = |i: i64| -> f64 {
            if i < 0 || i >= n {
                0.0
            } else {
                x[i as usize] as f64
            }
        };
        let mut m = x.iter().fold(0.0f64, |m, v| m.max(v.abs() as f64));
        for t in -4..n + 4 {
            for k in &kern {
                let mut s = 0.0;
                for (q, w) in k.iter().enumerate() {
                    s += w * at(t + q as i64 - H + 1);
                }
                m = m.max(s.abs());
            }
        }
        m as f32
    }

    fn sine(n: usize, f_rel: f64, phase_deg: f64, amp: f64) -> Vec<f32> {
        (0..n)
            .map(|i| {
                // A short fade at both ends keeps the ringing of the
                // switch on out of the measurement.
                let fade = ((i.min(n - 1 - i)) as f64 / 64.0).min(1.0);
                (amp * fade * (2.0 * PI * f_rel * i as f64 + phase_deg.to_radians()).sin()) as f32
            })
            .collect()
    }

    #[test]
    fn tech_3341_true_peak_cases() {
        // EBU Tech 3341 cases 15 to 19 style: sines at fs/4, fs/6 and
        // fs/8 with the phase that puts the peak between two samples, at
        // -6 dBTP and (fs/4 at 45 degrees) +3 dBTP with samples at 0 dBFS.
        // Tolerance of Tech 3341 for these: +0.2 / -0.4 dB.
        let cases = [
            (0.25, 0.0, -6.0),
            (0.25, 45.0, -6.0),
            (1.0 / 6.0, 60.0, -6.0),
            (0.125, 67.5, -6.0),
            (0.25, 45.0, 3.0103),
        ];
        let n = 2048;
        for &(f, ph, want) in &cases {
            let amp = 10f64.powf(want / 20.0);
            let x = sine(n, f, ph, amp);
            let tp = true_peak_db(&x, &x);
            assert!(
                tp - (want as f32) < 0.2 && tp - (want as f32) > -0.4,
                "{f} {ph}: {tp} want {want}"
            );
            // The streaming meter agrees with the slice version.
            let mut m = TruePeak::new();
            m.process(&x, &x);
            m.flush();
            assert!((m.max_db() - tp).abs() < 1e-4);
            assert!((tp - want as f32).abs() < 0.02, "{f} {ph}: {tp}");
        }
    }

    #[test]
    fn against_a_32x_reference() {
        // Tones at 1 to 20 kHz at 48 kHz with arbitrary phases: the 4x
        // meter under-reads by at most the 4x grid's sag and never
        // over-reads by more than the interpolator's ripple.
        let fs = 48000.0;
        let n = if cfg!(debug_assertions) { 400 } else { 1200 };
        let mut worst_under = 0.0f32;
        let mut worst_over = 0.0f32;
        for (k, f) in [997.0, 5003.0, 9999.0, 15013.0, 18007.0, 19997.0]
            .iter()
            .enumerate()
        {
            // An arbitrary phase, and the phase that puts one peak midway
            // between two 4x points.
            let rel = f / fs;
            let worst = 90.0 - 360.0 * rel * ((n / 2) as f64 + 0.125);
            for ph in [13.0 * k as f64 + 7.0, worst] {
                let x = sine(n, rel, ph, 0.5);
                let tp = true_peak_db(&x, &x);
                let rf = niruaudio::dsp::gain_to_db(reference_peak(&x));
                worst_under = worst_under.min(tp - rf);
                worst_over = worst_over.max(tp - rf);
            }
        }
        eprintln!(
            "4x true peak of steady tones vs 32x reference: {worst_under:.3} .. {worst_over:.3} dB"
        );
        assert!(worst_over < 0.05, "{worst_over}");
        assert!(worst_under > -0.1, "{worst_under}");
        // A steady tone always has some peak near a 4x point. Single
        // peaks are the hard case: a pulse band limited to 0.42 fs
        // (20 kHz at 48 kHz) with its peak at fractions of an interval.
        let mut pulse_under = 0.0f32;
        let mut pulse_over = 0.0f32;
        for k in 0..8 {
            let at = 100.0 + k as f64 / 16.0;
            let x: Vec<f32> = (0..200)
                .map(|i| {
                    let d = i as f64 - at;
                    let s = if d.abs() < 1e-12 {
                        1.0
                    } else {
                        (PI * 0.84 * d).sin() / (PI * 0.84 * d)
                    };
                    let r = (d / 90.0).clamp(-1.0, 1.0);
                    (0.5 * s * bessel_i0(8.0 * (1.0 - r * r).sqrt()) / bessel_i0(8.0)) as f32
                })
                .collect();
            let tp = true_peak_db(&x, &x);
            let rf = niruaudio::dsp::gain_to_db(reference_peak(&x));
            pulse_under = pulse_under.min(tp - rf);
            pulse_over = pulse_over.max(tp - rf);
        }
        eprintln!("4x true peak of 20 kHz pulses vs 32x reference: {pulse_under:.3} .. {pulse_over:.3} dB");
        assert!(pulse_over < 0.05, "{pulse_over}");
        // BS.1770-4 annex 2: up to 0.69 dB under at 4x for 48 kHz.
        assert!(pulse_under > -0.75, "{pulse_under}");
    }

    #[test]
    fn overs_are_counted() {
        // Samples at 0 dBFS, true peak +3 dBTP: every second interval of
        // the steady part rises above 0 dBTP (not those in the fades).
        let x = sine(1000, 0.25, 45.0, 2f64.sqrt());
        let overs = count_overs(&x, &x, 0.0);
        assert!(overs > 430 && overs < 500, "{overs}");
        assert_eq!(count_overs(&x, &x, 3.2), 0);
        let quiet = sine(1000, 0.1, 0.0, 0.5);
        assert_eq!(count_overs(&quiet, &quiet, 0.0), 0);
    }
}

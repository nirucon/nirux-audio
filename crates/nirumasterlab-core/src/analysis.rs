//! Analysis of a whole track or album side (`analyze`), and the realtime
//! meters of the plugin and the app's playback (`Live`).
//!
//! `analyze` runs independent measurements on their own threads (std
//! scoped threads), the heavy ones (true peak, spectrum) split in parts:
//!
//! * loudness (crate::loudness::Meter): integrated, LRA, maximum
//!   momentary and short-term, and the short-term loudness every second;
//! * 4x true peak (crate::truepeak) and the intervals over 0 dBTP;
//! * sample statistics: sample peak, DC, RMS and crest, clipped samples,
//!   correlation (whole track and the lowest of 400 ms windows), a
//!   DR-style crest figure and the vectorscope histogram;
//! * the low end: correlation and side to mid ratio below 150 Hz
//!   (4th order Butterworth low-pass);
//! * sibilance: 5 to 9 kHz energy in 20 ms windows;
//! * the long-term spectrum (Welch: Hann windows, 50 % overlap, both
//!   channels in one complex FFT) in 1/3 octave bands and the share
//!   above 10 kHz.
//!
//! Levels are dB relative to full scale; a full scale sine reads 0 dB in
//! `sample_peak`, `true_peak` and its spectrum band. Silence reads -200
//! LUFS for loudness (as the meter), -180 dB for peaks and -150 dB for
//! spectrum bands and ratios.
use crate::filters::{butterworth_qs, cascade, Coefs, Section};
use crate::loudness::{Meter, SILENCE};
use crate::truepeak;
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::dsp::gain_to_db;

/// The low-end split (Hz).
pub const LOW_HZ: f32 = 150.0;
/// The sibilance band (Hz).
pub const SIBILANCE_HZ: (f32, f32) = (5000.0, 9000.0);
/// The vectorscope's size (cells per side).
pub const SCOPE: usize = 64;
/// Nominal centres of the 1/3 octave bands (the exact centres are
/// 1000 * 10^(k/10) Hz).
pub const THIRD_OCTAVES: [f32; 31] = [
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
    500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0,
    8000.0, 10000.0, 12500.0, 16000.0, 20000.0,
];
/// The floor for spectrum bands and energy ratios (dB).
pub const FLOOR_DB: f32 = -150.0;
/// Samples at or above this (-0.01 dBFS) count as full scale.
pub const CLIP_LEVEL: f32 = 0.998_849_3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Analysis {
    pub rate: u32,
    pub seconds: f64,
    /// Integrated loudness (LUFS).
    pub integrated: f32,
    /// Loudness range (LU).
    pub lra: f32,
    pub max_momentary: f32,
    pub max_short_term: f32,
    /// 4x true peak (dBTP).
    pub true_peak: f32,
    /// Sample peak (dBFS).
    pub sample_peak: f32,
    /// Peak to loudness ratio: true peak minus integrated (0 for silence).
    pub plr: f32,
    /// DR (crest): the common "DR meter" method, not the official meter.
    /// Per channel: 3 s blocks, block RMS as sqrt(2 * mean square) (so a
    /// sine's RMS equals its peak), the RMS of the loudest 20 % of the
    /// blocks, the second highest block peak; DR = 20 log10(peak2 / RMS),
    /// averaged over the channels, not rounded. A sine reads 0, a square
    /// wave -3, typical masters 5 to 14.
    pub dr: f32,
    /// Sample peak to RMS (both channels) in dB: 3.01 for a sine.
    pub crest: f32,
    /// sum(l r) / sqrt(sum(l^2) sum(r^2)) over the whole signal.
    pub correlation: f32,
    /// The lowest correlation of 400 ms windows (100 ms apart) whose
    /// RMS is above -60 dBFS (the whole signal's correlation when none is).
    pub worst_correlation: f32,
    /// Correlation below 150 Hz.
    pub low_correlation: f32,
    /// Side relative to mid below 150 Hz (dB, -150 when mono there).
    pub low_side_db: f32,
    /// Energy above 10 kHz relative to the total (dB).
    pub hf_db: f32,
    /// How far the loudest 1 % of 20 ms windows of the 5 to 9 kHz band
    /// (mid signal) stand above that band's average over the windows with
    /// signal (dB). Steady material reads about 1 to 3 dB, sharp
    /// sibilants (or hi-hats) 10 dB and more.
    pub sibilance_db: f32,
    /// DC of each channel (mean).
    pub dc: [f32; 2],
    /// Sample intervals whose 4x true peak is over 0 dBTP.
    pub inter_sample_overs: usize,
    /// Samples (both channels) in runs of 3 or more at or above -0.01 dBFS.
    pub clipped_samples: usize,
    /// (nominal centre Hz, dB) for the 1/3 octave bands from 20 Hz up to
    /// the Nyquist frequency: the long-term mean square of the band
    /// (average of the channels), where a full scale sine reads 0 dB.
    pub spectrum: Vec<(f32, f32)>,
    /// Short-term loudness at 1 s, 2 s, ... (LUFS; the first two values
    /// average less than 3 s).
    pub short_term_curve: Vec<f32>,
    /// A 64 x 64 histogram, row-major: column from side (L-R)/2 = -1 at
    /// the left to +1 at the right, row from mid (L+R)/2 = +1 at the top
    /// to -1 at the bottom. Frames of digital silence are not counted.
    pub vectorscope: Vec<u32>,
    /// 0.60: the measurements over time, so a check can say where.
    pub lanes: Lanes,
}

/// The time step of `Lanes` (seconds, rounded to whole frames).
pub const LANE_SECS: f64 = 0.1;

/// Measurements every 100 ms (0.60), for the checks to say where a
/// problem happens. Every lane has one value per hop of `hop` seconds
/// (the last hop may be shorter); NaN where a lane has nothing to say
/// (too quiet).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lanes {
    /// The hop (seconds).
    pub hop: f64,
    /// The 4x true peak in the hop (dBTP).
    pub tp: Vec<f32>,
    /// Samples in runs at full scale (both channels; see
    /// `Analysis::clipped_samples`).
    pub clipped: Vec<u32>,
    /// RMS of both channels (dBFS).
    pub rms: Vec<f32>,
    /// The correlation of the 400 ms from the hop on (NaN below
    /// -60 dBFS RMS).
    pub corr: Vec<f32>,
    /// The correlation below 150 Hz of the 400 ms from the hop on (NaN
    /// where the lows are below -50 dBFS RMS).
    pub low_corr: Vec<f32>,
    /// The loudest 20 ms of the 5 to 9 kHz band in the hop over the
    /// band's average (dB; NaN in silence): `Analysis::sibilance_db`
    /// over time.
    pub sib: Vec<f32>,
    /// Energy above 10 kHz relative to the total in the spectrum frame
    /// around the hop (dB): `Analysis::hf_db` over time.
    pub hf: Vec<f32>,
    /// The larger channel mean over the 2 s around the hop (absolute).
    pub dc: Vec<f32>,
}

/// One range of hops where a lane is bad: (start s, end s, worst value).
pub type Range = (f64, f64, f32);

impl Lanes {
    /// The ranges where `bad` holds for a lane: hops `window` seconds
    /// long (the lane's own window: 0.4 s for the correlations, else the
    /// hop), merged when closer than `merge` seconds, the `keep` worst
    /// (by `worse(a, b)`: a is worse than b) in time order.
    pub fn ranges(
        &self,
        lane: &[f32],
        window: f64,
        bad: impl Fn(f32) -> bool,
        worse: impl Fn(f32, f32) -> bool,
        merge: f64,
        keep: usize,
    ) -> Vec<Range> {
        let hop = self.hop;
        if hop <= 0.0 {
            return Vec::new();
        }
        let len = window.max(hop);
        let mut out: Vec<Range> = Vec::new();
        for (i, &v) in lane.iter().enumerate() {
            if v.is_nan() || !bad(v) {
                continue;
            }
            let (a, b) = (i as f64 * hop, i as f64 * hop + len);
            match out.last_mut() {
                Some(r) if a - r.1 <= merge => {
                    r.1 = r.1.max(b);
                    if worse(v, r.2) {
                        r.2 = v;
                    }
                }
                _ => out.push((a, b, v)),
            }
        }
        if out.len() > keep {
            let mut idx: Vec<usize> = (0..out.len()).collect();
            idx.sort_by(|&x, &y| {
                if worse(out[x].2, out[y].2) {
                    std::cmp::Ordering::Less
                } else if worse(out[y].2, out[x].2) {
                    std::cmp::Ordering::Greater
                } else {
                    x.cmp(&y)
                }
            });
            idx.truncate(keep);
            idx.sort_unstable();
            out = idx.into_iter().map(|k| out[k]).collect();
        }
        // The last hop may be short: never past the end.
        let end = lane.len() as f64 * hop;
        for r in out.iter_mut() {
            r.1 = r.1.min(end.max(r.0));
        }
        out
    }

    /// Ranges of a lane above `limit` (the highest values first).
    pub fn above(&self, lane: &[f32], window: f64, limit: f32, keep: usize) -> Vec<Range> {
        self.ranges(lane, window, |v| v > limit, |a, b| a > b, 1.0, keep)
    }

    /// Ranges of a lane below `limit` (the lowest values first).
    pub fn below(&self, lane: &[f32], window: f64, limit: f32, keep: usize) -> Vec<Range> {
        self.ranges(lane, window, |v| v < limit, |a, b| a < b, 1.0, keep)
    }
}

/// How many places a check names at most.
pub const KEEP: usize = 5;

/// Places as check spans, with `note` for the worst value of each.
pub fn spans(ranges: Vec<Range>, note: impl Fn(f32) -> String) -> Vec<crate::checks::Span> {
    ranges
        .into_iter()
        .map(|(a, b, v)| crate::checks::Span::new(a, b, v, note(v)))
        .collect()
}

impl Analysis {
    /// Where the true peak goes over `limit` (dBTP).
    pub fn peaks_over(&self, limit: f32) -> Vec<crate::checks::Span> {
        let l = &self.lanes;
        spans(l.above(&l.tp, 0.0, limit, KEEP), |v| {
            format!("true peak {v:+.2} dBTP")
        })
    }

    /// Where samples sit at full scale in runs.
    pub fn clipping(&self) -> Vec<crate::checks::Span> {
        let l = &self.lanes;
        let lane: Vec<f32> = l.clipped.iter().map(|&n| n as f32).collect();
        spans(l.above(&lane, 0.0, 0.0, KEEP), |v| {
            format!("{v:.0} clipped samples in 100 ms")
        })
    }

    /// Where the stereo correlation drops below `limit`.
    pub fn phase_below(&self, limit: f32) -> Vec<crate::checks::Span> {
        let l = &self.lanes;
        spans(l.below(&l.corr, 0.4, limit, KEEP), |v| {
            format!(
                "correlation down to {v:.2}{}",
                if v < -0.5 { " (out of phase)" } else { "" }
            )
        })
    }

    /// Where the lows (below 150 Hz) are wide or out of phase.
    pub fn low_wide_below(&self, limit: f32) -> Vec<crate::checks::Span> {
        let l = &self.lanes;
        spans(l.below(&l.low_corr, 0.4, limit, KEEP), |v| {
            format!("low end correlation down to {v:.2}")
        })
    }

    /// Where sibilance stands more than `limit` dB out.
    pub fn sibilance_over(&self, limit: f32) -> Vec<crate::checks::Span> {
        let l = &self.lanes;
        spans(l.above(&l.sib, 0.0, limit, KEEP), |v| {
            format!("sibilance {v:.1} dB over the band's average")
        })
    }

    /// Where the share above 10 kHz is over `limit` dB.
    pub fn bright_over(&self, limit: f32) -> Vec<crate::checks::Span> {
        let l = &self.lanes;
        spans(l.above(&l.hf, 0.0, limit, KEEP), |v| {
            format!("{v:.1} dB above 10 kHz")
        })
    }

    /// Where DC (2 s average) is over `limit`.
    pub fn dc_over(&self, limit: f32) -> Vec<crate::checks::Span> {
        let l = &self.lanes;
        spans(l.above(&l.dc, 0.0, limit, KEEP), |v| format!("DC {v:.4}"))
    }

    /// The loudest top end (the level above 10 kHz, dBFS) within 3 dB of
    /// its highest: where tape compresses the top first.
    pub fn loudest_top(&self) -> Vec<crate::checks::Span> {
        let l = &self.lanes;
        let lane: Vec<f32> = l
            .rms
            .iter()
            .zip(&l.hf)
            .map(|(r, h)| if *r > -60.0 { r + h } else { f32::NAN })
            .collect();
        let top = lane
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(f32::NEG_INFINITY, f32::max);
        if !top.is_finite() {
            return Vec::new();
        }
        spans(l.above(&lane, 0.0, top - 3.0, KEEP), |v| {
            format!("the top end at {v:.1} dBFS")
        })
    }
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 32)
}

fn ratio_db(num: f64, den: f64) -> f32 {
    if num <= 0.0 || den <= 0.0 {
        FLOOR_DB
    } else {
        ((10.0 * (num / den).log10()) as f32).max(FLOOR_DB)
    }
}

fn corr(lr: f64, ll: f64, rr: f64) -> f32 {
    let d = (ll * rr).sqrt();
    if d > 1e-30 {
        (lr / d).clamp(-1.0, 1.0) as f32
    } else {
        0.0
    }
}

/// A 4th order Butterworth low-pass or high-pass as two sections.
pub fn butterworth4(sr: f32, f: f32, high: bool) -> [Section; 2] {
    let q = butterworth_qs(4);
    let c = |q: f64| {
        if high {
            Coefs::high_pass(sr, f, q)
        } else {
            Coefs::low_pass(sr, f, q)
        }
    };
    [Section::new(c(q[0])), Section::new(c(q[1]))]
}

/// Analyse a stereo signal (the shorter length counts). For a mono file
/// pass the same slice twice: it is then measured as dual mono, played
/// on two speakers (3 LU above a one-channel BS.1770 reading).
pub fn analyze(l: &[f32], r: &[f32], rate: u32) -> Analysis {
    let n = l.len().min(r.len());
    let (l, r) = (&l[..n], &r[..n]);
    let mut a = Analysis {
        rate,
        seconds: if rate > 0 {
            n as f64 / rate as f64
        } else {
            0.0
        },
        integrated: SILENCE,
        max_momentary: SILENCE,
        max_short_term: SILENCE,
        true_peak: -180.0,
        sample_peak: -180.0,
        low_side_db: FLOOR_DB,
        hf_db: FLOOR_DB,
        vectorscope: vec![0; SCOPE * SCOPE],
        ..Default::default()
    };
    if n == 0 || rate == 0 {
        return a;
    }
    let sr = rate as f32;
    let parts = threads();
    std::thread::scope(|s| {
        let loud = s.spawn(|| loudness(l, r, sr));
        let peak = s.spawn(|| true_peak(l, r, rate, parts));
        let basic = s.spawn(|| basic(l, r, rate));
        let low = s.spawn(|| low_end(l, r, sr));
        let sib = s.spawn(|| sibilance(l, r, sr));
        let spec = spectrum(l, r, rate, parts);
        let (meter, curve) = loud.join().unwrap();
        a.integrated = meter.integrated();
        a.lra = meter.lra();
        a.max_momentary = meter.max_momentary();
        a.max_short_term = meter.max_short_term();
        a.short_term_curve = curve;
        let (tp, overs, tp_lane) = peak.join().unwrap();
        a.true_peak = gain_to_db(tp);
        a.inter_sample_overs = overs;
        a.plr = if a.integrated > SILENCE {
            a.true_peak - a.integrated
        } else {
            0.0
        };
        let b = basic.join().unwrap();
        a.sample_peak = gain_to_db(b.peak);
        a.dc = b.dc;
        a.crest = b.crest;
        a.dr = b.dr;
        a.correlation = b.correlation;
        a.worst_correlation = b.worst_correlation;
        a.clipped_samples = b.clipped;
        a.vectorscope = b.scope;
        let (lc, ls, low_lane) = low.join().unwrap();
        (a.low_correlation, a.low_side_db) = (lc, ls);
        let (sd, sib_lane) = sib.join().unwrap();
        a.sibilance_db = sd;
        let (bands, hf, frames) = spec;
        (a.spectrum, a.hf_db) = (bands, hf);
        let hop = lane_hop(rate);
        let hops = n.div_ceil(hop);
        a.lanes = Lanes {
            hop: hop as f64 / rate as f64,
            tp: tp_lane.into_iter().map(gain_to_db).collect(),
            clipped: b.lane_clipped,
            rms: b.lane_rms,
            corr: b.lane_corr,
            low_corr: low_lane,
            sib: sib_lane,
            hf: hf_lane(&frames, hops, hop),
            dc: b.lane_dc,
        };
    });
    a
}

/// Where a signal's 4x true peak goes over `limit` dBTP (decoded codec
/// audio, 0.60).
pub fn overs(l: &[f32], r: &[f32], rate: u32, limit: f32) -> Vec<crate::checks::Span> {
    let n = l.len().min(r.len());
    if n == 0 || rate == 0 {
        return Vec::new();
    }
    let (_, _, lane) = true_peak(&l[..n], &r[..n], rate, threads());
    let lanes = Lanes {
        hop: lane_hop(rate) as f64 / rate as f64,
        tp: lane.into_iter().map(gain_to_db).collect(),
        ..Default::default()
    };
    spans(lanes.above(&lanes.tp, 0.0, limit, KEEP), |v| {
        format!("true peak {v:+.2} dBTP after decoding")
    })
}

/// The lanes' hop in frames.
pub fn lane_hop(rate: u32) -> usize {
    ((rate as f64 * LANE_SECS).round() as usize).max(1)
}

/// The share above 10 kHz per hop from the spectrum frames (centre
/// frame, hf energy, total energy): the frame nearest each hop's centre.
fn hf_lane(frames: &[(usize, f64, f64)], hops: usize, hop: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(hops);
    let mut k = 0;
    for h in 0..hops {
        let c = h * hop + hop / 2;
        while k + 1 < frames.len() && frames[k + 1].0.abs_diff(c) <= frames[k].0.abs_diff(c) {
            k += 1;
        }
        out.push(match frames.get(k) {
            Some(&(_, hf, tot)) if tot > 0.0 => ratio_db(hf, tot),
            _ => f32::NAN,
        });
    }
    out
}

/// The loudness meter over the whole signal and the short-term
/// loudness every second.
fn loudness(l: &[f32], r: &[f32], sr: f32) -> (Meter, Vec<f32>) {
    let mut m = Meter::new(sr, 2);
    m.set_true_peak(false);
    let hop = m.hop();
    let mut curve = Vec::with_capacity(l.len() / (10 * hop) + 1);
    let mut steps = 0;
    for (a, b) in l.chunks(hop).zip(r.chunks(hop)) {
        if m.process(a, b) {
            steps += 1;
            if steps % 10 == 0 {
                curve.push(m.short_term());
            }
        }
    }
    (m, curve)
}

/// The largest 4x interval peak (linear), the intervals over 0 dBTP and
/// the largest per lane hop (linear; `lane_hop(rate)` frames).
fn true_peak(l: &[f32], r: &[f32], rate: u32, parts: usize) -> (f32, usize, Vec<f32>) {
    let table = truepeak::interp_table();
    let lp = truepeak::padded(l);
    let rp = truepeak::padded(r);
    let total = truepeak::intervals(lp.len());
    let chunk = total.div_ceil(parts).max(1);
    let hop = lane_hop(rate);
    let hops = l.len().div_ceil(hop).max(1);
    // Interval i lies between padded samples i + K - 1 and i + K: the
    // sample i + K - 1 - TAPS of the signal.
    let back = truepeak::TAPS + 1 - truepeak::K;
    let hop_of = move |i: usize| (i.saturating_sub(back) / hop).min(hops - 1);
    std::thread::scope(|s| {
        let jobs: Vec<_> = (0..total)
            .step_by(chunk)
            .map(|from| {
                let (table, lp, rp) = (&table, &lp, &rp);
                s.spawn(move || {
                    let to = (from + chunk).min(total);
                    let mut over = vec![false; to - from];
                    let h0 = hop_of(from);
                    let mut lane = vec![0.0f32; hop_of(to.max(from + 1) - 1) + 1 - h0];
                    let a = truepeak::scan(table, lp, from, to, |i, v| {
                        over[i - from] = v > 1.0;
                        let k = hop_of(i) - h0;
                        lane[k] = lane[k].max(v);
                    });
                    let b = truepeak::scan(table, rp, from, to, |i, v| {
                        over[i - from] |= v > 1.0;
                        let k = hop_of(i) - h0;
                        lane[k] = lane[k].max(v);
                    });
                    (a.max(b), over.iter().filter(|&&o| o).count(), h0, lane)
                })
            })
            .collect();
        let mut lane = vec![0.0f32; hops];
        let mut peak = 0.0f32;
        let mut overs = 0usize;
        for j in jobs {
            let (p, n, h0, part) = j.join().unwrap();
            peak = peak.max(p);
            overs += n;
            for (k, v) in part.into_iter().enumerate() {
                if let Some(x) = lane.get_mut(h0 + k) {
                    *x = x.max(v);
                }
            }
        }
        lane.truncate(l.len().div_ceil(hop));
        (peak, overs, lane)
    })
}

struct Basic {
    peak: f32,
    dc: [f32; 2],
    crest: f32,
    dr: f32,
    correlation: f32,
    worst_correlation: f32,
    clipped: usize,
    scope: Vec<u32>,
    lane_clipped: Vec<u32>,
    lane_rms: Vec<f32>,
    lane_corr: Vec<f32>,
    lane_dc: Vec<f32>,
}

fn basic(l: &[f32], r: &[f32], rate: u32) -> Basic {
    let n = l.len();
    let hop = lane_hop(rate);
    let mut scope = vec![0u32; SCOPE * SCOPE];
    let mut lane_clipped = Vec::with_capacity(n / hop + 1);
    let mut means: Vec<[f64; 2]> = Vec::with_capacity(n / hop + 1);
    // Per 100 ms: sum(lr), sum(l^2), sum(r^2), per channel peak, length.
    let mut hops: Vec<([f64; 3], [f32; 2], usize)> = Vec::with_capacity(n / hop + 1);
    let mut sum = [0.0f64; 2];
    let mut clipped = 0usize;
    let mut run = [0usize; 2];
    let cell = |v: f32| ((v + 1.0) * 0.5 * SCOPE as f32).clamp(0.0, (SCOPE - 1) as f32) as usize;
    for (a, b) in l.chunks(hop).zip(r.chunks(hop)) {
        let mut acc = [0.0f64; 3];
        let mut pk = [0.0f32; 2];
        let before = clipped;
        let mut hsum = [0.0f64; 2];
        for (&x, &y) in a.iter().zip(b) {
            let (xd, yd) = (x as f64, y as f64);
            acc[0] += xd * yd;
            acc[1] += xd * xd;
            acc[2] += yd * yd;
            hsum[0] += xd;
            hsum[1] += yd;
            sum[0] += xd;
            sum[1] += yd;
            pk[0] = pk[0].max(x.abs());
            pk[1] = pk[1].max(y.abs());
            for (c, v) in [x, y].into_iter().enumerate() {
                if v.abs() >= CLIP_LEVEL {
                    run[c] += 1;
                    // The third sample of a run counts the first two too.
                    clipped += match run[c] {
                        3 => 3,
                        n if n > 3 => 1,
                        _ => 0,
                    };
                } else {
                    run[c] = 0;
                }
            }
            if x != 0.0 || y != 0.0 {
                let row = SCOPE - 1 - cell((x + y) * 0.5);
                let col = cell((x - y) * 0.5);
                scope[row * SCOPE + col] += 1;
            }
        }
        means.push(hsum);
        lane_clipped.push((clipped - before) as u32);
        hops.push((acc, pk, a.len()));
    }
    let tot = hops.iter().fold([0.0f64; 3], |t, (h, _, _)| {
        [t[0] + h[0], t[1] + h[1], t[2] + h[2]]
    });
    let peak = hops
        .iter()
        .fold(0.0f32, |m, (_, p, _)| m.max(p[0]).max(p[1]));
    let correlation = corr(tot[0], tot[1], tot[2]);
    // Lowest correlation of 400 ms windows with signal; the lanes.
    let mut worst: Option<f32> = None;
    let lane_rms: Vec<f32> = hops
        .iter()
        .map(|(h, _, n)| {
            let ms = (h[1] + h[2]) / (2 * (*n).max(1)) as f64;
            if ms > 0.0 {
                (10.0 * ms.log10()) as f32
            } else {
                -180.0
            }
        })
        .collect();
    let mut lane_corr = vec![f32::NAN; hops.len()];
    for (i, w) in hops.windows(4.min(hops.len())).enumerate() {
        let mut s = [0.0f64; 3];
        let mut len = 0usize;
        for (h, _, n) in w {
            for k in 0..3 {
                s[k] += h[k];
            }
            len += n;
        }
        if (s[1] + s[2]) / (2 * len) as f64 > 1e-6 {
            let c = corr(s[0], s[1], s[2]);
            worst = Some(worst.map_or(c, |m: f32| m.min(c)));
            lane_corr[i] = c;
        }
    }
    // The tail of the correlation lane: the last full window's value.
    if hops.len() >= 4 {
        let last = lane_corr[hops.len() - 4];
        for v in lane_corr[hops.len() - 3..].iter_mut() {
            *v = last;
        }
    }
    // DC: the channel means over the 2 s around each hop.
    let mut lane_dc = Vec::with_capacity(hops.len());
    for i in 0..hops.len() {
        let (a, b) = (i.saturating_sub(10), (i + 10).min(hops.len()));
        let len: usize = hops[a..b].iter().map(|h| h.2).sum();
        let s = means[a..b]
            .iter()
            .fold([0.0f64; 2], |t, m| [t[0] + m[0], t[1] + m[1]]);
        let d = (s[0].abs().max(s[1].abs()) / len.max(1) as f64) as f32;
        lane_dc.push(d);
    }
    let rms = ((tot[1] + tot[2]) / (2 * n) as f64).sqrt();
    let crest = if rms > 0.0 {
        gain_to_db(peak) - gain_to_db(rms as f32)
    } else {
        0.0
    };
    // DR (crest): 3 s blocks (the whole signal when shorter).
    let mut dr = 0.0f32;
    for c in 0..2 {
        let mut blocks: Vec<(f64, f32)> = hops
            .chunks(30)
            .filter(|b| b.len() == 30 || hops.len() < 30)
            .map(|b| {
                let len: usize = b.iter().map(|h| h.2).sum();
                let ms: f64 = b.iter().map(|(h, _, _)| h[1 + c]).sum::<f64>() / len as f64;
                let pk = b.iter().fold(0.0f32, |m, (_, p, _)| m.max(p[c]));
                (2.0 * ms, pk)
            })
            .collect();
        blocks.sort_by(|a, b| b.0.total_cmp(&a.0));
        let top = ((blocks.len() as f64 * 0.2).round() as usize).clamp(1, blocks.len());
        let rms_top = (blocks[..top].iter().map(|b| b.0).sum::<f64>() / top as f64).sqrt();
        let mut peaks: Vec<f32> = blocks.iter().map(|b| b.1).collect();
        peaks.sort_by(|a, b| b.total_cmp(a));
        let pk2 = peaks[1.min(peaks.len() - 1)];
        if rms_top > 0.0 && pk2 > 0.0 {
            dr += (20.0 * (pk2 as f64 / rms_top).log10()) as f32 * 0.5;
        }
    }
    Basic {
        peak,
        dc: [(sum[0] / n as f64) as f32, (sum[1] / n as f64) as f32],
        crest,
        dr,
        correlation,
        worst_correlation: worst.unwrap_or(correlation),
        clipped,
        scope,
        lane_clipped,
        lane_rms,
        lane_corr,
        lane_dc,
    }
}

/// Correlation and side to mid ratio below `LOW_HZ`, and the low
/// correlation lane.
fn low_end(l: &[f32], r: &[f32], sr: f32) -> (f32, f32, Vec<f32>) {
    let mut fl = butterworth4(sr, LOW_HZ, false);
    let mut fr = butterworth4(sr, LOW_HZ, false);
    let (mut lr, mut ll, mut rr) = (0.0f64, 0.0f64, 0.0f64);
    let hop = lane_hop(sr as u32);
    let mut hops: Vec<([f64; 3], usize)> = Vec::with_capacity(l.len() / hop + 1);
    for (ca, cb) in l.chunks(hop).zip(r.chunks(hop)) {
        let mut h = [0.0f64; 3];
        for (&a, &b) in ca.iter().zip(cb) {
            let x = cascade(&mut fl, a as f64);
            let y = cascade(&mut fr, b as f64);
            h[0] += x * y;
            h[1] += x * x;
            h[2] += y * y;
            lr += x * y;
            ll += x * x;
            rr += y * y;
        }
        hops.push((h, ca.len()));
    }
    let mut lane = vec![f32::NAN; hops.len()];
    for (i, w) in hops.windows(4.min(hops.len()).max(1)).enumerate() {
        let mut s = [0.0f64; 3];
        let mut len = 0usize;
        for (h, n) in w {
            for k in 0..3 {
                s[k] += h[k];
            }
            len += n;
        }
        // The lows above -50 dBFS RMS.
        if (s[1] + s[2]) / (2 * len.max(1)) as f64 > 1e-5 {
            lane[i] = corr(s[0], s[1], s[2]);
        }
    }
    if hops.len() >= 4 {
        let last = lane[hops.len() - 4];
        for v in lane[hops.len() - 3..].iter_mut() {
            *v = last;
        }
    }
    // mid = (l + r) / 2, side = (l - r) / 2.
    let mid = 0.25 * (ll + rr + 2.0 * lr);
    let side = 0.25 * (ll + rr - 2.0 * lr);
    // Below about -150 dB relative to the mid, the side is rounding.
    let side = if side < mid * 1e-15 { 0.0 } else { side };
    (corr(lr, ll, rr), ratio_db(side, mid), lane)
}

/// The sibilance figure (see `Analysis::sibilance_db`) and its lane.
fn sibilance(l: &[f32], r: &[f32], sr: f32) -> (f32, Vec<f32>) {
    let mut hp = butterworth4(sr, SIBILANCE_HZ.0, true);
    let mut lp = butterworth4(sr, SIBILANCE_HZ.1.min(0.45 * sr), false);
    let win = ((sr * 0.02) as usize).max(1);
    let hop = lane_hop(sr as u32);
    let hops = l.len().div_ceil(hop);
    let mut band = Vec::with_capacity(l.len() / win + 1);
    // Per window with signal: (hop, energy).
    let mut at: Vec<(usize, f64)> = Vec::with_capacity(l.len() / win + 1);
    for (w, (a, b)) in l.chunks(win).zip(r.chunks(win)).enumerate() {
        let mut e = 0.0f64;
        let mut all = 0.0f64;
        for (&x, &y) in a.iter().zip(b) {
            let m = 0.5 * (x as f64 + y as f64);
            let v = cascade(&mut lp, cascade(&mut hp, m));
            e += v * v;
            all += m * m;
        }
        let len = a.len() as f64;
        // Windows with signal: RMS of the mid above -60 dBFS.
        if all / len > 1e-6 {
            band.push(e / len);
            at.push(((w * win) / hop, e / len));
        }
    }
    let mut lane = vec![f32::NAN; hops];
    if band.is_empty() {
        return (0.0, lane);
    }
    let avg = band.iter().sum::<f64>() / band.len() as f64;
    if avg > 0.0 {
        for (h, e) in at {
            if let Some(v) = lane.get_mut(h) {
                let d = ratio_db(e, avg).max(0.0);
                *v = if v.is_nan() { d } else { v.max(d) };
            }
        }
    }
    let top = (band.len() / 100).max(1);
    let k = band.len() - top;
    band.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    let peak = band[k..].iter().sum::<f64>() / top as f64;
    let v = if avg <= 0.0 {
        0.0
    } else {
        ratio_db(peak, avg).max(0.0)
    };
    (v, lane)
}

/// The FFT size for a rate: about a third of a second.
fn fft_size(rate: u32) -> usize {
    ((rate as usize) / 3)
        .next_power_of_two()
        .clamp(1024, 1 << 17)
}

/// Per spectrum frame: its centre (frame), the energy above 10 kHz and
/// the total (bins 1 up).
type Frames = Vec<(usize, f64, f64)>;

/// 1/3 octave band levels, the share above 10 kHz, and that share's
/// parts per frame.
fn spectrum(l: &[f32], r: &[f32], rate: u32, parts: usize) -> (Vec<(f32, f32)>, f32, Frames) {
    let n = l.len();
    let size = fft_size(rate);
    let hop = size / 2;
    let frames = if n <= size { 1 } else { (n - size) / hop + 1 };
    let w = hann(size);
    let fft = Fft::new(size);
    let per = frames.div_ceil(parts).max(1);
    let k10 = ((10000.0 / (rate as f64 / size as f64)).ceil() as usize).min(size / 2 + 1);
    // Power |L_k|^2 + |R_k|^2 for k = 0 .. size/2, summed over frames.
    let (psd, framed) = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..frames)
            .step_by(per)
            .map(|f0| {
                let (w, fft) = (&w, &fft);
                s.spawn(move || {
                    let mut buf = vec![Complex::ZERO; size];
                    let mut acc = vec![0.0f64; size / 2 + 1];
                    let mut framed = Vec::with_capacity(per);
                    for f in f0..(f0 + per).min(frames) {
                        let (mut hf, mut tot) = (0.0f64, 0.0f64);
                        let start = f * hop;
                        for i in 0..size {
                            let j = start + i;
                            buf[i] = if j < n {
                                Complex::new(l[j] * w[i], r[j] * w[i])
                            } else {
                                Complex::ZERO
                            };
                        }
                        fft.forward(&mut buf);
                        // Separate the two real signals.
                        for k in 0..=size / 2 {
                            let a = buf[k];
                            let b = buf[(size - k) % size].conj();
                            let lk = Complex::new(0.5 * (a.re + b.re), 0.5 * (a.im + b.im));
                            let rk = Complex::new(0.5 * (a.im - b.im), -0.5 * (a.re - b.re));
                            let e = lk.norm_sqr() as f64 + rk.norm_sqr() as f64;
                            acc[k] += e;
                            if k >= 1 {
                                tot += e;
                                if k >= k10 {
                                    hf += e;
                                }
                            }
                        }
                        framed.push((f * hop + size.min(n) / 2, hf, tot));
                    }
                    (acc, framed)
                })
            })
            .collect();
        let mut psd = vec![0.0f64; size / 2 + 1];
        let mut framed = Vec::with_capacity(frames);
        for j in jobs {
            let (acc, f) = j.join().unwrap();
            for (p, v) in psd.iter_mut().zip(acc) {
                *p += v;
            }
            framed.extend(f);
        }
        (psd, framed)
    });
    let w2: f64 = w.iter().map(|&v| (v as f64) * (v as f64)).sum();
    // Mean square per channel of bin k (one-sided), then 2 * ms for dB.
    let scale = 2.0 / (size as f64 * w2 * frames as f64 * 2.0);
    let hz = rate as f64 / size as f64;
    let nyq = rate as f64 / 2.0;
    let mut bands = Vec::with_capacity(THIRD_OCTAVES.len());
    for (i, &nominal) in THIRD_OCTAVES.iter().enumerate() {
        let fc = 1000.0 * 10f64.powf((i as f64 - 17.0) / 10.0);
        if fc >= nyq {
            break;
        }
        let lo = ((fc * 10f64.powf(-0.05) / hz).ceil() as usize).max(1);
        let hi = ((fc * 10f64.powf(0.05) / hz).ceil() as usize).min(size / 2 + 1);
        let e: f64 = psd[lo..hi.max(lo + 1)].iter().sum::<f64>() * scale;
        bands.push((nominal, ratio_db(2.0 * e, 1.0)));
    }
    let total: f64 = psd[1..].iter().sum();
    let hf: f64 = psd[k10..].iter().sum();
    (bands, ratio_db(hf, total), framed)
}

/// The edges of the `Live` band balance (Hz): low, low mid, high mid,
/// high.
pub const BAND_EDGES: [f32; 3] = [150.0, 1000.0, 5000.0];

/// Realtime meters for the plugin and the app's playback: loudness
/// (momentary, short-term, integrated, LRA, maxima), 4x true peak,
/// correlation (about 300 ms), correlation below 150 Hz, and the balance
/// of four bands (power share of each band in dB, averaged over about
/// 3 s). Everything is allocated in `new`; `process`, `reset` and the
/// getters never allocate. Readings change every 100 ms.
///
/// The bands come from 4th order Butterworth filters, whose low-pass and
/// high-pass at the same frequency split the power exactly, so the four
/// shares add up to the total.
pub struct Live {
    meter: Meter,
    lp: [[Section; 2]; 2],
    hp1: [[Section; 2]; 2],
    hp2: [[Section; 2]; 2],
    /// Per step: low sum(lr), sum(l^2), sum(r^2).
    low_hop: [f64; 3],
    low_avg: [f64; 3],
    low_correlation: f32,
    /// Per step: total, below 150 Hz, above 1 kHz, above 5 kHz.
    band_hop: [f64; 4],
    band_avg: [f64; 4],
    band_a: f64,
    bands: [f32; 4],
}

impl Live {
    pub fn new(sr: f32) -> Self {
        let lp = butterworth4(sr, BAND_EDGES[0], false);
        let hp1 = butterworth4(sr, BAND_EDGES[1], true);
        let hp2 = butterworth4(sr, BAND_EDGES[2], true);
        Live {
            meter: Meter::new(sr, 2),
            lp: [lp, lp],
            hp1: [hp1, hp1],
            hp2: [hp2, hp2],
            low_hop: [0.0; 3],
            low_avg: [0.0; 3],
            low_correlation: 0.0,
            band_hop: [0.0; 4],
            band_avg: [0.0; 4],
            // 100 ms steps into a 3 s average.
            band_a: 1.0 - (-0.1f64 / 3.0).exp(),
            bands: [FLOOR_DB; 4],
        }
    }

    pub fn reset(&mut self) {
        self.meter.reset();
        for f in self
            .lp
            .iter_mut()
            .chain(self.hp1.iter_mut())
            .chain(self.hp2.iter_mut())
        {
            for s in f.iter_mut() {
                s.reset();
            }
        }
        self.low_hop = [0.0; 3];
        self.low_avg = [0.0; 3];
        self.low_correlation = 0.0;
        self.band_hop = [0.0; 4];
        self.band_avg = [0.0; 4];
        self.bands = [FLOOR_DB; 4];
    }

    /// A block of stereo frames (the shorter length counts). True when
    /// the readings changed.
    pub fn process(&mut self, l: &[f32], r: &[f32]) -> bool {
        let mut fresh = false;
        for (&a, &b) in l.iter().zip(r) {
            let (x, y) = (a as f64, b as f64);
            let lx = cascade(&mut self.lp[0], x);
            let ly = cascade(&mut self.lp[1], y);
            let h1x = cascade(&mut self.hp1[0], x);
            let h1y = cascade(&mut self.hp1[1], y);
            let h2x = cascade(&mut self.hp2[0], x);
            let h2y = cascade(&mut self.hp2[1], y);
            self.low_hop[0] += lx * ly;
            self.low_hop[1] += lx * lx;
            self.low_hop[2] += ly * ly;
            self.band_hop[0] += x * x + y * y;
            self.band_hop[1] += lx * lx + ly * ly;
            self.band_hop[2] += h1x * h1x + h1y * h1y;
            self.band_hop[3] += h2x * h2x + h2y * h2y;
            if self.meter.tick(a, b) {
                self.step();
                fresh = true;
            }
        }
        fresh
    }

    fn step(&mut self) {
        for k in 0..3 {
            self.low_avg[k] = self.low_avg[k] * 0.7 + self.low_hop[k];
            self.low_hop[k] = 0.0;
        }
        self.low_correlation = corr(self.low_avg[0], self.low_avg[1], self.low_avg[2]);
        for k in 0..4 {
            self.band_avg[k] += self.band_a * (self.band_hop[k] - self.band_avg[k]);
            self.band_hop[k] = 0.0;
        }
        let [t, low, above1, above2] = self.band_avg;
        let parts = [
            low,
            (t - low - above1).max(0.0),
            (above1 - above2).max(0.0),
            above2,
        ];
        for k in 0..4 {
            self.bands[k] = ratio_db(parts[k], t);
        }
    }

    /// The loudness meter with all its readings.
    pub fn meter(&self) -> &Meter {
        &self.meter
    }

    pub fn momentary(&self) -> f32 {
        self.meter.momentary()
    }

    pub fn short_term(&self) -> f32 {
        self.meter.short_term()
    }

    pub fn integrated(&self) -> f32 {
        self.meter.integrated()
    }

    pub fn lra(&self) -> f32 {
        self.meter.lra()
    }

    pub fn max_momentary(&self) -> f32 {
        self.meter.max_momentary()
    }

    pub fn max_short_term(&self) -> f32 {
        self.meter.max_short_term()
    }

    /// The highest true peak since reset (dBTP).
    pub fn true_peak(&self) -> f32 {
        self.meter.true_peak()
    }

    /// Correlation over about 300 ms.
    pub fn correlation(&self) -> f32 {
        self.meter.correlation()
    }

    /// Correlation below 150 Hz over about 300 ms.
    pub fn low_correlation(&self) -> f32 {
        self.low_correlation
    }

    /// The power share (dB) of the bands below 150 Hz, 150 Hz to 1 kHz,
    /// 1 to 5 kHz and above 5 kHz, over about 3 s.
    pub fn bands(&self) -> [f32; 4] {
        self.bands
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::dsp::Noise;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::f64::consts::PI;

    // Counts the allocations of the current thread, so a test can prove
    // that code does not allocate.
    struct Counting;

    thread_local! {
        static ALLOCS: Cell<usize> = const { Cell::new(0) };
    }

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
            let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
            unsafe { System.realloc(ptr, layout, new) }
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    fn allocations() -> usize {
        ALLOCS.with(|c| c.get())
    }

    const SR: u32 = 48000;

    fn tone(n: usize, f: f64, db: f64) -> Vec<f32> {
        let a = 10f64.powf(db / 20.0);
        (0..n)
            .map(|i| (a * (2.0 * PI * f * i as f64 / SR as f64).sin()) as f32)
            .collect()
    }

    fn noise(n: usize, db: f64, seed: u32) -> Vec<f32> {
        // Uniform noise has RMS 1/sqrt(3).
        let a = 10f64.powf(db / 20.0) * 3f64.sqrt();
        let mut g = Noise::new(seed);
        (0..n).map(|_| (a * g.next() as f64) as f32).collect()
    }

    fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(x, y)| x + y).collect()
    }

    /// Band-limited noise through a Butterworth band-pass.
    fn band_noise(n: usize, lo: f32, hi: f32, db: f64, seed: u32) -> Vec<f32> {
        let mut h = butterworth4(SR as f32, lo, true);
        let mut l = butterworth4(SR as f32, hi, false);
        noise(n, db, seed)
            .into_iter()
            .map(|v| cascade(&mut l, cascade(&mut h, v as f64)) as f32)
            .collect()
    }

    fn secs(s: f64) -> usize {
        (s * SR as f64) as usize
    }

    #[test]
    fn a_sine() {
        let n = secs(10.0);
        let x = tone(n, 1000.0, -20.0);
        let a = analyze(&x, &x, SR);
        assert_eq!(a.rate, SR);
        assert!((a.seconds - 10.0).abs() < 1e-9);
        assert!((a.integrated + 20.0).abs() < 0.05, "{}", a.integrated);
        assert!(a.lra < 0.1, "{}", a.lra);
        assert!((a.max_momentary + 20.0).abs() < 0.05);
        assert!((a.max_short_term + 20.0).abs() < 0.05);
        assert!((a.true_peak + 20.0).abs() < 0.02, "{}", a.true_peak);
        assert!((a.sample_peak + 20.0).abs() < 0.01, "{}", a.sample_peak);
        assert!((a.plr - 0.0).abs() < 0.05, "{}", a.plr);
        assert!((a.crest - 3.01).abs() < 0.02, "{}", a.crest);
        assert!(a.dr.abs() < 0.05, "{}", a.dr);
        assert!((a.correlation - 1.0).abs() < 1e-6);
        assert!((a.worst_correlation - 1.0).abs() < 1e-6);
        assert!(a.dc[0].abs() < 1e-5 && a.dc[1].abs() < 1e-5);
        assert_eq!(a.inter_sample_overs, 0);
        assert_eq!(a.clipped_samples, 0);
        assert!(a.hf_db < -60.0, "{}", a.hf_db);
        // The spectrum peaks at the tone with the sine's level.
        let (f, db) = a
            .spectrum
            .iter()
            .copied()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        assert_eq!(f, 1000.0);
        assert!((db + 20.0).abs() < 0.1, "{db}");
        assert_eq!(a.spectrum.len(), 31);
        assert_eq!(a.spectrum[0].0, 20.0);
        // Short-term every second, -20 once 3 s are in.
        assert_eq!(a.short_term_curve.len(), 10);
        for v in &a.short_term_curve[2..] {
            assert!((v + 20.0).abs() < 0.05, "{v}");
        }
        // The vectorscope: everything in the middle column (no side).
        assert_eq!(a.vectorscope.len(), SCOPE * SCOPE);
        let total: u64 = a.vectorscope.iter().map(|&c| c as u64).sum();
        assert_eq!(
            total,
            n as u64 - x.iter().filter(|&&v| v == 0.0).count() as u64
        );
        let col: u64 = (0..SCOPE)
            .map(|row| a.vectorscope[row * SCOPE + SCOPE / 2] as u64)
            .sum();
        assert_eq!(col, total);
        // Silence and nothing.
        let z = vec![0.0f32; secs(1.0)];
        let s = analyze(&z, &z, SR);
        assert_eq!(s.integrated, SILENCE);
        assert_eq!(s.true_peak, -180.0);
        assert_eq!(s.plr, 0.0);
        assert_eq!(s.spectrum.iter().map(|b| b.1).fold(0.0, f32::min), FLOOR_DB);
        let e = analyze(&[], &[], SR);
        assert_eq!(e.seconds, 0.0);
        assert!(e.spectrum.is_empty());
    }

    #[test]
    fn low_end_correlation_and_side() {
        let n = secs(6.0);
        let bass = tone(n, 60.0, -12.0);
        // Uncorrelated highs on top.
        let hl = band_noise(n, 2000.0, 8000.0, -20.0, 1);
        let hr = band_noise(n, 2000.0, 8000.0, -20.0, 2);
        let a = analyze(&add(&bass, &hl), &add(&bass, &hr), SR);
        assert!(a.low_correlation > 0.999, "{}", a.low_correlation);
        assert!(a.low_side_db < -40.0, "{}", a.low_side_db);
        assert!(a.correlation < 0.99, "{}", a.correlation);
        // Mono bass exactly: the side is zero.
        let b = analyze(&bass, &bass, SR);
        assert_eq!(b.low_side_db, FLOOR_DB);
        // Bass out of phase.
        let neg: Vec<f32> = bass.iter().map(|v| -v).collect();
        let c = analyze(&add(&bass, &hl), &add(&neg, &hr), SR);
        assert!(c.low_correlation < -0.999, "{}", c.low_correlation);
        assert!(c.low_side_db > 40.0, "{}", c.low_side_db);
        // Correlated first half, anti-correlated second half.
        let m = n / 2;
        let x = tone(n, 440.0, -10.0);
        let y: Vec<f32> = x
            .iter()
            .enumerate()
            .map(|(i, v)| if i < m { *v } else { -v })
            .collect();
        let d = analyze(&x, &y, SR);
        assert!(d.correlation.abs() < 0.01, "{}", d.correlation);
        assert!(
            (d.worst_correlation + 1.0).abs() < 1e-4,
            "{}",
            d.worst_correlation
        );
    }

    #[test]
    fn sibilance_and_air() {
        let n = secs(10.0);
        let base = add(
            &tone(n, 200.0, -12.0),
            &band_noise(n, 100.0, 12000.0, -30.0, 3),
        );
        let plain = analyze(&base, &base, SR);
        // Three 60 ms bursts of 5 to 9 kHz noise.
        let mut s = base.clone();
        let burst = band_noise(n, 5000.0, 9000.0, -10.0, 4);
        for k in 0..3 {
            let at = secs(1.0 + 2.7 * k as f64);
            for i in at..at + secs(0.06) {
                s[i] += burst[i];
            }
        }
        let sib = analyze(&s, &s, SR);
        eprintln!(
            "sibilance: plain {:.1} dB, with bursts {:.1} dB",
            plain.sibilance_db, sib.sibilance_db
        );
        assert!(plain.sibilance_db < 3.0, "{}", plain.sibilance_db);
        assert!(sib.sibilance_db > plain.sibilance_db + 10.0);
        // White noise: 14 of 24 kHz lie above 10 kHz (-2.34 dB).
        let w = noise(n, -20.0, 5);
        let wa = analyze(&w, &w, SR);
        assert!((wa.hf_db + 2.34).abs() < 0.1, "{}", wa.hf_db);
        // Its crest: peak sqrt(3) times the RMS (4.77 dB).
        assert!((wa.crest - 4.77).abs() < 0.05, "{}", wa.crest);
        // A bass heavy signal has little air.
        assert!(plain.hf_db < -20.0, "{}", plain.hf_db);
    }

    #[test]
    fn dc_clipping_and_overs() {
        let n = secs(3.0);
        let t = tone(n, 300.0, -20.0);
        let l: Vec<f32> = t.iter().map(|v| v + 0.1).collect();
        let r: Vec<f32> = t.iter().map(|v| v - 0.05).collect();
        let a = analyze(&l, &r, SR);
        assert!(
            (a.dc[0] - 0.1).abs() < 1e-4 && (a.dc[1] + 0.05).abs() < 1e-4,
            "{:?}",
            a.dc
        );
        // A full scale square wave: every sample is clipped.
        let sq: Vec<f32> = (0..n)
            .map(|i| if (i / 50) % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        let b = analyze(&sq, &sq, SR);
        assert_eq!(b.clipped_samples, 2 * n);
        assert!(b.crest.abs() < 1e-3);
        // A square's DR (crest) is -3 dB (its RMS times sqrt 2 over its peak).
        assert!((b.dr + 3.01).abs() < 0.02, "{}", b.dr);
        // A sine clipped at full scale: runs of samples at the top.
        let c: Vec<f32> = tone(n, 100.0, 3.0)
            .iter()
            .map(|v| v.clamp(-1.0, 1.0))
            .collect();
        let want = 2 * c.iter().filter(|v| v.abs() >= CLIP_LEVEL).count();
        let ca = analyze(&c, &c, SR);
        assert_eq!(ca.clipped_samples, want);
        // Two isolated full scale samples do not count.
        let mut d = vec![0.0f32; 1000];
        d[100] = 1.0;
        d[101] = 1.0;
        assert_eq!(analyze(&d, &d, SR).clipped_samples, 0);
        // Samples at 0 dBFS, true peak +3 dBTP: half the intervals over.
        let e: Vec<f32> = (0..n)
            .map(|i| {
                let fade = (i.min(n - 1 - i) as f64 / 64.0).min(1.0);
                (fade * 2f64.sqrt() * (PI / 2.0 * i as f64 + PI / 4.0).sin()) as f32
            })
            .collect();
        let ea = analyze(&e, &e, SR);
        assert!((ea.true_peak - 3.01).abs() < 0.02, "{}", ea.true_peak);
        assert!((ea.sample_peak - 0.0).abs() < 0.001, "{}", ea.sample_peak);
        assert!(
            ea.inter_sample_overs > n / 2 - 100 && ea.inter_sample_overs <= n / 2,
            "{}",
            ea.inter_sample_overs
        );
        assert_eq!(
            ea.inter_sample_overs,
            crate::truepeak::count_overs(&e, &e, 0.0)
        );
    }

    #[test]
    fn dr_crest_of_dynamic_material() {
        // 3 s blocks alternating loud and soft noise: the loudest 20 %
        // are loud blocks, so DR is the loud noise's peak to RMS*sqrt(2).
        let blocks = 10;
        let mut x = Vec::new();
        for k in 0..blocks {
            let db = if k % 2 == 0 { -10.0 } else { -30.0 };
            x.extend(noise(secs(3.0), db, 10 + k));
        }
        let a = analyze(&x, &x, SR);
        // Uniform noise: peak sqrt(3) RMS, so 4.77 - 3.01 = 1.76 dB.
        assert!((a.dr - 1.76).abs() < 0.05, "{}", a.dr);
        // Short-term windows slide evenly from all soft to all loud.
        assert!(a.lra > 8.0 && a.lra < 11.0, "{}", a.lra);
    }

    /// A program-like test signal: bass, a tone, noise, level changes.
    fn program(n: usize) -> (Vec<f32>, Vec<f32>) {
        let bass = tone(n, 55.0, -14.0);
        let mid = tone(n, 700.0, -20.0);
        let nl = band_noise(n, 300.0, 15000.0, -24.0, 21);
        let nr = band_noise(n, 300.0, 15000.0, -24.0, 22);
        let env =
            |i: usize| 0.4 + 0.6 * (0.5 + 0.5 * (2.0 * PI * i as f64 / (7.3 * SR as f64)).sin());
        let l = (0..n)
            .map(|i| (env(i) * (bass[i] + mid[i] + nl[i]) as f64) as f32)
            .collect();
        let r = (0..n)
            .map(|i| (env(i) * (bass[i] + 0.8 * mid[i] + nr[i]) as f64) as f32)
            .collect();
        (l, r)
    }

    #[test]
    fn live_matches_the_offline_analysis_and_does_not_allocate() {
        let n = secs(if cfg!(debug_assertions) { 12.0 } else { 30.0 });
        let (l, r) = program(n);
        let a = analyze(&l, &r, SR);
        let mut live = Live::new(SR as f32);
        let before = allocations();
        for (x, y) in l.chunks(512).zip(r.chunks(512)) {
            live.process(x, y);
        }
        let _ = (
            live.integrated(),
            live.lra(),
            live.bands(),
            live.meter().reading(),
        );
        live.reset();
        for (x, y) in l.chunks(480).zip(r.chunks(480)) {
            live.process(x, y);
        }
        assert_eq!(allocations(), before, "Live allocated");
        // The counter does see allocations.
        drop(std::hint::black_box(vec![0u8; 16]));
        assert_eq!(allocations(), before + 1);
        assert!((live.integrated() - a.integrated).abs() < 0.01);
        assert!(
            (live.lra() - a.lra).abs() < 0.05,
            "{} {}",
            live.lra(),
            a.lra
        );
        assert!((live.max_momentary() - a.max_momentary).abs() < 0.01);
        assert!((live.max_short_term() - a.max_short_term).abs() < 0.01);
        // The streaming meter has not seen the last K - 1 intervals; the
        // signal is steady there, so the peaks agree.
        assert!(
            (live.true_peak() - a.true_peak).abs() < 0.01,
            "{} {}",
            live.true_peak(),
            a.true_peak
        );
        assert!(
            (live.correlation() - a.correlation).abs() < 0.05,
            "{} {}",
            live.correlation(),
            a.correlation
        );
        assert!(
            (live.low_correlation() - a.low_correlation).abs() < 0.02,
            "{} {}",
            live.low_correlation(),
            a.low_correlation
        );
        assert!((live.short_term() - a.short_term_curve.last().unwrap()).abs() < 1.0);
    }

    #[test]
    fn live_bands() {
        for (f, band) in [(60.0, 0), (400.0, 1), (2500.0, 2), (12000.0, 3)] {
            let x = tone(secs(4.0), f, -12.0);
            let mut live = Live::new(SR as f32);
            live.process(&x, &x);
            let b = live.bands();
            assert!(b[band] > -0.5, "{f}: {b:?}");
            for (k, v) in b.iter().enumerate() {
                if k != band {
                    assert!(*v < -15.0, "{f}: {b:?}");
                }
            }
        }
        // White noise: shares follow the bandwidths.
        let w = noise(secs(4.0), -20.0, 9);
        let mut live = Live::new(SR as f32);
        live.process(&w, &w);
        let b = live.bands();
        let want = [150.0, 850.0, 4000.0, 19000.0].map(|bw: f32| 10.0 * (bw / 24000.0).log10());
        for k in 0..4 {
            assert!((b[k] - want[k]).abs() < 1.0, "{b:?} {want:?}");
        }
        assert!(live.low_correlation() > 0.999);
    }

    #[test]
    #[ignore]
    fn speed() {
        let n = secs(300.0);
        let (l, r) = program(n);
        let t = std::time::Instant::now();
        let a = analyze(&l, &r, SR);
        let s = t.elapsed().as_secs_f64();
        eprintln!(
            "analyze: 300 s at 48 kHz stereo in {s:.3} s, {:.0}x realtime",
            300.0 / s
        );
        assert!(a.integrated > -40.0);
        let mut live = Live::new(SR as f32);
        let t = std::time::Instant::now();
        for (x, y) in l.chunks(256).zip(r.chunks(256)) {
            live.process(x, y);
        }
        let s = t.elapsed().as_secs_f64();
        eprintln!("Live: {:.2} % of one core at 48 kHz", 100.0 * s / 300.0);
    }
}

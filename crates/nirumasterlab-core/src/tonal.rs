//! Tonal balance per style: the long-term spectrum of a master compared
//! with a target curve for its style (the factory presets' categories).
//!
//! ## The spectrum
//!
//! `long_term_spectrum` is a Welch average (Hann windows of about a third
//! of a second, 50 % overlap, the power of both channels averaged) summed
//! into the 1/3 octave bands of `analysis::THIRD_OCTAVES` from 20 Hz up
//! to the Nyquist frequency. 1/3 octave, not finer: it is the resolution
//! the analysis page already shows, close to the ear's critical bands
//! above 500 Hz, and smooth enough on real program that a band-to-band
//! difference means something; 1/6 octave bands below 100 Hz hold only
//! one or two FFT bins at this window length and jitter by several dB.
//!
//! The levels are normalised to the 500 Hz to 2 kHz region: the power
//! mean of the bands from 500 Hz to 2 kHz reads 0 dB. So masters at
//! different loudness (and a mix next to its master) compare directly,
//! and a deviation reads "more or less low end relative to the mids",
//! which is how tonal balance is judged. The K-weighted integrated
//! loudness would be the other choice, but it already weights the top
//! (+4 dB above 2 kHz) and gates quiet parts, so the anchor itself would
//! move with the very balance being measured.
//!
//! ## The style targets
//!
//! A target is `base + voicing`, renormalised to the mid region:
//!
//! * The base curve (`base_db`) is a smooth model of a modern full range
//!   master, not a measurement of any one record: -1.5 dB/octave through
//!   the bass and low mids (63 Hz to 1 kHz), -3 dB/octave from 1 kHz to
//!   10 kHz (masters are darker than pink noise, which is flat in these
//!   bands), a further -6 dB/octave above 10 kHz and a -6 dB/octave
//!   roll-off below 63 Hz. That is the broad shape reported for long-term
//!   spectra of commercial rock and metal masters (for example Pestana et
//!   al., AES 135, 2013) and used by common tonal balance meters. The
//!   generated test mix through Init is NOT used as the base: it is a
//!   sparse synthetic mix with spikes at its guitar and pad notes and a
//!   fixed noise bed, so as an absolute curve it would describe the test
//!   mix, not a style.
//! * The voicing is what the style's presets do: the long-term spectrum
//!   of the test mix through each preset minus its spectrum through Init
//!   (both normalised, smoothed over three bands), averaged over the
//!   style's presets. The test mix only enters as a difference, where it
//!   cancels.
//! * The tolerance per band is half the spread (max - min) of the style's
//!   presets' voicings plus 1.5 dB (program differences, mixes are never
//!   on a curve), plus 1.5 dB more below 40 Hz and above 12.5 kHz, where
//!   arrangement and tape decide more than mastering.
//!
//! The presets are rendered as the golden test renders them
//! (`presets::fingerprint`): the whole chain in one pass with a fixed
//! drive of the preset's loudness + 20 dB on the -18 LUFS test mix, which
//! lands each preset near its own loudness with the limiter working as
//! in use. The stimulus is the test mix plus an uncorrelated pink noise
//! bed at -24 dBFS: without the bed, the near-empty bands between the
//! test mix's notes swing by several dB with tape wow and with where the
//! beat falls in a short render. One second at 48 kHz per preset, the
//! first 0.25 s (the chain settling) skipped: every band lies within
//! 0.8 dB of an 8 s render (within 0.3 dB from 125 Hz to 12.5 kHz), and
//! the 49 presets take about 1.5 s of CPU in release on an idle machine
//! (the chain runs at about 35 times real time), spread over up to 8
//! threads. `target_for` renders only Init and the one style's presets
//! (about 0.1 to 0.25 s of CPU) and caches each style, so the app pays
//! for the style it shows, not for all of them.
use crate::analysis::THIRD_OCTAVES;
use crate::chain::{Chain, Profile, Settings, TrackTone};
use niruaudio::dsp::fft::{hann, Complex, Fft};
use std::sync::OnceLock;

/// The region the spectrum is normalised to (Hz, inclusive).
pub const NORM_HZ: (f32, f32) = (500.0, 2000.0);
/// The summary regions (Hz): lows from 30 Hz below 250 Hz, mids below
/// 4 kHz, highs to 16 kHz.
pub const LOW_RANGE: (f32, f32) = (30.0, 250.0);
pub const MID_RANGE: (f32, f32) = (250.0, 4000.0);
pub const HIGH_RANGE: (f32, f32) = (4000.0, 16500.0);
/// The fixed part of the tolerance (dB).
pub const MARGIN_DB: f32 = 1.5;
/// Deviations smaller than this read as "on target" (dB).
pub const ON_TARGET_DB: f32 = 0.5;
/// The floor of a normalised band (dB).
const FLOOR: f32 = -100.0;

/// The FFT size for a rate: about a third of a second (as `analysis`).
fn fft_size(rate: u32) -> usize {
    ((rate as usize) / 3)
        .next_power_of_two()
        .clamp(1024, 1 << 17)
}

/// The exact centre of 1/3 octave band `i` of `THIRD_OCTAVES`.
fn centre(i: usize) -> f64 {
    1000.0 * 10f64.powf((i as f64 - 17.0) / 10.0)
}

/// The long-term spectrum in 1/3 octave bands (nominal centre Hz, dB),
/// normalised so the 500 Hz to 2 kHz region reads 0 dB (see the module
/// notes). Bands without energy read -100 dB. Empty input gives an empty
/// curve; silence gives all bands at -100.
pub fn long_term_spectrum(l: &[f32], r: &[f32], rate: u32) -> Vec<(f32, f32)> {
    let n = l.len().min(r.len());
    if n == 0 || rate == 0 {
        return Vec::new();
    }
    let size = fft_size(rate);
    let hop = size / 2;
    let frames = if n <= size { 1 } else { (n - size) / hop + 1 };
    let w = hann(size);
    let fft = Fft::new(size);
    let mut buf = vec![Complex::ZERO; size];
    let mut psd = vec![0.0f64; size / 2 + 1];
    for f in 0..frames {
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
        for k in 0..=size / 2 {
            let a = buf[k];
            let b = buf[(size - k) % size].conj();
            let lk = Complex::new(0.5 * (a.re + b.re), 0.5 * (a.im + b.im));
            let rk = Complex::new(0.5 * (a.im - b.im), -0.5 * (a.re - b.re));
            psd[k] += lk.norm_sqr() as f64 + rk.norm_sqr() as f64;
        }
    }
    let hz = rate as f64 / size as f64;
    let nyq = rate as f64 / 2.0;
    let mut bands: Vec<(f32, f64)> = Vec::with_capacity(THIRD_OCTAVES.len());
    for (i, &nominal) in THIRD_OCTAVES.iter().enumerate() {
        let fc = centre(i);
        if fc >= nyq {
            break;
        }
        let lo = ((fc * 10f64.powf(-0.05) / hz).ceil() as usize).max(1);
        let hi = ((fc * 10f64.powf(0.05) / hz).ceil() as usize).min(size / 2 + 1);
        let e: f64 = psd[lo..hi.max(lo + 1)].iter().sum();
        bands.push((nominal, e));
    }
    let (mut sum, mut cnt) = (0.0f64, 0usize);
    for (f, e) in &bands {
        if *f >= NORM_HZ.0 && *f <= NORM_HZ.1 {
            sum += e;
            cnt += 1;
        }
    }
    let norm = if cnt > 0 { sum / cnt as f64 } else { 0.0 };
    bands
        .into_iter()
        .map(|(f, e)| {
            let d = if norm > 0.0 && e > 0.0 {
                ((10.0 * (e / norm).log10()) as f32).max(FLOOR)
            } else {
                FLOOR
            };
            (f, d)
        })
        .collect()
}

/// The base curve (dB, unnormalised) at a frequency: the modern master
/// model of the module notes.
pub fn base_db(f: f32) -> f32 {
    let x = (f.max(1.0) / 1000.0).log2();
    let mut d = if x <= 0.0 { -1.5 * x } else { -3.0 * x };
    let x10 = (f.max(1.0) / 10000.0).log2();
    if x10 > 0.0 {
        d -= 6.0 * x10;
    }
    let x63 = (f.max(1.0) / 63.0).log2();
    if x63 < 0.0 {
        d += 6.0 * x63;
    }
    d
}

/// Renormalise a curve so the 500 Hz to 2 kHz region's power mean is 0 dB.
fn renormalise(c: &mut [(f32, f32)]) {
    let v: Vec<f64> = c
        .iter()
        .filter(|(f, _)| *f >= NORM_HZ.0 && *f <= NORM_HZ.1)
        .map(|(_, d)| 10f64.powf(*d as f64 / 10.0))
        .collect();
    if v.is_empty() {
        return;
    }
    let m = (10.0 * (v.iter().sum::<f64>() / v.len() as f64).log10()) as f32;
    for p in c.iter_mut() {
        p.1 -= m;
    }
}

/// A style's target curve.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleTarget {
    /// The preset category.
    pub style: String,
    /// (nominal centre Hz, dB) in the 1/3 octave bands from 20 Hz to
    /// 20 kHz, normalised like `long_term_spectrum`.
    pub curve: Vec<(f32, f32)>,
    /// The allowed deviation per band (dB, +/-).
    pub tolerance: Vec<f32>,
    /// The presets the target was made from.
    pub presets: Vec<String>,
}

/// The rate and length the presets are rendered at, the part skipped
/// while the chain settles, and the level of the noise bed (dBFS RMS per
/// channel).
const SR: f32 = 48000.0;
const STIM_SECS: f32 = 1.0;
const SKIP_SECS: f32 = 0.25;
const BED_DBFS: f32 = -24.0;

/// The stimulus: the test mix plus an uncorrelated pink noise bed.
fn stimulus(sr: f32, secs: f32) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = crate::presets::test_mix(sr, secs);
    let mut p = crate::monitor::PinkNoise::new(0x5EED, BED_DBFS);
    let (mut a, mut b) = (vec![0.0f32; l.len()], vec![0.0f32; l.len()]);
    p.process(&mut a, &mut b);
    for i in 0..l.len() {
        l[i] += a[i];
        r[i] += b[i];
    }
    (l, r)
}

/// The normalised spectrum of the test mix through a preset.
fn preset_spectrum(
    values: &[f32],
    stim: &(Vec<f32>, Vec<f32>),
    sr: f32,
    skip: f32,
) -> Vec<(f32, f32)> {
    let (mut l, mut r) = (stim.0.clone(), stim.1.clone());
    let drive = values[crate::params::LOUDNESS] + 20.0;
    let s = Settings::new(values, Profile::Master, &TrackTone::default(), 0.0, drive);
    let mut c = Chain::new(sr);
    c.prepare(&s);
    for (x, y) in l
        .chunks_mut(crate::chain::MAX_BLOCK)
        .zip(r.chunks_mut(crate::chain::MAX_BLOCK))
    {
        c.process(&s, x, y);
    }
    let skip = (sr * skip) as usize;
    long_term_spectrum(&l[skip..], &r[skip..], sr as u32)
}

/// Smooth a curve over three bands (1/4, 1/2, 1/4; the ends keep their
/// own weight).
fn smooth3(v: &[f32]) -> Vec<f32> {
    (0..v.len())
        .map(|i| {
            let a = v[i.saturating_sub(1)];
            let c = v[(i + 1).min(v.len() - 1)];
            0.25 * a + 0.5 * v[i] + 0.25 * c
        })
        .collect()
}

/// Compute the targets (uncached), rendering the presets on up to
/// `threads` threads (1: all on the calling thread).
pub fn compute_targets(threads: usize) -> Vec<StyleTarget> {
    targets_with(threads, SR, STIM_SECS, SKIP_SECS, None)
}

/// The targets of every style, or of one (rendering only Init and that
/// style's presets).
fn targets_with(
    threads: usize,
    sr: f32,
    secs: f32,
    skip: f32,
    only: Option<&str>,
) -> Vec<StyleTarget> {
    let mut presets = crate::presets::factory();
    if let Some(st) = only {
        presets.retain(|p| p.name == "Init" || p.category == st);
    }
    let stim = stimulus(sr, secs);
    let threads = threads.clamp(1, 16);
    let per = presets.len().div_ceil(threads).max(1);
    let spectra: Vec<Vec<(f32, f32)>> = if threads == 1 {
        presets
            .iter()
            .map(|p| preset_spectrum(&p.values, &stim, sr, skip))
            .collect()
    } else {
        std::thread::scope(|sc| {
            let hs: Vec<_> = presets
                .chunks(per)
                .map(|chunk| {
                    let stim = &stim;
                    sc.spawn(move || {
                        chunk
                            .iter()
                            .map(|p| preset_spectrum(&p.values, stim, sr, skip))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            hs.into_iter()
                .flat_map(|h| h.join().expect("tonal target thread"))
                .collect()
        })
    };
    let init = presets.iter().position(|p| p.name == "Init").unwrap_or(0);
    let freqs: Vec<f32> = spectra[init].iter().map(|p| p.0).collect();
    let deltas: Vec<Vec<f32>> = spectra
        .iter()
        .map(|s| {
            let d: Vec<f32> = s
                .iter()
                .zip(&spectra[init])
                .map(|(a, b)| a.1 - b.1)
                .collect();
            smooth3(&d)
        })
        .collect();
    let mut styles: Vec<String> = Vec::new();
    for p in &presets {
        if !styles.contains(&p.category) && only.is_none_or(|st| st == p.category) {
            styles.push(p.category.clone());
        }
    }
    styles
        .into_iter()
        .map(|style| {
            let idx: Vec<usize> = (0..presets.len())
                .filter(|&i| presets[i].category == style)
                .collect();
            let nb = freqs.len();
            let mut curve: Vec<(f32, f32)> = (0..nb)
                .map(|b| {
                    let mean = idx.iter().map(|&i| deltas[i][b]).sum::<f32>() / idx.len() as f32;
                    (freqs[b], base_db(freqs[b]) + mean)
                })
                .collect();
            renormalise(&mut curve);
            let tolerance = (0..nb)
                .map(|b| {
                    let (lo, hi) = idx.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &i| {
                        (lo.min(deltas[i][b]), hi.max(deltas[i][b]))
                    });
                    let edge = if freqs[b] < 40.0 || freqs[b] > 12500.0 {
                        1.5
                    } else {
                        0.0
                    };
                    0.5 * (hi - lo) + MARGIN_DB + edge
                })
                .collect();
            StyleTarget {
                style,
                curve,
                tolerance,
                presets: idx.iter().map(|&i| presets[i].name.clone()).collect(),
            }
        })
        .collect()
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8)
}

/// The preset categories in preset order.
fn style_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut v: Vec<String> = Vec::new();
        for p in crate::presets::factory() {
            if !v.contains(&p.category) {
                v.push(p.category);
            }
        }
        v
    })
}

/// The style targets, one per preset category in preset order, computed
/// once (all 49 presets, on up to 8 threads) and cached.
pub fn style_targets() -> &'static [StyleTarget] {
    static CACHE: OnceLock<Vec<StyleTarget>> = OnceLock::new();
    CACHE.get_or_init(|| compute_targets(threads()))
}

/// The target of a style (case-insensitive). Only Init and that style's
/// presets are rendered (a tenth of the work of `style_targets`), once
/// per style; the result equals the style's entry in `style_targets`.
pub fn target_for(style: &str) -> Option<&'static StyleTarget> {
    static CELLS: OnceLock<Vec<OnceLock<StyleTarget>>> = OnceLock::new();
    let names = style_names();
    let i = names
        .iter()
        .position(|n| n.eq_ignore_ascii_case(style.trim()))?;
    let cells = CELLS.get_or_init(|| names.iter().map(|_| OnceLock::new()).collect());
    let name = &names[i];
    Some(cells[i].get_or_init(|| {
        targets_with(threads(), SR, STIM_SECS, SKIP_SECS, Some(name))
            .pop()
            .expect("a style has presets")
    }))
}

/// The style (category) of a factory preset, by name (case-insensitive).
pub fn style_of_preset(name: &str) -> Option<String> {
    crate::presets::factory()
        .into_iter()
        .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
        .map(|p| p.category)
}

/// One band of a comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct BandDeviation {
    pub freq: f32,
    pub master_db: f32,
    pub target_db: f32,
    /// Master minus target (dB).
    pub deviation_db: f32,
    pub tolerance_db: f32,
    pub outside: bool,
    /// Master minus reference (dB), when a reference was given.
    pub reference_db: Option<f32>,
}

/// A master's tonal balance against a style target.
#[derive(Clone, Debug, PartialEq)]
pub struct TonalReport {
    pub style: String,
    pub bands: Vec<BandDeviation>,
    /// Mean deviation from the target over the low, mid and high ranges.
    pub low_db: f32,
    pub mid_db: f32,
    pub high_db: f32,
    /// The slope of the deviation (dB/octave, 30 Hz to 16 kHz, least
    /// squares): positive is brighter than the target, negative darker.
    pub tilt_db_per_octave: f32,
    /// Low, mid and high deviation from the reference, when one was given.
    pub reference: Option<[f32; 3]>,
    /// Plain sentences, such as "lows 2.1 dB above the Doom target".
    pub summary: Vec<String>,
}

fn mean_in(v: &[(f32, f32)], range: (f32, f32)) -> f32 {
    let s: Vec<f32> = v
        .iter()
        .filter(|(f, _)| *f >= range.0 && *f < range.1)
        .map(|p| p.1)
        .collect();
    if s.is_empty() {
        0.0
    } else {
        s.iter().sum::<f32>() / s.len() as f32
    }
}

fn words(region: &str, d: f32, what: &str) -> String {
    if d.abs() < ON_TARGET_DB {
        format!("{region} on {what} ({d:+.1} dB)")
    } else if d > 0.0 {
        format!("{region} {:.1} dB above {what}", d)
    } else {
        format!("{region} {:.1} dB below {what}", -d)
    }
}

/// Compare a master's long-term spectrum (from `long_term_spectrum`) with
/// a style target and, optionally, with a reference track's spectrum.
/// Bands are matched by frequency; bands missing on either side are left
/// out.
pub fn compare(
    master: &[(f32, f32)],
    target: &StyleTarget,
    reference: Option<&[(f32, f32)]>,
) -> TonalReport {
    let find = |v: &[(f32, f32)], f: f32| -> Option<f32> {
        v.iter().find(|p| (p.0 - f).abs() <= 0.01 * f).map(|p| p.1)
    };
    let mut bands = Vec::new();
    for (i, (f, t)) in target.curve.iter().enumerate() {
        let Some(m) = find(master, *f) else { continue };
        if m <= FLOOR {
            continue;
        }
        let dev = m - t;
        let tol = target.tolerance.get(i).copied().unwrap_or(MARGIN_DB);
        bands.push(BandDeviation {
            freq: *f,
            master_db: m,
            target_db: *t,
            deviation_db: dev,
            tolerance_db: tol,
            outside: dev.abs() > tol,
            reference_db: reference.and_then(|r| find(r, *f)).map(|r| m - r),
        });
    }
    let devs: Vec<(f32, f32)> = bands.iter().map(|b| (b.freq, b.deviation_db)).collect();
    let (low_db, mid_db, high_db) = (
        mean_in(&devs, LOW_RANGE),
        mean_in(&devs, MID_RANGE),
        mean_in(&devs, HIGH_RANGE),
    );
    let pts: Vec<(f64, f64)> = devs
        .iter()
        .filter(|(f, _)| *f >= LOW_RANGE.0 && *f < HIGH_RANGE.1)
        .map(|(f, d)| ((*f as f64).log2(), *d as f64))
        .collect();
    let tilt = if pts.len() >= 2 {
        let n = pts.len() as f64;
        let mx = pts.iter().map(|p| p.0).sum::<f64>() / n;
        let my = pts.iter().map(|p| p.1).sum::<f64>() / n;
        let sxx: f64 = pts.iter().map(|p| (p.0 - mx).powi(2)).sum();
        let sxy: f64 = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
        if sxx > 0.0 {
            (sxy / sxx) as f32
        } else {
            0.0
        }
    } else {
        0.0
    };
    let what = format!("the {} target", target.style);
    let mut summary = vec![
        words("lows", low_db, &what),
        words("mids", mid_db, &what),
        words("highs", high_db, &what),
    ];
    let reference = reference.map(|_| {
        let r: Vec<(f32, f32)> = bands
            .iter()
            .filter_map(|b| b.reference_db.map(|d| (b.freq, d)))
            .collect();
        [
            mean_in(&r, LOW_RANGE),
            mean_in(&r, MID_RANGE),
            mean_in(&r, HIGH_RANGE),
        ]
    });
    if let Some(r) = reference {
        summary.push(words("lows", r[0], "the reference"));
        summary.push(words("mids", r[1], "the reference"));
        summary.push(words("highs", r[2], "the reference"));
    }
    let outside = bands.iter().filter(|b| b.outside).count();
    if outside > 0 {
        summary.push(format!(
            "{outside} of {} bands outside the tolerance",
            bands.len()
        ));
    }
    TonalReport {
        style: target.style.clone(),
        bands,
        low_db,
        mid_db,
        high_db,
        tilt_db_per_octave: tilt,
        reference,
        summary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::PinkNoise;

    fn thread_cpu_secs() -> f64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: a valid out pointer for clock_gettime.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    }

    fn mean_range(c: &[(f32, f32)], lo: f32, hi: f32) -> f32 {
        mean_in(c, (lo, hi))
    }

    /// Pink noise, or darker (a one-pole low-pass at 800 Hz: -6
    /// dB/octave above it), or brighter (a one-pole high-pass at 2 kHz
    /// added: +6 dB/octave up to it).
    fn tilted(kind: i32) -> (Vec<f32>, Vec<f32>) {
        let n = 48000 * 8;
        let mut p = PinkNoise::new(99, -20.0);
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        p.process(&mut l, &mut r);
        let coef = |fc: f32| (-std::f32::consts::TAU * fc / 48000.0).exp();
        for x in [&mut l, &mut r] {
            let mut y = 0.0f32;
            for v in x.iter_mut() {
                if kind < 0 {
                    let a = coef(800.0);
                    y = a * y + (1.0 - a) * *v;
                    *v = y;
                } else if kind > 0 {
                    let a = coef(2000.0);
                    y = a * y + (1.0 - a) * *v;
                    *v = 0.5 * *v + (*v - y);
                }
            }
        }
        (l, r)
    }

    #[test]
    fn tonal_spectrum_is_normalised_and_level_independent() {
        let (l, r) = crate::presets::test_mix(48000.0, 4.0);
        let a = long_term_spectrum(&l, &r, 48000);
        let (l2, r2): (Vec<f32>, Vec<f32>) =
            l.iter().zip(&r).map(|(x, y)| (x * 0.1, y * 0.1)).unzip();
        let b = long_term_spectrum(&l2, &r2, 48000);
        assert_eq!(a.len(), 31);
        for (x, y) in a.iter().zip(&b) {
            assert!((x.1 - y.1).abs() < 0.01, "{x:?} {y:?}");
        }
        let mut c = a.clone();
        renormalise(&mut c);
        for (x, y) in a.iter().zip(&c) {
            assert!((x.1 - y.1).abs() < 0.01);
        }
        // Pink noise is flat in 1/3 octave bands.
        let mut p = PinkNoise::new(5, -20.0);
        let (mut l, mut r) = (vec![0.0f32; 480000], vec![0.0f32; 480000]);
        p.process(&mut l, &mut r);
        let s = long_term_spectrum(&l, &r, 48000);
        for (f, d) in &s {
            if (50.0..=16000.0).contains(f) {
                assert!(d.abs() < 1.2, "{f}: {d}");
            }
        }
        assert!(long_term_spectrum(&[], &[], 48000).is_empty());
        let z = vec![0.0f32; 48000];
        assert!(long_term_spectrum(&z, &z, 48000)
            .iter()
            .all(|p| p.1 == -100.0));
    }

    #[test]
    fn tonal_dark_and_bright_read_opposite_tilts() {
        let t = target_for("Doom").expect("doom target");
        let (dl, dr) = tilted(-1);
        let (bl, br) = tilted(1);
        let dark = compare(&long_term_spectrum(&dl, &dr, 48000), t, None);
        let bright = compare(&long_term_spectrum(&bl, &br, 48000), t, None);
        // Pink noise is itself brighter than a master; the tilts are
        // read relative to each other and must have opposite sides of the
        // pink reading.
        let (pl, pr) = tilted(0);
        let pink = compare(&long_term_spectrum(&pl, &pr, 48000), t, None);
        assert!(
            dark.tilt_db_per_octave < pink.tilt_db_per_octave - 1.0
                && bright.tilt_db_per_octave > pink.tilt_db_per_octave + 1.0,
            "dark {} pink {} bright {}",
            dark.tilt_db_per_octave,
            pink.tilt_db_per_octave,
            bright.tilt_db_per_octave
        );
        assert!(dark.low_db > bright.low_db && dark.high_db < bright.high_db);
        // And against the target itself: a darker than target signal reads
        // a negative tilt, a brighter one positive.
        assert!(dark.tilt_db_per_octave < 0.0, "{}", dark.tilt_db_per_octave);
        assert!(bright.tilt_db_per_octave > 0.0);
        assert!(
            bright.summary[2].contains("above the Doom target"),
            "{:?}",
            bright.summary
        );
        eprintln!("dark {:?}\nbright {:?}", dark.summary, bright.summary);
    }

    #[test]
    fn tonal_compare_words_and_reference() {
        let t = StyleTarget {
            style: "Doom".into(),
            curve: (0..31).map(|i| (THIRD_OCTAVES[i], 0.0)).collect(),
            tolerance: vec![1.0; 31],
            presets: vec![],
        };
        let m: Vec<(f32, f32)> = THIRD_OCTAVES
            .iter()
            .map(|f| (*f, if *f < 250.0 { 2.1 } else { 0.0 }))
            .collect();
        let rep = compare(&m, &t, Some(&t.curve));
        assert!((rep.low_db - 2.1).abs() < 1e-4);
        assert_eq!(rep.summary[0], "lows 2.1 dB above the Doom target");
        assert_eq!(rep.summary[1], "mids on the Doom target (+0.0 dB)");
        assert_eq!(rep.summary[3], "lows 2.1 dB above the reference");
        assert!(rep
            .bands
            .iter()
            .filter(|b| b.outside)
            .all(|b| b.freq < 250.0));
        assert!(rep
            .summary
            .last()
            .unwrap()
            .contains("outside the tolerance"));
    }

    #[test]
    fn tonal_targets_cover_every_style_and_differ_sensibly() {
        let ts = style_targets();
        let mut cats: Vec<String> = Vec::new();
        for p in crate::presets::factory() {
            if !cats.contains(&p.category) {
                cats.push(p.category.clone());
            }
        }
        assert_eq!(ts.len(), cats.len());
        for (t, c) in ts.iter().zip(&cats) {
            assert_eq!(&t.style, c);
            assert_eq!(t.curve.len(), 31);
            assert_eq!(t.tolerance.len(), 31);
            assert!(t.curve.iter().all(|p| p.1.is_finite() && p.1 > -60.0));
            assert!(t.tolerance.iter().all(|v| *v >= MARGIN_DB && *v < 20.0));
        }
        let hi = |s: &str| mean_range(&target_for(s).unwrap().curve, 4000.0, 16500.0);
        let lo = |s: &str| mean_range(&target_for(s).unwrap().curve, 30.0, 250.0);
        for t in ts {
            eprintln!(
                "{:22} lows {:+5.1} highs {:+5.1} tol {:.1}..{:.1}",
                t.style,
                lo(&t.style),
                hi(&t.style),
                t.tolerance.iter().fold(f32::MAX, |a, b| a.min(*b)),
                t.tolerance.iter().fold(0.0f32, |a, b| a.max(*b))
            );
        }
        // What the presets say (measured 2026-12-01): the Dark Ambient
        // target is NOT darker than Black Metal's. Its highs (4 to 16 kHz)
        // read -9.1 dB against -10.7 for Black Metal: Abyssal Space and
        // Cold Cavern Drift add Air (+10, +25) without a de-esser, while
        // the black metal presets run the de-esser at 30 to 40 and Raw
        // Black Metal adds a ferric cassette, which take more top off a
        // hissy mix than their Air adds. Black metal is the leanest in the
        // lows (Weight -30 and -15), and Vintage (tape and cassette) is
        // darker on top than the neutral Start presets.
        assert!(hi("Dark Ambient") > hi("Black Metal"));
        for other in ["Death Metal", "Doom", "Funeral Doom", "Sludge and Stoner"] {
            assert!(lo("Black Metal") < lo(other) - 0.3, "{other}");
        }
        assert!(hi("Vintage") < hi("Start") - 0.5);
        // The targets are not all the same.
        let spread = ts.iter().map(|t| hi(&t.style)).fold(f32::MIN, f32::max)
            - ts.iter().map(|t| hi(&t.style)).fold(f32::MAX, f32::min);
        assert!(spread > 1.0, "highs spread {spread}");
        assert_eq!(style_of_preset("doom weight").as_deref(), Some("Doom"));
        assert_eq!(style_of_preset("Init").as_deref(), Some("Start"));
        assert_eq!(style_of_preset("No Such Preset"), None);
    }

    #[test]
    fn tonal_targets_are_deterministic_and_fast() {
        // One style, as the app asks for it.
        let t0 = thread_cpu_secs();
        let doom = targets_with(1, SR, STIM_SECS, SKIP_SECS, Some("Doom"));
        let one = thread_cpu_secs() - t0;
        // All of them.
        let t1 = thread_cpu_secs();
        let a = compute_targets(1);
        let all = thread_cpu_secs() - t1;
        eprintln!("style targets, thread CPU: one style {one:.3} s, all {all:.3} s");
        let b = compute_targets(3);
        assert_eq!(a, b);
        assert_eq!(&a[..], style_targets());
        let i = a.iter().position(|t| t.style == "Doom").unwrap();
        assert_eq!(doom[0], a[i]);
        assert_eq!(target_for("doom"), Some(&a[i]));
        assert_eq!(target_for("No Such Style"), None);
        if !cfg!(debug_assertions) {
            assert!(one < 0.5, "{one} s");
            // Shared cores slow even thread CPU time; generous here.
            assert!(all < 4.0, "{all} s");
        }
    }
}

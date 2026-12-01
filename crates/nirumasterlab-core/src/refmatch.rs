//! Matching a reference: the tonal balance (a smooth, limited EQ curve in
//! the chain's tone EQ, `blocks::MATCH_BANDS`) and the loudness of a
//! reference track or of a previous album.
//!
//! ## The curve
//!
//! Both long-term spectra are normalised to 500 Hz to 2 kHz
//! (`tonal::long_term_spectrum`), so their difference is "more or less
//! low end, more or less top than the reference" with the level taken
//! out. The master's spectrum already carries the match in use, so that
//! match's own response is added back first: matching again never
//! stacks. The difference is then:
//!
//! * smoothed over five 1/3 octave bands (weights 1 2 3 2 1): a match
//!   follows the balance, never single notes or resonances of either
//!   recording;
//! * only taken from 31.5 Hz to 16 kHz (below and above it the
//!   arrangement and the recording decide, not the master);
//! * centred on the 500 Hz to 2 kHz region (the loudness step handles
//!   level) and limited to +-`LIMIT_DB`.
//!
//! A low shelf, seven bells an octave apart and a high shelf are fitted
//! to it (`fit`): their dB responses add, so each band's gain is moved by
//! the error at its centre until the curve settles (a Jacobi iteration
//! on a diagonally dominant system; 40 steps reach about 0.1 dB). The
//! amount (0 to 100 %) scales the gains.
//!
//! ## Loudness
//!
//! The target moves from the album's own toward the reference's
//! integrated loudness by the same amount. Listening stays level matched:
//! the reference always plays at the master's loudness.
use crate::analysis::THIRD_OCTAVES;
use crate::blocks::{match_design, MATCH_BANDS};

/// The largest boost or cut of the curve (dB).
pub const LIMIT_DB: f32 = 4.0;
/// The range the curve is taken from (Hz).
pub const RANGE_HZ: (f32, f32) = (31.5, 16000.0);
/// The rate the fit evaluates the sections at (the shape is the same at
/// every rate below the high shelf).
const FIT_SR: f32 = 48000.0;

/// The dB response of match gains at `f`.
pub fn response_db(gains: &[f32; MATCH_BANDS], f: f32) -> f32 {
    let c = match_design(gains, FIT_SR);
    let mut m = 1.0f64;
    for s in c.iter() {
        m *= s.mag2(FIT_SR, f);
    }
    (10.0 * m.max(1e-30).log10()) as f32
}

fn find(v: &[(f32, f32)], f: f32) -> Option<f32> {
    v.iter()
        .find(|p| (p.0 - f).abs() <= 0.01 * f)
        .map(|p| p.1)
        .filter(|d| *d > -90.0)
}

/// The curve to match (1/3 octave centre, dB): reference minus master
/// plus the match in use, smoothed, centred and limited.
pub fn target_curve(
    master: &[(f32, f32)],
    reference: &[(f32, f32)],
    current: &[f32; MATCH_BANDS],
) -> Vec<(f32, f32)> {
    let raw: Vec<(f32, Option<f32>)> = THIRD_OCTAVES
        .iter()
        .map(|&f| {
            let d = match (find(master, f), find(reference, f)) {
                (Some(m), Some(r)) if f >= RANGE_HZ.0 * 0.99 && f <= RANGE_HZ.1 * 1.01 => {
                    Some(r - m + response_db(current, f))
                }
                _ => None,
            };
            (f, d)
        })
        .collect();
    let w = [1.0f32, 2.0, 3.0, 2.0, 1.0];
    let mut out: Vec<(f32, f32)> = Vec::new();
    for i in 0..raw.len() {
        if raw[i].1.is_none() {
            continue;
        }
        let (mut s, mut ws) = (0.0f32, 0.0f32);
        for (k, wk) in w.iter().enumerate() {
            let j = i as isize + k as isize - 2;
            if j < 0 || j >= raw.len() as isize {
                continue;
            }
            if let Some(d) = raw[j as usize].1 {
                s += wk * d;
                ws += wk;
            }
        }
        out.push((raw[i].0, s / ws));
    }
    let mids: Vec<f32> = out
        .iter()
        .filter(|(f, _)| *f >= 500.0 && *f <= 2000.0)
        .map(|p| p.1)
        .collect();
    let centre = if mids.is_empty() {
        0.0
    } else {
        mids.iter().sum::<f32>() / mids.len() as f32
    };
    for p in out.iter_mut() {
        p.1 = (p.1 - centre).clamp(-LIMIT_DB, LIMIT_DB);
    }
    out
}

/// The curve's value at `f` (linear in log frequency between points,
/// flat beyond the ends; 0 for an empty curve).
fn curve_at(c: &[(f32, f32)], f: f32) -> f32 {
    if c.is_empty() {
        return 0.0;
    }
    if f <= c[0].0 {
        return c[0].1;
    }
    for w in c.windows(2) {
        if f <= w[1].0 {
            let t = (f / w[0].0).ln() / (w[1].0 / w[0].0).ln();
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    c[c.len() - 1].1
}

/// The points each band is judged at: its centre (the shelves a little
/// inside their plateau).
const FIT_AT: [f32; MATCH_BANDS] = [
    45.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 14000.0,
];

/// Band gains whose response follows `target` (a `target_curve`).
pub fn fit(target: &[(f32, f32)]) -> [f32; MATCH_BANDS] {
    let want: [f32; MATCH_BANDS] = std::array::from_fn(|k| curve_at(target, FIT_AT[k]));
    let mut g = [0.0f32; MATCH_BANDS];
    if target.is_empty() {
        return g;
    }
    for _ in 0..40 {
        let mut moved = 0.0f32;
        let got: [f32; MATCH_BANDS] = std::array::from_fn(|k| response_db(&g, FIT_AT[k]));
        for k in 0..MATCH_BANDS {
            let d = 0.8 * (want[k] - got[k]);
            g[k] = (g[k] + d).clamp(-LIMIT_DB - 2.0, LIMIT_DB + 2.0);
            moved = moved.max(d.abs());
        }
        if moved < 0.01 {
            break;
        }
    }
    for v in g.iter_mut() {
        *v = (*v * 100.0).round() / 100.0;
    }
    g
}

/// The match gains for a master and a reference (both normalised long-
/// term spectra) with the match in use (`current`, at full amount).
pub fn match_gains(
    master: &[(f32, f32)],
    reference: &[(f32, f32)],
    current: &[f32; MATCH_BANDS],
) -> [f32; MATCH_BANDS] {
    fit(&target_curve(master, reference, current))
}

/// Gains at an amount (0 to 1).
pub fn scaled(gains: &[f32], amount: f32) -> [f32; MATCH_BANDS] {
    let a = amount.clamp(0.0, 1.0);
    std::array::from_fn(|k| gains.get(k).copied().unwrap_or(0.0) * a)
}

/// The loudness target after matching: from `current` toward the
/// reference by `amount`, within the Loudness parameter's range.
pub fn loudness_target(current: f32, reference: f32, amount: f32) -> f32 {
    if !reference.is_finite() || reference < -60.0 {
        return current;
    }
    let t = current + (reference - current) * amount.clamp(0.0, 1.0);
    ((t * 10.0).round() / 10.0).clamp(-24.0, -6.0)
}

/// One file of a reference: its normalised spectrum, seconds and LUFS.
pub type Part = (Vec<(f32, f32)>, f64, f32);

/// Several files as one reference ("my previous album"): the power mean
/// of their normalised spectra weighted by length, renormalised, and the
/// energy mean of their integrated loudness. `parts`: (spectrum, seconds,
/// integrated LUFS).
pub fn combine(parts: &[Part]) -> (Vec<(f32, f32)>, f32) {
    let total: f64 = parts.iter().map(|p| p.1.max(0.0)).sum();
    if parts.is_empty() || total <= 0.0 {
        return (Vec::new(), f32::NEG_INFINITY);
    }
    let mut spec: Vec<(f32, f32)> = Vec::new();
    for &f in THIRD_OCTAVES.iter() {
        let mut acc = 0.0f64;
        let mut w = 0.0f64;
        for (s, secs, _) in parts {
            if let Some(d) = find(s, f) {
                acc += secs * 10f64.powf(d as f64 / 10.0);
                w += secs;
            }
        }
        if w > 0.0 {
            spec.push((f, (10.0 * (acc / w).log10()) as f32));
        }
    }
    // Renormalise to the 500 Hz to 2 kHz region.
    let mids: Vec<f64> = spec
        .iter()
        .filter(|(f, _)| *f >= 500.0 && *f <= 2000.0)
        .map(|p| 10f64.powf(p.1 as f64 / 10.0))
        .collect();
    if !mids.is_empty() {
        let m = (10.0 * (mids.iter().sum::<f64>() / mids.len() as f64).log10()) as f32;
        for p in spec.iter_mut() {
            p.1 -= m;
        }
    }
    let mut e = 0.0f64;
    let mut w = 0.0f64;
    for (_, secs, lufs) in parts {
        if lufs.is_finite() && *lufs > -70.0 {
            e += secs * 10f64.powf(*lufs as f64 / 10.0);
            w += secs;
        }
    }
    let lufs = if w > 0.0 {
        (10.0 * (e / w).log10()) as f32
    } else {
        f32::NEG_INFINITY
    };
    (spec, lufs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A normalised curve from a function of frequency.
    fn curve(f: impl Fn(f32) -> f32) -> Vec<(f32, f32)> {
        THIRD_OCTAVES.iter().map(|&x| (x, f(x))).collect()
    }

    fn octaves(f: f32) -> f32 {
        (f / 1000.0).log2()
    }

    #[test]
    fn a_tilt_is_matched_smoothly_and_within_limits() {
        // The reference is 1 dB per octave brighter than the master.
        let master = curve(|f| -2.0 * octaves(f));
        let reference = curve(|f| -2.0 * octaves(f) + octaves(f));
        let t = target_curve(&master, &reference, &[0.0; MATCH_BANDS]);
        let g = fit(&t);
        for f in [125.0f32, 250.0, 1000.0, 2000.0, 4000.0, 8000.0] {
            let want = octaves(f).clamp(-LIMIT_DB, LIMIT_DB);
            let got = response_db(&g, f);
            assert!((got - want).abs() < 0.7, "{f}: {got} vs {want}");
        }
        for v in g {
            assert!(v.abs() <= LIMIT_DB + 2.0);
        }
        // Nothing to match: flat.
        let g0 = match_gains(&master, &master, &[0.0; MATCH_BANDS]);
        assert!(g0.iter().all(|v| v.abs() < 0.05), "{g0:?}");
    }

    #[test]
    fn big_differences_are_limited_and_resonances_smoothed() {
        let master = curve(|_| 0.0);
        // 12 dB more lows and one sharp spike at 2.5 kHz.
        let reference = curve(|f| {
            if f < 200.0 {
                12.0
            } else if (f - 2500.0).abs() < 1.0 {
                9.0
            } else {
                0.0
            }
        });
        let t = target_curve(&master, &reference, &[0.0; MATCH_BANDS]);
        assert!(t.iter().all(|p| p.1.abs() <= LIMIT_DB + 1e-4));
        let at = |f: f32| t.iter().find(|p| p.0 == f).unwrap().1;
        assert!(at(63.0) > 3.9);
        // The spike is spread over five bands: a third of it.
        assert!(at(2500.0) < 3.0, "{}", at(2500.0));
    }

    #[test]
    fn matching_again_does_not_stack() {
        let reference = curve(|f| if f < 150.0 { 3.0 } else { 0.0 });
        let master = curve(|_| 0.0);
        let g1 = match_gains(&master, &reference, &[0.0; MATCH_BANDS]);
        // The master measured with the match in use.
        let matched = curve(|f| response_db(&g1, f));
        let g2 = match_gains(&matched, &reference, &g1);
        for k in 0..MATCH_BANDS {
            assert!((g1[k] - g2[k]).abs() < 0.3, "{k}: {g1:?} {g2:?}");
        }
    }

    #[test]
    fn the_amount_scales_and_loudness_moves_toward_the_reference() {
        let g = [2.0f32; MATCH_BANDS];
        assert_eq!(scaled(&g, 0.5)[3], 1.0);
        assert_eq!(scaled(&g, 0.0), [0.0; MATCH_BANDS]);
        assert_eq!(scaled(&[], 1.0), [0.0; MATCH_BANDS]);
        assert_eq!(loudness_target(-14.0, -9.0, 1.0), -9.0);
        assert_eq!(loudness_target(-14.0, -9.0, 0.5), -11.5);
        assert_eq!(loudness_target(-14.0, -3.0, 1.0), -6.0);
        assert_eq!(loudness_target(-14.0, f32::NEG_INFINITY, 1.0), -14.0);
    }

    #[test]
    fn an_album_reference_is_a_weighted_mean() {
        let a = (curve(|_| 0.0), 100.0, -10.0);
        let b = (curve(|f| if f < 200.0 { 6.0 } else { 0.0 }), 100.0, -10.0);
        let (s, l) = combine(&[a, b]);
        assert!((l + 10.0).abs() < 0.01);
        let at = |f: f32| s.iter().find(|p| p.0 == f).unwrap().1;
        // The power mean of 0 and 6 dB.
        let want = (10.0 * ((1.0 + 10f64.powf(0.6)) / 2.0).log10()) as f32;
        assert!((at(100.0) - want).abs() < 0.05, "{}", at(100.0));
        assert!(at(1000.0).abs() < 0.05);
        assert_eq!(combine(&[]).0.len(), 0);
    }

    #[test]
    fn the_match_runs_in_the_chain_and_the_fir() {
        use crate::blocks::{tone_response_db, ToneEq, ToneSettings};
        let g = [3.0, 1.0, 0.0, -1.0, 0.0, 1.0, 2.0, 0.0, -2.0];
        let t = ToneSettings {
            match_db: g,
            ..Default::default()
        };
        for f in [60.0f32, 500.0, 4000.0] {
            let want = response_db(&g, f);
            let got = tone_response_db(&t, 48000.0, f);
            assert!((got - want).abs() < 0.01, "{f}");
        }
        // The real-time EQ follows it, and a flat match is a pure pass.
        let sr = 48000.0;
        let mut eq = ToneEq::new(sr);
        let flat = ToneSettings::default();
        eq.jump(&flat);
        let x: Vec<f64> = (0..4800)
            .map(|i| ((i * 7919) % 97) as f64 / 97.0 - 0.5)
            .collect();
        for &v in &x {
            let (a, b) = eq.tick(v, v);
            assert_eq!(a, v);
            assert_eq!(b, v);
        }
        eq.jump(&t);
        let f = 60.0f32;
        let n = 48000;
        let mut acc = (0.0f64, 0.0f64);
        for i in 0..n {
            let v = (std::f64::consts::TAU * f as f64 * i as f64 / sr as f64).sin();
            let (a, _) = eq.tick(v, v);
            if i > n / 2 {
                acc.0 += v * v;
                acc.1 += a * a;
            }
        }
        let got = 10.0 * (acc.1 / acc.0).log10();
        assert!((got as f32 - response_db(&g, f)).abs() < 0.1, "{got}");
    }
}

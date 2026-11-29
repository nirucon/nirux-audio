//! The editor's operations on the sample: each takes the audio and a
//! frame range (the selection, or the whole sample) and returns new audio.
//! Nothing is changed in place, so the previous audio stays as the undo
//! step and the original file is never touched.
use crate::audio::Audio;

/// Fade shapes.
pub const CURVES: [&str; 4] = ["Linear", "Slow", "Fast", "S-Curve"];

/// The gain of a fade in at `t` (0..1) for curve `c` (a fade out uses
/// `1 - t`). Slow starts gently (exponential feel), Fast rises quickly
/// (logarithmic feel), S-Curve is an equal-power-like smooth step.
pub fn fade_gain(c: usize, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match c {
        1 => t * t * t,
        2 => 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t),
        3 => {
            let s = t * t * (3.0 - 2.0 * t);
            (s * std::f32::consts::FRAC_PI_2).sin()
        }
        _ => t,
    }
}

fn clamp_range(a: &Audio, s: usize, e: usize) -> (usize, usize) {
    let n = a.len();
    let s = s.min(n);
    (s, e.clamp(s, n))
}

/// Frames `s..e` removed.
pub fn delete(a: &Audio, s: usize, e: usize) -> Audio {
    let (s, e) = clamp_range(a, s, e);
    Audio {
        rate: a.rate,
        ch: a
            .ch
            .iter()
            .map(|c| {
                let mut v = Vec::with_capacity(c.len() - (e - s));
                v.extend_from_slice(&c[..s]);
                v.extend_from_slice(&c[e..]);
                v
            })
            .collect(),
    }
}

/// Only frames `s..e` kept.
pub fn crop(a: &Audio, s: usize, e: usize) -> Audio {
    let (s, e) = clamp_range(a, s, e);
    a.slice(s, e)
}

/// `clip` with the channel count of `a` (mono copied to both sides,
/// stereo mixed down for a mono sample).
pub fn fit_channels(clip: &Audio, channels: usize) -> Vec<Vec<f32>> {
    match (clip.channels(), channels) {
        (1, 2) => vec![clip.ch[0].clone(), clip.ch[0].clone()],
        (2, 1) => vec![clip.mono()],
        _ => clip.ch.clone(),
    }
}

/// Frames `s..e` replaced by `new` (any length).
pub fn replace(a: &Audio, s: usize, e: usize, new: &Audio) -> Audio {
    let (s, e) = clamp_range(a, s, e);
    let stereo = a.stereo() || new.stereo();
    let base = if stereo { a.to_stereo() } else { a.clone() };
    let ins = fit_channels(new, base.channels());
    Audio {
        rate: a.rate,
        ch: base
            .ch
            .iter()
            .zip(ins)
            .map(|(c, n)| {
                let mut v = Vec::with_capacity(c.len() - (e - s) + n.len());
                v.extend_from_slice(&c[..s]);
                v.extend_from_slice(&n);
                v.extend_from_slice(&c[e..]);
                v
            })
            .collect(),
    }
}

/// Paste `clip` at frame `at`.
pub fn insert(a: &Audio, at: usize, clip: &Audio) -> Audio {
    replace(a, at, at, clip)
}

/// Mix `new` into `a` from frame `s` on: frames `s..e` are replaced by the
/// start of `new`, what follows in `new` (an effect's tail) is added to
/// the audio after `e`, and the sample grows when the tail reaches past
/// its end.
pub fn splice_tail(a: &Audio, s: usize, e: usize, new: &Audio) -> Audio {
    let (s, e) = clamp_range(a, s, e);
    let stereo = a.stereo() || new.stereo();
    let base = if stereo { a.to_stereo() } else { a.clone() };
    let ins = fit_channels(new, base.channels());
    let sel = e - s;
    Audio {
        rate: a.rate,
        ch: base
            .ch
            .iter()
            .zip(ins)
            .map(|(c, n)| {
                let end = (s + n.len()).max(c.len());
                let mut v = Vec::with_capacity(end);
                v.extend_from_slice(&c[..s]);
                v.extend_from_slice(&n[..sel.min(n.len())]);
                // A shorter result (should not happen for tail effects):
                // keep the rest of the selection as it was.
                if n.len() < sel {
                    v.extend_from_slice(&c[s + n.len()..e]);
                }
                for i in e..end {
                    let old = c.get(i).copied().unwrap_or(0.0);
                    let add = n.get(i - s).copied().unwrap_or(0.0);
                    v.push(old + add);
                }
                v
            })
            .collect(),
    }
}

/// Apply `f(frame_index_in_range, sample) -> sample` to frames `s..e`.
fn map_range(a: &Audio, s: usize, e: usize, f: impl Fn(usize, f32) -> f32) -> Audio {
    let (s, e) = clamp_range(a, s, e);
    let mut out = a.clone();
    for c in out.ch.iter_mut() {
        for (k, v) in c[s..e].iter_mut().enumerate() {
            *v = f(k, *v);
        }
    }
    out
}

/// Frames `s..e` silent.
pub fn silence(a: &Audio, s: usize, e: usize) -> Audio {
    map_range(a, s, e, |_, _| 0.0)
}

/// Gain in dB on frames `s..e`.
pub fn gain(a: &Audio, s: usize, e: usize, db: f32) -> Audio {
    let g = 10f32.powf(db / 20.0);
    map_range(a, s, e, |_, v| v * g)
}

/// The peak of frames `s..e`.
pub fn peak(a: &Audio, s: usize, e: usize) -> f32 {
    let (s, e) = clamp_range(a, s, e);
    a.ch.iter()
        .flat_map(|c| c[s..e].iter())
        .fold(0.0f32, |m, v| m.max(v.abs()))
}

/// Frames `s..e` brought to a peak of `target_db` dBFS (silence stays).
pub fn normalize_peak(a: &Audio, s: usize, e: usize, target_db: f32) -> Audio {
    let p = peak(a, s, e);
    if p < 1e-9 {
        return a.clone();
    }
    let g = 10f32.powf(target_db / 20.0) / p;
    map_range(a, s, e, |_, v| v * g)
}

/// The gain in dB that brings `lufs` to `target`, held back so the peak
/// stays at or below -0.1 dBFS. Returns (gain dB, whether it was held).
pub fn loudness_gain(lufs: f32, target: f32, peak: f32) -> (f32, bool) {
    if !lufs.is_finite() || peak < 1e-9 {
        return (0.0, false);
    }
    let want = target - lufs;
    let room = -0.1 - 20.0 * peak.log10();
    if want > room {
        (room, true)
    } else {
        (want, false)
    }
}

/// A fade in over frames `s..e`.
pub fn fade_in(a: &Audio, s: usize, e: usize, curve: usize) -> Audio {
    let n = e.saturating_sub(s).max(1) as f32;
    map_range(a, s, e, |k, v| v * fade_gain(curve, k as f32 / n))
}

/// A fade out over frames `s..e`.
pub fn fade_out(a: &Audio, s: usize, e: usize, curve: usize) -> Audio {
    let n = e.saturating_sub(s).max(1) as f32;
    map_range(a, s, e, |k, v| {
        v * fade_gain(curve, 1.0 - (k + 1) as f32 / n)
    })
}

/// Frames `s..e` backwards.
pub fn reverse(a: &Audio, s: usize, e: usize) -> Audio {
    let (s, e) = clamp_range(a, s, e);
    let mut out = a.clone();
    for c in out.ch.iter_mut() {
        c[s..e].reverse();
    }
    out
}

/// DC offset removed from frames `s..e`: the mean taken out, then a
/// second-order high-pass at 8 Hz run forward and backward (no phase
/// shift, no click at the ends of the range: the filter starts and ends
/// at the range's own level).
pub fn remove_dc(a: &Audio, s: usize, e: usize) -> Audio {
    let (s, e) = clamp_range(a, s, e);
    let mut out = a.clone();
    if e - s < 2 {
        return out;
    }
    let w = (std::f64::consts::TAU * 8.0 / a.rate.max(1.0) as f64).min(1.0);
    let k = (-w).exp();
    for c in out.ch.iter_mut() {
        let seg = &mut c[s..e];
        let mean = seg.iter().map(|v| *v as f64).sum::<f64>() / seg.len() as f64;
        let mut x: Vec<f64> = seg.iter().map(|v| *v as f64 - mean).collect();
        // A one-pole low-pass of the slow drift, forward then backward,
        // subtracted: a zero-phase high-pass.
        let mut lp = x[0];
        let mut drift = vec![0.0f64; x.len()];
        for (i, v) in x.iter().enumerate() {
            lp = k * lp + (1.0 - k) * v;
            drift[i] = lp;
        }
        let mut lp2 = drift[drift.len() - 1];
        for d in drift.iter_mut().rev() {
            lp2 = k * lp2 + (1.0 - k) * *d;
            *d = lp2;
        }
        for (v, d) in x.iter_mut().zip(&drift) {
            *v -= d;
        }
        for (o, v) in seg.iter_mut().zip(x) {
            *o = v as f32;
        }
    }
    out
}

/// The whole sample as mono (the mean of the channels).
pub fn to_mono(a: &Audio) -> Audio {
    Audio {
        rate: a.rate,
        ch: vec![a.mono()],
    }
}

/// The whole sample as stereo.
pub fn to_stereo(a: &Audio) -> Audio {
    a.to_stereo()
}

/// Left and right swapped.
pub fn swap_channels(a: &Audio) -> Audio {
    let mut out = a.clone();
    if out.ch.len() == 2 {
        out.ch.swap(0, 1);
    }
    out
}

/// The nearest zero crossing of the mono mix to `at` within `radius`
/// frames (a sign change, or else the quietest frame there).
pub fn zero_crossing(a: &Audio, at: usize, radius: usize) -> usize {
    let n = a.len();
    if n < 2 {
        return at.min(n);
    }
    let at = at.min(n - 1);
    let v = |i: usize| -> f32 {
        match a.ch.len() {
            1 => a.ch[0][i],
            _ => 0.5 * (a.ch[0][i] + a.ch[1][i]),
        }
    };
    for d in 0..=radius {
        for i in [at.saturating_sub(d), (at + d).min(n - 1)] {
            if i + 1 < n {
                let (x, y) = (v(i), v(i + 1));
                if x == 0.0 || (x < 0.0) != (y < 0.0) {
                    // The frame nearer to zero of the pair.
                    return if x.abs() <= y.abs() { i } else { i + 1 };
                }
            }
        }
    }
    let lo = at.saturating_sub(radius);
    let hi = (at + radius).min(n - 1);
    (lo..=hi)
        .min_by(|&i, &j| v(i).abs().total_cmp(&v(j).abs()))
        .unwrap_or(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(n: usize, stereo: bool) -> Audio {
        let l: Vec<f32> = (0..n).map(|i| i as f32).collect();
        let mut ch = vec![l.clone()];
        if stereo {
            ch.push(l.iter().map(|v| -v).collect());
        }
        Audio::new(48000.0, ch)
    }

    #[test]
    fn delete_crop_replace_insert() {
        let a = ramp(10, true);
        let d = delete(&a, 2, 5);
        assert_eq!(d.ch[0], vec![0.0, 1.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        assert_eq!(d.ch[1][2], -5.0);
        let c = crop(&a, 2, 5);
        assert_eq!(c.ch[0], vec![2.0, 3.0, 4.0]);
        let clip = Audio::new(48000.0, vec![vec![100.0, 101.0]]);
        let i = insert(&a, 3, &clip);
        assert_eq!(i.len(), 12);
        assert_eq!(&i.ch[0][2..6], &[2.0, 100.0, 101.0, 3.0]);
        // Mono into stereo: on both sides.
        assert_eq!(&i.ch[1][3..5], &[100.0, 101.0]);
        let r = replace(&a, 0, 10, &clip);
        assert_eq!(r.ch[0], vec![100.0, 101.0]);
        // Out of range is clamped, never a panic.
        assert_eq!(delete(&a, 8, 99).len(), 8);
        assert_eq!(crop(&a, 20, 30).len(), 0);
        // A stereo clip into a mono sample makes the sample stereo.
        let m = ramp(4, false);
        let st = insert(&m, 1, &ramp(2, true));
        assert_eq!(st.channels(), 2);
    }

    #[test]
    fn splice_adds_a_tail() {
        let a = Audio::new(48000.0, vec![vec![1.0; 6]]);
        let new = Audio::new(48000.0, vec![vec![5.0, 5.0, 2.0, 2.0, 2.0, 2.0]]);
        let s = splice_tail(&a, 1, 3, &new);
        assert_eq!(s.ch[0], vec![1.0, 5.0, 5.0, 3.0, 3.0, 3.0, 2.0]);
    }

    #[test]
    fn gain_peak_and_silence() {
        let a = Audio::new(48000.0, vec![vec![0.5, -0.25, 0.1, 0.2]]);
        let g = gain(&a, 0, 4, 6.0206);
        assert!((g.ch[0][0] - 1.0).abs() < 1e-4);
        let n = normalize_peak(&a, 0, 4, -6.0206);
        assert!((peak(&n, 0, 4) - 0.5).abs() < 1e-4);
        let n2 = normalize_peak(&a, 2, 4, 0.0);
        assert!((n2.ch[0][3] - 1.0).abs() < 1e-5);
        assert_eq!(n2.ch[0][0], 0.5);
        let s = silence(&a, 1, 3);
        assert_eq!(s.ch[0], vec![0.5, 0.0, 0.0, 0.2]);
        let z = Audio::new(48000.0, vec![vec![0.0; 4]]);
        assert_eq!(normalize_peak(&z, 0, 4, 0.0), z);
    }

    #[test]
    fn loudness_gain_holds_back_at_the_peak() {
        assert_eq!(loudness_gain(-20.0, -14.0, 0.1), (6.0, false));
        let (g, held) = loudness_gain(-20.0, -14.0, 0.9);
        assert!(held && (g - (-0.1 - 20.0 * 0.9f32.log10())).abs() < 1e-4);
        assert_eq!(loudness_gain(f32::NEG_INFINITY, -14.0, 0.0), (0.0, false));
    }

    #[test]
    fn fades_follow_their_curves() {
        for c in 0..CURVES.len() {
            assert_eq!(fade_gain(c, 0.0), 0.0);
            assert!((fade_gain(c, 1.0) - 1.0).abs() < 1e-6);
            let mut last = 0.0;
            for k in 1..=100 {
                let g = fade_gain(c, k as f32 / 100.0);
                assert!(g >= last - 1e-6, "curve {c} not rising");
                last = g;
            }
        }
        assert!(fade_gain(1, 0.5) < 0.5 && fade_gain(2, 0.5) > 0.5);
        let a = Audio::new(48000.0, vec![vec![1.0; 100]]);
        let fi = fade_in(&a, 0, 100, 0);
        assert_eq!(fi.ch[0][0], 0.0);
        assert!((fi.ch[0][50] - 0.5).abs() < 1e-6);
        let fo = fade_out(&a, 50, 100, 0);
        assert_eq!(fo.ch[0][49], 1.0);
        assert_eq!(fo.ch[0][99], 0.0);
    }

    #[test]
    fn reverse_mono_stereo_and_swap() {
        let a = ramp(5, true);
        let r = reverse(&a, 1, 4);
        assert_eq!(r.ch[0], vec![0.0, 3.0, 2.0, 1.0, 4.0]);
        let m = to_mono(&a);
        assert_eq!(m.channels(), 1);
        assert!(m.ch[0].iter().all(|v| *v == 0.0));
        let s = to_stereo(&ramp(3, false));
        assert_eq!(s.ch[0], s.ch[1]);
        let w = swap_channels(&a);
        assert_eq!(w.ch[0], a.ch[1]);
    }

    #[test]
    fn dc_is_removed_without_clicks() {
        let n = 48000;
        let l: Vec<f32> = (0..n)
            .map(|i| 0.3 + 0.5 * (i as f32 * 0.05).sin())
            .collect();
        let a = Audio::new(48000.0, vec![l]);
        let d = remove_dc(&a, 0, n);
        let mean: f32 = d.ch[0].iter().sum::<f32>() / n as f32;
        assert!(mean.abs() < 0.01, "mean {mean}");
        // The tone stays.
        let p = peak(&d, 1000, n - 1000);
        assert!((p - 0.5).abs() < 0.03, "peak {p}");
    }

    #[test]
    fn zero_crossings() {
        let l: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.02).sin()).collect();
        let a = Audio::new(48000.0, vec![l]);
        let z = zero_crossing(&a, 140, 100);
        let (x, y) = (a.ch[0][z], a.ch[0][z + 1]);
        assert!(x.abs() < 0.02 || (x < 0.0) != (y < 0.0), "{z}: {x} {y}");
        assert!((z as i64 - 157).abs() <= 1);
        // A constant: the quietest frame, no panic.
        let c = Audio::new(48000.0, vec![vec![0.5; 10]]);
        assert!(zero_crossing(&c, 3, 2) <= 5);
        assert_eq!(zero_crossing(&Audio::new(48000.0, vec![vec![]]), 5, 2), 0);
    }
}

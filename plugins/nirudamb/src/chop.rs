//! CHOP TO PULSE (0.23): find the hits in a loop, a recording or a file
//! and cut it into up to eight pads as a new kit.
//!
//! The detection works on frames of about 5 ms: the level of the signal's
//! first difference (it weighs the bright attack of a hit over a low
//! drone), and its rise against the two frames before in decibels. A hit
//! is a peak of that rise above a threshold set by Sensitivity (the mean
//! rise plus 3 to 0.5 standard deviations), louder than -46 dB under the
//! loudest frame and at least 60 ms after the last one. The strongest
//! `count - 1` hits are kept with the start of the sound; each slice runs
//! to the next, its silent tail cut, at most six seconds, with a 1 ms fade
//! in and an 8 ms fade out. Everything here runs on the editor's or a
//! worker thread, never on the audio thread.

/// The most slices (one per pad).
pub const MAX_SLICES: usize = 8;
/// The longest slice (seconds).
pub const MAX_SLICE_S: f32 = 6.0;
const MIN_GAP_S: f32 = 0.06;
const GATE_DB: f32 = -46.0;

/// A sound analysed for chopping.
#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub rate: f32,
    pub len: usize,
    pub hop: usize,
    /// Per frame: the level of the first difference (linear).
    pub env: Vec<f32>,
    /// Per frame: its rise in dB against the frames before (0 when it
    /// falls).
    pub odf: Vec<f32>,
}

/// Analyse `mono` (at `rate`).
pub fn analyse(mono: &[f32], rate: f32) -> Analysis {
    let rate = rate.max(1000.0);
    let hop = ((rate / 187.5).round() as usize).max(32);
    let frames = mono.len().div_ceil(hop);
    let mut env = Vec::with_capacity(frames);
    let mut prev = 0.0f32;
    for f in 0..frames {
        let a = f * hop;
        let b = (a + hop).min(mono.len());
        let mut e = 0.0f64;
        for &x in &mono[a..b] {
            let d = x - prev;
            prev = x;
            e += (d * d) as f64;
        }
        env.push(((e / (b - a).max(1) as f64).sqrt()) as f32);
    }
    let db = |x: f32| 20.0 * (x + 1e-5).log10();
    let odf = (0..frames)
        .map(|i| {
            let before = env[i.saturating_sub(2)..i]
                .iter()
                .fold(0.0f32, |m, v| m.max(*v));
            if i == 0 {
                0.0
            } else {
                (db(env[i]) - db(before)).max(0.0)
            }
        })
        .collect();
    Analysis {
        rate,
        len: mono.len(),
        hop,
        env,
        odf,
    }
}

/// The slice starts (samples): the start of the sound and the strongest
/// hits, at most `count`, in order. `sensitivity` 0..1 (more hits).
pub fn onsets(a: &Analysis, sensitivity: f32, count: usize) -> Vec<usize> {
    let count = count.clamp(1, MAX_SLICES);
    let n = a.odf.len();
    if n == 0 {
        return vec![0];
    }
    let top = a.env.iter().fold(0.0f32, |m, v| m.max(*v));
    let gate = top * 10f32.powf(GATE_DB / 20.0);
    let first = a.env.iter().position(|e| *e > gate).unwrap_or(0);
    let mean = a.odf.iter().sum::<f32>() / n as f32;
    let var = a.odf.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n as f32;
    let k = 3.0 - 2.5 * sensitivity.clamp(0.0, 1.0);
    let thr = (mean + k * var.sqrt()).max(3.0);
    let gap = ((MIN_GAP_S * a.rate) as usize / a.hop).max(1);
    // Peaks of the rise.
    let mut cands: Vec<(usize, f32)> = (1..n)
        .filter(|&i| {
            let o = a.odf[i];
            o > thr
                && a.env[i] > gate
                && (i.saturating_sub(3)..(i + 4).min(n)).all(|j| a.odf[j] <= o)
                && i > first + gap
        })
        .map(|i| (i, a.odf[i] * a.env[i].sqrt()))
        .collect();
    cands.sort_by(|x, y| y.1.total_cmp(&x.1));
    let mut chosen: Vec<usize> = vec![first];
    for (i, _) in cands {
        if chosen.len() >= count {
            break;
        }
        if chosen.iter().all(|&c| c.abs_diff(i) >= gap) {
            chosen.push(i);
        }
    }
    chosen.sort_unstable();
    // Each start a little before its frame (the attack may begin inside
    // the frame before).
    chosen
        .into_iter()
        .map(|f| {
            (f * a.hop)
                .saturating_sub(a.hop / 2)
                .min(a.len.saturating_sub(1))
        })
        .collect()
}

/// The slices (start, end) from `onsets`: each to the next start, its
/// silent tail cut (100 ms under the gate), at most `MAX_SLICE_S`.
pub fn slices(a: &Analysis, onsets: &[usize]) -> Vec<(usize, usize)> {
    let top = a.env.iter().fold(0.0f32, |m, v| m.max(*v));
    let gate = top * 10f32.powf(GATE_DB / 20.0);
    let max = (MAX_SLICE_S * a.rate) as usize;
    let quiet = ((0.1 * a.rate) as usize / a.hop).max(1);
    onsets
        .iter()
        .enumerate()
        .map(|(k, &s)| {
            let e = onsets.get(k + 1).copied().unwrap_or(a.len).min(s + max);
            // The tail: stop after `quiet` frames under the gate.
            let (fs, fe) = (s / a.hop, e.div_ceil(a.hop).min(a.env.len()));
            let mut run = 0;
            let mut end = e;
            for f in fs..fe {
                if a.env[f] < gate {
                    run += 1;
                    if run >= quiet {
                        end = ((f + 1) * a.hop).min(e);
                        break;
                    }
                } else {
                    run = 0;
                }
            }
            (s, end.max(s + 64).min(a.len))
        })
        .collect()
}

/// A slice of a sound (one or two channels) with its fades.
pub fn cut(ch: &[Vec<f32>], span: (usize, usize), rate: f32) -> Vec<Vec<f32>> {
    let fin = (0.001 * rate) as usize;
    let fout = (0.008 * rate) as usize;
    ch.iter()
        .map(|c| {
            let a = span.0.min(c.len());
            let b = span.1.min(c.len()).max(a);
            let mut v = c[a..b].to_vec();
            let m = v.len();
            for (i, x) in v.iter_mut().take(fin).enumerate() {
                *x *= i as f32 / fin as f32;
            }
            for k in 0..fout.min(m) {
                v[m - 1 - k] *= k as f32 / fout as f32;
            }
            v
        })
        .collect()
}

/// Mono of one or two channels.
pub fn mono(ch: &[Vec<f32>]) -> Vec<f32> {
    match ch {
        [] => Vec::new(),
        [l] => l.clone(),
        [l, r, ..] => l.iter().zip(r).map(|(a, b)| 0.5 * (a + b)).collect(),
    }
}

/// Write the slices as WAV files `<name> 1.wav` ... into `dir`; their
/// paths.
pub fn write_slices(
    ch: &[Vec<f32>],
    rate: f32,
    spans: &[(usize, usize)],
    dir: &std::path::Path,
    name: &str,
) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (k, s) in spans.iter().enumerate() {
        let c = cut(ch, *s, rate);
        let p = dir.join(format!("{name} {}.wav", k + 1));
        std::fs::write(&p, niruaudio::wav::write(rate as u32, 32, true, &c))
            .map_err(|e| e.to_string())?;
        out.push(p.to_string_lossy().to_string());
    }
    Ok(out)
}

//! Automatic sustain loops for packs without loop points.
//!
//! A pad recorded as attack, held part, then the natural tail gets a long
//! loop in its held part. The RMS envelope (smoothed over a second, so a
//! slow LFO does not count) shows where the sound starts falling for
//! good; the loop ends well before that and starts soon after the attack.
//! The points themselves are upward zero crossings whose surroundings
//! match best (`analyze::find_loop`, normalised cross-correlation), and
//! the seam is crossfaded with equal power over 100 to 500 ms. A file
//! that ends loud (cut while still sounding) is looped up to just before
//! its end.
//!
//! The result is kept per file in `~/.cache/nirux-audio/nirusample-loops`
//! (keyed by path, size and modification time), never in the pack.
use crate::analyze;
use crate::audio::Audio;
use std::path::{Path, PathBuf};

/// A loop found in a file, in seconds (rate independent).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub l0: f64,
    pub l1: f64,
    pub xf: f64,
    /// Where the sound starts falling for good (the file's end when it
    /// does not).
    pub decay: f64,
    /// The file ends loud (it was cut while sounding).
    pub end_loud: bool,
    /// How well the seam matches, 0..1.
    pub score: f32,
}

/// Envelope hop (s).
const HOP: f64 = 0.05;

fn db(x: f64) -> f64 {
    10.0 * x.max(1e-12).log10()
}

/// The smoothed RMS envelope in dB, one value per `HOP`.
fn envelope(m: &[f32], rate: f64) -> Vec<f64> {
    let hop = ((HOP * rate) as usize).max(1);
    let n = m.len() / hop;
    let pow: Vec<f64> = (0..n)
        .map(|k| {
            let s = &m[k * hop..(k * hop + hop).min(m.len())];
            s.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / s.len().max(1) as f64
        })
        .collect();
    // A second's moving average of the power.
    let w = (1.0 / HOP) as usize;
    let mut out = Vec::with_capacity(n);
    let mut pre = vec![0.0; n + 1];
    for (i, p) in pow.iter().enumerate() {
        pre[i + 1] = pre[i] + p;
    }
    for i in 0..n {
        let a = i.saturating_sub(w / 2);
        let b = (i + w / 2 + 1).min(n);
        out.push(db((pre[b] - pre[a]) / (b - a).max(1) as f64));
    }
    out
}

/// Find a sustain loop in mono audio at `rate` Hz.
pub fn find(m: &[f32], rate: f32) -> Option<Found> {
    let r = rate as f64;
    let len = m.len() as f64 / r;
    if len < 1.0 {
        return None;
    }
    let env = envelope(m, r);
    if env.is_empty() {
        return None;
    }
    let peak = env.iter().copied().fold(f64::MIN, f64::max);
    if peak < -90.0 {
        return None;
    }
    // The attack: until the envelope comes within 3 dB of its peak.
    let attack = env.iter().position(|&e| e >= peak - 3.0).unwrap_or(0) as f64 * HOP;
    // The last 50 ms against the peak: loud means it was cut.
    let tail = ((0.05 * r) as usize).min(m.len());
    let last = &m[m.len() - tail..];
    let last_db = db(last.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / tail.max(1) as f64);
    let end_loud = last_db > peak - 12.0;
    // Falling for good: from here on it never comes back within 2.5 dB
    // of the peak.
    let mut suffix = vec![f64::MIN; env.len() + 1];
    for i in (0..env.len()).rev() {
        suffix[i] = suffix[i + 1].max(env[i]);
    }
    let a_idx = (attack / HOP) as usize;
    let decay = if end_loud {
        len
    } else {
        (a_idx..env.len())
            .find(|&i| suffix[i] < peak - 2.5)
            .map(|i| i as f64 * HOP)
            .unwrap_or(len)
    };
    // The loop: from soon after the attack to well before the decay
    // (half a second, the envelope's own smoothing), at least 1.5 s
    // long where the file allows.
    let margin = if end_loud { 0.1 } else { 0.5 };
    let mut end = (decay - margin).min(len - 0.1);
    let mut start = (attack + 0.25).max(0.2);
    if end - start < 1.5 {
        end = (start + 1.5).min(len - 0.1);
        if end - start < 0.6 {
            start = (end - 0.6).max(0.1);
        }
    }
    if end - start < 0.4 {
        return None;
    }
    let s0 = (start * r) as usize;
    let e0 = (end * r) as usize;
    let min_len = ((e0 - s0) as f64 * 0.7) as usize;
    let a = Audio::new(rate, vec![m.to_vec()]);
    let (ls, le, score) = analyze::find_loop(&a, s0, e0, min_len)?;
    let l0 = ls as f64 / r;
    let l1 = le as f64 / r;
    let xf = (0.25 * (l1 - l0))
        .clamp(0.1, 0.5)
        .min(l0)
        .min(0.5 * (l1 - l0));
    Some(Found {
        l0,
        l1,
        xf,
        decay,
        end_loud,
        score,
    })
}

/// The cache folder.
pub fn cache_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_CACHE_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => niruaudio::preset::home()?.join(".cache"),
    };
    Some(base.join("nirux-audio").join("nirusample-loops"))
}

fn cache_key(path: &Path) -> Option<String> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // FNV-1a over path, size and time.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| {
        for x in b {
            h ^= *x as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(path.to_string_lossy().as_bytes());
    eat(&md.len().to_le_bytes());
    eat(&mtime.to_le_bytes());
    Some(format!("{h:016x}"))
}

/// What the cache says of `path`: Some(Some(loop)), Some(None) (looked,
/// none found) or None (not looked yet).
pub fn cached(path: &Path) -> Option<Option<Found>> {
    let f = cache_dir()?.join(cache_key(path)?);
    let t = std::fs::read_to_string(f).ok()?;
    let w: Vec<&str> = t.split_whitespace().collect();
    match w.as_slice() {
        ["v1", "none", ..] => Some(None),
        ["v1", l0, l1, xf, decay, loud, score, ..] => Some(Some(Found {
            l0: l0.parse().ok()?,
            l1: l1.parse().ok()?,
            xf: xf.parse().ok()?,
            decay: decay.parse().ok()?,
            end_loud: *loud == "1",
            score: score.parse().ok()?,
        })),
        _ => None,
    }
}

/// Keep what was found for `path` (best effort).
pub fn store(path: &Path, found: Option<Found>) {
    let (Some(dir), Some(key)) = (cache_dir(), cache_key(path)) else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let text = match found {
        None => "v1 none\n".to_string(),
        Some(f) => format!(
            "v1 {:.6} {:.6} {:.6} {:.3} {} {:.4}\n",
            f.l0,
            f.l1,
            f.xf,
            f.decay,
            if f.end_loud { 1 } else { 0 },
            f.score
        ),
    };
    let tmp = dir.join(format!("{key}.tmp{}", std::process::id()));
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(key));
    }
}

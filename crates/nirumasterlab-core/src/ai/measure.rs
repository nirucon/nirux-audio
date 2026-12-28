//! What AI ASSIST knows about a track's sound over time, as numbers: a
//! row every few seconds (short-term loudness and the level of four
//! bands against the whole), and the places that stand out (problem
//! spots). Measured here from the composed track; audio never leaves
//! the machine, only these numbers (and only after the user saw them).
use crate::analysis::butterworth4;
use crate::filters::{cascade, Section};

/// The bands a row has: low (40 to 125 Hz), mud (200 to 400 Hz), harsh
/// (2 to 5 kHz) and top (5 to 12 kHz).
pub const BANDS: [(&str, f32, f32); 4] = [
    ("low", 40.0, 125.0),
    ("mud", 200.0, 400.0),
    ("harsh", 2000.0, 5000.0),
    ("top", 5000.0, 12000.0),
];

/// One row: a span of the track.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Seconds from the track's start.
    pub at: f64,
    /// Loudness of the span (LUFS-like: K-weighting left out, the mean
    /// square of both channels; good for "where is it louder").
    pub level_db: f32,
    /// Each band's level against the span's whole level (dB).
    pub bands: [f32; 4],
}

/// A place that stands out from the rest of its track.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// "low", "mud", "harsh", "top" (a band louder than usual) or "loud"
    /// and "quiet" (the level).
    pub kind: String,
    pub from: f64,
    pub to: f64,
    /// How far above (or below) the track's usual (dB).
    pub by_db: f32,
}

/// A track's rows and spots.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub step: f64,
    pub rows: Vec<Row>,
    pub spots: Vec<Spot>,
}

/// The row length for a track of `seconds`: 2 s, longer for long tracks
/// so a track has at most about 150 rows.
pub fn step_for(seconds: f64) -> f64 {
    let mut s = 2.0;
    while seconds / s > 150.0 {
        s *= 2.0;
    }
    s
}

fn db(x: f64) -> f32 {
    if x <= 1e-20 {
        -200.0
    } else {
        (10.0 * x.log10()) as f32
    }
}

/// Measure a stereo track (the shorter channel counts).
pub fn profile(l: &[f32], r: &[f32], rate: u32) -> Profile {
    let n = l.len().min(r.len());
    let sr = rate.max(1) as f32;
    let seconds = n as f64 / sr as f64;
    let step = step_for(seconds);
    let hop = ((step * sr as f64) as usize).max(1);
    let mut filters: Vec<Vec<Section>> = BANDS
        .iter()
        .map(|(_, lo, hi)| {
            let mut v: Vec<Section> = butterworth4(sr, *lo, true).to_vec();
            v.extend(butterworth4(sr, hi.min(sr * 0.45), false));
            v
        })
        .collect();
    let mut rows = Vec::new();
    let mut start = 0;
    while start < n {
        let end = (start + hop).min(n);
        let mut whole = 0.0f64;
        let mut band = [0.0f64; 4];
        for i in start..end {
            let m = 0.5 * (l[i] as f64 + r[i] as f64);
            whole += 0.5 * (l[i] as f64 * l[i] as f64 + r[i] as f64 * r[i] as f64);
            for (k, f) in filters.iter_mut().enumerate() {
                let y = cascade(f, m);
                band[k] += y * y;
            }
        }
        let len = (end - start) as f64;
        // A short last span is left out (its level would mislead).
        if len >= hop as f64 * 0.5 || rows.is_empty() {
            let w = whole / len;
            let mut b = [0.0f32; 4];
            for k in 0..4 {
                b[k] = (db(band[k] / len) - db(w)).max(-90.0);
            }
            rows.push(Row {
                at: start as f64 / sr as f64,
                level_db: db(w).max(-120.0),
                bands: b,
            });
        }
        start = end;
    }
    let spots = spots(&rows, step);
    Profile { step, rows, spots }
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// The spans where a band is at least 3 dB above its track's median (in
/// rows that are not quiet), or the level 6 dB above or below; next rows
/// join. The strongest first, at most 12.
// TODO(mlab-spots): the problem spots of this release's spot finder go
// here when it is merged; these simple ones stay as the fallback.
pub fn spots(rows: &[Row], step: f64) -> Vec<Spot> {
    let loud: Vec<&Row> = rows.iter().filter(|r| r.level_db > -60.0).collect();
    if loud.len() < 3 {
        return Vec::new();
    }
    let level = median(loud.iter().map(|r| r.level_db).collect());
    let mut out: Vec<Spot> = Vec::new();
    let mut push = |kind: &str, flags: Vec<(f64, f32)>| {
        let mut cur: Option<Spot> = None;
        for (at, by) in flags {
            match cur.as_mut() {
                Some(c) if (at - c.to).abs() < 1e-6 => {
                    c.to = at + step;
                    if by.abs() > c.by_db.abs() {
                        c.by_db = by;
                    }
                }
                _ => {
                    if let Some(c) = cur.take() {
                        out.push(c);
                    }
                    cur = Some(Spot {
                        kind: kind.into(),
                        from: at,
                        to: at + step,
                        by_db: by,
                    });
                }
            }
        }
        if let Some(c) = cur {
            out.push(c);
        }
    };
    for (k, (name, _, _)) in BANDS.iter().enumerate() {
        let m = median(loud.iter().map(|r| r.bands[k]).collect());
        let flags = rows
            .iter()
            .filter(|r| r.level_db > level - 12.0 && r.bands[k] - m >= 3.0)
            .map(|r| (r.at, r.bands[k] - m))
            .collect();
        push(name, flags);
    }
    push(
        "loud",
        rows.iter()
            .filter(|r| r.level_db - level >= 6.0)
            .map(|r| (r.at, r.level_db - level))
            .collect(),
    );
    push(
        "quiet",
        rows.iter()
            .filter(|r| r.level_db > -60.0 && level - r.level_db >= 6.0)
            .map(|r| (r.at, r.level_db - level))
            .collect(),
    );
    out.sort_by(|a, b| b.by_db.abs().total_cmp(&a.by_db.abs()));
    out.truncate(12);
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A riff with a low boom from 20 s to 26 s (synthetic).
    fn song(rate: u32, secs: f64) -> (Vec<f32>, Vec<f32>) {
        let n = (rate as f64 * secs) as usize;
        let mut l = Vec::with_capacity(n);
        let mut seed = 1u32;
        for i in 0..n {
            let t = i as f64 / rate as f64;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 9) as f64 / (1u32 << 23) as f64 - 0.5;
            let mid = 0.2 * (2.0 * std::f64::consts::PI * 330.0 * t).sin() + 0.05 * noise;
            let boom = if (20.0..26.0).contains(&t) {
                0.5 * (2.0 * std::f64::consts::PI * 60.0 * t).sin()
            } else {
                0.08 * (2.0 * std::f64::consts::PI * 60.0 * t).sin()
            };
            l.push((mid + boom) as f32);
        }
        (l.clone(), l)
    }

    #[test]
    fn rows_and_a_boomy_spot() {
        let (l, r) = song(22050, 40.0);
        let p = profile(&l, &r, 22050);
        assert_eq!(p.step, 2.0);
        assert_eq!(p.rows.len(), 20);
        let s = p
            .spots
            .iter()
            .find(|s| s.kind == "low")
            .expect("a low spot");
        assert!(
            s.from >= 18.0 && s.from <= 20.0 && s.to >= 26.0 && s.to <= 28.0,
            "{s:?}"
        );
        assert!(s.by_db > 6.0);
        assert!(!p.spots.iter().any(|s| s.kind == "harsh"));
        assert_eq!(step_for(600.0), 4.0);
    }
}

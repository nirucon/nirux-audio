//! Hits played on pads, cleaned up: a double trigger (the same pad twice
//! within a few milliseconds, a bounce) keeps the harder hit, and the
//! hits move toward the grid by the quantize strength. The velocities
//! (the dynamics) stay as played.
use crate::model::Note;

/// The same key again within this is a double trigger (seconds).
pub const DOUBLE_S: f64 = 0.035;

/// What CLEAN UP PADS did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub doubles: usize,
    pub moved: usize,
}

/// `notes` (beats in the clip, `origin` the clip's start in the song)
/// cleaned: double hits removed, then each start moved by `strength`
/// (0..1) toward the nearest line of `grid` beats. `secs` is the tempo
/// map (beats in the song to seconds). Only the notes in `only` (indices;
/// empty: all) are touched.
pub fn clean(
    notes: &mut Vec<Note>,
    only: &[usize],
    origin: f64,
    grid: f64,
    strength: f32,
    secs: impl Fn(f64) -> f64,
) -> Cleaned {
    let mut r = Cleaned::default();
    let take = |i: usize| only.is_empty() || only.contains(&i);
    let mut idx: Vec<usize> = (0..notes.len()).filter(|&i| take(i)).collect();
    idx.sort_by(|&a, &b| {
        notes[a]
            .0
            .partial_cmp(&notes[b].0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut gone = vec![false; notes.len()];
    for (n, &i) in idx.iter().enumerate() {
        if gone[i] {
            continue;
        }
        for &j in &idx[n + 1..] {
            if gone[j] || notes[j].2 != notes[i].2 {
                continue;
            }
            let dt = secs(origin + notes[j].0) - secs(origin + notes[i].0);
            if dt > DOUBLE_S {
                break;
            }
            // The harder one stays (at the first one's time).
            if notes[j].3 > notes[i].3 {
                notes[i].3 = notes[j].3;
            }
            gone[j] = true;
            r.doubles += 1;
        }
    }
    let s = strength.clamp(0.0, 1.0) as f64;
    if grid > 0.0 && s > 0.0 {
        for &i in &idx {
            if gone[i] {
                continue;
            }
            let at = origin + notes[i].0;
            let q = (at / grid).round() * grid;
            let to = at + (q - at) * s;
            if (to - at).abs() > 1e-9 {
                notes[i].0 = (to - origin).max(0.0);
                r.moved += 1;
            }
        }
    }
    let mut k = 0;
    notes.retain(|_| {
        let keep = !gone[k];
        k += 1;
        keep
    });
    notes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    r
}

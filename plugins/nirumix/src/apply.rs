//! Turning a suggestion into this instance's own parameter changes, and
//! undoing them. A suggestion can only change NIRUMIX's parameters on the
//! track it concerns.
use crate::mix::{Action, Suggestion};
use crate::params::*;
use niruaudio::shared::{Gesture, Shared};

/// One parameter change, with the value before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub param: usize,
    pub old: f32,
    pub new: f32,
}

/// Which EQ band (0..4) takes a bell at `freq`: a band already working
/// near it, else a free band (its home range first), else the band doing
/// the least.
pub fn pick_band(v: &[f32], freq: f32) -> usize {
    let near = (0..4).find(|&b| {
        let (f, g, _) = eq_params(b);
        v[g].abs() > 0.05 && (v[f] / freq).log2().abs() < 0.4
    });
    if let Some(b) = near {
        return b;
    }
    let home = if freq < 160.0 {
        0
    } else if freq < 900.0 {
        1
    } else if freq < 4500.0 {
        2
    } else {
        3
    };
    let free = |b: usize| v[eq_params(b).1].abs() <= 0.05;
    if free(home) {
        return home;
    }
    let mut order: Vec<usize> = (0..4).collect();
    order.sort_by_key(|&b| (b as i32 - home as i32).abs());
    if let Some(b) = order.iter().copied().find(|&b| free(b)) {
        return b;
    }
    (0..4)
        .min_by(|&a, &b| v[eq_params(a).1].abs().total_cmp(&v[eq_params(b).1].abs()))
        .unwrap_or(home)
}

/// The changes a suggestion makes to values `v` (plain values).
pub fn plan(v: &[f32], s: &Suggestion) -> Result<Vec<(usize, f32)>, &'static str> {
    let finite = s.freq.is_finite() && s.gain_db.is_finite() && s.q.is_finite();
    if !finite {
        return Err("NOT A VALID SUGGESTION");
    }
    let freq = s.freq.clamp(20.0, 20000.0);
    let q = if s.q > 0.0 { s.q } else { 1.0 };
    let mut out = Vec::new();
    match s.action {
        Action::Info => return Err("NOTHING TO APPLY"),
        Action::Gain => out.push((TRIM, v[TRIM] + s.gain_db.clamp(-24.0, 24.0))),
        Action::Eq => {
            let b = match s.band {
                Some(n @ 1..=4) => n as usize - 1,
                _ => pick_band(v, freq),
            };
            let (fi, gi, qi) = eq_params(b);
            let gain = if v[gi].abs() > 0.05 && (v[fi] / freq).log2().abs() < 0.4 {
                v[gi] + s.gain_db
            } else {
                s.gain_db
            };
            out.push((fi, freq));
            out.push((gi, gain));
            out.push((qi, q));
            if b == 0 {
                out.push((EQ1_SHELF, 0.0));
            }
            if b == 3 {
                out.push((EQ4_SHELF, 0.0));
            }
        }
        Action::LowShelf => {
            let (fi, gi, qi) = eq_params(0);
            out.extend([
                (fi, freq),
                (gi, s.gain_db),
                (qi, q.min(2.0)),
                (EQ1_SHELF, 1.0),
            ]);
        }
        Action::HighShelf => {
            let (fi, gi, qi) = eq_params(3);
            out.extend([
                (fi, freq),
                (gi, s.gain_db),
                (qi, q.min(2.0)),
                (EQ4_SHELF, 1.0),
            ]);
        }
        Action::HighPass => out.push((HPF, freq.min(1000.0))),
        Action::MonoBass => out.push((MONO_BASS, freq.clamp(40.0, 400.0))),
        Action::Width => out.push((WIDTH, s.gain_db.clamp(0.0, 200.0))),
        Action::Unmask => {
            let depth = if s.gain_db.abs() < 0.5 {
                6.0
            } else {
                s.gain_db.abs()
            };
            out.extend([
                (UNMASK, depth.min(12.0)),
                (UNMASK_FREQ, freq.clamp(30.0, 12000.0)),
                (UNMASK_Q, q.clamp(0.5, 4.0)),
            ]);
        }
    }
    if v[FIXES] < 0.5 {
        out.push((FIXES, 1.0));
    }
    // Keep only real changes, sanitised.
    Ok(out
        .into_iter()
        .map(|(i, x)| (i, PARAMS[i].sanitize(x)))
        .filter(|&(i, x)| (v[i] - x).abs() > 1e-5)
        .collect())
}

/// Apply a suggestion to this instance (the host hears every change).
pub fn apply(shared: &Shared, s: &Suggestion) -> Result<Vec<Change>, &'static str> {
    let v = shared.snapshot();
    let p = plan(&v, s)?;
    if p.is_empty() {
        return Err("ALREADY SET");
    }
    let mut changes = Vec::new();
    for (i, x) in p {
        changes.push(Change {
            param: i,
            old: v[i],
            new: x,
        });
        shared.edit(i, x, Gesture::Single);
    }
    Ok(changes)
}

/// Put the values back as they were before `changes`.
pub fn undo(shared: &Shared, changes: &[Change]) {
    for c in changes.iter().rev() {
        shared.edit(c.param, c.old, Gesture::Single);
    }
}

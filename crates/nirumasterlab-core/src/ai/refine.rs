//! Times from a client's text ("the break is at the hi-hat count-in at
//! 1:42") are a person's guess to the second. Before AI ASSIST proposes
//! a split or a marker there, the time is moved to what the audio has
//! near it: the nearest onset (a hit starts: a count-in, the first chord)
//! or the nearest quiet point (the gap between two songs). A time typed
//! to the millisecond ("1:42.477") is taken as it is.

/// What to look for near a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Where a hit starts.
    Onset,
    /// The quietest moment.
    Quiet,
    /// Keep the time.
    Exact,
}

impl Kind {
    pub fn parse(s: &str) -> Kind {
        match s.trim().to_ascii_lowercase().as_str() {
            "onset" | "hit" | "count-in" | "count_in" | "start" => Kind::Onset,
            "exact" | "keep" => Kind::Exact,
            _ => Kind::Quiet,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Onset => "onset",
            Kind::Quiet => "quiet",
            Kind::Exact => "exact",
        }
    }
}

/// How far from the given time the search goes (seconds each way).
pub const WINDOW: f64 = 1.5;

/// The refined time and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Refined {
    pub at: f64,
    pub kind: Kind,
    /// "moved 0.31 s to the nearest quiet point" (or kept).
    pub why: String,
}

/// Whether a time was typed precisely (milliseconds): kept as it is.
pub fn is_precise(text: &str) -> bool {
    text.rsplit_once('.')
        .is_some_and(|(_, f)| f.trim_end_matches('s').trim().len() >= 2)
}

/// Mean square of mono in hops of `hop` frames.
fn energies(l: &[f32], r: &[f32], from: usize, to: usize, hop: usize) -> Vec<f64> {
    let mut v = Vec::new();
    let mut i = from;
    while i + hop <= to {
        let mut e = 0.0f64;
        for k in i..i + hop {
            let m = 0.5 * (l[k] as f64 + r[k] as f64);
            e += m * m;
        }
        v.push(e / hop as f64);
        i += hop;
    }
    v
}

/// Move `at` (seconds into the track) to the nearest `kind` within
/// [`WINDOW`]. Exact, or audio too short: unchanged.
pub fn refine(l: &[f32], r: &[f32], rate: u32, at: f64, kind: Kind) -> Refined {
    let keep = |why: &str| Refined {
        at,
        kind,
        why: why.into(),
    };
    if kind == Kind::Exact {
        return keep("kept as typed");
    }
    let n = l.len().min(r.len());
    let sr = rate.max(1) as f64;
    let from = (((at - WINDOW).max(0.0)) * sr) as usize;
    let to = (((at + WINDOW) * sr) as usize).min(n);
    let hop = ((0.01 * sr) as usize).max(1);
    if to <= from + 8 * hop {
        return keep("kept: no audio there");
    }
    let e = energies(l, r, from, to, hop);
    let t_of = |k: usize| (from + k * hop) as f64 / sr;
    let best = match kind {
        Kind::Quiet => {
            // The quietest 50 ms (five hops), nearest the time on a tie
            // within 1 dB.
            let w = 5usize.min(e.len());
            let sums: Vec<f64> = (0..=e.len() - w)
                .map(|k| e[k..k + w].iter().sum())
                .collect();
            let min = sums.iter().cloned().fold(f64::MAX, f64::min);
            let ok = |s: f64| s <= min * 1.26 + 1e-18;
            (0..sums.len())
                .filter(|k| ok(sums[*k]))
                .min_by(|a, b| {
                    let da = (t_of(*a) + 0.025 - at).abs();
                    let db = (t_of(*b) + 0.025 - at).abs();
                    da.total_cmp(&db)
                })
                .map(|k| t_of(k) + 0.025)
        }
        _ => {
            // The strongest rise (in dB, from a floor) against the 50 ms
            // before; among rises within 3 dB of it, the nearest.
            let lv: Vec<f64> = e.iter().map(|x| 10.0 * (x + 1e-10).log10()).collect();
            let rises: Vec<(usize, f64)> = (5..lv.len())
                .map(|k| {
                    let before = lv[k - 5..k].iter().cloned().fold(f64::MIN, f64::max);
                    (k, lv[k] - before)
                })
                .collect();
            let top = rises.iter().map(|x| x.1).fold(f64::MIN, f64::max);
            if top < 6.0 {
                None
            } else {
                rises
                    .iter()
                    .filter(|x| x.1 >= top - 3.0)
                    .min_by(|a, b| (t_of(a.0) - at).abs().total_cmp(&(t_of(b.0) - at).abs()))
                    .map(|x| t_of(x.0))
            }
        }
    };
    match best {
        Some(t) => {
            let d = t - at;
            let what = match kind {
                Kind::Onset => "the nearest onset",
                _ => "the nearest quiet point",
            };
            Refined {
                at: t,
                kind,
                why: if d.abs() < 0.005 {
                    format!("already at {what}")
                } else {
                    format!(
                        "moved {:.2} s {} to {what}",
                        d.abs(),
                        if d > 0.0 { "later" } else { "earlier" }
                    )
                },
            }
        }
        None => keep("kept: nothing clear near it"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two songs in one file: a drone until 101.9 s, 0.4 s of near
    /// silence, hi-hat ticks over a low note from 102.3 s (synthetic).
    fn two_songs(rate: u32) -> (Vec<f32>, Vec<f32>) {
        let n = rate as usize * 106;
        let mut l = vec![0.0f32; n];
        for (i, v) in l.iter_mut().enumerate() {
            let t = i as f64 / rate as f64;
            if t < 101.9 {
                *v = 0.3 * (2.0 * std::f64::consts::PI * 110.0 * t).sin() as f32;
            } else if t >= 102.3 {
                let ph = (t - 102.3) % 0.5;
                if ph < 0.03 {
                    *v = (0.6 * (1.0 - ph / 0.03)) as f32
                        * (2.0 * std::f64::consts::PI * 7000.0 * t).sin() as f32;
                }
                // The song under the ticks.
                *v += 0.05 * (2.0 * std::f64::consts::PI * 82.0 * t).sin() as f32;
            } else {
                *v = 1e-4;
            }
        }
        (l.clone(), l)
    }

    #[test]
    fn times_move_to_the_audio() {
        let rate = 22050;
        let (l, r) = two_songs(rate);
        // "the break is at the hi-hat count-in at 1:42": the first tick.
        let o = refine(&l, &r, rate, 102.0, Kind::Onset);
        assert!((o.at - 102.3).abs() < 0.02, "{o:?}");
        assert!(o.why.contains("later"));
        // The gap between the songs.
        let q = refine(&l, &r, rate, 102.0, Kind::Quiet);
        assert!(q.at > 101.9 && q.at < 102.3, "{q:?}");
        // Typed to the millisecond: kept.
        assert!(is_precise("1:42.477"));
        assert!(!is_precise("1:42"));
        assert!(!is_precise("1:42.5"));
        let e = refine(&l, &r, rate, 102.477, Kind::Exact);
        assert_eq!(e.at, 102.477);
        // Past the end: kept.
        let p = refine(&l, &r, rate, 500.0, Kind::Onset);
        assert_eq!(p.at, 500.0);
        assert_eq!(Kind::parse("count-in"), Kind::Onset);
        assert_eq!(Kind::parse("gap"), Kind::Quiet);
    }
}

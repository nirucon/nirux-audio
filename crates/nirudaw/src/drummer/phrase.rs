//! Phrases: a few bars of drums saved by role, put back anywhere (on any
//! kit), varied (busier, sparser, longer, shorter), and fills: a fill put
//! at the end of a bar (with the crash and kick on the 1 after it) and
//! swapped for another.
//!
//! Saved phrases are in `drum-phrases.json` in NIRUDAW's settings folder,
//! so they are there in every project.
use super::grooves::{Pattern, VEL_ACCENT, VEL_GHOST};
use super::{Art, Drum, Hit, Slot};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A saved phrase: hits from beat 0, by slot text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Phrase {
    pub name: String,
    pub beats: f64,
    /// (beat, slot text, velocity, length).
    pub hits: Vec<(f64, String, u8, f64)>,
}

impl Phrase {
    /// A phrase of `hits`, from the bar line at or before the first.
    pub fn of(name: &str, hits: &[Hit], bar: f64) -> Option<Phrase> {
        let first = hits.iter().map(|h| h.at).fold(f64::INFINITY, f64::min);
        if !first.is_finite() {
            return None;
        }
        let bar = bar.max(1e-6);
        let start = (first / bar + 1e-9).floor() * bar;
        let last = hits.iter().map(|h| h.at).fold(0.0f64, f64::max);
        let beats = (((last - start) / bar + 1e-9).floor() + 1.0) * bar;
        Some(Phrase {
            name: name.to_string(),
            beats,
            hits: hits
                .iter()
                .map(|h| (h.at - start, h.slot.text(), h.vel, h.len))
                .collect(),
        })
    }

    /// Its hits from beat `at`.
    pub fn hits_at(&self, at: f64) -> Vec<Hit> {
        self.hits
            .iter()
            .filter_map(|(b, s, v, l)| {
                Slot::parse(s).map(|slot| Hit {
                    at: at + b,
                    len: *l,
                    slot,
                    vel: *v,
                })
            })
            .collect()
    }
}

/// The phrases file.
pub fn file() -> PathBuf {
    crate::devices::config_dir().join("drum-phrases.json")
}

/// The saved phrases (none when the file is missing or unreadable).
pub fn load(p: &Path) -> Vec<Phrase> {
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Save `ph` (a phrase with that name is replaced).
pub fn save(p: &Path, ph: Phrase) -> Result<(), String> {
    let mut all = load(p);
    all.retain(|x| x.name != ph.name);
    all.push(ph);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let s = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, s).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, p).map_err(|e| e.to_string())
}

/// A free name: "PHRASE 1", "PHRASE 2" ...
pub fn free_name(all: &[Phrase]) -> String {
    (1..)
        .map(|i| format!("PHRASE {i}"))
        .find(|n| !all.iter().any(|p| &p.name == n))
        .unwrap_or_default()
}

/// The ways to vary a phrase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vary {
    Busier,
    Sparser,
    Longer,
    Shorter,
}

/// A small fixed random sequence (the same phrase varies the same way).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64) / (1u64 << 31) as f64
    }
}

/// `hits` (one phrase, `from..from + beats`) varied. `grid` is the step
/// for added hits (beats).
pub fn vary(hits: &[Hit], from: f64, beats: f64, how: Vary, grid: f64) -> Vec<Hit> {
    let mut out: Vec<Hit> = hits.to_vec();
    let mut rng = Rng(hits.len() as u64 * 7919 + (beats * 16.0) as u64);
    let at_step = |at: f64| ((at - from) / grid).round() as i64;
    match how {
        Vary::Busier => {
            // Ghost notes on the snare between its hits, hats doubled,
            // a second kick after some kicks.
            let n = (beats / grid).round() as i64;
            let busy = |s: &[Hit], d: Drum, step: i64| {
                s.iter().any(|h| h.slot.drum == d && at_step(h.at) == step)
            };
            let has_snare = hits.iter().any(|h| h.slot.drum == Drum::Snare);
            let hat: Option<Slot> = hits
                .iter()
                .find(|h| h.slot.drum == Drum::Hihat && h.slot.art != Art::Pedal)
                .map(|h| h.slot);
            for step in 0..n {
                let at = from + step as f64 * grid;
                let off = step % 2 == 1;
                if has_snare
                    && off
                    && !busy(&out, Drum::Snare, step)
                    && !busy(&out, Drum::Snare, step - 1)
                    && rng.next() < 0.35
                {
                    out.push(Hit {
                        at,
                        len: grid,
                        slot: Slot::new(Drum::Snare, Art::Hit, 0),
                        vel: VEL_GHOST,
                    });
                }
                if let Some(h) = hat {
                    if off && !busy(&out, Drum::Hihat, step) && busy(hits, Drum::Hihat, step - 1) {
                        out.push(Hit {
                            at,
                            len: grid,
                            slot: h,
                            vel: 70,
                        });
                    }
                }
                if busy(hits, Drum::Kick, step - 1)
                    && !busy(&out, Drum::Kick, step)
                    && !busy(&out, Drum::Snare, step)
                    && rng.next() < 0.25
                {
                    out.push(Hit {
                        at,
                        len: grid,
                        slot: Slot::new(Drum::Kick, Art::Hit, 0),
                        vel: 90,
                    });
                }
            }
        }
        Vary::Sparser => {
            // The quietest hits off the beat go first; the 1, the
            // backbeat and the crashes stay.
            out.retain(|h| {
                let on_beat = ((h.at - from).fract().abs() < 1e-6)
                    || ((h.at - from).fract() - 1.0).abs() < 1e-6;
                let keep_drum = matches!(h.slot.drum, Drum::Cymbal)
                    || (h.slot.drum == Drum::Snare && h.vel >= 90);
                on_beat || keep_drum || h.vel >= VEL_ACCENT
            });
            if out.len() == hits.len() {
                // All on the beat already: every other beat's hats.
                out.retain(|h| {
                    !(matches!(h.slot.drum, Drum::Hihat | Drum::Ride)
                        && ((h.at - from).round() as i64) % 2 == 1)
                });
            }
        }
        Vary::Longer => {
            // Twice as long: played again, the second time with the
            // last beat's hits a little louder.
            let more: Vec<Hit> = hits
                .iter()
                .map(|h| Hit {
                    at: h.at + beats,
                    vel: if h.at - from >= beats - 1.0 {
                        h.vel.saturating_add(10).min(127)
                    } else {
                        h.vel
                    },
                    ..*h
                })
                .collect();
            out.extend(more);
        }
        Vary::Shorter => {
            let half = (beats / 2.0).max(grid);
            out.retain(|h| h.at < from + half - 1e-9);
        }
    }
    out.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// `groove` with `fill` at the end of the bar ending at `end`: the hits
/// in the fill's beats are replaced by the fill (the kick stays when the
/// fill has none), and with `accent` the beat at `end` gets a crash with
/// the kick (and its hi-hat or ride hit there goes: the hand is on the
/// crash).
pub fn put_fill(groove: &[Hit], fill: &Pattern, end: f64, accent: bool) -> Vec<Hit> {
    let from = end - fill.beats();
    let fill_kick = fill.lines.iter().any(|l| l.0.drum == Drum::Kick);
    let mut out: Vec<Hit> = groove
        .iter()
        .filter(|h| {
            let inside = h.at >= from - 1e-9 && h.at < end - 1e-9;
            !inside || (h.slot.drum == Drum::Kick && !fill_kick)
        })
        .copied()
        .collect();
    out.extend(fill.hits(from, end));
    if accent {
        crash_on_one(&mut out, end);
    }
    out.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// A crash and the kick on beat `at`, loud; the hand that played the
/// hi-hat or ride there is on the crash now.
pub fn crash_on_one(hits: &mut Vec<Hit>, at: f64) {
    let same = |h: &Hit| (h.at - at).abs() < 1e-6;
    hits.retain(|h| {
        !(same(h)
            && (matches!(h.slot.drum, Drum::Ride)
                || (h.slot.drum == Drum::Hihat && h.slot.art != Art::Pedal)))
    });
    if !hits.iter().any(|h| same(h) && h.slot.drum == Drum::Cymbal) {
        hits.push(Hit {
            at,
            len: 0.25,
            slot: Slot::new(Drum::Cymbal, Art::Crash, 0),
            vel: VEL_ACCENT,
        });
    }
    match hits
        .iter_mut()
        .find(|h| same(h) && h.slot.drum == Drum::Kick)
    {
        Some(k) => k.vel = k.vel.max(VEL_ACCENT - 10),
        None => hits.push(Hit {
            at,
            len: 0.25,
            slot: Slot::new(Drum::Kick, Art::Hit, 0),
            vel: VEL_ACCENT - 10,
        }),
    }
}

/// The fill a stretch of hits is (by its toms and snare pattern), so
/// SWAP FILL can step to the next; None when it is no known fill.
pub fn which_fill(hits: &[Hit], from: f64, end: f64, fills: &[Pattern]) -> Option<usize> {
    let inside: Vec<&Hit> = hits
        .iter()
        .filter(|h| h.at >= from - 1e-9 && h.at < end - 1e-9)
        .collect();
    fills.iter().position(|f| {
        let want = f.hits(end - f.beats(), end);
        want.len() == inside.len()
            && want.iter().all(|w| {
                inside
                    .iter()
                    .any(|h| (h.at - w.at).abs() < 1e-6 && h.slot == w.slot)
            })
    })
}

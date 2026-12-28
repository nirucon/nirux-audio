//! 1.12.0 auto: showing, hiding and handling automation lanes in Record.
//! Which lanes are open is saved with the project (`TrackX::auto_open`,
//! with the lane height `TrackX::auto_h`), so a project opens with its
//! lanes as they were. Alt+A shows or hides the selected track's lanes,
//! Ctrl+Shift+A shows every track that has automation and
//! Ctrl+Alt+Shift+A hides them all. A track with automation and closed
//! lanes glows on its lanes button and draws its main lane as a thin
//! line along the bottom of its row.
//!
//! The point edits here are plain functions on (beat, value) points: a
//! range cleared, a span copied and pasted (in the lane's 0..1 height, so
//! a VOLUME shape pastes onto PAN as the same shape).
use super::view::Action;
use crate::model::{value_at, Lane, Project, Target, Track};
use crate::ops::{Op, TrackField};

/// Record's automation lane height (logical pixels) by default.
pub const LANE_H: f32 = 46.0;

/// The lane heights the lane menu offers: (name, pixels).
pub const HEIGHTS: [(&str, u16); 4] = [("SMALL", 30), ("NORMAL", 46), ("LARGE", 80), ("XL", 130)];

/// The keys (as the key card and the menus show them).
pub const KEY_TOGGLE: &str = "Alt+A";
pub const KEY_SHOW_ALL: &str = "Ctrl+Shift+A";
pub const KEY_HIDE_ALL: &str = "Ctrl+Alt+Shift+A";

/// A track's automation lane height in Record.
pub fn lane_h(t: &Track) -> f32 {
    if t.x.auto_h == 0 {
        LANE_H
    } else {
        (t.x.auto_h as f32).clamp(24.0, 400.0)
    }
}

/// Whether a track has automation to show (a lane with points).
pub fn has_automation(t: &Track) -> bool {
    t.automation.iter().any(|l| !l.points.is_empty())
}

/// The lane a closed track previews along its row: VOLUME when it has
/// points, else the first lane with points.
pub fn main_lane(t: &Track) -> Option<&Lane> {
    t.automation
        .iter()
        .find(|l| l.target == Target::Volume && !l.points.is_empty())
        .or_else(|| t.automation.iter().find(|l| !l.points.is_empty()))
}

/// The lanes button's tooltip: "2 automation lanes: VOLUME, PAN
/// (Alt+A)", or how to make one.
pub fn summary(t: &Track, p: &Project) -> String {
    let open = t.x.auto_open;
    if t.automation.is_empty() {
        return format!(
            "{} the automation lanes: none yet, + LANE adds one ({KEY_TOGGLE})",
            if open { "Hide" } else { "Show" }
        );
    }
    let names: Vec<String> = t
        .automation
        .iter()
        .map(|l| {
            let n = super::record::target_name(t, &l.target, p);
            if l.on {
                n
            } else {
                format!("{n} (OFF)")
            }
        })
        .collect();
    let n = names.len();
    format!(
        "{n} automation lane{}: {} ({}, {KEY_TOGGLE})",
        if n == 1 { "" } else { "s" },
        names.join(", "),
        if open {
            "click hides them"
        } else {
            "click shows them"
        }
    )
}

/// Show (or hide) track `id`'s lanes: the op (not an undo step).
pub fn set_open(id: u32, open: bool) -> Action {
    Action::Op(Op::SetTrack {
        id,
        field: TrackField::AutoOpen(open),
    })
}

/// Alt+A on track `t`: its lanes shown or hidden, with what it says.
pub fn toggle(t: &Track, p: &Project, out: &mut Vec<Action>) {
    let open = !t.x.auto_open;
    out.push(set_open(t.id, open));
    let n = t.automation.len();
    out.push(Action::Say(if !open {
        format!(
            "{}: automation hidden ({KEY_TOGGLE} shows it again)",
            t.name
        )
    } else if n == 0 {
        format!(
            "{}: no automation yet, + LANE under the track adds a lane",
            t.name
        )
    } else {
        let _ = p;
        format!(
            "{}: {n} automation lane{} shown ({KEY_TOGGLE} hides them)",
            t.name,
            if n == 1 { "" } else { "s" }
        )
    }));
}

/// SHOW ALL AUTOMATION (`show`) or HIDE ALL AUTOMATION: every track
/// with automation opened, or every open track closed.
pub fn all(p: &Project, show: bool, out: &mut Vec<Action>) {
    let mut n = 0;
    for t in p.tracks.iter() {
        if show && has_automation(t) && !t.x.auto_open {
            out.push(set_open(t.id, true));
            n += 1;
        } else if !show && t.x.auto_open {
            out.push(set_open(t.id, false));
            n += 1;
        }
    }
    let with = p.tracks.iter().filter(|t| has_automation(t)).count();
    out.push(Action::Say(match (show, with, n) {
        (true, 0, _) => "No track has automation yet (a track's lanes button, + LANE)".into(),
        (true, _, 0) => format!("Every track's automation is shown already ({with})"),
        (true, _, n) => format!(
            "Automation shown on {n} track{} ({KEY_HIDE_ALL} hides it all)",
            if n == 1 { "" } else { "s" }
        ),
        (false, _, 0) => "No automation lanes are open".into(),
        (false, _, n) => format!(
            "Automation hidden on {n} track{} ({KEY_SHOW_ALL} shows it all)",
            if n == 1 { "" } else { "s" }
        ),
    }));
}

/// The value a new lane for `target` starts at: what the control is set
/// to now (so adding a lane never changes the sound).
pub fn value_now(t: &Track, target: &Target, p: &Project) -> f32 {
    match target {
        Target::Volume => t.volume_db,
        Target::Pan => t.pan,
        Target::Send(i) => t.sends.get(*i).map(|s| s.level_db).unwrap_or(-12.0),
        Target::Param(slot, key) => p
            .slot(*slot)
            .and_then(|s| crate::plugins::find(&s.plugin))
            .and_then(|e| e.params.iter().find(|q| q.key == key.as_str()))
            .map(|q| q.default)
            .unwrap_or(0.0),
    }
}

/// SHOW AUTOMATION LANE for `target` of track `id` (a right click on a
/// fader, pan or send): the lane made when it has none (one point at
/// `beat`, the control's value now), the lanes shown, Record in sight and
/// scrolled to it.
pub fn show_lane(p: &Project, id: u32, target: &Target, beat: f64, out: &mut Vec<Action>) {
    let Some(t) = p.track(id) else {
        return;
    };
    let name = super::record::target_name(t, target, p);
    let made = t.lane(target).is_none();
    if made {
        out.push(Action::Op(Op::SetLane {
            track: id,
            lane: Lane {
                target: target.clone(),
                points: vec![(beat.max(0.0), value_now(t, target, p))],
                on: true,
            },
        }));
    }
    if !t.x.auto_open {
        out.push(set_open(id, true));
    }
    out.push(Action::SelectTrack(Some(id)));
    out.push(Action::Show(super::view::ViewId::Record));
    super::record::reveal_lanes_later(id);
    out.push(Action::Say(if made {
        format!(
            "{}: a new {name} lane (click adds points; Ctrl+Z takes it away)",
            t.name
        )
    } else {
        format!("{}: the {name} lane ({KEY_TOGGLE} hides the lanes)", t.name)
    }));
}

/// The points with `a..b` cleared: what is outside stays as it was (a
/// point at each edge keeps its value), nothing is left inside.
pub fn clear_range(points: &[(f64, f32)], a: f64, b: f64) -> Vec<(f64, f32)> {
    if points.is_empty() || b <= a {
        return points.to_vec();
    }
    let (va, vb) = (value_at(points, a), value_at(points, b));
    let mut out: Vec<(f64, f32)> = points.iter().copied().filter(|p| p.0 < a).collect();
    if let Some(v) = va {
        out.push((a, v));
    }
    if let Some(v) = vb {
        out.push((b, v));
    }
    out.extend(points.iter().copied().filter(|p| p.0 > b));
    out
}

/// What COPY POINTS keeps: (beat from the span's start, 0..1 height)
/// and the span's length.
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    pub points: Vec<(f64, f32)>,
    pub len: f64,
}

/// The points of `lane` in `a..b` (the whole lane without a range), with
/// the values at the edges.
pub fn copy_span(lane: &Lane, span: Option<(f64, f64)>, p: &Project) -> Option<Copied> {
    let first = lane.points.first()?.0;
    let last = lane.points.last()?.0;
    let (a, b) = span.unwrap_or((first, last));
    let norm = |v: f32| super::record::lane_norm(&lane.target, v, p);
    let mut pts = Vec::new();
    if let Some(v) = value_at(&lane.points, a) {
        pts.push((0.0, norm(v)));
    }
    for &(x, v) in lane.points.iter().filter(|q| q.0 > a && q.0 < b) {
        pts.push((x - a, norm(v)));
    }
    if b > a {
        if let Some(v) = value_at(&lane.points, b) {
            pts.push((b - a, norm(v)));
        }
    }
    Some(Copied {
        points: pts,
        len: (b - a).max(0.0),
    })
}

/// `lane`'s points with `c` pasted at `at`: the span `at..at + len` is
/// replaced, what is around it stays.
pub fn paste_span(lane: &Lane, c: &Copied, at: f64, p: &Project) -> Vec<(f64, f32)> {
    let b = at + c.len;
    let edge = crate::autowrite::ANCHOR_BEATS;
    let old = &lane.points;
    let mut out: Vec<(f64, f32)> = old
        .iter()
        .copied()
        .filter(|q| q.0 < at - edge || q.0 > b + edge)
        .collect();
    for x in [at - edge, b + edge] {
        if x >= 0.0 {
            if let Some(v) = value_at(old, x) {
                out.push((x, v));
            }
        }
    }
    for &(x, n) in &c.points {
        out.push((at + x, super::record::lane_value(&lane.target, n, p)));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Project, TrackKind};

    fn lane(target: Target, points: Vec<(f64, f32)>) -> Lane {
        Lane {
            target,
            points,
            on: true,
        }
    }

    #[test]
    fn a_cleared_range_keeps_what_is_around_it() {
        let pts = vec![(0.0, -10.0), (4.0, -2.0), (6.0, -8.0), (12.0, -4.0)];
        let c = clear_range(&pts, 3.0, 8.0);
        // Nothing inside but the edges, outside unchanged.
        assert!(c.iter().all(|p| p.0 <= 3.0 || p.0 >= 8.0));
        for b in [0.0, 1.0, 2.5, 3.0, 8.0, 9.0, 12.0] {
            assert!(
                (value_at(&c, b).unwrap() - value_at(&pts, b).unwrap()).abs() < 1e-5,
                "at {b}"
            );
        }
        assert_eq!(clear_range(&pts, 5.0, 5.0), pts);
        assert!(clear_range(&[], 0.0, 4.0).is_empty());
    }

    #[test]
    fn a_copied_span_pastes_as_the_same_shape() {
        let p = Project::new("t");
        let vol = lane(Target::Volume, vec![(0.0, -20.0), (2.0, 0.0), (4.0, -20.0)]);
        let c = copy_span(&vol, Some((0.0, 4.0)), &p).unwrap();
        assert_eq!(c.len, 4.0);
        assert_eq!(c.points.len(), 3);
        // Onto a VOLUME lane at beat 8, over a flat line.
        let dst = lane(Target::Volume, vec![(0.0, -6.0), (20.0, -6.0)]);
        let pts = paste_span(&dst, &c, 8.0, &p);
        assert!((value_at(&pts, 10.0).unwrap() - 0.0).abs() < 0.05);
        assert!((value_at(&pts, 8.0).unwrap() + 20.0).abs() < 0.05);
        // Before and after the span it is as it was.
        assert!((value_at(&pts, 4.0).unwrap() + 6.0).abs() < 1e-4);
        assert!((value_at(&pts, 16.0).unwrap() + 6.0).abs() < 1e-4);
        // Onto PAN: the same shape in the lane's height (top = right).
        let pan = lane(Target::Pan, Vec::new());
        let pts = paste_span(&pan, &c, 0.0, &p);
        assert!(
            (value_at(&pts, 2.0).unwrap() - (crate::ui::widgets::fader_pos(0.0) * 2.0 - 1.0)).abs()
                < 1e-3
        );
    }

    #[test]
    fn the_main_lane_is_volume_else_the_first() {
        let mut p = Project::new("t");
        crate::ops::apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "A".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let id = p.tracks[0].id;
        assert!(main_lane(&p.tracks[0]).is_none());
        for (tg, v) in [(Target::Pan, 0.5f32), (Target::Volume, -3.0)] {
            crate::ops::apply(
                &mut p,
                &Op::SetLane {
                    track: id,
                    lane: lane(tg, vec![(0.0, v)]),
                },
            )
            .unwrap();
        }
        let t = &p.tracks[0];
        assert_eq!(main_lane(t).unwrap().target, Target::Volume);
        let s = summary(t, &p);
        assert!(s.starts_with("2 automation lanes: PAN, VOLUME"), "{s}");
        assert!(s.contains("Alt+A"), "{s}");
    }

    #[test]
    fn show_all_opens_only_tracks_with_automation_and_hide_all_closes() {
        let mut p = Project::new("t");
        for n in ["A", "B"] {
            crate::ops::apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: n.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let a = p.tracks[0].id;
        crate::ops::apply(
            &mut p,
            &Op::SetLane {
                track: a,
                lane: lane(Target::Pan, vec![(0.0, 0.5)]),
            },
        )
        .unwrap();
        let mut out = Vec::new();
        all(&p, true, &mut out);
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|a| match a {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(
            ops,
            vec![&Op::SetTrack {
                id: a,
                field: TrackField::AutoOpen(true)
            }]
        );
        for o in ops.into_iter().cloned().collect::<Vec<_>>() {
            crate::ops::apply(&mut p, &o).unwrap();
        }
        let mut out = Vec::new();
        all(&p, false, &mut out);
        assert!(out.iter().any(|x| matches!(
            x,
            Action::Op(Op::SetTrack {
                field: TrackField::AutoOpen(false),
                ..
            })
        )));
    }
}

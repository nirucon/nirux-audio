//! 1.6.2 folders: the small drawings folders and hidden tracks share
//! between Record and Mix (the open/closed arrow, the folder tag, the
//! brackets of the folders a track sits in, the eye of the TRACKS panel)
//! and the Ops their buttons send.
use super::widgets as w;
use crate::model::*;
use crate::ops::{Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};

/// The arrow of a folder: pointing down when open, right when closed.
pub fn arrow(c: &mut Canvas, cx: f32, cy: f32, open: bool, col: Rgb) {
    let s = 4.0;
    if open {
        c.polygon(
            &[
                (cx - s, cy - s * 0.6),
                (cx + s, cy - s * 0.6),
                (cx, cy + s * 0.7),
            ],
            col,
            1.0,
        );
    } else {
        c.polygon(
            &[
                (cx - s * 0.6, cy - s),
                (cx + s * 0.7, cy),
                (cx - s * 0.6, cy + s),
            ],
            col,
            1.0,
        );
    }
}

/// The folder tag after a folder's name ("FOLDER 5": how many tracks are
/// in it, all levels), at `x`; its width.
pub fn tag(c: &mut Canvas, x: f32, cy: f32, n: usize, pal: &Palette) -> f32 {
    let label = format!("FOLDER {n}");
    let tw = c.text_width(Face::Sans, 7.5, &label, 0.8) + 8.0;
    let r = R::new(x, (cy - 6.0).round(), tw, 12.0);
    c.rrect(r, 2.5, pal.led, 0.28);
    c.text_spaced(
        Face::Sans,
        7.5,
        r.x + 4.0,
        r.y + 1.5,
        Align::Left,
        pal.text,
        0.9,
        &label,
        0.8,
    );
    tw
}

/// The brackets at the left of a header in a folder: one line in each
/// folder's colour, the outermost first, `step` apart from `x0`.
pub fn brackets(c: &mut Canvas, p: &Project, t: &Track, x0: f32, r: R, step: f32, pal: &Palette) {
    let mut levels = p.ancestors(t.id);
    levels.reverse();
    for (k, f) in levels.iter().take(3).enumerate() {
        let Some(ft) = p.track(*f) else { continue };
        let col = w::track_color(ft.color, pal);
        let x = (x0 + k as f32 * step).round();
        c.rect(R::new(x, r.y, 2.0, r.h), col, 0.85);
        // The last track of a folder closes its bracket.
        let last = p.descendants(*f).last() == Some(&t.id);
        if last {
            c.rect(R::new(x, r.bottom() - 3.0, step - 2.0, 2.0), col, 0.85);
        }
    }
}

/// An eye (the TRACKS panel): open when shown, crossed out when hidden.
pub fn eye(c: &mut Canvas, cx: f32, cy: f32, shown: bool, col: Rgb) {
    // Canvas arcs: 0 is up, clockwise. The upper lid bows up from a
    // centre below, the lower lid down from a centre above.
    c.arc(cx, cy + 3.0, 6.0, -1.1, 1.1, col, 1.0, 1.4);
    let pi = std::f32::consts::PI;
    c.arc(cx, cy - 3.0, 6.0, pi - 1.1, pi + 1.1, col, 1.0, 1.4);
    if shown {
        c.circle(cx, cy, 2.2, col, 1.0);
    } else {
        c.line(cx - 6.0, cy + 5.0, cx + 6.0, cy - 5.0, col, 1.0, 1.4);
    }
}

/// The Ops that arm or disarm every track in folder `id` that records
/// (one Batch): arm them all unless they all are.
pub fn arm_folder(p: &Project, id: u32) -> Option<Op> {
    let kids = crate::folders::armable(p, id);
    if kids.is_empty() {
        return None;
    }
    let on = !kids.iter().all(|k| p.track(*k).is_some_and(|t| t.arm));
    Some(Op::Batch {
        ops: kids
            .into_iter()
            .map(|k| Op::SetTrack {
                id: k,
                field: TrackField::Arm(on),
            })
            .collect(),
    })
}

/// Whether some track in folder `id` is armed (the folder's arm lamp).
pub fn armed(p: &Project, id: u32) -> bool {
    p.descendants(id)
        .iter()
        .any(|k| p.track(*k).is_some_and(|t| t.arm))
}

/// Hide or show track `t` in Record or Mix (`what`: `HIDE_RECORD`,
/// `HIDE_MIX` or both) as one Op.
pub fn hide(t: &Track, what: u8, on: bool) -> Op {
    let v = if on {
        t.x.hide | what
    } else {
        t.x.hide & !what
    };
    Op::SetTrack {
        id: t.id,
        field: TrackField::Hide(v),
    }
}

/// SHOW ALL: every hidden track back in both views (None with none).
pub fn show_all(p: &Project) -> Option<Op> {
    let ops: Vec<Op> = p
        .tracks
        .iter()
        .filter(|t| t.x.hide != 0)
        .map(|t| Op::SetTrack {
            id: t.id,
            field: TrackField::Hide(0),
        })
        .collect();
    (!ops.is_empty()).then_some(Op::Batch { ops })
}

/// The track the selection moves to when `id` is hidden: the next one
/// still shown in Record (not inside it), else the one before.
pub fn next_shown(p: &Project, id: u32) -> Option<u32> {
    let i = p.track_index(id)?;
    let end = p.subtree_end(i);
    let shown = |t: &&std::sync::Arc<Track>| !p.hidden_in_record(t.id) && t.id != id;
    p.tracks[end..]
        .iter()
        .find(shown)
        .or_else(|| p.tracks[..i].iter().rev().find(shown))
        .map(|t| t.id)
}

/// Up/Down through the tracks shown in Record (hidden ones and those in
/// closed folders are skipped): the track after (or before) `from`.
pub fn step_shown(p: &Project, from: Option<u32>, down: bool) -> Option<u32> {
    let shown: Vec<u32> = p
        .tracks
        .iter()
        .filter(|t| !p.hidden_in_record(t.id))
        .map(|t| t.id)
        .collect();
    let at = from.and_then(|f| shown.iter().position(|x| *x == f));
    match (at, down) {
        (None, _) => shown.first().copied(),
        (Some(k), true) => shown.get(k + 1).or(shown.get(k)).copied(),
        (Some(k), false) => shown.get(k.saturating_sub(1)).copied(),
    }
}

/// 1.6.5 tracks: the track Tab (Shift+Tab: back) renames after `id`
/// among `order` (the tracks as shown); None at either end (Tab stops
/// there, it does not wrap).
pub fn rename_next(order: &[u32], id: u32, back: bool) -> Option<u32> {
    let k = order.iter().position(|x| *x == id)?;
    if back {
        k.checked_sub(1).and_then(|j| order.get(j)).copied()
    } else {
        order.get(k + 1).copied()
    }
}

/// 1.6.5 tracks: the tracks Record shows, in order (Tab renames along
/// them, Shift+click picks a range of them).
pub fn record_order(p: &Project) -> Vec<u32> {
    p.tracks
        .iter()
        .filter(|t| !p.hidden_in_record(t.id))
        .map(|t| t.id)
        .collect()
}

/// 1.6.5 tracks: the channels Mix shows, in order.
pub fn mix_order(p: &Project) -> Vec<u32> {
    p.mix_shown().into_iter().map(|i| p.tracks[i].id).collect()
}

// 1.6.5 tracks: what the picked tracks (Ctrl+click, Shift+click) do
// together. One Op each (a Batch is one undo step).

/// The tracks of `ids` that are not inside another of them, in the
/// project's order (a picked folder takes its tracks along).
pub fn roots(p: &Project, ids: &[u32]) -> Vec<u32> {
    p.tracks
        .iter()
        .map(|t| t.id)
        .filter(|id| ids.contains(id))
        .filter(|id| !p.ancestors(*id).iter().any(|a| ids.contains(a)))
        .collect()
}

fn batch(mut ops: Vec<Op>) -> Option<Op> {
    match ops.len() {
        0 => None,
        1 => ops.pop(),
        _ => Some(Op::Batch { ops }),
    }
}

/// The picked tracks into folder `f` (at its end, in their order). A
/// folder never goes into itself or a folder inside it.
pub fn into_many(p: &Project, ids: &[u32], f: u32) -> Option<Op> {
    if !p.is_folder(f) {
        return None;
    }
    let ops = roots(p, ids)
        .into_iter()
        .filter(|id| *id != f && !p.ancestors(f).contains(id))
        .map(|id| Op::SetParent {
            id,
            parent: Some(f),
            index: None,
        })
        .collect();
    batch(ops)
}

/// The picked tracks out of the folders they are in (each one level up,
/// in their order: each lands right below its folder, so the last goes
/// first).
pub fn out_many(p: &Project, ids: &[u32]) -> Option<Op> {
    let ops = roots(p, ids)
        .into_iter()
        .rev()
        .filter_map(|id| {
            let t = p.track(id)?;
            let f = t.x.parent?;
            Some(Op::SetParent {
                id,
                parent: p.folder_of(f),
                index: None,
            })
        })
        .collect();
    batch(ops)
}

/// The picked tracks dropped on the line above track list index `to`
/// (the end with `to` past it): they land there in their order, at the
/// depth of the track below the line.
pub fn drop_many(p: &Project, ids: &[u32], to: usize) -> Option<Op> {
    let roots = roots(p, ids);
    let moved = super::sizes::with_subtrees(p, &roots);
    // The first track at or below the line that does not move.
    let anchor = p
        .tracks
        .iter()
        .skip(to)
        .map(|t| t.id)
        .find(|id| !moved.contains(id));
    let parent = anchor.and_then(|a| p.track(a)).and_then(|t| t.x.parent);
    let mut q = p.clone();
    let mut ops = Vec::new();
    for id in roots {
        let index = anchor
            .and_then(|a| q.track_index(a))
            .unwrap_or(q.tracks.len());
        let op = Op::SetParent {
            id,
            parent,
            index: Some(index),
        };
        crate::ops::apply(&mut q, &op).ok()?;
        ops.push(op);
    }
    // Nothing moved: no undo step.
    let same = q
        .tracks
        .iter()
        .zip(p.tracks.iter())
        .all(|(a, b)| a.id == b.id && a.x.parent == b.x.parent);
    if same {
        return None;
    }
    batch(ops)
}

/// Colour `ci` for the picked tracks.
pub fn color_many(p: &Project, ids: &[u32], ci: u8) -> Option<Op> {
    let ops = p
        .tracks
        .iter()
        .filter(|t| ids.contains(&t.id) && t.color != ci)
        .map(|t| Op::SetTrack {
            id: t.id,
            field: TrackField::Color(ci),
        })
        .collect();
    batch(ops)
}

/// Delete the picked tracks (a folder with everything in it).
pub fn delete_many(p: &Project, ids: &[u32]) -> Option<Op> {
    let ops = roots(p, ids)
        .into_iter()
        .map(|id| Op::RemoveTrack { id })
        .collect();
    batch(ops)
}

#[cfg(test)]
mod many_tests {
    use super::*;
    use std::sync::Arc;

    fn proj() -> Project {
        // A B [F: C D] E
        let mut p = Project::new("t");
        for (id, name) in [(1, "A"), (2, "B"), (3, "C"), (4, "D"), (5, "E")] {
            p.tracks
                .push(Arc::new(Track::new(id, name, TrackKind::Audio)));
        }
        p.next_id = 100;
        crate::ops::apply(
            &mut p,
            &Op::NewFolder {
                ids: vec![3, 4],
                name: "F".into(),
                index: None,
            },
        )
        .unwrap();
        p
    }

    fn names(p: &Project) -> Vec<String> {
        p.tracks
            .iter()
            .map(|t| match t.x.parent.and_then(|f| p.track(f)) {
                Some(f) => format!("{}/{}", f.name, t.name),
                None => t.name.clone(),
            })
            .collect()
    }

    fn folder(p: &Project) -> u32 {
        p.tracks.iter().find(|t| t.x.folder).unwrap().id
    }

    #[test]
    fn tab_renames_down_the_shown_tracks_and_stops_at_the_ends() {
        let p = proj();
        let f = folder(&p);
        let order = record_order(&p);
        assert_eq!(order, vec![1, 2, f, 3, 4, 5]);
        assert_eq!(rename_next(&order, 2, false), Some(f));
        assert_eq!(rename_next(&order, f, false), Some(3));
        assert_eq!(rename_next(&order, 5, false), None);
        assert_eq!(rename_next(&order, 3, true), Some(f));
        assert_eq!(rename_next(&order, 1, true), None);
        // A closed folder's tracks are stepped over.
        let mut q = p.clone();
        crate::ops::apply(
            &mut q,
            &Op::SetTrack {
                id: f,
                field: TrackField::Collapsed(true),
            },
        )
        .unwrap();
        let order = record_order(&q);
        assert_eq!(rename_next(&order, f, false), Some(5));
    }

    #[test]
    fn picked_tracks_go_into_a_folder_in_their_order_as_one_step() {
        let mut p = proj();
        let f = folder(&p);
        let op = into_many(&p, &[5, 1], f).unwrap();
        assert!(matches!(&op, Op::Batch { ops } if ops.len() == 2));
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(names(&p), ["B", "F", "F/C", "F/D", "F/A", "F/E"]);
        // Out again, one level up.
        let op = out_many(&p, &[1, 5]).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(names(&p), ["B", "F", "F/C", "F/D", "A", "E"]);
    }

    #[test]
    fn a_folder_never_goes_into_itself() {
        let p = proj();
        let f = folder(&p);
        // The folder and one of its tracks picked: nothing to do.
        assert!(into_many(&p, &[f, 3], f).is_none());
        assert_eq!(roots(&p, &[f, 3, 1]), vec![1, f]);
    }

    #[test]
    fn picked_tracks_drop_on_a_line_together() {
        let mut p = proj();
        // A and E above B (index 1).
        let op = drop_many(&p, &[1, 5], 1).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(names(&p), ["A", "E", "B", "F", "F/C", "F/D"]);
        // B and A between C and D: inside the folder.
        let i = p.track_index(4).unwrap();
        let op = drop_many(&p, &[2, 1], i).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(names(&p), ["E", "F", "F/C", "F/A", "F/B", "F/D"]);
        // Dropped where they are: no step.
        let i = p.track_index(1).unwrap();
        assert!(drop_many(&p, &[1, 2], i).is_none());
    }

    #[test]
    fn colour_and_delete_take_every_picked_track() {
        let mut p = proj();
        let f = folder(&p);
        let op = color_many(&p, &[1, 2], 5).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(p.track(1).unwrap().color, 5);
        assert_eq!(p.track(2).unwrap().color, 5);
        let op = delete_many(&p, &[f, 3, 2]).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(names(&p), ["A", "E"]);
    }
}

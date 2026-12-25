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

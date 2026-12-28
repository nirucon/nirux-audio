//! 1.11.0 tools: the zoom group at the right end of the ruler in Record
//! and Edit, for a laptop without a mouse wheel. Each button is a keymap
//! action: a click presses that action's default key in the view, so the
//! buttons do exactly what the keys do (and the zoom glides the same way).
use super::keymap::Keymap;
use super::widgets as w;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::keys::KeyEvent;
use niruaudio::gui::theme::{Palette, Rgb};

/// What a button shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Text(&'static str),
    /// Three track lines close together (shorter) or apart (taller).
    Shorter,
    Taller,
}

/// One button: its keymap action, face, width and what it does.
#[derive(Clone, Copy, Debug)]
pub struct Btn {
    pub id: &'static str,
    pub face: Face,
    pub w: f32,
    pub what: &'static str,
}

const fn b(id: &'static str, face: Face, w: f32, what: &'static str) -> Btn {
    Btn { id, face, w, what }
}

/// Record: zoom out and in, FIT, SEL, then every track shorter and taller.
pub const RECORD: [Btn; 6] = [
    b("zoom_out", Face::Text("-"), 20.0, "Zoom out"),
    b("zoom_in", Face::Text("+"), 20.0, "Zoom in"),
    b("fit", Face::Text("FIT"), 28.0, "FIT: the whole song"),
    b(
        "zoom_selection",
        Face::Text("SEL"),
        28.0,
        "SEL: zoom to the selected clips",
    ),
    b("tracks_shorter", Face::Shorter, 20.0, "Every track shorter"),
    b(
        "tracks_taller",
        Face::Taller,
        20.0,
        "Every track taller (Ctrl+Alt+wheel does both)",
    ),
];

/// Edit: zoom out and in, FIT (the clip), SEL (the selected notes).
pub const EDIT: [Btn; 4] = [
    b("e_zoom_out", Face::Text("-"), 20.0, "Zoom out"),
    b("e_zoom_in", Face::Text("+"), 20.0, "Zoom in"),
    b("e_fit", Face::Text("FIT"), 28.0, "FIT: the whole clip"),
    b(
        "e_zoom_selection",
        Face::Text("SEL"),
        28.0,
        "SEL: zoom to the selected notes",
    ),
];

/// Under this ruler width there is no group (the keys still work).
pub const MIN_RULER: f32 = 420.0;
const GAP: f32 = 2.0;
/// The space before the track buttons.
const GROUP_GAP: f32 = 7.0;

/// The buttons' places at the right end of `ruler` (None: too narrow).
pub fn layout(ruler: R, btns: &[Btn]) -> Option<Vec<R>> {
    if ruler.w < MIN_RULER {
        return None;
    }
    let (y, h) = (ruler.y + 3.0, (ruler.h - 6.0).max(14.0));
    let gap_at = |i: usize| {
        if i + 1 < btns.len() && btns[i + 1].face == Face::Shorter {
            GROUP_GAP
        } else {
            GAP
        }
    };
    let total: f32 = btns
        .iter()
        .enumerate()
        .map(|(i, b)| b.w + if i + 1 < btns.len() { gap_at(i) } else { 0.0 })
        .sum();
    let mut x = (ruler.right() - 6.0 - total).round();
    let mut out = Vec::with_capacity(btns.len());
    for (i, bt) in btns.iter().enumerate() {
        out.push(R::new(x, y, bt.w, h));
        x += bt.w + gap_at(i);
    }
    Some(out)
}

/// The button at (x, y).
pub fn hit(rects: &[R], x: f32, y: f32) -> Option<usize> {
    rects.iter().position(|r| r.contains(x, y))
}

/// The key press a button stands for.
pub fn press(btn: &Btn) -> Option<KeyEvent> {
    Keymap::press(btn.id)
}

/// "Zoom in (+)": what a button does and its key as it is now.
pub fn tip(keys: &Keymap, btn: &Btn) -> String {
    format!("{} ({})", btn.what, keys.label(btn.id))
}

pub fn draw(
    c: &mut Canvas,
    ruler: R,
    rects: &[R],
    btns: &[Btn],
    pal: &Palette,
    hover: Option<usize>,
) {
    let (Some(first), Some(last)) = (rects.first(), rects.last()) else {
        return;
    };
    let bg = R::new(
        first.x - 4.0,
        ruler.y + 1.0,
        last.right() + 4.0 - (first.x - 4.0),
        ruler.h - 2.0,
    );
    c.rrect(bg, 4.0, pal.panel.mix(Rgb::BLACK, 0.12), 0.96);
    c.rrect_stroke(bg, 4.0, Rgb::BLACK, 0.35, 1.0);
    // The moving parts (the playhead) never paint over it.
    w::on_top(bg);
    for (i, (r, bt)) in rects.iter().zip(btns).enumerate() {
        let label = match bt.face {
            Face::Text(t) => t,
            _ => "",
        };
        w::button(c, *r, pal, label, hover == Some(i), false);
        if matches!(bt.face, Face::Shorter | Face::Taller) {
            let gap = if bt.face == Face::Shorter { 2.5 } else { 4.5 };
            for k in 0..3 {
                c.rect(
                    R::new(
                        r.x + 5.0,
                        r.cy() - gap + k as f32 * gap - 0.7,
                        r.w - 10.0,
                        1.4,
                    ),
                    pal.text,
                    0.9,
                );
            }
            if bt.face == Face::Shorter && i > 0 {
                // A line between the zoom and the track heights.
                c.rect(
                    R::new(r.x - 4.0, r.y + 3.0, 1.0, r.h - 6.0),
                    Rgb::BLACK,
                    0.35,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_is_a_keymap_action_with_a_key() {
        for bt in RECORD.iter().chain(EDIT.iter()) {
            assert!(super::super::keymap::find(bt.id).is_some(), "{}", bt.id);
            assert!(press(bt).is_some(), "{}", bt.id);
        }
        let k = Keymap::default();
        assert_eq!(tip(&k, &RECORD[1]), "Zoom in (+ / =)");
        assert_eq!(tip(&k, &EDIT[2]), "FIT: the whole clip (Z)");
    }

    #[test]
    fn the_group_hugs_the_ruler_end_and_needs_room() {
        let ruler = R::new(232.0, 90.0, 1134.0, 26.0);
        let r = layout(ruler, &RECORD).unwrap();
        assert_eq!(r.len(), 6);
        assert!(ruler.right() - r[5].right() <= 6.5);
        for i in 1..r.len() {
            assert!(r[i].x >= r[i - 1].right() + GAP - 0.01);
        }
        // The track buttons stand apart.
        assert!(r[4].x - r[3].right() >= GROUP_GAP - 0.01);
        assert_eq!(hit(&r, r[2].cx(), r[2].cy()), Some(2));
        assert_eq!(hit(&r, ruler.x + 5.0, r[0].cy()), None);
        assert!(layout(R::new(0.0, 0.0, 400.0, 22.0), &EDIT).is_none());
        let e = layout(R::new(60.0, 40.0, 900.0, 22.0), &EDIT).unwrap();
        assert!(e.iter().all(|x| x.h >= 14.0 && x.bottom() <= 62.0));
    }
}

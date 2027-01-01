//! 1.17 mix: the named mix versions' buttons A, B, C in the Mix header
//! (every look: DEFAULT, COMPACT, CONSOLE).
//!
//! A click on a stored version recalls it (one undo step); on an empty
//! one it stores the mix as it is. A right click opens its menu: STORE
//! THE MIX HERE, NAME..., NOTE..., CLEAR, EXPORT ALL VERSIONS... The
//! name and the note are typed in the header (Enter keeps, Esc drops).
use super::view::Action;
use super::widgets as w;
use crate::ipc::ToEngine;
use crate::mixversions::{self as mv, SLOTS};
use crate::model::Project;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::gui::theme::Rgb;

/// What a version's menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerAct {
    Store(u8),
    Recall(u8),
    /// NAME... (false) or NOTE... (true): typed in the header.
    Edit(u8, bool),
    Clear(u8),
    ExportAll,
}

const BW: f32 = 22.0;
const GAP: f32 = 3.0;

/// The buttons' places after `x0` (the CONSOLE mode button's right end)
/// on the header line `hl`, and the room they take.
pub fn rects(hl: R, x0: f32) -> [R; SLOTS as usize] {
    let y = hl.y + 4.0;
    let h = hl.h - 8.0;
    std::array::from_fn(|k| R::new(x0 + 10.0 + k as f32 * (BW + GAP), y, BW, h))
}

pub fn width() -> f32 {
    10.0 + SLOTS as f32 * (BW + GAP)
}

/// The slot under (x, y).
pub fn hit(rs: &[R; SLOTS as usize], x: f32, y: f32) -> Option<u8> {
    rs.iter().position(|r| r.contains(x, y)).map(|k| k as u8)
}

/// What the buttons show (a full header draw when it changes).
pub fn look(p: &Project) -> u64 {
    let m = mv::of(p);
    let mut h = 17u64 + m.current.map_or(0, |c| c as u64 + 1) * 7;
    for v in &m.versions {
        h = h
            .wrapping_mul(31)
            .wrapping_add(v.slot as u64 + 1)
            .wrapping_add(v.name.len() as u64 * 131)
            .wrapping_add(v.note.len() as u64 * 977);
    }
    h
}

pub fn draw(
    c: &mut Canvas,
    rs: &[R; SLOTS as usize],
    p: &Project,
    hover: Option<u8>,
    pal: &Palette,
) {
    let m = mv::of(p);
    for (k, r) in rs.iter().enumerate() {
        let slot = k as u8;
        let stored = m.version(slot).is_some();
        let lit = stored && m.current == Some(slot);
        w::button(c, *r, pal, "", hover == Some(slot), lit);
        let col = if lit {
            pal.accent
        } else if stored {
            pal.text
        } else {
            pal.label
        };
        w::text_in(
            c,
            *r,
            Face::Sans,
            9.5,
            Align::Center,
            col,
            if stored { 1.0 } else { 0.55 },
            &mv::letter(slot).to_string(),
        );
        if stored {
            // A stored version: a dot under its letter.
            c.circle(r.cx(), r.bottom() - 3.0, 1.2, col, 0.9);
        }
    }
}

/// The hover text for version `slot`.
pub fn tip(p: &Project, slot: u8) -> String {
    let m = mv::of(p);
    match m.version(slot) {
        Some(v) => {
            let mut t = if v.name.trim().is_empty() {
                v.title()
            } else {
                format!("MIX {} {}", mv::letter(slot), v.name.trim())
            };
            if !v.note.is_empty() {
                t.push_str(": ");
                t.push_str(&v.note);
            }
            if m.current == Some(slot) {
                t.push_str(" (now)");
            }
            format!("{t} · click: hear it · right-click: store, name, note, clear, export all")
        }
        None => format!(
            "MIX {}: click to store the mix as it is · right-click: more",
            mv::letter(slot)
        ),
    }
}

/// Version `slot`'s menu.
pub fn menu_rows(p: &Project, slot: u8) -> Vec<super::menu::Row<super::inserts::MixAct>> {
    use super::inserts::MixAct::Version as V;
    use super::menu::Row;
    let m = mv::of(p);
    let l = mv::letter(slot);
    let stored = m.version(slot).is_some();
    let mut rows = Vec::new();
    if stored {
        rows.push(Row::item(format!("HEAR MIX {l}"), V(VerAct::Recall(slot))));
    }
    rows.push(Row::item(
        if stored {
            format!("STORE THE MIX AS {l} (REPLACE)")
        } else {
            format!("STORE THE MIX AS {l}")
        },
        V(VerAct::Store(slot)),
    ));
    rows.push(Row::when("NAME...", stored, V(VerAct::Edit(slot, false))));
    rows.push(Row::when("NOTE...", stored, V(VerAct::Edit(slot, true))));
    rows.push(Row::when("CLEAR", stored, V(VerAct::Clear(slot))));
    rows.push(Row::when(
        "EXPORT ALL VERSIONS...",
        !m.versions.is_empty(),
        V(VerAct::ExportAll),
    ));
    rows
}

thread_local! {
    /// NAME... or NOTE... picked in a menu: the header's field opens.
    static EDIT: std::cell::Cell<Option<(u8, bool)>> = const { std::cell::Cell::new(None) };
}

/// The field NAME... or NOTE... asked for (taken once).
pub fn take_edit() -> Option<(u8, bool)> {
    EDIT.with(|c| c.take())
}

pub fn act(a: VerAct, p: &Project, reqs: &super::app::Reqs, out: &mut Vec<Action>) {
    match a {
        VerAct::Store(slot) => out.push(Action::Send(ToEngine::StoreMix {
            slot,
            name: None,
            note: None,
        })),
        VerAct::Recall(slot) => out.push(Action::Send(ToEngine::RecallMix { slot })),
        VerAct::Edit(slot, note) => EDIT.with(|c| c.set(Some((slot, note)))),
        VerAct::Clear(slot) => {
            if let Some(op) = mv::clear_op(p, slot) {
                out.push(Action::Op(op));
                out.push(Action::Say(format!(
                    "MIX {} cleared (Ctrl+Z brings it back)",
                    mv::letter(slot)
                )));
            }
        }
        VerAct::ExportAll => {
            super::panels::open_on_versions();
            reqs.borrow_mut()
                .push(super::app::Req::Open(super::app::PanelKind::Export));
        }
    }
}

/// A click (button 1) or right click (3) on version `slot`: the action,
/// or None for the menu.
pub fn click(p: &Project, slot: u8, button: u8) -> Option<VerAct> {
    if button != 1 {
        return None;
    }
    Some(if mv::of(p).version(slot).is_some() {
        VerAct::Recall(slot)
    } else {
        VerAct::Store(slot)
    })
}

/// The text a field starts with, and the op its text makes.
pub fn edit_start(p: &Project, slot: u8, note: bool) -> String {
    mv::of(p)
        .version(slot)
        .map(|v| if note { v.note.clone() } else { v.name.clone() })
        .unwrap_or_default()
}

pub fn edit_op(p: &Project, slot: u8, note: bool, text: &str) -> Option<crate::ops::Op> {
    let t = text.trim();
    if note {
        mv::rename_op(p, slot, None, Some(t))
    } else {
        mv::rename_op(p, slot, Some(t), None)
    }
}

/// The label before a field.
pub fn edit_label(slot: u8, note: bool) -> String {
    format!(
        "{} OF MIX {}:",
        if note { "NOTE" } else { "NAME" },
        mv::letter(slot)
    )
}

/// The field's frame colour (the warm accent).
pub const FIELD_EDGE: Rgb = Rgb(236, 176, 64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_stores_an_empty_version_and_recalls_a_stored_one() {
        let mut p = Project::new("S");
        assert_eq!(click(&p, 1, 1), Some(VerAct::Store(1)));
        assert_eq!(click(&p, 1, 3), None, "a right click is the menu");
        let op = mv::store_op(&p, 1, Some("LOUD"), None);
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(click(&p, 1, 1), Some(VerAct::Recall(1)));
        let rows = menu_rows(&p, 1);
        assert_eq!(rows.len(), 6);
        assert!(tip(&p, 1).starts_with("MIX B LOUD"), "{}", tip(&p, 1));
        assert!(tip(&p, 0).contains("store"));
        // NAME... opens the header's field; its text names the version.
        let reqs: super::super::app::Reqs = Default::default();
        let mut out = Vec::new();
        act(VerAct::Edit(1, false), &p, &reqs, &mut out);
        assert_eq!(take_edit(), Some((1, false)));
        assert_eq!(take_edit(), None);
        assert_eq!(edit_start(&p, 1, false), "LOUD");
        let op = edit_op(&p, 1, false, " QUIET ").unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(mv::of(&p).version(1).unwrap().name, "QUIET");
        act(VerAct::ExportAll, &p, &reqs, &mut out);
        assert_eq!(reqs.borrow().len(), 1);
    }
}

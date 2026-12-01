//! Drawing helpers and the hit list shared by the app's pages: each draw
//! records where its controls are (with their action and help) and the
//! mouse uses that list; both run on the editor thread.
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::button;
use niruaudio::gui::theme::{Palette, Rgb};
use std::cell::RefCell;

/// Anything a click can do; each page handles its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// A command (`views::Cmd`).
    Cmd(u32),
    /// A text field.
    Field(crate::lab::fields::FieldId),
    /// A row of a list (the list is the page's).
    Row(u32, usize),
    /// A value with an index (a page's own meaning).
    Pick(u32, usize),
    /// A drag area (timeline, scroll bars, seek bars).
    Area(u32),
}

thread_local! {
    static HITS: RefCell<Vec<(u32, R, Act, &'static str)>> = const { RefCell::new(Vec::new()) };
    /// The text fields drawn, in order (for Tab).
    static ORDER: RefCell<Vec<(u32, crate::lab::fields::FieldId)>> = const { RefCell::new(Vec::new()) };
}

pub fn clear_hits(id: u32) {
    HITS.with(|h| h.borrow_mut().retain(|x| x.0 != id));
    ORDER.with(|h| h.borrow_mut().retain(|x| x.0 != id));
}

pub fn hit(id: u32, r: R, a: Act, help: &'static str) {
    HITS.with(|h| h.borrow_mut().push((id, r, a, help)));
    if let Act::Field(f) = a {
        ORDER.with(|o| o.borrow_mut().push((id, f)));
    }
}

pub fn find(id: u32, x: f32, y: f32) -> Option<(R, Act, &'static str)> {
    HITS.with(|h| {
        h.borrow()
            .iter()
            .rev()
            .find(|e| e.0 == id && e.1.contains(x, y))
            .map(|e| (e.1, e.2, e.3))
    })
}

/// Where a field was drawn last.
pub fn field_rect(f: crate::lab::fields::FieldId) -> Option<R> {
    HITS.with(|h| {
        h.borrow()
            .iter()
            .find(|e| e.2 == Act::Field(f))
            .map(|e| e.1)
    })
}

/// The fields in drawing order on the displays drawn last.
pub fn field_order() -> Vec<crate::lab::fields::FieldId> {
    ORDER.with(|o| o.borrow().iter().map(|x| x.1).collect())
}

pub fn ink(pal: &Palette) -> Rgb {
    pal.lcd_on
}

pub fn caption(c: &mut Canvas, x: f32, y: f32, pal: &Palette, text: &str) {
    c.text_spaced(
        Face::Sans,
        7.5,
        x,
        y,
        Align::Left,
        ink(pal),
        0.75,
        text,
        0.6,
    );
}

pub fn txt(c: &mut Canvas, x: f32, y: f32, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Sans, 9.5, x, y, Align::Left, ink(pal), a, text);
}

pub fn mono(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 9.0, x, y, align, ink(pal), a, text);
}

/// Text cut to fit `w`.
pub fn fit(c: &mut Canvas, text: &str, size: f32, w: f32) -> String {
    if c.text_width(Face::Sans, size, text, 0.0) <= w {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while !s.is_empty() && c.text_width(Face::Sans, size, &format!("{s}..."), 0.0) > w {
        s.pop();
    }
    format!("{s}...")
}

/// A button with a label and an optional lamp.
#[allow(clippy::too_many_arguments)]
pub fn btn(
    c: &mut Canvas,
    id: u32,
    r: R,
    pal: &Palette,
    label: &str,
    lit: bool,
    act: Act,
    help: &'static str,
) {
    button(c, r, pal, false, lit);
    if lit {
        c.circle(r.x + 8.0, r.cy(), 2.5, pal.led, 1.0);
    }
    c.text_spaced(
        Face::Sans,
        8.0,
        r.cx() + if lit { 4.0 } else { 0.0 },
        r.y + r.h * 0.5 - 5.0,
        Align::Center,
        pal.text,
        0.95,
        label,
        0.7,
    );
    hit(id, r, act, help);
}

/// A row of option buttons under a caption; returns the x after them.
#[allow(clippy::too_many_arguments)]
pub fn opt_row(
    c: &mut Canvas,
    id: u32,
    x: f32,
    y: f32,
    pal: &Palette,
    label: &str,
    items: &[(&str, bool, Act, &'static str)],
) -> f32 {
    if !label.is_empty() {
        caption(c, x, y, pal, label);
    }
    let mut bx = x;
    for (name, lit, act, help) in items {
        let w = 18.0 + c.text_width(Face::Sans, 8.0, name, 0.7);
        let w = w.max(40.0) + if *lit { 8.0 } else { 0.0 };
        btn(
            c,
            id,
            R::new(bx, y + 11.0, w, 20.0),
            pal,
            name,
            *lit,
            *act,
            help,
        );
        bx += w + 4.0;
    }
    bx
}

pub fn mmss(s: f64) -> String {
    let s = s.max(0.0);
    format!("{}:{:02}", (s / 60.0) as u32, (s % 60.0) as u32)
}

/// Minutes, seconds and CD frames ("3:05:12").
pub fn msf(s: f64) -> String {
    let f = (s.max(0.0) * 75.0).round() as u64;
    format!("{}:{:02}:{:02}", f / 4500, (f / 75) % 60, f % 75)
}

pub fn lufs(v: Option<f32>) -> String {
    match v {
        Some(x) if x > -70.0 => format!("{x:.1}"),
        _ => "--".into(),
    }
}

/// A small framed panel with a title.
pub fn panel(c: &mut Canvas, r: R, pal: &Palette, title: &str) {
    c.rrect_stroke(r, 3.0, ink(pal), 0.2, 1.0);
    if !title.is_empty() {
        caption(c, r.x + 8.0, r.y + 6.0, pal, title);
    }
}

//! A one-line text field for plugin displays: the editing model
//! ([`TextEdit`]) and its drawing ([`draw_text_field`]).
//!
//! A display keeps a `TextEdit` for the field being edited (in its own
//! state, e.g. a `Mutex` in a static), sets `Shared::text_focus` while it
//! edits, routes keys to it from `Plugin::display_key` and mouse presses
//! from `Plugin::display_mouse`, and draws it with `draw_text_field`. The
//! glyph positions are recorded while drawing, so placing the caret with
//! the mouse needs no fonts.
use super::canvas::{Align, Canvas, Face, R};
use super::keys::{Key, KeyEvent};
use super::theme::{Palette, Rgb};
use crate::shared::Shared;
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::time::Instant;

/// Space between the field's border and its text (logical pixels).
pub const PAD: f32 = 5.0;

/// What a key did to a field (`TextEdit::handle_key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditResult {
    /// Not a key for the field (Up, Down, Tab, Ctrl+other ...).
    Ignored,
    /// Taken without changing the text (caret moved, copied, paste asked).
    Handled,
    /// The text changed.
    Changed,
    /// Enter.
    Submit,
    /// Escape.
    Cancel,
}

impl EditResult {
    /// Whether the key was taken (anything but `Ignored`).
    pub fn consumed(self) -> bool {
        self != EditResult::Ignored
    }
}

/// The look of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FieldState<'a> {
    #[default]
    Normal,
    /// Amber border and the reason in a small line under the field.
    Warn(&'a str),
    /// Red border and the reason in a small line under the field.
    Error(&'a str),
}

/// The text of a field being edited: caret, selection, scroll.
///
/// Positions are char indices (not bytes). The selection runs from
/// `anchor` to `caret`; it is empty when they are equal.
#[derive(Clone, Debug)]
pub struct TextEdit {
    text: String,
    caret: usize,
    anchor: usize,
    /// The most characters the field takes.
    pub max_len: usize,
    /// Recorded by `draw_text_field`: the x of the text's start (canvas
    /// coordinates, unscrolled), the caret x of every position from 0 to
    /// the length (relative to the start) and the horizontal scroll.
    left: Cell<f32>,
    xs: RefCell<Vec<f32>>,
    scroll: Cell<f32>,
}

impl Default for TextEdit {
    fn default() -> Self {
        TextEdit::new("")
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether the caret is lit now: a blink of about 1 Hz shared by every
/// field. Put it in the display's look so the caret blinks
/// (`Editor::busy` asks for frames while `Shared::text_focus` is set).
pub fn caret_on() -> bool {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let t = EPOCH.get_or_init(Instant::now).elapsed().as_millis();
    (t / 530) % 2 == 0
}

impl TextEdit {
    /// A field holding `text`, the caret at its end, at most 1024 characters.
    pub fn new(text: &str) -> TextEdit {
        let mut t = TextEdit {
            text: String::new(),
            caret: 0,
            anchor: 0,
            max_len: 1024,
            left: Cell::new(0.0),
            xs: RefCell::new(Vec::new()),
            scroll: Cell::new(0.0),
        };
        t.set_text(text);
        t
    }

    /// The same with another maximum length (the text is cut to it).
    pub fn with_max_len(mut self, n: usize) -> TextEdit {
        self.max_len = n;
        let t = self.text.clone();
        self.set_text(&t);
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replace the text; the caret goes to the end, nothing is selected.
    pub fn set_text(&mut self, text: &str) {
        self.text = clean(text).chars().take(self.max_len).collect();
        self.caret = self.len();
        self.anchor = self.caret;
    }

    /// The length in characters.
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// The selection as (start, end), None when empty.
    pub fn selection(&self) -> Option<(usize, usize)> {
        if self.caret == self.anchor {
            None
        } else {
            Some((self.caret.min(self.anchor), self.caret.max(self.anchor)))
        }
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    fn byte(&self, i: usize) -> usize {
        self.text
            .char_indices()
            .nth(i)
            .map_or(self.text.len(), |(b, _)| b)
    }

    fn chars(&self) -> Vec<char> {
        self.text.chars().collect()
    }

    pub fn selected_text(&self) -> String {
        match self.selection() {
            Some((a, b)) => self.text[self.byte(a)..self.byte(b)].to_string(),
            None => String::new(),
        }
    }

    /// Put the caret at `i`; `extend` keeps the anchor (Shift).
    pub fn set_caret(&mut self, i: usize, extend: bool) {
        self.caret = i.min(self.len());
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// Select `a..b` (the caret at `b`).
    pub fn select(&mut self, a: usize, b: usize) {
        let n = self.len();
        self.anchor = a.min(n);
        self.caret = b.min(n);
    }

    pub fn select_all(&mut self) {
        self.select(0, self.len());
    }

    /// Select the word at position `i` (a double click).
    pub fn select_word_at(&mut self, i: usize) {
        let c = self.chars();
        let n = c.len();
        let i = i.min(n);
        let at_word = |k: usize| k < n && is_word(c[k]);
        let probe = if at_word(i) || i == 0 { i } else { i - 1 };
        if !at_word(probe) {
            self.set_caret(i, false);
            return;
        }
        let mut a = probe;
        while a > 0 && is_word(c[a - 1]) {
            a -= 1;
        }
        let mut b = probe;
        while b < n && is_word(c[b]) {
            b += 1;
        }
        self.select(a, b);
    }

    fn delete_range(&mut self, a: usize, b: usize) {
        let (ba, bb) = (self.byte(a), self.byte(b));
        self.text.replace_range(ba..bb, "");
        self.caret = a;
        self.anchor = a;
    }

    /// Delete the selection; false when nothing was selected.
    pub fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some((a, b)) => {
                self.delete_range(a, b);
                true
            }
            None => false,
        }
    }

    /// Type `s` at the caret, replacing the selection. Line breaks and
    /// tabs become spaces, other control characters are dropped, and the
    /// text is cut at `max_len`. Returns whether the text changed.
    pub fn insert(&mut self, s: &str) -> bool {
        let had = self.delete_selection();
        let room = self.max_len.saturating_sub(self.len());
        let add: String = clean(s).chars().take(room).collect();
        if add.is_empty() {
            return had;
        }
        let b = self.byte(self.caret);
        self.text.insert_str(b, &add);
        self.caret += add.chars().count();
        self.anchor = self.caret;
        true
    }

    /// Backspace: the selection, else the character before the caret
    /// (`word`: the word before it, Ctrl+Backspace).
    pub fn backspace(&mut self, word: bool) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.caret == 0 {
            return false;
        }
        let to = if word {
            self.word_left(self.caret)
        } else {
            self.caret - 1
        };
        self.delete_range(to, self.caret);
        true
    }

    /// Delete: the selection, else the character after the caret
    /// (`word`: the word after it).
    pub fn delete(&mut self, word: bool) -> bool {
        if self.delete_selection() {
            return true;
        }
        let n = self.len();
        if self.caret >= n {
            return false;
        }
        let to = if word {
            self.word_right(self.caret)
        } else {
            self.caret + 1
        };
        let from = self.caret;
        self.delete_range(from, to);
        true
    }

    fn word_left(&self, from: usize) -> usize {
        let c = self.chars();
        let mut i = from.min(c.len());
        while i > 0 && !is_word(c[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(c[i - 1]) {
            i -= 1;
        }
        i
    }

    fn word_right(&self, from: usize) -> usize {
        let c = self.chars();
        let n = c.len();
        let mut i = from.min(n);
        while i < n && !is_word(c[i]) {
            i += 1;
        }
        while i < n && is_word(c[i]) {
            i += 1;
        }
        i
    }

    /// Left: one character (`word`: to the start of the word); without
    /// `extend` a selection collapses to its start.
    pub fn left(&mut self, word: bool, extend: bool) {
        if !extend && !word {
            if let Some((a, _)) = self.selection() {
                self.set_caret(a, false);
                return;
            }
        }
        let to = if word {
            self.word_left(self.caret)
        } else {
            self.caret.saturating_sub(1)
        };
        self.set_caret(to, extend);
    }

    /// Right: one character (`word`: to the end of the word).
    pub fn right(&mut self, word: bool, extend: bool) {
        if !extend && !word {
            if let Some((_, b)) = self.selection() {
                self.set_caret(b, false);
                return;
            }
        }
        let to = if word {
            self.word_right(self.caret)
        } else {
            self.caret + 1
        };
        self.set_caret(to, extend);
    }

    pub fn home(&mut self, extend: bool) {
        self.set_caret(0, extend);
    }

    pub fn end(&mut self, extend: bool) {
        let n = self.len();
        self.set_caret(n, extend);
    }

    /// The selection, for Ctrl+C (None when nothing is selected).
    pub fn copy(&self) -> Option<String> {
        self.selection().map(|_| self.selected_text())
    }

    /// The selection, removed (Ctrl+X).
    pub fn cut(&mut self) -> Option<String> {
        let t = self.copy()?;
        self.delete_selection();
        Some(t)
    }

    /// Pasted text (as `insert`).
    pub fn paste(&mut self, s: &str) -> bool {
        self.insert(s)
    }

    /// The caret position nearest to `x` (canvas coordinates, as the
    /// field's rect was drawn; in `display_mouse` that is `rect.x + x`).
    /// Uses the glyph positions of the last draw.
    pub fn caret_from_x(&self, x: f32) -> usize {
        let n = self.len();
        let rel = x - self.left.get() + self.scroll.get();
        let xs = self.xs.borrow();
        if xs.len() != n + 1 {
            // Not drawn since the text changed: a rough guess.
            return ((rel / 6.0).round().max(0.0) as usize).min(n);
        }
        let mut best = 0;
        let mut d = f32::MAX;
        for (i, &p) in xs.iter().enumerate() {
            let e = (p - rel).abs();
            if e < d {
                d = e;
                best = i;
            }
        }
        best
    }

    /// A mouse press at `x`: place the caret (`extend`: Shift extends the
    /// selection; `double`: select the word).
    pub fn press(&mut self, x: f32, extend: bool, double: bool) {
        let i = self.caret_from_x(x);
        if double {
            self.select_word_at(i);
        } else {
            self.set_caret(i, extend);
        }
    }

    /// A drag to `x`: the selection follows.
    pub fn drag(&mut self, x: f32) {
        let i = self.caret_from_x(x);
        self.set_caret(i, true);
    }

    /// The x of caret position `i` in canvas coordinates (after the last
    /// draw), for a display that draws its own things next to the text.
    pub fn x_of(&self, i: usize) -> Option<f32> {
        let xs = self.xs.borrow();
        let p = *xs.get(i)?;
        Some(self.left.get() + p - self.scroll.get())
    }

    /// A value that changes when the field must be drawn again (text,
    /// caret, selection); add `caret_on()` for the blink.
    pub fn look(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.text.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
        h ^ ((self.caret as u64) << 20) ^ ((self.anchor as u64) << 40)
    }

    /// The editing keys, Ctrl+A/C/X/V, Shift+Insert, Ctrl+Insert,
    /// Shift+Delete and pastes. Copying and selecting also go to the X
    /// selections (CLIPBOARD for copy and cut, PRIMARY for a selection);
    /// Ctrl+V asks for the clipboard (`Shared::request_paste`), which
    /// arrives later as a `KeyEvent` with `paste`.
    pub fn handle_key(&mut self, ev: &KeyEvent, shared: &Shared) -> EditResult {
        use EditResult::*;
        if let Some(p) = &ev.paste {
            return if self.insert(p) { Changed } else { Handled };
        }
        let before = self.selection();
        let r = match ev.key {
            Some(Key::Left) => {
                self.left(ev.ctrl, ev.shift);
                Handled
            }
            Some(Key::Right) => {
                self.right(ev.ctrl, ev.shift);
                Handled
            }
            Some(Key::Home) => {
                self.home(ev.shift);
                Handled
            }
            Some(Key::End) => {
                self.end(ev.shift);
                Handled
            }
            Some(Key::Backspace) => {
                if self.backspace(ev.ctrl) {
                    Changed
                } else {
                    Handled
                }
            }
            Some(Key::Delete) if ev.shift => match self.cut() {
                Some(t) => {
                    shared.set_clipboard(&t, false);
                    Changed
                }
                None => Handled,
            },
            Some(Key::Delete) => {
                if self.delete(ev.ctrl) {
                    Changed
                } else {
                    Handled
                }
            }
            Some(Key::Insert) if ev.shift => {
                shared.request_paste(false);
                Handled
            }
            Some(Key::Insert) if ev.ctrl => {
                if let Some(t) = self.copy() {
                    shared.set_clipboard(&t, false);
                }
                Handled
            }
            Some(Key::Enter) => Submit,
            Some(Key::Escape) => Cancel,
            Some(_) => Ignored,
            None => {
                if ev.ctrl_letter('a') {
                    self.select_all();
                    Handled
                } else if ev.ctrl_letter('c') {
                    if let Some(t) = self.copy() {
                        shared.set_clipboard(&t, false);
                    }
                    Handled
                } else if ev.ctrl_letter('x') {
                    match self.cut() {
                        Some(t) => {
                            shared.set_clipboard(&t, false);
                            Changed
                        }
                        None => Handled,
                    }
                } else if ev.ctrl_letter('v') {
                    shared.request_paste(false);
                    Handled
                } else if ev.ctrl || ev.alt {
                    Ignored
                } else if let Some(t) = &ev.text {
                    if self.insert(t) {
                        Changed
                    } else {
                        Handled
                    }
                } else {
                    Ignored
                }
            }
        };
        let after = self.selection();
        if after.is_some() && after != before {
            shared.set_clipboard(&self.selected_text(), true);
        }
        r
    }

    /// After a mouse selection (button released): the selection goes to
    /// PRIMARY, as X apps do.
    pub fn release(&self, shared: &Shared) {
        if self.has_selection() {
            shared.set_clipboard(&self.selected_text(), true);
        }
    }
}

/// Text for one line: breaks and tabs as spaces, no control characters.
fn clean(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\n' | '\t' => Some(' '),
            '\r' => None,
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// The text size used in a field of height `h`.
pub fn field_text_size(h: f32) -> f32 {
    ((h - 4.0) * 0.72).clamp(7.0, 13.0)
}

/// The amber of a field with a warning.
pub const WARN_AMBER: Rgb = Rgb(236, 176, 64);

fn intersect(a: R, b: Option<R>) -> R {
    match b {
        None => a,
        Some(b) => {
            let x0 = a.x.max(b.x);
            let y0 = a.y.max(b.y);
            let x1 = a.right().min(b.right());
            let y1 = a.bottom().min(b.bottom());
            R::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
        }
    }
}

/// Draw a text field in `r` in the kit's glass look: the text in mixed
/// case (Face::Sans), and when `edit` is given its selection and, when
/// `focused` and `caret_on`, the caret; without `edit` it shows `value`.
/// `Warn` and `Error` colour the border and put their reason in a small
/// line under `r` (leave about 11 logical pixels below the field).
#[allow(clippy::too_many_arguments)]
pub fn draw_text_field(
    c: &mut Canvas,
    r: R,
    edit: Option<&TextEdit>,
    value: &str,
    focused: bool,
    caret_on: bool,
    state: FieldState,
    pal: &Palette,
) {
    let ink = pal.lcd_on;
    let fill = pal.lcd_bg.mix(ink, if focused { 0.08 } else { 0.04 });
    c.rrect(r, 2.5, fill, 1.0);
    let (border, alpha, width, reason) = match state {
        FieldState::Normal => (ink, if focused { 0.75 } else { 0.28 }, 1.0, None),
        FieldState::Warn(t) => (WARN_AMBER, 0.9, 1.2, Some(t)),
        FieldState::Error(t) => (pal.warn, 1.0, 1.4, Some(t)),
    };
    c.rrect_stroke(r, 2.5, border, alpha, width);
    let size = field_text_size(r.h);
    let inner = R::new(r.x + PAD, r.y + 1.0, (r.w - 2.0 * PAD).max(0.0), r.h - 2.0);
    let ty = r.cy() - size * 0.62;
    let saved = c.clip;
    c.clip = Some(intersect(inner.grow(1.0), saved));
    match edit {
        Some(e) => {
            // Glyph positions, for the mouse and the scroll.
            let mut xs = Vec::with_capacity(e.len() + 1);
            let mut x = 0.0;
            xs.push(0.0);
            let mut buf = [0u8; 4];
            for ch in e.text.chars() {
                x += c.text_width(Face::Sans, size, ch.encode_utf8(&mut buf), 0.0);
                xs.push(x);
            }
            let total = x;
            let avail = inner.w;
            let caret_x = xs[e.caret.min(xs.len() - 1)];
            let mut scroll = e.scroll.get();
            if total <= avail {
                scroll = 0.0;
            } else {
                if caret_x - scroll > avail - 1.0 {
                    scroll = caret_x - avail + 1.0;
                }
                if caret_x - scroll < 0.0 {
                    scroll = caret_x;
                }
                scroll = scroll.clamp(0.0, total - avail + 1.0);
            }
            e.scroll.set(scroll);
            e.left.set(inner.x);
            let x0 = inner.x - scroll;
            if let Some((a, b)) = e.selection() {
                let sa = x0 + xs[a];
                let sb = x0 + xs[b];
                c.rect(
                    R::new(sa, r.y + 3.0, sb - sa, r.h - 6.0),
                    ink,
                    if focused { 0.32 } else { 0.16 },
                );
            }
            c.text(Face::Sans, size, x0, ty, Align::Left, ink, 1.0, &e.text);
            if focused && caret_on {
                let cx = (x0 + caret_x).round() + 0.5;
                c.line(cx, r.y + 3.0, cx, r.bottom() - 3.0, ink, 0.95, 1.0);
            }
            *e.xs.borrow_mut() = xs;
        }
        None => {
            c.text(Face::Sans, size, inner.x, ty, Align::Left, ink, 0.92, value);
        }
    }
    c.clip = saved;
    if let Some(t) = reason {
        if !t.is_empty() {
            c.text(
                Face::Sans,
                7.5,
                r.x + 2.0,
                r.bottom() + 1.5,
                Align::Left,
                border,
                0.95,
                t,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::canvas::Fonts;
    use crate::gui::keys::Key;
    use crate::param::ParamInfo;
    use tiny_skia::Pixmap;

    static NO_PARAMS: [ParamInfo; 0] = [];

    fn shared() -> Shared {
        Shared::new(&NO_PARAMS)
    }

    fn key(k: Key, shift: bool, ctrl: bool) -> KeyEvent {
        KeyEvent {
            key: Some(k),
            shift,
            ctrl,
            ..Default::default()
        }
    }

    #[test]
    fn insert_and_delete_multibyte() {
        let mut e = TextEdit::new("Åsa ÄÖ ö");
        assert_eq!(e.len(), 8);
        assert_eq!(e.caret(), 8);
        assert!(e.backspace(false));
        assert_eq!(e.text(), "Åsa ÄÖ ");
        e.home(false);
        assert!(e.delete(false));
        assert_eq!(e.text(), "sa ÄÖ ");
        e.set_caret(4, false);
        assert!(e.insert("ü"));
        assert_eq!(e.text(), "sa ÄüÖ ");
        assert_eq!(e.caret(), 5);
        let mut e = TextEdit::new("Åsa ÄÖ ö");
        e.set_caret(5, false);
        e.insert("é");
        assert_eq!(e.text(), "Åsa ÄéÖ ö");
        assert_eq!(e.caret(), 6);
        // Backspace at the start and Delete at the end do nothing.
        let mut e = TextEdit::new("ö");
        e.home(false);
        assert!(!e.backspace(false));
        e.end(false);
        assert!(!e.delete(false));
    }

    #[test]
    fn selection_is_replaced_and_read() {
        let mut e = TextEdit::new("Åsa ÄÖ ö");
        e.select(4, 6);
        assert_eq!(e.selected_text(), "ÄÖ");
        assert_eq!(e.selection(), Some((4, 6)));
        assert!(e.insert("xyz"));
        assert_eq!(e.text(), "Åsa xyz ö");
        assert_eq!(e.caret(), 7);
        assert!(!e.has_selection());
        // Shift+Left selects backwards; typing replaces it.
        e.left(false, true);
        e.left(false, true);
        assert_eq!(e.selected_text(), "yz");
        e.insert("Ö");
        assert_eq!(e.text(), "Åsa xÖ ö");
        // Left without Shift collapses a selection to its start.
        e.select(1, 3);
        e.left(false, false);
        assert_eq!((e.caret(), e.selection()), (1, None));
        e.select(1, 3);
        e.right(false, false);
        assert_eq!((e.caret(), e.selection()), (3, None));
        e.select_all();
        assert_eq!(e.selected_text(), "Åsa xÖ ö");
        assert!(e.backspace(false));
        assert!(e.is_empty());
    }

    #[test]
    fn word_moves_and_word_deletes() {
        let mut e = TextEdit::new("Åsa ÄÖ, ö-ljud");
        e.left(true, false);
        assert_eq!(e.caret(), 10); // start of "ljud"
        e.left(true, false);
        assert_eq!(e.caret(), 8); // "ö"
        e.left(true, false);
        assert_eq!(e.caret(), 4); // "ÄÖ"
        e.right(true, false);
        assert_eq!(e.caret(), 6); // after "ÄÖ"
        e.right(true, true);
        assert_eq!(e.selected_text(), ", ö");
        e.set_caret(6, false);
        assert!(e.backspace(true));
        assert_eq!(e.text(), "Åsa , ö-ljud");
        e.home(false);
        assert!(e.delete(true));
        assert_eq!(e.text(), " , ö-ljud");
        e.select_word_at(7);
        assert_eq!(e.selected_text(), "ljud");
        e.select_word_at(3);
        assert_eq!(e.selected_text(), "ö");
    }

    #[test]
    fn max_length_and_control_characters() {
        let mut e = TextEdit::new("").with_max_len(5);
        assert!(e.insert("Åsa\tÄÖ ö"));
        assert_eq!(e.text(), "Åsa Ä");
        assert!(!e.insert("x"));
        e.select(0, 2);
        assert!(e.insert("abc\r\n"));
        assert_eq!(e.text(), "aba Ä");
        let e = TextEdit::new("abcdefgh").with_max_len(3);
        assert_eq!(e.text(), "abc");
        let mut e = TextEdit::new("");
        e.insert("a\u{7}b");
        assert_eq!(e.text(), "ab");
    }

    #[test]
    fn keys_clipboard_and_paste() {
        let s = shared();
        let mut e = TextEdit::new("Åsa ÄÖ ö");
        assert_eq!(
            e.handle_key(&key(Key::Home, false, false), &s),
            EditResult::Handled
        );
        assert_eq!(
            e.handle_key(&key(Key::Right, true, true), &s),
            EditResult::Handled
        );
        assert_eq!(e.selected_text(), "Åsa");
        // A selection goes to PRIMARY.
        assert_eq!(s.take_clipboard(), vec![(true, "Åsa".to_string())]);
        let ctrl = |c: &str| KeyEvent {
            text: Some(c.into()),
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(e.handle_key(&ctrl("c"), &s), EditResult::Handled);
        assert_eq!(s.take_clipboard(), vec![(false, "Åsa".to_string())]);
        assert_eq!(e.handle_key(&ctrl("x"), &s), EditResult::Changed);
        assert_eq!(e.text(), " ÄÖ ö");
        assert_eq!(s.take_clipboard(), vec![(false, "Åsa".to_string())]);
        assert_eq!(e.handle_key(&ctrl("v"), &s), EditResult::Handled);
        assert_eq!(s.take_paste_request(), Some(false));
        assert_eq!(
            e.handle_key(&KeyEvent::paste("Lisa"), &s),
            EditResult::Changed
        );
        assert_eq!(e.text(), "Lisa ÄÖ ö");
        assert_eq!(e.handle_key(&ctrl("A"), &s), EditResult::Handled);
        assert_eq!(e.selected_text(), "Lisa ÄÖ ö");
        let _ = s.take_clipboard();
        assert_eq!(e.handle_key(&KeyEvent::text("Ö"), &s), EditResult::Changed);
        assert_eq!(e.text(), "Ö");
        assert_eq!(e.handle_key(&ctrl("q"), &s), EditResult::Ignored);
        assert_eq!(
            e.handle_key(&key(Key::Up, false, false), &s),
            EditResult::Ignored
        );
        assert_eq!(
            e.handle_key(&key(Key::Enter, false, false), &s),
            EditResult::Submit
        );
        assert_eq!(
            e.handle_key(&key(Key::Escape, false, false), &s),
            EditResult::Cancel
        );
        assert_eq!(
            e.handle_key(&key(Key::Backspace, false, false), &s),
            EditResult::Changed
        );
        assert_eq!(
            e.handle_key(&key(Key::Backspace, false, false), &s),
            EditResult::Handled
        );
    }

    #[test]
    fn caret_from_x_uses_the_drawn_glyphs() {
        let mut pm = Pixmap::new(400, 60).expect("pixmap");
        let mut fonts = Fonts::new();
        let pal =
            crate::gui::theme::Palette::from_theme(&crate::gui::theme::resolve("auto").colors);
        let e = TextEdit::new("Åsa ÄÖ ö");
        let r = R::new(10.0, 10.0, 180.0, 18.0);
        {
            let mut c = Canvas::new(&mut pm, 2.0, &mut fonts);
            draw_text_field(
                &mut c,
                r,
                Some(&e),
                "",
                true,
                true,
                FieldState::Normal,
                &pal,
            );
        }
        // Every recorded position maps back to its own index.
        for i in 0..=e.len() {
            let x = e.x_of(i).expect("drawn");
            assert_eq!(e.caret_from_x(x), i, "position {i}");
        }
        assert_eq!(e.caret_from_x(-50.0), 0);
        assert_eq!(e.caret_from_x(1000.0), e.len());
        // A click and a drag select.
        let mut e2 = e.clone();
        e2.press(e.x_of(1).unwrap_or(0.0) + 0.4, false, false);
        e2.drag(e.x_of(3).unwrap_or(0.0));
        assert_eq!(e2.selected_text(), "sa");
        e2.press(e.x_of(5).unwrap_or(0.0), false, true);
        assert_eq!(e2.selected_text(), "ÄÖ");
    }

    #[test]
    fn long_text_scrolls_to_the_caret() {
        let mut pm = Pixmap::new(200, 40).expect("pixmap");
        let mut fonts = Fonts::new();
        let pal =
            crate::gui::theme::Palette::from_theme(&crate::gui::theme::resolve("auto").colors);
        let mut e = TextEdit::new(&"Åsa ÄÖ ö ".repeat(12));
        let r = R::new(0.0, 0.0, 80.0, 18.0);
        let draw = |e: &TextEdit, pm: &mut Pixmap, fonts: &mut Fonts| {
            let mut c = Canvas::new(pm, 1.0, fonts);
            draw_text_field(
                &mut c,
                r,
                Some(e),
                "",
                true,
                true,
                FieldState::Error("too long"),
                &pal,
            );
        };
        draw(&e, &mut pm, &mut fonts);
        let cx = e.x_of(e.caret()).unwrap_or(-1.0);
        assert!(
            cx > r.x && cx <= r.right(),
            "caret visible at the end: {cx}"
        );
        e.home(false);
        draw(&e, &mut pm, &mut fonts);
        assert_eq!(e.x_of(0), Some(r.x + PAD));
    }
}

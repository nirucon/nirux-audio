//! A context menu for every view (a right click on a clip, on notes, on
//! empty space): rows with the key that does the same beside them,
//! separators, submenus that open to the side, rows of value chips
//! (strength, velocity, gain, fade length) and a grid of colours. Mouse
//! and keys: Up/Down through the rows, Left/Right through the chips or
//! into and out of a submenu, Return picks, Escape closes (a submenu
//! first). It looks like the track menu and stays inside the window;
//! while open it is marked `w::on_top` so meters and the playhead never
//! paint over it. A menu taller than the window (1.6.3) scrolls: the
//! wheel, the arrows at its top and bottom, or the keys moving past the
//! last row shown.
use super::widgets as w;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};

/// One row of a menu.
#[derive(Clone, Debug)]
pub enum Row<A> {
    /// A choice: its label, the key that does it ("" none), what it does
    /// (None: greyed out) and a tick (an on/off state shown).
    Item {
        label: String,
        key: String,
        act: Option<A>,
        tick: bool,
    },
    /// A line between groups.
    Sep,
    /// A row that opens more rows beside it.
    Sub { label: String, rows: Vec<Row<A>> },
    /// A label and a row of values to pick from (`on`: the current).
    Chips {
        label: String,
        chips: Vec<(String, A)>,
        on: Option<usize>,
    },
    /// The palette as swatches (index k is `w::track_color(k)`).
    Swatches { acts: Vec<A>, on: Option<usize> },
}

impl<A> Row<A> {
    pub fn item(label: impl Into<String>, act: A) -> Row<A> {
        Row::Item {
            label: label.into(),
            key: String::new(),
            act: Some(act),
            tick: false,
        }
    }

    /// A greyed-out row (it shows what could be done, but not here).
    pub fn off(label: impl Into<String>) -> Row<A> {
        Row::Item {
            label: label.into(),
            key: String::new(),
            act: None,
            tick: false,
        }
    }

    /// `act` when `on`, greyed out otherwise.
    pub fn when(label: impl Into<String>, on: bool, act: A) -> Row<A> {
        if on {
            Row::item(label, act)
        } else {
            Row::off(label)
        }
    }

    /// The same row with the key that does it shown at the right.
    pub fn key(mut self, k: impl Into<String>) -> Row<A> {
        if let Row::Item { key, .. } = &mut self {
            *key = k.into();
        }
        self
    }

    /// The same row with a tick (an on/off state that is on).
    pub fn ticked(mut self, on: bool) -> Row<A> {
        if let Row::Item { tick, .. } = &mut self {
            *tick = on;
        }
        self
    }

    pub fn sub(label: impl Into<String>, rows: Vec<Row<A>>) -> Row<A> {
        Row::Sub {
            label: label.into(),
            rows,
        }
    }

    pub fn chips(label: impl Into<String>, chips: Vec<(String, A)>, on: Option<usize>) -> Row<A> {
        Row::Chips {
            label: label.into(),
            chips,
            on,
        }
    }

    fn height(&self) -> f32 {
        match self {
            Row::Item { .. } | Row::Sub { .. } => ROW,
            Row::Sep => SEP,
            Row::Chips { .. } => CHIPS,
            Row::Swatches { acts, .. } => {
                acts.len().div_ceil(PER_ROW) as f32 * (SW + GAP) - GAP + 8.0
            }
        }
    }

    /// The row takes the highlight (a separator or a greyed row does not).
    fn takes(&self) -> bool {
        match self {
            Row::Item { act, .. } => act.is_some(),
            Row::Sep => false,
            Row::Sub { rows, .. } => !rows.is_empty(),
            Row::Chips { chips, .. } => !chips.is_empty(),
            Row::Swatches { acts, .. } => !acts.is_empty(),
        }
    }

    /// Columns of a chip or swatch row (1 for the rest).
    fn cols(&self) -> usize {
        match self {
            Row::Chips { chips, .. } => chips.len(),
            Row::Swatches { acts, .. } => acts.len(),
            _ => 1,
        }
    }
}

/// Where the highlight is: a row, and a column in a chip or swatch row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub row: usize,
    pub col: usize,
}

/// What an event did to the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Out<A> {
    /// Still open.
    Keep,
    /// Closed without a choice.
    Close,
    /// Closed with a choice.
    Pick(A),
}

const ROW: f32 = 22.0;
const SEP: f32 = 7.0;
const CHIPS: f32 = 26.0;
const PAD: f32 = 4.0;
const SW: f32 = 18.0;
const GAP: f32 = 4.0;
const PER_ROW: usize = 8;
/// The chip row's label column.
const CHIP_LABEL: f32 = 74.0;
/// 1.6.3: the scroll arrows' strip at the top and the bottom of a menu
/// that does not fit.
const ARROW: f32 = 12.0;
/// Rows a wheel step or an arrow click scrolls.
const SCROLL_ROWS: usize = 3;

pub struct Menu<A> {
    pub rows: Vec<Row<A>>,
    pub at: R,
    pub hover: Option<Pos>,
    /// The submenu open (from row `.0`).
    pub sub: Option<(usize, Box<Menu<A>>)>,
    /// Where it must stay.
    bounds: R,
    /// A title above the rows ("" none).
    pub title: String,
    /// 1.6.3: the first row shown (a menu taller than the window).
    first: usize,
}

/// The width a menu of these rows wants (labels and keys at the menu's
/// sizes; a guess from the character count, without a canvas).
fn want_width<A>(rows: &[Row<A>], title: &str) -> f32 {
    let chars = |s: &str| s.chars().count() as f32;
    let mut wd: f32 = 120.0f32.max(chars(title) * 6.4 + 24.0);
    for r in rows {
        let need = match r {
            Row::Item { label, key, .. } => {
                chars(label) * 6.6
                    + if key.is_empty() {
                        0.0
                    } else {
                        chars(key) * 5.6 + 18.0
                    }
                    + 32.0
            }
            Row::Sub { label, .. } => chars(label) * 6.6 + 44.0,
            Row::Chips { chips, .. } => {
                CHIP_LABEL
                    + chips
                        .iter()
                        .map(|(c, _)| (chars(c) * 6.0 + 12.0).max(26.0) + 3.0)
                        .sum::<f32>()
                    + 12.0
            }
            Row::Swatches { acts, .. } => {
                PAD * 2.0 + acts.len().min(PER_ROW) as f32 * (SW + GAP) + 12.0
            }
            Row::Sep => 0.0,
        };
        wd = wd.max(need);
    }
    wd.ceil()
}

thread_local! {
    /// 1.6.5 ui: the room a menu may use in the window being handled (the
    /// window under the top bar and over the status line). A view passes
    /// its own rectangle as the bounds; a menu opened in a small view (the
    /// Edit panel under Record) may still use the room around it, so it
    /// opens where it fits instead of scrolling.
    static ROOM: std::cell::Cell<Option<R>> = const { std::cell::Cell::new(None) };
}

/// Set the room menus may use (the window's views area), or none.
pub fn set_room(r: Option<R>) {
    ROOM.with(|c| c.set(r));
}

/// The bounds a menu opened with `bounds` uses: the window's room when
/// `bounds` lies inside it (a view's rectangle), else `bounds` as given.
pub fn room(bounds: R) -> R {
    match ROOM.with(|c| c.get()) {
        Some(room)
            if bounds.x >= room.x - 0.5
                && bounds.y >= room.y - 0.5
                && bounds.right() <= room.right() + 0.5
                && bounds.bottom() <= room.bottom() + 0.5 =>
        {
            room
        }
        _ => bounds,
    }
}

/// Where a menu `w` by `h` opened at (x, y) goes inside `b` (1.6.5 ui):
/// down and right of the pointer when it fits, else up from the pointer
/// when that fits, else moved up just enough; at the side the same.
pub fn place(x: f32, y: f32, w: f32, h: f32, b: R, flip: bool) -> (f32, f32) {
    let x = if x + w <= b.right() - 2.0 || !flip {
        x
    } else if x - w - 4.0 >= b.x + 2.0 {
        x - w - 4.0
    } else {
        x
    };
    let y = if y + h <= b.bottom() - 2.0 || !flip {
        y
    } else if y - h - 4.0 >= b.y + 2.0 {
        y - h - 4.0
    } else {
        y
    };
    (
        x.min(b.right() - w - 2.0).max(b.x + 2.0),
        y.min(b.bottom() - h - 2.0).max(b.y + 2.0),
    )
}

impl<A: Clone> Menu<A> {
    /// A menu of `rows` at (x, y), kept inside `bounds` (or the window's
    /// room around them, see `room`).
    pub fn open(rows: Vec<Row<A>>, x: f32, y: f32, bounds: R) -> Menu<A> {
        Self::titled("", rows, x, y, bounds)
    }

    pub fn titled(title: &str, rows: Vec<Row<A>>, x: f32, y: f32, bounds: R) -> Menu<A> {
        Self::placed(title, rows, x, y, room(bounds), true)
    }

    fn placed(title: &str, rows: Vec<Row<A>>, x: f32, y: f32, bounds: R, flip: bool) -> Menu<A> {
        let wd = want_width(&rows, title).min(bounds.w - 4.0);
        let th = if title.is_empty() { 0.0 } else { 18.0 };
        let h = (PAD * 2.0 + th + rows.iter().map(|r| r.height()).sum::<f32>()).min(bounds.h - 4.0);
        let (x, y) = place(x, y, wd, h, bounds, flip);
        Menu {
            rows,
            at: R::new(x.round(), y.round(), wd, h),
            hover: None,
            sub: None,
            bounds,
            title: title.to_string(),
            first: 0,
        }
    }

    fn title_h(&self) -> f32 {
        if self.title.is_empty() {
            0.0
        } else {
            18.0
        }
    }

    /// 1.6.3: the rows do not all fit; the menu scrolls.
    pub fn scrolls(&self) -> bool {
        PAD * 2.0 + self.title_h() + self.rows.iter().map(|r| r.height()).sum::<f32>()
            > self.at.h + 0.5
    }

    /// Where the rows are shown (between the scroll arrows when it
    /// scrolls).
    fn area(&self) -> R {
        let arrow = if self.scrolls() { ARROW } else { 0.0 };
        let top = self.at.y + PAD + self.title_h() + arrow;
        R::new(
            self.at.x,
            top,
            self.at.w,
            (self.at.bottom() - PAD - arrow - top).max(0.0),
        )
    }

    fn top(&self) -> f32 {
        self.area().y
    }

    /// The rectangle of row `i` (above or below the area when it is
    /// scrolled out of sight).
    pub fn row_rect(&self, i: usize) -> R {
        let h = |a: usize, b: usize| self.rows[a..b].iter().map(|r| r.height()).sum::<f32>();
        let y = if i >= self.first {
            self.top() + h(self.first, i)
        } else {
            self.top() - h(i, self.first)
        };
        R::new(
            self.at.x + PAD,
            y,
            self.at.w - PAD * 2.0,
            self.rows[i].height(),
        )
    }

    /// Row `i` is shown whole.
    pub fn row_shown(&self, i: usize) -> bool {
        let r = self.row_rect(i);
        let a = self.area();
        r.y >= a.y - 0.01 && r.bottom() <= a.bottom() + 0.01
    }

    /// The first row shown when the menu is scrolled to its end.
    fn last_first(&self) -> usize {
        let room = self.area().h + 0.01;
        let mut used = 0.0;
        let mut f = self.rows.len();
        while f > 0 && used + self.rows[f - 1].height() <= room {
            used += self.rows[f - 1].height();
            f -= 1;
        }
        f.min(self.rows.len().saturating_sub(1))
    }

    /// Scroll by `d` rows (up when negative); true when it moved.
    pub fn scroll_by(&mut self, d: i32) -> bool {
        if !self.scrolls() {
            return false;
        }
        let f = (self.first as i32 + d).clamp(0, self.last_first() as i32) as usize;
        if f == self.first {
            return false;
        }
        self.first = f;
        // The submenu belonged to a row that moved.
        self.sub = None;
        true
    }

    /// The wheel over the menu (`dy` > 0 is up): true when something
    /// moved. A submenu under the pointer scrolls first.
    pub fn wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        if let Some((_, s)) = &mut self.sub {
            if s.contains(x, y) {
                return s.wheel(x, y, dy);
            }
        }
        if !self.at.contains(x, y) || dy == 0.0 {
            return false;
        }
        let d = if dy > 0.0 { -1 } else { 1 } * SCROLL_ROWS as i32;
        self.scroll_by(d)
    }

    /// Scroll so that row `i` is shown.
    fn show_row(&mut self, i: usize) {
        if !self.scrolls() {
            return;
        }
        while i < self.first && self.scroll_by(-1) {}
        while !self.row_shown(i) && i > self.first && self.scroll_by(1) {}
    }

    /// The scroll arrows (top, bottom) of a menu that scrolls.
    fn arrows(&self) -> Option<(R, R)> {
        if !self.scrolls() {
            return None;
        }
        let a = self.area();
        Some((
            R::new(self.at.x, a.y - ARROW, self.at.w, ARROW),
            R::new(self.at.x, a.bottom(), self.at.w, ARROW),
        ))
    }

    /// The rectangle of column `k` of a chip or swatch row `i`.
    pub fn cell_rect(&self, i: usize, k: usize) -> R {
        let r = self.row_rect(i);
        match &self.rows[i] {
            Row::Chips { chips, .. } => {
                let x0 = r.x + CHIP_LABEL;
                let n = chips.len().max(1) as f32;
                let cw = ((r.right() - 4.0 - x0 - (n - 1.0) * 3.0) / n).max(10.0);
                R::new(x0 + k as f32 * (cw + 3.0), r.y + 3.0, cw, r.h - 6.0)
            }
            Row::Swatches { .. } => {
                let (row, col) = (k / PER_ROW, k % PER_ROW);
                R::new(
                    r.x + 6.0 + col as f32 * (SW + GAP),
                    r.y + 4.0 + row as f32 * (SW + GAP),
                    SW,
                    SW,
                )
            }
            _ => r,
        }
    }

    /// Every rectangle the menu (and its submenus) covers.
    pub fn rects(&self) -> Vec<R> {
        let mut v = vec![self.at];
        if let Some((_, s)) = &self.sub {
            v.extend(s.rects());
        }
        v
    }

    /// The point is on the menu or a submenu.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rects().iter().any(|r| r.contains(x, y))
    }

    pub fn pos_at(&self, x: f32, y: f32) -> Option<Pos> {
        if !self.at.contains(x, y) {
            return None;
        }
        let i =
            (0..self.rows.len()).find(|&i| self.row_shown(i) && self.row_rect(i).contains(x, y))?;
        if !self.rows[i].takes() {
            return None;
        }
        match &self.rows[i] {
            Row::Chips { .. } => (0..self.rows[i].cols())
                .find(|&k| self.cell_rect(i, k).grow(1.5).contains(x, y))
                .map(|col| Pos { row: i, col }),
            Row::Swatches { .. } => (0..self.rows[i].cols())
                .find(|&k| self.cell_rect(i, k).grow(GAP * 0.5).contains(x, y))
                .map(|col| Pos { row: i, col }),
            _ => Some(Pos { row: i, col: 0 }),
        }
    }

    /// Open the submenu of row `i` beside it.
    fn open_sub(&mut self, i: usize) {
        if matches!(&self.sub, Some((j, _)) if *j == i) {
            return;
        }
        let Row::Sub { rows, .. } = &self.rows[i] else {
            return;
        };
        let rr = self.row_rect(i);
        // A submenu lines up with its row (moved up when it must), never
        // flipped above it.
        let mut m = Menu::placed("", rows.clone(), 0.0, rr.y - PAD, self.bounds, false);
        // To the right, or to the left when there is no room.
        let right = self.at.right() + 1.0;
        let x = if right + m.at.w <= self.bounds.right() - 2.0 {
            right
        } else {
            (self.at.x - m.at.w - 1.0).max(self.bounds.x + 2.0)
        };
        m.at.x = x;
        self.sub = Some((i, Box::new(m)));
    }

    /// The mouse moved: true when something changed (draw again).
    pub fn hover_at(&mut self, x: f32, y: f32) -> bool {
        if let Some((_, s)) = &mut self.sub {
            if s.contains(x, y) {
                return s.hover_at(x, y);
            }
        }
        let p = self.pos_at(x, y);
        let mut changed = p != self.hover;
        if p.is_some() || self.at.contains(x, y) {
            self.hover = p;
        }
        match p.map(|p| p.row) {
            Some(i) if matches!(self.rows[i], Row::Sub { .. }) => {
                let was = self.sub.as_ref().map(|s| s.0);
                self.open_sub(i);
                changed |= was != Some(i);
            }
            Some(_) => {
                changed |= self.sub.take().is_some();
            }
            None => {}
        }
        changed
    }

    fn choose(&mut self, p: Pos) -> Out<A> {
        match &self.rows[p.row] {
            Row::Item { act: Some(a), .. } => Out::Pick(a.clone()),
            Row::Chips { chips, .. } => chips
                .get(p.col)
                .map(|c| Out::Pick(c.1.clone()))
                .unwrap_or(Out::Keep),
            Row::Swatches { acts, .. } => acts
                .get(p.col)
                .map(|a| Out::Pick(a.clone()))
                .unwrap_or(Out::Keep),
            Row::Sub { .. } => {
                self.open_sub(p.row);
                if let Some((_, s)) = &mut self.sub {
                    s.hover = s.first();
                }
                Out::Keep
            }
            _ => Out::Keep,
        }
    }

    /// A press at (x, y): outside closes it.
    pub fn click(&mut self, x: f32, y: f32) -> Out<A> {
        if let Some((_, s)) = &mut self.sub {
            if s.contains(x, y) {
                return s.click(x, y);
            }
        }
        if !self.at.contains(x, y) {
            return Out::Close;
        }
        if let Some((up, down)) = self.arrows() {
            if up.contains(x, y) {
                self.scroll_by(-(SCROLL_ROWS as i32));
                return Out::Keep;
            }
            if down.contains(x, y) {
                self.scroll_by(SCROLL_ROWS as i32);
                return Out::Keep;
            }
        }
        match self.pos_at(x, y) {
            Some(p) => {
                self.hover = Some(p);
                self.choose(p)
            }
            None => Out::Keep,
        }
    }

    fn first(&self) -> Option<Pos> {
        let i = (0..self.rows.len()).find(|&i| self.rows[i].takes())?;
        Some(Pos {
            row: i,
            col: self.start_col(i),
        })
    }

    /// Where the highlight lands in row `i` (a chip row: its current).
    fn start_col(&self, i: usize) -> usize {
        match &self.rows[i] {
            Row::Chips { on, chips, .. } => on.unwrap_or(chips.len() / 2).min(chips.len() - 1),
            Row::Swatches { on, acts } => on.unwrap_or(0).min(acts.len() - 1),
            _ => 0,
        }
    }

    /// The next row that takes the highlight from `i` in direction `d`.
    fn step(&self, from: Option<usize>, d: i32) -> Option<usize> {
        let n = self.rows.len() as i32;
        if n == 0 {
            return None;
        }
        let mut i = match from {
            Some(i) => i as i32,
            None if d > 0 => -1,
            None => n,
        };
        for _ in 0..n {
            i = (i + d).rem_euclid(n);
            if self.rows[i as usize].takes() {
                return Some(i as usize);
            }
        }
        None
    }

    pub fn key(&mut self, k: &KeyEvent) -> Out<A> {
        if let Some((_, s)) = &mut self.sub {
            if s.hover.is_some() {
                // The submenu has the keys; Escape (or Left outside a
                // chip row) goes back to this menu.
                let in_cols = s.hover.is_some_and(|p| s.rows[p.row].cols() > 1);
                let back = k.key == Some(Key::Escape) || (k.key == Some(Key::Left) && !in_cols);
                if back && s.sub.is_none() {
                    self.sub = None;
                    return Out::Keep;
                }
                return s.key(k);
            }
        }
        let cur = self.hover;
        match k.key {
            Some(Key::Escape) => return Out::Close,
            Some(Key::Enter) => {
                return match cur {
                    Some(p) => self.choose(p),
                    None => Out::Keep,
                }
            }
            Some(Key::Down) | Some(Key::Up) => {
                let d = if k.key == Some(Key::Down) { 1 } else { -1 };
                if let Some(i) = self.step(cur.map(|p| p.row), d) {
                    // Swatches: down and up move by a whole row first.
                    if let (Some(p), Row::Swatches { acts, .. }) = (cur, &self.rows[i]) {
                        if p.row == i {
                            let c = p.col as i32 + d * PER_ROW as i32;
                            if c >= 0 && (c as usize) < acts.len() {
                                self.hover = Some(Pos {
                                    row: i,
                                    col: c as usize,
                                });
                                return Out::Keep;
                            }
                        }
                    }
                    self.sub = None;
                    self.hover = Some(Pos {
                        row: i,
                        col: self.start_col(i),
                    });
                    self.show_row(i);
                }
            }
            Some(Key::Left) | Some(Key::Right) => {
                let d: i32 = if k.key == Some(Key::Right) { 1 } else { -1 };
                match cur {
                    Some(p) if self.rows[p.row].cols() > 1 => {
                        let n = self.rows[p.row].cols() as i32;
                        self.hover = Some(Pos {
                            row: p.row,
                            col: (p.col as i32 + d).rem_euclid(n) as usize,
                        });
                    }
                    Some(p) if d > 0 && matches!(self.rows[p.row], Row::Sub { .. }) => {
                        return self.choose(p);
                    }
                    _ => {}
                }
            }
            // Every other key is the menu's while it is open.
            _ => {}
        }
        Out::Keep
    }

    pub fn draw(&self, c: &mut Canvas, pal: &Palette) {
        let r = self.at;
        w::on_top(r.grow(3.0));
        c.rrect(r.grow(2.0), 5.0, Rgb::BLACK, 0.45);
        c.rrect(r, 4.0, pal.chassis_hi, 1.0);
        c.rrect_stroke(r, 4.0, pal.edge, 1.0, 1.0);
        if !self.title.is_empty() {
            w::text_in(
                c,
                R::new(r.x + 10.0, r.y + PAD, r.w - 20.0, 16.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &self.title,
            );
        }
        let open = self.sub.as_ref().map(|s| s.0);
        if let Some((up, down)) = self.arrows() {
            // Lit when there is more that way.
            let more_up = self.first > 0;
            let more_down = !self.row_shown(self.rows.len() - 1);
            for (ar, dir, on) in [(up, -1.0f32, more_up), (down, 1.0, more_down)] {
                let (cx, cy) = (ar.cx(), ar.cy());
                c.polygon(
                    &[
                        (cx - 5.0, cy - 2.5 * dir),
                        (cx + 5.0, cy - 2.5 * dir),
                        (cx, cy + 2.5 * dir),
                    ],
                    pal.label,
                    if on { 1.0 } else { 0.25 },
                );
            }
        }
        for (i, row) in self.rows.iter().enumerate() {
            if !self.row_shown(i) {
                continue;
            }
            let ir = self.row_rect(i);
            let hot = self.hover.filter(|p| p.row == i);
            match row {
                Row::Sep => c.rect(
                    R::new(ir.x + 4.0, ir.cy().floor(), ir.w - 8.0, 1.0),
                    Rgb::BLACK,
                    0.3,
                ),
                Row::Item {
                    label,
                    key,
                    act,
                    tick,
                } => {
                    if hot.is_some() {
                        c.rrect(ir, 3.0, pal.accent, 0.25);
                    }
                    let a = if act.is_some() { 1.0 } else { 0.4 };
                    if *tick {
                        c.circle(ir.x + 8.0, ir.cy(), 2.5, pal.accent, a);
                    }
                    let kw = if key.is_empty() {
                        0.0
                    } else {
                        c.text_width(Face::Sans, 8.5, key, 0.0) + 14.0
                    };
                    w::text_in(
                        c,
                        R::new(ir.x + 16.0, ir.y, ir.w - 22.0 - kw, ir.h),
                        Face::Sans,
                        10.0,
                        Align::Left,
                        pal.text,
                        a,
                        label,
                    );
                    if !key.is_empty() {
                        c.text(
                            Face::Sans,
                            8.5,
                            ir.right() - 8.0,
                            ir.y + 6.5,
                            Align::Right,
                            pal.label,
                            a,
                            key,
                        );
                    }
                }
                Row::Sub { label, .. } => {
                    if hot.is_some() || open == Some(i) {
                        c.rrect(ir, 3.0, pal.accent, 0.25);
                    }
                    w::text_in(
                        c,
                        R::new(ir.x + 16.0, ir.y, ir.w - 34.0, ir.h),
                        Face::Sans,
                        10.0,
                        Align::Left,
                        pal.text,
                        1.0,
                        label,
                    );
                    // A small arrow: more beside.
                    let (ax, ay) = (ir.right() - 12.0, ir.cy());
                    c.polygon(
                        &[(ax, ay - 4.0), (ax + 4.5, ay), (ax, ay + 4.0)],
                        pal.label,
                        1.0,
                    );
                }
                Row::Chips { label, chips, on } => {
                    w::text_in(
                        c,
                        R::new(ir.x + 16.0, ir.y, CHIP_LABEL - 18.0, ir.h),
                        Face::Sans,
                        8.5,
                        Align::Left,
                        pal.label,
                        1.0,
                        label,
                    );
                    for (k, (name, _)) in chips.iter().enumerate() {
                        let cr = self.cell_rect(i, k);
                        let lit = *on == Some(k);
                        let hk = hot.is_some_and(|p| p.col == k);
                        c.rrect(cr, 3.0, pal.inset, if lit { 1.0 } else { 0.7 });
                        if lit {
                            c.rrect(cr, 3.0, pal.accent, 0.35);
                        }
                        if hk {
                            c.rrect_stroke(cr, 3.0, pal.accent, 1.0, 1.2);
                        }
                        w::text_in(
                            c,
                            cr.shrink(2.0),
                            Face::Sans,
                            8.5,
                            Align::Center,
                            if lit {
                                pal.text
                            } else {
                                pal.text.mix(pal.label, 0.4)
                            },
                            1.0,
                            name,
                        );
                    }
                }
                Row::Swatches { acts, on } => {
                    for k in 0..acts.len() {
                        let sr = self.cell_rect(i, k);
                        if hot.is_some_and(|p| p.col == k) {
                            c.rrect(sr.grow(3.0), 4.0, pal.text, 0.9);
                        }
                        c.rrect(sr, 3.0, w::track_color(k as u8, pal), 1.0);
                        if *on == Some(k) {
                            c.rrect_stroke(sr.shrink(1.5), 2.0, Rgb::BLACK, 0.7, 1.5);
                            c.rrect(
                                R::new(sr.cx() - 2.5, sr.cy() - 2.5, 5.0, 5.0),
                                2.5,
                                Rgb::BLACK,
                                0.7,
                            );
                        }
                    }
                }
            }
        }
        if let Some((_, s)) = &self.sub {
            s.draw(c, pal);
        }
    }

    /// The highlighted swatch's colour name (for the status line).
    pub fn hover_swatch(&self) -> Option<&'static str> {
        if let Some((_, s)) = &self.sub {
            if let Some(n) = s.hover_swatch() {
                return Some(n);
            }
        }
        let p = self.hover?;
        match &self.rows[p.row] {
            Row::Swatches { .. } => super::edit::PALETTE.get(p.col).map(|(n, _)| *n),
            _ => None,
        }
    }
}

/// The palette as a swatch row picking `act(k)`.
pub fn swatches<A>(on: Option<u8>, act: impl Fn(u8) -> A) -> Row<A> {
    Row::Swatches {
        acts: (0..super::edit::PALETTE.len() as u8).map(act).collect(),
        on: on.map(|c| c as usize),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: Key) -> KeyEvent {
        KeyEvent {
            key: Some(k),
            ..Default::default()
        }
    }

    fn rows() -> Vec<Row<u32>> {
        vec![
            Row::item("SPLIT AT CURSOR", 1).key("S"),
            Row::off("JOIN"),
            Row::Sep,
            Row::sub(
                "FADES",
                vec![
                    Row::chips("IN", vec![("OFF".into(), 10), ("1/4".into(), 11)], Some(0)),
                    Row::item("NORMALIZE", 12),
                ],
            ),
            Row::chips(
                "GAIN",
                vec![("-6".into(), 20), ("0".into(), 21), ("+6".into(), 22)],
                Some(1),
            ),
            swatches(Some(2), |k| 100 + k as u32),
            Row::item("DELETE", 9).key("Delete"),
        ]
    }

    #[test]
    fn a_menu_stays_inside_the_window_and_its_rows_do_not_overlap() {
        let b = R::new(0.0, 0.0, 1280.0, 720.0);
        let m = Menu::open(rows(), 1270.0, 710.0, b);
        assert!(m.at.right() <= b.right() && m.at.bottom() <= b.bottom());
        assert!(m.at.x >= 0.0 && m.at.y >= 0.0);
        for i in 1..m.rows.len() {
            assert!(m.row_rect(i).y >= m.row_rect(i - 1).bottom() - 0.01);
            assert!(m.row_rect(i).bottom() <= m.at.bottom() + 0.01);
        }
        for k in 0..16 {
            let s = m.cell_rect(5, k);
            assert!(m.at.contains(s.x, s.y) && m.at.contains(s.right(), s.bottom()));
        }
        // A submenu opens beside it, inside the window too.
        let mut m = Menu::open(rows(), 1100.0, 100.0, b);
        let f = m.row_rect(3);
        assert!(m.hover_at(f.cx(), f.cy()));
        let s = &m.sub.as_ref().unwrap().1;
        assert!(s.at.right() <= b.right() && !s.at.intersects(&m.at.shrink(1.0)));
        // A tiny window: still inside.
        let small = R::new(0.0, 0.0, 300.0, 150.0);
        let m = Menu::open(rows(), 250.0, 140.0, small);
        assert!(m.at.right() <= small.right() && m.at.bottom() <= small.bottom());
    }

    #[test]
    fn the_keys_walk_the_rows_chips_and_submenus() {
        let b = R::new(0.0, 0.0, 1920.0, 1080.0);
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        m.key(&key(Key::Down));
        assert_eq!(m.hover, Some(Pos { row: 0, col: 0 }));
        // Down skips the greyed JOIN and the line.
        m.key(&key(Key::Down));
        assert_eq!(m.hover.unwrap().row, 3);
        // Right opens FADES and goes in; Left comes back.
        assert_eq!(m.key(&key(Key::Right)), Out::Keep);
        assert!(m.sub.is_some());
        assert_eq!(
            m.sub.as_ref().unwrap().1.hover,
            Some(Pos { row: 0, col: 0 })
        );
        m.key(&key(Key::Down));
        assert_eq!(m.key(&key(Key::Enter)), Out::Pick(12));
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        m.key(&key(Key::Down));
        m.key(&key(Key::Down));
        m.key(&key(Key::Right));
        // Escape closes the submenu first, then the menu.
        assert_eq!(m.key(&key(Key::Escape)), Out::Keep);
        assert!(m.sub.is_none());
        // The chip row starts on its current value; Right moves along.
        m.key(&key(Key::Down));
        assert_eq!(m.hover, Some(Pos { row: 4, col: 1 }));
        m.key(&key(Key::Right));
        assert_eq!(m.key(&key(Key::Enter)), Out::Pick(22));
        // Up from the top wraps to the last row; Escape closes.
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        m.key(&key(Key::Up));
        assert_eq!(m.hover.unwrap().row, 6);
        assert_eq!(m.key(&key(Key::Enter)), Out::Pick(9));
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        assert_eq!(m.key(&key(Key::Escape)), Out::Close);
    }

    // 1.6.3 rec
    /// 1.6.5 ui: a menu opened low in a small view (the Edit panel under
    /// Record) opens upward into the window's room instead of scrolling;
    /// near the right edge it opens to the left; it scrolls only when
    /// the whole window is too short.
    #[test]
    fn a_menu_opens_where_it_fits_and_scrolls_only_when_nothing_fits() {
        let rows =
            || -> Vec<Row<u8>> { (0..14).map(|i| Row::item(format!("ROW {i}"), i)).collect() };
        let panel = R::new(0.0, 655.0, 1920.0, 485.0);
        let room = R::new(0.0, 50.0, 1920.0, 1100.0);
        set_room(Some(room));
        let m = Menu::open(rows(), 700.0, 1000.0, panel);
        assert!(!m.scrolls(), "{:?}", m.at);
        assert!(
            m.at.bottom() <= 1000.0,
            "opened up from the pointer {:?}",
            m.at
        );
        assert!(m.at.y >= room.y);
        // Low and right: up and to the left of the pointer.
        let m = Menu::open(rows(), 1900.0, 1100.0, panel);
        assert!(
            m.at.right() <= 1900.0 && m.at.bottom() <= 1100.0,
            "{:?}",
            m.at
        );
        // Room to spare below: down from the pointer as always.
        let m = Menu::open(rows(), 300.0, 100.0, room);
        assert_eq!((m.at.x, m.at.y), (300.0, 100.0));
        // A window too short for it: it scrolls.
        set_room(Some(R::new(0.0, 50.0, 800.0, 200.0)));
        let m = Menu::open(rows(), 10.0, 60.0, R::new(0.0, 50.0, 800.0, 200.0));
        assert!(m.scrolls());
        // Bounds outside the room (a detached window's own) stay as given.
        set_room(Some(room));
        let b = R::new(0.0, 0.0, 300.0, 300.0);
        assert_eq!(super::room(b), b);
        set_room(None);
    }

    #[test]
    fn a_menu_taller_than_the_window_scrolls_by_wheel_arrows_and_keys() {
        let long: Vec<Row<u32>> = (0..40).map(|i| Row::item(format!("ROW {i}"), i)).collect();
        let b = R::new(0.0, 0.0, 800.0, 300.0);
        let mut m = Menu::open(long.clone(), 100.0, 10.0, b);
        assert!(m.scrolls());
        assert!(m.at.bottom() <= b.bottom());
        // Only whole rows inside the menu are shown.
        let shown: Vec<usize> = (0..40).filter(|&i| m.row_shown(i)).collect();
        assert!(shown.len() >= 8 && shown[0] == 0, "{shown:?}");
        for &i in &shown {
            let r = m.row_rect(i);
            assert!(r.y >= m.at.y && r.bottom() <= m.at.bottom());
        }
        // The wheel scrolls down and back up; not past the ends.
        let (x, y) = (m.at.cx(), m.at.cy());
        assert!(m.wheel(x, y, -1.0));
        assert!(!m.row_shown(0) && m.row_shown(3));
        assert!(m.wheel(x, y, 1.0));
        assert!(m.row_shown(0));
        assert!(!m.wheel(x, y, 1.0));
        for _ in 0..40 {
            m.wheel(x, y, -1.0);
        }
        assert!(m.row_shown(39));
        // A click on the top arrow scrolls up; a click on a row picks it.
        let top = m.at.y + PAD + 2.0;
        assert_eq!(m.click(x, top), Out::Keep);
        assert!(m.row_shown(36) || m.row_shown(35));
        let i = (0..40).find(|&i| m.row_shown(i)).unwrap();
        let r = m.row_rect(i);
        assert_eq!(m.click(r.cx(), r.cy()), Out::Pick(i as u32));
        // Keys: Up from the top wraps to the last row and shows it.
        let mut m = Menu::open(long, 100.0, 10.0, b);
        m.key(&key(Key::Up));
        assert_eq!(m.hover.unwrap().row, 39);
        assert!(m.row_shown(39));
        m.key(&key(Key::Down));
        assert!(m.row_shown(0));
        // A submenu never leaves the window: a menu at the right edge
        // opens it to the left.
        let mut m = Menu::open(rows(), 780.0, 20.0, b);
        let f = m.row_rect(3);
        m.hover_at(f.cx(), f.cy());
        let s = &m.sub.as_ref().unwrap().1;
        assert!(s.at.x >= b.x && s.at.right() <= b.right());
        assert!(s.at.y >= b.y && s.at.bottom() <= b.bottom());
    }

    #[test]
    fn clicks_pick_and_greyed_rows_do_nothing() {
        let b = R::new(0.0, 0.0, 1920.0, 1080.0);
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        let j = m.row_rect(1);
        assert_eq!(m.click(j.cx(), j.cy()), Out::Keep);
        let s = m.row_rect(0);
        assert_eq!(m.click(s.cx(), s.cy()), Out::Pick(1));
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        let g = m.cell_rect(4, 2);
        assert_eq!(m.click(g.cx(), g.cy()), Out::Pick(22));
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        let sw = m.cell_rect(5, 9);
        assert_eq!(m.click(sw.cx(), sw.cy()), Out::Pick(109));
        // Into a submenu by the mouse.
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        let f = m.row_rect(3);
        m.hover_at(f.cx(), f.cy());
        let n = m.sub.as_ref().unwrap().1.row_rect(1);
        assert!(m.contains(n.cx(), n.cy()));
        assert_eq!(m.click(n.cx(), n.cy()), Out::Pick(12));
        let mut m = Menu::open(rows(), 100.0, 100.0, b);
        assert_eq!(m.click(5.0, 5.0), Out::Close);
    }
}

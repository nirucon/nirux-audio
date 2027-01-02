//! 1.11.0 tools: COMMANDS, the command palette (Ctrl+K or
//! Ctrl+Shift+P, in every view). A search field over every action
//! (`cmds::all`): typing filters (the start of a word weighs most), each
//! row shows where the action lives and its key, Return runs the
//! highlighted one on the selection as it is, the recently used come
//! first. What cannot run now is greyed and says why.
#[cfg(test)]
use super::cmds::Run;
use super::cmds::{self, Cmd};
use super::view::{Mouse, MouseEv};
use super::widgets as w;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::{draw_text_field, TextEdit};
use niruaudio::gui::theme::{Palette, Rgb};

/// A row's height, the field's and the box's paddings.
const ROW: f32 = 26.0;
const FIELD: f32 = 30.0;
const PAD: f32 = 10.0;
const FOOT: f32 = 20.0;

/// What a key or a click did.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Keep,
    Close,
    /// Run this command (the palette closes).
    Run(Cmd),
    /// A greyed command was picked: say why (the palette stays).
    Why(String),
}

pub struct CmdPalette {
    pub field: TextEdit,
    cmds: Vec<Cmd>,
    /// The indexes into `cmds` that match, best first.
    shown: Vec<usize>,
    /// The highlighted row (in `shown`) and the first row in sight.
    pub sel: usize,
    first: usize,
    recent: Vec<String>,
    /// Where it was drawn last (for the mouse).
    at: R,
    hover: Option<usize>,
    /// 1.19 editx: picking an action chain's step: greyed rows too.
    pub pick_all: bool,
}

impl CmdPalette {
    pub fn new(cmds: Vec<Cmd>, recent: &[String]) -> CmdPalette {
        let mut p = CmdPalette {
            field: TextEdit::new("").with_max_len(60),
            cmds,
            shown: Vec::new(),
            sel: 0,
            first: 0,
            recent: recent.to_vec(),
            at: R::default(),
            hover: None,
            pick_all: false,
        };
        p.filter();
        p
    }

    /// The commands that match now, best first.
    pub fn matches(&self) -> Vec<&Cmd> {
        self.shown.iter().map(|&i| &self.cmds[i]).collect()
    }

    fn filter(&mut self) {
        self.shown = cmds::find(&self.cmds, self.field.text(), &self.recent);
        self.sel = 0;
        self.first = 0;
    }

    /// The rows that fit in `area` (the box's height follows).
    fn rows_for(area: R) -> usize {
        (((area.h * 0.8 - FIELD - FOOT - PAD * 3.0) / ROW).floor() as usize).clamp(4, 14)
    }

    /// The box in the views' area: across the top third, like a search.
    pub fn rect(area: R) -> R {
        let wd = (area.w - 40.0).clamp(280.0, 680.0);
        let n = Self::rows_for(area) as f32;
        let h = PAD * 3.0 + FIELD + n * ROW + FOOT;
        R::new(
            (area.x + (area.w - wd) * 0.5).round(),
            (area.y + 24.0).round(),
            wd,
            h.min(area.h - 30.0),
        )
    }

    fn list_rect(&self) -> R {
        let r = self.at;
        R::new(
            r.x + PAD,
            r.y + PAD * 2.0 + FIELD,
            r.w - PAD * 2.0,
            r.h - PAD * 3.0 - FIELD - FOOT,
        )
    }

    fn visible(&self) -> usize {
        ((self.list_rect().h / ROW).floor() as usize).max(1)
    }

    fn show_sel(&mut self) {
        let n = self.visible();
        if self.sel < self.first {
            self.first = self.sel;
        } else if self.sel >= self.first + n {
            self.first = self.sel + 1 - n;
        }
    }

    fn pick(&self, i: usize) -> Out {
        match self.shown.get(i).map(|&k| &self.cmds[k]) {
            Some(c) => match &c.off {
                Some(why) if !self.pick_all => Out::Why(why.clone()),
                _ => Out::Run(c.clone()),
            },
            None => Out::Keep,
        }
    }

    pub fn key(&mut self, k: &KeyEvent) -> Out {
        let n = self.shown.len();
        let page = self.visible().saturating_sub(1).max(1);
        match k.key {
            Some(Key::Escape) => return Out::Close,
            Some(Key::Enter) => return self.pick(self.sel),
            Some(Key::Down) | Some(Key::Tab) if n > 0 => {
                self.sel = (self.sel + 1) % n;
            }
            Some(Key::Up) if n > 0 => {
                self.sel = (self.sel + n - 1) % n;
            }
            Some(Key::PageDown) if n > 0 => self.sel = (self.sel + page).min(n - 1),
            Some(Key::PageUp) => self.sel = self.sel.saturating_sub(page),
            _ => {
                let before = self.field.text().to_string();
                super::record::edit_key(&mut self.field, k);
                if self.field.text() != before {
                    self.filter();
                }
                return Out::Keep;
            }
        }
        self.show_sel();
        Out::Keep
    }

    /// The row under (x, y).
    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let l = self.list_rect();
        if !l.contains(x, y) {
            return None;
        }
        let i = self.first + ((y - l.y) / ROW).floor() as usize;
        (i < self.shown.len()).then_some(i)
    }

    /// The row under the mouse.
    pub fn hover(&self) -> Option<usize> {
        self.hover
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.at.contains(x, y)
    }

    pub fn mouse(&mut self, m: &Mouse) -> Out {
        match m.ev {
            MouseEv::Down { .. } => {
                if !self.at.contains(m.x, m.y) {
                    return Out::Close;
                }
                match self.row_at(m.x, m.y) {
                    Some(i) => {
                        self.sel = i;
                        self.pick(i)
                    }
                    None => Out::Keep,
                }
            }
            MouseEv::Move => {
                self.hover = self.row_at(m.x, m.y);
                Out::Keep
            }
            MouseEv::Wheel { dy, .. } => {
                let max = self.shown.len().saturating_sub(self.visible());
                self.first = if dy > 0.0 {
                    self.first.saturating_sub(3)
                } else {
                    (self.first + 3).min(max)
                };
                Out::Keep
            }
            _ => Out::Keep,
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, area: R, pal: &Palette) {
        self.at = Self::rect(area);
        let r = self.at;
        // The views dim behind it.
        c.rect(area, Rgb::BLACK, 0.28);
        w::on_top(area);
        c.rrect(r.grow(3.0), 8.0, Rgb::BLACK, 0.45);
        c.gradient(r, 6.0, pal.chassis_hi, pal.chassis);
        c.rrect_stroke(r, 6.0, pal.edge, 1.0, 1.0);
        let fr = R::new(r.x + PAD, r.y + PAD, r.w - PAD * 2.0, FIELD);
        draw_text_field(
            c,
            fr,
            Some(&self.field),
            "",
            true,
            niruaudio::gui::textfield::caret_on(),
            Default::default(),
            pal,
        );
        if self.field.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                fr.x + 10.0,
                fr.y + (fr.h - 12.0) * 0.5,
                Align::Left,
                pal.label,
                0.8,
                "Type to find an action: zoom, glue, denoise, click, export ...",
            );
        }
        let l = self.list_rect();
        let n = self.visible();
        if self.shown.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                l.cx(),
                l.y + 12.0,
                Align::Center,
                pal.label,
                1.0,
                "Nothing found",
            );
        }
        for (row, &k) in self.shown.iter().enumerate().skip(self.first).take(n) {
            let cmd = &self.cmds[k];
            let y = l.y + (row - self.first) as f32 * ROW;
            let rr = R::new(l.x, y, l.w, ROW - 2.0);
            if row == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.28);
            } else if self.hover == Some(row) {
                c.rrect(rr, 3.0, pal.accent, 0.12);
            }
            let a = if cmd.off.is_some() { 0.45 } else { 1.0 };
            // At the right: the key, or why it cannot run now.
            let (right, rcol) = match &cmd.off {
                Some(why) => (why.as_str(), pal.warn),
                None => (cmd.key.as_str(), pal.accent),
            };
            let rw = if right.is_empty() {
                0.0
            } else {
                (c.text_width(Face::Sans, 8.5, right, 0.0) + 14.0).min(l.w * 0.45)
            };
            if !right.is_empty() {
                let kr = R::new(rr.right() - rw - 4.0, rr.y + 4.0, rw, rr.h - 8.0);
                if cmd.off.is_none() {
                    c.rrect(kr, 3.0, pal.inset, 1.0);
                    c.rrect_stroke(kr, 3.0, pal.edge, 0.8, 1.0);
                }
                w::text_in(
                    c,
                    kr.shrink(4.0),
                    Face::Sans,
                    8.5,
                    Align::Center,
                    rcol,
                    if cmd.off.is_some() { 0.85 } else { 1.0 },
                    right,
                );
            }
            // The label, and where it lives under it, small.
            let tw = rr.w - rw - 18.0;
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 1.0, tw, 13.0),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                a,
                &cmd.label,
            );
            w::text_in(
                c,
                R::new(rr.x + 8.0, rr.y + 13.0, tw, 10.0),
                Face::Sans,
                7.5,
                Align::Left,
                pal.label,
                a,
                &cmd.kind,
            );
        }
        let foot = format!(
            "{} of {}  ·  Up/Down, Return runs it  ·  Escape closes  ·  Ctrl+K opens it anywhere",
            self.shown.len(),
            self.cmds.len()
        );
        w::text_in(
            c,
            R::new(r.x + PAD, r.bottom() - FOOT - 4.0, r.w - PAD * 2.0, FOOT),
            Face::Sans,
            8.5,
            Align::Left,
            pal.label,
            0.85,
            &foot,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir};

    fn key(text: &str) -> KeyEvent {
        KeyEvent {
            text: Some(text.into()),
            sym: text.chars().next().map(|c| c as u32).unwrap_or(0),
            ..Default::default()
        }
    }

    fn named(k: Key) -> KeyEvent {
        KeyEvent {
            key: Some(k),
            ..Default::default()
        }
    }

    #[test]
    fn typing_filters_and_return_runs_the_highlighted_one() {
        let d = tmpdir("cmdpal-keys");
        let fx = demo(&d);
        let ctx = fx.ctx();
        let h = cmds::Here {
            ctx: &ctx,
            can_undo: true,
            can_redo: true,
        };
        let all = cmds::all(&h);
        let n = all.len();
        let mut p = CmdPalette::new(all, &["key:save".to_string()]);
        // Empty: everything, the recently used first.
        assert_eq!(p.matches().len(), n);
        assert_eq!(p.matches()[0].run, Run::Key("save"));
        for ch in "zoom in".chars() {
            assert_eq!(p.key(&key(&ch.to_string())), Out::Keep);
        }
        assert_eq!(p.field.text(), "zoom in");
        assert_eq!(p.matches()[0].run, Run::Key("zoom_in"));
        match p.key(&named(Key::Enter)) {
            Out::Run(c) => assert_eq!(c.run, Run::Key("zoom_in")),
            o => panic!("{o:?}"),
        }
        // Down moves the highlight (and wraps), Escape closes.
        let m = p.matches().len();
        p.key(&named(Key::Down));
        assert_eq!(p.sel, 1 % m);
        p.key(&named(Key::Up));
        p.key(&named(Key::Up));
        assert_eq!(p.sel, m - 1);
        assert_eq!(p.key(&named(Key::Escape)), Out::Close);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_greyed_command_says_why_instead_of_running() {
        let d = tmpdir("cmdpal-why");
        let mut fx = demo(&d);
        fx.ui.track = None;
        fx.ui.clips.clear();
        let ctx = fx.ctx();
        let h = cmds::Here {
            ctx: &ctx,
            can_undo: true,
            can_redo: true,
        };
        let mut p = CmdPalette::new(cmds::all(&h), &[]);
        for ch in "glue clips".chars() {
            p.key(&key(&ch.to_string()));
        }
        assert_eq!(p.matches()[0].run, Run::Key("glue"));
        match p.key(&named(Key::Enter)) {
            Out::Why(w) => assert!(w.contains("two clips"), "{w}"),
            o => panic!("{o:?}"),
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_box_fits_a_laptop_and_a_click_outside_closes() {
        let area = R::new(0.0, 50.0, 1366.0, 768.0 - 72.0);
        let r = CmdPalette::rect(area);
        assert!(r.x >= area.x && r.right() <= area.right());
        assert!(r.bottom() <= area.bottom());
        let small = R::new(0.0, 50.0, 640.0, 400.0);
        let r = CmdPalette::rect(small);
        assert!(r.right() <= small.right() && r.bottom() <= small.bottom());
        let d = tmpdir("cmdpal-mouse");
        let fx = demo(&d);
        let ctx = fx.ctx();
        let h = cmds::Here {
            ctx: &ctx,
            can_undo: true,
            can_redo: true,
        };
        let mut p = CmdPalette::new(cmds::all(&h), &[]);
        p.at = CmdPalette::rect(area);
        let out = p.mouse(&Mouse {
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            x: 5.0,
            y: 700.0,
            mods: Default::default(),
        });
        assert_eq!(out, Out::Close);
        // A click on the first row picks it.
        let l = p.list_rect();
        let out = p.mouse(&Mouse {
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            x: l.cx(),
            y: l.y + 5.0,
            mods: Default::default(),
        });
        assert!(matches!(out, Out::Run(_) | Out::Why(_)), "{out:?}");
        let _ = std::fs::remove_dir_all(d);
    }
}

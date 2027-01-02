//! 1.20 recover: RECOVER n TAKES, the dialog for takes a crash kept from
//! the project (`crate::recjournal`).
//!
//! The engine offers the takes of the record journal that the open
//! project does not have (`FromEngine::Recover`). The dialog lists them
//! (track, length, where it plays, when it was recorded, CUT SHORT for a
//! take the engine stopped in; 1.21: MIDI takes with their notes), every
//! one ticked:
//!
//! - RECOVER ALL (`Enter`, the default): every take goes where it was
//!   recorded, one undo step;
//! - RECOVER CHOSEN: the ticked ones (click a row or `Space` to tick it,
//!   `Up`/`Down` to move), the others are discarded;
//! - DISCARD: none (their files stay until CLEAN UP UNUSED AUDIO);
//! - LATER (`Esc`): nothing now, the takes are offered at the next open.
use super::view::{Mouse, MouseEv};
use super::widgets as w;
use crate::ipc::ToEngine;
use crate::recjournal::Offer;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    All,
    Chosen,
    Discard,
    Later,
}

impl Choice {
    pub const ALL: [Choice; 4] = [Choice::All, Choice::Chosen, Choice::Discard, Choice::Later];

    pub fn label(self) -> &'static str {
        match self {
            Choice::All => "RECOVER ALL",
            Choice::Chosen => "RECOVER CHOSEN",
            Choice::Discard => "DISCARD",
            Choice::Later => "LATER",
        }
    }
}

/// What a key or a click did.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Keep,
    /// Send this and close.
    Done(Box<ToEngine>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecoverAsk {
    pub offers: Vec<Offer>,
    /// Ticked rows.
    pub on: Vec<bool>,
    /// The row the keys move (Space ticks it).
    pub row: usize,
    /// The highlighted button (Enter picks it).
    pub sel: usize,
    pub hover: Option<usize>,
}

/// Rows shown at most (the rest are counted under them).
const ROWS: usize = 8;
const ROW_H: f32 = 20.0;
const BOX_W: f32 = 640.0;
const BTN_H: f32 = 30.0;
const PAD: f32 = 18.0;

/// m:ss.d
fn clock(s: f64) -> String {
    let s = s.max(0.0);
    let m = (s / 60.0).floor();
    format!("{}:{:04.1}", m as u64, s - m * 60.0)
}

/// The local time of day of `secs` (hh:mm).
fn time_of_day(secs: u64) -> String {
    // SAFETY: localtime_r with valid pointers.
    unsafe {
        let t = secs as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min
        )
    }
}

impl RecoverAsk {
    pub fn new(offers: Vec<Offer>) -> RecoverAsk {
        let n = offers.len();
        RecoverAsk {
            offers,
            on: vec![true; n],
            row: 0,
            sel: 0,
            hover: None,
        }
    }

    pub fn title(&self) -> String {
        match self.offers.len() {
            1 => "RECOVER 1 TAKE".into(),
            n => format!("RECOVER {n} TAKES"),
        }
    }

    /// A row's words.
    pub fn row_text(o: &Offer) -> String {
        // 1.21: MIDI takes say so, with their notes.
        let midi = match (o.midi, o.notes) {
            (false, _) => String::new(),
            (true, 1) => " MIDI, 1 NOTE".into(),
            (true, n) => format!(" MIDI, {n} NOTES"),
        };
        let mut t = format!(
            "{}{}{}  ·  {} long, at {}  ·  recorded {}",
            o.track_name.to_uppercase(),
            midi,
            if o.new_track { " (NEW TRACK)" } else { "" },
            clock(o.secs),
            clock(o.at_secs),
            time_of_day(o.when)
        );
        if o.cut {
            t.push_str("  ·  CUT SHORT");
        }
        t
    }

    /// What `c` sends.
    pub fn message(&self, c: Choice) -> ToEngine {
        let pick = |o: &Offer| (o.entry.clone(), o.file.clone());
        match c {
            Choice::All => ToEngine::RecoverTakes {
                picks: self.offers.iter().map(pick).collect(),
                forget: true,
            },
            Choice::Chosen => ToEngine::RecoverTakes {
                picks: self
                    .offers
                    .iter()
                    .zip(&self.on)
                    .filter(|(_, on)| **on)
                    .map(|(o, _)| pick(o))
                    .collect(),
                forget: true,
            },
            Choice::Discard => ToEngine::RecoverTakes {
                picks: Vec::new(),
                forget: true,
            },
            Choice::Later => ToEngine::RecoverTakes {
                picks: Vec::new(),
                forget: false,
            },
        }
    }

    fn shown(&self) -> usize {
        self.offers.len().min(ROWS)
    }

    /// The box, the rows and the buttons in `area`.
    pub fn layout(&self, area: R) -> (R, Vec<R>, Vec<R>) {
        let bw = BOX_W.min(area.w - 20.0).max(240.0);
        let extra = if self.offers.len() > ROWS { ROW_H } else { 0.0 };
        let bh = PAD * 2.0 + 20.0 + 24.0 + self.shown() as f32 * ROW_H + extra + 22.0 + BTN_H;
        let b = R::new(area.cx() - bw * 0.5, area.cy() - bh * 0.5, bw, bh);
        let rows = (0..self.shown())
            .map(|i| {
                R::new(
                    b.x + PAD,
                    b.y + PAD + 44.0 + i as f32 * ROW_H,
                    b.w - PAD * 2.0,
                    ROW_H - 2.0,
                )
            })
            .collect();
        let n = Choice::ALL.len() as f32;
        let gap = 10.0;
        let wide = (b.w - PAD * 2.0 - gap * (n - 1.0)) / n;
        let y = b.bottom() - PAD - BTN_H;
        let btns = (0..Choice::ALL.len())
            .map(|i| R::new(b.x + PAD + i as f32 * (wide + gap), y, wide, BTN_H))
            .collect();
        (b, rows, btns)
    }

    fn pick(&self, c: Choice) -> Out {
        Out::Done(Box::new(self.message(c)))
    }

    pub fn key(&mut self, k: &KeyEvent) -> Out {
        let n = Choice::ALL.len();
        match k.key {
            Some(Key::Enter) => self.pick(Choice::ALL[self.sel.min(n - 1)]),
            Some(Key::Escape) => self.pick(Choice::Later),
            Some(Key::Up) => {
                self.row = self.row.saturating_sub(1);
                Out::Keep
            }
            Some(Key::Down) => {
                self.row = (self.row + 1).min(self.offers.len().saturating_sub(1));
                Out::Keep
            }
            Some(Key::Left) => {
                self.sel = self.sel.saturating_sub(1);
                Out::Keep
            }
            Some(Key::Right) => {
                self.sel = (self.sel + 1).min(n - 1);
                Out::Keep
            }
            Some(Key::Tab) => {
                self.sel = if k.shift {
                    (self.sel + n - 1) % n
                } else {
                    (self.sel + 1) % n
                };
                Out::Keep
            }
            _ if k.text.as_deref() == Some(" ") => {
                self.toggle(self.row);
                Out::Keep
            }
            _ => Out::Keep,
        }
    }

    fn toggle(&mut self, i: usize) {
        if let Some(v) = self.on.get_mut(i) {
            *v = !*v;
            // Ticking rows means RECOVER CHOSEN.
            self.sel = 1;
        }
    }

    pub fn mouse(&mut self, m: &Mouse, area: R) -> Out {
        let (_, rows, btns) = self.layout(area);
        let at = btns.iter().position(|b| b.contains(m.x, m.y));
        match m.ev {
            MouseEv::Move => {
                self.hover = at;
                Out::Keep
            }
            MouseEv::Down { button: 1, .. } => {
                if let Some(i) = at {
                    return self.pick(Choice::ALL[i]);
                }
                if let Some(i) = rows.iter().position(|r| r.contains(m.x, m.y)) {
                    self.row = i;
                    self.toggle(i);
                }
                Out::Keep
            }
            _ => Out::Keep,
        }
    }

    pub fn draw(&self, c: &mut Canvas, area: R, pal: &Palette) {
        let (b, rows, btns) = self.layout(area);
        c.rect(area, Rgb::BLACK, 0.42);
        w::on_top(area);
        c.rrect(b.grow(3.0), 8.0, Rgb::BLACK, 0.45);
        c.gradient(b, 6.0, pal.chassis_hi, pal.chassis);
        c.rrect_stroke(b, 6.0, pal.warn, 1.0, 2.0);
        let tr = R::new(b.x + PAD, b.y + PAD, b.w - PAD * 2.0, 20.0);
        w::red_lamp(c, tr.x + 6.0, tr.cy(), 5.0, true);
        w::text_in(
            c,
            R::new(tr.x + 18.0, tr.y, tr.w - 18.0, tr.h),
            Face::Sans,
            14.0,
            Align::Left,
            pal.warn,
            1.0,
            &self.title(),
        );
        w::text_in(
            c,
            R::new(b.x + PAD, tr.bottom() + 4.0, b.w - PAD * 2.0, 16.0),
            Face::Sans,
            10.0,
            Align::Left,
            pal.label,
            1.0,
            "NIRUDAW stopped before these takes were saved in the project. Recovered, they go where they were recorded.",
        );
        for (i, r) in rows.iter().enumerate() {
            let o = &self.offers[i];
            if i == self.row {
                c.rrect(*r, 3.0, pal.accent, 0.16);
            }
            let bx = R::new(r.x + 4.0, r.cy() - 5.0, 10.0, 10.0);
            c.rrect_stroke(bx, 2.0, pal.text, 0.8, 1.0);
            if self.on[i] {
                c.rrect(bx.grow(-2.0), 1.5, pal.accent, 1.0);
            }
            w::text_in(
                c,
                R::new(r.x + 22.0, r.y, r.w - 22.0, r.h),
                Face::Sans,
                10.0,
                Align::Left,
                if self.on[i] { pal.text } else { pal.label },
                1.0,
                &Self::row_text(o),
            );
        }
        if self.offers.len() > ROWS {
            let more = self.offers.len() - ROWS;
            let y = rows.last().map(|r| r.bottom() + 2.0).unwrap_or(b.y);
            w::text_in(
                c,
                R::new(b.x + PAD + 22.0, y, b.w - PAD * 2.0, 16.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.label,
                1.0,
                &format!("and {more} more (RECOVER ALL takes them too)"),
            );
        }
        w::text_in(
            c,
            R::new(b.x + PAD, btns[0].y - 20.0, b.w - PAD * 2.0, 14.0),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            0.8,
            "Enter: the lit button · Space or a click ticks a take · Esc: LATER (asked at the next open)",
        );
        for (i, (r, ch)) in btns.iter().zip(Choice::ALL).enumerate() {
            w::button(c, *r, pal, ch.label(), self.hover == Some(i), self.sel == i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(file: &str, entry: &str) -> Offer {
        Offer {
            entry: entry.into(),
            file: file.into(),
            track: 2,
            track_name: "Vocals".into(),
            new_track: false,
            secs: 75.5,
            at_secs: 62.25,
            when: 0,
            cut: true,
            ..Default::default()
        }
    }

    fn picks(m: &ToEngine) -> (Vec<String>, bool) {
        match m {
            ToEngine::RecoverTakes { picks, forget } => {
                (picks.iter().map(|p| p.1.clone()).collect(), *forget)
            }
            _ => panic!("{m:?}"),
        }
    }

    #[test]
    fn enter_recovers_all_space_chooses_and_escape_is_later() {
        let mut a = RecoverAsk::new(vec![offer("media/a.wav", "e1"), offer("media/b.wav", "e1")]);
        assert_eq!(a.title(), "RECOVER 2 TAKES");
        let t = RecoverAsk::row_text(&a.offers[0]);
        assert!(t.starts_with("VOCALS"), "{t}");
        assert!(
            t.contains("1:15.5 long, at 1:02.2") || t.contains("1:15.5 long, at 1:02.3"),
            "{t}"
        );
        assert!(t.contains("CUT SHORT"), "{t}");
        assert!(!t.contains("MIDI"), "{t}");
        // 1.21: a MIDI take says so, with its notes.
        let mut m = offer("recjournal/x.midi#2", "e2");
        m.midi = true;
        m.notes = 12;
        let mt = RecoverAsk::row_text(&m);
        assert!(mt.starts_with("VOCALS MIDI, 12 NOTES  ·"), "{mt}");
        // Enter: RECOVER ALL.
        let Out::Done(m) = a.clone().key(&KeyEvent::key(Key::Enter)) else {
            panic!()
        };
        assert_eq!(
            picks(&m),
            (vec!["media/a.wav".into(), "media/b.wav".into()], true)
        );
        // Space on the second row unticks it: RECOVER CHOSEN is lit.
        a.key(&KeyEvent::key(Key::Down));
        a.key(&KeyEvent::text(" "));
        assert_eq!(a.on, vec![true, false]);
        let Out::Done(m) = a.clone().key(&KeyEvent::key(Key::Enter)) else {
            panic!()
        };
        assert_eq!(picks(&m), (vec!["media/a.wav".into()], true));
        // DISCARD and LATER.
        assert_eq!(picks(&a.message(Choice::Discard)), (vec![], true));
        let Out::Done(m) = a.key(&KeyEvent::key(Key::Escape)) else {
            panic!()
        };
        assert_eq!(picks(&m), (vec![], false));
    }

    /// The dialog on screen (`NIRUDAW_SHOTS=<dir>` keeps the picture):
    /// every row and button inside the box, the box inside the window.
    #[test]
    fn the_dialog_fits_and_draws() {
        let mut offers: Vec<Offer> = (0..10)
            .map(|i| offer(&format!("media/t{i}.wav"), "e1"))
            .collect();
        offers[1].new_track = true;
        offers[1].track_name = "Shaman drum".into();
        offers[2].cut = false;
        offers[3].midi = true;
        offers[3].notes = 48;
        let mut a = RecoverAsk::new(offers);
        a.on[3] = false;
        a.row = 3;
        let area = R::new(0.0, 40.0, 1366.0, 704.0);
        let (b, rows, btns) = a.layout(area);
        assert!(b.y >= area.y && b.bottom() <= area.bottom(), "{b:?}");
        assert_eq!(rows.len(), ROWS);
        for r in rows.iter().chain(&btns) {
            assert!(
                r.x >= b.x && r.right() <= b.right() && r.bottom() <= b.bottom(),
                "{r:?}"
            );
        }
        let mut pm = tiny_skia::Pixmap::new(1366, 768).expect("pixmap");
        let mut fonts = niruaudio::gui::canvas::Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        let pal = Palette::from_theme(
            &niruaudio::gui::theme::builtin("niru-noir")
                .expect("noir")
                .theme(),
        );
        a.draw(&mut c, area, &pal);
        if let Some(d) = std::env::var_os("NIRUDAW_SHOTS") {
            let d = std::path::PathBuf::from(d);
            std::fs::create_dir_all(&d).expect("dir");
            pm.save_png(d.join("recover-takes.png")).expect("png");
        }
    }
}

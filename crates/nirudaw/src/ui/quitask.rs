//! 1.12.1 quit: closing NIRUDAW asks first when work would be lost.
//!
//! A close request is Super+Q in NIRUWM or the window's close button (both
//! WM_DELETE_WINDOW), `Ctrl+Q`, or PROJECT > QUIT in TOOLS and COMMANDS:
//!
//! - nothing unsaved: NIRUDAW quits at once, as before;
//! - unsaved changes: "Save changes to PROJECT?" with SAVE AND QUIT
//!   (`Enter`, the default), QUIT WITHOUT SAVING (the autosave is still
//!   written) and CANCEL (`Esc`);
//! - recording, or playing in Live or show mode: "Recording in progress"
//!   (or "Playing live") with STOP AND SAVE, THEN QUIT and CANCEL, CANCEL
//!   the default, so a single Super+Q never cuts a take.
//!
//! A second close request while the dialog is open does not quit. The
//! engine keeps running until a choice is made (it stops on
//! `ToEngine::Quit`); the window's crash restart never asks (a new window
//! starts without the dialog). The session ending (SIGTERM, `quitsig`)
//! never asks either: the project is saved and NIRUDAW stops.
use super::view::{Mouse, MouseEv};
use super::widgets as w;
use crate::ipc::{Status, ToEngine};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};

/// Why the dialog asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Unsaved,
    Recording,
    Live,
}

/// A button of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    SaveQuit,
    Quit,
    StopSaveQuit,
    Cancel,
}

impl Choice {
    pub fn label(self) -> &'static str {
        match self {
            Choice::SaveQuit => "SAVE AND QUIT",
            Choice::Quit => "QUIT WITHOUT SAVING",
            Choice::StopSaveQuit => "STOP AND SAVE, THEN QUIT",
            Choice::Cancel => "CANCEL",
        }
    }

    /// What the window sends the engine (None: NIRUDAW stays open). The
    /// engine stops a recording and keeps the take before it saves.
    pub fn message(self) -> Option<ToEngine> {
        match self {
            Choice::SaveQuit | Choice::StopSaveQuit => Some(ToEngine::Quit { save: true }),
            Choice::Quit => Some(ToEngine::Quit { save: false }),
            Choice::Cancel => None,
        }
    }
}

/// Whether a close request asks, and why (None: quit at once).
pub fn ask_why(dirty: bool, st: &Status) -> Option<Why> {
    if st.recording || st.live_recording {
        Some(Why::Recording)
    } else if st.playing && (st.live || st.show) {
        Some(Why::Live)
    } else if dirty {
        Some(Why::Unsaved)
    } else {
        None
    }
}

/// What a close request did.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Quit at once (nothing to lose): `ToEngine::Quit { save: false }`.
    QuitNow,
    /// The dialog opened.
    Opened(QuitAsk),
    /// The dialog is open already: nothing happens.
    AlreadyOpen,
}

/// A close request with the dialog `open` (or not): what the window does.
pub fn request(open: bool, dirty: bool, st: &Status, project: &str) -> Request {
    if open {
        return Request::AlreadyOpen;
    }
    match ask_why(dirty, st) {
        None => Request::QuitNow,
        Some(why) => Request::Opened(QuitAsk::new(why, project)),
    }
}

/// What a key or a click in the dialog did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Keep,
    Pick(Choice),
}

/// The dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct QuitAsk {
    pub why: Why,
    pub project: String,
    /// The highlighted button (Enter picks it).
    pub sel: usize,
    pub hover: Option<usize>,
}

const BOX_W: f32 = 560.0;
const BOX_H: f32 = 176.0;
const BTN_H: f32 = 30.0;
const PAD: f32 = 18.0;

impl QuitAsk {
    pub fn new(why: Why, project: &str) -> QuitAsk {
        let mut q = QuitAsk {
            why,
            project: project.to_string(),
            sel: 0,
            hover: None,
        };
        q.sel = q.default();
        q
    }

    /// The buttons, left to right.
    pub fn choices(&self) -> &'static [Choice] {
        match self.why {
            Why::Unsaved => &[Choice::SaveQuit, Choice::Quit, Choice::Cancel],
            Why::Recording | Why::Live => &[Choice::StopSaveQuit, Choice::Cancel],
        }
    }

    /// The button Enter picks when nothing else is highlighted: SAVE AND
    /// QUIT, or CANCEL while recording or playing live.
    pub fn default(&self) -> usize {
        match self.why {
            Why::Unsaved => 0,
            _ => self.choices().len() - 1,
        }
    }

    pub fn title(&self) -> String {
        match self.why {
            Why::Unsaved => format!("Save changes to {}?", self.project),
            Why::Recording => "Recording in progress".into(),
            Why::Live => "Playing live".into(),
        }
    }

    pub fn text(&self) -> [String; 2] {
        match self.why {
            Why::Unsaved => [
                format!("{} has changes that are not saved.", self.project),
                "QUIT WITHOUT SAVING still writes the autosave (PROJECTS... offers it again)."
                    .into(),
            ],
            Why::Recording => [
                "Quitting now would cut the take that is being recorded.".into(),
                format!(
                    "STOP AND SAVE, THEN QUIT stops it, keeps the take and saves {}.",
                    self.project
                ),
            ],
            Why::Live => [
                format!("{} is playing in Live or show mode.", self.project),
                "STOP AND SAVE, THEN QUIT stops it and saves the project first.".into(),
            ],
        }
    }

    /// The box in `area` and its buttons.
    pub fn layout(&self, area: R) -> (R, Vec<R>) {
        let bw = BOX_W.min(area.w - 20.0).max(200.0);
        let b = R::new(area.cx() - bw * 0.5, area.cy() - BOX_H * 0.5, bw, BOX_H);
        let n = self.choices().len();
        let gap = 10.0;
        let wide = match self.why {
            Why::Unsaved => (b.w - PAD * 2.0 - gap * (n as f32 - 1.0)) / n as f32,
            _ => ((b.w - PAD * 2.0 - gap) * 0.5).min(230.0),
        };
        let y = b.bottom() - PAD - BTN_H;
        let total = wide * n as f32 + gap * (n as f32 - 1.0);
        let x0 = b.right() - PAD - total;
        let btns = (0..n)
            .map(|i| R::new(x0 + i as f32 * (wide + gap), y, wide, BTN_H))
            .collect();
        (b, btns)
    }

    pub fn key(&mut self, k: &KeyEvent) -> Out {
        let n = self.choices().len();
        match k.key {
            Some(Key::Enter) => Out::Pick(self.choices()[self.sel.min(n - 1)]),
            Some(Key::Escape) => Out::Pick(Choice::Cancel),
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
            _ => Out::Keep,
        }
    }

    /// The mouse in `area` (the main window's views).
    pub fn mouse(&mut self, m: &Mouse, area: R) -> Out {
        let (_, btns) = self.layout(area);
        let at = btns.iter().position(|b| b.contains(m.x, m.y));
        match m.ev {
            MouseEv::Move => {
                self.hover = at;
                Out::Keep
            }
            MouseEv::Down { button: 1, .. } => match at {
                Some(i) => Out::Pick(self.choices()[i]),
                None => Out::Keep,
            },
            _ => Out::Keep,
        }
    }

    pub fn draw(&self, c: &mut Canvas, area: R, pal: &Palette) {
        let (b, btns) = self.layout(area);
        c.rect(area, Rgb::BLACK, 0.42);
        w::on_top(area);
        c.rrect(b.grow(3.0), 8.0, Rgb::BLACK, 0.45);
        c.gradient(b, 6.0, pal.chassis_hi, pal.chassis);
        let strong = self.why != Why::Unsaved;
        let edge = if strong { pal.warn } else { pal.edge };
        c.rrect_stroke(b, 6.0, edge, 1.0, if strong { 2.0 } else { 1.0 });
        let title_col = if strong { pal.warn } else { pal.text };
        let tr = R::new(b.x + PAD, b.y + PAD, b.w - PAD * 2.0, 20.0);
        if strong {
            w::red_lamp(c, tr.x + 6.0, tr.cy(), 5.0, true);
        }
        let tx = if strong { 18.0 } else { 0.0 };
        w::text_in(
            c,
            R::new(tr.x + tx, tr.y, tr.w - tx, tr.h),
            Face::Sans,
            14.0,
            Align::Left,
            title_col,
            1.0,
            &self.title(),
        );
        for (i, line) in self.text().iter().enumerate() {
            w::text_in(
                c,
                R::new(
                    b.x + PAD,
                    tr.bottom() + 10.0 + i as f32 * 18.0,
                    b.w - PAD * 2.0,
                    16.0,
                ),
                Face::Sans,
                10.5,
                Align::Left,
                if i == 0 { pal.text } else { pal.label },
                1.0,
                line,
            );
        }
        let keys = match self.why {
            Why::Unsaved => "Enter: SAVE AND QUIT · Esc: CANCEL · Tab: the next button",
            _ => "Enter or Esc: CANCEL · Tab: the next button",
        };
        w::text_in(
            c,
            R::new(b.x + PAD, btns[0].y - 20.0, b.w - PAD * 2.0, 14.0),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            0.8,
            keys,
        );
        for (i, (r, ch)) in btns.iter().zip(self.choices()).enumerate() {
            w::button(c, *r, pal, ch.label(), self.hover == Some(i), self.sel == i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> Status {
        Status::default()
    }

    fn key(k: Key) -> KeyEvent {
        KeyEvent::key(k)
    }

    #[test]
    fn a_clean_project_quits_at_once_and_unsaved_work_asks() {
        assert_eq!(request(false, false, &st(), "SONG"), Request::QuitNow);
        let Request::Opened(q) = request(false, true, &st(), "SONG") else {
            panic!("unsaved changes ask");
        };
        assert_eq!(q.why, Why::Unsaved);
        assert_eq!(q.title(), "Save changes to SONG?");
        assert_eq!(
            q.choices(),
            &[Choice::SaveQuit, Choice::Quit, Choice::Cancel]
        );
        assert!(q.text()[1].contains("autosave"));
        // A second request while it is open does not quit.
        assert_eq!(request(true, true, &st(), "SONG"), Request::AlreadyOpen);
        assert_eq!(request(true, false, &st(), "SONG"), Request::AlreadyOpen);
    }

    #[test]
    fn recording_or_playing_live_asks_with_cancel_the_default() {
        let rec = Status {
            recording: true,
            playing: true,
            ..st()
        };
        assert_eq!(ask_why(false, &rec), Some(Why::Recording));
        let live_rec = Status {
            live_recording: true,
            ..st()
        };
        assert_eq!(ask_why(false, &live_rec), Some(Why::Recording));
        for s in [
            Status {
                playing: true,
                live: true,
                ..st()
            },
            Status {
                playing: true,
                show: true,
                ..st()
            },
        ] {
            assert_eq!(ask_why(false, &s), Some(Why::Live));
        }
        // Live mode stopped, or plain playing: only unsaved work asks.
        let stopped_live = Status { live: true, ..st() };
        assert_eq!(ask_why(false, &stopped_live), None);
        let playing = Status {
            playing: true,
            ..st()
        };
        assert_eq!(ask_why(false, &playing), None);
        let mut q = QuitAsk::new(Why::Recording, "SONG");
        assert_eq!(q.title(), "Recording in progress");
        assert_eq!(q.choices(), &[Choice::StopSaveQuit, Choice::Cancel]);
        assert_eq!(q.key(&key(Key::Enter)), Out::Pick(Choice::Cancel));
        assert_eq!(q.key(&key(Key::Escape)), Out::Pick(Choice::Cancel));
        q.key(&key(Key::Left));
        assert_eq!(q.key(&key(Key::Enter)), Out::Pick(Choice::StopSaveQuit));
        assert_eq!(QuitAsk::new(Why::Live, "SONG").title(), "Playing live");
    }

    #[test]
    fn the_keys_and_the_mouse_pick_and_each_choice_sends_its_message() {
        let mut q = QuitAsk::new(Why::Unsaved, "SONG");
        assert_eq!(q.key(&key(Key::Enter)), Out::Pick(Choice::SaveQuit));
        assert_eq!(q.key(&key(Key::Escape)), Out::Pick(Choice::Cancel));
        assert_eq!(q.key(&key(Key::Tab)), Out::Keep);
        assert_eq!(q.key(&key(Key::Enter)), Out::Pick(Choice::Quit));
        let back = KeyEvent {
            key: Some(Key::Tab),
            shift: true,
            ..Default::default()
        };
        q.key(&back);
        q.key(&back);
        assert_eq!(q.sel, 2, "Shift+Tab goes round");
        q.key(&key(Key::Right));
        assert_eq!(q.sel, 2);
        // Text keys do nothing (no letter quits by mistake).
        assert_eq!(q.key(&KeyEvent::text("q")), Out::Keep);
        let area = R::new(0.0, 41.0, 1366.0, 700.0);
        let (b, btns) = q.layout(area);
        assert!(btns
            .iter()
            .all(|r| b.contains(r.x, r.y) && r.right() <= b.right()));
        let click = |r: R| Mouse {
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            x: r.cx(),
            y: r.cy(),
            mods: Default::default(),
        };
        assert_eq!(q.mouse(&click(btns[1]), area), Out::Pick(Choice::Quit));
        assert_eq!(q.mouse(&click(b), area), Out::Keep, "outside the buttons");
        assert_eq!(
            Choice::SaveQuit.message(),
            Some(ToEngine::Quit { save: true })
        );
        assert_eq!(
            Choice::StopSaveQuit.message(),
            Some(ToEngine::Quit { save: true })
        );
        assert_eq!(Choice::Quit.message(), Some(ToEngine::Quit { save: false }));
        assert_eq!(Choice::Cancel.message(), None);
    }

    /// Offscreen pictures of the dialogs (`NIRUDAW_SHOTS=<dir>`).
    #[test]
    fn quit_dialog_shots() {
        let Some(dir) = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from) else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        let pal = crate::ui::app::palette();
        for (why, name) in [
            (Why::Unsaved, "quit-unsaved"),
            (Why::Recording, "quit-recording"),
            (Why::Live, "quit-live"),
        ] {
            let (wd, ht) = (1366.0f32, 768.0f32);
            let mut pm = tiny_skia::Pixmap::new(wd as u32, ht as u32).unwrap();
            let mut fonts = niruaudio::gui::canvas::Fonts::new();
            {
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                c.gradient(
                    R::new(0.0, 0.0, wd, ht),
                    0.0,
                    pal.chassis_hi,
                    pal.chassis_lo,
                );
                let q = QuitAsk::new(why, "TFO ALBUM 2027");
                q.draw(&mut c, R::new(0.0, 41.0, wd, ht - 65.0), &pal);
            }
            let _ = w::take_on_top();
            pm.save_png(dir.join(format!("{name}.png"))).unwrap();
        }
    }
}

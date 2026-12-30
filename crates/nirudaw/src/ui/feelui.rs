//! 1.16 feel: the FEEL chooser (docs/NIRUDAW.md, "Feel").
//!
//! FEEL is off by default. The FEEL chip in the top bar (or a track's
//! FEEL chip, or the track menu's FEEL...) opens this dialog: every MIDI
//! track with a suggested role, all unticked the first time. Tick the
//! tracks that play in the band, pick a style and press START FEEL. While
//! FEEL runs every change here is heard at once (and is an undo step;
//! a drag is one step). STOP FEEL turns it off and keeps the settings.
//!
//! Keys: Up/Down pick a track, Space ticks it, Left/Right change its role,
//! Enter starts FEEL (or closes when it runs), Esc closes, F is A/B.
use super::view::{Action, Mouse, MouseEv};
use super::widgets as w;
use crate::feel::{Feel, Role, TrackFeel, MORE};
use crate::ipc::ToEngine;
use crate::model::{Project, TrackKind};
use crate::ops::{Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};

/// A MIDI track in the chooser.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: u32,
    pub name: String,
    pub role: Role,
    /// What FEEL suggests (shown when it is the role in use).
    pub suggested: Option<Role>,
    /// Ticked: in the band.
    pub on: bool,
    pub amount: f32,
}

/// What the mouse is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Tick(usize),
    Role(usize),
    Amount(usize),
    Style,
    Amount_,
    Energy,
    MoreToggle,
    More(usize),
    Breathe,
    Lock,
    NewTake,
    Ab,
    Bake,
    Restore,
    Start,
    Close,
}

/// The dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct FeelPanel {
    pub rows: Vec<Row>,
    pub feel: Feel,
    /// FEEL plays (changes are heard at once).
    pub running: bool,
    pub more: bool,
    /// The keyboard's track.
    pub sel: usize,
    pub scroll: usize,
    pub hover: Option<Hit>,
    drag: Option<Hit>,
    /// A/B: B (as written) is heard.
    pub b: bool,
    /// Audio clips are in the project (LOCK FEEL is offered with
    /// breathing on).
    pub audio: bool,
    /// Clips of the band that keep their notes from before BAKE.
    pub baked: usize,
}

const BOX_W: f32 = 660.0;
const PAD: f32 = 18.0;
const ROW_H: f32 = 22.0;
const MAX_ROWS: usize = 10;

thread_local! {
    /// The last FEEL map the views drew from, and what it was made of.
    static GHOSTS: std::cell::RefCell<Option<(GhostKey, std::rc::Rc<crate::feel::FeelOut>)>> =
        const { std::cell::RefCell::new(None) };
}

#[derive(PartialEq)]
struct GhostKey {
    tracks: Vec<usize>,
    feel: Option<Feel>,
    looping: crate::model::Range,
    time: crate::model::Time,
}

/// What FEEL plays for clip `clip` (its played take, beats from the clip
/// start), for the Edit view's ghost shadows; worked out once per change
/// of the project.
pub fn ghost(p: &Project, clip: u32) -> Option<crate::model::MidiTake> {
    if !p.feel.as_ref().is_some_and(|f| f.on) {
        return None;
    }
    let key = GhostKey {
        tracks: p
            .tracks
            .iter()
            .map(|t| std::sync::Arc::as_ptr(t) as usize)
            .collect(),
        feel: p.feel.as_deref().cloned(),
        looping: p.looping,
        time: p.time.clone(),
    };
    GHOSTS.with(|g| {
        let mut g = g.borrow_mut();
        let fresh = !g.as_ref().is_some_and(|(k, _)| *k == key);
        if fresh {
            let m = crate::feel::project_map(p).unwrap_or_default();
            *g = Some((key, std::rc::Rc::new(m)));
        }
        g.as_ref().and_then(|(_, m)| m.clips.get(&clip).cloned())
    })
}

/// The chip a track shows ("HH 70%", "HH OFF"), None when not in the band.
pub fn chip(t: &crate::model::Track) -> Option<String> {
    t.x.feel.as_ref().map(|f| f.chip())
}

impl FeelPanel {
    /// The dialog for `p`; `focus` picks that track's row.
    pub fn open(p: &Project, focus: Option<u32>, b: bool) -> FeelPanel {
        let rows: Vec<Row> = p
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Instrument)
            .map(|t| {
                let suggested = crate::feel::suggest_role(t);
                match t.x.feel {
                    Some(f) => Row {
                        id: t.id,
                        name: w::track_name(t),
                        role: f.role,
                        suggested,
                        on: f.on,
                        amount: f.amount,
                    },
                    None => Row {
                        id: t.id,
                        name: w::track_name(t),
                        role: suggested.unwrap_or(Role::Keys),
                        suggested,
                        on: false,
                        amount: 1.0,
                    },
                }
            })
            .collect();
        let sel = focus
            .and_then(|id| rows.iter().position(|r| r.id == id))
            .unwrap_or(0);
        let feel = p.feel.as_deref().cloned().unwrap_or_default();
        let mut f = FeelPanel {
            running: feel.on,
            feel,
            rows,
            more: false,
            sel,
            scroll: 0,
            hover: None,
            drag: None,
            b,
            audio: crate::feel::audio_under(p),
            baked: 0,
        };
        f.refresh(p);
        f.keep_sel_visible();
        f
    }

    /// Follow the project (after an undo, a change from elsewhere).
    pub fn refresh(&mut self, p: &Project) {
        if let Some(f) = p.feel.as_ref() {
            self.running = f.on;
            self.feel = (**f).clone();
        } else {
            self.running = false;
        }
        for r in self.rows.iter_mut() {
            if let Some(t) = p.track(r.id) {
                if let Some(f) = t.x.feel {
                    r.role = f.role;
                    r.on = f.on;
                    r.amount = f.amount;
                } else if self.running {
                    r.on = false;
                }
            }
        }
        self.audio = crate::feel::audio_under(p);
        self.baked = self.band_clips(p, true).len();
    }

    fn band_clips(&self, p: &Project, baked: bool) -> Vec<u32> {
        self.rows
            .iter()
            .filter(|r| r.on)
            .filter_map(|r| p.track(r.id))
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.is_midi() && (c.x.pre_feel.is_some() == baked))
            .map(|c| c.id)
            .collect()
    }

    fn keep_sel_visible(&mut self) {
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + MAX_ROWS {
            self.scroll = self.sel + 1 - MAX_ROWS;
        }
    }

    fn row_op(&self, i: usize) -> Op {
        let r = &self.rows[i];
        Op::SetTrack {
            id: r.id,
            field: TrackField::Feel(r.on.then_some(TrackFeel {
                role: r.role,
                amount: r.amount,
                on: true,
            })),
        }
    }

    fn feel_op(&self) -> Op {
        Op::SetFeel {
            feel: Some(self.feel.clone()),
        }
    }

    /// A change to the band's settings: heard at once while FEEL runs.
    fn changed(&self) -> Vec<Action> {
        if self.running {
            vec![Action::Op(self.feel_op())]
        } else {
            vec![Action::Redraw]
        }
    }

    fn row_changed(&self, i: usize) -> Vec<Action> {
        if self.running {
            vec![Action::Op(self.row_op(i))]
        } else {
            vec![Action::Redraw]
        }
    }

    fn locked(&self) -> Option<Vec<Action>> {
        self.feel.locked.then(|| {
            vec![Action::Say(
                "FEEL is locked: click LOCK FEEL to change it".into(),
            )]
        })
    }

    /// START FEEL: the ticked tracks join, FEEL goes on (one undo step).
    pub fn start(&mut self) -> Vec<Action> {
        if !self.rows.iter().any(|r| r.on) {
            return vec![Action::Say(
                "tick the tracks that play in the band first".into(),
            )];
        }
        let mut ops: Vec<Op> = (0..self.rows.len())
            .filter(|&i| self.rows[i].on)
            .map(|i| self.row_op(i))
            .collect();
        self.feel.on = true;
        self.running = true;
        ops.push(self.feel_op());
        vec![
            Action::Op(Op::Batch { ops }),
            Action::Say(format!(
                "FEEL: {} (F: A/B while playing)",
                self.feel.style.name()
            )),
        ]
    }

    /// STOP FEEL: off, the settings and the band kept.
    pub fn stop(&mut self) -> Vec<Action> {
        self.feel.on = false;
        self.running = false;
        vec![Action::Op(self.feel_op()), Action::Say("FEEL off".into())]
    }

    /// The box in `area`, then the places.
    pub fn layout(&self, area: R) -> L {
        let bw = BOX_W.min(area.w - 20.0).max(320.0);
        let shown = self.rows.len().clamp(1, MAX_ROWS);
        let more_h = if self.more { 3.0 * 26.0 + 30.0 } else { 0.0 };
        let warn_h = if self.warn().is_some() { 18.0 } else { 0.0 };
        let h = PAD
            + 22.0
            + 18.0
            + 10.0
            + 28.0
            + 8.0
            + 26.0
            + 14.0
            + 18.0
            + shown as f32 * ROW_H
            + 10.0
            + 22.0
            + more_h
            + warn_h
            + 18.0
            + 30.0
            + PAD;
        let h = h.min(area.h - 10.0).max(200.0);
        let b = R::new(area.cx() - bw * 0.5, area.cy() - h * 0.5, bw, h);
        let x = b.x + PAD;
        let iw = b.w - PAD * 2.0;
        let mut y = b.y + PAD + 22.0 + 18.0 + 10.0;
        let style = R::new(x + 64.0, y, 220.0, 26.0);
        let ab = R::new(b.right() - PAD - 70.0, y, 70.0, 26.0);
        let new_take = R::new(ab.x - 110.0, y, 102.0, 26.0);
        y += 28.0 + 8.0;
        let half = (iw - 20.0) * 0.5;
        let amount = R::new(x + 64.0, y + 4.0, half - 64.0 - 40.0, 18.0);
        let energy = R::new(x + half + 20.0 + 64.0, y + 4.0, half - 64.0 - 40.0, 18.0);
        y += 26.0 + 14.0 + 18.0;
        let list = R::new(x, y, iw, shown as f32 * ROW_H);
        let mut rows = Vec::new();
        for k in 0..shown {
            let ry = y + k as f32 * ROW_H;
            rows.push((
                R::new(x, ry + 2.0, 18.0, 18.0),
                R::new(x + iw * 0.46, ry + 1.0, 130.0, 20.0),
                R::new(x + iw * 0.46 + 140.0, ry + 5.0, iw * 0.54 - 190.0, 12.0),
            ));
        }
        y += shown as f32 * ROW_H + 10.0;
        let more_t = R::new(x, y, 90.0, 20.0);
        y += 22.0;
        let mut more = Vec::new();
        let mut breathe = R::default();
        let mut lock = R::default();
        if self.more {
            for k in 0..MORE.len() {
                let col = (k % 2) as f32;
                let rowy = y + (k / 2) as f32 * 26.0;
                more.push(R::new(
                    x + col * (half + 20.0) + 110.0,
                    rowy + 4.0,
                    half - 110.0 - 40.0,
                    16.0,
                ));
            }
            y += 3.0 * 26.0 + 4.0;
            breathe = R::new(x, y, 180.0, 22.0);
            lock = R::new(x + 190.0, y, 130.0, 22.0);
            y += 26.0;
        }
        let warn = R::new(x, y, iw, 16.0);
        let by = b.bottom() - PAD - 30.0;
        let bwid = (iw - 30.0) / 4.0;
        let btn = |k: usize| R::new(x + k as f32 * (bwid + 10.0), by, bwid, 30.0);
        L {
            b,
            style,
            new_take,
            ab,
            amount,
            energy,
            list,
            rows,
            more_t,
            more,
            breathe,
            lock,
            warn,
            bake: btn(0),
            restore: btn(1),
            start: btn(2),
            close: btn(3),
        }
    }

    fn warn(&self) -> Option<&'static str> {
        (self.feel.breathe && self.audio && !self.feel.locked).then_some(
            "Tempo breathing moves the band under the recorded audio: LOCK FEEL keeps it as it is.",
        )
    }

    fn hit(&self, l: &L, x: f32, y: f32) -> Option<Hit> {
        for (k, (t, r, a)) in l.rows.iter().enumerate() {
            let i = self.scroll + k;
            if i >= self.rows.len() {
                break;
            }
            let line = R::new(l.list.x, t.y - 2.0, l.list.w, ROW_H);
            if r.contains(x, y) {
                return Some(Hit::Role(i));
            }
            if a.grow(4.0).contains(x, y) {
                return Some(Hit::Amount(i));
            }
            if line.contains(x, y) {
                return Some(Hit::Tick(i));
            }
        }
        for (k, r) in l.more.iter().enumerate() {
            if r.grow(4.0).contains(x, y) {
                return Some(Hit::More(k));
            }
        }
        let list = [
            (l.style, Hit::Style),
            (l.new_take, Hit::NewTake),
            (l.ab, Hit::Ab),
            (l.amount.grow(4.0), Hit::Amount_),
            (l.energy.grow(4.0), Hit::Energy),
            (l.more_t, Hit::MoreToggle),
            (l.breathe, Hit::Breathe),
            (l.lock, Hit::Lock),
            (l.bake, Hit::Bake),
            (l.restore, Hit::Restore),
            (l.start, Hit::Start),
            (l.close, Hit::Close),
        ];
        list.iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| *h)
    }

    /// A slider's value from the mouse.
    fn slide(&mut self, l: &L, h: Hit, x: f32) -> Vec<Action> {
        let at = |r: R| ((x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
        match h {
            Hit::Amount_ => {
                self.feel.amount = (at(l.amount) * 100.0).round() / 100.0;
                self.changed()
            }
            Hit::Energy => {
                self.feel.energy = (at(l.energy) * 100.0).round() / 100.0;
                self.changed()
            }
            Hit::More(k) => {
                let (_, lo, hi) = MORE[k];
                let v = lo + (hi - lo) * at(l.more[k]);
                self.feel.more.set(k, (v * 20.0).round() / 20.0);
                self.changed()
            }
            Hit::Amount(i) => {
                let k = i - self.scroll;
                self.rows[i].amount = (at(l.rows[k].2) * 1.5 * 20.0).round() / 20.0;
                self.row_changed(i)
            }
            _ => Vec::new(),
        }
    }

    fn sound_hit(h: Hit) -> bool {
        matches!(
            h,
            Hit::Tick(_)
                | Hit::Role(_)
                | Hit::Amount(_)
                | Hit::Style
                | Hit::Amount_
                | Hit::Energy
                | Hit::More(_)
                | Hit::Breathe
                | Hit::NewTake
        )
    }

    /// A click (`button` 1, or 3 for back) on `h`: the actions, and
    /// whether the dialog closes.
    pub fn press(&mut self, l: &L, h: Hit, x: f32, button: u8, p: &Project) -> (Vec<Action>, bool) {
        if Self::sound_hit(h) {
            if let Some(a) = self.locked() {
                return (a, false);
            }
        }
        let back = button == 3;
        let a = match h {
            Hit::Tick(i) => {
                self.sel = i;
                self.rows[i].on = !self.rows[i].on;
                self.row_changed(i)
            }
            Hit::Role(i) => {
                self.sel = i;
                self.rows[i].role = self.rows[i].role.next(back);
                self.row_changed(i)
            }
            Hit::Style => {
                let s = self.feel.style.next(back);
                self.feel = self.feel.clone().with_style(s);
                self.changed()
            }
            Hit::Amount_ | Hit::Energy | Hit::More(_) | Hit::Amount(_) => {
                self.drag = Some(h);
                self.slide(l, h, x)
            }
            Hit::MoreToggle => {
                self.more = !self.more;
                vec![Action::Redraw]
            }
            Hit::Breathe => {
                self.feel.breathe = !self.feel.breathe;
                self.changed()
            }
            Hit::Lock => {
                self.feel.locked = !self.feel.locked;
                if self.running {
                    vec![Action::Op(self.feel_op())]
                } else {
                    vec![Action::Redraw]
                }
            }
            Hit::NewTake => {
                self.feel.new_take();
                let mut a = self.changed();
                a.push(Action::Say("FEEL: a new take".into()));
                a
            }
            Hit::Ab => self.ab(),
            Hit::Bake => {
                let clips = self.band_clips(p, false);
                if !self.running || clips.is_empty() {
                    vec![Action::Say(
                        "start FEEL first: BAKE writes what FEEL plays".into(),
                    )]
                } else {
                    vec![
                        Action::Op(Op::BakeFeel { clips }),
                        Action::Say("FEEL baked into the clips (Ctrl+Z undoes it)".into()),
                    ]
                }
            }
            Hit::Restore => {
                let clips = self.band_clips(p, true);
                if clips.is_empty() {
                    vec![Action::Say("no baked clips to restore".into())]
                } else {
                    vec![Action::Op(Op::RestoreFeel { clips })]
                }
            }
            Hit::Start => {
                return if self.running {
                    (self.stop(), false)
                } else {
                    (self.start(), false)
                }
            }
            Hit::Close => return (vec![Action::Redraw], true),
        };
        (a, false)
    }

    /// A/B: hear the band as written (B) or with FEEL (A).
    pub fn ab(&mut self) -> Vec<Action> {
        self.b = !self.b;
        vec![Action::Send(ToEngine::FeelAb { b: self.b })]
    }

    pub fn mouse(&mut self, m: &Mouse, area: R, p: &Project) -> (Vec<Action>, bool) {
        let l = self.layout(area);
        match m.ev {
            MouseEv::Move => {
                let h = self.hit(&l, m.x, m.y);
                if h != self.hover {
                    self.hover = h;
                    return (vec![Action::Redraw], false);
                }
                (Vec::new(), false)
            }
            MouseEv::Down { button, .. } if button == 1 || button == 3 => {
                if !l.b.contains(m.x, m.y) {
                    // A click outside closes it.
                    return (vec![Action::Redraw], button == 1);
                }
                match self.hit(&l, m.x, m.y) {
                    Some(h) => self.press(&l, h, m.x, button, p),
                    None => (Vec::new(), false),
                }
            }
            MouseEv::Drag => match self.drag {
                Some(h) if self.feel.locked && Self::sound_hit(h) => (Vec::new(), false),
                Some(h) => (self.slide(&l, h, m.x), false),
                None => (Vec::new(), false),
            },
            MouseEv::Up { .. } => {
                self.drag = None;
                (Vec::new(), false)
            }
            MouseEv::Wheel { dy, .. } => {
                if dy < 0.0 && self.scroll + MAX_ROWS < self.rows.len() {
                    self.scroll += 1;
                } else if dy > 0.0 && self.scroll > 0 {
                    self.scroll -= 1;
                }
                (vec![Action::Redraw], false)
            }
            _ => (Vec::new(), false),
        }
    }

    pub fn key(&mut self, k: &KeyEvent, p: &Project) -> (Vec<Action>, bool) {
        let n = self.rows.len();
        match (k.key, k.ch()) {
            (Some(Key::Escape), _) => (vec![Action::Redraw], true),
            (Some(Key::Enter), _) => {
                if self.running {
                    (vec![Action::Redraw], true)
                } else {
                    (self.start(), false)
                }
            }
            (Some(Key::Up), _) if n > 0 => {
                self.sel = self.sel.saturating_sub(1);
                self.keep_sel_visible();
                (vec![Action::Redraw], false)
            }
            (Some(Key::Down), _) if n > 0 => {
                self.sel = (self.sel + 1).min(n - 1);
                self.keep_sel_visible();
                (vec![Action::Redraw], false)
            }
            (_, Some(' ')) if n > 0 => {
                let l = self.layout(R::new(0.0, 0.0, 1000.0, 1000.0));
                self.press(&l, Hit::Tick(self.sel), 0.0, 1, p)
            }
            (Some(Key::Left), _) | (Some(Key::Right), _) if n > 0 => {
                let l = self.layout(R::new(0.0, 0.0, 1000.0, 1000.0));
                let b = if k.key == Some(Key::Left) { 3 } else { 1 };
                self.press(&l, Hit::Role(self.sel), 0.0, b, p)
            }
            (_, Some('f')) | (_, Some('F')) if !k.ctrl && !k.alt => (self.ab(), false),
            _ => (Vec::new(), false),
        }
    }

    pub fn draw(&self, c: &mut Canvas, area: R, pal: &Palette) {
        let l = self.layout(area);
        let b = l.b;
        c.rect(area, Rgb::BLACK, 0.42);
        w::on_top(area);
        c.rrect(b.grow(3.0), 8.0, Rgb::BLACK, 0.45);
        c.gradient(b, 6.0, pal.chassis_hi, pal.chassis);
        c.rrect_stroke(b, 6.0, pal.edge, 1.0, 1.0);
        let x = b.x + PAD;
        let iw = b.w - PAD * 2.0;
        let hv = |h: Hit| self.hover == Some(h);
        let title = R::new(x, b.y + PAD, iw, 20.0);
        w::lamp(c, title.x + 6.0, title.cy(), 5.0, pal, self.running);
        w::text_in(
            c,
            R::new(title.x + 18.0, title.y, 200.0, title.h),
            Face::Sans,
            14.0,
            Align::Left,
            pal.text,
            1.0,
            if self.running { "FEEL (ON)" } else { "FEEL" },
        );
        let state = if self.feel.locked {
            "LOCKED"
        } else if self.b {
            "B: AS WRITTEN"
        } else {
            ""
        };
        w::text_in(
            c,
            R::new(b.right() - PAD - 200.0, title.y, 200.0, title.h),
            Face::Sans,
            10.0,
            Align::Right,
            pal.warn,
            1.0,
            state,
        );
        w::text_in(
            c,
            R::new(x, title.bottom() + 2.0, iw, 16.0),
            Face::Sans,
            10.0,
            Align::Left,
            pal.label,
            1.0,
            "A band's performance feel on MIDI tracks. Your notes never move; BAKE writes it in.",
        );
        // Style, new take, A/B.
        let cap = |c: &mut Canvas, r: R, t: &str| {
            w::text_in(
                c,
                R::new(r.x - 64.0, r.y, 60.0, r.h),
                Face::Sans,
                9.0,
                Align::Left,
                pal.label,
                1.0,
                t,
            )
        };
        cap(c, l.style, "STYLE");
        w::button(
            c,
            l.style,
            pal,
            &format!("< {} >", self.feel.style.name()),
            hv(Hit::Style),
            true,
        );
        w::button(c, l.new_take, pal, "NEW TAKE", hv(Hit::NewTake), false);
        w::button(
            c,
            l.ab,
            pal,
            if self.b { "A/B: B" } else { "A/B: A" },
            hv(Hit::Ab),
            self.b,
        );
        // Amount, Energy.
        let slider = |c: &mut Canvas, r: R, v: f32, lo: f32, hi: f32, hot: bool, text: &str| {
            c.rrect(r, 3.0, pal.inset, 1.0);
            let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
            let z = if lo < 0.0 { r.x + r.w * 0.5 } else { r.x };
            let at = r.x + r.w * t;
            c.rrect(
                R::new(z.min(at), r.y + 2.0, (at - z).abs().max(2.0), r.h - 4.0),
                2.0,
                pal.accent,
                if hot { 0.95 } else { 0.75 },
            );
            w::text_in(
                c,
                R::new(r.right() + 6.0, r.y, 40.0, r.h),
                Face::Mono,
                9.0,
                Align::Left,
                pal.text,
                1.0,
                text,
            );
        };
        cap(c, l.amount, "AMOUNT");
        slider(
            c,
            l.amount,
            self.feel.amount,
            0.0,
            1.0,
            hv(Hit::Amount_),
            &format!("{:.0}%", self.feel.amount * 100.0),
        );
        cap(c, l.energy, "ENERGY");
        slider(
            c,
            l.energy,
            self.feel.energy,
            0.0,
            1.0,
            hv(Hit::Energy),
            &format!("{:.0}%", self.feel.energy * 100.0),
        );
        // The tracks.
        w::text_in(
            c,
            R::new(x, l.list.y - 18.0, iw, 14.0),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            1.0,
            "TRACKS IN THE BAND: tick them, click the role to change it, drag the amount",
        );
        if self.rows.is_empty() {
            w::text_in(
                c,
                R::new(x, l.list.y, iw, ROW_H),
                Face::Sans,
                10.0,
                Align::Left,
                pal.label,
                1.0,
                "no MIDI tracks in this project yet",
            );
        }
        for (k, (t, r, a)) in l.rows.iter().enumerate() {
            let i = self.scroll + k;
            let Some(row) = self.rows.get(i) else { break };
            let line = R::new(l.list.x - 4.0, t.y - 2.0, l.list.w + 8.0, ROW_H);
            if i == self.sel {
                c.rrect(line, 3.0, pal.accent, 0.10);
            }
            c.rrect(*t, 3.0, if row.on { pal.accent } else { pal.inset }, 1.0);
            if row.on {
                w::text_in(
                    c,
                    *t,
                    Face::Sans,
                    11.0,
                    Align::Center,
                    Rgb(20, 18, 16),
                    1.0,
                    "x",
                );
            }
            w::text_in(
                c,
                R::new(t.right() + 8.0, line.y, r.x - t.right() - 16.0, ROW_H),
                Face::Sans,
                10.5,
                Align::Left,
                if row.on { pal.text } else { pal.label },
                1.0,
                &row.name,
            );
            let guess = if row.suggested == Some(row.role) {
                " (suggested)"
            } else {
                ""
            };
            w::button(
                c,
                *r,
                pal,
                &format!("{}{guess}", row.role.name()),
                hv(Hit::Role(i)),
                row.on,
            );
            if row.on {
                slider(
                    c,
                    *a,
                    row.amount,
                    0.0,
                    1.5,
                    hv(Hit::Amount(i)),
                    &format!("{:.0}%", row.amount * 100.0),
                );
            }
        }
        if self.rows.len() > MAX_ROWS {
            w::text_in(
                c,
                R::new(x, l.list.bottom(), iw, 10.0),
                Face::Sans,
                8.0,
                Align::Right,
                pal.label,
                1.0,
                &format!(
                    "{}-{} of {} (wheel)",
                    self.scroll + 1,
                    (self.scroll + MAX_ROWS).min(self.rows.len()),
                    self.rows.len()
                ),
            );
        }
        // More.
        w::button(
            c,
            l.more_t,
            pal,
            if self.more { "MORE -" } else { "MORE +" },
            hv(Hit::MoreToggle),
            self.more,
        );
        if self.more {
            for (k, r) in l.more.iter().enumerate() {
                let (name, lo, hi) = MORE[k];
                w::text_in(
                    c,
                    R::new(r.x - 110.0, r.y, 104.0, r.h),
                    Face::Sans,
                    9.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    name,
                );
                let v = self.feel.more.get(k);
                let txt = if lo < 0.0 {
                    format!("{v:+.2}")
                } else {
                    format!("{:.0}%", v / hi * 200.0)
                };
                slider(c, *r, v, lo, hi, hv(Hit::More(k)), &txt);
            }
            w::button(
                c,
                l.breathe,
                pal,
                if self.feel.breathe {
                    "TEMPO BREATHING: ON"
                } else {
                    "TEMPO BREATHING: OFF"
                },
                hv(Hit::Breathe),
                self.feel.breathe,
            );
            w::button(
                c,
                l.lock,
                pal,
                if self.feel.locked {
                    "LOCKED"
                } else {
                    "LOCK FEEL"
                },
                hv(Hit::Lock),
                self.feel.locked,
            );
        }
        if let Some(t) = self.warn() {
            w::text_in(c, l.warn, Face::Sans, 9.5, Align::Left, pal.warn, 1.0, t);
        }
        w::text_in(
            c,
            R::new(x, l.start.y - 18.0, iw, 14.0),
            Face::Sans,
            8.5,
            Align::Left,
            pal.label,
            0.8,
            "Enter: START FEEL · Space: tick · Left/Right: role · F: A/B · Esc: close",
        );
        w::button(c, l.bake, pal, "BAKE INTO CLIPS", hv(Hit::Bake), false);
        w::button(
            c,
            l.restore,
            pal,
            &if self.baked > 0 {
                format!("RESTORE PRE-FEEL ({})", self.baked)
            } else {
                "RESTORE PRE-FEEL".to_string()
            },
            hv(Hit::Restore),
            false,
        );
        w::button(
            c,
            l.start,
            pal,
            if self.running {
                "STOP FEEL"
            } else {
                "START FEEL"
            },
            hv(Hit::Start),
            !self.running,
        );
        w::button(c, l.close, pal, "CLOSE", hv(Hit::Close), false);
    }
}

/// The dialog's places.
pub struct L {
    pub b: R,
    pub style: R,
    pub new_take: R,
    pub ab: R,
    pub amount: R,
    pub energy: R,
    pub list: R,
    /// Per shown row: the tick, the role, the amount.
    pub rows: Vec<(R, R, R)>,
    pub more_t: R,
    pub more: Vec<R>,
    pub breathe: R,
    pub lock: R,
    pub warn: R,
    pub bake: R,
    pub restore: R,
    pub start: R,
    pub close: R,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feel::Style;
    use crate::ops::apply;

    fn proj() -> Project {
        let mut p = Project::new("band");
        for (n, plugin) in [
            ("KICK", "nirusample"),
            ("HAT", "nirusample"),
            ("BASS", "nirubass"),
            ("PAD", "nirusynth"),
        ] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: n.into(),
                    plugin: Some(plugin.into()),
                    index: None,
                },
            )
            .unwrap();
        }
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: "GTR".into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        p
    }

    fn ops(a: &[Action]) -> Vec<Op> {
        a.iter()
            .filter_map(|a| match a {
                Action::Op(o) => Some(o.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn it_lists_midi_tracks_suggested_and_unticked_and_starts_only_ticked() {
        let mut p = proj();
        let mut f = FeelPanel::open(&p, None, false);
        assert_eq!(f.rows.len(), 4, "only MIDI tracks");
        assert!(f.rows.iter().all(|r| !r.on), "all unticked");
        let roles: Vec<Role> = f.rows.iter().map(|r| r.role).collect();
        assert_eq!(roles, vec![Role::Kick, Role::Hihat, Role::Bass, Role::Pad]);
        assert!(!f.running && p.feel.is_none());
        // Start with nothing ticked: it says so, nothing changes.
        assert!(ops(&f.start()).is_empty());
        let area = R::new(0.0, 0.0, 1400.0, 900.0);
        let l = f.layout(area);
        f.press(&l, Hit::Tick(0), 0.0, 1, &p);
        f.press(&l, Hit::Tick(1), 0.0, 1, &p);
        // Not running: nothing is sent until START.
        assert!(ops(&f.press(&l, Hit::Style, 0.0, 1, &p).0).is_empty());
        let a = f.start();
        for o in ops(&a) {
            apply(&mut p, &o).unwrap();
        }
        assert!(p.feel.as_ref().unwrap().on);
        assert_eq!(p.feel.as_ref().unwrap().style, Style::FuneralDoom);
        let band: Vec<&str> = p
            .tracks
            .iter()
            .filter(|t| t.x.feel.is_some())
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(band, vec!["KICK", "HAT"]);
        // Running: a change is sent at once; reopening shows the band.
        let o = ops(&f.press(&l, Hit::Tick(2), 0.0, 1, &p).0);
        assert_eq!(o.len(), 1);
        apply(&mut p, &o[0]).unwrap();
        let g = FeelPanel::open(&p, Some(p.tracks[2].id), false);
        assert!(g.running && g.rows[2].on && g.sel == 2);
        // STOP: off, the band kept.
        for o in ops(&f.stop()) {
            apply(&mut p, &o).unwrap();
        }
        assert!(!p.feel.as_ref().unwrap().on);
        assert!(p.tracks[0].x.feel.is_some());
    }

    #[test]
    fn keys_tick_change_roles_ab_and_lock_refuses() {
        let p = proj();
        let mut f = FeelPanel::open(&p, None, false);
        f.key(&KeyEvent::key(Key::Down), &p);
        assert_eq!(f.sel, 1);
        f.key(&KeyEvent::key(Key::Right), &p);
        assert_eq!(f.rows[1].role, Role::Ride);
        f.key(&KeyEvent::key(Key::Left), &p);
        assert_eq!(f.rows[1].role, Role::Hihat);
        f.key(&KeyEvent::text(" "), &p);
        assert!(f.rows[1].on);
        let (a, _) = f.key(&KeyEvent::text("f"), &p);
        assert_eq!(a, vec![Action::Send(ToEngine::FeelAb { b: true })]);
        f.feel.locked = true;
        let l = f.layout(R::new(0.0, 0.0, 1400.0, 900.0));
        let before = f.feel.clone();
        let (a, _) = f.press(&l, Hit::Style, 0.0, 1, &p);
        assert!(matches!(a[0], Action::Say(_)));
        assert_eq!(f.feel, before);
        let (_, close) = f.key(&KeyEvent::key(Key::Escape), &p);
        assert!(close);
    }

    #[test]
    fn every_place_is_inside_the_box_and_hits_back() {
        let p = proj();
        let mut f = FeelPanel::open(&p, None, false);
        f.more = true;
        f.feel.breathe = true;
        f.audio = true;
        for area in [
            R::new(0.0, 0.0, 1920.0, 1000.0),
            R::new(0.0, 0.0, 1000.0, 700.0),
        ] {
            let l = f.layout(area);
            for (r, h) in [
                (l.style, Hit::Style),
                (l.ab, Hit::Ab),
                (l.new_take, Hit::NewTake),
                (l.start, Hit::Start),
                (l.close, Hit::Close),
                (l.bake, Hit::Bake),
                (l.breathe, Hit::Breathe),
                (l.lock, Hit::Lock),
            ] {
                assert!(
                    l.b.contains(r.x, r.y) && l.b.contains(r.right() - 1.0, r.bottom() - 1.0),
                    "{h:?}"
                );
                assert_eq!(f.hit(&l, r.cx(), r.cy()), Some(h));
            }
            assert_eq!(
                f.hit(&l, l.rows[1].1.cx(), l.rows[1].1.cy()),
                Some(Hit::Role(1))
            );
        }
    }
}

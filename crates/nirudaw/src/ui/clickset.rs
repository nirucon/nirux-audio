//! 1.6.4 click: the click's level, accent, sound and subdivision. The
//! same controls are in the top bar's CLICK menu (right-click the click
//! button) and in Settings, TIME, Click. A slider drag is one undo step
//! (`Op::SetClickLevel`), a double click resets it, choosing a sound plays
//! it once (PREVIEW plays it again, the accent and a plain count in turn).
use super::widgets as w;
use crate::ipc::ToEngine;
use crate::model::{
    click_sub_name, Click, ClickSound, CLICK_ACCENT_DB, CLICK_ACCENT_MAX, CLICK_DB_DEFAULT,
    CLICK_DB_MAX, CLICK_DB_MIN, CLICK_SUBS,
};
use crate::ops::Op;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};

/// The two sliders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slider {
    Level,
    Accent,
}

/// What a click on the controls hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClickHit {
    Slider(Slider),
    Sound(ClickSound),
    Sub(u8),
    Preview,
    /// The CLICK menu's ON switch.
    On,
}

/// What the controls ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Op(Op),
    Send(ToEngine),
}

const LABEL_W: f32 = 58.0;
const VALUE_W: f32 = 58.0;
const ROW: f32 = 30.0;
const H: f32 = 22.0;

/// The slider's range (dB).
fn range(s: Slider) -> (f32, f32) {
    match s {
        Slider::Level => (CLICK_DB_MIN, CLICK_DB_MAX),
        Slider::Accent => (0.0, CLICK_ACCENT_MAX),
    }
}

/// The slider's value now (dB).
pub fn value(s: Slider, c: &Click) -> f32 {
    match s {
        Slider::Level => c.volume_db,
        Slider::Accent => c.accent_db,
    }
}

/// The slider's position (0..1).
pub fn frac(s: Slider, c: &Click) -> f32 {
    let (lo, hi) = range(s);
    ((value(s, c) - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// The value shown beside a slider.
pub fn value_text(s: Slider, c: &Click) -> String {
    let v = value(s, c);
    match s {
        Slider::Level if v.abs() < 0.05 => "0 dB".into(),
        Slider::Level => format!("{v:+.1} dB"),
        Slider::Accent => format!("+{v:.1} dB"),
    }
}

/// The level op with slider `s` at `db` (snapped to 0.5 dB).
pub fn set(s: Slider, c: &Click, db: f32) -> Op {
    let (lo, hi) = range(s);
    let db = ((db * 2.0).round() / 2.0).clamp(lo, hi);
    let (mut v, mut a) = (c.volume_db, c.accent_db);
    match s {
        Slider::Level => v = db,
        Slider::Accent => a = db,
    }
    Op::SetClickLevel {
        volume_db: v,
        accent_db: a,
    }
}

/// The level op with slider `s` back at its default.
pub fn reset(s: Slider, c: &Click) -> Op {
    let (mut v, mut a) = (c.volume_db, c.accent_db);
    match s {
        Slider::Level => v = CLICK_DB_DEFAULT,
        Slider::Accent => a = CLICK_ACCENT_DB,
    }
    Op::SetClickLevel {
        volume_db: v,
        accent_db: a,
    }
}

/// The slider's value for mouse x in its track `r`.
pub fn at_x(s: Slider, r: R, x: f32) -> f32 {
    let (lo, hi) = range(s);
    let f = ((x - r.x - 6.0) / (r.w - 12.0).max(1.0)).clamp(0.0, 1.0);
    lo + f * (hi - lo)
}

/// A row label: (x, y, text).
pub type Label = (f32, f32, &'static str);

/// The controls from (x, y) in width `wd`: their rects, the row labels
/// and the height used. Wide (Settings): the two sliders share a row.
pub fn layout(x: f32, y: f32, wd: f32) -> (Vec<(R, ClickHit)>, Vec<Label>, f32) {
    let mut hits = Vec::new();
    let mut labels = Vec::new();
    let cx = x + LABEL_W;
    let cw = (wd - LABEL_W).max(120.0);
    let mut yy = y;
    if wd >= 480.0 {
        let half = (wd - 12.0) / 2.0;
        for (k, (s, l)) in [(Slider::Level, "LEVEL"), (Slider::Accent, "ACCENT")]
            .into_iter()
            .enumerate()
        {
            let hx = x + k as f32 * (half + 12.0);
            labels.push((hx, yy, l));
            hits.push((
                R::new(hx + LABEL_W, yy, half - LABEL_W - VALUE_W, H),
                ClickHit::Slider(s),
            ));
        }
        yy += ROW;
    } else {
        for (s, l) in [(Slider::Level, "LEVEL"), (Slider::Accent, "ACCENT")] {
            labels.push((x, yy, l));
            hits.push((R::new(cx, yy, cw - VALUE_W - 6.0, H), ClickHit::Slider(s)));
            yy += ROW;
        }
    }
    // The sounds: one row when they fit at 58 px, else two of three.
    labels.push((x, yy, "SOUND"));
    let per = if cw >= 6.0 * 62.0 { 6 } else { 3 };
    let bw = (cw - 6.0 * (per as f32 - 1.0)) / per as f32;
    for (k, s) in ClickSound::ALL.iter().enumerate() {
        let (row, col) = (k / per, k % per);
        hits.push((
            R::new(cx + col as f32 * (bw + 6.0), yy + row as f32 * ROW, bw, H),
            ClickHit::Sound(*s),
        ));
    }
    yy += ROW * (6 / per) as f32;
    labels.push((x, yy, "SUB"));
    let sw = ((cw - 6.0 * 3.0) / 4.0).min(90.0);
    for (k, sub) in CLICK_SUBS.iter().enumerate() {
        hits.push((
            R::new(cx + k as f32 * (sw + 6.0), yy, sw, H),
            ClickHit::Sub(*sub),
        ));
    }
    let pw = (cw - 3.0 * (sw + 6.0)).clamp(70.0, 110.0);
    hits.push((R::new(cx + cw - pw, yy, pw, H), ClickHit::Preview));
    yy += ROW;
    (hits, labels, yy - y)
}

/// Draw the controls laid out by `layout`.
pub fn draw(
    c: &mut Canvas,
    pal: &Palette,
    click: &Click,
    hits: &[(R, ClickHit)],
    labels: &[Label],
    hover: Option<ClickHit>,
) {
    for (x, y, l) in labels {
        c.text_spaced(
            Face::Sans,
            8.5,
            *x,
            y + H / 2.0 - 5.5,
            Align::Left,
            pal.label,
            1.0,
            l,
            1.0,
        );
    }
    for (r, h) in hits {
        let hot = hover == Some(*h);
        match h {
            ClickHit::Slider(s) => {
                slider(c, *r, pal, frac(*s, click), hot);
                w::text_in(
                    c,
                    R::new(r.right() + 4.0, r.y, VALUE_W - 4.0, r.h),
                    Face::Sans,
                    10.0,
                    Align::Left,
                    pal.text,
                    1.0,
                    &value_text(*s, click),
                );
            }
            ClickHit::Sound(s) => w::button(c, *r, pal, s.name(), hot, click.sound == *s),
            ClickHit::Sub(n) => w::button(c, *r, pal, click_sub_name(*n), hot, click.sub == *n),
            ClickHit::Preview => w::button(c, *r, pal, "PREVIEW", hot, false),
            ClickHit::On => w::button(
                c,
                *r,
                pal,
                if click.on { "ON" } else { "OFF" },
                hot,
                click.on,
            ),
        }
    }
}

/// A horizontal slider: a groove, the filled part and a cap.
pub fn slider(c: &mut Canvas, r: R, pal: &Palette, f: f32, hot: bool) {
    let groove = R::new(r.x + 6.0, r.cy() - 2.0, r.w - 12.0, 4.0);
    c.rrect(groove, 2.0, Rgb::BLACK, 0.6);
    let x = groove.x + f.clamp(0.0, 1.0) * groove.w;
    c.rrect(
        R::new(groove.x, groove.y, x - groove.x, groove.h),
        2.0,
        pal.accent,
        0.7,
    );
    let cap = R::new((x - 6.0).round(), r.cy() - 8.0, 12.0, 16.0);
    c.rrect(cap.grow(0.5), 3.0, Rgb::BLACK, 0.5);
    c.gradient(
        cap,
        2.5,
        pal.knob_hi.mix(Rgb::WHITE, if hot { 0.15 } else { 0.05 }),
        pal.knob,
    );
    c.rect(
        R::new(cap.cx() - 0.75, cap.y + 3.0, 1.5, cap.h - 6.0),
        pal.accent,
        0.9,
    );
}

/// The controls' state between events: the slider held and its track,
/// and which preview plays next (the accent, then a plain count).
#[derive(Clone, Copy, Debug, Default)]
pub struct Drag {
    pub held: Option<(Slider, R)>,
    pub plain_next: bool,
}

impl Drag {
    /// A press on `h` (in rect `r`): what it asks for.
    pub fn press(&mut self, h: ClickHit, r: R, x: f32, double: bool, click: &Click) -> Vec<Out> {
        match h {
            ClickHit::Slider(s) if double => {
                self.held = None;
                vec![Out::Op(reset(s, click))]
            }
            ClickHit::Slider(s) => {
                self.held = Some((s, r));
                vec![Out::Op(set(s, click, at_x(s, r, x)))]
            }
            ClickHit::Sound(s) => {
                let mut c = click.clone();
                c.sound = s;
                self.plain_next = true;
                vec![
                    Out::Op(Op::SetClick { click: c }),
                    Out::Send(ToEngine::ClickPreview {
                        sound: s,
                        accent: true,
                    }),
                ]
            }
            ClickHit::Sub(n) => {
                let mut c = click.clone();
                c.sub = n;
                vec![Out::Op(Op::SetClick { click: c })]
            }
            ClickHit::Preview => {
                let accent = !self.plain_next;
                self.plain_next = !self.plain_next;
                vec![Out::Send(ToEngine::ClickPreview {
                    sound: click.sound,
                    accent,
                })]
            }
            ClickHit::On => {
                let mut c = click.clone();
                c.on = !c.on;
                vec![Out::Op(Op::SetClick { click: c })]
            }
        }
    }

    /// The mouse moved with the button down.
    pub fn drag(&mut self, x: f32, click: &Click) -> Option<Out> {
        let (s, r) = self.held?;
        let op = set(s, click, at_x(s, r, x));
        // Only when the value changes (each op rebuilds the program).
        match &op {
            Op::SetClickLevel {
                volume_db,
                accent_db,
            } if *volume_db == click.volume_db && *accent_db == click.accent_db => None,
            _ => Some(Out::Op(op)),
        }
    }

    pub fn release(&mut self) -> bool {
        self.held.take().is_some()
    }

    /// The wheel over a slider: 1 dB a notch (0.5 with Shift).
    pub fn wheel(h: ClickHit, dy: f32, fine: bool, click: &Click) -> Option<Out> {
        let ClickHit::Slider(s) = h else {
            return None;
        };
        let step = if fine { 0.5 } else { 1.0 };
        Some(Out::Op(set(s, click, value(s, click) + dy.signum() * step)))
    }
}

/// The top bar's CLICK menu (right-click the click button).
#[derive(Default)]
pub struct ClickPop {
    pub open: bool,
    pub drag: Drag,
}

const POP_W: f32 = 380.0;
const PAD: f32 = 12.0;

impl ClickPop {
    /// Under the click button, inside the window.
    pub fn rect(&self, button: R, win_w: f32) -> R {
        let (_, _, h) = layout(0.0, 0.0, POP_W - PAD * 2.0);
        let x = (button.x - 40.0).min(win_w - POP_W - 6.0).max(6.0);
        R::new(
            x.round(),
            (button.bottom() + 8.0).round(),
            POP_W,
            (h + PAD * 2.0 + 26.0 + 16.0).round(),
        )
    }

    /// The controls in the menu at `r` (the ON switch in the title row).
    pub fn hits(&self, r: R) -> (Vec<(R, ClickHit)>, Vec<Label>) {
        let (mut hits, labels, _) = layout(r.x + PAD, r.y + PAD + 26.0, r.w - PAD * 2.0);
        hits.push((
            R::new(r.right() - PAD - 60.0, r.y + PAD - 2.0, 60.0, 20.0),
            ClickHit::On,
        ));
        (hits, labels)
    }

    pub fn hit(&self, r: R, x: f32, y: f32) -> Option<ClickHit> {
        self.hits(r)
            .0
            .into_iter()
            .find(|(hr, _)| hr.contains(x, y))
            .map(|(_, h)| h)
    }

    pub fn draw(
        &self,
        c: &mut Canvas,
        r: R,
        pal: &Palette,
        click: &Click,
        hover: Option<ClickHit>,
    ) {
        w::on_top(r.grow(4.0));
        c.rrect(r.grow(2.0), 7.0, Rgb::BLACK, 0.35);
        c.rrect(r, 6.0, pal.chassis_hi.mix(Rgb::BLACK, 0.25), 0.98);
        c.rrect_stroke(r, 6.0, pal.edge, 1.0, 1.0);
        c.text_spaced(
            Face::Sans,
            9.0,
            r.x + PAD,
            r.y + PAD + 3.0,
            Align::Left,
            pal.label,
            1.0,
            "CLICK",
            1.0,
        );
        let (hits, labels) = self.hits(r);
        draw(c, pal, click, &hits, &labels, hover);
        w::text_in(
            c,
            R::new(r.x + PAD, r.bottom() - PAD - 14.0, r.w - PAD * 2.0, 12.0),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            1.0,
            "Double-click a slider to reset it. Never in an export.",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_snap_clamp_and_reset() {
        let c = Click::default();
        assert_eq!(
            set(Slider::Level, &c, -7.3),
            Op::SetClickLevel {
                volume_db: -7.5,
                accent_db: CLICK_ACCENT_DB
            }
        );
        assert_eq!(
            set(Slider::Level, &c, 40.0),
            Op::SetClickLevel {
                volume_db: CLICK_DB_MAX,
                accent_db: CLICK_ACCENT_DB
            }
        );
        let mut d = c.clone();
        d.accent_db = 0.0;
        d.volume_db = 0.0;
        assert_eq!(
            reset(Slider::Accent, &d),
            Op::SetClickLevel {
                volume_db: 0.0,
                accent_db: CLICK_ACCENT_DB
            }
        );
        // The track's ends are the range's ends.
        let r = R::new(100.0, 0.0, 212.0, 22.0);
        assert_eq!(at_x(Slider::Level, r, 0.0), CLICK_DB_MIN);
        assert_eq!(at_x(Slider::Accent, r, 1000.0), CLICK_ACCENT_MAX);
    }

    #[test]
    fn a_sound_is_chosen_and_heard_and_preview_alternates() {
        let c = Click::default();
        let mut d = Drag::default();
        let out = d.press(
            ClickHit::Sound(ClickSound::Wood),
            R::default(),
            0.0,
            false,
            &c,
        );
        assert!(
            matches!(&out[0], Out::Op(Op::SetClick { click }) if click.sound == ClickSound::Wood)
        );
        assert_eq!(
            out[1],
            Out::Send(ToEngine::ClickPreview {
                sound: ClickSound::Wood,
                accent: true
            })
        );
        let a = d.press(ClickHit::Preview, R::default(), 0.0, false, &c);
        let b = d.press(ClickHit::Preview, R::default(), 0.0, false, &c);
        assert_ne!(a, b);
    }

    #[test]
    fn every_control_fits_the_menu_and_none_overlap() {
        // Settings (wide) too.
        let (wide, _, h) = layout(10.0, 10.0, 528.0);
        let area = R::new(10.0, 10.0, 528.0, h);
        assert_eq!(h, ROW * 3.0);
        for (a, _) in &wide {
            assert!(a.x >= area.x && a.right() <= area.right() + 0.01, "{a:?}");
        }
        let p = ClickPop::default();
        let r = p.rect(R::new(500.0, 6.0, 30.0, 30.0), 1366.0);
        let (hits, _) = p.hits(r);
        assert_eq!(hits.len(), 2 + 6 + 3 + 1 + 1);
        for (i, (a, _)) in hits.iter().enumerate() {
            assert!(
                a.x >= r.x && a.right() <= r.right() && a.bottom() <= r.bottom(),
                "{a:?}"
            );
            for (b, _) in &hits[i + 1..] {
                let apart =
                    a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                assert!(apart, "{a:?} {b:?}");
            }
        }
    }
}

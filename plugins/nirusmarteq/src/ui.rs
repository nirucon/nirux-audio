//! The editor's own displays: the curve (learned spectrum, target, the
//! EQ and its handles), the band list with each band's reason, the
//! actions (LEARN, KEEP, SAVE STYLE, TO NIRUEQ) and the role and style
//! pickers. Each display lists its spots once (`spots`); drawing, the
//! mouse and the help read that one list.
use crate::analysis::{band_freq, smooth, FLOOR, NB};
use crate::eq::{effective, response_db, BandSet};
use crate::learn::{self, scope, State};
use crate::params::*;
use crate::propose::fmt_hz;
use crate::styles;
use crate::targets::{role_at, ROLES, STYLE_LABELS, STYLE_OWN};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};
use std::sync::Mutex;

pub const CURVE: u32 = 0;
pub const LIST: u32 = 1;
pub const ACTIONS: u32 = 2;
pub const PICK: u32 = 3;

const F_LO: f32 = 20.0;
const F_HI: f32 = 20000.0;
const RANGE_DB: f32 = 18.0;
/// The spectrum's scale: this many dB under the target's top fill the plot.
const SPEC_SPAN: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Handle(usize),
    Lamp(usize),
    Type(usize),
    Row(usize),
    Learn,
    Keep,
    SaveStyle,
    ToNirueq,
    Role(usize),
    Style(usize),
}

static HOVER: Mutex<Option<(u32, Spot)>> = Mutex::new(None);
static DRAG: Mutex<Option<(usize, f32, f32)>> = Mutex::new(None);
/// A line for the actions display ("SAVED TFO FOR GUITAR").
static NOTE: Mutex<(String, u64)> = Mutex::new((String::new(), 0));

fn hover(id: u32) -> Option<Spot> {
    HOVER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .and_then(|(i, s)| (i == id).then_some(s))
}

fn set_note(t: impl Into<String>) {
    let mut n = NOTE.lock().unwrap_or_else(|e| e.into_inner());
    n.0 = t.into();
    n.1 += 1;
}

fn note() -> (String, u64) {
    NOTE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn sget(s: &Shared, i: usize) -> f32 {
    s.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

fn values(s: &Shared) -> Vec<f32> {
    s.snapshot()
}

fn role_of(v: &[f32]) -> usize {
    (v[ROLE].round().max(0.0) as usize).min(ROLES.len() - 1)
}

fn style_of(v: &[f32]) -> usize {
    (v[STYLE].round().max(0.0) as usize).min(STYLE_OWN)
}

// --------------------------------------------------------------- geometry

pub fn plot_rect(r: R) -> R {
    R::new(r.x + 34.0, r.y + 22.0, r.w - 46.0, r.h - 40.0)
}

fn fx(p: &R, f: f32) -> f32 {
    p.x + p.w * (f.max(F_LO) / F_LO).ln() / (F_HI / F_LO).ln()
}

fn xf(p: &R, x: f32) -> f32 {
    F_LO * (F_HI / F_LO).powf(((x - p.x) / p.w).clamp(0.0, 1.0))
}

fn fy(p: &R, db: f32) -> f32 {
    let t = (db.clamp(-RANGE_DB * 1.2, RANGE_DB * 1.2) / RANGE_DB) * 0.5;
    p.y + p.h * (0.5 - t)
}

fn yd(p: &R, y: f32) -> f32 {
    (0.5 - (y - p.y) / p.h) * 2.0 * RANGE_DB
}

fn sy(p: &R, rel: f32) -> f32 {
    let t = ((rel + SPEC_SPAN) / (SPEC_SPAN + 16.0)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

fn bands_of(v: &[f32]) -> [Option<BandSet>; BANDS] {
    let a = v[AMOUNT] * 0.01;
    let mut out = [None; BANDS];
    for (b, o) in out.iter_mut().enumerate() {
        *o = effective(v, b, a);
    }
    out
}

/// Where a band's handle sits.
fn handle_at(p: &R, v: &[f32], b: usize, sr: f32) -> Option<(f32, f32)> {
    let kind = v[band(b, B_TYPE)].round() as usize;
    if kind == T_OFF {
        return None;
    }
    let f = v[band(b, B_FREQ)];
    let all = bands_of(v);
    let db = if has_gain(kind) {
        v[band(b, B_GAIN)] * v[AMOUNT] * 0.01
    } else {
        response_db(&all, sr, f)
    };
    Some((fx(p, f), fy(p, db)))
}

fn list_row(r: R, b: usize) -> R {
    R::new(r.x + 6.0, r.y + 24.0 + b as f32 * 28.0, r.w - 12.0, 26.0)
}

fn action_rects(r: R) -> [(Spot, R); 4] {
    let w = r.w - 16.0;
    let at = |i: f32| R::new(r.x + 8.0, r.y + 8.0 + i * 38.0, w, 32.0);
    [
        (Spot::Learn, at(0.0)),
        (Spot::Keep, at(1.0)),
        (Spot::SaveStyle, at(2.0)),
        (Spot::ToNirueq, at(3.0)),
    ]
}

fn pick_rects(r: R) -> Vec<(Spot, R)> {
    let mut v = Vec::new();
    let per = ROLES.len().div_ceil(2);
    let cw = (r.w - 16.0) / per as f32;
    for i in 0..ROLES.len() {
        let (row, col) = (i / per, i % per);
        v.push((
            Spot::Role(i),
            R::new(
                r.x + 8.0 + col as f32 * cw,
                r.y + 8.0 + row as f32 * 26.0,
                cw - 4.0,
                22.0,
            ),
        ));
    }
    let sw = (r.w - 16.0) / STYLE_LABELS.len() as f32;
    for i in 0..STYLE_LABELS.len() {
        v.push((
            Spot::Style(i),
            R::new(r.x + 8.0 + i as f32 * sw, r.y + 62.0, sw - 4.0, 30.0),
        ));
    }
    v
}

fn spot_at(id: u32, x: f32, y: f32, r: R, s: &Shared) -> Option<Spot> {
    match id {
        CURVE => {
            let p = plot_rect(r);
            let v = values(s);
            let sr = s.sample_rate.get().max(8000.0);
            let mut best: Option<(usize, f32)> = None;
            for b in 0..BANDS {
                if let Some((hx, hy)) = handle_at(&p, &v, b, sr) {
                    let d = ((hx - x).powi(2) + (hy - y).powi(2)).sqrt();
                    if d < 10.0 && best.is_none_or(|(_, e)| d < e) {
                        best = Some((b, d));
                    }
                }
            }
            best.map(|(b, _)| Spot::Handle(b))
        }
        LIST => (0..BANDS).find_map(|b| {
            let row = list_row(r, b);
            if !row.contains(x, y) {
                return None;
            }
            Some(if x < row.x + 22.0 {
                Spot::Lamp(b)
            } else if x < row.x + 100.0 {
                Spot::Type(b)
            } else {
                Spot::Row(b)
            })
        }),
        ACTIONS => action_rects(r)
            .into_iter()
            .find(|(_, rr)| rr.contains(x, y))
            .map(|(sp, _)| sp),
        PICK => pick_rects(r)
            .into_iter()
            .find(|(_, rr)| rr.contains(x, y))
            .map(|(sp, _)| sp),
        _ => None,
    }
}

// ---------------------------------------------------------------- drawing

#[allow(clippy::too_many_arguments)]
fn button(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    label: &str,
    sub: &str,
    on: bool,
    hot: bool,
    dim: bool,
) {
    let bg = if on { pal.accent } else { pal.inset };
    c.rrect(r, 4.0, bg, if on { 0.9 } else { 1.0 });
    c.rrect_stroke(
        r.shrink(0.5),
        4.0,
        pal.edge,
        if hot { 1.0 } else { 0.6 },
        1.0,
    );
    let fg = if on { pal.chassis } else { pal.text };
    let a = if dim { 0.45 } else { 1.0 };
    if sub.is_empty() {
        c.text(
            Face::Sans,
            9.5,
            r.cx(),
            r.cy() - 6.0,
            Align::Center,
            fg,
            a,
            label,
        );
    } else {
        c.text(
            Face::Sans,
            9.0,
            r.cx(),
            r.cy() - 11.0,
            Align::Center,
            fg,
            a,
            label,
        );
        c.text(
            Face::Sans,
            7.5,
            r.cx(),
            r.cy() + 1.0,
            Align::Center,
            fg,
            a * 0.8,
            sub,
        );
    }
}

pub fn draw_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    if id != CURVE {
        if id == LIST || id == ACTIONS {
            c.rrect(rect, 5.0, pal.inset, 0.5);
        }
        return;
    }
    let p = plot_rect(rect);
    c.rrect(rect, 5.0, Rgb::BLACK, 0.35);
    c.rrect(rect.shrink(1.0), 4.5, pal.lcd_bg, 1.0);
    let ink = pal.lcd_on;
    let labels = [
        (20.0, "20"),
        (50.0, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1K"),
        (2000.0, "2K"),
        (5000.0, "5K"),
        (10000.0, "10K"),
        (20000.0, "20K"),
    ];
    let mut f = 20.0f32;
    while f <= 20000.0 {
        let named = labels.iter().any(|(g, _)| (*g - f).abs() < 0.5);
        let x = fx(&p, f);
        c.line(
            x,
            p.y,
            x,
            p.bottom(),
            ink,
            if named { 0.16 } else { 0.07 },
            1.0,
        );
        let step = 10f32.powf(f.log10().floor());
        f += step;
    }
    for (f, t) in labels {
        let x = fx(&p, f);
        let align = if f <= 20.0 {
            Align::Left
        } else if f >= 20000.0 {
            Align::Right
        } else {
            Align::Center
        };
        c.text(Face::Mono, 8.0, x, p.bottom() + 4.0, align, ink, 0.6, t);
    }
    for db in [-18.0f32, -12.0, -6.0, 0.0, 6.0, 12.0, 18.0] {
        let y = fy(&p, db);
        c.line(
            p.x,
            y,
            p.right(),
            y,
            ink,
            if db == 0.0 { 0.4 } else { 0.12 },
            1.0,
        );
        let t = if db == 0.0 {
            "0".to_string()
        } else {
            format!("{db:+.0}")
        };
        c.text(
            Face::Mono,
            8.0,
            p.x - 6.0,
            y - 5.0,
            Align::Right,
            ink,
            0.6,
            &t,
        );
    }
}

pub fn draw(id: u32, c: &mut Canvas, r: R, s: &Shared, pal: &Palette) {
    match id {
        CURVE => draw_curve(c, r, s, pal),
        LIST => draw_list(c, r, s, pal),
        ACTIONS => draw_actions(c, r, s, pal),
        PICK => draw_pick(c, r, s, pal),
        _ => {}
    }
}

/// What the curve view shows of the spectra: (measured aligned to the
/// target, the target, the measured through the EQ), relative to the
/// target's top, on the analysis grid; None before LEARN.
fn spectra(s: &Shared, v: &[f32]) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>)> {
    let sr = s.sample_rate.get().max(8000.0);
    let role = role_of(v);
    let (t, _) = styles::target(role, style_of(v), &s.string(S_OWN_STYLE));
    let mut sp = [FLOOR; NB];
    if learn::listening(s) {
        for (i, x) in sp.iter_mut().enumerate() {
            let j = (i / 4).min(scope::LIVE_N - 1);
            let (a, b) = (
                sget(s, scope::LIVE + j),
                sget(s, scope::LIVE + (j + 1).min(scope::LIVE_N - 1)),
            );
            let fr = (i % 4) as f32 / 4.0;
            *x = if a <= FLOOR || b <= FLOOR {
                FLOOR
            } else {
                a + (b - a) * fr
            };
        }
    } else if !learn::spectrum_into(s, &mut sp) {
        return None;
    }
    let (off, s3) = crate::propose::align(&sp, &t, sr);
    let heard = smooth(&styles::heard_spectrum(&sp, v, sr), 4);
    let (ka, kb) = (
        crate::analysis::band_of(role_at(role).focus.0),
        crate::analysis::band_of(role_at(role).focus.1),
    );
    let top = t.curve[ka..=kb].iter().copied().fold(-999.0, f32::max);
    let m = (0..NB)
        .map(|k| {
            if s3[k] > FLOOR {
                s3[k] - off - top
            } else {
                -999.0
            }
        })
        .collect();
    let tc = (0..NB).map(|k| t.curve[k] - top).collect();
    let h = (0..NB)
        .map(|k| {
            if heard[k] > FLOOR {
                heard[k] - off - top
            } else {
                -999.0
            }
        })
        .collect();
    Some((m, tc, h))
}

fn draw_curve(c: &mut Canvas, r: R, s: &Shared, pal: &Palette) {
    let v = values(s);
    let sr = s.sample_rate.get().max(8000.0);
    let p = plot_rect(r);
    let ink = pal.lcd_on;
    let line = ink.mix(Rgb::WHITE, 0.18);
    let nyq = |k: usize| band_freq(k) < sr * 0.48;
    if let Some((m, t, h)) = spectra(s, &v) {
        let mut fill = vec![(p.x, p.bottom())];
        for k in (0..NB).filter(|k| nyq(*k)) {
            fill.push((fx(&p, band_freq(k)), sy(&p, m[k])));
        }
        fill.push((fill[fill.len() - 1].0, p.bottom()));
        c.polygon(&fill, ink, 0.13);
        let tl: Vec<(f32, f32)> = (0..NB)
            .filter(|k| nyq(*k))
            .map(|k| (fx(&p, band_freq(k)), sy(&p, t[k])))
            .collect();
        // The target dashed: every other piece.
        for w in tl.chunks(6).step_by(2) {
            c.polyline(w, pal.warn, 0.8, 1.5);
        }
        if !learn::listening(s) {
            let hl: Vec<(f32, f32)> = (0..NB)
                .filter(|k| nyq(*k))
                .map(|k| (fx(&p, band_freq(k)), sy(&p, h[k])))
                .collect();
            c.polyline(&hl, ink, 0.55, 1.0);
        }
    }
    // The EQ.
    let bands = bands_of(&v);
    let n = 220;
    let curve: Vec<(f32, f32)> = (0..=n)
        .map(|k| {
            let f = F_LO * (F_HI / F_LO).powf(k as f32 / n as f32);
            let db = if f < sr * 0.5 {
                response_db(&bands, sr, f)
            } else {
                -60.0
            };
            (fx(&p, f), fy(&p, db))
        })
        .collect();
    let y0 = fy(&p, 0.0);
    let mut fill = vec![(p.x, y0)];
    fill.extend_from_slice(&curve);
    fill.push((p.right(), y0));
    let a = if v[BYPASS] >= 0.5 { 0.35 } else { 1.0 };
    c.polygon(&fill, ink, 0.1 * a);
    c.polyline(&curve, ink, 0.18 * a, 5.0);
    c.polyline(&curve, line, a, 2.0);
    let hot = hover(CURVE).or(hover(LIST));
    for b in 0..BANDS {
        if let Some((x, y)) = handle_at(&p, &v, b, sr) {
            let on = v[band(b, B_ON)] >= 0.5;
            let is_hot = matches!(hot, Some(Spot::Handle(h) | Spot::Row(h) | Spot::Lamp(h) | Spot::Type(h)) if h == b);
            c.circle(x, y, 7.0, pal.lcd_bg, 1.0);
            c.ring(
                x,
                y,
                7.0,
                line,
                if on { 1.0 } else { 0.35 },
                if is_hot { 2.0 } else { 1.2 },
            );
            c.text(
                Face::Mono,
                8.0,
                x,
                y - 5.0,
                Align::Center,
                line,
                if on { 1.0 } else { 0.4 },
                &format!("{}", b + 1),
            );
        }
    }
    // Status lines.
    let role = role_of(&v);
    let style = style_of(&v);
    let (_, tnote) = styles::target(role, style, &s.string(S_OWN_STYLE));
    let style_name = if style == STYLE_OWN {
        let o = s.string(S_OWN_STYLE);
        if o.trim().is_empty() {
            "OWN".to_string()
        } else {
            o.trim().to_uppercase()
        }
    } else {
        let (a, b) = STYLE_LABELS[style];
        if b.is_empty() {
            a.to_string()
        } else {
            format!("{a} / {b}")
        }
    };
    let mut left = format!("{}  ·  {}", role_at(role).label, style_name);
    match tnote {
        styles::Note::Missing(n) => {
            left.push_str(&format!("  ·  {} NOT FOUND: NEUTRAL", n.to_uppercase()))
        }
        styles::Note::Base(n, b) => left.push_str(&format!(
            "  ·  {} HAS NO {} YET: {}",
            n.to_uppercase(),
            role_at(role).label,
            STYLE_LABELS[b].0
        )),
        styles::Note::None => {}
    }
    let state = learn::read(s).map(|l| l.state).unwrap_or(State::Empty);
    let right = if learn::listening(s) {
        format!(
            "LISTENING {:.1} / {:.0} S",
            sget(s, scope::SECS),
            learn::TARGET_S
        )
    } else {
        match state {
            State::Empty => "PLAY THE TRACK AND PRESS LEARN".to_string(),
            State::Proposed => format!("PROPOSAL AT {:.0} %", v[AMOUNT]),
            State::Kept => "KEPT: STATIC EQ".to_string(),
        }
    };
    c.text(
        Face::Mono,
        8.5,
        p.x + 2.0,
        r.y + 6.0,
        Align::Left,
        ink,
        0.9,
        &left,
    );
    let mut rt = right;
    if v[MATCH] >= 0.5 {
        rt.push_str(&format!("   MATCH {:+.1} DB", sget(s, scope::MATCH_DB)));
    }
    if v[BYPASS] >= 0.5 {
        rt.push_str("   B: BYPASS");
    }
    c.text(
        Face::Mono,
        8.5,
        p.right() - 2.0,
        r.y + 6.0,
        Align::Right,
        ink,
        0.9,
        &rt,
    );
    if learn::listening(s) {
        let frac = (sget(s, scope::SECS) / learn::TARGET_S).clamp(0.0, 1.0);
        c.rect(
            R::new(p.x, p.bottom() - 3.0, p.w * frac, 3.0),
            pal.warn,
            0.8,
        );
    }
}

fn draw_list(c: &mut Canvas, r: R, s: &Shared, pal: &Palette) {
    let v = values(s);
    let hot = hover(LIST);
    let head = |c: &mut Canvas, x: f32, t: &str| {
        c.text(
            Face::Sans,
            8.0,
            x,
            r.y + 7.0,
            Align::Left,
            pal.label,
            0.8,
            t,
        );
    };
    head(c, r.x + 10.0, "ON");
    head(c, r.x + 34.0, "TYPE");
    head(c, r.x + 108.0, "FREQ");
    head(c, r.x + 168.0, "GAIN");
    head(c, r.x + 222.0, "Q");
    head(c, r.x + 262.0, "WHY");
    for b in 0..BANDS {
        let row = list_row(r, b);
        let kind = (v[band(b, B_TYPE)].round().max(0.0) as usize).min(TYPE_SHORT.len() - 1);
        let on = v[band(b, B_ON)] >= 0.5;
        let is_hot = matches!(hot, Some(Spot::Row(h) | Spot::Lamp(h) | Spot::Type(h)) if h == b)
            || matches!(hover(CURVE), Some(Spot::Handle(h)) if h == b);
        c.rrect(row, 3.0, pal.panel, if is_hot { 0.9 } else { 0.5 });
        let lamp = if on && kind != T_OFF {
            pal.led
        } else {
            pal.led_off
        };
        c.circle(row.x + 10.0, row.cy(), 4.5, lamp, 1.0);
        let dim = if kind == T_OFF {
            0.45
        } else if on {
            1.0
        } else {
            0.6
        };
        let ty = format!("{} {}", b + 1, TYPE_SHORT[kind]);
        c.text(
            Face::Sans,
            9.0,
            row.x + 26.0,
            row.cy() - 6.0,
            Align::Left,
            pal.text,
            dim,
            &ty,
        );
        if kind != T_OFF {
            c.text(
                Face::Mono,
                9.0,
                row.x + 102.0,
                row.cy() - 6.0,
                Align::Left,
                pal.text,
                dim,
                &fmt_hz(v[band(b, B_FREQ)]),
            );
            if has_gain(kind) {
                let g = v[band(b, B_GAIN)] * v[AMOUNT] * 0.01;
                c.text(
                    Face::Mono,
                    9.0,
                    row.x + 162.0,
                    row.cy() - 6.0,
                    Align::Left,
                    pal.text,
                    dim,
                    &format!("{g:+.1} dB"),
                );
            }
            if matches!(kind, T_BELL | T_HP12 | T_LP12 | T_LOW_SHELF | T_HIGH_SHELF) {
                c.text(
                    Face::Mono,
                    9.0,
                    row.x + 216.0,
                    row.cy() - 6.0,
                    Align::Left,
                    pal.text,
                    dim,
                    &format!("{:.2}", v[band(b, B_Q)]),
                );
            }
            let why = s.string(S_REASON0 + b);
            let why = if why.is_empty() {
                "by hand".to_string()
            } else {
                why
            };
            c.text(
                Face::Sans,
                9.0,
                row.x + 256.0,
                row.cy() - 6.0,
                Align::Left,
                pal.text,
                dim * 0.9,
                &why,
            );
        }
    }
}

fn draw_actions(c: &mut Canvas, r: R, s: &Shared, pal: &Palette) {
    let hot = hover(ACTIONS);
    let listening = learn::listening(s);
    let state = learn::read(s).map(|l| l.state).unwrap_or(State::Empty);
    for (sp, rr) in action_rects(r) {
        let (label, sub, on, dim) = match sp {
            Spot::Learn => {
                if listening {
                    let secs = sget(s, scope::SECS);
                    (
                        "STOP".to_string(),
                        format!("LISTENING {secs:.0} S"),
                        true,
                        false,
                    )
                } else {
                    let l = if state == State::Empty {
                        "LEARN"
                    } else {
                        "LEARN AGAIN"
                    };
                    (
                        l.to_string(),
                        format!("{:.0} S OF THE TRACK", learn::TARGET_S),
                        false,
                        false,
                    )
                }
            }
            Spot::Keep => (
                "KEEP".to_string(),
                if state == State::Kept {
                    "STATIC EQ".into()
                } else {
                    "AMOUNT INTO THE BANDS".into()
                },
                state == State::Kept,
                state != State::Proposed,
            ),
            Spot::SaveStyle => (
                "SAVE STYLE".to_string(),
                "THIS SOUND AS A STYLE".into(),
                false,
                state == State::Empty,
            ),
            Spot::ToNirueq => (
                "TO NIRUEQ".to_string(),
                "AS A NIRUEQ PRESET".into(),
                false,
                false,
            ),
            _ => continue,
        };
        button(c, rr, pal, &label, &sub, on, hot == Some(sp), dim);
    }
    let n = match sget(s, scope::NOTE) {
        x if x == learn::NOTE_SHORT => "TOO SHORT: PLAY MORE, LEARN AGAIN".to_string(),
        x if x == learn::NOTE_NOTHING => "NOTHING HEARD: PLAY THE TRACK".to_string(),
        _ => note().0,
    };
    if !n.is_empty() {
        c.text(
            Face::Sans,
            7.5,
            r.cx(),
            r.bottom() - 14.0,
            Align::Center,
            pal.label,
            0.9,
            &n,
        );
    }
}

fn draw_pick(c: &mut Canvas, r: R, s: &Shared, pal: &Palette) {
    let v = values(s);
    let hot = hover(PICK);
    let (role, style) = (role_of(&v), style_of(&v));
    for (sp, rr) in pick_rects(r) {
        match sp {
            Spot::Role(i) => button(
                c,
                rr,
                pal,
                ROLES[i].label,
                "",
                i == role,
                hot == Some(sp),
                false,
            ),
            Spot::Style(i) => {
                let (a, b) = STYLE_LABELS[i];
                if i == STYLE_OWN {
                    let o = s.string(S_OWN_STYLE);
                    let sub = if o.trim().is_empty() {
                        "SAVE ONE FIRST".to_string()
                    } else {
                        o.trim().to_uppercase()
                    };
                    button(c, rr, pal, a, &sub, i == style, hot == Some(sp), false);
                } else {
                    button(c, rr, pal, a, b, i == style, hot == Some(sp), false);
                }
            }
            _ => {}
        }
    }
}

/// What changes the displays. Also where typed names are taken (SAVE
/// STYLE, TO NIRUEQ): the editor thread, never the audio thread.
pub fn look(id: u32, s: &Shared) -> u64 {
    if id == ACTIONS {
        take_typed(s);
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for x in s.snapshot() {
        mix(x.to_bits() as u64);
    }
    mix(s.sample_rate.get().to_bits() as u64);
    mix(s.data_gen.load(std::sync::atomic::Ordering::Acquire));
    mix(s.strings_gen.load(std::sync::atomic::Ordering::Acquire));
    for i in [scope::LISTEN, scope::NOTE] {
        mix(sget(s, i).to_bits() as u64);
    }
    mix((sget(s, scope::SECS) * 4.0) as u64);
    mix((sget(s, scope::MATCH_DB) * 10.0).round() as i64 as u64);
    mix(note().1);
    let hv = *HOVER.lock().unwrap_or_else(|e| e.into_inner());
    mix(match hv {
        Some((i, sp)) => 1 + i as u64 * 1000 + spot_code(sp),
        None => 0,
    });
    h
}

fn spot_code(s: Spot) -> u64 {
    match s {
        Spot::Handle(b) => 10 + b as u64,
        Spot::Lamp(b) => 20 + b as u64,
        Spot::Type(b) => 30 + b as u64,
        Spot::Row(b) => 40 + b as u64,
        Spot::Learn => 1,
        Spot::Keep => 2,
        Spot::SaveStyle => 3,
        Spot::ToNirueq => 4,
        Spot::Role(i) => 100 + i as u64,
        Spot::Style(i) => 200 + i as u64,
    }
}

fn take_typed(s: &Shared) {
    let name = s.string(S_NEW_STYLE);
    if !name.trim().is_empty() {
        let role = role_of(&s.snapshot());
        styles::take_save_request(s);
        set_note(format!(
            "SAVED {} FOR {}",
            name.trim().to_uppercase(),
            role_at(role).label
        ));
    }
    let name = s.string(S_NIRUEQ_NAME);
    if !name.trim().is_empty() {
        s.set_string(S_NIRUEQ_NAME, "");
        match crate::export::save(s, name.trim()) {
            Ok((_, 0)) => set_note(format!("NIRUEQ PRESET {}", name.trim().to_uppercase())),
            Ok((_, skipped)) => {
                set_note(format!("NIRUEQ PRESET SAVED, {skipped} BANDS DID NOT FIT"))
            }
            Err(_) => set_note("COULD NOT SAVE THE NIRUEQ PRESET"),
        }
    }
}

/// The mouse in display `id`: `x`, `y` are relative to `r`, as the editor
/// sends them (`Plugin::display_mouse`). The spots are laid out in the
/// editor's logical pixels, so the point is made absolute first.
pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, s: &Shared) -> bool {
    let (x, y) = (r.x + x, r.y + y);
    let spot = spot_at(id, x, y, r, s);
    match ev {
        MouseEvent::Move => {
            let mut h = HOVER.lock().unwrap_or_else(|e| e.into_inner());
            let new = spot.map(|sp| (id, sp));
            if *h != new {
                *h = new;
                return true;
            }
            false
        }
        MouseEvent::Down { button, double, .. } => {
            let Some(sp) = spot else {
                return false;
            };
            click(sp, button, double, s);
            if let Spot::Handle(b) = sp {
                if button == 1 && !double {
                    *DRAG.lock().unwrap_or_else(|e| e.into_inner()) = Some((b, x, y));
                    s.edit(band(b, B_FREQ), s.get(band(b, B_FREQ)), Gesture::Begin);
                    s.edit(band(b, B_GAIN), s.get(band(b, B_GAIN)), Gesture::Begin);
                }
            }
            true
        }
        MouseEvent::Drag => {
            let Some((b, _, _)) = *DRAG.lock().unwrap_or_else(|e| e.into_inner()) else {
                return false;
            };
            let p = plot_rect(r);
            s.edit(
                band(b, B_FREQ),
                xf(&p, x).clamp(20.0, 20000.0),
                Gesture::Drag,
            );
            let kind = s.get(band(b, B_TYPE)).round() as usize;
            if has_gain(kind) {
                let a = (s.get(AMOUNT) * 0.01).max(0.05);
                s.edit(
                    band(b, B_GAIN),
                    (yd(&p, y) / a).clamp(-18.0, 18.0),
                    Gesture::Drag,
                );
            }
            true
        }
        MouseEvent::Up => {
            if let Some((b, _, _)) = DRAG.lock().unwrap_or_else(|e| e.into_inner()).take() {
                s.edit(band(b, B_FREQ), s.get(band(b, B_FREQ)), Gesture::End);
                s.edit(band(b, B_GAIN), s.get(band(b, B_GAIN)), Gesture::End);
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            let b = match spot {
                Some(Spot::Handle(b) | Spot::Row(b)) => b,
                _ => return false,
            };
            let q = s.get(band(b, B_Q)) * if dy > 0.0 { 1.12 } else { 1.0 / 1.12 };
            s.edit(band(b, B_Q), q.clamp(0.3, 12.0), Gesture::Single);
            true
        }
    }
}

fn click(sp: Spot, button: u8, double: bool, s: &Shared) {
    match sp {
        Spot::Handle(b) if double || button == 3 => toggle_band(s, b),
        Spot::Lamp(b) => toggle_band(s, b),
        Spot::Type(b) => {
            let n = BAND_TYPES.len() as f32;
            let t = s.get(band(b, B_TYPE));
            let next = if button == 3 {
                (t + n - 1.0) % n
            } else {
                (t + 1.0) % n
            };
            s.edit(band(b, B_TYPE), next, Gesture::Single);
        }
        Spot::Learn => {
            if learn::listening(s) {
                learn::command(s, learn::CMD_FINISH);
            } else {
                set_note("");
                learn::command(s, learn::CMD_START);
            }
        }
        Spot::Keep => {
            if learn::read(s).map(|l| l.state) == Some(State::Proposed) {
                learn::keep(s);
                set_note("KEPT: EDIT OR SAVE AS A PRESET");
            }
        }
        Spot::SaveStyle => {
            if learn::read(s).is_some_and(|l| l.state != State::Empty) {
                s.request_text("STYLE NAME (E.G. TFO)", S_NEW_STYLE);
            } else {
                set_note("LEARN FIRST, THEN SAVE STYLE");
            }
        }
        Spot::ToNirueq => {
            let role = role_at(role_of(&s.snapshot())).label;
            let _ = role;
            s.request_text("NIRUEQ PRESET NAME", S_NIRUEQ_NAME);
        }
        Spot::Role(i) => {
            s.edit(ROLE, i as f32, Gesture::Single);
            learn::wake(s);
        }
        Spot::Style(i) => {
            if i == STYLE_OWN {
                let names = styles::list();
                if names.is_empty() {
                    set_note("NO OWN STYLES YET: LEARN, THEN SAVE STYLE");
                    return;
                }
                let cur = s.string(S_OWN_STYLE);
                let pos = names
                    .iter()
                    .position(|n| n.eq_ignore_ascii_case(cur.trim()));
                let next = if s.get(STYLE).round() as usize == STYLE_OWN {
                    names[pos.map(|p| (p + 1) % names.len()).unwrap_or(0)].clone()
                } else {
                    names[pos.unwrap_or(0)].clone()
                };
                s.set_string(S_OWN_STYLE, &next);
            }
            s.edit(STYLE, i as f32, Gesture::Single);
            learn::wake(s);
        }
        _ => {}
    }
}

fn toggle_band(s: &Shared, b: usize) {
    let on = s.get(band(b, B_ON)) >= 0.5;
    s.edit(band(b, B_ON), if on { 0.0 } else { 1.0 }, Gesture::Single);
}

/// Hover help for display `id`; `x`, `y` relative to `r` (as in `mouse`).
pub fn help(id: u32, x: f32, y: f32, r: R, s: &Shared) -> Option<String> {
    let sp = spot_at(id, r.x + x, r.y + y, r, s)?;
    Some(match sp {
        Spot::Handle(b) => format!(
            "Band {}: drag for frequency and gain, wheel for Q, double-click on or off",
            b + 1
        ),
        Spot::Lamp(b) => format!("Band {} on or off (hear it without)", b + 1),
        Spot::Type(b) => format!(
            "Band {}: click for the next type, right-click for the one before",
            b + 1
        ),
        Spot::Row(b) => {
            let why = s.string(S_REASON0 + b);
            if why.is_empty() {
                format!("Band {}", b + 1)
            } else {
                format!("Band {}: {why}", b + 1)
            }
        }
        Spot::Learn => format!(
            "Listen to {:.0} s of the track and propose a few bands (STOP proposes early)",
            learn::TARGET_S
        ),
        Spot::Keep => "Put AMOUNT into the bands: a plain EQ to edit or save".into(),
        Spot::SaveStyle => "Save how this channel sounds now as a style for its role (OWN)".into(),
        Spot::ToNirueq => "Save these bands as a NIRUEQ user preset".into(),
        Spot::Role(i) => format!("Role {}: its target curve", ROLES[i].label),
        Spot::Style(i) if i == STYLE_OWN => "Your own styles: click again for the next one".into(),
        Spot::Style(i) => format!("Style {}", STYLE_LABELS[i].0),
    })
}

pub fn lcd_note(s: &Shared) -> String {
    if learn::listening(s) {
        return "LISTENING".into();
    }
    match learn::read(s).map(|l| l.state) {
        Some(State::Proposed) => {
            let n = (0..BANDS)
                .filter(|b| s.get(band(*b, B_TYPE)).round() as usize != T_OFF)
                .count();
            format!("PROPOSAL {n} BANDS")
        }
        Some(State::Kept) => "KEPT".into(),
        _ => String::new(),
    }
}

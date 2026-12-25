//! The editor: the Live/Edit switch, the correction meter (note, cents,
//! key) and the main screen, which shows the live pitch trace in Live
//! mode and the note editor (piano roll) in Edit mode.
use crate::engine::TRACE;
use crate::notes::{self, Note};
use crate::params::*;
use crate::scales;
use crate::session::{self, Session, CAP_ARMED, CAP_REC, CAP_SAVING};
use crate::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::shared::{Gesture, Shared};
use std::sync::atomic::Ordering;

pub const DISP_MODE: u32 = 0;
pub const DISP_METER: u32 = 1;
pub const DISP_MAIN: u32 = 2;

pub const WIDTH: f32 = 960.0;
pub const HEIGHT: f32 = 560.0;
pub const MODE_RECT: R = R::new(28.0, 84.0, 220.0, 28.0);
pub const METER_RECT: R = R::new(16.0, 340.0, 244.0, 204.0);
pub const MAIN_RECT: R = R::new(272.0, 64.0, 672.0, 312.0);

pub fn editor_spec() -> EditorSpec {
    let k = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let widgets = vec![
        Widget::Group {
            rect: R::new(16.0, 64.0, 244.0, 56.0),
            label: "VIEW",
        },
        Widget::Display {
            rect: MODE_RECT,
            id: DISP_MODE,
        },
        Widget::Group {
            rect: R::new(16.0, 128.0, 244.0, 56.0),
            label: "STYLE",
        },
        Widget::Switch {
            param: STYLE,
            rect: R::new(28.0, 150.0, 220.0, 24.0),
            label: "",
        },
        Widget::Group {
            rect: R::new(16.0, 192.0, 244.0, 140.0),
            label: "KEY AND SCALE",
        },
        k(KEY, 58.0, 250.0, 44.0, "Key"),
        k(SCALE, 138.0, 250.0, 44.0, "Scale"),
        k(RANGE, 218.0, 250.0, 44.0, "Input"),
        Widget::Toggle {
            param: AUTO_KEY,
            rect: R::new(28.0, 298.0, 104.0, 22.0),
            label: "Auto key",
        },
        Widget::Display {
            rect: METER_RECT,
            id: DISP_METER,
        },
        Widget::Display {
            rect: MAIN_RECT,
            id: DISP_MAIN,
        },
        Widget::Group {
            rect: R::new(272.0, 386.0, 330.0, 158.0),
            label: "CORRECTION",
        },
        k(AMOUNT, 330.0, 470.0, 62.0, "Amount"),
        k(SPEED, 437.0, 470.0, 62.0, "Speed"),
        k(HUMANIZE, 544.0, 470.0, 62.0, "Humanize"),
        Widget::Group {
            rect: R::new(610.0, 386.0, 334.0, 158.0),
            label: "ADVANCED",
        },
        k(VIBRATO, 652.0, 442.0, 30.0, "Vibrato"),
        k(TOLERANCE, 735.0, 442.0, 30.0, "Tolerance"),
        k(GLIDE, 819.0, 442.0, 30.0, "Glide guard"),
        k(DETECT, 902.0, 442.0, 30.0, "Detect"),
        k(FORMANT, 652.0, 510.0, 30.0, "Formant"),
        k(MIX, 735.0, 510.0, 30.0, "Mix"),
        k(OUTPUT, 819.0, 510.0, 30.0, "Output"),
    ];
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "PITCH CORRECTION",
        widgets,
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// Helpers.

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(17)
}

fn q(v: f32, step: f32) -> u64 {
    (v / step).round() as i64 as u64
}

fn sc(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map_or(0.0, |s| s.get())
}

fn set(shared: &Shared, i: usize, v: f32) {
    if let Some(s) = shared.scope.get(i) {
        s.set(v);
    }
}

fn bump_ui(shared: &Shared) {
    set(shared, SC_UI, (sc(shared, SC_UI) + 1.0) % 1.0e6);
}

fn faint(pal: &Palette) -> Rgb {
    pal.lcd_bg.mix(pal.lcd_on, 0.22)
}

fn dim(pal: &Palette) -> Rgb {
    pal.lcd_bg.mix(pal.lcd_on, 0.5)
}

/// The LCD glass (from NIRUDARK's display.rs).
fn glass(c: &mut Canvas, rect: R, pal: &Palette) -> R {
    c.rrect(rect, 4.0, pal.inset, 1.0);
    let g = rect.shrink(3.0);
    c.rrect(g, 3.0, pal.lcd_bg, 1.0);
    g
}

/// A kit-style button (from niruaudio's editor.rs, which keeps it private).
fn button(c: &mut Canvas, r: R, pal: &Palette, hover: bool, lit: bool) {
    c.rrect(
        r.grow(0.5),
        4.0,
        Rgb::BLACK,
        if pal.light { 0.25 } else { 0.55 },
    );
    let top = if lit {
        pal.chassis_hi.mix(pal.accent, 0.12)
    } else {
        pal.chassis_hi
            .mix(Rgb::WHITE, if hover { 0.08 } else { 0.0 })
    };
    let bottom = if lit {
        pal.chassis.mix(pal.accent, 0.10)
    } else {
        pal.chassis_lo
            .mix(Rgb::WHITE, if hover { 0.05 } else { 0.0 })
    };
    c.gradient(r, 3.5, top, bottom);
    c.rect(
        R::new(r.x + 3.0, r.y + 1.0, r.w - 6.0, 1.0),
        Rgb::WHITE,
        if pal.light { 0.5 } else { 0.12 },
    );
}

/// A kit-style lamp (from niruaudio's editor.rs).
fn lamp(c: &mut Canvas, x: f32, y: f32, r: f32, col: Rgb, pal: &Palette, on: bool) {
    if on {
        c.circle(x, y, r * 2.2, col, 0.16);
        c.circle(x, y, r, col, 1.0);
        c.circle(x - r * 0.3, y - r * 0.3, r * 0.4, Rgb::WHITE, 0.6);
    } else {
        c.circle(x, y, r, pal.led_off, 1.0);
    }
}

fn lamp_button(c: &mut Canvas, r: R, pal: &Palette, label: &str, on: bool, col: Rgb) {
    button(c, r, pal, false, on);
    lamp(c, r.x + 9.0, r.cy(), 2.6, col, pal, on);
    c.text_spaced(
        Face::Sans,
        8.5,
        r.cx() + 5.0,
        r.cy() - 5.5,
        Align::Center,
        if on { pal.text } else { pal.label },
        1.0,
        label,
        0.6,
    );
}

fn key_name(shared: &Shared) -> (String, bool) {
    let scale = shared.get(SCALE) as usize;
    let mut key = shared.get(KEY) as usize;
    let auto = shared.get(AUTO_KEY) >= 0.5 && scale != scales::CHROMATIC;
    let mut est = false;
    if auto && sc(shared, SC_KEY_CONF) > 0.25 {
        key = sc(shared, SC_KEY_EST) as usize % 12;
        est = true;
    }
    let s = if scale == scales::CHROMATIC {
        "CHROMATIC".to_string()
    } else if auto && !est {
        format!(
            "? {}",
            scales::NAMES[scale.min(scales::NAMES.len() - 1)].to_uppercase()
        )
    } else {
        format!(
            "{} {}",
            KEYS[key],
            scales::NAMES[scale.min(scales::NAMES.len() - 1)].to_uppercase()
        )
    };
    (s, est)
}

// ---------------------------------------------------------------------------
// The look of each display.

pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let m = mode(shared) as u64;
    match id {
        DISP_MODE => h = mix(h, m),
        DISP_METER => {
            for s in [SC_NV, SC_OUT, SC_TARGET] {
                h = mix(h, q(sc(shared, s), 0.01));
            }
            h = mix(h, q(sc(shared, SC_VOICED), 1.0));
            h = mix(h, q(sc(shared, SC_KEY_EST), 1.0));
            h = mix(h, (sc(shared, SC_KEY_CONF) > 0.25) as u64);
            h = mix(h, q(sc(shared, SC_LATENCY), 0.1));
            for p in [KEY, SCALE, AUTO_KEY, TOLERANCE, STYLE] {
                h = mix(h, q(shared.get(p), 0.5));
            }
            h = mix(h, m);
        }
        _ => {
            h = mix(h, m);
            for p in [KEY, SCALE, AUTO_KEY] {
                h = mix(h, q(shared.get(p), 1.0));
            }
            if m == EDIT as u64 {
                follow(shared);
                if let Some(s) = session::find(shared) {
                    h = mix(h, s.gen.load(Ordering::Acquire));
                }
                for s in [SC_T0, SC_SPAN, SC_P0, SC_PSPAN] {
                    h = mix(h, q(sc(shared, s), 0.0005));
                }
                for s in [SC_TOOL, SC_FOLLOW, SC_HOVER, SC_SEL, SC_UI, SC_CAP, SC_HOST] {
                    h = mix(h, q(sc(shared, s), 0.5));
                }
                h = mix(h, q(sc(shared, SC_PLAYHEAD), 0.01));
                h = mix(h, q(sc(shared, SC_CAP_LEN), 0.1));
                h = mix(h, q(sc(shared, SC_KEY_CONF), 0.25));
            } else {
                h = mix(h, q(sc(shared, SC_TRACE_POS), 1.0));
            }
        }
    }
    h
}

pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    match id {
        DISP_MODE => {}
        _ => {
            glass(c, rect, pal);
        }
    }
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        DISP_MODE => draw_mode(c, rect, shared, pal),
        DISP_METER => draw_meter(c, rect, shared, pal),
        _ => {
            if mode(shared) == EDIT {
                draw_edit(c, rect, shared, pal);
            } else {
                draw_live(c, rect, shared, pal);
            }
        }
    }
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    // Relative to the display, as the editor gives it; the layouts are in
    // editor coordinates, like the drawing.
    let (x, y) = (x + rect.x, y + rect.y);
    match id {
        DISP_MODE => {
            if let MouseEvent::Down { button: 1, .. } = ev {
                let edit = x >= rect.cx();
                let v = if edit { EDIT } else { LIVE };
                if mode(shared) != v {
                    shared.data_set(D_MODE, v);
                }
                return true;
            }
            false
        }
        DISP_METER => {
            if let MouseEvent::Down { button: 1, .. } = ev {
                if lock_rect(rect).contains(x, y) && lock_shown(shared) {
                    let est = sc(shared, SC_KEY_EST) as usize % 12;
                    shared.edit(KEY, est as f32, Gesture::Single);
                    shared.edit(AUTO_KEY, 0.0, Gesture::Single);
                    return true;
                }
            }
            false
        }
        _ => {
            if mode(shared) == EDIT {
                edit_mouse(ev, x, y, rect, shared)
            } else {
                false
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The Live / Edit switch.

fn draw_mode(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let m = mode(shared);
    let w = rect.w * 0.5;
    for (k, label) in ["LIVE", "EDIT"].iter().enumerate() {
        let r = R::new(rect.x + k as f32 * w + 1.0, rect.y, w - 2.0, rect.h);
        let on = m == k as u32;
        button(c, r, pal, false, on);
        lamp(c, r.x + 12.0, r.cy(), 3.0, pal.led, pal, on);
        c.text_spaced(
            Face::Sans,
            11.0,
            r.cx() + 6.0,
            r.cy() - 7.0,
            Align::Center,
            if on { pal.text } else { pal.label },
            1.0,
            label,
            1.6,
        );
    }
}

// ---------------------------------------------------------------------------
// The meter: the note, how far off it is, the key.

fn lock_rect(rect: R) -> R {
    let g = rect.shrink(3.0);
    R::new(g.right() - 62.0, g.bottom() - 52.0, 54.0, 20.0)
}

fn lock_shown(shared: &Shared) -> bool {
    shared.get(AUTO_KEY) >= 0.5
        && shared.get(SCALE) as usize != scales::CHROMATIC
        && sc(shared, SC_KEY_CONF) > 0.25
}

fn draw_meter(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let g = rect.shrink(3.0);
    let ink = pal.lcd_on;
    let voiced = sc(shared, SC_VOICED) > 0.5;
    let target = sc(shared, SC_TARGET);
    let nv = sc(shared, SC_NV);
    let out = sc(shared, SC_OUT);
    c.text_spaced(
        Face::Sans,
        8.0,
        g.x + 10.0,
        g.y + 7.0,
        Align::Left,
        dim(pal),
        1.0,
        "NOTE",
        1.0,
    );
    // The note, big.
    let name = if voiced {
        scales::note_name(target)
    } else {
        "--".into()
    };
    let px = 4.0;
    c.retro(
        g.x + 12.0,
        g.y + 24.0,
        px,
        ink,
        Some(faint(pal)),
        &format!("{name:<3}"),
    );
    // The detected pitch in Hz and cents.
    let (hz, cents) = if voiced {
        (scales::midi_to_hz(nv), (nv - target) * 100.0)
    } else {
        (0.0, 0.0)
    };
    let tx = g.x + 120.0;
    let lines = if voiced {
        [
            format!("IN  {:+4.0} c", cents),
            format!("OUT {:+4.0} c", (out - target) * 100.0),
            format!("{hz:.1} Hz"),
        ]
    } else {
        ["IN     --".into(), "OUT    --".into(), "no pitch".into()]
    };
    for (k, l) in lines.iter().enumerate() {
        c.text(
            Face::Mono,
            9.5,
            tx,
            g.y + 22.0 + k as f32 * 14.0,
            Align::Left,
            if k == 2 { dim(pal) } else { ink },
            1.0,
            l,
        );
    }
    // The cents bar: -50 .. +50 with the tolerance zone.
    let bar = R::new(g.x + 12.0, g.y + 80.0, g.w - 24.0, 18.0);
    c.rrect(bar, 2.0, faint(pal), 0.5);
    let xc = |cents: f32| bar.x + bar.w * (0.5 + cents.clamp(-50.0, 50.0) / 100.0);
    let tol = shared.get(TOLERANCE);
    if tol > 0.0 && shared.get(STYLE) as usize != HARD {
        let (a, b) = (xc(-tol), xc(tol));
        c.rect(R::new(a, bar.y, b - a, bar.h), ink, 0.12);
    }
    for k in -2..=2 {
        let x = xc(k as f32 * 25.0);
        let h = if k == 0 { bar.h } else { 5.0 };
        c.line(x, bar.y, x, bar.y + h, dim(pal), 1.0, 1.0);
    }
    for (k, l) in ["-50", "0", "+50"].iter().enumerate() {
        c.text(
            Face::Mono,
            7.5,
            xc(-50.0 + 50.0 * k as f32),
            bar.bottom() + 2.0,
            Align::Center,
            dim(pal),
            1.0,
            l,
        );
    }
    if voiced {
        // The input as a hollow marker, the corrected output as the needle.
        let xi = xc(cents);
        c.ring(xi, bar.cy(), 4.0, ink, 0.7, 1.2);
        let xo = xc((out - target) * 100.0);
        c.line(xo, bar.y - 3.0, xo, bar.bottom() + 3.0, pal.led, 1.0, 2.4);
    }
    // The key.
    let (key, est) = key_name(shared);
    let ky = g.bottom() - 74.0;
    c.text_spaced(
        Face::Sans,
        8.0,
        g.x + 10.0,
        ky,
        Align::Left,
        dim(pal),
        1.0,
        if est {
            "KEY (HEARD)"
        } else if shared.get(AUTO_KEY) >= 0.5 && shared.get(SCALE) as usize != scales::CHROMATIC {
            "KEY (LISTENING)"
        } else {
            "KEY"
        },
        1.0,
    );
    c.retro(g.x + 12.0, ky + 16.0, 1.5, ink, None, &key);
    if lock_shown(shared) {
        let r = lock_rect(rect);
        c.rrect(r, 3.0, ink, 0.15);
        c.rrect_stroke(r, 3.0, ink, 0.8, 1.0);
        c.text_spaced(
            Face::Sans,
            8.5,
            r.cx(),
            r.cy() - 5.5,
            Align::Center,
            ink,
            1.0,
            "LOCK",
            1.0,
        );
    }
    let lat = sc(shared, SC_LATENCY);
    c.text(
        Face::Mono,
        8.0,
        g.x + 10.0,
        g.bottom() - 18.0,
        Align::Left,
        dim(pal),
        1.0,
        &format!("LATENCY {lat:.1} ms"),
    );
    let style = STYLES[(shared.get(STYLE) as usize).min(2)].to_uppercase();
    c.text(
        Face::Mono,
        8.0,
        g.right() - 10.0,
        g.bottom() - 18.0,
        Align::Right,
        dim(pal),
        1.0,
        &style,
    );
}

// ---------------------------------------------------------------------------
// Pitch lanes shared by Live and Edit.

struct Lanes {
    area: R,
    p0: f32,
    span: f32,
}

impl Lanes {
    fn y(&self, p: f32) -> f32 {
        self.area.bottom() - (p - self.p0) / self.span * self.area.h
    }
    fn pitch(&self, y: f32) -> f32 {
        self.p0 + (self.area.bottom() - y) / self.area.h * self.span
    }
}

/// Lines for every semitone (scale notes brighter) and note names in the
/// key strip `keys`.
fn draw_lanes(c: &mut Canvas, l: &Lanes, keys: R, mask: u16, pal: &Palette) {
    let lo = l.p0.floor() as i32;
    let hi = (l.p0 + l.span).ceil() as i32;
    let row = l.area.h / l.span;
    for n in lo..=hi {
        let y = l.y(n as f32);
        if y < l.area.y - 0.5 || y > l.area.bottom() + 0.5 {
            continue;
        }
        let pc = n.rem_euclid(12);
        let in_scale = mask & (1 << pc) != 0;
        if in_scale {
            c.rect(
                R::new(l.area.x, y - row * 0.5, l.area.w, row),
                pal.lcd_on,
                if pc == 0 { 0.07 } else { 0.04 },
            );
        }
        c.line(
            l.area.x,
            y,
            l.area.right(),
            y,
            pal.lcd_on,
            if in_scale { 0.16 } else { 0.05 },
            1.0,
        );
        if in_scale && row >= 7.0 && y > keys.y + 4.0 && y < keys.bottom() - 4.0 {
            c.text(
                Face::Mono,
                if row >= 11.0 { 8.0 } else { 7.0 },
                keys.right() - 4.0,
                y - 5.0,
                Align::Right,
                if pc == 0 { pal.lcd_on } else { dim(pal) },
                1.0,
                &scales::note_name(n as f32),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Live: the last four seconds of pitch.

fn draw_live(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let g = rect.shrink(3.0);
    let keys = R::new(g.x, g.y + 22.0, 36.0, g.h - 30.0);
    let area = R::new(
        keys.right(),
        g.y + 22.0,
        g.right() - keys.right() - 8.0,
        g.h - 30.0,
    );
    let pos = sc(shared, SC_TRACE_POS) as usize;
    let at = |slot: usize, k: usize| sc(shared, slot + (pos + k) % TRACE);
    // The window follows the singing.
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for k in 0..TRACE {
        for s in [SC_TRACE_IN, SC_TRACE_OUT] {
            let v = at(s, k);
            if v > 0.0 {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    let (p0, span) = if lo > hi {
        (54.0, 14.0)
    } else {
        let mid = 0.5 * (lo + hi);
        let span = (hi - lo + 5.0).max(14.0);
        ((mid - span * 0.5).floor(), span.ceil())
    };
    let lanes = Lanes { area, p0, span };
    let mask = session::current_mask(shared);
    c.clip = Some(g);
    draw_lanes(c, &lanes, keys, mask, pal);
    let xk = |k: usize| area.x + area.w * k as f32 / (TRACE - 1) as f32;
    // Target steps, the input, the corrected output.
    for (slot, col, alpha, width) in [
        (SC_TRACE_TGT, pal.lcd_on, 0.25, 5.0),
        (SC_TRACE_IN, dim(pal), 1.0, 1.4),
        (SC_TRACE_OUT, pal.led, 1.0, 2.0),
    ] {
        let mut pts: Vec<(f32, f32)> = Vec::with_capacity(TRACE);
        for k in 0..TRACE {
            let v = at(slot, k);
            if v > 0.0 {
                pts.push((xk(k), lanes.y(v).clamp(area.y, area.bottom())));
            } else if !pts.is_empty() {
                if pts.len() > 1 {
                    c.polyline(&pts, col, alpha, width);
                }
                pts.clear();
            }
        }
        if pts.len() > 1 {
            c.polyline(&pts, col, alpha, width);
        }
    }
    c.clip = Some(rect);
    // Legend.
    let ty = g.y + 6.0;
    c.text_spaced(
        Face::Sans,
        8.0,
        g.x + 10.0,
        ty,
        Align::Left,
        dim(pal),
        1.0,
        "LIVE PITCH",
        1.0,
    );
    let mut x = g.right() - 10.0;
    for (label, col, w) in [
        ("CORRECTED", pal.led, 2.0f32),
        ("SUNG", dim(pal), 1.4),
        ("TARGET", pal.lcd_on, 5.0),
    ] {
        let tw = c.text_width(Face::Sans, 8.0, label, 0.6);
        c.text_spaced(
            Face::Sans,
            8.0,
            x,
            ty,
            Align::Right,
            dim(pal),
            1.0,
            label,
            0.6,
        );
        x -= tw + 6.0;
        c.line(
            x - 14.0,
            ty + 5.0,
            x,
            ty + 5.0,
            col,
            if w > 3.0 { 0.35 } else { 1.0 },
            w.min(3.0),
        );
        x -= 26.0;
    }
}

// ---------------------------------------------------------------------------
// Edit: the note editor.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Btn {
    Capture,
    Follow,
    Move,
    Amount,
    Drift,
    Vibrato,
    Split,
    Auto,
    Reset,
}

const BUTTONS: [(Btn, &str, f32); 9] = [
    (Btn::Capture, "CAPTURE", 72.0),
    (Btn::Follow, "FOLLOW", 64.0),
    (Btn::Move, "MOVE", 54.0),
    (Btn::Amount, "AMOUNT", 64.0),
    (Btn::Drift, "DRIFT", 54.0),
    (Btn::Vibrato, "VIBRATO", 66.0),
    (Btn::Split, "SPLIT", 54.0),
    (Btn::Auto, "AUTO", 50.0),
    (Btn::Reset, "RESET", 54.0),
];

pub const TOOL_MOVE: u32 = 0;
pub const TOOL_AMOUNT: u32 = 1;
pub const TOOL_DRIFT: u32 = 2;
pub const TOOL_VIBRATO: u32 = 3;
pub const TOOL_SPLIT: u32 = 4;

struct EditLayout {
    buttons: [(Btn, R); 9],
    status: R,
    keys: R,
    roll: R,
    ruler: R,
}

fn edit_layout(rect: R) -> EditLayout {
    let g = rect.shrink(3.0);
    let mut x = g.x + 6.0;
    let y = g.y + 5.0;
    let buttons = BUTTONS.map(|(b, _, w)| {
        if matches!(b, Btn::Move | Btn::Auto) {
            x += 8.0;
        }
        let r = R::new(x, y, w, 20.0);
        x += w + 4.0;
        (b, r)
    });
    let status = R::new(x + 4.0, y, g.right() - x - 10.0, 20.0);
    let top = y + 26.0;
    let keys = R::new(g.x, top, 34.0, g.bottom() - top - 16.0);
    let roll = R::new(keys.right(), top, g.right() - keys.right() - 4.0, keys.h);
    let ruler = R::new(roll.x, roll.bottom(), roll.w, 14.0);
    EditLayout {
        buttons,
        status,
        keys,
        roll,
        ruler,
    }
}

/// The visible window: (start s, span s, lowest pitch, pitch span).
fn view_of(shared: &Shared, v: &session::View) -> (f64, f64, f32, f32) {
    let mut span = sc(shared, SC_SPAN) as f64;
    let mut t0 = sc(shared, SC_T0) as f64;
    let mut pspan = sc(shared, SC_PSPAN);
    let mut p0 = sc(shared, SC_P0);
    if span <= 0.0 {
        span = (v.seconds as f64).clamp(2.0, 12.0);
        t0 = 0.0;
    }
    if pspan <= 0.0 {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for n in &v.notes {
            lo = lo.min(n.avg.min(n.shown()));
            hi = hi.max(n.avg.max(n.shown()));
        }
        if lo > hi {
            lo = 52.0;
            hi = 64.0;
        }
        pspan = (hi - lo + 6.0).max(14.0).ceil();
        p0 = (0.5 * (lo + hi) - pspan * 0.5).floor();
    }
    (t0, span.max(0.25), p0, pspan.max(4.0))
}

/// Keep the playhead in view when Follow is on (a page at a time).
fn follow(shared: &Shared) {
    if sc(shared, SC_FOLLOW) < 0.5 {
        return;
    }
    let ph = sc(shared, SC_PLAYHEAD);
    if ph < 0.0 {
        return;
    }
    let mut span = sc(shared, SC_SPAN);
    let t0 = sc(shared, SC_T0);
    if span <= 0.0 {
        span = 12.0;
        set(shared, SC_SPAN, span);
    }
    if ph < t0 || ph > t0 + span * 0.92 {
        set(shared, SC_T0, (ph - span * 0.08).max(0.0));
    }
}

fn status_text(shared: &Shared, v: Option<&session::View>) -> (String, bool) {
    let cap = sc(shared, SC_CAP) as u32;
    let host = sc(shared, SC_HOST);
    match cap {
        CAP_REC => (format!("RECORDING {:.1} s", sc(shared, SC_CAP_LEN)), true),
        CAP_ARMED if host > 0.25 && host < 0.75 => ("NO HOST POSITION".into(), true),
        CAP_ARMED => ("ARMED: PLAY THE HOST".into(), true),
        CAP_SAVING => ("SAVING".into(), false),
        _ => match v {
            Some(v) if !v.busy.is_empty() => (v.busy.to_string(), false),
            Some(v) if v.analysis.is_some() => (
                format!("{:.1} s, {} NOTES", v.seconds, v.notes.len()),
                false,
            ),
            _ => (String::new(), false),
        },
    }
}

fn draw_edit(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let lay = edit_layout(rect);
    let tool = sc(shared, SC_TOOL) as u32;
    let cap = sc(shared, SC_CAP) as u32;
    let follow_on = sc(shared, SC_FOLLOW) > 0.5;
    for (b, r) in lay.buttons {
        let label = BUTTONS.iter().find(|x| x.0 == b).map_or("", |x| x.1);
        let (on, col) = match b {
            Btn::Capture => (
                cap == CAP_ARMED || cap == CAP_REC,
                if cap == CAP_REC { pal.warn } else { pal.led },
            ),
            Btn::Follow => (follow_on, pal.led),
            Btn::Move => (tool == TOOL_MOVE, pal.led),
            Btn::Amount => (tool == TOOL_AMOUNT, pal.led),
            Btn::Drift => (tool == TOOL_DRIFT, pal.led),
            Btn::Vibrato => (tool == TOOL_VIBRATO, pal.led),
            Btn::Split => (tool == TOOL_SPLIT, pal.led),
            _ => (false, pal.led),
        };
        lamp_button(c, r, pal, label, on, col);
    }
    let s = session::find(shared);
    let guard = s.as_ref().map(|s| s.view());
    let v = guard.as_deref();
    let (status, hot) = status_text(shared, v);
    c.text(
        Face::Mono,
        8.5,
        lay.status.right(),
        lay.status.cy() - 5.5,
        Align::Right,
        if hot { pal.warn } else { pal.lcd_on },
        1.0,
        &status,
    );
    let mask = session::current_mask(shared);
    let Some(v) = v.filter(|v| v.analysis.is_some()) else {
        let lanes = Lanes {
            area: lay.roll,
            p0: 52.0,
            span: 14.0,
        };
        c.clip = Some(rect.shrink(3.0));
        draw_lanes(c, &lanes, lay.keys, mask, pal);
        c.clip = Some(rect);
        let lines: [&str; 3] = if s.is_none() {
            ["The plugin is not running.", "", ""]
        } else if sc(shared, SC_HOST) > 0.25 && sc(shared, SC_HOST) < 0.75 {
            [
                "The host plays without telling its song position.",
                "Edit mode needs a host timeline to place the take.",
                "",
            ]
        } else {
            [
                "No take yet.",
                "Press CAPTURE, then play the part in the host.",
                "The take is analysed into notes you can move.",
            ]
        };
        for (k, l) in lines.iter().enumerate() {
            c.text(
                Face::Sans,
                if k == 0 { 13.0 } else { 10.5 },
                lay.roll.cx(),
                lay.roll.cy() - 30.0 + k as f32 * 20.0,
                Align::Center,
                if k == 0 { pal.lcd_on } else { dim(pal) },
                1.0,
                l,
            );
        }
        return;
    };
    let a = v.analysis.clone().unwrap_or_default();
    let (t0, span, p0, pspan) = view_of(shared, v);
    let roll = lay.roll;
    let lanes = Lanes {
        area: roll,
        p0,
        span: pspan,
    };
    let tx = |t: f64| roll.x + ((t - t0) / span) as f32 * roll.w;
    c.clip = Some(R::new(lay.keys.x, roll.y, lay.keys.w + roll.w, roll.h));
    draw_lanes(c, &lanes, lay.keys, mask, pal);
    c.clip = Some(roll);
    // Beyond the take.
    let end_x = tx(v.seconds as f64);
    if end_x < roll.right() {
        c.rect(
            R::new(
                end_x.max(roll.x),
                roll.y,
                roll.right() - end_x.max(roll.x),
                roll.h,
            ),
            Rgb::BLACK,
            0.18,
        );
    }
    let row = roll.h / pspan;
    let hover = sc(shared, SC_HOVER) as usize;
    let sel = sc(shared, SC_SEL) as usize;
    // Notes.
    for (i, n) in v.notes.iter().enumerate() {
        let (x0, x1) = (tx(n.start), tx(n.end));
        if x1 < roll.x || x0 > roll.right() {
            continue;
        }
        let h = (row * 0.8).clamp(4.0, 18.0);
        let r = R::new(x0, lanes.y(n.shown()) - h * 0.5, (x1 - x0).max(2.0), h);
        if n.correct > 0.0 && (n.shown() - n.avg).abs() > 0.05 {
            let ghost = R::new(x0, lanes.y(n.avg) - h * 0.5, r.w, h);
            c.rrect_stroke(ghost, 3.0, dim(pal), 0.7, 1.0);
        }
        let hot = hover == i + 1 || sel == i + 1;
        let fill = if n.edited() { pal.led } else { pal.lcd_on };
        c.rrect(r, 3.0, fill, if n.edited() { 0.42 } else { 0.22 });
        c.rrect_stroke(
            r,
            3.0,
            fill,
            if hot { 1.0 } else { 0.55 },
            if hot { 1.6 } else { 1.0 },
        );
        // The tool's value on the note.
        let val = match tool {
            TOOL_AMOUNT => Some(n.correct),
            TOOL_DRIFT => Some(n.straighten),
            TOOL_VIBRATO => Some(n.vibrato),
            _ => None,
        };
        if let Some(val) = val {
            if r.w > 26.0 {
                c.text(
                    Face::Mono,
                    7.5,
                    r.x + 3.0,
                    r.y - 10.0,
                    Align::Left,
                    pal.lcd_on,
                    1.0,
                    &format!("{:.0}%", val * 100.0),
                );
            }
        } else if r.w > 30.0 && hot {
            c.text(
                Face::Mono,
                7.5,
                r.x + 3.0,
                r.y - 10.0,
                Align::Left,
                pal.lcd_on,
                1.0,
                &scales::note_name(n.shown()),
            );
        }
    }
    // The pitch curve as sung, and as it will sound.
    let k0 = a.frame_at(t0.max(0.0));
    let k1 = (a.frame_at(t0 + span) + 1).min(a.frames.len());
    let step = ((k1 - k0) as f32 / roll.w).ceil().max(1.0) as usize;
    let mut sung: Vec<(f32, f32)> = Vec::with_capacity(1024);
    let mut fixed: Vec<(f32, f32)> = Vec::with_capacity(1024);
    let mut ni = 0usize;
    let flush = |c: &mut Canvas, pts: &mut Vec<(f32, f32)>, col: Rgb, w: f32| {
        if pts.len() > 1 {
            c.polyline(pts, col, 1.0, w);
        }
        pts.clear();
    };
    let mut k = k0;
    while k < k1 {
        let f = a.frames[k];
        let t = a.time_of(k);
        while ni < v.notes.len() && v.notes[ni].end <= t {
            ni += 1;
        }
        let in_note = v.notes.get(ni).filter(|n| n.start <= t && n.edited());
        if f.pitch > 0.0 {
            let x = tx(t);
            // A jump is a new line, not a stroke across the lanes.
            if k > k0 && (a.frames[k - step].pitch - f.pitch).abs() > 3.0 {
                flush(c, &mut sung, dim(pal), 1.2);
                flush(c, &mut fixed, pal.led, 1.8);
            }
            sung.push((x, lanes.y(f.pitch)));
            match in_note {
                Some(n) => {
                    let s = note_shift(n, &f);
                    fixed.push((x, lanes.y(f.pitch + s)));
                }
                None => flush(c, &mut fixed, pal.led, 1.8),
            }
        } else {
            flush(c, &mut sung, dim(pal), 1.2);
            flush(c, &mut fixed, pal.led, 1.8);
        }
        k += step;
    }
    flush(c, &mut sung, dim(pal), 1.2);
    flush(c, &mut fixed, pal.led, 1.8);
    // The playhead.
    let ph = sc(shared, SC_PLAYHEAD);
    if ph >= 0.0 {
        let x = tx(ph as f64);
        if x >= roll.x && x <= roll.right() {
            c.line(x, roll.y, x, roll.bottom(), pal.warn, 0.9, 1.4);
        }
    }
    // The ruler.
    c.clip = Some(rect.shrink(3.0));
    let ticks = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0];
    let every = ticks
        .iter()
        .copied()
        .find(|t| (*t / span) as f32 * roll.w >= 60.0)
        .unwrap_or(60.0);
    let mut t = (t0 / every).ceil() * every;
    while t <= t0 + span {
        let x = tx(t);
        c.line(x, lay.ruler.y, x, lay.ruler.y + 4.0, dim(pal), 1.0, 1.0);
        let label = if every < 1.0 {
            format!("{t:.2}s")
        } else {
            format!("{t:.0}s")
        };
        c.text(
            Face::Mono,
            7.5,
            x + 2.0,
            lay.ruler.y + 3.0,
            Align::Left,
            dim(pal),
            1.0,
            &label,
        );
        t += every;
    }
    c.clip = Some(rect);
}

/// A note's shift at one frame (as the render does it, without the
/// smoothing across note edges).
fn note_shift(n: &Note, f: &notes::Frame) -> f32 {
    let base = n.correct * (n.target - n.avg);
    base - n.straighten * (f.slow - n.avg) - n.vibrato * (f.pitch - f.slow)
}

const DRAG_NONE: f32 = 0.0;
const DRAG_MOVE: f32 = 1.0;
const DRAG_FREE: f32 = 2.0;
const DRAG_START: f32 = 3.0;
const DRAG_END: f32 = 4.0;
const DRAG_VALUE: f32 = 5.0;
const DRAG_PAN: f32 = 10.0;

/// Apply the AUTO macro: every note toward the scale with the knobs'
/// amount, drift and vibrato settings.
pub fn auto_correct(shared: &Shared, s: &Session) {
    let mask = session::current_mask(shared);
    let amount = shared.get(AMOUNT) * 0.01;
    let straighten = (1.0 - shared.get(HUMANIZE) * 0.01) * 0.6;
    let vibrato = 1.0 - shared.get(VIBRATO) * 0.01;
    let mut notes = s.view().notes.clone();
    for n in notes.iter_mut() {
        n.target = scales::nearest(n.avg, mask);
        n.correct = amount;
        n.straighten = straighten;
        n.vibrato = vibrato;
    }
    session::store_notes(shared, s, notes);
}

fn edit_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let lay = edit_layout(rect);
    let Some(s) = session::find(shared) else {
        return false;
    };
    // Toolbar.
    if let MouseEvent::Down { button: 1, .. } = ev {
        if let Some((b, _)) = lay.buttons.iter().find(|(_, r)| r.contains(x, y)) {
            match b {
                Btn::Capture => {
                    let cap = s.cap.load(Ordering::Acquire);
                    command(
                        shared,
                        if cap == CAP_ARMED || cap == CAP_REC {
                            CMD_STOP
                        } else {
                            CMD_ARM
                        },
                    );
                    // Show the change at once.
                    set(
                        shared,
                        SC_CAP,
                        if cap == CAP_ARMED || cap == CAP_REC {
                            0.0
                        } else {
                            CAP_ARMED as f32
                        },
                    );
                }
                Btn::Follow => set(
                    shared,
                    SC_FOLLOW,
                    if sc(shared, SC_FOLLOW) > 0.5 {
                        0.0
                    } else {
                        1.0
                    },
                ),
                Btn::Move => set(shared, SC_TOOL, TOOL_MOVE as f32),
                Btn::Amount => set(shared, SC_TOOL, TOOL_AMOUNT as f32),
                Btn::Drift => set(shared, SC_TOOL, TOOL_DRIFT as f32),
                Btn::Vibrato => set(shared, SC_TOOL, TOOL_VIBRATO as f32),
                Btn::Split => set(shared, SC_TOOL, TOOL_SPLIT as f32),
                Btn::Auto => auto_correct(shared, &s),
                Btn::Reset => {
                    let mut notes = s.view().notes.clone();
                    for n in notes.iter_mut() {
                        n.correct = 0.0;
                        n.straighten = 0.0;
                        n.vibrato = 0.0;
                        n.target = scales::nearest(n.avg, session::current_mask(shared));
                    }
                    session::store_notes(shared, &s, notes);
                }
            }
            bump_ui(shared);
            return true;
        }
    }
    let roll = lay.roll;
    let (t0, span, p0, pspan, seconds, a) = {
        let v = s.view();
        let Some(a) = v.analysis.clone() else {
            return false;
        };
        let (t0, span, p0, pspan) = view_of(shared, &v);
        (t0, span, p0, pspan, v.seconds as f64, a)
    };
    let lanes = Lanes {
        area: roll,
        p0,
        span: pspan,
    };
    let time = |x: f32| t0 + ((x - roll.x) / roll.w) as f64 * span;
    let tx = |t: f64| roll.x + ((t - t0) / span) as f32 * roll.w;
    let mask = session::current_mask(shared);
    // Which note is under the mouse, and is it on an edge?
    let hit = |notes: &[Note]| -> Option<(usize, i32)> {
        let p = lanes.pitch(y);
        let h = (roll.h / pspan * 0.8).clamp(4.0, 18.0) / (roll.h / pspan);
        for (i, n) in notes.iter().enumerate() {
            let (x0, x1) = (tx(n.start), tx(n.end));
            if x < x0 - 3.0 || x > x1 + 3.0 || (p - n.shown()).abs() > h * 0.5 + 0.15 {
                continue;
            }
            let edge = if x - x0 < 4.0 && x1 - x0 > 14.0 {
                -1
            } else if x1 - x < 4.0 && x1 - x0 > 14.0 {
                1
            } else {
                0
            };
            return Some((i, edge));
        }
        None
    };
    match ev {
        MouseEvent::Move => {
            let v = s.view();
            let h = if roll.contains(x, y) {
                hit(&v.notes).map_or(0, |(i, _)| i + 1)
            } else {
                0
            };
            drop(v);
            if h as f32 != sc(shared, SC_HOVER) {
                set(shared, SC_HOVER, h as f32);
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, shift } => {
            if !roll.contains(x, y) && !lay.keys.contains(x, y) {
                return false;
            }
            if shift || lay.keys.contains(x, y) {
                let np0 = (p0 + dy.signum() * 2.0).clamp(0.0, 120.0);
                set(shared, SC_P0, np0);
                set(shared, SC_PSPAN, pspan);
            } else {
                let at = time(x);
                let z = if dy > 0.0 { 0.8 } else { 1.25 };
                let ns = (span * z).clamp(0.25, seconds.max(2.0) * 1.2 + 1.0);
                let nt0 = (at - (at - t0) * ns / span).max(0.0);
                set(shared, SC_SPAN, ns as f32);
                set(shared, SC_T0, nt0 as f32);
                set(shared, SC_P0, p0);
                set(shared, SC_PSPAN, pspan);
            }
            true
        }
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            if !roll.contains(x, y) {
                return false;
            }
            let mut notes = s.view().notes.clone();
            let h = hit(&notes);
            let tool = sc(shared, SC_TOOL) as u32;
            match (button, h) {
                (3, Some((i, _))) => {
                    // Right click: the note as sung.
                    let n = &mut notes[i];
                    n.correct = 0.0;
                    n.straighten = 0.0;
                    n.vibrato = 0.0;
                    n.target = scales::nearest(n.avg, mask);
                    session::store_notes(shared, &s, notes);
                    true
                }
                (1, Some((i, _))) if double => {
                    let n = &mut notes[i];
                    n.target = scales::nearest(n.avg, mask);
                    n.correct = 1.0;
                    session::store_notes(shared, &s, notes);
                    set(shared, SC_DRAG, DRAG_NONE);
                    true
                }
                (1, Some((i, edge))) => {
                    set(shared, SC_SEL, (i + 1) as f32);
                    set(shared, SC_DRAG_NOTE, i as f32);
                    set(shared, SC_DRAG_X, x);
                    set(shared, SC_DRAG_Y, y);
                    match tool {
                        TOOL_SPLIT => {
                            let t = time(x);
                            let n = notes[i];
                            let done = if edge == -1 && i > 0 {
                                notes::merge(&mut notes, i - 1, &a)
                            } else if edge == 1 {
                                notes::merge(&mut notes, i, &a)
                            } else if t > n.start && t < n.end {
                                notes::split(&mut notes, i, t, &a)
                            } else {
                                false
                            };
                            if done {
                                set(shared, SC_SEL, 0.0);
                                session::store_notes(shared, &s, notes);
                            }
                            set(shared, SC_DRAG, DRAG_NONE);
                        }
                        TOOL_MOVE if edge != 0 => {
                            set(
                                shared,
                                SC_DRAG,
                                if edge < 0 { DRAG_START } else { DRAG_END },
                            );
                        }
                        TOOL_MOVE => {
                            set(shared, SC_DRAG, if shift { DRAG_FREE } else { DRAG_MOVE });
                            set(shared, SC_DRAG_V, notes[i].shown());
                        }
                        _ => {
                            let n = notes[i];
                            let v0 = match tool {
                                TOOL_AMOUNT => n.correct,
                                TOOL_DRIFT => n.straighten,
                                _ => n.vibrato,
                            };
                            set(shared, SC_DRAG, DRAG_VALUE);
                            set(shared, SC_DRAG_V, v0);
                        }
                    }
                    bump_ui(shared);
                    true
                }
                (1, None) => {
                    set(shared, SC_SEL, 0.0);
                    set(shared, SC_DRAG, DRAG_PAN);
                    set(shared, SC_DRAG_X, x);
                    set(shared, SC_DRAG_Y, y);
                    set(shared, SC_DRAG_V, t0 as f32);
                    set(shared, SC_DRAG_V2, p0);
                    set(shared, SC_SPAN, span as f32);
                    set(shared, SC_PSPAN, pspan);
                    set(shared, SC_FOLLOW, 0.0);
                    bump_ui(shared);
                    true
                }
                _ => false,
            }
        }
        MouseEvent::Drag => {
            let kind = sc(shared, SC_DRAG);
            let (dx, dy) = (x - sc(shared, SC_DRAG_X), y - sc(shared, SC_DRAG_Y));
            if kind == DRAG_PAN {
                let nt0 = (sc(shared, SC_DRAG_V) as f64 - (dx / roll.w) as f64 * span).max(0.0);
                let np0 = (sc(shared, SC_DRAG_V2) + dy / roll.h * pspan).clamp(0.0, 120.0);
                set(shared, SC_T0, nt0 as f32);
                set(shared, SC_P0, np0);
                return true;
            }
            if kind == DRAG_NONE {
                return false;
            }
            let i = sc(shared, SC_DRAG_NOTE) as usize;
            let mut v = s.view();
            if i >= v.notes.len() {
                return false;
            }
            if kind == DRAG_MOVE || kind == DRAG_FREE {
                let want = sc(shared, SC_DRAG_V) - dy / roll.h * pspan;
                let p = if kind == DRAG_MOVE {
                    scales::nearest(want, mask)
                } else {
                    (want * 100.0).round() / 100.0
                };
                let n = &mut v.notes[i];
                n.target = p.clamp(0.0, 127.0);
                n.correct = 1.0;
            } else if kind == DRAG_START || kind == DRAG_END {
                let t = time(x);
                let notes = &mut v.notes;
                if kind == DRAG_START {
                    let lo = if i > 0 {
                        notes[i - 1].start + 0.03
                    } else {
                        0.0
                    };
                    let t = t.clamp(lo, notes[i].end - 0.03);
                    if i > 0 && notes[i - 1].end > notes[i].start - 0.03 {
                        notes[i - 1].end = t;
                    } else if i > 0 {
                        notes[i - 1].end = notes[i - 1].end.min(t);
                    }
                    notes[i].start = t;
                } else {
                    let hi = if i + 1 < notes.len() {
                        notes[i + 1].end - 0.03
                    } else {
                        seconds
                    };
                    let t = t.clamp(notes[i].start + 0.03, hi);
                    if i + 1 < notes.len() && notes[i + 1].start < notes[i].end + 0.03 {
                        notes[i + 1].start = t;
                    } else if i + 1 < notes.len() {
                        notes[i + 1].start = notes[i + 1].start.max(t);
                    }
                    notes[i].end = t;
                }
            } else if kind == DRAG_VALUE {
                let val = (sc(shared, SC_DRAG_V) - dy / 120.0).clamp(0.0, 1.0);
                let n = &mut v.notes[i];
                match sc(shared, SC_TOOL) as u32 {
                    TOOL_AMOUNT => n.correct = val,
                    TOOL_DRIFT => n.straighten = val,
                    _ => n.vibrato = val,
                }
            }
            drop(v);
            s.bump();
            true
        }
        MouseEvent::Up => {
            let kind = sc(shared, SC_DRAG);
            set(shared, SC_DRAG, DRAG_NONE);
            if kind != DRAG_NONE && kind != DRAG_PAN {
                let mut notes = s.view().notes.clone();
                if kind == DRAG_START || kind == DRAG_END {
                    notes::measure(&mut notes, &a);
                }
                session::store_notes(shared, &s, notes);
            }
            true
        }
    }
}

// ---------------------------------------------------------------------------
// A demo take for pictures of the editor (NIRUTUNE_DEMO=edit or =live).

pub fn demo(shared: &Shared, sr: f32, which: &str) {
    let take = demo_take(sr);
    let Some(dir) = niruaudio::files::library_dir("tune") else {
        return;
    };
    let path = dir.join("demo.ntake");
    if take.save(&path).is_err() {
        return;
    }
    if which == "edit" {
        shared.data_set(D_MODE, EDIT);
    }
    // Two edited notes: one moved up a semitone, one straightened.
    let n = DEMO.len();
    let mut text = String::from("v1");
    let mut t = 0.25;
    for (k, &(m, dur)) in DEMO.iter().enumerate() {
        let (c, d, v, target) = match k {
            2 => (100, 0, 40, m + 1.0),
            4 => (100, 80, 80, m),
            _ => (0, 0, 0, m),
        };
        if k < n {
            text.push_str(&format!(
                ";{}:{}:{}:{c}:{d}:{v}",
                ((t + 0.01) * 1000.0) as i64,
                ((t + dur - 0.04) * 1000.0) as i64,
                (target * 100.0) as i64
            ));
        }
        t += dur;
    }
    shared.set_string(session::S_NOTES, &text);
    shared.set_string(session::S_TAKE, &path.to_string_lossy());
}

const DEMO: [(f32, f32); 7] = [
    (57.0, 0.5),
    (60.0, 0.5),
    (62.0, 0.75),
    (60.0, 0.5),
    (64.0, 1.25),
    (62.0, 0.5),
    (57.0, 1.0),
];

/// A sung-like melody: a pulse train through vowel formants, a little
/// off pitch, with drift and vibrato.
pub fn demo_take(sr: f32) -> crate::capture::Take {
    let mut audio = vec![0.0f32; (sr * 0.25) as usize];
    let mut phase = 0.0f32;
    let mut res = [(0.0f32, 0.0f32); 3];
    let forms = [(700.0f32, 90.0f32), (1150.0, 110.0), (2600.0, 160.0)];
    let coefs: Vec<(f32, f32)> = forms
        .iter()
        .map(|&(f, bw)| {
            let r = (-std::f32::consts::PI * bw / sr).exp();
            (2.0 * r * (std::f32::consts::TAU * f / sr).cos(), -r * r)
        })
        .collect();
    let mut noise = niruaudio::dsp::Noise::new(7);
    for (k, &(m, dur)) in DEMO.iter().enumerate() {
        let n = (dur * sr) as usize;
        let off = [0.3, -0.25, 0.2, -0.35, 0.15, 0.4, -0.2][k];
        for i in 0..n {
            let t = i as f32 / sr;
            let scoop = -0.6 * (-t / 0.06).exp();
            let vib = 0.35 * (std::f32::consts::TAU * 5.5 * t).sin() * (t / 0.4).min(1.0);
            let drift = 0.15 * (std::f32::consts::TAU * 0.7 * t).sin();
            let p = m + off + scoop + vib + drift;
            phase += scales::midi_to_hz(p) / sr;
            let mut x = 0.0;
            if phase >= 1.0 {
                phase -= 1.0;
                x = 1.0;
            }
            x += 0.01 * noise.next();
            let mut y = 0.0;
            for (j, (a1, a2)) in coefs.iter().enumerate() {
                let (z1, z2) = res[j];
                let o = x + a1 * z1 + a2 * z2;
                res[j] = (o, z1);
                y += o * [1.0, 0.6, 0.25][j];
            }
            let env = (t / 0.02).min(1.0) * ((dur - t) / 0.04).clamp(0.0, 1.0);
            audio.push(0.05 * y * env);
        }
    }
    audio.extend(std::iter::repeat_n(0.0, (sr * 0.3) as usize));
    crate::capture::Take {
        sr,
        audio,
        anchors: vec![crate::capture::Anchor {
            idx: 0,
            beat: 0.0,
            tempo: 120.0,
        }],
    }
}

/// Clicks through the real editor (`gui::probe`, the path a host window
/// takes), at scale 1.0 and 1.5.
#[cfg(test)]
mod click_tests {
    use super::*;
    use niruaudio::gui::probe::Probe;
    use niruaudio::plugin::{new_shared, Plugin};

    #[test]
    fn mode_lock_and_toolbar_answer_where_they_are_drawn() {
        for s in [1.0f32, 1.5] {
            let shared = new_shared::<crate::NiruTune>();
            // A running instance: the edit view works on its session.
            let _inst = crate::NiruTune::new(48000.0, 512, shared.clone());
            let mut p = Probe::with_shared::<crate::NiruTune>(shared.clone(), s);
            // The VIEW switch: left half LIVE, right half EDIT (just right
            // of the middle used to stay LIVE).
            let m = p.display_rect(DISP_MODE).unwrap();
            p.click(1, m.x + m.w * 0.55, m.cy());
            assert_eq!(mode(&shared), EDIT, "scale {s}");
            p.click(1, m.x + m.w * 0.2, m.cy());
            assert_eq!(mode(&shared), LIVE, "scale {s}");
            // The key lock in the meter takes the estimated key.
            shared.set(AUTO_KEY, 1.0);
            shared.set(KEY, 0.0);
            shared.scope[SC_KEY_EST].set(7.0);
            shared.scope[SC_KEY_CONF].set(0.9);
            shared.set(SCALE, (scales::CHROMATIC + 1) as f32);
            let lr = lock_rect(p.display_rect(DISP_METER).unwrap());
            p.click(1, lr.cx(), lr.cy());
            assert_eq!(shared.get(KEY), 7.0, "scale {s}");
            assert_eq!(shared.get(AUTO_KEY), 0.0);
            // The edit view's toolbar.
            p.click(1, m.x + m.w * 0.8, m.cy());
            assert_eq!(mode(&shared), EDIT);
            let lay = edit_layout(p.display_rect(DISP_MAIN).unwrap());
            let (_, fr) = lay.buttons.iter().find(|(b, _)| *b == Btn::Follow).unwrap();
            let before = sc(&shared, SC_FOLLOW) > 0.5;
            p.click(1, fr.cx(), fr.cy());
            assert_eq!(sc(&shared, SC_FOLLOW) > 0.5, !before, "scale {s}");
            for (b, tool) in [
                (Btn::Amount, TOOL_AMOUNT),
                (Btn::Drift, TOOL_DRIFT),
                (Btn::Vibrato, TOOL_VIBRATO),
                (Btn::Split, TOOL_SPLIT),
                (Btn::Move, TOOL_MOVE),
            ] {
                let (_, r) = lay.buttons.iter().find(|(k, _)| *k == b).unwrap();
                p.click(1, r.cx(), r.cy());
                assert_eq!(sc(&shared, SC_TOOL), tool as f32, "{b:?} at {s}");
            }
        }
    }
}

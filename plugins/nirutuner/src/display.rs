//! The editor: one LCD glass with the note, a cents meter, a strobe and
//! the strings of the tuning, a list of tunings to click, and the controls.
//!
//! What moves (the meter and the strobe) is drawn with plain pixel fills
//! straight into the region pixmap, so a moving frame stays well under a
//! millisecond; the parts that never move are drawn once into the faceplate.
use crate::params::{self, MUTE, REFERENCE, RESPONSE, TUNING};
use crate::tunings::{self, Target, CHROMATIC, NAMES, TUNINGS};
use crate::{SC_HZ, SC_PHASE, SC_STATE, STATE_HOLD, STATE_LIVE, STATE_NONE, STROBE_RATE};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::retro::glyph;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::shared::{Gesture, Shared};

pub const WIDTH: f32 = 820.0;
pub const HEIGHT: f32 = 480.0;

pub const DISP_FRAME: u32 = 0;
pub const DISP_NOTE: u32 = 1;
pub const DISP_METER: u32 = 2;
pub const DISP_STROBE: u32 = 3;
pub const DISP_STRINGS: u32 = 4;
pub const DISP_LIST: u32 = 5;

pub const FRAME_RECT: R = R::new(16.0, 64.0, 580.0, 296.0);
pub const NOTE_RECT: R = R::new(28.0, 76.0, 232.0, 158.0);
pub const METER_RECT: R = R::new(268.0, 76.0, 316.0, 158.0);
pub const STROBE_RECT: R = R::new(28.0, 242.0, 556.0, 58.0);
pub const STRINGS_RECT: R = R::new(28.0, 306.0, 556.0, 46.0);
pub const LIST_GROUP: R = R::new(608.0, 64.0, 196.0, 410.0);
pub const LIST_RECT: R = R::new(616.0, 84.0, 180.0, 380.0);
/// Every tuning gets a row (18 px while 21 fit, less since 0.6 added four).
pub const ROW_H: f32 = (LIST_RECT.h - 4.0) / NAMES.len() as f32;

/// Within this many cents the tuner says "in tune".
pub const IN_TUNE: f32 = 1.0;

pub fn editor_spec() -> EditorSpec {
    let k = |param, x, y| Widget::Knob {
        param,
        x,
        y,
        size: 64.0,
        label: "",
    };
    let widgets = vec![
        Widget::Display {
            rect: FRAME_RECT,
            id: DISP_FRAME,
        },
        Widget::Display {
            rect: NOTE_RECT,
            id: DISP_NOTE,
        },
        Widget::Display {
            rect: METER_RECT,
            id: DISP_METER,
        },
        Widget::Display {
            rect: STROBE_RECT,
            id: DISP_STROBE,
        },
        Widget::Display {
            rect: STRINGS_RECT,
            id: DISP_STRINGS,
        },
        Widget::Group {
            rect: LIST_GROUP,
            label: "TUNINGS",
        },
        Widget::Display {
            rect: LIST_RECT,
            id: DISP_LIST,
        },
        Widget::Group {
            rect: R::new(16.0, 370.0, 130.0, 104.0),
            label: "REFERENCE A4",
        },
        k(REFERENCE, 81.0, 424.0),
        Widget::Group {
            rect: R::new(154.0, 370.0, 130.0, 104.0),
            label: "TUNING",
        },
        k(TUNING, 219.0, 424.0),
        Widget::Group {
            rect: R::new(292.0, 370.0, 184.0, 104.0),
            label: "RESPONSE",
        },
        Widget::Switch {
            param: RESPONSE,
            rect: R::new(304.0, 411.0, 160.0, 26.0),
            label: "",
        },
        Widget::Group {
            rect: R::new(484.0, 370.0, 112.0, 104.0),
            label: "OUTPUT",
        },
        Widget::Toggle {
            param: MUTE,
            rect: R::new(496.0, 411.0, 88.0, 26.0),
            label: "Mute",
        },
    ];
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "TUNER",
        widgets,
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// What the displays show.

/// The current reading: (target, frequency, live).
pub struct Shown {
    pub target: Target,
    pub hz: f32,
    pub live: bool,
}

fn sc(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map_or(0.0, |s| s.get())
}

fn tuning_of(shared: &Shared) -> usize {
    (shared.get(TUNING) as usize).min(TUNINGS.len() - 1)
}

pub fn shown(shared: &Shared) -> Option<Shown> {
    let state = sc(shared, SC_STATE);
    let hz = sc(shared, SC_HZ);
    if state == STATE_NONE || !(hz > 1.0 && hz.is_finite()) {
        return None;
    }
    let a4 = params::reference(shared.get(REFERENCE));
    Some(Shown {
        target: tunings::target(hz, a4, tuning_of(shared)),
        hz,
        live: state == STATE_LIVE,
    })
}

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v)
        .wrapping_mul(0x0100_0000_01b3)
        .rotate_left(17)
        .wrapping_add(0x9e37_79b9)
}

fn q(v: f32, step: f32) -> u64 {
    (v / step).round() as i64 as u64
}

/// Changes whenever display `id` must be drawn again.
pub fn look(id: u32, shared: &Shared) -> u64 {
    let s = shown(shared);
    let state = sc(shared, SC_STATE) as u64;
    let tuning = tuning_of(shared) as u64;
    let a4 = params::reference(shared.get(REFERENCE)) as u64;
    let (midi, string, cents, hz) = match &s {
        Some(s) => (
            s.target.midi as u64,
            s.target.string.map_or(99, |v| v as u64),
            s.target.cents,
            s.hz,
        ),
        None => (0, 0, 0.0, 0.0),
    };
    let tune = (cents.abs() <= IN_TUNE) as u64;
    let mut h = 0x1234_5678u64;
    match id {
        DISP_NOTE => {
            for v in [state, midi, string, tuning, tune, a4] {
                h = mix(h, v);
            }
        }
        DISP_METER => {
            for v in [state, q(cents, 0.1), q(hz, 0.01), a4] {
                h = mix(h, v);
            }
        }
        DISP_STROBE => {
            let phase = sc(shared, SC_PHASE);
            for v in [state, q(phase, 1.0 / 4096.0), q(cents, 1.0), tune] {
                h = mix(h, v);
            }
        }
        DISP_STRINGS => {
            for v in [state, midi, string, tuning, tune] {
                h = mix(h, v);
            }
        }
        DISP_LIST => h = mix(h, tuning),
        _ => {}
    }
    h
}

// ---------------------------------------------------------------------------
// Fast drawing.

/// Fill a rectangle (logical) with straight pixel writes, snapped to
/// device pixels: no paths, no antialiasing, for the parts that move.
pub fn fill(c: &mut Canvas, r: R, col: Rgb, a: f32) {
    let s = c.scale;
    let (ox, oy) = c.origin;
    let x0 = ((r.x - ox) * s).round() as i32;
    let y0 = ((r.y - oy) * s).round() as i32;
    let x1 = (((r.right() - ox) * s).round() as i32).max(x0 + 1);
    let y1 = (((r.bottom() - oy) * s).round() as i32).max(y0 + 1);
    fill_dev(c, x0, y0, x1, y1, col, a);
}

/// One LCD dot of `size` (logical) at (x, y): every dot the same size in
/// device pixels, so small text keeps an even weight.
fn dot(c: &mut Canvas, x: f32, y: f32, size: f32, col: Rgb) {
    let s = c.scale;
    let (ox, oy) = c.origin;
    let d = ((size * s).round() as i32).max(1);
    let x0 = ((x - ox) * s).round() as i32;
    let y0 = ((y - oy) * s).round() as i32;
    fill_dev(c, x0, y0, x0 + d, y0 + d, col, 1.0);
}

/// Fill device pixels [x0, x1) x [y0, y1), inside the clip and the pixmap.
fn fill_dev(c: &mut Canvas, x0: i32, y0: i32, x1: i32, y1: i32, col: Rgb, a: f32) {
    let pw = c.pm.width() as i32;
    let ph = c.pm.height() as i32;
    let (mut cx0, mut cy0, mut cx1, mut cy1) = (0, 0, pw, ph);
    if let Some(cl) = c.clip {
        let s = c.scale;
        let (ox, oy) = c.origin;
        cx0 = cx0.max(((cl.x - ox) * s).floor() as i32);
        cy0 = cy0.max(((cl.y - oy) * s).floor() as i32);
        cx1 = cx1.min(((cl.right() - ox) * s).ceil() as i32);
        cy1 = cy1.min(((cl.bottom() - oy) * s).ceil() as i32);
    }
    let (x0, x1) = (x0.max(cx0), x1.min(cx1));
    let (y0, y1) = (y0.max(cy0), y1.min(cy1));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let k = (a.clamp(0.0, 1.0) * 256.0) as u32;
    let data = c.pm.data_mut();
    for y in y0..y1 {
        let row = &mut data[((y * pw + x0) * 4) as usize..((y * pw + x1) * 4) as usize];
        if k >= 256 {
            for px in row.chunks_exact_mut(4) {
                px[0] = col.0;
                px[1] = col.1;
                px[2] = col.2;
                px[3] = 255;
            }
        } else {
            for px in row.chunks_exact_mut(4) {
                px[0] = ((px[0] as u32 * (256 - k) + col.0 as u32 * k) >> 8) as u8;
                px[1] = ((px[1] as u32 * (256 - k) + col.1 as u32 * k) >> 8) as u8;
                px[2] = ((px[2] as u32 * (256 - k) + col.2 as u32 * k) >> 8) as u8;
                px[3] = 255;
            }
        }
    }
}

/// The retro LCD font with fast fills; returns the width.
pub fn retro(c: &mut Canvas, x: f32, y: f32, px: f32, col: Rgb, text: &str) -> f32 {
    let size = px * 0.84;
    let mut pen = x;
    for ch in text.chars() {
        let g = glyph(ch);
        for (row, bits) in g.iter().enumerate().take(7) {
            for k in 0..8 {
                if bits & (0x80 >> k) != 0 {
                    dot(c, pen + k as f32 * px, y + row as f32 * px, size, col);
                }
            }
        }
        pen += 8.0 * px;
    }
    pen - x
}

/// The width of `n` characters of the retro font at `px`, without the
/// empty column at the right of the last glyph.
fn retro_w(n: usize, px: f32) -> f32 {
    (n as f32 * 8.0 - 2.0) * px
}

/// The LCD's ghost segments: every dot that any of `chars` lights, in a
/// field of `n` cells.
fn ghost(c: &mut Canvas, x: f32, y: f32, px: f32, col: Rgb, n: usize, chars: &str) {
    let mut mask = [0u8; 7];
    for ch in chars.chars() {
        for (m, b) in mask.iter_mut().zip(glyph(ch).iter()) {
            *m |= b;
        }
    }
    let size = px * 0.84;
    for cell in 0..n {
        for (row, bits) in mask.iter().enumerate() {
            for k in 0..8 {
                if bits & (0x80 >> k) != 0 {
                    dot(
                        c,
                        x + (cell * 8 + k) as f32 * px,
                        y + row as f32 * px,
                        size,
                        col,
                    );
                }
            }
        }
    }
}

fn small_label(c: &mut Canvas, x: f32, y: f32, pal: &Palette, text: &str) {
    c.text_spaced(
        Face::Sans,
        8.0,
        x,
        y,
        Align::Left,
        pal.lcd_on,
        0.5,
        text,
        1.4,
    );
}

/// The lit colour: full when live, faded when the reading is held.
fn ink(pal: &Palette, live: bool) -> Rgb {
    if live {
        pal.lcd_on
    } else {
        pal.lcd_on.mix(pal.lcd_bg, 0.55)
    }
}

// ---------------------------------------------------------------------------
// The still parts.

pub fn background(id: u32, c: &mut Canvas, r: R, pal: &Palette) {
    match id {
        DISP_FRAME => {
            c.rrect(
                r.grow(1.5),
                7.0,
                Rgb::BLACK,
                if pal.light { 0.3 } else { 0.6 },
            );
            c.rrect(r, 6.0, pal.lcd_bg, 1.0);
            // Scan lines and a faint glare at the top.
            let inner = r.shrink(4.0);
            let mut y = inner.y;
            while y < inner.bottom() {
                fill(c, R::new(inner.x, y, inner.w, 1.0), pal.lcd_on, 0.025);
                y += 3.0;
            }
            c.rrect(
                R::new(r.x + 3.0, r.y + 3.0, r.w - 6.0, 26.0),
                5.0,
                Rgb::WHITE,
                0.025,
            );
            c.rrect_stroke(r, 6.0, pal.edge, 0.6, 1.0);
            // Dividers between the panes.
            let line = pal.lcd_on;
            c.rect(
                R::new(
                    METER_RECT.x - 4.5,
                    NOTE_RECT.y + 6.0,
                    1.0,
                    NOTE_RECT.h - 12.0,
                ),
                line,
                0.12,
            );
            c.rect(
                R::new(r.x + 14.0, STROBE_RECT.y - 4.5, r.w - 28.0, 1.0),
                line,
                0.12,
            );
        }
        DISP_NOTE => {
            small_label(c, r.x + 8.0, r.y + 4.0, pal, "NOTE");
            ghost(c, r.x + 18.0, r.y + 26.0, 12.0, pal.lcd_dim, 1, "ABCDEFG");
            ghost(c, r.x + 98.0, r.y + 26.0, 5.0, pal.lcd_dim, 1, "#");
            ghost(c, r.x + 98.0, r.y + 75.0, 5.0, pal.lcd_dim, 1, "0123456789");
        }
        DISP_METER => {
            small_label(c, r.x + 8.0, r.y + 4.0, pal, "CENTS");
            ghost(c, r.x + 12.0, r.y + 22.0, 4.0, pal.lcd_dim, 5, "8");
            for (k, w) in ["FLAT", "IN TUNE", "SHARP"].iter().enumerate() {
                retro(
                    c,
                    r.x + 190.0,
                    r.y + 16.0 + k as f32 * 18.0,
                    2.0,
                    pal.lcd_dim,
                    w,
                );
            }
            for i in 0..SEGMENTS {
                fill(c, segment(r, i), pal.lcd_dim, 1.0);
            }
            for (cents, t) in [
                (-50.0, "-50"),
                (-25.0, "-25"),
                (0.0, "0"),
                (25.0, "+25"),
                (50.0, "+50"),
            ] {
                let x = seg_x(r, cents);
                let w = retro_w(t.len(), 1.25);
                retro(
                    c,
                    x - w * 0.5,
                    r.y + 106.0,
                    1.25,
                    pal.lcd_on.mix(pal.lcd_bg, 0.5),
                    t,
                );
            }
            retro(
                c,
                r.x + 12.0 + 7.0 * 8.0 * 2.0 + 8.0,
                r.y + 128.0,
                2.0,
                pal.lcd_on.mix(pal.lcd_bg, 0.5),
                "HZ",
            );
        }
        DISP_STROBE => {
            small_label(c, r.x + 2.0, r.y - 13.0, pal, "STROBE");
            for k in 0..3 {
                fill(c, strobe_row(r, k), pal.lcd_dim, 1.0);
            }
        }
        DISP_LIST => {
            c.rrect(r, 4.0, pal.inset, 0.9);
            c.rrect_stroke(r, 4.0, Rgb::BLACK, if pal.light { 0.15 } else { 0.4 }, 1.0);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// The cents meter.

const SEGMENTS: usize = 51;

fn segment(r: R, i: usize) -> R {
    let x0 = r.x + 14.0;
    let pitch = (r.w - 28.0) / SEGMENTS as f32;
    let centre = i == SEGMENTS / 2;
    let h = if centre {
        34.0
    } else if i % 5 == 0 {
        28.0
    } else {
        24.0
    };
    R::new(
        x0 + i as f32 * pitch + 0.8,
        r.y + 70.0 + (34.0 - h) * 0.5,
        pitch - 1.6,
        h,
    )
}

fn seg_x(r: R, cents: f32) -> f32 {
    let i = ((cents + 50.0) / 2.0)
        .round()
        .clamp(0.0, (SEGMENTS - 1) as f32) as usize;
    segment(r, i).cx()
}

fn seg_of(cents: f32) -> usize {
    ((cents + 50.0) / 2.0)
        .round()
        .clamp(0.0, (SEGMENTS - 1) as f32) as usize
}

/// "+12.3", "-0.4", "+250".
pub fn cents_text(cents: f32) -> String {
    if cents.abs() < 99.95 {
        let v = (cents * 10.0).round() / 10.0;
        let v = if v == 0.0 { 0.0 } else { v };
        format!("{v:+.1}")
    } else {
        format!("{:+.0}", cents.clamp(-999.0, 999.0))
    }
}

/// "110.02", "1318.5", "30.871".
pub fn hz_text(hz: f32) -> String {
    if hz >= 1000.0 {
        format!("{hz:.2}")
    } else if hz >= 100.0 {
        format!("{hz:.3}")
    } else {
        format!("{hz:.4}")
    }
}

fn draw_meter(c: &mut Canvas, r: R, s: &Shown, pal: &Palette) {
    let cents = s.target.cents;
    let on = ink(pal, s.live);
    let off_col = if s.live { pal.warn } else { on };
    // The value, right aligned in five cells.
    let t = cents_text(cents);
    let cells = t.chars().count().min(5);
    retro(
        c,
        r.x + 12.0 + (5 - cells) as f32 * 32.0,
        r.y + 22.0,
        4.0,
        on,
        &t,
    );
    let state = if cents.abs() <= IN_TUNE {
        1
    } else if cents < 0.0 {
        0
    } else {
        2
    };
    let word = ["FLAT", "IN TUNE", "SHARP"][state];
    let col = if state == 1 { on } else { off_col };
    retro(
        c,
        r.x + 190.0,
        r.y + 16.0 + state as f32 * 18.0,
        2.0,
        col,
        word,
    );
    // The needle: a lit segment with a glow either side.
    let i = seg_of(cents);
    let needle = if state == 1 { on } else { off_col };
    fill(c, segment(r, i), needle, 1.0);
    for (d, a) in [(1usize, 0.45f32), (2, 0.18)] {
        if i >= d {
            fill(c, segment(r, i - d), needle, a);
        }
        if i + d < SEGMENTS {
            fill(c, segment(r, i + d), needle, a);
        }
    }
    if state == 1 {
        fill(c, segment(r, SEGMENTS / 2), on, 1.0);
    } else {
        fill(c, segment(r, SEGMENTS / 2), on, 0.3);
    }
    // Off the scale: an arrow at the end.
    if cents.abs() > 50.0 {
        let ax = if cents < 0.0 {
            r.x + 2.0
        } else {
            r.right() - 10.0
        };
        retro(
            c,
            ax,
            r.y + 80.0,
            1.5,
            needle,
            if cents < 0.0 { "<" } else { ">" },
        );
    }
    // The frequency, right aligned in seven cells.
    let t = hz_text(s.hz);
    let cells = t.chars().count().min(7);
    retro(
        c,
        r.x + 12.0 + (7 - cells) as f32 * 16.0,
        r.y + 128.0,
        2.0,
        on,
        &t,
    );
}

// ---------------------------------------------------------------------------
// The strobe: three bands that move right when sharp, left when flat, at
// one, two and four times the speed, and stand still in tune.

const PERIODS: [f32; 3] = [64.0, 32.0, 16.0];

fn strobe_row(r: R, k: usize) -> R {
    R::new(r.x, r.y + 4.0 + k as f32 * 18.0, r.w, 14.0)
}

fn draw_strobe(c: &mut Canvas, r: R, s: &Shown, phase: f32, pal: &Palette) {
    let cents = s.target.cents;
    let tune = cents.abs() <= IN_TUNE;
    let col = if tune { pal.lcd_on } else { ink(pal, s.live) };
    for (k, &period) in PERIODS.iter().enumerate() {
        let row = strobe_row(r, k);
        let mult = (1 << k) as f32;
        let speed = (cents * STROBE_RATE * mult).abs();
        if s.live && speed > 6.0 {
            // Too fast to follow: a blur, like a real strobe.
            fill(c, row, col, 0.32);
            continue;
        }
        let off = (phase * mult).rem_euclid(1.0) * period;
        let mut x = row.x - period + off;
        while x < row.right() {
            let x0 = x.max(row.x);
            let x1 = (x + period * 0.5).min(row.right());
            if x1 > x0 {
                fill(c, R::new(x0, row.y, x1 - x0, row.h), col, 1.0);
            }
            x += period;
        }
    }
}

// ---------------------------------------------------------------------------
// The note.

fn draw_note(c: &mut Canvas, r: R, s: &Shown, tuning: usize, pal: &Palette) {
    let on = ink(pal, s.live);
    let name = tunings::pitch_name(s.target.midi);
    let mut ch = name.chars();
    let letter = ch.next().unwrap_or('-').to_string();
    retro(c, r.x + 18.0, r.y + 26.0, 12.0, on, &letter);
    if ch.next().is_some() {
        retro(c, r.x + 98.0, r.y + 26.0, 5.0, on, "#");
    }
    let oct = tunings::octave(s.target.midi).clamp(0, 9).to_string();
    retro(c, r.x + 98.0, r.y + 75.0, 5.0, on, &oct);
    let line = match s.target.string {
        Some(i) => {
            let n = TUNINGS[tuning].strings.len();
            format!("STRING {}", n - i)
        }
        None => "CHROMATIC".to_string(),
    };
    retro(
        c,
        r.x + 18.0,
        r.y + 128.0,
        2.0,
        on.mix(pal.lcd_bg, 0.2),
        &line,
    );
    if !s.live {
        retro(
            c,
            r.right() - retro_w(4, 2.0) - 10.0,
            r.y + 6.0,
            2.0,
            pal.lcd_on.mix(pal.lcd_bg, 0.3),
            "HOLD",
        );
    }
}

fn draw_note_idle(c: &mut Canvas, r: R, tuning: usize, pal: &Palette) {
    let col = pal.lcd_on.mix(pal.lcd_bg, 0.45);
    let line = if tuning == CHROMATIC {
        "PLAY A NOTE"
    } else {
        "PLAY A STRING"
    };
    retro(c, r.x + 18.0, r.y + 128.0, 2.0, col, line);
}

// ---------------------------------------------------------------------------
// The strings of the tuning (or the twelve notes in chromatic mode).

fn draw_strings(c: &mut Canvas, r: R, s: Option<&Shown>, tuning: usize, pal: &Palette) {
    let strings = TUNINGS[tuning].strings;
    let (labels, lit): (Vec<String>, Option<usize>) = if strings.is_empty() {
        (
            (0..12)
                .map(|k| tunings::pitch_name(k).to_string())
                .collect(),
            s.map(|s| s.target.midi.rem_euclid(12) as usize),
        )
    } else {
        (
            strings
                .iter()
                .map(|&m| tunings::note_name(m as i32))
                .collect(),
            s.and_then(|s| s.target.string),
        )
    };
    let n = labels.len();
    let gap = 6.0;
    let bw = ((r.w - 16.0 - gap * (n as f32 - 1.0)) / n as f32).min(62.0);
    let total = bw * n as f32 + gap * (n as f32 - 1.0);
    let x0 = r.x + (r.w - total) * 0.5;
    let tune = s.is_some_and(|s| s.target.cents.abs() <= IN_TUNE);
    let live = s.is_some_and(|s| s.live);
    for (i, label) in labels.iter().enumerate() {
        let b = R::new(x0 + i as f32 * (bw + gap), r.y + 6.0, bw, r.h - 12.0);
        let here = lit == Some(i);
        if here {
            let a = if tune && live { 0.85 } else { 0.2 };
            c.rrect(b, 3.0, pal.lcd_on, a);
            c.rrect_stroke(b, 3.0, pal.lcd_on, if live { 0.9 } else { 0.5 }, 1.0);
        } else {
            c.rrect_stroke(b, 3.0, pal.lcd_on, 0.14, 1.0);
        }
        let px = 2.0;
        let w = retro_w(label.chars().count(), px);
        let col = if here {
            if tune && live {
                pal.lcd_bg.mix(pal.lcd_on, 0.1)
            } else {
                pal.lcd_on
            }
        } else {
            pal.lcd_on.mix(pal.lcd_bg, 0.55)
        };
        retro(c, b.cx() - w * 0.5, b.cy() - 3.5 * px, px, col, label);
    }
}

// ---------------------------------------------------------------------------
// The list of tunings.

fn draw_list(c: &mut Canvas, r: R, tuning: usize, pal: &Palette) {
    for (i, name) in NAMES.iter().enumerate() {
        let row = R::new(
            r.x + 3.0,
            r.y + 2.0 + i as f32 * ROW_H,
            r.w - 6.0,
            ROW_H - 1.0,
        );
        let on = i == tuning;
        if on {
            c.rrect(row, 3.0, pal.accent, 0.28);
            c.rect(
                R::new(row.x + 4.0, row.y + 5.0, 3.0, row.h - 10.0),
                pal.accent,
                1.0,
            );
        }
        c.text(
            Face::Sans,
            10.5,
            row.x + 14.0,
            row.y + 2.5,
            Align::Left,
            if on { pal.text } else { pal.label },
            1.0,
            name,
        );
    }
}

fn list_row(y: f32) -> Option<usize> {
    let k = ((y - 2.0) / ROW_H).floor();
    if k >= 0.0 && (k as usize) < NAMES.len() {
        Some(k as usize)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let tuning = tuning_of(shared);
    let s = shown(shared);
    match id {
        DISP_NOTE => match &s {
            Some(s) => draw_note(c, r, s, tuning, pal),
            None => draw_note_idle(c, r, tuning, pal),
        },
        DISP_METER => {
            if let Some(s) = &s {
                draw_meter(c, r, s, pal);
            }
        }
        DISP_STROBE => {
            if let Some(s) = &s {
                draw_strobe(c, r, s, sc(shared, SC_PHASE), pal);
            }
        }
        DISP_STRINGS => draw_strings(c, r, s.as_ref(), tuning, pal),
        DISP_LIST => draw_list(c, r, tuning, pal),
        _ => {}
    }
}

/// Clicks and the wheel in the tuning list.
pub fn mouse(id: u32, ev: MouseEvent, _x: f32, y: f32, _r: R, shared: &Shared) -> bool {
    if id != DISP_LIST {
        return false;
    }
    match ev {
        MouseEvent::Down { button: 1, .. } => match list_row(y) {
            Some(row) => {
                shared.edit(TUNING, row as f32, Gesture::Single);
                true
            }
            None => false,
        },
        MouseEvent::Wheel { dy, .. } => {
            let cur = tuning_of(shared) as i32;
            let next = (cur + if dy > 0.0 { -1 } else { 1 }).clamp(0, NAMES.len() as i32 - 1);
            if next != cur {
                shared.edit(TUNING, next as f32, Gesture::Single);
            }
            true
        }
        _ => false,
    }
}

/// Whether a state value means a reading is shown (for tests).
pub fn has_reading(state: f32) -> bool {
    state == STATE_LIVE || state == STATE_HOLD
}

//! Drawing helpers in the suite's deck look (buttons, lamps, LCDs, small
//! knobs, faders and meters), shared by the frame, the views and the panels.
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor;
use niruaudio::gui::theme::{Palette, Rgb};

/// The eight track colours (muted, so the clips stay calm on the deck).
const TRACK_COLORS: [Rgb; 8] = [
    Rgb(214, 160, 74),
    Rgb(92, 160, 156),
    Rgb(196, 104, 104),
    Rgb(140, 160, 92),
    Rgb(104, 136, 196),
    Rgb(156, 116, 180),
    Rgb(192, 172, 128),
    Rgb(200, 120, 72),
];

/// A track's colour from its colour index.
pub fn track_color(i: u8, pal: &Palette) -> Rgb {
    let c = TRACK_COLORS[i as usize % TRACK_COLORS.len()];
    if pal.light {
        c.mix(Rgb::BLACK, 0.12)
    } else {
        c
    }
}

/// Text cut to `w` logical pixels with an ellipsis.
pub fn fit(c: &mut Canvas, face: Face, size: f32, w: f32, text: &str) -> String {
    if c.text_width(face, size, text, 0.0) <= w {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while !s.is_empty() {
        s.pop();
        let t = format!("{s}…");
        if c.text_width(face, size, &t, 0.0) <= w {
            return t;
        }
    }
    String::new()
}

/// Text in `r`, cut to fit, vertically centred.
#[allow(clippy::too_many_arguments)]
pub fn text_in(
    c: &mut Canvas,
    r: R,
    face: Face,
    size: f32,
    align: Align,
    col: Rgb,
    a: f32,
    text: &str,
) {
    let t = fit(c, face, size, r.w, text);
    let x = match align {
        Align::Left => r.x,
        Align::Center => r.cx(),
        Align::Right => r.right(),
    };
    c.text(face, size, x, r.cy() - size * 0.62, align, col, a, &t);
}

/// Spaced capitals in the engraved style.
pub fn caps(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, text: &str, size: f32) {
    editor::label(c, x, y, align, pal, text, size);
}

/// A push button with a label; `lit` in the accent.
pub fn button(c: &mut Canvas, r: R, pal: &Palette, label: &str, hover: bool, lit: bool) {
    editor::button(c, r, pal, hover, lit);
    let col = if lit { pal.accent } else { pal.text };
    let size = (r.h * 0.42).clamp(7.5, 10.5);
    let up = label.to_uppercase();
    let t = fit(c, Face::Sans, size, r.w - 6.0, &up);
    c.text_spaced(
        Face::Sans,
        size,
        r.cx(),
        r.cy() - size * 0.62,
        Align::Center,
        col,
        1.0,
        &t,
        0.6,
    );
}

/// A small square toggle with a letter (M, S, R ...), lit in `on_col`.
pub fn toggle(c: &mut Canvas, r: R, pal: &Palette, label: &str, on: bool, on_col: Rgb) {
    if on {
        c.rrect(r, 3.0, on_col, 1.0);
        c.rect(
            R::new(r.x + 2.0, r.y + 1.0, r.w - 4.0, 1.0),
            Rgb::WHITE,
            0.25,
        );
        let ink = if on_col.luma() > 0.5 {
            Rgb(20, 18, 16)
        } else {
            Rgb::WHITE
        };
        let size = (r.h * 0.55).clamp(7.0, 11.0);
        c.text(
            Face::Sans,
            size,
            r.cx(),
            r.cy() - size * 0.62,
            Align::Center,
            ink,
            1.0,
            label,
        );
    } else {
        editor::button(c, r, pal, false, false);
        let size = (r.h * 0.55).clamp(7.0, 11.0);
        c.text(
            Face::Sans,
            size,
            r.cx(),
            r.cy() - size * 0.62,
            Align::Center,
            pal.label,
            1.0,
            label,
        );
    }
}

/// A lamp.
pub fn lamp(c: &mut Canvas, x: f32, y: f32, r: f32, pal: &Palette, on: bool) {
    editor::lamp(c, x, y, r, pal, on);
}

/// A red lamp (record, errors).
pub fn red_lamp(c: &mut Canvas, x: f32, y: f32, r: f32, on: bool) {
    if on {
        c.circle(x, y, r * 2.2, Rgb(255, 70, 50), 0.18);
        c.circle(x, y, r, Rgb(236, 64, 48), 1.0);
        c.circle(x - r * 0.3, y - r * 0.3, r * 0.4, Rgb::WHITE, 0.5);
    } else {
        c.circle(x, y, r, Rgb(96, 40, 34), 1.0);
    }
}

/// The LCD glass.
pub fn lcd(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(
        r.grow(1.0),
        4.0,
        Rgb::BLACK,
        if pal.light { 0.35 } else { 0.6 },
    );
    c.rrect(r, 3.5, pal.lcd_bg, 1.0);
    c.rrect(
        R::new(r.x + 2.0, r.y + 1.0, r.w - 4.0, r.h * 0.4),
        3.0,
        Rgb::WHITE,
        0.03,
    );
}

/// LCD text in the retro font, centred in `r` (dots `px` logical pixels);
/// returns the width drawn.
pub fn lcd_text(c: &mut Canvas, r: R, px: f32, pal: &Palette, align: Align, text: &str) -> f32 {
    let w = text.chars().count() as f32 * 8.0 * px;
    let x = match align {
        Align::Left => r.x,
        Align::Center => r.cx() - w * 0.5,
        Align::Right => r.right() - w,
    };
    c.retro(
        x,
        r.cy() - 4.0 * px,
        px,
        pal.lcd_on,
        Some(pal.lcd_dim),
        text,
    );
    w
}

/// The faceplate of an area: a soft vertical light.
pub fn plate(c: &mut Canvas, r: R, pal: &Palette) {
    c.gradient(r, 0.0, pal.chassis_hi, pal.chassis_lo);
}

/// A sunken well (lanes, lists).
pub fn well(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r, 4.0, pal.inset, 1.0);
    c.rrect_stroke(r, 4.0, Rgb::BLACK, if pal.light { 0.15 } else { 0.4 }, 1.0);
}

/// A group box like the plugins' (a panel with an engraved title).
pub fn group(c: &mut Canvas, r: R, pal: &Palette, title: &str) {
    c.rrect(r, 6.0, pal.panel, 0.55);
    c.rrect_stroke(r, 6.0, Rgb::BLACK, if pal.light { 0.12 } else { 0.35 }, 1.0);
    c.rrect_stroke(
        r.shrink(1.0),
        5.0,
        Rgb::WHITE,
        if pal.light { 0.5 } else { 0.05 },
        1.0,
    );
    if !title.is_empty() {
        caps(c, r.x + 10.0, r.y + 6.0, Align::Left, pal, title, 8.0);
    }
}

/// A small knob without label: `n` 0..1, `bipolar` lights from the centre.
pub fn small_knob(
    c: &mut Canvas,
    cx: f32,
    cy: f32,
    size: f32,
    n: f32,
    bipolar: bool,
    pal: &Palette,
    hot: bool,
) {
    let r = size * 0.5;
    let a0 = (-135.0f32).to_radians();
    let a1 = (135.0f32).to_radians();
    let av = a0 + (a1 - a0) * n.clamp(0.0, 1.0);
    let from = if bipolar { 0.0 } else { a0 };
    c.circle(cx + 0.8, cy + 1.5, r - 1.0, Rgb::BLACK, 0.35);
    c.disc(cx, cy, r - 1.5, pal.knob_hi, pal.knob.mix(Rgb::BLACK, 0.4));
    let rr = r - 2.5;
    c.arc(cx, cy, rr, a0, a1, Rgb::BLACK, 0.45, 2.2);
    let (lo, hi) = if av < from { (av, from) } else { (from, av) };
    c.arc(
        cx,
        cy,
        rr,
        lo,
        hi,
        pal.accent,
        if hot { 1.0 } else { 0.9 },
        2.2,
    );
    let cap = r * 0.62;
    c.disc(
        cx,
        cy,
        cap,
        pal.knob_hi.mix(Rgb::WHITE, if hot { 0.12 } else { 0.0 }),
        pal.knob,
    );
    let (s, co) = (av.sin(), av.cos());
    c.line(
        cx + s * cap * 0.2,
        cy - co * cap * 0.2,
        cx + s * cap * 0.92,
        cy - co * cap * 0.92,
        pal.text,
        1.0,
        1.8,
    );
}

/// Fader position 0..1 for a level in dB (-inf at 0, +6 dB at 1).
pub fn fader_pos(db: f32) -> f32 {
    const P: [(f32, f32); 6] = [
        (-144.0, 0.0),
        (-60.0, 0.04),
        (-24.0, 0.3),
        (-12.0, 0.5),
        (0.0, 0.8),
        (6.0, 1.0),
    ];
    if db <= P[0].0 {
        return 0.0;
    }
    for w in P.windows(2) {
        let (a, b) = (w[0], w[1]);
        if db <= b.0 {
            return a.1 + (b.1 - a.1) * (db - a.0) / (b.0 - a.0);
        }
    }
    1.0
}

/// The level in dB at a fader position (the inverse of `fader_pos`).
pub fn fader_db(pos: f32) -> f32 {
    const P: [(f32, f32); 6] = [
        (-144.0, 0.0),
        (-60.0, 0.04),
        (-24.0, 0.3),
        (-12.0, 0.5),
        (0.0, 0.8),
        (6.0, 1.0),
    ];
    let pos = pos.clamp(0.0, 1.0);
    if pos <= 0.0 {
        return -144.0;
    }
    for w in P.windows(2) {
        let (a, b) = (w[0], w[1]);
        if pos <= b.1 {
            return a.0 + (b.0 - a.0) * (pos - a.1) / (b.1 - a.1);
        }
    }
    6.0
}

/// "-6.0", "+1.5" or "-inf".
pub fn db_text(db: f32) -> String {
    if db <= -100.0 {
        "-inf".into()
    } else if db > 0.05 {
        format!("+{db:.1}")
    } else {
        format!("{db:.1}")
    }
}

/// A fader in `r` (the slot and the cap at `db`), with dB marks.
pub fn fader(c: &mut Canvas, r: R, db: f32, pal: &Palette, hot: bool) {
    let slot = R::new(r.cx() - 2.0, r.y + 8.0, 4.0, r.h - 16.0);
    c.rrect(slot, 2.0, Rgb::BLACK, 0.6);
    for (d, t) in [
        (6.0, "6"),
        (0.0, "0"),
        (-12.0, "12"),
        (-24.0, "24"),
        (-60.0, "60"),
    ] {
        let y = slot.bottom() - fader_pos(d) * slot.h;
        c.rect(R::new(r.x + 2.0, y, 6.0, 1.0), pal.label, 0.6);
        c.text(
            Face::Sans,
            6.5,
            r.x + 1.0,
            y - 8.5,
            Align::Left,
            pal.label,
            0.8,
            t,
        );
    }
    let y = slot.bottom() - fader_pos(db) * slot.h;
    let cap = R::new(r.cx() - 11.0, y - 7.0, 22.0, 14.0);
    c.rrect(cap.grow(0.5), 3.0, Rgb::BLACK, 0.5);
    c.gradient(
        cap,
        2.5,
        pal.knob_hi.mix(Rgb::WHITE, if hot { 0.15 } else { 0.05 }),
        pal.knob,
    );
    c.rect(
        R::new(cap.x + 2.0, cap.cy() - 0.5, cap.w - 4.0, 1.5),
        pal.accent,
        0.9,
    );
}

/// Meter position 0..1 for a linear peak (-60 dBFS to +6).
pub fn meter_pos(lin: f32) -> f32 {
    let db = crate::model::gain_to_db(lin);
    ((db + 60.0) / 66.0).clamp(0.0, 1.0)
}

/// A vertical LED meter of one or two channels with a peak hold line.
pub fn meter(c: &mut Canvas, r: R, levels: &[f32], holds: &[f32], pal: &Palette) {
    c.rrect(r.grow(1.0), 2.0, Rgb::BLACK, 0.7);
    let n = levels.len().max(1);
    let gap = 1.0;
    let cw = (r.w - gap * (n as f32 - 1.0)) / n as f32;
    let zero = meter_pos(1.0);
    let hot = meter_pos(crate::model::db_to_gain(-6.0));
    for (i, &v) in levels.iter().enumerate() {
        let col = R::new(r.x + i as f32 * (cw + gap), r.y, cw, r.h);
        c.rect(col, pal.led_off, 0.6);
        let p = meter_pos(v);
        if p > 0.0 {
            let top = col.bottom() - p * col.h;
            // Three zones: led, amber above -6, red above 0.
            let z = |pos: f32| col.bottom() - pos * col.h;
            let seg = |c: &mut Canvas, y0: f32, y1: f32, color: Rgb| {
                if y1 > y0 {
                    c.rect(R::new(col.x, y0, col.w, y1 - y0), color, 1.0);
                }
            };
            seg(c, top.max(z(hot)), col.bottom(), pal.led);
            seg(c, top.max(z(zero)), z(hot), Rgb(236, 176, 64));
            seg(c, top, z(zero), pal.warn);
        }
        if let Some(&h) = holds.get(i) {
            let hp = meter_pos(h);
            if hp > 0.0 {
                let y = col.bottom() - hp * col.h;
                let color = if h >= 1.0 { pal.warn } else { pal.text };
                c.rect(R::new(col.x, y - 1.0, col.w, 1.5), color, 0.9);
            }
        }
    }
    // Segment lines.
    let mut y = r.y + 3.0;
    while y < r.bottom() {
        c.rect(R::new(r.x, y, r.w, 1.0), Rgb::BLACK, 0.35);
        y += 3.0;
    }
}

/// A transport glyph: play, stop, record, loop, click, panic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Play,
    Stop,
    Record,
    Loop,
    Click,
    Back,
    Gear,
    Detach,
    Close,
    Plus,
}

pub fn glyph(c: &mut Canvas, g: Glyph, cx: f32, cy: f32, s: f32, col: Rgb) {
    match g {
        Glyph::Play => c.polygon(
            &[
                (cx - s * 0.4, cy - s * 0.5),
                (cx + s * 0.5, cy),
                (cx - s * 0.4, cy + s * 0.5),
            ],
            col,
            1.0,
        ),
        Glyph::Stop => c.rect(
            R::new(cx - s * 0.42, cy - s * 0.42, s * 0.84, s * 0.84),
            col,
            1.0,
        ),
        Glyph::Record => c.circle(cx, cy, s * 0.45, col, 1.0),
        Glyph::Loop => {
            c.arc(cx, cy, s * 0.42, 0.6, 5.6, col, 1.0, 1.8);
            c.polygon(
                &[
                    (cx + s * 0.1, cy - s * 0.62),
                    (cx + s * 0.42, cy - s * 0.42),
                    (cx + s * 0.1, cy - s * 0.2),
                ],
                col,
                1.0,
            );
        }
        Glyph::Click => {
            c.polygon(
                &[
                    (cx - s * 0.35, cy + s * 0.5),
                    (cx + s * 0.35, cy + s * 0.5),
                    (cx + s * 0.15, cy - s * 0.5),
                    (cx - s * 0.15, cy - s * 0.5),
                ],
                col,
                0.9,
            );
            c.line(
                cx,
                cy + s * 0.25,
                cx + s * 0.35,
                cy - s * 0.45,
                Rgb::BLACK,
                0.8,
                1.4,
            );
        }
        Glyph::Back => {
            c.rect(
                R::new(cx - s * 0.5, cy - s * 0.45, s * 0.14, s * 0.9),
                col,
                1.0,
            );
            c.polygon(
                &[
                    (cx + s * 0.45, cy - s * 0.45),
                    (cx - s * 0.3, cy),
                    (cx + s * 0.45, cy + s * 0.45),
                ],
                col,
                1.0,
            );
        }
        Glyph::Gear => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                c.line(
                    cx + s * 0.28 * a.sin(),
                    cy - s * 0.28 * a.cos(),
                    cx + s * 0.5 * a.sin(),
                    cy - s * 0.5 * a.cos(),
                    col,
                    1.0,
                    2.0,
                );
            }
            c.ring(cx, cy, s * 0.3, col, 1.0, 1.8);
        }
        Glyph::Detach => {
            c.rrect_stroke(
                R::new(cx - s * 0.45, cy - s * 0.2, s * 0.65, s * 0.65),
                1.0,
                col,
                1.0,
                1.2,
            );
            c.line(
                cx - s * 0.05,
                cy + s * 0.05,
                cx + s * 0.45,
                cy - s * 0.45,
                col,
                1.0,
                1.3,
            );
            c.line(
                cx + s * 0.1,
                cy - s * 0.45,
                cx + s * 0.45,
                cy - s * 0.45,
                col,
                1.0,
                1.3,
            );
            c.line(
                cx + s * 0.45,
                cy - s * 0.45,
                cx + s * 0.45,
                cy - s * 0.1,
                col,
                1.0,
                1.3,
            );
        }
        Glyph::Close => {
            c.line(
                cx - s * 0.35,
                cy - s * 0.35,
                cx + s * 0.35,
                cy + s * 0.35,
                col,
                1.0,
                1.6,
            );
            c.line(
                cx - s * 0.35,
                cy + s * 0.35,
                cx + s * 0.35,
                cy - s * 0.35,
                col,
                1.0,
                1.6,
            );
        }
        Glyph::Plus => {
            c.line(cx - s * 0.4, cy, cx + s * 0.4, cy, col, 1.0, 1.6);
            c.line(cx, cy - s * 0.4, cx, cy + s * 0.4, col, 1.0, 1.6);
        }
    }
}

/// A button with a glyph.
pub fn glyph_button(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    g: Glyph,
    hover: bool,
    lit: bool,
    lit_col: Rgb,
) {
    editor::button(c, r, pal, hover, lit);
    let col = if lit { lit_col } else { pal.text };
    glyph(c, g, r.cx(), r.cy(), r.h.min(r.w) * 0.42, col);
}

/// The app icon (a dark case, amber clips, a playhead, faders and a red
/// record dot) as `_NET_WM_ICON` data: width, height, ARGB pixels.
pub fn icon_argb(size: u32) -> Vec<u32> {
    let Some(mut pm) = tiny_skia::Pixmap::new(size, size) else {
        return Vec::new();
    };
    let mut fonts = niruaudio::gui::canvas::Fonts::new();
    {
        let s = size as f32 / 48.0;
        let mut c = Canvas::new(&mut pm, s, &mut fonts);
        c.rrect(R::new(2.0, 2.0, 44.0, 44.0), 8.0, Rgb(28, 28, 31), 1.0);
        c.rrect_stroke(R::new(2.0, 2.0, 44.0, 44.0), 8.0, Rgb(70, 70, 76), 1.0, 1.0);
        let amber = Rgb(232, 168, 72);
        c.rrect(R::new(8.0, 10.0, 18.0, 6.0), 1.5, amber, 1.0);
        c.rrect(R::new(16.0, 19.0, 22.0, 6.0), 1.5, amber, 0.8);
        c.rrect(R::new(10.0, 28.0, 14.0, 6.0), 1.5, amber, 0.6);
        c.rect(R::new(29.0, 7.0, 1.5, 30.0), Rgb(240, 236, 228), 1.0);
        for (k, h) in [10.0f32, 6.0, 12.0].iter().enumerate() {
            let x = 33.0 + k as f32 * 4.0;
            c.rect(R::new(x, 28.0, 1.0, 12.0), Rgb(90, 90, 96), 1.0);
            c.rect(R::new(x - 1.5, 40.0 - h, 4.0, 2.5), Rgb(200, 200, 204), 1.0);
        }
        c.circle(12.0, 40.0, 3.2, Rgb(226, 64, 48), 1.0);
    }
    let mut v = Vec::with_capacity((size * size + 2) as usize);
    v.push(size);
    v.push(size);
    for p in pm.pixels() {
        let p = p.demultiply();
        v.push(
            ((p.alpha() as u32) << 24)
                | ((p.red() as u32) << 16)
                | ((p.green() as u32) << 8)
                | p.blue() as u32,
        );
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_mapping_round_trips() {
        for db in [-60.0f32, -30.0, -12.0, -3.0, 0.0, 4.5, 6.0] {
            let back = fader_db(fader_pos(db));
            assert!((back - db).abs() < 0.01, "{db} -> {back}");
        }
        assert_eq!(fader_pos(-200.0), 0.0);
        assert_eq!(fader_db(0.0), -144.0);
        assert!((fader_pos(0.0) - 0.8).abs() < 1e-6);
    }

    #[test]
    fn the_icon_has_its_size_first() {
        let v = icon_argb(32);
        assert_eq!(v.len(), 2 + 32 * 32);
        assert_eq!((v[0], v[1]), (32, 32));
    }
}

//! Drawing helpers in the suite's deck look (buttons, lamps, LCDs, small
//! knobs, faders and meters), shared by the frame, the views and the panels.
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor;
use niruaudio::gui::theme::{Palette, Rgb};

/// A track's colour from its colour index.
/// A track's name as shown: its own, or (left empty) its instrument's,
/// or what it is.
pub fn track_name(t: &crate::model::Track) -> String {
    let own = t.name.trim();
    if !own.is_empty() {
        return own.to_string();
    }
    if let Some(e) = t
        .instrument
        .as_ref()
        .and_then(|s| crate::plugins::find(&s.plugin))
    {
        return e.name.to_string();
    }
    match t.kind {
        crate::model::TrackKind::Instrument => "INSTRUMENT".into(),
        crate::model::TrackKind::Audio => "AUDIO".into(),
        crate::model::TrackKind::Bus => "BUS".into(),
        crate::model::TrackKind::Vca => "VCA".into(),
    }
}

/// The small BUS tag beside a bus's name (`r`: where it goes, right
/// aligned at `r.right()`); its width.
pub fn bus_tag(c: &mut Canvas, x: f32, cy: f32, pal: &Palette, right: bool) -> f32 {
    let tw = c.text_width(Face::Sans, 7.5, "BUS", 0.8) + 8.0;
    let r = R::new(if right { x - tw } else { x }, (cy - 6.0).round(), tw, 12.0);
    c.rrect(r, 2.5, pal.label, 0.22);
    c.text_spaced(
        Face::Sans,
        7.5,
        r.x + 4.0,
        r.y + 1.5,
        Align::Left,
        pal.text,
        0.85,
        "BUS",
        0.8,
    );
    tw
}

// 1.6.1 route
/// The small VCA tag on a member's strip ("V1": the first VCA fader it
/// follows; "V1+" when more), at `x`; its width.
pub fn vca_tag(c: &mut Canvas, x: f32, cy: f32, label: &str, pal: &Palette) -> f32 {
    let tw = c.text_width(Face::Sans, 7.5, label, 0.8) + 8.0;
    let r = R::new(x, (cy - 6.0).round(), tw, 12.0);
    c.rrect(r, 2.5, pal.accent, 0.30);
    c.text_spaced(
        Face::Sans,
        7.5,
        r.x + 4.0,
        r.y + 1.5,
        Align::Left,
        pal.text,
        0.9,
        label,
        0.8,
    );
    tw
}

/// The VCA tag text for track `t` ("V1", "V2+"), or None when it follows
/// no VCA fader.
pub fn vca_label(t: &crate::model::Track, p: &crate::model::Project) -> Option<String> {
    let first = *t.x.vcas.first()?;
    let k = p
        .tracks
        .iter()
        .filter(|x| x.kind == crate::model::TrackKind::Vca)
        .position(|x| x.id == first)?;
    Some(format!(
        "V{}{}",
        k + 1,
        if t.x.vcas.len() > 1 { "+" } else { "" }
    ))
}

/// The small edit group tag ("G1" in the group's colour; dim while group
/// editing is off) at `x`; its width.
pub fn group_tag(c: &mut Canvas, x: f32, cy: f32, g: u32, off: bool, pal: &Palette) -> f32 {
    let s = crate::groups::tag(g);
    let tw = c.text_width(Face::Sans, 7.5, &s, 0.8) + 8.0;
    let r = R::new(x, (cy - 6.0).round(), tw, 12.0);
    let col = track_color(crate::groups::color(g), pal);
    c.rrect(r, 2.5, col, if off { 0.25 } else { 0.85 });
    let ink = if col.luma() > 0.55 {
        Rgb::BLACK
    } else {
        Rgb::WHITE
    };
    c.text_spaced(
        Face::Sans,
        7.5,
        r.x + 4.0,
        r.y + 1.5,
        Align::Left,
        if off { pal.label } else { ink },
        0.9,
        &s,
        0.8,
    );
    tw
}

pub fn track_color(i: u8, pal: &Palette) -> Rgb {
    super::edit::track_color(i, pal)
}

thread_local! {
    static ON_TOP: std::cell::RefCell<Vec<R>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Mark `r` as drawn on top of a view (a menu, a tooltip, a text field,
/// a sliding panel): the frame keeps the moving parts (meters, the
/// playhead) out of it until the next full draw.
pub fn on_top(r: R) {
    ON_TOP.with(|v| v.borrow_mut().push(r));
}

/// The rectangles marked with `on_top` since the last call.
pub fn take_on_top() -> Vec<R> {
    ON_TOP.with(|v| std::mem::take(&mut *v.borrow_mut()))
}

/// The colour of an input level on a meter (an armed or monitoring
/// track): cool, so it never reads as playback.
pub const INPUT_LED: Rgb = Rgb(84, 184, 232);

/// True when a track's meter shows its input: an audio track that is
/// armed or monitors its input always (auto monitoring follows the arm).
pub fn shows_input(t: &crate::model::Track) -> bool {
    use crate::model::{Monitor, TrackKind};
    t.kind == TrackKind::Audio && (t.arm || t.monitor == Monitor::On)
}

/// The level a track's meter shows from its meter reading, and whether
/// it is the input: playback (post fader) normally; with `shows_input`
/// the input (or the playback when louder: a monitored track plays both).
pub fn track_level(
    t: &crate::model::Track,
    m: Option<&crate::ipc::TrackMeter>,
) -> (f32, f32, bool) {
    let Some(m) = m else {
        return (0.0, 0.0, shows_input(t));
    };
    if shows_input(t) {
        (m.l.max(m.input), m.r.max(m.input), true)
    } else {
        (m.l, m.r, false)
    }
}

/// A small "IN" mark (input metering) centred over `x`, its top at `y`.
pub fn input_mark(c: &mut Canvas, x: f32, y: f32) {
    c.text_spaced(
        Face::Sans,
        6.5,
        x,
        y,
        Align::Center,
        INPUT_LED,
        1.0,
        "IN",
        0.3,
    );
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

// 1.17 hints
/// A key hint ("Click draws  ·  B DRUMMER  ·  ? all keys") that fits
/// `room` as measured by `width`: whole parts from the first (the most
/// used) while they fit, and "? all keys" always last (the full list is
/// behind `?`). Never a part cut in the middle.
pub fn fit_hint(text: &str, room: f32, mut width: impl FnMut(&str) -> f32) -> String {
    const SEP: &str = "  ·  ";
    const ALL: &str = "? all keys";
    if width(text) <= room {
        return text.to_string();
    }
    let parts: Vec<&str> = text
        .split(SEP)
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != ALL)
        .collect();
    let mut out = String::new();
    for p in parts {
        let next = if out.is_empty() {
            p.to_string()
        } else {
            format!("{out}{SEP}{p}")
        };
        if width(&format!("{next}{SEP}{ALL}")) > room {
            break;
        }
        out = next;
    }
    if out.is_empty() {
        ALL.to_string()
    } else {
        format!("{out}{SEP}{ALL}")
    }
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

/// LCD text, vertically centred in `r`, figures `px * 7` tall: smooth
/// seven-segment figures, or capitals in the LCD's colour for words the
/// segments cannot spell. Returns the width drawn.
pub fn lcd_text(c: &mut Canvas, r: R, px: f32, pal: &Palette, align: Align, text: &str) -> f32 {
    let h = px * 7.0;
    if super::seg::can_draw(text) {
        let w = super::seg::width(text, h);
        let x = match align {
            Align::Left => r.x,
            Align::Center => r.cx() - w * 0.5,
            Align::Right => r.right() - w,
        };
        super::seg::text(
            c,
            x,
            r.cy() - h * 0.5,
            h,
            pal.lcd_on,
            Some((pal.lcd_on, 0.09)),
            text,
        );
        return w;
    }
    let size = h * 0.95;
    let t = fit(c, Face::Sans, size, r.w, text);
    let x = match align {
        Align::Left => r.x,
        Align::Center => r.cx(),
        Align::Right => r.right(),
    };
    c.text_spaced(
        Face::Sans,
        size,
        x,
        r.cy() - size * 0.62,
        align,
        pal.lcd_on,
        1.0,
        &t,
        0.6,
    )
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
#[allow(clippy::too_many_arguments)]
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
        let y = y.round();
        c.rect(R::new(r.x + 2.0, y, 6.0, 1.0), pal.label, 0.7);
        c.text(
            Face::Sans,
            8.0,
            r.x + 1.0,
            y - 10.0,
            Align::Left,
            pal.label,
            0.95,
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
    meter_in(c, r, None, levels, holds, pal, pal.led);
}

/// `meter`, drawn only inside `clip` (a half-hidden row's meter stays in
/// its list) with `led` for the normal range (`INPUT_LED` for input).
pub fn meter_in(
    c: &mut Canvas,
    r: R,
    clip: Option<R>,
    levels: &[f32],
    holds: &[f32],
    pal: &Palette,
    led: Rgb,
) {
    // Written straight into the pixmap: drawn 30 times a second per strip,
    // and a hundred small paths per meter cost a core.
    let s = c.scale;
    let (ox, oy) = c.origin;
    let pw = c.pm.width() as i32;
    let ph = c.pm.height() as i32;
    let px = |v: f32, o: f32| ((v - o) * s).round() as i32;
    let (mut x0, mut y0) = (px(r.x - 1.0, ox).max(0), px(r.y - 1.0, oy).max(0));
    let (mut x1, mut y1) = (
        px(r.right() + 1.0, ox).min(pw),
        px(r.bottom() + 1.0, oy).min(ph),
    );
    if let Some(k) = clip {
        x0 = x0.max(px(k.x, ox));
        y0 = y0.max(px(k.y, oy));
        x1 = x1.min(px(k.right(), ox));
        y1 = y1.min(px(k.bottom(), oy));
    }
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let well = pal.chassis_lo.mix(Rgb::BLACK, 0.7);
    let off = well.mix(pal.led_off, 0.6);
    let amber = Rgb(236, 176, 64);
    let n = levels.len().max(1) as i32;
    let (ix0, iy0) = (px(r.x, ox), px(r.y, oy));
    let (ix1, iy1) = (px(r.right(), ox), px(r.bottom(), oy));
    let ih = (iy1 - iy0).max(1) as f32;
    let gap = s.round().max(1.0) as i32;
    let cw = ((ix1 - ix0) - gap * (n - 1)).max(n) / n;
    let zero = meter_pos(1.0);
    let hot = meter_pos(crate::model::db_to_gain(-6.0));
    let seg = (3.0 * s).round().max(2.0) as i32;
    let line_h = s.round().max(1.0) as i32;
    let data = c.pm.data_mut();
    let put = |data: &mut [u8], x: i32, y: i32, col: Rgb| {
        let k = ((y * pw + x) * 4) as usize;
        data[k] = col.0;
        data[k + 1] = col.1;
        data[k + 2] = col.2;
        data[k + 3] = 255;
    };
    for y in y0..y1 {
        for x in x0..x1 {
            put(data, x, y, well);
        }
    }
    for i in 0..n {
        let cx0 = ix0 + i * (cw + gap);
        let cx1 = (cx0 + cw).min(ix1);
        let v = levels.get(i as usize).copied().unwrap_or(0.0);
        let p = meter_pos(v);
        let hp = holds.get(i as usize).map(|&h| (meter_pos(h), h >= 1.0));
        for y in iy0.max(y0)..iy1.min(y1) {
            // Position of this row from the bottom, 0..1.
            let pos = (iy1 - y) as f32 / ih;
            let mut col = if pos <= p {
                if pos > zero {
                    pal.warn
                } else if pos > hot {
                    amber
                } else {
                    led
                }
            } else {
                off
            };
            if let Some((hp, over)) = hp {
                if hp > 0.0 && (pos - hp).abs() * ih <= 0.75 * s {
                    col = if over { pal.warn } else { pal.text };
                }
            }
            if (y - iy0) % seg < line_h && y > iy0 {
                col = col.mix(Rgb::BLACK, 0.35);
            }
            for x in cx0.max(x0)..cx1.min(x1) {
                put(data, x, y, col);
            }
        }
    }
}

/// A waveform as one smooth shape: `cols` are (x, top, bottom) from left
/// to right (logical pixels), filled in `col` with a crisp lighter edge.
pub fn envelope(c: &mut Canvas, cols: &[(f32, f32, f32)], col: Rgb, a: f32, edge: f32) {
    if cols.len() < 2 {
        return;
    }
    let mut poly: Vec<(f32, f32)> = Vec::with_capacity(cols.len() * 2);
    poly.extend(cols.iter().map(|&(x, t, _)| (x, t)));
    poly.extend(cols.iter().rev().map(|&(x, _, b)| (x, b)));
    c.polygon(&poly, col, a);
    if edge > 0.0 {
        let top: Vec<(f32, f32)> = cols.iter().map(|&(x, t, _)| (x, t)).collect();
        let bot: Vec<(f32, f32)> = cols.iter().map(|&(x, _, b)| (x, b)).collect();
        let ec = col.mix(Rgb::WHITE, 0.25);
        c.polyline(&top, ec, edge, 1.0);
        c.polyline(&bot, ec, edge, 1.0);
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
    /// Record arm: a dot in a ring.
    Arm,
    /// Input monitoring: a speaker.
    Speaker,
    /// Automation lanes: an envelope with its points.
    Curve,
    /// Low-latency recording: a lightning bolt.
    Bolt,
    /// Record safe: a padlock.
    Lock,
    /// 1.19 editx: a note: a page with lines.
    Note,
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
        Glyph::Bolt => c.polygon(
            &[
                (cx + s * 0.12, cy - s * 0.55),
                (cx - s * 0.32, cy + s * 0.08),
                (cx - s * 0.02, cy + s * 0.08),
                (cx - s * 0.14, cy + s * 0.55),
                (cx + s * 0.32, cy - s * 0.1),
                (cx + s * 0.02, cy - s * 0.1),
            ],
            col,
            1.0,
        ),
        Glyph::Lock => {
            c.arc(
                cx,
                cy - s * 0.12,
                s * 0.22,
                std::f32::consts::PI,
                std::f32::consts::TAU,
                col,
                1.0,
                1.4,
            );
            c.line(
                cx - s * 0.22,
                cy - s * 0.12,
                cx - s * 0.22,
                cy,
                col,
                1.0,
                1.4,
            );
            c.line(
                cx + s * 0.22,
                cy - s * 0.12,
                cx + s * 0.22,
                cy,
                col,
                1.0,
                1.4,
            );
            c.rrect(
                R::new(cx - s * 0.34, cy - s * 0.02, s * 0.68, s * 0.5),
                1.5,
                col,
                1.0,
            );
        }
        // 1.19 editx
        Glyph::Note => {
            let r = R::new(cx - s * 0.36, cy - s * 0.48, s * 0.72, s * 0.96);
            c.rrect_stroke(r, 1.0, col, 1.0, 1.2);
            for k in 0..3 {
                let y = r.y + s * (0.26 + 0.22 * k as f32);
                c.line(r.x + s * 0.14, y, r.right() - s * 0.14, y, col, 1.0, 1.0);
            }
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
        Glyph::Arm => {
            c.ring(cx, cy, s * 0.42, col, 1.0, 1.2);
            c.circle(cx, cy, s * 0.24, col, 1.0);
        }
        Glyph::Speaker => {
            c.polygon(
                &[
                    (cx - s * 0.48, cy - s * 0.16),
                    (cx - s * 0.26, cy - s * 0.16),
                    (cx + s * 0.02, cy - s * 0.42),
                    (cx + s * 0.02, cy + s * 0.42),
                    (cx - s * 0.26, cy + s * 0.16),
                    (cx - s * 0.48, cy + s * 0.16),
                ],
                col,
                1.0,
            );
            c.arc(cx + s * 0.02, cy, s * 0.22, 0.75, 2.4, col, 1.0, 1.1);
            c.arc(cx + s * 0.02, cy, s * 0.42, 0.8, 2.35, col, 0.8, 1.1);
        }
        Glyph::Curve => {
            let pts = [
                (cx - s * 0.5, cy + s * 0.32),
                (cx - s * 0.14, cy - s * 0.3),
                (cx + s * 0.18, cy + s * 0.08),
                (cx + s * 0.5, cy + s * 0.08),
            ];
            c.polyline(&pts, col, 1.0, 1.2);
            for (x, y) in &pts[1..3] {
                c.circle(*x, *y, s * 0.1 + 0.7, col, 1.0);
            }
        }
    }
}

/// A small square toggle with a glyph, lit in `on_col`; `slash` crosses
/// it out (monitoring off) and `badge` puts a tiny letter in its corner.
#[allow(clippy::too_many_arguments)]
pub fn icon_toggle(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    g: Glyph,
    on: bool,
    on_col: Rgb,
    hover: bool,
    slash: bool,
    badge: &str,
) {
    let ink = if on {
        c.rrect(r, 3.0, on_col, 1.0);
        c.rect(
            R::new(r.x + 2.0, r.y + 1.0, r.w - 4.0, 1.0),
            Rgb::WHITE,
            0.22,
        );
        if on_col.luma() > 0.5 {
            Rgb(20, 18, 16)
        } else {
            Rgb::WHITE
        }
    } else {
        editor::button(c, r, pal, hover, false);
        if hover {
            pal.text
        } else {
            pal.label
        }
    };
    let s = r.h.min(r.w) * 0.66;
    let dx = if badge.is_empty() { 0.0 } else { -1.5 };
    glyph(c, g, r.cx() + dx, r.cy(), s, ink);
    if slash {
        c.line(
            r.x + 4.0,
            r.bottom() - 4.0,
            r.right() - 4.0,
            r.y + 4.0,
            ink,
            0.9,
            1.2,
        );
    }
    if !badge.is_empty() {
        c.text(
            Face::Sans,
            7.0,
            r.right() - 2.0,
            r.bottom() - 9.5,
            Align::Right,
            ink,
            0.9,
            badge,
        );
    }
}

/// A tooltip under `anchor` (above it when the bottom of `bounds` is
/// near), kept inside `bounds`.
pub fn tooltip(c: &mut Canvas, anchor: R, bounds: R, pal: &Palette, text: &str) {
    let size = 10.0;
    let tw = c.text_width(Face::Sans, size, text, 0.0) + 16.0;
    let th = 22.0;
    let mut x = (anchor.cx() - tw * 0.5).max(bounds.x + 4.0);
    x = x.min(bounds.right() - tw - 4.0);
    let mut y = anchor.bottom() + 5.0;
    if y + th > bounds.bottom() - 2.0 {
        y = anchor.y - th - 5.0;
    }
    let r = R::new(x.round(), y.round(), tw.round(), th);
    c.rrect(r.grow(1.5), 5.0, Rgb::BLACK, 0.3);
    on_top(r.grow(2.5));
    c.rrect(r, 4.0, pal.chassis_hi.mix(Rgb::BLACK, 0.25), 0.97);
    c.rrect_stroke(r, 4.0, pal.edge, 1.0, 1.0);
    c.text(
        Face::Sans,
        size,
        r.x + 8.0,
        r.y + 4.5,
        Align::Left,
        pal.text,
        1.0,
        text,
    );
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

    /// 1.17 hints: the owner's cut "Shift+D ..." line fits in whole parts.
    #[test]
    fn a_long_hint_keeps_whole_parts_and_the_key_list() {
        let w = |t: &str| t.chars().count() as f32 * 6.0;
        let h = "Click a hit on or off  ·  Ctrl+drag selects  ·  Alt+click accent  ·  B DRUMMER  ·  Shift+D notes  ·  ? all keys";
        assert_eq!(fit_hint(h, 2000.0, w), h);
        let f = fit_hint(h, 60.0 * 6.0, w);
        assert!(w(&f) <= 60.0 * 6.0, "{f}");
        assert_eq!(
            f,
            "Click a hit on or off  ·  Ctrl+drag selects  ·  ? all keys"
        );
        assert_eq!(fit_hint(h, 30.0, w), "? all keys");
        // A hint without the key list gets it when parts go.
        let f = fit_hint("One thing  ·  another thing  ·  a third", 30.0 * 6.0, w);
        assert_eq!(f, "One thing  ·  ? all keys");
        for room in (10..200).map(|n| n as f32 * 6.0) {
            let f = fit_hint(h, room, w);
            assert!(w(&f) <= room || f == "? all keys", "{room}: {f}");
        }
    }

    #[test]
    fn the_icon_has_its_size_first() {
        let v = icon_argb(32);
        assert_eq!(v.len(), 2 + 32 * 32);
        assert_eq!((v[0], v[1]), (32, 32));
    }
}

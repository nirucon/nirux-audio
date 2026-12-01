//! The loudness display: the readings at the left, the short-term history
//! in the middle, gain reduction bars at the right and the correlation
//! along the bottom. The glass, grid and captions are drawn once
//! (`background`); `draw` draws only the values, bars and the curve.
//! Two buttons on the glass: RESET (the integrated loudness, LRA and peak
//! hold) and AUTO GAIN (sets the limiter gain towards the target).
use crate::master::scope;
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};

pub const LOUDNESS: u32 = 0;

/// The history graph's range (LUFS).
const HIST_TOP: f32 = 0.0;
const HIST_BOTTOM: f32 = -42.0;
/// Gain reduction bars: dB at the bottom.
const GR_RANGE: f32 = 12.0;

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub fn readings_rect(r: R) -> R {
    R::new(r.x + 12.0, r.y + 10.0, 222.0, r.h - 20.0)
}

pub fn history_rect(r: R) -> R {
    R::new(r.x + 276.0, r.y + 24.0, 270.0, 150.0)
}

pub fn gr_rect(r: R) -> R {
    R::new(r.x + 566.0, r.y + 24.0, 120.0, 150.0)
}

pub fn corr_rect(r: R) -> R {
    R::new(r.x + 276.0, r.y + 202.0, 410.0, 10.0)
}

pub fn reset_button(r: R) -> R {
    R::new(r.x + 12.0, r.y + r.h - 30.0, 92.0, 20.0)
}

pub fn auto_button(r: R) -> R {
    R::new(r.x + 112.0, r.y + r.h - 30.0, 110.0, 20.0)
}

fn hy(p: &R, lufs: f32) -> f32 {
    let t = ((lufs - HIST_BOTTOM) / (HIST_TOP - HIST_BOTTOM)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

/// Changes whenever the picture must be drawn again: a new reading (ten
/// a second while audio runs) or a setting the display shows.
pub fn look(shared: &Shared) -> u64 {
    let f = slot(shared, scope::FRAME).to_bits() as u64;
    let t = shared.get(TARGET) as u64;
    let c = shared.get(COMPARE) as u64;
    let lim = shared.get(LIM_GAIN).to_bits() as u64;
    f ^ (t << 40) ^ (c << 44) ^ (lim << 8).rotate_left(17)
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text_spaced(Face::Sans, 7.5, x, y, align, pal.lcd_on, a, text, 0.6);
}

const ROWS: [&str; 6] = [
    "MOMENTARY",
    "SHORT-TERM",
    "RANGE (LRA)",
    "TRUE PEAK MAX",
    "TARGET",
    "DIFFERENCE",
];
const ROW_Y: f32 = 66.0;
const ROW_H: f32 = 17.0;

pub fn background(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 5.0, Rgb::BLACK, 0.35);
    c.rrect(rect.shrink(1.0), 4.5, pal.lcd_bg, 1.0);
    let ink = pal.lcd_on;
    let rd = readings_rect(rect);
    caption(c, rd.x, rd.y, Align::Left, pal, 0.75, "INTEGRATED LOUDNESS");
    c.text(
        Face::Mono,
        10.0,
        rd.x + 190.0,
        rd.y + 30.0,
        Align::Left,
        ink,
        0.7,
        "LUFS",
    );
    for (k, t) in ROWS.iter().enumerate() {
        let y = rect.y + ROW_Y + k as f32 * ROW_H;
        caption(c, rd.x, y + 2.0, Align::Left, pal, 0.7, t);
        c.line(
            rd.x,
            y + ROW_H - 2.0,
            rd.x + 222.0,
            y + ROW_H - 2.0,
            ink,
            0.08,
            1.0,
        );
    }
    for (b, t) in [
        (reset_button(rect), "RESET"),
        (auto_button(rect), "AUTO GAIN"),
    ] {
        c.rrect_stroke(b, 3.0, ink, 0.55, 1.0);
        c.text_spaced(
            Face::Sans,
            8.0,
            b.cx(),
            b.y + 5.0,
            Align::Center,
            ink,
            0.9,
            t,
            0.8,
        );
    }
    // History.
    let h = history_rect(rect);
    caption(
        c,
        h.x,
        rect.y + 10.0,
        Align::Left,
        pal,
        0.75,
        "SHORT-TERM, LAST 60 S",
    );
    c.rrect_stroke(h, 2.0, ink, 0.18, 1.0);
    let mut l = -6.0;
    while l > HIST_BOTTOM {
        let y = hy(&h, l);
        c.line(h.x, y, h.right(), y, ink, 0.09, 1.0);
        c.text(
            Face::Mono,
            7.5,
            h.x - 4.0,
            y - 5.0,
            Align::Right,
            ink,
            0.55,
            &format!("{l:.0}"),
        );
        l -= 6.0;
    }
    for k in 1..6 {
        let x = h.x + h.w * k as f32 / 6.0;
        c.line(x, h.y, x, h.bottom(), ink, 0.05, 1.0);
    }
    // Gain reduction bars.
    let g = gr_rect(rect);
    caption(
        c,
        g.x,
        rect.y + 10.0,
        Align::Left,
        pal,
        0.75,
        "REDUCTION DB",
    );
    for (k, t) in ["GLUE", "LIM", "LOW", "MID", "HIGH"].iter().enumerate() {
        let b = gr_bar(&g, k);
        c.rect(b, ink, 0.07);
        c.text(
            Face::Mono,
            7.0,
            b.cx(),
            g.bottom() + 4.0,
            Align::Center,
            ink,
            0.6,
            t,
        );
    }
    for db in [3.0f32, 6.0, 9.0] {
        let y = g.y + g.h * db / GR_RANGE;
        c.line(g.x, y, g.right(), y, ink, 0.12, 1.0);
    }
    for db in [0.0f32, 6.0, 12.0] {
        let y = (g.y + g.h * db / GR_RANGE - 5.0).clamp(g.y - 2.0, g.bottom() - 9.0);
        c.text(
            Face::Mono,
            7.0,
            g.right() + 4.0,
            y,
            Align::Left,
            ink,
            0.5,
            &format!("{db:.0}"),
        );
    }
    // Correlation.
    let k = corr_rect(rect);
    caption(c, k.x, k.y - 14.0, Align::Left, pal, 0.75, "CORRELATION");
    c.rect(k, ink, 0.07);
    for (v, t) in [(-1.0f32, "-1"), (0.0, "0"), (1.0, "+1")] {
        let x = k.x + k.w * (v + 1.0) * 0.5;
        c.line(x, k.y - 2.0, x, k.bottom() + 2.0, ink, 0.35, 1.0);
        let al = if v < 0.0 {
            Align::Left
        } else if v > 0.0 {
            Align::Right
        } else {
            Align::Center
        };
        c.text(Face::Mono, 7.0, x, k.bottom() + 3.0, al, ink, 0.55, t);
    }
}

fn gr_bar(g: &R, k: usize) -> R {
    // Glue and limiter, a gap, then the three bands.
    let w = 16.0;
    let x = g.x + [0.0, 22.0, 52.0, 74.0, 96.0][k];
    R::new(x, g.y, w, g.h)
}

fn fmt_lufs(v: f32) -> String {
    if v <= -120.0 {
        "--.-".to_string()
    } else {
        format!("{v:.1}")
    }
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let ink = pal.lcd_on;
    let bright = ink.mix(Rgb::WHITE, 0.2);
    let rd = readings_rect(rect);
    let integrated = slot(shared, scope::INTEGRATED);
    let short = slot(shared, scope::SHORT);
    let target_i = (shared.get(TARGET).round() as usize).min(TARGET_LUFS.len() - 1);
    let target = TARGET_LUFS[target_i];
    c.text(
        Face::Sans,
        30.0,
        rd.x + 182.0,
        rd.y + 14.0,
        Align::Right,
        bright,
        1.0,
        &fmt_lufs(integrated),
    );
    // The difference to the target: integrated once there is some,
    // short-term before.
    let basis = if integrated > -120.0 {
        integrated
    } else {
        short
    };
    let diff = if basis > -120.0 {
        format!("{:+.1} LU", basis - target)
    } else {
        "--".to_string()
    };
    let tp = slot(shared, scope::TP_MAX);
    let ceiling = shared.get(LIM_CEILING);
    let values = [
        format!("{} LUFS", fmt_lufs(slot(shared, scope::MOMENTARY))),
        format!("{} LUFS", fmt_lufs(short)),
        format!("{:.1} LU", slot(shared, scope::LRA)),
        if tp <= -120.0 {
            "-- DBTP".to_string()
        } else {
            format!("{tp:.1} DBTP")
        },
        format!("{target:.0} {}", TARGET_NAMES[target_i]),
        diff,
    ];
    for (k, v) in values.iter().enumerate() {
        let y = rect.y + ROW_Y + k as f32 * ROW_H;
        let warn = k == 3 && tp > ceiling + 0.05;
        let col = if warn { pal.warn } else { bright };
        c.text(Face::Mono, 9.5, rd.x + 222.0, y, Align::Right, col, 1.0, v);
    }
    // Compare state over the history graph.
    let h = history_rect(rect);
    let cmp = shared.get(COMPARE).round() as usize;
    if cmp > 0 {
        let t = if cmp == 1 {
            format!("MATCHED {:+.1} DB", slot(shared, scope::MATCH_DB))
        } else {
            "BYPASS (DRY)".to_string()
        };
        c.text(
            Face::Mono,
            8.5,
            h.right() - 4.0,
            h.y + 4.0,
            Align::Right,
            pal.warn,
            1.0,
            &t,
        );
    }
    // Target line and the history.
    let ty = hy(&h, target);
    c.line(h.x, ty, h.right(), ty, ink, 0.45, 1.0);
    let pos = slot(shared, scope::HIST_POS) as usize;
    let n = scope::HIST_LEN;
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(n);
    let filled = pos.min(n);
    for k in 0..filled {
        // Oldest first, ending at the right edge.
        let i = (pos + n - filled + k) % n;
        let v = slot(shared, scope::HIST + i);
        let x = h.right() - h.w * (filled - 1 - k) as f32 / (n - 1) as f32;
        let y = if v > -120.0 { hy(&h, v) } else { h.bottom() };
        pts.push((x, y));
    }
    if pts.len() >= 2 {
        c.polyline(&pts, bright, 1.0, 1.5);
    }
    // Gain reduction.
    let g = gr_rect(rect);
    let grs = [
        slot(shared, scope::GR_GLUE),
        slot(shared, scope::GR_LIM),
        slot(shared, scope::GR_MB),
        slot(shared, scope::GR_MB + 1),
        slot(shared, scope::GR_MB + 2),
    ];
    for (k, gr) in grs.iter().enumerate() {
        let gr = gr.clamp(0.0, GR_RANGE);
        if gr > 0.05 {
            let b = gr_bar(&g, k);
            c.rect(R::new(b.x, b.y, b.w, b.h * gr / GR_RANGE), bright, 0.85);
        }
    }
    // Correlation: a bar from the centre.
    let k = corr_rect(rect);
    let v = slot(shared, scope::CORR).clamp(-1.0, 1.0);
    let cx = k.x + k.w * 0.5;
    let x = k.x + k.w * (v + 1.0) * 0.5;
    let col = if v < 0.0 { pal.warn } else { bright };
    c.rect(
        R::new(cx.min(x), k.y + 1.0, (x - cx).abs().max(2.0), k.h - 2.0),
        col,
        0.9,
    );
    c.text(
        Face::Mono,
        8.0,
        k.right(),
        k.y - 14.0,
        Align::Right,
        ink,
        0.9,
        &format!("{v:+.2}"),
    );
}

/// Clicks on the two buttons.
pub fn mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    // The kit passes x and y relative to the display, so test the buttons in
    // display coordinates too.
    let rect = R::new(0.0, 0.0, rect.w, rect.h);
    if reset_button(rect).contains(x, y) {
        if let Some(s) = shared.scope.get(scope::RESET) {
            s.set(s.get() + 1.0);
        }
        return true;
    }
    if auto_button(rect).contains(x, y) {
        let integrated = slot(shared, scope::INTEGRATED);
        let short = slot(shared, scope::SHORT);
        let basis = if integrated > -120.0 {
            integrated
        } else {
            short
        };
        if basis <= -60.0 {
            return true;
        }
        let t = (shared.get(TARGET).round() as usize).min(TARGET_LUFS.len() - 1);
        let gain = auto_gain(shared.get(LIM_GAIN), basis, TARGET_LUFS[t]);
        if shared.get(LIM_ON) < 0.5 {
            shared.edit(LIM_ON, 1.0, Gesture::Single);
        }
        shared.edit(LIM_GAIN, gain, Gesture::Single);
        // Measure afresh at the new gain.
        if let Some(s) = shared.scope.get(scope::RESET) {
            s.set(s.get() + 1.0);
        }
        return true;
    }
    false
}

/// The gain AUTO GAIN would set, for tests: limiter gain plus the
/// distance from the measured loudness to the target.
pub fn auto_gain(current: f32, measured: f32, target: f32) -> f32 {
    (current + target - measured).clamp(0.0, 24.0)
}

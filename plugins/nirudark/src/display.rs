//! The displays: the signal chain (with the Mutate button), the output
//! spectrum under the Darkness veil, and one screen per slot that chooses
//! its module, names its four controls and pictures what they do.
use crate::engine::*;
use crate::modules::metal;
use crate::modules::reverse::Reverse;
use crate::modules::rust::Rust;
use crate::modules::tremor::Tremor;
use crate::modules::voice;
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};

pub const CHAIN: u32 = 0;
/// Slot displays are 1..=4.
pub const SLOT0: u32 = 1;
pub const SPECTRUM: u32 = 5;

pub const CHAIN_RECT: R = R::new(16.0, 62.0, 888.0, 120.0);
pub const SPEC_RECT: R = R::new(16.0, 190.0, 888.0, 168.0);
pub const SLOT_Y: f32 = 370.0;
pub const SLOT_W: f32 = 266.0;
pub const SLOT_H: f32 = 258.0;
pub const KNOB_Y: f32 = 562.0;

pub fn slot_x(k: usize) -> f32 {
    16.0 + k as f32 * (SLOT_W + 8.0)
}
pub fn slot_rect(k: usize) -> R {
    R::new(slot_x(k) + 6.0, SLOT_Y + 6.0, SLOT_W - 12.0, 150.0)
}
pub fn knob_x(k: usize, j: usize) -> f32 {
    slot_x(k) + 6.0 + (SLOT_W - 12.0) / 5.0 * (j as f32 + 0.5)
}

pub const NUMERALS: [&str; 4] = ["I", "II", "III", "IV"];

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(17)
}

fn scope(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|s| s.get()).unwrap_or(0.0)
}

fn module_of(shared: &Shared, k: usize) -> usize {
    (shared.get(slot_param(k, S_MODULE)).round().max(0.0) as usize).min(MODULE_COUNT - 1)
}

fn pick_open(shared: &Shared) -> usize {
    scope(shared, UI_PICK).round().max(0.0) as usize
}

/// Changes only when the picture of display `id` changes.
pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let q = |v: f32, step: f32| (v / step).round() as i64 as u64;
    match id {
        CHAIN => {
            for k in 0..SLOTS {
                h = mix(h, module_of(shared, k) as u64);
                h = mix(h, q(scope(shared, SCOPE_LEVEL + k), 0.025));
                h = mix(h, q(shared.get(slot_param(k, S_MIX)), 1.0));
            }
            h = mix(h, q(scope(shared, SCOPE_IN), 0.025));
            h = mix(h, q(scope(shared, SCOPE_OUT), 0.025));
            h = mix(h, q(shared.get(DARKNESS), 1.0));
            h = mix(h, q(shared.get(MIX), 1.0));
            h = mix(h, pick_open(shared) as u64);
            h = mix(h, q(scope(shared, UI_SEED), 1.0));
        }
        SPECTRUM => {
            for b in 0..SPEC_BANDS {
                h = mix(h, q(scope(shared, SCOPE_SPEC + b), 0.02));
            }
            h = mix(h, q(shared.get(DARKNESS), 0.5));
        }
        _ => {
            let k = (id - SLOT0) as usize;
            for j in 0..PER_SLOT {
                h = mix(h, q(shared.get(slot_param(k, j)), 0.25));
            }
            h = mix(h, (pick_open(shared) == k + 1) as u64);
            h = mix(h, q(shared.get(DARKNESS), 2.0));
            h = mix(h, q(shared.get(SYNC), 1.0));
        }
    }
    h
}

fn faint(pal: &Palette) -> Rgb {
    pal.lcd_bg.mix(pal.lcd_on, 0.45)
}

fn glass(c: &mut Canvas, rect: R, pal: &Palette) -> R {
    c.rrect(rect, 4.0, pal.inset, 1.0);
    let g = rect.shrink(3.0);
    c.rrect(g, 3.0, pal.lcd_bg, 1.0);
    g
}

// ---------------------------------------------------------------------------
// The chain.

struct ChainLayout {
    input: R,
    boxes: [R; SLOTS],
    output: R,
    mutate: R,
}

fn chain_layout(rect: R) -> ChainLayout {
    let g = rect.shrink(3.0);
    let y = g.y + 30.0;
    let h = 72.0;
    let x0 = g.x + 10.0;
    let bw = 148.0;
    let gap = 18.0;
    let input = R::new(x0, y, 36.0, h);
    let bx = |k: usize| x0 + 36.0 + gap + k as f32 * (bw + gap);
    let boxes = [0, 1, 2, 3].map(|k| R::new(bx(k), y, bw, h));
    let output = R::new(bx(SLOTS) - 0.0, y, 36.0, h);
    let mx = output.right() + 16.0;
    let mutate = R::new(mx, y, g.right() - 10.0 - mx, h);
    ChainLayout {
        input,
        boxes,
        output,
        mutate,
    }
}

fn arrow(c: &mut Canvas, x0: f32, x1: f32, y: f32, col: Rgb) {
    c.line(x0 + 2.0, y, x1 - 3.0, y, col, 1.0, 1.4);
    c.line(x1 - 7.0, y - 4.0, x1 - 2.0, y, col, 1.0, 1.4);
    c.line(x1 - 7.0, y + 4.0, x1 - 2.0, y, col, 1.0, 1.4);
}

fn dice(c: &mut Canvas, r: R, col: Rgb, a: f32) {
    let s = r.w.min(r.h);
    let b = R::new(r.cx() - s * 0.5, r.cy() - s * 0.5, s, s);
    c.rrect_stroke(b, s * 0.2, col, a, 1.3);
    let d = s * 0.25;
    for (dx, dy) in [(-d, -d), (d, d), (0.0, 0.0), (d, -d), (-d, d)] {
        c.circle(b.cx() + dx, b.cy() + dy, s * 0.08, col, a);
    }
}

fn chain_background(c: &mut Canvas, rect: R, pal: &Palette) {
    let g = glass(c, rect, pal);
    let lay = chain_layout(rect);
    let faint = faint(pal);
    c.retro(g.x + 10.0, g.y + 9.0, 1.0, faint, None, "SIGNAL CHAIN");
    let cy = lay.input.cy();
    arrow(
        c,
        lay.input.right(),
        lay.boxes[0].x,
        cy,
        pal.lcd_dim.mix(faint, 0.5),
    );
    for k in 0..SLOTS - 1 {
        arrow(
            c,
            lay.boxes[k].right(),
            lay.boxes[k + 1].x,
            cy,
            pal.lcd_dim.mix(faint, 0.5),
        );
    }
    arrow(
        c,
        lay.boxes[SLOTS - 1].right(),
        lay.output.x,
        cy,
        pal.lcd_dim.mix(faint, 0.5),
    );
    for (r, t) in [(lay.input, "IN"), (lay.output, "OUT")] {
        c.rrect_stroke(r, 3.0, pal.lcd_dim.mix(faint, 0.4), 1.0, 1.0);
        c.text(
            Face::Mono,
            8.0,
            r.cx(),
            r.y + 6.0,
            Align::Center,
            faint,
            1.0,
            t,
        );
    }
    // The Mutate button.
    let m = lay.mutate;
    c.rrect(m, 5.0, pal.accent, 0.12);
    c.rrect_stroke(m, 5.0, pal.accent, 0.8, 1.2);
    dice(
        c,
        R::new(m.cx() - 13.0, m.y + 9.0, 26.0, 26.0),
        pal.lcd_on,
        0.95,
    );
    c.retro(m.cx() - 24.0, m.y + 42.0, 1.0, pal.lcd_on, None, "MUTATE");
    c.text(
        Face::Mono,
        6.5,
        m.cx(),
        m.y + 56.0,
        Align::Center,
        faint,
        1.0,
        "SHIFT: KNOBS ONLY",
    );
}

fn level_bar(c: &mut Canvas, r: R, v: f32, col: Rgb, back: Rgb) {
    c.rect(r, back, 1.0);
    let w = r.w * v.clamp(0.0, 1.0);
    if w > 0.5 {
        c.rect(R::new(r.x, r.y, w, r.h), col, 0.9);
    }
}

fn chain_draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let lay = chain_layout(rect);
    let g = rect.shrink(3.0);
    let on = pal.lcd_on;
    let faint = faint(pal);
    let open = pick_open(shared);
    let dark = shared.get(DARKNESS);
    let gm = shared.get(MIX);
    c.text(
        Face::Mono,
        8.0,
        g.right() - 10.0,
        g.y + 8.0,
        Align::Right,
        faint,
        1.0,
        &format!("DARKNESS {dark:.0}%   MIX {gm:.0}%"),
    );
    let seed = scope(shared, UI_SEED) as u32;
    if seed > 0 {
        c.text(
            Face::Mono,
            8.0,
            lay.mutate.cx(),
            g.y + 8.0,
            Align::Center,
            pal.accent,
            1.0,
            &format!("MUTATION {seed}"),
        );
    }
    for (r, v) in [
        (lay.input, scope(shared, SCOPE_IN)),
        (lay.output, scope(shared, SCOPE_OUT)),
    ] {
        let bar = R::new(r.x + 8.0, r.y + 22.0, r.w - 16.0, r.h - 30.0);
        c.rect(bar, pal.lcd_dim, 1.0);
        let h = bar.h * v;
        if h > 0.5 {
            c.rect(R::new(bar.x, bar.bottom() - h, bar.w, h), on, 0.85);
        }
    }
    for (k, b) in lay.boxes.iter().enumerate() {
        let m = module_of(shared, k);
        let lv = scope(shared, SCOPE_LEVEL + k);
        let active = m != OFF;
        let sel = open == k + 1;
        if active {
            c.rrect(*b, 4.0, on, 0.04 + 0.22 * lv * lv);
        }
        c.rrect_stroke(
            *b,
            4.0,
            if sel {
                pal.accent
            } else if active {
                on
            } else {
                pal.lcd_dim.mix(faint, 0.4)
            },
            if active || sel { 0.9 } else { 1.0 },
            if sel { 2.0 } else { 1.2 },
        );
        c.text(
            Face::Mono,
            8.0,
            b.x + 7.0,
            b.y + 6.0,
            Align::Left,
            faint,
            1.0,
            NUMERALS[k],
        );
        let mixv = shared.get(slot_param(k, S_MIX));
        if active {
            c.text(
                Face::Mono,
                7.5,
                b.right() - 7.0,
                b.y + 6.0,
                Align::Right,
                faint,
                1.0,
                &format!("{mixv:.0}%"),
            );
        }
        let name = MODULES[m].to_uppercase();
        c.text_spaced(
            Face::Sans,
            12.0,
            b.cx(),
            b.y + 24.0,
            Align::Center,
            if active { on } else { faint },
            1.0,
            &name,
            1.0,
        );
        let bar = R::new(b.x + 10.0, b.bottom() - 14.0, b.w - 20.0, 4.0);
        level_bar(c, bar, if active { lv } else { 0.0 }, on, pal.lcd_dim);
    }
}

// ---------------------------------------------------------------------------
// The spectrum.

fn spec_plot(rect: R) -> R {
    let g = rect.shrink(3.0);
    R::new(g.x + 12.0, g.y + 22.0, g.w - 24.0, g.h - 40.0)
}

fn freq_x(plot: R, f: f32) -> f32 {
    let t = (f / 30.0).ln() / (18000.0f32 / 30.0).ln();
    plot.x + plot.w * t.clamp(0.0, 1.0)
}

fn spec_background(c: &mut Canvas, rect: R, pal: &Palette) {
    let g = glass(c, rect, pal);
    let plot = spec_plot(rect);
    let faint = faint(pal);
    c.retro(g.x + 10.0, g.y + 8.0, 1.0, faint, None, "OUTPUT SPECTRUM");
    for k in 1..4 {
        let y = plot.y + plot.h * k as f32 / 4.0;
        c.line(plot.x, y, plot.right(), y, pal.lcd_dim, 0.7, 1.0);
    }
    for (f, t) in [
        (50.0, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1K"),
        (2000.0, "2K"),
        (5000.0, "5K"),
        (10000.0, "10K"),
    ] {
        let x = freq_x(plot, f);
        c.line(x, plot.y, x, plot.bottom(), pal.lcd_dim, 0.7, 1.0);
        c.text(
            Face::Mono,
            7.0,
            x,
            plot.bottom() + 4.0,
            Align::Center,
            faint,
            1.0,
            t,
        );
    }
}

fn spec_draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let plot = spec_plot(rect);
    let g = rect.shrink(3.0);
    let on = pal.lcd_on;
    let dark = shared.get(DARKNESS) * 0.01;
    // The Darkness veil over the highs it takes away.
    if dark > 0.0 {
        let cut = 20000.0 * (1800.0f32 / 20000.0).powf(dark);
        let x = freq_x(plot, cut.min(18000.0));
        c.rect(
            R::new(x, plot.y, plot.right() - x, plot.h),
            Rgb::BLACK,
            0.18 + 0.3 * dark,
        );
        c.line(x, plot.y, x, plot.bottom(), pal.warn, 0.6, 1.0);
        c.text(
            Face::Mono,
            7.0,
            g.right() - 10.0,
            g.y + 8.0,
            Align::Right,
            pal.warn.mix(on, 0.3),
            1.0,
            &format!("VEIL {:.1}K", cut / 1000.0),
        );
    }
    let n = SPEC_BANDS;
    let mut pts = Vec::with_capacity(n + 2);
    pts.push((plot.x, plot.bottom()));
    for b in 0..n {
        let v = scope(shared, SCOPE_SPEC + b);
        let x = plot.x + plot.w * (b as f32 + 0.5) / n as f32;
        pts.push((x, plot.bottom() - plot.h * v));
    }
    pts.push((plot.right(), plot.bottom()));
    c.polygon(&pts, on, 0.22);
    c.polyline(&pts[1..n + 1], on, 0.95, 1.6);
}

// ---------------------------------------------------------------------------
// The slot screens.

struct SlotLayout {
    prev: R,
    next: R,
    name: R,
    dice: R,
    picture: R,
}

fn slot_layout(rect: R) -> SlotLayout {
    let g = rect.shrink(3.0);
    SlotLayout {
        prev: R::new(g.x + 3.0, g.y + 3.0, 22.0, 20.0),
        next: R::new(g.right() - 50.0, g.y + 3.0, 22.0, 20.0),
        name: R::new(g.x + 27.0, g.y + 3.0, g.w - 79.0, 20.0),
        dice: R::new(g.right() - 26.0, g.y + 3.0, 22.0, 20.0),
        picture: R::new(g.x + 8.0, g.y + 54.0, g.w - 16.0, 58.0),
    }
}

/// The module picker over a slot screen: entry `i` is module `i`.
fn picker_entry(rect: R, i: usize) -> R {
    let g = rect.shrink(3.0);
    let col = (i % 2) as f32;
    let row = (i / 2) as f32;
    let w = (g.w - 14.0) / 2.0;
    R::new(
        g.x + 5.0 + col * (w + 4.0),
        g.y + 22.0 + row * 20.0,
        w,
        18.0,
    )
}

fn slot_background(c: &mut Canvas, rect: R, pal: &Palette) {
    glass(c, rect, pal);
}

fn slot_draw(k: usize, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let g = rect.shrink(3.0);
    let on = pal.lcd_on;
    let faint = faint(pal);
    let m = module_of(shared, k);
    if pick_open(shared) == k + 1 {
        c.text(
            Face::Mono,
            8.0,
            g.x + 8.0,
            g.y + 6.0,
            Align::Left,
            pal.accent,
            1.0,
            &format!("SLOT {}: CHOOSE A MODULE", NUMERALS[k]),
        );
        for (i, name) in MODULES.iter().enumerate() {
            let r = picker_entry(rect, i);
            let cur = i == m;
            c.rrect(
                r,
                3.0,
                if cur { on } else { pal.lcd_dim },
                if cur { 0.9 } else { 0.6 },
            );
            c.text(
                Face::Sans,
                10.0,
                r.x + 8.0,
                r.y + 3.0,
                Align::Left,
                if cur { pal.lcd_bg } else { on },
                1.0,
                &name.to_uppercase(),
            );
        }
        return;
    }
    let lay = slot_layout(rect);
    // Header: < NAME > and the dice.
    for (r, t) in [(lay.prev, "<"), (lay.next, ">")] {
        c.rrect(r, 3.0, pal.lcd_dim, 0.7);
        c.retro(r.cx() - 4.0, r.cy() - 3.5, 1.0, on, None, t);
    }
    c.rrect(lay.dice, 3.0, pal.lcd_dim, 0.7);
    dice(c, lay.dice.shrink(4.0), on, 0.9);
    c.rrect(lay.name, 3.0, pal.lcd_dim, 0.35);
    c.text(
        Face::Mono,
        7.5,
        lay.name.x + 5.0,
        lay.name.y + 5.5,
        Align::Left,
        faint,
        1.0,
        NUMERALS[k],
    );
    let name = MODULES[m].to_uppercase();
    let px = if name.chars().count() > 11 { 1.0 } else { 1.25 };
    let w = 8.0 * px * name.chars().count() as f32;
    c.retro(
        lay.name.cx() - w * 0.5 + 6.0,
        lay.name.cy() - 3.5 * px,
        px,
        if m == OFF { faint } else { on },
        None,
        &name,
    );
    let blurb = module_blurb(m);
    for (i, line) in blurb.iter().enumerate() {
        c.text(
            Face::Sans,
            9.5,
            g.x + 8.0,
            g.y + 26.0 + i as f32 * 12.0,
            Align::Left,
            faint.mix(on, 0.35),
            1.0,
            line,
        );
    }
    let v: [f32; 4] = [0, 1, 2, 3].map(|j| shared.get(slot_param(k, S_A + j)) * 0.01);
    let dark = shared.get(DARKNESS) * 0.01;
    picture(c, lay.picture, m, v, dark, k, pal);
    // The names and meanings of the knobs under this screen.
    let names = knob_names(m);
    let mixv = shared.get(slot_param(k, S_MIX));
    for j in 0..5 {
        let x = knob_x(k, j);
        let (label, value) = if j < 4 {
            (
                names[j],
                knob_text_synced(m, j, v[j], shared.get(SYNC) >= 0.5),
            )
        } else {
            ("MIX", format!("{mixv:.0}%"))
        };
        let used = m != OFF || j == 4;
        c.text_spaced(
            Face::Sans,
            8.0,
            x,
            g.bottom() - 26.0,
            Align::Center,
            if used { on } else { faint },
            1.0,
            label,
            0.6,
        );
        c.text(
            Face::Mono,
            7.5,
            x,
            g.bottom() - 13.0,
            Align::Center,
            faint.mix(on, 0.4),
            1.0,
            &value,
        );
    }
}

/// A small picture of what the module does with these settings.
fn picture(c: &mut Canvas, r: R, m: usize, v: [f32; 4], dark: f32, k: usize, pal: &Palette) {
    let on = pal.lcd_on;
    let dim = pal.lcd_dim;
    let faint = faint(pal);
    c.rect(r, dim, 0.25);
    let mid = r.cy();
    let step = |n: usize| (0..=n).map(move |i| i as f32 / n as f32);
    match m {
        GRAIN => {
            // Grains as dashes: length is size, height is pitch scatter.
            let mut seed = 0x1234_5678u32.wrapping_add(k as u32 * 77);
            let mut rnd = || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed >> 8) as f32 / 16_777_216.0
            };
            let count = (grain_overlap(v[1]) * 3.0) as usize + 4;
            let len = 4.0 + 30.0 * (grain_size_ms(v[0]) / 600.0).sqrt();
            let frozen = v[3] >= 0.999;
            let col = if frozen { on.mix(Rgb::WHITE, 0.4) } else { on };
            for _ in 0..count {
                let x = r.x + 4.0 + rnd() * (r.w - len - 8.0);
                let oct = if rnd() < v[2] * 0.55 {
                    (rnd() - 0.6) * 2.0
                } else {
                    0.0
                };
                let y = mid + (oct + (rnd() - 0.5) * 0.25 * v[2]) * r.h * 0.4;
                c.line(x, y, x + len, y, col, 0.35 + 0.6 * rnd(), 2.0);
            }
            if frozen {
                c.text(
                    Face::Mono,
                    8.0,
                    r.right() - 4.0,
                    r.y + 3.0,
                    Align::Right,
                    pal.warn,
                    1.0,
                    "FROZEN",
                );
            }
        }
        SMEAR | CATACOMB => {
            // A hit and its decay on a dB scale, with the blur at the start.
            let (t60, attack, name) = if m == SMEAR {
                (
                    smear_fog_s(v[1]) * (1.0 + 0.5 * dark),
                    smear_blur_ms(v[0]) * 0.004,
                    String::new(),
                )
            } else {
                (
                    catacomb_decay_s(v[1]) * (1.0 + 0.4 * dark),
                    catacomb_predelay_ms(v[3]) * 0.001 + 0.01,
                    catacomb_space(v[0], v[2]).to_string(),
                )
            };
            let span = (t60 * 1.2).max(1.0);
            let pts: Vec<(f32, f32)> = step(60)
                .map(|t| {
                    let time = t * span;
                    let rise = (time / attack.max(0.005)).min(1.0);
                    let db = -60.0 * (time - attack).max(0.0) / t60;
                    let lvl = rise * (1.0 + db / 60.0).max(0.0);
                    (
                        r.x + 4.0 + t * (r.w - 8.0),
                        r.bottom() - 4.0 - lvl * (r.h - 10.0),
                    )
                })
                .collect();
            let mut fill = pts.clone();
            fill.push((r.right() - 4.0, r.bottom() - 4.0));
            fill.push((r.x + 4.0, r.bottom() - 4.0));
            c.polygon(&fill, on, 0.18);
            c.polyline(&pts, on, 0.95, 1.4);
            let label = if name.is_empty() {
                format!("{span:.1} S")
            } else {
                format!("{name}  {span:.1} S")
            };
            c.text(
                Face::Mono,
                7.5,
                r.right() - 4.0,
                r.y + 3.0,
                Align::Right,
                faint.mix(on, 0.5),
                1.0,
                &label,
            );
        }
        ABYSS => {
            let semis = abyss_semitones(v[0]);
            let y_of = |s: f32| mid - s / 24.0 * (r.h * 0.42);
            c.line(r.x + 4.0, mid, r.right() - 4.0, mid, faint, 0.6, 1.0);
            c.line(
                r.x + 4.0,
                y_of(semis),
                r.right() - 4.0,
                y_of(semis),
                on,
                1.0,
                2.2,
            );
            if v[2] > 0.0 {
                let y2 = y_of(semis - 12.0).min(r.bottom() - 2.0);
                c.line(
                    r.x + 4.0,
                    y2,
                    r.right() - 4.0,
                    y2,
                    on,
                    0.25 + 0.7 * v[2],
                    2.2,
                );
            }
            c.text(
                Face::Mono,
                7.5,
                r.x + 6.0,
                r.y + 3.0,
                Align::Left,
                faint.mix(on, 0.5),
                1.0,
                &format!("FORMANTS {}", if v[1] > 0.5 { "KEPT" } else { "MOVED" }),
            );
        }
        METAL => {
            // Partials on a log frequency axis (30 Hz .. 12 kHz).
            let root = metal_root_hz(v[0]);
            let fx = |f: f32| r.x + 4.0 + (r.w - 8.0) * ((f / 30.0).ln() / 400f32.ln());
            for i in 0..metal::MODES {
                let (ratio, amp) = metal::partial(v[2], i);
                let f = root * ratio;
                if f > 12000.0 {
                    continue;
                }
                let x = fx(f);
                let tilt = ratio.max(0.5).powf(-(1.0 - v[3]) * 0.9);
                let h = (r.h - 8.0) * (amp * tilt).min(1.0);
                c.line(x, r.bottom() - 3.0, x, r.bottom() - 3.0 - h, on, 0.9, 2.0);
            }
        }
        RUST => {
            // The transfer curve: fuzz, bias and the bit steps.
            let g = niruaudio::dsp::db_to_gain(rust_fuzz_db(v[0]));
            let bias = 0.45 * v[1];
            let step_q = rust_bits(v[2]).map(Rust::step_for);
            let tb = crate::util::tanh_fast(bias);
            let fm = (v[0] * 12.0).min(1.0);
            let comp = 1.0 / g.sqrt();
            let pts: Vec<(f32, f32)> = step(80)
                .map(|t| {
                    let x = t * 2.0 - 1.0;
                    let f = (crate::util::tanh_fast(x * g + bias) - tb) * comp;
                    let mut y = x + (f - x) * fm.max(v[1] * 0.8);
                    if let Some(s) = step_q {
                        y = (y / s).round() * s;
                    }
                    (
                        r.cx() + x * r.w * 0.4,
                        mid - y.clamp(-1.0, 1.0) * r.h * 0.45,
                    )
                })
                .collect();
            c.line(r.cx(), r.y + 2.0, r.cx(), r.bottom() - 2.0, faint, 0.5, 1.0);
            c.line(
                r.cx() - r.w * 0.4,
                mid,
                r.cx() + r.w * 0.4,
                mid,
                faint,
                0.5,
                1.0,
            );
            c.polyline(&pts, on, 1.0, 1.6);
        }
        VOICE => {
            // The formant response of the vowel (before the LFO moves it).
            let vow = v[0] * 4.0;
            let scale = 1.0 - 0.22 * v[3] - 0.1 * dark;
            let fx = |f: f32| r.x + 4.0 + (r.w - 8.0) * ((f / 100.0).ln() / 40f32.ln());
            let pts: Vec<(f32, f32)> = step(90)
                .map(|t| {
                    let f = 100.0 * 40f32.powf(t);
                    let mut mag = 0.0;
                    for k in 0..4 {
                        let (fc, bw, gdb) = voice::formant(vow, k);
                        let fc = fc * scale;
                        let q = fc / bw * 0.5 * (1.0 + 1.5 * v[3]);
                        let d = q * (f / fc - fc / f);
                        mag += niruaudio::dsp::db_to_gain(gdb) / (1.0 + d * d).sqrt();
                    }
                    let db = 20.0 * mag.max(1e-4).log10();
                    let y = ((db + 36.0) / 40.0).clamp(0.0, 1.0);
                    (fx(f), r.bottom() - 3.0 - y * (r.h - 8.0))
                })
                .collect();
            c.polyline(&pts, on, 1.0, 1.6);
            c.text(
                Face::Mono,
                8.0,
                r.x + 6.0,
                r.y + 3.0,
                Align::Left,
                faint.mix(on, 0.5),
                1.0,
                VOWELS[((v[0] * 4.0).round() as usize).min(4)],
            );
        }
        REVERSE => {
            // Two reversed chunks: the swell shape and the fading repeats.
            let fb = reverse_feedback(v[1]);
            let pts: Vec<(f32, f32)> = step(120)
                .map(|t| {
                    let cyc = t * 3.0;
                    let p = cyc.fract();
                    let rep = fb.powf(cyc.floor());
                    let w = Reverse::window(p, v[2]).min(1.9) / 1.9 * rep;
                    (
                        r.x + 4.0 + t * (r.w - 8.0),
                        r.bottom() - 3.0 - w * (r.h - 8.0),
                    )
                })
                .collect();
            c.polyline(&pts, on, 1.0, 1.5);
        }
        STATIC => {
            let mut seed = 0x7654_3210u32;
            let mut rnd = || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed >> 8) as f32 / 16_777_216.0 - 0.5
            };
            for (i, amt) in [v[0], v[1], v[2]].iter().enumerate() {
                let y0 = r.y + r.h * (i as f32 + 0.5) / 3.0;
                let pts: Vec<(f32, f32)> = step(70)
                    .map(|t| {
                        let a = match i {
                            0 => rnd() * 0.6,
                            1 => {
                                let x = rnd();
                                if x.abs() > 0.42 {
                                    x * 2.0
                                } else {
                                    x * 0.1
                                }
                            }
                            _ => (t * 40.0).sin() * 0.4 + rnd() * 0.2,
                        };
                        (r.x + 40.0 + t * (r.w - 46.0), y0 + a * amt * r.h * 0.3)
                    })
                    .collect();
                c.polyline(&pts, on, 0.3 + 0.7 * amt, 1.2);
                c.text(
                    Face::Mono,
                    6.5,
                    r.x + 4.0,
                    y0 - 4.5,
                    Align::Left,
                    faint,
                    1.0,
                    ["WIND", "DUST", "RADIO"][i],
                );
            }
        }
        TREMOR => {
            let pts: Vec<(f32, f32)> = step(120)
                .map(|t| {
                    let g = Tremor::throb((t * 4.0).fract(), v[1]);
                    (
                        r.x + 4.0 + t * (r.w - 8.0),
                        r.bottom() - 4.0 - g * (r.h * 0.6),
                    )
                })
                .collect();
            c.polyline(&pts, on, 1.0, 1.6);
            if v[2] > 0.0 {
                let sub: Vec<(f32, f32)> = step(120)
                    .map(|t| {
                        let s = (t * std::f32::consts::TAU * 6.0).sin();
                        (r.x + 4.0 + t * (r.w - 8.0), r.y + 12.0 + s * 6.0 * v[2])
                    })
                    .collect();
                c.polyline(&sub, on, 0.4 + 0.5 * v[2], 2.0);
            }
        }
        SPECTRAL => {
            // A held spectrum: bars that flatten with Blur and tilt with
            // Tone, brighter the firmer Freeze holds.
            let bars = 32;
            for i in 0..bars {
                let t = i as f32 / (bars - 1) as f32;
                let base = 0.55 + 0.4 * ((t * 23.0).sin() * (t * 7.0).cos());
                let flat = base + v[1] * (0.6 - base);
                let tilt = 1.0 + (v[3] - 0.5) * (t - 0.5) * 1.6;
                let h = (flat * tilt).clamp(0.05, 1.0) * (r.h - 18.0);
                let x = r.x + 6.0 + t * (r.w - 12.0);
                c.line(
                    x,
                    r.bottom() - 4.0,
                    x,
                    r.bottom() - 4.0 - h,
                    on,
                    0.35 + 0.65 * v[0],
                    2.0,
                );
            }
            if v[0] >= 0.995 {
                c.text(
                    Face::Mono,
                    7.5,
                    r.cx(),
                    r.y + 10.0,
                    Align::Center,
                    faint,
                    1.0,
                    "FROZEN",
                );
            }
        }
        _ => {
            c.line(r.x + 4.0, mid, r.right() - 4.0, mid, faint, 0.8, 1.2);
            c.text(
                Face::Mono,
                7.5,
                r.cx(),
                mid - 14.0,
                Align::Center,
                faint,
                1.0,
                "DRY",
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Entry points for the plugin.

pub fn draw_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    match id {
        CHAIN => chain_background(c, rect, pal),
        SPECTRUM => spec_background(c, rect, pal),
        _ => slot_background(c, rect, pal),
    }
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        CHAIN => chain_draw(c, rect, shared, pal),
        SPECTRUM => spec_draw(c, rect, shared, pal),
        SLOT0..=4 => slot_draw((id - SLOT0) as usize, c, rect, shared, pal),
        _ => {}
    }
}

fn set_module(shared: &Shared, k: usize, m: usize) {
    shared.edit(slot_param(k, S_MODULE), m as f32, Gesture::Single);
}

fn set_pick(shared: &Shared, v: usize) {
    if let Some(s) = shared.scope.get(UI_PICK) {
        s.set(v as f32);
    }
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    // Work in the editor's coordinates.
    let (x, y) = (x + rect.x, y + rect.y);
    match id {
        CHAIN => {
            let MouseEvent::Down {
                button: 1, shift, ..
            } = ev
            else {
                return false;
            };
            let lay = chain_layout(rect);
            if lay.mutate.contains(x, y) {
                mutate(shared, &[0, 1, 2, 3], shift);
                return true;
            }
            for (k, b) in lay.boxes.iter().enumerate() {
                if b.contains(x, y) {
                    let open = pick_open(shared);
                    set_pick(shared, if open == k + 1 { 0 } else { k + 1 });
                    return true;
                }
            }
            false
        }
        SLOT0..=4 => {
            let k = (id - SLOT0) as usize;
            let m = module_of(shared, k);
            let step = |d: i32| (m as i32 + d).rem_euclid(MODULE_COUNT as i32) as usize;
            if let MouseEvent::Wheel { dy, .. } = ev {
                if dy != 0.0 && pick_open(shared) != k + 1 {
                    set_module(shared, k, step(if dy > 0.0 { -1 } else { 1 }));
                    return true;
                }
                return false;
            }
            let MouseEvent::Down { button: 1, .. } = ev else {
                return false;
            };
            if pick_open(shared) == k + 1 {
                for i in 0..MODULE_COUNT {
                    if picker_entry(rect, i).contains(x, y) {
                        set_module(shared, k, i);
                        break;
                    }
                }
                set_pick(shared, 0);
                return true;
            }
            let lay = slot_layout(rect);
            if lay.prev.contains(x, y) {
                set_module(shared, k, step(-1));
            } else if lay.next.contains(x, y) {
                set_module(shared, k, step(1));
            } else if lay.dice.contains(x, y) {
                mutate(shared, &[k], false);
            } else if lay.name.contains(x, y) {
                set_pick(shared, k + 1);
            } else {
                return false;
            }
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Mutate.

/// A small random generator for the editor thread.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Dice(seed | 1)
    }
    pub fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / 16_777_216.0
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.roll()
    }
}

/// Musical ranges (0..1) of A..D for each module when mutating.
fn ranges(m: usize) -> [(f32, f32); 4] {
    match m {
        GRAIN => [(0.3, 0.9), (0.3, 0.9), (0.1, 0.7), (0.0, 0.85)],
        SMEAR => [(0.3, 0.9), (0.3, 0.8), (0.2, 0.7), (0.1, 0.7)],
        ABYSS => [(0.0, 0.0), (0.0, 1.0), (0.0, 0.6), (0.0, 0.6)],
        METAL => [(0.1, 0.6), (0.3, 0.75), (0.0, 1.0), (0.2, 0.8)],
        CATACOMB => [(0.2, 0.95), (0.3, 0.75), (0.0, 1.0), (0.0, 0.6)],
        RUST => [(0.1, 0.7), (0.0, 0.5), (0.0, 0.0), (0.0, 0.0)],
        VOICE => [(0.0, 1.0), (0.2, 0.6), (0.2, 0.8), (0.0, 0.7)],
        REVERSE => [(0.3, 0.8), (0.1, 0.6), (0.2, 0.9), (0.0, 0.7)],
        STATIC => [(0.0, 0.6), (0.0, 0.6), (0.0, 0.8), (0.5, 1.0)],
        TREMOR => [(0.1, 0.6), (0.1, 0.7), (0.0, 0.7), (0.0, 0.5)],
        SPECTRAL => [(0.3, 1.0), (0.0, 0.6), (0.0, 0.6), (0.2, 0.7)],
        _ => [(0.5, 0.5); 4],
    }
}

/// Where a module sits best in a chain: drive first, spaces last.
fn stage(m: usize) -> u8 {
    match m {
        RUST => 0,
        ABYSS | TREMOR => 1,
        VOICE | METAL | STATIC => 2,
        GRAIN | REVERSE => 3,
        SMEAR | CATACOMB | SPECTRAL => 4,
        _ => 5,
    }
}

/// Settings of A..D for module `m` from the dice.
pub fn random_knobs(m: usize, d: &mut Dice) -> [f32; 4] {
    let r = ranges(m);
    let mut v = [0, 1, 2, 3].map(|j| d.range(r[j].0, r[j].1));
    match m {
        ABYSS => {
            // Down an octave or two, a fifth or a fourth, or up an octave.
            let steps = [0usize, 3, 3, 3, 4, 5, 9];
            v[0] = steps[(d.roll() * steps.len() as f32) as usize % steps.len()] as f32 / 9.0;
        }
        RUST => {
            v[2] = if d.roll() < 0.5 {
                0.0
            } else {
                d.range(0.2, 0.7)
            };
            v[3] = if d.roll() < 0.5 {
                0.0
            } else {
                d.range(0.1, 0.5)
            };
        }
        _ => {}
    }
    v
}

/// New random settings for slots `which` (modules too unless `keep`),
/// written as edits so the host records them.
pub fn mutate(shared: &Shared, which: &[usize], keep: bool) {
    let count = scope(shared, UI_SEED) as u64 + 1;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut d = Dice::new(now ^ count.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let mut mods: Vec<usize> = which.iter().map(|&k| module_of(shared, k)).collect();
    if !keep {
        // Heavy spaces and noise at most once each; seldom an empty slot.
        let others: Vec<usize> = (0..SLOTS)
            .filter(|k| !which.contains(k))
            .map(|k| module_of(shared, k))
            .collect();
        let mut chosen: Vec<usize> = Vec::new();
        for _ in which {
            let mut m;
            let mut tries = 0;
            loop {
                m = if d.roll() < 0.08 {
                    OFF
                } else {
                    1 + (d.roll() * (MODULE_COUNT - 1) as f32) as usize % (MODULE_COUNT - 1)
                };
                tries += 1;
                let taken = chosen.iter().chain(others.iter()).any(|&o| o == m);
                if !(taken && m != OFF) || tries > 20 {
                    break;
                }
            }
            chosen.push(m);
        }
        if which.len() == SLOTS {
            chosen.sort_by_key(|&m| stage(m));
        }
        mods = chosen;
    }
    for (i, &k) in which.iter().enumerate() {
        let m = mods[i];
        if !keep {
            shared.edit(slot_param(k, S_MODULE), m as f32, Gesture::Single);
        }
        let v = random_knobs(m, &mut d);
        for (j, x) in v.iter().enumerate() {
            shared.edit(slot_param(k, S_A + j), x * 100.0, Gesture::Single);
        }
        let mixv = if matches!(m, SMEAR | CATACOMB | GRAIN | REVERSE) {
            d.range(30.0, 65.0)
        } else {
            d.range(55.0, 100.0)
        };
        shared.edit(slot_param(k, S_MIX), mixv, Gesture::Single);
    }
    if let Some(s) = shared.scope.get(UI_SEED) {
        s.set(count as f32);
    }
}

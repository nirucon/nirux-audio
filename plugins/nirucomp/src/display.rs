//! The two displays. HISTORY: the input and output peaks and the gain
//! reduction hanging from the top, scrolling over the last 4 seconds,
//! with a gain reduction bar at the right. CURVE: the static transfer
//! curve of the character with its knee, and a dot for the level and the
//! reduction now. The glass, grids and scales are drawn once
//! (`*_background`); `draw_*` draws what moves.
use crate::engine::{eff_knee, scope, static_gr};
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;

pub const HISTORY: u32 = 0;
pub const CURVE: u32 = 1;

pub const HISTORY_RECT: R = R {
    x: 16.0,
    y: 62.0,
    w: 490.0,
    h: 160.0,
};
pub const CURVE_RECT: R = R {
    x: 516.0,
    y: 62.0,
    w: 160.0,
    h: 160.0,
};

/// The level scale of the history (dBFS).
const TOP_DB: f32 = 6.0;
const BOTTOM_DB: f32 = -60.0;
/// The reduction scale: 0 dB at the top, this at the bottom.
const GR_FULL: f32 = 24.0;
/// The curve's range (dBFS on both axes).
const C_LO: f32 = -60.0;
const C_HI: f32 = 0.0;

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub fn plot_rect(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 20.0, rect.w - 76.0, rect.h - 40.0)
}

/// The gain reduction bar at the right of the history.
pub fn bar_rect(rect: R) -> R {
    let p = plot_rect(rect);
    R::new(rect.right() - 36.0, p.y, 12.0, p.h)
}

pub fn curve_plot(rect: R) -> R {
    R::new(rect.x + 22.0, rect.y + 18.0, rect.w - 30.0, rect.h - 40.0)
}

fn dy(p: &R, db: f32) -> f32 {
    let t = ((db - BOTTOM_DB) / (TOP_DB - BOTTOM_DB)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

fn gy(p: &R, gr: f32) -> f32 {
    p.y + p.h * (gr / GR_FULL).clamp(0.0, 1.0)
}

fn cx(p: &R, db: f32) -> f32 {
    p.x + p.w * ((db - C_LO) / (C_HI - C_LO)).clamp(0.0, 1.0)
}

fn cy(p: &R, db: f32) -> f32 {
    p.bottom() - p.h * ((db - C_LO) / (C_HI - C_LO)).clamp(0.0, 1.0)
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, text);
}

fn glass(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
}

fn hash_params(shared: &Shared, params: &[usize]) -> u64 {
    let mut h = 0u64;
    for (k, p) in params.iter().enumerate() {
        h ^= (shared.get(*p).to_bits() as u64).rotate_left(5 * k as u32 + 3);
    }
    h
}

/// Changes when the picture must be drawn again.
pub fn look(id: u32, shared: &Shared) -> u64 {
    if id == HISTORY {
        let mut h = slot(shared, scope::POS).to_bits() as u64;
        h ^= (slot(shared, scope::FLAGS) as u64) << 40;
        h ^= ((slot(shared, scope::AUTO_MK) * 10.0).round() as i64 as u64).rotate_left(23);
        h ^= ((slot(shared, scope::LATENCY_MS) * 10.0) as u64).rotate_left(31);
        h ^ hash_params(shared, &[KEY_SOURCE, KEY_LISTEN, AUTO_MAKEUP]).rotate_left(7)
    } else {
        let lvl = slot(shared, scope::LEVEL_NOW);
        let q = if lvl <= C_LO - 1.0 {
            0
        } else {
            (lvl * 2.0).round() as i64 as u64
        };
        let g = (slot(shared, scope::GR_NOW) * 5.0).round() as u64;
        q ^ g.rotate_left(17)
            ^ hash_params(shared, &[THRESHOLD, RATIO, KNEE, CHARACTER, ALL_IN]).rotate_left(29)
    }
}

pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    glass(c, rect, pal);
    if id == HISTORY {
        let p = plot_rect(rect);
        for db in [0.0f32, -12.0, -24.0, -36.0, -48.0] {
            let y = dy(&p, db);
            let a = if db == 0.0 { 0.8 } else { 0.4 };
            c.line(p.x, y, p.right(), y, pal.lcd_dim, a, 1.0);
            let t = if db == 0.0 {
                "0".to_string()
            } else {
                format!("{db:.0}")
            };
            caption(c, p.right() + 4.0, y - 5.0, Align::Left, pal, 0.55, &t);
        }
        for k in 1..8 {
            let x = p.x + p.w * k as f32 / 8.0;
            c.line(x, p.y, x, p.bottom(), pal.lcd_dim, 0.22, 1.0);
        }
        caption(c, p.x, p.bottom() + 6.0, Align::Left, pal, 0.55, "-4 S");
        caption(
            c,
            p.right(),
            p.bottom() + 6.0,
            Align::Right,
            pal,
            0.55,
            "NOW",
        );
        // The reduction bar's frame and scale.
        let b = bar_rect(rect);
        c.rect(b, pal.lcd_dim, 0.25);
        for g in [0.0f32, 6.0, 12.0, 18.0, 24.0] {
            let y = gy(&p, g);
            c.line(b.x - 2.0, y, b.right(), y, pal.lcd_dim, 0.6, 1.0);
            caption(
                c,
                b.right() + 3.0,
                y - 5.0,
                Align::Left,
                pal,
                0.55,
                &format!("{g:.0}"),
            );
        }
        caption(c, b.cx(), rect.y + 5.0, Align::Center, pal, 0.75, "GR");
        // The legend (still, so it lives here).
        let tone = pal.lcd_on.mix(Rgb::WHITE, 0.6);
        let mut lx = rect.x + 8.0;
        for (name, col) in [("IN", tone), ("OUT", pal.lcd_on), ("GR", pal.accent)] {
            c.rect(R::new(lx, rect.y + 8.0, 10.0, 2.5), col, 0.95);
            caption(c, lx + 14.0, rect.y + 5.0, Align::Left, pal, 0.85, name);
            lx += 22.0 + 7.0 * name.len() as f32;
        }
    } else {
        let p = curve_plot(rect);
        for db in [-48.0f32, -36.0, -24.0, -12.0] {
            c.line(
                cx(&p, db),
                p.y,
                cx(&p, db),
                p.bottom(),
                pal.lcd_dim,
                0.22,
                1.0,
            );
            c.line(
                p.x,
                cy(&p, db),
                p.right(),
                cy(&p, db),
                pal.lcd_dim,
                0.22,
                1.0,
            );
        }
        c.rrect_stroke(p, 1.0, pal.lcd_dim, 0.45, 1.0);
        // Unity, dashed.
        let steps = 24;
        for k in (0..steps).step_by(2) {
            let a = C_LO + (C_HI - C_LO) * k as f32 / steps as f32;
            let b = C_LO + (C_HI - C_LO) * (k + 1) as f32 / steps as f32;
            c.line(
                cx(&p, a),
                cy(&p, a),
                cx(&p, b),
                cy(&p, b),
                pal.lcd_dim,
                0.6,
                1.0,
            );
        }
        for (db, t) in [(0.0f32, "0"), (-24.0, "-24"), (-48.0, "-48")] {
            caption(c, p.x - 3.0, cy(&p, db) - 5.0, Align::Right, pal, 0.55, t);
        }
        caption(c, p.x, p.bottom() + 4.0, Align::Left, pal, 0.55, "IN -60");
        caption(c, p.right(), p.bottom() + 4.0, Align::Right, pal, 0.55, "0");
    }
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    if id == HISTORY {
        draw_history(c, rect, shared, pal);
    } else {
        draw_curve(c, rect, shared, pal);
    }
}

fn draw_history(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let p = plot_rect(rect);
    let n = scope::HIST_LEN;
    let pos = slot(shared, scope::POS) as usize % n;
    // Two columns per point (the louder, the deeper): half the path work.
    let m = n / 2;
    let x = |i: usize| p.x + p.w * i as f32 / (m - 1) as f32;
    let at = |base: usize, i: usize| {
        let a = slot(shared, base + (pos + 2 * i) % n);
        let b = slot(shared, base + (pos + 2 * i + 1) % n);
        a.max(b)
    };
    let tone = pal.lcd_on.mix(Rgb::WHITE, 0.6);

    // The input, a dim line under the output.
    let inp: Vec<(f32, f32)> = (0..m).map(|i| (x(i), dy(&p, at(scope::IN, i)))).collect();
    c.polyline(&inp, tone, 0.45, 1.0);
    // The output.
    let out: Vec<(f32, f32)> = (0..m).map(|i| (x(i), dy(&p, at(scope::OUT, i)))).collect();
    c.polyline(&out, pal.lcd_on, 0.85, 1.2);
    // The reduction, hanging from the top.
    let mut gr = Vec::with_capacity(m + 2);
    gr.push((p.x, p.y));
    gr.extend((0..m).map(|i| (x(i), gy(&p, at(scope::GR, i)))));
    gr.push((p.right(), p.y));
    // Filled only: an outline would double the cost of the frame.
    c.polygon(&gr, pal.accent, 0.5);

    // The bar: the reduction now.
    let now = slot(shared, scope::GR_NOW);
    let b = bar_rect(rect);
    if now > 0.05 {
        let h = gy(&p, now) - p.y;
        c.rect(
            R::new(b.x + 1.0, p.y, b.w - 2.0, h.max(1.0)),
            pal.accent,
            0.95,
        );
    }

    // Read-outs.
    let mut parts: Vec<String> = Vec::new();
    let flags = slot(shared, scope::FLAGS) as u32;
    if shared.get(KEY_LISTEN) >= 0.5 {
        parts.push("KEY LISTEN".into());
    }
    if shared.get(KEY_SOURCE) >= 0.5 {
        parts.push(if flags & 1 != 0 {
            "KEY SIDECHAIN".into()
        } else {
            "NO SIDECHAIN: INTERNAL".into()
        });
    }
    let la = slot(shared, scope::LATENCY_MS);
    if la > 0.01 {
        parts.push(format!("LOOK {la:.0} MS"));
    }
    let mk = shared.get(AUTO_MAKEUP).round() as usize;
    if mk == MK_RIDING {
        parts.push(format!("AUTO {:+.1} DB", slot(shared, scope::AUTO_MK)));
    } else if mk == MK_STATIC {
        parts.push(format!("STATIC {:+.1} DB", slot(shared, scope::AUTO_MK)));
    }
    caption(
        c,
        bar_rect(rect).x - 30.0,
        rect.y + 5.0,
        Align::Right,
        pal,
        0.85,
        &parts.join("   "),
    );
    let g = slot(shared, scope::GR + (pos + n - 1) % n);
    caption(
        c,
        p.cx(),
        p.bottom() + 6.0,
        Align::Center,
        pal,
        0.85,
        &format!("GR {:.1} DB", if g < 0.05 { 0.0 } else { g }),
    );
}

fn draw_curve(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let p = curve_plot(rect);
    let ch = (shared.get(CHARACTER) as usize).min(CHARACTERS.len() - 1);
    let thr = shared.get(THRESHOLD);
    let ratio = shared.get(RATIO);
    let knee = shared.get(KNEE);
    let all_in = shared.get(ALL_IN) >= 0.5;
    let k = eff_knee(ch, knee);

    // The knee as a faint band.
    let (k0, k1) = (thr - 0.5 * k, thr + 0.5 * k);
    if k > 0.2 {
        let (x0, x1) = (cx(&p, k0), cx(&p, k1));
        if x1 > x0 + 0.5 {
            c.rect(R::new(x0, p.y, x1 - x0, p.h), pal.accent, 0.12);
        }
    }
    // The threshold.
    let tx = cx(&p, thr);
    c.line(tx, p.bottom() - 4.0, tx, p.bottom(), pal.warn, 0.9, 1.2);
    // The curve.
    let pts: Vec<(f32, f32)> = (0..=80)
        .map(|i| {
            let x = C_LO + (C_HI - C_LO) * i as f32 / 80.0;
            let y = x - static_gr(ch, x - thr, ratio, knee, all_in);
            (cx(&p, x), cy(&p, y))
        })
        .collect();
    c.polyline(&pts, pal.accent, 1.0, 1.8);
    // The point now.
    let lvl = slot(shared, scope::LEVEL_NOW);
    if lvl > C_LO {
        let g = slot(shared, scope::GR_NOW);
        let (x, y) = (cx(&p, lvl), cy(&p, lvl - g));
        c.circle(x, y, 3.2, pal.lcd_on, 1.0);
    }
    // Labels.
    let name = if all_in {
        format!("{} ALL-IN", CHARACTERS[ch].to_uppercase())
    } else {
        CHARACTERS[ch].to_uppercase()
    };
    caption(c, rect.x + 6.0, rect.y + 5.0, Align::Left, pal, 0.9, &name);
    let rtext = if all_in {
        format!("{:.0}:1", ratio.max(crate::engine::ALL_IN_RATIO))
    } else if ratio < 10.0 {
        format!("{ratio:.1}:1")
    } else {
        format!("{ratio:.0}:1")
    };
    caption(
        c,
        rect.right() - 6.0,
        rect.y + 5.0,
        Align::Right,
        pal,
        0.9,
        &rtext,
    );
}

/// Hover help for a spot in display `id` (x, y inside `rect`).
pub fn help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let (ax, ay) = (rect.x + x, rect.y + y);
    let line: &str = if id == HISTORY {
        let p = plot_rect(rect);
        let b = bar_rect(rect);
        if ax >= b.x - 4.0 {
            "Gain reduction now, in dB"
        } else if ay < p.y {
            if ax < rect.x + 110.0 {
                "IN grey, OUT lit, GR from the top"
            } else {
                "Key, look-ahead and auto makeup"
            }
        } else if ay > p.bottom() {
            "Reduction now; history runs 4 s"
        } else if ax > p.right() {
            "Level scale in dBFS"
        } else {
            "Levels and reduction, last 4 s"
        }
    } else {
        let p = curve_plot(rect);
        let ch = (shared.get(CHARACTER) as usize).min(CHARACTERS.len() - 1);
        if ay < p.y {
            CHARACTER_HELP[ch]
        } else if p.grow(3.0).contains(ax, ay) {
            let lvl = slot(shared, scope::LEVEL_NOW);
            let g = slot(shared, scope::GR_NOW);
            let (dx, dyy) = (ax - cx(&p, lvl), ay - cy(&p, lvl - g));
            if lvl > C_LO && dx * dx + dyy * dyy < 64.0 {
                "Dot: level and reduction now"
            } else {
                "Transfer curve; band: the knee"
            }
        } else {
            "Input and output in dBFS"
        }
    };
    Some(line.to_string())
}

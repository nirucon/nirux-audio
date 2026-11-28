//! The display: the input level, the key level, the threshold lines and the
//! gain applied, scrolling over the last 3.2 seconds on one dB scale. The
//! glass, grid and scale are drawn once (`background`); `draw` draws the
//! curves and the read-outs.
use crate::engine::scope;
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;

pub const HISTORY: u32 = 0;

/// The vertical scale in dB (levels in dBFS, the gain in dB).
const TOP_DB: f32 = 12.0;
const BOTTOM_DB: f32 = -84.0;

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub fn plot_rect(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 20.0, rect.w - 40.0, rect.h - 40.0)
}

fn dy(p: &R, db: f32) -> f32 {
    let t = ((db - BOTTOM_DB) / (TOP_DB - BOTTOM_DB)).clamp(0.0, 1.0);
    p.bottom() - p.h * t
}

/// Changes when a new column arrives or a setting the display shows moves.
pub fn look(shared: &Shared) -> u64 {
    let mut h = slot(shared, scope::POS).to_bits() as u64;
    h ^= (slot(shared, scope::FLAGS) as u64) << 40;
    for (k, p) in [
        THRESHOLD,
        HYSTERESIS,
        GATE_ON,
        GATE_MODE,
        DUCK_MODE,
        PUMP_RATE,
        KEY_SOURCE,
        KEY_LISTEN,
        DUCK_THRESHOLD,
        LOOKAHEAD,
    ]
    .iter()
    .enumerate()
    {
        h ^= (shared.get(*p).to_bits() as u64).rotate_left(5 * k as u32 + 3);
    }
    h ^ (slot(shared, scope::BPM).to_bits() as u64).rotate_left(51)
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, text);
}

/// The still part: glass, grid and the dB scale.
pub fn background(c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    let p = plot_rect(rect);
    for db in [0.0f32, -24.0, -48.0, -72.0] {
        let y = dy(&p, db);
        let a = if db == 0.0 { 0.8 } else { 0.45 };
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
        c.line(x, p.y, x, p.bottom(), pal.lcd_dim, 0.25, 1.0);
    }
    caption(c, p.x, p.bottom() + 6.0, Align::Left, pal, 0.55, "-3.2 S");
    caption(
        c,
        p.right(),
        p.bottom() + 6.0,
        Align::Right,
        pal,
        0.55,
        "NOW",
    );
}

/// The moving part.
pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let p = plot_rect(rect);
    let n = scope::HIST_LEN;
    let pos = slot(shared, scope::POS) as usize % n;
    let x = |i: usize| p.x + p.w * i as f32 / (n - 1) as f32;
    let series = |base: usize| -> Vec<(f32, f32)> {
        (0..n)
            .map(|i| (x(i), dy(&p, slot(shared, base + (pos + i) % n))))
            .collect()
    };
    let gate_on = shared.get(GATE_ON) >= 0.5;
    let duck = shared.get(DUCK_MODE) as usize;
    let listen = shared.get(KEY_LISTEN) >= 0.5;

    // The input as a filled area, in a neutral tone.
    let input = series(scope::IN);
    let mut area = Vec::with_capacity(n + 2);
    area.push((p.x, p.bottom()));
    area.extend_from_slice(&input);
    area.push((p.right(), p.bottom()));
    let tone = pal.lcd_on.mix(Rgb::WHITE, 0.6);
    c.polygon(&area, tone, 0.13);
    c.polyline(&input, tone, 0.45, 1.0);

    // Threshold lines: open, and close (hysteresis) for the hard gate.
    let warn = pal.warn.mix(Rgb::WHITE, 0.15);
    if gate_on {
        let thr = shared.get(THRESHOLD);
        let y = dy(&p, thr);
        c.line(p.x, y, p.right(), y, warn, 0.85, 1.2);
        if shared.get(GATE_MODE) as usize == MODE_GATE && shared.get(HYSTERESIS) > 0.2 {
            let y2 = dy(&p, thr - shared.get(HYSTERESIS));
            let mut xx = p.x;
            while xx < p.right() {
                c.line(xx, y2, (xx + 4.0).min(p.right()), y2, warn, 0.55, 1.0);
                xx += 8.0;
            }
        }
    } else if duck == DUCK_KEY || duck == DUCK_SELF {
        let y = dy(&p, shared.get(DUCK_THRESHOLD));
        c.line(p.x, y, p.right(), y, warn, 0.85, 1.2);
    }

    // The key.
    let key = series(scope::KEY);
    c.polyline(&key, pal.lcd_on, 0.8, 1.1);
    // The gain applied.
    let gain = series(scope::GAIN);
    c.polyline(&gain, pal.accent, 1.0, 1.8);

    // Legend.
    let mut lx = rect.x + 8.0;
    for (name, col) in [("IN", tone), ("KEY", pal.lcd_on), ("GAIN", pal.accent)] {
        c.rect(R::new(lx, rect.y + 8.0, 10.0, 2.5), col, 0.95);
        caption(c, lx + 14.0, rect.y + 5.0, Align::Left, pal, 0.85, name);
        lx += 22.0 + 7.0 * name.len() as f32;
    }
    if gate_on || duck == DUCK_KEY || duck == DUCK_SELF {
        c.rect(R::new(lx, rect.y + 8.0, 10.0, 1.5), warn, 0.95);
        caption(
            c,
            lx + 14.0,
            rect.y + 5.0,
            Align::Left,
            pal,
            0.85,
            "THRESHOLD",
        );
    }

    // Read-outs at the right.
    let flags = slot(shared, scope::FLAGS) as u32;
    let has_sc = flags & 1 != 0;
    let open = flags & 2 != 0;
    let mut parts: Vec<String> = Vec::new();
    if listen {
        parts.push("KEY LISTEN".into());
    } else if gate_on {
        parts.push(if open { "OPEN".into() } else { "CLOSED".into() });
    }
    let wants_sc = (shared.get(KEY_SOURCE) >= 0.5 && (gate_on || listen)) || duck == DUCK_KEY;
    if wants_sc {
        parts.push(if has_sc {
            "KEY SIDECHAIN".into()
        } else {
            "NO SIDECHAIN: INTERNAL".into()
        });
    }
    if duck == DUCK_PUMP {
        let rate = RATES[(shared.get(PUMP_RATE) as usize).min(RATES.len() - 1)];
        parts.push(format!(
            "PUMP {rate} AT {:.0} BPM",
            slot(shared, scope::BPM)
        ));
    }
    let la = slot(shared, scope::LATENCY_MS);
    if la > 0.01 {
        parts.push(format!("LOOK {la:.0} MS"));
    }
    caption(
        c,
        rect.right() - 8.0,
        rect.y + 5.0,
        Align::Right,
        pal,
        0.85,
        &parts.join("   "),
    );
    let g = slot(shared, scope::GAIN + (pos + n - 1) % n);
    let g = if g.abs() < 0.05 { 0.0 } else { g };
    caption(
        c,
        rect.cx(),
        p.bottom() + 6.0,
        Align::Center,
        pal,
        0.85,
        &format!("GAIN {g:+.1} DB"),
    );
}

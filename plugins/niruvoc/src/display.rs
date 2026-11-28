//! The editor's two displays: the live spectrum with the resonance
//! suppressor's reduction hanging over it, and the leveler's gain history.
//! The glass, grid and labels are drawn once into the faceplate
//! (`background`); `draw` only draws the curves and the read-outs.
use crate::chain::scope;
use crate::suppressor::{BANDS, BAND_HI, BAND_LO};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;

pub const SPECTRUM: u32 = 0;
pub const LEVEL: u32 = 1;

/// Spectrum range in dB (top is 0 dBFS).
const FLOOR_DB: f32 = -90.0;
/// The reduction scale: this many dB fill the upper half.
const RED_DB: f32 = 18.0;

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    match id {
        SPECTRUM => slot(shared, scope::FRAME).to_bits() as u64,
        _ => {
            ((slot(shared, scope::HIST_POS).to_bits() as u64) << 32)
                | slot(shared, scope::LEVEL_GAIN).to_bits() as u64
        }
    }
}

fn spectrum_plot(rect: R) -> R {
    R::new(rect.x + 6.0, rect.y + 18.0, rect.w - 12.0, rect.h - 32.0)
}

fn level_plot(rect: R) -> R {
    R::new(rect.x + 6.0, rect.y + 18.0, rect.w - 12.0, rect.h - 24.0)
}

fn caption(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, text: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, 0.8, text);
}

/// The static part, drawn once per theme or size.
pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    if id == SPECTRUM {
        let plot = spectrum_plot(rect);
        let ratio = (BAND_HI / BAND_LO).ln();
        let fx = |f: f32| plot.x + plot.w * (f / BAND_LO).ln() / ratio;
        let dy = |db: f32| plot.y + plot.h * (db / FLOOR_DB).clamp(0.0, 1.0);
        for f in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0] {
            let x = fx(f);
            c.line(x, plot.y, x, plot.bottom(), pal.lcd_dim, 0.55, 1.0);
        }
        for db in [-30.0, -60.0] {
            let y = dy(db);
            c.line(plot.x, y, plot.right(), y, pal.lcd_dim, 0.45, 1.0);
        }
        for (f, t) in [(100.0, "100"), (1000.0, "1k"), (10000.0, "10k")] {
            c.text(
                Face::Mono,
                7.5,
                fx(f),
                plot.bottom() + 2.0,
                Align::Center,
                pal.lcd_on,
                0.55,
                t,
            );
        }
        for (db, t) in [(-30.0, "-30"), (-60.0, "-60")] {
            c.text(
                Face::Mono,
                7.0,
                plot.right() - 2.0,
                dy(db) - 10.0,
                Align::Right,
                pal.lcd_on,
                0.45,
                t,
            );
        }
        caption(
            c,
            rect.x + 8.0,
            rect.y + 5.0,
            Align::Left,
            pal,
            "SPECTRUM AND RESONANCE REDUCTION",
        );
    } else {
        let plot = level_plot(rect);
        let cy = plot.cy();
        c.line(plot.x, cy, plot.right(), cy, pal.lcd_dim, 0.8, 1.0);
        for db in [-6.0f32, 6.0] {
            let y = cy - db / 12.0 * plot.h * 0.5;
            c.line(plot.x, y, plot.right(), y, pal.lcd_dim, 0.4, 1.0);
        }
    }
}

/// The moving part.
pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        SPECTRUM => spectrum(c, rect, shared, pal),
        _ => level(c, rect, shared, pal),
    }
}

fn spectrum(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let plot = spectrum_plot(rect);
    let dy = |db: f32| plot.y + plot.h * (db / FLOOR_DB).clamp(0.0, 1.0);
    let bx = |b: usize| plot.x + plot.w * (b as f32 + 0.5) / BANDS as f32;
    // Spectrum: a filled area and its edge, in a neutral tone so the
    // reduction stands out in every theme (the LCD glass is always dark).
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(BANDS + 2);
    pts.push((plot.x, plot.bottom()));
    for b in 0..BANDS {
        pts.push((bx(b), dy(slot(shared, scope::SPEC + b))));
    }
    pts.push((plot.right(), plot.bottom()));
    let tone = pal.lcd_on.mix(Rgb::WHITE, 0.6);
    c.polygon(&pts, tone, 0.14);
    c.polyline(&pts[1..=BANDS], tone, 0.75, 1.2);
    // Reduction: hangs from the top, drawn only where something is reduced.
    let ry = |db: f32| plot.y + plot.h * 0.5 * (db / RED_DB).clamp(0.0, 1.0);
    let red: Vec<(f32, f32)> = (0..BANDS)
        .map(|b| (bx(b), ry(slot(shared, scope::RED + b))))
        .collect();
    let hot = pal.warn.mix(Rgb::WHITE, 0.15);
    let mut b = 0;
    while b < BANDS {
        if red[b].1 <= plot.y + 0.3 {
            b += 1;
            continue;
        }
        // A run of reduced bands, with one band of zero on each side.
        let s = b.saturating_sub(1);
        let mut e = b;
        while e + 1 < BANDS && red[e + 1].1 > plot.y + 0.3 {
            e += 1;
        }
        let e = (e + 1).min(BANDS - 1);
        let run = &red[s..=e];
        let mut area = Vec::with_capacity(run.len() + 2);
        area.push((run[0].0, plot.y));
        area.extend_from_slice(run);
        area.push((run[run.len() - 1].0, plot.y));
        c.polygon(&area, hot, 0.35);
        c.polyline(run, hot, 0.95, 1.5);
        b = e + 1;
    }
    let info = format!(
        "RES -{:.1} dB   LATENCY {:.1} ms",
        slot(shared, scope::RES_RED).max(0.0),
        slot(shared, scope::LATENCY_MS)
    );
    caption(
        c,
        rect.right() - 8.0,
        rect.y + 5.0,
        Align::Right,
        pal,
        &info,
    );
}

fn level(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let plot = level_plot(rect);
    let cy = plot.cy();
    let gy = |db: f32| cy - (db / 12.0).clamp(-1.0, 1.0) * plot.h * 0.5;
    let n = scope::HIST_LEN;
    let pos = slot(shared, scope::HIST_POS) as usize % n;
    let pts: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let v = slot(shared, scope::HIST + (pos + i) % n);
            (plot.x + plot.w * i as f32 / (n - 1) as f32, gy(v))
        })
        .collect();
    c.polyline(&pts, pal.accent, 0.95, 1.4);
    let g = slot(shared, scope::LEVEL_GAIN);
    let g = if g.abs() < 0.05 { 0.0 } else { g };
    caption(
        c,
        rect.x + 8.0,
        rect.y + 5.0,
        Align::Left,
        pal,
        &format!("LEVELER {g:+.1} dB"),
    );
    let right = format!(
        "DE-ESS -{:.1}  COMP -{:.1}",
        slot(shared, scope::DEESS_RED).max(0.0),
        slot(shared, scope::COMP_RED).max(0.0)
    );
    caption(
        c,
        rect.right() - 8.0,
        rect.y + 5.0,
        Align::Right,
        pal,
        &right,
    );
}

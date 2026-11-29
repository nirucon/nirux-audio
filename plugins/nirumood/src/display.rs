//! The scope: the ladder's response (from the knobs, with a line at the
//! cutoff a sounding voice has now) above the sweep's shape (with a dot
//! where it plays), and small engraved row captions for the groups.
use crate::dsp::ladder_magnitude;
use crate::engine::{sweep_shape, Engine};
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;

pub const MAIN: u32 = 0;
/// Caption displays (row names beside knob rows).
pub const CAPTION: u32 = 10;

/// Scope slots: the live cutoff (log2 Hz, 0 = none), the sweep position
/// (cycles, modulo 16) and the sounding voice count.
pub const SLOT_CUTOFF: usize = 0;
pub const SLOT_SWEEP: usize = 1;
pub const SLOT_VOICES: usize = 2;
pub const SLOTS: usize = 3;

pub const CAPTIONS: [&[&str]; 2] = [&["OSC 1", "OSC 2", "OSC 3"], &["FILTER", "LOUD", ""]];

/// Audio thread: publish what the scope shows (atomics only).
pub fn publish(e: &Engine, shared: &Shared) {
    let sc = &shared.scope;
    if sc.len() < SLOTS {
        return;
    }
    sc[SLOT_CUTOFF].set(e.cutoff_now().unwrap_or(0.0));
    sc[SLOT_SWEEP].set(e.sweep_now.rem_euclid(16.0) as f32);
    sc[SLOT_VOICES].set(e.active_voices() as f32);
}

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    if id != MAIN {
        return 0;
    }
    let mut h = shared.generation();
    let cut = (slot(shared, SLOT_CUTOFF) * 24.0).round() as i64 as u64;
    let sw = (slot(shared, SLOT_SWEEP) * 32.0).floor() as i64 as u64;
    for x in [cut, sw] {
        h = (h ^ x).wrapping_mul(0x100_0000_01B3);
    }
    h
}

/// The two panels: filter on top, sweep below.
fn layout(rect: R) -> (R, R) {
    let pad = 7.0;
    let h = (rect.h - pad * 3.0) * 0.5;
    (
        R::new(rect.x + pad, rect.y + pad, rect.w - 2.0 * pad, h),
        R::new(rect.x + pad, rect.y + pad * 2.0 + h, rect.w - 2.0 * pad, h),
    )
}

fn label(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, t: &str) {
    c.text(Face::Mono, 8.0, x, y, align, pal.lcd_on, a, t);
}

/// The inner plotting area of a panel (below its title line).
fn plot(b: R) -> R {
    R::new(b.x + 4.0, b.y + 15.0, b.w - 8.0, b.h - 19.0)
}

fn freq_x(r: R, f: f32) -> f32 {
    r.x + r.w * ((f / 20.0).log2() / 10.0).clamp(0.0, 1.0)
}

fn db_y(r: R, db: f32) -> f32 {
    // +18 dB at the top, -42 dB at the bottom.
    let t = (18.0 - db.clamp(-42.0, 18.0)) / 60.0;
    r.y + t * r.h
}

pub fn draw_background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    if id >= CAPTION {
        let caps = CAPTIONS[((id - CAPTION) as usize).min(CAPTIONS.len() - 1)];
        let rows = caps.len().max(1) as f32;
        for (k, t) in caps.iter().enumerate() {
            let y = rect.y + rect.h * (k as f32 + 0.5) / rows - 5.0;
            let hi = if pal.light { Rgb::WHITE } else { Rgb::BLACK };
            c.text_spaced(
                Face::Sans,
                7.5,
                rect.x,
                y + 0.8,
                Align::Left,
                hi,
                0.5,
                t,
                1.0,
            );
            c.text_spaced(
                Face::Sans,
                7.5,
                rect.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                t,
                1.0,
            );
        }
        return;
    }
    c.rrect(rect, 5.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect, 5.0, pal.edge, 0.8, 1.0);
    let (filt, sweep) = layout(rect);
    for b in [filt, sweep] {
        c.rrect(b, 3.0, pal.lcd_bg.mix(pal.lcd_on, 0.03), 1.0);
        c.rrect_stroke(b, 3.0, pal.lcd_dim, 1.0, 1.0);
    }
    // Filter grid: decades of frequency and 12 dB lines.
    let p = plot(filt);
    for f in [100.0f32, 1000.0, 10000.0] {
        let x = freq_x(p, f);
        c.line(x, p.y, x, p.bottom(), pal.lcd_dim, 0.6, 1.0);
    }
    for db in [-36.0f32, -24.0, -12.0, 0.0, 12.0] {
        let y = db_y(p, db);
        let a = if db == 0.0 { 0.9 } else { 0.45 };
        c.line(p.x, y, p.right(), y, pal.lcd_dim, a, 1.0);
    }
    let q = plot(sweep);
    c.line(q.x, q.cy(), q.right(), q.cy(), pal.lcd_dim, 0.7, 1.0);
    for k in 1..4 {
        let x = q.x + q.w * k as f32 / 4.0;
        c.line(x, q.y, x, q.bottom(), pal.lcd_dim, 0.45, 1.0);
    }
}

/// How many sweep cycles the panel shows: a pattern's 16 steps for the
/// stepped shapes, two cycles for the others.
fn cycles_shown(shape: usize) -> f32 {
    if shape >= SWEEP_STEPS {
        16.0
    } else {
        2.0
    }
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    if id != MAIN {
        return;
    }
    let g = |i: usize| shared.get(i);
    let (filt, sweep) = layout(rect);
    // ---- filter
    let p = plot(filt);
    let fc = g(CUTOFF);
    let k = 4.4 * g(EMPHASIS) * 0.01;
    let comp = if g(BASS_COMP) >= 0.5 { 0.8 } else { 0.0 };
    let two = g(FILTER_MODE) >= 0.5;
    let pts: Vec<(f32, f32)> = (0..=140)
        .map(|i| {
            let t = i as f32 / 140.0;
            let f = 20.0 * 1024f32.powf(t);
            let m = ladder_magnitude(fc, k.min(3.9), comp, two, f);
            (p.x + t * p.w, db_y(p, 20.0 * m.max(1e-6).log10()))
        })
        .collect();
    c.polyline(&pts, pal.lcd_on, 0.95, 1.6);
    let live = slot(shared, SLOT_CUTOFF);
    if live > 0.0 {
        let x = freq_x(p, live.exp2());
        c.line(x, p.y, x, p.bottom(), pal.accent, 0.9, 1.4);
    }
    let slope = FILTER_MODES[(g(FILTER_MODE) as usize).min(1)];
    label(
        c,
        filt.x + 5.0,
        filt.y + 3.0,
        Align::Left,
        pal,
        0.85,
        &format!("LADDER {slope}"),
    );
    label(
        c,
        filt.right() - 5.0,
        filt.y + 3.0,
        Align::Right,
        pal,
        0.6,
        &PARAMS[CUTOFF].format(fc).to_uppercase(),
    );
    // ---- sweep
    let q = plot(sweep);
    let shape = (g(SWEEP_SHAPE) as usize).min(7);
    let pattern = (g(SWEEP_PATTERN) as usize).min(7);
    let depth = g(SWEEP_DEPTH) * 0.01;
    let amp = g(SWEEP_AMP) * 0.01;
    let shown = cycles_shown(shape);
    let scale = if depth.abs() > 0.0 || amp > 0.0 {
        depth.abs().max(amp).max(0.25)
    } else {
        0.15
    };
    let sign = if depth < 0.0 { -1.0 } else { 1.0 };
    let n = 160;
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let pos = (t * shown) as f64 - if t >= 1.0 { 1e-4 } else { 0.0 };
            let v = sweep_shape(shape, pattern, pos) * sign;
            (q.x + t * q.w, q.cy() - v * scale * q.h * 0.46)
        })
        .collect();
    c.polyline(&pts, pal.lcd_on, 0.95, 1.5);
    let now = slot(shared, SLOT_SWEEP).rem_euclid(shown);
    if slot(shared, SLOT_VOICES) > 0.0 {
        let v = sweep_shape(shape, pattern, now as f64) * sign;
        let x = q.x + q.w * now / shown;
        c.circle(x, q.cy() - v * scale * q.h * 0.46, 3.0, pal.accent, 1.0);
    }
    let rate = SWEEP_RATES[(g(SWEEP_RATE) as usize).min(16)];
    let rate = if rate == "Free" {
        PARAMS[SWEEP_FREE].format(g(SWEEP_FREE))
    } else {
        rate.to_string()
    };
    let name = if shape == SWEEP_STEPS {
        PATTERNS[pattern]
    } else {
        SWEEP_SHAPES[shape]
    };
    label(
        c,
        sweep.x + 5.0,
        sweep.y + 3.0,
        Align::Left,
        pal,
        0.85,
        &format!("SWEEP {}", name.to_uppercase()),
    );
    label(
        c,
        sweep.right() - 5.0,
        sweep.y + 3.0,
        Align::Right,
        pal,
        0.6,
        &rate.to_uppercase(),
    );
}

/// Hover help for the scope.
pub fn help(x: f32, y: f32, rect: R) -> Option<String> {
    let _ = x;
    let (filt, _) = layout(rect);
    Some(if y < filt.bottom() + 3.0 {
        "Filter response; the line is the cutoff".to_string()
    } else {
        "Sweep shape; the dot shows where it is".to_string()
    })
}

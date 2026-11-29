//! The LFO display: the waveform with moving phase markers for both
//! channels, and a hint of what the current mode does with it (phaser
//! notches, flanger comb, chorus voice delays, tremolo gain, rotors).
//!
//! The audio thread publishes the phases through `Shared::scope`; the
//! picture is computed from them and the parameter values.
use crate::fx::{self, shape_value, sin_t, softclip};
use crate::params::*;
use crate::sweep;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

pub const PHASE_L: usize = 0;
pub const PHASE_R: usize = 1;
pub const LFO_HZ: usize = 2;
pub const HORN: usize = 3;
pub const DRUM: usize = 4;
pub const HORN_HZ: usize = 5;
pub const DRUM_HZ: usize = 6;
pub const BPM: usize = 7;
pub const SYNCED: usize = 8;
/// Sweep mode: the filter frequency of each channel (Hz).
pub const CUT_L: usize = 9;
pub const CUT_R: usize = 10;
pub const SLOTS: usize = 11;

/// Audio thread: publish the current phases (atomics only).
pub fn publish(f: &fx::Fx, shared: &Shared) {
    let s = &shared.scope;
    if s.len() < SLOTS {
        return;
    }
    let (h, d, hs, ds) = f.rotary();
    s[PHASE_L].set(f.phase_l);
    s[PHASE_R].set(f.phase_r);
    s[LFO_HZ].set(f.lfo_hz);
    s[HORN].set(h);
    s[DRUM].set(d);
    s[HORN_HZ].set(hs);
    s[DRUM_HZ].set(ds);
    s[BPM].set(f.bpm);
    s[SYNCED].set(if f.synced { 1.0 } else { 0.0 });
    let (cut, _) = f.sweep_state();
    s[CUT_L].set(cut[0]);
    s[CUT_R].set(cut[1]);
}

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

/// Changes when the picture changes: a parameter, or a marker moving by
/// about a pixel.
pub fn look(shared: &Shared) -> u64 {
    let mut h: u64 = shared.generation();
    let q = |i: usize, k: f32| (slot(shared, i) * k).round() as i64 as u64;
    for v in [
        q(PHASE_L, 240.0),
        q(PHASE_R, 240.0),
        q(LFO_HZ, 100.0),
        q(HORN, 90.0),
        q(DRUM, 90.0),
        q(HORN_HZ, 10.0),
        q(BPM, 1.0),
        q(SYNCED, 1.0),
        (slot(shared, CUT_L).max(1.0).log2() * 40.0).round() as i64 as u64,
        (slot(shared, CUT_R).max(1.0).log2() * 40.0).round() as i64 as u64,
    ] {
        h = (h ^ v).wrapping_mul(0x100_0000_01B3);
    }
    h
}

struct View {
    mode: usize,
    order: usize,
    shape: usize,
    depth: f32,
    center: f32,
    fb: f32,
    ph: [f32; 2],
    sweep_shape: usize,
}

/// Editor thread: draw the display.
pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let v = View {
        mode: (shared.get(MODE) as usize).min(MODES.len() - 1),
        order: (shared.get(ORDER) as usize).min(2),
        shape: (shared.get(SHAPE) as usize).min(SHAPES.len() - 1),
        depth: shared.get(DEPTH) * 0.01,
        center: shared.get(CENTER) * 0.01,
        fb: shared.get(FEEDBACK) * 0.01,
        ph: [slot(shared, PHASE_L), slot(shared, PHASE_R)],
        sweep_shape: (shared.get(SWEEP_SHAPE) as usize).min(sweep::SHAPES.len() - 1),
    };
    c.rrect(rect, 5.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect, 5.0, pal.edge, 0.8, 1.0);

    // Title: mode and what Order means in it; the rate on the right.
    let tx = rect.x + 12.0;
    let w = c.retro(
        tx,
        rect.y + 10.0,
        1.1,
        pal.lcd_on,
        None,
        &MODES[v.mode].to_uppercase(),
    );
    c.text(
        Face::Mono,
        9.0,
        tx + w + 10.0,
        rect.y + 9.0,
        Align::Left,
        pal.lcd_on,
        0.65,
        order_name(v.mode, v.order),
    );
    let hz = slot(shared, LFO_HZ);
    let sync = (shared.get(SYNC) as usize).min(SYNCS.len() - 1);
    let rate = match v.mode {
        ROTARY => format!("HORN {:.1} HZ", slot(shared, HORN_HZ)),
        RING => format!("CARRIER {hz:.0} HZ"),
        SWEEP if sync > 0 && sweep::units_per_cycle(v.sweep_shape) > 1 => format!(
            "{} STEPS AT {:.0} BPM",
            SYNCS[sync].to_uppercase(),
            slot(shared, BPM)
        ),
        SWEEP if sweep::units_per_cycle(v.sweep_shape) > 1 => {
            format!("{} HZ STEPS", fmt_hz(shared.get(RATE)))
        }
        _ if sync > 0 => format!(
            "{} AT {:.0} BPM",
            SYNCS[sync].to_uppercase(),
            slot(shared, BPM)
        ),
        _ => format!("{} HZ", fmt_hz(hz)),
    };
    c.text(
        Face::Mono,
        9.0,
        rect.right() - 12.0,
        rect.y + 9.0,
        Align::Right,
        pal.lcd_on,
        0.9,
        &rate,
    );

    let wave = R::new(rect.x + 12.0, rect.y + 30.0, rect.w - 24.0, 62.0);
    let hint = R::new(rect.x + 12.0, rect.y + 104.0, rect.w - 24.0, 48.0);
    match v.mode {
        ROTARY => rotors(c, wave, shared, pal),
        RING => carrier(c, wave, &v, pal),
        SWEEP => sweep_wave(c, wave, &v, pal),
        _ => waveform(c, wave, &v, pal),
    }
    match v.mode {
        PHASER | FLANGER => comb(c, hint, &v, pal),
        TREMOLO => gains(c, hint, &v, pal),
        SWEEP => sweep_band(c, hint, shared, pal),
        ROTARY => {
            let text = format!(
                "DRUM {:.1} HZ   DEPTH {:.0} %",
                slot(shared, DRUM_HZ),
                v.depth * 100.0
            );
            caption(c, hint, pal, &text);
        }
        RING => {
            let text = format!(
                "AMOUNT {:.0} %   SWEEP {:+.0} %",
                v.depth * 100.0,
                v.fb * 100.0
            );
            caption(c, hint, pal, &text);
        }
        _ => delays(c, hint, &v, pal),
    }
}

fn fmt_hz(hz: f32) -> String {
    if hz < 0.1 {
        format!("{hz:.3}")
    } else if hz < 10.0 {
        format!("{hz:.2}")
    } else {
        format!("{hz:.1}")
    }
}

fn caption(c: &mut Canvas, r: R, pal: &Palette, text: &str) {
    c.text(
        Face::Mono,
        9.0,
        r.cx(),
        r.cy() - 6.0,
        Align::Center,
        pal.lcd_on,
        0.8,
        text,
    );
}

fn lfo(v: &View, p: f32) -> f32 {
    shape_value(v.shape, p as f64, 7)
}

fn waveform(c: &mut Canvas, r: R, v: &View, pal: &Palette) {
    let cy = r.cy();
    let amp = r.h * 0.45;
    c.line(r.x, cy, r.right(), cy, pal.lcd_dim, 1.0, 1.0);
    for k in 1..4 {
        let x = r.x + r.w * k as f32 / 4.0;
        c.line(x, r.y, x, r.bottom(), pal.lcd_dim, 0.6, 1.0);
    }
    let a = 0.25 + 0.75 * v.depth;
    let steps = 96;
    let mut prev = (r.x, cy - amp * a * lfo(v, 0.0));
    for k in 1..=steps {
        let p = k as f32 / steps as f32;
        let pt = (r.x + r.w * p, cy - amp * a * lfo(v, p));
        c.line(prev.0, prev.1, pt.0, pt.1, pal.lcd_on, 0.9, 1.6);
        prev = pt;
    }
    // Markers: left filled, right a ring.
    for (ch, &p) in v.ph.iter().enumerate() {
        let x = r.x + r.w * p;
        let y = cy - amp * a * lfo(v, p);
        if ch == 0 {
            c.line(x, r.y, x, r.bottom(), pal.accent, 0.35, 1.0);
            c.circle(x, y, 4.0, pal.accent, 1.0);
        } else {
            c.ring(x, y, 4.5, pal.lcd_on, 1.0, 1.5);
        }
    }
    // Legend: left filled, right a ring.
    let ly = r.bottom() - 4.0;
    c.circle(r.x + 4.0, ly, 2.5, pal.accent, 1.0);
    c.text(
        Face::Mono,
        8.0,
        r.x + 10.0,
        ly - 5.5,
        Align::Left,
        pal.lcd_on,
        0.6,
        "L",
    );
    c.ring(r.x + 24.0, ly, 2.8, pal.lcd_on, 1.0, 1.2);
    c.text(
        Face::Mono,
        8.0,
        r.x + 30.0,
        ly - 5.5,
        Align::Left,
        pal.lcd_on,
        0.6,
        "R",
    );
}

fn carrier(c: &mut Canvas, r: R, v: &View, pal: &Palette) {
    let cy = r.cy();
    let amp = r.h * 0.45;
    c.line(r.x, cy, r.right(), cy, pal.lcd_dim, 1.0, 1.0);
    let cycles = 4.0;
    let steps = 160;
    let wave = |p: f32| -> f32 {
        let s = sin_t(p);
        match v.order {
            0 => s,
            1 => softclip(3.0 * s),
            _ => 0.62 * s + 0.38 * sin_t(p * 2.76),
        }
    };
    let mut prev = (r.x, cy - amp * wave(0.0));
    for k in 1..=steps {
        let p = k as f32 / steps as f32 * cycles;
        let y = 1.0 - v.depth + v.depth * wave(p);
        let pt = (r.x + r.w * k as f32 / steps as f32, cy - amp * y);
        c.line(prev.0, prev.1, pt.0, pt.1, pal.lcd_on, 0.9, 1.4);
        prev = pt;
    }
}

fn rotors(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let rad = r.h * 0.42;
    for (k, (slot_i, name)) in [(HORN, "HORN"), (DRUM, "DRUM")].iter().enumerate() {
        let cx = r.x + r.w * (0.3 + 0.4 * k as f32);
        let cy = r.cy();
        c.ring(cx, cy, rad, pal.lcd_dim, 1.0, 1.5);
        let a = slot(shared, *slot_i) * std::f32::consts::TAU;
        let (s, co) = a.sin_cos();
        c.line(
            cx - s * rad * 0.9,
            cy + co * rad * 0.9,
            cx + s * rad * 0.9,
            cy - co * rad * 0.9,
            pal.lcd_on,
            0.9,
            2.0,
        );
        c.circle(
            cx + s * rad * 0.9,
            cy - co * rad * 0.9,
            3.5,
            pal.accent,
            1.0,
        );
        c.text(
            Face::Mono,
            8.0,
            cx + rad + 8.0,
            cy - 5.0,
            Align::Left,
            pal.lcd_on,
            0.6,
            name,
        );
    }
}

/// A log frequency axis (20 Hz to 20 kHz) with the notches of the
/// phaser or flanger for both channels.
fn comb(c: &mut Canvas, r: R, v: &View, pal: &Palette) {
    let fx_ = |f: f32| r.x + r.w * ((f / 20.0).max(1.0).log10() / 3.0).min(1.0);
    let base = r.bottom() - 12.0;
    c.line(r.x, base, r.right(), base, pal.lcd_dim, 1.0, 1.0);
    for (f, t) in [(100.0, "100"), (1000.0, "1K"), (10000.0, "10K")] {
        let x = fx_(f);
        c.line(x, base, x, base + 3.0, pal.lcd_dim, 1.0, 1.0);
        c.text(
            Face::Mono,
            7.5,
            x,
            base + 3.0,
            Align::Center,
            pal.lcd_on,
            0.5,
            t,
        );
    }
    for ch in 0..2 {
        let m = lfo(v, v.ph[ch]);
        let mut notches = [0.0f32; 48];
        let mut count = 0;
        if v.mode == PHASER {
            let n = [4, 8, 12][v.order];
            let hz = fx::phaser_hz(v.center) * (v.depth * fx::PHASER_OCT * m).exp2();
            for k in 0..n / 2 {
                let t = ((2 * k + 1) as f32 * std::f32::consts::PI / (2 * n) as f32).tan();
                notches[count] = hz * t;
                count += 1;
            }
        } else {
            let d_ms = match v.order {
                1 => {
                    let k = ((v.center - 0.5) * 1.2 + v.depth * 0.95 * m).clamp(-0.98, 1.5);
                    (fx::TZ_MS * k).abs()
                }
                _ => fx::flanger_ms(v.center) * (v.depth * fx::FLANGER_OCT * m).exp2(),
            }
            .max(0.01);
            let spacing = 1000.0 / d_ms;
            let first = if v.fb < 0.0 { spacing } else { spacing * 0.5 };
            let mut f = first;
            while f < 20000.0 && count < notches.len() {
                notches[count] = f;
                count += 1;
                f += spacing;
            }
        }
        let (col, a, top) = if ch == 0 {
            (pal.accent, 1.0, r.y)
        } else {
            (pal.lcd_on, 0.55, r.y + 8.0)
        };
        for &f in &notches[..count] {
            if f > 20.0 && f < 20000.0 {
                let x = fx_(f);
                c.line(x, top, x, base, col, a, 1.4);
            }
        }
    }
}

/// Tremolo: the gain of each channel as a bar.
fn gains(c: &mut Canvas, r: R, v: &View, pal: &Palette) {
    for ch in 0..2 {
        let u = 0.5 - 0.5 * lfo(v, v.ph[ch]);
        let u = if v.order == 2 && ch == 1 {
            0.5 + 0.5 * lfo(v, v.ph[0])
        } else {
            u
        };
        let g = 1.0 - v.depth * u;
        let y = r.y + 6.0 + ch as f32 * 20.0;
        let bar = R::new(r.x + 18.0, y, r.w - 18.0, 10.0);
        c.rrect(bar, 2.0, pal.lcd_dim, 1.0);
        c.rrect(R::new(bar.x, bar.y, bar.w * g, bar.h), 2.0, pal.lcd_on, 0.9);
        c.text(
            Face::Mono,
            8.0,
            r.x,
            y,
            Align::Left,
            pal.lcd_on,
            0.6,
            if ch == 0 { "L" } else { "R" },
        );
    }
}

/// Chorus, ensemble, vibrato and drift: where each voice reads its delay
/// line (0 to 40 ms).
fn delays(c: &mut Canvas, r: R, v: &View, pal: &Palette) {
    let max_ms = 40.0;
    let base = r.bottom() - 12.0;
    let x_of = |ms: f32| r.x + r.w * (ms / max_ms).clamp(0.0, 1.0);
    c.line(r.x, base, r.right(), base, pal.lcd_dim, 1.0, 1.0);
    for ms in [0.0, 10.0, 20.0, 30.0, 40.0] {
        let x = x_of(ms);
        c.line(x, base, x, base + 3.0, pal.lcd_dim, 1.0, 1.0);
        let t = format!("{ms:.0}");
        c.text(
            Face::Mono,
            7.5,
            x,
            base + 3.0,
            Align::Center,
            pal.lcd_on,
            0.5,
            &t,
        );
    }
    c.text(
        Face::Mono,
        7.5,
        r.right(),
        r.y - 2.0,
        Align::Right,
        pal.lcd_on,
        0.5,
        "DELAY MS",
    );
    let o = v.order;
    for ch in 0..2 {
        let p = v.ph[ch];
        let mut taps = [0.0f32; 6];
        let mut n = 0;
        match v.mode {
            CHORUS => {
                let k_n = o + 1;
                for k in 0..k_n {
                    let m = lfo(v, p + k as f32 / k_n as f32);
                    taps[n] = 4.0 + 20.0 * v.center + 1.7 * k as f32 + 4.0 * v.depth * m;
                    n += 1;
                }
            }
            ENSEMBLE => {
                let k_n = if o == 2 { 6 } else { 3 };
                for k in 0..k_n {
                    let off = (k % 3) as f32 / 3.0 + if k >= 3 { 1.0 / 6.0 } else { 0.0 };
                    taps[n] = 5.0 + 9.0 * v.center + 2.4 * v.depth * lfo(v, p + off);
                    n += 1;
                }
            }
            VIBRATO => {
                let range = [1.5, 3.5, 7.0][o];
                taps[0] = range + 0.4 + range * v.depth * lfo(v, p);
                n = 1;
            }
            _ => {
                let a = [6.0, 10.0, 16.0][o];
                taps[0] = 1.5 + a + a * v.depth * 0.65 * lfo(v, p);
                n = 1;
            }
        }
        let y = r.y + 10.0 + ch as f32 * 12.0;
        for &ms in &taps[..n] {
            let x = x_of(ms);
            if ch == 0 {
                c.line(x, y, x, base, pal.accent, 0.35, 1.0);
                c.circle(x, y, 3.5, pal.accent, 1.0);
            } else {
                c.line(x, y, x, base, pal.lcd_on, 0.25, 1.0);
                c.ring(x, y, 3.5, pal.lcd_on, 1.0, 1.4);
            }
        }
    }
}

/// Sweep mode: one cycle of the sweep shape (low at the bottom, high at
/// the top) with both channels' markers.
fn sweep_wave(c: &mut Canvas, r: R, v: &View, pal: &Palette) {
    let y_of = |u: f32| r.bottom() - 6.0 - (r.h - 12.0) * u;
    c.line(r.x, y_of(0.0), r.right(), y_of(0.0), pal.lcd_dim, 1.0, 1.0);
    c.line(r.x, y_of(1.0), r.right(), y_of(1.0), pal.lcd_dim, 0.6, 1.0);
    let units = sweep::units_per_cycle(v.sweep_shape);
    let grid = if units > 1 { units } else { 4 };
    for k in 1..grid {
        let x = r.x + r.w * k as f32 / grid as f32;
        c.line(x, r.y, x, r.bottom(), pal.lcd_dim, 0.6, 1.0);
    }
    // Random shapes show a fixed stretch of their sequence.
    let val = |p: f32| sweep::shape_value(v.sweep_shape, 3.0 + p as f64);
    let steps = 192;
    let mut prev = (r.x, y_of(val(0.0)));
    for k in 1..=steps {
        let p = k as f32 / steps as f32;
        let pt = (r.x + r.w * p, y_of(val(p.min(0.9999))));
        c.line(prev.0, prev.1, pt.0, pt.1, pal.lcd_on, 0.9, 1.6);
        prev = pt;
    }
    for (ch, &p) in v.ph.iter().enumerate() {
        let x = r.x + r.w * p;
        let y = y_of(val(p));
        if ch == 0 {
            c.line(x, r.y, x, r.bottom(), pal.accent, 0.35, 1.0);
            c.circle(x, y, 4.0, pal.accent, 1.0);
        } else {
            c.ring(x, y, 4.5, pal.lcd_on, 1.0, 1.5);
        }
    }
    for (u, t) in [(1.0, "HI"), (0.0, "LO")] {
        c.text(
            Face::Mono,
            7.5,
            r.right(),
            y_of(u) - 10.0,
            Align::Right,
            pal.lcd_on,
            0.5,
            t,
        );
    }
}

/// Sweep mode: a 20 Hz to 20 kHz axis with the range and the filter
/// frequency of both channels, and the type, trigger and envelope.
fn sweep_band(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let fx_ = |f: f32| r.x + r.w * ((f / 20.0).max(1.0).log10() / 3.0).min(1.0);
    let base = r.bottom() - 12.0;
    c.line(r.x, base, r.right(), base, pal.lcd_dim, 1.0, 1.0);
    for (f, t) in [(100.0, "100"), (1000.0, "1K"), (10000.0, "10K")] {
        let x = fx_(f);
        c.line(x, base, x, base + 3.0, pal.lcd_dim, 1.0, 1.0);
        c.text(
            Face::Mono,
            7.5,
            x,
            base + 3.0,
            Align::Center,
            pal.lcd_on,
            0.5,
            t,
        );
    }
    let (lo, hi) = fx::sweep_range(shared.get(CENTER) * 0.01, shared.get(DEPTH) * 0.01);
    let (x0, x1) = (fx_(lo), fx_(hi));
    c.rrect(
        R::new(x0, base - 7.0, (x1 - x0).max(2.0), 5.0),
        2.0,
        pal.lcd_dim,
        1.0,
    );
    for (ch, i) in [CUT_L, CUT_R].into_iter().enumerate() {
        let f = slot(shared, i);
        if f < 1.0 {
            continue;
        }
        let x = fx_(f);
        if ch == 0 {
            c.line(x, r.y + 14.0, x, base, pal.accent, 0.5, 1.4);
            c.circle(x, r.y + 14.0, 3.5, pal.accent, 1.0);
        } else {
            c.line(x, r.y + 24.0, x, base, pal.lcd_on, 0.3, 1.0);
            c.ring(x, r.y + 24.0, 3.5, pal.lcd_on, 1.0, 1.4);
        }
    }
    let kind = (shared.get(SWEEP_TYPE) as usize).min(sweep::TYPES.len() - 1);
    let trig = (shared.get(TRIGGER) as usize).min(sweep::TRIGGERS.len() - 1);
    let env = shared.get(ENVELOPE);
    let mut text = format!(
        "{}  {}",
        sweep::TYPES[kind].to_uppercase(),
        sweep::TRIGGERS[trig].to_uppercase()
    );
    if env.abs() >= 0.5 {
        text.push_str(&format!("  ENV {env:+.0} %"));
    }
    c.text(
        Face::Mono,
        7.5,
        r.right(),
        r.y - 2.0,
        Align::Right,
        pal.lcd_on,
        0.6,
        &text,
    );
}

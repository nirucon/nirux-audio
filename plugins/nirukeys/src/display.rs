//! The screen: the instrument, its state (pedals and touch for pianos and
//! EPs, drawbars and rotors for the organ, tape for the tape sounds) and
//! the notes sounding on an 88-key strip.
use crate::engine::Engine;
use crate::params::*;
use crate::piano;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;

pub const MAIN: u32 = 0;

pub const KEYS: usize = 0; // 8 slots of 16 keys
pub const SUSTAIN: usize = 8;
pub const SOST: usize = 9;
pub const SOFT: usize = 10;
pub const VOICES: usize = 11;
pub const HORN: usize = 12;
pub const DRUM: usize = 13;
pub const HORN_RATE: usize = 14;
pub const DRUM_RATE: usize = 15;
pub const VEL: usize = 16;
pub const TAPES: usize = 17;
pub const TAPE_N: usize = 12;
/// The sampled grand's worker state (`piano::ST_*`).
pub const PIANO: usize = TAPES + TAPE_N;
pub const SLOTS: usize = PIANO + 1;

/// Publish what the screen shows (audio thread, lock-free).
pub fn publish(e: &Engine, shared: &Shared) {
    let s = &shared.scope;
    if s.len() < SLOTS {
        return;
    }
    let mut bits = [0u32; 8];
    for (k, d) in e.keys_down.iter().enumerate() {
        if *d {
            bits[k / 16] |= 1 << (k % 16);
        }
    }
    let mut tapes = [0.0f32; TAPE_N];
    let mut nt = 0;
    for v in e.voices.iter().filter(|v| v.active && !v.fading) {
        bits[v.key as usize / 16] |= 1 << (v.key % 16);
        if v.is_tape() && nt < TAPE_N {
            tapes[nt] = v.tape_s;
            nt += 1;
        }
    }
    for (i, b) in bits.iter().enumerate() {
        s[KEYS + i].set(*b as f32);
    }
    s[SUSTAIN].set(e.sustain);
    s[SOST].set(if e.sostenuto { 1.0 } else { 0.0 });
    s[SOFT].set(e.soft);
    s[VOICES].set(e.active_voices() as f32 + e.organ.sounding as f32);
    s[HORN].set(e.fx.horn_angle);
    s[DRUM].set(e.fx.drum_angle);
    s[HORN_RATE].set(e.fx.horn_rate);
    s[DRUM_RATE].set(e.fx.drum_rate);
    s[VEL].set(e.last_vel);
    for (i, t) in tapes.iter().enumerate() {
        s[TAPES + i].set(*t);
    }
    s[PIANO].set(e.sample_status() as f32);
}

fn slot(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map(|a| a.get()).unwrap_or(0.0)
}

fn inst(shared: &Shared) -> usize {
    (shared.get(INSTRUMENT) as usize).min(INSTRUMENTS.len() - 1)
}

pub fn look(_id: u32, shared: &Shared) -> u64 {
    let mut h: u64 = 1469598103934665603;
    let mut mix = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(1099511628211);
    };
    for i in 0..SLOTS {
        let v = slot(shared, i);
        let q = match i {
            HORN | DRUM => (v * 24.0) as i64 as u64,
            HORN_RATE | DRUM_RATE => (v * 4.0) as i64 as u64,
            _ if i >= TAPES => (v * 8.0) as i64 as u64,
            SUSTAIN | SOFT | VEL => (v * 40.0) as i64 as u64,
            _ => v.to_bits() as u64,
        };
        mix(q);
    }
    for p in [
        INSTRUMENT, DYNAMICS, VEL_CURVE, POLYPHONY, PERC, VIBRATO, ROTARY, TAPE_LIMIT, TAPE_AGE,
        TAPE_WOW, TREM_MODE,
    ] {
        mix(shared.get(p).to_bits() as u64);
    }
    for d in 0..9 {
        mix(shared.get(DRAWBAR + d).to_bits() as u64);
    }
    h
}

fn cap(c: &mut Canvas, x: f32, y: f32, align: Align, pal: &Palette, a: f32, t: &str) {
    c.text(Face::Mono, 7.5, x, y, align, pal.lcd_on, a, t);
}

/// The strip of keys at the bottom.
fn keys_rect(rect: R) -> R {
    R::new(rect.x + 8.0, rect.bottom() - 30.0, rect.w - 16.0, 22.0)
}

/// The panel above the keys.
fn panel_rect(rect: R) -> R {
    R::new(rect.x + 8.0, rect.y + 22.0, rect.w - 16.0, rect.h - 58.0)
}

const LOW: u8 = 21;
const HIGH: u8 = 108;

fn is_black(k: u8) -> bool {
    matches!(k % 12, 1 | 3 | 6 | 8 | 10)
}

fn white_count() -> usize {
    (LOW..=HIGH).filter(|k| !is_black(*k)).count()
}

pub fn background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 4.0, pal.edge, 0.6, 1.0);
    let k = keys_rect(rect);
    let ww = k.w / white_count() as f32;
    let mut i = 0;
    for key in LOW..=HIGH {
        if !is_black(key) {
            let x = k.x + ww * i as f32;
            c.rect(R::new(x + 0.5, k.y, ww - 1.0, k.h), pal.lcd_dim, 0.35);
            i += 1;
        }
    }
    let mut i = 0;
    for key in LOW..=HIGH {
        if is_black(key) {
            let x = k.x + ww * i as f32 - ww * 0.3;
            c.rect(R::new(x, k.y, ww * 0.6, k.h * 0.6), pal.lcd_bg, 1.0);
            c.rect(
                R::new(x + 0.5, k.y, ww * 0.6 - 1.0, k.h * 0.6),
                pal.lcd_dim,
                0.6,
            );
        } else {
            i += 1;
        }
    }
}

fn key_lit(shared: &Shared, key: u8) -> bool {
    let b = slot(shared, KEYS + key as usize / 16) as u32;
    b & (1 << (key % 16)) != 0
}

pub fn draw(_id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let which = inst(shared);
    let hot = pal.accent;
    // Title line.
    let title = match which {
        GRAND => "GRAND PIANO",
        UPRIGHT => "UPRIGHT PIANO",
        TINE => "TINE ELECTRIC PIANO",
        REED => "REED ELECTRIC PIANO",
        ORGAN => "TONEWHEEL ORGAN",
        CHOIR => "TAPE CHOIR",
        STRINGS => "TAPE STRINGS",
        SAMPLED if slot(shared, PIANO) as u8 == piano::ST_READY => "GRAND PIANO, SAMPLED",
        SAMPLED => "GRAND PIANO",
        _ => "TAPE FLUTE",
    };
    c.text(
        Face::Mono,
        10.0,
        rect.x + 8.0,
        rect.y + 5.0,
        Align::Left,
        pal.lcd_on,
        1.0,
        title,
    );
    let voices = slot(shared, VOICES) as usize;
    let limit = POLY_NUMBERS[(shared.get(POLYPHONY) as usize).min(POLY_NUMBERS.len() - 1)];
    let right = if which == ORGAN {
        format!("KEYS {voices}")
    } else {
        format!("VOICES {voices}/{limit}")
    };
    cap(
        c,
        rect.right() - 8.0,
        rect.y + 7.0,
        Align::Right,
        pal,
        0.85,
        &right,
    );

    // Keys sounding.
    let k = keys_rect(rect);
    let ww = k.w / white_count() as f32;
    let mut i = 0;
    for key in LOW..=HIGH {
        if !is_black(key) {
            if key_lit(shared, key) {
                let x = k.x + ww * i as f32;
                c.rect(
                    R::new(x + 0.5, k.y + k.h * 0.62, ww - 1.0, k.h * 0.38),
                    hot,
                    0.95,
                );
            }
            i += 1;
        }
    }
    let mut i = 0;
    for key in LOW..=HIGH {
        if is_black(key) {
            if key_lit(shared, key) {
                let x = k.x + ww * i as f32 - ww * 0.3;
                c.rect(R::new(x + 0.5, k.y, ww * 0.6 - 1.0, k.h * 0.6), hot, 0.95);
            }
        } else {
            i += 1;
        }
    }

    let p = panel_rect(rect);
    match which {
        ORGAN => draw_organ(c, p, shared, pal),
        CHOIR | STRINGS | FLUTE => draw_tape(c, p, shared, pal),
        _ => draw_touch(c, p, shared, pal),
    }
}

/// Pianos and EPs: the touch curve with the last note on it, and pedals.
fn draw_touch(c: &mut Canvas, p: R, shared: &Shared, pal: &Palette) {
    let g = R::new(p.x + 4.0, p.y + 12.0, p.w * 0.5, p.h - 18.0);
    c.rect_stroke_lite(g, pal);
    cap(
        c,
        g.x,
        p.y,
        Align::Left,
        pal,
        0.7,
        "TOUCH: VELOCITY TO LEVEL",
    );
    let mut values = crate::params::defaults();
    values[DYNAMICS] = shared.get(DYNAMICS);
    values[VEL_CURVE] = shared.get(VEL_CURVE);
    let range_db = 40.0;
    let y_of = |lv: f32| {
        let db = 20.0 * lv.max(1e-4).log10();
        g.y + g.h * (-db / range_db).clamp(0.0, 1.0)
    };
    let pts: Vec<(f32, f32)> = (0..=40)
        .map(|i| {
            let v = i as f32 / 40.0;
            let (_, lv) = Engine::velocity(&values, v);
            (g.x + g.w * v, y_of(lv))
        })
        .collect();
    c.polyline(&pts, pal.lcd_on, 0.9, 1.4);
    let last = slot(shared, VEL);
    if last > 0.0 {
        let range = values[DYNAMICS] * 0.01 * 36.0;
        let lv = 10f32.powf((last - 1.0) * range / 20.0);
        // `last` is the curved velocity: find where on the curve it sits.
        let x = (0..=100)
            .map(|i| i as f32 / 100.0)
            .min_by(|a, b| {
                let ca = Engine::velocity(&values, *a).0;
                let cb = Engine::velocity(&values, *b).0;
                (ca - last).abs().total_cmp(&(cb - last).abs())
            })
            .unwrap_or(0.0);
        c.circle(g.x + g.w * x, y_of(lv), 3.0, pal.accent, 1.0);
    }
    cap(c, g.x, g.bottom() + 1.0, Align::Left, pal, 0.5, "SOFT");
    cap(
        c,
        g.right(),
        g.bottom() + 1.0,
        Align::Right,
        pal,
        0.5,
        "HARD",
    );
    // Pedals.
    let px = g.right() + 24.0;
    let pw = p.right() - px - 4.0;
    let ped = [
        ("SUSTAIN", slot(shared, SUSTAIN)),
        ("SOSTENUTO", slot(shared, SOST)),
        ("SOFT", slot(shared, SOFT)),
    ];
    for (i, (name, v)) in ped.iter().enumerate() {
        let y = p.y + 4.0 + i as f32 * 22.0;
        cap(c, px, y, Align::Left, pal, 0.75, name);
        let bar = R::new(px, y + 11.0, pw, 5.0);
        c.rect(bar, pal.lcd_dim, 0.35);
        c.rect(
            R::new(bar.x, bar.y, bar.w * v.clamp(0.0, 1.0), bar.h),
            pal.accent,
            0.9,
        );
    }
    let note = match inst(shared) {
        SAMPLED => sample_note(shared),
        GRAND | UPRIGHT => "HALF PEDAL WORKS: CC64 IN BETWEEN",
        _ => "TREMOLO AND ROTARY WORK ON EVERY SOUND",
    };
    // Only a broken pack stands out; a missing one is a quiet hint.
    let a = if inst(shared) == SAMPLED && slot(shared, PIANO) as u8 == piano::ST_BROKEN {
        0.9
    } else {
        0.5
    };
    cap(c, px, p.y + 70.0, Align::Left, pal, a, note);
}

/// The sampled grand's state in a line.
fn sample_note(shared: &Shared) -> &'static str {
    match slot(shared, PIANO) as u8 {
        piano::ST_READY => "SALAMANDER GRAND, CC BY 3.0 A. HOLM",
        piano::ST_LOADING => "LOADING THE SAMPLES",
        piano::ST_BROKEN => "SAMPLE PACK BROKEN: REINSTALL IT",
        piano::ST_MISSING => "FOR SAMPLES: NIRUX-AUDIO PIANO INSTALL",
        _ => "HALF PEDAL WORKS: CC64 IN BETWEEN",
    }
}

/// Drawbars, percussion and vibrato, and the two rotors.
fn draw_organ(c: &mut Canvas, p: R, shared: &Shared, pal: &Palette) {
    let bw = 16.0;
    let gap = 6.0;
    let top = p.y + 12.0;
    let h = p.h - 26.0;
    cap(c, p.x, p.y, Align::Left, pal, 0.7, "DRAWBARS");
    let colors: [Rgb; 9] = [
        pal.warn, pal.warn, pal.lcd_on, pal.lcd_on, pal.accent, pal.lcd_on, pal.accent, pal.accent,
        pal.lcd_on,
    ];
    let mut reg = String::new();
    for (d, col) in colors.iter().enumerate() {
        let s = shared.get(DRAWBAR + d);
        reg.push(char::from(b'0' + s.round().clamp(0.0, 8.0) as u8));
        let x = p.x + d as f32 * (bw + gap);
        c.rect(R::new(x, top, bw, h), pal.lcd_dim, 0.25);
        c.rect(R::new(x, top, bw, h * s / 8.0), *col, 0.85);
    }
    let bx = p.x + 9.0 * (bw + gap);
    cap(c, p.x, top + h + 3.0, Align::Left, pal, 0.85, &reg);
    let perc = PERCS[(shared.get(PERC) as usize).min(2)];
    let vib = VIBRATOS[(shared.get(VIBRATO) as usize).min(6)];
    cap(
        c,
        bx + 4.0,
        top,
        Align::Left,
        pal,
        0.8,
        &format!("PERC {perc}"),
    );
    cap(
        c,
        bx + 4.0,
        top + 14.0,
        Align::Left,
        pal,
        0.8,
        &format!("VIB {vib}"),
    );
    // Rotors.
    let rot = (shared.get(ROTARY) as usize).min(3);
    let cx = p.right() - 70.0;
    let cy = top + h * 0.5;
    for (k, (ang, rate, r, name)) in [
        (slot(shared, HORN), slot(shared, HORN_RATE), 22.0, "HORN"),
        (slot(shared, DRUM), slot(shared, DRUM_RATE), 16.0, "DRUM"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = cx + k as f32 * 52.0 - 26.0;
        c.ring(x, cy, r, pal.lcd_dim, 0.6, 1.0);
        let a = if rot == ROT_OFF { 0.35 } else { 1.0 };
        c.line(
            x,
            cy,
            x + r * ang.cos(),
            cy + r * ang.sin(),
            pal.accent,
            a,
            2.0,
        );
        if k == 0 {
            c.line(
                x,
                cy,
                x - r * ang.cos(),
                cy - r * ang.sin(),
                pal.accent,
                a * 0.5,
                2.0,
            );
        }
        cap(
            c,
            x,
            cy + r + 4.0,
            Align::Center,
            pal,
            0.75,
            &format!("{name} {:.0}", rate * 60.0),
        );
    }
    cap(
        c,
        cx,
        top,
        Align::Center,
        pal,
        0.8,
        &format!("ROTARY {}", ROTARIES[rot].to_uppercase()),
    );
}

/// Tape sounds: one strip per sounding note, how far its tape has run.
fn draw_tape(c: &mut Canvas, p: R, shared: &Shared, pal: &Palette) {
    let limit = shared.get(TAPE_LIMIT) >= 0.5;
    cap(
        c,
        p.x,
        p.y,
        Align::Left,
        pal,
        0.7,
        if limit {
            "TAPES: 8 SECONDS EACH"
        } else {
            "TAPES: ENDLESS LOOP"
        },
    );
    let n = TAPE_N;
    let h = (p.h - 16.0) / n as f32;
    for i in 0..n {
        let t = slot(shared, TAPES + i);
        let y = p.y + 12.0 + i as f32 * h;
        let bar = R::new(p.x, y, p.w * 0.62, (h - 2.0).max(1.0));
        c.rect(bar, pal.lcd_dim, 0.2);
        if t > 0.0 {
            let f = if limit {
                (t / 8.0).min(1.0)
            } else {
                (t / 8.0).fract()
            };
            c.rect(R::new(bar.x, bar.y, bar.w * f, bar.h), pal.accent, 0.85);
        }
    }
    let x = p.x + p.w * 0.66;
    let age = shared.get(TAPE_AGE);
    let wow = shared.get(TAPE_WOW);
    cap(
        c,
        x,
        p.y + 14.0,
        Align::Left,
        pal,
        0.8,
        &format!("AGE {age:.0} %"),
    );
    cap(
        c,
        x,
        p.y + 28.0,
        Align::Left,
        pal,
        0.8,
        &format!("WOW {wow:.0} %"),
    );
    cap(c, x, p.y + 50.0, Align::Left, pal, 0.5, "SYNTHESIZED, NO");
    cap(c, x, p.y + 61.0, Align::Left, pal, 0.5, "TAPE RECORDINGS");
}

trait Lite {
    fn rect_stroke_lite(&mut self, r: R, pal: &Palette);
}

impl Lite for Canvas<'_> {
    fn rect_stroke_lite(&mut self, r: R, pal: &Palette) {
        self.line(
            r.x,
            r.bottom(),
            r.right(),
            r.bottom(),
            pal.lcd_dim,
            0.6,
            1.0,
        );
        self.line(r.x, r.y, r.x, r.bottom(), pal.lcd_dim, 0.6, 1.0);
        for k in 1..4 {
            let y = r.y + r.h * k as f32 / 4.0;
            self.line(r.x, y, r.right(), y, pal.lcd_dim, 0.2, 1.0);
        }
    }
}

pub fn help(x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    if keys_rect(rect).contains(x, y) {
        return Some("Notes sounding now".into());
    }
    if !panel_rect(rect).contains(x, y) {
        return None;
    }
    let p = panel_rect(rect);
    let left = x < p.x + p.w * 0.55;
    let s = match inst(shared) {
        ORGAN if left => "Drawbars: 16' at the left, 1' right",
        ORGAN => "Horn and drum speed in rpm",
        CHOIR | STRINGS | FLUTE if left => "How far each note's tape has run",
        CHOIR | STRINGS | FLUTE => "Tape age and wow",
        _ if left => "Velocity to level: Dynamics, Curve",
        SAMPLED if y > p.y + 62.0 => match slot(shared, PIANO) as u8 {
            piano::ST_READY => "Salamander Grand, A. Holm, CC BY 3.0",
            piano::ST_MISSING => "Samples: nirux-audio piano install",
            piano::ST_BROKEN => "Pack broken: nirux-audio piano install",
            _ => "Samples load in the background",
        },
        _ => "Pedals: CC64, CC66 and CC67",
    };
    Some(s.into())
}

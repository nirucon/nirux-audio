//! The void screen: the shadow field as a dark band across the spectrum
//! with the holes the notes carve in it, every sounding voice as a line at
//! its pitch (the bed dim and tall, the melody bright, ghosts broken),
//! the parts' objects, the lamps and the ghost's memory. The axis is the
//! still background; a frame draws only lines, holes and a few words.
// The screen walks parallel scope slots by voice index.
#![allow(clippy::needless_range_loop)]
use crate::engine::{Engine, NG, NS, NV, NW};
use crate::objects::OBJECT_SHORT;
use crate::params::*;
use crate::shadow::SLOTS as HOLES;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

pub const NVOICES: usize = NV + NW + NG + NS;
/// Per voice: active (part + 1, 0 off), f0, level.
pub const VSTRIDE: usize = 3;
pub const S_VOICES: usize = 0;
pub const S_HOLES: usize = S_VOICES + NVOICES * VSTRIDE;
pub const S_OBJ_V: usize = S_HOLES + HOLES * 2;
pub const S_OBJ_TO: usize = S_OBJ_V + 1;
pub const S_MORPH: usize = S_OBJ_V + 2;
pub const S_OBJ_W: usize = S_OBJ_V + 3;
pub const S_ROOT: usize = S_OBJ_V + 4;
pub const S_SCALE: usize = S_OBJ_V + 5;
pub const S_HOLD: usize = S_OBJ_V + 6;
pub const S_FREEZE: usize = S_OBJ_V + 7;
pub const S_SINK: usize = S_OBJ_V + 8;
pub const S_GHOST_MEM: usize = S_OBJ_V + 9;
pub const S_GHOST_NEXT: usize = S_OBJ_V + 10;
pub const S_GHOST_PLAY: usize = S_OBJ_V + 11;
pub const S_GHOST_COUNT: usize = S_OBJ_V + 12;
pub const S_PAD: usize = S_OBJ_V + 13;
pub const S_PAD_AGE: usize = S_OBJ_V + 14;
pub const S_OMENS: usize = S_OBJ_V + 15;
pub const S_SHADOW: usize = S_OBJ_V + 16;
pub const S_METERS: usize = S_OBJ_V + 17;
/// The editor's page.
pub const S_PAGE: usize = S_METERS + 4;
/// Notes held in the editor (mouse or computer keys): velocity per key.
pub const S_UI_KEYS: usize = S_PAGE + 1;
/// The app plays (PLAY holds the bed).
pub const S_PIECE: usize = S_UI_KEYS + 128;
/// Keys sounding: bed (four 32-bit masks) and melody (four).
pub const S_VEIL_BITS: usize = S_PIECE + 1;
pub const S_WRAITH_BITS: usize = S_VEIL_BITS + 4;
/// The computer keys' octave shift (-2..2).
pub const S_KEY_OCT: usize = S_WRAITH_BITS + 4;
/// A pad pressed in the editor (its note, 0 none): the audio thread acts.
pub const S_UI_PAD: usize = S_KEY_OCT + 1;
/// MIDI learn armed for macro k (k + 1, 0 none).
pub const S_LEARN_ARM: usize = S_UI_PAD + 1;
/// The last controller learned (for the editor's flash).
pub const S_LEARN_LAST: usize = S_LEARN_ARM + 1;
pub const SLOTS: usize = S_LEARN_LAST + 1;

pub const MAIN: u32 = 0;

const F_LO: f32 = 30.0;
const F_HI: f32 = 6000.0;

fn set(sc: &[niruaudio::shared::AtomicF32], i: usize, v: f32) {
    if let Some(s) = sc.get(i) {
        s.set(v);
    }
}

fn get(shared: &Shared, i: usize) -> f32 {
    shared.scope.get(i).map_or(0.0, |s| s.get())
}

/// Write what the screen shows (audio thread, once per block).
pub fn publish(e: &Engine, shared: &Shared) {
    let sc = &shared.scope;
    if sc.len() < SLOTS {
        return;
    }
    let mut k = 0;
    let parts: [(&[crate::voice::Voice], f32); 4] = [
        (&e.veil, 1.0),
        (&e.wraith, 2.0),
        (&e.ghosts, 3.0),
        (&e.sym, 4.0),
    ];
    for (vs, part) in parts {
        for v in vs.iter() {
            let b = S_VOICES + k * VSTRIDE;
            let on = v.active && (v.gate || v.level > 1e-4);
            set(sc, b, if on { part } else { 0.0 });
            set(sc, b + 1, v.f0);
            set(sc, b + 2, v.level);
            k += 1;
        }
    }
    let mut h = 0;
    for (hz, d) in e.shadow.holes() {
        if h >= HOLES {
            break;
        }
        set(sc, S_HOLES + 2 * h, hz);
        set(sc, S_HOLES + 2 * h + 1, d);
        h += 1;
    }
    for j in h..HOLES {
        set(sc, S_HOLES + 2 * j + 1, 0.0);
    }
    let v = &e.vals;
    set(sc, S_OBJ_V, v[VEIL_OBJECT]);
    set(sc, S_OBJ_TO, v[VEIL_MORPH_TO]);
    set(sc, S_MORPH, v[VEIL_MORPH]);
    set(sc, S_OBJ_W, v[WRAITH_OBJECT]);
    set(sc, S_ROOT, e.root_pc as f32);
    set(sc, S_SCALE, e.scale_ix as f32);
    set(sc, S_HOLD, if e.hold_shown() { 1.0 } else { 0.0 });
    set(sc, S_FREEZE, v[FREEZE]);
    set(sc, S_SINK, v[SINK]);
    set(sc, S_GHOST_MEM, e.ghost.remembered() as f32);
    let sr = e.sample_rate();
    set(sc, S_GHOST_NEXT, e.ghost.next_in(e.now, sr).unwrap_or(-1.0));
    set(
        sc,
        S_GHOST_PLAY,
        if e.ghost.playing() {
            e.ghost.generation() as f32
        } else {
            0.0
        },
    );
    set(sc, S_GHOST_COUNT, e.ghost.count as f32);
    set(sc, S_PAD, e.last_pad as f32);
    set(sc, S_PAD_AGE, e.pad_age);
    set(sc, S_OMENS, e.omens as f32);
    set(sc, S_SHADOW, e.shadow.presence * v[SHADOW] * 0.01);
    for m in 0..4 {
        set(sc, S_METERS + m, e.meter[m]);
    }
    let mut vb = [0u32; 4];
    let mut wb = [0u32; 4];
    for x in e.veil.iter().filter(|x| x.active && x.gate) {
        vb[(x.key / 32) as usize] |= 1 << (x.key % 32);
    }
    for x in e.wraith.iter().filter(|x| x.active && x.gate) {
        wb[(x.key / 32) as usize] |= 1 << (x.key % 32);
    }
    for j in 0..4 {
        set(sc, S_VEIL_BITS + j, f32::from_bits(vb[j]));
        set(sc, S_WRAITH_BITS + j, f32::from_bits(wb[j]));
    }
}

struct Areas {
    head: R,
    field: R,
    foot: R,
}

fn areas(r: R) -> Areas {
    Areas {
        head: R::new(r.x + 10.0, r.y + 6.0, r.w - 20.0, 14.0),
        field: R::new(r.x + 12.0, r.y + 26.0, r.w - 24.0, r.h - 58.0),
        foot: R::new(r.x + 10.0, r.bottom() - 26.0, r.w - 20.0, 14.0),
    }
}

fn fx(field: R, hz: f32) -> f32 {
    let u = (hz.max(F_LO) / F_LO).ln() / (F_HI / F_LO).ln();
    field.x + field.w * u.clamp(0.0, 1.0)
}

pub fn draw_background(_id: u32, c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(r.shrink(0.5), 4.0, pal.lcd_on, 0.12, 1.0);
    let a = areas(r);
    for hz in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0] {
        let x = fx(a.field, hz);
        c.line(x, a.field.y, x, a.field.bottom(), pal.lcd_on, 0.06, 1.0);
        let t = if hz >= 1000.0 {
            format!("{}k", hz / 1000.0)
        } else {
            format!("{hz}")
        };
        c.text(
            Face::Mono,
            7.0,
            x,
            a.field.bottom() + 2.0,
            Align::Center,
            pal.lcd_on,
            0.35,
            &t,
        );
    }
}

fn hash01(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    (x & 0xffff) as f32 / 65535.0
}

pub fn draw(_id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let a = areas(r);
    let on = pal.lcd_on;
    // The head: the objects.
    let vo = (get(shared, S_OBJ_V) as usize).min(7);
    let vt = (get(shared, S_OBJ_TO) as usize).min(7);
    let mo = get(shared, S_MORPH);
    let wo = (get(shared, S_OBJ_W) as usize).min(7);
    let veil = if mo >= 1.0 {
        format!(
            "VEIL  {} > {} {:.0}%",
            OBJECT_SHORT[vo], OBJECT_SHORT[vt], mo
        )
    } else {
        format!("VEIL  {}", OBJECT_SHORT[vo])
    };
    c.text(
        Face::Mono,
        9.0,
        a.head.x,
        a.head.y,
        Align::Left,
        on,
        0.9,
        &veil,
    );
    c.text(
        Face::Mono,
        9.0,
        a.head.x + 300.0,
        a.head.y,
        Align::Left,
        on,
        0.9,
        &format!("WRAITH  {}", OBJECT_SHORT[wo]),
    );
    // Lamps.
    for (k, (slot, name)) in [(S_HOLD, "HOLD"), (S_FREEZE, "FREEZE"), (S_SINK, "SINK")]
        .iter()
        .enumerate()
    {
        let lit = get(shared, *slot) >= 0.5;
        let x = a.head.right() - 170.0 + k as f32 * 58.0;
        c.circle(
            x,
            a.head.y + 5.0,
            3.0,
            if lit { pal.led } else { pal.led_off },
            1.0,
        );
        c.text(
            Face::Mono,
            8.0,
            x + 6.0,
            a.head.y + 1.0,
            Align::Left,
            on,
            if lit { 0.9 } else { 0.4 },
            name,
        );
    }
    // The field: a dark band, brighter where the shadow is present.
    let f = a.field;
    let pres = get(shared, S_SHADOW).clamp(0.0, 1.0);
    if pres > 0.005 {
        let mut x = f.x;
        let mut i = 0u32;
        while x < f.right() {
            let hgt = f.h * (0.35 + 0.5 * hash01(i)) * (0.4 + 0.6 * pres);
            c.rect(
                R::new(x, f.cy() - hgt * 0.5, 2.0, hgt),
                on,
                0.05 + 0.22 * pres * (0.5 + 0.5 * hash01(i + 911)),
            );
            x += 3.0;
            i += 1;
        }
        // The holes.
        for h in 0..HOLES {
            let d = get(shared, S_HOLES + 2 * h + 1);
            if d < 0.02 {
                continue;
            }
            let hz = get(shared, S_HOLES + 2 * h);
            let x = fx(f, hz);
            let w = 3.0 + 7.0 * d;
            c.rect(R::new(x - w * 0.5, f.y, w, f.h), pal.lcd_bg, d.min(1.0));
        }
    }
    // The voices.
    for k in 0..NVOICES {
        let b = S_VOICES + k * VSTRIDE;
        let part = get(shared, b) as u32;
        if part == 0 {
            continue;
        }
        let hz = get(shared, b + 1);
        let lv = get(shared, b + 2);
        let x = fx(f, hz);
        let hgt = (f.h * (0.2 + 0.8 * (1.0 + (lv.max(1e-5)).log10() / 4.0))).clamp(4.0, f.h);
        let (alpha, width) = match part {
            1 => (0.55, 3.0),
            2 => (1.0, 2.0),
            3 => (0.5, 1.0),
            _ => (0.3, 1.0),
        };
        if part == 3 {
            // A ghost: a broken line.
            let mut y = f.bottom();
            while y > f.bottom() - hgt {
                c.line(x, y, x, (y - 4.0).max(f.bottom() - hgt), on, alpha, width);
                y -= 7.0;
            }
        } else {
            c.line(x, f.bottom(), x, f.bottom() - hgt, on, alpha, width);
        }
        if part == 2 {
            c.circle(x, f.bottom() - hgt, 2.5, pal.accent, 1.0);
        }
    }
    // The foot: the ghost, the last pad.
    let mem = get(shared, S_GHOST_MEM) as u32;
    let next = get(shared, S_GHOST_NEXT);
    let play = get(shared, S_GHOST_PLAY) as u32;
    let ghost = if play > 0 {
        format!("GHOST  RETURNING ({})  {} REMEMBERED", ordinal(play), mem)
    } else if next >= 0.0 {
        let s = next as u32;
        format!(
            "GHOST  {} REMEMBERED  NEXT IN {}:{:02}",
            mem,
            s / 60,
            s % 60
        )
    } else {
        format!("GHOST  {} REMEMBERED", mem)
    };
    c.text(
        Face::Mono,
        8.5,
        a.foot.x,
        a.foot.y,
        Align::Left,
        on,
        0.8,
        &ghost,
    );
    let pad = get(shared, S_PAD) as i32;
    let age = get(shared, S_PAD_AGE);
    if pad >= 36 && age < 2.0 {
        let t = if pad <= 43 {
            format!("PAD  {}", PAD_ACTIONS[(pad - 36) as usize].to_uppercase())
        } else {
            format!("PAD  OBJECT {}", pad - 43)
        };
        c.text(
            Face::Mono,
            8.5,
            a.foot.right(),
            a.foot.y,
            Align::Right,
            pal.accent,
            1.0 - age * 0.4,
            &t,
        );
    }
}

fn ordinal(n: u32) -> &'static str {
    match n {
        1 => "1ST",
        2 => "2ND",
        3 => "3RD",
        _ => "WORN",
    }
}

pub fn look(_id: u32, shared: &Shared) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x1000_0000_01b3);
    };
    for k in 0..NVOICES {
        let b = S_VOICES + k * VSTRIDE;
        let part = get(shared, b) as u64;
        mix(part);
        if part > 0 {
            mix((get(shared, b + 1) * 4.0) as u64);
            mix(((1.0 + get(shared, b + 2).max(1e-5).log10() / 4.0) * 24.0) as i64 as u64);
        }
    }
    for j in 0..HOLES {
        let d = get(shared, S_HOLES + 2 * j + 1);
        mix((d * 16.0) as u64);
        if d > 0.02 {
            mix(get(shared, S_HOLES + 2 * j) as u64);
        }
    }
    for s in [
        S_OBJ_V,
        S_OBJ_TO,
        S_OBJ_W,
        S_HOLD,
        S_FREEZE,
        S_SINK,
        S_GHOST_MEM,
        S_GHOST_PLAY,
        S_PAD,
    ] {
        mix(get(shared, s) as i64 as u64);
    }
    mix(get(shared, S_MORPH) as u64);
    mix(get(shared, S_GHOST_NEXT) as i64 as u64);
    let age = get(shared, S_PAD_AGE);
    if age < 2.0 {
        mix((age * 10.0) as u64);
    }
    mix((get(shared, S_SHADOW) * 20.0) as u64);
    h
}

pub fn help(x: f32, y: f32, r: R) -> Option<String> {
    // Relative to the display, as the editor gives it; the areas are in
    // editor coordinates.
    let (x, y) = (x + r.x, y + r.y);
    let a = areas(r);
    if a.head.grow(3.0).contains(x, y) {
        if x > a.head.right() - 175.0 {
            return Some("Hold, freeze and sink".into());
        }
        return Some("The objects the two parts ring in".into());
    }
    if a.field.contains(x, y) {
        return Some("Notes as lines; holes cut in the shadow".into());
    }
    if a.foot.grow(3.0).contains(x, y) {
        return Some("Phrases the ghost remembers".into());
    }
    None
}

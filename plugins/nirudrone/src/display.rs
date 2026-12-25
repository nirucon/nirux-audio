//! The life screen: every sounding partial at its frequency (breathing),
//! the sub and the metal modes, a meter per layer, and the last minute of
//! the drone's brightness and level with its events. The grid, frames and
//! labels are the still background; a moving frame draws only bars, lines
//! and a few words.
// The screen walks parallel scope slots by voice and partial index.
#![allow(clippy::needless_range_loop)]
use crate::engine::{Engine, NM, NP, NV};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

/// Per voice: active, key, gain, sub frequency, sub amplitude, then the
/// partials' frequencies and amplitudes, then the modes' frequencies and
/// ring levels.
pub const VSTRIDE: usize = 5 + 2 * NP + 2 * NM;
pub const S_VOICES: usize = 0;
pub const S_LAYERS: usize = NV * VSTRIDE;
pub const S_HIST_BRIGHT: usize = S_LAYERS + 5;
pub const S_HIST_LEVEL: usize = S_HIST_BRIGHT + 64;
pub const S_HIST_EVENT: usize = S_HIST_LEVEL + 64;
pub const S_HEAD: usize = S_HIST_EVENT + 64;
pub const S_LAST_EVENT: usize = S_HEAD + 1;
pub const S_EVENT_AGE: usize = S_HEAD + 2;
pub const S_SWELL: usize = S_HEAD + 3;
pub const S_TIDE: usize = S_HEAD + 4;
// 2.0: the new sources' meters, the Arc, the key, the freeze.
pub const S_XLAYERS: usize = S_HEAD + 5;
pub const S_ARC_FORM: usize = S_XLAYERS + 5;
pub const S_ARC_SECS: usize = S_ARC_FORM + 1;
pub const S_ARC_LEN: usize = S_ARC_FORM + 2;
pub const S_ARC_NEXT: usize = S_ARC_FORM + 3;
pub const S_ARC_DONE: usize = S_ARC_FORM + 4;
pub const S_KEY_ROOT: usize = S_ARC_FORM + 5;
pub const S_KEY_SCALE: usize = S_ARC_FORM + 6;
pub const S_KEY_FOLLOW: usize = S_ARC_FORM + 7;
pub const S_SCALE_FOLLOW: usize = S_ARC_FORM + 8;
pub const S_FREEZE: usize = S_ARC_FORM + 9;
/// The editor's page.
pub const S_PAGE: usize = S_ARC_FORM + 10;
/// Notes held in the editor (mouse or computer keys): velocity per key.
pub const S_UI_KEYS: usize = S_PAGE + 1;
/// The app plays a piece (PLAY).
pub const S_PIECE: usize = S_UI_KEYS + 128;
/// Keys sounding (bit masks of 32 keys, four slots), for the keyboard.
pub const S_SOUNDING: usize = S_PIECE + 1;
/// The computer keys' octave shift (-2..2).
pub const S_KEY_OCT: usize = S_SOUNDING + 4;
pub const SLOTS: usize = S_KEY_OCT + 1;

pub const MAIN: u32 = 0;

const F_LO: f32 = 25.0;
const F_HI: f32 = 12000.0;
const LAYER_NAMES: [&str; 10] = [
    "HARM", "SUB", "AIR", "METAL", "EVENT", "GRAIN", "CHOIR", "ABYSS", "STR", "WTHR",
];
const EVENT_NAMES: [&str; 4] = ["", "HIT", "CHIME", "SWELL"];
const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Write what the screen shows (audio thread, once per block).
pub fn publish(e: &Engine, shared: &Shared) {
    let sc = &shared.scope;
    if sc.len() < SLOTS {
        return;
    }
    for (i, v) in e.voices.iter().enumerate() {
        let b = S_VOICES + i * VSTRIDE;
        sc[b].set(if v.active { 1.0 } else { 0.0 });
        if !v.active {
            continue;
        }
        sc[b + 1].set(v.key as f32);
        sc[b + 2].set(v.gain);
        sc[b + 3].set(v.sub_freq);
        sc[b + 4].set(v.sub_amp);
        for k in 0..NP {
            sc[b + 5 + k].set(v.freq[k]);
            sc[b + 5 + NP + k].set(v.amp[k].max(0.0));
        }
        for k in 0..NM {
            sc[b + 5 + 2 * NP + k].set(v.mode_freq[k]);
            sc[b + 5 + 2 * NP + NM + k].set(v.modes[k].level());
        }
    }
    let l = &e.life;
    for k in 0..5 {
        sc[S_LAYERS + k].set(l.layers[k]);
    }
    for k in 0..64 {
        sc[S_HIST_BRIGHT + k].set(l.hist_bright[k]);
        sc[S_HIST_LEVEL + k].set(l.hist_level[k]);
        sc[S_HIST_EVENT + k].set(l.hist_event[k] as f32);
    }
    sc[S_HEAD].set(l.head as f32);
    sc[S_LAST_EVENT].set(l.last_event as f32);
    sc[S_EVENT_AGE].set(l.last_event_age);
    sc[S_SWELL].set(l.swell);
    sc[S_TIDE].set(l.tide);
    for k in 0..5 {
        sc[S_XLAYERS + k].set(l.xlayers[k]);
    }
    sc[S_ARC_FORM].set(l.arc_form as f32);
    sc[S_ARC_SECS].set(l.arc_secs);
    sc[S_ARC_LEN].set(l.arc_len);
    sc[S_ARC_NEXT].set(l.arc_next as f32);
    sc[S_ARC_DONE].set(if l.arc_done { 1.0 } else { 0.0 });
    sc[S_KEY_ROOT].set(l.key_root as f32);
    sc[S_KEY_SCALE].set(l.key_scale as f32);
    sc[S_KEY_FOLLOW].set(if l.key_follow { 1.0 } else { 0.0 });
    sc[S_SCALE_FOLLOW].set(if l.scale_follow { 1.0 } else { 0.0 });
    sc[S_FREEZE].set(l.freeze);
    let mut bits = [0u32; 4];
    for v in e.voices.iter().filter(|v| v.active && v.gate) {
        bits[(v.key / 32) as usize] |= 1 << (v.key % 32);
    }
    for (k, b) in bits.iter().enumerate() {
        sc[S_SOUNDING + k].set(f32::from_bits(*b));
    }
}

/// The three areas of the screen.
struct Areas {
    spectrum: R,
    layers: R,
    life: R,
}

fn areas(rect: R) -> Areas {
    let top = rect.y + 20.0;
    let h = rect.h - 38.0;
    let lw = 200.0;
    let fw = 150.0;
    let sw = rect.w - lw - fw - 40.0;
    Areas {
        spectrum: R::new(rect.x + 12.0, top, sw, h),
        layers: R::new(rect.x + 24.0 + sw, top, lw, h),
        life: R::new(rect.x + 28.0 + sw + lw, top, fw, h),
    }
}

fn fx(a: &R, f: f32) -> f32 {
    let t = (f.max(F_LO) / F_LO).log2() / (F_HI / F_LO).log2();
    a.x + t.clamp(0.0, 1.0) * a.w
}

fn db_y(a: &R, amp: f32, reference: f32) -> f32 {
    let db = 20.0 * (amp / reference).max(1e-6).log10();
    let t = ((db + 54.0) / 54.0).clamp(0.0, 1.0);
    a.bottom() - t * a.h
}

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100_0000_01b3)
}

pub fn look(_id: u32, shared: &Shared) -> u64 {
    let sc = &shared.scope;
    if sc.len() < SLOTS {
        return 0;
    }
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let q = |x: f32| (20.0 * x.max(1e-6).log10() * 2.0).round() as i64 as u64;
    for i in 0..NV {
        let b = S_VOICES + i * VSTRIDE;
        if sc[b].get() < 0.5 {
            h = mix(h, i as u64);
            continue;
        }
        h = mix(h, sc[b + 1].get() as u64);
        for k in 0..NP {
            h = mix(h, q(sc[b + 5 + NP + k].get()));
            h = mix(h, (sc[b + 5 + k].get() * 4.0) as u64);
        }
        for k in 0..NM {
            h = mix(h, q(sc[b + 5 + 2 * NP + NM + k].get()));
        }
        h = mix(h, q(sc[b + 4].get()));
    }
    for k in 0..5 {
        h = mix(h, q(sc[S_LAYERS + k].get()));
        h = mix(h, q(sc[S_XLAYERS + k].get()));
    }
    h = mix(h, (sc[S_FREEZE].get() > 0.5) as u64);
    for slot in [S_HEAD, S_LAST_EVENT] {
        h = mix(h, sc[slot].get() as u64);
    }
    h = mix(h, (sc[S_EVENT_AGE].get().min(6.0) * 2.0) as u64);
    h = mix(h, (sc[S_SWELL].get() * 50.0) as u64);
    h
}

pub fn draw_background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 6.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 6.0, pal.lcd_on, 0.12, 1.0);
    let a = areas(rect);
    let ty = rect.y + 5.0;
    let label = |c: &mut Canvas, x: f32, t: &str| {
        c.text(Face::Mono, 8.0, x, ty, Align::Left, pal.lcd_on, 0.55, t);
    };
    label(c, a.spectrum.x, "PARTIALS");
    label(c, a.layers.x, "LAYERS");
    label(c, a.life.x, "LIFE  LAST MINUTE");
    // Spectrum grid: decades and octaves of interest.
    let s = a.spectrum;
    for (f, t) in [
        (50.0, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (5000.0, "5k"),
        (10000.0, "10k"),
    ] {
        let x = fx(&s, f);
        c.line(x, s.y, x, s.bottom(), pal.lcd_on, 0.08, 1.0);
        c.text(
            Face::Mono,
            7.0,
            x,
            s.bottom() + 3.0,
            Align::Center,
            pal.lcd_on,
            0.5,
            t,
        );
    }
    for db in [-18.0f32, -36.0] {
        let y = s.bottom() - (db + 54.0) / 54.0 * s.h;
        c.line(s.x, y, s.right(), y, pal.lcd_on, 0.06, 1.0);
    }
    c.line(
        s.x,
        s.bottom(),
        s.right(),
        s.bottom(),
        pal.lcd_on,
        0.18,
        1.0,
    );
    // Layer meter wells and names.
    let lw = a.layers.w / 10.0;
    for (k, name) in LAYER_NAMES.iter().enumerate() {
        let cx = a.layers.x + lw * (k as f32 + 0.5);
        let well = R::new(cx - 5.0, a.layers.y, 10.0, a.layers.h);
        c.rrect(well, 2.0, pal.lcd_on, 0.07);
        c.text(
            Face::Mono,
            6.0,
            cx,
            a.layers.bottom() + 3.0,
            Align::Center,
            pal.lcd_on,
            0.5,
            name,
        );
    }
    // Life: a frame and the time axis.
    let f = a.life;
    c.rrect_stroke(f, 3.0, pal.lcd_on, 0.1, 1.0);
    for k in 1..4 {
        let x = f.x + f.w * k as f32 / 4.0;
        c.line(x, f.y + 1.0, x, f.bottom() - 1.0, pal.lcd_on, 0.05, 1.0);
    }
    c.text(
        Face::Mono,
        7.0,
        f.x,
        f.bottom() + 3.0,
        Align::Left,
        pal.lcd_on,
        0.5,
        "-60 s",
    );
    c.text(
        Face::Mono,
        7.0,
        f.right(),
        f.bottom() + 3.0,
        Align::Right,
        pal.lcd_on,
        0.5,
        "NOW",
    );
}

pub fn draw(_id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    if sc.len() < SLOTS {
        return;
    }
    let a = areas(rect);
    let s = a.spectrum;
    // ---- partials, sub and modes of every sounding note
    let mut reference = 1e-6f32;
    for i in 0..NV {
        let b = S_VOICES + i * VSTRIDE;
        if sc[b].get() < 0.5 {
            continue;
        }
        for k in 0..NP {
            reference = reference.max(sc[b + 5 + NP + k].get());
        }
        reference = reference.max(sc[b + 4].get());
    }
    let mut keys: [i32; NV] = [-1; NV];
    for i in 0..NV {
        let b = S_VOICES + i * VSTRIDE;
        if sc[b].get() < 0.5 {
            continue;
        }
        keys[i] = sc[b + 1].get() as i32;
        let fade = sc[b + 2].get().clamp(0.0, 1.0).sqrt();
        for k in 0..NP {
            let f = sc[b + 5 + k].get();
            let amp = sc[b + 5 + NP + k].get();
            if f < F_LO || f > F_HI || amp <= reference * 0.002 {
                continue;
            }
            let x = fx(&s, f);
            let y = db_y(&s, amp, reference);
            c.rect(
                R::new(x - 0.75, y, 1.5, s.bottom() - y),
                pal.lcd_on,
                0.35 + 0.6 * fade,
            );
        }
        let sf = sc[b + 3].get();
        let sa = sc[b + 4].get();
        if sa > reference * 0.002 && sf >= F_LO {
            let x = fx(&s, sf);
            let y = db_y(&s, sa, reference);
            c.rect(R::new(x - 1.5, y, 3.0, s.bottom() - y), pal.lcd_on, 0.9);
        }
        // Metal modes as small diamonds at their ring level.
        for k in 0..NM {
            let f = sc[b + 5 + 2 * NP + k].get();
            let lvl = sc[b + 5 + 2 * NP + NM + k].get();
            if f < F_LO || f > F_HI || lvl < 1e-4 {
                continue;
            }
            let x = fx(&s, f);
            let y = db_y(&s, lvl * 0.5, reference.max(0.05));
            c.polygon(
                &[(x, y - 3.0), (x + 3.0, y), (x, y + 3.0), (x - 3.0, y)],
                pal.accent,
                0.9,
            );
        }
    }
    // The held notes, top right of the spectrum.
    let mut names = String::new();
    let mut sorted = keys;
    sorted.sort_unstable();
    for (shown, k) in sorted.iter().filter(|k| **k >= 0).enumerate() {
        if shown == 4 {
            names.push_str(" +");
            break;
        }
        if !names.is_empty() {
            names.push(' ');
        }
        let k = *k as usize;
        names.push_str(NOTE_NAMES[k % 12]);
        names.push_str(&format!("{}", k as i32 / 12 - 1));
    }
    if !names.is_empty() {
        c.text(
            Face::Mono,
            8.0,
            s.right(),
            rect.y + 5.0,
            Align::Right,
            pal.lcd_on,
            0.9,
            &names,
        );
    }
    // ---- layer meters
    let lw = a.layers.w / 10.0;
    for k in 0..10 {
        let v = if k < 5 {
            sc[S_LAYERS + k].get()
        } else {
            sc[S_XLAYERS + k - 5].get()
        };
        let db = 20.0 * v.max(1e-6).log10();
        let t = ((db + 60.0) / 54.0).clamp(0.0, 1.0);
        if t <= 0.0 {
            continue;
        }
        let cx = a.layers.x + lw * (k as f32 + 0.5);
        let hgt = t * a.layers.h;
        let col = match k {
            3 | 8 => pal.accent,
            4 | 9 => pal.warn,
            _ => pal.lcd_on,
        };
        c.rrect(
            R::new(cx - 4.0, a.layers.bottom() - hgt, 8.0, hgt),
            2.0,
            col,
            0.85,
        );
    }
    // ---- life: brightness (line), level (fill dots) and events
    let f = a.life.shrink(3.0);
    let head = sc[S_HEAD].get() as usize % 64;
    let mut pts: [(f32, f32); 64] = [(0.0, 0.0); 64];
    let mut lv: [(f32, f32); 64] = [(0.0, 0.0); 64];
    // Only the seconds that had sound (the first minute fills up).
    let mut first = 64;
    for j in 0..64 {
        let idx = (head + 1 + j) % 64;
        let x = f.x + f.w * j as f32 / 63.0;
        let level = sc[S_HIST_LEVEL + idx].get();
        if level > 0.0 && first == 64 {
            first = j;
        }
        pts[j] = (x, f.bottom() - sc[S_HIST_BRIGHT + idx].get() * f.h);
        lv[j] = (x, f.bottom() - level * f.h);
        let ev = sc[S_HIST_EVENT + idx].get() as usize;
        if ev > 0 {
            c.line(x, f.y, x, f.bottom(), pal.warn, 0.7, 1.0);
        }
    }
    if first < 63 {
        c.polyline(&lv[first..], pal.lcd_on, 0.45, 1.0);
        c.polyline(&pts[first..], pal.lcd_on, 0.95, 1.4);
    }
    let last = sc[S_LAST_EVENT].get() as usize;
    let age = sc[S_EVENT_AGE].get();
    if (1..4).contains(&last) && age < 6.0 {
        c.text(
            Face::Mono,
            8.0,
            a.life.right(),
            rect.y + 5.0,
            Align::Right,
            pal.warn,
            (1.0 - age / 6.0).clamp(0.2, 1.0),
            EVENT_NAMES[last],
        );
    }
    if sc[S_FREEZE].get() > 0.5 {
        c.text(
            Face::Mono,
            8.0,
            a.layers.right(),
            rect.y + 5.0,
            Align::Right,
            pal.accent,
            1.0,
            "FROZEN",
        );
    }
    let swell = sc[S_SWELL].get();
    if swell > 0.02 {
        let w = (a.life.w - 6.0) * swell.min(1.0);
        c.rect(
            R::new(a.life.x + 3.0, a.life.y + 3.0, w, 2.0),
            pal.warn,
            0.8,
        );
    }
}

/// Hover help for the screen.
pub fn help(x: f32, y: f32, rect: R) -> Option<String> {
    // Relative to the display, as the editor gives it; the areas are in
    // editor coordinates.
    let (x, y) = (x + rect.x, y + rect.y);
    let a = areas(rect);
    let t = |s: &str| Some(s.to_string());
    if a.spectrum.grow(4.0).contains(x, y) {
        return t("Partials of the held notes, breathing");
    }
    if a.layers.grow(4.0).contains(x, y)
        || (y > a.layers.bottom() && x >= a.layers.x) && x < a.life.x
    {
        let lw = a.layers.w / 10.0;
        let k = (((x - a.layers.x) / lw).max(0.0) as usize).min(9);
        return t(match k {
            0 => "Level of the overtones now",
            1 => "Level of the sub tone now",
            2 => "Level of the air now",
            3 => "Level of the metal now",
            4 => "Level of the events now",
            5 => "Level of the grains now",
            6 => "Level of the choir now",
            7 => "Level of the abyss tone now",
            8 => "Level of the strings now",
            _ => "Level of the weather now",
        });
    }
    if a.life.grow(4.0).contains(x, y) {
        return t("Brightness and level, last minute");
    }
    if y < a.spectrum.y {
        return t("Held notes and the latest event");
    }
    None
}

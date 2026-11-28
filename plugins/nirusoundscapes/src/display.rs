//! The section screen: the choir's vowel (where each part sings between
//! OO and EE, and the formant curve of the first part), the ensemble (a
//! dot per singer and player at its seat and its pitch away from the
//! note) and a meter per section. Frames, grids and labels are the still
//! background; a moving frame draws only dots, one curve, five bars and
//! a few words.
// The screen walks parallel scope slots by note and voice index.
#![allow(clippy::needless_range_loop)]
use crate::dsp::{Band, Bank, NBAND};
use crate::engine::{Engine, NB, NS, NU};
use crate::params::*;
use crate::tables::VOWEL_NAMES;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

/// Per note: active, pitch, then per choir voice (pan, cents, level) and
/// per string voice (pan, cents, level).
pub const NSTRIDE: usize = 2 + 6 * NU;
pub const S_NOTES: usize = 0;
pub const S_VOWEL: usize = NS * NSTRIDE;
pub const S_FORMANTS: usize = S_VOWEL + NB;
pub const S_METERS: usize = S_FORMANTS + 3 * NBAND;
pub const S_DYN: usize = S_METERS + 5;
pub const SLOTS: usize = S_DYN + 1;

pub const MAIN: u32 = 0;

const METER_NAMES: [&str; 5] = ["CHOIR", "STR", "BRASS", "TEX", "HALL"];
const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
const F_LO: f32 = 100.0;
const F_HI: f32 = 5000.0;
/// The ensemble chart's pitch range (cents either way).
const CENTS: f32 = 60.0;

/// Write what the screen shows (audio thread, once per block).
pub fn publish(e: &Engine, shared: &Shared) {
    let sc = &shared.scope;
    if sc.len() < SLOTS {
        return;
    }
    for (i, s) in e.slots.iter().enumerate() {
        let b = S_NOTES + i * NSTRIDE;
        sc[b].set(if s.active { 1.0 } else { 0.0 });
        if !s.active {
            continue;
        }
        sc[b + 1].set(s.pitch);
        for (u, pans, base) in [
            (&s.choir, &e.choir_pan, b + 2),
            (&s.strings, &e.string_pan, b + 2 + 3 * NU),
        ] {
            for k in 0..NU {
                let lvl = u.env[k] * u.on[k];
                sc[base + 3 * k].set(pans[u.bank[k] as usize]);
                sc[base + 3 * k + 1].set(u.cents[k]);
                sc[base + 3 * k + 2].set(if u.amp[k] != 0.0 { lvl } else { 0.0 });
            }
        }
    }
    for b in 0..NB {
        sc[S_VOWEL + b].set(e.vowel_now[b]);
    }
    for (k, band) in e.formants.iter().enumerate() {
        sc[S_FORMANTS + 3 * k].set(band.f);
        sc[S_FORMANTS + 3 * k + 1].set(band.bw);
        sc[S_FORMANTS + 3 * k + 2].set(band.g);
    }
    for k in 0..5 {
        sc[S_METERS + k].set(e.meters[k]);
    }
    sc[S_DYN].set(e.dyn_now.max(0.0));
}

/// The parts of the screen.
pub struct Areas {
    pub vowel: R,
    pub curve: R,
    pub ensemble: R,
    pub meters: R,
}

pub fn areas(rect: R) -> Areas {
    let top = rect.y + 20.0;
    let h = rect.h - 38.0;
    let vw = 236.0;
    let mw = 150.0;
    let ew = rect.w - vw - mw - 48.0;
    Areas {
        vowel: R::new(rect.x + 12.0, top, vw, 18.0),
        curve: R::new(rect.x + 12.0, top + 28.0, vw, h - 28.0),
        ensemble: R::new(rect.x + 30.0 + vw, top, ew, h),
        meters: R::new(rect.right() - 12.0 - mw, top, mw, h),
    }
}

fn freq_x(a: &R, f: f32) -> f32 {
    let t = (f.max(F_LO) / F_LO).log2() / (F_HI / F_LO).log2();
    a.x + t.clamp(0.0, 1.0) * a.w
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
    let q = |x: f32| (x * 2.0).round() as i64 as u64;
    for i in 0..NS {
        let b = S_NOTES + i * NSTRIDE;
        if sc[b].get() < 0.5 {
            h = mix(h, i as u64);
            continue;
        }
        h = mix(h, (sc[b + 1].get() * 4.0) as u64);
        for v in 0..2 * NU {
            let lvl = sc[b + 2 + 3 * v + 2].get();
            if lvl <= 0.01 {
                continue;
            }
            h = mix(h, q(sc[b + 2 + 3 * v + 1].get()));
            h = mix(h, (lvl * 8.0) as u64);
            h = mix(h, (sc[b + 2 + 3 * v].get() * 50.0) as i64 as u64);
        }
    }
    for b in 0..NB {
        h = mix(h, (sc[S_VOWEL + b].get() * 60.0) as u64);
    }
    for k in 0..NBAND {
        h = mix(h, sc[S_FORMANTS + 3 * k].get() as u64 / 4);
        h = mix(h, (sc[S_FORMANTS + 3 * k + 2].get() * 50.0) as u64);
    }
    for k in 0..5 {
        let v = sc[S_METERS + k].get();
        h = mix(h, (20.0 * v.max(1e-6).log10()).round() as i64 as u64);
    }
    h = mix(h, shared.get(CHOIR_TYPE) as u64);
    h = mix(h, shared.get(ARTIC) as u64);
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
    label(c, a.vowel.x, "VOWEL");
    label(c, a.ensemble.x, "ENSEMBLE  SEAT AND PITCH");
    label(c, a.meters.x, "SECTIONS");
    // The vowel track: five stations.
    let v = a.vowel;
    c.line(
        v.x,
        v.bottom() - 2.0,
        v.right(),
        v.bottom() - 2.0,
        pal.lcd_on,
        0.25,
        1.0,
    );
    for (i, name) in VOWEL_NAMES.iter().enumerate() {
        let x = v.x + v.w * i as f32 / 4.0;
        c.line(
            x,
            v.bottom() - 6.0,
            x,
            v.bottom() + 1.0,
            pal.lcd_on,
            0.35,
            1.0,
        );
        let align = match i {
            0 => Align::Left,
            4 => Align::Right,
            _ => Align::Center,
        };
        c.text(Face::Mono, 7.0, x, v.y, align, pal.lcd_on, 0.55, name);
    }
    // The formant curve's grid.
    let f = a.curve;
    for (hz, t) in [
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
    ] {
        let x = freq_x(&f, hz);
        c.line(x, f.y, x, f.bottom(), pal.lcd_on, 0.08, 1.0);
        c.text(
            Face::Mono,
            7.0,
            x,
            f.bottom() + 3.0,
            Align::Center,
            pal.lcd_on,
            0.5,
            t,
        );
    }
    c.line(
        f.x,
        f.bottom(),
        f.right(),
        f.bottom(),
        pal.lcd_on,
        0.18,
        1.0,
    );
    // The ensemble chart: seats across, pitch up and down.
    let e = a.ensemble;
    c.rrect_stroke(e, 3.0, pal.lcd_on, 0.1, 1.0);
    c.line(
        e.x + 1.0,
        e.cy(),
        e.right() - 1.0,
        e.cy(),
        pal.lcd_on,
        0.12,
        1.0,
    );
    c.line(
        e.cx(),
        e.y + 1.0,
        e.cx(),
        e.bottom() - 1.0,
        pal.lcd_on,
        0.06,
        1.0,
    );
    for cents in [-30.0f32, 30.0] {
        let y = e.cy() - cents / CENTS * e.h * 0.5;
        c.line(e.x + 1.0, y, e.right() - 1.0, y, pal.lcd_on, 0.05, 1.0);
    }
    for (x, t, al) in [
        (e.x, "L", Align::Left),
        (e.cx(), "SEATS", Align::Center),
        (e.right(), "R", Align::Right),
    ] {
        c.text(Face::Mono, 7.0, x, e.bottom() + 3.0, al, pal.lcd_on, 0.5, t);
    }
    c.text(
        Face::Mono,
        7.0,
        e.x + 3.0,
        e.y + 3.0,
        Align::Left,
        pal.lcd_on,
        0.4,
        "+60 c",
    );
    c.text(
        Face::Mono,
        7.0,
        e.x + 3.0,
        e.bottom() - 11.0,
        Align::Left,
        pal.lcd_on,
        0.4,
        "-60 c",
    );
    // Meter wells and names.
    let m = a.meters;
    let lw = m.w / 5.0;
    for (k, name) in METER_NAMES.iter().enumerate() {
        let cx = m.x + lw * (k as f32 + 0.5);
        c.rrect(R::new(cx - 5.0, m.y, 10.0, m.h), 2.0, pal.lcd_on, 0.07);
        c.text(
            Face::Mono,
            7.0,
            cx,
            m.bottom() + 3.0,
            Align::Center,
            pal.lcd_on,
            0.5,
            name,
        );
    }
}

pub fn draw(_id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    if sc.len() < SLOTS {
        return;
    }
    let a = areas(rect);
    let choir_on = shared.get(CHOIR) > 0.0;
    // ---- vowel markers, one per part
    let v = a.vowel;
    if choir_on {
        for b in 0..NB {
            let x = v.x + v.w * (sc[S_VOWEL + b].get() / 4.0).clamp(0.0, 1.0);
            let y = v.bottom() - 2.0;
            let r = if b == 0 { 5.0 } else { 3.5 };
            c.polygon(
                &[(x, y - r), (x + 0.7 * r, y), (x, y + r), (x - 0.7 * r, y)],
                if b == 0 { pal.accent } else { pal.lcd_on },
                if b == 0 { 1.0 } else { 0.5 },
            );
        }
        // ---- the formant curve of the first part
        let mut bands = [Band::default(); NBAND];
        let mut count = 0;
        for k in 0..NBAND {
            let f = sc[S_FORMANTS + 3 * k].get();
            if f > 0.0 {
                bands[count] = Band {
                    f,
                    bw: sc[S_FORMANTS + 3 * k + 1].get(),
                    g: sc[S_FORMANTS + 3 * k + 2].get(),
                };
                count += 1;
            }
        }
        if count > 0 {
            let f = a.curve;
            let mut pts = [(0.0f32, 0.0f32); 72];
            for (i, p) in pts.iter_mut().enumerate() {
                let t = i as f32 / 71.0;
                let hz = F_LO * (F_HI / F_LO).powf(t);
                let g = Bank::response(&bands[..count], 0.03, hz);
                let db = 20.0 * g.max(1e-4).log10();
                let y = f.bottom() - ((db + 36.0) / 48.0).clamp(0.0, 1.0) * f.h;
                *p = (f.x + t * f.w, y);
            }
            c.polyline(&pts, pal.lcd_on, 0.9, 1.4);
        }
    } else {
        c.text(
            Face::Mono,
            8.0,
            a.curve.cx(),
            a.curve.cy() - 4.0,
            Align::Center,
            pal.lcd_on,
            0.4,
            "CHOIR OFF",
        );
    }
    // ---- ensemble dots
    let e = a.ensemble.shrink(4.0);
    let mut keys = [f32::MAX; NS];
    for i in 0..NS {
        let b = S_NOTES + i * NSTRIDE;
        if sc[b].get() < 0.5 {
            continue;
        }
        keys[i] = sc[b + 1].get();
        for v in 0..2 * NU {
            let o = b + 2 + 3 * v;
            let lvl = sc[o + 2].get();
            if lvl <= 0.01 {
                continue;
            }
            let strings = v >= NU;
            let k = v % NU;
            // Spread the voices of one seat a little so they all show.
            let jitter = (k as f32 - 3.5) * 0.022 + if strings { 0.011 } else { 0.0 };
            let x = e.cx() + (sc[o].get() + jitter).clamp(-1.0, 1.0) * e.w * 0.5;
            let cents = sc[o + 1].get().clamp(-CENTS, CENTS);
            let y = e.cy() - cents / CENTS * e.h * 0.5;
            let s = 2.0 + 2.0 * lvl.min(1.0);
            if strings {
                c.rect(R::new(x - s * 0.5, y - s, s, 2.0 * s), pal.accent, 0.85);
            } else {
                c.rect(
                    R::new(x - s * 0.5, y - s * 0.5, s, s),
                    pal.lcd_on,
                    0.5 + 0.5 * lvl,
                );
            }
        }
    }
    // The sounding notes, top right of the ensemble.
    keys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut names = String::new();
    for (shown, k) in keys.iter().filter(|k| **k < f32::MAX).enumerate() {
        if shown == 5 {
            names.push_str(" +");
            break;
        }
        if !names.is_empty() {
            names.push(' ');
        }
        let k = k.round().clamp(0.0, 127.0) as usize;
        names.push_str(NOTE_NAMES[k % 12]);
        names.push_str(&format!("{}", k as i32 / 12 - 1));
    }
    if !names.is_empty() {
        c.text(
            Face::Mono,
            8.0,
            a.ensemble.right(),
            rect.y + 5.0,
            Align::Right,
            pal.lcd_on,
            0.9,
            &names,
        );
    }
    // The choir type and the bowing, under the vowel track title.
    let ct = (shared.get(CHOIR_TYPE).round() as usize).min(CHOIR_TYPES.len() - 1);
    let ar = (shared.get(ARTIC).round() as usize).min(ARTICULATIONS.len() - 1);
    let info = format!(
        "{}  {}",
        CHOIR_TYPES[ct].to_uppercase(),
        ARTICULATIONS[ar].to_uppercase()
    );
    c.text(
        Face::Mono,
        8.0,
        a.vowel.right(),
        rect.y + 5.0,
        Align::Right,
        pal.lcd_on,
        0.75,
        &info,
    );
    // ---- section meters
    let m = a.meters;
    let lw = m.w / 5.0;
    for k in 0..5 {
        let v = sc[S_METERS + k].get();
        let db = 20.0 * v.max(1e-6).log10();
        let t = ((db + 60.0) / 54.0).clamp(0.0, 1.0);
        if t <= 0.0 {
            continue;
        }
        let cx = m.x + lw * (k as f32 + 0.5);
        let hgt = t * m.h;
        let col = match k {
            1 => pal.accent,
            4 => pal.lcd_dim,
            _ => pal.lcd_on,
        };
        c.rrect(R::new(cx - 4.0, m.bottom() - hgt, 8.0, hgt), 2.0, col, 0.85);
    }
    // Dynamics as a thin bar along the top of the meters.
    let d = sc[S_DYN].get().clamp(0.0, 1.0);
    if d > 0.0 {
        c.rect(R::new(m.x, m.y - 6.0, m.w * d, 2.0), pal.warn, 0.8);
    }
}

/// Hover help for the screen.
pub fn help(x: f32, y: f32, rect: R) -> Option<String> {
    let a = areas(rect);
    let t = |s: &str| Some(s.to_string());
    if a.vowel.grow(4.0).contains(x, y) {
        return t("Vowel each choir part sings now");
    }
    if a.curve.grow(6.0).contains(x, y) {
        return t("Formants of the first choir part");
    }
    if a.ensemble.grow(6.0).contains(x, y) {
        return t("Singers (dots) and players (bars)");
    }
    if a.meters.grow(4.0).contains(x, y) || (y > a.meters.bottom() && x >= a.meters.x - 4.0) {
        let lw = a.meters.w / 5.0;
        let k = (((x - a.meters.x) / lw).max(0.0) as usize).min(4);
        return t(match k {
            0 => "Level of the choir now",
            1 => "Level of the strings now",
            2 => "Level of the brass now",
            3 => "Level of the texture now",
            _ => "Level of the hall now",
        });
    }
    if y < a.vowel.y {
        if x < a.ensemble.x {
            return t("Choir type and bowing");
        }
        if x < a.meters.x {
            return t("The notes sounding now");
        }
        return t("Dynamics (the mod wheel)");
    }
    if x < a.ensemble.x {
        return t("Formants of the first choir part");
    }
    None
}

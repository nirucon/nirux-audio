//! The loop screen: the loop as a ring of tape with the head going round,
//! the same loop unrolled (what was captured, faint, and what the last
//! pass played over it, with the flakes), and the wear: how far the loop
//! has gone, the passes, the time left to a ghost.
use crate::engine::scope;
use crate::keep::WAVE;
use crate::params::*;
use crate::wear::{flakes, Flake, CHARACTERS, MAX_FLAKES};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

pub const SCREEN: u32 = 0;
pub const RECT: R = R::new(16.0, 62.0, 828.0, 196.0);

struct Areas {
    ring: (f32, f32, f32),
    strip: R,
    meter: R,
}

fn areas(r: R) -> Areas {
    Areas {
        ring: (r.x + 104.0, r.y + 104.0, 70.0),
        strip: R::new(r.x + 216.0, r.y + 30.0, 440.0, 122.0),
        meter: R::new(r.x + 690.0, r.y + 30.0, 124.0, 150.0),
    }
}

const PHASES: [&str; 4] = ["EMPTY", "ARMED", "RECORDING", "PLAYING"];

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100_0000_01b3)
}

pub fn look(_id: u32, shared: &Shared) -> u64 {
    let sc = &shared.scope;
    if sc.len() < scope::END {
        return 0;
    }
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for s in [
        scope::PHASE,
        scope::PASS,
        scope::RUN,
        scope::PRINTED,
        scope::CHAR,
    ] {
        h = mix(h, sc[s].get() as u64);
    }
    h = mix(h, (sc[scope::HEAD].get() * 600.0) as u64);
    h = mix(h, (sc[scope::DECAY].get() * 1000.0) as u64);
    h = mix(h, (sc[scope::REC].get() * 300.0) as u64);
    h = mix(h, sc[scope::LEFT_S].get() as u64);
    h = mix(h, (sc[scope::LEN_S].get() * 100.0) as u64);
    for k in (0..WAVE).step_by(3) {
        h = mix(h, (sc[scope::WAVE_NOW + k].get() * 200.0) as u64);
        h = mix(h, (sc[scope::ORIG + k].get() * 200.0) as u64);
    }
    let v = shared.get(FLAKING);
    h = mix(h, v as u64);
    h
}

pub fn draw_background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rrect(rect, 6.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect.shrink(0.5), 6.0, pal.lcd_on, 0.12, 1.0);
    let a = areas(rect);
    let ty = rect.y + 8.0;
    let label = |c: &mut Canvas, x: f32, t: &str| {
        c.text(Face::Mono, 8.0, x, ty, Align::Left, pal.lcd_on, 0.55, t);
    };
    label(c, rect.x + 12.0, "THE LOOP");
    label(
        c,
        a.strip.x,
        "WHAT WAS CAPTURED  /  WHAT THE LAST PASS PLAYED",
    );
    label(c, a.meter.x, "WEAR");
    let (cx, cy, rad) = a.ring;
    c.ring(cx, cy, rad, pal.lcd_on, 0.10, 1.0);
    c.ring(cx, cy, rad - 22.0, pal.lcd_on, 0.06, 1.0);
    // The strip's frame and its middle line.
    let s = a.strip;
    c.rrect_stroke(s, 3.0, pal.lcd_on, 0.1, 1.0);
    c.line(s.x, s.cy(), s.right(), s.cy(), pal.lcd_on, 0.06, 1.0);
    for k in 1..8 {
        let x = s.x + s.w * k as f32 / 8.0;
        c.line(x, s.y + 1.0, x, s.bottom() - 1.0, pal.lcd_on, 0.04, 1.0);
    }
    // The wear meter's well and its marks.
    let m = a.meter;
    let well = R::new(m.x, m.y, 18.0, m.h);
    c.rrect(well, 3.0, pal.lcd_on, 0.07);
    for (t, txt) in [(0.0, "NEW"), (0.5, "WORN"), (1.0, "GHOST")] {
        let y = m.bottom() - t * m.h;
        c.line(m.x + 20.0, y, m.x + 26.0, y, pal.lcd_on, 0.35, 1.0);
        c.text(
            Face::Mono,
            7.0,
            m.x + 29.0,
            y - 4.0,
            Align::Left,
            pal.lcd_on,
            0.5,
            txt,
        );
    }
}

fn clock(s: f32) -> String {
    let s = s.max(0.0).round() as u32;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// The flakes the engine plays now (the same pure function).
fn flake_map(shared: &Shared, out: &mut [Flake; MAX_FLAKES]) -> usize {
    let sc = &shared.scope;
    let ch = (sc[scope::CHAR].get() as usize).min(CHARACTERS.len() - 1);
    flakes(
        &CHARACTERS[ch],
        sc[scope::SEED].get() as u32,
        sc[scope::LEN_S].get(),
        sc[scope::DECAY].get(),
        (shared.get(FLAKING) / 100.0).clamp(0.0, 2.0),
        out,
    )
}

pub fn draw(_id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    if sc.len() < scope::END {
        return;
    }
    let a = areas(rect);
    let phase = (sc[scope::PHASE].get() as usize).min(3);
    let head = sc[scope::HEAD].get().clamp(0.0, 1.0);
    let decay = sc[scope::DECAY].get().clamp(0.0, 1.0);
    let passes = sc[scope::PASS].get() as u32;
    let len_s = sc[scope::LEN_S].get();
    let has_loop = phase == 3 || (phase == 1 && len_s > 0.0 && sc[scope::ORIG].get() > 0.0);
    let on = pal.lcd_on;
    let mut map = [Flake::default(); MAX_FLAKES];
    let nmap = if phase == 3 {
        flake_map(shared, &mut map)
    } else {
        0
    };
    // The scale of the pictures: the loudest column of the capture.
    let mut top = 1e-4f32;
    for k in 0..WAVE {
        top = top.max(sc[scope::ORIG + k].get());
    }
    let scale = |v: f32| (v / top).clamp(0.0, 1.0).sqrt();
    // ---- the ring
    let (cx, cy, rad) = a.ring;
    let tau = std::f32::consts::TAU;
    let ang = |t: f32| -std::f32::consts::FRAC_PI_2 + tau * t;
    if has_loop || phase == 2 {
        for k in 0..WAVE {
            let t = (k as f32 + 0.5) / WAVE as f32;
            let (sn, cs) = ang(t).sin_cos();
            let o = scale(sc[scope::ORIG + k].get());
            let w = scale(sc[scope::WAVE_NOW + k].get());
            // What was captured, faint, outward; what plays, bright, inward.
            let r0 = rad + 2.0;
            let r1 = rad + 2.0 + 14.0 * o;
            c.line(
                cx + cs * r0,
                cy + sn * r0,
                cx + cs * r1,
                cy + sn * r1,
                on,
                0.28,
                1.4,
            );
            let r2 = rad - 1.0;
            let r3 = rad - 1.0 - 19.0 * w;
            c.line(
                cx + cs * r2,
                cy + sn * r2,
                cx + cs * r3,
                cy + sn * r3,
                on,
                0.85,
                1.6,
            );
        }
        // Flakes as gaps in the oxide.
        for f in &map[..nmap] {
            let w = (f.width * tau).max(0.02);
            let a0 = ang(f.at) - 0.5 * w;
            c.arc(cx, cy, rad, a0, a0 + w, pal.warn, 0.35 + 0.6 * f.depth, 4.0);
        }
    }
    if phase == 2 {
        // The recording winds on.
        let t = sc[scope::REC].get().clamp(0.0, 1.0);
        c.arc(cx, cy, rad + 22.0, ang(0.0), ang(t), pal.warn, 0.9, 2.5);
    }
    if phase == 3 {
        // The head.
        let (sn, cs) = ang(head).sin_cos();
        c.line(
            cx + cs * (rad - 26.0),
            cy + sn * (rad - 26.0),
            cx + cs * (rad + 20.0),
            cy + sn * (rad + 20.0),
            pal.accent,
            0.95,
            2.0,
        );
        c.circle(
            cx + cs * (rad + 22.0),
            cy + sn * (rad + 22.0),
            3.0,
            pal.accent,
            1.0,
        );
    }
    // In the middle: the passes and the state.
    let big = if phase == 3 {
        format!("{passes}")
    } else {
        "-".to_string()
    };
    c.text(
        Face::Mono,
        22.0,
        cx,
        cy - 18.0,
        Align::Center,
        on,
        0.95,
        &big,
    );
    c.text(
        Face::Mono,
        7.0,
        cx,
        cy + 8.0,
        Align::Center,
        on,
        0.6,
        if phase == 3 { "PASSES" } else { "" },
    );
    let run = sc[scope::RUN].get() > 0.5;
    let state = match phase {
        3 if !run => "WAITING",
        p => PHASES[p],
    };
    c.text(
        Face::Mono,
        8.0,
        cx,
        cy + 22.0,
        Align::Center,
        if phase == 2 { pal.warn } else { on },
        0.85,
        state,
    );
    // ---- the unrolled loop
    let s = a.strip;
    if has_loop || phase == 2 {
        let bw = s.w / WAVE as f32;
        for k in 0..WAVE {
            let x = s.x + k as f32 * bw;
            let o = scale(sc[scope::ORIG + k].get()) * (s.h * 0.5 - 4.0);
            c.rect(R::new(x, s.cy() - o, bw.max(1.0), 2.0 * o), on, 0.16);
            if phase == 3 {
                let w = scale(sc[scope::WAVE_NOW + k].get()) * (s.h * 0.5 - 4.0);
                c.rect(
                    R::new(x + bw * 0.2, s.cy() - w, (bw * 0.6).max(1.0), 2.0 * w),
                    on,
                    0.85,
                );
            }
        }
        for f in &map[..nmap] {
            let x = s.x + f.at * s.w;
            let w = (f.width * s.w).max(1.5);
            c.rect(
                R::new(x - 0.5 * w, s.bottom() - 6.0, w, 4.0),
                pal.warn,
                0.4 + 0.6 * f.depth,
            );
        }
        if phase == 3 {
            let x = s.x + head * s.w;
            c.line(x, s.y + 2.0, x, s.bottom() - 2.0, pal.accent, 0.9, 1.5);
        } else if phase == 2 {
            let x = s.x + sc[scope::REC].get().clamp(0.0, 1.0) * s.w;
            c.line(x, s.y + 2.0, x, s.bottom() - 2.0, pal.warn, 0.9, 1.5);
        }
    } else {
        c.text(
            Face::Mono,
            9.0,
            s.cx(),
            s.cy() - 6.0,
            Align::Center,
            on,
            0.5,
            "PRESS CAPTURE OR PLAY THE TRANSPORT",
        );
    }
    let len_txt = if len_s > 0.0 {
        format!("{len_s:.2} s")
    } else {
        String::new()
    };
    c.text(
        Face::Mono,
        7.0,
        s.x,
        s.bottom() + 4.0,
        Align::Left,
        on,
        0.5,
        "0",
    );
    c.text(
        Face::Mono,
        7.0,
        s.right(),
        s.bottom() + 4.0,
        Align::Right,
        on,
        0.5,
        &len_txt,
    );
    let ch = (sc[scope::CHAR].get() as usize).min(CHARACTER_NAMES.len() - 1);
    let mut info = CHARACTER_NAMES[ch].to_uppercase();
    if sc[scope::PRINTED].get() > 0.5 {
        info.push_str("  ·  PRINTED");
    }
    c.text(
        Face::Mono,
        8.0,
        s.cx(),
        s.bottom() + 16.0,
        Align::Center,
        on,
        0.7,
        &info,
    );
    // ---- the wear meter
    let m = a.meter;
    let fill = m.h * decay;
    c.rrect(
        R::new(m.x + 2.0, m.bottom() - fill, 14.0, fill.max(0.0)),
        2.0,
        if decay > 0.85 { pal.warn } else { on },
        0.85,
    );
    let pct = format!("{:.0} %", decay * 100.0);
    c.text(
        Face::Mono,
        16.0,
        m.right(),
        m.y + 34.0,
        Align::Right,
        on,
        0.95,
        &pct,
    );
    let left = sc[scope::LEFT_S].get();
    let (l1, l2) = if phase != 3 {
        (String::new(), String::new())
    } else if decay >= 0.999 {
        ("A GHOST".to_string(), String::new())
    } else if left > 0.0 && run {
        ("GHOST IN".to_string(), clock(left))
    } else if left > 0.0 {
        ("PAUSED".to_string(), clock(left))
    } else {
        ("HELD".to_string(), String::new())
    };
    c.text(
        Face::Mono,
        8.0,
        m.right(),
        m.y + 64.0,
        Align::Right,
        on,
        0.7,
        &l1,
    );
    c.text(
        Face::Mono,
        12.0,
        m.right(),
        m.y + 76.0,
        Align::Right,
        on,
        0.9,
        &l2,
    );
    let lvl = sc[scope::LEVEL_DB].get();
    if phase == 3 {
        c.text(
            Face::Mono,
            7.0,
            m.right(),
            m.y + 104.0,
            Align::Right,
            on,
            0.6,
            &format!("LEVEL {lvl:+.1} dB"),
        );
    }
}

pub fn help(x: f32, y: f32, rect: R) -> Option<String> {
    let a = areas(rect);
    let (cx, cy, rad) = a.ring;
    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    if d < rad + 30.0 {
        return Some("The loop: worn spots in red, the head going round".into());
    }
    if a.strip.contains(x, y) {
        return Some("Faint: as captured. Bright: the last pass".into());
    }
    if a.meter.grow(8.0).contains(x, y) {
        return Some("How worn the loop is, and the time left".into());
    }
    None
}

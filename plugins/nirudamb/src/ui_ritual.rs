//! The RITUAL page (the arc, what comes next, the fades) and the KEY
//! display, plus the RITUAL line of the app's LIVE page.
use crate::damb::scope;
use crate::harmony::{degree_name, Scale, MODES, MODE_STEPS};
use crate::params::*;
use crate::ritual::{arc_level, phase_name, PULSE_T, TARGETS};
use crate::ui::{edit, mono, txt, INK, INK_DIM, SLOT};
use crate::ui2::{CH_COLORS, PULSE_COLOR};
use niruaudio::gui::canvas::{Align, Canvas, R};
use niruaudio::gui::keys::KeyEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::theme::Rgb;
use niruaudio::shared::{AtomicF32, Shared};

pub const RITUAL: u32 = 40;
pub const KEY_INFO: u32 = 41;

/// "4:12" from seconds.
pub fn clock(s: f32) -> String {
    let s = s.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn on(sc: &[AtomicF32]) -> bool {
    sc.len() >= scope::END && sc[scope::RIT_ON].get() > 0.5
}

/// What RITUAL does next, in a few words ("SCENE 3, CH 2 IN, CH 5 OUT"),
/// or None when nothing is planned.
pub fn next_words(sc: &[AtomicF32]) -> Option<String> {
    if !on(sc) || sc[scope::RIT_NEXT].get() < 0.0 {
        return None;
    }
    let mut w: Vec<String> = Vec::new();
    let s = sc[scope::RIT_NEXT_SCENE].get() as usize;
    if s > 0 {
        w.push(format!("SCENE {s}"));
    }
    let name = |i: usize| {
        if i == PULSE_T {
            "PULSE".to_string()
        } else {
            format!("CH {}", i + 1)
        }
    };
    let ins = sc[scope::RIT_NEXT_IN].get() as u32;
    let outs = sc[scope::RIT_NEXT_OUT].get() as u32;
    for i in 0..TARGETS {
        if ins >> i & 1 == 1 {
            w.push(format!("{} IN", name(i)));
        }
    }
    for i in 0..TARGETS {
        if outs >> i & 1 == 1 {
            w.push(format!("{} OUT", name(i)));
        }
    }
    let now = sc[scope::KEY_SHIFT].get() as i32 - 16;
    let next = sc[scope::RIT_NEXT_SHIFT].get() as i32 - 16;
    if next != now {
        w.push(format!("HARMONY {}", degree_name(next as i8)));
    }
    if w.is_empty() {
        return None;
    }
    Some(w.join(", "))
}

/// The RITUAL line of the LIVE page: "RITUAL 4:12 / 20:00  RISING   NEXT
/// 0:13: SCENE 3, CH 2 IN" (lit), or how to start it.
pub fn live_text(sc: &[AtomicF32], v: &[f32], app: bool) -> (String, bool) {
    if sc.len() < scope::END {
        return (String::new(), false);
    }
    if v[R_ON] < 0.5 {
        return (
            if app {
                "RITUAL OFF   R: LET IT PLAY ON ITS OWN".into()
            } else {
                "RITUAL OFF".into()
            },
            false,
        );
    }
    if !on(sc) {
        return ("RITUAL WAITS FOR THE TRANSPORT".into(), true);
    }
    let pos = sc[scope::RIT_POS].get();
    let len = sc[scope::RIT_LEN].get();
    let arc = (v[R_ARC] as usize).min(R_ARCS.len() - 1);
    let u = if len > 0.0 { (pos / len) as f64 } else { 0.0 };
    let mut t = format!(
        "RITUAL {} / {}  {}",
        clock(pos),
        clock(len),
        phase_name(arc, u)
    );
    let hold = sc[scope::RIT_HOLD].get();
    if hold > 0.5 {
        t.push_str(&format!("   YOUR HAND {}", clock(hold)));
    }
    if let Some(n) = next_words(sc) {
        t.push_str(&format!(
            "   NEXT {}: {n}",
            clock(sc[scope::RIT_NEXT].get())
        ));
    }
    (t, true)
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let sc = &shared.scope;
    if sc.len() < scope::END {
        return 0;
    }
    let mut h: u64 = 1469598103934665603;
    let mut add = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(1099511628211);
    };
    for id in [
        R_ON,
        R_LENGTH,
        R_ACTIVITY,
        R_ARC,
        R_SEED,
        R_PLAY,
        R_END,
        K_ON,
        K_ROOT,
        K_MODE,
        K_CHORD,
        K_DRIFT,
        REG_OWN,
        REG_AMOUNT,
        REG_UNIT,
        REG_CEIL,
        REG_FLOOR,
        R_SINK,
        R_SINK_ARCS,
    ] {
        add(shared.get(id).to_bits() as u64);
    }
    for c in 0..CHANNELS {
        add(shared.get(ch(c, C_MUTE)) as u64);
    }
    add(shared.get(P_MUTE) as u64);
    for s in [
        scope::RIT_ON,
        scope::RIT_NEXT_SCENE,
        scope::RIT_NEXT_IN,
        scope::RIT_NEXT_OUT,
        scope::KEY_SHIFT,
        scope::RIT_NEXT_SHIFT,
        scope::RIT_ROOT,
        scope::REG_DEF_AMOUNT,
        scope::REG_DEF_UNIT,
        scope::REG_DEF_CEIL,
        scope::REG_DEF_FLOOR,
        scope::REG_SINK_NOW,
    ] {
        add(sc[s].get() as u64);
    }
    if id == RITUAL {
        // The playhead moves a pixel every second or so; times by the
        // second; the fades by the percent.
        add(sc[scope::RIT_POS].get() as u64);
        add(sc[scope::RIT_NEXT].get().max(-1.0) as i64 as u64);
        add(sc[scope::RIT_HOLD].get() as u64);
        for i in 0..TARGETS {
            add((sc[scope::RIT_GAIN + i].get() * 100.0) as u64);
        }
    }
    h
}

/// The RITUAL page's display: the arc with the playhead, what comes next
/// and the fade on each channel.
pub fn draw(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    if sc.len() < scope::END {
        return;
    }
    let v = shared.snapshot();
    let running = on(sc);
    let lit = if running { pal.accent } else { INK_DIM };
    c.rrect(r, 6.0, SLOT, 0.9);
    c.rrect_stroke(r, 6.0, Rgb::WHITE, 0.05, 1.0);
    txt(c, r.x + 16.0, r.y + 30.0, 20.0, Align::Left, lit, "RITUAL");
    let arc = (v[R_ARC] as usize).min(R_ARCS.len() - 1);
    let len_s = R_LENGTH_MIN[(v[R_LENGTH] as usize).min(R_LENGTH_MIN.len() - 1)] as f32 * 60.0;
    let pos = sc[scope::RIT_POS].get();
    let u = (pos / len_s.max(1.0)) as f64;
    let status = if v[R_ON] < 0.5 {
        "OFF: THE SWITCH ON THE RIGHT (OR R) STARTS IT".to_string()
    } else if !running {
        "ON: WAITING FOR THE TRANSPORT".to_string()
    } else {
        format!("{} / {}   {}", clock(pos), clock(len_s), phase_name(arc, u))
    };
    mono(
        c,
        r.right() - 16.0,
        r.y + 28.0,
        11.0,
        Align::Right,
        INK,
        &status,
    );
    // The arc.
    let a = R::new(r.x + 16.0, r.y + 44.0, r.w - 32.0, 132.0);
    c.rrect(a, 3.0, Rgb(8, 8, 9), 1.0);
    for k in 1..4 {
        let y = a.bottom() - a.h * k as f32 / 4.0;
        c.line(a.x, y, a.right(), y, Rgb::WHITE, 0.05, 1.0);
    }
    for k in 1..4 {
        let x = a.x + a.w * k as f32 / 4.0;
        c.line(x, a.y, x, a.bottom(), Rgb::WHITE, 0.04, 1.0);
    }
    let pts: Vec<(f32, f32)> = (0..=160)
        .map(|i| {
            let uu = i as f64 / 160.0;
            (
                a.x + a.w * uu as f32,
                a.bottom() - 6.0 - (a.h - 12.0) * arc_level(arc, uu),
            )
        })
        .collect();
    if running {
        // What has been played: filled under the curve.
        let upto = (u.clamp(0.0, 1.0) * 160.0) as usize;
        if upto > 0 {
            let mut poly = pts[..=upto].to_vec();
            poly.push((pts[upto].0, a.bottom()));
            poly.push((a.x, a.bottom()));
            c.polygon(&poly, pal.accent, 0.16);
        }
    }
    c.polyline(&pts, lit, if running { 1.0 } else { 0.55 }, 2.0);
    if running {
        let x = a.x + a.w * u.clamp(0.0, 1.0) as f32;
        let y = a.bottom() - 6.0 - (a.h - 12.0) * arc_level(arc, u.min(1.0));
        c.line(x, a.y, x, a.bottom(), INK, 0.6, 1.0);
        c.circle(x, y, 4.5, pal.accent, 1.0);
        c.ring(x, y, 7.0, pal.accent, 0.4, 1.5);
    }
    mono(
        c,
        a.x + 4.0,
        a.bottom() + 14.0,
        9.0,
        Align::Left,
        INK_DIM,
        "0:00",
    );
    mono(
        c,
        a.cx(),
        a.bottom() + 14.0,
        9.0,
        Align::Center,
        INK_DIM,
        &format!("{}  {}", R_ARCS[arc].to_uppercase(), clock(len_s * 0.5)),
    );
    mono(
        c,
        a.right() - 4.0,
        a.bottom() + 14.0,
        9.0,
        Align::Right,
        INK_DIM,
        &clock(len_s),
    );
    // What comes next.
    let next = if !running {
        "Turn RITUAL on: it moves through this patch's scenes, fades".to_string()
    } else if sc[scope::RIT_HOLD].get() > 0.5 {
        format!(
            "Your hand comes first: RITUAL waits {}",
            clock(sc[scope::RIT_HOLD].get())
        )
    } else {
        match next_words(sc) {
            Some(w) => format!("Next in {}: {}", clock(sc[scope::RIT_NEXT].get()), w),
            None => format!(
                "Next phrase in {}: no change planned",
                clock(sc[scope::RIT_NEXT].get().max(0.0))
            ),
        }
    };
    txt(
        c,
        r.x + 16.0,
        a.bottom() + 36.0,
        12.0,
        Align::Left,
        INK,
        &next,
    );
    if !running {
        txt(
            c,
            r.x + 16.0,
            a.bottom() + 52.0,
            12.0,
            Align::Left,
            INK,
            "channels in and out and moves the harmony over a long arc.",
        );
    }
    // The fades: one bar per channel and PULSE.
    let y0 = a.bottom() + 66.0;
    let bh = r.bottom() - 26.0 - y0;
    let bw = (r.w - 32.0) / TARGETS as f32;
    for i in 0..TARGETS {
        let x = r.x + 16.0 + bw * i as f32;
        let g = if running {
            sc[scope::RIT_GAIN + i].get().clamp(0.0, 1.0)
        } else {
            1.0
        };
        let muted = if i == PULSE_T {
            v[P_MUTE] > 0.5
        } else {
            v[ch(i, C_MUTE)] > 0.5
        };
        let col = if i == PULSE_T {
            PULSE_COLOR
        } else {
            CH_COLORS[i]
        };
        let slot = R::new(x + bw * 0.2, y0, bw * 0.6, bh.max(8.0));
        c.rrect(slot, 2.0, Rgb(8, 8, 9), 1.0);
        let fill = R::new(slot.x, slot.bottom() - slot.h * g, slot.w, slot.h * g);
        c.rrect(fill, 2.0, col, if muted { 0.25 } else { 0.85 });
        let label = if i == PULSE_T {
            "PULSE".to_string()
        } else {
            format!("CH {}", i + 1)
        };
        mono(
            c,
            slot.cx(),
            r.bottom() - 10.0,
            9.0,
            Align::Center,
            if muted { INK_DIM } else { INK },
            &label,
        );
    }
}

/// The scale's notes as names ("D  D#  F  G  A  A#  C").
pub fn scale_names(s: &Scale) -> String {
    MODE_STEPS[s.mode]
        .iter()
        .map(|st| ROOTS[(s.root as usize + *st as usize) % 12])
        .collect::<Vec<_>>()
        .join("  ")
}

/// The KEY display: the scale, a two-octave strip with its notes lit, the
/// drift.
pub fn draw_key(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    let v = shared.snapshot();
    let key_on = v[K_ON] as usize;
    let s = Scale::new(v[K_ROOT] as usize, v[K_MODE] as usize);
    let lit = key_on > 0 || (v[R_ON] > 0.5 && v[R_PLAY] as usize > 0);
    c.rrect(r, 4.0, SLOT, 0.9);
    let title = format!(
        "{} {}",
        ROOTS[s.root as usize],
        MODES[s.mode].to_uppercase()
    );
    txt(
        c,
        r.x + 10.0,
        r.y + 20.0,
        16.0,
        Align::Left,
        if lit { pal.accent } else { INK_DIM },
        &title,
    );
    let state = match key_on {
        1 => "KEY ON: OFF-SCALE KEYS SNAP",
        2 => "KEY ON: OFF-SCALE KEYS ARE LEFT OUT",
        _ if lit => "KEY OFF: ONLY RITUAL'S NOTES USE IT",
        _ => "KEY OFF: EVERY KEY PLAYS AS IT IS",
    };
    mono(c, r.x + 10.0, r.y + 34.0, 9.0, Align::Left, INK_DIM, state);
    mono(
        c,
        r.x + 10.0,
        r.y + 48.0,
        10.0,
        Align::Left,
        INK,
        &scale_names(&s),
    );
    // Two octaves from the root, scale notes lit, the root brighter.
    let strip = R::new(r.x + 10.0, r.y + 54.0, r.w - 20.0, 22.0);
    let n = 25;
    let w = strip.w / n as f32;
    let shift = sc
        .get(scope::KEY_SHIFT)
        .map(|x| x.get() as i32 - 16)
        .unwrap_or(0);
    let home = s.note(s.degree(s.root as i32) + shift);
    for i in 0..n {
        let note = s.root as i32 + i;
        let x = strip.x + w * i as f32;
        let k = R::new(x + 1.0, strip.y, w - 2.0, strip.h);
        let black = matches!((note % 12 + 12) % 12, 1 | 3 | 6 | 8 | 10);
        let base = if black {
            Rgb(24, 23, 22)
        } else {
            Rgb(58, 55, 51)
        };
        c.rrect(k, 2.0, base, 1.0);
        if s.contains(note) {
            let root = (note - home) % 12 == 0;
            c.rrect(
                k.shrink(3.0),
                2.0,
                if root { pal.accent } else { INK },
                if lit { 0.85 } else { 0.3 },
            );
        }
    }
    // REGISTER (0.23): the register in force, its range, whose it is,
    // and what RITUAL's sink and DESCENT take off it now.
    mono(
        c,
        r.x + 10.0,
        r.y + 92.0,
        9.5,
        Align::Left,
        if v[REG_OWN] > 0.5 { pal.accent } else { INK },
        &register_line(sc, &v),
    );
    let drift = v[K_DRIFT];
    let chord = (v[K_CHORD] as usize).min(CHORDS.len() - 1);
    let line = format!(
        "CHORD {}   DRIFT {}   NOW {}",
        CHORDS[chord].to_uppercase(),
        if drift > 0.0 {
            format!("{drift:.0} %")
        } else {
            "OFF".into()
        },
        degree_name(shift as i8)
    );
    mono(
        c,
        r.x + 10.0,
        r.bottom() - 8.0,
        9.5,
        Align::Left,
        INK_DIM,
        &line,
    );
}

/// "REGISTER -3 ST  C1 TO E4  APP" and, while they act, RITUAL's sink and
/// DESCENT's steps ("NOW -2 STEPS").
pub fn register_line(sc: &[AtomicF32], v: &[f32]) -> String {
    let d = crate::register::base(v, crate::register::Defaults::from_scope(sc));
    let names = &crate::names::NOTE_NAMES;
    let mut t = format!(
        "REGISTER {}  {} TO {}  {}",
        crate::register::amount_text(d.amount, d.unit),
        names[d.floor as usize],
        names[d.ceil as usize],
        if v[REG_OWN] > 0.5 { "OWN" } else { "APP" }
    );
    let extra = sc
        .get(scope::REG_SINK_NOW)
        .map(|x| x.get() as i32)
        .unwrap_or(0);
    if extra != 0 {
        t.push_str(&format!("  NOW {extra:+} STEPS"));
    }
    t
}

pub fn help(id: u32, x: f32, y: f32, r: R) -> Option<String> {
    let _ = (x, y, r);
    Some(
        match id {
            RITUAL => "RITUAL: the arc, where it is, what changes next and each channel's fade",
            _ => "KEY: the scale every channel, PULSE and the keyboard follow; REGISTER: the notes' move and range in force",
        }
        .into(),
    )
}

fn step(shared: &Shared, id: usize, dir: i32) {
    let p = &PARAMS[id];
    let n = p.steps().max(2) as i32;
    let cur = shared.get(id) - p.min;
    let next = (cur as i32 + dir).rem_euclid(n);
    edit(shared, id, p.min + next as f32);
}

fn nudge(shared: &Shared, id: usize, by: f32) {
    let p = &PARAMS[id];
    edit(shared, id, (shared.get(id) + by).clamp(p.min, p.max));
}

/// Keys of the RITUAL page (KEYS off): R on/off, A arc, L length, - and
/// = activity, S seed, Y plays, E end; K key, O root (Shift: down), M mode
/// (Shift: back), C chord, D drift (Shift: less); G register down (Shift:
/// up; takes the app's default as the patch's own first), U unit.
pub fn key(ev: &KeyEvent, shared: &Shared, page_ritual: bool) -> bool {
    if ev.ctrl || ev.alt {
        return false;
    }
    let Some(t) = ev.text.as_deref().and_then(|t| t.chars().next()) else {
        return false;
    };
    let back = if ev.shift { -1 } else { 1 };
    match t.to_ascii_lowercase() {
        'r' => {
            let on = shared.get(R_ON) < 0.5;
            edit(shared, R_ON, if on { 1.0 } else { 0.0 });
            shared.set_status(if on { "RITUAL ON" } else { "RITUAL OFF" });
            true
        }
        'a' if page_ritual => {
            step(shared, R_ARC, back);
            true
        }
        'l' if page_ritual => {
            step(shared, R_LENGTH, back);
            true
        }
        's' if page_ritual => {
            step(shared, R_SEED, back);
            true
        }
        'y' if page_ritual => {
            step(shared, R_PLAY, back);
            true
        }
        'e' if page_ritual => {
            step(shared, R_END, back);
            true
        }
        'k' if page_ritual => {
            step(shared, K_ON, back);
            true
        }
        'o' if page_ritual => {
            step(shared, K_ROOT, back);
            true
        }
        'm' if page_ritual => {
            step(shared, K_MODE, back);
            true
        }
        'c' if page_ritual => {
            step(shared, K_CHORD, back);
            true
        }
        'g' if page_ritual => {
            // The register down (Shift: up); the patch's own from now on.
            if shared.get(REG_OWN) < 0.5 {
                let d = crate::register::Defaults::from_scope(&shared.scope);
                edit(shared, REG_AMOUNT, (d.amount + 24).clamp(0, 48) as f32);
                edit(shared, REG_UNIT, d.unit as f32);
                edit(
                    shared,
                    REG_CEIL,
                    (d.ceil.saturating_sub(REG_CEIL_LO)) as f32,
                );
                edit(shared, REG_FLOOR, d.floor as f32);
                edit(shared, REG_OWN, 1.0);
            }
            nudge(shared, REG_AMOUNT, -(back as f32));
            true
        }
        'u' if page_ritual => {
            step(shared, REG_UNIT, back);
            true
        }
        'd' if page_ritual => {
            nudge(shared, K_DRIFT, 10.0 * back as f32);
            true
        }
        '-' | '_' if page_ritual => {
            nudge(shared, R_ACTIVITY, -10.0);
            true
        }
        '=' | '+' if page_ritual => {
            nudge(shared, R_ACTIVITY, 10.0);
            true
        }
        _ => false,
    }
}

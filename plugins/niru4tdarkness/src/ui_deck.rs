//! The DECK page: the transport band (two open reels turning, the tape
//! counter, the snapshot and the bounce), four channel strips and the
//! master section. Each part is its own display, so a moving meter
//! redraws one strip and turning reels redraw only the band.
use crate::bounce;
use crate::engine::{scope, sget};
use crate::layout::PAGE_TRACK;
use crate::params::*;
use crate::snap;
use crate::ui::*;
use niruaudio::gui::canvas::{Align, Canvas, R};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use std::sync::atomic::Ordering;

// ---------------------------------------------------------------- the band

struct Top {
    band: R,
    reel_l: (f32, f32),
    reel_r: (f32, f32),
    reel_rad: f32,
    counter: R,
    info: R,
    mutate: R,
    panic: R,
}

fn top_layout(r: R) -> Top {
    let band = R::new(r.x + 8.0, r.y + 5.0, r.w - 16.0, r.h - 9.0);
    let cy = band.cy();
    Top {
        band,
        reel_l: (band.x + 56.0, cy),
        reel_r: (band.x + 330.0, cy),
        reel_rad: 33.0,
        counter: R::new(band.x + 112.0, band.y + 9.0, 162.0, 36.0),
        info: R::new(band.x + 392.0, band.y + 6.0, 360.0, band.h - 12.0),
        mutate: R::new(band.right() - 180.0, band.y + 14.0, 80.0, 26.0),
        panic: R::new(band.right() - 92.0, band.y + 14.0, 80.0, 26.0),
    }
}

pub fn top_controls(r: R) -> Vec<Ctl> {
    let t = top_layout(r);
    vec![
        Ctl::new(t.mutate, Kind::Act(Act::Mutate)),
        Ctl::new(t.panic, Kind::Act(Act::Panic)),
    ]
}

pub fn top_background(c: &mut Canvas, r: R, pal: &Palette) {
    panel(c, r);
    let t = top_layout(r);
    c.rrect(t.band, 5.0, SLOT, 0.9);
    c.rrect_stroke(t.band, 5.0, Rgb::WHITE, 0.05, 1.0);
    // The reel wells and the tape path past a head.
    for (x, y) in [t.reel_l, t.reel_r] {
        c.circle(x, y, t.reel_rad + 3.0, Rgb::BLACK, 0.8);
        c.ring(x, y, t.reel_rad + 3.0, Rgb::WHITE, 0.05, 1.0);
    }
    let hx = (t.reel_l.0 + t.reel_r.0) * 0.5;
    let hy = t.band.bottom() - 9.0;
    c.rrect(
        R::new(hx - 14.0, hy - 6.0, 28.0, 8.0),
        2.0,
        Rgb(70, 68, 64),
        1.0,
    );
    for x in [t.reel_l.0 + t.reel_rad + 6.0, t.reel_r.0 - t.reel_rad - 6.0] {
        c.circle(x, hy - 2.0, 3.0, Rgb(90, 86, 80), 1.0);
    }
    lcd(c, t.counter, pal);
    engrave(
        c,
        t.info.x,
        t.info.y + 9.0,
        7.0,
        Align::Left,
        INK_DIM,
        "TRANSPORT",
    );
    engrave(
        c,
        t.info.x + 180.0,
        t.info.y + 9.0,
        7.0,
        Align::Left,
        INK_DIM,
        "SNAPSHOT",
    );
    engrave(
        c,
        t.info.x,
        t.info.y + 47.0,
        7.0,
        Align::Left,
        INK_DIM,
        "BOUNCE",
    );
}

/// A reel: hub, spokes and the tape wound on it (`pack` 0..1).
fn reel(c: &mut Canvas, x: f32, y: f32, rad: f32, turn: f32, pack: f32, pal: &Palette) {
    let hub = rad * 0.28;
    let tape = hub + (rad - 2.0 - hub) * pack.clamp(0.05, 1.0);
    c.circle(x, y, tape, Rgb(38, 28, 22), 1.0);
    c.ring(x, y, tape, Rgb(70, 52, 40), 0.6, 1.0);
    // The flange: a dark disc with three windows that turn.
    c.ring(x, y, rad, Rgb(120, 116, 110), 0.55, 1.2);
    let a0 = turn * std::f32::consts::TAU;
    for k in 0..3 {
        let a = a0 + k as f32 * std::f32::consts::TAU / 3.0;
        let (s, co) = (a.sin(), a.cos());
        c.line(
            x + s * hub,
            y - co * hub,
            x + s * (rad - 1.0),
            y - co * (rad - 1.0),
            Rgb(150, 146, 138),
            0.75,
            2.4,
        );
    }
    c.disc(x, y, hub, Rgb(170, 166, 158), Rgb(90, 86, 80));
    c.circle(x, y, hub * 0.35, Rgb::BLACK, 1.0);
    let a = a0 + 0.5;
    c.circle(
        x + a.sin() * hub * 0.7,
        y - a.cos() * hub * 0.7,
        1.6,
        pal.accent,
        0.9,
    );
}

pub fn draw_top(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let t = top_layout(r);
    let sc = |i: usize| sget(shared, i);
    // A side of tape: 45 minutes from one reel to the other.
    let secs = sc(scope::TAPE_SECS).max(0.0);
    let p = (secs / 2700.0).fract();
    let turn = sc(scope::REEL);
    let (pl, pr) = ((1.0 - p).sqrt(), p.sqrt());
    reel(
        c,
        t.reel_l.0,
        t.reel_l.1,
        t.reel_rad,
        turn * (1.0 / (0.4 + pl)),
        pl,
        pal,
    );
    reel(
        c,
        t.reel_r.0,
        t.reel_r.1,
        t.reel_rad,
        turn * (1.0 / (0.4 + pr)),
        pr,
        pal,
    );
    // The counter: minutes and seconds of tape, then where the song is.
    let s = secs as u32;
    let text = format!("{:03}:{:02}", s / 60 % 1000, s % 60);
    let px = 3.0;
    let w = 8.0 * px * text.len() as f32;
    c.retro(
        t.counter.cx() - w * 0.5,
        t.counter.y + 7.0,
        px,
        pal.lcd_on,
        Some(pal.lcd_dim),
        &text,
    );
    let beats = sc(scope::BEATS).max(0.0) as f64;
    let bar = (sc(scope::BAR_BEATS) as f64).max(0.25);
    let bars = (beats / bar).floor() as u32 + 1;
    let beat = (beats % bar).floor() as u32 + 1;
    mono(
        c,
        t.counter.cx(),
        t.band.bottom() - 18.0,
        8.0,
        Align::Center,
        INK,
        &format!("BAR {bars}.{beat}   {:.0} BPM", sc(scope::BPM)),
    );
    // Transport, snapshot, bounce.
    let i = t.info;
    let playing = sc(scope::PLAYING) >= 0.5;
    niruaudio::gui::editor::lamp(c, i.x + 6.0, i.y + 23.0, 4.0, pal, playing);
    mono(
        c,
        i.x + 16.0,
        i.y + 27.0,
        9.0,
        Align::Left,
        INK,
        if playing { "PLAYING" } else { "STOPPED" },
    );
    let held: f32 = (0..TRACKS)
        .map(|k| sc(scope::TRACK + k * scope::T_STRIDE + scope::T_HELD))
        .sum();
    mono(
        c,
        i.x + 90.0,
        i.y + 27.0,
        8.0,
        Align::Left,
        INK_DIM,
        &format!("{} NOTES", held as u32),
    );
    let now = sc(scope::SNAP_NOW) as usize;
    let morph = sc(scope::MORPH);
    mono(
        c,
        i.x + 180.0,
        i.y + 27.0,
        9.0,
        Align::Left,
        INK,
        &format!("{}", now + 1),
    );
    let bar_r = R::new(i.x + 196.0, i.y + 20.0, 150.0, 6.0);
    c.rrect(bar_r, 3.0, Rgb::BLACK, 0.9);
    c.rrect(
        R::new(bar_r.x, bar_r.y, bar_r.w * morph.clamp(0.0, 1.0), bar_r.h),
        3.0,
        if morph < 0.999 { AMBER } else { pal.accent },
        0.9,
    );
    let st = sc(scope::BOUNCE_STATE);
    let prog = sc(scope::BOUNCE_PROGRESS);
    let (word, col) = bounce_word(st, prog);
    mono(c, i.x + 54.0, i.y + 47.0, 8.5, Align::Left, col, &word);
    // Keys.
    for (k, label) in [
        (top_controls(r)[0], "MUTATE"),
        (top_controls(r)[1], "PANIC"),
    ] {
        let hot = hover_of(DECK_TOP).is_some_and(|h| top_controls(r)[h].rect == k.rect);
        key_cap(c, k.rect, None, label, 8.5, hot);
    }
    mono(
        c,
        t.band.right() - 12.0,
        t.band.bottom() - 10.0,
        7.0,
        Align::Right,
        INK_DIM,
        KEYS_HELP,
    );
}

/// A bounce's state in words.
pub(crate) fn bounce_word(st: f32, prog: f32) -> (String, Rgb) {
    let s = st.round();
    if s == bounce::ST_PREPARE {
        ("PREPARING".into(), AMBER)
    } else if s == bounce::ST_ARMED {
        ("WAITING FOR THE BAR".into(), AMBER)
    } else if s == bounce::ST_REC {
        (format!("RECORDING {:.0} %", prog * 100.0), RED)
    } else if s == bounce::ST_SAVING {
        ("SAVING".into(), AMBER)
    } else if s == bounce::ST_DONE {
        ("DONE".into(), GREEN)
    } else if s == bounce::ST_ERROR {
        ("CHECK THE TRACKS".into(), RED)
    } else {
        ("READY".into(), INK_DIM)
    }
}

// ---------------------------------------------------------------- a strip

pub(crate) struct Strip {
    m: R,
    lcd: R,
    lamp: (f32, f32),
    row1: [R; 4],
    row2: [R; 3],
    fader: R,
    lad: [R; 2],
    keys: [R; 3],
}

fn strip_layout(r: R) -> Strip {
    let m = R::new(r.x + 5.0, r.y + 4.0, r.w - 8.0, r.h - 10.0);
    let lcd = R::new(m.x + 6.0, m.y + 24.0, m.w - 12.0, 40.0);
    let cw = (m.w - 8.0) / 4.0;
    let row1 = std::array::from_fn(|i| R::new(m.x + 4.0 + i as f32 * cw, m.y + 70.0, cw, 52.0));
    let cw2 = (m.w - 8.0) / 3.0;
    let row2 = std::array::from_fn(|i| R::new(m.x + 4.0 + i as f32 * cw2, m.y + 124.0, cw2, 52.0));
    let ly = m.y + 182.0;
    let lh = m.bottom() - 26.0 - ly;
    let fader = R::new(m.x + 32.0, ly, 40.0, lh);
    let lad = [
        R::new(m.x + 9.0, ly + 14.0, 7.0, lh - 28.0),
        R::new(m.x + 19.0, ly + 14.0, 7.0, lh - 28.0),
    ];
    let kx = m.x + 96.0;
    let keys = std::array::from_fn(|i| {
        R::new(kx, ly + 10.0 + i as f32 * 34.0, m.right() - 6.0 - kx, 26.0)
    });
    Strip {
        m,
        lcd,
        lamp: (m.right() - 12.0, m.y + 12.0),
        row1,
        row2,
        fader,
        lad,
        keys,
    }
}

const ROW1: [(usize, &str); 4] = [
    (T_TRIM, "TRIM"),
    (T_EQ_HIGH, "HIGH"),
    (T_EQ_MID, "MID"),
    (T_EQ_LOW, "LOW"),
];
const ROW2: [(usize, &str); 3] = [(T_SEND_A, "REVERB"), (T_SEND_B, "DELAY"), (T_PAN, "PAN")];
const KEYS: [(usize, &str); 3] = [(T_MUTE, "MUTE"), (T_SOLO, "SOLO"), (T_ARM, "ARM")];

pub fn strip_controls(r: R, t: usize) -> Vec<Ctl> {
    let s = strip_layout(r);
    let mut v = vec![Ctl::new(s.lcd, Kind::Act(Act::Page(PAGE_TRACK + t as u8)))];
    for (k, (row, _)) in ROW1.iter().enumerate() {
        v.push(Ctl::new(s.row1[k], Kind::Knob(tp(t, *row))));
    }
    for (k, (row, _)) in ROW2.iter().enumerate() {
        v.push(Ctl::new(s.row2[k], Kind::Knob(tp(t, *row))));
    }
    v.push(Ctl::new(s.fader, Kind::Fader(tp(t, T_FADER))));
    for (k, (row, _)) in KEYS.iter().enumerate() {
        v.push(Ctl::new(s.keys[k], Kind::Toggle(tp(t, *row))));
    }
    v
}

pub fn strip_background(c: &mut Canvas, r: R, t: usize) {
    panel(c, r);
    let s = strip_layout(r);
    module(c, s.m);
    engrave(
        c,
        s.m.x + 8.0,
        s.m.y + 16.0,
        8.0,
        Align::Left,
        INK,
        &format!("TRACK {}", t + 1),
    );
    fader_slot(c, s.fader, tp(t, T_FADER), &FADER_MARKS);
    for l in s.lad {
        c.rrect(l.grow(2.0), 2.0, SLOT, 1.0);
    }
}

pub fn draw_strip(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, t: usize) {
    let s = strip_layout(r);
    let v = shared.snapshot();
    let hov = hover_of(DECK_STRIP + t as u32);
    let ctls = strip_controls(r, t);
    let hot = |i: usize| hov == Some(i) || ctls[i].param().is_some_and(dragging);
    // The LCD: the source in the retro font, the variant under it.
    lcd(c, s.lcd, pal);
    let (src, var) = source_names(&v, t);
    retro_fit(
        c,
        s.lcd.x + 6.0,
        s.lcd.y + 6.0,
        s.lcd.w - 12.0,
        1.5,
        pal,
        &src.to_uppercase(),
    );
    let tape = v[tp(t, T_SOURCE)] as usize == SRC_TAPE && !shared.string(STR_BOUNCE + t).is_empty();
    mono(
        c,
        s.lcd.x + 6.0,
        s.lcd.bottom() - 7.0,
        8.0,
        Align::Left,
        pal.lcd_on.mix(pal.lcd_bg, 0.25),
        &if tape {
            "BOUNCE".to_string()
        } else {
            var.to_uppercase()
        },
    );
    if hot(0) {
        c.rrect_stroke(s.lcd.grow(1.0), 3.0, pal.accent, 0.7, 1.0);
    }
    let b = scope::TRACK + t * scope::T_STRIDE;
    let active = sget(shared, b + scope::T_ACTIVE) >= 0.5;
    niruaudio::gui::editor::lamp(c, s.lamp.0, s.lamp.1, 3.2, pal, active);
    for (k, (row, label)) in ROW1.iter().enumerate() {
        cknob(
            c,
            s.row1[k],
            tp(t, *row),
            v[tp(t, *row)],
            label,
            pal,
            hot(1 + k),
        );
    }
    for (k, (row, label)) in ROW2.iter().enumerate() {
        cknob(
            c,
            s.row2[k],
            tp(t, *row),
            v[tp(t, *row)],
            label,
            pal,
            hot(5 + k),
        );
    }
    let m = meters(shared);
    ladder(c, s.lad[0], m[2 * t], pal);
    ladder(c, s.lad[1], m[2 * t + 1], pal);
    let fp = tp(t, T_FADER);
    fader_cap(c, s.fader, fp, v[fp], pal, hot(8));
    hw_fader_tag(c, s.fader, fp, shared, pal);
    mono(
        c,
        s.fader.cx(),
        s.m.bottom() - 9.0,
        8.0,
        Align::Center,
        if hot(8) { pal.accent } else { INK_DIM },
        &PARAMS[fp].format(v[fp]),
    );
    for (k, (row, label)) in KEYS.iter().enumerate() {
        let on = v[tp(t, *row)] >= 0.5;
        let col = match *row {
            T_MUTE => AMBER,
            T_SOLO => GREEN,
            _ => RED,
        };
        key_cap(c, s.keys[k], on.then_some(col), label, 8.0, hot(9 + k));
    }
    // Where the keyboard reaches it.
    let lo = v[tp(t, T_KEY_LO)] as u8;
    let hi = v[tp(t, T_KEY_HI)] as u8;
    let route = if v[MIDI_MODE] as usize == 1 {
        MIDI_CHANNELS[(v[tp(t, T_CHANNEL)] as usize).min(16)].to_string()
    } else if v[tp(t, T_ARM)] >= 0.5 {
        "ARMED".into()
    } else {
        "-".into()
    };
    let kx = s.keys[0].cx();
    mono(
        c,
        kx,
        s.keys[2].bottom() + 16.0,
        7.0,
        Align::Center,
        INK_DIM,
        &route,
    );
    mono(
        c,
        kx,
        s.keys[2].bottom() + 28.0,
        7.0,
        Align::Center,
        INK_DIM,
        &format!("{}-{}", note_name(lo), note_name(hi)),
    );
}

pub(crate) fn note_name(k: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[(k % 12) as usize], k as i32 / 12 - 1)
}

// ---------------------------------------------------------------- the master

struct Master {
    m: R,
    row1: [R; 5],
    row2: [R; 4],
    freeze: R,
    fader: R,
    lad: [R; 2],
    snaps: [R; 8],
    store: R,
    clear: R,
    morph_bar: R,
    morph: R,
}

fn master_layout(r: R) -> Master {
    let m = R::new(r.x + 4.0, r.y + 4.0, r.w - 12.0, r.h - 10.0);
    let cw = (m.w - 8.0) / 5.0;
    let row1 = std::array::from_fn(|i| R::new(m.x + 4.0 + i as f32 * cw, m.y + 24.0, cw, 54.0));
    let row2 = std::array::from_fn(|i| R::new(m.x + 4.0 + i as f32 * cw, m.y + 82.0, cw, 54.0));
    let freeze = R::new(m.x + 4.0 + 4.0 * cw + 6.0, m.y + 100.0, cw - 12.0, 24.0);
    let fy = m.y + 146.0;
    let fh = m.bottom() - 40.0 - fy;
    let fader = R::new(m.x + 34.0, fy, 40.0, fh);
    let lad = [
        R::new(m.x + 10.0, fy + 14.0, 7.0, fh - 28.0),
        R::new(m.x + 20.0, fy + 14.0, 7.0, fh - 28.0),
    ];
    let sx = m.x + 112.0;
    let sw = m.right() - 10.0 - sx;
    let kw = (sw - 3.0 * 6.0) / 4.0;
    let snaps = std::array::from_fn(|i| {
        R::new(
            sx + (i % 4) as f32 * (kw + 6.0),
            fy + 18.0 + (i / 4) as f32 * 40.0,
            kw,
            34.0,
        )
    });
    let ky = fy + 100.0;
    Master {
        m,
        row1,
        row2,
        freeze,
        fader,
        lad,
        snaps,
        store: R::new(sx, ky, 70.0, 24.0),
        clear: R::new(sx + 78.0, ky, 70.0, 24.0),
        morph_bar: R::new(sx, ky + 36.0, sw - 74.0, 6.0),
        morph: R::new(sx + sw - 64.0, ky - 6.0, 64.0, 56.0),
    }
}

const M_ROW1: [(usize, &str); 5] = [
    (REV_RETURN, "REVERB"),
    (DLY_RETURN, "DELAY"),
    (REV_DECAY, "DECAY"),
    (REV_SHIMMER, "SHIMMER"),
    (DLY_FEEDBACK, "FEEDBACK"),
];
const M_ROW2: [(usize, &str); 4] = [
    (TAPE_DRIVE, "TAPE"),
    (TAPE_HISS, "HISS"),
    (GLUE, "GLUE"),
    (CEILING, "CEILING"),
];

pub fn master_controls(r: R) -> Vec<Ctl> {
    let l = master_layout(r);
    let mut v = Vec::new();
    for (k, (p, _)) in M_ROW1.iter().enumerate() {
        v.push(Ctl::new(l.row1[k], Kind::Knob(*p)));
    }
    for (k, (p, _)) in M_ROW2.iter().enumerate() {
        v.push(Ctl::new(l.row2[k], Kind::Knob(*p)));
    }
    v.push(Ctl::new(l.freeze, Kind::Toggle(REV_FREEZE)));
    v.push(Ctl::new(l.fader, Kind::Fader(MASTER)));
    for (s, rr) in l.snaps.iter().enumerate() {
        v.push(Ctl::new(*rr, Kind::Act(Act::Snap(s))));
    }
    v.push(Ctl::new(l.store, Kind::Act(Act::Store)));
    v.push(Ctl::new(l.clear, Kind::Act(Act::Clear)));
    v.push(Ctl::new(l.morph, Kind::Knob(MORPH_TIME)));
    v
}

const MASTER_MARKS: [(f32, &str); 6] = [
    (6.0, "+6"),
    (0.0, "0"),
    (-6.0, "6"),
    (-12.0, "12"),
    (-24.0, "24"),
    (-36.0, "36"),
];

pub fn master_background(c: &mut Canvas, r: R) {
    panel(c, r);
    let l = master_layout(r);
    module(c, l.m);
    engrave(
        c,
        l.m.x + 8.0,
        l.m.y + 16.0,
        8.0,
        Align::Left,
        INK,
        "MASTER",
    );
    fader_slot(c, l.fader, MASTER, &MASTER_MARKS);
    for d in l.lad {
        c.rrect(d.grow(2.0), 2.0, SLOT, 1.0);
    }
    engrave(
        c,
        l.snaps[0].x,
        l.snaps[0].y - 6.0,
        7.0,
        Align::Left,
        INK_DIM,
        "SNAPSHOTS",
    );
}

pub fn draw_master(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let l = master_layout(r);
    let v = shared.snapshot();
    let ctls = master_controls(r);
    let hov = hover_of(DECK_MASTER);
    let hot = |i: usize| hov == Some(i) || ctls[i].param().is_some_and(dragging);
    let mut i = 0;
    for (k, (p, label)) in M_ROW1.iter().enumerate() {
        cknob(c, l.row1[k], *p, v[*p], label, pal, hot(i));
        hw_knob_tag(c, l.row1[k], *p, shared, pal);
        i += 1;
    }
    for (k, (p, label)) in M_ROW2.iter().enumerate() {
        cknob(c, l.row2[k], *p, v[*p], label, pal, hot(i));
        hw_knob_tag(c, l.row2[k], *p, shared, pal);
        i += 1;
    }
    let fz = sget(shared, scope::FREEZE);
    key_cap(
        c,
        l.freeze,
        (v[REV_FREEZE] >= 0.5).then_some(pal.accent.mix(Rgb::WHITE, 0.2 * fz)),
        "FREEZE",
        7.5,
        hot(i),
    );
    i += 1;
    let m = meters(shared);
    ladder(c, l.lad[0], m[2 * TRACKS], pal);
    ladder(c, l.lad[1], m[2 * TRACKS + 1], pal);
    fader_cap(c, l.fader, MASTER, v[MASTER], pal, hot(i));
    hw_fader_tag(c, l.fader, MASTER, shared, pal);
    mono(
        c,
        l.fader.cx(),
        l.fader.bottom() + 12.0,
        8.0,
        Align::Center,
        if hot(i) { pal.accent } else { INK_DIM },
        &PARAMS[MASTER].format(v[MASTER]),
    );
    i += 1;
    let glue = sget(shared, scope::GLUE_GR);
    let lim = sget(shared, scope::LIMIT_GR);
    mono(
        c,
        l.m.x + 10.0,
        l.m.bottom() - 10.0,
        7.5,
        Align::Left,
        if lim > 0.5 { AMBER } else { INK_DIM },
        &format!("GLUE -{glue:.1}  LIMIT -{lim:.1} dB"),
    );
    // Snapshots: the one sounding lit, stored ones marked.
    let now = sget(shared, scope::SNAP_NOW) as usize;
    let morph = sget(shared, scope::MORPH);
    let arm = STORE_ARMED.load(Ordering::Relaxed);
    for (s, rr) in l.snaps.iter().enumerate() {
        let stored = snap::stored(shared, s);
        let lit = if s == now {
            Some(if morph < 0.999 { AMBER } else { pal.accent })
        } else {
            None
        };
        key_cap(
            c,
            *rr,
            lit,
            &format!("{}", s + 1),
            11.0,
            hot(i) || (arm && hov == Some(i)),
        );
        if stored {
            c.circle(rr.right() - 6.0, rr.y + 6.0, 2.2, pal.led, 0.95);
        }
        i += 1;
    }
    key_cap(c, l.store, arm.then_some(RED), "STORE", 8.0, hot(i));
    i += 1;
    key_cap(c, l.clear, None, "CLEAR", 8.0, hot(i));
    i += 1;
    cknob(c, l.morph, MORPH_TIME, v[MORPH_TIME], "MORPH", pal, hot(i));
    let b = l.morph_bar;
    c.rrect(b, 3.0, Rgb::BLACK, 0.9);
    c.rrect(
        R::new(b.x, b.y, b.w * morph.clamp(0.0, 1.0), b.h),
        3.0,
        if morph < 0.999 { AMBER } else { pal.accent },
        0.9,
    );
}

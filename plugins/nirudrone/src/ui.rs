//! The editor's own drawing and handling besides the life screen: the key
//! display, the macros' lines, the Arc's timeline, the keyboard row, the
//! bar beside it (PLAY, RECORD and the MIDI input in the app), the words on
//! the SOUND and SHAPE pages, and the app's SETUP page. Each display lists
//! its spots once (`spots`), and the drawing, the mouse and the help all
//! read that one list.
use crate::arc::FORMS;
use crate::display::*;
use crate::layout::MACROS;
use crate::params::*;
use crate::scale;
use crate::STANDALONE;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{MouseEvent, KEYS_ALL_UP};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub const KEY_ROW: u32 = 1;
pub const MACRO_TEXT: u32 = 2;
pub const TIMELINE: u32 = 3;
pub const KEYBOARD: u32 = 4;
pub const BAR: u32 = 5;
pub const SETUP: u32 = 6;
pub const EVENTS_TEXT: u32 = 7;
pub const SHAPE_TEXT: u32 = 8;

/// A spot a display reacts to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Root,
    Scale,
    Follow,
    Macro(usize),
    Timeline,
    Mark(usize),
    /// A key of the keyboard row (MIDI note).
    Note(u8),
    OctDown,
    OctUp,
    Play,
    Record,
    MidiIn,
    Wheel,
    /// SETUP.
    Device(usize),
    Buffer(usize),
    Advanced,
    Midi(usize),
    ChannelDown,
    ChannelUp,
    Clock,
    Fullscreen,
    /// NIRU SYNC: on or off (the bar and SETUP), over the LAN, MIDI
    /// clock out (SETUP).
    Sync,
    SyncLan,
    ClockOut,
}

static HOVER: Mutex<Option<(u32, Hit)>> = Mutex::new(None);
/// The note the mouse holds on the keyboard row.
static MOUSE_NOTE: Mutex<Option<u8>> = Mutex::new(None);
/// The note each computer key started (so its release ends that one).
static KEY_NOTES: Mutex<[Option<u8>; 13]> = Mutex::new([None; 13]);

/// The computer keys: the bottom row is one octave, C to C.
pub const PLAY_KEYS: [char; 13] = [
    'z', 's', 'x', 'd', 'c', 'v', 'g', 'b', 'h', 'n', 'j', 'm', ',',
];
const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

fn app() -> bool {
    STANDALONE.load(Ordering::Acquire)
}

fn sget(shared: &Shared, slot: usize) -> f32 {
    shared.scope.get(slot).map_or(0.0, |s| s.get())
}

fn sset(shared: &Shared, slot: usize, v: f32) {
    if let Some(s) = shared.scope.get(slot) {
        s.set(v);
    }
}

fn edit(shared: &Shared, i: usize, v: f32) {
    shared.edit(i, v, Gesture::Single);
}

/// Step a choice parameter by `d`, wrapping.
fn step_choice(shared: &Shared, i: usize, d: i32) {
    let n = (PARAMS[i].max - PARAMS[i].min) as i32 + 1;
    let v = (shared.get(i).round() as i32 + d).rem_euclid(n);
    edit(shared, i, v as f32);
}

fn hovered(id: u32) -> Option<Hit> {
    match *HOVER.lock().unwrap_or_else(|e| e.into_inner()) {
        Some((i, h)) if i == id => Some(h),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn txt(c: &mut Canvas, x: f32, y: f32, size: f32, align: Align, col: Rgb, a: f32, t: &str) {
    c.text(Face::Sans, size, x, y, align, col, a, t);
}

#[allow(clippy::too_many_arguments)]
fn caps(c: &mut Canvas, x: f32, y: f32, size: f32, align: Align, col: Rgb, a: f32, t: &str) {
    c.text_spaced(
        Face::Sans,
        size,
        x,
        y,
        align,
        col,
        a,
        &t.to_uppercase(),
        0.8,
    );
}

/// Cut `t` to fit `w` at `size`, with an ellipsis.
fn fit(c: &mut Canvas, size: f32, t: &str, w: f32) -> String {
    if c.text_width(Face::Sans, size, t, 0.0) <= w {
        return t.to_string();
    }
    let mut s: String = t.to_string();
    while !s.is_empty() && c.text_width(Face::Sans, size, &format!("{s}\u{2026}"), 0.0) > w {
        s.pop();
    }
    format!("{s}\u{2026}")
}

fn on_accent(pal: &Palette) -> Rgb {
    if pal.accent.luma() > 0.55 {
        Rgb(20, 18, 16)
    } else {
        Rgb(250, 246, 238)
    }
}

fn button(c: &mut Canvas, r: R, pal: &Palette, label: &str, hot: bool, on: bool) {
    let bg = if on { pal.accent } else { pal.chassis_hi };
    c.rrect(r, 4.0, bg, if on { 0.9 } else { 1.0 });
    c.rrect_stroke(r, 4.0, pal.edge, if hot { 1.0 } else { 0.6 }, 1.0);
    if hot && !on {
        c.rrect(r, 4.0, pal.accent, 0.12);
    }
    let col = if on { on_accent(pal) } else { pal.text };
    caps(c, r.cx(), r.cy() - 5.5, 9.0, Align::Center, col, 1.0, label);
}

fn lcd(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(r.shrink(0.5), 4.0, pal.lcd_on, 0.12, 1.0);
}

fn mmss(s: f32) -> String {
    let s = s.max(0.0) as u32;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// "D phrygian".
pub fn key_text(shared: &Shared) -> String {
    let root = (sget(shared, S_KEY_ROOT) as usize).min(11);
    let sc = (sget(shared, S_KEY_SCALE) as usize).min(scale::NAMES.len() - 1);
    format!("{} {}", NOTE_NAMES[root], scale::NAMES[sc])
}

fn following(shared: &Shared) -> bool {
    shared.get(KEY) < 0.5 && shared.get(SCALE) < 0.5
}

/// The computer keys' lowest note (C2 and the octave shift).
fn key_base(shared: &Shared) -> u8 {
    (36 + 12 * sget(shared, S_KEY_OCT).round().clamp(-2.0, 2.0) as i32) as u8
}

/// The keyboard row shows two octaves from here.
fn keyboard_lo(shared: &Shared) -> u8 {
    key_base(shared)
}

fn sounding(shared: &Shared, key: u8) -> bool {
    let b = sget(shared, S_SOUNDING + (key / 32) as usize).to_bits();
    b & (1 << (key % 32)) != 0 || sget(shared, S_UI_KEYS + key as usize) > 0.0
}

// ---------------------------------------------------------------- spots

fn key_spots(r: R) -> Vec<(R, Hit)> {
    vec![
        (R::new(r.x + 44.0, r.y, 34.0, r.h), Hit::Root),
        (R::new(r.x + 80.0, r.y, 150.0, r.h), Hit::Scale),
        (
            R::new(r.right() - 96.0, r.y + 3.0, 92.0, r.h - 6.0),
            Hit::Follow,
        ),
    ]
}

fn timeline_bar(r: R) -> R {
    R::new(r.x + 8.0, r.y + 30.0, r.w - 16.0, 18.0)
}

fn timeline_spots(r: R, shared: &Shared) -> Vec<(R, Hit)> {
    let form = sget(shared, S_ARC_FORM) as usize;
    let mut v = Vec::new();
    if form > 0 && form <= FORMS.len() {
        let b = timeline_bar(r);
        for (k, (u, _)) in FORMS[form - 1].marks.iter().enumerate() {
            let x = b.x + b.w * u;
            v.push((R::new(x - 4.0, b.y - 2.0, 8.0, b.h + 4.0), Hit::Mark(k)));
        }
    }
    v.push((r, Hit::Timeline));
    v
}

/// The keyboard row's keys: white keys first, black keys on top (so the
/// spots of black keys are found first).
fn keyboard_keys(r: R, lo: u8) -> Vec<(R, u8, bool)> {
    let hi = lo + 24;
    let whites: Vec<u8> = (lo..hi).filter(|k| !is_black(*k)).collect();
    let ww = r.w / whites.len() as f32;
    let mut v = Vec::new();
    let mut wi = 0usize;
    let kr = R::new(r.x, r.y + 14.0, r.w, r.h - 14.0);
    for k in lo..hi {
        if is_black(k) {
            let x = kr.x + wi as f32 * ww - ww * 0.32;
            v.push((R::new(x, kr.y, ww * 0.64, kr.h * 0.58), k, true));
        } else {
            wi += 1;
        }
    }
    for (i, k) in whites.iter().enumerate() {
        v.push((
            R::new(kr.x + i as f32 * ww, kr.y, ww - 1.0, kr.h),
            *k,
            false,
        ));
    }
    v
}

fn keyboard_spots(r: R, shared: &Shared) -> Vec<(R, Hit)> {
    let mut v: Vec<(R, Hit)> = vec![
        (R::new(r.right() - 44.0, r.y, 20.0, 12.0), Hit::OctDown),
        (R::new(r.right() - 22.0, r.y, 20.0, 12.0), Hit::OctUp),
    ];
    for (kr, k, _) in keyboard_keys(r, keyboard_lo(shared)) {
        v.push((kr, Hit::Note(k)));
    }
    v
}

fn bar_spots(r: R) -> Vec<(R, Hit)> {
    if !app() {
        return vec![(r, Hit::Wheel)];
    }
    // Play, Record and NIRU SYNC side by side, the line under them.
    let w = (r.w - 8.0) / 3.0;
    vec![
        (R::new(r.x, r.y + 6.0, w, 30.0), Hit::Play),
        (R::new(r.x + w + 4.0, r.y + 6.0, w, 30.0), Hit::Record),
        (R::new(r.x + 2.0 * (w + 4.0), r.y + 6.0, w, 30.0), Hit::Sync),
        (R::new(r.x, r.y + 44.0, r.w, 30.0), Hit::MidiIn),
    ]
}

// SETUP.
const ROW: f32 = 22.0;
const LIST_ROWS: usize = 8;

fn setup_cols(r: R) -> (R, R) {
    (
        R::new(r.x + 24.0, r.y + 14.0, 400.0, r.h - 28.0),
        R::new(r.x + 460.0, r.y + 14.0, r.w - 484.0, r.h - 28.0),
    )
}

fn setup_spots(r: R, st: &niruapp::AppState) -> Vec<(R, Hit)> {
    let (lc, rc) = setup_cols(r);
    let mut v = Vec::new();
    for k in 0..st.devices.len().min(LIST_ROWS) {
        v.push((
            R::new(lc.x, lc.y + 44.0 + k as f32 * ROW, lc.w, ROW - 2.0),
            Hit::Device(k),
        ));
    }
    for k in 0..st.midi_inputs.len().min(LIST_ROWS) {
        v.push((
            R::new(rc.x, rc.y + 44.0 + k as f32 * ROW, rc.w, ROW - 2.0),
            Hit::Midi(k),
        ));
    }
    let y = lc.y + 44.0 + LIST_ROWS as f32 * ROW + 8.0;
    v.push((R::new(lc.x, y, 150.0, 26.0), Hit::Advanced));
    for i in 0..st.buffers.len().min(6) {
        v.push((
            R::new(lc.x + i as f32 * 66.0, y + 56.0, 60.0, 26.0),
            Hit::Buffer(i),
        ));
    }
    v.push((R::new(rc.x, y, 30.0, 26.0), Hit::ChannelDown));
    v.push((R::new(rc.x + 156.0, y, 30.0, 26.0), Hit::ChannelUp));
    v.push((R::new(rc.x, y + 56.0, 150.0, 26.0), Hit::Clock));
    v.push((R::new(rc.x + 160.0, y + 56.0, 140.0, 26.0), Hit::Fullscreen));
    v.push((R::new(rc.x, y + 90.0, 110.0, 26.0), Hit::Sync));
    v.push((R::new(rc.x + 118.0, y + 90.0, 64.0, 26.0), Hit::SyncLan));
    v.push((R::new(rc.x + 190.0, y + 90.0, 170.0, 26.0), Hit::ClockOut));
    v
}

/// "Sync" lit when on, "Sync off".
fn sync_label(st: &niruapp::AppState) -> &'static str {
    if st.sync {
        "Sync"
    } else {
        "Sync off"
    }
}

/// "LEADER" as "Leader".
fn title_case(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f
            .to_uppercase()
            .chain(c.flat_map(|x| x.to_lowercase()))
            .collect(),
        None => String::new(),
    }
}

fn macro_spots(r: R) -> Vec<(R, Hit)> {
    (0..5)
        .map(|k| {
            let w = r.w / 5.0;
            (R::new(r.x + w * k as f32, r.y, w, r.h), Hit::Macro(k))
        })
        .collect()
}

fn spots(id: u32, r: R, shared: &Shared) -> Vec<(R, Hit)> {
    match id {
        KEY_ROW => key_spots(r),
        MACRO_TEXT => macro_spots(r),
        TIMELINE => timeline_spots(r, shared),
        KEYBOARD => keyboard_spots(r, shared),
        BAR => bar_spots(r),
        SETUP => setup_spots(r, &niruapp::app_state()),
        _ => Vec::new(),
    }
}

fn hit_at(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<Hit> {
    spots(id, r, shared)
        .into_iter()
        .find(|(s, _)| s.contains(x, y))
        .map(|(_, h)| h)
}

// ---------------------------------------------------------------- drawing

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    match id {
        KEY_ROW => draw_key(c, r, shared, pal),
        MACRO_TEXT => draw_macro_text(c, r, pal),
        TIMELINE => draw_timeline(c, r, shared, pal),
        KEYBOARD => draw_keyboard(c, r, shared, pal),
        BAR => draw_bar(c, r, shared, pal),
        SETUP => draw_setup(c, r, pal),
        EVENTS_TEXT => draw_words(c, r, pal, EVENTS_WORDS),
        SHAPE_TEXT => draw_words(c, r, pal, SHAPE_WORDS),
        _ => {}
    }
}

fn draw_key(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    lcd(c, r, pal);
    let hov = hovered(KEY_ROW);
    let ty = r.cy() - 6.0;
    c.text(
        Face::Mono,
        8.0,
        r.x + 10.0,
        r.cy() - 4.5,
        Align::Left,
        pal.lcd_on,
        0.55,
        "KEY",
    );
    let root = (sget(shared, S_KEY_ROOT) as usize).min(11);
    let sc = (sget(shared, S_KEY_SCALE) as usize).min(scale::NAMES.len() - 1);
    let spots = key_spots(r);
    for (s, h) in &spots {
        if hov == Some(*h) && *h != Hit::Follow {
            c.rrect(*s, 3.0, pal.lcd_on, 0.1);
        }
    }
    txt(
        c,
        spots[0].0.cx(),
        ty,
        12.0,
        Align::Center,
        pal.lcd_on,
        1.0,
        NOTE_NAMES[root],
    );
    txt(
        c,
        spots[1].0.x + 4.0,
        ty,
        12.0,
        Align::Left,
        pal.lcd_on,
        0.95,
        scale::NAMES[sc],
    );
    let follow = following(shared);
    let (fr, _) = spots[2];
    let set_key = shared.get(KEY) >= 0.5;
    let set_scale = shared.get(SCALE) >= 0.5;
    let label = match (set_key, set_scale) {
        (false, false) => "FOLLOW",
        (true, true) => "SET",
        _ => "PART SET",
    };
    c.rrect(fr, 3.0, pal.lcd_on, if follow { 0.85 } else { 0.12 });
    if hov == Some(Hit::Follow) {
        c.rrect_stroke(fr, 3.0, pal.lcd_on, 0.8, 1.0);
    }
    c.text(
        Face::Mono,
        8.0,
        fr.cx(),
        fr.cy() - 4.5,
        Align::Center,
        if follow { pal.lcd_bg } else { pal.lcd_on },
        1.0,
        label,
    );
}

fn draw_macro_text(c: &mut Canvas, r: R, pal: &Palette) {
    let w = r.w / 5.0;
    for (k, (_, _, line)) in MACROS.iter().enumerate() {
        let x = r.x + w * (k as f32 + 0.5);
        let t = fit(c, 9.5, line, w - 10.0);
        txt(c, x, r.y + 4.0, 9.5, Align::Center, pal.label, 1.0, &t);
    }
}

fn draw_timeline(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    lcd(c, r, pal);
    let form = sget(shared, S_ARC_FORM) as usize;
    let b = timeline_bar(r);
    if form == 0 || form > FORMS.len() {
        c.text(
            Face::Mono,
            9.0,
            r.x + 10.0,
            r.y + 8.0,
            Align::Left,
            pal.lcd_on,
            0.9,
            "OFF  FREE LIFE",
        );
        txt(
            c,
            r.x + 10.0,
            b.y,
            10.0,
            Align::Left,
            pal.lcd_on,
            0.6,
            "The drone wanders on its own. Pick a form to make it a piece.",
        );
        return;
    }
    let f = &FORMS[form - 1];
    let secs = sget(shared, S_ARC_SECS);
    let len = sget(shared, S_ARC_LEN).max(1.0);
    let next = sget(shared, S_ARC_NEXT) as i32;
    let done = sget(shared, S_ARC_DONE) > 0.5;
    let tail = if done {
        "the piece is over".to_string()
    } else if next >= 0 && (next as usize) < f.marks.len() {
        format!("next: {}", f.marks[next as usize].1)
    } else {
        "to the end".to_string()
    };
    let head = format!(
        "{}  {} / {}  {}",
        f.name.to_uppercase(),
        mmss(secs),
        mmss(len),
        tail
    );
    let head = fit(c, 9.0, &head, r.w - 20.0);
    c.text(
        Face::Mono,
        9.0,
        r.x + 10.0,
        r.y + 8.0,
        Align::Left,
        pal.lcd_on,
        0.95,
        &head,
    );
    // The bar: the whole piece, the part played, the named moments.
    c.rrect(b, 2.0, pal.lcd_on, 0.08);
    let u = (secs / len).clamp(0.0, 1.0);
    c.rrect(R::new(b.x, b.y, b.w * u, b.h), 2.0, pal.lcd_on, 0.3);
    let hov = hovered(TIMELINE);
    for (k, (mu, _)) in f.marks.iter().enumerate() {
        let x = b.x + b.w * mu;
        let hot = hov == Some(Hit::Mark(k));
        c.line(
            x,
            b.y,
            x,
            b.bottom(),
            pal.lcd_on,
            if hot { 1.0 } else { 0.5 },
            if hot { 2.0 } else { 1.0 },
        );
    }
    let x = b.x + b.w * u;
    c.rect(R::new(x - 1.0, b.y - 3.0, 2.0, b.h + 6.0), pal.accent, 1.0);
}

fn is_black(k: u8) -> bool {
    matches!(k % 12, 1 | 3 | 6 | 8 | 10)
}

fn draw_keyboard(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let lo = keyboard_lo(shared);
    let base = key_base(shared);
    let hov = hovered(KEYBOARD);
    let a = app();
    caps(
        c,
        r.x,
        r.y,
        8.0,
        Align::Left,
        pal.label,
        1.0,
        if a {
            "Keys Z to M play C to B, Shift one octave up, arrows move the octave"
        } else {
            "Click to play"
        },
    );
    txt(
        c,
        r.right() - 50.0,
        r.y - 1.0,
        9.0,
        Align::Right,
        pal.label,
        1.0,
        &format!("C{}", lo as i32 / 12 - 1),
    );
    for (s, h) in keyboard_spots(r, shared).iter().take(2) {
        let t = if *h == Hit::OctDown { "<" } else { ">" };
        c.rrect(*s, 2.0, pal.chassis_hi, 1.0);
        if hov == Some(*h) {
            c.rrect(*s, 2.0, pal.accent, 0.3);
        }
        txt(c, s.cx(), s.y - 1.0, 10.0, Align::Center, pal.text, 1.0, t);
    }
    let keys = keyboard_keys(r, lo);
    // White keys first, then the black ones over them.
    for pass in [false, true] {
        for (kr, k, black) in keys.iter().filter(|x| x.2 == pass) {
            let lit = sounding(shared, *k);
            let base_col = if *black {
                Rgb(24, 22, 20)
            } else {
                Rgb(226, 220, 208)
            };
            c.rect(*kr, base_col, 1.0);
            if lit {
                c.rect(*kr, pal.accent, if *black { 0.85 } else { 0.7 });
            } else if hov == Some(Hit::Note(*k)) {
                c.rect(*kr, pal.accent, 0.25);
            }
            let ink = if *black {
                Rgb(240, 236, 228)
            } else {
                Rgb(40, 34, 28)
            };
            if a && *k >= base && *k <= base + 12 {
                let ch = PLAY_KEYS[(*k - base) as usize].to_ascii_uppercase();
                let y = if *black {
                    kr.y + 3.0
                } else {
                    kr.bottom() - 26.0
                };
                caps(c, kr.cx(), y, 7.5, Align::Center, ink, 1.0, &ch.to_string());
            }
            if !*black && k % 12 == 0 {
                c.text(
                    Face::Mono,
                    7.0,
                    kr.cx(),
                    kr.bottom() - 12.0,
                    Align::Center,
                    Rgb(80, 72, 62),
                    1.0,
                    &format!("C{}", *k as i32 / 12 - 1),
                );
            }
        }
    }
}

fn draw_bar(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let hov = hovered(BAR);
    if !app() {
        lcd(c, r, pal);
        for (k, line) in [
            "MOD WHEEL   DARKNESS",
            "AFTERTOUCH  MOTION",
            "PEDAL       HOLD AND FREEZE",
            "PADS 44-51  ARC EVENTS",
        ]
        .iter()
        .enumerate()
        {
            c.text(
                Face::Mono,
                8.0,
                r.x + 10.0,
                r.y + 10.0 + 17.0 * k as f32,
                Align::Left,
                pal.lcd_on,
                0.85,
                line,
            );
        }
        return;
    }
    let st = niruapp::app_state();
    let piece = sget(shared, S_PIECE);
    for (s, h) in bar_spots(r) {
        let hot = hov == Some(h);
        match h {
            Hit::Play => button(
                c,
                s,
                pal,
                if st.playing { "Stop" } else { "Play" },
                hot,
                st.playing,
            ),
            Hit::Record => button(
                c,
                s,
                pal,
                if st.recording { "Stop rec" } else { "Record" },
                hot,
                st.recording,
            ),
            Hit::Sync => button(c, s, pal, sync_label(&st), hot, st.sync),
            Hit::MidiIn => {
                lcd(c, s, pal);
                if hot {
                    c.rrect(s, 4.0, pal.lcd_on, 0.08);
                }
                let line = if !st.status.is_empty() {
                    st.status.clone()
                } else if !st.record_info.is_empty() {
                    st.record_info.clone()
                } else if piece >= 1.0 && st.playing {
                    "PLAYING THE ARC".to_string()
                } else {
                    let name = st
                        .midi_inputs
                        .get(st.midi_input)
                        .cloned()
                        .unwrap_or_else(|| "AUTO (HARDWARE)".into());
                    format!("MIDI  {}", name.to_uppercase())
                };
                let line = fit(c, 8.0, &line, s.w - 16.0);
                // NIRU SYNC's line under it ("LEAD 120 BPM · BAR 3.2").
                let two = st.sync;
                c.text(
                    Face::Mono,
                    8.0,
                    s.x + 8.0,
                    if two { s.y + 4.0 } else { s.cy() - 4.5 },
                    Align::Left,
                    pal.lcd_on,
                    0.9,
                    &line,
                );
                if two {
                    let sl = fit(c, 8.0, &st.sync_line, s.w - 16.0);
                    c.text(
                        Face::Mono,
                        8.0,
                        s.x + 8.0,
                        s.y + 16.0,
                        Align::Left,
                        pal.lcd_on,
                        0.65,
                        &sl,
                    );
                }
            }
            _ => {}
        }
    }
}

/// Plain words for a page's free corner.
const EVENTS_WORDS: &[&str] = &[
    "Now and then, while notes sound:",
    "a distant hit, a chime or a slow swell.",
    "With an Arc or a set key, chimes",
    "ring on the scale.",
];
const SHAPE_WORDS: &[&str] = &[
    "Played notes always set the pitch.",
    "Key and Scale only steer what the drone",
    "adds itself: chimes, the Arc's fifth and",
    "its moves, the sub's step down.",
    "Follow guesses them from the held notes.",
];

fn draw_words(c: &mut Canvas, r: R, pal: &Palette, lines: &[&str]) {
    for (k, l) in lines.iter().enumerate() {
        txt(
            c,
            r.x + 12.0,
            r.y + 14.0 + 17.0 * k as f32,
            10.0,
            Align::Left,
            pal.label,
            1.0,
            l,
        );
    }
}

fn draw_setup(c: &mut Canvas, r: R, pal: &Palette) {
    let st = niruapp::app_state();
    let hov = hovered(SETUP);
    let (lc, rc) = setup_cols(r);
    caps(
        c,
        lc.x,
        lc.y,
        11.0,
        Align::Left,
        pal.text,
        1.0,
        "Audio output",
    );
    txt(
        c,
        lc.x,
        lc.y + 18.0,
        10.0,
        Align::Left,
        pal.label,
        1.0,
        &st.audio,
    );
    caps(
        c,
        rc.x,
        rc.y,
        11.0,
        Align::Left,
        pal.text,
        1.0,
        "MIDI input",
    );
    let midi_line = if st.midi_missing {
        "No MIDI on this system".to_string()
    } else {
        "Notes from these play the drone".to_string()
    };
    txt(
        c,
        rc.x,
        rc.y + 18.0,
        10.0,
        Align::Left,
        pal.label,
        1.0,
        &midi_line,
    );
    for (s, h) in setup_spots(r, &st) {
        let hot = hov == Some(h);
        match h {
            Hit::Device(i) | Hit::Midi(i) => {
                let (list, cur) = if let Hit::Device(_) = h {
                    (&st.devices, st.device)
                } else {
                    (&st.midi_inputs, st.midi_input)
                };
                let on = i == cur;
                c.rrect(
                    s,
                    3.0,
                    if on { pal.accent } else { pal.inset },
                    if on { 0.9 } else { 1.0 },
                );
                if hot && !on {
                    c.rrect(s, 3.0, pal.accent, 0.15);
                }
                let col = if on { on_accent(pal) } else { pal.text };
                let t = fit(c, 10.5, &list[i], s.w - 16.0);
                txt(c, s.x + 8.0, s.cy() - 6.5, 10.5, Align::Left, col, 1.0, &t);
            }
            Hit::Advanced => button(c, s, pal, "More devices", hot, st.advanced),
            Hit::Buffer(i) => button(c, s, pal, &st.buffers[i].to_string(), hot, i == st.buffer),
            Hit::ChannelDown => button(c, s, pal, "-", hot, false),
            Hit::ChannelUp => {
                button(c, s, pal, "+", hot, false);
                let t = if st.midi_channel == 0 {
                    "All channels".to_string()
                } else {
                    format!("Channel {}", st.midi_channel)
                };
                txt(
                    c,
                    s.x - 63.0,
                    s.cy() - 6.5,
                    10.5,
                    Align::Center,
                    pal.text,
                    1.0,
                    &t,
                );
            }
            Hit::Clock => button(c, s, pal, "MIDI clock in", hot, st.clock_in),
            Hit::Sync => button(c, s, pal, sync_label(&st), hot, st.sync),
            Hit::SyncLan => button(c, s, pal, "LAN", hot, st.sync_lan),
            Hit::ClockOut => button(
                c,
                s,
                pal,
                &format!("Clock out: {}", title_case(&st.clock_out)),
                hot,
                st.clock_sending,
            ),
            Hit::Fullscreen => button(
                c,
                s,
                pal,
                if st.fullscreen {
                    "Window"
                } else {
                    "Full screen"
                },
                hot,
                st.fullscreen,
            ),
            _ => {}
        }
    }
    let y = lc.y + 44.0 + LIST_ROWS as f32 * ROW + 8.0;
    caps(
        c,
        lc.x,
        y + 40.0,
        8.5,
        Align::Left,
        pal.label,
        1.0,
        "Buffer (frames)",
    );
    let info = if !st.status.is_empty() {
        st.status.clone()
    } else if !st.record_info.is_empty() {
        st.record_info.clone()
    } else {
        format!("Recordings go to {}.", st.record_dir)
    };
    let info = fit(c, 10.0, &info, r.w - 48.0);
    txt(
        c,
        lc.x,
        r.bottom() - 30.0,
        10.0,
        Align::Left,
        pal.label,
        1.0,
        &info,
    );
}

// ---------------------------------------------------------------- look

fn mix(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x1000_0000_01b3);
}

fn hash_str(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        mix(&mut h, b as u64);
    }
    h
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ id as u64;
    if let Some(hv) = *HOVER.lock().unwrap_or_else(|e| e.into_inner()) {
        if hv.0 == id {
            mix(&mut h, hash_str(&format!("{:?}", hv.1)));
        }
    }
    match id {
        KEY_ROW => {
            for s in [S_KEY_ROOT, S_KEY_SCALE] {
                mix(&mut h, sget(shared, s) as u64);
            }
            mix(&mut h, shared.get(KEY) as u64);
            mix(&mut h, shared.get(SCALE) as u64);
        }
        TIMELINE => {
            mix(&mut h, sget(shared, S_ARC_FORM) as u64);
            mix(&mut h, sget(shared, S_ARC_SECS) as u64);
            mix(&mut h, sget(shared, S_ARC_LEN) as u64);
            mix(&mut h, sget(shared, S_ARC_NEXT) as i64 as u64);
            mix(&mut h, sget(shared, S_ARC_DONE) as u64);
        }
        KEYBOARD => {
            for k in 0..4 {
                mix(&mut h, sget(shared, S_SOUNDING + k).to_bits() as u64);
            }
            mix(&mut h, sget(shared, S_KEY_OCT) as i64 as u64);
            for k in 0..128 {
                if sget(shared, S_UI_KEYS + k) > 0.0 {
                    mix(&mut h, k as u64);
                }
            }
        }
        BAR => {
            if app() {
                let st = niruapp::app_state();
                // The piece is over: stop the app's clock (not the NIRU
                // SYNC group: the other apps play on).
                if sget(shared, S_PIECE) >= 2.0 && st.playing && !st.sync {
                    sset(shared, S_PIECE, 0.0);
                    niruapp::act(niruapp::AppAction::Play);
                }
                mix(&mut h, st.playing as u64);
                mix(&mut h, hash_str(&st.sync_line));
                mix(&mut h, st.sync as u64);
                mix(&mut h, st.recording as u64);
                mix(&mut h, hash_str(&st.record_info));
                mix(&mut h, hash_str(&st.status));
                mix(&mut h, st.midi_input as u64);
                mix(&mut h, sget(shared, S_PIECE) as u64);
            }
        }
        SETUP => {
            let st = niruapp::app_state();
            mix(&mut h, hash_str(&format!("{st:?}")));
        }
        _ => {}
    }
    h
}

// ---------------------------------------------------------------- mouse

fn release_mouse_note(shared: &Shared) -> bool {
    if let Some(k) = MOUSE_NOTE.lock().unwrap_or_else(|e| e.into_inner()).take() {
        sset(shared, S_UI_KEYS + k as usize, 0.0);
        shared.wake();
        return true;
    }
    false
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    // The editor gives the point inside the display (`Plugin::display_mouse`);
    // the spots are laid out in editor coordinates, like the drawing.
    let (x, y) = (x + r.x, y + r.y);
    let hit = hit_at(id, x, y, r, shared);
    match ev {
        MouseEvent::Move => {
            let mut hv = HOVER.lock().unwrap_or_else(|e| e.into_inner());
            let new = hit.map(|h| (id, h));
            if *hv != new {
                *hv = new;
                return true;
            }
            false
        }
        MouseEvent::Up => release_mouse_note(shared),
        MouseEvent::Drag => {
            // Slide along the keyboard.
            if id == KEYBOARD {
                if let Some(Hit::Note(k)) = hit {
                    let cur = *MOUSE_NOTE.lock().unwrap_or_else(|e| e.into_inner());
                    if cur.is_some() && cur != Some(k) {
                        release_mouse_note(shared);
                        press_note(shared, k, 0.8);
                        return true;
                    }
                }
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => match hit {
            Some(Hit::Root) => {
                step_choice(shared, KEY, if dy > 0.0 { 1 } else { -1 });
                true
            }
            Some(Hit::Scale) => {
                step_choice(shared, SCALE, if dy > 0.0 { 1 } else { -1 });
                true
            }
            _ => false,
        },
        MouseEvent::Down { button, .. } => {
            let Some(h) = hit else {
                return false;
            };
            click(h, button, y, r, shared);
            true
        }
    }
}

fn press_note(shared: &Shared, k: u8, vel: f32) {
    *MOUSE_NOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(k);
    sset(shared, S_UI_KEYS + k as usize, vel);
    shared.wake();
}

fn shift_octave(shared: &Shared, d: f32) {
    let o = (sget(shared, S_KEY_OCT) + d).clamp(-2.0, 2.0);
    sset(shared, S_KEY_OCT, o);
    shared.wake();
}

fn click(h: Hit, button: u8, y: f32, r: R, shared: &Shared) {
    let d = if button == 3 { -1 } else { 1 };
    match h {
        Hit::Root => step_choice(shared, KEY, d),
        Hit::Scale => step_choice(shared, SCALE, d),
        Hit::Follow => {
            if following(shared) {
                // Keep what Follow found, set.
                let root = sget(shared, S_KEY_ROOT) as usize;
                let sc = sget(shared, S_KEY_SCALE) as usize;
                edit(shared, KEY, (root + 1) as f32);
                edit(shared, SCALE, (sc + 1) as f32);
            } else {
                edit(shared, KEY, 0.0);
                edit(shared, SCALE, 0.0);
            }
        }
        Hit::Note(k) => {
            // Lower on the key is softer.
            let kr = R::new(r.x, r.y + 14.0, r.w, r.h - 14.0);
            let vel = (0.45 + 0.55 * ((y - kr.y) / kr.h)).clamp(0.3, 1.0);
            press_note(shared, k, vel);
        }
        Hit::OctDown => shift_octave(shared, -1.0),
        Hit::OctUp => shift_octave(shared, 1.0),
        Hit::Play => niruapp::act(niruapp::AppAction::Play),
        Hit::Record => niruapp::act(niruapp::AppAction::Record),
        Hit::MidiIn => {
            let st = niruapp::app_state();
            let n = st.midi_inputs.len().max(1);
            let next = (st.midi_input as i32 + d).rem_euclid(n as i32) as usize;
            niruapp::act(niruapp::AppAction::MidiInput(next));
        }
        Hit::Device(i) => niruapp::act(niruapp::AppAction::Device(i)),
        Hit::Midi(i) => niruapp::act(niruapp::AppAction::MidiInput(i)),
        Hit::Buffer(i) => niruapp::act(niruapp::AppAction::Buffer(i)),
        Hit::Advanced => niruapp::act(niruapp::AppAction::Advanced),
        Hit::ChannelDown => niruapp::act(niruapp::AppAction::MidiChannel(-1)),
        Hit::ChannelUp => niruapp::act(niruapp::AppAction::MidiChannel(1)),
        Hit::Clock => niruapp::act(niruapp::AppAction::ClockIn),
        Hit::Sync => niruapp::act(niruapp::AppAction::Sync),
        Hit::SyncLan => niruapp::act(niruapp::AppAction::SyncLan),
        Hit::ClockOut => niruapp::act(niruapp::AppAction::ClockOut),
        Hit::Fullscreen => niruapp::act(niruapp::AppAction::Fullscreen),
        Hit::Macro(_) | Hit::Timeline | Hit::Mark(_) | Hit::Wheel => {}
    }
}

// ---------------------------------------------------------------- keys

pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    if ev.ctrl || ev.alt || !app() || shared.text_focused() {
        return false;
    }
    match ev.key {
        Some(Key::Up) => {
            shift_octave(shared, 1.0);
            return true;
        }
        Some(Key::Down) => {
            shift_octave(shared, -1.0);
            return true;
        }
        _ => {}
    }
    let base =
        char::from_u32(if ev.base != 0 { ev.base } else { ev.sym }).map(|c| c.to_ascii_lowercase());
    if let Some(i) = base.and_then(|c| PLAY_KEYS.iter().position(|k| *k == c)) {
        let mut held = KEY_NOTES.lock().unwrap_or_else(|e| e.into_inner());
        if held[i].is_none() {
            let note = key_base(shared) as i32 + i as i32 + if ev.shift { 12 } else { 0 };
            let note = note.clamp(0, 127) as u8;
            held[i] = Some(note);
            sset(shared, S_UI_KEYS + note as usize, 0.8);
            shared.wake();
        }
        return true;
    }
    false
}

pub fn key_up(sym: u32, shared: &Shared) {
    let mut held = KEY_NOTES.lock().unwrap_or_else(|e| e.into_inner());
    let lift = |i: usize, held: &mut [Option<u8>; 13]| {
        if let Some(n) = held[i].take() {
            sset(shared, S_UI_KEYS + n as usize, 0.0);
            shared.wake();
        }
    };
    if sym == KEYS_ALL_UP {
        for i in 0..PLAY_KEYS.len() {
            lift(i, &mut held);
        }
        return;
    }
    let c = char::from_u32(sym).map(|c| c.to_ascii_lowercase());
    if let Some(i) = c.and_then(|c| PLAY_KEYS.iter().position(|k| *k == c)) {
        lift(i, &mut held);
    }
}

// ---------------------------------------------------------------- help

pub fn help(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    // The editor gives the point inside the display (`Plugin::display_mouse`);
    // the spots are laid out in editor coordinates, like the drawing.
    let (x, y) = (x + r.x, y + r.y);
    if id == EVENTS_TEXT || id == SHAPE_TEXT {
        return None;
    }
    let h = hit_at(id, x, y, r, shared)?;
    Some(match h {
        Hit::Root => "The key's root: click, right-click or scroll".into(),
        Hit::Scale => "The scale: click, right-click or scroll".into(),
        Hit::Follow => {
            if following(shared) {
                "Following the held notes; click to keep this key".into()
            } else {
                "Click to follow the held notes again".into()
            }
        }
        Hit::Macro(k) => MACROS[k.min(4)].2.into(),
        Hit::Timeline => {
            if sget(shared, S_ARC_FORM) < 0.5 {
                "No Arc: the drone wanders freely".into()
            } else {
                "Where the piece is; it follows the song position".into()
            }
        }
        Hit::Mark(k) => {
            let form = (sget(shared, S_ARC_FORM) as usize).clamp(1, FORMS.len());
            let (u, t) = FORMS[form - 1].marks[k.min(FORMS[form - 1].marks.len() - 1)];
            let len = sget(shared, S_ARC_LEN);
            format!("{}: {t}", mmss(u * len))
        }
        Hit::Note(k) => format!(
            "{}{}: click to play",
            NOTE_NAMES[k as usize % 12],
            k as i32 / 12 - 1
        ),
        Hit::OctDown => "The keyboard an octave lower".into(),
        Hit::OctUp => "The keyboard an octave higher".into(),
        Hit::Play => "Play a whole piece from the key's root (with Sync: every app)".into(),
        Hit::Sync => "NIRU SYNC: one tempo and beat with the other apps".into(),
        Hit::SyncLan => "Also sync with apps on the local network".into(),
        Hit::ClockOut => "MIDI clock to hardware: off, while leading, always".into(),
        Hit::Record => "Record what you hear to ~/Music/NIRUDRONE".into(),
        Hit::MidiIn => "MIDI input: click for the next one".into(),
        Hit::Wheel => "How a MIDI keyboard's controls play it".into(),
        Hit::Device(_) => "Play through this output".into(),
        Hit::Midi(_) => "Listen to this MIDI input".into(),
        Hit::Buffer(_) => "Smaller answers quicker, larger is safer".into(),
        Hit::Advanced => "Show every audio device".into(),
        Hit::ChannelDown | Hit::ChannelUp => "Listen to one MIDI channel, or all".into(),
        Hit::Clock => "Follow a MIDI clock's tempo and start".into(),
        Hit::Fullscreen => "Full screen or a window".into(),
    })
}

/// Clicks through the real editor (`gui::probe`, the path a host window
/// takes) on the centre of every spot each display lists, at scale 1.0
/// and 1.5: the display must find that very spot. The displays get points
/// relative to their rect, the spots are laid out like the drawing.
#[cfg(test)]
mod click_tests {
    use super::*;
    use niruaudio::gui::editor::{ALL_PAGES, MODAL_PAGE};
    use niruaudio::gui::probe::Probe;

    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn every_spot_answers_where_it_is_drawn() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for s in [1.0f32, 1.5] {
            let mut p = Probe::new::<crate::NiruDrone>(s);
            let mut checked = 0;
            for (id, rect, page) in p.displays() {
                if page == MODAL_PAGE {
                    continue;
                }
                if page != ALL_PAGES {
                    p.page(page as usize);
                }
                let spots = spots(id, rect, &p.shared);
                for (r, h) in &spots {
                    let (x, y) = (r.cx(), r.cy());
                    // The spot the display itself would pick there.
                    let want = spots.iter().find(|(q, _)| q.contains(x, y)).map(|q| q.1);
                    *HOVER.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    p.move_to(x, y);
                    let got = HOVER.lock().unwrap_or_else(|e| e.into_inner()).map(|v| v.1);
                    assert_eq!(got, want, "display {id} spot {h:?} at scale {s}");
                    // Hover help, given the point as the editor gives it.
                    let t = help(id, x - rect.x, y - rect.y, rect, &p.shared);
                    assert!(t.is_some(), "display {id} spot {h:?}: no help");
                    checked += 1;
                }
            }
            assert!(checked > 10, "{checked} spots");
            // The big display's help (relative to it too).
            let r = p.display_rect(crate::display::MAIN).unwrap();
            let (hx, hy) = (20.0, r.h * 0.5);
            assert!(crate::display::help(hx, hy, r).is_some());
        }
    }
}

//! The editor's own drawing and handling besides the void screen: the key
//! display, the macros' lines, MIDI learn, the pads, the keyboard row, the
//! bar beside it (PLAY, RECORD, SYNC and the MIDI input in the app), the
//! words on the pages and the app's SETUP page. Each display lists its
//! spots once (`spots`); drawing, the mouse and the help read that list.
use crate::display::*;
use crate::layout::MACROS;
use crate::objects::{OBJECT_LINES, OBJECT_NAMES};
use crate::params::*;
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
pub const LEARN: u32 = 3;
pub const KEYBOARD: u32 = 4;
pub const BAR: u32 = 5;
pub const SETUP: u32 = 6;
pub const PADS: u32 = 7;
pub const VEIL_TEXT: u32 = 8;
pub const WRAITH_TEXT: u32 = 9;
pub const GHOST_TEXT: u32 = 10;
pub const SPACE_TEXT: u32 = 11;
pub const SOURCE_TEXT: u32 = 12;

/// How many data words MIDI learn keeps (one per macro: CC + 1).
pub const LEARN_WORDS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Root,
    Scale,
    Follow,
    Macro(usize),
    Learn(usize),
    Pad(u8),
    Note(u8),
    OctDown,
    OctUp,
    Play,
    Record,
    MidiIn,
    Wheel,
    Device(usize),
    Buffer(usize),
    Advanced,
    Midi(usize),
    ChannelDown,
    ChannelUp,
    Clock,
    Fullscreen,
    Sync,
    SyncLan,
    ClockOut,
}

static HOVER: Mutex<Option<(u32, Hit)>> = Mutex::new(None);
static MOUSE_NOTE: Mutex<Option<u8>> = Mutex::new(None);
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

fn step_choice(shared: &Shared, i: usize, d: i32, from: i32) {
    let n = (PARAMS[i].max - PARAMS[i].min) as i32 + 1;
    let span = n - from;
    let v = (shared.get(i).round() as i32 - from + d).rem_euclid(span) + from;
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

fn following(shared: &Shared) -> bool {
    shared.get(ROOT) < 0.5
}

fn key_base(shared: &Shared) -> u8 {
    (48 + 12 * sget(shared, S_KEY_OCT).round().clamp(-2.0, 2.0) as i32) as u8
}

fn bits(shared: &Shared, base: usize, key: u8) -> bool {
    let b = sget(shared, base + (key / 32) as usize).to_bits();
    b & (1 << (key % 32)) != 0
}

/// The learned controller of macro `k` (None: not learned).
pub fn learned(shared: &Shared, k: usize) -> Option<u8> {
    let w = shared.data_get(k);
    (w > 0 && w <= 128).then(|| (w - 1) as u8)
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

fn cells(r: R, n: usize) -> Vec<R> {
    let w = r.w / n as f32;
    (0..n)
        .map(|k| R::new(r.x + w * k as f32 + 4.0, r.y, w - 8.0, r.h))
        .collect()
}

fn macro_spots(r: R) -> Vec<(R, Hit)> {
    cells(r, 8)
        .into_iter()
        .enumerate()
        .map(|(k, c)| (c, Hit::Macro(k)))
        .collect()
}

fn learn_spots(r: R) -> Vec<(R, Hit)> {
    cells(r, 8)
        .into_iter()
        .enumerate()
        .map(|(k, c)| (R::new(c.x + 16.0, c.y, c.w - 32.0, c.h), Hit::Learn(k)))
        .collect()
}

/// The pads: bank A (actions) on top, bank B (objects) below.
fn pad_spots(r: R) -> Vec<(R, Hit)> {
    let row = (r.h - 30.0) / 2.0;
    let mut v = Vec::new();
    for (k, c) in cells(R::new(r.x, r.y + 22.0, r.w, row - 4.0), 8)
        .into_iter()
        .enumerate()
    {
        v.push((c, Hit::Pad(36 + k as u8)));
    }
    for (k, c) in cells(R::new(r.x, r.y + 26.0 + row, r.w, row - 4.0), 8)
        .into_iter()
        .enumerate()
    {
        v.push((c, Hit::Pad(44 + k as u8)));
    }
    v
}

fn is_black(k: u8) -> bool {
    matches!(k % 12, 1 | 3 | 6 | 8 | 10)
}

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
    for (kr, k, _) in keyboard_keys(r, key_base(shared).saturating_sub(12)) {
        v.push((kr, Hit::Note(k)));
    }
    v
}

fn bar_spots(r: R) -> Vec<(R, Hit)> {
    if !app() {
        return vec![(r, Hit::Wheel)];
    }
    let w = (r.w - 8.0) / 3.0;
    vec![
        (R::new(r.x, r.y + 6.0, w, 30.0), Hit::Play),
        (R::new(r.x + w + 4.0, r.y + 6.0, w, 30.0), Hit::Record),
        (R::new(r.x + 2.0 * (w + 4.0), r.y + 6.0, w, 30.0), Hit::Sync),
        (R::new(r.x, r.y + 44.0, r.w, 30.0), Hit::MidiIn),
    ]
}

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

fn sync_label(st: &niruapp::AppState) -> &'static str {
    if st.sync {
        "Sync"
    } else {
        "Sync off"
    }
}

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

fn spots(id: u32, r: R, shared: &Shared) -> Vec<(R, Hit)> {
    match id {
        KEY_ROW => key_spots(r),
        MACRO_TEXT => macro_spots(r),
        LEARN => learn_spots(r),
        PADS => pad_spots(r),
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
        LEARN => draw_learn(c, r, shared, pal),
        PADS => draw_pads(c, r, shared, pal),
        KEYBOARD => draw_keyboard(c, r, shared, pal),
        BAR => draw_bar(c, r, shared, pal),
        SETUP => draw_setup(c, r, pal),
        VEIL_TEXT => {
            let o = (shared.get(VEIL_OBJECT) as usize).min(7);
            let t = (shared.get(VEIL_MORPH_TO) as usize).min(7);
            draw_words(
                c,
                r,
                pal,
                &[
                    OBJECT_NAMES[o],
                    OBJECT_LINES[o],
                    "",
                    "Morphs toward:",
                    OBJECT_NAMES[t],
                ],
            )
        }
        WRAITH_TEXT => {
            let o = (shared.get(WRAITH_OBJECT) as usize).min(7);
            draw_words(c, r, pal, &[OBJECT_NAMES[o], OBJECT_LINES[o]])
        }
        GHOST_TEXT => draw_words(c, r, pal, GHOST_WORDS),
        SPACE_TEXT => draw_words(c, r, pal, SPACE_WORDS),
        SOURCE_TEXT => {
            let src = (shared.get(VEIL_SOURCE) as usize).min(2);
            draw_words(c, r, pal, SOURCE_WORDS[src])
        }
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
    let root = (sget(shared, S_ROOT) as usize).min(11);
    let sc = (shared.get(SCALE) as usize).min(SCALES.len() - 1);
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
        SCALES[sc],
    );
    let follow = following(shared);
    let (fr, _) = spots[2];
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
        if follow { "FOLLOW BED" } else { "SET" },
    );
}

fn draw_macro_text(c: &mut Canvas, r: R, pal: &Palette) {
    for (k, cell) in cells(r, 8).into_iter().enumerate() {
        let t = fit(c, 8.5, MACROS[k].2, cell.w);
        txt(
            c,
            cell.cx(),
            r.y + 2.0,
            8.5,
            Align::Center,
            pal.label,
            1.0,
            &t,
        );
    }
}

fn draw_learn(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let hov = hovered(LEARN);
    let armed = sget(shared, S_LEARN_ARM) as usize;
    for (s, h) in learn_spots(r) {
        let Hit::Learn(k) = h else { continue };
        let on = armed == k + 1;
        let label = if on {
            "Move a control".to_string()
        } else {
            match learned(shared, k) {
                Some(cc) => format!("CC {cc}"),
                None => "Learn".to_string(),
            }
        };
        let lit = on || learned(shared, k).is_some();
        c.rrect(
            s,
            3.0,
            if on { pal.accent } else { pal.inset },
            if on { 0.9 } else { 1.0 },
        );
        if hov == Some(h) && !on {
            c.rrect(s, 3.0, pal.accent, 0.15);
        }
        let col = if on { on_accent(pal) } else { pal.text };
        caps(
            c,
            s.cx(),
            s.cy() - 5.0,
            8.0,
            Align::Center,
            col,
            if lit { 1.0 } else { 0.55 },
            &label,
        );
    }
}

fn draw_pads(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let hov = hovered(PADS);
    let ch = shared.get(PAD_CH) as usize;
    let head = if ch == 0 {
        "PADS  (pad channel off: click them here)".to_string()
    } else {
        format!("PADS  channel {ch}, notes 36 to 43 and 44 to 51")
    };
    caps(
        c,
        r.x + 4.0,
        r.y + 2.0,
        8.5,
        Align::Left,
        pal.label,
        1.0,
        &head,
    );
    let last = sget(shared, S_PAD) as i32;
    let age = sget(shared, S_PAD_AGE);
    let vobj = shared.get(VEIL_OBJECT) as i32;
    for (s, h) in pad_spots(r) {
        let Hit::Pad(key) = h else { continue };
        let flash = last == key as i32 && age < 0.4;
        let on = match key {
            36 => sget(shared, S_HOLD) >= 0.5,
            38 => shared.get(FREEZE) >= 0.5,
            42 => shared.get(SINK) >= 0.5,
            44..=51 => vobj == key as i32 - 44,
            _ => false,
        };
        let label = if key <= 43 {
            PAD_ACTIONS[(key - 36) as usize].to_string()
        } else {
            crate::objects::OBJECT_SHORT[(key - 44) as usize].to_string()
        };
        button(c, s, pal, &label, hov == Some(h) || flash, on || flash);
        c.text(
            Face::Mono,
            6.5,
            s.right() - 4.0,
            s.y + 2.0,
            Align::Right,
            if on || flash {
                on_accent(pal)
            } else {
                pal.label
            },
            0.7,
            &key.to_string(),
        );
    }
}

fn draw_keyboard(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let base = key_base(shared);
    let lo = base.saturating_sub(12);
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
            "Keys Z to M play C to B, Shift an octave up, arrows move"
        } else {
            "Click to play: below the split the bed"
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
    let split = SPLIT_LO + shared.get(SPLIT) as u8;
    let zone = shared.get(VEIL_SOURCE) as usize == SRC_ZONE;
    let keys = keyboard_keys(r, lo);
    for pass in [false, true] {
        for (kr, k, black) in keys.iter().filter(|x| x.2 == pass) {
            let veil = bits(shared, S_VEIL_BITS, *k);
            let wraith =
                bits(shared, S_WRAITH_BITS, *k) || sget(shared, S_UI_KEYS + *k as usize) > 0.0;
            let mut base_col = if *black {
                Rgb(24, 22, 20)
            } else {
                Rgb(226, 220, 208)
            };
            if zone && *k < split && !*black {
                base_col = Rgb(196, 188, 176);
            }
            c.rect(*kr, base_col, 1.0);
            if veil {
                c.rect(*kr, pal.accent, if *black { 0.55 } else { 0.4 });
            } else if wraith {
                c.rect(*kr, pal.accent, if *black { 0.9 } else { 0.75 });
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
            if zone && *k == split && !*black {
                c.rect(R::new(kr.x - 1.0, kr.y, 2.0, kr.h), pal.accent, 1.0);
            }
        }
    }
}

fn draw_bar(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let hov = hovered(BAR);
    if !app() {
        lcd(c, r, pal);
        for (k, line) in [
            "MOD WHEEL   BOW AND SCRAPE",
            "BEND        THE MELODY",
            "PEDAL       HOLD THE BED",
            "PADS 36-51  ACTIONS, OBJECTS",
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
                    "THE BED HOLDS THE ROOT".to_string()
                } else {
                    let name = st
                        .midi_inputs
                        .get(st.midi_input)
                        .cloned()
                        .unwrap_or_else(|| "AUTO (HARDWARE)".into());
                    format!("MIDI  {}", name.to_uppercase())
                };
                let line = fit(c, 8.0, &line, s.w - 16.0);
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

const GHOST_WORDS: &[&str] = &[
    "The ghost remembers the melody's phrases.",
    "By the Ghost amount some come back after",
    "the wait: slower, softer, notes missing,",
    "out of tune, sometimes lower. The Ghost",
    "pad (39) calls the last phrase back now.",
];
const SOURCE_WORDS: [&[&str]; 3] = [
    &[
        "Zone: keys below the split play the bed,",
        "keys above it the melody.",
    ],
    &[
        "Channel: the bed listens to its own MIDI",
        "channel, everything else is the melody.",
    ],
    &[
        "Latch: play the melody, press Hold, and",
        "the chord you played becomes the bed.",
    ],
];
const SPACE_WORDS: &[&str] = &[
    "Everything is tuned to the key: the shadow leans to the root's chord,",
    "and Tuning makes the echoes and the hall ring on it.",
];

/// Lines of text; a line too wide wraps at its words. The first line is
/// the heading.
fn draw_words(c: &mut Canvas, r: R, pal: &Palette, lines: &[&str]) {
    let w = r.w - 20.0;
    let mut y = r.y + 10.0;
    for (k, l) in lines.iter().enumerate() {
        let col = if k == 0 { pal.text } else { pal.label };
        let mut cur = String::new();
        for word in l.split(' ') {
            let next = if cur.is_empty() {
                word.to_string()
            } else {
                format!("{cur} {word}")
            };
            if !cur.is_empty() && c.text_width(Face::Sans, 10.0, &next, 0.0) > w {
                let t = fit(c, 10.0, &cur, w);
                txt(c, r.x + 10.0, y, 10.0, Align::Left, col, 1.0, &t);
                y += 16.0;
                cur = word.to_string();
            } else {
                cur = next;
            }
        }
        let t = fit(c, 10.0, &cur, w);
        txt(c, r.x + 10.0, y, 10.0, Align::Left, col, 1.0, &t);
        y += 16.0;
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
        "Notes from these play it".to_string()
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
            mix(&mut h, sget(shared, S_ROOT) as u64);
            mix(&mut h, shared.get(SCALE) as u64);
            mix(&mut h, shared.get(ROOT) as u64);
        }
        LEARN => {
            mix(&mut h, sget(shared, S_LEARN_ARM) as u64);
            for k in 0..LEARN_WORDS {
                mix(&mut h, shared.data_get(k) as u64);
            }
        }
        PADS => {
            mix(&mut h, sget(shared, S_HOLD) as u64);
            mix(&mut h, shared.get(FREEZE) as u64);
            mix(&mut h, shared.get(SINK) as u64);
            mix(&mut h, shared.get(VEIL_OBJECT) as u64);
            mix(&mut h, shared.get(PAD_CH) as u64);
            mix(&mut h, sget(shared, S_PAD) as i64 as u64);
            mix(&mut h, (sget(shared, S_PAD_AGE) < 0.4) as u64);
        }
        VEIL_TEXT => {
            mix(&mut h, shared.get(VEIL_OBJECT) as u64);
            mix(&mut h, shared.get(VEIL_MORPH_TO) as u64);
        }
        WRAITH_TEXT => mix(&mut h, shared.get(WRAITH_OBJECT) as u64),
        SOURCE_TEXT => mix(&mut h, shared.get(VEIL_SOURCE) as u64),
        KEYBOARD => {
            for k in 0..4 {
                mix(&mut h, sget(shared, S_VEIL_BITS + k).to_bits() as u64);
                mix(&mut h, sget(shared, S_WRAITH_BITS + k).to_bits() as u64);
            }
            mix(&mut h, sget(shared, S_KEY_OCT) as i64 as u64);
            mix(&mut h, shared.get(SPLIT) as u64);
            mix(&mut h, shared.get(VEIL_SOURCE) as u64);
            for k in 0..128 {
                if sget(shared, S_UI_KEYS + k) > 0.0 {
                    mix(&mut h, k as u64);
                }
            }
        }
        BAR => {
            if app() {
                let st = niruapp::app_state();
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
                step_choice(shared, ROOT, if dy > 0.0 { 1 } else { -1 }, 1);
                true
            }
            Some(Hit::Scale) => {
                step_choice(shared, SCALE, if dy > 0.0 { 1 } else { -1 }, 0);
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
        Hit::Root => {
            if following(shared) {
                edit(shared, ROOT, sget(shared, S_ROOT) + 1.0);
            } else {
                step_choice(shared, ROOT, d, 1);
            }
        }
        Hit::Scale => step_choice(shared, SCALE, d, 0),
        Hit::Follow => {
            if following(shared) {
                edit(shared, ROOT, sget(shared, S_ROOT) + 1.0);
            } else {
                edit(shared, ROOT, 0.0);
            }
        }
        Hit::Learn(k) => {
            if button == 3 {
                // Right-click forgets the controller.
                if learned(shared, k).is_some() {
                    shared.data_edit(k, 0);
                }
                sset(shared, S_LEARN_ARM, 0.0);
            } else {
                let armed = sget(shared, S_LEARN_ARM) as usize;
                sset(
                    shared,
                    S_LEARN_ARM,
                    if armed == k + 1 { 0.0 } else { (k + 1) as f32 },
                );
            }
            shared.wake();
        }
        Hit::Pad(key) => {
            sset(shared, S_UI_PAD, key as f32);
            shared.wake();
        }
        Hit::Note(k) => {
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
        Hit::Macro(_) | Hit::Wheel => {}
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
    if matches!(
        id,
        VEIL_TEXT | WRAITH_TEXT | GHOST_TEXT | SPACE_TEXT | SOURCE_TEXT
    ) {
        return None;
    }
    let h = hit_at(id, x, y, r, shared)?;
    Some(match h {
        Hit::Root => "The root: click, right-click or scroll".into(),
        Hit::Scale => "The scale: click, right-click or scroll".into(),
        Hit::Follow => {
            if following(shared) {
                "Following the bed; click to keep this root".into()
            } else {
                "Click to follow the bed's lowest note".into()
            }
        }
        Hit::Macro(k) => MACROS[k.min(7)].2.into(),
        Hit::Learn(k) => match learned(shared, k) {
            Some(cc) => format!("CC {cc}; right-click forgets it"),
            None => "Click, then move a MIDI control".into(),
        },
        Hit::Pad(key) => match key {
            36 => "Hold: the bed keeps sounding".into(),
            37 => "Strike the bed's object".into(),
            38 => "Freeze the hall".into(),
            39 => "Call the last phrase back now".into(),
            40 => "Omen: a new dark sound".into(),
            41 => "The bed's next object".into(),
            42 => "Sink: the hall's tail falls".into(),
            43 => "Hush: let everything go".into(),
            k => format!("Bed object: {}", OBJECT_NAMES[(k - 44).min(7) as usize]),
        },
        Hit::Note(k) => format!(
            "{}{}: click to play",
            NOTE_NAMES[k as usize % 12],
            k as i32 / 12 - 1
        ),
        Hit::OctDown => "The keyboard an octave lower".into(),
        Hit::OctUp => "The keyboard an octave higher".into(),
        Hit::Play => "The bed holds the root (Sync: every app)".into(),
        Hit::Sync => "NIRU SYNC: one tempo with the other apps".into(),
        Hit::SyncLan => "Also sync with apps on the network".into(),
        Hit::ClockOut => "MIDI clock to hardware: off, lead, always".into(),
        Hit::Record => "Record to ~/Music/NIRUSVARTSYNTH".into(),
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
            let mut p = Probe::new::<crate::NiruSvartSynth>(s);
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
            let (hx, hy) = (r.w * 0.5, r.h * 0.5);
            assert!(crate::display::help(hx, hy, r).is_some());
        }
    }
}

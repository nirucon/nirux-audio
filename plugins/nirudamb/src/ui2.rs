//! The 0.19 editor parts: the key map strip and the on-screen keyboard,
//! playing from the computer keyboard (KEYS), the sound picker on the MIX
//! page, the F1 help sheet, undo and redo, and the INPUT and MIDI pages.
//! Coordinates are editor coordinates (ui.rs adds the display's origin).
#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]
use crate::damb::{scope, trigger_word, KS_NAMES, TRIG_CC, TRIG_NOTE, TRIG_PROGRAM};
use crate::live;
use crate::names::NOTE_NAMES;
use crate::params::*;
use crate::ui::{key_cap, mono, txt, AMBER, GREEN, INK, INK_DIM, RED, SLOT};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{self, MouseEvent};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

/// Display ids of this module.
pub const HELP: u32 = 30;
pub const IN_INFO: u32 = 31;
pub const RS_INFO: u32 = 32;
pub const ROUTING: u32 = 33;

/// One colour per channel (key map lanes, routing columns).
/// PULSE's colour (strip, routing, the step grid).
pub const PULSE_COLOR: Rgb = Rgb(200, 92, 64);

/// The colour of routing target `t`.
pub fn target_color(t: usize) -> Rgb {
    if t < CHANNELS {
        CH_COLORS[t]
    } else if t == ROUTE_PULSE {
        PULSE_COLOR
    } else {
        AMBER
    }
}

pub const CH_COLORS: [Rgb; CHANNELS] = [
    Rgb(206, 98, 66),
    Rgb(222, 172, 78),
    Rgb(126, 176, 108),
    Rgb(98, 154, 196),
    Rgb(166, 118, 196),
    Rgb(206, 202, 186),
];

// ------------------------------------------------------------- state

/// Keys play notes (the computer keyboard).
static KEYS_ON: AtomicBool = AtomicBool::new(false);
/// The computer keyboard's lowest C (MIDI note).
static BASE: AtomicI32 = AtomicI32::new(48);
static VELOCITY: AtomicU32 = AtomicU32::new(100);
/// Computer keys held: (unshifted keysym, note).
static HELD: Mutex<Vec<(u32, u8)>> = Mutex::new(Vec::new());
/// The on-screen key the mouse plays.
static MOUSE_NOTE: Mutex<Option<u8>> = Mutex::new(None);
static HELP_OPEN: AtomicBool = AtomicBool::new(false);
/// Bumped on every change these displays draw (keys, picker, help).
static GEN: AtomicU64 = AtomicU64::new(0);

fn bump() {
    GEN.fetch_add(1, Ordering::Relaxed);
}

pub fn gen() -> u64 {
    GEN.load(Ordering::Relaxed)
}

pub fn keys_on() -> bool {
    KEYS_ON.load(Ordering::Relaxed)
}

pub fn set_keys(on: bool, shared: &Shared) {
    KEYS_ON.store(on, Ordering::Relaxed);
    if !on {
        release_all(shared);
    }
    bump();
}

/// The F1 sheet is open (`EditorSpec::modal`).
pub fn modal(_shared: &Shared) -> Option<u32> {
    HELP_OPEN.load(Ordering::Relaxed).then_some(HELP)
}

pub fn help_open() -> bool {
    HELP_OPEN.load(Ordering::Relaxed)
}

pub fn set_help(on: bool) {
    HELP_OPEN.store(on, Ordering::Relaxed);
    bump();
}

/// A note from the editor to the instrument.
pub fn play(shared: &Shared, on: bool, key: u8, vel: f32) {
    if let Some(h) = live::handoff_for(shared) {
        h.notes.push(
            on,
            key.min(127),
            (vel.clamp(0.0, 1.0) * 127.0).round() as u8,
        );
        shared.wake();
    }
}

fn release_all(shared: &Shared) {
    let held: Vec<(u32, u8)> = std::mem::take(&mut *HELD.lock().unwrap_or_else(|e| e.into_inner()));
    for (_, n) in held {
        play(shared, false, n, 0.0);
    }
    if let Some(n) = MOUSE_NOTE.lock().unwrap_or_else(|e| e.into_inner()).take() {
        play(shared, false, n, 0.0);
    }
}

// ------------------------------------------------------------- keys

/// The computer keyboard's piano: unshifted keysym to semitone above the
/// lowest C. Two rows like a piano (A S D F... white, W E T Y U... black);
/// ; and ' (or Ö and Ä) go on past the octave.
fn piano(sym: u32) -> Option<i32> {
    let s = match sym {
        0x61 => 0,         // a
        0x77 => 1,         // w
        0x73 => 2,         // s
        0x65 => 3,         // e
        0x64 => 4,         // d
        0x66 => 5,         // f
        0x74 => 6,         // t
        0x67 => 7,         // g
        0x79 => 8,         // y
        0x68 => 9,         // h
        0x75 => 10,        // u
        0x6a => 11,        // j
        0x6b => 12,        // k
        0x6f => 13,        // o
        0x6c => 14,        // l
        0x70 => 15,        // p
        0x3b | 0xf6 => 16, // ; ö
        0x27 | 0xe4 => 17, // ' ä
        _ => return None,
    };
    Some(s)
}

/// The letter on the on-screen key `note` (KEYS on), if any.
fn letter(note: u8) -> Option<&'static str> {
    const L: [&str; 18] = [
        "A", "W", "S", "E", "D", "F", "T", "G", "Y", "H", "U", "J", "K", "O", "L", "P", ";", "'",
    ];
    let d = note as i32 - BASE.load(Ordering::Relaxed);
    (0..18).contains(&d).then(|| L[d as usize])
}

fn lower(sym: u32) -> u32 {
    // A to Z and the Latin-1 capitals (not the multiplication sign).
    if (0x41..=0x5a).contains(&sym) || ((0xc0..=0xde).contains(&sym) && sym != 0xd7) {
        sym + 0x20
    } else {
        sym
    }
}

/// Keys for every page: F1 help, undo, redo; with KEYS on the piano and
/// its keys. Some(taken) when handled here, None for ui.rs's own keys.
pub fn key(ev: &KeyEvent, shared: &Shared) -> Option<bool> {
    // F1: the help sheet; Escape closes it.
    if ev.sym == 0xffbe {
        set_help(!help_open());
        return Some(true);
    }
    if help_open() {
        if ev.key == Some(Key::Escape) {
            set_help(false);
        }
        return Some(true);
    }
    if ev.key == Some(Key::Escape) && picker_open() {
        close_picker();
        return Some(true);
    }
    let base = lower(if ev.base != 0 { ev.base } else { ev.sym });
    if ev.ctrl && !ev.alt {
        // Ctrl+Z undo, Ctrl+Shift+Z or Ctrl+Y redo.
        let undo = |redo: bool| {
            if let Some(h) = live::handoff_for(shared) {
                let mut u = h.undo.lock().unwrap_or_else(|e| e.into_inner());
                let done = if redo { u.redo(shared) } else { u.undo(shared) };
                shared.set_status(match (redo, done) {
                    (false, true) => "UNDO",
                    (true, true) => "REDO",
                    (false, false) => "NOTHING TO UNDO",
                    (true, false) => "NOTHING TO REDO",
                });
            }
        };
        match base {
            0x7a if ev.shift => undo(true),
            0x7a => undo(false),
            0x79 => undo(true),
            _ => return Some(false),
        }
        bump();
        return Some(true);
    }
    if !keys_on() || ev.alt {
        return None;
    }
    // KEYS on: the piano rows.
    if let Some(semi) = piano(base) {
        let note = (BASE.load(Ordering::Relaxed) + semi).clamp(0, 127) as u8;
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        if !held.iter().any(|h| h.0 == base) {
            held.push((base, note));
            let v = VELOCITY.load(Ordering::Relaxed) as f32 / 127.0;
            play(shared, true, note, v);
            bump();
        }
        return Some(true);
    }
    match base {
        // Z and X: an octave down or up; C and V: softer or harder.
        0x7a | 0x78 => {
            let d = if base == 0x7a { -12 } else { 12 };
            let b = (BASE.load(Ordering::Relaxed) + d).clamp(0, 108);
            BASE.store(b, Ordering::Relaxed);
            shared.set_status(&format!("KEYS FROM {}", NOTE_NAMES[b as usize]));
        }
        0x63 | 0x76 => {
            let v = VELOCITY.load(Ordering::Relaxed) as i32 + if base == 0x63 { -20 } else { 20 };
            let v = v.clamp(10, 127) as u32;
            VELOCITY.store(v, Ordering::Relaxed);
            shared.set_status(&format!("KEY VELOCITY {v}"));
        }
        _ => return None,
    }
    bump();
    Some(true)
}

/// A key let go (unshifted keysym; `KEYS_ALL_UP`: the window lost the
/// keyboard focus, every key and the mouse's note let go).
pub fn key_up(sym: u32, shared: &Shared) {
    if sym == niruaudio::gui::editor::KEYS_ALL_UP {
        release_all(shared);
        bump();
        return;
    }
    let sym = lower(sym);
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = held.iter().position(|h| h.0 == sym) {
        let (_, n) = held.remove(i);
        play(shared, false, n, 0.0);
        bump();
    }
}

// ------------------------------------------------------------- key map

pub struct Keymap {
    /// The KEYS button, octave down and up.
    pub toggle: R,
    pub down: R,
    pub up: R,
    /// The lanes (channel key ranges) and the keys.
    pub lanes: R,
    pub keys: R,
}

/// The channel lanes over the keys (tall enough for their labels).
const KEYMAP_LANES_H: f32 = 24.0;
/// The keymap's smallest text: group names, octave names, key letters.
const KEYMAP_TEXT: f32 = 8.0;

pub fn keymap_layout(r: R) -> Keymap {
    // KEYS, then its octave and velocity on a line of their own, then
    // the octave buttons.
    let toggle = R::new(r.x, r.y + 1.0, 64.0, 22.0);
    let down = R::new(r.x, r.y + 38.0, 30.0, r.h - 38.0);
    let up = R::new(r.x + 34.0, r.y + 38.0, 30.0, r.h - 38.0);
    let kx = r.x + 72.0;
    let lanes = R::new(kx, r.y, r.right() - kx, KEYMAP_LANES_H);
    let keys = R::new(
        kx,
        r.y + KEYMAP_LANES_H + 2.0,
        r.right() - kx,
        r.h - KEYMAP_LANES_H - 2.0,
    );
    Keymap {
        toggle,
        down,
        up,
        lanes,
        keys,
    }
}

const WHITE_COUNT: usize = 75;

fn is_black(n: u8) -> bool {
    matches!(n % 12, 1 | 3 | 6 | 8 | 10)
}

/// White keys below `n`.
fn white_index(n: u8) -> usize {
    (0..n).filter(|k| !is_black(*k)).count()
}

/// The rect of key `n` in the key area `k`.
fn key_rect(k: R, n: u8) -> R {
    let kw = k.w / WHITE_COUNT as f32;
    if is_black(n) {
        let x = k.x + white_index(n) as f32 * kw - kw * 0.32;
        R::new(x, k.y, kw * 0.64, k.h * 0.6)
    } else {
        R::new(k.x + white_index(n) as f32 * kw, k.y, kw, k.h)
    }
}

/// The key under (x, y) in the key area.
fn key_at(k: R, x: f32, y: f32) -> Option<u8> {
    if !k.contains(x, y) {
        return None;
    }
    // Black keys lie on top.
    (0..128u8)
        .filter(|n| is_black(*n))
        .find(|n| key_rect(k, *n).contains(x, y))
        .or_else(|| {
            (0..128u8)
                .filter(|n| !is_black(*n))
                .find(|n| key_rect(k, *n).contains(x, y))
        })
}

fn held_keys(shared: &Shared) -> [bool; 128] {
    let mut on = [false; 128];
    let sc = &shared.scope;
    if sc.len() < scope::END {
        return on;
    }
    for w in 0..8 {
        let bits = sc[scope::KEYS + w].get() as u32;
        for b in 0..16 {
            on[w * 16 + b] = bits >> b & 1 == 1;
        }
    }
    on
}

/// The keyswitch zone's lowest key, if the zone is on.
fn ks_root(v: &[f32]) -> Option<u8> {
    let z = (v[KS_ZONE] as usize).min(KS_ROOTS.len() - 1);
    (z > 0).then(|| KS_ROOTS[z])
}

const KS_GROUPS: [(usize, usize, &str); 5] = [
    (0, 8, "SCENES"),
    // Scene and patch down and up (the hover help names each key).
    (8, 12, "S/P"),
    (12, 18, "MUTE"),
    (18, 24, "SOURCE"),
    (24, 28, "PULSE"),
];

pub fn draw_keymap(c: &mut Canvas, km: &Keymap, shared: &Shared, pal: &Palette) {
    let v = shared.snapshot();
    let on = keys_on();
    key_cap(c, km.toggle, on.then_some(pal.accent), "KEYS", 11.0);
    let base = BASE.load(Ordering::Relaxed) as usize;
    key_cap(c, km.down, None, "-", 13.0);
    key_cap(c, km.up, None, "+", 13.0);
    mono(
        c,
        km.toggle.cx(),
        km.down.y - 4.0,
        9.0,
        Align::Center,
        INK_DIM,
        &format!(
            "{}  V{}",
            NOTE_NAMES[base],
            VELOCITY.load(Ordering::Relaxed)
        ),
    );
    // Lanes: each channel's key range in its colour.
    let k = km.keys;
    let lh = km.lanes.h / CHANNELS as f32;
    c.rrect(km.lanes, 2.0, SLOT, 0.8);
    for ch_i in 0..CHANNELS {
        let lo = v[ch(ch_i, C_KEY_LO)] as u8;
        let hi = v[ch(ch_i, C_KEY_HI)] as u8;
        let (lo, hi) = (lo.min(hi), hi.max(lo));
        let a = key_rect(k, lo);
        let b = key_rect(k, hi);
        let muted = v[ch(ch_i, C_MUTE)] > 0.5;
        let y = km.lanes.y + ch_i as f32 * lh + 0.5;
        c.rrect(
            R::new(a.x, y, (b.right() - a.x).max(2.0), lh - 1.0),
            1.0,
            CH_COLORS[ch_i],
            if muted { 0.25 } else { 0.85 },
        );
    }
    // The keyswitch zone, its groups named in the lanes.
    let ks = ks_root(&v);
    c.rect(k, Rgb(10, 10, 10), 1.0);
    let held = held_keys(shared);
    for n in (0..128u8).filter(|n| !is_black(*n)) {
        let r = key_rect(k, n);
        let in_ks = ks.is_some_and(|s| n >= s && (n as usize) < s as usize + KS_KEYS);
        let base_col = if in_ks {
            Rgb(150, 136, 110)
        } else {
            Rgb(214, 206, 190)
        };
        let col = if held[n as usize] {
            pal.accent
        } else {
            base_col
        };
        c.rect(R::new(r.x + 0.5, r.y, r.w - 1.0, r.h), col, 1.0);
        if n % 12 == 0 && n > 0 {
            mono(
                c,
                r.x + 1.5,
                r.bottom() - 2.0,
                KEYMAP_TEXT,
                Align::Left,
                Rgb(36, 28, 20),
                &format!("C{}", n as i32 / 12 - 1),
            );
        }
    }
    for n in (0..128u8).filter(|n| is_black(*n)) {
        let r = key_rect(k, n);
        let in_ks = ks.is_some_and(|s| n >= s && (n as usize) < s as usize + KS_KEYS);
        let col = if held[n as usize] {
            pal.accent
        } else if in_ks {
            Rgb(60, 50, 38)
        } else {
            Rgb(22, 20, 18)
        };
        c.rect(r, col, 1.0);
    }
    if on {
        for n in 0..128u8 {
            if let Some(l) = letter(n) {
                let r = key_rect(k, n);
                let (y, col) = if is_black(n) {
                    (r.bottom() - 3.0, INK)
                } else {
                    (r.bottom() - 12.0, Rgb(40, 30, 20))
                };
                txt(c, r.cx(), y, KEYMAP_TEXT, Align::Center, col, l);
            }
        }
    }
    // PULSE's eight live keys.
    let pn = v[P_NOTES] as usize;
    if pn > 0 {
        let root = NOTE_ROOT_KEYS[pn.min(NOTE_ROOT_KEYS.len() - 1)];
        let ra = key_rect(k, root);
        let rb = key_rect(k, root + PULSE_VOICES as u8 - 1);
        let g = R::new(ra.x, km.lanes.y, rb.right() - ra.x, km.lanes.h);
        c.rrect(g.grow(-0.5), 2.0, PULSE_COLOR.mix(Rgb::BLACK, 0.55), 0.95);
        lane_label(c, g, INK, "PULSE");
    }
    if let Some(s) = ks {
        for (a, b, name) in KS_GROUPS {
            let ra = key_rect(k, s + a as u8);
            let rb = key_rect(k, s + b as u8 - 1);
            let g = R::new(ra.x, km.lanes.y, rb.right() - ra.x, km.lanes.h);
            c.rrect(g.grow(-0.5), 2.0, Rgb(40, 34, 26), 0.95);
            lane_label(c, g, AMBER, name);
        }
    }
}

/// The key map's lane groups (the keyswitch zone at its lowest place, and
/// PULSE's keys): (name, width).
pub fn lane_groups(km: &Keymap) -> Vec<(&'static str, f32)> {
    let k = km.keys;
    let s = KS_ROOTS[1];
    let mut v: Vec<(&'static str, f32)> = KS_GROUPS
        .iter()
        .map(|(a, b, name)| {
            let ra = key_rect(k, s + *a as u8);
            let rb = key_rect(k, s + *b as u8 - 1);
            (*name, rb.right() - ra.x)
        })
        .collect();
    let root = NOTE_ROOT_KEYS[1];
    let ra = key_rect(k, root);
    let rb = key_rect(k, root + PULSE_VOICES as u8 - 1);
    v.push(("PULSE", rb.right() - ra.x));
    v
}

/// A group's name in the lanes, as large as its width allows (7 to 9
/// px), centred.
fn lane_label(c: &mut Canvas, g: R, col: Rgb, name: &str) {
    let mut size = 9.0;
    while size > 7.0 && c.text_width(Face::Mono, size, name, 0.0) > g.w - 2.0 {
        size -= 0.5;
    }
    mono(
        c,
        g.cx(),
        g.cy() + size * 0.39,
        size,
        Align::Center,
        col,
        name,
    );
}

pub fn keymap_look(shared: &Shared) -> u64 {
    let sc = &shared.scope;
    let mut h = gen();
    if sc.len() >= scope::END {
        for w in 0..8 {
            h = h
                .wrapping_mul(31)
                .wrapping_add(sc[scope::KEYS + w].get() as u64);
        }
    }
    h
}

/// The mouse on the key map: KEYS, octave, the keys (velocity from how
/// low on the key; drag for a glissando).
pub fn keymap_mouse(km: &Keymap, ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let vel_at = |n: u8, y: f32| {
        let r = key_rect(km.keys, n);
        (0.25 + 0.75 * ((y - r.y) / r.h)).clamp(0.05, 1.0)
    };
    let mut cur = MOUSE_NOTE.lock().unwrap_or_else(|e| e.into_inner());
    match ev {
        MouseEvent::Down { .. } => {
            if km.toggle.contains(x, y) {
                drop(cur);
                set_keys(!keys_on(), shared);
                return true;
            }
            if km.down.contains(x, y) || km.up.contains(x, y) {
                let d = if km.down.contains(x, y) { -12 } else { 12 };
                BASE.store(
                    (BASE.load(Ordering::Relaxed) + d).clamp(0, 108),
                    Ordering::Relaxed,
                );
                bump();
                return true;
            }
            if let Some(n) = key_at(km.keys, x, y) {
                if let Some(old) = cur.take() {
                    play(shared, false, old, 0.0);
                }
                play(shared, true, n, vel_at(n, y));
                *cur = Some(n);
                bump();
                return true;
            }
            false
        }
        MouseEvent::Drag => {
            let Some(old) = *cur else {
                return false;
            };
            let n = key_at(km.keys, x, y.clamp(km.keys.y, km.keys.bottom() - 1.0));
            if n != Some(old) {
                play(shared, false, old, 0.0);
                *cur = None;
                if let Some(n) = n {
                    play(shared, true, n, vel_at(n, y));
                    *cur = Some(n);
                }
                bump();
            }
            true
        }
        MouseEvent::Up => {
            if let Some(old) = cur.take() {
                play(shared, false, old, 0.0);
                bump();
                return true;
            }
            false
        }
        _ => false,
    }
}

/// Help text for the key map under the mouse.
pub fn keymap_help(km: &Keymap, x: f32, y: f32, shared: &Shared) -> Option<String> {
    if km.toggle.contains(x, y) {
        return Some("KEYS: the computer keyboard plays notes (F1 shows how)".into());
    }
    if km.down.contains(x, y) || km.up.contains(x, y) {
        return Some("The computer keyboard an octave down or up".into());
    }
    if km.lanes.contains(x, y) || km.keys.contains(x, y) {
        let n = key_at(km.keys, x, y.max(km.keys.y))?;
        let v = shared.snapshot();
        if let Some(s) = ks_root(&v) {
            if n >= s && (n as usize) < s as usize + KS_KEYS {
                return Some(format!(
                    "{}: keyswitch {}",
                    NOTE_NAMES[n as usize],
                    KS_NAMES[(n - s) as usize]
                ));
            }
        }
        // 0.23: PULSE's live keys name their pads.
        let pn = v[P_NOTES] as usize;
        if pn > 0 {
            let root = NOTE_ROOT_KEYS[pn.min(NOTE_ROOT_KEYS.len() - 1)];
            if n >= root && ((n - root) as usize) < PULSE_VOICES {
                let p = (n - root) as usize;
                return Some(format!(
                    "{}: PULSE pad {} {}",
                    NOTE_NAMES[n as usize],
                    p + 1,
                    crate::kit::pad_name(shared, p)
                ));
            }
        }
        let chans: Vec<String> = (0..CHANNELS)
            .filter(|c| {
                let lo = v[ch(*c, C_KEY_LO)] as u8;
                let hi = v[ch(*c, C_KEY_HI)] as u8;
                n >= lo.min(hi) && n <= hi.max(lo)
            })
            .map(|c| format!("{}", c + 1))
            .collect();
        return Some(format!(
            "{}: channels {} (click to play, lower is louder)",
            NOTE_NAMES[n as usize],
            if chans.is_empty() {
                "none".into()
            } else {
                chans.join(" ")
            }
        ));
    }
    None
}

// ------------------------------------------------------------- picker

#[derive(Clone, Debug, PartialEq)]
enum Item {
    Voice(usize, usize),
    File(PathBuf),
}

struct Picker {
    chan: usize,
    hover: Option<Item>,
    files: Vec<PathBuf>,
    top: usize,
}

static PICKER: Mutex<Option<Picker>> = Mutex::new(None);

/// Your samples: the NIRUSAMPLE library and NIRUDAMB's resampled loops.
fn user_samples() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in [
        niruaudio::files::library_dir("samples"),
        niruaudio::files::library_dir("nirudamb").map(|d| d.join("resampled")),
    ]
    .into_iter()
    .flatten()
    {
        out.extend(niruaudio::files::list(&dir, &["wav"]));
    }
    out
}

pub fn open_picker(chan: usize) {
    *PICKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Picker {
        chan,
        hover: None,
        files: user_samples(),
        top: 0,
    });
    bump();
}

pub fn picker_open() -> bool {
    PICKER.lock().map(|p| p.is_some()).unwrap_or(false)
}

pub fn close_picker() {
    *PICKER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    bump();
}

pub(crate) struct PickerLayout {
    pub(crate) panel: R,
    pub(crate) close: R,
    pub(crate) cols: [R; SOURCES.len()],
    pub(crate) files: R,
    pub(crate) footer: R,
}

pub(crate) const ROW_H: f32 = 22.0;
const FILE_COLS: usize = 4;
const FILE_ROWS: usize = 4;

pub(crate) fn picker_layout(r: R) -> PickerLayout {
    let panel = R::new(r.x + 8.0, r.y + 46.0, r.w - 16.0, r.h - 54.0);
    let cw = (panel.w - 24.0) / SOURCES.len() as f32;
    let cols = std::array::from_fn(|i| {
        R::new(
            panel.x + 12.0 + i as f32 * cw,
            panel.y + 44.0,
            cw - 4.0,
            24.0 + 6.0 * ROW_H,
        )
    });
    let files = R::new(
        panel.x + 12.0,
        panel.y + 44.0 + 24.0 + 6.0 * ROW_H + 30.0,
        panel.w - 24.0,
        FILE_ROWS as f32 * ROW_H,
    );
    PickerLayout {
        panel,
        close: R::new(panel.right() - 44.0, panel.y + 8.0, 34.0, 28.0),
        cols,
        files,
        footer: R::new(panel.x + 12.0, panel.bottom() - 26.0, panel.w - 24.0, 20.0),
    }
}

fn picker_item(p: &Picker, l: &PickerLayout, x: f32, y: f32) -> Option<Item> {
    for (s, col) in l.cols.iter().enumerate() {
        if col.contains(x, y) && y >= col.y + 24.0 {
            let v = ((y - col.y - 24.0) / ROW_H) as usize;
            return (v < 6).then_some(Item::Voice(s, v));
        }
    }
    if l.files.contains(x, y) {
        let cw = l.files.w / FILE_COLS as f32;
        let col = ((x - l.files.x) / cw) as usize;
        let row = ((y - l.files.y) / ROW_H) as usize;
        let i = p.top + row * FILE_COLS + col.min(FILE_COLS - 1);
        return p.files.get(i).cloned().map(Item::File);
    }
    None
}

fn file_name(p: &std::path::Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub fn draw_picker(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let guard = PICKER.lock().unwrap_or_else(|e| e.into_inner());
    let Some(p) = guard.as_ref() else {
        return;
    };
    let l = picker_layout(r);
    let v = shared.snapshot();
    let cur_s = (v[ch(p.chan, C_SOURCE)] as usize).min(SOURCES.len() - 1);
    let cur_v = (v[ch(p.chan, C_VOICE)] as usize).min(5);
    let cur_file = shared.string(STR_SAMPLE + p.chan);
    c.rrect(l.panel.grow(3.0), 8.0, Rgb::BLACK, 0.6);
    c.gradient(l.panel, 6.0, Rgb(34, 32, 30), Rgb(18, 17, 16));
    c.rrect_stroke(l.panel, 6.0, CH_COLORS[p.chan], 0.7, 1.5);
    txt(
        c,
        l.panel.x + 14.0,
        l.panel.y + 27.0,
        13.0,
        Align::Left,
        INK,
        &format!("CHANNEL {}: CHOOSE A SOUND", p.chan + 1),
    );
    key_cap(c, l.close, None, "X", 12.0);
    for (s, col) in l.cols.iter().enumerate() {
        txt(
            c,
            col.x + 4.0,
            col.y + 15.0,
            10.0,
            Align::Left,
            if s == cur_s { pal.accent } else { INK_DIM },
            &SOURCES[s].to_uppercase(),
        );
        for (k, name) in VOICE_NAMES[s].iter().enumerate() {
            let row = R::new(col.x, col.y + 24.0 + k as f32 * ROW_H, col.w, ROW_H - 2.0);
            let hot = p.hover == Some(Item::Voice(s, k));
            let on = s == cur_s && k == cur_v && (s != SRC_SAMPLE || cur_file.is_empty());
            if on || hot {
                c.rrect(
                    row,
                    3.0,
                    if on { pal.accent } else { Rgb(70, 64, 56) },
                    if on { 0.85 } else { 0.9 },
                );
            }
            txt(
                c,
                row.x + 5.0,
                row.y + 15.0,
                9.5,
                Align::Left,
                if on { Rgb(20, 16, 12) } else { INK },
                name,
            );
        }
    }
    txt(
        c,
        l.files.x + 4.0,
        l.files.y - 10.0,
        10.0,
        Align::Left,
        INK_DIM,
        if p.files.is_empty() {
            "YOUR SAMPLES: NONE YET (THE SAMPLE LIBRARY OR RESAMPLE ADDS THEM)"
        } else {
            "YOUR SAMPLES (SCROLL FOR MORE)"
        },
    );
    let cw = l.files.w / FILE_COLS as f32;
    for i in 0..FILE_COLS * FILE_ROWS {
        let Some(f) = p.files.get(p.top + i) else {
            break;
        };
        let row = R::new(
            l.files.x + (i % FILE_COLS) as f32 * cw,
            l.files.y + (i / FILE_COLS) as f32 * ROW_H,
            cw - 4.0,
            ROW_H - 2.0,
        );
        let hot = p.hover.as_ref() == Some(&Item::File(f.clone()));
        let on = cur_s == SRC_SAMPLE && cur_file == f.to_string_lossy();
        if on || hot {
            c.rrect(row, 3.0, if on { pal.accent } else { Rgb(70, 64, 56) }, 0.9);
        }
        let mut name = file_name(f);
        if name.chars().count() > 24 {
            name = name.chars().take(23).collect::<String>() + ".";
        }
        txt(
            c,
            row.x + 5.0,
            row.y + 15.0,
            9.5,
            Align::Left,
            if on { Rgb(20, 16, 12) } else { INK },
            &name,
        );
    }
    let foot = match &p.hover {
        Some(Item::Voice(s, k)) => format!("{}: {}", SOURCES[*s], VOICE_NAMES[*s][*k]),
        Some(Item::File(f)) => format!("Sample: {}", f.to_string_lossy()),
        None => {
            "Hover a sound to see it, click to load it. The sound changes without a click.".into()
        }
    };
    mono(
        c,
        l.footer.x,
        l.footer.y + 14.0,
        9.0,
        Align::Left,
        INK_DIM,
        &foot,
    );
}

pub fn picker_look() -> u64 {
    let g = PICKER.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        None => 0,
        Some(p) => {
            let h = match &p.hover {
                None => 1,
                Some(Item::Voice(s, k)) => 2 + (*s as u64) * 8 + *k as u64,
                Some(Item::File(f)) => 1000 + f.to_string_lossy().len() as u64,
            };
            h.wrapping_mul(131) ^ (p.top as u64) << 20 ^ (p.chan as u64) << 40
        }
    }
}

/// The mouse while the picker is open (it takes every event on MIX).
pub fn picker_mouse(ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let mut g = PICKER.lock().unwrap_or_else(|e| e.into_inner());
    let Some(p) = g.as_mut() else {
        return false;
    };
    let l = picker_layout(r);
    match ev {
        MouseEvent::Move => {
            let h = picker_item(p, &l, x, y);
            if h != p.hover {
                p.hover = h;
                bump();
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            let rows = p.files.len().div_ceil(FILE_COLS);
            let max_top = rows.saturating_sub(FILE_ROWS) * FILE_COLS;
            p.top = if dy > 0.0 {
                p.top.saturating_sub(FILE_COLS)
            } else {
                (p.top + FILE_COLS).min(max_top)
            };
            bump();
            true
        }
        MouseEvent::Down { .. } => {
            if l.close.contains(x, y) || !l.panel.contains(x, y) {
                *g = None;
                bump();
                return true;
            }
            let c = p.chan;
            match picker_item(p, &l, x, y) {
                Some(Item::Voice(s, k)) => {
                    if s == SRC_SAMPLE && shared.string(STR_SAMPLE + c).is_empty() {
                        shared.set_status(
                            "PICK ONE OF YOUR SAMPLES BELOW, OR ONE ON THE CHANNEL PAGE",
                        );
                    }
                    shared.edit(ch(c, C_SOURCE), s as f32, Gesture::Single);
                    shared.edit(ch(c, C_VOICE), k as f32, Gesture::Single);
                    *g = None;
                }
                Some(Item::File(f)) => {
                    shared.set_string(STR_SAMPLE + c, &f.to_string_lossy());
                    shared.edit(ch(c, C_SOURCE), SRC_SAMPLE as f32, Gesture::Single);
                    *g = None;
                }
                None => {}
            }
            bump();
            true
        }
        _ => true,
    }
}

// ------------------------------------------------------------- help

/// What the help sheet says (plain lines, "#" starts a heading).
pub(crate) fn help_lines(app: bool) -> Vec<String> {
    let mut l: Vec<String> = vec![
        "#MOUSE AND TOUCHPAD".into(),
        "Faders and knobs: drag up or down, or scroll".into(),
        "Double-click a fader or knob: back to its default".into(),
        "Channel plate: the sound name opens the sound list,".into(),
        "  the number or the arrow opens the channel page".into(),
        "Scenes: click morphs to it; right-click or Shift+click,".into(),
        "  or STORE then a scene, stores the mix there".into(),
        "Keys on the key map: click or drag to play,".into(),
        "  lower on the key is louder".into(),
        "#EVERY PAGE".into(),
        "F1: this sheet (F1, Esc or a click closes it)".into(),
        "Ctrl+Z undo, Ctrl+Shift+Z or Ctrl+Y redo".into(),
        "1 to 8: scene (on MIX, SCENES, LIVE, or KEYS on)".into(),
        "[ or , previous patch, ] or . next patch".into(),
        "#KEYS ON: THE COMPUTER KEYBOARD PLAYS".into(),
        "A S D F G H J K L ; ' : white keys".into(),
        "W E T Y U O P : black keys".into(),
        "Z X: octave down, up    C V: softer, harder".into(),
        "Shift+1 to Shift+6: mute or unmute channel 1 to 6".into(),
        "Shift+7: mute PULSE  Shift+8: run/stop  Shift+9: fill".into(),
        "Space: tap tempo   Esc: panic".into(),
    ];
    if app {
        l.push("F11: full screen".into());
    }
    l.push("KEYS off: the keyboard is the host's again".into());
    l.push("#LIVE PAGE (KEYS OFF)".into());
    l.push("T tap   P panic   F full screen   R ritual".into());
    if app {
        l.push("METER x/y: click for the next time signature".into());
        l.push("RECORD: the mix, or with STEMS on (SETUP) every".into());
        l.push("  channel, PULSE and FX return from the next bar".into());
    }
    l.push("#RITUAL AND KEY (RITUAL PAGE, KEYS OFF)".into());
    l.push("R: ritual on or off (also on LIVE, or its line)".into());
    l.push("A arc, L length, S seed, Y plays, E end".into());
    l.push("- and =: activity down, up (Shift: back a step)".into());
    l.push("K key, O root, M mode, C chord, D drift".into());
    l.push("A hand on a fader, mute or scene comes first".into());
    crate::register::help_lines(&mut l);
    l.push("#LOOPS (A LOOPER PER CHANNEL)".into());
    l.push("Ctrl+1..6: record, play, overdub, play".into());
    l.push("Ctrl+Shift+1..6: clear that loop".into());
    l.push("LOOPS page (KEYS off): 1..6, Shift: clear".into());
    l.push("Right-click a row: learn a pedal for it".into());
    l.push("#DESCENT (DESCENT PAGE, KEYS OFF)".into());
    l.push("- and =: DESCENT down, up".into());
    l.push("A: assign (turn knobs, A again), F: factory".into());
    l.push("1..4: gesture record, play, stop".into());
    l.push("Shift+1..4: clear the gesture".into());
    crate::ambience::help_lines(&mut l);
    l.push("#KEYSWITCHES (ZONE ON THE SCENES PAGE)".into());
    l.push("Zone keys 1 to 8: scene 1 to 8; 9, 10: scene -/+".into());
    l.push("11, 12: patch -/+; 13 to 18: mute ch 1 to 6".into());
    l.push("19 to 24: next source on ch 1 to 6".into());
    l.push("25 to 28: PULSE run, fill, mute, variation".into());
    l.push("#PULSE (THE RHYTHM CHANNEL)".into());
    l.push("PULSE page: click a step, drag to paint, scroll: velocity".into());
    l.push("Tools: STEP, VEL (height in the cell), PROB, RATCHET".into());
    l.push("Each scene names its pattern; it changes on the next bar".into());
    l.push("FILL: the fill pattern on the next bar; VAR: variation".into());
    l.push("PULSE Notes: eight keys play the voices live".into());
    l.push("Output: Main, Main+Own or Own (PULSE's own out)".into());
    crate::kit::help_lines(&mut l);
    l.push("#MIDI".into());
    l.push("CC 1 wheel, CC 64 sustain, CC 120 sound off, CC 123 notes off".into());
    l.push("Program change: patch or scene (SCENES page)".into());
    l.push("MIDI learn: SCENES page, pick a target, move a control".into());
    if app {
        l.push("Several keyboards: the MIDI page (or SETUP)".into());
        l.push("  routes each device to channels 1 to 6, PULSE".into());
        l.push("  and Global, and sets the MIDI channel each takes".into());
    } else {
        l.push("Several keyboards in a host: give each its own".into());
        l.push("  MIDI channel (or map inputs in REAPER), then".into());
        l.push("  pick channels per NIRUDAMB channel on MIDI".into());
    }
    l.push("Pedal triggers: MIDI page, LEARN, press the pedal".into());
    l
}

/// Where each column of the help sheet after the first starts: the lines
/// shared evenly, but a heading never ends a column, it moves to the top
/// of the next.
pub(crate) fn help_starts(lines: &[String], cols: usize) -> Vec<usize> {
    // Fill the columns in turn, `per` lines each, never leaving a heading
    // at the bottom of one (it moves to the next); when that pushes the
    // last column over, every column takes one line more.
    let len = lines.len();
    let mut per = len.div_ceil(cols.max(1)).max(1);
    loop {
        let mut starts = Vec::with_capacity(cols.saturating_sub(1));
        let mut s = 0;
        for _ in 1..cols {
            let mut b = (s + per).min(len);
            while b > s + 1 && b < len && lines[b - 1].starts_with('#') {
                b -= 1;
            }
            starts.push(b);
            s = b;
        }
        if len - s <= per || per >= len {
            return starts;
        }
        per += 1;
    }
}

/// The room for a column of the F1 sheet (under its title).
pub(crate) const HELP_ROOM: f32 = crate::BODY.h - 56.0 - 8.0;

/// How much the F1 sheet tightens its line spacing (1: not at all) so
/// the tallest column fits.
pub(crate) fn help_scale(lines: &[String], starts: &[usize]) -> f32 {
    let mut from = 0;
    let mut tallest = 0.0f32;
    for &b in starts.iter().chain(std::iter::once(&lines.len())) {
        tallest = tallest.max(help_column_h(&lines[from..b]));
        from = b;
    }
    (HELP_ROOM / tallest.max(1.0)).min(1.0)
}

/// The height (logical pixels) a column of the F1 sheet takes at full
/// spacing.
pub(crate) fn help_column_h(lines: &[String]) -> f32 {
    lines
        .iter()
        .map(|l| if l.starts_with('#') { 24.0 } else { 16.0 })
        .sum()
}

pub fn draw_help(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let _ = shared;
    c.gradient(r, 0.0, Rgb(22, 21, 20), Rgb(10, 10, 11));
    txt(
        c,
        r.x + 28.0,
        r.y + 30.0,
        16.0,
        Align::Left,
        pal.accent,
        "NIRUDAMB HELP",
    );
    mono(
        c,
        r.right() - 28.0,
        r.y + 28.0,
        9.0,
        Align::Right,
        INK_DIM,
        "F1, ESC OR A CLICK CLOSES",
    );
    let lines = help_lines(crate::STANDALONE.load(Ordering::Acquire));
    let cols = 3;
    let col_w = (r.w - 56.0) / cols as f32;
    let starts = help_starts(&lines, cols);
    // The sheet tightens its lines when a column would run off the page.
    let k = help_scale(&lines, &starts);
    let mut col = 0;
    let mut y = r.y + 56.0;
    for (i, line) in lines.iter().enumerate() {
        if starts.contains(&i) && i > 0 {
            col += 1;
            y = r.y + 56.0;
        }
        let x = r.x + 28.0 + col as f32 * col_w;
        if let Some(h) = line.strip_prefix('#') {
            y += 6.0 * k;
            txt(c, x, y + 10.0 * k, 10.5 * k.max(0.9), Align::Left, AMBER, h);
            y += 18.0 * k;
        } else {
            txt(
                c,
                x,
                y + 10.0 * k,
                10.0 * k.max(0.9),
                Align::Left,
                INK,
                line,
            );
            y += 16.0 * k;
        }
    }
}

pub fn help_mouse(ev: MouseEvent) -> bool {
    if matches!(ev, MouseEvent::Down { .. }) {
        set_help(false);
        return true;
    }
    false
}

// ------------------------------------------------------------- INPUT page

pub fn draw_in_info(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    let lvl = sc[scope::IN_LEVEL].get();
    let gate = sc[scope::IN_GATE_OPEN].get();
    let db = 20.0 * lvl.max(1e-6).log10();
    let bar = R::new(r.x + 8.0, r.y + 22.0, r.w - 16.0, 14.0);
    c.rrect(bar, 3.0, SLOT, 1.0);
    let n = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    c.rrect(
        R::new(bar.x, bar.y, bar.w * n, bar.h),
        3.0,
        if db > -3.0 { RED } else { GREEN },
        1.0,
    );
    mono(
        c,
        r.x + 8.0,
        r.y + 14.0,
        8.5,
        Align::Left,
        INK_DIM,
        &format!("INPUT {:.0} DB", db.max(-60.0)),
    );
    editor::lamp(c, r.right() - 60.0, r.y + 10.0, 3.5, pal, gate > 0.5);
    mono(
        c,
        r.right() - 52.0,
        r.y + 14.0,
        8.0,
        Align::Left,
        INK_DIM,
        "GATE",
    );
    let v = shared.snapshot();
    let using: Vec<String> = (0..CHANNELS)
        .filter(|c| v[ch(*c, C_SOURCE)] as usize == SRC_INPUT)
        .map(|c| format!("{}", c + 1))
        .collect();
    let line = if using.is_empty() {
        "No channel plays the input: pick Input as a channel's sound".to_string()
    } else {
        format!("Playing the input: channel {}", using.join(", "))
    };
    txt(c, r.x + 8.0, r.y + 56.0, 10.0, Align::Left, INK, &line);
    let tip = if crate::STANDALONE.load(Ordering::Acquire) {
        "The input device is chosen on SETUP"
    } else {
        "The track's audio, with no added latency"
    };
    txt(c, r.x + 8.0, r.y + 74.0, 9.5, Align::Left, INK_DIM, tip);
}

pub fn in_info_look(shared: &Shared) -> u64 {
    let sc = &shared.scope;
    let db = 20.0 * sc[scope::IN_LEVEL].get().max(1e-6).log10();
    let mut h = (db.max(-60.0) * 0.5) as i64 as u64;
    h = h.wrapping_mul(31) ^ (sc[scope::IN_GATE_OPEN].get() > 0.5) as u64;
    h.wrapping_mul(31) ^ shared.generation()
}

pub(crate) fn rs_button(r: R) -> R {
    R::new(r.x + 8.0, r.y + 8.0, 120.0, r.h - 16.0)
}

pub fn draw_rs_info(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    let st = sc[scope::RS_STATE].get();
    let prog = sc[scope::RS_PROGRESS].get();
    let b = rs_button(r);
    let (label, lit, line) = if st == live::RS_IDLE {
        (
            "RECORD",
            None,
            "Records the bars asked for from the next bar, then plays them as a loop",
        )
    } else if st == live::RS_RECORDING {
        ("CANCEL", Some(RED), "Recording")
    } else if st == live::RS_SAVING {
        ("CANCEL", Some(AMBER), "Making the loop")
    } else {
        ("CANCEL", Some(pal.accent), "Waiting for the next bar")
    };
    key_cap(c, b, lit, label, 12.0);
    txt(
        c,
        b.right() + 12.0,
        r.y + 20.0,
        10.0,
        Align::Left,
        INK,
        line,
    );
    let bar = R::new(
        b.right() + 12.0,
        r.y + 30.0,
        r.right() - b.right() - 20.0,
        8.0,
    );
    c.rrect(bar, 2.0, SLOT, 1.0);
    if st == live::RS_RECORDING {
        c.rrect(
            R::new(bar.x, bar.y, bar.w * prog.clamp(0.0, 1.0), bar.h),
            2.0,
            RED,
            1.0,
        );
    }
}

pub fn rs_info_look(shared: &Shared) -> u64 {
    let sc = &shared.scope;
    (sc[scope::RS_STATE].get() as u64) << 32 | (sc[scope::RS_PROGRESS].get() * 200.0) as u64
}

pub fn rs_mouse(ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    if !matches!(ev, MouseEvent::Down { .. }) || !rs_button(r).contains(x, y) {
        return false;
    }
    let s = &shared.scope[scope::RS_STATE];
    if s.get() == live::RS_IDLE {
        s.set(live::RS_ASK);
    } else {
        s.set(live::RS_CANCEL);
    }
    shared.wake();
    true
}

// ------------------------------------------------------------- MIDI page

/// The routing grid and the triggers.
pub struct RoutingLayout {
    /// Cells: [row][column], row 0 Omni then MIDI channels 1..16,
    /// columns channels 1..6 and Global.
    pub grid: R,
    pub cell_w: f32,
    pub cell_h: f32,
    pub reset: [R; ROUTE_TARGETS],
    pub trig: [TrigRow; TRIG_COUNT],
    /// The app's one routing view (empty in the plugin): the devices'
    /// table (as on SETUP) and, under its columns, the MIDI channel each
    /// target listens to.
    pub table: R,
    pub filter: [R; ROUTE_TARGETS],
}

pub struct TrigRow {
    pub learn: R,
    pub key_dn: R,
    pub key_up: R,
    pub vel_dn: R,
    pub vel_up: R,
    pub latch: R,
    pub clear: R,
    pub text: (f32, f32),
}

/// The MIDI page's layout: the plugin's per-MIDI-channel grid, or in the
/// app the devices' table with the channel filter under it (one view of
/// the routing instead of two).
pub fn routing_layout(r: R) -> RoutingLayout {
    routing_layout_for(r, crate::STANDALONE.load(Ordering::Acquire))
}

pub fn routing_layout_for(r: R, app: bool) -> RoutingLayout {
    let cell_w = 46.0;
    let cell_h = 19.0;
    let none = R::new(r.x, r.y, 0.0, 0.0);
    let grid = if app {
        none
    } else {
        R::new(
            r.x + 70.0,
            r.y + 52.0,
            cell_w * ROUTE_TARGETS as f32,
            cell_h * 17.0,
        )
    };
    let reset = std::array::from_fn(|t| {
        if app {
            return none;
        }
        R::new(
            grid.x + t as f32 * cell_w + 3.0,
            grid.bottom() + 6.0,
            cell_w - 6.0,
            22.0,
        )
    });
    let table = if app {
        R::new(r.x + 12.0, r.y + 40.0, 432.0, crate::ui::TABLE_H)
    } else {
        none
    };
    let filter = std::array::from_fn(|t| {
        if !app {
            return none;
        }
        let col = crate::ui::table_cell(table, 0, t);
        R::new(col.x + 1.0, table.bottom() + 10.0, col.w - 2.0, 26.0)
    });
    // The triggers start at the same place in both.
    let tx = r.x + 478.0;
    let tw = r.right() - 12.0 - tx;
    let trig = std::array::from_fn(|c| {
        let y = r.y + 66.0 + c as f32 * 46.0;
        TrigRow {
            learn: R::new(tx + 40.0, y, 70.0, 26.0),
            key_dn: R::new(tx + 118.0, y, 26.0, 26.0),
            key_up: R::new(tx + 148.0, y, 26.0, 26.0),
            vel_dn: R::new(tx + 186.0, y, 26.0, 26.0),
            vel_up: R::new(tx + 216.0, y, 26.0, 26.0),
            latch: R::new(tx + 254.0, y, 62.0, 26.0),
            clear: R::new((tx + tw - 30.0).max(tx + 324.0), y, 30.0, 26.0),
            text: (tx + 40.0, y + 38.0),
        }
    });
    RoutingLayout {
        grid,
        cell_w,
        cell_h,
        reset,
        trig,
        table,
        filter,
    }
}

/// What target `t` listens to, short: AUTO (the MIDI Ch knob), OMNI, a
/// channel, or the lowest of several with a "+".
pub(crate) fn filter_text(shared: &Shared, t: usize) -> String {
    let w = shared.data_get(ROUTE_BASE + t);
    if w == 0 {
        return "AUTO".into();
    }
    if w & ROUTE_ANY != 0 {
        return "OMNI".into();
    }
    let chans = w & 0xffff;
    match chans.count_ones() {
        0 => "NONE".into(),
        1 => format!("{}", chans.trailing_zeros() + 1),
        _ => format!("{}+", chans.trailing_zeros() + 1),
    }
}

/// Step target `t`'s channel filter: AUTO, OMNI, 1 .. 16 and around
/// (several channels from the plugin's grid step from their lowest).
pub(crate) fn filter_step(shared: &Shared, t: usize, dir: i32) {
    let w = shared.data_get(ROUTE_BASE + t);
    let at = if w == 0 {
        0
    } else if w & ROUTE_ANY != 0 {
        1
    } else if w & 0xffff != 0 {
        2 + (w & 0xffff).trailing_zeros() as i32
    } else {
        0
    };
    let next = (at + dir).rem_euclid(18);
    let word = match next {
        0 => 0,
        1 => ROUTE_SET | ROUTE_ANY,
        n => ROUTE_SET | 1 << (n - 2),
    };
    shared.data_set(ROUTE_BASE + t, word);
}

/// The app's MIDI page: the devices' table, the channel filter, the help.
fn draw_app_routing(c: &mut Canvas, l: &RoutingLayout, shared: &Shared, pal: &Palette) {
    let st = crate::ui::APP.get().map(|a| a.state()).unwrap_or_default();
    crate::ui::draw_route_table(c, l.table, &st, pal);
    let f0 = l.filter[0];
    txt(
        c,
        l.table.x + 8.0,
        f0.y + 11.0,
        9.5,
        Align::Left,
        INK,
        "LISTENS TO",
    );
    mono(
        c,
        l.table.x + 8.0,
        f0.y + 22.0,
        7.5,
        Align::Left,
        INK_DIM,
        "MIDI CHANNEL",
    );
    for t in 0..ROUTE_TARGETS {
        let auto = shared.data_get(ROUTE_BASE + t) == 0;
        key_cap(
            c,
            l.filter[t],
            (!auto).then_some(target_color(t)),
            &filter_text(shared, t),
            if t < CHANNELS { 8.5 } else { 9.0 },
        );
    }
    let ch = MIDI_CHANNELS
        .get(shared.get(MIDI_CH) as usize)
        .copied()
        .unwrap_or("Omni");
    let y = f0.bottom() + 20.0;
    for (i, line) in [
        "Boxes: what each device plays (the same table as on SETUP).".to_string(),
        format!("LISTENS TO: the MIDI channel each takes. AUTO: the MIDI Ch knob ({ch})."),
        "Click steps on; right click or scroll steps back.".to_string(),
    ]
    .iter()
    .enumerate()
    {
        mono(
            c,
            l.table.x,
            y + i as f32 * 14.0,
            8.5,
            Align::Left,
            INK_DIM,
            line,
        );
    }
}

/// Routing word bit: set in every custom word (so "nothing" is not 0,
/// which means "as before").
pub const ROUTE_SET: u32 = 1 << 17;

/// Whether target `t` listens to row `row` (0 Omni, 1..16 the channels).
fn route_on(shared: &Shared, t: usize, row: usize) -> bool {
    let w = shared.data_get(ROUTE_BASE + t);
    if w == 0 {
        let want = shared.get(MIDI_CH) as usize;
        return if row == 0 { want == 0 } else { want == row };
    }
    if row == 0 {
        w & ROUTE_ANY != 0
    } else {
        w & (1 << (row - 1)) != 0
    }
}

fn route_toggle(shared: &Shared, t: usize, row: usize) {
    let mut w = shared.data_get(ROUTE_BASE + t);
    if w == 0 {
        let want = shared.get(MIDI_CH) as usize;
        w = ROUTE_SET
            | if want == 0 {
                ROUTE_ANY
            } else {
                1 << (want - 1)
            };
    }
    w ^= if row == 0 { ROUTE_ANY } else { 1 << (row - 1) };
    shared.data_edit(ROUTE_BASE + t, w | ROUTE_SET);
}

fn trig_text(w0: u32, w1: u32) -> String {
    if w0 >> 31 == 0 {
        return "No trigger".into();
    }
    let kind = (w0 >> 28) & 7;
    let num = (w0 >> 16) & 0x7f;
    let chn = (w0 >> 8) & 0x1f;
    let what = match kind {
        TRIG_CC => format!("CC {num}"),
        TRIG_NOTE => format!("Note {}", NOTE_NAMES[num as usize]),
        TRIG_PROGRAM => format!("Program {}", num + 1),
        _ => "?".into(),
    };
    let on = if chn == 0 {
        "any channel".to_string()
    } else {
        format!("MIDI ch {chn}")
    };
    format!(
        "{what} on {on}: plays {} at {}{}",
        NOTE_NAMES[(w1 & 0x7f) as usize],
        (w1 >> 8) & 0x7f,
        if w1 >> 16 & 1 == 1 {
            ", press again stops"
        } else {
            " while held"
        }
    )
}

pub fn draw_routing(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let l = routing_layout(r);
    if crate::STANDALONE.load(Ordering::Acquire) {
        draw_app_routing(c, &l, shared, pal);
    } else {
        draw_channel_grid(c, r, &l, shared);
    }
    draw_triggers(c, r, &l, shared, pal);
}

/// The plugin's grid: which MIDI channels each target listens to.
fn draw_channel_grid(c: &mut Canvas, r: R, l: &RoutingLayout, shared: &Shared) {
    txt(
        c,
        r.x + 12.0,
        r.y + 20.0,
        12.0,
        Align::Left,
        INK,
        "MIDI CHANNELS PER NIRUDAMB CHANNEL",
    );
    txt(
        c,
        r.x + 12.0,
        r.y + 36.0,
        9.0,
        Align::Left,
        INK_DIM,
        "One keyboard per MIDI channel (or REAPER's input mapping), then tick here",
    );
    let g = l.grid;
    for t in 0..ROUTE_TARGETS {
        let x = g.x + t as f32 * l.cell_w;
        let (label, col) = if t < CHANNELS {
            (format!("CH {}", t + 1), CH_COLORS[t])
        } else if t == ROUTE_PULSE {
            ("PULSE".to_string(), PULSE_COLOR)
        } else {
            ("GLOBAL".to_string(), AMBER)
        };
        mono(
            c,
            x + l.cell_w * 0.5,
            g.y - 6.0,
            8.0,
            Align::Center,
            col,
            &label,
        );
    }
    for row in 0..17 {
        let y = g.y + row as f32 * l.cell_h;
        let name = if row == 0 {
            "OMNI".to_string()
        } else {
            format!("MIDI {row}")
        };
        mono(c, g.x - 8.0, y + 13.0, 8.0, Align::Right, INK_DIM, &name);
        for t in 0..ROUTE_TARGETS {
            let cell = R::new(
                g.x + t as f32 * l.cell_w + 3.0,
                y + 2.0,
                l.cell_w - 6.0,
                l.cell_h - 4.0,
            );
            let on = route_on(shared, t, row);
            let col = target_color(t);
            c.rrect(
                cell,
                2.5,
                if on { col } else { Rgb(40, 38, 36) },
                if on { 0.9 } else { 1.0 },
            );
        }
    }
    for t in 0..ROUTE_TARGETS {
        let custom = shared.data_get(ROUTE_BASE + t) != 0;
        key_cap(
            c,
            l.reset[t],
            (!custom).then_some(Rgb(90, 84, 76)),
            "AUTO",
            8.0,
        );
    }
    mono(
        c,
        g.x,
        l.reset[0].bottom() + 16.0,
        8.0,
        Align::Left,
        INK_DIM,
        "AUTO: the MIDI Ch knob on SCENES decides",
    );
}

/// The triggers (a pedal plays a channel or runs PULSE).
fn draw_triggers(c: &mut Canvas, r: R, l: &RoutingLayout, shared: &Shared, pal: &Palette) {
    let tx = l.trig[0].learn.x - 40.0;
    txt(
        c,
        tx,
        r.y + 56.0,
        11.0,
        Align::Left,
        INK,
        "TRIGGERS (A PEDAL PLAYS A CHANNEL OR RUNS PULSE)",
    );
    let learning = shared.scope[scope::LEARN_TRIG].get() as usize;
    let on = shared.scope[scope::TRIG_ON].get() as u32;
    for (i, tr) in l.trig.iter().enumerate() {
        let w0 = shared.data_get(TRIG_BASE + i * TRIG_WORDS);
        let w1 = shared.data_get(TRIG_BASE + i * TRIG_WORDS + 1);
        let waiting = learning == i + 1;
        key_cap(
            c,
            tr.learn,
            waiting.then_some(RED),
            if waiting { "PRESS..." } else { "LEARN" },
            9.0,
        );
        key_cap(c, tr.clear, None, "X", 10.0);
        if i >= CHANNELS {
            // PULSE: run/stop and fill (no key, velocity or latch).
            let name = if i == TRIG_PULSE_RUN { "RUN" } else { "FILL" };
            txt(
                c,
                tx,
                tr.learn.y + 11.0,
                9.0,
                Align::Left,
                PULSE_COLOR,
                "PULSE",
            );
            txt(
                c,
                tx,
                tr.learn.y + 23.0,
                9.0,
                Align::Left,
                PULSE_COLOR,
                name,
            );
            let what = if w0 >> 31 == 0 {
                "No trigger".to_string()
            } else {
                let t = trig_text(w0, w1);
                let head = t.split(':').next().unwrap_or("").to_string();
                if i == TRIG_PULSE_RUN {
                    format!("{head}: starts or stops PULSE")
                } else {
                    format!("{head}: PULSE plays its fill on the next bar")
                }
            };
            mono(
                c,
                tr.key_dn.x,
                tr.learn.cy() + 3.0,
                8.5,
                Align::Left,
                if w0 >> 31 == 1 { INK } else { INK_DIM },
                &what,
            );
            continue;
        }
        txt(
            c,
            tx,
            tr.learn.y + 18.0,
            11.0,
            Align::Left,
            CH_COLORS[i],
            &format!("CH {}", i + 1),
        );
        editor::lamp(c, tx + 30.0, tr.learn.cy(), 3.0, pal, on >> i & 1 == 1);
        key_cap(c, tr.key_dn, None, "-", 11.0);
        key_cap(c, tr.key_up, None, "+", 11.0);
        key_cap(c, tr.vel_dn, None, "-", 11.0);
        key_cap(c, tr.vel_up, None, "+", 11.0);
        mono(
            c,
            tr.key_dn.right() + 2.0,
            tr.key_dn.y - 3.0,
            7.0,
            Align::Center,
            INK_DIM,
            "KEY",
        );
        mono(
            c,
            tr.vel_dn.right() + 2.0,
            tr.vel_dn.y - 3.0,
            7.0,
            Align::Center,
            INK_DIM,
            "VEL",
        );
        key_cap(
            c,
            tr.latch,
            (w1 >> 16 & 1 == 1).then_some(pal.accent),
            "LATCH",
            9.0,
        );
        mono(
            c,
            tr.text.0,
            tr.text.1,
            8.5,
            Align::Left,
            if w0 >> 31 == 1 { INK } else { INK_DIM },
            &trig_text(w0, w1),
        );
    }
}

pub fn routing_look(shared: &Shared) -> u64 {
    let mut h = shared.generation();
    for i in 0..ROUTE_TARGETS + TRIG_COUNT * TRIG_WORDS {
        h = h
            .wrapping_mul(31)
            .wrapping_add(shared.data_get(ROUTE_BASE + i) as u64);
    }
    h = h.wrapping_mul(31) ^ shared.scope[scope::LEARN_TRIG].get() as u64;
    h = h.wrapping_mul(31) ^ shared.scope[scope::TRIG_ON].get() as u64;
    if crate::STANDALONE.load(Ordering::Acquire) {
        // The app's devices (their routing, activity, comings and goings).
        let mut parts = Vec::new();
        crate::ui::setup_look(&mut parts, shared);
        for p in parts {
            h = h.wrapping_mul(31).wrapping_add(p);
        }
    }
    h
}

pub fn routing_mouse(ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let MouseEvent::Down { button, .. } = ev else {
        return false;
    };
    let l = routing_layout(r);
    if crate::STANDALONE.load(Ordering::Acquire) {
        let st = crate::ui::APP.get().map(|a| a.state()).unwrap_or_default();
        if crate::ui::route_table_click(l.table, &st, x, y) {
            bump();
            return true;
        }
        for t in 0..ROUTE_TARGETS {
            if l.filter[t].contains(x, y) {
                filter_step(shared, t, if button == 3 { -1 } else { 1 });
                bump();
                return true;
            }
        }
    }
    let g = l.grid;
    if g.contains(x, y) {
        let t = ((x - g.x) / l.cell_w) as usize;
        let row = ((y - g.y) / l.cell_h) as usize;
        route_toggle(shared, t.min(ROUTE_TARGETS - 1), row.min(16));
        bump();
        return true;
    }
    for t in 0..ROUTE_TARGETS {
        if l.reset[t].contains(x, y) {
            shared.data_edit(ROUTE_BASE + t, 0);
            bump();
            return true;
        }
    }
    for (i, tr) in l.trig.iter().enumerate() {
        let w0i = TRIG_BASE + i * TRIG_WORDS;
        let w1 = shared.data_get(w0i + 1);
        let w1 = if w1 == 0 { 100 << 8 | 60 } else { w1 };
        let set1 = |v: u32| {
            shared.data_edit(w0i + 1, v);
        };
        let pulse_row = i >= CHANNELS;
        if pulse_row
            && (tr.key_dn.contains(x, y)
                || tr.key_up.contains(x, y)
                || tr.vel_dn.contains(x, y)
                || tr.vel_up.contains(x, y)
                || tr.latch.contains(x, y))
        {
            continue;
        }
        if tr.learn.contains(x, y) {
            let s = &shared.scope[scope::LEARN_TRIG];
            s.set(if s.get() as usize == i + 1 {
                0.0
            } else {
                (i + 1) as f32
            });
        } else if tr.key_dn.contains(x, y) || tr.key_up.contains(x, y) {
            let k = (w1 & 0x7f) as i32 + if tr.key_up.contains(x, y) { 1 } else { -1 };
            set1(w1 & !0x7f | k.clamp(0, 127) as u32);
        } else if tr.vel_dn.contains(x, y) || tr.vel_up.contains(x, y) {
            let v = ((w1 >> 8) & 0x7f) as i32 + if tr.vel_up.contains(x, y) { 10 } else { -10 };
            set1(w1 & !(0x7f << 8) | (v.clamp(1, 127) as u32) << 8);
        } else if tr.latch.contains(x, y) {
            set1(w1 ^ 1 << 16);
        } else if tr.clear.contains(x, y) {
            shared.data_edit(w0i, 0);
            shared.data_edit(w0i + 1, 0);
        } else {
            continue;
        }
        bump();
        return true;
    }
    false
}

/// Scroll on a trigger's key or velocity buttons steps them.
pub fn routing_wheel(dy: f32, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let l = routing_layout(r);
    for t in 0..ROUTE_TARGETS {
        if l.filter[t].contains(x, y) {
            filter_step(shared, t, if dy > 0.0 { -1 } else { 1 });
            bump();
            return true;
        }
    }
    for (i, tr) in l.trig.iter().enumerate().take(CHANNELS) {
        let key = tr.key_dn.contains(x, y) || tr.key_up.contains(x, y);
        let vel = tr.vel_dn.contains(x, y) || tr.vel_up.contains(x, y);
        if !key && !vel {
            continue;
        }
        let at = TRIG_BASE + i * TRIG_WORDS + 1;
        let w1 = shared.data_get(at);
        let w1 = if w1 == 0 { 100 << 8 | 60 } else { w1 };
        let d = if dy > 0.0 { 1 } else { -1 };
        let v = if key {
            w1 & !0x7f | ((w1 & 0x7f) as i32 + d).clamp(0, 127) as u32
        } else {
            w1 & !(0x7f << 8) | ((((w1 >> 8) & 0x7f) as i32 + 5 * d).clamp(1, 127) as u32) << 8
        };
        shared.data_edit(at, v);
        bump();
        return true;
    }
    false
}

pub fn routing_help(x: f32, y: f32, r: R) -> Option<String> {
    let l = routing_layout(r);
    if l.table.contains(x, y) {
        return Some(crate::ui::route_table_help(l.table, x).into());
    }
    if l.filter.iter().any(|b| b.contains(x, y)) {
        return Some(
            "The MIDI channel it listens to: AUTO (the MIDI Ch knob), OMNI, 1 to 16".into(),
        );
    }
    if l.grid.contains(x, y) {
        return Some(
            "Click: this channel (or PULSE's live notes) listens to this MIDI channel or not"
                .into(),
        );
    }
    if l.reset.iter().any(|b| b.contains(x, y)) {
        return Some("Back to the MIDI Ch knob (all channels alike)".into());
    }
    for (i, tr) in l.trig.iter().enumerate() {
        if i >= CHANNELS && tr.learn.contains(x, y) {
            return Some("Learn: press the pedal that runs PULSE or plays its fill".into());
        }
        if i >= CHANNELS && !tr.clear.contains(x, y) {
            continue;
        }
        if tr.learn.contains(x, y) {
            return Some("Learn: press the pedal (a CC, a note or a program change)".into());
        }
        if tr.key_dn.contains(x, y) || tr.key_up.contains(x, y) {
            return Some("The key the trigger plays (scroll steps)".into());
        }
        if tr.vel_dn.contains(x, y) || tr.vel_up.contains(x, y) {
            return Some("The trigger's velocity".into());
        }
        if tr.latch.contains(x, y) {
            return Some("Latch: a press starts, the next press stops".into());
        }
        if tr.clear.contains(x, y) {
            return Some("Remove the trigger".into());
        }
    }
    None
}

/// A learnt trigger for tests: CC `num` on any channel.
pub fn trigger_for_cc(num: u8) -> u32 {
    trigger_word(TRIG_CC, num, None, 64)
}

/// The sound picker's grid through the real editor (`gui::probe`, the
/// path a host window takes) at scale 1.0 and 1.5: hovering the centre of
/// each source's rows finds that row, and a click loads it.
#[cfg(test)]
mod click_tests {
    use super::*;
    use niruaudio::gui::editor::ALL_PAGES;
    use niruaudio::gui::probe::Probe;

    #[test]
    fn every_picker_row_answers_where_it_is_drawn() {
        for s in [1.0f32, 1.5] {
            let mut p = Probe::new::<crate::NiruDamb>(s);
            let (_, rect, page) = p
                .displays()
                .into_iter()
                .find(|d| d.0 == crate::ui::MIX)
                .unwrap();
            if page != ALL_PAGES {
                p.page(page as usize);
            }
            open_picker(0);
            let l = picker_layout(rect);
            for (src, col) in l.cols.iter().enumerate() {
                for v in 0..6 {
                    let (x, y) = (col.cx(), col.y + 24.0 + (v as f32 + 0.5) * ROW_H);
                    p.move_to(x, y);
                    let hover = PICKER
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|k| k.hover.clone());
                    assert_eq!(hover, Some(Item::Voice(src, v)), "scale {s}");
                }
            }
            // The close button.
            p.click(1, l.close.cx(), l.close.cy());
            assert!(!picker_open(), "scale {s}");
        }
    }
}

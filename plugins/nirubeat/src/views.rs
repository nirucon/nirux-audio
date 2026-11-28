//! The mixer and the song view, shown in the grid's area (VIEW buttons).
//!
//! Both views are lists of items with fixed rects in editor coordinates.
//! Every display of the grid's area draws the whole current content of
//! the active view inside its rect (clipped), so where displays overlap
//! it does not matter which one drew last. The tiles (the column, the
//! lamps and the twelve rows) cover the area; each item that changes
//! (a meter, a fader, a knob, a button, a slot) also has a small overlay
//! display of its own (`overlays`) whose look is that item's state, and
//! the tiles' looks leave those items out. So a moving meter redraws only
//! its own few pixels.
//!
//! The mixer: thirteen strips side by side (the twelve voices and MAIN),
//! the voices with OUT, Pan, Room send, a level fader with a live meter,
//! Mute and Solo; MAIN with the room return, the room decay and the main
//! output level. The song view: SONG MODE, the chain of up to 32 patterns
//! and the MIDI export. The PATTERNS view (0.7): the pattern library
//! (`library`): the kits' patterns, the genre packs and the user's own
//! files, loaded one pattern or a whole set at a time, and SAVE.
use crate::display::{self, button, engraved, knob, COLUMN_R, GRID_R};
use crate::library::{self, Save, Source};
use crate::midi::{self, What};
use crate::params::*;
use crate::seq;
use crate::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

pub const GRID_VIEW: usize = 0;
pub const MIXER_VIEW: usize = 1;
pub const SONG_VIEW: usize = 2;
pub const PATTERNS_VIEW: usize = 3;
pub const VIEWS: usize = 4;
const VIEW_NAMES: [&str; VIEWS] = ["GRID", "MIXER", "SONG", "PATTERNS"];
/// The widths of the VIEW buttons (they share the column's width).
const VIEW_W: [f32; VIEWS] = [37.0, 43.0, 38.0, 58.0];

pub fn view(shared: &Shared) -> usize {
    (shared.scope[SC_VIEW].get().max(0.0) as usize).min(PATTERNS_VIEW)
}

pub fn set_view(shared: &Shared, v: usize) {
    let v = v.min(PATTERNS_VIEW);
    if v == PATTERNS_VIEW && view(shared) != v {
        // The user's files may have changed outside.
        library::rescan();
    }
    shared.scope[SC_VIEW].set(v as f32);
}

/// 0: no solo anywhere, 1: this voice is soloed, 2: silent by another solo.
pub fn solo_state(shared: &Shared, v: usize) -> u8 {
    if shared.get(solo_param(v)) >= 0.5 {
        1
    } else if (0..VOICES).any(|u| shared.get(solo_param(u)) >= 0.5) {
        2
    } else {
        0
    }
}

// ---------------------------------------------------------------- items

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// A strip's inset.
    Panel(R),
    /// A strip's name and the key it plays (strip 12 is MAIN).
    Name(R, usize),
    Out(R, usize),
    Knob {
        x: f32,
        y: f32,
        param: usize,
        label: &'static str,
    },
    Fader(R, usize),
    /// A meter: its scope slot.
    Meter(R, usize),
    Level(R, usize),
    Mute(R, usize),
    Solo(R, usize),
    /// Song view.
    SongMode(R),
    LenMinus(R),
    LenPlus(R),
    LenShow(R),
    Clear(R),
    Slot(R, usize),
    Export(R, u8),
    OpenFolder(R),
    SongInfo(R),
    LastPath(R),
    Caption(R, &'static str),
    Text(R, &'static str),
    /// PATTERNS view: a source (kits, packs, the user's).
    LibSource(R, usize),
    /// SAVE PATTERN x (0) or SAVE ALL PATTERNS (1).
    LibSave(R, u8),
    LibFolder(R),
    /// What the list shows.
    LibTitle(R),
    LibPrev(R),
    LibNext(R),
    /// "1 / 3".
    LibPage(R),
    /// Row `i` of the list's page: a set's name, its letters, LOAD ALL.
    LibRow(R, usize),
}

const MIX_KNOB: f32 = 28.0;
const FADER_CAP: f32 = 10.0;

/// Strip `i` (0-12): two in the column's area, eleven in the rows'.
pub fn strip_rect(i: usize) -> R {
    if i < 2 {
        let w = COLUMN_R.w / 2.0;
        R::new(COLUMN_R.x + i as f32 * w, COLUMN_R.y, w, COLUMN_R.h)
    } else {
        let w = GRID_R.w / 11.0;
        R::new(GRID_R.x + (i - 2) as f32 * w, GRID_R.y, w, GRID_R.h)
    }
}

/// The fader's rect in strip `i`.
pub fn fader_rect(i: usize) -> R {
    let s = strip_rect(i);
    R::new(s.cx() - 26.0, s.y + 174.0, 28.0, 76.0)
}

fn knob_bounds(x: f32, y: f32) -> R {
    let r = MIX_KNOB * 0.5;
    R::new(x - 34.0, y - r - 17.0, 68.0, 2.0 * r + 33.0)
}

pub fn bounds(it: &Item) -> R {
    match *it {
        Item::Knob { x, y, .. } => knob_bounds(x, y),
        Item::Meter(r, _) => r,
        Item::Panel(r)
        | Item::Name(r, _)
        | Item::Out(r, _)
        | Item::Fader(r, _)
        | Item::Level(r, _)
        | Item::Mute(r, _)
        | Item::Solo(r, _)
        | Item::SongMode(r)
        | Item::LenMinus(r)
        | Item::LenPlus(r)
        | Item::LenShow(r)
        | Item::Clear(r)
        | Item::Slot(r, _)
        | Item::Export(r, _)
        | Item::OpenFolder(r)
        | Item::SongInfo(r)
        | Item::LastPath(r)
        | Item::Caption(r, _)
        | Item::Text(r, _)
        | Item::LibSource(r, _)
        | Item::LibSave(r, _)
        | Item::LibFolder(r)
        | Item::LibTitle(r)
        | Item::LibPrev(r)
        | Item::LibNext(r)
        | Item::LibPage(r)
        | Item::LibRow(r, _) => r.grow(1.0),
    }
}

pub fn mixer_items() -> &'static [Item] {
    static I: OnceLock<Vec<Item>> = OnceLock::new();
    I.get_or_init(|| {
        let mut out = Vec::new();
        for i in 0..=VOICES {
            let s = strip_rect(i);
            let cx = s.cx();
            out.push(Item::Panel(R::new(
                s.x + 2.0,
                s.y + 2.0,
                s.w - 4.0,
                s.h - 4.0,
            )));
            out.push(Item::Name(R::new(s.x + 3.0, s.y + 5.0, s.w - 6.0, 26.0), i));
            let fader = fader_rect(i);
            // Whole pixels: its overlay draws the meter alone.
            let meter = R::new((cx + 10.0).round(), fader.y, 7.0, fader.h);
            if i < VOICES {
                out.push(Item::Out(
                    R::new(s.x + 7.0, s.y + 33.0, s.w - 14.0, 17.0),
                    i,
                ));
                out.push(Item::Knob {
                    x: cx,
                    y: s.y + 83.0,
                    param: voice_param(i, F_PAN),
                    label: "Pan",
                });
                out.push(Item::Knob {
                    x: cx,
                    y: s.y + 144.0,
                    param: voice_param(i, F_ROOM),
                    label: "Room",
                });
                out.push(Item::Fader(fader, voice_param(i, F_LEVEL)));
                out.push(Item::Meter(meter, SC_METER + i));
                out.push(Item::Level(
                    R::new(s.x + 3.0, fader.bottom() + 3.0, s.w - 6.0, 11.0),
                    voice_param(i, F_LEVEL),
                ));
                let by = fader.bottom() + 15.0;
                out.push(Item::Mute(R::new(cx - 27.0, by, 25.0, 18.0), i));
                out.push(Item::Solo(R::new(cx + 2.0, by, 25.0, 18.0), i));
            } else {
                out.push(Item::Knob {
                    x: cx,
                    y: s.y + 83.0,
                    param: ROOM,
                    label: "Room",
                });
                out.push(Item::Knob {
                    x: cx,
                    y: s.y + 144.0,
                    param: ROOM_DECAY,
                    label: "Decay",
                });
                out.push(Item::Fader(fader, OUTPUT));
                out.push(Item::Meter(meter, SC_METER_MAIN));
                out.push(Item::Level(
                    R::new(s.x + 3.0, fader.bottom() + 3.0, s.w - 6.0, 11.0),
                    OUTPUT,
                ));
                out.push(Item::Caption(
                    R::new(s.cx() - 24.0, fader.bottom() + 19.0, 60.0, 12.0),
                    "Main out",
                ));
            }
        }
        out
    })
}

pub const SLOT_W: f32 = 888.0 / 16.0;

/// Song slot `i` (0-31): sixteen in a row.
pub fn slot_rect(i: usize) -> R {
    let row = (i / 16) as f32;
    let k = (i % 16) as f32;
    R::new(
        GRID_R.x + k * SLOT_W + 2.0,
        GRID_R.y + 24.0 + row * 34.0,
        SLOT_W - 4.0,
        30.0,
    )
}

pub fn export_rect(k: usize) -> R {
    R::new(
        GRID_R.x + 8.0 + k as f32 * 150.0,
        GRID_R.y + 120.0,
        142.0,
        24.0,
    )
}

const SONG_HELP: [&str; 6] = [
    "Each slot plays its pattern once,",
    "then the next slot; the chain loops.",
    "Click a slot: next pattern.",
    "Right click: back. Wheel: change.",
    "Shift+click: the chain ends there.",
    "The empty slot after the end adds one.",
];

const EXPORT_HELP: [&str; 4] = [
    "Drag the .mid file from the folder onto a REAPER track. Notes are the General MIDI keys of the voices (channel 10),",
    "accents are velocity 127, other steps 104; swing, flams and ratchets are written as they play, humanize is not.",
    "Drum names in REAPER: in the MIDI editor choose File > Note names > Load note names from file > NIRUBEAT.txt",
    "(in REAPER's MIDINoteNames folder after install), then View > Mode: Named notes for a drum view.",
];

pub fn song_items() -> &'static [Item] {
    static I: OnceLock<Vec<Item>> = OnceLock::new();
    I.get_or_init(|| {
        let mut out = Vec::new();
        let x = COLUMN_R.x + 8.0;
        let y = COLUMN_R.y;
        let w = COLUMN_R.w - 16.0;
        out.push(Item::SongMode(R::new(x, y + 8.0, w, 26.0)));
        out.push(Item::Caption(R::new(x, y + 42.0, w, 12.0), "Chain length"));
        out.push(Item::LenMinus(R::new(x, y + 56.0, 36.0, 22.0)));
        out.push(Item::LenShow(R::new(x + 40.0, y + 56.0, w - 80.0, 22.0)));
        out.push(Item::LenPlus(R::new(x + w - 36.0, y + 56.0, 36.0, 22.0)));
        out.push(Item::Clear(R::new(x, y + 84.0, w, 22.0)));
        out.push(Item::SongInfo(R::new(x, y + 114.0, w, 14.0)));
        for (k, t) in SONG_HELP.iter().enumerate() {
            out.push(Item::Text(
                R::new(x, y + 146.0 + k as f32 * 14.0, w, 13.0),
                t,
            ));
        }
        out.push(Item::Caption(
            R::new(GRID_R.x + 8.0, GRID_R.y + 6.0, 400.0, 12.0),
            "Chain (slots 1 to 32)",
        ));
        for i in 0..seq::SONG_MAX {
            out.push(Item::Slot(slot_rect(i), i));
        }
        out.push(Item::Caption(
            R::new(GRID_R.x + 8.0, GRID_R.y + 102.0, 400.0, 12.0),
            "Export MIDI (a standard MIDI file)",
        ));
        for k in 0..3 {
            out.push(Item::Export(export_rect(k), k as u8));
        }
        out.push(Item::OpenFolder(export_rect(3)));
        out.push(Item::LastPath(R::new(
            GRID_R.x + 8.0,
            GRID_R.y + 152.0,
            GRID_R.w - 16.0,
            14.0,
        )));
        for (k, t) in EXPORT_HELP.iter().enumerate() {
            out.push(Item::Text(
                R::new(
                    GRID_R.x + 8.0,
                    GRID_R.y + 182.0 + k as f32 * 15.0,
                    GRID_R.w - 16.0,
                    13.0,
                ),
                t,
            ));
        }
        out
    })
}

/// Rows of the pattern list on one page.
pub const LIB_ROWS: usize = 10;

pub fn lib_row_rect(i: usize) -> R {
    R::new(
        GRID_R.x + 4.0,
        GRID_R.y + 24.0 + i as f32 * 26.0,
        GRID_R.w - 8.0,
        24.0,
    )
}

/// The parts of a list row (relative to it): pattern letter `k`.
pub fn lib_letter(k: usize) -> R {
    R::new(440.0 + k as f32 * 36.0, 2.0, 33.0, 20.0)
}

/// LOAD ALL, relative to its row.
pub const LIB_LOAD_ALL: R = R::new(744.0, 2.0, 128.0, 20.0);

const LIB_HELP: [&str; 5] = [
    "Loading never changes the sounds.",
    "A letter: that pattern into the",
    "pattern shown (Pattern buttons).",
    "LOAD ALL replaces A to H and",
    "sets Swing and Humanize.",
];

pub fn lib_items() -> &'static [Item] {
    static I: OnceLock<Vec<Item>> = OnceLock::new();
    I.get_or_init(|| {
        let mut out = Vec::new();
        let x = COLUMN_R.x + 8.0;
        let y = COLUMN_R.y;
        let w = COLUMN_R.w - 16.0;
        out.push(Item::Caption(R::new(x, y + 6.0, w, 12.0), "Load from"));
        for k in 0..3 {
            out.push(Item::LibSource(
                R::new(x, y + 20.0 + k as f32 * 26.0, w, 22.0),
                k,
            ));
        }
        out.push(Item::Caption(
            R::new(x, y + 104.0, w, 12.0),
            "Save to My patterns",
        ));
        out.push(Item::LibSave(R::new(x, y + 118.0, w, 22.0), 0));
        out.push(Item::LibSave(R::new(x, y + 144.0, w, 22.0), 1));
        out.push(Item::LibFolder(R::new(x, y + 170.0, w, 22.0)));
        for (k, t) in LIB_HELP.iter().enumerate() {
            out.push(Item::Text(
                R::new(x, y + 204.0 + k as f32 * 14.0, w, 13.0),
                t,
            ));
        }
        out.push(Item::LibTitle(R::new(
            GRID_R.x + 8.0,
            GRID_R.y + 4.0,
            640.0,
            16.0,
        )));
        let rx = GRID_R.right() - 8.0;
        out.push(Item::LibPrev(R::new(
            rx - 124.0,
            GRID_R.y + 2.0,
            34.0,
            19.0,
        )));
        out.push(Item::LibPage(R::new(rx - 86.0, GRID_R.y + 2.0, 48.0, 19.0)));
        out.push(Item::LibNext(R::new(rx - 34.0, GRID_R.y + 2.0, 34.0, 19.0)));
        for i in 0..LIB_ROWS {
            out.push(Item::LibRow(lib_row_rect(i), i));
        }
        out
    })
}

pub fn items(view: usize) -> &'static [Item] {
    match view {
        MIXER_VIEW => mixer_items(),
        SONG_VIEW => song_items(),
        PATTERNS_VIEW => lib_items(),
        _ => &[],
    }
}

/// The source the PATTERNS view shows.
pub fn lib_source(shared: &Shared) -> Source {
    Source::from_index(shared.scope[SC_LIB_SRC].get().max(0.0) as usize)
}

pub fn lib_pages(src: Source) -> usize {
    library::count(src).div_ceil(LIB_ROWS).max(1)
}

pub fn lib_page(shared: &Shared) -> usize {
    let src = lib_source(shared);
    (shared.scope[SC_LIB_PAGE].get().max(0.0) as usize).min(lib_pages(src) - 1)
}

/// The set index row `i` shows.
pub fn lib_index(shared: &Shared, i: usize) -> usize {
    lib_page(shared) * LIB_ROWS + i
}

fn set_lib_page(shared: &Shared, page: i64) {
    let n = lib_pages(lib_source(shared)) as i64;
    shared.scope[SC_LIB_PAGE].set(page.clamp(0, n - 1) as f32);
}

/// What a click at `x` (relative to a row) hits: a letter, LOAD ALL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowPart {
    Name,
    Letter(usize),
    LoadAll,
}

pub fn row_part(x: f32, y: f32) -> RowPart {
    if let Some(k) = (0..seq::PATTERN_COUNT).find(|&k| lib_letter(k).grow(1.5).contains(x, y)) {
        return RowPart::Letter(k);
    }
    if LIB_LOAD_ALL.contains(x, y) {
        return RowPart::LoadAll;
    }
    RowPart::Name
}

// --------------------------------------------------------------- state

/// The last exported file (editor side; every instance shares it).
static LAST_PATH: Mutex<String> = Mutex::new(String::new());
static LAST_GEN: AtomicU64 = AtomicU64::new(0);

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(17)
}

/// A meter's level as 0..1 on a -54..+6 dB scale.
fn meter_norm(lin: f32) -> f32 {
    if lin <= 1e-6 {
        return 0.0;
    }
    ((20.0 * lin.log10() + 54.0) / 60.0).clamp(0.0, 1.0)
}

fn meter_top(r: R, shared: &Shared, slot: usize) -> f32 {
    let h = (meter_norm(shared.scope[slot].get()) * r.h).round();
    r.bottom() - h
}

fn song_playing(shared: &Shared) -> i64 {
    let p = shared.scope[SC_SONG_POS].get();
    if p < 0.0 {
        -1
    } else {
        p as i64
    }
}

fn state(it: &Item, tile: R, shared: &Shared) -> u64 {
    let drag = shared.scope[SC_DRAG_PARAM].get() as usize;
    let pv = |p: usize| shared.get(p).to_bits() as u64 ^ (((drag == p + 1) as u64) << 40);
    match *it {
        Item::Knob { param, .. } | Item::Fader(_, param) | Item::Level(_, param) => pv(param),
        Item::Meter(r, slot) => {
            let top = meter_top(r, shared, slot).clamp(tile.y, tile.bottom());
            top.to_bits() as u64
        }
        Item::Out(_, v) => shared.get(voice_param(v, F_OUT)) as u64,
        Item::Mute(_, v) => shared.get(voice_param(v, F_MUTE)) as u64,
        Item::Solo(_, v) => solo_state(shared, v) as u64,
        Item::Name(_, v) if v < VOICES => solo_state(shared, v) as u64,
        Item::SongMode(_) => shared.get(SONG) as u64,
        Item::LenShow(_) => seq::song_len(shared) as u64,
        Item::Slot(_, i) => {
            let len = seq::song_len(shared);
            let playing = song_playing(shared) == i as i64 && shared.get(SONG) >= 0.5;
            (seq::song_entry(shared, i) as u64)
                | ((i < len) as u64) << 4
                | ((i == len) as u64) << 5
                | (playing as u64) << 6
        }
        Item::Export(_, 0) => shared.get(PATTERN) as u64,
        Item::SongInfo(_) => {
            let on = shared.get(SONG) >= 0.5;
            (on as u64)
                | ((song_playing(shared) + 1) as u64) << 1
                | (seq::song_len(shared) as u64) << 12
        }
        Item::LastPath(_) => LAST_GEN.load(Ordering::Relaxed),
        Item::LibSource(_, k) => {
            ((lib_source(shared) as usize == k) as u64)
                | (library::count(Source::from_index(k)) as u64) << 1
        }
        Item::LibSave(_, 0) => shared.get(PATTERN) as u64,
        Item::LibTitle(_) | Item::LibPage(_) => {
            lib_source(shared) as u64 | (lib_page(shared) as u64) << 2 | library::generation() << 12
        }
        Item::LibRow(_, i) => {
            let src = lib_source(shared);
            let idx = lib_index(shared, i);
            let id = library::with_set(src, idx, |s| s.ident()).unwrap_or(0);
            id ^ (src as u64) << 60 ^ (idx as u64) << 48 ^ (shared.get(PATTERN) as u64) << 44
        }
        _ => 0,
    }
}

/// Items whose look changes (they have an overlay display).
pub fn dynamic(it: &Item) -> bool {
    matches!(
        it,
        Item::Knob { .. }
            | Item::Fader(..)
            | Item::Meter(..)
            | Item::Level(..)
            | Item::Out(..)
            | Item::Mute(..)
            | Item::Solo(..)
            | Item::SongMode(_)
            | Item::LenShow(_)
            | Item::SongInfo(_)
            | Item::Slot(..)
            | Item::Export(..)
            | Item::LastPath(_)
            | Item::LibSource(..)
            | Item::LibSave(_, 0)
            | Item::LibTitle(_)
            | Item::LibPage(_)
            | Item::LibRow(..)
    ) || matches!(it, Item::Name(_, i) if *i < VOICES)
}

/// The first overlay display id.
pub const OV0: u32 = 100;

/// An overlay display: the item `item` of `view`, over `rect`.
#[derive(Clone, Copy, Debug)]
pub struct Overlay {
    pub view: usize,
    pub item: usize,
    pub rect: R,
}

fn inter(a: R, b: R) -> R {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    R::new(
        x,
        y,
        (a.right().min(b.right()) - x).max(0.0),
        (a.bottom().min(b.bottom()) - y).max(0.0),
    )
}

/// Every overlay of both views, in display id order from `OV0`.
pub fn overlays() -> &'static [Overlay] {
    static O: OnceLock<Vec<Overlay>> = OnceLock::new();
    O.get_or_init(|| {
        let mut out = Vec::new();
        for view in [MIXER_VIEW, SONG_VIEW, PATTERNS_VIEW] {
            for (k, it) in items(view).iter().enumerate() {
                if dynamic(it) {
                    let b = bounds(it);
                    // Inside the tile it belongs to (never over the faceplate).
                    let area = if b.cx() < COLUMN_R.right() + 4.0 {
                        COLUMN_R
                    } else {
                        GRID_R
                    };
                    let rect = inter(b, area);
                    // Whole device pixels, so it lines up with the tiles.
                    let rect = R::new(
                        rect.x.floor(),
                        rect.y.floor(),
                        (rect.right().ceil() - rect.x.floor()).max(1.0),
                        (rect.bottom().ceil() - rect.y.floor()).max(1.0),
                    );
                    out.push(Overlay {
                        view,
                        item: k,
                        rect,
                    });
                }
            }
        }
        out
    })
}

pub fn overlay(id: u32) -> Option<&'static Overlay> {
    id.checked_sub(OV0).and_then(|k| overlays().get(k as usize))
}

/// The look of an overlay: its item's state while its view shows.
pub fn overlay_look(o: &Overlay, view: usize, shared: &Shared, h: u64) -> u64 {
    if o.view != view {
        return h;
    }
    mix(h, state(&items(view)[o.item], o.rect, shared))
}

/// The look of a tile in `view`: the items that cross it and have no
/// overlay (their state never changes, so this is the view alone).
pub fn look(view: usize, tile: R, shared: &Shared, mut h: u64) -> u64 {
    for (k, it) in items(view).iter().enumerate() {
        if !dynamic(it) && bounds(it).intersects(&tile) {
            h = mix(h, k as u64);
            h = mix(h, state(it, tile, shared));
        }
    }
    h
}

pub fn header_look(view: usize, _shared: &Shared, h: u64) -> u64 {
    mix(h, view as u64 + 77)
}

// ------------------------------------------------------------- drawing

fn label_text(c: &mut Canvas, r: R, text: &str, size: f32, color: Rgb) {
    c.text(
        Face::Sans,
        size,
        r.x,
        r.y + (r.h - size) * 0.5 - 1.0,
        Align::Left,
        color,
        1.0,
        text,
    );
}

/// Draw the items of `view` that cross `tile`.
pub fn draw(view: usize, c: &mut Canvas, tile: R, shared: &Shared, pal: &Palette) {
    // A meter's overlay: the opaque meter covers it, nothing else shows.
    if let Some(m) = items(view)
        .iter()
        .find(|it| matches!(it, Item::Meter(r, _) if r.contains_rect(&tile)))
    {
        draw_item(c, m, tile, shared, pal);
        return;
    }
    let bg = pal.chassis.mix(pal.panel, 0.55);
    // Inside a strip's inset (a meter, a fader) the inset is the background.
    let inside = items(view)
        .iter()
        .any(|it| matches!(it, Item::Panel(p) if panel_rect(*p).shrink(1.0).contains_rect(&tile)));
    if !inside {
        c.rect(tile, bg, 1.0);
    }
    for it in items(view) {
        if bounds(it).intersects(&tile) {
            draw_item(c, it, tile, shared, pal);
        }
    }
}

/// A strip's inset on whole pixels.
fn panel_rect(r: R) -> R {
    let (x0, x1) = (r.x.round(), r.right().round());
    let (y0, y1) = (r.y.round(), r.bottom().round());
    R::new(x0, y0, x1 - x0, y1 - y0)
}

trait Within {
    fn contains_rect(&self, o: &R) -> bool;
}

impl Within for R {
    fn contains_rect(&self, o: &R) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }
}

fn draw_item(c: &mut Canvas, it: &Item, tile: R, shared: &Shared, pal: &Palette) {
    let drag = shared.scope[SC_DRAG_PARAM].get() as usize;
    match *it {
        Item::Panel(r) => {
            // Opaque plain rects on whole pixels: every meter overlay draws
            // its strip's inset, so it must be cheap.
            let r = panel_rect(r);
            let bg = pal.chassis.mix(pal.panel, 0.55);
            let fill = bg.mix(pal.inset, 0.35);
            let line = bg.mix(Rgb::BLACK, 0.25).mix(pal.inset, 0.35);
            c.rect(r.shrink(1.0), fill, 1.0);
            for b in [
                R::new(r.x, r.y, r.w, 1.0),
                R::new(r.x, r.bottom() - 1.0, r.w, 1.0),
                R::new(r.x, r.y + 1.0, 1.0, r.h - 2.0),
                R::new(r.right() - 1.0, r.y + 1.0, 1.0, r.h - 2.0),
            ] {
                if b.intersects(&tile) {
                    c.rect(b, line, 1.0);
                }
            }
        }
        Item::Name(r, i) => {
            let (name, sub) = if i < VOICES {
                let key = GM_NOTE[i];
                (VOICE_NAMES[i], format!("{key} {}", key_name(key)))
            } else {
                ("Main", "Room / Out".to_string())
            };
            let dim = if i < VOICES && solo_state(shared, i) == 2 {
                0.45
            } else {
                1.0
            };
            c.text(
                Face::Sans,
                10.0,
                r.cx(),
                r.y,
                Align::Center,
                pal.text,
                dim,
                name,
            );
            c.text(
                Face::Mono,
                8.5,
                r.cx(),
                r.y + 14.0,
                Align::Center,
                pal.accent,
                dim,
                &sub,
            );
        }
        Item::Out(r, v) => {
            let out = shared.get(voice_param(v, F_OUT)) as usize;
            let t = format!("OUT {}", OUTPUTS[out.min(OUTPUTS.len() - 1)].to_uppercase());
            button(c, r, pal, out > 0, &t);
        }
        Item::Knob { x, y, param, label } => {
            knob(
                c,
                x,
                y,
                MIX_KNOB,
                &PARAMS[param],
                shared.get(param),
                label,
                pal,
                drag == param + 1,
            );
        }
        Item::Fader(r, param) => {
            let n = PARAMS[param].to_normalized(shared.get(param));
            let cx = r.cx();
            // Scale marks every 6 dB on the voice faders (+6 to -42).
            for k in 0..=9 {
                let db = 6.0 - 6.0 * k as f32;
                let t = PARAMS[param].to_normalized(db.max(PARAMS[param].min));
                let y = r.y + FADER_CAP * 0.5 + (1.0 - t) * (r.h - FADER_CAP);
                let wide = db == 0.0;
                c.rect(
                    R::new(
                        r.x + if wide { 0.0 } else { 3.0 },
                        y - 0.5,
                        if wide { 7.0 } else { 4.0 },
                        1.0,
                    ),
                    pal.label,
                    0.8,
                );
            }
            c.rrect(
                R::new(cx - 1.5, r.y + 2.0, 3.0, r.h - 4.0),
                1.5,
                Rgb::BLACK,
                0.6,
            );
            let y = r.y + (1.0 - n) * (r.h - FADER_CAP);
            let cap = R::new(cx - 9.0, y, 18.0, FADER_CAP);
            let hot = drag == param + 1;
            c.rrect(cap.grow(0.5), 2.5, Rgb::BLACK, 0.5);
            c.gradient(
                cap,
                2.0,
                pal.knob_hi.mix(Rgb::WHITE, if hot { 0.2 } else { 0.0 }),
                pal.knob,
            );
            c.rect(
                R::new(cap.x + 2.0, cap.cy() - 0.75, cap.w - 4.0, 1.5),
                if hot { pal.accent } else { pal.text },
                1.0,
            );
        }
        Item::Meter(r, slot) => {
            c.rect(r, pal.lcd_bg, 1.0);
            let top = meter_top(r, shared, slot);
            if top < r.bottom() {
                // Green to -12 dB, the accent to -1 dB, then the warning colour.
                let y12 = r.bottom() - meter_norm(niruaudio::dsp::db_to_gain(-12.0)) * r.h;
                let y1 = r.bottom() - meter_norm(niruaudio::dsp::db_to_gain(-1.0)) * r.h;
                let seg = |c: &mut Canvas, a: f32, b: f32, col: Rgb| {
                    let a = a.max(top);
                    if b > a {
                        c.rect(R::new(r.x + 1.0, a, r.w - 2.0, b - a), col, 0.95);
                    }
                };
                seg(c, y12, r.bottom(), pal.lcd_on);
                seg(c, y1, y12, pal.accent);
                seg(c, r.y, y1, pal.warn);
            }
        }
        Item::Level(r, param) => {
            let hot = drag == param + 1;
            c.text(
                Face::Mono,
                8.5,
                r.cx(),
                r.y,
                Align::Center,
                if hot { pal.accent } else { pal.label },
                1.0,
                &PARAMS[param].format(shared.get(param)),
            );
        }
        Item::Mute(r, v) => {
            button(c, r, pal, shared.get(voice_param(v, F_MUTE)) >= 0.5, "M");
        }
        Item::Solo(r, v) => {
            button(c, r, pal, solo_state(shared, v) == 1, "S");
        }
        Item::SongMode(r) => {
            let on = shared.get(SONG) >= 0.5;
            button(
                c,
                r,
                pal,
                on,
                if on { "SONG MODE ON" } else { "SONG MODE OFF" },
            );
        }
        Item::LenMinus(r) => button(c, r, pal, false, "-"),
        Item::LenPlus(r) => button(c, r, pal, false, "+"),
        Item::LenShow(r) => {
            c.rrect(r, 3.0, pal.lcd_bg, 1.0);
            c.text(
                Face::Mono,
                9.5,
                r.cx(),
                r.y + 5.0,
                Align::Center,
                pal.lcd_on,
                1.0,
                &format!("{} / {}", seq::song_len(shared), seq::SONG_MAX),
            );
        }
        Item::Clear(r) => button(c, r, pal, false, "CLEAR CHAIN"),
        Item::SongInfo(r) => {
            let len = seq::song_len(shared);
            let p = song_playing(shared);
            let t = if shared.get(SONG) < 0.5 {
                "Off: the Pattern buttons play".to_string()
            } else if len == 0 {
                "On, but the chain is empty".to_string()
            } else if p >= 0 {
                format!(
                    "Playing slot {} ({})",
                    p + 1,
                    (b'A' + seq::song_entry(shared, p as usize) as u8) as char
                )
            } else {
                "On: plays when the host plays".to_string()
            };
            label_text(c, r, &t, 9.0, pal.accent);
        }
        Item::Slot(r, i) => {
            let len = seq::song_len(shared);
            let playing = song_playing(shared) == i as i64 && shared.get(SONG) >= 0.5;
            c.rrect(r, 3.0, pal.lcd_bg, 1.0);
            if playing {
                c.rrect(r.shrink(1.0), 3.0, pal.led, 0.85);
            }
            let fg = if playing { pal.lcd_bg } else { pal.lcd_on };
            c.text(
                Face::Mono,
                7.5,
                r.x + 4.0,
                r.y + 3.0,
                Align::Left,
                fg,
                if i < len { 0.7 } else { 0.35 },
                &format!("{}", i + 1),
            );
            if i < len {
                let letter = ((b'A' + seq::song_entry(shared, i) as u8) as char).to_string();
                c.text(
                    Face::Sans,
                    14.0,
                    r.cx() + 3.0,
                    r.y + 8.0,
                    Align::Center,
                    fg,
                    1.0,
                    &letter,
                );
            } else if i == len {
                c.text(
                    Face::Sans,
                    14.0,
                    r.cx() + 3.0,
                    r.y + 7.0,
                    Align::Center,
                    pal.lcd_on,
                    0.5,
                    "+",
                );
            }
        }
        Item::Export(r, k) => {
            let t = match k {
                0 => format!(
                    "PATTERN {}",
                    PATTERNS[shared.get(PATTERN) as usize % PATTERNS.len()]
                ),
                1 => "ALL PATTERNS".into(),
                _ => "SONG CHAIN".into(),
            };
            button(c, r, pal, false, &t);
        }
        Item::OpenFolder(r) => button(c, r, pal, false, "OPEN FOLDER"),
        Item::LastPath(r) => {
            let last = LAST_PATH.lock().map(|s| s.clone()).unwrap_or_default();
            let t = if last.is_empty() {
                "Files go to ~/Music/NIRUBEAT (or ~/.local/share/nirux-audio/nirubeat-midi)"
                    .to_string()
            } else {
                format!("Saved: {last}")
            };
            c.text(
                Face::Mono,
                9.0,
                r.x,
                r.y + 2.0,
                Align::Left,
                pal.accent,
                1.0,
                &t,
            );
        }
        Item::LibSource(r, k) => {
            let src = Source::from_index(k);
            let t = format!("{}  ({})", src.name(), library::count(src));
            button(c, r, pal, lib_source(shared) == src, &t);
        }
        Item::LibSave(r, 0) => {
            let t = format!("SAVE PATTERN {}", PATTERNS[display::pattern_shown(shared)]);
            button(c, r, pal, false, &t);
        }
        Item::LibSave(r, _) => button(c, r, pal, false, "SAVE ALL PATTERNS"),
        Item::LibFolder(r) => button(c, r, pal, false, "OPEN FOLDER"),
        Item::LibTitle(r) => {
            let t = match lib_source(shared) {
                Source::Kits => "Each kit's own patterns (choosing a kit loads only its sounds)",
                Source::Packs => "Genre packs: eight grooves each, for any kit",
                Source::User => {
                    "My patterns: saved with SAVE, in ~/.local/share/nirux-audio/nirubeat-patterns"
                }
            };
            engraved(c, r.x, r.y + 3.0, Align::Left, pal, t, 8.0);
        }
        Item::LibPrev(r) => button(c, r, pal, false, "<"),
        Item::LibNext(r) => button(c, r, pal, false, ">"),
        Item::LibPage(r) => {
            c.rrect(r, 3.0, pal.lcd_bg, 1.0);
            let t = format!(
                "{} / {}",
                lib_page(shared) + 1,
                lib_pages(lib_source(shared))
            );
            c.text(
                Face::Mono,
                9.0,
                r.cx(),
                r.y + 4.5,
                Align::Center,
                pal.lcd_on,
                1.0,
                &t,
            );
        }
        Item::LibRow(r, i) => draw_lib_row(c, r, i, shared, pal),
        Item::Caption(r, t) => engraved(c, r.x, r.y + 1.0, Align::Left, pal, t, 8.0),
        Item::Text(r, t) => {
            c.text(
                Face::Sans,
                9.0,
                r.x,
                r.y + 1.0,
                Align::Left,
                pal.label,
                1.0,
                t,
            );
        }
    }
}

fn draw_lib_row(c: &mut Canvas, r: R, i: usize, shared: &Shared, pal: &Palette) {
    let src = lib_source(shared);
    let idx = lib_index(shared, i);
    let at = |q: R| R::new(r.x + q.x, r.y + q.y, q.w, q.h);
    let shown = library::with_set(src, idx, |set| {
        // Like the mixer's insets, so the rows follow the theme.
        let bg = pal.chassis.mix(pal.panel, 0.55);
        let fill = bg.mix(pal.inset, if i % 2 == 0 { 0.4 } else { 0.25 });
        c.rrect(r, 4.0, fill, 1.0);
        c.rrect_stroke(r, 4.0, bg.mix(Rgb::BLACK, 0.25), 0.6, 1.0);
        c.text(
            Face::Sans,
            11.0,
            r.x + 10.0,
            r.y + 5.5,
            Align::Left,
            pal.text,
            1.0,
            &set.name,
        );
        let info = if set.one {
            format!(
                "one pattern, {} steps",
                set.pats
                    .iter()
                    .flatten()
                    .map(|d| d.len())
                    .next()
                    .unwrap_or(16)
            )
        } else {
            set.info.clone()
        };
        c.text(
            Face::Mono,
            8.5,
            r.x + 262.0,
            r.y + 7.0,
            Align::Left,
            pal.label,
            1.0,
            &info,
        );
        for k in 0..seq::PATTERN_COUNT {
            let q = at(lib_letter(k));
            if set.pats[k].is_some() {
                button(c, q, pal, false, PATTERNS[k]);
            } else {
                c.rrect_stroke(q, 3.0, pal.label, 0.25, 1.0);
                c.text(
                    Face::Sans,
                    9.0,
                    q.cx(),
                    q.cy() - 5.5,
                    Align::Center,
                    pal.label,
                    0.35,
                    PATTERNS[k],
                );
            }
        }
        if !set.one {
            button(c, at(LIB_LOAD_ALL), pal, false, "LOAD ALL  A TO H");
        }
    });
    if shown.is_none() && idx == 0 && i == 0 {
        let t = match src {
            Source::User => {
                "No saved patterns yet: SAVE PATTERN or SAVE ALL PATTERNS writes one here"
            }
            _ => "Nothing here",
        };
        c.text(
            Face::Sans,
            9.5,
            r.x + 10.0,
            r.y + 6.0,
            Align::Left,
            pal.label,
            1.0,
            t,
        );
    }
}

pub const MIXER_HEADER: &str = "SEPARATE OUTPUTS: set OUT on a strip, give the REAPER track 16 channels, then right-click the track > Build multichannel routing for output of selected tracks";
pub const SONG_HEADER: &str =
    "SONG MODE: while the host plays, the chain plays from the start of the project, each slot one pass of its pattern";

pub const PATTERNS_HEADER: &str = "PATTERNS: load grooves into the slots A to H. A kit (the preset menu) changes only the sounds; patterns stay until you load others here";

pub fn draw_header(view: usize, c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) {
    let t = match view {
        MIXER_VIEW => MIXER_HEADER,
        PATTERNS_VIEW => PATTERNS_HEADER,
        _ => SONG_HEADER,
    };
    c.text(
        Face::Sans,
        8.5,
        rect.x + 2.0,
        rect.y + 4.0,
        Align::Left,
        pal.label,
        1.0,
        t,
    );
}

pub fn view_rect(k: usize) -> R {
    let k = k.min(VIEWS - 1);
    let x: f32 = VIEW_W[..k].iter().sum();
    R::new(
        display::VIEW_R.x + x,
        display::VIEW_R.y,
        VIEW_W[k] - 3.0,
        display::VIEW_R.h,
    )
}

/// The VIEW button under `x` (relative to the VIEW display).
pub fn view_at(x: f32) -> usize {
    let mut edge = 0.0;
    for (k, w) in VIEW_W.iter().enumerate() {
        edge += w;
        if x < edge {
            return k;
        }
    }
    VIEWS - 1
}

pub fn draw_view_buttons(c: &mut Canvas, _rect: R, shared: &Shared, pal: &Palette) {
    let v = view(shared);
    for (k, name) in VIEW_NAMES.iter().enumerate() {
        button(c, view_rect(k), pal, k == v, name);
    }
}

// --------------------------------------------------------------- mouse

/// The VIEW buttons (`x` relative to their display).
pub fn view_mouse(ev: MouseEvent, x: f32, shared: &Shared) -> bool {
    match ev {
        MouseEvent::Down { .. } => {
            set_view(shared, view_at(x));
            true
        }
        _ => false,
    }
}

pub(crate) fn item_at(view: usize, x: f32, y: f32) -> Option<Item> {
    items(view).iter().copied().find(|it| match *it {
        Item::Knob { x: kx, y: ky, .. } => {
            let r = MIX_KNOB * 0.5 + 6.0;
            (x - kx).powi(2) + (y - ky).powi(2) <= r * r
        }
        Item::Fader(r, _) => r.grow(4.0).contains(x, y),
        Item::Out(r, _)
        | Item::Mute(r, _)
        | Item::Solo(r, _)
        | Item::SongMode(r)
        | Item::LenMinus(r)
        | Item::LenPlus(r)
        | Item::Clear(r)
        | Item::Slot(r, _)
        | Item::Export(r, _)
        | Item::OpenFolder(r)
        | Item::LibSource(r, _)
        | Item::LibSave(r, _)
        | Item::LibFolder(r)
        | Item::LibPrev(r)
        | Item::LibNext(r)
        | Item::LibRow(r, _) => r.contains(x, y),
        _ => false,
    })
}

fn begin_drag(shared: &Shared, p: usize, y: f32, shift: bool) {
    let sc = &shared.scope;
    shared.edit(p, shared.get(p), Gesture::Begin);
    sc[SC_DRAG_PARAM].set(p as f32 + 1.0);
    sc[SC_DRAG_Y].set(y);
    sc[SC_DRAG_N].set(shared.normalized(p));
    sc[SC_FINE].set(if shift { 1.0 } else { 0.0 });
    // A fader moves with the mouse; knobs like the panel's.
    sc[SC_PAINT].set(0.0);
}

/// The mouse in a view, in editor coordinates.
pub fn mouse(view: usize, ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let sc = &shared.scope;
    match ev {
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            let Some(it) = item_at(view, x, y) else {
                return false;
            };
            match it {
                Item::Knob { param, .. } | Item::Fader(_, param) => {
                    if double || button == 3 {
                        shared.edit(param, PARAMS[param].default, Gesture::Single);
                    } else if button == 1 {
                        begin_drag(shared, param, y, shift);
                        let travel = if let Item::Fader(r, _) = it {
                            r.h - FADER_CAP
                        } else {
                            220.0
                        };
                        sc[SC_PAINT_LAST].set(travel);
                    } else {
                        return false;
                    }
                }
                Item::Out(_, v) => {
                    let p = voice_param(v, F_OUT);
                    let n = OUTPUTS.len() as i32;
                    let d = if button == 3 { -1 } else { 1 };
                    let to = (shared.get(p) as i32 + d).rem_euclid(n);
                    shared.edit(p, to as f32, Gesture::Single);
                }
                Item::Mute(_, v) => toggle(shared, voice_param(v, F_MUTE)),
                Item::Solo(_, v) => toggle(shared, solo_param(v)),
                Item::SongMode(_) => toggle(shared, SONG),
                Item::LenMinus(_) => {
                    seq::set_song_len(shared, seq::song_len(shared).saturating_sub(1));
                }
                Item::LenPlus(_) => grow_chain(shared),
                Item::Clear(_) => seq::set_song_len(shared, 0),
                Item::Slot(_, i) => {
                    let len = seq::song_len(shared);
                    if i >= len {
                        grow_chain(shared);
                    } else if shift && button == 1 {
                        seq::set_song_len(shared, i);
                    } else {
                        let d = if button == 3 { 7 } else { 1 };
                        seq::set_song_entry(shared, i, (seq::song_entry(shared, i) + d) % 8);
                    }
                }
                Item::Export(_, k) => {
                    let what = match k {
                        0 => What::Pattern(shared.get(PATTERN) as usize),
                        1 => What::All,
                        _ => What::Song,
                    };
                    export(shared, what);
                }
                Item::OpenFolder(_) => match midi::export_dir() {
                    Some(d) => {
                        midi::open_folder(&d);
                        shared.set_status(&format!("Opening {}", midi::tilde(&d)));
                    }
                    None => shared.set_status("No folder for MIDI files"),
                },
                Item::LibSource(_, k) => {
                    shared.scope[SC_LIB_SRC].set(k as f32);
                    shared.scope[SC_LIB_PAGE].set(0.0);
                    if Source::from_index(k) == Source::User {
                        library::rescan();
                    }
                }
                Item::LibSave(_, k) => {
                    let what = if k == 0 {
                        Save::One(display::pattern_shown(shared))
                    } else {
                        Save::All
                    };
                    library::ask_name(shared, what);
                }
                Item::LibFolder(_) => match library::dir() {
                    Some(d) if std::fs::create_dir_all(&d).is_ok() => {
                        midi::open_folder(&d);
                        shared.set_status(&format!("Opening {}", midi::tilde(&d)));
                    }
                    _ => shared.set_status("No folder for patterns"),
                },
                Item::LibPrev(_) => set_lib_page(shared, lib_page(shared) as i64 - 1),
                Item::LibNext(_) => set_lib_page(shared, lib_page(shared) as i64 + 1),
                Item::LibRow(r, i) => return lib_row_click(shared, i, x - r.x, y - r.y),
                _ => return false,
            }
            true
        }
        MouseEvent::Drag => {
            let d = sc[SC_DRAG_PARAM].get() as usize;
            if d == 0 {
                return false;
            }
            let p = d - 1;
            let mut range = sc[SC_PAINT_LAST].get().max(20.0);
            if sc[SC_FINE].get() > 0.5 {
                range *= 4.0;
            }
            let n = (sc[SC_DRAG_N].get() + (sc[SC_DRAG_Y].get() - y) / range).clamp(0.0, 1.0);
            shared.edit(p, PARAMS[p].from_normalized(n), Gesture::Drag);
            true
        }
        MouseEvent::Up => {
            let d = sc[SC_DRAG_PARAM].get() as usize;
            if d > 0 {
                let p = d - 1;
                shared.edit(p, shared.get(p), Gesture::End);
                sc[SC_DRAG_PARAM].set(0.0);
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, shift } => match item_at(view, x, y) {
            Some(Item::Knob { param, .. }) | Some(Item::Fader(_, param)) => {
                let step = if shift { 0.002 } else { 0.02 };
                let n = (shared.normalized(param) + dy.signum() * step).clamp(0.0, 1.0);
                shared.edit(param, PARAMS[param].from_normalized(n), Gesture::Single);
                true
            }
            Some(Item::Slot(_, i)) if i < seq::song_len(shared) => {
                let d = if dy > 0.0 { 7 } else { 1 };
                seq::set_song_entry(shared, i, (seq::song_entry(shared, i) + d) % 8);
                true
            }
            _ if view == PATTERNS_VIEW && GRID_R.contains(x, y) => {
                let d = if dy > 0.0 { -1 } else { 1 };
                set_lib_page(shared, lib_page(shared) as i64 + d);
                true
            }
            _ => false,
        },
        MouseEvent::Move => false,
    }
}

/// A click in list row `i` at `x`, `y` (relative to the row).
pub fn lib_row_click(shared: &Shared, i: usize, x: f32, y: f32) -> bool {
    let src = lib_source(shared);
    let idx = lib_index(shared, i);
    let to = display::pattern_shown(shared);
    library::with_set(src, idx, |set| match row_part(x, y) {
        RowPart::Letter(k) => library::load_one(shared, set, k, to),
        RowPart::LoadAll if !set.one => {
            library::load_all(shared, set);
            true
        }
        _ => false,
    })
    .unwrap_or(false)
}

fn toggle(shared: &Shared, p: usize) {
    let now = if shared.get(p) >= 0.5 { 0.0 } else { 1.0 };
    shared.edit(p, now, Gesture::Single);
}

/// One more slot: the pattern of the last one (the Pattern buttons' for
/// the first).
fn grow_chain(shared: &Shared) {
    let len = seq::song_len(shared);
    if len >= seq::SONG_MAX {
        return;
    }
    let p = if len == 0 {
        shared.get(PATTERN) as usize
    } else {
        seq::song_entry(shared, len - 1)
    };
    seq::set_song_entry(shared, len, p);
    seq::set_song_len(shared, len + 1);
}

/// Write a MIDI file (editor thread) and say where in the LCD.
pub fn export(shared: &Shared, what: What) -> Option<std::path::PathBuf> {
    let Some(dir) = midi::export_dir() else {
        shared.set_status("MIDI: no home folder");
        return None;
    };
    export_into(&dir, shared, what)
}

pub fn export_into(
    dir: &std::path::Path,
    shared: &Shared,
    what: What,
) -> Option<std::path::PathBuf> {
    let bpm = match shared.scope[SC_TEMPO].get() as f64 {
        b if b >= 20.0 => b,
        _ => 120.0,
    };
    let swing = shared.get(SWING) as f64 * 0.01;
    match midi::export_to(dir, shared, what, swing, bpm) {
        Ok(p) => {
            let t = midi::tilde(&p);
            if let Ok(mut l) = LAST_PATH.lock() {
                *l = t.clone();
            }
            LAST_GEN.fetch_add(1, Ordering::Relaxed);
            shared.set_status(&format!("MIDI saved: {t}"));
            Some(p)
        }
        Err(e) => {
            shared.set_status(&format!("MIDI: {e}"));
            None
        }
    }
}

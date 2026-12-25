//! The editor's own drawing and handling: the pad cells on the KIT page,
//! the kit bar, the PAD page's head (pads, source, learn, layers and the
//! waveform), the source picker, the keyboard strip and the app's SETUP
//! page. Each display lists its spots once (`spots`), and the drawing,
//! the mouse and the help all read that one list.
use crate::engine::{scope, sget, sset};
use crate::kit;
use crate::layout::{self, pad_page, page_pad, PAGE_KIT};
use crate::loader::{self, PadInfo};
use crate::models::{group_of, GROUPS, MODEL_HELP};
use crate::params::*;
use crate::STANDALONE;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{MouseEvent, KEYS_ALL_UP};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{BrowseRequest, Gesture, Shared};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

pub const KEYS: u32 = 1;
pub const KIT_BAR: u32 = 2;
pub const PAD_HEAD: u32 = 3;
pub const PICKER: u32 = 4;
pub const SETUP: u32 = 5;
pub const CELL: u32 = 10; // 10..17

/// A spot a display reacts to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// A KIT page pad cell.
    Cell,
    LoadKit,
    SaveKit,
    FindMissing,
    /// The PAD page's pad buttons.
    PadButton(usize),
    Source,
    Learn,
    Audition,
    /// A layer's row (browse or relink) and its clear button.
    Layer(usize),
    ClearLayer(usize),
    Waveform,
    /// The picker's entries: a source, and Close.
    Pick(usize),
    Close,
    /// SETUP.
    Device(usize),
    Buffer(usize),
    Advanced,
    Midi(usize),
    ChannelDown,
    ChannelUp,
    Clock,
    Play,
    Record,
    Fullscreen,
    /// NIRU SYNC (the app): on or off, over the LAN, MIDI clock out.
    Sync,
    SyncLan,
    ClockOut,
}

static HOVER: Mutex<Option<(u32, Hit)>> = Mutex::new(None);
/// Pads held by the mouse (cell or audition) and by the computer keys.
static MOUSE_HELD: Mutex<Option<usize>> = Mutex::new(None);
static KEY_HELD: Mutex<[bool; PADS]> = Mutex::new([false; PADS]);
/// The pad the picker chooses for.
static PICK_PAD: Mutex<usize> = Mutex::new(0);
/// Background work (saving a kit, finding samples) and its result.
static WORK: Mutex<Option<Work>> = Mutex::new(None);
static BUSY: Mutex<String> = Mutex::new(String::new());
/// The first layer's file per pad as last seen (a new file makes the pad
/// a sample pad).
static SEEN_FILES: Mutex<Option<[String; PADS]>> = Mutex::new(None);

enum Work {
    Saved(Result<kit::Saved, String>),
    Found(Vec<(usize, String)>, usize),
}

const KEYS_PLAY: [char; PADS] = ['a', 's', 'd', 'f', 'g', 'h', 'j', 'k'];

// ---------------------------------------------------------------- helpers

fn get(shared: &Shared, i: usize) -> f32 {
    shared.get(i)
}

fn edit(shared: &Shared, i: usize, v: f32) {
    shared.edit(i, v, Gesture::Single);
}

fn selected(shared: &Shared) -> usize {
    (sget(shared, scope::SELECTED) as usize).min(PADS - 1)
}

fn page(shared: &Shared) -> usize {
    sget(shared, scope::PAGE) as usize
}

/// The pad the current page shows, else the selected one.
fn current_pad(shared: &Shared) -> usize {
    page_pad(page(shared)).unwrap_or_else(|| selected(shared))
}

fn select(shared: &Shared, p: usize) {
    sset(shared, scope::SELECTED, p as f32);
    if page_pad(page(shared)).is_some() {
        sset(shared, scope::PAGE, pad_page(p) as f32);
    }
    shared.wake();
}

fn source(shared: &Shared, p: usize) -> usize {
    (get(shared, pp(p, P_SOURCE)) as usize).min(SOURCE_COUNT - 1)
}

/// A pad's name: its model, or its sample's name.
fn pad_name(shared: &Shared, p: usize, info: &PadInfo) -> String {
    match source(shared, p) {
        SRC_EMPTY => "Empty".into(),
        SRC_SAMPLE => {
            let n = info.names.iter().find(|n| !n.is_empty()).cloned();
            n.unwrap_or_else(|| "Sample".into())
        }
        s => SOURCES[s].to_string(),
    }
}

fn pad_key(shared: &Shared, p: usize) -> u8 {
    let v: Vec<f32> = (0..G_COUNT + PADS * P_COUNT)
        .map(|i| shared.get(i))
        .collect();
    crate::params::pad_key(&v, get(shared, NOTE_MAP) as usize, p)
}

fn key_text(key: u8) -> String {
    format!("{} \u{b7} {}", note_name(key), key)
}

fn hold(shared: &Shared, p: usize, vel: f32) {
    sset(shared, scope::HELD + p, vel);
    shared.wake();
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

fn on_accent(pal: &Palette) -> Rgb {
    if pal.accent.luma() > 0.55 {
        Rgb(20, 18, 16)
    } else {
        Rgb(250, 246, 238)
    }
}

/// A waveform of peaks (0..1) in `r`.
fn wave(c: &mut Canvas, r: R, w: &[f32], col: Rgb, a: f32) {
    if w.is_empty() {
        return;
    }
    let n = w.len();
    let step = r.w / n as f32;
    let mid = r.cy();
    for (i, v) in w.iter().enumerate() {
        let h = (v * r.h * 0.48).max(0.5);
        c.rect(
            R::new(r.x + i as f32 * step, mid - h, step.max(1.0), 2.0 * h),
            col,
            a,
        );
    }
}

// ---------------------------------------------------------------- spots

fn kit_bar_spots(r: R) -> Vec<(R, Hit)> {
    let mut v = vec![
        (R::new(r.x, r.y, 108.0, r.h), Hit::LoadKit),
        (R::new(r.x + 116.0, r.y, 108.0, r.h), Hit::SaveKit),
        (R::new(r.x + 232.0, r.y, 128.0, r.h), Hit::FindMissing),
    ];
    // The app: PLAY and NIRU SYNC in the bottom bar.
    if crate::STANDALONE.load(Ordering::Relaxed) {
        v.push((R::new(r.x + 380.0, r.y, 92.0, r.h), Hit::Play));
        v.push((R::new(r.x + 480.0, r.y, 112.0, r.h), Hit::Sync));
    }
    v
}

/// "Sync: Auto" or "Sync: Off".
fn sync_label(st: &niruapp::AppState) -> &'static str {
    if st.sync {
        "Sync: Auto"
    } else {
        "Sync: Off"
    }
}

fn head_spots(r: R, info: &PadInfo, src: usize) -> Vec<(R, Hit)> {
    let mut v = Vec::new();
    for p in 0..PADS {
        v.push((
            R::new(r.x + 10.0 + p as f32 * 32.0, r.y + 10.0, 28.0, 26.0),
            Hit::PadButton(p),
        ));
    }
    v.push((R::new(r.x + 280.0, r.y + 10.0, 230.0, 26.0), Hit::Source));
    v.push((R::new(r.x + 518.0, r.y + 10.0, 96.0, 26.0), Hit::Learn));
    v.push((R::new(r.x + 862.0, r.y + 10.0, 68.0, 26.0), Hit::Audition));
    if src == SRC_SAMPLE {
        let shown = (info.layers() + 1).min(LAYERS);
        for l in 0..shown {
            let row = R::new(r.x + 10.0, r.y + 46.0 + l as f32 * 19.0, 400.0, 17.0);
            v.push((
                R::new(row.right() + 4.0, row.y, 22.0, 17.0),
                Hit::ClearLayer(l),
            ));
            v.push((row, Hit::Layer(l)));
        }
    }
    v.push((wave_rect(r), Hit::Waveform));
    v
}

fn wave_rect(r: R) -> R {
    R::new(r.x + 446.0, r.y + 46.0, r.w - 456.0, r.h - 54.0)
}

fn picker_spots(r: R) -> Vec<(R, Hit)> {
    let mut v = vec![(R::new(r.right() - 96.0, r.y + 10.0, 84.0, 26.0), Hit::Close)];
    let col_w = (r.w - 20.0) / 4.0;
    // Your own: Empty and Sample; then the groups, flowing down columns.
    let mut cols: [f32; 4] = [r.y + 52.0; 4];
    let mut place = |col: usize, rows: usize| -> (f32, f32) {
        let y = cols[col];
        cols[col] += 22.0 + rows as f32 * 24.0 + 12.0;
        (r.x + 10.0 + col as f32 * col_w, y + 22.0)
    };
    let layout: [(usize, usize); 8] = [
        (0, 2),
        (1, 6),
        (2, 6),
        (3, 4),
        (0, 5),
        (1, 3),
        (2, 2),
        (3, 4),
    ];
    // Entry 0 is YOURS (Empty, Sample), 1.. the groups.
    for (g, (col, rows)) in layout.iter().enumerate() {
        let (x, y) = place(*col, *rows);
        for k in 0..*rows {
            let src = if g == 0 {
                k
            } else {
                SRC_FIRST_MODEL + GROUPS[g - 1].1 + k
            };
            v.push((
                R::new(x, y + k as f32 * 24.0, col_w - 14.0, 22.0),
                Hit::Pick(src),
            ));
        }
    }
    v
}

/// The group titles of the picker: (x, y, name).
fn picker_titles(r: R) -> Vec<(f32, f32, &'static str)> {
    let mut out = Vec::new();
    for (s, h) in picker_spots(r) {
        if let Hit::Pick(src) = h {
            let first = if src < SRC_FIRST_MODEL {
                (src == 0).then_some("YOUR OWN")
            } else {
                let m = src - SRC_FIRST_MODEL;
                (GROUPS[group_of(m)].1 == m).then_some(GROUPS[group_of(m)].0)
            };
            if let Some(name) = first {
                out.push((s.x, s.y - 18.0, name));
            }
        }
    }
    out
}

// SETUP.
const ROW: f32 = 22.0;
const LIST_ROWS: usize = 8;

fn setup_cols(r: R) -> (R, R) {
    (
        R::new(r.x + 24.0, r.y + 14.0, 440.0, r.h - 28.0),
        R::new(r.x + 500.0, r.y + 14.0, r.w - 524.0, r.h - 28.0),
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
            R::new(lc.x + i as f32 * 72.0, y + 56.0, 66.0, 26.0),
            Hit::Buffer(i),
        ));
    }
    v.push((R::new(rc.x, y, 30.0, 26.0), Hit::ChannelDown));
    v.push((R::new(rc.x + 156.0, y, 30.0, 26.0), Hit::ChannelUp));
    v.push((R::new(rc.x, y + 56.0, 150.0, 26.0), Hit::Clock));
    v.push((R::new(rc.x + 158.0, y + 56.0, 110.0, 26.0), Hit::Sync));
    v.push((R::new(rc.x + 276.0, y + 56.0, 90.0, 26.0), Hit::SyncLan));
    v.push((R::new(rc.x + 216.0, y, 186.0, 26.0), Hit::ClockOut));
    let by = r.bottom() - 46.0;
    v.push((R::new(lc.x, by, 120.0, 30.0), Hit::Play));
    v.push((R::new(lc.x + 128.0, by, 120.0, 30.0), Hit::Record));
    v.push((R::new(lc.x + 256.0, by, 140.0, 30.0), Hit::Fullscreen));
    v
}

fn spots(id: u32, r: R, shared: &Shared) -> Vec<(R, Hit)> {
    match id {
        KIT_BAR => kit_bar_spots(r),
        PAD_HEAD => {
            let p = current_pad(shared);
            head_spots(r, &loader::pad_info(shared, p), source(shared, p))
        }
        PICKER => picker_spots(r),
        SETUP => setup_spots(r, &niruapp::app_state()),
        _ if (CELL..CELL + PADS as u32).contains(&id) => vec![(r, Hit::Cell)],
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

pub fn draw_background(_id: u32, _c: &mut Canvas, _r: R, _pal: &Palette) {}

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    match id {
        KEYS => draw_keys(c, r, shared, pal),
        KIT_BAR => draw_kit_bar(c, r, shared, pal),
        PAD_HEAD => draw_head(c, r, shared, pal),
        PICKER => draw_picker(c, r, shared, pal),
        SETUP => draw_setup(c, r, pal),
        _ if (CELL..CELL + PADS as u32).contains(&id) => {
            draw_cell(c, r, shared, pal, (id - CELL) as usize)
        }
        _ => {}
    }
}

fn learning(shared: &Shared) -> Option<usize> {
    let l = sget(shared, scope::LEARN);
    (l >= 1.0).then(|| (l as usize - 1).min(PADS - 1))
}

fn draw_cell(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, p: usize) {
    let info = loader::pad_info(shared, p);
    let src = source(shared, p);
    let sel = selected(shared) == p;
    let light = sget(shared, scope::LIGHT + p).clamp(0.0, 1.0);
    let hot = hovered(CELL + p as u32).is_some();
    c.rrect(r, 6.0, pal.inset, 1.0);
    if light > 0.01 {
        c.rrect(r, 6.0, pal.accent, 0.08 + 0.32 * light);
    }
    c.rrect_stroke(
        r,
        6.0,
        if sel { pal.accent } else { pal.edge },
        if sel || hot { 1.0 } else { 0.55 },
        if sel { 1.6 } else { 1.0 },
    );
    // The lamp and the pad number.
    let lamp = if light > 0.02 { pal.led } else { pal.led_off };
    c.circle(
        r.x + 14.0,
        r.y + 15.0,
        4.0,
        lamp,
        0.4 + 0.6 * light.max(0.2),
    );
    caps(
        c,
        r.x + 24.0,
        r.y + 8.0,
        9.0,
        Align::Left,
        pal.label,
        1.0,
        &format!("Pad {}", p + 1),
    );
    let key = pad_key(shared, p);
    let ktxt = if learning(shared) == Some(p) {
        "PLAY A KEY".to_string()
    } else {
        key_text(key)
    };
    c.text(
        Face::Mono,
        10.0,
        r.right() - 10.0,
        r.y + 8.0,
        Align::Right,
        pal.lcd_on,
        1.0,
        &ktxt,
    );
    // The name.
    let name = pad_name(shared, p, &info);
    let name = fit(c, 14.0, &name, r.w - 20.0);
    let ncol = if src == SRC_EMPTY {
        pal.label
    } else {
        pal.text
    };
    txt(
        c,
        r.x + 10.0,
        r.y + 26.0,
        14.0,
        Align::Left,
        ncol,
        1.0,
        &name,
    );
    let wr = R::new(r.x + 10.0, r.y + 50.0, r.w - 20.0, r.h - 58.0);
    if src == SRC_EMPTY {
        txt(
            c,
            r.cx(),
            wr.cy() - 6.0,
            10.0,
            Align::Center,
            pal.label,
            0.8,
            "Click to choose a sound, or drop one",
        );
    } else if src == SRC_SAMPLE && info.any_missing() {
        caps(
            c,
            r.x + 10.0,
            wr.y + 6.0,
            9.5,
            Align::Left,
            pal.warn,
            1.0,
            "Missing sample",
        );
        txt(
            c,
            r.x + 10.0,
            wr.y + 22.0,
            9.5,
            Align::Left,
            pal.label,
            1.0,
            "Find it on the kit bar, or relink on PAD",
        );
    } else if src == SRC_SAMPLE && info.layers() == 0 {
        txt(
            c,
            r.cx(),
            wr.cy() - 6.0,
            10.0,
            Align::Center,
            pal.label,
            0.8,
            "Drop a sound here",
        );
    } else {
        wave(c, wr, &info.wave, pal.accent, 0.55 + 0.4 * light);
        let tag = if src == SRC_SAMPLE {
            let n = info.layers();
            if n > 1 {
                format!("{n} layers")
            } else {
                "Sample".into()
            }
        } else {
            GROUPS[group_of(src - SRC_FIRST_MODEL)].0.to_string()
        };
        caps(
            c,
            r.right() - 10.0,
            r.bottom() - 16.0,
            7.5,
            Align::Right,
            pal.label,
            0.9,
            &tag,
        );
    }
}

fn draw_kit_bar(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let hov = hovered(KIT_BAR);
    let miss = !kit::missing(shared).is_empty();
    let app = crate::STANDALONE.load(Ordering::Relaxed);
    let st = if app {
        niruapp::app_state()
    } else {
        Default::default()
    };
    for (s, h) in kit_bar_spots(r) {
        let label = match h {
            Hit::LoadKit => "Load kit",
            Hit::SaveKit => "Save kit",
            Hit::Play => {
                button(
                    c,
                    s,
                    pal,
                    if st.playing { "Stop" } else { "Play" },
                    hov == Some(h),
                    st.playing,
                );
                continue;
            }
            Hit::Sync => {
                button(c, s, pal, sync_label(&st), hov == Some(h), st.sync);
                continue;
            }
            _ => "Find missing",
        };
        if h == Hit::FindMissing && !miss {
            c.rrect_stroke(s, 4.0, pal.edge, 0.35, 1.0);
            caps(
                c,
                s.cx(),
                s.cy() - 5.5,
                9.0,
                Align::Center,
                pal.label,
                0.45,
                label,
            );
            continue;
        }
        button(
            c,
            s,
            pal,
            label,
            hov == Some(h),
            h == Hit::FindMissing && miss,
        );
    }
    let busy = BUSY.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let note = if !busy.is_empty() {
        busy
    } else if app {
        // The app: NIRU SYNC's line ("LEAD 60 BPM · BAR 3.2").
        st.sync_line.clone()
    } else {
        "Drop sounds on a pad. Middle C (60) is C3 here.".into()
    };
    txt(
        c,
        r.right(),
        r.cy() - 6.5,
        10.0,
        Align::Right,
        pal.label,
        1.0,
        &note,
    );
}

fn draw_head(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let p = current_pad(shared);
    let info = loader::pad_info(shared, p);
    let src = source(shared, p);
    let hov = hovered(PAD_HEAD);
    c.rrect(r, 6.0, pal.inset, 1.0);
    c.rrect_stroke(r, 6.0, pal.edge, 0.55, 1.0);
    for (s, h) in head_spots(r, &info, src) {
        match h {
            Hit::PadButton(q) => {
                let lit = sget(shared, scope::LIGHT + q);
                button(c, s, pal, &format!("{}", q + 1), hov == Some(h), q == p);
                if lit > 0.05 && q != p {
                    c.rrect(s, 4.0, pal.accent, 0.35 * lit);
                }
            }
            Hit::Source => {
                c.rrect(s, 4.0, pal.lcd_bg, 1.0);
                c.rrect_stroke(
                    s,
                    4.0,
                    pal.edge,
                    if hov == Some(h) { 1.0 } else { 0.6 },
                    1.0,
                );
                let name = fit(c, 12.0, &pad_name(shared, p, &info), s.w - 34.0);
                txt(
                    c,
                    s.x + 10.0,
                    s.cy() - 7.0,
                    12.0,
                    Align::Left,
                    pal.lcd_on,
                    1.0,
                    &name,
                );
                // The open mark.
                let (x, y) = (s.right() - 14.0, s.cy());
                c.polygon(
                    &[(x - 5.0, y - 2.5), (x + 5.0, y - 2.5), (x, y + 3.5)],
                    pal.lcd_on,
                    0.9,
                );
            }
            Hit::Learn => {
                let on = learning(shared) == Some(p);
                button(
                    c,
                    s,
                    pal,
                    if on { "Play a key" } else { "Learn key" },
                    hov == Some(h),
                    on,
                );
                let key = pad_key(shared, p);
                c.text(
                    Face::Mono,
                    13.0,
                    s.right() + 12.0,
                    s.cy() - 7.5,
                    Align::Left,
                    pal.lcd_on,
                    1.0,
                    &key_text(key),
                );
                let map = get(shared, NOTE_MAP) as usize;
                caps(
                    c,
                    s.right() + 104.0,
                    s.cy() - 5.0,
                    8.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    NOTE_MAPS[map.min(2)],
                );
            }
            Hit::Audition => {
                let held = *MOUSE_HELD.lock().unwrap_or_else(|e| e.into_inner()) == Some(p);
                button(c, s, pal, "Hit", hov == Some(h), held);
            }
            Hit::Layer(l) => {
                let file = &info.files[l];
                if file.is_empty() {
                    let col = if hov == Some(h) { pal.text } else { pal.label };
                    txt(
                        c,
                        s.x + 4.0,
                        s.y + 2.0,
                        10.5,
                        Align::Left,
                        col,
                        1.0,
                        "+ Add a layer (or drop files here)",
                    );
                } else {
                    if hov == Some(h) {
                        c.rrect(s, 3.0, pal.accent, 0.12);
                    }
                    let (col, pre) = if info.missing[l].is_some() {
                        (pal.warn, "MISSING ")
                    } else {
                        (pal.text, "")
                    };
                    c.text(
                        Face::Mono,
                        10.0,
                        s.x + 4.0,
                        s.y + 3.0,
                        Align::Left,
                        pal.label,
                        1.0,
                        &format!("{}", l + 1),
                    );
                    let t = fit(c, 10.5, &format!("{pre}{}", info.names[l]), s.w - 26.0);
                    txt(c, s.x + 20.0, s.y + 2.0, 10.5, Align::Left, col, 1.0, &t);
                }
            }
            Hit::ClearLayer(l) => {
                if !info.files[l].is_empty() {
                    let col = if hov == Some(h) { pal.warn } else { pal.label };
                    let (x, y) = (s.cx(), s.cy());
                    c.line(x - 4.0, y - 4.0, x + 4.0, y + 4.0, col, 1.0, 1.4);
                    c.line(x - 4.0, y + 4.0, x + 4.0, y - 4.0, col, 1.0, 1.4);
                }
            }
            Hit::Waveform => {
                c.rrect(s, 4.0, pal.lcd_bg, 1.0);
                let light = sget(shared, scope::LIGHT + p).clamp(0.0, 1.0);
                wave(c, s.shrink(6.0), &info.wave, pal.lcd_on, 0.6 + 0.4 * light);
                if info.wave_s > 0.0 {
                    c.text(
                        Face::Mono,
                        9.0,
                        s.right() - 6.0,
                        s.bottom() - 15.0,
                        Align::Right,
                        pal.lcd_dim,
                        1.0,
                        &format!("{:.1} s", info.wave_s),
                    );
                }
                if src != SRC_EMPTY && get(shared, pp(p, P_REVERSE)) >= 0.5 {
                    let st = sget(shared, scope::REV_READY + p);
                    let t = if st > 0.0 && st < 1.0 {
                        "REVERSED (PREPARING)"
                    } else {
                        "REVERSED"
                    };
                    c.text(
                        Face::Mono,
                        9.0,
                        s.x + 6.0,
                        s.y + 4.0,
                        Align::Left,
                        pal.lcd_dim,
                        1.0,
                        t,
                    );
                }
            }
            _ => {}
        }
    }
    if src != SRC_SAMPLE {
        let line = match src {
            SRC_EMPTY => {
                "This pad is empty: choose a sound above, or drop your own here.".to_string()
            }
            s => format!("{}.", MODEL_HELP[s - SRC_FIRST_MODEL]),
        };
        let line = fit(c, 11.0, &line, 420.0);
        txt(
            c,
            r.x + 12.0,
            r.y + 52.0,
            11.0,
            Align::Left,
            pal.text,
            1.0,
            &line,
        );
        txt(
            c,
            r.x + 12.0,
            r.y + 72.0,
            10.0,
            Align::Left,
            pal.label,
            1.0,
            "Drop a WAV, FLAC, OGG or MP3 here to play your own,",
        );
        txt(
            c,
            r.x + 12.0,
            r.y + 86.0,
            10.0,
            Align::Left,
            pal.label,
            1.0,
            "up to four files as layers (velocity or round robin).",
        );
    }
}

fn draw_picker(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let p = *PICK_PAD.lock().unwrap_or_else(|e| e.into_inner());
    let cur = source(shared, p);
    let hov = hovered(PICKER);
    c.rrect(r, 8.0, pal.chassis, 0.98);
    c.rrect_stroke(r, 8.0, pal.accent, 0.8, 1.5);
    caps(
        c,
        r.x + 16.0,
        r.y + 16.0,
        12.0,
        Align::Left,
        pal.text,
        1.0,
        &format!("Choose a sound for pad {}", p + 1),
    );
    for (x, y, name) in picker_titles(r) {
        caps(c, x, y, 8.5, Align::Left, pal.label, 1.0, name);
    }
    for (s, h) in picker_spots(r) {
        match h {
            Hit::Close => button(c, s, pal, "Close", hov == Some(h), false),
            Hit::Pick(src) => {
                let on = src == cur;
                if on {
                    c.rrect(s, 4.0, pal.accent, 0.9);
                } else if hov == Some(h) {
                    c.rrect(s, 4.0, pal.accent, 0.18);
                } else {
                    c.rrect(s, 4.0, pal.inset, 1.0);
                }
                let col = if on { on_accent(pal) } else { pal.text };
                txt(
                    c,
                    s.x + 8.0,
                    s.cy() - 6.5,
                    11.0,
                    Align::Left,
                    col,
                    1.0,
                    SOURCES[src],
                );
            }
            _ => {}
        }
    }
}

fn draw_keys(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    // C0 (24) to B4 (83): five octaves, white keys across the strip.
    let (lo, hi) = (24u8, 84u8);
    let whites: Vec<u8> = (lo..hi).filter(|k| !is_black(*k)).collect();
    let ww = r.w / whites.len() as f32;
    let mut map: [Option<usize>; 128] = [None; 128];
    for p in 0..PADS {
        if source(shared, p) != SRC_EMPTY {
            map[pad_key(shared, p) as usize] = Some(p);
        }
    }
    let lit = |p: usize| sget(shared, scope::LIGHT + p).clamp(0.0, 1.0);
    for (i, k) in whites.iter().enumerate() {
        let kr = R::new(r.x + i as f32 * ww, r.y, ww - 1.0, r.h);
        let base = Rgb(226, 220, 208);
        c.rect(kr, base, 1.0);
        if let Some(p) = map[*k as usize] {
            c.rect(kr, pal.accent, 0.35 + 0.55 * lit(p));
            caps(
                c,
                kr.cx(),
                kr.bottom() - 26.0,
                8.0,
                Align::Center,
                Rgb(24, 20, 16),
                1.0,
                &format!("{}", p + 1),
            );
        }
        if k % 12 == 0 {
            c.text(
                Face::Mono,
                8.0,
                kr.cx(),
                kr.bottom() - 12.0,
                Align::Center,
                Rgb(80, 72, 62),
                1.0,
                &note_name(*k),
            );
        }
    }
    let mut wi = 0usize;
    for k in lo..hi {
        if !is_black(k) {
            wi += 1;
            continue;
        }
        let x = r.x + wi as f32 * ww - ww * 0.32;
        let kr = R::new(x, r.y, ww * 0.64, r.h * 0.58);
        c.rect(kr, Rgb(24, 22, 20), 1.0);
        if let Some(p) = map[k as usize] {
            c.rect(kr, pal.accent, 0.55 + 0.45 * lit(p));
            caps(
                c,
                kr.cx(),
                kr.y + 4.0,
                7.5,
                Align::Center,
                Rgb(250, 246, 238),
                1.0,
                &format!("{}", p + 1),
            );
        }
    }
    c.rect(R::new(r.x, r.y, r.w, 2.0), pal.edge, 0.8);
}

fn is_black(k: u8) -> bool {
    matches!(k % 12, 1 | 3 | 6 | 8 | 10)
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
        format!(
            "Channel: {}",
            if st.midi_channel == 0 {
                "every".to_string()
            } else {
                st.midi_channel.to_string()
            }
        )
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
        format!(
            "Recordings go to {}. Keys A S D F G H J K play the pads.",
            st.record_dir
        )
    };
    let info = fit(c, 10.0, &info, r.w - 460.0);
    txt(
        c,
        lc.x + 410.0,
        r.bottom() - 38.0,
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

pub fn look(id: u32, shared: &Shared) -> u64 {
    if id == KEYS {
        // The strip is always drawn: take dropped files and finished work.
        take_drops(shared);
        take_work(shared);
        watch_files(shared);
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ id as u64;
    mix(&mut h, sget(shared, scope::INFO_GEN) as u64);
    mix(&mut h, sget(shared, scope::LEARN) as u64);
    mix(&mut h, selected(shared) as u64);
    mix(&mut h, page(shared) as u64);
    mix(&mut h, shared.generation());
    if let Some(hv) = hovered(id) {
        mix(
            &mut h,
            1 + format!("{hv:?}").len() as u64 * 31 + hash_hit(hv),
        );
    }
    for p in 0..PADS {
        mix(&mut h, (sget(shared, scope::LIGHT + p) * 24.0) as u64);
    }
    match id {
        KIT_BAR => {
            mix(
                &mut h,
                BUSY.lock().unwrap_or_else(|e| e.into_inner()).len() as u64,
            );
            mix(&mut h, shared.strings_gen.load(Ordering::Acquire));
            if crate::STANDALONE.load(Ordering::Relaxed) {
                let st = niruapp::app_state();
                mix(
                    &mut h,
                    hash_str(&format!("{}{}{}", st.sync_line, st.sync, st.playing)),
                );
            }
        }
        PAD_HEAD => {
            let p = current_pad(shared);
            mix(&mut h, sget(shared, scope::REV_READY + p).to_bits() as u64);
            mix(
                &mut h,
                MOUSE_HELD
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .map_or(9, |x| x as u64),
            );
        }
        PICKER => mix(
            &mut h,
            *PICK_PAD.lock().unwrap_or_else(|e| e.into_inner()) as u64,
        ),
        SETUP => {
            let st = niruapp::app_state();
            mix(
                &mut h,
                hash_str(&format!(
                    "{}{}{}{}{}{}{}{}{}{}{}{}{}",
                    st.sync,
                    st.sync_lan,
                    st.clock_out,
                    st.sync_line,
                    st.audio,
                    st.device,
                    st.buffer,
                    st.midi_input,
                    st.midi_channel,
                    st.clock_in,
                    st.playing,
                    st.recording,
                    st.status
                )),
            );
            mix(
                &mut h,
                st.devices.len() as u64 * 7 + st.midi_inputs.len() as u64,
            );
        }
        _ => {}
    }
    h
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

fn hash_hit(h: Hit) -> u64 {
    hash_str(&format!("{h:?}"))
}

fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        mix(&mut h, b as u64);
    }
    h
}

pub fn frame_rate(shared: &Shared) -> u32 {
    let lit = (0..PADS).any(|p| sget(shared, scope::LIGHT + p) > 0.0);
    if lit || learning(shared).is_some() {
        30
    } else {
        0
    }
}

/// Pictures only: show the source picker.
pub static SNAP_PICKER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn modal(shared: &Shared) -> Option<u32> {
    (sget(shared, scope::PICKER) >= 1.0 || SNAP_PICKER.load(Ordering::Relaxed)).then_some(PICKER)
}

// ---------------------------------------------------------------- the mouse

fn browse(shared: &Shared, slot: usize, title: &str, folders: bool, exts: &[&str], key: &str) {
    let start = niruaudio::preset::home()
        .map(|h| h.join("Music"))
        .unwrap_or_default();
    shared.request_browse(BrowseRequest {
        slot,
        start,
        exts: exts.iter().map(|e| e.to_string()).collect(),
        folders,
        title: title.into(),
        key: key.into(),
    });
}

const AUDIO_EXTS: &[&str] = &["wav", "flac", "ogg", "mp3", "aif", "aiff"];

fn open_picker(shared: &Shared, p: usize) {
    *PICK_PAD.lock().unwrap_or_else(|e| e.into_inner()) = p;
    sset(shared, scope::PICKER, 1.0);
    shared.wake();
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
        MouseEvent::Up => {
            let held = MOUSE_HELD.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(p) = held {
                hold(shared, p, 0.0);
                return true;
            }
            false
        }
        MouseEvent::Drag => false,
        MouseEvent::Wheel { .. } => false,
        MouseEvent::Down { button, double, .. } => {
            let Some(h) = hit else {
                if id == PICKER {
                    return true;
                }
                return false;
            };
            click(id, h, button, double, y, r, shared);
            true
        }
    }
}

fn click(id: u32, h: Hit, button: u8, double: bool, y: f32, r: R, shared: &Shared) {
    match h {
        Hit::Cell => {
            let p = (id - CELL) as usize;
            select(shared, p);
            if button == 3 || source(shared, p) == SRC_EMPTY {
                open_picker(shared, p);
                return;
            }
            if double {
                sset(shared, scope::PAGE, pad_page(p) as f32);
                return;
            }
            // Lower on the pad is softer.
            let vel = (1.15 - 0.55 * ((y - r.y) / r.h)).clamp(0.3, 1.0);
            *MOUSE_HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
            hold(shared, p, vel);
        }
        Hit::Audition => {
            let p = current_pad(shared);
            *MOUSE_HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
            hold(shared, p, 0.85);
        }
        Hit::PadButton(p) => select(shared, p),
        Hit::Source => open_picker(shared, current_pad(shared)),
        Hit::Learn => {
            let p = current_pad(shared);
            let on = learning(shared) == Some(p);
            sset(shared, scope::LEARN, if on { 0.0 } else { (p + 1) as f32 });
            shared.set_status(if on {
                "Learn cancelled"
            } else {
                "Play the key for this pad"
            });
        }
        Hit::Layer(l) => {
            let p = current_pad(shared);
            browse(
                shared,
                str_slot(p, l),
                &format!("A sound for pad {} layer {}", p + 1, l + 1),
                false,
                AUDIO_EXTS,
                "samples",
            );
        }
        Hit::ClearLayer(l) => {
            let p = current_pad(shared);
            // The layers after it move up.
            let mut files: Vec<String> =
                (0..LAYERS).map(|k| shared.string(str_slot(p, k))).collect();
            if l < files.len() {
                files.remove(l);
                files.push(String::new());
            }
            for (k, f) in files.iter().enumerate() {
                shared.set_string(str_slot(p, k), f);
            }
            shared.mark_dirty();
        }
        Hit::Waveform => {
            let p = current_pad(shared);
            *MOUSE_HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
            hold(shared, p, 0.85);
        }
        Hit::Pick(src) => {
            let p = *PICK_PAD.lock().unwrap_or_else(|e| e.into_inner());
            edit(shared, pp(p, P_SOURCE), src as f32);
            sset(shared, scope::PICKER, 0.0);
            if src == SRC_SAMPLE && shared.string(str_slot(p, 0)).is_empty() {
                browse(
                    shared,
                    str_slot(p, 0),
                    &format!("A sound for pad {}", p + 1),
                    false,
                    AUDIO_EXTS,
                    "samples",
                );
            } else if src != SRC_EMPTY {
                // Let it be heard.
                *MOUSE_HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
                hold(shared, p, 0.85);
            }
        }
        Hit::Close => sset(shared, scope::PICKER, 0.0),
        Hit::LoadKit => browse(
            shared,
            STR_KIT_LOAD,
            "Choose a kit (a folder or its kit file)",
            true,
            &[kit::KIT_EXT],
            "kits",
        ),
        Hit::SaveKit => browse(
            shared,
            STR_KIT_SAVE,
            "Choose a folder for the kit and its sounds",
            true,
            &[],
            "kits",
        ),
        Hit::FindMissing => start_find(shared, None),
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
        Hit::Play => niruapp::act(niruapp::AppAction::Play),
        Hit::Record => niruapp::act(niruapp::AppAction::Record),
        Hit::Fullscreen => niruapp::act(niruapp::AppAction::Fullscreen),
    }
    shared.wake();
}

// ---------------------------------------------------------------- files

/// Files dropped on the editor: onto the pad under them (the KIT page) or
/// the pad the PAD page shows; several files become its layers.
fn take_drops(shared: &Shared) {
    for d in shared.take_drops() {
        let files: Vec<String> = d
            .paths
            .iter()
            .filter(|p| niruaudio::audiofile::is_audio(p))
            .map(|p| p.to_string_lossy().into_owned())
            .take(LAYERS)
            .collect();
        if files.is_empty() {
            if let Some(dir) = d.paths.iter().find(|p| kit::kit_file(p).is_some()) {
                load_kit(shared, dir);
            } else {
                shared.set_status("Only WAV, FLAC, OGG, MP3 or AIFF files");
            }
            continue;
        }
        let p = if page(shared) == PAGE_KIT as usize {
            (0..PADS)
                .find(|&p| layout::cell(p).contains(d.x, d.y))
                .unwrap_or_else(|| selected(shared))
        } else {
            current_pad(shared)
        };
        assign(shared, p, &files);
        select(shared, p);
    }
}

/// Pad `p` plays `files` (its layers).
fn assign(shared: &Shared, p: usize, files: &[String]) {
    for l in 0..LAYERS {
        shared.set_string(str_slot(p, l), files.get(l).map_or("", |s| s.as_str()));
    }
    edit(shared, pp(p, P_SOURCE), SRC_SAMPLE as f32);
    remember_files(shared);
    let n = files.len();
    shared.set_status(&if n > 1 {
        format!("Pad {}: {n} layers", p + 1)
    } else {
        format!(
            "Pad {}: {}",
            p + 1,
            niruaudio::samplekit::auto_name(&files[0], false).unwrap_or_default()
        )
    });
    shared.mark_dirty();
}

fn remember_files(shared: &Shared) {
    let now: [String; PADS] = std::array::from_fn(|p| shared.string(str_slot(p, 0)));
    *SEEN_FILES.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
}

/// A pad whose first file the file browser just set becomes a sample
/// pad; the kit requests (load, save, find in) are taken.
fn watch_files(shared: &Shared) {
    let now: [String; PADS] = std::array::from_fn(|p| shared.string(str_slot(p, 0)));
    {
        let mut seen = SEEN_FILES.lock().unwrap_or_else(|e| e.into_inner());
        match seen.as_ref() {
            None => *seen = Some(now.clone()),
            Some(old) => {
                for p in 0..PADS {
                    if now[p] != old[p] && !now[p].is_empty() && source(shared, p) != SRC_SAMPLE {
                        edit(shared, pp(p, P_SOURCE), SRC_SAMPLE as f32);
                    }
                }
                *seen = Some(now);
            }
        }
    }
    let take = |slot: usize| {
        let s = shared.string(slot);
        if !s.is_empty() {
            shared.set_string(slot, "");
        }
        s
    };
    let load = take(STR_KIT_LOAD);
    if !load.is_empty() {
        load_kit(shared, &PathBuf::from(load));
    }
    let save = take(STR_KIT_SAVE);
    if !save.is_empty() {
        start_save(shared, PathBuf::from(save));
    }
    let find = take(STR_FIND);
    if !find.is_empty() {
        start_find(shared, Some(PathBuf::from(find)));
    }
}

fn load_kit(shared: &Shared, path: &std::path::Path) {
    match kit::read_kit(path) {
        Ok(k) => {
            kit::apply(shared, &k, true);
            remember_files(shared);
            shared.set_status(&format!("Kit {} loaded", k.name));
        }
        Err(e) => shared.set_status(&format!("Could not read the kit: {e}")),
    }
}

fn start_save(shared: &Shared, dir: PathBuf) {
    let name = {
        let n = shared.preset_name();
        if n.trim().is_empty() {
            "My Kit".to_string()
        } else {
            n
        }
    };
    let values = shared.snapshot();
    let files = kit::pad_files(shared);
    *BUSY.lock().unwrap_or_else(|e| e.into_inner()) = "Saving the kit...".into();
    std::thread::spawn(move || {
        let res = kit::save_kit(&dir, &name, &values, &files);
        *WORK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Work::Saved(res));
    });
}

fn start_find(shared: &Shared, extra: Option<PathBuf>) {
    let miss = kit::missing(shared);
    if miss.is_empty() {
        shared.set_status("No sample is missing");
        return;
    }
    let roots = kit::find_roots(&miss, extra.as_deref());
    *BUSY.lock().unwrap_or_else(|e| e.into_inner()) = "Looking for the missing samples...".into();
    std::thread::spawn(move || {
        let found = niruaudio::samplekit::find_again(&miss, &roots);
        *WORK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Work::Found(found, miss.len()));
    });
}

fn take_work(shared: &Shared) {
    let w = WORK.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(w) = w else { return };
    BUSY.lock().unwrap_or_else(|e| e.into_inner()).clear();
    match w {
        Work::Saved(Ok(s)) => {
            for (slot, path) in &s.slots {
                shared.set_string(*slot, path);
            }
            remember_files(shared);
            shared.mark_dirty();
            shared.set_status(&if s.failed.is_empty() {
                format!("Kit saved with {} sounds", s.copied)
            } else {
                format!("Kit saved; {} sounds were not found", s.failed.len())
            });
        }
        Work::Saved(Err(e)) => shared.set_status(&format!("Could not save the kit: {e}")),
        Work::Found(found, total) => {
            for (slot, path) in &found {
                shared.set_string(*slot, path);
            }
            if !found.is_empty() {
                shared.mark_dirty();
            }
            remember_files(shared);
            shared.set_status(&if found.len() == total {
                format!("Found all {total} missing samples")
            } else if found.is_empty() {
                "Not found: choose a folder to look in from the PAD page's layer row".to_string()
            } else {
                format!("Found {} of {total} missing samples", found.len())
            });
        }
    }
}

// ---------------------------------------------------------------- keys

pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    if ev.key == Some(Key::Escape) {
        if sget(shared, scope::PICKER) >= 1.0 {
            sset(shared, scope::PICKER, 0.0);
            return true;
        }
        if learning(shared).is_some() {
            sset(shared, scope::LEARN, 0.0);
            return true;
        }
        return false;
    }
    if ev.ctrl || ev.alt || !STANDALONE.load(Ordering::Acquire) || shared.text_focused() {
        return false;
    }
    let base =
        char::from_u32(if ev.base != 0 { ev.base } else { ev.sym }).map(|c| c.to_ascii_lowercase());
    if let Some(p) = base.and_then(|c| KEYS_PLAY.iter().position(|k| *k == c)) {
        let mut held = KEY_HELD.lock().unwrap_or_else(|e| e.into_inner());
        if !held[p] {
            held[p] = true;
            hold(shared, p, if ev.shift { 1.0 } else { 0.8 });
        }
        return true;
    }
    false
}

pub fn key_up(sym: u32, shared: &Shared) {
    let mut held = KEY_HELD.lock().unwrap_or_else(|e| e.into_inner());
    if sym == KEYS_ALL_UP {
        for (p, h) in held.iter_mut().enumerate() {
            if *h {
                *h = false;
                hold(shared, p, 0.0);
            }
        }
        return;
    }
    let c = char::from_u32(sym).map(|c| c.to_ascii_lowercase());
    if let Some(p) = c.and_then(|c| KEYS_PLAY.iter().position(|k| *k == c)) {
        if held[p] {
            held[p] = false;
            hold(shared, p, 0.0);
        }
    }
}

// ---------------------------------------------------------------- help

pub fn help(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    // The editor gives the point inside the display (`Plugin::display_mouse`);
    // the spots are laid out in editor coordinates, like the drawing.
    let (x, y) = (x + r.x, y + r.y);
    if id == KEYS {
        return Some(
            "The keys that play the pads (middle C, 60, is C3 here); lit while a pad sounds".into(),
        );
    }
    let h = hit_at(id, x, y, r, shared)?;
    Some(match h {
        Hit::Cell => {
            let p = (id - CELL) as usize;
            if source(shared, p) == SRC_EMPTY {
                "Click to choose a sound, or drop a file on the pad".into()
            } else {
                format!("Click to hear (lower is softer); double-click to edit; right-click to change. Plays on {}", key_text(pad_key(shared, p)))
            }
        }
        Hit::LoadKit => "Open a kit folder saved with Save kit".into(),
        Hit::SaveKit => "Save the kit as a folder with a copy of its sounds".into(),
        Hit::FindMissing => "Look for moved samples by name, size and content".into(),
        Hit::PadButton(p) => format!("Edit pad {}", p + 1),
        Hit::Source => "Choose the pad's sound".into(),
        Hit::Learn => "Then play a key: the pad answers to it".into(),
        Hit::Audition => "Hear the pad".into(),
        Hit::Layer(_) => "Choose a file for this layer (a missing one: relink it)".into(),
        Hit::ClearLayer(_) => "Remove this layer".into(),
        Hit::Waveform => "Click to hear the pad".into(),
        Hit::Pick(src) => match src {
            SRC_EMPTY => "No sound: the pad is free".into(),
            SRC_SAMPLE => "Your own file".into(),
            s => MODEL_HELP[s - SRC_FIRST_MODEL].into(),
        },
        Hit::Close => "Close (Esc)".into(),
        Hit::Device(_) => "Play through this output".into(),
        Hit::Midi(_) => "Listen to this MIDI input".into(),
        Hit::Buffer(_) => "Smaller is quicker to answer, larger is safer".into(),
        Hit::Advanced => "Show every audio device".into(),
        Hit::ChannelDown | Hit::ChannelUp => "Listen to one MIDI channel, or all".into(),
        Hit::Clock => "Follow a MIDI clock's tempo for the repeats".into(),
        Hit::Play => "Play or stop: with Sync on, every app together".into(),
        Hit::Sync => "NIRU SYNC: one tempo and beat with the other apps".into(),
        Hit::SyncLan => "Also sync with apps on the local network".into(),
        Hit::ClockOut => "MIDI clock to hardware: off, while leading, always".into(),
        Hit::Record => "Record what you play to a WAV file".into(),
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
            let mut p = Probe::new::<crate::NiruPulse>(s);
            let mut checked = 0;
            for (id, rect, page) in p.displays() {
                if page == MODAL_PAGE {
                    // The sound picker, opened as a pad's source does.
                    sset(&p.shared, scope::PICKER, 1.0);
                } else if page != ALL_PAGES {
                    sset(&p.shared, scope::PICKER, 0.0);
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
        }
    }
}

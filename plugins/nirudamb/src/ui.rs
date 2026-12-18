//! The editor's own drawing: the wooden console (MIX page), the voice
//! buttons and notes of the channel pages, the scenes and set list, MIDI
//! learn, and the standalone app's LIVE and SETUP pages.
//!
//! The console is an original design: dark wood cheeks either side of a
//! matte black panel, six channel strips (name plate, LED ladder, fader,
//! mute and solo), the master section (Darkness, the master fader and
//! meters) and a row of eight scene keys. It stays black in every theme;
//! the theme gives the lamps and the accent.
use crate::damb::{self, scope, Damb, KS_NAMES};
use crate::live::{self, sets_dir};
use crate::params::*;
use crate::ui2;
use crate::{PAGE_LIVE, PAGE_MIX, PAGE_SCENES, SCOPE_PAGE};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{self, MouseEvent};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{BrowseRequest, Gesture, Shared};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

pub const MIX: u32 = 1;
pub const CHEEK_L: u32 = 2;
pub const CHEEK_R: u32 = 3;
pub const SCENES: u32 = 4;
pub const LEARN: u32 = 5;
pub const MASTER_INFO: u32 = 6;
pub const LIVE: u32 = 7;
pub const SETUP: u32 = 8;
pub const VOICE: u32 = 10;
pub const CH_INFO: u32 = 20;

// The console's own colours (the same in every theme).
const PANEL_TOP: Rgb = Rgb(27, 26, 26);
const PANEL_BOT: Rgb = Rgb(14, 14, 15);
pub(crate) const INK: Rgb = Rgb(218, 207, 186);
pub(crate) const INK_DIM: Rgb = Rgb(132, 124, 110);
pub(crate) const SLOT: Rgb = Rgb(5, 5, 6);
const WOOD_A: Rgb = Rgb(70, 42, 24);
const WOOD_B: Rgb = Rgb(36, 20, 11);
pub(crate) const RED: Rgb = Rgb(214, 64, 48);
pub(crate) const GREEN: Rgb = Rgb(110, 200, 96);
pub(crate) const AMBER: Rgb = Rgb(236, 170, 60);

/// Key names for the keyswitch zone at its default place (C-1).
pub static NOTE_NAMES: [(u8, &str); KS_KEYS] = {
    let mut t = [(0u8, ""); KS_KEYS];
    let mut i = 0;
    while i < KS_KEYS {
        t[i] = (i as u8, KS_NAMES[i]);
        i += 1;
    }
    t
};

// ---------------------------------------------------------------- the app

/// What the standalone app shows on its LIVE and SETUP pages.
#[derive(Clone, Default)]
pub struct AppState {
    pub audio: String,
    pub devices: Vec<String>,
    pub device: usize,
    /// Output devices left out of `devices` (raw hw: and HDMI) until
    /// ADVANCED is on.
    pub devices_hidden: usize,
    pub advanced: bool,
    pub buffers: Vec<u32>,
    pub buffer: usize,
    /// The MIDI routing table: one row per device (connected ones first,
    /// then remembered ones that are not plugged in).
    pub midi_routes: Vec<crate::routing::RouteRow>,
    /// No ALSA sequencer: no MIDI at all.
    pub midi_missing: bool,
    /// Started with `--midi none`: no device is heard (each row shows off).
    pub midi_off: bool,
    /// Audio inputs: entry 0 is "No input".
    pub inputs: Vec<String>,
    pub input: usize,
    /// An index into `INPUT_MODES`.
    pub input_mode: usize,
    /// The input's peak level (linear), whether it delivers, its name.
    pub input_level: f32,
    pub input_alive: bool,
    pub input_name: String,
    pub midi_channel: String,
    pub recording: bool,
    pub record_info: String,
    pub clock_in: bool,
    /// The time signature the app plays in, e.g. "4/4" (`METERS`).
    pub meter: String,
    pub fullscreen: bool,
    pub xruns: u64,
    pub status: String,
    /// 0.21 stems: RECORD records every channel, PULSE and the FX return
    /// too (SETUP), as 32-bit float (else 24-bit).
    pub stems: bool,
    pub stem_float: bool,
    /// NIRU SYNC (0.31): on (AUTO), over the LAN, the line ("LEAD 72
    /// BPM", "FOLLOW 72 BPM · BAR 3.2", "SYNC OFF"), MIDI clock out
    /// ("OFF", "LEADER", "ALWAYS") and whether this app sends it now.
    pub sync: bool,
    pub sync_lan: bool,
    pub sync_line: String,
    pub sync_lead: bool,
    pub clock_out: String,
    pub clock_sending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppAction {
    Device(usize),
    /// SETUP's ADVANCED: list every output device.
    Advanced,
    Buffer(usize),
    /// Toggle a routing bit of a MIDI device (a row of
    /// `AppState::midi_routes`): 0..5 channels, 6 global, 7 on/off.
    Route {
        device: usize,
        bit: u8,
    },
    /// Pick the audio input (an index into `AppState::inputs`).
    Input(usize),
    /// How the input's channels are taken (an index into `INPUT_MODES`).
    InputMode(usize),
    MidiChannel,
    Record,
    Panic,
    Tap,
    ClockIn,
    Fullscreen,
    /// The next time signature in `METERS` (the LIVE page).
    Meter,
    /// SETUP: record stems on or off, and their format.
    Stems,
    StemFormat,
    /// NIRU SYNC on or off, over the LAN on or off, MIDI clock out mode.
    Sync,
    SyncLan,
    ClockOut,
}

/// The time signatures the app offers, in the order a click steps them.
pub const METERS: [(u32, u32); 7] = [(4, 4), (3, 4), (5, 4), (6, 8), (7, 8), (2, 4), (12, 8)];

/// "3/4" as (3, 4), when it is one of `METERS`.
pub fn parse_meter(text: &str) -> Option<(u32, u32)> {
    let (a, b) = text.trim().split_once('/')?;
    let m = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    METERS.contains(&m).then_some(m)
}

/// The time signature after `m` in `METERS`.
pub fn next_meter(m: (u32, u32)) -> (u32, u32) {
    let i = METERS.iter().position(|x| *x == m).map_or(0, |i| i + 1);
    METERS[i % METERS.len()]
}

pub trait AppHooks: Send + Sync {
    fn state(&self) -> AppState;
    fn act(&self, a: AppAction);
}

pub static APP: OnceLock<Box<dyn AppHooks>> = OnceLock::new();

/// The capture modes on the SETUP page, in `CaptureMode` order.
pub const INPUT_MODES: [&str; 4] = ["STEREO", "MONO", "LEFT", "RIGHT"];

#[path = "ui_setup.rs"]
mod setup;
pub(crate) use setup::{
    draw_route_table, look as setup_look, route_table_click, route_table_help, table_cell, TABLE_H,
};
#[cfg(test)]
pub(crate) use setup::{route_cell, setup_layout};

// ---------------------------------------------------------------- helpers

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    a.mix(b, t)
}

/// Text on a baseline at `y`.
pub(crate) fn txt(c: &mut Canvas, x: f32, y: f32, size: f32, align: Align, col: Rgb, text: &str) {
    c.text(Face::Sans, size, x, y - size * 0.78, align, col, 1.0, text);
}

pub(crate) fn mono(c: &mut Canvas, x: f32, y: f32, size: f32, align: Align, col: Rgb, text: &str) {
    c.text(Face::Mono, size, x, y - size * 0.78, align, col, 1.0, text);
}

/// A small console key: dark cap, lit in a colour when on.
pub(crate) fn key_cap(c: &mut Canvas, r: R, lit: Option<Rgb>, label: &str, size: f32) {
    c.rrect(r.grow(1.0), 3.5, Rgb::BLACK, 0.8);
    match lit {
        Some(col) => {
            c.gradient(
                r,
                3.0,
                mix(col, Rgb::WHITE, 0.15),
                mix(col, Rgb::BLACK, 0.25),
            );
            c.rect(
                R::new(r.x + 3.0, r.y + 1.0, r.w - 6.0, 1.0),
                Rgb::WHITE,
                0.35,
            );
            txt(
                c,
                r.cx(),
                r.cy() + size * 0.36,
                size,
                Align::Center,
                Rgb(20, 16, 12),
                label,
            );
        }
        None => {
            c.gradient(r, 3.0, Rgb(52, 50, 48), Rgb(30, 29, 28));
            c.rect(
                R::new(r.x + 3.0, r.y + 1.0, r.w - 6.0, 1.0),
                Rgb::WHITE,
                0.10,
            );
            txt(
                c,
                r.cx(),
                r.cy() + size * 0.36,
                size,
                Align::Center,
                INK,
                label,
            );
        }
    }
}

fn wood(c: &mut Canvas, r: R, seed: u32) {
    c.gradient(r, 0.0, WOOD_A, WOOD_B);
    // Grain: long wavy lines, a deterministic pattern.
    let mut h = seed.wrapping_mul(2_654_435_761);
    let mut next = || {
        h ^= h << 13;
        h ^= h >> 17;
        h ^= h << 5;
        (h % 10_000) as f32 / 10_000.0
    };
    let lines = (r.w / 2.2) as usize;
    for i in 0..lines {
        let x0 = r.x + (i as f32 + next()) * r.w / lines as f32;
        let amp = 0.6 + 1.4 * next();
        let phase = next() * 6.0;
        let dark = next() < 0.5;
        let mut pts = Vec::with_capacity(24);
        for k in 0..=23 {
            let y = r.y + r.h * k as f32 / 23.0;
            pts.push((x0 + amp * (phase + y * 0.021).sin(), y));
        }
        let col = if dark {
            Rgb(20, 10, 5)
        } else {
            Rgb(110, 70, 40)
        };
        c.polyline(&pts, col, 0.18 + 0.2 * next(), 0.8);
    }
    // A knot or two.
    let ky = r.y + r.h * (0.2 + 0.6 * next());
    c.ring(r.cx(), ky, r.w * 0.18, Rgb(26, 13, 6), 0.35, 1.2);
    // Polish: a soft highlight down the middle and dark edges.
    c.rect(
        R::new(r.x + r.w * 0.35, r.y, r.w * 0.12, r.h),
        Rgb::WHITE,
        0.05,
    );
    c.rect(R::new(r.x, r.y, 1.5, r.h), Rgb::BLACK, 0.5);
    c.rect(R::new(r.right() - 1.5, r.y, 1.5, r.h), Rgb::BLACK, 0.5);
    // Brass screws.
    for y in [r.y + 18.0, r.bottom() - 18.0] {
        c.circle(r.cx(), y, 3.4, Rgb(150, 120, 70), 1.0);
        c.line(r.cx() - 2.4, y, r.cx() + 2.4, y, Rgb(70, 50, 25), 1.0, 1.0);
    }
}

fn panel(c: &mut Canvas, r: R) {
    c.gradient(r, 0.0, PANEL_TOP, PANEL_BOT);
    // A fine matte speckle.
    let mut h = 0x9e37_79b9u32;
    for _ in 0..(r.w * r.h / 90.0) as usize {
        h ^= h << 13;
        h ^= h >> 17;
        h ^= h << 5;
        let x = r.x + (h % 10_000) as f32 / 10_000.0 * r.w;
        let y = r.y + ((h >> 14) % 10_000) as f32 / 10_000.0 * r.h;
        c.rect(R::new(x, y, 1.0, 1.0), Rgb::WHITE, 0.025);
    }
}

fn source_name(v: &[f32], c: usize) -> (&'static str, &'static str) {
    let s = (v[ch(c, C_SOURCE)] as usize).min(SOURCES.len() - 1);
    let vo = (v[ch(c, C_VOICE)] as usize).min(5);
    (SOURCES[s], VOICE_NAMES[s][vo])
}

pub(crate) fn edit(shared: &Shared, id: usize, v: f32) {
    shared.edit(id, v, Gesture::Single);
}

fn page(shared: &Shared) -> u8 {
    shared
        .scope
        .get(SCOPE_PAGE)
        .map(|s| s.get() as u8)
        .unwrap_or(0)
}

fn set_page(shared: &Shared, p: u8) {
    if let Some(s) = shared.scope.get(SCOPE_PAGE) {
        s.set(p as f32);
    }
}

pub(crate) fn meter_db(rms: f32) -> f32 {
    20.0 * rms.max(1e-6).log10()
}

fn names(shared: &Shared) -> (Vec<String>, String) {
    match live::handoff_for(shared) {
        Some(h) => (
            h.names.lock().map(|n| n.clone()).unwrap_or_default(),
            h.set_name.lock().map(|n| n.clone()).unwrap_or_default(),
        ),
        None => (Vec::new(), String::new()),
    }
}

/// The playing patch's place in the bank: the Patch parameter, or where
/// the loaded preset's name is when it was chosen from the preset menu.
fn current(shared: &Shared, nm: &[String]) -> usize {
    let p = shared.get(PATCH) as usize;
    let name = shared.preset_name();
    if nm.get(p).is_some_and(|n| *n == name) {
        return p;
    }
    nm.iter().position(|n| *n == name).unwrap_or(p)
}

// ---------------------------------------------------------------- MIX layout

pub(crate) struct Strip {
    pub(crate) plate: R,
    /// The plate's way to the channel page (its number and arrow).
    pub(crate) open: R,
    pub(crate) ladder: R,
    pub(crate) fader: R,
    pub(crate) mute: R,
    pub(crate) solo: R,
    pub(crate) lamp: (f32, f32),
}

pub(crate) struct MixLayout {
    pub(crate) top: R,
    pub(crate) strips: [Strip; CHANNELS],
    /// PULSE, the seventh strip (its solo key is PLAY).
    pub(crate) pulse: Strip,
    pub(crate) master: R,
    pub(crate) dark: (f32, f32, f32),
    pub(crate) mfader: R,
    pub(crate) mladder: R,
    pub(crate) scenes: [R; 8],
    pub(crate) prev: R,
    pub(crate) next: R,
    /// STORE: the next scene clicked stores (no right-click needed).
    pub(crate) store: R,
    pub(crate) keymap: R,
}

/// A MIX strip's width (seven strips and the master).
const STRIP_W: f32 = 98.0;

pub(crate) fn mix_layout(r: R) -> MixLayout {
    let top = R::new(r.x + 10.0, r.y + 6.0, r.w - 20.0, 36.0);
    let sx = r.x + 12.0;
    let sw = STRIP_W;
    let sy = r.y + 50.0;
    let strip = |i: usize| {
        let x = sx + i as f32 * (sw + 5.0);
        Strip {
            plate: R::new(x, sy, sw, 42.0),
            open: R::new(x, sy, 20.0, 42.0),
            ladder: R::new(x + 12.0, sy + 58.0, 10.0, 170.0),
            fader: R::new(x + 34.0, sy + 50.0, 40.0, 186.0),
            mute: R::new(x + 4.0, sy + 252.0, 43.0, 26.0),
            solo: R::new(x + 51.0, sy + 252.0, 43.0, 26.0),
            lamp: (x + sw - 9.0, sy + 9.0),
        }
    };
    let strips = std::array::from_fn(strip);
    let pulse = strip(CHANNELS);
    let mx = sx + 7.0 * (sw + 5.0) + 3.0;
    let master = R::new(mx, sy, r.right() - 12.0 - mx, 278.0);
    let dark = (master.cx(), sy + 72.0, 62.0);
    let mfader = R::new(master.x + 30.0, sy + 132.0, 40.0, 122.0);
    let mladder = R::new(master.x + 96.0, sy + 138.0, 24.0, 110.0);
    let keymap = R::new(r.x + 12.0, sy + 288.0, r.w - 24.0, 70.0);
    let sc_y = r.bottom() - 48.0;
    let sc_x = r.x + 146.0;
    let sc_w = (r.right() - 82.0 - sc_x - 7.0 * 8.0) / 8.0;
    let scenes = std::array::from_fn(|i| R::new(sc_x + i as f32 * (sc_w + 8.0), sc_y, sc_w, 40.0));
    MixLayout {
        top,
        strips,
        pulse,
        master,
        dark,
        mfader,
        mladder,
        scenes,
        prev: R::new(r.x + 12.0, sc_y, 60.0, 40.0),
        next: R::new(r.right() - 72.0, sc_y, 60.0, 40.0),
        store: R::new(r.x + 78.0, sc_y, 60.0, 40.0),
        keymap,
    }
}

pub(crate) fn fader_cap(f: R, n: f32) -> R {
    let travel = f.h - 30.0;
    R::new(f.x + 4.0, f.y + (1.0 - n) * travel, f.w - 8.0, 30.0)
}

fn draw_fader_slot(c: &mut Canvas, f: R, marks: &[(f32, &str)], p: &niruaudio::param::ParamInfo) {
    let slot = R::new(f.cx() - 2.5, f.y + 12.0, 5.0, f.h - 24.0);
    c.rrect(slot, 2.5, SLOT, 1.0);
    c.rect(R::new(slot.right(), slot.y, 1.0, slot.h), Rgb::WHITE, 0.08);
    let travel = f.h - 30.0;
    for (db, label) in marks {
        let n = p.to_normalized(*db);
        let y = f.y + 15.0 + (1.0 - n) * travel;
        c.line(f.right() - 2.0, y, f.right() + 4.0, y, INK_DIM, 0.9, 1.0);
        if !label.is_empty() {
            mono(
                c,
                f.right() + 6.0,
                y + 3.0,
                7.5,
                Align::Left,
                INK_DIM,
                label,
            );
        }
    }
}

pub(crate) fn draw_cap(c: &mut Canvas, cap: R, hot: bool) {
    c.rrect(cap.grow(1.5), 3.0, Rgb::BLACK, 0.7);
    c.gradient(cap, 2.5, Rgb(196, 190, 180), Rgb(110, 104, 96));
    c.rect(
        R::new(cap.x, cap.cy() - 1.0, cap.w, 2.0),
        Rgb(20, 20, 20),
        0.9,
    );
    for k in [-8.0, -4.0, 4.0, 8.0] {
        c.rect(
            R::new(cap.x + 3.0, cap.cy() + k, cap.w - 6.0, 1.0),
            Rgb(60, 58, 54),
            0.6,
        );
    }
    if hot {
        c.rrect_stroke(cap.grow(1.0), 3.0, AMBER, 0.8, 1.2);
    }
}

pub(crate) fn ladder(c: &mut Canvas, r: R, db: f32, peak_db: f32, pal: &Palette) {
    let n = 14;
    let gap = 2.0;
    let h = (r.h - gap * (n - 1) as f32) / n as f32;
    for k in 0..n {
        // k = 0 at the bottom: -54 dB .. +0 dB in steps.
        let at = -54.0 + 54.0 * k as f32 / (n - 1) as f32;
        let y = r.bottom() - (k + 1) as f32 * h - k as f32 * gap;
        let col = if k >= n - 1 {
            RED
        } else if k >= n - 3 {
            AMBER
        } else {
            mix(GREEN, pal.accent, 0.25)
        };
        let on = db >= at;
        let pk = (peak_db - at).abs() < 54.0 / (n - 1) as f32 * 0.5 && peak_db > -54.0;
        c.rrect(
            R::new(r.x, y, r.w, h),
            1.0,
            if on || pk {
                col
            } else {
                mix(col, Rgb::BLACK, 0.82)
            },
            1.0,
        );
        if on {
            c.rect(R::new(r.x - 2.0, y - 1.0, r.w + 4.0, h + 2.0), col, 0.12);
        }
    }
}

const FADER_MARKS: [(f32, &str); 7] = [
    (6.0, "+6"),
    (0.0, "0"),
    (-6.0, "-6"),
    (-12.0, "-12"),
    (-24.0, "-24"),
    (-40.0, "-40"),
    (-60.0, ""),
];

// ---------------------------------------------------------------- drawing

pub fn draw_background(id: u32, c: &mut Canvas, r: R, _pal: &Palette) {
    match id {
        CHEEK_L => wood(c, r, 7),
        CHEEK_R => wood(c, r, 13),
        MIX => {
            panel(c, r);
            let l = mix_layout(r);
            c.rrect(l.top, 4.0, SLOT, 0.9);
            for (i, s) in l.strips.iter().enumerate() {
                // A strip: a slightly raised module with a screw at each end.
                let m = R::new(s.plate.x - 2.0, s.plate.y - 4.0, s.plate.w + 4.0, 290.0);
                c.rrect(m, 5.0, Rgb::BLACK, 0.35);
                c.rrect_stroke(m, 5.0, Rgb::WHITE, 0.05, 1.0);
                for y in [m.y + 6.0, m.bottom() - 6.0] {
                    c.circle(m.right() - 7.0, y, 2.2, Rgb(80, 78, 74), 1.0);
                }
                draw_fader_slot(c, s.fader, &FADER_MARKS, &PARAMS[ch(i, C_LEVEL)]);
            }
            {
                let s = &l.pulse;
                let m = R::new(s.plate.x - 2.0, s.plate.y - 4.0, s.plate.w + 4.0, 290.0);
                c.rrect(m, 5.0, Rgb::BLACK, 0.45);
                c.rrect_stroke(m, 5.0, ui2::PULSE_COLOR, 0.18, 1.0);
                for y in [m.y + 6.0, m.bottom() - 6.0] {
                    c.circle(m.right() - 7.0, y, 2.2, Rgb(80, 78, 74), 1.0);
                }
                draw_fader_slot(c, s.fader, &FADER_MARKS, &PARAMS[P_LEVEL]);
            }
            let m = l.master;
            c.rrect(m.grow(2.0), 6.0, Rgb::BLACK, 0.35);
            c.rrect_stroke(m.grow(2.0), 6.0, AMBER, 0.12, 1.0);
            txt(c, m.cx(), m.y + 14.0, 10.0, Align::Center, INK, "DARKNESS");
            draw_fader_slot(c, l.mfader, &FADER_MARKS, &PARAMS[MASTER]);
            txt(
                c,
                l.mfader.cx(),
                l.mfader.bottom() + 14.0,
                8.5,
                Align::Center,
                INK_DIM,
                "MASTER",
            );
            mono(
                c,
                l.mladder.cx(),
                l.mladder.bottom() + 14.0,
                8.0,
                Align::Center,
                INK_DIM,
                "L  R",
            );
            txt(
                c,
                l.prev.cx(),
                l.prev.y - 6.0,
                8.0,
                Align::Center,
                INK_DIM,
                "PATCH",
            );
            txt(
                c,
                l.next.cx(),
                l.next.y - 6.0,
                8.0,
                Align::Center,
                INK_DIM,
                "PATCH",
            );
            txt(
                c,
                (l.scenes[0].x + l.scenes[7].right()) * 0.5,
                l.scenes[0].y - 6.0,
                8.0,
                Align::Center,
                INK_DIM,
                "SCENES",
            );
        }
        LIVE | SETUP | ui2::ROUTING => panel(c, r),
        _ => {}
    }
}

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    match id {
        ui2::HELP => ui2::draw_help(c, r, shared, pal),
        ui2::IN_INFO => ui2::draw_in_info(c, r, shared, pal),
        ui2::RS_INFO => ui2::draw_rs_info(c, r, shared, pal),
        ui2::ROUTING => ui2::draw_routing(c, r, shared, pal),
        crate::ui_pulse::PULSE => crate::ui_pulse::draw(c, r, shared, pal),
        crate::ui_kit::KIT => crate::ui_kit::draw(c, r, shared, pal),
        crate::ui_ritual::RITUAL => crate::ui_ritual::draw(c, r, shared, pal),
        i if crate::ui_memory::draw(i, c, r, shared, pal) => {}
        crate::ui_ritual::KEY_INFO => crate::ui_ritual::draw_key(c, r, shared, pal),
        MIX => draw_mix(c, r, shared, pal),
        SCENES => draw_scenes(c, r, shared, pal),
        LEARN => draw_learn(c, r, shared, pal),
        MASTER_INFO => draw_master_info(c, r, shared, pal),
        LIVE => draw_live(c, r, shared, pal),
        SETUP => setup::draw(c, r, shared, pal),
        i if (VOICE..VOICE + 6).contains(&i) => draw_voice(c, r, shared, pal, (i - VOICE) as usize),
        i if (CH_INFO..CH_INFO + 6).contains(&i) => {
            draw_ch_info(c, r, shared, pal, (i - CH_INFO) as usize)
        }
        _ => {}
    }
}

pub(crate) fn hot() -> Option<usize> {
    DRAG.lock().ok().and_then(|d| d.map(|d| d.0))
}

fn draw_mix(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let v = shared.snapshot();
    let l = mix_layout(r);
    let sc = &shared.scope;
    // A looper in use: its state between the channel's plate and its
    // fader.
    for (i, s) in l.strips.iter().enumerate() {
        let (w, col) = crate::ui_memory::loop_word(sc, &v, i);
        if w != "EMPTY" && !w.is_empty() {
            mono(
                c,
                s.plate.cx(),
                s.plate.bottom() + 6.0,
                8.0,
                Align::Center,
                col.unwrap_or(INK_DIM),
                &format!("LOOP {w}"),
            );
        }
    }
    // The top bar: patch, set position, scene, tempo.
    let (nm, set) = names(shared);
    let patch = current(shared, &nm);
    let cur = shared.preset_name();
    let next = nm.get(patch + 1).cloned().unwrap_or_default();
    let t = l.top;
    c.rrect(t, 4.0, SLOT, 1.0);
    let lcd = pal.lcd_on;
    c.retro(
        t.x + 12.0,
        t.y + 10.0,
        2.6,
        lcd,
        Some(pal.lcd_dim),
        &cur.to_uppercase(),
    );
    let pos = if nm.is_empty() {
        String::new()
    } else {
        format!(
            "{}  {}/{}",
            if set.is_empty() {
                "FACTORY".into()
            } else {
                set.to_uppercase()
            },
            patch + 1,
            nm.len()
        )
    };
    mono(
        c,
        t.right() - 12.0,
        t.y + 14.0,
        9.0,
        Align::Right,
        INK,
        &pos,
    );
    if !next.is_empty() {
        mono(
            c,
            t.right() - 12.0,
            t.y + 28.0,
            8.5,
            Align::Right,
            INK_DIM,
            &format!("NEXT: {}", next.to_uppercase()),
        );
    }
    let bpm = sc[scope::BPM].get();
    let morph = sc[scope::MORPH].get();
    mono(
        c,
        t.x + 470.0,
        t.y + 15.0,
        9.0,
        Align::Left,
        INK,
        &format!("SCENE {}   {:.0} BPM", v[SCENE] as usize + 1, bpm),
    );
    if morph < 0.999 {
        let to = sc[scope::MORPH_TO].get() as usize + 1;
        let bar = R::new(t.x + 470.0, t.y + 24.0, 150.0, 6.0);
        c.rrect(bar, 2.0, Rgb(40, 38, 36), 1.0);
        c.rrect(
            R::new(bar.x, bar.y, bar.w * morph, bar.h),
            2.0,
            pal.accent,
            1.0,
        );
        mono(
            c,
            bar.right() + 6.0,
            bar.y + 6.0,
            8.0,
            Align::Left,
            INK_DIM,
            &format!("TO {to}"),
        );
    }
    let hot_id = hot();
    for (i, s) in l.strips.iter().enumerate() {
        let (src, voice) = source_name(&v, i);
        let p = s.plate;
        let dim = if v[ch(i, C_MUTE)] > 0.5 { 0.45 } else { 0.0 };
        c.rrect(p, 3.0, mix(Rgb(226, 214, 190), Rgb(40, 38, 36), dim), 1.0);
        c.rrect_stroke(p, 3.0, Rgb(90, 80, 64), 1.0, 1.0);
        // The number and an arrow: the channel page. The name: the sound
        // list.
        c.rrect(s.open.grow(-2.0), 2.0, ui2::CH_COLORS[i], 0.85);
        mono(
            c,
            s.open.cx(),
            p.y + 16.0,
            10.0,
            Align::Center,
            Rgb(24, 18, 14),
            &format!("{}", i + 1),
        );
        let ay = p.y + 28.0;
        let ax = s.open.cx();
        c.polyline(
            &[(ax - 2.0, ay - 4.0), (ax + 2.5, ay), (ax - 2.0, ay + 4.0)],
            Rgb(24, 18, 14),
            0.9,
            1.4,
        );
        txt(
            c,
            p.x + 25.0,
            p.y + 17.0,
            11.0,
            Align::Left,
            Rgb(28, 22, 18),
            &src.to_uppercase(),
        );
        txt(
            c,
            p.x + 25.0,
            p.y + 33.0,
            9.5,
            Align::Left,
            Rgb(96, 80, 62),
            voice,
        );
        // A small fold: the name opens a list.
        let (fx, fy) = (p.right() - 10.0, p.bottom() - 9.0);
        c.polyline(
            &[(fx - 3.5, fy - 2.0), (fx, fy + 2.0), (fx + 3.5, fy - 2.0)],
            Rgb(96, 80, 62),
            0.9,
            1.2,
        );
        let b = scope::CH + i * scope::CH_STRIDE;
        let held = sc[b + 2].get() > 0.5;
        editor::lamp(c, s.lamp.0, s.lamp.1, 3.2, pal, held);
        let db = meter_db(sc[b].get());
        let pk = meter_db(sc[b + 1].get());
        ladder(c, s.ladder, db, pk, pal);
        let id = ch(i, C_LEVEL);
        let n = PARAMS[id].to_normalized(v[id]);
        draw_cap(c, fader_cap(s.fader, n), hot_id == Some(id));
        let level = PARAMS[id].format(v[id]);
        mono(
            c,
            s.fader.cx() - 6.0,
            s.fader.bottom() + 11.0,
            8.0,
            Align::Center,
            INK,
            &level,
        );
        let muted = v[ch(i, C_MUTE)] > 0.5;
        let solo = v[ch(i, C_SOLO)] > 0.5;
        key_cap(c, s.mute, muted.then_some(RED), "MUTE", 9.0);
        key_cap(c, s.solo, solo.then_some(AMBER), "SOLO", 9.0);
    }
    crate::ui_pulse::draw_strip(c, &l.pulse, &v, shared, pal, hot_id);
    // Master: Darkness, the master fader, the meters, the limiter lamp.
    let (dx, dy, ds) = l.dark;
    let p = &PARAMS[DARKNESS];
    editor::knob(
        c,
        dx,
        dy,
        ds,
        "",
        p.to_normalized(v[DARKNESS]),
        false,
        &p.format(v[DARKNESS]),
        pal,
        hot_id == Some(DARKNESS),
    );
    let n = PARAMS[MASTER].to_normalized(v[MASTER]);
    draw_cap(c, fader_cap(l.mfader, n), hot_id == Some(MASTER));
    mono(
        c,
        l.mfader.cx(),
        l.mfader.y - 4.0,
        8.0,
        Align::Center,
        INK,
        &PARAMS[MASTER].format(v[MASTER]),
    );
    let lad = l.mladder;
    ladder(
        c,
        R::new(lad.x, lad.y, 10.0, lad.h),
        meter_db(sc[scope::MASTER_L].get()),
        -100.0,
        pal,
    );
    ladder(
        c,
        R::new(lad.x + 14.0, lad.y, 10.0, lad.h),
        meter_db(sc[scope::MASTER_R].get()),
        -100.0,
        pal,
    );
    let red = sc[scope::REDUCTION].get();
    let lx = l.master.right() - 22.0;
    editor::lamp(c, lx, lad.y + 6.0, 3.2, pal, red > 0.5);
    mono(c, lx, lad.y + 22.0, 7.0, Align::Center, INK_DIM, "LIM");
    // Scenes.
    let cur_scene = v[SCENE] as usize;
    let to = sc[scope::MORPH_TO].get() as usize;
    for (i, s) in l.scenes.iter().enumerate() {
        let stored = shared.data_get(i * SCENE_WORDS) != 0;
        let lit = if i == cur_scene {
            Some(pal.accent)
        } else if morph < 0.999 && i == to {
            Some(mix(pal.accent, Rgb::BLACK, 0.4))
        } else {
            None
        };
        key_cap(c, *s, lit, &format!("{}", i + 1), 13.0);
        if stored {
            c.circle(
                s.right() - 7.0,
                s.y + 7.0,
                2.4,
                if lit.is_some() {
                    Rgb(30, 20, 10)
                } else {
                    GREEN
                },
                1.0,
            );
        }
    }
    key_cap(c, l.prev, None, "<", 14.0);
    key_cap(c, l.next, None, ">", 14.0);
    let armed = STORE_ARMED.load(Ordering::Relaxed);
    key_cap(c, l.store, armed.then_some(RED), "STORE", 10.0);
    ui2::draw_keymap(c, &ui2::keymap_layout(l.keymap), shared, pal);
    ui2::draw_picker(c, r, shared, pal);
}

/// STORE was clicked: the next scene clicked stores the mix.
static STORE_ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[allow(clippy::needless_range_loop)]
fn draw_voice(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, chn: usize) {
    let s = (shared.get(ch(chn, C_SOURCE)) as usize).min(SOURCES.len() - 1);
    let v = (shared.get(ch(chn, C_VOICE)) as usize).min(5);
    let w = (r.w - 5.0 * 6.0) / 6.0;
    for i in 0..6 {
        let b = R::new(r.x + i as f32 * (w + 6.0), r.y + 1.0, w, r.h - 2.0);
        editor::button(c, b, pal, false, i == v);
        let col = if i == v { pal.accent } else { pal.text };
        txt(
            c,
            b.cx(),
            b.cy() + 4.0,
            10.0,
            Align::Center,
            col,
            VOICE_NAMES[s][i],
        );
    }
}

fn draw_ch_info(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, chn: usize) {
    let v = shared.snapshot();
    let b = scope::CH + chn * scope::CH_STRIDE;
    let sc = &shared.scope;
    let lo = NOTE_NAMES_ALL[v[ch(chn, C_KEY_LO)] as usize];
    let hi = NOTE_NAMES_ALL[v[ch(chn, C_KEY_HI)] as usize];
    let play = PLAY_MODES[(v[ch(chn, C_PLAY)] as usize).min(2)];
    let held = sc[b + 2].get() as usize;
    let (src, voice) = source_name(&v, chn);
    let mut line = format!(
        "{src}: {voice}.  Plays {lo} to {hi}, {}.  {held} key{} sounding.",
        play.to_lowercase(),
        if held == 1 { "" } else { "s" }
    );
    if (v[ch(chn, C_SOURCE)] as usize) == SRC_SAMPLE && shared.string(STR_SAMPLE + chn).is_empty() {
        line += "  Choose a WAV file for the Sample source.";
    }
    // 0.23: the channel's sample is not where it was.
    let missing = (sc[scope::PAD_MISSING].get() as u32) >> (8 + chn) & 1 == 1;
    if missing {
        line += "  SAMPLE MISSING: G on the KIT page finds it again.";
    }
    txt(
        c,
        r.x + 4.0,
        r.y + 16.0,
        10.0,
        Align::Left,
        if missing { RED } else { pal.text },
        &line,
    );
    // Evolve: where the five walks are now.
    let labels = ["filter", "level", "pan", "drive", "tremor"];
    for k in 0..5 {
        let x = r.x + 4.0 + k as f32 * 120.0;
        let y = r.y + 30.0;
        let bar = R::new(x, y, 80.0, 6.0);
        c.rrect(bar, 2.0, pal.inset, 1.0);
        let e = sc[b + 3 + k].get();
        c.circle(bar.x + bar.w * e, bar.cy(), 3.5, pal.accent, 1.0);
        txt(c, x + 86.0, y + 7.0, 8.5, Align::Left, pal.label, labels[k]);
    }
}

/// Note names for all 128 keys.
const NOTE_NAMES_ALL: [&str; 128] = crate::names::NOTE_NAMES;

fn draw_master_info(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    let red = sc[scope::REDUCTION].get();
    let bpm = sc[scope::BPM].get();
    let tail = sc[scope::TAIL].get() > 0.5;
    let line = format!(
        "Tempo {bpm:.1} BPM.  Limiter {}.  {}",
        if red > 0.05 {
            format!("taking {red:.1} dB")
        } else {
            "idle".into()
        },
        if tail {
            "The last patch is ringing out."
        } else {
            "Darkness lowers the top, deepens the reverb and adds weight."
        }
    );
    txt(c, r.x + 4.0, r.y + 22.0, 10.0, Align::Left, pal.text, &line);
}

// ---------------------------------------------------------------- scenes, set list

pub(crate) struct ScenesLayout {
    pub(crate) cards: [R; 8],
    pub(crate) recall: [R; 8],
    pub(crate) store: [R; 8],
    pub(crate) clear: [R; 8],
    pub(crate) list: R,
    pub(crate) rows: usize,
    pub(crate) buttons: [R; 7],
}

const SET_BUTTONS: [&str; 7] = [
    "OPEN SET", "NEW SET", "ADD THIS", "REMOVE", "UP", "DOWN", "FACTORY",
];

pub(crate) fn scenes_layout(r: R) -> ScenesLayout {
    let cw = (r.w - 3.0 * 8.0) / 4.0;
    let cards: [R; 8] = std::array::from_fn(|i| {
        R::new(
            r.x + (i % 4) as f32 * (cw + 8.0),
            r.y + 22.0 + (i / 4) as f32 * 78.0,
            cw,
            70.0,
        )
    });
    let recall = std::array::from_fn(|i| {
        let c = cards[i];
        R::new(c.x + 6.0, c.bottom() - 28.0, (c.w - 18.0) * 0.4, 22.0)
    });
    let store = std::array::from_fn(|i| {
        let c = cards[i];
        let w = (c.w - 18.0) * 0.4;
        R::new(c.x + 12.0 + w, c.bottom() - 28.0, w, 22.0)
    });
    let clear = std::array::from_fn(|i| {
        let c = cards[i];
        R::new(
            c.right() - 6.0 - (c.w - 18.0) * 0.2,
            c.bottom() - 28.0,
            (c.w - 18.0) * 0.2,
            22.0,
        )
    });
    let list = R::new(r.x, r.y + 200.0, r.w, 210.0);
    let bw = (r.w - 6.0 * 6.0) / 7.0;
    let buttons =
        std::array::from_fn(|i| R::new(r.x + i as f32 * (bw + 6.0), r.bottom() - 30.0, bw, 26.0));
    ScenesLayout {
        cards,
        recall,
        store,
        clear,
        list,
        rows: 11,
        buttons,
    }
}

static LIST_TOP: Mutex<usize> = Mutex::new(0);

fn draw_scenes(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let l = scenes_layout(r);
    editor::label(c, r.x, r.y + 12.0, Align::Left, pal, "SCENES", 9.0);
    let cur = shared.get(SCENE) as usize;
    for i in 0..8 {
        let card = l.cards[i];
        let stored = shared.data_get(i * SCENE_WORDS) != 0;
        c.rrect(card, 4.0, pal.inset, 1.0);
        if i == cur {
            c.rrect_stroke(card, 4.0, pal.accent, 1.0, 1.5);
        }
        txt(
            c,
            card.x + 8.0,
            card.y + 17.0,
            11.0,
            Align::Left,
            pal.text,
            &format!("Scene {}", i + 1),
        );
        txt(
            c,
            card.right() - 8.0,
            card.y + 17.0,
            9.0,
            Align::Right,
            if stored { pal.accent } else { pal.label },
            if stored { "stored" } else { "empty" },
        );
        for (b, t) in [
            (l.recall[i], "MORPH"),
            (l.store[i], "STORE"),
            (l.clear[i], "X"),
        ] {
            editor::button(c, b, pal, false, false);
            txt(c, b.cx(), b.cy() + 4.0, 9.0, Align::Center, pal.text, t);
        }
    }
    // The set list.
    let (nm, set) = names(shared);
    let title = if shared.string(STR_SET).is_empty() {
        "SET LIST: FACTORY PATCHES (OPEN OR MAKE A SET)".to_string()
    } else {
        format!(
            "SET LIST: {}",
            if set.is_empty() {
                "UNTITLED".into()
            } else {
                set.to_uppercase()
            }
        )
    };
    editor::label(c, r.x, l.list.y - 14.0, Align::Left, pal, &title, 9.0);
    c.rrect(l.list, 4.0, pal.lcd_bg, 1.0);
    let patch = current(shared, &nm);
    let mut top = *LIST_TOP.lock().unwrap_or_else(|e| e.into_inner());
    if patch < top {
        top = patch;
    } else if patch >= top + l.rows {
        top = patch + 1 - l.rows;
    }
    *LIST_TOP.lock().unwrap_or_else(|e| e.into_inner()) = top;
    let rh = l.list.h / l.rows as f32;
    for (k, name) in nm.iter().enumerate().skip(top).take(l.rows) {
        let y = l.list.y + (k - top) as f32 * rh;
        if k == patch {
            c.rect(
                R::new(l.list.x + 2.0, y + 1.0, l.list.w - 4.0, rh - 2.0),
                pal.lcd_on,
                0.18,
            );
        }
        let col = if k == patch { pal.lcd_on } else { pal.lcd_dim };
        mono(
            c,
            l.list.x + 10.0,
            y + rh * 0.68,
            10.0,
            Align::Left,
            col,
            &format!("{:>3}  {}", k + 1, name),
        );
    }
    for (i, b) in l.buttons.iter().enumerate() {
        editor::button(c, *b, pal, false, false);
        txt(
            c,
            b.cx(),
            b.cy() + 4.0,
            9.0,
            Align::Center,
            pal.text,
            SET_BUTTONS[i],
        );
    }
}

// ---------------------------------------------------------------- MIDI learn

const LEARN_TARGETS: [(&str, u32); 5] = [
    ("NEXT PATCH", damb::LEARN_PATCH_NEXT),
    ("PREV PATCH", damb::LEARN_PATCH_BACK),
    ("NEXT SCENE", damb::LEARN_SCENE_NEXT),
    ("PREV SCENE", damb::LEARN_SCENE_BACK),
    ("PANIC", damb::LEARN_PANIC),
];

/// The control the user moved last (a learn target).
static LAST_TOUCHED: Mutex<(Vec<f32>, Option<usize>)> = Mutex::new((Vec::new(), None));

fn track_touched(shared: &Shared) {
    let now = shared.snapshot();
    let mut g = LAST_TOUCHED.lock().unwrap_or_else(|e| e.into_inner());
    if g.0.len() == now.len() {
        let moved =
            g.0.iter()
                .zip(now.iter())
                .enumerate()
                .filter(|(i, (a, b))| (*a - *b).abs() > 1e-6 && *i != PATCH && *i != SCENE)
                .map(|(i, _)| i)
                .next_back();
        if moved.is_some() {
            g.1 = moved;
        }
    }
    g.0 = now;
}

pub(crate) fn learn_layout(r: R) -> ([R; 6], R) {
    let w = (r.w - 2.0 * 4.0) / 3.0;
    let b = std::array::from_fn(|i| {
        R::new(
            r.x + (i % 3) as f32 * (w + 4.0),
            r.y + (i / 3) as f32 * 24.0,
            w,
            20.0,
        )
    });
    (b, R::new(r.x, r.y + 50.0, r.w, r.h - 50.0))
}

/// Actions learned on the LOOPS and DESCENT pages (a right-click).
const LEARN_EXTRA: [(&str, u32); 16] = [
    ("LOOP 1", damb::LEARN_LOOP),
    ("LOOP 2", damb::LEARN_LOOP + 1),
    ("LOOP 3", damb::LEARN_LOOP + 2),
    ("LOOP 4", damb::LEARN_LOOP + 3),
    ("LOOP 5", damb::LEARN_LOOP + 4),
    ("LOOP 6", damb::LEARN_LOOP + 5),
    ("CLEAR LOOP 1", damb::LEARN_LOOP_CLEAR),
    ("CLEAR LOOP 2", damb::LEARN_LOOP_CLEAR + 1),
    ("CLEAR LOOP 3", damb::LEARN_LOOP_CLEAR + 2),
    ("CLEAR LOOP 4", damb::LEARN_LOOP_CLEAR + 3),
    ("CLEAR LOOP 5", damb::LEARN_LOOP_CLEAR + 4),
    ("CLEAR LOOP 6", damb::LEARN_LOOP_CLEAR + 5),
    ("GESTURE 1", damb::LEARN_GEST),
    ("GESTURE 2", damb::LEARN_GEST + 1),
    ("GESTURE 3", damb::LEARN_GEST + 2),
    ("GESTURE 4", damb::LEARN_GEST + 3),
];

fn target_name(t: u32) -> String {
    if let Some((n, _)) = LEARN_TARGETS
        .iter()
        .chain(LEARN_EXTRA.iter())
        .find(|(_, id)| *id == t)
    {
        return n.to_string();
    }
    PARAMS
        .get(t as usize)
        .map(|p| p.name.to_string())
        .unwrap_or_default()
}

fn draw_learn(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let (b, list) = learn_layout(r);
    let waiting = shared.scope[scope::LEARN].get() as u32;
    let last = LAST_TOUCHED.lock().map(|g| g.1).unwrap_or(None);
    for i in 0..6 {
        let (label, target) = if i < 5 {
            (LEARN_TARGETS[i].0.to_string(), LEARN_TARGETS[i].1)
        } else {
            (
                match last {
                    Some(p) => format!("LAST: {}", PARAMS[p].short.to_uppercase()),
                    None => "MOVE A KNOB".into(),
                },
                last.map(|p| p as u32).unwrap_or(u32::MAX),
            )
        };
        let lit = waiting > 0 && waiting - 1 == target;
        editor::button(c, b[i], pal, false, lit);
        txt(
            c,
            b[i].cx(),
            b[i].cy() + 3.5,
            8.0,
            Align::Center,
            if lit { pal.accent } else { pal.text },
            &label,
        );
    }
    let mut y = list.y + 10.0;
    if waiting > 0 {
        txt(
            c,
            list.x,
            y,
            9.0,
            Align::Left,
            pal.accent,
            "Move a controller now (click again to cancel)",
        );
        y += 12.0;
    }
    let mut shown = 0;
    for k in 0..LEARN_SLOTS {
        let w = shared.data_get(LEARN_BASE + k);
        if w == 0 {
            continue;
        }
        if shown >= 3 {
            break;
        }
        let line = format!(
            "CC {:>3} > {}   (x)",
            (w >> 16) - 1,
            target_name(w & 0xffff)
        );
        mono(c, list.x, y, 9.0, Align::Left, pal.text, &line);
        y += 12.0;
        shown += 1;
    }
    if shown == 0 && waiting == 0 {
        txt(
            c,
            list.x,
            y,
            9.0,
            Align::Left,
            pal.label,
            "MIDI learn: pick a target, move a control",
        );
    }
}

// ---------------------------------------------------------------- LIVE, SETUP

fn draw_live(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let v = shared.snapshot();
    let sc = &shared.scope;
    let (nm, set) = names(shared);
    let patch = current(shared, &nm);
    let cur = shared.preset_name();
    let next = nm
        .get(patch + 1)
        .cloned()
        .unwrap_or_else(|| "END OF SET".into());
    let lcd = pal.lcd_on;
    mono(
        c,
        r.x + 24.0,
        r.y + 34.0,
        12.0,
        Align::Left,
        INK_DIM,
        &format!(
            "{}   PATCH {} OF {}",
            if set.is_empty() {
                "FACTORY".to_string()
            } else {
                set.to_uppercase()
            },
            patch + 1,
            nm.len().max(1)
        ),
    );
    c.retro(
        r.x + 24.0,
        r.y + 52.0,
        6.0,
        lcd,
        Some(pal.lcd_dim),
        &cur.to_uppercase(),
    );
    mono(
        c,
        r.x + 24.0,
        r.y + 150.0,
        16.0,
        Align::Left,
        INK_DIM,
        &format!("NEXT: {}", next.to_uppercase()),
    );
    // RITUAL: where it is in its arc and what comes next (a click turns
    // it on or off).
    let (rit, rit_lit) = crate::ui_ritual::live_text(sc, &v, true);
    let rr = live_ritual_rect(r);
    if rit_lit {
        c.rrect(R::new(rr.x - 4.0, rr.y, 6.0, rr.h), 1.5, pal.accent, 0.9);
    }
    mono(
        c,
        rr.x + 8.0,
        rr.bottom() - 4.0,
        11.0,
        Align::Left,
        if rit_lit { pal.accent } else { INK_DIM },
        &rit,
    );
    // Scene and morph.
    let scene = v[SCENE] as usize + 1;
    let morph = sc[scope::MORPH].get();
    txt(
        c,
        r.x + 24.0,
        r.y + 220.0,
        40.0,
        Align::Left,
        INK,
        &format!("SCENE {scene}"),
    );
    if morph < 0.999 {
        let to = sc[scope::MORPH_TO].get() as usize + 1;
        let bar = R::new(r.x + 24.0, r.y + 236.0, 300.0, 10.0);
        c.rrect(bar, 3.0, Rgb(40, 38, 36), 1.0);
        c.rrect(
            R::new(bar.x, bar.y, bar.w * morph, bar.h),
            3.0,
            pal.accent,
            1.0,
        );
        mono(
            c,
            bar.right() + 10.0,
            bar.y + 10.0,
            12.0,
            Align::Left,
            INK,
            &format!("MORPH TO {to}"),
        );
    }
    // Tempo with a beat lamp.
    let bpm = sc[scope::BPM].get();
    let beats = sc[scope::BEATS].get();
    let on = beats.fract() < 0.25;
    txt(
        c,
        r.right() - 24.0,
        r.y + 220.0,
        40.0,
        Align::Right,
        INK,
        &format!("{bpm:.0} BPM"),
    );
    editor::lamp(c, r.right() - 260.0, r.y + 206.0, 8.0, pal, on);
    // PULSE: running or stopped, its pattern, the bar in its pass.
    let (pulse, lit) = live_pulse_text(sc);
    txt(
        c,
        r.x + r.w * 0.5,
        r.y + 214.0,
        26.0,
        Align::Center,
        if lit { pal.accent } else { INK_DIM },
        &pulse,
    );
    // NIRU SYNC (the app): "LEAD 72 BPM · BAR 3.2" under PULSE.
    if let Some(a) = APP.get() {
        let st = a.state();
        if st.sync {
            mono(
                c,
                r.x + r.w * 0.5,
                r.y + 240.0,
                11.0,
                Align::Center,
                if st.sync_lead { INK } else { INK_DIM },
                &st.sync_line,
            );
        }
    }
    let meter = live_meter_rect(r);
    mono(
        c,
        meter.right(),
        meter.bottom() - 3.0,
        12.0,
        Align::Right,
        INK_DIM,
        &format!("METER {}", live_meter_text(sc)),
    );
    // REGISTER (0.23): the register in force, under the meter.
    mono(
        c,
        meter.right(),
        meter.bottom() + 16.0,
        11.0,
        Align::Right,
        INK_DIM,
        &crate::ui_ritual::register_line(sc, &v),
    );
    // Channel activity.
    for i in 0..CHANNELS {
        let x = r.x + 24.0 + i as f32 * 150.0;
        let y = r.y + 290.0;
        let (src, _) = source_name(&v, i);
        let b = scope::CH + i * scope::CH_STRIDE;
        let muted = v[ch(i, C_MUTE)] > 0.5;
        txt(
            c,
            x,
            y,
            14.0,
            Align::Left,
            if muted { INK_DIM } else { INK },
            &format!("{} {}", i + 1, src.to_uppercase()),
        );
        let lvl = ((meter_db(sc[b].get()) + 54.0) / 54.0).clamp(0.0, 1.0);
        let bar = R::new(x, y + 10.0, 130.0, 10.0);
        c.rrect(bar, 2.0, Rgb(34, 33, 32), 1.0);
        c.rrect(
            R::new(bar.x, bar.y, bar.w * lvl, bar.h),
            2.0,
            if muted { INK_DIM } else { GREEN },
            1.0,
        );
        if muted {
            mono(c, x, y + 36.0, 11.0, Align::Left, RED, "MUTED");
        }
        let (w, col) = crate::ui_memory::loop_word(sc, &v, i);
        if w != "EMPTY" && !w.is_empty() {
            mono(
                c,
                x + 56.0,
                y + 36.0,
                11.0,
                Align::Left,
                col.unwrap_or(INK_DIM),
                &format!("LOOP {w}"),
            );
        }
    }
    // The app's buttons.
    let st = APP.get().map(|a| a.state()).unwrap_or_default();
    for (i, (label, lit)) in live_buttons(&st).iter().enumerate() {
        let b = live_button_rect(r, i);
        key_cap(
            c,
            b,
            lit.then_some(if i == 2 { RED } else { pal.accent }),
            label,
            13.0,
        );
    }
    if st.recording {
        mono(
            c,
            r.right() - 24.0,
            // On the NEXT line: the keyboard strip covers the old spot.
            r.y + 150.0,
            13.0,
            Align::Right,
            RED,
            &st.record_info,
        );
    }
    ui2::draw_keymap(c, &ui2::keymap_layout(live_keymap(r)), shared, pal);
    mono(
        c,
        r.right() - 24.0,
        r.y + 34.0,
        9.5,
        Align::Right,
        INK_DIM,
        "F1: KEYS AND HELP",
    );
}

/// PULSE on the LIVE page: "PULSE 3   BAR 2/4" while it runs (lit),
/// "PULSE STOPPED" when not.
pub(crate) fn live_pulse_text(sc: &[niruaudio::shared::AtomicF32]) -> (String, bool) {
    if sc.len() < scope::END || sc[scope::PULSE_RUN].get() < 0.5 {
        return ("PULSE STOPPED".into(), false);
    }
    let pat = match sc[scope::PULSE_PAT].get() as usize {
        0 => "--".to_string(),
        p if p - 1 == PAT_VAR => "VAR".into(),
        p if p - 1 == PAT_FILL => "FILL".into(),
        p => p.to_string(),
    };
    let bar = sc[scope::PULSE_BAR_NO].get() as u32;
    let bars = sc[scope::PULSE_BARS].get() as u32;
    (format!("PULSE {pat}   BAR {bar}/{bars}"), true)
}

/// The time signature the engine plays in, e.g. "4/4".
fn live_meter_text(sc: &[niruaudio::shared::AtomicF32]) -> String {
    if sc.len() < scope::END || sc[scope::METER_DEN].get() < 1.0 {
        return "4/4".into();
    }
    format!(
        "{}/{}",
        sc[scope::METER_NUM].get() as u32,
        sc[scope::METER_DEN].get() as u32
    )
}

/// The METER label under the tempo (the app: a click steps it).
pub(crate) fn live_meter_rect(r: R) -> R {
    R::new(r.right() - 144.0, r.y + 232.0, 120.0, 18.0)
}

/// The RITUAL line on the LIVE page (a click turns RITUAL on or off).
pub(crate) fn live_ritual_rect(r: R) -> R {
    R::new(r.x + 24.0, r.y + 160.0, r.w - 48.0, 16.0)
}

/// The key map on the LIVE page.
pub(crate) fn live_keymap(r: R) -> R {
    R::new(r.x + 24.0, r.y + 340.0, r.w - 48.0, 62.0)
}

/// The LIVE page's buttons (the seventh, SYNC, since 0.31).
pub(crate) const LIVE_BUTTONS: usize = 7;

fn live_buttons(st: &AppState) -> [(String, bool); LIVE_BUTTONS] {
    [
        ("< PATCH".into(), false),
        ("PATCH >".into(), false),
        (
            if st.recording {
                "STOP REC".into()
            } else if st.stems {
                "RECORD STEMS".into()
            } else {
                "RECORD".into()
            },
            st.recording,
        ),
        ("TAP".into(), false),
        ("PANIC".into(), false),
        (
            if st.fullscreen {
                "WINDOW".into()
            } else {
                "FULL SCREEN".into()
            },
            st.fullscreen,
        ),
        (
            if st.sync {
                "SYNC: AUTO".into()
            } else {
                "SYNC: OFF".into()
            },
            st.sync,
        ),
    ]
}

pub(crate) fn live_button_rect(r: R, i: usize) -> R {
    let n = LIVE_BUTTONS as f32;
    let w = (r.w - 48.0 - (n - 1.0) * 10.0) / n;
    R::new(
        r.x + 24.0 + i as f32 * (w + 10.0),
        r.bottom() - 54.0,
        w,
        42.0,
    )
}

const ROW: f32 = 24.0;

static MIDI_SEEN: Mutex<Vec<(u32, std::time::Instant)>> = Mutex::new(Vec::new());

// ---------------------------------------------------------------- look

fn hash(parts: &[u64]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for p in parts {
        h ^= *p;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    poll_entry(shared);
    if id == CHEEK_L {
        // Every frame: the edits since the last one into the undo history.
        if let Some(h) = live::handoff_for(shared) {
            if let Ok(mut u) = h.undo.try_lock() {
                u.pull(shared);
            }
        }
        return 0;
    }
    let sc = &shared.scope;
    let q = |x: f32, s: f32| (x * s).round() as i64 as u64;
    let gen = shared.generation();
    let names_gen = live::handoff_for(shared)
        .map(|h| h.names_gen.load(Ordering::Acquire))
        .unwrap_or(0);
    let data: u64 = (0..8)
        .map(|i| shared.data_get(i * SCENE_WORDS) as u64)
        .sum::<u64>()
        + (0..LEARN_SLOTS)
            .map(|k| shared.data_get(LEARN_BASE + k) as u64)
            .fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b));
    let drag = hot().map(|h| h as u64 + 1).unwrap_or(0);
    match id {
        ui2::HELP => ui2::gen(),
        ui2::IN_INFO => ui2::in_info_look(shared),
        ui2::RS_INFO => ui2::rs_info_look(shared),
        ui2::ROUTING => ui2::routing_look(shared) ^ ui2::gen(),
        crate::ui_pulse::PULSE => crate::ui_pulse::look(shared) ^ drag,
        crate::ui_kit::KIT => crate::ui_kit::look(shared),
        crate::ui_ritual::RITUAL | crate::ui_ritual::KEY_INFO => {
            crate::ui_ritual::look(id, shared) ^ gen
        }
        i if crate::ui_memory::look(i, shared).is_some() => {
            crate::ui_memory::look(i, shared).unwrap_or(0) ^ gen
        }
        MIX => {
            let mut parts = vec![gen, names_gen, data, drag];
            parts.push(crate::ui_pulse::strip_look(shared));
            parts.push(ui2::keymap_look(shared));
            parts.push(ui2::picker_look());
            parts.push(STORE_ARMED.load(Ordering::Relaxed) as u64);
            parts.push(
                crate::ui_memory::loops_line(sc, &shared.snapshot())
                    .bytes()
                    .fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64)),
            );
            for c in 0..CHANNELS {
                let b = scope::CH + c * scope::CH_STRIDE;
                parts.push(q(meter_db(sc[b].get()).max(-60.0), 0.5));
                parts.push(q(meter_db(sc[b + 1].get()).max(-60.0), 0.5));
                parts.push(q(sc[b + 2].get(), 1.0));
            }
            parts.push(q(meter_db(sc[scope::MASTER_L].get()).max(-60.0), 0.5));
            parts.push(q(meter_db(sc[scope::MASTER_R].get()).max(-60.0), 0.5));
            parts.push(q(sc[scope::REDUCTION].get(), 2.0));
            parts.push(q(sc[scope::MORPH].get(), 100.0));
            parts.push(q(sc[scope::BPM].get(), 1.0));
            hash(&parts)
        }
        SCENES => {
            let top = *LIST_TOP.lock().unwrap_or_else(|e| e.into_inner()) as u64;
            hash(&[
                gen,
                names_gen,
                data,
                top,
                shared.strings_gen.load(Ordering::Acquire),
            ])
        }
        LEARN => {
            track_touched(shared);
            let last = LAST_TOUCHED
                .lock()
                .map(|g| g.1.unwrap_or(9999) as u64)
                .unwrap_or(0);
            hash(&[data, q(sc[scope::LEARN].get(), 1.0), last])
        }
        MASTER_INFO => hash(&[
            q(sc[scope::REDUCTION].get(), 2.0),
            q(sc[scope::BPM].get(), 10.0),
            q(sc[scope::TAIL].get(), 1.0),
        ]),
        LIVE => {
            let st = APP.get().map(|a| a.state()).unwrap_or_default();
            let mut parts = vec![
                gen,
                names_gen,
                q(sc[scope::MORPH].get(), 100.0),
                q(sc[scope::BPM].get(), 1.0),
            ];
            parts.push(q(sc[scope::BEATS].get().fract(), 4.0));
            parts.push(ui2::keymap_look(shared));
            let (pulse, lit) = live_pulse_text(sc);
            let (rit, _) = crate::ui_ritual::live_text(sc, &shared.snapshot(), true);
            let rit = rit
                + &crate::ui_memory::loops_line(sc, &shared.snapshot())
                + &crate::ui_ritual::register_line(sc, &shared.snapshot());
            parts.push(
                pulse
                    .bytes()
                    .chain(live_meter_text(sc).bytes())
                    .chain(rit.bytes())
                    .fold(lit as u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64)),
            );
            parts.push(st.recording as u64);
            parts.push(st.fullscreen as u64);
            parts.push(st.sync as u64);
            parts.push(
                st.sync_line
                    .bytes()
                    .fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64)),
            );
            parts.push(
                st.record_info.len() as u64
                    ^ st.record_info
                        .bytes()
                        .fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(b as u64)),
            );
            for c in 0..CHANNELS {
                let b = scope::CH + c * scope::CH_STRIDE;
                parts.push(q(meter_db(sc[b].get()).max(-60.0), 0.5));
            }
            hash(&parts)
        }
        SETUP => {
            let mut parts = Vec::new();
            setup::look(&mut parts, shared);
            // Let the activity lights go dark again.
            parts.push(
                (std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() / 150)
                    .unwrap_or(0)) as u64,
            );
            hash(&parts)
        }
        i if (VOICE..VOICE + 6).contains(&i) => {
            let c = (i - VOICE) as usize;
            hash(&[
                shared.get(ch(c, C_SOURCE)) as u64,
                shared.get(ch(c, C_VOICE)) as u64,
            ])
        }
        i if (CH_INFO..CH_INFO + 6).contains(&i) => {
            let c = (i - CH_INFO) as usize;
            let b = scope::CH + c * scope::CH_STRIDE;
            let mut parts = vec![
                gen,
                shared.strings_gen.load(Ordering::Acquire),
                q(sc[b + 2].get(), 1.0),
                sc[scope::PAD_MISSING].get() as u64,
            ];
            for k in 0..5 {
                parts.push(q(sc[b + 3 + k].get(), 80.0));
            }
            hash(&parts)
        }
        _ => 0,
    }
}

pub fn frame_rate(_shared: &Shared) -> u32 {
    0
}

// ---------------------------------------------------------------- mouse

/// A drag in progress: (parameter, start value 0..1, start y, travel).
static DRAG: Mutex<Option<(usize, f32, f32, f32)>> = Mutex::new(None);
static MOUSE_Y: Mutex<f32> = Mutex::new(0.0);
static LAST_DOWN: Mutex<Option<(f32, f32, std::time::Instant)>> = Mutex::new(None);

pub(crate) fn begin_drag(shared: &Shared, id: usize, y: f32, travel: f32) {
    let n = PARAMS[id].to_normalized(shared.get(id));
    *DRAG.lock().unwrap_or_else(|e| e.into_inner()) = Some((id, n, y, travel));
    shared.edit(id, shared.get(id), Gesture::Begin);
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    // The kit hands displays the mouse inside their rect (`Plugin::display_mouse`);
    // the layouts here are in editor coordinates, like the drawing.
    let (x, y) = (x + r.x, y + r.y);
    match id {
        ui2::HELP => return ui2::help_mouse(ev),
        ui2::RS_INFO => return ui2::rs_mouse(ev, x, y, r, shared),
        ui2::ROUTING => {
            if let MouseEvent::Wheel { dy, .. } = ev {
                return ui2::routing_wheel(dy, x, y, r, shared);
            }
            return ui2::routing_mouse(ev, x, y, r, shared);
        }
        MIX if ui2::picker_open() => return ui2::picker_mouse(ev, x, y, r, shared),
        crate::ui_pulse::PULSE => {
            if let Some(b) = crate::ui_pulse::mouse(ev, x, y, r, shared) {
                return b;
            }
        }
        crate::ui_kit::KIT => return crate::ui_kit::mouse(ev, x, y, r, shared),
        i if crate::ui_memory::look(i, shared).is_some() => {
            return crate::ui_memory::mouse(i, ev, x, y, r, shared).unwrap_or(false);
        }
        _ => {}
    }
    // The key map (MIX and LIVE).
    let km = match id {
        MIX => Some(ui2::keymap_layout(mix_layout(r).keymap)),
        LIVE => Some(ui2::keymap_layout(live_keymap(r))),
        _ => None,
    };
    if let Some(km) = &km {
        let inside = km.toggle.contains(x, y)
            || km.down.contains(x, y)
            || km.up.contains(x, y)
            || km.keys.contains(x, y);
        let take = match ev {
            MouseEvent::Down { .. } => inside,
            MouseEvent::Drag | MouseEvent::Up => DRAG.lock().map(|d| d.is_none()).unwrap_or(true),
            _ => false,
        };
        if take && ui2::keymap_mouse(km, ev, x, y, shared) {
            return true;
        }
    }
    match ev {
        MouseEvent::Drag => {
            let d = *DRAG.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((pid, n0, y0, travel)) = d {
                let n = (n0 + (y0 - y) / travel).clamp(0.0, 1.0);
                shared.edit(pid, PARAMS[pid].from_normalized(n), Gesture::Drag);
                return true;
            }
            false
        }
        MouseEvent::Up => {
            let d = DRAG.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some((pid, ..)) = d {
                shared.edit(pid, shared.get(pid), Gesture::End);
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            if id == MIX {
                let l = mix_layout(r);
                let step = |pid: usize| {
                    let n = (PARAMS[pid].to_normalized(shared.get(pid)) + dy.signum() * 0.02)
                        .clamp(0.0, 1.0);
                    edit(shared, pid, PARAMS[pid].from_normalized(n));
                };
                for (i, s) in l.strips.iter().enumerate() {
                    if s.fader.contains(x, y) || s.ladder.contains(x, y) {
                        step(ch(i, C_LEVEL));
                        return true;
                    }
                }
                if l.pulse.fader.contains(x, y) || l.pulse.ladder.contains(x, y) {
                    step(P_LEVEL);
                    return true;
                }
                if (x - l.dark.0).hypot(y - l.dark.1) < l.dark.2 * 0.6 {
                    step(DARKNESS);
                    return true;
                }
                if l.mfader.contains(x, y) || l.mladder.contains(x, y) {
                    step(MASTER);
                    return true;
                }
            }
            if id == SETUP {
                return setup::wheel(dy, x, y, r, shared);
            }
            if id == SCENES {
                let l = scenes_layout(r);
                if l.list.contains(x, y) {
                    let mut t = LIST_TOP.lock().unwrap_or_else(|e| e.into_inner());
                    *t = if dy > 0.0 {
                        t.saturating_sub(1)
                    } else {
                        *t + 1
                    };
                    return true;
                }
            }
            false
        }
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            *MOUSE_Y.lock().unwrap_or_else(|e| e.into_inner()) = y;
            // The kit counts a second click anywhere in the same display as
            // a double-click; here it must be on the same spot (a fader
            // after a mute is a new click).
            let double = {
                let mut last = LAST_DOWN.lock().unwrap_or_else(|e| e.into_inner());
                let near = last.is_some_and(|(lx, ly, t): (f32, f32, std::time::Instant)| {
                    (lx - x).hypot(ly - y) < 6.0 && t.elapsed().as_millis() < 400
                });
                *last = Some((x, y, std::time::Instant::now()));
                double && near
            };
            click(id, button, shift, double, x, y, r, shared)
        }
        MouseEvent::Move => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn click(
    id: u32,
    button: u8,
    shift: bool,
    double: bool,
    x: f32,
    y: f32,
    r: R,
    shared: &Shared,
) -> bool {
    match id {
        MIX => {
            let l = mix_layout(r);
            for (i, s) in l.strips.iter().enumerate() {
                if s.open.contains(x, y) {
                    set_page(shared, 1 + i as u8);
                    return true;
                }
                if s.plate.contains(x, y) {
                    ui2::open_picker(i);
                    return true;
                }
                if s.mute.contains(x, y) {
                    let pid = ch(i, C_MUTE);
                    edit(shared, pid, if shared.get(pid) > 0.5 { 0.0 } else { 1.0 });
                    return true;
                }
                if s.solo.contains(x, y) {
                    let pid = ch(i, C_SOLO);
                    edit(shared, pid, if shared.get(pid) > 0.5 { 0.0 } else { 1.0 });
                    return true;
                }
                if s.fader.contains(x, y) {
                    let pid = ch(i, C_LEVEL);
                    if double {
                        edit(shared, pid, 0.0);
                    } else {
                        begin_drag(shared, pid, y, s.fader.h - 30.0);
                    }
                    return true;
                }
            }
            {
                let s = &l.pulse;
                if s.plate.contains(x, y) {
                    set_page(shared, crate::PAGE_PULSE);
                    return true;
                }
                if s.mute.contains(x, y) {
                    edit(
                        shared,
                        P_MUTE,
                        if shared.get(P_MUTE) > 0.5 { 0.0 } else { 1.0 },
                    );
                    return true;
                }
                if s.solo.contains(x, y) {
                    edit(
                        shared,
                        P_RUN,
                        if shared.get(P_RUN) >= 0.5 { 0.0 } else { 1.0 },
                    );
                    return true;
                }
                if s.fader.contains(x, y) {
                    if double {
                        edit(shared, P_LEVEL, PARAMS[P_LEVEL].default);
                    } else {
                        begin_drag(shared, P_LEVEL, y, s.fader.h - 30.0);
                    }
                    return true;
                }
            }
            let (dx, dy, ds) = l.dark;
            if (x - dx).hypot(y - dy) < ds * 0.6 {
                if double {
                    edit(shared, DARKNESS, PARAMS[DARKNESS].default);
                } else {
                    begin_drag(shared, DARKNESS, y, 160.0);
                }
                return true;
            }
            if l.mfader.contains(x, y) {
                if double {
                    edit(shared, MASTER, 0.0);
                } else {
                    begin_drag(shared, MASTER, y, l.mfader.h - 30.0);
                }
                return true;
            }
            for (i, s) in l.scenes.iter().enumerate() {
                if s.contains(x, y) {
                    let armed = STORE_ARMED.swap(false, Ordering::Relaxed);
                    if button == 3 || shift || armed {
                        Damb::store_scene(shared, i);
                        shared.set_status(&format!("SCENE {} STORED", i + 1));
                    } else {
                        edit(shared, SCENE, i as f32);
                    }
                    return true;
                }
            }
            if l.store.contains(x, y) {
                let was = STORE_ARMED.fetch_xor(true, Ordering::Relaxed);
                shared.set_status(if was {
                    ""
                } else {
                    "CLICK A SCENE TO STORE THE MIX THERE"
                });
                return true;
            }
            if l.prev.contains(x, y) || l.next.contains(x, y) {
                step_patch(shared, if l.prev.contains(x, y) { -1 } else { 1 });
                return true;
            }
            false
        }
        i if (VOICE..VOICE + 6).contains(&i) => {
            let c = (i - VOICE) as usize;
            let k = (((x - r.x) / r.w) * 6.0).floor().clamp(0.0, 5.0);
            edit(shared, ch(c, C_VOICE), k);
            true
        }
        SCENES => scenes_click(x, y, r, shared),
        LEARN => {
            let (b, list) = learn_layout(r);
            let waiting = shared.scope[scope::LEARN].get() as u32;
            for i in 0..6 {
                if b[i].contains(x, y) {
                    let target = if i < 5 {
                        LEARN_TARGETS[i].1
                    } else {
                        match LAST_TOUCHED.lock().ok().and_then(|g| g.1) {
                            Some(p) => p as u32,
                            None => return true,
                        }
                    };
                    let v = if waiting == target + 1 {
                        0.0
                    } else {
                        (target + 1) as f32
                    };
                    shared.scope[scope::LEARN].set(v);
                    return true;
                }
            }
            if list.contains(x, y) {
                // A click on a mapping line removes it.
                let row =
                    ((y - list.y - 2.0) / 12.0).floor() as i32 - if waiting > 0 { 1 } else { 0 };
                let mut shown = 0;
                for k in 0..LEARN_SLOTS {
                    if shared.data_get(LEARN_BASE + k) == 0 {
                        continue;
                    }
                    if shown == row {
                        shared.data_edit(LEARN_BASE + k, 0);
                        return true;
                    }
                    shown += 1;
                }
            }
            false
        }
        LIVE => {
            if live_meter_rect(r).contains(x, y) {
                app(AppAction::Meter);
                return true;
            }
            if live_ritual_rect(r).contains(x, y) {
                let on = shared.get(R_ON) < 0.5;
                edit(shared, R_ON, if on { 1.0 } else { 0.0 });
                return true;
            }
            for i in 0..LIVE_BUTTONS {
                if live_button_rect(r, i).contains(x, y) {
                    match i {
                        0 => step_patch(shared, -1),
                        1 => step_patch(shared, 1),
                        2 => app(AppAction::Record),
                        3 => app(AppAction::Tap),
                        4 => app(AppAction::Panic),
                        5 => app(AppAction::Fullscreen),
                        _ => app(AppAction::Sync),
                    }
                    return true;
                }
            }
            false
        }
        SETUP => setup::click(x, y, r, shared),
        _ => false,
    }
}

fn app(a: AppAction) {
    if let Some(h) = APP.get() {
        h.act(a);
    }
}

fn step_patch(shared: &Shared, dir: i32) {
    let (nm, _) = names(shared);
    if nm.is_empty() {
        return;
    }
    let p = (current(shared, &nm) as i32 + dir).rem_euclid(nm.len() as i32);
    edit(shared, PATCH, p as f32);
}

/// A pending action that waits for a name typed in the LCD.
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    None,
    NewSet,
    AddPatch,
}
static PENDING: Mutex<Pending> = Mutex::new(Pending::None);

fn current_set(shared: &Shared) -> Option<(std::path::PathBuf, String, Vec<String>)> {
    let p = shared.string(STR_SET);
    if p.is_empty() {
        return None;
    }
    let path = std::path::PathBuf::from(niruaudio::preset::resolve_path(&p, None));
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let (name, refs) = live::parse_set(&text);
    Some((path, name, refs))
}

fn save_set(shared: &Shared, path: &std::path::Path, name: &str, refs: &[String]) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, live::write_set(name, refs)).is_ok()
        && std::fs::rename(&tmp, path).is_ok()
    {
        if let Some(h) = live::handoff_for(shared) {
            h.reload.store(true, Ordering::Release);
        }
    } else {
        shared.set_status("COULD NOT WRITE THE SET LIST");
    }
}

fn scenes_click(x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let l = scenes_layout(r);
    for i in 0..8 {
        if l.recall[i].contains(x, y) {
            edit(shared, SCENE, i as f32);
            return true;
        }
        if l.store[i].contains(x, y) {
            Damb::store_scene(shared, i);
            shared.set_status(&format!("SCENE {} STORED", i + 1));
            return true;
        }
        if l.clear[i].contains(x, y) {
            shared.data_edit(i * SCENE_WORDS, 0);
            return true;
        }
    }
    if l.list.contains(x, y) {
        let rh = l.list.h / l.rows as f32;
        let top = *LIST_TOP.lock().unwrap_or_else(|e| e.into_inner());
        let k = top + ((y - l.list.y) / rh) as usize;
        let (nm, _) = names(shared);
        if k < nm.len() {
            edit(shared, PATCH, k as f32);
        }
        return true;
    }
    let patch = current(shared, &names(shared).0);
    for (i, b) in l.buttons.iter().enumerate() {
        if !b.contains(x, y) {
            continue;
        }
        match i {
            0 => shared.request_browse(BrowseRequest {
                slot: STR_SET,
                start: sets_dir().unwrap_or_default(),
                exts: vec!["txt".into()],
                folders: false,
                title: "OPEN A SET LIST".into(),
                key: "nirudamb-sets".into(),
            }),
            1 => {
                *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Pending::NewSet;
                shared.set_string(STR_ENTRY, "");
                shared.request_text("SET NAME:", STR_ENTRY);
            }
            2 => {
                if current_set(shared).is_none() {
                    shared.set_status("MAKE OR OPEN A SET FIRST");
                } else {
                    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Pending::AddPatch;
                    shared.set_string(STR_ENTRY, "");
                    shared.request_text("SAVE PATCH AS:", STR_ENTRY);
                }
            }
            3..=5 => {
                if let Some((path, name, mut refs)) = current_set(shared) {
                    if patch < refs.len() {
                        match i {
                            3 => {
                                refs.remove(patch);
                            }
                            4 if patch > 0 => {
                                refs.swap(patch, patch - 1);
                                edit(shared, PATCH, (patch - 1) as f32);
                            }
                            5 if patch + 1 < refs.len() => {
                                refs.swap(patch, patch + 1);
                                edit(shared, PATCH, (patch + 1) as f32);
                            }
                            _ => {}
                        }
                        save_set(shared, &path, &name, &refs);
                    }
                }
            }
            _ => shared.set_string(STR_SET, ""),
        }
        return true;
    }
    false
}

/// Finish an action that waited for a typed name (editor thread).
fn poll_entry(shared: &Shared) {
    let pending = *PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if pending == Pending::None {
        return;
    }
    let name = shared.string(STR_ENTRY);
    if name.trim().is_empty() {
        return;
    }
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Pending::None;
    shared.set_string(STR_ENTRY, "");
    let name = name.trim().to_string();
    match pending {
        Pending::NewSet => {
            let Some(dir) = sets_dir() else {
                return;
            };
            let path = dir.join(format!("{}.txt", niruaudio::preset::file_stem(&name)));
            save_set(shared, &path, &name, &[]);
            shared.set_string(STR_SET, &path.to_string_lossy());
        }
        Pending::AddPatch => {
            let Some((path, set_name, mut refs)) = current_set(shared) else {
                return;
            };
            let Some(dir) = niruaudio::preset::user_dir("nirudamb") else {
                return;
            };
            let _ = std::fs::create_dir_all(&dir);
            let strings: Vec<(&str, String)> = (0..CHANNELS)
                .map(|c| (live::STRING_KEYS[c], shared.string(STR_SAMPLE + c)))
                .collect();
            let data = shared.data_hex();
            let values = shared.snapshot();
            let save = niruaudio::preset::UserSave {
                dir: &dir,
                name: &name,
                values: &values,
                data: Some(&data),
                tags: &[],
                strings: &strings,
                category: "Live sets",
                path: None,
            };
            match niruaudio::preset::save_user_full(&PARAMS, &save) {
                Ok(_) => {
                    refs.push(name.clone());
                    save_set(shared, &path, &set_name, &refs);
                    shared.set_status(&format!("ADDED {}", name.to_uppercase()));
                }
                Err(e) => shared.set_status(&format!("NOT SAVED: {e}")),
            }
        }
        Pending::None => {}
    }
}

// ---------------------------------------------------------------- keys

pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    // A pad's name being typed (0.23) takes every key.
    if crate::ui_kit::typing() {
        return crate::ui_kit::key(ev, shared, page(shared), ui2::keys_on());
    }
    if let Some(taken) = ui2::key(ev, shared) {
        return taken;
    }
    let p = page(shared);
    let keys = ui2::keys_on();
    if crate::ui_memory::key(ev, shared, p, keys) {
        return true;
    }
    if crate::ui_kit::key(ev, shared, p, keys) {
        return true;
    }
    let base = if ev.base != 0 { ev.base } else { ev.sym };
    // Shift+1 to Shift+6 (the same keys on any layout): mute channel 1 to 6.
    if ev.shift
        && !ev.ctrl
        && (0x31..=0x36).contains(&base)
        && (keys || p == PAGE_LIVE || p == PAGE_MIX)
    {
        let pid = ch((base - 0x31) as usize, C_MUTE);
        edit(shared, pid, if shared.get(pid) > 0.5 { 0.0 } else { 1.0 });
        return true;
    }
    // Shift+7: mute PULSE, Shift+8: run or stop it, Shift+9: a fill.
    if ev.shift
        && !ev.ctrl
        && (0x37..=0x39).contains(&base)
        && (keys || p == PAGE_LIVE || p == PAGE_MIX || p == crate::PAGE_PULSE)
    {
        match base {
            0x37 => edit(
                shared,
                P_MUTE,
                if shared.get(P_MUTE) > 0.5 { 0.0 } else { 1.0 },
            ),
            0x38 => edit(
                shared,
                P_RUN,
                if shared.get(P_RUN) >= 0.5 { 0.0 } else { 1.0 },
            ),
            _ => {
                shared.scope[scope::PULSE_FILL].set(1.0);
                shared.wake();
                shared.set_status("PULSE: FILL ON THE NEXT BAR");
            }
        }
        return true;
    }
    if keys {
        // The keys the piano leaves free.
        match (ev.key, base) {
            (Some(Key::Escape), _) => {
                if let Some(h) = live::handoff_for(shared) {
                    h.notes.push_panic();
                    shared.wake();
                }
                app(AppAction::Panic);
                shared.set_status("PANIC");
                return true;
            }
            (_, 0x20) => {
                app(AppAction::Tap);
                return true;
            }
            (_, 0xffc8) => {
                app(AppAction::Fullscreen);
                return true;
            }
            _ => {}
        }
    } else if p == crate::PAGE_RITUAL || p == PAGE_LIVE {
        if crate::ui_ritual::key(ev, shared, p == crate::PAGE_RITUAL) {
            return true;
        }
        if p == crate::PAGE_RITUAL {
            return false;
        }
    } else if p != PAGE_LIVE && p != PAGE_MIX && p != PAGE_SCENES {
        return false;
    }
    if ev.ctrl || ev.alt {
        return false;
    }
    let Some(t) = ev.text.as_deref().and_then(|t| t.chars().next()) else {
        return false;
    };
    match t {
        '1'..='8' => {
            edit(shared, SCENE, (t as u8 - b'1') as f32);
            true
        }
        't' | 'T' if p == PAGE_LIVE && !keys => {
            app(AppAction::Tap);
            true
        }
        'p' | 'P' if p == PAGE_LIVE && !keys => {
            app(AppAction::Panic);
            true
        }
        'f' | 'F' if p == PAGE_LIVE && !keys => {
            app(AppAction::Fullscreen);
            true
        }
        ']' | '.' => {
            step_patch(shared, 1);
            true
        }
        '[' | ',' => {
            step_patch(shared, -1);
            true
        }
        _ => false,
    }
}

/// A key let go: a computer-keyboard note ends.
pub fn key_up(sym: u32, shared: &Shared) {
    ui2::key_up(sym, shared);
}

// ---------------------------------------------------------------- help

pub fn help(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    let (x, y) = (x + r.x, y + r.y);
    let km = match id {
        MIX => Some(ui2::keymap_layout(mix_layout(r).keymap)),
        LIVE => Some(ui2::keymap_layout(live_keymap(r))),
        _ => None,
    };
    if let Some(h) = km.and_then(|k| ui2::keymap_help(&k, x, y, shared)) {
        return Some(h);
    }
    let s = match id {
        crate::ui_ritual::RITUAL | crate::ui_ritual::KEY_INFO => {
            return crate::ui_ritual::help(id, x, y, r)
        }
        i if crate::ui_memory::help(i, x, y, r).is_some() => {
            return crate::ui_memory::help(i, x, y, r)
        }
        ui2::ROUTING => return ui2::routing_help(x, y, r),
        crate::ui_pulse::PULSE => return crate::ui_pulse::help(x, y, r, shared),
        crate::ui_kit::KIT => return crate::ui_kit::help(x, y, r, shared),
        ui2::RS_INFO => "Resample: record into a channel as a loop",
        ui2::IN_INFO => "The audio input: level and gate",
        MIX if ui2::picker_open() => "Click a sound to load it",
        MIX => {
            let l = mix_layout(r);
            if l.top.contains(x, y) {
                "The patch playing and the next one"
            } else if l.pulse.plate.contains(x, y) {
                "PULSE, the rhythm: its pattern and bar; click for its page"
            } else if l.pulse.solo.contains(x, y) {
                "PULSE play or stop (with the transport)"
            } else if l.pulse.mute.contains(x, y) {
                "Mute PULSE"
            } else if l.pulse.fader.contains(x, y) || l.pulse.ladder.contains(x, y) {
                "PULSE level (double-click: -6 dB)"
            } else if l.strips.iter().any(|s| s.open.contains(x, y)) {
                "This channel's page"
            } else if l.strips.iter().any(|s| s.plate.contains(x, y)) {
                "Click: choose the channel's sound"
            } else if l.store.contains(x, y) {
                "STORE, then click a scene: store the mix there"
            } else if l.strips.iter().any(|s| s.fader.contains(x, y)) {
                "Channel fader (double-click: 0 dB)"
            } else if l.strips.iter().any(|s| s.mute.contains(x, y)) {
                "Mute: releases, comes back on unmute"
            } else if l.strips.iter().any(|s| s.solo.contains(x, y)) {
                "Solo: hear only soloed channels"
            } else if l.strips.iter().any(|s| s.ladder.contains(x, y)) {
                "Channel level"
            } else if l.scenes.iter().any(|s| s.contains(x, y)) {
                "Click: morph; right-click, Shift+click or STORE: store"
            } else if l.prev.contains(x, y) || l.next.contains(x, y) {
                "Previous or next patch of the set"
            } else if l.mfader.contains(x, y) {
                "Master level"
            } else if (x - l.dark.0).hypot(y - l.dark.1) < l.dark.2 * 0.6 {
                "Darkness: darker, deeper, more worn"
            } else {
                return None;
            }
        }
        SCENES => {
            let l = scenes_layout(r);
            if l.recall.iter().any(|b| b.contains(x, y)) {
                "Morph to this scene over Morph"
            } else if l.store.iter().any(|b| b.contains(x, y)) {
                "Store the mix as this scene"
            } else if l.clear.iter().any(|b| b.contains(x, y)) {
                "Empty this scene"
            } else if l.list.contains(x, y) {
                "Click a patch to play it"
            } else if l.buttons.iter().any(|b| b.contains(x, y)) {
                "Set list: open, make, add, reorder"
            } else {
                return None;
            }
        }
        LEARN => "Pick a target, then move a controller",
        LIVE => "Big live view: patch, scene, tempo",
        SETUP => setup::help(x, y, r),
        i if (VOICE..VOICE + 6).contains(&i) => "The source's six voices",
        i if (CH_INFO..CH_INFO + 6).contains(&i) => "Keys, play mode and Evolve now",
        MASTER_INFO => "Tempo and the limiter",
        _ => return None,
    };
    Some(s.to_string())
}

//! The editor's own drawing and handling: the DECK console (`ui_deck`),
//! the displays on the other pages (`ui_pages`), the keys and the hover
//! help. Every display lays its controls out once (`Ctl` lists), and the
//! drawing, the mouse and the help all read that one list.
//!
//! The console is an original design: a matte black panel between the
//! kit's wood cheeks, a tape transport band with two open reels and a
//! counter, four channel strips and a master section. It stays black in
//! every theme; the theme gives the lamps, the LCDs and the accent.
//!
//! Display ids 1..999 are the editor's; 1000.. the app's (`ui_app`).
use crate::engine::{scope, sget, sset};
use crate::layout::{PAGE_DECK, PAGE_MASTER, PAGE_PLAY, PAGE_SNAP, PAGE_TRACK, SCOPE_PAGE};
use crate::params::*;
use crate::{snap, ui_deck, ui_pages};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// The DECK: the transport band, the four strips, the master section.
pub const DECK_TOP: u32 = 1;
pub const DECK_STRIP: u32 = 2; // 2..5
pub const DECK_MASTER: u32 = 6;
/// A track page: the variant buttons, the envelope, the bounce.
pub const VARIANT: u32 = 10; // 10..13
pub const ENVELOPE: u32 = 20; // 20..23
pub const BOUNCE_SLOT: u32 = 30; // 30..33
/// The MASTER page's meters.
pub const MASTER_METERS: u32 = 40;
/// SNAPSHOTS: the eight keys, Mutate, the bounce.
pub const SNAPS: u32 = 50;
pub const MUTATE: u32 = 51;
pub const BOUNCE: u32 = 52;
/// PLAY: the key map of the four tracks.
pub const KEYMAP: u32 = 60;
/// Kept for the skeleton's name.
pub const DECK: u32 = DECK_TOP;

// The console's own colours (the same in every theme).
pub(crate) const PANEL_TOP: Rgb = Rgb(25, 24, 24);
pub(crate) const PANEL_BOT: Rgb = Rgb(12, 12, 13);
pub(crate) const INK: Rgb = Rgb(214, 204, 184);
pub(crate) const INK_DIM: Rgb = Rgb(128, 120, 106);
pub(crate) const SLOT: Rgb = Rgb(5, 5, 6);
pub(crate) const RED: Rgb = Rgb(212, 62, 46);
pub(crate) const GREEN: Rgb = Rgb(104, 192, 92);
pub(crate) const AMBER: Rgb = Rgb(232, 166, 58);

// ---------------------------------------------------------------- controls

/// What a spot on a display does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A knob: drag up and down, wheel, double click for the default.
    Knob(usize),
    /// A fader: the same, with its own travel.
    Fader(usize),
    /// A switch that flips.
    Toggle(usize),
    /// A button that sets a value.
    Set(usize, f32),
    Act(Act),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Page(u8),
    /// Recall a snapshot (Shift, or STORE armed: store it).
    Snap(usize),
    Store,
    Clear,
    Mutate,
    Bounce,
    Cancel,
    /// Forget track `t`'s bounce.
    ClearBounce(usize),
    Panic,
}

#[derive(Clone, Copy, Debug)]
pub struct Ctl {
    pub rect: R,
    pub kind: Kind,
}

impl Ctl {
    pub const fn new(rect: R, kind: Kind) -> Self {
        Ctl { rect, kind }
    }
    pub fn param(&self) -> Option<usize> {
        match self.kind {
            Kind::Knob(p) | Kind::Fader(p) | Kind::Toggle(p) | Kind::Set(p, _) => Some(p),
            Kind::Act(_) => None,
        }
    }
}

/// The controls of a display, in editor coordinates.
pub fn controls(id: u32, r: R) -> Vec<Ctl> {
    match id {
        DECK_TOP => ui_deck::top_controls(r),
        i if (DECK_STRIP..DECK_STRIP + TRACKS as u32).contains(&i) => {
            ui_deck::strip_controls(r, (i - DECK_STRIP) as usize)
        }
        DECK_MASTER => ui_deck::master_controls(r),
        _ => ui_pages::controls(id, r),
    }
}

// ---------------------------------------------------------------- state

/// The drag in progress: parameter, its position and the mouse y at the
/// start, the travel for the full range.
static DRAG: Mutex<Option<(usize, f32, f32, f32)>> = Mutex::new(None);
/// The control under the mouse (display, index), for the highlight.
static HOVER: Mutex<Option<(u32, usize)>> = Mutex::new(None);
/// STORE pressed: the next snapshot key stores.
pub(crate) static STORE_ARMED: AtomicBool = AtomicBool::new(false);
/// What a meter shows: dB, falling back slowly.
static METERS: Mutex<([f32; 2 * TRACKS + 2], Option<std::time::Instant>)> =
    Mutex::new(([-90.0; 2 * TRACKS + 2], None));

pub(crate) fn hover_of(id: u32) -> Option<usize> {
    HOVER
        .lock()
        .ok()
        .and_then(|h| *h)
        .filter(|(d, _)| *d == id)
        .map(|(_, i)| i)
}

pub(crate) fn dragging(p: usize) -> bool {
    DRAG.lock().ok().and_then(|d| *d).is_some_and(|d| d.0 == p)
}

/// The meters in dB (tracks L/R, then master L/R), falling about 18 dB a
/// second after a peak.
pub(crate) fn meters(shared: &Shared) -> [f32; 2 * TRACKS + 2] {
    let mut m = METERS.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let dt =
        m.1.map(|t| now.duration_since(t).as_secs_f32())
            .unwrap_or(1.0);
    if dt < 0.012 && m.1.is_some() {
        return m.0;
    }
    m.1 = Some(now);
    for (i, held) in m.0.iter_mut().enumerate() {
        let slot = if i < 2 * TRACKS {
            scope::TRACK + (i / 2) * scope::T_STRIDE + i % 2
        } else {
            scope::MASTER_L + i - 2 * TRACKS
        };
        let db = to_db(sget(shared, slot));
        *held = db.max(*held - 18.0 * dt).max(-90.0);
    }
    m.0
}

pub(crate) fn to_db(lin: f32) -> f32 {
    20.0 * lin.max(1e-5).log10()
}

pub(crate) fn page(shared: &Shared) -> u8 {
    sget(shared, SCOPE_PAGE) as u8
}

pub(crate) fn set_page(shared: &Shared, p: u8) {
    sset(shared, SCOPE_PAGE, p as f32);
}

fn pages_count() -> u8 {
    if crate::STANDALONE.load(Ordering::Acquire) {
        crate::layout::PAGES_APP.len() as u8
    } else {
        crate::layout::PAGES_PLUGIN.len() as u8
    }
}

// ---------------------------------------------------------------- helpers

/// Text on a baseline at `y`.
pub(crate) fn txt(c: &mut Canvas, x: f32, y: f32, size: f32, align: Align, col: Rgb, text: &str) {
    c.text(Face::Sans, size, x, y - size * 0.78, align, col, 1.0, text);
}

pub(crate) fn mono(c: &mut Canvas, x: f32, y: f32, size: f32, align: Align, col: Rgb, text: &str) {
    c.text(Face::Mono, size, x, y - size * 0.78, align, col, 1.0, text);
}

/// Spaced capitals, engraved on the black panel.
pub(crate) fn engrave(
    c: &mut Canvas,
    x: f32,
    y: f32,
    size: f32,
    align: Align,
    col: Rgb,
    text: &str,
) {
    c.text_spaced(
        Face::Sans,
        size,
        x,
        y - size * 0.78 + 0.8,
        align,
        Rgb::BLACK,
        0.6,
        text,
        1.2,
    );
    c.text_spaced(
        Face::Sans,
        size,
        x,
        y - size * 0.78,
        align,
        col,
        1.0,
        text,
        1.2,
    );
}

/// A matte black panel with a fine speckle.
pub(crate) fn panel(c: &mut Canvas, r: R) {
    c.gradient(r, 0.0, PANEL_TOP, PANEL_BOT);
    let mut h = 0x9e37_79b9u32 ^ (r.x as u32).wrapping_mul(31) ^ (r.y as u32);
    for _ in 0..(r.w * r.h / 90.0) as usize {
        h ^= h << 13;
        h ^= h >> 17;
        h ^= h << 5;
        let x = r.x + (h % 10_000) as f32 / 10_000.0 * r.w;
        let y = r.y + ((h >> 14) % 10_000) as f32 / 10_000.0 * r.h;
        c.rect(R::new(x, y, 1.0, 1.0), Rgb::WHITE, 0.025);
    }
}

/// A raised module on the panel with two screws.
pub(crate) fn module(c: &mut Canvas, m: R) {
    c.rrect(m, 5.0, Rgb::BLACK, 0.35);
    c.rrect_stroke(m, 5.0, Rgb::WHITE, 0.05, 1.0);
    for y in [m.y + 6.0, m.bottom() - 6.0] {
        c.circle(m.right() - 7.0, y, 2.0, Rgb(80, 78, 74), 1.0);
        c.line(
            m.right() - 8.4,
            y,
            m.right() - 5.6,
            y,
            Rgb(30, 30, 30),
            1.0,
            0.8,
        );
    }
}

/// A small console key: a dark cap, lit in a colour when on.
pub(crate) fn key_cap(c: &mut Canvas, r: R, lit: Option<Rgb>, label: &str, size: f32, hot: bool) {
    c.rrect(r.grow(1.0), 3.5, Rgb::BLACK, 0.8);
    match lit {
        Some(col) => {
            c.gradient(r, 3.0, col.mix(Rgb::WHITE, 0.15), col.mix(Rgb::BLACK, 0.25));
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
            let (a, b) = if hot {
                (Rgb(66, 63, 60), Rgb(38, 37, 36))
            } else {
                (Rgb(52, 50, 48), Rgb(30, 29, 28))
            };
            c.gradient(r, 3.0, a, b);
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

/// A console knob in the rect's centre (the rect is the hit area): the
/// label above, the value under it while touched.
/// The hardware knob tag ("K1", `niruaudio::hw`) of parameter `p`, if it
/// has one, at the top left of knob `r` (`cknob`'s rectangle).
pub(crate) fn hw_knob_tag(c: &mut Canvas, r: R, p: usize, shared: &Shared, pal: &Palette) {
    if let Some(k) = crate::HW_KNOBS.iter().position(|k| k.param == p) {
        let rad = (r.w.min(r.h - 22.0) * 0.5 - 2.0).clamp(7.0, 30.0);
        let (x, y) = (r.cx(), r.y + 12.0 + rad + 1.0);
        niruaudio::hw::draw_tag(c, x - rad - 12.0, y - rad, k, shared.hw.get(k), pal);
    }
}

/// The tag of a fader's hardware knob, above the fader `f`.
pub(crate) fn hw_fader_tag(c: &mut Canvas, f: R, p: usize, shared: &Shared, pal: &Palette) {
    if let Some(k) = crate::HW_KNOBS.iter().position(|k| k.param == p) {
        niruaudio::hw::draw_tag(c, f.x - 22.0, f.y + 4.0, k, shared.hw.get(k), pal);
    }
}

pub(crate) fn cknob(c: &mut Canvas, r: R, p: usize, v: f32, label: &str, pal: &Palette, hot: bool) {
    let info = &PARAMS[p];
    let rad = (r.w.min(r.h - 22.0) * 0.5 - 2.0).clamp(7.0, 30.0);
    let (x, y) = (r.cx(), r.y + 12.0 + rad + 1.0);
    engrave(c, x, r.y + 8.0, 7.0, Align::Center, INK_DIM, label);
    let n = info.to_normalized(v).clamp(0.0, 1.0);
    let a0 = (-135.0f32).to_radians();
    let a1 = 135.0f32.to_radians();
    let av = a0 + (a1 - a0) * n;
    let bip = info.min < 0.0 && info.max > 0.0;
    let from = if bip { 0.0 } else { a0 };
    c.circle(x + 0.8, y + 1.6, rad, Rgb::BLACK, 0.5);
    c.arc(x, y, rad + 2.5, a0, a1, Rgb::BLACK, 0.8, 2.4);
    let (lo, hi) = if av < from { (av, from) } else { (from, av) };
    c.arc(
        x,
        y,
        rad + 2.5,
        lo,
        hi,
        pal.accent,
        if hot { 1.0 } else { 0.8 },
        2.4,
    );
    c.disc(x, y, rad - 1.0, Rgb(70, 67, 64), Rgb(24, 23, 22));
    c.ring(x, y, rad - 1.0, Rgb::BLACK, 0.7, 1.0);
    let (s, co) = (av.sin(), av.cos());
    c.line(
        x + s * rad * 0.2,
        y - co * rad * 0.2,
        x + s * (rad - 2.0),
        y - co * (rad - 2.0),
        if hot { pal.accent } else { INK },
        1.0,
        1.8,
    );
    if hot {
        mono(
            c,
            x,
            r.bottom() - 1.0,
            7.5,
            Align::Center,
            pal.accent,
            &info.format(v),
        );
    }
}

/// A vertical LED ladder, -54 to 0 dB.
pub(crate) fn ladder(c: &mut Canvas, r: R, db: f32, pal: &Palette) {
    let n = 16;
    let gap = 2.0;
    let h = (r.h - gap * (n - 1) as f32) / n as f32;
    for k in 0..n {
        let at = -54.0 + 54.0 * k as f32 / (n - 1) as f32;
        let y = r.bottom() - (k + 1) as f32 * h - k as f32 * gap;
        let col = if k >= n - 1 {
            RED
        } else if k >= n - 4 {
            AMBER
        } else {
            GREEN.mix(pal.accent, 0.3)
        };
        let on = db >= at - 0.5;
        c.rrect(
            R::new(r.x, y, r.w, h),
            1.0,
            if on { col } else { col.mix(Rgb::BLACK, 0.84) },
            1.0,
        );
    }
}

/// A fader's slot and scale (background).
pub(crate) fn fader_slot(c: &mut Canvas, f: R, p: usize, marks: &[(f32, &str)]) {
    let slot = R::new(f.cx() - 2.5, f.y + 12.0, 5.0, f.h - 24.0);
    c.rrect(slot, 2.5, SLOT, 1.0);
    c.rect(R::new(slot.right(), slot.y, 1.0, slot.h), Rgb::WHITE, 0.08);
    let travel = f.h - 28.0;
    for (db, label) in marks {
        let n = PARAMS[p].to_normalized(*db);
        let y = f.y + 14.0 + (1.0 - n) * travel;
        c.line(f.right() - 3.0, y, f.right() + 2.0, y, INK_DIM, 0.9, 1.0);
        if !label.is_empty() {
            mono(
                c,
                f.right() + 4.0,
                y + 3.0,
                7.0,
                Align::Left,
                INK_DIM,
                label,
            );
        }
    }
}

/// A fader cap at the value.
pub(crate) fn fader_cap(c: &mut Canvas, f: R, p: usize, v: f32, pal: &Palette, hot: bool) {
    let n = PARAMS[p].to_normalized(v).clamp(0.0, 1.0);
    let travel = f.h - 28.0;
    let cap = R::new(f.x + 4.0, f.y + (1.0 - n) * travel, f.w - 8.0, 28.0);
    c.rrect(cap.grow(1.5), 3.0, Rgb::BLACK, 0.7);
    c.gradient(cap, 2.5, Rgb(192, 186, 176), Rgb(106, 100, 92));
    c.rect(
        R::new(cap.x, cap.cy() - 1.0, cap.w, 2.0),
        pal.accent.mix(Rgb::BLACK, 0.3),
        0.95,
    );
    for k in [-8.0, -4.5, 4.5, 8.0] {
        c.rect(
            R::new(cap.x + 3.0, cap.cy() + k, cap.w - 6.0, 1.0),
            Rgb(60, 58, 54),
            0.6,
        );
    }
    if hot {
        c.rrect_stroke(cap.grow(1.0), 3.0, pal.accent, 0.8, 1.2);
    }
}

pub(crate) const FADER_MARKS: [(f32, &str); 6] = [
    (6.0, "+6"),
    (0.0, "0"),
    (-6.0, "6"),
    (-12.0, "12"),
    (-24.0, "24"),
    (-48.0, "48"),
];

/// An LCD window in the theme's LCD colours.
pub(crate) fn lcd(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r.grow(1.5), 4.0, Rgb::BLACK, 0.85);
    c.rrect(r, 3.0, pal.lcd_bg, 1.0);
    c.rect(
        R::new(r.x + 3.0, r.y + 1.0, r.w - 6.0, 1.0),
        Rgb::WHITE,
        0.06,
    );
}

/// Retro text that fits `w` (smaller dots for a long text), from `x`.
pub(crate) fn retro_fit(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    px: f32,
    pal: &Palette,
    text: &str,
) {
    let n = text.chars().count().max(1) as f32;
    let px = px.min(w / (8.0 * n));
    c.retro(x, y, px, pal.lcd_on, None, text);
}

pub(crate) fn source_names(v: &[f32], t: usize) -> (&'static str, &'static str) {
    let s = (v[tp(t, T_SOURCE)] as usize).min(SOURCES.len() - 1);
    let k = (v[tp(t, T_VARIANT)] as usize).min(5);
    (SOURCES[s], VARIANT_NAMES[s][k])
}

fn seed_now() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ d.as_secs() as u32)
        .unwrap_or(1)
}

fn hash(parts: &[u64]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        h ^= *p;
        h = h.wrapping_mul(0x1000_0000_01b3);
        h ^= h >> 29;
    }
    h
}

// ---------------------------------------------------------------- the kit's hooks

pub fn draw_background(id: u32, c: &mut Canvas, r: R, pal: &Palette) {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::draw_background(id, c, r, pal);
    }
    match id {
        DECK_TOP => ui_deck::top_background(c, r, pal),
        i if (DECK_STRIP..DECK_STRIP + TRACKS as u32).contains(&i) => {
            ui_deck::strip_background(c, r, (i - DECK_STRIP) as usize)
        }
        DECK_MASTER => ui_deck::master_background(c, r),
        _ => ui_pages::draw_background(id, c, r, pal),
    }
}

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::draw(id, c, r, shared, pal);
    }
    match id {
        DECK_TOP => ui_deck::draw_top(c, r, shared, pal),
        i if (DECK_STRIP..DECK_STRIP + TRACKS as u32).contains(&i) => {
            ui_deck::draw_strip(c, r, shared, pal, (i - DECK_STRIP) as usize)
        }
        DECK_MASTER => ui_deck::draw_master(c, r, shared, pal),
        _ => ui_pages::draw(id, c, r, shared, pal),
    }
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::look(id, shared);
    }
    let q = |slot: usize, k: f32| (sget(shared, slot) * k).floor() as i64 as u64;
    // The hardware knobs' tags light and point while they move.
    let gen = shared.generation() ^ (shared.hw.look() as u64) << 40;
    let hov = hover_of(id).map(|i| i as u64 + 1).unwrap_or(0);
    let drag = DRAG
        .lock()
        .ok()
        .and_then(|d| *d)
        .map(|d| d.0 as u64 + 1)
        .unwrap_or(0);
    match id {
        DECK_TOP => hash(&[
            gen,
            q(scope::REEL, 64.0),
            q(scope::TAPE_SECS, 1.0),
            q(scope::BEATS, 1.0),
            q(scope::BPM, 1.0),
            q(scope::PLAYING, 1.0),
            q(scope::SNAP_NOW, 1.0),
            q(scope::MORPH, 40.0),
            q(scope::BOUNCE_STATE, 1.0),
            q(scope::BOUNCE_PROGRESS, 50.0),
            q(scope::NOTE_ACT, 1.0),
            shared.status_gen.load(Ordering::Acquire),
            hov,
        ]),
        i if (DECK_STRIP..DECK_STRIP + TRACKS as u32).contains(&i) => {
            let t = (i - DECK_STRIP) as usize;
            let m = meters(shared);
            let b = scope::TRACK + t * scope::T_STRIDE;
            hash(&[
                gen,
                (m[2 * t] * 0.5).floor() as i64 as u64,
                (m[2 * t + 1] * 0.5).floor() as i64 as u64,
                q(b + scope::T_HELD, 1.0),
                q(b + scope::T_ACTIVE, 1.0),
                hov,
                drag,
            ])
        }
        DECK_MASTER | MASTER_METERS => {
            let m = meters(shared);
            hash(&[
                gen,
                (m[2 * TRACKS] * 0.5).floor() as i64 as u64,
                (m[2 * TRACKS + 1] * 0.5).floor() as i64 as u64,
                q(scope::GLUE_GR, 5.0),
                q(scope::LIMIT_GR, 5.0),
                q(scope::FREEZE, 20.0),
                q(scope::SNAP_NOW, 1.0),
                q(scope::MORPH, 40.0),
                STORE_ARMED.load(Ordering::Relaxed) as u64,
                hov,
                drag,
            ])
        }
        _ => ui_pages::look(id, shared, hash(&[gen, hov, drag])),
    }
}

pub fn frame_rate(_shared: &Shared) -> u32 {
    0
}

fn step(shared: &Shared, p: usize, dy: f32, fine: bool) {
    let info = &PARAMS[p];
    if info.is_stepped() {
        let v = (shared.get(p) + dy.signum()).clamp(info.min, info.max);
        shared.edit(p, v, Gesture::Single);
    } else {
        let d = if fine { 0.004 } else { 0.02 };
        let n = (info.to_normalized(shared.get(p)) + dy.signum() * d).clamp(0.0, 1.0);
        shared.edit(p, info.from_normalized(n), Gesture::Single);
    }
}

pub(crate) fn act(a: Act, shift: bool, shared: &Shared) {
    match a {
        Act::Page(p) => set_page(shared, p),
        Act::Snap(s) => {
            if shift || STORE_ARMED.swap(false, Ordering::AcqRel) {
                snap::store(shared, s);
                shared.set_status(&format!("Snapshot {} stored", s + 1));
            } else {
                shared.edit(SNAPSHOT, s as f32, Gesture::Single);
            }
        }
        Act::Store => {
            let on = !STORE_ARMED.load(Ordering::Relaxed);
            STORE_ARMED.store(on, Ordering::Relaxed);
            shared.set_status(if on {
                "Click a snapshot to store the sound in it"
            } else {
                ""
            });
        }
        Act::Clear => {
            let s = shared.get(SNAPSHOT) as usize;
            snap::clear(shared, s);
            shared.set_status(&format!("Snapshot {} cleared", s + 1));
        }
        Act::Mutate => {
            snap::apply_mutate(shared, seed_now());
            shared.set_status("Mutated");
        }
        Act::Bounce => sset(shared, scope::BOUNCE_REQ, 1.0),
        Act::Cancel => sset(shared, scope::BOUNCE_REQ, 2.0),
        Act::ClearBounce(t) => {
            shared.set_string(STR_BOUNCE + t, "");
            shared.mark_dirty();
            shared.set_status(&format!("Track {}: bounce cleared", t + 1));
        }
        Act::Panic => sset(shared, scope::PANIC_REQ, 1.0),
    }
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::mouse(id, ev, x, y, r, shared);
    }
    // The kit gives the mouse inside the display; the layouts are in
    // editor coordinates.
    let (x, y) = (x + r.x, y + r.y);
    let ctls = controls(id, r);
    let hit = ctls.iter().position(|c| c.rect.contains(x, y));
    match ev {
        MouseEvent::Move => {
            let mut h = HOVER.lock().unwrap_or_else(|e| e.into_inner());
            let now = hit.map(|i| (id, i));
            if *h != now {
                *h = now;
            }
            false
        }
        MouseEvent::Drag => {
            let d = *DRAG.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((p, n0, y0, travel)) = d {
                let n = (n0 + (y0 - y) / travel).clamp(0.0, 1.0);
                shared.edit(p, PARAMS[p].from_normalized(n), Gesture::Drag);
                return true;
            }
            false
        }
        MouseEvent::Up => {
            let d = DRAG.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some((p, ..)) = d {
                shared.edit(p, shared.get(p), Gesture::End);
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, shift } => {
            let Some(i) = hit else { return false };
            match ctls[i].kind {
                Kind::Knob(p) | Kind::Fader(p) => {
                    step(shared, p, dy, shift);
                    true
                }
                _ => false,
            }
        }
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            let Some(i) = hit else { return false };
            let c = ctls[i];
            match c.kind {
                Kind::Knob(p) | Kind::Fader(p) => {
                    if double || button == 3 {
                        shared.edit(p, PARAMS[p].default, Gesture::Single);
                        return true;
                    }
                    let travel = match c.kind {
                        Kind::Fader(_) => (c.rect.h - 28.0).max(40.0),
                        _ => 160.0,
                    } * if shift { 6.0 } else { 1.0 };
                    let n0 = PARAMS[p].to_normalized(shared.get(p));
                    *DRAG.lock().unwrap_or_else(|e| e.into_inner()) = Some((p, n0, y, travel));
                    shared.edit(p, shared.get(p), Gesture::Begin);
                    true
                }
                Kind::Toggle(p) => {
                    let v = if shared.get(p) >= 0.5 { 0.0 } else { 1.0 };
                    shared.edit(p, v, Gesture::Single);
                    true
                }
                Kind::Set(p, v) => {
                    shared.edit(p, v, Gesture::Single);
                    true
                }
                Kind::Act(a) => {
                    act(a, shift, shared);
                    true
                }
            }
        }
    }
}

pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    if ev.ctrl || ev.alt {
        return false;
    }
    // The standalone app's keys first (its LIVE page reuses 1-4 and P).
    if crate::STANDALONE.load(Ordering::Acquire) && crate::ui_app::key(ev, shared) {
        return true;
    }
    // F1..F8 recall a snapshot, Shift stores (keysyms 0xffbe..0xffc5).
    if (0xffbe..=0xffc5).contains(&ev.sym) {
        act(Act::Snap((ev.sym - 0xffbe) as usize), ev.shift, shared);
        return true;
    }
    if ev.key == Some(Key::Escape) {
        act(Act::Panic, false, shared);
        shared.set_status("Panic: all sound stopped");
        return true;
    }
    if ev.key == Some(Key::Tab) {
        let n = pages_count();
        let p = page(shared);
        set_page(
            shared,
            if ev.shift {
                (p + n - 1) % n
            } else {
                (p + 1) % n
            },
        );
        return true;
    }
    let Some(t) = ev.text.as_deref() else {
        return false;
    };
    let to = match t {
        "d" | "D" => PAGE_DECK,
        "1" | "2" | "3" | "4" => PAGE_TRACK + (t.as_bytes()[0] - b'1'),
        "m" | "M" => PAGE_MASTER,
        "s" | "S" => PAGE_SNAP,
        "p" | "P" => PAGE_PLAY,
        "x" | "X" => {
            act(Act::Mutate, false, shared);
            return true;
        }
        _ => return false,
    };
    set_page(shared, to);
    true
}

/// The keys, for the help line.
pub const KEYS_HELP: &str = "D 1-4 M S P pages, F1-F8 snapshots";

pub fn help(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::help(id, x, y, r, shared);
    }
    let (x, y) = (x + r.x, y + r.y);
    let c = controls(id, r)
        .into_iter()
        .find(|c| c.rect.contains(x, y))?;
    Some(match c.kind {
        Kind::Knob(p) | Kind::Fader(p) | Kind::Toggle(p) => {
            let i = &PARAMS[p];
            let v = i.format(shared.get(p));
            if i.help.is_empty() {
                format!("{}: {v}", i.name)
            } else {
                format!("{}  ({v})", i.help)
            }
        }
        Kind::Set(p, v) => match track_of(p) {
            Some((t, T_VARIANT)) => {
                let s = (shared.get(tp(t, T_SOURCE)) as usize).min(SOURCES.len() - 1);
                format!("{} {}", SOURCES[s], VARIANT_NAMES[s][(v as usize).min(5)])
            }
            _ => format!("{}: {}", PARAMS[p].name, PARAMS[p].format(v)),
        },
        Kind::Act(a) => match a {
            Act::Page(p) if (PAGE_TRACK..PAGE_TRACK + 4).contains(&p) => {
                format!("Open track {}", p - PAGE_TRACK + 1)
            }
            Act::Page(_) => "Open the page".into(),
            Act::Snap(s) => format!("Snapshot {}: click recalls, Shift stores", s + 1),
            Act::Store => "Store: the next snapshot clicked".into(),
            Act::Clear => "Empty the current snapshot".into(),
            Act::Mutate => "Move the sound a little (X)".into(),
            Act::Bounce => "Bounce the chosen tracks at the bar".into(),
            Act::Cancel => "Cancel the bounce".into(),
            Act::ClearBounce(_) => "Forget this track's bounce".into(),
            Act::Panic => "Stop all sound (Escape)".into(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{editor_spec, BODY};
    use niruaudio::gui::Widget;

    #[test]
    fn every_track_and_sound_parameter_has_a_control() {
        let spec = editor_spec();
        let mut used = std::collections::HashSet::new();
        for w in &spec.widgets {
            match w {
                Widget::Knob { param, .. }
                | Widget::Switch { param, .. }
                | Widget::Toggle { param, .. } => {
                    used.insert(*param);
                }
                Widget::Display { id, rect } => {
                    for c in controls(*id, *rect) {
                        if let Some(p) = c.param() {
                            used.insert(p);
                        }
                    }
                }
                _ => {}
            }
        }
        for p in &used {
            assert!(*p < PARAM_COUNT);
        }
        for (i, info) in PARAMS.iter().enumerate().take(PARAM_COUNT) {
            assert!(used.contains(&i), "{} has no control", info.key);
        }
    }

    #[test]
    fn controls_do_not_overlap() {
        let spec = editor_spec();
        for w in &spec.widgets {
            if let Widget::Display { id, rect } = w {
                let cs = controls(*id, *rect);
                for (i, a) in cs.iter().enumerate() {
                    assert!(
                        a.rect.x >= rect.x - 0.5
                            && a.rect.right() <= rect.right() + 0.5
                            && a.rect.y >= rect.y - 0.5
                            && a.rect.bottom() <= rect.bottom() + 0.5,
                        "display {id} control {i} outside"
                    );
                    for b in cs.iter().skip(i + 1) {
                        assert!(
                            !a.rect.shrink(0.5).intersects(&b.rect.shrink(0.5)),
                            "display {id}: {a:?} {b:?}"
                        );
                    }
                }
            }
        }
        let _ = BODY;
    }
}

/// Hovers the centre of every control of every display through the real
/// editor (`gui::probe`, the path a host window takes) at scale 1.0 and
/// 1.5: the display must find that very control, and have help for it.
#[cfg(test)]
mod click_tests {
    use super::*;
    use niruaudio::gui::editor::{ALL_PAGES, MODAL_PAGE};
    use niruaudio::gui::probe::Probe;

    #[test]
    fn every_control_answers_where_it_is_drawn() {
        for s in [1.0f32, 1.5] {
            let mut p = Probe::new::<crate::Niru4T>(s);
            let mut checked = 0;
            for (id, rect, page) in p.displays() {
                if page == MODAL_PAGE || id >= crate::ui_app::BASE {
                    continue;
                }
                if page != ALL_PAGES {
                    p.page(page as usize);
                }
                let ctls = controls(id, rect);
                for (i, c) in ctls.iter().enumerate() {
                    let (x, y) = (c.rect.cx(), c.rect.cy());
                    let want = ctls.iter().position(|q| q.rect.contains(x, y));
                    *HOVER.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    p.move_to(x, y);
                    let got = HOVER.lock().unwrap_or_else(|e| e.into_inner()).map(|h| h.1);
                    assert_eq!(got, want, "display {id} control {i} {:?} at {s}", c.kind);
                    let t = help(id, x - rect.x, y - rect.y, rect, &p.shared);
                    assert!(t.is_some(), "display {id} control {i}: no help");
                    checked += 1;
                }
            }
            assert!(checked > 20, "{checked} controls");
        }
    }
}

//! The standalone app's pages and what the app hands them.
//!
//! LIVE is the page to play from, readable at a distance: the preset's
//! name large, the eight snapshots with the morph, tempo and bar, the four
//! tracks' sources and levels, and the app's buttons. SETUP chooses the
//! audio output and its buffer, the MIDI input (every port by its real
//! name, or all of them), a MIDI channel filter and MIDI clock in, and
//! shows where recordings go.
//!
//! The app (`bin/niru4tdarkness.rs`) puts its [`AppHooks`] in [`APP`]
//! before the window opens; without them (the plugin, pictures) the pages
//! draw an empty state. Preset stepping, snapshots and panic need nothing
//! from the app and are here, with the session helpers the app and the
//! tests share.
use crate::engine::{scope, sget, sset};
use crate::layout::PAGE_LIVE;
use crate::params::*;
use crate::ui::{engrave, key_cap, lcd, mono, panel, retro_fit, txt, GREEN, INK, INK_DIM, RED};
use niruaudio::gui::canvas::{Align, Canvas, R};
use niruaudio::gui::editor::{self, MouseEvent};
use niruaudio::gui::keys::KeyEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::plugin::{load_state, save_state};
use niruaudio::preset::{self, Preset};
use niruaudio::shared::{Gesture, Shared};
use std::sync::Mutex;

pub const BASE: u32 = 1000;
pub const LIVE: u32 = BASE;
pub const SETUP: u32 = BASE + 1;

// ---------------------------------------------------------------- the app

// The app's state, its actions and the hooks live in the shared app host
// (`niruapp`, since 0.28).
pub use niruapp::{AppAction, AppHooks, AppState, APP};

fn app_state() -> AppState {
    APP.get().map(|a| a.state()).unwrap_or_default()
}

fn app(a: AppAction) {
    if let Some(h) = APP.get() {
        h.act(a);
    }
}

// ---------------------------------------------------------------- presets and session

/// Every preset the app steps through: the factory ones, then the user's.
pub fn presets() -> Vec<Preset> {
    let mut v: Vec<Preset> = crate::FACTORY
        .iter()
        .map(|t| preset::parse_preset(&PARAMS, t, true))
        .collect();
    if let Some(d) = preset::user_dir(crate::INFO.slug) {
        v.extend(preset::list_user(&PARAMS, &d));
    }
    v
}

/// The presets' names for the LIVE page, read again every few seconds
/// (not from disk every frame).
fn preset_names() -> Vec<String> {
    type Cache = Option<(std::time::Instant, Vec<String>)>;
    static CACHE: Mutex<Cache> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match c.as_ref() {
        Some((t, v)) if t.elapsed() < std::time::Duration::from_secs(3) => v.clone(),
        _ => {
            let v: Vec<String> = presets().into_iter().map(|p| p.name).collect();
            *c = Some((std::time::Instant::now(), v.clone()));
            v
        }
    }
}

/// Load a preset as the editor does: values, its samples and bounces
/// (a preset without them clears them) and its snapshots.
pub fn load_preset(shared: &Shared, p: &Preset, notify_host: bool) {
    shared.apply(&p.values, &p.name, notify_host);
    for (slot, key) in STRING_KEYS.iter().enumerate() {
        shared.set_string(slot, &p.string_path(key));
    }
    if let Some(d) = &p.data {
        shared.set_data_hex(d);
    }
}

/// The preset `dir` steps from the one loaded (wrapping); its name.
pub fn step_preset(shared: &Shared, dir: i32) -> Option<String> {
    let list = presets();
    if list.is_empty() {
        return None;
    }
    let name = shared.preset_name();
    let n = list.len() as i32;
    let i = match list.iter().position(|p| p.name == name) {
        Some(i) => (i as i32 + dir).rem_euclid(n),
        None if dir > 0 => 0,
        None => n - 1,
    };
    let p = &list[i as usize];
    load_preset(shared, p, true);
    Some(p.name.clone())
}

/// The session as text: the whole state, bounces included (they live in
/// the text slots).
pub fn session_text(shared: &Shared) -> String {
    save_state::<crate::Niru4T>(shared)
}

/// The last session from its text; without one (or not ours) the factory
/// Init. True when the session was restored.
pub fn restore_session(shared: &Shared, text: Option<&str>) -> bool {
    if let Some(t) = text {
        if load_state::<crate::Niru4T>(shared, t) {
            return true;
        }
    }
    if let Some(t) = crate::FACTORY.first() {
        load_preset(shared, &preset::parse_preset(&PARAMS, t, true), false);
    }
    false
}

/// Recall snapshot `s` (0..8).
pub fn recall(shared: &Shared, s: usize) {
    shared.edit(SNAPSHOT, s.min(7) as f32, Gesture::Single);
    shared.set_status(&format!("Snapshot {}", s + 1));
}

pub fn panic(shared: &Shared) {
    sset(shared, scope::PANIC_REQ, 1.0);
    shared.set_status("Panic: all sound stopped");
}

// ---------------------------------------------------------------- keys

/// The app's keys, before the editor's: Space plays or stops and L opens
/// LIVE anywhere; on LIVE 1-8 recall a snapshot, [ and ] step the preset,
/// P is panic, F full screen and R records.
pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    if ev.ctrl || ev.alt {
        return false;
    }
    let Some(t) = ev.text.as_deref() else {
        return false;
    };
    match t {
        " " => {
            app(AppAction::Play);
            return true;
        }
        "l" | "L" => {
            crate::ui::set_page(shared, PAGE_LIVE);
            return true;
        }
        _ => {}
    }
    if crate::ui::page(shared) != PAGE_LIVE {
        return false;
    }
    match t {
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" => {
            recall(shared, (t.as_bytes()[0] - b'1') as usize)
        }
        "[" | "]" => {
            if let Some(n) = step_preset(shared, if t == "]" { 1 } else { -1 }) {
                shared.set_status(&format!("Preset: {n}"));
            }
        }
        "p" | "P" => panic(shared),
        "f" | "F" => app(AppAction::Fullscreen),
        "r" | "R" => app(AppAction::Record),
        _ => return false,
    }
    true
}

/// The keys, for the LIVE page and the help.
pub const LIVE_KEYS: &str =
    "1-8 SNAPSHOT   [ ] PRESET   SPACE PLAY/STOP   R RECORD   P PANIC   F FULL SCREEN   TAB PAGES";

// ---------------------------------------------------------------- layout

/// What a spot on the app's pages does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Snap(usize),
    /// A LIVE button (`LIVE_BUTTONS`).
    Button(usize),
    /// A row of the device list (an index into `AppState::devices`).
    Device(usize),
    Advanced,
    Buffer(usize),
    /// A row of the MIDI list (an index into `AppState::midi_inputs`).
    Midi(usize),
    ChannelDown,
    ChannelUp,
    Clock,
    Record,
    /// NIRU SYNC (SETUP): on or off, over the LAN, MIDI clock out.
    Sync,
    SyncLan,
    ClockOut,
}

const ROW: f32 = 24.0;
/// Rows each SETUP list shows (the wheel scrolls longer ones).
pub const LIST_ROWS: usize = 9;

fn preset_box(r: R) -> R {
    R::new(r.x + 24.0, r.y + 16.0, 600.0, 80.0)
}

fn tempo_box(r: R) -> R {
    R::new(r.x + 640.0, r.y + 16.0, r.w - 664.0, 80.0)
}

pub fn snap_rect(r: R, s: usize) -> R {
    let w = (r.w - 48.0 - 7.0 * 8.0) / 8.0;
    R::new(r.x + 24.0 + s as f32 * (w + 8.0), r.y + 124.0, w, 44.0)
}

fn track_rect(r: R, t: usize) -> R {
    let w = (r.w - 48.0 - 3.0 * 12.0) / 4.0;
    R::new(r.x + 24.0 + t as f32 * (w + 12.0), r.y + 196.0, w, 136.0)
}

/// The LIVE page's buttons (the seventh, SYNC, since 0.31).
pub const LIVE_BUTTONS: usize = 7;

pub fn live_button_rect(r: R, i: usize) -> R {
    let n = LIVE_BUTTONS as f32;
    let w = (r.w - 48.0 - (n - 1.0) * 10.0) / n;
    R::new(
        r.x + 24.0 + i as f32 * (w + 10.0),
        r.bottom() - 56.0,
        w,
        42.0,
    )
}

pub fn live_hits(r: R) -> Vec<(R, Hit)> {
    let mut v: Vec<(R, Hit)> = (0..8).map(|s| (snap_rect(r, s), Hit::Snap(s))).collect();
    v.extend((0..LIVE_BUTTONS).map(|i| (live_button_rect(r, i), Hit::Button(i))));
    v
}

fn live_buttons(st: &AppState) -> [(&'static str, bool); LIVE_BUTTONS] {
    [
        ("< PRESET", false),
        ("PRESET >", false),
        (
            if st.clock_in && st.clock_running {
                "CLOCK IN"
            } else if st.playing {
                "STOP"
            } else {
                "PLAY"
            },
            st.playing || st.clock_running,
        ),
        (
            if st.recording { "STOP REC" } else { "RECORD" },
            st.recording,
        ),
        ("PANIC", false),
        (
            if st.fullscreen {
                "WINDOW"
            } else {
                "FULL SCREEN"
            },
            st.fullscreen,
        ),
        (if st.sync { "SYNC: AUTO" } else { "SYNC: OFF" }, st.sync),
    ]
}

/// SETUP's two columns.
fn left_col(r: R) -> R {
    R::new(r.x + 24.0, r.y + 16.0, 452.0, r.h - 32.0)
}

fn right_col(r: R) -> R {
    R::new(r.x + 504.0, r.y + 16.0, r.w - 528.0, r.h - 32.0)
}

fn list_rect(col: R) -> R {
    R::new(col.x, col.y + 40.0, col.w, LIST_ROWS as f32 * ROW)
}

/// The first row each list shows (the device list, the MIDI list).
static SCROLL: Mutex<[usize; 2]> = Mutex::new([0, 0]);

fn first_row(list: usize, len: usize) -> usize {
    let s = SCROLL.lock().unwrap_or_else(|e| e.into_inner())[list];
    s.min(len.saturating_sub(LIST_ROWS))
}

fn scroll(list: usize, len: usize, dy: f32) {
    let mut s = SCROLL.lock().unwrap_or_else(|e| e.into_inner());
    let cur = s[list].min(len.saturating_sub(LIST_ROWS));
    s[list] = if dy > 0.0 {
        cur.saturating_sub(1)
    } else {
        (cur + 1).min(len.saturating_sub(LIST_ROWS))
    };
}

fn buffer_rect(col: R, i: usize) -> R {
    R::new(col.x + i as f32 * 74.0, col.y + 336.0, 68.0, 28.0)
}

fn advanced_rect(col: R) -> R {
    R::new(
        col.x,
        col.y + 40.0 + LIST_ROWS as f32 * ROW + 10.0,
        230.0,
        28.0,
    )
}

fn channel_rects(col: R) -> (R, R, R) {
    let y = col.y + 40.0 + LIST_ROWS as f32 * ROW + 10.0;
    (
        R::new(col.x, y, 32.0, 28.0),
        R::new(col.x + 38.0, y, 120.0, 28.0),
        R::new(col.x + 164.0, y, 32.0, 28.0),
    )
}

fn clock_rect(col: R) -> R {
    R::new(col.x, col.y + 336.0, 200.0, 28.0)
}

/// NIRU SYNC's row on SETUP: SYNC, LAN, CLOCK OUT.
fn sync_rects(col: R) -> (R, R, R) {
    let y = col.y + 376.0;
    (
        R::new(col.x, y, 130.0, 28.0),
        R::new(col.x + 138.0, y, 70.0, 28.0),
        R::new(col.x + 216.0, y, 200.0, 28.0),
    )
}

fn record_rect(col: R) -> R {
    R::new(col.x, col.bottom() - 30.0, 150.0, 28.0)
}

pub fn setup_hits(r: R, st: &AppState) -> Vec<(R, Hit)> {
    let (lc, rc) = (left_col(r), right_col(r));
    let mut v = Vec::new();
    for (list, len, col) in [(0, st.devices.len(), lc), (1, st.midi_inputs.len(), rc)] {
        let lr = list_rect(col);
        let first = first_row(list, len);
        for k in 0..LIST_ROWS.min(len - first.min(len)) {
            let row = R::new(lr.x, lr.y + k as f32 * ROW, lr.w, ROW - 2.0);
            let i = first + k;
            v.push((
                row,
                if list == 0 {
                    Hit::Device(i)
                } else {
                    Hit::Midi(i)
                },
            ));
        }
    }
    v.push((advanced_rect(lc), Hit::Advanced));
    for i in 0..st.buffers.len() {
        v.push((buffer_rect(lc, i), Hit::Buffer(i)));
    }
    let (down, _, up) = channel_rects(rc);
    v.push((down, Hit::ChannelDown));
    v.push((up, Hit::ChannelUp));
    v.push((clock_rect(rc), Hit::Clock));
    let (sy, lan, co) = sync_rects(rc);
    v.push((sy, Hit::Sync));
    v.push((lan, Hit::SyncLan));
    v.push((co, Hit::ClockOut));
    v.push((record_rect(lc), Hit::Record));
    v
}

// ---------------------------------------------------------------- drawing

pub fn draw_background(id: u32, c: &mut Canvas, r: R, _pal: &Palette) {
    panel(c, r);
    match id {
        LIVE => {
            engrave(
                c,
                r.x + 24.0,
                r.y + 116.0,
                10.0,
                Align::Left,
                INK_DIM,
                "SNAPSHOTS",
            );
            for t in 0..TRACKS {
                crate::ui::module(c, track_rect(r, t));
            }
        }
        SETUP => {
            let (lc, rc) = (left_col(r), right_col(r));
            engrave(c, lc.x, lc.y + 10.0, 11.0, Align::Left, INK, "AUDIO OUTPUT");
            engrave(c, rc.x, rc.y + 10.0, 11.0, Align::Left, INK, "MIDI INPUT");
            engrave(c, lc.x, lc.y + 328.0, 10.0, Align::Left, INK_DIM, "BUFFER");
            engrave(
                c,
                rc.x,
                rc.y + 328.0,
                10.0,
                Align::Left,
                INK_DIM,
                "MIDI CLOCK",
            );
            engrave(
                c,
                lc.x,
                lc.bottom() - 40.0,
                10.0,
                Align::Left,
                INK_DIM,
                "RECORDING",
            );
            for col in [lc, rc] {
                c.rrect(list_rect(col).grow(3.0), 4.0, Rgb::BLACK, 0.35);
            }
        }
        _ => {}
    }
}

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let st = app_state();
    match id {
        LIVE => draw_live(c, r, shared, pal, &st),
        SETUP => draw_setup(c, r, pal, &st),
        _ => {}
    }
}

fn hovered(id: u32) -> Option<Hit> {
    match *HOVER.lock().unwrap_or_else(|e| e.into_inner()) {
        Some((i, h)) if i == id => Some(h),
        _ => None,
    }
}

static HOVER: Mutex<Option<(u32, Hit)>> = Mutex::new(None);

/// The MIDI light: on for a moment after a note.
static MIDI_SEEN: Mutex<(u32, Option<std::time::Instant>)> = Mutex::new((0, None));

fn midi_lit(st: &AppState) -> bool {
    let mut m = MIDI_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if m.0 != st.midi_activity {
        // The first look only learns the count.
        if m.1.is_some() || m.0 != 0 {
            m.1 = Some(std::time::Instant::now());
        }
        m.0 = st.midi_activity;
    }
    m.1.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(160))
}

fn tempo_line(shared: &Shared, st: &AppState) -> (f32, String) {
    let bpm = sget(shared, scope::BPM);
    let bpm = if bpm > 1.0 { bpm } else { shared.get(TEMPO) };
    let src = if st.clock_in && st.clock_bpm > 0.0 {
        if st.clock_running {
            "MIDI CLOCK"
        } else {
            "MIDI CLOCK STOPPED"
        }
    } else if st.playing {
        "PLAYING"
    } else {
        "STOPPED"
    };
    // NIRU SYNC: who leads, with the play state.
    if st.sync && !(st.clock_in && st.clock_bpm > 0.0) && st.sync_line != "SYNC OFF" {
        let role = if st.sync_lead {
            "SYNC LEAD"
        } else {
            "SYNC FOLLOW"
        };
        return (bpm, format!("{role} · {src}"));
    }
    (bpm, src.to_string())
}

/// "BAR 3.2" from the song position.
pub fn bar_text(beats: f32, bar_beats: f32) -> String {
    let bb = if bar_beats > 0.1 { bar_beats } else { 4.0 };
    let b = beats.max(0.0);
    let bar = (b / bb).floor() as u32 + 1;
    let beat = (b % bb).floor() as u32 + 1;
    format!("BAR {bar}.{beat}")
}

fn draw_live(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, st: &AppState) {
    let v = shared.snapshot();
    // The preset, large.
    let pb = preset_box(r);
    lcd(c, pb, pal);
    let name = shared.preset_name().to_uppercase();
    retro_fit(c, pb.x + 14.0, pb.y + 14.0, pb.w - 28.0, 5.0, pal, &name);
    let list = preset_names();
    let pos = list.iter().position(|p| *p == shared.preset_name());
    let info = match pos {
        Some(i) => format!("PRESET {} OF {}", i + 1, list.len()),
        None => "PRESET".to_string(),
    };
    mono(
        c,
        pb.x + 14.0,
        pb.bottom() - 10.0,
        11.0,
        Align::Left,
        pal.lcd_dim,
        &if shared.modified() {
            format!("{info}   MODIFIED")
        } else {
            info
        },
    );
    // Tempo, bar, clock.
    let tb = tempo_box(r);
    lcd(c, tb, pal);
    let (bpm, src) = tempo_line(shared, st);
    txt(
        c,
        tb.x + 14.0,
        tb.y + 40.0,
        30.0,
        Align::Left,
        pal.lcd_on,
        &format!("{bpm:.1} BPM"),
    );
    let beats = sget(shared, scope::BEATS);
    let moving = sget(shared, scope::PLAYING) >= 0.5;
    mono(
        c,
        tb.x + 14.0,
        tb.bottom() - 12.0,
        12.0,
        Align::Left,
        pal.lcd_on,
        &bar_text(beats, sget(shared, scope::BAR_BEATS)),
    );
    mono(
        c,
        tb.right() - 12.0,
        tb.bottom() - 12.0,
        11.0,
        Align::Right,
        pal.lcd_dim,
        &src,
    );
    editor::lamp(
        c,
        tb.right() - 20.0,
        tb.y + 20.0,
        6.0,
        pal,
        moving && beats.fract() < 0.25,
    );
    mono(
        c,
        tb.right() - 66.0,
        tb.y + 44.0,
        10.0,
        Align::Left,
        pal.lcd_dim,
        "MIDI",
    );
    editor::lamp(c, tb.right() - 20.0, tb.y + 40.0, 4.0, pal, midi_lit(st));
    // Snapshots: the one chosen lit, a mark on the stored ones, the morph
    // under the one it moves to.
    let chosen = shared.get(SNAPSHOT) as usize;
    let morph = sget(shared, scope::MORPH);
    let hot = hovered(LIVE);
    for s in 0..8 {
        let b = snap_rect(r, s);
        key_cap(
            c,
            b,
            (s == chosen).then_some(pal.accent),
            &format!("{}", s + 1),
            18.0,
            hot == Some(Hit::Snap(s)),
        );
        if crate::snap::stored(shared, s) {
            c.circle(b.right() - 9.0, b.y + 9.0, 2.5, GREEN, 1.0);
        }
    }
    if morph < 0.999 {
        let b = snap_rect(r, chosen.min(7));
        let bar = R::new(b.x, b.bottom() + 6.0, b.w, 5.0);
        c.rrect(bar, 2.0, Rgb(40, 38, 36), 1.0);
        c.rrect(
            R::new(bar.x, bar.y, bar.w * morph.clamp(0.0, 1.0), bar.h),
            2.0,
            pal.accent,
            1.0,
        );
    }
    // The four tracks.
    for t in 0..TRACKS {
        let m = track_rect(r, t).shrink(12.0);
        let (src, var) = crate::ui::source_names(&v, t);
        let muted = v[tp(t, T_MUTE)] >= 0.5;
        let solo = v[tp(t, T_SOLO)] >= 0.5;
        let armed = v[tp(t, T_ARM)] >= 0.5;
        engrave(
            c,
            m.x,
            m.y + 8.0,
            9.0,
            Align::Left,
            INK_DIM,
            &format!("TRACK {}", t + 1),
        );
        let b = scope::TRACK + t * scope::T_STRIDE;
        editor::lamp(
            c,
            m.right() - 6.0,
            m.y + 4.0,
            4.0,
            pal,
            sget(shared, b + scope::T_ACTIVE) > 0.05,
        );
        txt(
            c,
            m.x,
            m.y + 38.0,
            20.0,
            Align::Left,
            if muted { INK_DIM } else { INK },
            &src.to_uppercase(),
        );
        mono(
            c,
            m.x,
            m.y + 58.0,
            11.0,
            Align::Left,
            INK_DIM,
            &var.to_uppercase(),
        );
        for (k, slot) in [scope::T_PEAK_L, scope::T_PEAK_R].iter().enumerate() {
            let db = crate::ui::to_db(sget(shared, b + slot));
            let lvl = ((db + 60.0) / 66.0).clamp(0.0, 1.0);
            let bar = R::new(m.x, m.y + 70.0 + k as f32 * 9.0, m.w, 6.0);
            c.rrect(bar, 1.5, Rgb(30, 29, 28), 1.0);
            let col = if db > -1.0 {
                RED
            } else if muted {
                INK_DIM
            } else {
                GREEN
            };
            c.rrect(R::new(bar.x, bar.y, bar.w * lvl, bar.h), 1.5, col, 1.0);
        }
        let held = sget(shared, b + scope::T_HELD) as u32;
        let mut tags: Vec<String> = Vec::new();
        if muted {
            tags.push("MUTED".into());
        }
        if solo {
            tags.push("SOLO".into());
        }
        if armed {
            tags.push("ARM".into());
        }
        if held > 0 {
            tags.push(format!("{held} HELD"));
        }
        mono(
            c,
            m.x,
            m.bottom() - 2.0,
            10.5,
            Align::Left,
            if muted { RED } else { INK_DIM },
            &tags.join("  "),
        );
    }
    // Recording and the app's message.
    let line_y = r.bottom() - 70.0;
    if st.recording {
        mono(
            c,
            r.x + 24.0,
            line_y,
            12.0,
            Align::Left,
            RED,
            &st.record_info,
        );
    } else {
        mono(c, r.x + 24.0, line_y, 10.5, Align::Left, INK_DIM, LIVE_KEYS);
    }
    if !st.status.is_empty() {
        mono(
            c,
            r.right() - 24.0,
            line_y,
            11.0,
            Align::Right,
            INK,
            &st.status,
        );
    }
    for (i, (label, lit)) in live_buttons(st).iter().enumerate() {
        let col = match i {
            3 => RED,
            _ => pal.accent,
        };
        key_cap(
            c,
            live_button_rect(r, i),
            lit.then_some(col),
            label,
            13.0,
            hot == Some(Hit::Button(i)),
        );
    }
}

/// A list on SETUP: which one (0 devices, 1 MIDI), its rows, the chosen
/// row, which rows are plugged in, the row under the mouse.
struct List<'a> {
    list: usize,
    rows: &'a [String],
    sel: usize,
    present: Option<&'a [bool]>,
    hot: Option<usize>,
}

fn draw_list(c: &mut Canvas, pal: &Palette, col: R, l: List) {
    let List {
        list,
        rows,
        sel,
        present,
        hot,
    } = l;
    let lr = list_rect(col);
    let first = first_row(list, rows.len());
    for (k, text) in rows.iter().enumerate().skip(first).take(LIST_ROWS) {
        let row = R::new(lr.x, lr.y + (k - first) as f32 * ROW, lr.w, ROW - 2.0);
        if k == sel {
            c.rrect(row, 3.0, pal.accent, 0.85);
        } else if hot == Some(k) {
            c.rrect(row, 3.0, Rgb::WHITE, 0.06);
        }
        let here = present.is_none_or(|p| p.get(k).copied().unwrap_or(true));
        let ink = if k == sel {
            on_accent(pal)
        } else if here {
            INK
        } else {
            INK_DIM
        };
        let mut t = text.clone();
        if !here {
            t.push_str("   (NOT CONNECTED)");
        }
        // Long names are cut to the row.
        let max = (lr.w / 7.3) as usize;
        if t.chars().count() > max {
            t = t.chars().take(max.saturating_sub(1)).collect::<String>() + "…";
        }
        mono(c, row.x + 8.0, row.y + 16.0, 12.0, Align::Left, ink, &t);
    }
    if rows.len() > LIST_ROWS {
        mono(
            c,
            lr.right(),
            lr.bottom() + 12.0,
            10.0,
            Align::Right,
            INK_DIM,
            &format!(
                "{}-{} OF {}  (WHEEL SCROLLS)",
                first + 1,
                (first + LIST_ROWS).min(rows.len()),
                rows.len()
            ),
        );
    }
}

/// Text on the accent colour: dark on a light accent, light on a dark one.
fn on_accent(pal: &Palette) -> Rgb {
    let a = pal.accent;
    let lum = 0.2126 * a.0 as f32 + 0.7152 * a.1 as f32 + 0.0722 * a.2 as f32;
    if lum > 110.0 {
        Rgb(20, 16, 12)
    } else {
        Rgb(240, 232, 220)
    }
}

fn draw_setup(c: &mut Canvas, r: R, pal: &Palette, st: &AppState) {
    let (lc, rc) = (left_col(r), right_col(r));
    let hot = hovered(SETUP);
    // Audio.
    let audio = if st.xruns > 0 {
        format!("{}   {} XRUNS", st.audio, st.xruns)
    } else {
        st.audio.clone()
    };
    mono(c, lc.x, lc.y + 28.0, 11.0, Align::Left, INK_DIM, &audio);
    let hot_dev = match hot {
        Some(Hit::Device(i)) => Some(i),
        _ => None,
    };
    draw_list(
        c,
        pal,
        lc,
        List {
            list: 0,
            rows: &st.devices,
            sel: st.device,
            present: None,
            hot: hot_dev,
        },
    );
    key_cap(
        c,
        advanced_rect(lc),
        st.advanced.then_some(pal.accent),
        &if st.advanced {
            "ADVANCED: ALL DEVICES".to_string()
        } else if st.devices_hidden > 0 {
            format!("ADVANCED ({} HIDDEN)", st.devices_hidden)
        } else {
            "ADVANCED".to_string()
        },
        11.0,
        hot == Some(Hit::Advanced),
    );
    for (i, b) in st.buffers.iter().enumerate() {
        key_cap(
            c,
            buffer_rect(lc, i),
            (i == st.buffer).then_some(pal.accent),
            &b.to_string(),
            12.0,
            hot == Some(Hit::Buffer(i)),
        );
    }
    // Recording.
    key_cap(
        c,
        record_rect(lc),
        st.recording.then_some(RED),
        if st.recording { "STOP REC" } else { "RECORD" },
        12.0,
        hot == Some(Hit::Record),
    );
    mono(
        c,
        record_rect(lc).right() + 12.0,
        lc.bottom() - 11.0,
        11.0,
        Align::Left,
        if st.recording { RED } else { INK_DIM },
        &if st.recording {
            st.record_info.clone()
        } else {
            format!("32-BIT FLOAT WAV IN {}", st.record_dir)
        },
    );
    // MIDI.
    editor::lamp(c, rc.right() - 8.0, rc.y + 6.0, 5.0, pal, midi_lit(st));
    mono(
        c,
        rc.x,
        rc.y + 28.0,
        11.0,
        Align::Left,
        INK_DIM,
        if st.midi_missing {
            "NO MIDI: THE ALSA SEQUENCER IS NOT THERE"
        } else {
            "KEYBOARDS JOIN AND RETURN BY THEMSELVES"
        },
    );
    let hot_midi = match hot {
        Some(Hit::Midi(i)) => Some(i),
        _ => None,
    };
    draw_list(
        c,
        pal,
        rc,
        List {
            list: 1,
            rows: &st.midi_inputs,
            sel: st.midi_input,
            present: Some(&st.midi_present),
            hot: hot_midi,
        },
    );
    let (down, val, up) = channel_rects(rc);
    key_cap(c, down, None, "<", 13.0, hot == Some(Hit::ChannelDown));
    key_cap(c, up, None, ">", 13.0, hot == Some(Hit::ChannelUp));
    lcd(c, val, pal);
    txt(
        c,
        val.cx(),
        val.cy() + 5.0,
        13.0,
        Align::Center,
        pal.lcd_on,
        &channel_text(st.midi_channel),
    );
    mono(
        c,
        up.right() + 12.0,
        up.cy() + 4.0,
        11.0,
        Align::Left,
        INK_DIM,
        "CHANNEL FILTER",
    );
    key_cap(
        c,
        clock_rect(rc),
        st.clock_in.then_some(pal.accent),
        if st.clock_in {
            "FOLLOW CLOCK: ON"
        } else {
            "FOLLOW CLOCK: OFF"
        },
        11.0,
        hot == Some(Hit::Clock),
    );
    let clock = if !st.clock_in {
        format!(
            "OWN CLOCK AT THE TEMPO, {}",
            if st.playing { "PLAYING" } else { "STOPPED" }
        )
    } else if st.clock_bpm > 0.0 {
        format!(
            "{:.1} BPM, {}",
            st.clock_bpm,
            if st.clock_running {
                "RUNNING"
            } else {
                "STOPPED"
            }
        )
    } else {
        "NO CLOCK HEARD: OWN CLOCK".to_string()
    };
    mono(
        c,
        clock_rect(rc).right() + 12.0,
        clock_rect(rc).cy() + 4.0,
        11.0,
        Align::Left,
        INK_DIM,
        &clock,
    );
    // NIRU SYNC.
    let (sy, lan, co) = sync_rects(rc);
    key_cap(
        c,
        sy,
        st.sync.then_some(pal.accent),
        if st.sync { "SYNC: AUTO" } else { "SYNC: OFF" },
        11.0,
        hot == Some(Hit::Sync),
    );
    key_cap(
        c,
        lan,
        st.sync_lan.then_some(pal.accent),
        "LAN",
        11.0,
        hot == Some(Hit::SyncLan),
    );
    key_cap(
        c,
        co,
        st.clock_sending.then_some(pal.accent),
        &format!("CLOCK OUT: {}", st.clock_out),
        11.0,
        hot == Some(Hit::ClockOut),
    );
    mono(
        c,
        sy.x,
        sy.bottom() + 18.0,
        11.0,
        Align::Left,
        INK_DIM,
        &st.sync_line,
    );
    if !st.status.is_empty() {
        mono(
            c,
            rc.right(),
            rc.bottom() - 11.0,
            11.0,
            Align::Right,
            INK,
            &st.status,
        );
    }
}

pub fn channel_text(ch: usize) -> String {
    match ch {
        0 => "ALL CHANNELS".into(),
        c => format!("CHANNEL {c}"),
    }
}

// ---------------------------------------------------------------- look, mouse, help

fn hash(parts: &[u64]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for p in parts {
        h ^= *p;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn hash_str(s: &str) -> u64 {
    hash(&s.bytes().map(u64::from).collect::<Vec<_>>())
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let st = app_state();
    let hover = hovered(id).map_or(0, |h| hash_str(&format!("{h:?}")));
    let common = hash(&[
        hash_str(&format!("{st:?}")),
        hover,
        midi_lit(&st) as u64,
        shared.generation(),
    ]);
    match id {
        LIVE => {
            let mut p = vec![common, hash_str(&shared.preset_name())];
            p.push(shared.modified() as u64);
            p.push(shared.data_gen.load(std::sync::atomic::Ordering::Relaxed));
            for t in 0..TRACKS {
                let b = scope::TRACK + t * scope::T_STRIDE;
                for s in [scope::T_PEAK_L, scope::T_PEAK_R] {
                    p.push((crate::ui::to_db(sget(shared, b + s)) * 2.0) as i64 as u64);
                }
                p.push(sget(shared, b + scope::T_HELD) as u64);
                p.push((sget(shared, b + scope::T_ACTIVE) > 0.05) as u64);
            }
            p.push((sget(shared, scope::BEATS) * 4.0) as u64);
            p.push((sget(shared, scope::BPM) * 10.0) as u64);
            p.push((sget(shared, scope::MORPH) * 200.0) as u64);
            p.push(sget(shared, scope::PLAYING) as u64);
            hash(&p)
        }
        SETUP => {
            let s = *SCROLL.lock().unwrap_or_else(|e| e.into_inner());
            hash(&[common, (s[0] as u64) << 32 | s[1] as u64])
        }
        _ => 0,
    }
}

fn hit_at(id: u32, x: f32, y: f32, r: R, st: &AppState) -> Option<Hit> {
    let hits = match id {
        LIVE => live_hits(r),
        SETUP => setup_hits(r, st),
        _ => return None,
    };
    hits.into_iter()
        .find(|(rr, _)| rr.contains(x, y))
        .map(|(_, h)| h)
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    // The kit gives the mouse inside the display; the layout is in
    // editor coordinates.
    let (x, y) = (x + r.x, y + r.y);
    let st = app_state();
    let hit = hit_at(id, x, y, r, &st);
    match ev {
        MouseEvent::Move => {
            let mut h = HOVER.lock().unwrap_or_else(|e| e.into_inner());
            let now = hit.map(|k| (id, k));
            if *h != now {
                *h = now;
                drop(h);
                shared.wake();
            }
            false
        }
        MouseEvent::Wheel { dy, .. } if id == SETUP => {
            let (lc, rc) = (left_col(r), right_col(r));
            if list_rect(lc).contains(x, y) {
                scroll(0, st.devices.len(), dy);
            } else if list_rect(rc).contains(x, y) {
                scroll(1, st.midi_inputs.len(), dy);
            } else {
                return false;
            }
            shared.wake();
            true
        }
        MouseEvent::Down { button: 1, .. } => {
            let Some(h) = hit else {
                return false;
            };
            click(h, shared);
            true
        }
        _ => false,
    }
}

fn click(h: Hit, shared: &Shared) {
    match h {
        Hit::Snap(s) => recall(shared, s),
        Hit::Button(0) | Hit::Button(1) => {
            if let Some(n) = step_preset(shared, if h == Hit::Button(1) { 1 } else { -1 }) {
                shared.set_status(&format!("Preset: {n}"));
            }
        }
        Hit::Button(2) => app(AppAction::Play),
        Hit::Button(3) | Hit::Record => app(AppAction::Record),
        Hit::Button(4) => panic(shared),
        Hit::Button(5) => app(AppAction::Fullscreen),
        Hit::Button(_) | Hit::Sync => app(AppAction::Sync),
        Hit::SyncLan => app(AppAction::SyncLan),
        Hit::ClockOut => app(AppAction::ClockOut),
        Hit::Device(i) => app(AppAction::Device(i)),
        Hit::Advanced => app(AppAction::Advanced),
        Hit::Buffer(i) => app(AppAction::Buffer(i)),
        Hit::Midi(i) => app(AppAction::MidiInput(i)),
        Hit::ChannelDown => app(AppAction::MidiChannel(-1)),
        Hit::ChannelUp => app(AppAction::MidiChannel(1)),
        Hit::Clock => app(AppAction::ClockIn),
    }
}

pub fn help(id: u32, x: f32, y: f32, r: R, _shared: &Shared) -> Option<String> {
    let (x, y) = (x + r.x, y + r.y);
    let st = app_state();
    let text = match hit_at(id, x, y, r, &st)? {
        Hit::Snap(s) => format!("Snapshot {}: recall it (key {}); it morphs over the morph time", s + 1, s + 1),
        Hit::Button(0) => "The previous preset (key [)".into(),
        Hit::Button(1) => "The next preset (key ])".into(),
        Hit::Button(2) => {
            "Play or stop (Space): with SYNC on every app together; a running MIDI clock leads instead when FOLLOW CLOCK is on".into()
        }
        Hit::Button(3) | Hit::Record => format!(
            "Record the master as a 32-bit float WAV in {} (key R)",
            if st.record_dir.is_empty() { "~/Music/NIRU4TDARKNESS" } else { &st.record_dir }
        ),
        Hit::Button(4) => "Stop every sound now (key P)".into(),
        Hit::Button(5) => "Full screen or back to the window (key F)".into(),
        Hit::Button(_) | Hit::Sync => {
            "NIRU SYNC: one tempo, beat and PLAY with the other NIRUX audio apps".into()
        }
        Hit::SyncLan => "Also sync with the apps on other computers in the local network".into(),
        Hit::ClockOut => {
            "MIDI clock to the hardware MIDI outputs: off, while this app leads, or always".into()
        }
        Hit::Device(_) => "Play through this output; the choice is remembered".into(),
        Hit::Advanced => "List every output, raw hardware and HDMI too".into(),
        Hit::Buffer(_) => "Frames per block: smaller plays sooner, larger is safer".into(),
        Hit::Midi(0) => "Hear every MIDI input; keyboards plugged in later join".into(),
        Hit::Midi(1) => "Hear no MIDI input".into(),
        Hit::Midi(_) => "Hear only this input; it reconnects whenever it is plugged in".into(),
        Hit::ChannelDown | Hit::ChannelUp => "Hear one MIDI channel, or all of them".into(),
        Hit::Clock => "Follow MIDI clock: tempo, start, stop, continue and song position".into(),
    };
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::plugin::new_shared;

    #[test]
    fn session_round_trip_keeps_values_texts_and_snapshots() {
        let a = new_shared::<crate::Niru4T>();
        assert!(!restore_session(&a, None), "no session: the factory Init");
        assert_eq!(a.preset_name(), "Init");
        a.set(TEMPO, 87.0);
        a.set(tp(2, T_FADER), PARAMS[tp(2, T_FADER)].sanitize(-9.0));
        a.set_string(STR_BOUNCE + 1, "bounce-text-stand-in");
        a.set_string(STR_SAMPLE, "/tmp/some.wav");
        crate::snap::store(&a, 3);
        let text = session_text(&a);
        let b = new_shared::<crate::Niru4T>();
        assert!(restore_session(&b, Some(&text)));
        assert_eq!(b.snapshot(), a.snapshot());
        assert_eq!(b.strings(), a.strings());
        assert_eq!(b.data_hex(), a.data_hex());
        assert!(crate::snap::stored(&b, 3));
        assert_eq!(b.preset_name(), a.preset_name());
        // Text that is not ours: the factory Init.
        let c = new_shared::<crate::Niru4T>();
        assert!(!restore_session(&c, Some("plugin = someone.else\n")));
        assert_eq!(c.preset_name(), "Init");
    }

    #[test]
    fn stepping_presets_wraps() {
        let s = new_shared::<crate::Niru4T>();
        restore_session(&s, None);
        let n = presets().len();
        assert!(n >= 1);
        let first = s.preset_name();
        for _ in 0..n {
            assert!(step_preset(&s, 1).is_some());
        }
        assert_eq!(s.preset_name(), first);
        step_preset(&s, -1);
        step_preset(&s, 1);
        assert_eq!(s.preset_name(), first);
    }

    #[test]
    fn bar_text_counts_from_one() {
        assert_eq!(bar_text(0.0, 4.0), "BAR 1.1");
        assert_eq!(bar_text(5.5, 4.0), "BAR 2.2");
        assert_eq!(bar_text(6.0, 3.0), "BAR 3.1");
    }

    #[test]
    fn live_keys_need_the_live_page() {
        let s = new_shared::<crate::Niru4T>();
        let k = |t: &str| KeyEvent {
            text: Some(t.into()),
            ..Default::default()
        };
        crate::ui::set_page(&s, crate::layout::PAGE_DECK);
        assert!(!key(&k("3"), &s));
        assert!(key(&k("l"), &s));
        assert_eq!(crate::ui::page(&s), PAGE_LIVE);
        assert!(key(&k("3"), &s));
        assert_eq!(s.get(SNAPSHOT) as usize, 2);
        assert!(key(&k("p"), &s));
        assert!(sget(&s, scope::PANIC_REQ) >= 0.5);
        crate::ui::set_page(&s, crate::layout::PAGE_SETUP);
        assert!(!key(&k("p"), &s));
    }

    #[test]
    fn hits_do_not_overlap() {
        let r = crate::layout::BODY;
        let st = AppState {
            devices: (0..14).map(|i| format!("dev {i}")).collect(),
            buffers: vec![64, 128, 256, 512, 1024, 2048],
            midi_inputs: (0..5).map(|i| format!("in {i}")).collect(),
            ..Default::default()
        };
        for hits in [live_hits(r), setup_hits(r, &st)] {
            for (i, a) in hits.iter().enumerate() {
                assert!(a.0.x >= r.x && a.0.right() <= r.right() + 0.5, "{:?}", a.1);
                assert!(
                    a.0.y >= r.y && a.0.bottom() <= r.bottom() + 0.5,
                    "{:?}",
                    a.1
                );
                for b in &hits[i + 1..] {
                    assert!(!a.0.intersects(&b.0), "{:?} and {:?}", a.1, b.1);
                }
            }
        }
    }
}

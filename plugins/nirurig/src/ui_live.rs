#![allow(clippy::needless_range_loop)]
//! The live pages (1.4): LIVE (banks and set lists, the footswitches,
//! how a switch plays, the readouts), MIDI (the controller profile and
//! the mappings, with LEARN) and the STAGE view (F11 or a footswitch: the
//! preset huge, readable from two metres).
use crate::engine;
use crate::live::{self, sc, Bank, Ctl, Setlist, Song, SIZES};
use crate::midi::{self, Cmd, Curve, Mode, PcMode, Target, PROFILES};
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{AppMenuRow, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use std::hash::{Hash, Hasher};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

pub const D_LIVE: u32 = 9;
pub const D_MIDI: u32 = 10;
pub const D_STAGE: u32 = 11;
pub const R_LIVE: R = R::new(16.0, 94.0, 1068.0, 618.0);
pub const R_STAGE: R = R::new(0.0, 52.0, 1100.0, 672.0);

/// F11 (X11 keysym).
pub const KEY_F11: u32 = 0xffc8;

/// What a typed text is for (`STR_ENTRY`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Typed {
    NewBank,
    RenameBank(usize),
    NewSetlist,
    RenameSetlist,
    RenameSong(usize),
}

/// The editor's own state of the live pages.
struct Ui {
    /// Learns made on the MIDI page keep to the loaded preset.
    per_preset: bool,
    map_scroll: usize,
    typed: Option<Typed>,
}

static UI: Mutex<Ui> = Mutex::new(Ui {
    per_preset: false,
    map_scroll: 0,
    typed: None,
});

fn ui() -> std::sync::MutexGuard<'static, Ui> {
    UI.lock().unwrap_or_else(|e| e.into_inner())
}

fn ctl(shared: &Shared) -> Option<Arc<Ctl>> {
    live::ctl(shared)
}

fn scope(shared: &Shared, i: usize) -> f32 {
    shared.scope[sc(i)].get()
}

pub fn stage_on(shared: &Shared) -> bool {
    scope(shared, live::L_STAGE) > 0.5
}

pub fn set_stage(shared: &Shared, on: bool) {
    shared.scope[sc(live::L_STAGE)].set(if on { 1.0 } else { 0.0 });
    if let Some(c) = ctl(shared) {
        c.armed.store(true, Ordering::Release);
    }
    live::bump(shared);
}

/// `EditorSpec::modal`: the stage view over everything while it is on.
pub fn modal(shared: &Shared) -> Option<u32> {
    stage_on(shared).then_some(D_STAGE)
}

// ---- Drawing helpers -------------------------------------------------------------

fn btn(c: &mut Canvas, r: R, pal: &Palette, text: &str, on: bool) {
    let (bg, fg) = if on {
        (pal.accent, pal.lcd_bg)
    } else {
        (pal.inset, pal.text)
    };
    c.rrect(r, 5.0, bg, 1.0);
    c.rrect_stroke(r, 5.0, pal.edge, 0.8, 1.0);
    let size = (r.h * 0.42).clamp(9.0, 15.0);
    let t = fit(c, Face::Sans, size, text, r.w - 10.0);
    c.text(
        Face::Sans,
        size,
        r.cx(),
        r.cy() - size * 0.62,
        Align::Center,
        fg,
        1.0,
        &t,
    );
}

fn head(c: &mut Canvas, x: f32, y: f32, pal: &Palette, text: &str) {
    c.text_spaced(
        Face::Sans,
        10.0,
        x,
        y,
        Align::Left,
        pal.label,
        1.0,
        text,
        1.2,
    );
}

fn fit(c: &mut Canvas, face: Face, size: f32, text: &str, w: f32) -> String {
    if c.text_width(face, size, text, 0.0) <= w {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while !s.is_empty() && c.text_width(face, size, &format!("{s}.."), 0.0) > w {
        s.pop();
    }
    format!("{s}..")
}

/// The largest size (down to `min`) at which `text` fits in `w`.
fn fit_size(c: &mut Canvas, face: Face, max: f32, min: f32, text: &str, w: f32) -> f32 {
    let mut s = max;
    while s > min && c.text_width(face, s, text, 0.0) > w {
        s -= 2.0;
    }
    s.max(min)
}

fn txt(c: &mut Canvas, size: f32, x: f32, y: f32, align: Align, col: Rgb, text: &str) {
    c.text(Face::Sans, size, x, y, align, col, 1.0, text);
}

fn mono(c: &mut Canvas, size: f32, x: f32, y: f32, align: Align, col: Rgb, text: &str) {
    c.text(Face::Mono, size, x, y, align, col, 1.0, text);
}

// ---- LIVE page --------------------------------------------------------------------

/// The parts of the LIVE page.
struct LiveGeo {
    modes: Vec<R>,
    add_set: R,
    stage: R,
    prev: R,
    next: R,
    title: R,
    sizes: [R; 3],
    spill: R,
    xf_minus: R,
    xf_plus: R,
    ab: R,
    switches: Vec<R>,
    add_scene: R,
    edit: Vec<R>,
    tap: R,
    readouts: R,
}

fn live_geo(n_modes: usize, size: usize) -> LiveGeo {
    let r = R_LIVE;
    let mut modes = Vec::new();
    let mut x = r.x + 14.0;
    for _ in 0..n_modes.min(7) {
        modes.push(R::new(x, r.y + 34.0, 120.0, 30.0));
        x += 126.0;
    }
    let add_set = R::new(x, r.y + 34.0, 120.0, 30.0);
    let stage = R::new(r.right() - 164.0, r.y + 34.0, 150.0, 30.0);
    let y2 = r.y + 80.0;
    let prev = R::new(r.x + 14.0, y2, 40.0, 40.0);
    let title = R::new(r.x + 60.0, y2, 420.0, 40.0);
    let next = R::new(r.x + 486.0, y2, 40.0, 40.0);
    let sizes = [0, 1, 2].map(|k| R::new(r.x + 590.0 + k as f32 * 46.0, y2 + 5.0, 42.0, 30.0));
    let spill = R::new(r.x + 744.0, y2 + 5.0, 120.0, 30.0);
    let xf_minus = R::new(r.x + 900.0, y2 + 5.0, 30.0, 30.0);
    let xf_plus = R::new(r.right() - 44.0, y2 + 5.0, 30.0, 30.0);
    let ab = R::new(r.right() - 164.0, r.y + 2.0, 150.0, 26.0);
    // The footswitches: one row of up to five, two rows for ten.
    let n = size.clamp(1, 10);
    let per_row = if n > 5 { n.div_ceil(2) } else { n };
    let rows = n.div_ceil(per_row);
    let gw = r.w - 28.0;
    let bw = ((gw - 12.0 * (per_row as f32 - 1.0)) / per_row as f32).min(240.0);
    let bh = if rows > 1 { 104.0 } else { 200.0 };
    let mut switches = Vec::new();
    for k in 0..n {
        let (row, col) = (k / per_row, k % per_row);
        switches.push(R::new(
            r.x + 14.0 + col as f32 * (bw + 12.0),
            r.y + 140.0 + row as f32 * (bh + 12.0),
            bw,
            bh,
        ));
    }
    let add_scene = R::new(r.right() - 150.0, r.y + 362.0, 136.0, 22.0);
    let mut edit = Vec::new();
    for k in 0..8 {
        let (row, col) = (k / 4, k % 4);
        edit.push(R::new(
            r.x + 14.0 + col as f32 * 132.0,
            r.y + 430.0 + row as f32 * 40.0,
            124.0,
            32.0,
        ));
    }
    let tap = R::new(r.x + 14.0, r.y + 530.0, 124.0, 60.0);
    let readouts = R::new(r.x + 560.0, r.y + 400.0, r.w - 574.0, 204.0);
    LiveGeo {
        modes,
        add_set,
        stage,
        prev,
        next,
        title,
        sizes,
        spill,
        xf_minus,
        xf_plus,
        ab,
        switches,
        add_scene,
        edit,
        tap,
        readouts,
    }
}

/// The edit buttons of the mode in use.
fn edit_labels(set: bool) -> &'static [&'static str] {
    if set {
        &[
            "ADD SONG",
            "RENAME SONG",
            "DELETE SONG",
            "SONG UP",
            "SONG DOWN",
            "RENAME LIST",
            "DELETE LIST",
            "SCENE OUT",
        ]
    } else {
        &[
            "NEW BANK",
            "RENAME BANK",
            "DELETE BANK",
            "BANK LEFT",
            "BANK RIGHT",
            "LIBRARY ORDER",
            "",
            "",
        ]
    }
}

struct LiveState {
    modes: Vec<(String, String)>,
    set: bool,
    user_banks: bool,
    view: live::View,
    size: usize,
}

fn live_state(c: &Ctl) -> LiveState {
    let n = c.nav();
    let mut modes = vec![(String::new(), "BANKS".to_string())];
    for s in &n.setlists {
        modes.push((s.file.clone(), s.name.to_uppercase()));
    }
    let set = n.setlist().is_some();
    let user_banks = !n.banks.is_empty();
    let size = if set {
        n.page(n.pending.unwrap_or(n.state.bank))
            .1
            .len()
            .clamp(1, 10)
    } else {
        n.state.size
    };
    drop(n);
    LiveState {
        modes,
        set,
        user_banks,
        view: c.view(),
        size,
    }
}

fn draw_live(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let r = R_LIVE;
    c.rrect(r, 8.0, pal.panel, 1.0);
    let Some(ctl) = ctl(shared) else {
        txt(
            c,
            14.0,
            r.cx(),
            r.cy(),
            Align::Center,
            pal.label,
            "The live layer runs with the rig.",
        );
        return;
    };
    let st = live_state(&ctl);
    let g = live_geo(st.modes.len(), st.size);
    let mode_now = ctl.nav().state.setlist.clone();
    head(c, r.x + 14.0, r.y + 12.0, pal, "PLAY FROM");
    for (k, (file, name)) in st.modes.iter().enumerate().take(g.modes.len()) {
        btn(c, g.modes[k], pal, name, *file == mode_now);
    }
    btn(c, g.add_set, pal, "+ SET LIST", false);
    btn(c, g.stage, pal, "STAGE VIEW (F11)", stage_on(shared));
    // Bank or song.
    let v = &st.view;
    btn(c, g.prev, pal, "<", false);
    btn(c, g.next, pal, ">", false);
    c.rrect(g.title, 6.0, pal.lcd_bg, 1.0);
    let pending = scope(shared, live::L_PENDING) >= 0.0;
    let what = if st.set { "SONG" } else { "BANK" };
    let title = if v.pages == 0 {
        format!("NO {what}S")
    } else {
        format!(
            "{what} {} / {}   {}",
            v.page + 1,
            v.pages,
            v.page_name.to_uppercase()
        )
    };
    let col = if pending { pal.warn } else { pal.lcd_on };
    let t = fit(c, Face::Sans, 18.0, &title, g.title.w - 20.0);
    txt(
        c,
        18.0,
        g.title.x + 12.0,
        g.title.y + 9.0,
        Align::Left,
        col,
        &t,
    );
    if !st.set {
        head(c, g.sizes[0].x, g.sizes[0].y - 14.0, pal, "BANK SIZE");
        for (k, s) in SIZES.iter().enumerate() {
            btn(c, g.sizes[k], pal, &s.to_string(), v.size == *s);
        }
    }
    head(c, g.spill.x, g.spill.y - 14.0, pal, "TAILS");
    btn(
        c,
        g.spill,
        pal,
        if v.spill {
            "SPILLOVER ON"
        } else {
            "SPILLOVER OFF"
        },
        v.spill,
    );
    head(c, g.xf_minus.x, g.xf_minus.y - 14.0, pal, "CROSSFADE");
    btn(c, g.xf_minus, pal, "-", false);
    btn(c, g.xf_plus, pal, "+", false);
    mono(
        c,
        14.0,
        (g.xf_minus.right() + g.xf_plus.x) * 0.5,
        g.xf_minus.y + 7.0,
        Align::Center,
        pal.text,
        &format!("{:.0} ms", v.xfade_ms),
    );
    let variant = scope(shared, live::L_VARIANT) > 0.5;
    btn(
        c,
        g.ab,
        pal,
        if variant {
            "PLAYING B (A/B)"
        } else {
            "PLAYING A (A/B)"
        },
        variant,
    );
    // The footswitches.
    let lit = scope(shared, live::L_SLOT);
    for (k, sr) in g.switches.iter().enumerate() {
        let name = v.slots.get(k).cloned().unwrap_or_default();
        let b = v.b.get(k).cloned().unwrap_or_default();
        let on = lit >= 0.0 && lit as usize == k && !pending;
        c.rrect(*sr, 8.0, if on { pal.accent } else { pal.inset }, 1.0);
        c.rrect_stroke(*sr, 8.0, pal.edge, 1.0, 1.0);
        let fg = if on { pal.lcd_bg } else { pal.text };
        let big = (sr.h * 0.34).min(56.0);
        txt(
            c,
            big,
            sr.x + 12.0,
            sr.y + 8.0,
            Align::Left,
            fg,
            &(k + 1).to_string(),
        );
        let name_t = if name.is_empty() {
            "-".to_string()
        } else {
            name.to_uppercase()
        };
        let size = fit_size(c, Face::Sans, 18.0, 10.0, &name_t, sr.w - 20.0);
        let t = fit(c, Face::Sans, size, &name_t, sr.w - 20.0);
        txt(
            c,
            size,
            sr.x + 10.0,
            sr.bottom() - size - 26.0,
            Align::Left,
            fg,
            &t,
        );
        if !b.is_empty() {
            let t = fit(
                c,
                Face::Sans,
                10.0,
                &format!("B: {}", b.to_uppercase()),
                sr.w - 20.0,
            );
            txt(
                c,
                10.0,
                sr.x + 10.0,
                sr.bottom() - 18.0,
                Align::Left,
                fg,
                &t,
            );
        }
    }
    if st.set {
        btn(c, g.add_scene, pal, "+ SCENE (LOADED)", false);
    }
    // Editing.
    head(
        c,
        r.x + 14.0,
        r.y + 412.0,
        pal,
        if st.set {
            "THE SET LIST (RIGHT-CLICK A SCENE: PUT THE LOADED PRESET THERE)"
        } else if st.user_banks {
            "YOUR BANKS (RIGHT-CLICK A SWITCH: THE LOADED PRESET, SHIFT: AS B)"
        } else {
            "THE LIBRARY IN ORDER (RIGHT-CLICK A SWITCH TO START YOUR OWN BANKS)"
        },
    );
    for (k, l) in edit_labels(st.set).iter().enumerate() {
        if !l.is_empty() {
            btn(c, g.edit[k], pal, l, false);
        }
    }
    // Tap.
    let taps = scope(shared, live::L_TAPS);
    let bpm = scope(shared, live::L_BPM);
    c.rrect(g.tap, 8.0, pal.inset, 1.0);
    c.rrect_stroke(g.tap, 8.0, pal.edge, 1.0, 1.0);
    txt(
        c,
        11.0,
        g.tap.cx(),
        g.tap.y + 8.0,
        Align::Center,
        pal.label,
        "TAP",
    );
    txt(
        c,
        20.0,
        g.tap.cx(),
        g.tap.y + 26.0,
        Align::Center,
        pal.text,
        &format!("{bpm:.0} BPM"),
    );
    let _ = taps;
    // Readouts.
    let ro = g.readouts;
    c.rrect(ro, 8.0, pal.inset, 1.0);
    let lines = readouts(shared, &ctl);
    for (k, (a, b)) in lines.iter().enumerate() {
        let y = ro.y + 12.0 + k as f32 * 26.0;
        txt(c, 11.0, ro.x + 14.0, y + 1.0, Align::Left, pal.label, a);
        mono(c, 13.0, ro.right() - 14.0, y, Align::Right, pal.text, b);
    }
}

/// The LIVE page's readouts: (label, value).
fn readouts(shared: &Shared, ctl: &Ctl) -> Vec<(String, String)> {
    let n = scope(shared, live::L_PRE_N);
    let want = scope(shared, live::L_PRE_WANT);
    let mb = scope(shared, live::L_PRE_MB);
    let ms = scope(shared, live::L_SWITCH_MS);
    let cpu = scope(shared, live::L_CPU2);
    let vol = scope(shared, live::L_VOL);
    let lag = shared.scope[engine::SC_ALIGN_LAG].get();
    let sign = shared.scope[engine::SC_ALIGN_SIGN].get();
    let dual = shared.get(DUAL) > 0.5;
    let armed = ctl.armed.load(Ordering::Acquire);
    let last = scope(shared, live::L_LAST_CC);
    let vals = vec![
        (
            "PRELOADED (CAPTURES AND IRS IN MEMORY)".into(),
            if armed {
                format!("{:.0} / {:.0} PRESETS", n, want)
            } else {
                "WHEN YOU PLAY LIVE".into()
            },
        ),
        ("PRELOAD MEMORY".into(), format!("{mb:.1} MB")),
        (
            "LAST SWITCH (READY AND PLAYING)".into(),
            if ms > 0.0 {
                format!("{ms:.0} MS")
            } else {
                "-".into()
            },
        ),
        (
            "TWO RIGS DURING A SWITCH".into(),
            if cpu > 0.0 {
                format!("{cpu:.1} % OF A BLOCK")
            } else {
                "-".into()
            },
        ),
        ("VOLUME PEDAL".into(), format!("{:.0} %", vol * 100.0)),
        (
            "DUAL SIDES LINED UP".into(),
            if dual {
                format!(
                    "{} {:+.0} SAMPLES{}",
                    if lag >= 0.0 { "B LATER" } else { "A LATER" },
                    lag.abs(),
                    if sign < 0.0 { ", B TURNED OVER" } else { "" }
                )
            } else {
                "DUAL OFF".into()
            },
        ),
        (
            "MIDI IN".into(),
            if last > 0.0 {
                format!(
                    "CC {:.0} = {:.0}",
                    last - 1.0,
                    scope(shared, live::L_LAST_VAL) * 127.0
                )
            } else if scope(shared, live::L_MIDI) > 0.0 {
                format!("{:.0} EVENTS", scope(shared, live::L_MIDI))
            } else {
                "NOTHING YET".into()
            },
        ),
    ];
    vals
}

fn live_mouse(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let Some(ctl) = ctl(shared) else {
        return false;
    };
    let MouseEvent::Down { button, shift, .. } = ev else {
        return false;
    };
    ctl.armed.store(true, Ordering::Release);
    let st = live_state(&ctl);
    let g = live_geo(st.modes.len(), st.size);
    for (k, r) in g.modes.iter().enumerate() {
        if r.contains(x, y) {
            let file = st.modes[k].0.clone();
            ctl.edit_nav(|n| {
                if n.state.setlist != file {
                    n.state.setlist = file;
                    n.state.bank = 0;
                    n.state.slot = 0;
                    n.pending = None;
                }
            });
            return true;
        }
    }
    if g.add_set.contains(x, y) {
        ask(shared, Typed::NewSetlist, "NEW SET LIST NAME:");
        return true;
    }
    if g.stage.contains(x, y) {
        set_stage(shared, !stage_on(shared));
        return true;
    }
    if g.prev.contains(x, y) || g.next.contains(x, y) {
        let up = g.next.contains(x, y);
        ctl.request(if up { Cmd::BankUp } else { Cmd::BankDown });
        return true;
    }
    if !st.set {
        for (k, r) in g.sizes.iter().enumerate() {
            if r.contains(x, y) {
                ctl.edit_nav(|n| n.state.size = SIZES[k]);
                return true;
            }
        }
    }
    if g.spill.contains(x, y) {
        ctl.edit_nav(|n| n.state.spill = !n.state.spill);
        return true;
    }
    if g.xf_minus.contains(x, y) || g.xf_plus.contains(x, y) {
        let d = if g.xf_plus.contains(x, y) { 5.0 } else { -5.0 };
        ctl.edit_nav(|n| n.state.xfade_ms = (n.state.xfade_ms + d).clamp(10.0, 30.0));
        return true;
    }
    if g.ab.contains(x, y) {
        ctl.request(Cmd::VarToggle);
        return true;
    }
    if g.tap.contains(x, y) {
        tap_from_editor(shared);
        return true;
    }
    let page = st.view.page;
    for (k, r) in g.switches.iter().enumerate() {
        if !r.contains(x, y) {
            continue;
        }
        if button == 3 {
            put_loaded(&ctl, shared, page, k, shift);
        } else if button == 1 {
            ctl.request(Cmd::Goto(page as u16, k as u16));
        }
        return true;
    }
    if st.set && g.add_scene.contains(x, y) {
        edit_song(&ctl, page, |s| s.scenes.push(shared.preset_name()));
        return true;
    }
    for (k, r) in g.edit.iter().enumerate() {
        if r.contains(x, y) && !edit_labels(st.set)[k].is_empty() {
            edit_button(&ctl, shared, st.set, k, page);
            return true;
        }
    }
    R_LIVE.contains(x, y)
}

/// The loaded preset onto footswitch `k` of page `page`: a bank's switch
/// (as B with Shift; again on a switch that holds it: cleared) or a
/// song's scene.
fn put_loaded(ctl: &Ctl, shared: &Shared, page: usize, k: usize, as_b: bool) {
    let name = shared.preset_name();
    if ctl.nav().setlist().is_some() {
        edit_song(ctl, page, |s| {
            if k < s.scenes.len() {
                if s.scenes[k] == name {
                    s.scenes.remove(k);
                } else {
                    s.scenes[k] = name.clone();
                }
            } else {
                s.scenes.push(name.clone());
            }
        });
        return;
    }
    {
        let mut n = ctl.nav();
        if n.banks.is_empty() {
            // The first of your own banks: the library's order to start.
            n.banks = n.bank_list();
        }
        let size = n.state.size;
        while n.banks.len() <= page {
            let i = n.banks.len();
            n.banks.push(Bank {
                name: format!("BANK {}", i + 1),
                ..Bank::default()
            });
        }
        let b = &mut n.banks[page];
        let list = if as_b { &mut b.b } else { &mut b.presets };
        if list.len() < size {
            list.resize(size, String::new());
        }
        if list.len() <= k {
            list.resize(k + 1, String::new());
        }
        list[k] = if list[k] == name { String::new() } else { name };
        while list.last().is_some_and(|s| s.is_empty()) {
            list.pop();
        }
    }
    ctl.save_banks();
}

fn edit_song(ctl: &Ctl, page: usize, f: impl FnOnce(&mut Song)) {
    let Some(mut s) = ctl.nav().setlist().cloned() else {
        return;
    };
    if s.songs.is_empty() {
        s.songs.push(Song {
            name: "SONG 1".into(),
            scenes: Vec::new(),
        });
    }
    let i = page.min(s.songs.len() - 1);
    f(&mut s.songs[i]);
    ctl.save_setlist(&s);
}

fn edit_button(ctl: &Ctl, shared: &Shared, set: bool, k: usize, page: usize) {
    if set {
        let Some(mut s) = ctl.nav().setlist().cloned() else {
            return;
        };
        let i = page.min(s.songs.len().saturating_sub(1));
        match k {
            0 => {
                let name = shared.preset_name();
                let at = (i + 1).min(s.songs.len());
                s.songs.insert(
                    at,
                    Song {
                        name: name.to_uppercase(),
                        scenes: vec![name],
                    },
                );
                ctl.save_setlist(&s);
                ctl.edit_nav(|n| {
                    n.state.bank = at;
                    n.pending = None;
                });
            }
            1 if !s.songs.is_empty() => ask(shared, Typed::RenameSong(i), "SONG NAME:"),
            2 if !s.songs.is_empty() => {
                s.songs.remove(i);
                ctl.save_setlist(&s);
                ctl.edit_nav(|n| n.state.bank = n.state.bank.min(s.songs.len().saturating_sub(1)));
            }
            3 if i > 0 => {
                s.songs.swap(i, i - 1);
                ctl.save_setlist(&s);
                ctl.edit_nav(|n| n.state.bank = i - 1);
            }
            4 if i + 1 < s.songs.len() => {
                s.songs.swap(i, i + 1);
                ctl.save_setlist(&s);
                ctl.edit_nav(|n| n.state.bank = i + 1);
            }
            5 => ask(shared, Typed::RenameSetlist, "SET LIST NAME:"),
            6 => ctl.delete_setlist(&s.file),
            7 if !s.songs.is_empty() => {
                // The last scene of the song out.
                s.songs[i].scenes.pop();
                ctl.save_setlist(&s);
            }
            _ => {}
        }
        return;
    }
    match k {
        0 => ask(shared, Typed::NewBank, "NEW BANK NAME:"),
        1 => ask(shared, Typed::RenameBank(page), "BANK NAME:"),
        2 => {
            {
                let mut n = ctl.nav();
                if page < n.banks.len() {
                    n.banks.remove(page);
                }
                n.state.bank = n.state.bank.min(n.banks.len().saturating_sub(1));
            }
            ctl.save_banks();
        }
        3 | 4 => {
            let mut moved = None;
            {
                let mut n = ctl.nav();
                let j = if k == 3 {
                    page.checked_sub(1)
                } else {
                    Some(page + 1)
                };
                if let Some(j) = j.filter(|&j| j < n.banks.len() && page < n.banks.len()) {
                    n.banks.swap(page, j);
                    moved = Some(j);
                }
            }
            if let Some(j) = moved {
                ctl.save_banks();
                ctl.edit_nav(|n| {
                    n.state.bank = j;
                    n.pending = None;
                });
            }
        }
        5 => {
            ctl.nav().banks.clear();
            ctl.save_banks();
        }
        _ => {}
    }
}

fn ask(shared: &Shared, t: Typed, prompt: &str) {
    ui().typed = Some(t);
    shared.set_string(STR_ENTRY, "");
    shared.request_text(prompt, STR_ENTRY);
}

/// A name typed for the live pages (from `look`).
fn take_typed(shared: &Shared) {
    let text = shared.string(STR_ENTRY);
    if text.trim().is_empty() {
        return;
    }
    shared.set_string(STR_ENTRY, "");
    let Some(t) = ui().typed.take() else {
        return;
    };
    let Some(ctl) = ctl(shared) else {
        return;
    };
    let name = text.trim().to_string();
    match t {
        Typed::NewBank => {
            {
                let mut n = ctl.nav();
                if n.banks.is_empty() {
                    n.banks = n.bank_list();
                }
                n.banks.push(Bank {
                    name: name.clone(),
                    ..Bank::default()
                });
                let last = n.banks.len() - 1;
                n.state.bank = last;
                n.pending = None;
            }
            ctl.save_banks();
        }
        Typed::RenameBank(i) => {
            {
                let mut n = ctl.nav();
                if n.banks.is_empty() {
                    n.banks = n.bank_list();
                }
                if let Some(b) = n.banks.get_mut(i) {
                    b.name = name;
                }
            }
            ctl.save_banks();
        }
        Typed::NewSetlist => {
            let mut file = live::setlist_file(&name);
            let taken: Vec<String> = ctl.nav().setlists.iter().map(|s| s.file.clone()).collect();
            let base = file.clone();
            let mut k = 2;
            while taken.contains(&file) {
                file = format!("{base}-{k}");
                k += 1;
            }
            let loaded = shared.preset_name();
            let s = Setlist {
                name: name.clone(),
                file: file.clone(),
                songs: vec![Song {
                    name: loaded.to_uppercase(),
                    scenes: vec![loaded],
                }],
            };
            ctl.save_setlist(&s);
            ctl.edit_nav(|n| {
                n.state.setlist = file;
                n.state.bank = 0;
                n.state.slot = 0;
            });
        }
        Typed::RenameSetlist => {
            if let Some(mut s) = ctl.nav().setlist().cloned() {
                s.name = name;
                ctl.save_setlist(&s);
            }
        }
        Typed::RenameSong(i) => {
            if let Some(mut s) = ctl.nav().setlist().cloned() {
                if let Some(song) = s.songs.get_mut(i) {
                    song.name = name;
                }
                ctl.save_setlist(&s);
            }
        }
    }
}

/// A tap from the editor (the TAP button): as a footswitch would.
fn tap_from_editor(shared: &Shared) {
    static TAPS: Mutex<Option<(std::time::Instant, midi::Tapper)>> = Mutex::new(None);
    let mut g = TAPS.lock().unwrap_or_else(|e| e.into_inner());
    let (t0, tapper) =
        g.get_or_insert_with(|| (std::time::Instant::now(), midi::Tapper::default()));
    if let Some(b) = tapper.tap(t0.elapsed().as_secs_f64()) {
        shared.scope[sc(live::L_TAP)].set(b as f32);
        shared.scope[sc(live::L_EDITOR_TAP)].set(b as f32);
    }
    let taps = &shared.scope[sc(live::L_TAPS)];
    taps.set(taps.get() + 1.0);
    live::bump(shared);
}

// ---- MIDI page --------------------------------------------------------------------

struct MidiGeo {
    profiles: Vec<R>,
    chan_minus: R,
    chan_plus: R,
    pc: R,
    pc_mode: R,
    bank_select: R,
    per_preset: R,
    list: R,
    quick: Vec<R>,
}

const MAP_ROW: f32 = 24.0;
const MAP_ROWS: usize = 12;

/// The targets the quick LEARN buttons offer.
pub const QUICK: &[Target] = &[
    Target::Slot(0),
    Target::Slot(1),
    Target::Slot(2),
    Target::Slot(3),
    Target::Slot(4),
    Target::Slot(5),
    Target::Param(MOD_ON),
    Target::Param(DLY_ON),
    Target::Param(REV_ON),
    Target::Param(REV_FREEZE),
    Target::Param(DUAL),
    Target::Wah,
    Target::Volume,
    Target::Tap,
    Target::Tuner,
    Target::Stage,
    Target::Next,
    Target::Prev,
    Target::SongNext,
    Target::SongPrev,
    Target::BankUp,
    Target::BankDown,
    Target::VarToggle,
    Target::Pick(0),
    Target::Pick(1),
    Target::Pick(2),
    Target::Pick(3),
    Target::Pick(4),
];

fn short(t: &Target) -> String {
    match t {
        Target::Slot(s) if *s < PRE_SLOTS => format!("P{}", s + 1),
        Target::Slot(s) => format!("L{}", s - PRE_SLOTS + 1),
        Target::Param(MOD_ON) => "MOD".into(),
        Target::Param(DLY_ON) => "DELAY".into(),
        Target::Param(REV_ON) => "REVERB".into(),
        Target::Param(REV_FREEZE) => "FREEZE".into(),
        Target::Param(DUAL) => "DUAL".into(),
        Target::Wah => "WAH".into(),
        Target::Volume => "VOLUME".into(),
        Target::Tap => "TAP".into(),
        Target::Tuner => "TUNER".into(),
        Target::Stage => "STAGE".into(),
        Target::Next => "NEXT".into(),
        Target::Prev => "PREV".into(),
        Target::SongNext => "SONG +".into(),
        Target::SongPrev => "SONG -".into(),
        Target::BankUp => "BANK +".into(),
        Target::BankDown => "BANK -".into(),
        Target::VarToggle => "A/B".into(),
        Target::Pick(k) => format!("SW {}", k + 1),
        t => t.label(),
    }
}

fn midi_geo() -> MidiGeo {
    let r = R_LIVE;
    let profiles = (0..PROFILES.len())
        .map(|k| R::new(r.x + 14.0, r.y + 34.0 + k as f32 * 30.0, 380.0, 26.0))
        .collect();
    let y = r.y + 34.0 + PROFILES.len() as f32 * 30.0 + 30.0;
    let chan_minus = R::new(r.x + 14.0, y, 30.0, 28.0);
    let chan_plus = R::new(r.x + 160.0, y, 30.0, 28.0);
    let pc = R::new(r.x + 204.0, y, 190.0, 28.0);
    let pc_mode = R::new(r.x + 14.0, y + 38.0, 190.0, 28.0);
    let bank_select = R::new(r.x + 214.0, y + 38.0, 180.0, 28.0);
    let per_preset = R::new(r.x + 14.0, y + 76.0, 380.0, 28.0);
    let list = R::new(
        r.x + 410.0,
        r.y + 34.0,
        r.w - 424.0,
        MAP_ROW * MAP_ROWS as f32 + 26.0,
    );
    let mut quick = Vec::new();
    let per = 7;
    let bw = (list.w - 6.0 * (per as f32 - 1.0)) / per as f32;
    for k in 0..QUICK.len() {
        let (row, col) = (k / per, k % per);
        quick.push(R::new(
            list.x + col as f32 * (bw + 6.0),
            list.bottom() + 40.0 + row as f32 * 34.0,
            bw,
            28.0,
        ));
    }
    MidiGeo {
        profiles,
        chan_minus,
        chan_plus,
        pc,
        pc_mode,
        bank_select,
        per_preset,
        list,
        quick,
    }
}

/// Columns of a mapping row: source, target, range or mode, curve,
/// scope, learn, delete.
fn map_cols(row: R) -> [R; 7] {
    let x = row.x;
    let c = |a: f32, w: f32| R::new(x + a, row.y, w, row.h);
    [
        c(6.0, 74.0),
        c(84.0, 170.0),
        c(258.0, 96.0),
        c(358.0, 70.0),
        c(432.0, 110.0),
        c(row.w - 96.0, 56.0),
        c(row.w - 36.0, 30.0),
    ]
}

fn map_row(g: &MidiGeo, k: usize) -> R {
    R::new(
        g.list.x,
        g.list.y + 24.0 + k as f32 * MAP_ROW,
        g.list.w,
        MAP_ROW - 2.0,
    )
}

fn draw_midi(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let r = R_LIVE;
    c.rrect(r, 8.0, pal.panel, 1.0);
    let Some(ctl) = ctl(shared) else {
        txt(
            c,
            14.0,
            r.cx(),
            r.cy(),
            Align::Center,
            pal.label,
            "MIDI runs with the rig.",
        );
        return;
    };
    let g = midi_geo();
    let s = ctl.settings().clone();
    head(
        c,
        r.x + 14.0,
        r.y + 12.0,
        pal,
        "CONTROLLER (DEFAULT MAPPINGS, EDIT AFTER)",
    );
    for (k, p) in PROFILES.iter().enumerate() {
        btn(c, g.profiles[k], pal, p.name, s.profile == p.id);
    }
    if let Some(p) = midi::profile(&s.profile) {
        let y = g.profiles.last().map(|r| r.bottom() + 4.0).unwrap_or(r.y);
        let t = fit(c, Face::Sans, 10.0, p.about, 380.0);
        txt(c, 10.0, r.x + 14.0, y, Align::Left, pal.label, &t);
    }
    btn(c, g.chan_minus, pal, "<", false);
    btn(c, g.chan_plus, pal, ">", false);
    let ch = if s.channel == 0 {
        "ALL CHANNELS".to_string()
    } else {
        format!("CHANNEL {}", s.channel)
    };
    txt(
        c,
        12.0,
        (g.chan_minus.right() + g.chan_plus.x) * 0.5,
        g.chan_minus.y + 7.0,
        Align::Center,
        pal.text,
        &ch,
    );
    btn(
        c,
        g.pc,
        pal,
        if s.pc {
            "PROGRAM CHANGE ON"
        } else {
            "PROGRAM CHANGE OFF"
        },
        s.pc,
    );
    btn(
        c,
        g.pc_mode,
        pal,
        match s.pc_mode {
            PcMode::Absolute => "PC: PRESET N OF THE LIST",
            PcMode::Bank => "PC: SWITCH N OF THE BANK",
        },
        false,
    );
    btn(
        c,
        g.bank_select,
        pal,
        if s.bank_select {
            "BANK SELECT ON"
        } else {
            "BANK SELECT OFF"
        },
        s.bank_select,
    );
    let pp = ui().per_preset;
    btn(
        c,
        g.per_preset,
        pal,
        if pp {
            "LEARN: FOR THE LOADED PRESET ONLY"
        } else {
            "LEARN: FOR EVERY PRESET"
        },
        pp,
    );
    // The mappings.
    let l = g.list;
    c.rrect(l, 6.0, pal.inset, 1.0);
    let heads = ["MIDI", "MOVES", "RANGE / MODE", "CURVE", "PRESET", "", ""];
    let hc = map_cols(R::new(l.x, l.y + 4.0, l.w, 18.0));
    for (k, h) in heads.iter().enumerate() {
        txt(c, 9.0, hc[k].x, hc[k].y + 2.0, Align::Left, pal.label, h);
    }
    let maps = &s.maps;
    let scroll = ui().map_scroll.min(maps.len().saturating_sub(MAP_ROWS));
    let learning = ctl.learning_target();
    for k in 0..MAP_ROWS {
        let Some(m) = maps.get(scroll + k) else { break };
        let row = map_row(&g, k);
        if k % 2 == 1 {
            c.rect(row, pal.panel, 0.6);
        }
        let cols = map_cols(row);
        let y = row.y + 5.0;
        let ch = if m.ch > 0 {
            format!(" /{}", m.ch)
        } else {
            String::new()
        };
        mono(
            c,
            11.0,
            cols[0].x,
            y,
            Align::Left,
            pal.accent,
            &format!("{}{ch}", m.src.label()),
        );
        let t = fit(c, Face::Sans, 11.0, &m.target.label(), cols[1].w);
        txt(c, 11.0, cols[1].x, y, Align::Left, pal.text, &t);
        let range = if m.target.continuous() {
            format!("{:.0}..{:.0} %", m.lo * 100.0, m.hi * 100.0)
        } else {
            m.mode.key().to_uppercase()
        };
        mono(c, 11.0, cols[2].x, y, Align::Left, pal.text, &range);
        if m.target.continuous() {
            txt(
                c,
                11.0,
                cols[3].x,
                y,
                Align::Left,
                pal.text,
                &m.curve.key().to_uppercase(),
            );
        }
        let scope_t = if m.preset.is_empty() {
            "ALL".to_string()
        } else {
            m.preset.to_uppercase()
        };
        let t = fit(c, Face::Sans, 10.0, &scope_t, cols[4].w);
        txt(c, 10.0, cols[4].x, y + 1.0, Align::Left, pal.label, &t);
        let wait = learning
            .as_ref()
            .is_some_and(|l| l.target == m.target && l.preset == m.preset);
        btn(c, cols[5].shrink(1.0), pal, "LEARN", wait);
        btn(c, cols[6].shrink(1.0), pal, "X", false);
    }
    if maps.is_empty() {
        txt(
            c,
            12.0,
            l.cx(),
            l.y + 80.0,
            Align::Center,
            pal.label,
            "No mappings: pick a controller or LEARN below.",
        );
    } else if maps.len() > MAP_ROWS {
        txt(
            c,
            9.0,
            l.right() - 8.0,
            l.y + 4.0,
            Align::Right,
            pal.label,
            &format!(
                "{}-{} OF {} (WHEEL)",
                scroll + 1,
                (scroll + MAP_ROWS).min(maps.len()),
                maps.len()
            ),
        );
    }
    // Quick learn.
    let msg = match &learning {
        Some(l) => format!(
            "LEARN {}: MOVE A PEDAL, SWITCH OR KNOB ON THE CONTROLLER (ESC STOPS)",
            l.target.label()
        ),
        None => "LEARN: CLICK WHAT TO MOVE, THEN MOVE THE CONTROLLER (OR RIGHT-CLICK ANY CONTROL)"
            .into(),
    };
    let col = if learning.is_some() {
        pal.warn
    } else {
        pal.label
    };
    let t = fit(c, Face::Sans, 10.0, &msg, l.w);
    txt(c, 10.0, l.x, l.bottom() + 16.0, Align::Left, col, &t);
    let preset = if pp {
        shared.preset_name()
    } else {
        String::new()
    };
    for (k, t) in QUICK.iter().enumerate() {
        let has = s.source_of(*t, &preset).map(|m| m.src.label());
        let wait = learning.as_ref().is_some_and(|l| l.target == *t);
        let label = match has {
            Some(src) => format!("{} {}", short(t), src.replace("CC ", "")),
            None => short(t),
        };
        btn(c, g.quick[k], pal, &label, wait);
    }
}

fn midi_mouse(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let Some(ctl) = ctl(shared) else {
        return false;
    };
    let g = midi_geo();
    if let MouseEvent::Wheel { dy, .. } = ev {
        if g.list.contains(x, y) {
            let n = ctl.settings().maps.len();
            let mut u = ui();
            let max = n.saturating_sub(MAP_ROWS);
            let s = u.map_scroll.min(max) as i64 - dy.signum() as i64;
            u.map_scroll = s.clamp(0, max as i64) as usize;
            return true;
        }
        // The wheel over a range: min (left half) or max (right half).
        for k in 0..MAP_ROWS {
            let cols = map_cols(map_row(&g, k));
            if cols[2].contains(x, y) {
                let i = ui().map_scroll + k;
                let hi = x > cols[2].cx();
                ctl.edit_settings(|s| {
                    if let Some(m) = s.maps.get_mut(i) {
                        let v = if hi { &mut m.hi } else { &mut m.lo };
                        *v = (*v + 0.05 * dy.signum()).clamp(0.0, 1.0);
                    }
                });
                return true;
            }
        }
        return false;
    }
    let MouseEvent::Down { button, .. } = ev else {
        return false;
    };
    ctl.armed.store(true, Ordering::Release);
    for (k, r) in g.profiles.iter().enumerate() {
        if r.contains(x, y) {
            let p = &PROFILES[k];
            ctl.edit_settings(|s| {
                let own: Vec<midi::Mapping> =
                    s.maps.drain(..).filter(|m| !m.preset.is_empty()).collect();
                *s = p.settings();
                s.maps.extend(own);
            });
            let size = p.bank_size;
            ctl.edit_nav(|n| n.state.size = size);
            shared.set_status(&format!("MIDI: {}", p.name));
            return true;
        }
    }
    if g.chan_minus.contains(x, y) || g.chan_plus.contains(x, y) {
        let d: i32 = if g.chan_plus.contains(x, y) { 1 } else { -1 };
        ctl.edit_settings(|s| s.channel = ((s.channel as i32 + d).rem_euclid(17)) as u8);
        return true;
    }
    if g.pc.contains(x, y) {
        ctl.edit_settings(|s| s.pc = !s.pc);
        return true;
    }
    if g.pc_mode.contains(x, y) {
        ctl.edit_settings(|s| {
            s.pc_mode = match s.pc_mode {
                PcMode::Absolute => PcMode::Bank,
                PcMode::Bank => PcMode::Absolute,
            }
        });
        return true;
    }
    if g.bank_select.contains(x, y) {
        ctl.edit_settings(|s| s.bank_select = !s.bank_select);
        return true;
    }
    if g.per_preset.contains(x, y) {
        let mut u = ui();
        u.per_preset = !u.per_preset;
        live::bump(shared);
        return true;
    }
    for k in 0..MAP_ROWS {
        let row = map_row(&g, k);
        if !row.contains(x, y) {
            continue;
        }
        let i = ui().map_scroll + k;
        let Some(m) = ctl.settings().maps.get(i).cloned() else {
            return true;
        };
        let cols = map_cols(row);
        if cols[6].contains(x, y) {
            ctl.edit_settings(|s| {
                if i < s.maps.len() {
                    s.maps.remove(i);
                }
            });
        } else if cols[5].contains(x, y) {
            ctl.start_learn(m.target, &m.preset);
        } else if cols[2].contains(x, y) && !m.target.continuous() {
            ctl.edit_settings(|s| {
                if let Some(m) = s.maps.get_mut(i) {
                    m.mode = match m.mode {
                        Mode::Toggle => Mode::Momentary,
                        Mode::Momentary => Mode::Value,
                        Mode::Value => Mode::Toggle,
                    };
                }
            });
        } else if cols[2].contains(x, y) && button == 3 {
            // Right click on a range: turned around (heel and toe swap).
            ctl.edit_settings(|s| {
                if let Some(m) = s.maps.get_mut(i) {
                    std::mem::swap(&mut m.lo, &mut m.hi);
                }
            });
        } else if cols[3].contains(x, y) && m.target.continuous() {
            ctl.edit_settings(|s| {
                if let Some(m) = s.maps.get_mut(i) {
                    m.curve = match m.curve {
                        Curve::Linear => Curve::Slow,
                        Curve::Slow => Curve::Fast,
                        Curve::Fast => Curve::Linear,
                    };
                }
            });
        } else if cols[4].contains(x, y) {
            // Every preset, or the loaded one only.
            let name = shared.preset_name();
            ctl.edit_settings(|s| {
                if let Some(m) = s.maps.get_mut(i) {
                    m.preset = if m.preset.is_empty() {
                        name
                    } else {
                        String::new()
                    };
                }
            });
        }
        return true;
    }
    for (k, r) in g.quick.iter().enumerate() {
        if r.contains(x, y) {
            let preset = if ui().per_preset {
                shared.preset_name()
            } else {
                String::new()
            };
            if button == 3 {
                ctl.edit_settings(|s| s.forget(QUICK[k], &preset));
            } else {
                ctl.start_learn(QUICK[k], &preset);
            }
            return true;
        }
    }
    R_LIVE.contains(x, y)
}

// ---- STAGE view ------------------------------------------------------------------

struct StageGeo {
    close: R,
    tap: R,
    switches: Vec<R>,
    fx: Vec<R>,
}

/// The effects row of the stage view: what a footswitch turns on and off.
const STAGE_FX: &[Target] = &[
    Target::Slot(0),
    Target::Slot(1),
    Target::Slot(2),
    Target::Slot(3),
    Target::Slot(4),
    Target::Slot(5),
    Target::Param(MOD_ON),
    Target::Param(DLY_ON),
    Target::Param(REV_ON),
];

fn stage_geo(n: usize) -> StageGeo {
    let r = R_STAGE;
    let close = R::new(r.right() - 120.0, r.y + 14.0, 104.0, 40.0);
    let tap = R::new(r.right() - 270.0, r.y + 14.0, 140.0, 40.0);
    let n = n.clamp(1, 10);
    let w = (r.w - 32.0 - 10.0 * (n as f32 - 1.0)) / n as f32;
    let switches = (0..n)
        .map(|k| {
            R::new(
                r.x + 16.0 + k as f32 * (w + 10.0),
                r.bottom() - 150.0,
                w,
                134.0,
            )
        })
        .collect();
    let m = STAGE_FX.len();
    let fw = (r.w - 32.0 - 8.0 * (m as f32 - 1.0)) / m as f32;
    let fx = (0..m)
        .map(|k| {
            R::new(
                r.x + 16.0 + k as f32 * (fw + 8.0),
                r.bottom() - 214.0,
                fw,
                52.0,
            )
        })
        .collect();
    StageGeo {
        close,
        tap,
        switches,
        fx,
    }
}

fn fx_state(shared: &Shared, t: &Target) -> (String, bool) {
    match t {
        Target::Slot(s) => {
            let kind = slot_kind(&shared.snapshot(), *s);
            let on = shared.get(slot_base(*s) + S_ON) > 0.5 && kind != Kind::Empty;
            let name = if kind == Kind::Empty {
                "-".to_string()
            } else {
                KINDS
                    .iter()
                    .find(|k| k.kind == kind)
                    .map(|k| k.name.to_string())
                    .unwrap_or_default()
            };
            (format!("{} {name}", short(t)), on)
        }
        Target::Param(i) => (short(t), shared.get(*i) > 0.5),
        _ => (short(t), false),
    }
}

fn draw_stage(c: &mut Canvas, shared: &Shared, _pal: &Palette) {
    let r = R_STAGE;
    // High contrast whatever the theme: white on black, the accent lit.
    let black = Rgb(0, 0, 0);
    let white = Rgb(255, 255, 255);
    let grey = Rgb(150, 150, 150);
    let lit = Rgb(255, 196, 0);
    c.rect(r, black, 1.0);
    let Some(ctl) = ctl(shared) else { return };
    let v = ctl.view();
    let g = stage_geo(v.slots.len().max(1));
    let set = ctl.nav().setlist().is_some();
    let pending = scope(shared, live::L_PENDING) >= 0.0;
    // Top line: bank or song, tempo, close.
    let what = if set { "SONG" } else { "BANK" };
    let top = format!("{what} {}  {}", v.page + 1, v.page_name.to_uppercase());
    let t = fit(c, Face::Sans, 30.0, &top, r.w - 420.0);
    txt(
        c,
        30.0,
        r.x + 20.0,
        r.y + 18.0,
        Align::Left,
        if pending { lit } else { grey },
        &t,
    );
    let bpm = scope(shared, live::L_BPM);
    let flash = (scope(shared, live::L_TAPS) as u64) % 2 == 1;
    c.rrect(g.tap, 6.0, if flash { lit } else { Rgb(40, 40, 40) }, 1.0);
    txt(
        c,
        22.0,
        g.tap.cx(),
        g.tap.y + 7.0,
        Align::Center,
        if flash { black } else { white },
        &format!("{bpm:.0} BPM"),
    );
    c.rrect(g.close, 6.0, Rgb(40, 40, 40), 1.0);
    txt(
        c,
        18.0,
        g.close.cx(),
        g.close.y + 10.0,
        Align::Center,
        white,
        "CLOSE",
    );
    // The middle: the tuner while it mutes, else the preset huge.
    let tuner = shared.get(TUNER) > 0.5;
    let mid_y = r.y + 70.0;
    let mid_h = r.bottom() - 230.0 - mid_y;
    if tuner {
        let rd = crate::tuner::reading(shared);
        match rd {
            Some(rd) => {
                let ok = rd.cents.abs() < 3.0;
                let col = if ok { Rgb(60, 230, 90) } else { lit };
                let note = format!("{}{}", rd.name(), rd.octave());
                txt(c, 150.0, r.cx(), mid_y + 2.0, Align::Center, col, &note);
                let y = mid_y + mid_h - 40.0;
                let span = r.w * 0.4;
                c.line(r.cx() - span, y, r.cx() + span, y, grey, 1.0, 2.0);
                for k in -5..=5 {
                    let x = r.cx() + span * k as f32 / 5.0;
                    let h = if k == 0 { 26.0 } else { 12.0 };
                    c.line(x, y - h, x, y + h, grey, 1.0, 2.0);
                }
                let x = r.cx() + span * (rd.cents / 50.0).clamp(-1.0, 1.0);
                c.rrect(R::new(x - 7.0, y - 34.0, 14.0, 68.0), 4.0, col, 1.0);
                txt(
                    c,
                    22.0,
                    r.cx(),
                    y + 40.0,
                    Align::Center,
                    grey,
                    &format!("{:+.0} CENTS", rd.cents),
                );
            }
            None => {
                txt(c, 90.0, r.cx(), mid_y + 40.0, Align::Center, grey, "TUNER");
            }
        }
    } else {
        let name = v.preset.to_uppercase();
        let size = fit_size(c, Face::Sans, 150.0, 40.0, &name, r.w - 60.0);
        let t = fit(c, Face::Sans, size, &name, r.w - 60.0);
        txt(
            c,
            size,
            r.cx(),
            mid_y + (mid_h - size * 1.2) * 0.4,
            Align::Center,
            white,
            &t,
        );
        let slot = scope(shared, live::L_SLOT);
        let mut sub = String::new();
        if slot >= 0.0 {
            sub = format!("{what} {}  SWITCH {}", v.page + 1, slot as usize + 1);
        }
        if scope(shared, live::L_VARIANT) > 0.5 {
            sub.push_str("  (B)");
        }
        if let Some(n) = &v.next_song {
            if !sub.is_empty() {
                sub.push_str("    ");
            }
            sub.push_str(&format!("NEXT SONG: {}", n.to_uppercase()));
        }
        let t = fit(c, Face::Sans, 26.0, &sub, r.w - 60.0);
        txt(
            c,
            26.0,
            r.cx(),
            mid_y + mid_h - 34.0,
            Align::Center,
            grey,
            &t,
        );
    }
    // The effects a footswitch turns on and off.
    let s = ctl.settings().clone();
    let preset = shared.preset_name();
    for (k, t) in STAGE_FX.iter().enumerate() {
        let fr = g.fx[k];
        let (name, on) = fx_state(shared, t);
        c.rrect(
            fr,
            6.0,
            if on {
                Rgb(30, 120, 50)
            } else {
                Rgb(30, 30, 30)
            },
            1.0,
        );
        let tt = fit(c, Face::Sans, 15.0, &name, fr.w - 8.0);
        txt(c, 15.0, fr.cx(), fr.y + 6.0, Align::Center, white, &tt);
        if let Some(m) = s.source_of(*t, &preset) {
            txt(
                c,
                12.0,
                fr.cx(),
                fr.y + 30.0,
                Align::Center,
                grey,
                &m.src.label(),
            );
        }
    }
    // The footswitches of the bank or song.
    let lit_slot = scope(shared, live::L_SLOT);
    for (k, sr) in g.switches.iter().enumerate() {
        let on = lit_slot >= 0.0 && lit_slot as usize == k && !pending;
        c.rrect(*sr, 8.0, if on { lit } else { Rgb(36, 36, 36) }, 1.0);
        let fg = if on { black } else { white };
        txt(
            c,
            40.0,
            sr.x + 12.0,
            sr.y + 8.0,
            Align::Left,
            fg,
            &(k + 1).to_string(),
        );
        let name = v.slots.get(k).cloned().unwrap_or_default().to_uppercase();
        let size = fit_size(c, Face::Sans, 22.0, 12.0, &name, sr.w - 16.0);
        let tt = fit(c, Face::Sans, size, &name, sr.w - 16.0);
        txt(
            c,
            size,
            sr.x + 8.0,
            sr.bottom() - size - 14.0,
            Align::Left,
            fg,
            &tt,
        );
    }
}

fn stage_mouse(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let MouseEvent::Down { .. } = ev else {
        return true;
    };
    let Some(ctl) = ctl(shared) else {
        set_stage(shared, false);
        return true;
    };
    let v = ctl.view();
    let g = stage_geo(v.slots.len().max(1));
    if g.close.contains(x, y) {
        set_stage(shared, false);
        return true;
    }
    if g.tap.contains(x, y) {
        tap_from_editor(shared);
        return true;
    }
    for (k, r) in g.switches.iter().enumerate() {
        if r.contains(x, y) {
            ctl.request(Cmd::Goto(v.page as u16, k as u16));
            return true;
        }
    }
    for (k, r) in g.fx.iter().enumerate() {
        if r.contains(x, y) {
            match STAGE_FX[k] {
                Target::Slot(s) => {
                    let i = slot_base(s) + S_ON;
                    shared.edit(
                        i,
                        if shared.get(i) > 0.5 { 0.0 } else { 1.0 },
                        niruaudio::shared::Gesture::Single,
                    );
                }
                Target::Param(i) => {
                    shared.edit(
                        i,
                        if shared.get(i) > 0.5 { 0.0 } else { 1.0 },
                        niruaudio::shared::Gesture::Single,
                    );
                }
                _ => {}
            }
            return true;
        }
    }
    true
}

// ---- The editor's entry points ----------------------------------------------------

pub fn draw(id: u32, c: &mut Canvas, shared: &Shared, pal: &Palette) -> bool {
    match id {
        D_LIVE => draw_live(c, shared, pal),
        D_MIDI => draw_midi(c, shared, pal),
        D_STAGE => draw_stage(c, shared, pal),
        _ => return false,
    }
    true
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> Option<bool> {
    Some(match id {
        D_LIVE => live_mouse(ev, x, y, shared),
        D_MIDI => midi_mouse(ev, x, y, shared),
        D_STAGE => stage_mouse(ev, x, y, shared),
        _ => return None,
    })
}

/// What the live displays show changed (for `look`).
pub fn look(id: u32, shared: &Shared, h: &mut impl Hasher) {
    take_typed(shared);
    if let Some(c) = ctl(shared) {
        if c.take_learned() {
            live::bump(shared);
        }
        if matches!(id, D_LIVE | D_MIDI | D_STAGE) {
            // Shown: the live layer gets ready (the second rig, preload).
            c.armed.store(true, Ordering::Release);
        }
    }
    if !matches!(id, D_LIVE | D_MIDI | D_STAGE) {
        return;
    }
    for i in 0..live::SC_LIVE_LEN {
        shared.scope[sc(i)].get().to_bits().hash(h);
    }
    shared.preset_name().hash(h);
    ui().per_preset.hash(h);
    ui().map_scroll.hash(h);
    if id == D_STAGE || id == D_LIVE {
        shared.scope[engine::SC_TUNE_W].get().to_bits().hash(h);
        shared.scope[engine::SC_ALIGN_LAG].get().to_bits().hash(h);
    }
}

pub fn help(id: u32, x: f32, y: f32, shared: &Shared) -> Option<String> {
    match id {
        D_LIVE => {
            let c = ctl(shared)?;
            let st = live_state(&c);
            let g = live_geo(st.modes.len(), st.size);
            if g.switches.iter().any(|r| r.contains(x, y)) {
                return Some(if st.set {
                    "A scene of the song: click plays it; right-click puts the loaded preset there (again: takes it out)".into()
                } else {
                    "A footswitch: click plays it; right-click puts the loaded preset there (Shift: as its B variant; again: clears)".into()
                });
            }
            if g.spill.contains(x, y) {
                return Some(
                    "Spillover: the old preset's delay and reverb ring on after a switch".into(),
                );
            }
            if g.xf_minus.contains(x, y) || g.xf_plus.contains(x, y) {
                return Some("How long a switch crossfades (10 to 30 ms)".into());
            }
            if g.stage.contains(x, y) {
                return Some("The stage view: the preset huge, readable from two metres (F11 or a footswitch)".into());
            }
            if g.prev.contains(x, y) || g.next.contains(x, y) {
                return Some(
                    "The bank (or song) before or after: a bank waits for a switch".into(),
                );
            }
            if g.tap.contains(x, y) {
                return Some("Tap the tempo (the delay follows it when synced)".into());
            }
            None
        }
        D_MIDI => {
            let g = midi_geo();
            for (k, r) in g.profiles.iter().enumerate() {
                if r.contains(x, y) {
                    return Some(format!("{}: {}", PROFILES[k].name, PROFILES[k].about));
                }
            }
            if g.quick.iter().any(|r| r.contains(x, y)) {
                return Some(
                    "Click, then move the controller: it moves this. Right-click forgets it".into(),
                );
            }
            for k in 0..MAP_ROWS {
                let cols = map_cols(map_row(&g, k));
                if cols[2].contains(x, y) {
                    return Some("A knob's range: the wheel sets min (left) and max (right), right-click turns it around; a switch: click changes the mode".into());
                }
                if cols[3].contains(x, y) {
                    return Some(
                        "The curve: linear, slow (fine at the start, for volume) or fast".into(),
                    );
                }
                if cols[4].contains(x, y) {
                    return Some(
                        "Click: for every preset, or only while the loaded preset plays".into(),
                    );
                }
            }
            None
        }
        _ => None,
    }
}

/// F11 shows and hides the stage view; Escape closes it and stops a
/// learn.
pub fn key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
    use niruaudio::gui::keys::Key;
    if ev.sym == KEY_F11 {
        set_stage(shared, !stage_on(shared));
        return true;
    }
    if matches!(ev.key, Some(Key::Escape)) {
        if let Some(c) = ctl(shared) {
            if c.learning_target().is_some() {
                c.cancel_learn();
                return true;
            }
        }
        if stage_on(shared) {
            set_stage(shared, false);
            return true;
        }
    }
    if stage_on(shared) {
        // On stage the arrows and the number keys play switches.
        if let Some(c) = ctl(shared) {
            match ev.key {
                Some(Key::Right) => c.request(Cmd::Next),
                Some(Key::Left) => c.request(Cmd::Prev),
                Some(Key::Up) => c.request(Cmd::BankUp),
                Some(Key::Down) => c.request(Cmd::BankDown),
                _ => match ev.text.as_deref().and_then(|t| t.parse::<u8>().ok()) {
                    Some(n) => c.request(Cmd::Pick(if n == 0 { 9 } else { n - 1 })),
                    None => return false,
                },
            }
            return true;
        }
    }
    false
}

// ---- MIDI LEARN on every control -----------------------------------------------------

const LEARN_ALL: u32 = 1;
const LEARN_PRESET: u32 = 2;
const FORGET: u32 = 3;

/// The target a parameter's control is learned for.
pub fn target_of(param: usize) -> Target {
    if param == TUNER {
        return Target::Tuner;
    }
    for s in 0..SLOTS {
        if param == slot_base(s) + S_ON {
            return Target::Slot(s);
        }
    }
    Target::Param(param)
}

/// `EditorSpec::param_menu`: MIDI LEARN rows for a control.
pub fn param_menu(shared: &Shared, param: usize) -> Vec<AppMenuRow> {
    let Some(c) = ctl(shared) else {
        return Vec::new();
    };
    let t = target_of(param);
    let preset = shared.preset_name();
    let row = |label: String, id: u32| AppMenuRow {
        label,
        header: false,
        checked: false,
        id,
    };
    let mut v = vec![
        row("MIDI LEARN".into(), LEARN_ALL),
        row(
            format!("MIDI LEARN FOR {}", preset.to_uppercase()),
            LEARN_PRESET,
        ),
    ];
    let s = c.settings();
    if let Some(m) = s.source_of(t, &preset) {
        v.push(row(format!("FORGET {}", m.src.label()), FORGET));
    }
    v
}

/// `EditorSpec::param_pick`.
pub fn param_pick(shared: &Shared, param: usize, id: u32) {
    let Some(c) = ctl(shared) else { return };
    let t = target_of(param);
    let preset = shared.preset_name();
    match id {
        LEARN_ALL => learn_status(shared, &c, t, ""),
        LEARN_PRESET => learn_status(shared, &c, t, &preset),
        FORGET => {
            let scope = c
                .settings()
                .source_of(t, &preset)
                .map(|m| m.preset.clone())
                .unwrap_or_default();
            c.edit_settings(|s| s.forget(t, &scope));
            shared.set_status(&format!("MIDI: {} forgotten", t.label()));
        }
        _ => {}
    }
}

fn learn_status(shared: &Shared, c: &Ctl, t: Target, preset: &str) {
    c.armed.store(true, Ordering::Release);
    c.start_learn(t, preset);
    shared.set_status(&format!(
        "MIDI LEARN {}: move a controller (Esc stops)",
        t.label()
    ));
}

/// A right-click on a control drawn in a display (a pedal's knob or
/// footswitch, an amp knob): learn it (Shift: forget it).
pub fn learn_display(shared: &Shared, param: usize, forget: bool) {
    if forget {
        param_pick(shared, param, FORGET);
    } else {
        param_pick(shared, param, LEARN_ALL);
    }
}

/// The MIDI source learned for a parameter's control, for a tag.
pub fn learned_label(shared: &Shared, param: usize) -> Option<String> {
    let c = ctl(shared)?;
    let s = c.settings();
    s.source_of(target_of(param), &shared.preset_name())
        .map(|m| m.src.label())
}

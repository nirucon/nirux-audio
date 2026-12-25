#![allow(clippy::needless_range_loop)]
//! The editor: three pages. SIMPLE has the preset browser, the chain at a
//! glance, the tuner and four big knobs (GAIN, TONE, ROOM, MIX). RIG has
//! the pedalboard (click a pedal's name to change it, drag a pedal to
//! reorder, stomp the footswitch), the amp with its own face per family
//! and the cab with two mics to drag over the cone. POST has dual, the
//! effects after the cab and the output.
use crate::engine::{self, SC_GEN};
use crate::params::*;
use crate::voicing::{builtin_amps, builtin_cabs, AmpVoicing, Tubes};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{knob, label, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::preset::{parse_preset, Preset};
use niruaudio::shared::{Gesture, Shared};
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

pub const D_PRESETS: u32 = 0;
pub const D_CHAIN: u32 = 1;
pub const D_TUNER: u32 = 2;
pub const D_PEDALS: u32 = 3;
pub const D_AMP: u32 = 4;
pub const D_CAB: u32 = 5;
pub const D_PACKS: u32 = 6;
/// A selector for a choice parameter: `SEL0 + param`.
pub const SEL0: u32 = 1000;

pub const PAGES: &[&str] = &["SIMPLE", "RIG", "POST"];
pub const PAGE_SIMPLE: u8 = 0;
pub const PAGE_RIG: u8 = 1;
pub const PAGE_POST: u8 = 2;
pub const TABS: R = R::new(16.0, 60.0, 330.0, 24.0);
/// The scope slot holding the page.
pub const SC_PAGE: usize = 12;

pub const W: f32 = 1100.0;
pub const H: f32 = 724.0;

pub const R_PRESETS: R = R::new(16.0, 94.0, 560.0, 618.0);
pub const R_CHAIN: R = R::new(588.0, 94.0, 496.0, 132.0);
pub const R_TUNER: R = R::new(588.0, 236.0, 496.0, 96.0);
pub const R_PEDALS: R = R::new(16.0, 94.0, 1068.0, 206.0);
pub const R_AMP: R = R::new(16.0, 310.0, 652.0, 214.0);
pub const R_CAB: R = R::new(680.0, 310.0, 404.0, 214.0);
pub const R_PACKS: R = R::new(588.0, 520.0, 496.0, 192.0);

fn rgb(c: (u8, u8, u8)) -> Rgb {
    Rgb(c.0, c.1, c.2)
}

/// The editor layout.
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let sw = |param, x, y, w, label| Widget::Switch {
        param,
        rect: R::new(x, y, w, 26.0),
        label,
    };
    let tg = |param, x, y, w, label| Widget::Toggle {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let sel = |param: usize, x, y, w| Widget::Display {
        rect: R::new(x, y, w, 36.0),
        id: SEL0 + param as u32,
    };
    let group = |x, y, w, h, label| Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    };
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    let mut add = |page: u8, list: Vec<Widget>| {
        pages.extend(std::iter::repeat_n(page, list.len()));
        w.extend(list);
    };
    // ---- SIMPLE ---------------------------------------------------------------
    add(
        PAGE_SIMPLE,
        vec![
            Widget::Display {
                rect: R_PRESETS,
                id: D_PRESETS,
            },
            Widget::Display {
                rect: R_CHAIN,
                id: D_CHAIN,
            },
            Widget::Display {
                rect: R_TUNER,
                id: D_TUNER,
            },
            group(588.0, 344.0, 496.0, 368.0, ""),
            knob(GAIN, 650.0, 430.0, 88.0, "GAIN"),
            knob(TONE, 774.0, 430.0, 88.0, "TONE"),
            knob(ROOM, 898.0, 430.0, 88.0, "ROOM"),
            knob(FX_MIX, 1022.0, 430.0, 88.0, "MIX"),
            knob(INPUT, 650.0, 610.0, 44.0, "Input"),
            knob(GATE, 774.0, 610.0, 44.0, "Gate"),
            knob(OUTPUT, 1022.0, 610.0, 44.0, "Output"),
            tg(TUNER, 850.0, 600.0, 96.0, "Tuner"),
            tg(DUAL, 850.0, 660.0, 96.0, "Dual"),
        ],
    );
    // ---- RIG -------------------------------------------------------------------------
    add(
        PAGE_RIG,
        vec![
            Widget::Display {
                rect: R_PEDALS,
                id: D_PEDALS,
            },
            Widget::Display {
                rect: R_AMP,
                id: D_AMP,
            },
            Widget::Display {
                rect: R_CAB,
                id: D_CAB,
            },
            group(16.0, 534.0, 212.0, 178.0, "INPUT"),
            knob(INPUT, 64.0, 598.0, 42.0, "Input"),
            knob(GATE, 172.0, 598.0, 42.0, "Gate"),
            tg(TUNER, 64.0, 670.0, 116.0, "Tuner mute"),
            group(236.0, 534.0, 432.0, 178.0, "AMP"),
            knob(SAG, 284.0, 598.0, 42.0, "Sag"),
            knob(AMP_LEVEL, 380.0, 598.0, 42.0, "Level"),
            sw(QUALITY, 440.0, 586.0, 96.0, "Quality"),
            Widget::File {
                slot: STR_NAM,
                rect: R::new(252.0, 660.0, 400.0, 36.0),
                label: "NAM capture (amp: NAM Capture)",
                exts: &["nam"],
                library: "nam",
                link: Some(("Get captures at tone3000.com", "https://www.tone3000.com")),
            },
            group(680.0, 534.0, 404.0, 178.0, "MICS"),
            sel(MIC_A, 696.0, 560.0, 190.0),
            sel(MIC_B, 696.0, 604.0, 190.0),
            knob(MIC_A_AXIS, 930.0, 590.0, 36.0, "A axis"),
            knob(MIC_B_AXIS, 1030.0, 590.0, 36.0, "B axis"),
            knob(CAB_LOW, 930.0, 670.0, 36.0, "Low cut"),
            knob(CAB_HIGH, 1030.0, 670.0, 36.0, "High cut"),
            Widget::File {
                slot: STR_IR,
                rect: R::new(696.0, 656.0, 190.0, 36.0),
                label: "User IR",
                exts: &["wav"],
                library: "ir",
                link: None,
            },
        ],
    );
    // ---- POST ------------------------------------------------------------------------
    add(
        PAGE_POST,
        vec![
            group(
                16.0,
                94.0,
                1068.0,
                112.0,
                "DUAL: TWO AMPS AND CABS, LEFT AND RIGHT",
            ),
            tg(DUAL, 40.0, 144.0, 96.0, "Dual"),
            sel(AMP_B, 170.0, 138.0, 220.0),
            sel(CAB_B, 410.0, 138.0, 220.0),
            knob(GAIN_B, 730.0, 160.0, 44.0, "Gain B"),
            knob(WIDTH, 850.0, 160.0, 44.0, "Width"),
            group(16.0, 216.0, 348.0, 290.0, "MODULATION"),
            tg(MOD_ON, 36.0, 250.0, 90.0, "On"),
            sel(MOD_MODE, 140.0, 244.0, 206.0),
            knob(MOD_RATE, 74.0, 400.0, 52.0, "Rate"),
            knob(MOD_DEPTH, 190.0, 400.0, 52.0, "Depth"),
            knob(MOD_MIX, 306.0, 400.0, 52.0, "Mix"),
            group(376.0, 216.0, 348.0, 290.0, "DELAY"),
            tg(DLY_ON, 396.0, 250.0, 90.0, "On"),
            sel(DLY_MODE, 500.0, 244.0, 206.0),
            sel(DLY_SYNC, 500.0, 290.0, 206.0),
            knob(DLY_TIME, 434.0, 420.0, 52.0, "Time"),
            knob(DLY_FB, 550.0, 420.0, 52.0, "Feedback"),
            knob(DLY_MIX, 666.0, 420.0, 52.0, "Mix"),
            group(736.0, 216.0, 348.0, 290.0, "REVERB"),
            tg(REV_ON, 756.0, 250.0, 90.0, "On"),
            sel(REV_SPACE, 860.0, 244.0, 206.0),
            sel(REV_SHIMMER, 860.0, 290.0, 206.0),
            tg(REV_FREEZE, 756.0, 296.0, 90.0, "Freeze"),
            knob(REV_DECAY, 820.0, 420.0, 52.0, "Decay"),
            knob(REV_MIX, 1000.0, 420.0, 52.0, "Mix"),
            group(16.0, 516.0, 560.0, 196.0, "OUTPUT"),
            knob(ROOM, 76.0, 600.0, 52.0, "Room"),
            knob(TONE, 182.0, 600.0, 52.0, "Tone"),
            knob(FX_MIX, 288.0, 600.0, 52.0, "FX mix"),
            knob(OUTPUT, 394.0, 600.0, 52.0, "Output"),
            tg(TUNER, 450.0, 660.0, 110.0, "Tuner mute"),
            Widget::Display {
                rect: R_PACKS,
                id: D_PACKS,
            },
        ],
    );
    EditorSpec {
        width: W,
        height: H,
        tagline: "GUITAR RIG",
        widgets: w,
        pages: PAGES,
        page_tabs: TABS,
        page_slot: SC_PAGE,
        widget_page: pages,
        ..Default::default()
    }
}

// ---- Shared helpers -----------------------------------------------------------------

fn v(shared: &Shared, i: usize) -> f32 {
    shared.get(i)
}

fn norm(shared: &Shared, i: usize) -> f32 {
    PARAMS[i].to_normalized(shared.get(i))
}

fn set(shared: &Shared, i: usize, value: f32) {
    shared.edit(i, value, Gesture::Single);
}

fn step_choice(shared: &Shared, i: usize, d: i32, len: usize) {
    let cur = shared.get(i).round() as i32;
    let n = len as i32;
    set(shared, i, ((cur + d).rem_euclid(n)) as f32);
}

fn hash_f(h: &mut impl Hasher, x: f32) {
    x.to_bits().hash(h);
}

/// A drag in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A knob: param, start y, start normalized value.
    Knob(usize, f32, f32),
    /// A pedal being moved: slot, start x, now x.
    Pedal(usize, f32, f32),
    /// A mic on the cone: 0 A, 1 B.
    Mic(usize),
    /// A horizontal bar: param, its rect's x and width.
    Bar(usize, f32, f32),
}

static DRAG: Mutex<Option<Drag>> = Mutex::new(None);
static SCROLL: Mutex<f32> = Mutex::new(0.0);

fn drag() -> Option<Drag> {
    *DRAG.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_drag(d: Option<Drag>) {
    *DRAG.lock().unwrap_or_else(|e| e.into_inner()) = d;
}

/// Knob drags: down begins, moves follow, up ends. Returns handled.
fn knob_mouse(ev: MouseEvent, y: f32, shared: &Shared, hit: Option<usize>) -> bool {
    match ev {
        MouseEvent::Down {
            button: 1, double, ..
        } => {
            let Some(p) = hit else {
                return false;
            };
            if double {
                set(shared, p, PARAMS[p].default);
                return true;
            }
            shared.edit(p, shared.get(p), Gesture::Begin);
            set_drag(Some(Drag::Knob(p, y, norm(shared, p))));
            true
        }
        MouseEvent::Wheel { dy, shift } => {
            let Some(p) = hit else {
                return false;
            };
            let step = if shift { 0.005 } else { 0.03 };
            let n = (norm(shared, p) + dy.signum() * step).clamp(0.0, 1.0);
            set(shared, p, PARAMS[p].from_normalized(n));
            true
        }
        MouseEvent::Drag => {
            if let Some(Drag::Knob(p, y0, n0)) = drag() {
                let n = (n0 + (y0 - y) / 200.0).clamp(0.0, 1.0);
                shared.edit(p, PARAMS[p].from_normalized(n), Gesture::Drag);
                return true;
            }
            false
        }
        MouseEvent::Up => {
            if let Some(Drag::Knob(p, ..)) = drag() {
                shared.edit(p, shared.get(p), Gesture::End);
                set_drag(None);
                return true;
            }
            false
        }
        _ => false,
    }
}

// ---- Presets (SIMPLE) -------------------------------------------------------------

fn factory() -> &'static [Preset] {
    static P: OnceLock<Vec<Preset>> = OnceLock::new();
    P.get_or_init(|| {
        crate::FACTORY
            .iter()
            .map(|t| parse_preset(&PARAMS, t, true))
            .collect()
    })
}

struct UserCache {
    at: Option<std::time::Instant>,
    list: Vec<Preset>,
    /// When the packs folder last changed, as last seen.
    packs_at: Option<std::time::SystemTime>,
}

static USER: Mutex<UserCache> = Mutex::new(UserCache {
    at: None,
    list: Vec::new(),
    packs_at: None,
});

fn user_presets() -> Vec<Preset> {
    let mut u = USER.lock().unwrap_or_else(|e| e.into_inner());
    let stale = u.at.is_none_or(|t| t.elapsed().as_secs() >= 3);
    if stale {
        // A pack installed (or removed) while the host runs: its presets
        // are linked in now, not at the next start. Only when the packs
        // folder changed (a folder added or taken away changes its time).
        let packs_at = crate::packs::packs_root()
            .and_then(|r| std::fs::metadata(r).ok())
            .and_then(|m| m.modified().ok());
        if packs_at != u.packs_at {
            if u.packs_at.is_some() || packs_at.is_some() {
                crate::packs::link_presets();
            }
            u.packs_at = packs_at;
        }
        u.list = niruaudio::preset::user_dir("nirurig")
            .map(|d| niruaudio::preset::list_user(&PARAMS, &d))
            .unwrap_or_default();
        u.at = Some(std::time::Instant::now());
    }
    u.list.clone()
}

/// The browser's rows: a category title or a preset.
enum Row {
    Title(String),
    Item(Preset),
}

fn rows() -> Vec<Row> {
    let mut out = Vec::new();
    let mut cats: Vec<String> = Vec::new();
    let all: Vec<Preset> = factory().iter().cloned().chain(user_presets()).collect();
    for p in &all {
        if !cats.contains(&p.category) {
            cats.push(p.category.clone());
        }
    }
    for c in cats {
        out.push(Row::Title(c.clone()));
        for p in all.iter().filter(|p| p.category == c) {
            out.push(Row::Item(p.clone()));
        }
    }
    out
}

const ROW_H: f32 = 22.0;

fn row_rects(rect: R, n: usize, scroll: f32) -> Vec<R> {
    let cols = 2;
    let per = ((rect.h - 40.0) / ROW_H).floor() as usize;
    let cw = (rect.w - 24.0) / cols as f32;
    (0..n)
        .map(|i| {
            let col = (i / per.max(1)) as f32 - scroll;
            let row = (i % per.max(1)) as f32;
            R::new(
                rect.x + 12.0 + col * cw,
                rect.y + 32.0 + row * ROW_H,
                cw - 8.0,
                ROW_H,
            )
        })
        .collect()
}

fn draw_presets(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 8.0, pal.inset, 1.0);
    label(
        c,
        rect.x + 14.0,
        rect.y + 10.0,
        Align::Left,
        pal,
        "PRESETS",
        9.0,
    );
    let cur = shared.preset_name();
    let list = rows();
    let scroll = *SCROLL.lock().unwrap_or_else(|e| e.into_inner());
    for (r, row) in row_rects(rect, list.len(), scroll).iter().zip(&list) {
        if r.x < rect.x || r.right() > rect.right() + 1.0 {
            continue;
        }
        match row {
            Row::Title(t) => {
                c.text(
                    Face::Sans,
                    10.0,
                    r.x + 2.0,
                    r.y + 6.0,
                    Align::Left,
                    pal.accent,
                    1.0,
                    &t.to_uppercase(),
                );
            }
            Row::Item(p) => {
                let on = p.name == cur;
                if on {
                    c.rrect(
                        R::new(r.x, r.y + 1.0, r.w, r.h - 2.0),
                        4.0,
                        pal.accent,
                        0.25,
                    );
                }
                c.text(
                    Face::Sans,
                    12.0,
                    r.x + 14.0,
                    r.y + 4.0,
                    Align::Left,
                    if on { pal.text } else { pal.label },
                    1.0,
                    &p.name,
                );
            }
        }
    }
}

fn presets_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    match ev {
        MouseEvent::Wheel { dy, .. } => {
            let list = rows();
            let per = ((rect.h - 40.0) / ROW_H).floor().max(1.0);
            let cols = (list.len() as f32 / per).ceil();
            let mut s = SCROLL.lock().unwrap_or_else(|e| e.into_inner());
            *s = (*s - dy.signum()).clamp(0.0, (cols - 2.0).max(0.0));
            true
        }
        MouseEvent::Down { button: 1, .. } => {
            let list = rows();
            let scroll = *SCROLL.lock().unwrap_or_else(|e| e.into_inner());
            for (r, row) in row_rects(rect, list.len(), scroll).iter().zip(&list) {
                if let Row::Item(p) = row {
                    if r.contains(x, y) {
                        shared.apply(&p.values, &p.name, true);
                        for (slot, key) in [(STR_PACK_AMP, "pack_amp"), (STR_PACK_CAB, "pack_cab")]
                        {
                            shared.set_string(slot, p.string(key).unwrap_or(""));
                        }
                        return true;
                    }
                }
            }
            false
        }
        _ => false,
    }
}

// ---- The chain at a glance ------------------------------------------------------

fn chain_blocks(rect: R) -> Vec<(R, &'static str, u8)> {
    let names: [(&str, u8); 7] = [
        ("PEDALS", PAGE_RIG),
        ("AMP", PAGE_RIG),
        ("LOOP", PAGE_RIG),
        ("CAB", PAGE_RIG),
        ("MOD", PAGE_POST),
        ("DELAY", PAGE_POST),
        ("REVERB", PAGE_POST),
    ];
    let w = (rect.w - 24.0 - 6.0 * 8.0) / 7.0;
    names
        .iter()
        .enumerate()
        .map(|(i, &(n, p))| {
            (
                R::new(rect.x + 12.0 + i as f32 * (w + 8.0), rect.y + 62.0, w, 52.0),
                n,
                p,
            )
        })
        .collect()
}

fn amp_name(shared: &Shared, a: usize) -> String {
    if a < BUILTIN_AMPS {
        builtin_amps()[a].name.clone()
    } else if a == AMP_NAM {
        let p = shared.string(STR_NAM);
        let f = std::path::Path::new(&p)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if f.is_empty() {
            "NAM (none)".into()
        } else {
            f
        }
    } else {
        pack_amp(shared)
            .map(|v| v.name.clone())
            .unwrap_or_else(|| "PACK (none)".into())
    }
}

fn cab_name(shared: &Shared, c: usize) -> String {
    if c < BUILTIN_CABS {
        builtin_cabs()[c].name.clone()
    } else if c == CAB_USER {
        let p = shared.string(STR_IR);
        std::path::Path::new(&p)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "USER IR (none)".into())
    } else if c == CAB_OFF {
        "NO CAB".into()
    } else {
        let r = shared.string(STR_PACK_CAB);
        crate::packs::find_cab(&r)
            .map(|(c, _)| c.name)
            .unwrap_or_else(|_| "PACK (none)".into())
    }
}

fn draw_chain(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 8.0, pal.inset, 1.0);
    label(
        c,
        rect.x + 14.0,
        rect.y + 10.0,
        Align::Left,
        pal,
        "THE RIG",
        9.0,
    );
    let amp = v(shared, AMP) as usize;
    let cab = v(shared, CAB) as usize;
    let mut desc = format!(
        "{}  ch {}  into  {}",
        amp_name(shared, amp),
        CHANNELS[(v(shared, CHANNEL) as usize).min(3)],
        cab_name(shared, cab)
    );
    if v(shared, DUAL) > 0.5 {
        desc.push_str(&format!(
            "   |   {} into {}",
            amp_name(shared, v(shared, AMP_B) as usize),
            cab_name(shared, v(shared, CAB_B) as usize)
        ));
    }
    c.text(
        Face::Sans,
        12.0,
        rect.x + 14.0,
        rect.y + 32.0,
        Align::Left,
        pal.text,
        1.0,
        &desc,
    );
    let pedals_on = (0..PRE_SLOTS).any(|s| slot_kind_on(shared, s));
    let loop_on = (PRE_SLOTS..SLOTS).any(|s| slot_kind_on(shared, s));
    for (r, n, _) in chain_blocks(rect) {
        let on = match n {
            "PEDALS" => pedals_on,
            "LOOP" => loop_on,
            "CAB" => cab != CAB_OFF,
            "MOD" => v(shared, MOD_ON) > 0.5,
            "DELAY" => v(shared, DLY_ON) > 0.5,
            "REVERB" => v(shared, REV_ON) > 0.5,
            _ => true,
        };
        c.rrect(
            r,
            6.0,
            if on { pal.accent } else { pal.panel },
            if on { 0.85 } else { 1.0 },
        );
        c.rrect_stroke(r, 6.0, pal.edge, 1.0, 1.0);
        c.text(
            Face::Sans,
            10.5,
            r.cx(),
            r.cy() - 6.0,
            Align::Center,
            if on { Rgb::WHITE } else { pal.label },
            1.0,
            n,
        );
    }
}

fn slot_kind_on(shared: &Shared, s: usize) -> bool {
    let b = slot_base(s);
    let list = slot_kinds(s);
    let k = list[(shared.get(b + S_TYPE).max(0.0) as usize).min(list.len() - 1)];
    k != Kind::Empty && shared.get(b + S_ON) > 0.5
}

fn chain_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    if let MouseEvent::Down { button: 1, .. } = ev {
        for (r, _, p) in chain_blocks(rect) {
            if r.contains(x, y) {
                shared.scope[SC_PAGE].set(p as f32);
                return true;
            }
        }
    }
    false
}

// ---- Tuner ------------------------------------------------------------------------------

fn draw_tuner(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 8.0, pal.lcd_bg, 1.0);
    label(
        c,
        rect.x + 14.0,
        rect.y + 10.0,
        Align::Left,
        pal,
        "TUNER",
        9.0,
    );
    let r = crate::tuner::reading(shared);
    let mid = rect.x + rect.w * 0.5 + 40.0;
    let y = rect.y + rect.h * 0.62;
    let span = rect.w * 0.30;
    c.line(mid - span, y, mid + span, y, pal.lcd_dim, 1.0, 1.0);
    for k in -5..=5 {
        let x = mid + span * k as f32 / 5.0;
        let h = if k == 0 { 14.0 } else { 6.0 };
        c.line(x, y - h, x, y + h, pal.lcd_dim, 1.0, 1.0);
    }
    match r {
        Some(r) => {
            let ok = r.cents.abs() < 3.0;
            let col = if ok { pal.lcd_on } else { pal.warn };
            c.text(
                Face::Sans,
                34.0,
                rect.x + 70.0,
                rect.y + 26.0,
                Align::Center,
                col,
                1.0,
                &format!("{}{}", r.name(), r.octave()),
            );
            let x = mid + span * (r.cents / 50.0).clamp(-1.0, 1.0);
            c.rrect(R::new(x - 3.0, y - 18.0, 6.0, 36.0), 3.0, col, 1.0);
            c.text(
                Face::Mono,
                11.0,
                rect.right() - 14.0,
                rect.y + 10.0,
                Align::Right,
                pal.lcd_on,
                1.0,
                &format!("{:.1} Hz  {:+.0} c", r.hz, r.cents),
            );
        }
        None => {
            c.text(
                Face::Sans,
                34.0,
                rect.x + 70.0,
                rect.y + 26.0,
                Align::Center,
                pal.lcd_dim,
                1.0,
                "-",
            );
        }
    }
}

// ---- Pedals (RIG) -----------------------------------------------------------------

const PED_W: f32 = 158.0;
const PED_STEP: f32 = 166.0;
const AMP_GAP: f32 = 56.0;

pub fn pedal_rect(rect: R, s: usize) -> R {
    let x = if s < PRE_SLOTS {
        rect.x + 8.0 + s as f32 * PED_STEP
    } else {
        rect.x + 8.0 + PRE_SLOTS as f32 * PED_STEP + AMP_GAP + (s - PRE_SLOTS) as f32 * PED_STEP
    };
    R::new(x, rect.y + 8.0, PED_W, rect.h - 16.0)
}

fn pedal_knob_pos(r: R, k: usize) -> (f32, f32) {
    let x = r.x + if k % 2 == 0 { r.w * 0.28 } else { r.w * 0.72 };
    let y = r.y + if k < 2 { 70.0 } else { 136.0 };
    (x, y)
}

fn pedal_name_rect(r: R) -> R {
    R::new(r.x, r.y, r.w, 30.0)
}

fn pedal_switch(r: R) -> (f32, f32) {
    (r.cx(), r.bottom() - 16.0)
}

fn kind_of(shared: &Shared, s: usize) -> Kind {
    let list = slot_kinds(s);
    list[(shared.get(slot_base(s) + S_TYPE).max(0.0) as usize).min(list.len() - 1)]
}

fn draw_pedals(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 8.0, pal.inset, 1.0);
    // The amp between the pedals and the loop.
    let ax = rect.x + 8.0 + PRE_SLOTS as f32 * PED_STEP;
    c.text(
        Face::Sans,
        10.0,
        ax + AMP_GAP * 0.5 - 4.0,
        rect.cy() - 18.0,
        Align::Center,
        pal.label,
        1.0,
        "AMP",
    );
    c.line(
        ax + 4.0,
        rect.cy(),
        ax + AMP_GAP - 12.0,
        rect.cy(),
        pal.label,
        0.8,
        1.5,
    );
    c.text(
        Face::Sans,
        9.0,
        ax + AMP_GAP * 0.5 - 4.0,
        rect.cy() + 6.0,
        Align::Center,
        pal.label,
        0.8,
        "LOOP",
    );
    let dragging = match drag() {
        Some(Drag::Pedal(s, x0, x1)) => Some((s, x1 - x0)),
        _ => None,
    };
    for s in 0..SLOTS {
        let mut r = pedal_rect(rect, s);
        if let Some((ds, dx)) = dragging {
            if ds == s {
                r = R::new(r.x + dx, r.y - 4.0, r.w, r.h);
            }
        }
        draw_pedal(c, r, shared, s, pal);
    }
    if let Some((ds, dx)) = dragging {
        if let Some(t) = drop_target(rect, ds, pedal_rect(rect, ds).cx() + dx) {
            let r = pedal_rect(rect, t);
            c.rrect_stroke(r.grow(3.0), 9.0, pal.accent, 1.0, 2.0);
        }
    }
}

fn draw_pedal(c: &mut Canvas, r: R, shared: &Shared, s: usize, pal: &Palette) {
    let kind = kind_of(shared, s);
    let info = kind_info(kind);
    let b = slot_base(s);
    if kind == Kind::Empty {
        c.rrect_stroke(r, 8.0, pal.edge, 1.0, 1.0);
        c.text(
            Face::Sans,
            22.0,
            r.cx(),
            r.cy() - 26.0,
            Align::Center,
            pal.label,
            0.7,
            "+",
        );
        c.text(
            Face::Sans,
            10.0,
            r.cx(),
            r.cy() + 6.0,
            Align::Center,
            pal.label,
            0.8,
            if s < PRE_SLOTS { "PEDAL" } else { "LOOP" },
        );
        c.text(
            Face::Sans,
            9.0,
            r.cx(),
            r.cy() + 22.0,
            Align::Center,
            pal.label,
            0.6,
            "click to choose",
        );
        return;
    }
    let col = rgb(info.color);
    let on = shared.get(b + S_ON) > 0.5;
    c.rrect(
        R::new(r.x + 2.0, r.y + 3.0, r.w, r.h),
        9.0,
        Rgb::BLACK,
        0.35,
    );
    c.gradient(r, 9.0, col.mix(Rgb::WHITE, 0.12), col.mix(Rgb::BLACK, 0.25));
    c.rrect_stroke(r, 9.0, Rgb::BLACK, 0.5, 1.0);
    let light = (info.color.0 as u32 + info.color.1 as u32 + info.color.2 as u32) > 420;
    let ink = if light {
        Rgb(20, 20, 22)
    } else {
        Rgb(236, 232, 224)
    };
    c.text(
        Face::Sans,
        12.5,
        r.cx(),
        r.y + 6.0,
        Align::Center,
        ink,
        1.0,
        info.name,
    );
    c.text(
        Face::Sans,
        8.0,
        r.cx(),
        r.y + 21.0,
        Align::Center,
        ink,
        0.7,
        info.what,
    );
    for k in 0..4 {
        let (x, y) = pedal_knob_pos(r, k);
        let p = b + S_A + k;
        let hot = matches!(drag(), Some(Drag::Knob(q, ..)) if q == p);
        let mut kp = *pal;
        kp.label = ink;
        kp.accent = if light { Rgb(30, 30, 30) } else { pal.accent };
        knob(
            c,
            x,
            y,
            30.0,
            info.knobs[k],
            norm(shared, p),
            false,
            &PARAMS[p].format(shared.get(p)),
            &kp,
            hot,
        );
    }
    let (sx, sy) = pedal_switch(r);
    c.circle(sx, sy, 10.0, Rgb(30, 30, 32), 1.0);
    c.disc(sx, sy, 8.0, Rgb(200, 200, 205), Rgb(110, 110, 115));
    let led = if on {
        Rgb(255, 50, 40)
    } else {
        Rgb(70, 20, 20)
    };
    c.circle(r.right() - 16.0, sy, 4.0, led, 1.0);
    if on {
        c.circle(r.right() - 16.0, sy, 8.0, led, 0.25);
    }
}

/// Which slot a pedal dragged to `x` lands in (only within its group).
fn drop_target(rect: R, from: usize, x: f32) -> Option<usize> {
    let group: Vec<usize> = if from < PRE_SLOTS {
        (0..PRE_SLOTS).collect()
    } else {
        (PRE_SLOTS..SLOTS).collect()
    };
    group.into_iter().filter(|&t| t != from).find(|&t| {
        let r = pedal_rect(rect, t);
        x >= r.x && x <= r.right()
    })
}

/// Swap two slots' settings (one undo step per parameter, as a host sees it).
pub fn swap_slots(shared: &Shared, a: usize, b: usize) {
    if a == b || (a < PRE_SLOTS) != (b < PRE_SLOTS) {
        return;
    }
    let (ba, bb) = (slot_base(a), slot_base(b));
    for k in 0..SLOT_LEN {
        let (va, vb) = (shared.get(ba + k), shared.get(bb + k));
        if va != vb {
            set(shared, ba + k, vb);
            set(shared, bb + k, va);
        }
    }
}

fn pedals_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    // Knobs first (drags, wheel).
    let hit_knob = (0..SLOTS).find_map(|s| {
        if kind_of(shared, s) == Kind::Empty {
            return None;
        }
        let r = pedal_rect(rect, s);
        (0..4).find_map(|k| {
            let (kx, ky) = pedal_knob_pos(r, k);
            ((x - kx).powi(2) + (y - ky).powi(2) < 17.0f32.powi(2))
                .then_some(slot_base(s) + S_A + k)
        })
    });
    match ev {
        MouseEvent::Drag => {
            if let Some(Drag::Pedal(s, x0, _)) = drag() {
                set_drag(Some(Drag::Pedal(s, x0, x)));
                return true;
            }
            knob_mouse(ev, y, shared, hit_knob)
        }
        MouseEvent::Up => {
            if let Some(Drag::Pedal(s, x0, x1)) = drag() {
                set_drag(None);
                if (x1 - x0).abs() > 12.0 {
                    if let Some(t) = drop_target(rect, s, pedal_rect(rect, s).cx() + x1 - x0) {
                        swap_slots(shared, s, t);
                    }
                }
                return true;
            }
            knob_mouse(ev, y, shared, hit_knob)
        }
        MouseEvent::Wheel { dy, .. } => {
            if hit_knob.is_some() {
                return knob_mouse(ev, y, shared, hit_knob);
            }
            for s in 0..SLOTS {
                if pedal_name_rect(pedal_rect(rect, s)).contains(x, y) {
                    step_choice(
                        shared,
                        slot_base(s) + S_TYPE,
                        if dy > 0.0 { -1 } else { 1 },
                        slot_kinds(s).len(),
                    );
                    return true;
                }
            }
            false
        }
        MouseEvent::Down { button, .. } => {
            if button == 1 && hit_knob.is_some() {
                return knob_mouse(ev, y, shared, hit_knob);
            }
            for s in 0..SLOTS {
                let r = pedal_rect(rect, s);
                if !r.contains(x, y) {
                    continue;
                }
                let b = slot_base(s);
                let n = slot_kinds(s).len();
                let empty = kind_of(shared, s) == Kind::Empty;
                if empty || pedal_name_rect(r).contains(x, y) {
                    step_choice(shared, b + S_TYPE, if button == 3 { -1 } else { 1 }, n);
                    if empty {
                        set(shared, b + S_ON, 1.0);
                    }
                    return true;
                }
                let (sx, sy) = pedal_switch(r);
                if (x - sx).powi(2) + (y - sy).powi(2) < 14.0f32.powi(2) || button == 3 {
                    set(
                        shared,
                        b + S_ON,
                        if shared.get(b + S_ON) > 0.5 { 0.0 } else { 1.0 },
                    );
                    return true;
                }
                if button == 1 {
                    set_drag(Some(Drag::Pedal(s, x, x)));
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

// ---- The amp (RIG) ---------------------------------------------------------------------

fn pack_amp(shared: &Shared) -> Option<AmpVoicing> {
    static CACHE: Mutex<Option<(String, Option<AmpVoicing>)>> = Mutex::new(None);
    let r = shared.string(STR_PACK_AMP);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if c.as_ref().map(|x| &x.0) != Some(&r) {
        *c = Some((r.clone(), crate::packs::find_amp(&r).ok()));
    }
    c.as_ref().and_then(|x| x.1.clone())
}

const AMP_KNOBS: [(usize, &str); 7] = [
    (GAIN, "GAIN"),
    (BASS, "BASS"),
    (MID, "MIDDLE"),
    (TREBLE, "TREBLE"),
    (PRESENCE, "PRESENCE"),
    (DEPTH, "DEPTH"),
    (MASTER, "MASTER"),
];

fn amp_knob_pos(rect: R, k: usize) -> (f32, f32) {
    (rect.x + 62.0 + k as f32 * 88.0, rect.y + 160.0)
}

fn chan_rect(rect: R, i: usize) -> R {
    R::new(
        rect.right() - 324.0 + i as f32 * 78.0,
        rect.y + 64.0,
        72.0,
        30.0,
    )
}

fn amp_arrows(rect: R) -> (R, R, R) {
    (
        R::new(rect.x + 14.0, rect.y + 14.0, 24.0, 40.0),
        R::new(rect.x + 40.0, rect.y + 10.0, 230.0, 48.0),
        R::new(rect.x + 272.0, rect.y + 14.0, 24.0, 40.0),
    )
}

fn tubes_rect(rect: R) -> R {
    R::new(rect.right() - 324.0, rect.y + 16.0, 150.0, 30.0)
}

fn bright_rect(rect: R) -> R {
    R::new(rect.right() - 168.0, rect.y + 16.0, 72.0, 30.0)
}

fn draw_amp(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let a = (v(shared, AMP) as usize).min(AMPS.len() - 1);
    let vo: Option<AmpVoicing> = if a < BUILTIN_AMPS {
        Some(builtin_amps()[a].clone())
    } else if a == AMP_PACK {
        pack_amp(shared)
    } else {
        None
    };
    let (panel, face, lamp, logo, text) = match &vo {
        Some(v) => (
            rgb(v.panel),
            rgb(v.face),
            rgb(v.lamp),
            rgb(v.logo),
            rgb(v.text),
        ),
        None => (
            Rgb(18, 22, 26),
            Rgb(34, 40, 46),
            Rgb(90, 200, 160),
            Rgb(220, 240, 232),
            Rgb(190, 210, 204),
        ),
    };
    // Tolex, piping, the face plate.
    c.rrect(
        R::new(rect.x + 2.0, rect.y + 4.0, rect.w, rect.h),
        12.0,
        Rgb::BLACK,
        0.4,
    );
    c.gradient(
        rect,
        12.0,
        panel.mix(Rgb::WHITE, 0.08),
        panel.mix(Rgb::BLACK, 0.3),
    );
    let fp = R::new(rect.x + 10.0, rect.y + 104.0, rect.w - 20.0, rect.h - 114.0);
    c.gradient(
        fp,
        6.0,
        face.mix(Rgb::WHITE, 0.1),
        face.mix(Rgb::BLACK, 0.15),
    );
    c.rrect_stroke(fp, 6.0, Rgb::BLACK, 0.5, 1.0);
    let (la, name_r, ra) = amp_arrows(rect);
    c.text(
        Face::Sans,
        18.0,
        la.cx(),
        la.y + 8.0,
        Align::Center,
        logo,
        0.7,
        "<",
    );
    c.text(
        Face::Sans,
        18.0,
        ra.cx(),
        ra.y + 8.0,
        Align::Center,
        logo,
        0.7,
        ">",
    );
    let title = amp_name(shared, a).to_uppercase();
    c.text_spaced(
        Face::Sans,
        26.0,
        name_r.x + 8.0,
        name_r.y + 4.0,
        Align::Left,
        logo,
        1.0,
        &title,
        2.0,
    );
    let tag = match (&vo, a) {
        (Some(v), _) => v.tagline.clone(),
        (None, AMP_NAM) => match shared.scope[engine::SC_NAM].get() as u32 {
            1 => "NAM CAPTURE".into(),
            2 => "NAM CAPTURE: COULD NOT LOAD".into(),
            _ => "NAM CAPTURE: LOAD A .NAM FILE BELOW".into(),
        },
        _ => "PACK AMP".into(),
    };
    c.text(
        Face::Sans,
        9.5,
        name_r.x + 10.0,
        name_r.y + 36.0,
        Align::Left,
        logo,
        0.75,
        &tag,
    );
    // The jewel lamp.
    c.circle(rect.x + 318.0, rect.y + 36.0, 9.0, Rgb::BLACK, 0.6);
    c.circle(rect.x + 318.0, rect.y + 36.0, 7.0, lamp, 1.0);
    c.circle(rect.x + 318.0, rect.y + 36.0, 14.0, lamp, 0.2);
    // Channels.
    let chans: Vec<String> = match &vo {
        Some(v) => v.channels.iter().map(|c| c.name.clone()).collect(),
        None => vec![],
    };
    let ch = v(shared, CHANNEL) as usize;
    for (i, n) in chans.iter().enumerate().take(4) {
        let r = chan_rect(rect, i);
        let on = i == ch.min(chans.len() - 1);
        c.rrect(
            r,
            5.0,
            if on { lamp } else { Rgb::BLACK },
            if on { 0.85 } else { 0.35 },
        );
        c.text(
            Face::Sans,
            9.5,
            r.cx(),
            r.y + 9.0,
            Align::Center,
            if on { Rgb::BLACK } else { logo },
            1.0,
            n,
        );
    }
    if let Some(v) = &vo {
        let t = match shared.get(TUBES) as usize {
            1 => Tubes::T6L6,
            2 => Tubes::El34,
            3 => Tubes::Both,
            _ => v.tubes,
        };
        let r = tubes_rect(rect);
        c.rrect(r, 5.0, Rgb::BLACK, 0.35);
        c.text(
            Face::Sans,
            9.5,
            r.cx(),
            r.y + 9.0,
            Align::Center,
            logo,
            1.0,
            &format!("TUBES  {}", t.label()),
        );
        let br = bright_rect(rect);
        let on = shared.get(BRIGHT) > 0.5;
        c.rrect(
            br,
            5.0,
            if on { lamp } else { Rgb::BLACK },
            if on { 0.85 } else { 0.35 },
        );
        c.text(
            Face::Sans,
            9.5,
            br.cx(),
            br.y + 9.0,
            Align::Center,
            if on { Rgb::BLACK } else { logo },
            1.0,
            "BRIGHT",
        );
    }
    // Knobs on the face plate.
    let mut kp = *pal;
    kp.label = text;
    kp.accent = lamp;
    for (k, (p, lab)) in AMP_KNOBS.iter().enumerate() {
        if vo.is_none() && *p != GAIN {
            continue;
        }
        let (x, y) = amp_knob_pos(rect, k);
        let hot = matches!(drag(), Some(Drag::Knob(q, ..)) if q == *p);
        knob(
            c,
            x,
            y,
            46.0,
            lab,
            norm(shared, *p),
            false,
            &PARAMS[*p].format(shared.get(*p)),
            &kp,
            hot,
        );
    }
    if vo.is_none() {
        c.text(
            Face::Sans,
            10.0,
            rect.x + 140.0,
            rect.y + 154.0,
            Align::Left,
            text,
            0.8,
            "The capture is the whole amp: GAIN drives it, shape the tone with a pedal",
        );
    }
}

fn amp_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let a = (v(shared, AMP) as usize).min(AMPS.len() - 1);
    let modelled = a < BUILTIN_AMPS || a == AMP_PACK;
    let hit = AMP_KNOBS.iter().enumerate().find_map(|(k, (p, _))| {
        if !modelled && *p != GAIN {
            return None;
        }
        let (kx, ky) = amp_knob_pos(rect, k);
        ((x - kx).powi(2) + (y - ky).powi(2) < 26.0f32.powi(2)).then_some(*p)
    });
    if let MouseEvent::Down { button, .. } = ev {
        let (la, name_r, ra) = amp_arrows(rect);
        let d = if la.contains(x, y) || (button == 3 && name_r.contains(x, y)) {
            Some(-1)
        } else if ra.contains(x, y) || name_r.contains(x, y) {
            Some(1)
        } else {
            None
        };
        if let Some(d) = d {
            if a == AMP_PACK && name_r.contains(x, y) {
                // Step through the packs' amps.
                let root = crate::packs::packs_root();
                let (amps, _) = root
                    .map(|r| crate::packs::catalog_in(&r, crate::packs::RIG_VERSION))
                    .unwrap_or_default();
                if !amps.is_empty() {
                    let cur = shared.string(STR_PACK_AMP);
                    let i = amps
                        .iter()
                        .position(|(r, _)| *r == cur)
                        .map(|i| i as i32)
                        .unwrap_or(-1);
                    let n = amps.len() as i32;
                    shared.set_string(STR_PACK_AMP, &amps[((i + d).rem_euclid(n)) as usize].0);
                    return true;
                }
            }
            step_choice(shared, AMP, d, AMPS.len());
            return true;
        }
        if modelled && button == 1 {
            let n = builtin_amps()
                .get(a)
                .map(|v| v.channels.len())
                .or_else(|| pack_amp(shared).map(|v| v.channels.len()))
                .unwrap_or(1);
            for i in 0..n.min(4) {
                if chan_rect(rect, i).contains(x, y) {
                    set(shared, CHANNEL, i as f32);
                    return true;
                }
            }
            if tubes_rect(rect).contains(x, y) {
                step_choice(shared, TUBES, 1, TUBE_NAMES.len());
                return true;
            }
            if bright_rect(rect).contains(x, y) {
                set(
                    shared,
                    BRIGHT,
                    if shared.get(BRIGHT) > 0.5 { 0.0 } else { 1.0 },
                );
                return true;
            }
        }
    }
    knob_mouse(ev, y, shared, hit)
}

// ---- The cab (RIG) ----------------------------------------------------------------------

fn cone(rect: R) -> (f32, f32, f32) {
    (rect.x + 107.0, rect.y + 107.0, 88.0)
}

/// Mic A sits left of the centre, mic B right (only the distance from the
/// centre matters).
fn mic_xy(rect: R, which: usize, pos: f32) -> (f32, f32) {
    let (cx, cy, r) = cone(rect);
    let ang = if which == 0 { 200f32 } else { -20f32 }.to_radians();
    (cx + r * pos * ang.cos(), cy - r * pos * ang.sin())
}

fn bar_rect(rect: R, i: usize) -> R {
    R::new(rect.x + 236.0, rect.y + 92.0 + i as f32 * 36.0, 152.0, 14.0)
}

const BARS: [(usize, &str); 3] = [
    (MIC_A_DIST, "A DISTANCE"),
    (MIC_B_DIST, "B DISTANCE"),
    (MIC_BLEND, "A  BLEND  B"),
];

fn cab_arrows(rect: R) -> (R, R, R) {
    (
        R::new(rect.x + 228.0, rect.y + 12.0, 20.0, 34.0),
        R::new(rect.x + 250.0, rect.y + 10.0, 120.0, 38.0),
        R::new(rect.x + 372.0, rect.y + 12.0, 20.0, 34.0),
    )
}

fn draw_cab(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let ci = (v(shared, CAB) as usize).min(CABS.len() - 1);
    let cab = if ci < BUILTIN_CABS {
        Some(builtin_cabs()[ci].clone())
    } else {
        None
    };
    let (tolex, grille, piping) = cab
        .as_ref()
        .map(|c| (rgb(c.tolex), rgb(c.grille), rgb(c.piping)))
        .unwrap_or((Rgb(20, 20, 22), Rgb(46, 46, 50), Rgb(120, 120, 126)));
    c.rrect(
        R::new(rect.x + 2.0, rect.y + 4.0, rect.w, rect.h),
        10.0,
        Rgb::BLACK,
        0.4,
    );
    c.rrect(rect, 10.0, tolex, 1.0);
    let g = R::new(rect.x + 10.0, rect.y + 10.0, 194.0, 194.0);
    c.rrect(g, 6.0, grille, 1.0);
    // Grille weave.
    let mut yy = g.y + 3.0;
    while yy < g.bottom() {
        c.line(g.x + 2.0, yy, g.right() - 2.0, yy, Rgb::BLACK, 0.12, 1.0);
        yy += 4.0;
    }
    c.rrect_stroke(g, 6.0, piping, 0.8, 1.5);
    let (cx, cy, r) = cone(rect);
    if ci != CAB_OFF {
        c.circle(cx, cy, r, Rgb::BLACK, 0.45);
        c.ring(cx, cy, r, Rgb(10, 10, 10), 0.6, 3.0);
        for k in 1..5 {
            c.ring(cx, cy, r * k as f32 / 5.0, Rgb::BLACK, 0.2, 1.0);
        }
        c.disc(cx, cy, r * 0.22, Rgb(60, 60, 62), Rgb(20, 20, 22));
    } else {
        c.text(
            Face::Sans,
            14.0,
            cx,
            cy - 8.0,
            Align::Center,
            pal.label,
            1.0,
            "NO CAB",
        );
    }
    // The mics: B under A in the drawing order.
    for which in [1usize, 0] {
        let (pp, mp) = if which == 0 {
            (MIC_A_POS, MIC_A)
        } else {
            (MIC_B_POS, MIC_B)
        };
        let blend = shared.get(MIC_BLEND) / 100.0;
        let weight = if which == 0 { 1.0 - blend } else { blend };
        let (mx, my) = mic_xy(rect, which, shared.get(pp) / 100.0);
        let col = if which == 0 {
            Rgb(255, 84, 60)
        } else {
            Rgb(70, 170, 255)
        };
        let a = 0.35 + 0.65 * weight.clamp(0.0, 1.0);
        c.circle(mx, my, 11.0, Rgb::BLACK, 0.5 * a);
        c.circle(mx, my, 9.0, col, a);
        c.ring(mx, my, 9.0, Rgb::WHITE, 0.6 * a, 1.0);
        let short = MICS[(shared.get(mp) as usize).min(MICS.len() - 1)];
        c.text(
            Face::Sans,
            9.0,
            mx,
            my - 6.0,
            Align::Center,
            Rgb::WHITE,
            a,
            if which == 0 { "A" } else { "B" },
        );
        let _ = short;
    }
    let ink = Rgb(226, 220, 206);
    let (la, nr, ra) = cab_arrows(rect);
    c.text(
        Face::Sans,
        16.0,
        la.cx(),
        la.y + 8.0,
        Align::Center,
        ink,
        0.8,
        "<",
    );
    c.text(
        Face::Sans,
        16.0,
        ra.cx(),
        ra.y + 8.0,
        Align::Center,
        ink,
        0.8,
        ">",
    );
    c.text(
        Face::Sans,
        13.0,
        nr.cx(),
        nr.y + 4.0,
        Align::Center,
        Rgb(236, 232, 224),
        1.0,
        &cab_name(shared, ci),
    );
    let mics = format!(
        "{}  +  {}",
        MICS[(shared.get(MIC_A) as usize).min(2)],
        MICS[(shared.get(MIC_B) as usize).min(2)]
    );
    c.text(
        Face::Sans,
        9.0,
        nr.cx(),
        nr.y + 24.0,
        Align::Center,
        ink,
        0.9,
        &mics,
    );
    for (i, (p, lab)) in BARS.iter().enumerate() {
        let b = bar_rect(rect, i);
        c.text(Face::Sans, 8.5, b.x, b.y - 13.0, Align::Left, ink, 0.9, lab);
        c.text(
            Face::Mono,
            8.5,
            b.right(),
            b.y - 13.0,
            Align::Right,
            ink,
            0.9,
            &if *p == MIC_BLEND {
                format!("{:.0} %", shared.get(*p))
            } else {
                format!("{:.1} cm", shared.get(*p))
            },
        );
        c.rrect(b, 7.0, Rgb::BLACK, 0.5);
        let n = norm(shared, *p);
        let col = match i {
            0 => Rgb(255, 84, 60),
            1 => Rgb(70, 170, 255),
            _ => pal.accent,
        };
        c.rrect(R::new(b.x, b.y, (b.w * n).max(14.0), b.h), 7.0, col, 0.85);
    }
    let st = shared.scope[engine::SC_IR].get() as u32;
    if ci == CAB_USER || ci == CAB_PACK {
        let t = match st {
            1 => "IR LOADED",
            2 => "IR COULD NOT LOAD",
            _ => "LOAD A WAV BELOW",
        };
        c.text(
            Face::Sans,
            9.0,
            rect.x + 236.0,
            rect.bottom() - 18.0,
            Align::Left,
            ink,
            0.9,
            t,
        );
    } else if ci < BUILTIN_CABS {
        c.text(
            Face::Sans,
            8.5,
            rect.x + 236.0,
            rect.bottom() - 18.0,
            Align::Left,
            ink,
            0.7,
            "drag the mics over the cone",
        );
    }
}

fn cab_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let (cx, cy, r) = cone(rect);
    match ev {
        MouseEvent::Down { button, .. } => {
            let (la, nr, ra) = cab_arrows(rect);
            if la.contains(x, y) || (button == 3 && nr.contains(x, y)) {
                step_choice(shared, CAB, -1, CABS.len());
                return true;
            }
            if ra.contains(x, y) || nr.contains(x, y) {
                step_choice(shared, CAB, 1, CABS.len());
                return true;
            }
            for (i, (p, _)) in BARS.iter().enumerate() {
                let b = bar_rect(rect, i).grow(4.0);
                if b.contains(x, y) {
                    shared.edit(*p, shared.get(*p), Gesture::Begin);
                    set_drag(Some(Drag::Bar(*p, b.x + 4.0, b.w - 8.0)));
                    return cab_mouse(MouseEvent::Drag, x, y, rect, shared);
                }
            }
            for which in [0usize, 1] {
                let pp = if which == 0 { MIC_A_POS } else { MIC_B_POS };
                let (mx, my) = mic_xy(rect, which, shared.get(pp) / 100.0);
                if (x - mx).powi(2) + (y - my).powi(2) < 13.0f32.powi(2) {
                    shared.edit(pp, shared.get(pp), Gesture::Begin);
                    set_drag(Some(Drag::Mic(which)));
                    return true;
                }
            }
            false
        }
        MouseEvent::Drag => match drag() {
            Some(Drag::Mic(which)) => {
                let pp = if which == 0 { MIC_A_POS } else { MIC_B_POS };
                let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / r;
                shared.edit(pp, (d * 100.0).clamp(0.0, 100.0), Gesture::Drag);
                true
            }
            Some(Drag::Bar(p, bx, bw)) => {
                let n = ((x - bx) / bw).clamp(0.0, 1.0);
                shared.edit(p, PARAMS[p].from_normalized(n), Gesture::Drag);
                true
            }
            _ => false,
        },
        MouseEvent::Up => match drag() {
            Some(Drag::Mic(which)) => {
                let pp = if which == 0 { MIC_A_POS } else { MIC_B_POS };
                shared.edit(pp, shared.get(pp), Gesture::End);
                set_drag(None);
                true
            }
            Some(Drag::Bar(p, ..)) => {
                shared.edit(p, shared.get(p), Gesture::End);
                set_drag(None);
                true
            }
            _ => false,
        },
        MouseEvent::Wheel { dy, .. } => {
            // Over a mic: its distance.
            for which in [0usize, 1] {
                let (pp, pd) = if which == 0 {
                    (MIC_A_POS, MIC_A_DIST)
                } else {
                    (MIC_B_POS, MIC_B_DIST)
                };
                let (mx, my) = mic_xy(rect, which, shared.get(pp) / 100.0);
                if (x - mx).powi(2) + (y - my).powi(2) < 13.0f32.powi(2) {
                    let n = (norm(shared, pd) + dy.signum() * 0.04).clamp(0.0, 1.0);
                    set(shared, pd, PARAMS[pd].from_normalized(n));
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

// ---- Packs (POST) -----------------------------------------------------------------------

fn draw_packs(c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) {
    static CACHE: Mutex<Option<(std::time::Instant, Vec<crate::packs::Pack>)>> = Mutex::new(None);
    let packs = {
        let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_none_or(|(t, _)| t.elapsed().as_secs() >= 5) {
            *g = Some((std::time::Instant::now(), crate::packs::list()));
        }
        g.as_ref().map(|x| x.1.clone()).unwrap_or_default()
    };
    c.rrect(rect, 8.0, pal.inset, 1.0);
    label(
        c,
        rect.x + 14.0,
        rect.y + 10.0,
        Align::Left,
        pal,
        "PRESET PACKS",
        9.0,
    );
    if packs.is_empty() {
        c.text(
            Face::Sans,
            10.5,
            rect.x + 14.0,
            rect.y + 36.0,
            Align::Left,
            pal.label,
            1.0,
            "None yet: packs go in ~/.local/share/nirux-audio/packs",
        );
        return;
    }
    for (i, p) in packs.iter().take(7).enumerate() {
        let y = rect.y + 32.0 + i as f32 * 22.0;
        let ok = p.problem.is_none();
        c.circle(
            rect.x + 20.0,
            y + 8.0,
            4.0,
            if ok { pal.led } else { pal.warn },
            1.0,
        );
        c.text(
            Face::Sans,
            11.0,
            rect.x + 32.0,
            y + 1.0,
            Align::Left,
            pal.text,
            1.0,
            &format!("{}  {}", p.name, p.version),
        );
        let note = p.problem.clone().unwrap_or_else(|| "ready".into());
        c.text(
            Face::Sans,
            9.5,
            rect.right() - 14.0,
            y + 2.0,
            Align::Right,
            if ok { pal.label } else { pal.warn },
            1.0,
            &note,
        );
    }
}

// ---- Selectors -------------------------------------------------------------------------

fn choice_name(p: usize, v: f32) -> &'static str {
    match PARAMS[p].kind {
        niruaudio::param::Kind::Choice(o) => o[(v.max(0.0) as usize).min(o.len() - 1)],
        _ => "",
    }
}

fn draw_sel(p: usize, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 6.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect, 6.0, pal.edge, 1.0, 1.0);
    c.text(
        Face::Sans,
        8.0,
        rect.x + 10.0,
        rect.y + 4.0,
        Align::Left,
        pal.label,
        1.0,
        &PARAMS[p].name.to_uppercase(),
    );
    c.text(
        Face::Sans,
        12.0,
        rect.cx(),
        rect.y + 15.0,
        Align::Center,
        pal.lcd_on,
        1.0,
        choice_name(p, shared.get(p)),
    );
    c.text(
        Face::Sans,
        13.0,
        rect.x + 12.0,
        rect.y + 14.0,
        Align::Center,
        pal.lcd_dim,
        1.0,
        "<",
    );
    c.text(
        Face::Sans,
        13.0,
        rect.right() - 12.0,
        rect.y + 14.0,
        Align::Center,
        pal.lcd_dim,
        1.0,
        ">",
    );
}

fn sel_mouse(p: usize, ev: MouseEvent, x: f32, rect: R, shared: &Shared) -> bool {
    let n = PARAMS[p].steps() as usize + 1;
    match ev {
        MouseEvent::Down { button, .. } => {
            let back = button == 3 || x < rect.x + rect.w * 0.3;
            step_choice(shared, p, if back { -1 } else { 1 }, n);
            true
        }
        MouseEvent::Wheel { dy, .. } => {
            step_choice(shared, p, if dy > 0.0 { -1 } else { 1 }, n);
            true
        }
        _ => false,
    }
}

// ---- Dispatch ----------------------------------------------------------------------------

pub fn background(_id: u32, _c: &mut Canvas, _rect: R, _pal: &Palette) {}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        D_PRESETS => draw_presets(c, rect, shared, pal),
        D_CHAIN => draw_chain(c, rect, shared, pal),
        D_TUNER => draw_tuner(c, rect, shared, pal),
        D_PEDALS => draw_pedals(c, rect, shared, pal),
        D_AMP => draw_amp(c, rect, shared, pal),
        D_CAB => draw_cab(c, rect, shared, pal),
        D_PACKS => draw_packs(c, rect, shared, pal),
        id if id >= SEL0 && ((id - SEL0) as usize) < COUNT => {
            draw_sel((id - SEL0) as usize, c, rect, shared, pal)
        }
        _ => {}
    }
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    hash_f(&mut h, shared.scope[SC_GEN].get());
    format!("{:?}", drag()).hash(&mut h);
    match id {
        D_TUNER => {
            hash_f(&mut h, shared.scope[engine::SC_TUNE_W].get());
        }
        D_PRESETS => {
            shared.preset_name().hash(&mut h);
            hash_f(&mut h, *SCROLL.lock().unwrap_or_else(|e| e.into_inner()));
            user_presets().len().hash(&mut h);
        }
        D_PACKS => {
            (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() / 5)
                .unwrap_or(0))
            .hash(&mut h);
        }
        _ => {}
    }
    for x in shared.snapshot() {
        hash_f(&mut h, x);
    }
    shared.strings().hash(&mut h);
    h.finish()
}

/// The mouse in display `id`. The editor passes `x`, `y` relative to the
/// display's `rect` (`Plugin::display_mouse`); the handlers below lay their
/// controls out in absolute editor coordinates (as they are drawn), so the
/// point is moved back into that space first.
pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let (x, y) = (rect.x + x, rect.y + y);
    match id {
        D_PRESETS => presets_mouse(ev, x, y, rect, shared),
        D_CHAIN => chain_mouse(ev, x, y, rect, shared),
        D_PEDALS => pedals_mouse(ev, x, y, rect, shared),
        D_AMP => amp_mouse(ev, x, y, rect, shared),
        D_CAB => cab_mouse(ev, x, y, rect, shared),
        id if id >= SEL0 && ((id - SEL0) as usize) < COUNT => {
            sel_mouse((id - SEL0) as usize, ev, x, rect, shared)
        }
        _ => false,
    }
}

/// Hover help for display `id`; `x`, `y` are relative to `rect`, as in
/// `mouse`.
pub fn help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let (x, y) = (rect.x + x, rect.y + y);
    match id {
        D_PEDALS => {
            for s in 0..SLOTS {
                let r = pedal_rect(rect, s);
                if r.contains(x, y) {
                    let k = kind_info(kind_of(shared, s));
                    return Some(if k.kind == Kind::Empty {
                        "Click to choose a pedal; right click goes back".into()
                    } else {
                        format!(
                            "{}: {}. Click the name to change, drag to move, stomp to bypass",
                            k.name, k.help
                        )
                    });
                }
            }
            None
        }
        D_AMP => {
            Some("Click the name to change amp; channels, tubes and bright on the right".into())
        }
        D_CAB => Some("Drag a mic over the cone; the wheel over a mic sets its distance".into()),
        D_PRESETS => Some("Click a preset to load it; the wheel scrolls".into()),
        D_CHAIN => Some("Click a block to open its page".into()),
        D_TUNER => Some("Play an open string; Tuner mute silences the output".into()),
        D_PACKS => Some("Preset packs and whether this NIRURIG can use them".into()),
        id if id >= SEL0 && ((id - SEL0) as usize) < COUNT => Some(format!(
            "{}: click or scroll to change",
            PARAMS[(id - SEL0) as usize].help
        )),
        _ => None,
    }
}

// ---- Click tests ----------------------------------------------------------------------

/// Clicks through the real editor (`Editor::mouse_down` and friends, so the
/// same device-to-logical and display-relative path as a host window) on
/// the centre of every control NIRURIG draws, at scale 1.0 and 1.5.
#[cfg(test)]
mod click_tests {
    use super::*;
    use niruaudio::gui::Editor;
    use niruaudio::plugin::{editor_spec as full_spec, new_shared, Plugin};
    use std::sync::Arc;

    /// The displays keep drags and the preset scroll in statics.
    static SERIAL: Mutex<()> = Mutex::new(());

    const SCALES: [f32; 2] = [1.0, 1.5];

    struct Ui {
        e: Editor,
        shared: Arc<Shared>,
    }

    impl Ui {
        fn new(scale: f32) -> Ui {
            let shared = new_shared::<crate::NiruRig>();
            let mut e = Editor::new(
                full_spec::<crate::NiruRig>(),
                <crate::NiruRig as Plugin>::info(),
                &PARAMS,
                crate::FACTORY,
                shared.clone(),
                scale,
            );
            e.preview_theme("auto", scale);
            assert_eq!(e.scale(), scale);
            *SCROLL.lock().unwrap_or_else(|e| e.into_inner()) = 0.0;
            set_drag(None);
            Ui { e, shared }
        }

        /// A logical point in device pixels.
        fn dev(&self, x: f32, y: f32) -> (f32, f32) {
            let s = self.e.scale();
            let (ox, oy) = self.e.logical_point(0.0, 0.0);
            ((x - ox) * s, (y - oy) * s)
        }

        fn down(&mut self, button: u8, x: f32, y: f32) {
            let (dx, dy) = self.dev(x, y);
            self.e.mouse_move(dx, dy);
            self.e.mouse_down(button, dx, dy, false);
        }

        fn up(&mut self, button: u8) {
            self.e.mouse_up(button);
        }

        fn click(&mut self, button: u8, x: f32, y: f32) {
            self.down(button, x, y);
            self.up(button);
            self.forget_click();
        }

        /// Click the tab of the page shown (nothing changes) so the next
        /// click is not taken for a double click.
        fn forget_click(&mut self) {
            let p = self.shared.scope[SC_PAGE].get().max(0.0) as usize;
            self.tab(p);
        }

        fn tab(&mut self, k: usize) {
            let w = TABS.w / PAGES.len() as f32;
            let (dx, dy) = self.dev(TABS.x + (k as f32 + 0.5) * w, TABS.cy());
            self.e.mouse_down(1, dx, dy, false);
            self.e.mouse_up(1);
        }

        fn page(&mut self, k: u8) {
            self.tab(k as usize);
            assert_eq!(self.shared.scope[SC_PAGE].get(), k as f32);
        }

        fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
            self.down(1, from.0, from.1);
            let (dx, dy) = self.dev(to.0, to.1);
            self.e.mouse_move(dx, dy);
            self.up(1);
            self.forget_click();
        }

        fn wheel_at(&mut self, x: f32, y: f32, dy: f32) {
            let (px, py) = self.dev(x, y);
            self.e.mouse_move(px, py);
            self.e.wheel(dy, false);
        }

        /// The rect the editor lays display `id` out in.
        fn rect(&self, id: u32) -> R {
            self.e
                .spec()
                .widgets
                .iter()
                .find_map(|w| match w {
                    Widget::Display { rect, id: i } if *i == id => Some(*rect),
                    _ => None,
                })
                .expect("display")
        }

        fn get(&self, p: usize) -> f32 {
            self.shared.get(p)
        }

        fn put(&self, p: usize, v: f32) {
            self.shared.set(p, v);
        }
    }

    fn guard() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The owner's bug: at any scale, clicking a preset loads that preset
    /// (it used to load the one about four rows up, and the top row did
    /// nothing).
    #[test]
    fn every_preset_row_loads_its_preset() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_SIMPLE);
            let rect = u.rect(D_PRESETS);
            let list = rows();
            let mut clicked = 0;
            for (r, row) in row_rects(rect, list.len(), 0.0).iter().zip(&list) {
                if r.x < rect.x || r.right() > rect.right() + 1.0 {
                    continue;
                }
                let Row::Item(p) = row else { continue };
                u.shared.apply(&p.values, "elsewhere", false);
                u.click(1, r.cx(), r.cy());
                assert_eq!(u.shared.preset_name(), p.name, "scale {s}");
                clicked += 1;
            }
            assert!(clicked >= 20, "{clicked} rows");
            // The ones from the owner's report, and the top row.
            let first = list
                .iter()
                .find_map(|row| match row {
                    Row::Item(p) => Some(p.name.clone()),
                    _ => None,
                })
                .unwrap();
            for name in [
                first.as_str(),
                "Radio Voice",
                "Industrial Vox",
                "Bass Grind",
            ] {
                let Some((r, _)) = row_rects(rect, list.len(), 0.0)
                    .into_iter()
                    .zip(&list)
                    .find(|(_, row)| matches!(row, Row::Item(p) if p.name == name))
                else {
                    panic!("{name} is not in the list");
                };
                if r.right() > rect.right() + 1.0 {
                    continue; // pushed off by user presets
                }
                u.shared.apply(
                    &PARAMS.iter().map(|p| p.default).collect::<Vec<_>>(),
                    "elsewhere",
                    false,
                );
                u.click(1, r.cx(), r.cy());
                assert_eq!(u.shared.preset_name(), name, "scale {s}");
            }
        }
    }

    #[test]
    fn every_chain_block_opens_its_page() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            let rect = u.rect(D_CHAIN);
            for (r, name, p) in chain_blocks(rect) {
                u.page(PAGE_SIMPLE);
                u.down(1, r.cx(), r.cy());
                u.up(1);
                assert_eq!(u.shared.scope[SC_PAGE].get(), p as f32, "{name} at {s}");
                u.e.tick();
            }
        }
    }

    #[test]
    fn every_pedal_control_answers_where_it_is_drawn() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_RIG);
            let rect = u.rect(D_PEDALS);
            for slot in 0..SLOTS {
                let b = slot_base(slot);
                let n = slot_kinds(slot).len();
                let r = pedal_rect(rect, slot);
                // An empty slot: a click anywhere chooses the first pedal.
                u.put(b + S_TYPE, 0.0);
                u.put(b + S_ON, 0.0);
                assert_eq!(kind_of(&u.shared, slot), Kind::Empty);
                u.click(1, r.cx(), r.cy());
                assert_eq!(u.get(b + S_TYPE), 1.0, "slot {slot} at {s}");
                assert_eq!(u.get(b + S_ON), 1.0);
                // The name steps the kind, right click goes back.
                let nr = pedal_name_rect(r);
                u.click(1, nr.cx(), nr.cy());
                assert_eq!(u.get(b + S_TYPE), 2.0 % n as f32);
                u.click(3, nr.cx(), nr.cy());
                assert_eq!(u.get(b + S_TYPE), 1.0);
                // The footswitch.
                let (sx, sy) = pedal_switch(r);
                u.click(1, sx, sy);
                assert_eq!(u.get(b + S_ON), 0.0, "slot {slot} switch at {s}");
                u.click(1, sx, sy);
                assert_eq!(u.get(b + S_ON), 1.0);
                // Each knob drags up.
                for k in 0..4 {
                    let p = b + S_A + k;
                    u.put(p, PARAMS[p].from_normalized(0.5));
                    let (kx, ky) = pedal_knob_pos(r, k);
                    u.drag((kx, ky), (kx, ky - 40.0));
                    assert!(
                        norm(&u.shared, p) > 0.6,
                        "slot {slot} knob {k} at {s}: {}",
                        norm(&u.shared, p)
                    );
                    u.wheel_at(kx, ky, -1.0);
                    assert!(norm(&u.shared, p) < 0.7, "slot {slot} knob {k} wheel");
                }
            }
            // Drag pedal 1 onto pedal 2: they swap.
            let (b0, b1) = (slot_base(0), slot_base(1));
            u.put(b0 + S_TYPE, 1.0);
            u.put(b1 + S_TYPE, 3.0);
            let (r0, r1) = (pedal_rect(rect, 0), pedal_rect(rect, 1));
            u.drag((r0.cx(), r0.y + 103.0), (r1.cx(), r1.y + 103.0));
            assert_eq!((u.get(b0 + S_TYPE), u.get(b1 + S_TYPE)), (3.0, 1.0), "{s}");
            // Help names the pedal under the mouse, given as the editor
            // gives it (relative to the display).
            for slot in 0..SLOTS {
                let r = pedal_rect(rect, slot);
                let t = help(D_PEDALS, r.cx() - rect.x, r.cy() - rect.y, rect, &u.shared).unwrap();
                let k = kind_info(kind_of(&u.shared, slot));
                assert!(t.starts_with(k.name), "slot {slot}: {t}");
            }
        }
    }

    #[test]
    fn every_amp_control_answers_where_it_is_drawn() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_RIG);
            let rect = u.rect(D_AMP);
            let (la, name, ra) = amp_arrows(rect);
            u.put(AMP, 1.0);
            u.click(1, la.cx(), la.cy());
            assert_eq!(u.get(AMP), 0.0, "left arrow at {s}");
            u.click(1, ra.cx(), ra.cy());
            assert_eq!(u.get(AMP), 1.0, "right arrow");
            u.click(1, name.cx(), name.cy());
            assert_eq!(u.get(AMP), 2.0, "name");
            u.click(3, name.cx(), name.cy());
            assert_eq!(u.get(AMP), 1.0, "name, right click");
            for a in 0..BUILTIN_AMPS {
                u.put(AMP, a as f32);
                let n = builtin_amps()[a].channels.len().min(4);
                for i in (0..n).rev() {
                    let c = chan_rect(rect, i);
                    u.click(1, c.cx(), c.cy());
                    assert_eq!(u.get(CHANNEL), i as f32, "amp {a} channel {i} at {s}");
                }
            }
            u.put(AMP, 0.0);
            let t = tubes_rect(rect);
            let before = u.get(TUBES);
            u.click(1, t.cx(), t.cy());
            assert_eq!(u.get(TUBES), (before + 1.0) % TUBE_NAMES.len() as f32);
            let br = bright_rect(rect);
            let before = u.get(BRIGHT) > 0.5;
            u.click(1, br.cx(), br.cy());
            assert_eq!(u.get(BRIGHT) > 0.5, !before, "bright at {s}");
            for (k, (p, label)) in AMP_KNOBS.iter().enumerate() {
                u.put(*p, PARAMS[*p].from_normalized(0.5));
                let (kx, ky) = amp_knob_pos(rect, k);
                u.drag((kx, ky), (kx, ky - 40.0));
                assert!(norm(&u.shared, *p) > 0.6, "{label} at {s}");
            }
        }
    }

    #[test]
    fn every_cab_control_answers_where_it_is_drawn() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_RIG);
            let rect = u.rect(D_CAB);
            let (la, name, ra) = cab_arrows(rect);
            u.put(CAB, 1.0);
            u.click(1, la.cx(), la.cy());
            assert_eq!(u.get(CAB), 0.0, "left arrow at {s}");
            u.click(1, ra.cx(), ra.cy());
            assert_eq!(u.get(CAB), 1.0, "right arrow");
            u.click(1, name.cx(), name.cy());
            assert_eq!(u.get(CAB), 2.0, "name");
            for (i, (p, label)) in BARS.iter().enumerate() {
                u.put(*p, PARAMS[*p].from_normalized(0.0));
                let b = bar_rect(rect, i);
                u.click(1, b.cx(), b.cy());
                let n = norm(&u.shared, *p);
                assert!((n - 0.5).abs() < 0.06, "{label} at {s}: {n}");
            }
            let (cx, cy, r) = cone(rect);
            for (which, pp, pd) in [(0, MIC_A_POS, MIC_A_DIST), (1, MIC_B_POS, MIC_B_DIST)] {
                u.put(pp, 20.0);
                let (mx, my) = mic_xy(rect, which, 0.2);
                u.drag((mx, my), (cx + r * 0.7, cy));
                let got = u.get(pp);
                assert!((got - 70.0).abs() < 3.0, "mic {which} at {s}: {got}");
                let (mx, my) = mic_xy(rect, which, got / 100.0);
                let before = norm(&u.shared, pd);
                u.wheel_at(mx, my, if before > 0.5 { -1.0 } else { 1.0 });
                assert!(
                    (norm(&u.shared, pd) - before).abs() > 0.01,
                    "mic {which} wheel"
                );
            }
        }
    }

    #[test]
    fn every_selector_answers_where_it_is_drawn() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            let sels: Vec<(usize, R, u8)> =
                u.e.spec()
                    .widgets
                    .iter()
                    .zip(&u.e.spec().widget_page)
                    .filter_map(|(w, &pg)| match w {
                        Widget::Display { rect, id } if *id >= SEL0 => {
                            Some(((*id - SEL0) as usize, *rect, pg))
                        }
                        _ => None,
                    })
                    .collect();
            assert!(sels.len() >= 9);
            for (p, r, pg) in sels {
                u.page(pg);
                let n = PARAMS[p].steps() as usize + 1;
                u.put(p, 0.0);
                u.click(1, r.x + r.w * 0.85, r.cy());
                assert_eq!(u.get(p), 1.0 % n as f32, "{} right at {s}", PARAMS[p].name);
                u.click(1, r.x + r.w * 0.1, r.cy());
                assert_eq!(u.get(p), 0.0, "{} left at {s}", PARAMS[p].name);
            }
        }
    }
}

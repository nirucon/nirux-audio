//! The editor layout (logical pixels, 980 x 620): the macros at the top,
//! three pages (KIT, PAD, FX; the app adds SETUP) and the keyboard strip
//! at the bottom. The PAD tab has one page per pad (pages 1 and 4..10),
//! so each pad's knobs are the knobs of its own parameters.
use crate::params::*;
use crate::ui;
use crate::STANDALONE;
use niruaudio::gui::canvas::R;
use niruaudio::gui::editor::{ALL_PAGES, MODAL_PAGE};
use niruaudio::gui::{EditorSpec, Widget};
use std::sync::atomic::Ordering;

pub const WIDTH_PX: f32 = 980.0;
pub const HEIGHT_PX: f32 = 620.0;
pub const TABS: R = R::new(20.0, 58.0, 380.0, 24.0);
pub const BODY: R = R::new(0.0, 186.0, 980.0, 376.0);
pub const KEYS_R: R = R::new(20.0, 568.0, 940.0, 44.0);
pub const PICKER_R: R = R::new(20.0, 58.0, 940.0, 554.0);

pub const PAGES_PLUGIN: &[&str] = &["KIT", "PAD", "FX"];
pub const PAGES_APP: &[&str] = &["KIT", "PAD", "FX", "SETUP"];
pub const PAGE_KIT: u8 = 0;
pub const PAGE_FX: u8 = 2;
pub const PAGE_SETUP: u8 = 3;
/// All pages: KIT, PAD 1, FX, SETUP, PAD 2..8.
pub const PAGE_COUNT: usize = 11;

/// The page of pad `p`'s PAD page.
pub const fn pad_page(p: usize) -> u8 {
    if p == 0 {
        1
    } else {
        3 + p as u8
    }
}

/// The pad a page shows (None: not a PAD page).
pub fn page_pad(page: usize) -> Option<usize> {
    match page {
        1 => Some(0),
        4..=10 => Some(page - 3),
        _ => None,
    }
}

fn page_tab(page: usize) -> usize {
    if page >= 4 {
        1
    } else {
        page
    }
}

fn tab_page(tab: usize, shared: &niruaudio::shared::Shared) -> usize {
    if tab == 1 {
        let p = crate::engine::sget(shared, crate::engine::scope::SELECTED) as usize;
        pad_page(p.min(PADS - 1)) as usize
    } else {
        tab
    }
}

/// A KIT page pad cell.
pub fn cell(p: usize) -> R {
    let (col, row) = (p % 4, p / 4);
    R::new(
        20.0 + col as f32 * 237.0,
        192.0 + row as f32 * 172.0,
        229.0,
        164.0,
    )
}

/// The top of a pad cell (drawn: name, key, light, waveform).
pub fn cell_face(p: usize) -> R {
    let c = cell(p);
    R::new(c.x, c.y, c.w, 94.0)
}

pub const KIT_BAR: R = R::new(20.0, 534.0, 940.0, 26.0);
pub const PAD_HEAD: R = R::new(20.0, 192.0, 940.0, 128.0);

type Add<'a> = &'a mut dyn FnMut(Widget, u8);

fn knob(add: Add, param: usize, x: f32, y: f32, size: f32, label: &'static str, page: u8) {
    add(
        Widget::Knob {
            param,
            x,
            y,
            size,
            label,
        },
        page,
    );
}

/// Knobs spread evenly over `w` from `x`.
fn row(add: Add, x: f32, w: f32, y: f32, size: f32, items: &[(usize, &'static str)], page: u8) {
    let pitch = w / items.len() as f32;
    for (i, (p, l)) in items.iter().enumerate() {
        knob(add, *p, x + pitch * (i as f32 + 0.5), y, size, l, page);
    }
}

fn group(add: Add, rect: R, label: &'static str, page: u8) {
    add(Widget::Group { rect, label }, page);
}

fn toggle(add: Add, param: usize, rect: R, label: &'static str, page: u8) {
    add(Widget::Toggle { param, rect, label }, page);
}

fn top(add: Add) {
    group(add, R::new(20.0, 88.0, 560.0, 92.0), "MACROS", ALL_PAGES);
    row(
        add,
        64.0,
        516.0,
        136.0,
        42.0,
        &[
            (MACRO_DISTANCE, "Distance"),
            (MACRO_SIZE, "Size"),
            (MACRO_DARKNESS, "Darkness"),
            (MACRO_DECAY, "Decay"),
        ],
        ALL_PAGES,
    );
    group(add, R::new(588.0, 88.0, 372.0, 92.0), "PLAY", ALL_PAGES);
    row(
        add,
        588.0,
        372.0,
        138.0,
        32.0,
        &[
            (REPEAT, "Repeat"),
            (TEMPO, "Tempo"),
            (BEND, "Bend"),
            (GHOST_CH, "Ghosts"),
            (MASTER, "Master"),
        ],
        ALL_PAGES,
    );
    add(
        Widget::Switch {
            param: NOTE_MAP,
            rect: R::new(588.0, 58.0, 300.0, 24.0),
            label: "",
        },
        ALL_PAGES,
    );
    toggle(
        add,
        PRESSURE,
        R::new(894.0, 58.0, 66.0, 24.0),
        "Press",
        ALL_PAGES,
    );
    add(
        Widget::Display {
            rect: KEYS_R,
            id: ui::KEYS,
        },
        ALL_PAGES,
    );
}

fn kit_page(add: Add) {
    for p in 0..PADS {
        let c = cell(p);
        add(
            Widget::Display {
                rect: cell_face(p),
                id: ui::CELL + p as u32,
            },
            PAGE_KIT,
        );
        row(
            add,
            c.x,
            c.w,
            c.y + 128.0,
            24.0,
            &[
                (pp(p, P_LEVEL), "Level"),
                (pp(p, P_REVERB), "Reverb"),
                (pp(p, P_DELAY), "Delay"),
            ],
            PAGE_KIT,
        );
    }
    add(
        Widget::Display {
            rect: KIT_BAR,
            id: ui::KIT_BAR,
        },
        PAGE_KIT,
    );
}

fn pad_page_widgets(add: Add, p: usize) {
    let page = pad_page(p);
    add(
        Widget::Display {
            rect: PAD_HEAD,
            id: ui::PAD_HEAD,
        },
        page,
    );
    let y = 328.0;
    group(add, R::new(20.0, y, 300.0, 112.0), "SOUND", page);
    row(
        add,
        20.0,
        236.0,
        y + 52.0,
        32.0,
        &[
            (pp(p, P_PITCH), "Pitch"),
            (pp(p, P_DECAY), "Decay"),
            (pp(p, P_TONE), "Tone"),
        ],
        page,
    );
    toggle(
        add,
        pp(p, P_REVERSE),
        R::new(254.0, y + 40.0, 58.0, 24.0),
        "Rev",
        page,
    );
    group(add, R::new(328.0, y, 300.0, 112.0), "SPACE", page);
    row(
        add,
        328.0,
        300.0,
        y + 52.0,
        32.0,
        &[
            (pp(p, P_DISTANCE), "Distance"),
            (pp(p, P_ENSEMBLE), "Players"),
            (pp(p, P_SWELL), "Swell"),
            (pp(p, P_PAN), "Pan"),
        ],
        page,
    );
    group(add, R::new(636.0, y, 324.0, 112.0), "CHARACTER", page);
    row(
        add,
        636.0,
        324.0,
        y + 52.0,
        30.0,
        &[
            (pp(p, P_DRIVE), "Drive"),
            (pp(p, P_SWEEP), "Sweep"),
            (pp(p, P_CHOKE), "Choke"),
            (pp(p, P_VELSENS), "Velocity"),
            (pp(p, P_VARY), "Vary"),
        ],
        page,
    );
    let y = 448.0;
    group(add, R::new(20.0, y, 608.0, 108.0), "MIX", page);
    row(
        add,
        20.0,
        608.0,
        y + 50.0,
        30.0,
        &[
            (pp(p, P_LEVEL), "Level"),
            (pp(p, P_REVERB), "Reverb"),
            (pp(p, P_DELAY), "Delay"),
            (pp(p, P_LAYERS), "Layers"),
        ],
        page,
    );
    group(add, R::new(636.0, y, 324.0, 108.0), "OUTPUT", page);
    add(
        Widget::Switch {
            param: pp(p, P_OUTPUT),
            rect: R::new(652.0, y + 40.0, 292.0, 24.0),
            label: "",
        },
        page,
    );
}

fn fx_page(add: Add) {
    let page = PAGE_FX;
    type Module = (&'static str, usize, [(usize, &'static str); 3]);
    let mods: [Module; 6] = [
        (
            "DRIVE",
            DRV_ON,
            [
                (DRV_TYPE, "Type"),
                (DRV_AMOUNT, "Amount"),
                (DRV_TONE, "Tone"),
            ],
        ),
        (
            "SWEEP",
            SWP_ON,
            [
                (SWP_RATE, "Rate"),
                (SWP_DEPTH, "Depth"),
                (SWP_CUTOFF, "Cutoff"),
            ],
        ),
        (
            "TAPE DELAY",
            DLY_ON,
            [
                (DLY_TIME, "Time"),
                (DLY_FEEDBACK, "Feedback"),
                (DLY_WEAR, "Wear"),
            ],
        ),
        (
            "ABYSS REVERB",
            REV_ON,
            [(REV_SIZE, "Size"), (REV_DARK, "Darkness"), (usize::MAX, "")],
        ),
        (
            "DEGRADE",
            DEG_ON,
            [(DEG_BITS, "Bits"), (DEG_RATE, "Rate"), (DEG_NOISE, "Noise")],
        ),
        (
            "GLUE",
            GLUE_ON,
            [
                (GLUE_COMP, "Comp"),
                (GLUE_WIDTH, "Width"),
                (GLUE_LIMIT, "Limit"),
            ],
        ),
    ];
    for (k, (name, on, knobs)) in mods.iter().enumerate() {
        let (col, rowi) = (k % 3, k / 3);
        let r = R::new(
            20.0 + col as f32 * 316.0,
            192.0 + rowi as f32 * 186.0,
            308.0,
            178.0,
        );
        group(add, r, name, page);
        toggle(
            add,
            *on,
            R::new(r.right() - 66.0, r.y + 4.0, 56.0, 22.0),
            "On",
            page,
        );
        let items: Vec<(usize, &'static str)> = knobs
            .iter()
            .copied()
            .filter(|(p, _)| *p != usize::MAX)
            .collect();
        let w = if items.len() == 3 {
            r.w
        } else {
            r.w * 2.0 / 3.0
        };
        row(add, r.x, w, r.y + 92.0, 40.0, &items, page);
        if *on == REV_ON {
            toggle(
                add,
                REV_FREEZE,
                R::new(r.x + r.w * 2.0 / 3.0 + 12.0, r.y + 80.0, 76.0, 26.0),
                "Freeze",
                page,
            );
        }
    }
}

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let app = STANDALONE.load(Ordering::Acquire);
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    {
        let mut add = |wd: Widget, page: u8| {
            w.push(wd);
            pages.push(page);
        };
        top(&mut add);
        kit_page(&mut add);
        for p in 0..PADS {
            pad_page_widgets(&mut add, p);
        }
        fx_page(&mut add);
        if app {
            add(
                Widget::Display {
                    rect: BODY,
                    id: ui::SETUP,
                },
                PAGE_SETUP,
            );
        }
        add(
            Widget::Display {
                rect: PICKER_R,
                id: ui::PICKER,
            },
            MODAL_PAGE,
        );
    }
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "AMBIENT PERCUSSION",
        widgets: w,
        pages: if app { PAGES_APP } else { PAGES_PLUGIN },
        page_tabs: TABS,
        page_slot: crate::engine::scope::PAGE,
        widget_page: pages,
        page_count: PAGE_COUNT,
        page_tab: Some(page_tab),
        tab_page: Some(tab_page),
        accept_drops: true,
        modal: Some(ui::modal),
        key_up: Some(ui::key_up),
        title_modified: app,
        ..Default::default()
    }
}

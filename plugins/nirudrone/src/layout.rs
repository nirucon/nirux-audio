//! The editor layout (logical pixels, 900 x 600). One page in three
//! levels (MAIN): the life screen with the key, the five macros with a line
//! of text each, and the Arc. SOUND has the layers and the events, SHAPE
//! the rest; the app adds SETUP. The keyboard row at the bottom is on every
//! page (in the app with PLAY, RECORD and the MIDI input).
use crate::display;
use crate::params::*;
use crate::ui;
use crate::STANDALONE;
use niruaudio::gui::canvas::R;
use niruaudio::gui::editor::ALL_PAGES;
use niruaudio::gui::{EditorSpec, MeterSource, Widget};
use std::sync::atomic::Ordering;

pub const WIDTH_PX: f32 = 900.0;
pub const HEIGHT_PX: f32 = 600.0;
pub const TABS: R = R::new(16.0, 58.0, 300.0, 24.0);
/// The life screen.
pub const SCREEN: R = R::new(16.0, 90.0, 700.0, 136.0);
pub const KEY_R: R = R::new(540.0, 58.0, 344.0, 24.0);
pub const MACRO_TEXT_R: R = R::new(16.0, 346.0, 868.0, 24.0);
pub const TIMELINE_R: R = R::new(28.0, 434.0, 560.0, 58.0);
pub const KEYBOARD_R: R = R::new(16.0, 510.0, 560.0, 82.0);
pub const BAR_R: R = R::new(690.0, 510.0, 194.0, 82.0);
pub const BODY: R = R::new(16.0, 90.0, 868.0, 410.0);

pub const PAGES_PLUGIN: &[&str] = &["MAIN", "SOUND", "SHAPE"];
pub const PAGES_APP: &[&str] = &["MAIN", "SOUND", "SHAPE", "SETUP"];
pub const PAGE_MAIN: u8 = 0;
pub const PAGE_SOUND: u8 = 1;
pub const PAGE_SHAPE: u8 = 2;
pub const PAGE_SETUP: u8 = 3;

/// The five macros, left to right, with their line of text.
pub const MACROS: [(usize, &str, &str); 5] = [
    (DARKNESS, "Darkness", "Darker tone, more weight below"),
    (TEXTURE, "Texture", "Grit, grain and noise in the sound"),
    (MOTION, "Motion", "How much breathes, drifts and moves"),
    (
        DISTANCE,
        "Distance",
        "Near and dry, or far away in the space",
    ),
    (WEAR, "Decay", "Worn tape, gaps and slow ruin"),
];

/// Where macro `k` sits.
pub fn macro_x(k: usize) -> f32 {
    MACRO_TEXT_R.x + MACRO_TEXT_R.w / 5.0 * (k as f32 + 0.5)
}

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

fn group(add: Add, rect: R, label: &'static str, page: u8) {
    add(Widget::Group { rect, label }, page);
}

fn toggle(add: Add, param: usize, rect: R, label: &'static str, page: u8) {
    add(Widget::Toggle { param, rect, label }, page);
}

/// Knobs spread evenly over `w` from `x`.
fn row(add: Add, x: f32, w: f32, y: f32, size: f32, items: &[(usize, &'static str)], page: u8) {
    let pitch = w / items.len() as f32;
    for (i, (p, l)) in items.iter().enumerate() {
        knob(add, *p, x + pitch * (i as f32 + 0.5), y, size, l, page);
    }
}

fn top(add: Add) {
    add(
        Widget::Display {
            rect: KEY_R,
            id: ui::KEY_ROW,
        },
        ALL_PAGES,
    );
    add(
        Widget::Display {
            rect: KEYBOARD_R,
            id: ui::KEYBOARD,
        },
        ALL_PAGES,
    );
    toggle(
        add,
        HOLD,
        R::new(590.0, 516.0, 88.0, 30.0),
        "Hold",
        ALL_PAGES,
    );
    toggle(
        add,
        FREEZE,
        R::new(590.0, 556.0, 88.0, 30.0),
        "Freeze",
        ALL_PAGES,
    );
    add(
        Widget::Display {
            rect: BAR_R,
            id: ui::BAR,
        },
        ALL_PAGES,
    );
}

fn main_page(add: Add) {
    let p = PAGE_MAIN;
    add(
        Widget::Display {
            rect: SCREEN,
            id: display::MAIN,
        },
        p,
    );
    add(
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(724.0, 90.0, 160.0, 136.0),
            label: "Output",
        },
        p,
    );
    group(add, R::new(16.0, 234.0, 868.0, 140.0), "MACROS", p);
    for (k, (param, label, _)) in MACROS.iter().enumerate() {
        knob(add, *param, macro_x(k), 292.0, 56.0, label, p);
    }
    add(
        Widget::Display {
            rect: MACRO_TEXT_R,
            id: ui::MACRO_TEXT,
        },
        p,
    );
    group(add, R::new(16.0, 382.0, 868.0, 118.0), "ARC", p);
    add(
        Widget::Switch {
            param: ARC,
            rect: R::new(28.0, 404.0, 560.0, 24.0),
            label: "",
        },
        p,
    );
    add(
        Widget::Display {
            rect: TIMELINE_R,
            id: ui::TIMELINE,
        },
        p,
    );
    row(
        add,
        600.0,
        284.0,
        452.0,
        34.0,
        &[
            (ARC_DEPTH, "Depth"),
            (ARC_LEN, "Length"),
            (ARC_BARS, "In bars"),
            (SEED, "Seed"),
        ],
        p,
    );
}

/// The SOUND page: a cell per layer (on, level and its character) and the
/// events.
fn sound_page(add: Add) {
    let p = PAGE_SOUND;
    type Cell = (&'static str, usize, usize, Option<(usize, &'static str)>);
    let cells: [Cell; 9] = [
        ("OVERTONES", HARMONIC_ON, HARMONIC, Some((SPECTRUM, "Kind"))),
        ("SUB", SUB_ON, SUB, Some((SUB_OCT, "Octave"))),
        ("AIR", AIR_ON, AIR, Some((AIR_TUNE, "Tuned"))),
        ("METAL", METAL_ON, METAL, Some((METAL_KIND, "Kind"))),
        ("GRAIN", GRAIN_ON, GRAIN, None),
        ("CHOIR", CHOIR_ON, CHOIR, None),
        ("ABYSS", ABYSS_ON, ABYSS, None),
        ("STRINGS", STRINGS_ON, STRINGS, None),
        ("WEATHER", WEATHER_ON, WEATHER, None),
    ];
    let (cw, ch) = (284.0, 98.0);
    for (k, (name, on, lvl, ch2)) in cells.iter().enumerate() {
        let (col, rw) = (k % 3, k / 3);
        let r = R::new(
            16.0 + col as f32 * (cw + 8.0),
            90.0 + rw as f32 * (ch + 6.0),
            cw,
            ch,
        );
        group(add, r, name, p);
        toggle(
            add,
            *on,
            R::new(r.x + 14.0, r.y + 40.0, 64.0, 26.0),
            "On",
            p,
        );
        knob(add, *lvl, r.x + 132.0, r.y + 56.0, 36.0, "Level", p);
        if let Some((q, l)) = ch2 {
            knob(add, *q, r.x + 222.0, r.y + 56.0, 36.0, l, p);
        }
    }
    group(add, R::new(16.0, 404.0, 868.0, 96.0), "EVENTS", p);
    row(
        add,
        16.0,
        560.0,
        460.0,
        36.0,
        &[
            (EVENTS, "Events"),
            (EVENT_KIND, "Kind"),
            (EVENT_RATE, "Spacing"),
        ],
        p,
    );
    add(
        Widget::Display {
            rect: R::new(590.0, 424.0, 284.0, 68.0),
            id: ui::EVENTS_TEXT,
        },
        p,
    );
}

/// The SHAPE page: life, envelope, tone, space, key and output.
fn shape_page(add: Add) {
    let p = PAGE_SHAPE;
    group(add, R::new(16.0, 90.0, 520.0, 120.0), "LIFE", p);
    row(
        add,
        16.0,
        520.0,
        156.0,
        40.0,
        &[
            (EVOLUTION, "Evolution"),
            (DENSITY, "Density"),
            (WIDTH, "Width"),
            (SEED, "Seed"),
            (SYNC, "Tide"),
        ],
        p,
    );
    group(add, R::new(544.0, 90.0, 340.0, 120.0), "NOTES", p);
    row(
        add,
        544.0,
        340.0,
        156.0,
        40.0,
        &[(ATTACK, "Attack"), (RELEASE, "Release"), (OCTAVE, "Octave")],
        p,
    );
    group(add, R::new(16.0, 218.0, 420.0, 120.0), "TONE", p);
    row(
        add,
        16.0,
        420.0,
        284.0,
        40.0,
        &[
            (CUTOFF, "Brightness"),
            (RESONANCE, "Ring"),
            (DRIVE, "Drive"),
            (AGE, "Tape age"),
        ],
        p,
    );
    group(add, R::new(444.0, 218.0, 440.0, 120.0), "SPACE", p);
    row(
        add,
        444.0,
        440.0,
        284.0,
        40.0,
        &[
            (SPACE, "Space"),
            (SIZE, "Size"),
            (DECAY, "Decay"),
            (OUTPUT, "Output"),
        ],
        p,
    );
    group(
        add,
        R::new(16.0, 346.0, 420.0, 154.0),
        "KEY AND CONTROLLER",
        p,
    );
    row(
        add,
        16.0,
        420.0,
        420.0,
        40.0,
        &[
            (KEY, "Key"),
            (SCALE, "Scale"),
            (BEND_GLIDE, "Glide"),
            (PAD_CH, "Pads"),
        ],
        p,
    );
    add(
        Widget::Display {
            rect: R::new(444.0, 346.0, 440.0, 154.0),
            id: ui::SHAPE_TEXT,
        },
        p,
    );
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
        main_page(&mut add);
        sound_page(&mut add);
        shape_page(&mut add);
        if app {
            add(
                Widget::Display {
                    rect: BODY,
                    id: ui::SETUP,
                },
                PAGE_SETUP,
            );
        }
    }
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "GENERATIVE DRONES",
        widgets: w,
        pages: if app { PAGES_APP } else { PAGES_PLUGIN },
        page_tabs: TABS,
        page_slot: display::S_PAGE,
        widget_page: pages,
        key_up: Some(ui::key_up),
        title_modified: app,
        ..Default::default()
    }
}

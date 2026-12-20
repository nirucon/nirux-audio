//! The editor layout (logical pixels, 900 x 600). MAIN: the void screen,
//! the eight macros (K1 to K8) with a line each and MIDI learn, the pads.
//! VEIL and WRAITH: the two parts in detail, the ghost with the melody.
//! SPACE: the shadow, drive, the key, the echoes, the hall and the
//! master. The app adds SETUP. The keyboard row, Hold, Freeze and the bar
//! are on every page.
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
pub const TABS: R = R::new(16.0, 58.0, 380.0, 24.0);
/// The void screen.
pub const SCREEN: R = R::new(16.0, 90.0, 700.0, 150.0);
pub const KEY_R: R = R::new(540.0, 58.0, 344.0, 24.0);
pub const MACRO_TEXT_R: R = R::new(16.0, 350.0, 868.0, 16.0);
pub const LEARN_R: R = R::new(16.0, 368.0, 868.0, 22.0);
pub const PADS_R: R = R::new(16.0, 404.0, 868.0, 98.0);
pub const KEYBOARD_R: R = R::new(16.0, 510.0, 560.0, 82.0);
pub const BAR_R: R = R::new(690.0, 510.0, 194.0, 82.0);
pub const BODY: R = R::new(16.0, 90.0, 868.0, 410.0);

pub const PAGES_PLUGIN: &[&str] = &["MAIN", "VEIL", "WRAITH", "SPACE"];
pub const PAGES_APP: &[&str] = &["MAIN", "VEIL", "WRAITH", "SPACE", "SETUP"];
pub const PAGE_MAIN: u8 = 0;
pub const PAGE_VEIL: u8 = 1;
pub const PAGE_WRAITH: u8 = 2;
pub const PAGE_SPACE: u8 = 3;
pub const PAGE_SETUP: u8 = 4;

/// The eight macros, left to right (K1 to K8): parameter, label, line.
pub const MACROS: [(usize, &str, &str); 8] = [
    (VEIL_DEPTH, "Veil Depth", "Weight and length of the bed"),
    (SHADOW, "Shadow", "Darkness with holes for notes"),
    (ROT, "Rot", "Bits, gaps, a crumbling echo"),
    (SPACE, "Space", "From a coffin to the abyss"),
    (WRAITH_BODY, "Wraith Body", "Level and ring of the melody"),
    (GHOST, "Ghost", "Old phrases come back"),
    (DRIVE, "Drive", "Transformer or fuzz"),
    (DARKER, "Darker", "Everything darker"),
];

pub fn macro_x(k: usize) -> f32 {
    MACRO_TEXT_R.x + MACRO_TEXT_R.w / 8.0 * (k as f32 + 0.5)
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

fn switch(add: Add, param: usize, rect: R, page: u8) {
    add(
        Widget::Switch {
            param,
            rect,
            label: "",
        },
        page,
    );
}

fn display(add: Add, rect: R, id: u32, page: u8) {
    add(Widget::Display { rect, id }, page);
}

/// Knobs spread evenly over `w` from `x`.
fn row(add: Add, x: f32, w: f32, y: f32, size: f32, items: &[(usize, &'static str)], page: u8) {
    let pitch = w / items.len() as f32;
    for (i, (p, l)) in items.iter().enumerate() {
        knob(add, *p, x + pitch * (i as f32 + 0.5), y, size, l, page);
    }
}

fn every_page(add: Add) {
    display(add, KEY_R, ui::KEY_ROW, ALL_PAGES);
    display(add, KEYBOARD_R, ui::KEYBOARD, ALL_PAGES);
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
    display(add, BAR_R, ui::BAR, ALL_PAGES);
}

fn main_page(add: Add) {
    let p = PAGE_MAIN;
    display(add, SCREEN, display::MAIN, p);
    add(
        Widget::Vu {
            meter: MeterSource::Output,
            rect: R::new(724.0, 90.0, 160.0, 150.0),
            label: "Output",
        },
        p,
    );
    group(add, R::new(16.0, 244.0, 868.0, 150.0), "MACROS", p);
    for (k, (param, label, _)) in MACROS.iter().enumerate() {
        knob(add, *param, macro_x(k), 306.0, 48.0, label, p);
    }
    display(add, MACRO_TEXT_R, ui::MACRO_TEXT, p);
    display(add, LEARN_R, ui::LEARN, p);
    display(add, PADS_R, ui::PADS, p);
}

fn veil_page(add: Add) {
    let p = PAGE_VEIL;
    group(add, R::new(16.0, 90.0, 420.0, 150.0), "OBJECT", p);
    row(
        add,
        16.0,
        260.0,
        170.0,
        44.0,
        &[
            (VEIL_OBJECT, "Object"),
            (VEIL_MORPH_TO, "Morph to"),
            (VEIL_MORPH, "Morph"),
        ],
        p,
    );
    display(add, R::new(280.0, 104.0, 150.0, 130.0), ui::VEIL_TEXT, p);
    group(add, R::new(444.0, 90.0, 440.0, 150.0), "PLAYING", p);
    switch(add, VEIL_EXCITE, R::new(456.0, 112.0, 416.0, 24.0), p);
    row(
        add,
        444.0,
        440.0,
        190.0,
        40.0,
        &[
            (VEIL_PRESSURE, "Pressure"),
            (VEIL_DECAY, "Decay"),
            (VEIL_ATTACK, "Attack"),
            (VEIL_RELEASE, "Release"),
        ],
        p,
    );
    group(add, R::new(16.0, 248.0, 560.0, 120.0), "DEPTH AND LIFE", p);
    row(
        add,
        16.0,
        560.0,
        314.0,
        40.0,
        &[
            (VEIL_OCTAVE, "Octave"),
            (VEIL_EVOLVE, "Evolve"),
            (PHANTOM, "Phantom"),
            (PHANTOM_DEPTH, "Implied"),
            (SYMPATHY, "Sympathy"),
        ],
        p,
    );
    group(add, R::new(584.0, 248.0, 300.0, 120.0), "SENDS", p);
    row(
        add,
        584.0,
        300.0,
        314.0,
        40.0,
        &[(VEIL_SPACE, "Hall"), (VEIL_DELAY, "Echoes")],
        p,
    );
    group(
        add,
        R::new(16.0, 376.0, 868.0, 124.0),
        "WHERE THE BED COMES FROM",
        p,
    );
    switch(add, VEIL_SOURCE, R::new(28.0, 400.0, 300.0, 24.0), p);
    row(
        add,
        340.0,
        240.0,
        446.0,
        40.0,
        &[(VEIL_CHANNEL, "Channel"), (SPLIT, "Split")],
        p,
    );
    display(add, R::new(590.0, 392.0, 290.0, 104.0), ui::SOURCE_TEXT, p);
}

fn wraith_page(add: Add) {
    let p = PAGE_WRAITH;
    group(
        add,
        R::new(16.0, 90.0, 868.0, 150.0),
        "OBJECT AND PLAYING",
        p,
    );
    knob(add, WRAITH_OBJECT, 76.0, 170.0, 44.0, "Object", p);
    display(add, R::new(130.0, 104.0, 250.0, 60.0), ui::WRAITH_TEXT, p);
    switch(add, WRAITH_EXCITE, R::new(456.0, 112.0, 416.0, 24.0), p);
    row(
        add,
        444.0,
        440.0,
        190.0,
        40.0,
        &[
            (WRAITH_PRESSURE, "Pressure"),
            (WRAITH_DECAY, "Decay"),
            (WRAITH_ATTACK, "Attack"),
            (WRAITH_RELEASE, "Release"),
        ],
        p,
    );
    group(add, R::new(16.0, 248.0, 560.0, 120.0), "MELODY", p);
    row(
        add,
        16.0,
        460.0,
        314.0,
        40.0,
        &[
            (WRAITH_OCTAVE, "Octave"),
            (WRAITH_GLIDE, "Glide"),
            (BEND_RANGE, "Bend"),
            (DUCK, "Duck"),
        ],
        p,
    );
    toggle(
        add,
        WRAITH_MONO,
        R::new(484.0, 296.0, 80.0, 30.0),
        "Mono",
        p,
    );
    group(add, R::new(584.0, 248.0, 300.0, 120.0), "SENDS", p);
    row(
        add,
        584.0,
        300.0,
        314.0,
        40.0,
        &[(WRAITH_SPACE, "Hall"), (WRAITH_DELAY, "Echoes")],
        p,
    );
    group(add, R::new(16.0, 376.0, 868.0, 124.0), "GHOST", p);
    row(
        add,
        16.0,
        420.0,
        446.0,
        40.0,
        &[
            (GHOST_WAIT, "Wait"),
            (GHOST_FORGET, "Forget"),
            (GHOST_DRIFT, "Drift"),
        ],
        p,
    );
    display(add, R::new(444.0, 392.0, 436.0, 104.0), ui::GHOST_TEXT, p);
}

fn space_page(add: Add) {
    let p = PAGE_SPACE;
    group(add, R::new(16.0, 90.0, 300.0, 120.0), "SHADOW", p);
    row(
        add,
        16.0,
        300.0,
        156.0,
        40.0,
        &[
            (SHADOW_TONE, "Tone"),
            (SHADOW_CARVE, "Carve"),
            (SHADOW_MOTION, "Motion"),
        ],
        p,
    );
    group(add, R::new(324.0, 90.0, 260.0, 120.0), "DRIVE", p);
    switch(add, DRIVE_TYPE, R::new(336.0, 134.0, 236.0, 26.0), p);
    group(add, R::new(592.0, 90.0, 292.0, 120.0), "KEY", p);
    row(
        add,
        592.0,
        292.0,
        156.0,
        40.0,
        &[(ROOT, "Root"), (SCALE, "Scale"), (TUNING, "Tuning")],
        p,
    );
    group(add, R::new(16.0, 218.0, 430.0, 120.0), "ANALOG ECHO", p);
    row(
        add,
        16.0,
        430.0,
        284.0,
        40.0,
        &[
            (BBD_TIME, "Time"),
            (BBD_FEEDBACK, "Repeats"),
            (BBD_DRAG, "Drag"),
            (BBD_MIX, "Level"),
        ],
        p,
    );
    group(add, R::new(454.0, 218.0, 430.0, 120.0), "CRUMBLING ECHO", p);
    row(
        add,
        454.0,
        430.0,
        284.0,
        40.0,
        &[
            (CRUMBLE_TIME, "Time"),
            (CRUMBLE_FEEDBACK, "Repeats"),
            (CRUMBLE_MIX, "Level"),
        ],
        p,
    );
    group(add, R::new(16.0, 346.0, 560.0, 154.0), "HALL", p);
    row(
        add,
        16.0,
        460.0,
        412.0,
        40.0,
        &[
            (SPACE_SIZE, "Size"),
            (SPACE_DECAY, "Decay"),
            (SPACE_DAMP, "Damping"),
            (SINK_RATE, "Sink rate"),
        ],
        p,
    );
    toggle(add, SINK, R::new(484.0, 392.0, 80.0, 30.0), "Sink", p);
    display(add, R::new(28.0, 452.0, 540.0, 44.0), ui::SPACE_TEXT, p);
    group(add, R::new(584.0, 346.0, 300.0, 154.0), "MASTER", p);
    row(
        add,
        584.0,
        300.0,
        412.0,
        36.0,
        &[
            (WIDTH, "Width"),
            (OUTPUT, "Output"),
            (SEED, "Seed"),
            (PAD_CH, "Pads"),
        ],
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
        every_page(&mut add);
        main_page(&mut add);
        veil_page(&mut add);
        wraith_page(&mut add);
        space_page(&mut add);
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
        tagline: "THE ROOM IS THE INSTRUMENT",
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

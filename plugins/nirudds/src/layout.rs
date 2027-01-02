//! The editor layout (logical pixels, 980 x 650): the LCD and the macros
//! at the top, four tabs (MAIN, PARTS, FX, ERA) and the pixel scene at the
//! bottom. The PARTS tab has a page per part (pages 1 and 4..18), so each
//! part's knobs are the knobs of its own parameters.
use crate::params::*;
use crate::ui;
use niruaudio::gui::canvas::R;
use niruaudio::gui::editor::{ALL_PAGES, MODAL_PAGE};
use niruaudio::gui::{EditorSpec, Widget};

pub const WIDTH_PX: f32 = 980.0;
pub const HEIGHT_PX: f32 = 650.0;
pub const TABS: R = R::new(20.0, 58.0, 320.0, 24.0);
pub const LCD_R: R = R::new(20.0, 88.0, 560.0, 96.0);
pub const SCENE_R: R = R::new(20.0, 592.0, 940.0, 50.0);
pub const PICKER_R: R = R::new(20.0, 58.0, 940.0, 584.0);
pub const PART_HEAD: R = R::new(20.0, 194.0, 700.0, 64.0);
pub const ERA_VIEW: R = R::new(20.0, 232.0, 600.0, 198.0);
pub const ERA_PARTS: R = R::new(20.0, 438.0, 940.0, 146.0);

pub const PAGES: &[&str] = &["MAIN", "PARTS", "FX", "ERA"];
pub const PAGE_MAIN: u8 = 0;
pub const PAGE_FX: u8 = 2;
pub const PAGE_ERA: u8 = 3;
/// MAIN, PARTS 1, FX, ERA, PARTS 2..16.
pub const PAGE_COUNT: usize = 19;

/// The page of part `p`.
pub const fn part_page(p: usize) -> u8 {
    if p == 0 {
        1
    } else {
        3 + p as u8
    }
}

/// The part a page shows (None: not a part page).
pub fn page_part(page: usize) -> Option<usize> {
    match page {
        1 => Some(0),
        4..=18 => Some(page - 3),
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
        let p = shared.get(SELECTED) as usize;
        part_page(p.min(PARTS - 1)) as usize
    } else {
        tab
    }
}

/// A MAIN page part cell.
pub fn cell(p: usize) -> R {
    let (col, row) = (p % 8, p / 8);
    R::new(
        20.0 + col as f32 * 118.0,
        224.0 + row as f32 * 182.0,
        112.0,
        176.0,
    )
}

/// The drawn top of a part cell.
pub fn cell_face(p: usize) -> R {
    let c = cell(p);
    R::new(c.x, c.y, c.w, 104.0)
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

fn top(add: Add) {
    add(
        Widget::Display {
            rect: LCD_R,
            id: ui::LCD,
        },
        ALL_PAGES,
    );
    group(add, R::new(588.0, 88.0, 372.0, 96.0), "MACROS", ALL_PAGES);
    row(
        add,
        588.0,
        372.0,
        142.0,
        40.0,
        &[
            (DARKNESS, "Darkness"),
            (AGE, "Age"),
            (SPACE, "Space"),
            (MOTION, "Motion"),
        ],
        ALL_PAGES,
    );
    add(
        Widget::Display {
            rect: SCENE_R,
            id: ui::SCENE_VIEW,
        },
        ALL_PAGES,
    );
}

fn main_page(add: Add) {
    let page = PAGE_MAIN;
    switch(add, MIDI_MODE, R::new(20.0, 194.0, 330.0, 22.0), page);
    add(
        Widget::Display {
            rect: R::new(360.0, 194.0, 600.0, 22.0),
            id: ui::MAIN_BAR,
        },
        page,
    );
    for p in 0..PARTS {
        let c = cell(p);
        add(
            Widget::Display {
                rect: cell_face(p),
                id: ui::CELL + p as u32,
            },
            page,
        );
        row(
            add,
            c.x,
            c.w,
            c.y + 140.0,
            24.0,
            &[
                (pp(p, P_LEVEL), "Level"),
                (pp(p, P_PAN), "Pan"),
                (pp(p, P_REV), "Rev"),
            ],
            page,
        );
    }
}

fn part_widgets(add: Add, p: usize) {
    let page = part_page(p);
    add(
        Widget::Display {
            rect: PART_HEAD,
            id: ui::PART_HEAD,
        },
        page,
    );
    add(
        Widget::File {
            slot: p,
            rect: R::new(728.0, 226.0, 232.0, 28.0),
            label: "Own sample",
            exts: crate::user::EXTS,
            library: crate::user::LIBRARY,
            link: None,
        },
        page,
    );
    let y = 266.0;
    group(add, R::new(20.0, y, 290.0, 150.0), "PLAY", page);
    row(
        add,
        20.0,
        290.0,
        y + 60.0,
        30.0,
        &[
            (pp(p, P_OCTAVE), "Octave"),
            (pp(p, P_TRANSPOSE), "Transp"),
            (pp(p, P_FINE), "Fine"),
            (pp(p, P_PORTA), "Glide"),
        ],
        page,
    );
    switch(
        add,
        pp(p, P_MODE),
        R::new(32.0, y + 114.0, 266.0, 22.0),
        page,
    );
    group(add, R::new(318.0, y, 150.0, 150.0), "LAYER", page);
    row(
        add,
        318.0,
        150.0,
        y + 60.0,
        30.0,
        &[
            (pp(p, P_LAYER_LEVEL), "Level"),
            (pp(p, P_LAYER_TUNE), "Tune"),
        ],
        page,
    );
    group(add, R::new(476.0, y, 300.0, 150.0), "TVF / TVA", page);
    row(
        add,
        476.0,
        300.0,
        y + 46.0,
        24.0,
        &[
            (pp(p, P_CUTOFF), "Cutoff"),
            (pp(p, P_RESO), "Reso"),
            (pp(p, P_VELOCITY), "Velocity"),
        ],
        page,
    );
    row(
        add,
        476.0,
        300.0,
        y + 114.0,
        24.0,
        &[
            (pp(p, P_ATTACK), "Attack"),
            (pp(p, P_DECAY), "Decay"),
            (pp(p, P_RELEASE), "Release"),
        ],
        page,
    );
    group(add, R::new(784.0, y, 176.0, 150.0), "LFO", page);
    row(
        add,
        784.0,
        176.0,
        y + 46.0,
        24.0,
        &[(pp(p, P_LFO_RATE), "Rate"), (pp(p, P_LFO_DELAY), "Delay")],
        page,
    );
    row(
        add,
        784.0,
        176.0,
        y + 114.0,
        24.0,
        &[(pp(p, P_VIBRATO), "Vibrato"), (pp(p, P_TREMOLO), "Tremolo")],
        page,
    );
    let y = 424.0;
    group(add, R::new(20.0, y, 400.0, 160.0), "MIX", page);
    row(
        add,
        20.0,
        400.0,
        y + 60.0,
        30.0,
        &[
            (pp(p, P_LEVEL), "Level"),
            (pp(p, P_PAN), "Pan"),
            (pp(p, P_REV), "Reverb"),
            (pp(p, P_CHO), "Chorus"),
            (pp(p, P_DLY), "Delay"),
        ],
        page,
    );
    toggle(
        add,
        pp(p, P_MUTE),
        R::new(32.0, y + 118.0, 84.0, 24.0),
        "Mute",
        page,
    );
    toggle(
        add,
        pp(p, P_MAIN),
        R::new(124.0, y + 118.0, 96.0, 24.0),
        "To Main",
        page,
    );
    group(add, R::new(428.0, y, 220.0, 160.0), "INSERT", page);
    row(
        add,
        428.0,
        220.0,
        y + 60.0,
        30.0,
        &[
            (pp(p, P_EQ_LOW), "Low"),
            (pp(p, P_EQ_HIGH), "High"),
            (pp(p, P_DRIVE), "Drive"),
        ],
        page,
    );
    group(add, R::new(656.0, y, 304.0, 160.0), "MIDI", page);
    row(
        add,
        656.0,
        304.0,
        y + 60.0,
        30.0,
        &[
            (pp(p, P_CHANNEL), "Channel"),
            (pp(p, P_KEY_LO), "Key Low"),
            (pp(p, P_KEY_HI), "Key High"),
            (pp(p, P_ERA), "Era"),
        ],
        page,
    );
    toggle(
        add,
        pp(p, P_KBD),
        R::new(668.0, y + 118.0, 110.0, 24.0),
        "Keyboard",
        page,
    );
}

fn fx_page(add: Add) {
    let page = PAGE_FX;
    let cellr = |k: usize| {
        let (col, rowi) = (k % 3, k / 3);
        R::new(
            20.0 + col as f32 * 316.0,
            194.0 + rowi as f32 * 196.0,
            308.0,
            190.0,
        )
    };
    // REVERB
    let r = cellr(0);
    group(add, r, "REVERB", page);
    switch(
        add,
        REV_TYPE,
        R::new(r.x + 10.0, r.y + 30.0, r.w - 20.0, 22.0),
        page,
    );
    row(
        add,
        r.x,
        r.w,
        r.y + 102.0,
        32.0,
        &[
            (REV_TIME, "Time"),
            (REV_TONE, "Tone"),
            (REV_PREDELAY, "Predelay"),
            (REV_RETURN, "Return"),
        ],
        page,
    );
    toggle(
        add,
        REV_FREEZE,
        R::new(r.x + 10.0, r.y + 152.0, 86.0, 24.0),
        "Freeze",
        page,
    );
    // CHORUS
    let r = cellr(1);
    group(add, r, "CHORUS", page);
    switch(
        add,
        CHO_TYPE,
        R::new(r.x + 10.0, r.y + 30.0, r.w - 20.0, 22.0),
        page,
    );
    row(
        add,
        r.x,
        r.w,
        r.y + 112.0,
        36.0,
        &[
            (CHO_RATE, "Rate"),
            (CHO_DEPTH, "Depth"),
            (CHO_RETURN, "Return"),
        ],
        page,
    );
    // DELAY
    let r = cellr(2);
    group(add, r, "TAPE DELAY", page);
    row(
        add,
        r.x,
        r.w,
        r.y + 70.0,
        30.0,
        &[
            (DLY_TIME, "Time"),
            (DLY_SYNC, "Sync"),
            (DLY_FEEDBACK, "Feedback"),
        ],
        page,
    );
    row(
        add,
        r.x,
        r.w * 2.0 / 3.0,
        r.y + 140.0,
        30.0,
        &[(DLY_TONE, "Tone"), (DLY_RETURN, "Return")],
        page,
    );
    // CASSETTE
    let r = cellr(3);
    group(add, r, "CASSETTE", page);
    toggle(
        add,
        TAPE_ON,
        R::new(r.right() - 66.0, r.y + 4.0, 56.0, 22.0),
        "On",
        page,
    );
    row(
        add,
        r.x,
        r.w,
        r.y + 86.0,
        30.0,
        &[
            (TAPE_WOW, "Wow"),
            (TAPE_FLUTTER, "Flutter"),
            (TAPE_HISS, "Hiss"),
            (TAPE_SAT, "Saturate"),
        ],
        page,
    );
    switch(
        add,
        TAPE_GEN,
        R::new(r.x + 10.0, r.y + 148.0, r.w - 20.0, 22.0),
        page,
    );
    // MASTER
    let r = cellr(4);
    group(add, r, "MASTER", page);
    toggle(
        add,
        LIMITER,
        R::new(r.right() - 86.0, r.y + 4.0, 76.0, 22.0),
        "Limit",
        page,
    );
    row(
        add,
        r.x,
        r.w,
        r.y + 96.0,
        32.0,
        &[
            (EQ_LOW, "Low"),
            (EQ_HIGH, "High"),
            (GLUE, "Glue"),
            (MASTER, "Master"),
        ],
        page,
    );
    add(
        Widget::Reduction {
            rect: R::new(r.x + 14.0, r.y + 156.0, r.w - 28.0, 14.0),
        },
        page,
    );
    // ATMOS
    let r = cellr(5);
    group(add, r, "ATMOS", page);
    switch(
        add,
        ATMOS_KIND,
        R::new(r.x + 10.0, r.y + 30.0, r.w - 20.0, 22.0),
        page,
    );
    row(
        add,
        r.x,
        r.w,
        r.y + 112.0,
        32.0,
        &[
            (ATMOS_LEVEL, "Level"),
            (ATMOS_TONE, "Tone"),
            (ATMOS_MOTION, "Motion"),
            (ATMOS_SEND, "Reverb"),
        ],
        page,
    );
}

fn era_page(add: Add) {
    let page = PAGE_ERA;
    switch(add, ERA, R::new(20.0, 194.0, 600.0, 30.0), page);
    add(
        Widget::Display {
            rect: ERA_VIEW,
            id: ui::ERA_VIEW,
        },
        page,
    );
    let r = R::new(628.0, 194.0, 332.0, 236.0);
    group(add, r, "MACHINE", page);
    row(
        add,
        r.x,
        r.w,
        r.y + 76.0,
        36.0,
        &[
            (ERA_NOISE, "Noise"),
            (ERA_DRIVE, "Output"),
            (BEND_RANGE, "Bend"),
        ],
        page,
    );
    toggle(
        add,
        SCENE,
        R::new(r.x + 14.0, r.y + 150.0, 96.0, 24.0),
        "Scene",
        page,
    );
    add(
        Widget::Display {
            rect: ERA_PARTS,
            id: ui::ERA_PARTS,
        },
        page,
    );
}

/// The editor layout (logical pixels).
pub fn editor_spec() -> EditorSpec {
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    {
        let mut add = |wd: Widget, page: u8| {
            w.push(wd);
            pages.push(page);
        };
        top(&mut add);
        main_page(&mut add);
        for p in 0..PARTS {
            part_widgets(&mut add, p);
        }
        fx_page(&mut add);
        era_page(&mut add);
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
        tagline: "DUNGEON SYNTH ROMPLER",
        widgets: w,
        pages: PAGES,
        page_tabs: TABS,
        page_slot: crate::engine::scope::PAGE,
        widget_page: pages,
        page_count: PAGE_COUNT,
        page_tab: Some(page_tab),
        tab_page: Some(tab_page),
        accept_drops: true,
        modal: Some(ui::modal),
        ..Default::default()
    }
}

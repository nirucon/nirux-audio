//! The editor layout (logical pixels, 980 x 700): the hit view and the
//! pads on top, then the SIMPLE or the ADVANCED page of the selected
//! slot. Each tab has one page per slot (page = 2 x slot + tab), so the
//! big knobs are the selected slot's own parameters.
use crate::engine::scope;
use crate::params::*;
use crate::slot::SLOTS;
use crate::ui;
use niruaudio::gui::canvas::R;
use niruaudio::gui::editor::ALL_PAGES;
use niruaudio::gui::{EditorSpec, Widget};

pub const WIDTH: f32 = 980.0;
pub const HEIGHT: f32 = 700.0;
pub const TABS: R = R::new(20.0, 58.0, 240.0, 24.0);
pub const VIEW: R = R::new(20.0, 88.0, 940.0, 196.0);
pub const PADS: R = R::new(20.0, 292.0, 940.0, 74.0);
pub const PAGES: &[&str] = &["SIMPLE", "ADVANCED"];
pub const TAB_SIMPLE: usize = 0;
pub const TAB_ADVANCED: usize = 1;
pub const PAGE_COUNT: usize = 2 * SLOTS;

/// The page of slot `s` on tab `tab`.
pub const fn page_of(s: usize, tab: usize) -> usize {
    2 * s + tab
}

fn page_tab(page: usize) -> usize {
    page % 2
}

fn tab_page(tab: usize, shared: &niruaudio::shared::Shared) -> usize {
    let s = (crate::engine::sget(shared, scope::SELECTED).max(0.0) as usize).min(SLOTS - 1);
    page_of(s, tab)
}

/// One pad's cell in the pad row.
pub fn pad_rect(s: usize) -> R {
    let w = (PADS.w - 7.0 * 6.0) / 8.0;
    R::new(PADS.x + s as f32 * (w + 6.0), PADS.y, w, PADS.h)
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

fn switch(add: Add, param: usize, rect: R, label: &'static str, page: u8) {
    add(Widget::Switch { param, rect, label }, page);
}

fn display(add: Add, rect: R, id: u32, page: u8) {
    add(Widget::Display { rect, id }, page);
}

/// The SIMPLE page's slot bar and learn bar.
pub const SIMPLE_SLOTBAR: R = R::new(296.0, 400.0, 648.0, 28.0);
pub const SIMPLE_LEARN: R = R::new(36.0, 588.0, 218.0, 92.0);
pub const ADV_SLOTBAR: R = R::new(346.0, 398.0, 388.0, 26.0);
pub const ADV_LEARN: R = R::new(776.0, 588.0, 168.0, 92.0);

fn simple_page(add: Add, s: usize) {
    let page = page_of(s, TAB_SIMPLE) as u8;
    group(add, R::new(20.0, 374.0, 250.0, 314.0), "TRIGGER", page);
    row(
        add,
        20.0,
        250.0,
        462.0,
        58.0,
        &[(SENSITIVITY, "Sensitivity"), (MIX, "Mix")],
        page,
    );
    toggle(add, SPLIT, R::new(36.0, 552.0, 90.0, 24.0), "Split", page);
    display(add, SIMPLE_LEARN, ui::LEARN, page);
    group(add, R::new(280.0, 374.0, 680.0, 314.0), "SLOT", page);
    display(add, SIMPLE_SLOTBAR, ui::SLOTBAR, page);
    switch(
        add,
        sp(s, S_SOURCE),
        R::new(296.0, 438.0, 648.0, 24.0),
        "",
        page,
    );
    switch(
        add,
        sp(s, S_MODE),
        R::new(296.0, 470.0, 300.0, 24.0),
        "",
        page,
    );
    row(
        add,
        280.0,
        680.0,
        580.0,
        52.0,
        &[
            (sp(s, S_LEVEL), "Level"),
            (sp(s, S_PITCH), "Pitch"),
            (sp(s, S_DECAY), "Decay"),
            (sp(s, S_TONE), "Tone"),
        ],
        page,
    );
}

fn advanced_page(add: Add, s: usize) {
    let page = page_of(s, TAB_ADVANCED) as u8;
    // Detection.
    group(add, R::new(20.0, 374.0, 300.0, 314.0), "DETECT", page);
    row(
        add,
        20.0,
        300.0,
        432.0,
        34.0,
        &[
            (SENSITIVITY, "Sens"),
            (THRESHOLD, "Threshold"),
            (RETRIGGER, "Retrigger"),
            (FLAM, "Flam"),
        ],
        page,
    );
    row(
        add,
        20.0,
        300.0,
        522.0,
        34.0,
        &[
            (DET_HP, "Bleed HP"),
            (DET_LP, "Bleed LP"),
            (KEY_MARGIN, "Key margin"),
        ],
        page,
    );
    toggle(
        add,
        KEY_ON,
        R::new(36.0, 584.0, 130.0, 24.0),
        "Sidechain key",
        page,
    );
    switch(
        add,
        LOOKAHEAD,
        R::new(36.0, 640.0, 268.0, 24.0),
        "Look-ahead",
        page,
    );
    // The slot.
    group(add, R::new(330.0, 374.0, 420.0, 314.0), "SLOT", page);
    display(add, ADV_SLOTBAR, ui::SLOTBAR, page);
    switch(
        add,
        sp(s, S_SOURCE),
        R::new(346.0, 430.0, 388.0, 22.0),
        "",
        page,
    );
    switch(
        add,
        sp(s, S_MODE),
        R::new(346.0, 458.0, 190.0, 22.0),
        "",
        page,
    );
    switch(
        add,
        sp(s, S_OUT),
        R::new(544.0, 458.0, 190.0, 22.0),
        "",
        page,
    );
    switch(
        add,
        sp(s, S_RR),
        R::new(346.0, 486.0, 190.0, 22.0),
        "",
        page,
    );
    toggle(
        add,
        sp(s, S_INVERT),
        R::new(544.0, 486.0, 92.0, 22.0),
        "Invert",
        page,
    );
    toggle(
        add,
        sp(s, S_ALIGN),
        R::new(642.0, 486.0, 92.0, 22.0),
        "Phase align",
        page,
    );
    row(
        add,
        330.0,
        420.0,
        548.0,
        28.0,
        &[
            (sp(s, S_LEVEL), "Level"),
            (sp(s, S_PAN), "Pan"),
            (sp(s, S_PITCH), "Pitch"),
            (sp(s, S_FINE), "Fine"),
            (sp(s, S_DECAY), "Decay"),
            (sp(s, S_TONE), "Tone"),
        ],
        page,
    );
    row(
        add,
        330.0,
        300.0,
        630.0,
        28.0,
        &[
            (sp(s, S_ROOM), "Room"),
            (sp(s, S_CURVE), "Curve"),
            (sp(s, S_DYN), "Dynamics"),
            (sp(s, S_FILL), "Fill below"),
        ],
        page,
    );
    toggle(
        add,
        sp(s, S_AUTOGAIN),
        R::new(640.0, 604.0, 94.0, 22.0),
        "Auto gain",
        page,
    );
    toggle(
        add,
        sp(s, S_FOLLOW),
        R::new(640.0, 632.0, 94.0, 22.0),
        "Follow pitch",
        page,
    );
    // Mix and split.
    group(add, R::new(760.0, 374.0, 200.0, 314.0), "MIX", page);
    row(
        add,
        760.0,
        200.0,
        430.0,
        32.0,
        &[(MIX, "Mix"), (OUTPUT, "Output")],
        page,
    );
    row(
        add,
        760.0,
        200.0,
        508.0,
        28.0,
        &[(DUCK, "Duck"), (ROOM_SIZE, "Room size")],
        page,
    );
    toggle(add, SPLIT, R::new(776.0, 554.0, 72.0, 24.0), "Split", page);
    knob(add, CONFIDENCE, 906.0, 566.0, 22.0, "Conf", page);
    display(add, ADV_LEARN, ui::LEARN, page);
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
        display(&mut add, VIEW, ui::VIEW, ALL_PAGES);
        display(&mut add, PADS, ui::PADS, ALL_PAGES);
        for s in 0..SLOTS {
            simple_page(&mut add, s);
            advanced_page(&mut add, s);
        }
    }
    EditorSpec {
        width: WIDTH,
        height: HEIGHT,
        tagline: "DRUM TRIGGER",
        widgets: w,
        pages: PAGES,
        page_tabs: TABS,
        page_slot: scope::PAGE,
        widget_page: pages,
        page_count: PAGE_COUNT,
        page_tab: Some(page_tab),
        tab_page: Some(tab_page),
        accept_drops: true,
        ..Default::default()
    }
}

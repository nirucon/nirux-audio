//! The editor layout (logical pixels). PLACEHOLDER pages until the
//! console is drawn: the DECK display and plain knob pages.
use crate::params::*;
use crate::ui;
use crate::STANDALONE;
use niruaudio::gui::canvas::R;
use niruaudio::gui::{EditorSpec, Widget};
use std::sync::atomic::Ordering;

pub const WIDTH_PX: f32 = 980.0;
pub const HEIGHT_PX: f32 = 560.0;
pub const TABS: R = R::new(28.0, 62.0, 924.0, 24.0);
pub const BODY: R = R::new(0.0, 92.0, 980.0, 468.0);

pub const PAGES_PLUGIN: &[&str] = &[
    "DECK",
    "TRACK 1",
    "TRACK 2",
    "TRACK 3",
    "TRACK 4",
    "MASTER",
    "SNAPSHOTS",
    "PLAY",
];
pub const PAGES_APP: &[&str] = &[
    "DECK",
    "TRACK 1",
    "TRACK 2",
    "TRACK 3",
    "TRACK 4",
    "MASTER",
    "SNAPSHOTS",
    "PLAY",
    "LIVE",
    "SETUP",
];
pub const PAGE_DECK: u8 = 0;
pub const PAGE_TRACK: u8 = 1;
pub const PAGE_MASTER: u8 = 5;
pub const PAGE_SNAP: u8 = 6;
pub const PAGE_PLAY: u8 = 7;
pub const PAGE_LIVE: u8 = 8;
pub const PAGE_SETUP: u8 = 9;
/// The scope slot holding the current page.
pub const SCOPE_PAGE: usize = crate::engine::scope::EDITOR;

type Add<'a> = &'a mut dyn FnMut(Widget, u8);

fn knobs(
    add: Add,
    x: f32,
    y: f32,
    w: f32,
    label: &'static str,
    items: &[(usize, &'static str)],
    page: u8,
) {
    add(
        Widget::Group {
            rect: R::new(x, y, w, 104.0),
            label,
        },
        page,
    );
    let pitch = w / items.len() as f32;
    for (i, (p, l)) in items.iter().enumerate() {
        add(
            Widget::Knob {
                param: *p,
                x: x + pitch * (i as f32 + 0.5),
                y: y + 54.0,
                size: 36.0,
                label: l,
            },
            page,
        );
    }
}

fn track_page(add: Add, t: usize) {
    let page = PAGE_TRACK + t as u8;
    add(
        Widget::Switch {
            param: tp(t, T_SOURCE),
            rect: R::new(32.0, 100.0, 916.0, 24.0),
            label: "",
        },
        page,
    );
    knobs(
        add,
        32.0,
        132.0,
        916.0,
        "SOUND",
        &[
            (tp(t, T_VARIANT), "Variant"),
            (tp(t, T_DARKNESS), "Darkness"),
            (tp(t, T_MOTION), "Motion"),
            (tp(t, T_LENGTH), "Length"),
            (tp(t, T_TEXTURE), "Texture"),
            (tp(t, T_CUTOFF), "Filter"),
            (tp(t, T_RESO), "Reso"),
            (tp(t, T_OCTAVE), "Octave"),
            (tp(t, T_TUNE), "Tune"),
        ],
        page,
    );
    knobs(
        add,
        32.0,
        244.0,
        916.0,
        "ENVELOPE AND VOICES",
        &[
            (tp(t, T_ATTACK), "Attack"),
            (tp(t, T_DECAY), "Decay"),
            (tp(t, T_SUSTAIN), "Sustain"),
            (tp(t, T_RELEASE), "Release"),
            (tp(t, T_POLY), "Voices"),
            (tp(t, T_GLIDE), "Glide"),
            (tp(t, T_VELOCITY), "Velocity"),
        ],
        page,
    );
    knobs(
        add,
        32.0,
        356.0,
        916.0,
        "EFFECTS",
        &[
            (tp(t, T_FX1), "FX 1"),
            (tp(t, T_FX1_AMT), "Amount"),
            (tp(t, T_FX2), "FX 2"),
            (tp(t, T_FX2_AMT), "Amount"),
        ],
        page,
    );
}

pub fn editor_spec() -> EditorSpec {
    let app = STANDALONE.load(Ordering::Acquire);
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    {
        let mut add = |wd: Widget, page: u8| {
            w.push(wd);
            pages.push(page);
        };
        add(
            Widget::Display {
                rect: BODY,
                id: ui::DECK,
            },
            PAGE_DECK,
        );
        for t in 0..TRACKS {
            track_page(&mut add, t);
        }
        knobs(
            &mut add,
            32.0,
            100.0,
            916.0,
            "REVERB",
            &[
                (REV_SPACE, "Space"),
                (REV_DECAY, "Decay"),
                (REV_SIZE, "Size"),
                (REV_TONE, "Tone"),
                (REV_SHIMMER, "Shimmer"),
                (REV_RETURN, "Return"),
            ],
            PAGE_MASTER,
        );
        knobs(
            &mut add,
            32.0,
            212.0,
            916.0,
            "TAPE DELAY",
            &[
                (DLY_TIME, "Time"),
                (DLY_SYNC, "Sync"),
                (DLY_FEEDBACK, "Feedback"),
                (DLY_HEADS, "Heads"),
                (DLY_WOW, "Wear"),
                (DLY_TONE, "Tone"),
                (DLY_RETURN, "Return"),
            ],
            PAGE_MASTER,
        );
        knobs(
            &mut add,
            32.0,
            324.0,
            916.0,
            "TAPE MACHINE AND OUTPUT",
            &[
                (TAPE_MACHINE, "Machine"),
                (TAPE_DRIVE, "Drive"),
                (TAPE_HISS, "Hiss"),
                (GLUE, "Glue"),
                (CEILING, "Ceiling"),
                (MASTER, "Master"),
            ],
            PAGE_MASTER,
        );
        knobs(
            &mut add,
            32.0,
            100.0,
            916.0,
            "SNAPSHOTS",
            &[
                (SNAPSHOT, "Snapshot"),
                (MORPH_TIME, "Morph"),
                (MUTATE_AMOUNT, "Mutate"),
            ],
            PAGE_SNAP,
        );
        knobs(
            &mut add,
            32.0,
            100.0,
            916.0,
            "PLAY",
            &[
                (MIDI_MODE, "MIDI"),
                (SCALE, "Scale"),
                (ROOT, "Root"),
                (BEND_RANGE, "Bend"),
                (TEMPO, "Tempo"),
            ],
            PAGE_PLAY,
        );
        if app {
            add(
                Widget::Display {
                    rect: BODY,
                    id: crate::ui_app::LIVE,
                },
                PAGE_LIVE,
            );
            add(
                Widget::Display {
                    rect: BODY,
                    id: crate::ui_app::SETUP,
                },
                PAGE_SETUP,
            );
        }
    }
    EditorSpec {
        width: WIDTH_PX,
        height: HEIGHT_PX,
        tagline: "FOUR TRACKS OF DARKNESS",
        widgets: w,
        pages: if app { PAGES_APP } else { PAGES_PLUGIN },
        page_tabs: TABS,
        page_slot: SCOPE_PAGE,
        title_modified: app,
        widget_page: pages,
        ..Default::default()
    }
}

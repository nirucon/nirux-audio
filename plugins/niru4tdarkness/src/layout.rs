//! The editor layout (logical pixels, 980 x 560): the DECK console and
//! the TRACK, MASTER, SNAPSHOTS and PLAY pages (and the app's LIVE and
//! SETUP pages). Drawn displays lay out their own controls (`ui`).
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

/// The DECK's parts: the transport band, the strips, the master.
pub const DECK_TOP_R: R = R::new(0.0, 92.0, 980.0, 88.0);
pub const STRIP_W: f32 = 155.0;
pub const fn strip_rect(t: usize) -> R {
    R::new(t as f32 * STRIP_W, 180.0, STRIP_W, 380.0)
}
pub const DECK_MASTER_R: R = R::new(4.0 * STRIP_W, 180.0, 980.0 - 4.0 * STRIP_W, 380.0);

type Add<'a> = &'a mut dyn FnMut(Widget, u8);

fn group(add: Add, rect: R, label: &'static str, page: u8) {
    add(Widget::Group { rect, label }, page);
}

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
#[allow(clippy::too_many_arguments)]
fn row(add: Add, x: f32, w: f32, y: f32, size: f32, items: &[(usize, &'static str)], page: u8) {
    let pitch = w / items.len() as f32;
    for (i, (p, l)) in items.iter().enumerate() {
        knob(add, *p, x + pitch * (i as f32 + 0.5), y, size, l, page);
    }
}

fn track_page(add: Add, t: usize) {
    let page = PAGE_TRACK + t as u8;
    let id = t as u32;
    group(add, R::new(20.0, 98.0, 940.0, 96.0), TRACK_TITLES[t], page);
    add(
        Widget::Switch {
            param: tp(t, T_SOURCE),
            rect: R::new(32.0, 122.0, 916.0, 22.0),
            label: "",
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(32.0, 152.0, 916.0, 34.0),
            id: ui::VARIANT + id,
        },
        page,
    );
    group(add, R::new(20.0, 202.0, 456.0, 124.0), "MACROS", page);
    row(
        add,
        20.0,
        456.0,
        266.0,
        50.0,
        &[
            (tp(t, T_DARKNESS), "Darkness"),
            (tp(t, T_MOTION), "Motion"),
            (tp(t, T_LENGTH), "Length"),
            (tp(t, T_TEXTURE), "Texture"),
        ],
        page,
    );
    group(
        add,
        R::new(484.0, 202.0, 476.0, 124.0),
        "FILTER, PITCH AND EQ",
        page,
    );
    row(
        add,
        484.0,
        476.0,
        264.0,
        34.0,
        &[
            (tp(t, T_CUTOFF), "Filter"),
            (tp(t, T_RESO), "Resonance"),
            (tp(t, T_OCTAVE), "Octave"),
            (tp(t, T_TUNE), "Tune"),
            (tp(t, T_VELOCITY), "Velocity"),
            (tp(t, T_MID_FREQ), "Mid Freq"),
        ],
        page,
    );
    group(add, R::new(20.0, 334.0, 456.0, 108.0), "ENVELOPE", page);
    add(
        Widget::Display {
            rect: R::new(30.0, 352.0, 176.0, 82.0),
            id: ui::ENVELOPE + id,
        },
        page,
    );
    row(
        add,
        212.0,
        264.0,
        392.0,
        30.0,
        &[
            (tp(t, T_ATTACK), "Attack"),
            (tp(t, T_DECAY), "Decay"),
            (tp(t, T_SUSTAIN), "Sustain"),
            (tp(t, T_RELEASE), "Release"),
        ],
        page,
    );
    group(add, R::new(484.0, 334.0, 226.0, 108.0), "VOICES", page);
    row(
        add,
        484.0,
        150.0,
        392.0,
        30.0,
        &[(tp(t, T_POLY), "Voices"), (tp(t, T_GLIDE), "Glide")],
        page,
    );
    add(
        Widget::Toggle {
            param: tp(t, T_LEGATO),
            rect: R::new(634.0, 380.0, 68.0, 24.0),
            label: "Legato",
        },
        page,
    );
    group(add, R::new(718.0, 334.0, 242.0, 108.0), "EFFECTS", page);
    row(
        add,
        718.0,
        242.0,
        392.0,
        28.0,
        &[
            (tp(t, T_FX1), "FX 1"),
            (tp(t, T_FX1_AMT), "Amount"),
            (tp(t, T_FX2), "FX 2"),
            (tp(t, T_FX2_AMT), "Amount"),
        ],
        page,
    );
    group(
        add,
        R::new(20.0, 450.0, 560.0, 104.0),
        "KEYS AND MIDI",
        page,
    );
    row(
        add,
        20.0,
        560.0,
        506.0,
        30.0,
        &[
            (tp(t, T_KEY_LO), "Key Low"),
            (tp(t, T_KEY_HI), "Key High"),
            (tp(t, T_CHANNEL), "Channel"),
            (tp(t, T_WHEEL), "Wheel To"),
            (tp(t, T_PRESSURE), "Pressure To"),
        ],
        page,
    );
    group(add, R::new(588.0, 450.0, 372.0, 104.0), "TAPE LOOP", page);
    add(
        Widget::File {
            slot: STR_SAMPLE + t,
            rect: R::new(600.0, 486.0, 348.0, 26.0),
            label: "Sample",
            exts: &["wav", "flac", "ogg", "mp3"],
            library: "samples",
            link: None,
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(600.0, 518.0, 348.0, 30.0),
            id: ui::BOUNCE_SLOT + id,
        },
        page,
    );
}

const TRACK_TITLES: [&str; TRACKS] = ["TRACK 1", "TRACK 2", "TRACK 3", "TRACK 4"];

fn master_page(add: Add) {
    let page = PAGE_MASTER;
    group(
        add,
        R::new(20.0, 98.0, 940.0, 112.0),
        "REVERB (SEND A)",
        page,
    );
    row(
        add,
        20.0,
        830.0,
        158.0,
        38.0,
        &[
            (REV_SPACE, "Space"),
            (REV_DECAY, "Decay"),
            (REV_SIZE, "Size"),
            (REV_TONE, "Tone"),
            (REV_SHIMMER, "Shimmer"),
            (REV_PREDELAY, "Pre-delay"),
            (REV_RETURN, "Return"),
        ],
        page,
    );
    add(
        Widget::Toggle {
            param: REV_FREEZE,
            rect: R::new(856.0, 144.0, 92.0, 26.0),
            label: "Freeze",
        },
        page,
    );
    group(
        add,
        R::new(20.0, 218.0, 940.0, 112.0),
        "TAPE DELAY (SEND B)",
        page,
    );
    row(
        add,
        20.0,
        830.0,
        278.0,
        38.0,
        &[
            (DLY_TIME, "Time"),
            (DLY_SYNC, "Sync"),
            (DLY_FEEDBACK, "Feedback"),
            (DLY_HEADS, "Heads"),
            (DLY_WOW, "Wear"),
            (DLY_TONE, "Tone"),
            (DLY_RETURN, "Return"),
        ],
        page,
    );
    add(
        Widget::Toggle {
            param: DLY_PINGPONG,
            rect: R::new(856.0, 264.0, 92.0, 26.0),
            label: "Ping-pong",
        },
        page,
    );
    group(add, R::new(20.0, 338.0, 456.0, 112.0), "TAPE MACHINE", page);
    add(
        Widget::Switch {
            param: TAPE_MACHINE,
            rect: R::new(34.0, 384.0, 240.0, 24.0),
            label: "Machine",
        },
        page,
    );
    row(
        add,
        280.0,
        196.0,
        398.0,
        38.0,
        &[(TAPE_DRIVE, "Drive"), (TAPE_HISS, "Hiss")],
        page,
    );
    group(add, R::new(484.0, 338.0, 476.0, 112.0), "OUTPUT", page);
    row(
        add,
        484.0,
        476.0,
        398.0,
        38.0,
        &[(GLUE, "Glue"), (CEILING, "Ceiling"), (MASTER, "Master")],
        page,
    );
    add(
        Widget::Display {
            rect: R::new(20.0, 458.0, 940.0, 96.0),
            id: ui::MASTER_METERS,
        },
        page,
    );
}

fn snap_page(add: Add) {
    let page = PAGE_SNAP;
    add(
        Widget::Display {
            rect: R::new(20.0, 98.0, 560.0, 230.0),
            id: ui::SNAPS,
        },
        page,
    );
    group(
        add,
        R::new(588.0, 98.0, 372.0, 230.0),
        "MORPH AND MUTATE",
        page,
    );
    row(
        add,
        588.0,
        372.0,
        164.0,
        44.0,
        &[
            (SNAPSHOT, "Snapshot"),
            (MORPH_TIME, "Morph"),
            (MUTATE_AMOUNT, "Mutate"),
        ],
        page,
    );
    add(
        Widget::Display {
            rect: R::new(600.0, 236.0, 348.0, 84.0),
            id: ui::MUTATE,
        },
        page,
    );
    group(add, R::new(20.0, 336.0, 940.0, 218.0), "BOUNCE", page);
    for (t, label) in TRACK_TITLES.iter().enumerate() {
        add(
            Widget::Toggle {
                param: BOUNCE_FROM + t,
                rect: R::new(34.0 + t as f32 * 96.0, 380.0, 86.0, 24.0),
                label,
            },
            page,
        );
    }
    add(
        Widget::Switch {
            param: BOUNCE_TO,
            rect: R::new(440.0, 380.0, 508.0, 24.0),
            label: "Into",
        },
        page,
    );
    add(
        Widget::Switch {
            param: BOUNCE_LEN,
            rect: R::new(34.0, 432.0, 914.0, 22.0),
            label: "Length",
        },
        page,
    );
    add(
        Widget::Display {
            rect: R::new(34.0, 464.0, 914.0, 82.0),
            id: ui::BOUNCE,
        },
        page,
    );
}

fn play_page(add: Add) {
    let page = PAGE_PLAY;
    group(add, R::new(20.0, 98.0, 940.0, 112.0), "PLAYING", page);
    add(
        Widget::Switch {
            param: MIDI_MODE,
            rect: R::new(34.0, 146.0, 330.0, 24.0),
            label: "MIDI",
        },
        page,
    );
    row(
        add,
        380.0,
        580.0,
        158.0,
        38.0,
        &[
            (SCALE, "Scale"),
            (ROOT, "Root"),
            (BEND_RANGE, "Bend"),
            (TEMPO, "Tempo"),
        ],
        page,
    );
    add(
        Widget::Display {
            rect: R::new(20.0, 218.0, 940.0, 336.0),
            id: ui::KEYMAP,
        },
        page,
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
        add(
            Widget::Display {
                rect: DECK_TOP_R,
                id: ui::DECK_TOP,
            },
            PAGE_DECK,
        );
        for t in 0..TRACKS {
            add(
                Widget::Display {
                    rect: strip_rect(t),
                    id: ui::DECK_STRIP + t as u32,
                },
                PAGE_DECK,
            );
        }
        add(
            Widget::Display {
                rect: DECK_MASTER_R,
                id: ui::DECK_MASTER,
            },
            PAGE_DECK,
        );
        for t in 0..TRACKS {
            track_page(&mut add, t);
        }
        master_page(&mut add);
        snap_page(&mut add);
        play_page(&mut add);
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
        logo: Some("NIRU 4T DARKNESS"),
        widgets: w,
        pages: if app { PAGES_APP } else { PAGES_PLUGIN },
        page_tabs: TABS,
        page_slot: SCOPE_PAGE,
        title_modified: app,
        widget_page: pages,
        ..Default::default()
    }
}

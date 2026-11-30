//! The editor: the layout, and the five displays NIRUBEAT draws itself:
//! the step grid, the voice column, the step strip with the play
//! position, the voice panel (the selected voice's knobs) and the
//! pattern tools. Mouse state (knob drags, painting) lives in scope slots
//! so it belongs to the instance.
//!
//! The VIEW buttons switch the area of the grid between the grid, the
//! mixer and the song view (`views`). The displays of that area (the
//! column, the lamps and the twelve rows) tile it without overlapping;
//! in the mixer and song views each of them draws its part of the view.
use crate::params::*;
use crate::samples::{EDIT_SLOT, S_SAMPLE};
use crate::seq::{self, Lane, Step, MAX_STEPS, PATTERN_COUNT, RES_NAMES};
use crate::views;
use crate::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::shared::{Gesture, Shared};
use std::sync::Mutex;

/// The whole grid (for mouse handling in grid coordinates).
pub const GRID: u32 = 0;
/// The grid's rows: one display per voice, ids ROW0 to ROW0 + 11, so
/// an edit redraws one row.
pub const ROW0: u32 = 10;
pub const PANEL: u32 = 1;
pub const STRIP: u32 = 2;
pub const TOOLS: u32 = 3;
pub const COLUMN: u32 = 4;
/// The trigger lamps, inside the column (they move while playing).
pub const LAMPS: u32 = 5;
/// GRID / MIXER / SONG.
pub const VIEW: u32 = 6;
/// MAKE KIT FROM FOLDER, next to the voice sample (0.10).
pub const KIT_BTN: u32 = 7;
pub const KIT_BTN_R: R = R::new(400.0, 594.0, 160.0, 28.0);
/// < n/N >: the selected voice's sample variants (0.10).
pub const SAMPLE_NAV: u32 = 8;
pub const SAMPLE_NAV_R: R = R::new(260.0, 594.0, 132.0, 28.0);
/// The width of the < and > buttons of `SAMPLE_NAV`.
pub const NAV_BTN: f32 = 26.0;

pub const W: f32 = 1120.0;
pub const H: f32 = 640.0;

pub const GRID_R: R = R::new(208.0, 86.0, 888.0, 288.0);
pub const STRIP_R: R = R::new(208.0, 66.0, 888.0, 18.0);
pub const COLUMN_R: R = R::new(24.0, 86.0, 176.0, 288.0);
pub const VIEW_R: R = R::new(24.0, 64.0, 176.0, 20.0);
pub const LAMPS_R: R = R::new(27.0, 88.0, 14.0, 284.0);
pub const PANEL_R: R = R::new(24.0, 398.0, 540.0, 174.0);
pub const TOOLS_R: R = R::new(592.0, 494.0, 150.0, 132.0);
pub const ROW: f32 = 24.0;

/// The rect of voice `v`'s grid row.
pub const fn row_rect(v: usize) -> R {
    R::new(GRID_R.x, GRID_R.y + v as f32 * ROW, GRID_R.w, ROW)
}

pub fn row_of(id: u32) -> Option<usize> {
    (ROW0..ROW0 + VOICES as u32)
        .contains(&id)
        .then(|| (id - ROW0) as usize)
}

/// The voice fields the panel edits with its own knobs.
pub const PANEL_KNOBS: [usize; 8] = [
    F_TUNE, F_DECAY, F_TONE, F_SNAP, F_DRIVE, F_LEVEL, F_PAN, F_ROOM,
];
/// Fields the displays edit (the rest of each voice's rows).
pub const DISPLAY_FIELDS: [usize; 11] = [
    F_TYPE, F_TUNE, F_DECAY, F_TONE, F_SNAP, F_DRIVE, F_LEVEL, F_PAN, F_ROOM, F_OUT, F_MUTE,
];

pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let mut spec = EditorSpec {
        width: W,
        height: H,
        tagline: "RITUAL DRUM MACHINE",
        widgets: vec![
            Widget::Group {
                rect: R::new(16.0, 60.0, 1088.0, 322.0),
                label: "",
            },
            Widget::Display {
                rect: STRIP_R,
                id: STRIP,
            },
            Widget::Display {
                rect: row_rect(0),
                id: ROW0,
            },
            Widget::Display {
                rect: row_rect(1),
                id: ROW0 + 1,
            },
            Widget::Display {
                rect: row_rect(2),
                id: ROW0 + 2,
            },
            Widget::Display {
                rect: row_rect(3),
                id: ROW0 + 3,
            },
            Widget::Display {
                rect: row_rect(4),
                id: ROW0 + 4,
            },
            Widget::Display {
                rect: row_rect(5),
                id: ROW0 + 5,
            },
            Widget::Display {
                rect: row_rect(6),
                id: ROW0 + 6,
            },
            Widget::Display {
                rect: row_rect(7),
                id: ROW0 + 7,
            },
            Widget::Display {
                rect: row_rect(8),
                id: ROW0 + 8,
            },
            Widget::Display {
                rect: row_rect(9),
                id: ROW0 + 9,
            },
            Widget::Display {
                rect: row_rect(10),
                id: ROW0 + 10,
            },
            Widget::Display {
                rect: row_rect(11),
                id: ROW0 + 11,
            },
            Widget::Display {
                rect: COLUMN_R,
                id: COLUMN,
            },
            Widget::Display {
                rect: LAMPS_R,
                id: LAMPS,
            },
            Widget::Display {
                rect: VIEW_R,
                id: VIEW,
            },
            Widget::Group {
                rect: R::new(16.0, 392.0, 556.0, 240.0),
                label: "",
            },
            Widget::Display {
                rect: PANEL_R,
                id: PANEL,
            },
            Widget::File {
                slot: EDIT_SLOT,
                rect: R::new(36.0, 594.0, 216.0, 28.0),
                label: "Voice sample (WAV)",
                exts: &["wav"],
                library: "beat",
                link: None,
            },
            Widget::Group {
                rect: R::new(584.0, 392.0, 272.0, 240.0),
                label: "",
            },
            Widget::Switch {
                param: PATTERN,
                rect: R::new(596.0, 418.0, 248.0, 24.0),
                label: "Pattern",
            },
            Widget::Switch {
                param: PLAY,
                rect: R::new(596.0, 464.0, 248.0, 24.0),
                label: "Play",
            },
            Widget::Display {
                rect: TOOLS_R,
                id: TOOLS,
            },
            knob(SWING, 806.0, 534.0, 34.0, "Swing"),
            knob(HUMANIZE, 806.0, 600.0, 28.0, "Human"),
            Widget::Group {
                rect: R::new(868.0, 392.0, 236.0, 240.0),
                label: "",
            },
            knob(DRIVE, 906.0, 432.0, 34.0, "Drive"),
            knob(TAPE, 986.0, 432.0, 34.0, "Tape"),
            knob(GLUE, 1066.0, 432.0, 34.0, "Glue"),
            knob(ROOM, 906.0, 506.0, 34.0, "Room"),
            knob(ROOM_DECAY, 986.0, 506.0, 34.0, "Decay"),
            knob(ROOM_DARK, 1066.0, 506.0, 34.0, "Dark"),
            knob(VELOCITY, 906.0, 580.0, 34.0, "Velocity"),
            knob(ACCENT, 986.0, 580.0, 34.0, "Accent"),
            knob(OUTPUT, 1066.0, 580.0, 34.0, "Output"),
        ],
        ..Default::default()
    };
    // The overlays of the mixer and song views, drawn last.
    for (k, o) in views::overlays().iter().enumerate() {
        spec.widgets.push(Widget::Display {
            rect: o.rect,
            id: views::OV0 + k as u32,
        });
    }
    spec.widgets.push(Widget::Display {
        rect: KIT_BTN_R,
        id: KIT_BTN,
    });
    spec.widgets.push(Widget::Display {
        rect: SAMPLE_NAV_R,
        id: SAMPLE_NAV,
    });
    spec
}

// ------------------------------------------------------------- drawing

pub(crate) fn engraved(
    c: &mut Canvas,
    x: f32,
    y: f32,
    align: Align,
    pal: &Palette,
    text: &str,
    size: f32,
) {
    let up = text.to_uppercase();
    let hi = if pal.light { Rgb::WHITE } else { Rgb::BLACK };
    c.text_spaced(Face::Sans, size, x, y + 0.8, align, hi, 0.5, &up, 1.2);
    c.text_spaced(Face::Sans, size, x, y, align, pal.label, 1.0, &up, 1.2);
}

/// A push button in the kit's style; `lit` shows it selected.
pub(crate) fn button(c: &mut Canvas, r: R, pal: &Palette, lit: bool, text: &str) {
    c.rrect(
        r.grow(0.5),
        4.0,
        Rgb::BLACK,
        if pal.light { 0.25 } else { 0.55 },
    );
    let (top, bottom) = if lit {
        (
            pal.chassis_hi.mix(pal.accent, 0.18),
            pal.chassis.mix(pal.accent, 0.14),
        )
    } else {
        (pal.chassis_hi, pal.chassis_lo)
    };
    c.gradient(r, 3.5, top, bottom);
    c.rect(
        R::new(r.x + 3.0, r.y + 1.0, r.w - 6.0, 1.0),
        Rgb::WHITE,
        if pal.light { 0.5 } else { 0.12 },
    );
    if lit {
        c.rect(
            R::new(r.x + 4.0, r.bottom() - 3.0, r.w - 8.0, 1.5),
            pal.led,
            0.9,
        );
    }
    c.text_spaced(
        Face::Sans,
        9.0,
        r.cx(),
        r.cy() - 5.5,
        Align::Center,
        if lit { pal.text } else { pal.label },
        1.0,
        text,
        0.5,
    );
}

pub(crate) fn lamp(c: &mut Canvas, x: f32, y: f32, r: f32, pal: &Palette, on: f32) {
    c.circle(x, y, r, pal.led_off, 1.0);
    if on > 0.02 {
        c.circle(x, y, r * 2.2, pal.led, 0.16 * on);
        c.circle(x, y, r, pal.led, on.min(1.0));
    }
}

/// A knob like the kit's, drawn whole (the panel shows another voice's
/// knobs when the selection changes).
#[allow(clippy::too_many_arguments)]
pub(crate) fn knob(
    c: &mut Canvas,
    x: f32,
    y: f32,
    size: f32,
    p: &ParamInfo,
    v: f32,
    label: &str,
    pal: &Palette,
    hot: bool,
) {
    let r = size * 0.5;
    engraved(c, x, y - r - 15.0, Align::Center, pal, label, 8.0);
    for k in 0..=10 {
        let a = (-135.0 + 27.0 * k as f32).to_radians();
        let rr = r + 4.0;
        c.circle(
            x + rr * a.sin(),
            y - rr * a.cos(),
            if k % 5 == 0 { 1.2 } else { 0.7 },
            pal.label,
            0.8,
        );
    }
    c.circle(x + 1.0, y + 2.0, r - 1.0, Rgb::BLACK, 0.35);
    c.disc(x, y, r - 2.0, pal.knob_hi, pal.knob.mix(Rgb::BLACK, 0.4));
    let n = p.to_normalized(v);
    let a0 = (-135.0f32).to_radians();
    let a1 = 135.0f32.to_radians();
    let av = a0 + (a1 - a0) * n;
    let from = if p.min < 0.0 && p.max > 0.0 { 0.0 } else { a0 };
    let ring = r - 3.5;
    c.arc(x, y, ring, a0, a1, Rgb::BLACK, 0.45, 3.0);
    let (lo, hi) = if av < from { (av, from) } else { (from, av) };
    c.arc(
        x,
        y,
        ring,
        lo,
        hi,
        pal.accent,
        if hot { 1.0 } else { 0.9 },
        3.0,
    );
    let cap = r * 0.7;
    c.disc(
        x,
        y,
        cap,
        pal.knob_hi.mix(Rgb::WHITE, if hot { 0.12 } else { 0.0 }),
        pal.knob,
    );
    c.ring(x, y, cap, Rgb::BLACK, 0.5, 1.0);
    let (s, co) = (av.sin(), av.cos());
    c.line(
        x + s * cap * 0.25,
        y - co * cap * 0.25,
        x + s * cap * 0.92,
        y - co * cap * 0.92,
        pal.text,
        1.0,
        2.0,
    );
    c.text(
        Face::Mono,
        8.5,
        x,
        y + r + 5.0,
        Align::Center,
        if hot { pal.accent } else { pal.label },
        1.0,
        &p.format(v),
    );
}

/// The screen behind a display.
fn screen(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(r, 4.0, Rgb::BLACK, 0.4, 1.0);
}

pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    match id {
        COLUMN => screen(c, rect, pal),
        id if row_of(id).is_some() => c.rect(rect, pal.lcd_bg, 1.0),
        PANEL => {
            c.rrect(rect, 5.0, pal.inset, 0.35);
        }
        _ => {}
    }
}

pub(crate) fn pattern_shown(shared: &Shared) -> usize {
    shared.get(PATTERN) as usize % PATTERN_COUNT
}

/// Columns the grid shows for a pattern of `len` steps.
pub fn columns(len: usize) -> usize {
    if len <= 16 {
        16
    } else {
        MAX_STEPS
    }
}

fn playing_step(shared: &Shared, pat: usize) -> Option<usize> {
    let s = shared.scope[SC_STEP].get();
    if s < 0.0 || shared.scope[SC_PLAY_PATTERN].get() as usize != pat {
        None
    } else {
        Some(s as usize)
    }
}

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(17)
}

/// The rect of a display of the grid's area (the tiles).
pub fn tile_rect(id: u32) -> Option<R> {
    match id {
        COLUMN => Some(COLUMN_R),
        LAMPS => Some(LAMPS_R),
        id => row_of(id).map(row_rect),
    }
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    if id == VIEW {
        // Once a frame: a SAVE whose name has been typed.
        crate::library::poll(shared);
    }
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ id as u64;
    let pat = pattern_shown(shared);
    let sel = seq::selected_voice(shared);
    let view = views::view(shared);
    h = mix(h, view as u64);
    if let Some(o) = views::overlay(id) {
        return views::overlay_look(o, view, shared, h);
    }
    if view != views::GRID_VIEW {
        if let Some(r) = tile_rect(id) {
            return views::look(view, r, shared, h);
        }
    }
    match id {
        VIEW => {}
        STRIP if view != views::GRID_VIEW => {
            h = views::header_look(view, shared, h);
        }
        id if row_of(id).is_some() => {
            let v = row_of(id).unwrap_or(0);
            h = mix(h, pat as u64);
            h = mix(h, (sel == v) as u64);
            h = mix(h, shared.data_get(seq::HEADER_BASE + pat) as u64);
            for k in 0..seq::PLANES {
                h = mix(h, shared.data_get(seq::plane_word(pat, v, k)) as u64);
            }
            h = mix(h, shared.get(voice_param(v, F_MUTE)) as u64);
            h = mix(h, views::solo_state(shared, v) as u64);
        }
        STRIP => {
            h = mix(h, shared.data_get(seq::HEADER_BASE + pat) as u64);
            h = mix(
                h,
                playing_step(shared, pat).map(|s| s as u64 + 1).unwrap_or(0),
            );
        }
        COLUMN => {
            h = mix(h, sel as u64);
            for v in 0..VOICES {
                h = mix(h, shared.get(voice_param(v, F_MUTE)) as u64);
                h = mix(h, views::solo_state(shared, v) as u64);
                h = mix(h, shared.get(voice_param(v, F_OUT)) as u64);
                h = mix(h, shared.scope[S_SAMPLE + v].get() as u64);
            }
        }
        LAMPS => {
            for v in 0..VOICES {
                h = mix(h, flash_level(shared, v).to_bits() as u64);
            }
        }
        PANEL => {
            h = mix(h, sel as u64);
            for f in 0..FIELDS {
                h = mix(h, shared.get(voice_param(sel, f)).to_bits() as u64);
            }
            h = mix(h, shared.scope[S_SAMPLE + sel].get() as u64);
            h = mix(h, shared.scope[SC_DRAG_PARAM].get() as u64);
        }
        TOOLS => {
            h = mix(h, shared.data_get(seq::HEADER_BASE + pat) as u64);
            h = mix(h, seq::tool(shared) as u64);
            h = mix(h, clip_full() as u64);
        }
        KIT_BTN => {
            h = mix(
                h,
                !shared.string(crate::samples::KIT_SLOT).is_empty() as u64,
            );
        }
        SAMPLE_NAV => {
            h = mix(h, sel as u64);
            for b in shared.string(sel).bytes() {
                h = mix(h, b as u64);
            }
            h = mix(h, shared.scope[S_SAMPLE + sel].get() as u64);
        }
        _ => {}
    }
    h
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let view = views::view(shared);
    if views::overlay(id).is_some() && view == views::GRID_VIEW {
        // An overlay while the grid shows: the grid under it.
        if rect.intersects(&COLUMN_R) {
            draw_column(c, COLUMN_R, shared, pal);
        }
        for v in 0..VOICES {
            if rect.intersects(&row_rect(v)) {
                draw_row(c, v, row_rect(v), shared, pal);
            }
        }
        return;
    }
    if view != views::GRID_VIEW && (tile_rect(id).is_some() || views::overlay(id).is_some()) {
        views::draw(view, c, rect, shared, pal);
        return;
    }
    match id {
        VIEW => views::draw_view_buttons(c, rect, shared, pal),
        STRIP if view != views::GRID_VIEW => views::draw_header(view, c, rect, shared, pal),
        id if row_of(id).is_some() => draw_row(c, row_of(id).unwrap_or(0), rect, shared, pal),
        STRIP => draw_strip(c, rect, shared, pal),
        COLUMN => draw_column(c, rect, shared, pal),
        LAMPS => draw_lamps(c, rect, shared, pal),
        PANEL => draw_panel(c, rect, shared, pal),
        TOOLS => draw_tools(c, rect, shared, pal),
        KIT_BTN => {
            let busy = !shared.string(crate::samples::KIT_SLOT).is_empty();
            button(
                c,
                rect,
                pal,
                busy,
                if busy {
                    "READING FOLDER"
                } else {
                    "MAKE KIT FROM FOLDER"
                },
            );
        }
        SAMPLE_NAV => draw_sample_nav(c, rect, shared, pal),
        _ => {}
    }
}

/// < 3/40 >: where the selected voice's sample is among its kind.
fn draw_sample_nav(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let v = seq::selected_voice(shared);
    let pos = crate::variants::position(shared, v);
    let on = pos.is_some_and(|(_, n)| n > 1);
    let l = R::new(rect.x, rect.y, NAV_BTN, rect.h);
    let r = R::new(rect.right() - NAV_BTN, rect.y, NAV_BTN, rect.h);
    button(c, l, pal, false, if on { "<" } else { "" });
    button(c, r, pal, false, if on { ">" } else { "" });
    let mid = R::new(
        l.right() + 2.0,
        rect.y,
        rect.w - 2.0 * NAV_BTN - 4.0,
        rect.h,
    );
    screen(c, mid, pal);
    let text = match pos {
        Some((i, n)) => format!("{i}/{n}"),
        None if shared.string(v).is_empty() => "SYNTH".into(),
        None => "-".into(),
    };
    c.text(
        Face::Mono,
        9.0,
        mid.cx(),
        mid.cy() - 5.0,
        Align::Center,
        pal.lcd_on,
        if on { 1.0 } else { 0.55 },
        &text,
    );
}

fn cell_rect(rect: R, cols: usize, v: usize, s: usize) -> R {
    let cw = rect.w / cols as f32;
    R::new(
        rect.x + s as f32 * cw + 1.5,
        rect.y + v as f32 * ROW + 2.5,
        cw - 3.0,
        ROW - 5.0,
    )
}

/// One voice's row of the grid (`rect` is the row).
fn draw_row(c: &mut Canvas, v: usize, rect: R, shared: &Shared, pal: &Palette) {
    let pat = pattern_shown(shared);
    let (len, _) = seq::header(shared, pat);
    let cols = columns(len);
    let sel = seq::selected_voice(shared);
    let cw = rect.w / cols as f32;
    let group = 4;
    // Beat columns and the selected row.
    for s in 0..cols {
        if (s / group) % 2 == 1 {
            c.rect(
                R::new(rect.x + s as f32 * cw, rect.y, cw, rect.h),
                pal.lcd_dim,
                0.10,
            );
        }
    }
    if v == sel {
        c.rect(rect, pal.lcd_on, 0.07);
    }
    let on_c = pal.lcd_on;
    {
        let lane = Lane::read(shared, pat, v);
        let muted = shared.get(voice_param(v, F_MUTE)) >= 0.5 || views::solo_state(shared, v) == 2;
        let dim = if muted { 0.4 } else { 1.0 };
        for s in 0..cols {
            let r = cell_rect(rect, cols, 0, s);
            if s >= len {
                c.rect(r, pal.lcd_dim, 0.12);
                continue;
            }
            let st = lane.get(s);
            if !st.on {
                c.rect(r, pal.lcd_dim, 0.45);
                continue;
            }
            let ch = st.chance();
            let base = if st.accent {
                on_c.mix(Rgb::WHITE, 0.3)
            } else {
                on_c
            };
            let a = if st.accent { 1.0 } else { 0.72 };
            if ch < 1.0 {
                c.rrect(r, 2.5, base, 0.25 * dim);
                let fh = (r.h * ch).max(3.0);
                c.rrect(R::new(r.x, r.bottom() - fh, r.w, fh), 2.5, base, a * dim);
            } else {
                c.rrect(r, 2.5, base, a * dim);
            }
            if st.accent {
                c.rect(
                    R::new(r.x + 2.0, r.y + 1.5, r.w - 4.0, 2.0),
                    pal.led,
                    0.95 * dim,
                );
            }
            match st.ratchet {
                1 => {
                    c.circle(r.x + 4.5, r.cy(), 2.2, pal.lcd_bg, 0.9);
                }
                2 | 3 => {
                    let k = st.ratchet as usize;
                    for i in 0..k {
                        let x = r.x + r.w * (i as f32 + 1.0) / (k as f32 + 1.0);
                        c.rect(
                            R::new(x - 0.75, r.y + 4.0, 1.5, r.h - 8.0),
                            pal.lcd_bg,
                            0.85,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

fn draw_strip(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let pat = pattern_shown(shared);
    let (len, _) = seq::header(shared, pat);
    let cols = columns(len);
    let cw = rect.w / cols as f32;
    let play = playing_step(shared, pat);
    for s in 0..cols.min(len) {
        let x = rect.x + (s as f32 + 0.5) * cw;
        if play == Some(s) {
            c.rrect(
                R::new(x - cw * 0.5 + 2.0, rect.y + 1.0, cw - 4.0, rect.h - 2.0),
                3.0,
                pal.led,
                0.85,
            );
        }
        if cols == 16 || s % 2 == 0 || play == Some(s) {
            c.text(
                Face::Mono,
                8.5,
                x,
                rect.y + 4.0,
                Align::Center,
                if play == Some(s) {
                    pal.lcd_bg
                } else if s % 4 == 0 {
                    pal.text
                } else {
                    pal.label
                },
                1.0,
                &format!("{}", s + 1),
            );
        }
    }
}

fn draw_column(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let sel = seq::selected_voice(shared);
    for v in 0..VOICES {
        let y = rect.y + v as f32 * ROW;
        if v == sel {
            c.rrect(
                R::new(rect.x + 17.0, y + 2.0, rect.w - 19.0, ROW - 4.0),
                3.0,
                pal.lcd_on,
                0.16,
            );
        }
        lamp(
            c,
            rect.x + 10.0,
            y + ROW * 0.5,
            2.6,
            pal,
            flash_level(shared, v),
        );
        let solo = views::solo_state(shared, v);
        let bright = if solo == 2 {
            0.4
        } else if v == sel {
            1.0
        } else {
            0.72
        };
        c.text(
            Face::Sans,
            11.0,
            rect.x + 19.0,
            y + 5.0,
            Align::Left,
            pal.lcd_on,
            bright,
            VOICE_NAMES[v],
        );
        // The voice's General MIDI key and its name ("36 C2").
        let key = GM_NOTE[v];
        c.text(
            Face::Mono,
            9.0,
            rect.x + 88.0,
            y + 6.5,
            Align::Left,
            pal.lcd_on,
            if v == sel { 0.95 } else { 0.7 },
            &format!("{key} {}", key_name(key)),
        );
        let sample = shared.scope[S_SAMPLE + v].get();
        let out = shared.get(voice_param(v, F_OUT)) as usize;
        let mut tag = String::new();
        if solo == 1 {
            tag.push('*');
        }
        if sample >= 0.5 {
            tag.push_str(if sample >= 1.5 { "!" } else { "S" });
        }
        if out > 0 {
            tag.push_str(&format!("{out}"));
        }
        if !tag.is_empty() {
            c.text(
                Face::Mono,
                8.0,
                rect.x + 145.0,
                y + 7.0,
                Align::Right,
                pal.accent,
                0.95,
                &tag,
            );
        }
        let m = mute_rect(rect, v);
        let muted = shared.get(voice_param(v, F_MUTE)) >= 0.5;
        c.rrect(
            m,
            3.0,
            if muted { pal.warn } else { pal.lcd_dim },
            if muted { 0.9 } else { 0.4 },
        );
        c.text(
            Face::Sans,
            8.5,
            m.cx(),
            m.y + 3.0,
            Align::Center,
            if muted { pal.lcd_bg } else { pal.lcd_on },
            1.0,
            "M",
        );
    }
}

/// A voice's trigger lamp, in a few steps so it redraws rarely.
fn flash_level(shared: &Shared, v: usize) -> f32 {
    (shared.scope[SC_FLASH + v].get() * 5.0).floor() / 5.0
}

fn draw_lamps(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    for v in 0..VOICES {
        let y = COLUMN_R.y + v as f32 * ROW + ROW * 0.5;
        lamp(c, rect.x + 7.0, y, 2.6, pal, flash_level(shared, v));
    }
}

pub(crate) fn mute_rect(rect: R, v: usize) -> R {
    R::new(
        rect.right() - 28.0,
        rect.y + v as f32 * ROW + 4.0,
        22.0,
        ROW - 8.0,
    )
}

// The voice panel's parts, relative to its rect. The type buttons run
// from after the voice name to the right edge (seven fit in a row; more
// than seven take two rows); the source and the keys are under the name.
pub(crate) fn type_rect(k: usize, n: usize) -> R {
    if n <= 7 {
        let pitch = ((PANEL_R.w - 136.0) / n.max(1) as f32).min(64.0);
        return R::new(128.0 + k as f32 * pitch, 8.0, pitch - 3.0, 22.0);
    }
    let per = n.div_ceil(2);
    let pitch = ((PANEL_R.w - 136.0) / per as f32).min(64.0);
    let (row, col) = (k / per, k % per);
    R::new(
        128.0 + col as f32 * pitch,
        4.0 + row as f32 * 19.0,
        pitch - 3.0,
        17.0,
    )
}

/// The source (SYNTH or SAMPLE) and keys line under the voice name.
pub(crate) const PANEL_INFO: R = R::new(12.0, 27.0, 112.0, 12.0);

fn knob_pos(i: usize) -> (f32, f32) {
    (36.0 + 67.0 * i as f32, 82.0)
}

const PANEL_KNOB: f32 = 38.0;

pub(crate) fn out_rect(k: usize) -> R {
    R::new(76.0 + k as f32 * 57.0, 136.0, 54.0, 22.0)
}

fn panel_label(f: usize, v: usize) -> &'static str {
    match f {
        F_TUNE => "Tune",
        F_DECAY => "Decay",
        F_TONE => "Tone",
        F_SNAP => SNAP_NAMES[v],
        F_DRIVE => "Drive",
        F_LEVEL => "Level",
        F_PAN => "Pan",
        F_ROOM => "Room",
        _ => "",
    }
}

fn draw_panel(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let v = seq::selected_voice(shared);
    let at = |r: R| R::new(rect.x + r.x, rect.y + r.y, r.w, r.h);
    c.text(
        Face::Sans,
        15.0,
        rect.x + 12.0,
        rect.y + 9.0,
        Align::Left,
        pal.text,
        1.0,
        &VOICE_NAMES[v].to_uppercase(),
    );
    let tp = voice_param(v, F_TYPE);
    let ty = shared.get(tp) as usize;
    let state = shared.scope[S_SAMPLE + v].get();
    let sample = (0.5..1.5).contains(&state);
    let n = TYPES[v].len();
    for (k, name) in TYPES[v].iter().enumerate() {
        button(
            c,
            at(type_rect(k, n)),
            pal,
            k == ty && !sample,
            &name.to_uppercase(),
        );
    }
    let src = if sample {
        "SAMPLE"
    } else if state >= 1.5 {
        // The file is missing or broken: the synth plays.
        "NO FILE"
    } else {
        "SYNTH"
    };
    let info = at(PANEL_INFO);
    c.text(
        Face::Mono,
        8.0,
        info.x,
        info.y,
        Align::Left,
        pal.accent,
        1.0,
        src,
    );
    c.text(
        Face::Mono,
        8.0,
        info.right(),
        info.y,
        Align::Right,
        pal.label,
        1.0,
        &format!(
            "{} {} / {} {}",
            GM_NOTE[v],
            key_name(GM_NOTE[v]),
            24 + v,
            key_name(24 + v as u8)
        ),
    );
    let drag = shared.scope[SC_DRAG_PARAM].get() as usize;
    for (i, f) in PANEL_KNOBS.iter().enumerate() {
        let (x, y) = knob_pos(i);
        let p = voice_param(v, *f);
        knob(
            c,
            rect.x + x,
            rect.y + y,
            PANEL_KNOB,
            &PARAMS[p],
            shared.get(p),
            panel_label(*f, v),
            pal,
            drag == p + 1,
        );
    }
    engraved(
        c,
        rect.x + 12.0,
        rect.y + 143.0,
        Align::Left,
        pal,
        "Output",
        8.0,
    );
    let out = shared.get(voice_param(v, F_OUT)) as usize;
    for (k, name) in OUTPUTS.iter().enumerate() {
        button(c, at(out_rect(k)), pal, k == out, &name.to_uppercase());
    }
    c.text(
        Face::Sans,
        8.5,
        rect.x + 76.0,
        rect.y + 160.0,
        Align::Left,
        pal.label,
        1.0,
        OUT_HINT_TEXT,
    );
}

/// Under the output buttons of the voice panel.
pub const OUT_HINT_TEXT: &str =
    "Extra outputs: 16 channels on the REAPER track, then right-click it > Build multichannel routing for output";

// The tools' parts, relative to their rect.
pub(crate) const T_MINUS: R = R::new(0.0, 0.0, 28.0, 22.0);
pub(crate) const T_PLUS: R = R::new(122.0, 0.0, 28.0, 22.0);
pub(crate) fn res_rect(k: usize) -> R {
    R::new(k as f32 * 37.5, 27.0, 36.0, 22.0)
}
pub(crate) fn tool_rect(k: usize) -> R {
    R::new(k as f32 * 50.0, 54.0, 49.0, 22.0)
}
pub(crate) fn op_rect(k: usize) -> R {
    R::new(k as f32 * 50.0, 81.0, 49.0, 22.0)
}
pub(crate) fn shift_rect(k: usize) -> R {
    R::new(k as f32 * 75.0, 108.0, 74.0, 22.0)
}
const TOOL_NAMES: [&str; 3] = ["ACCENT", "CHANCE", "RATCHET"];
const OP_NAMES: [&str; 3] = ["COPY", "PASTE", "CLEAR"];

fn draw_tools(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let at = |r: R| R::new(rect.x + r.x, rect.y + r.y, r.w, r.h);
    let pat = pattern_shown(shared);
    let (len, res) = seq::header(shared, pat);
    button(c, at(T_MINUS), pal, false, "-");
    button(c, at(T_PLUS), pal, false, "+");
    let lcd = R::new(rect.x + 31.0, rect.y, 88.0, 22.0);
    c.rrect(lcd, 3.0, pal.lcd_bg, 1.0);
    c.text(
        Face::Mono,
        9.5,
        lcd.cx(),
        lcd.y + 5.0,
        Align::Center,
        pal.lcd_on,
        1.0,
        &format!("{} {len} STEPS", PATTERNS[pat]),
    );
    for (k, name) in RES_NAMES.iter().enumerate() {
        button(c, at(res_rect(k)), pal, k == res, name);
    }
    let tool = seq::tool(shared);
    for (k, name) in TOOL_NAMES.iter().enumerate() {
        button(c, at(tool_rect(k)), pal, k == tool, name);
    }
    for (k, name) in OP_NAMES.iter().enumerate() {
        button(c, at(op_rect(k)), pal, k == 1 && clip_full(), name);
    }
    button(c, at(shift_rect(0)), pal, false, "<  SHIFT");
    button(c, at(shift_rect(1)), pal, false, "SHIFT  >");
}

// --------------------------------------------------------------- mouse

/// The copied pattern (editor thread only; shared by every instance so a
/// pattern can move between projects' instances).
static CLIP: Mutex<Option<[u32; 1 + VOICES * seq::PLANES]>> = Mutex::new(None);

fn clip_full() -> bool {
    CLIP.lock().map(|c| c.is_some()).unwrap_or(false)
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let view = views::view(shared);
    if view != views::GRID_VIEW && tile_rect(id).is_some() {
        return views::mouse(view, ev, rect.x + x, rect.y + y, shared);
    }
    match id {
        VIEW => views::view_mouse(ev, x, shared),
        GRID => grid_mouse(ev, x, y, rect, shared),
        // A row passes the mouse on in grid coordinates (a drag paints
        // across rows).
        id if row_of(id).is_some() => {
            let v = row_of(id).unwrap_or(0);
            grid_mouse(ev, x, y + v as f32 * ROW, GRID_R, shared)
        }
        COLUMN => column_mouse(ev, x, y, rect, shared),
        PANEL => panel_mouse(ev, x, y, shared),
        TOOLS => tools_mouse(ev, x, y, shared),
        KIT_BTN => match ev {
            MouseEvent::Down { button: 1, .. } => {
                crate::kitmake::request(shared);
                true
            }
            _ => false,
        },
        SAMPLE_NAV => {
            let v = seq::selected_voice(shared);
            match ev {
                MouseEvent::Down { button: 1, .. } if x < NAV_BTN => {
                    crate::variants::step(shared, v, -1)
                }
                MouseEvent::Down { button: 1, .. } if x > rect.w - NAV_BTN => {
                    crate::variants::step(shared, v, 1)
                }
                MouseEvent::Wheel { dy, .. } => {
                    crate::variants::step(shared, v, if dy > 0.0 { -1 } else { 1 })
                }
                _ => false,
            }
        }
        _ => false,
    }
}

pub(crate) fn cell_at(x: f32, y: f32, rect: R, cols: usize) -> Option<(usize, usize)> {
    if x < 0.0 || y < 0.0 || x >= rect.w || y >= rect.h {
        return None;
    }
    let v = (y / ROW) as usize;
    let s = (x / (rect.w / cols as f32)) as usize;
    (v < VOICES && s < cols).then_some((v, s))
}

fn grid_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let pat = pattern_shown(shared);
    let (len, _) = seq::header(shared, pat);
    let cols = columns(len);
    let sc = &shared.scope;
    match ev {
        MouseEvent::Down { button, shift, .. } => {
            let Some((v, s)) = cell_at(x, y, rect, cols) else {
                return false;
            };
            if s >= len {
                return true;
            }
            seq::set_ui(shared, v, seq::tool(shared));
            let mut st = seq::step(shared, pat, v, s);
            if button == 3 || (button == 1 && shift) {
                let was = st.on;
                st.on = true;
                match seq::tool(shared) {
                    0 => st.accent = !st.accent || !was,
                    1 => st.prob = if was { (st.prob + 1) % 4 } else { 1 },
                    _ => st.ratchet = if was { (st.ratchet + 1) % 4 } else { 1 },
                }
                seq::set_step(shared, pat, v, s, st);
                sc[SC_PAINT].set(0.0);
            } else if button == 1 {
                let on = !st.on;
                let st = if on {
                    Step {
                        on: true,
                        ..Default::default()
                    }
                } else {
                    Step::default()
                };
                seq::set_step(shared, pat, v, s, st);
                sc[SC_PAINT].set(if on { 1.0 } else { 2.0 });
                sc[SC_PAINT_LAST].set((v * MAX_STEPS + s) as f32);
            } else {
                return false;
            }
            true
        }
        MouseEvent::Drag => {
            let mode = sc[SC_PAINT].get() as u32;
            if mode == 0 {
                return false;
            }
            let Some((v, s)) = cell_at(x, y, rect, cols) else {
                return false;
            };
            let idx = (v * MAX_STEPS + s) as f32;
            if s >= len || sc[SC_PAINT_LAST].get() == idx {
                return false;
            }
            sc[SC_PAINT_LAST].set(idx);
            let cur = seq::step(shared, pat, v, s);
            if mode == 1 && !cur.on {
                seq::set_step(
                    shared,
                    pat,
                    v,
                    s,
                    Step {
                        on: true,
                        ..Default::default()
                    },
                );
            } else if mode == 2 && cur.on {
                seq::set_step(shared, pat, v, s, Step::default());
            }
            true
        }
        MouseEvent::Up => {
            sc[SC_PAINT].set(0.0);
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            // The wheel sets the chance of a step that is on.
            let Some((v, s)) = cell_at(x, y, rect, cols) else {
                return false;
            };
            let mut st = seq::step(shared, pat, v, s);
            if !st.on {
                return false;
            }
            st.prob = if dy > 0.0 {
                st.prob.saturating_sub(1)
            } else {
                (st.prob + 1).min(3)
            };
            seq::set_step(shared, pat, v, s, st);
            true
        }
        MouseEvent::Move => false,
    }
}

fn column_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    match ev {
        MouseEvent::Down { button, .. } => {
            let v = (y / ROW) as usize;
            if v >= VOICES {
                return false;
            }
            let m = mute_rect(R::new(0.0, 0.0, rect.w, rect.h), v);
            if m.contains(x, y) {
                let p = voice_param(v, F_MUTE);
                let now = if shared.get(p) >= 0.5 { 0.0 } else { 1.0 };
                shared.edit(p, now, Gesture::Single);
                return true;
            }
            seq::set_ui(shared, v, seq::tool(shared));
            if button == 1 {
                shared.scope[SC_AUDITION].set(v as f32 + 1.0);
            }
            true
        }
        MouseEvent::Wheel { dy, .. } => {
            let sel = seq::selected_voice(shared) as i32 + if dy > 0.0 { -1 } else { 1 };
            seq::set_ui(
                shared,
                sel.clamp(0, VOICES as i32 - 1) as usize,
                seq::tool(shared),
            );
            true
        }
        _ => false,
    }
}

pub(crate) fn knob_at(x: f32, y: f32) -> Option<usize> {
    (0..PANEL_KNOBS.len()).find(|&i| {
        let (kx, ky) = knob_pos(i);
        let r = PANEL_KNOB * 0.5 + 6.0;
        (x - kx).powi(2) + (y - ky).powi(2) <= r * r
    })
}

fn panel_mouse(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let v = seq::selected_voice(shared);
    let sc = &shared.scope;
    match ev {
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            let n = TYPES[v].len();
            for k in 0..n {
                if type_rect(k, n).contains(x, y) {
                    shared.edit(voice_param(v, F_TYPE), k as f32, Gesture::Single);
                    shared.scope[SC_AUDITION].set(v as f32 + 1.0);
                    return true;
                }
            }
            for k in 0..OUTPUTS.len() {
                if out_rect(k).contains(x, y) {
                    shared.edit(voice_param(v, F_OUT), k as f32, Gesture::Single);
                    return true;
                }
            }
            if let Some(i) = knob_at(x, y) {
                let p = voice_param(v, PANEL_KNOBS[i]);
                if double || button == 3 {
                    shared.edit(p, PARAMS[p].default, Gesture::Single);
                    return true;
                }
                if button != 1 {
                    return false;
                }
                shared.edit(p, shared.get(p), Gesture::Begin);
                sc[SC_DRAG_PARAM].set(p as f32 + 1.0);
                sc[SC_DRAG_Y].set(y);
                sc[SC_DRAG_N].set(shared.normalized(p));
                sc[SC_FINE].set(if shift { 1.0 } else { 0.0 });
                return true;
            }
            false
        }
        MouseEvent::Drag => {
            let d = sc[SC_DRAG_PARAM].get() as usize;
            if d == 0 {
                return false;
            }
            let p = d - 1;
            let range = if sc[SC_FINE].get() > 0.5 {
                900.0
            } else {
                220.0
            };
            let n = (sc[SC_DRAG_N].get() + (sc[SC_DRAG_Y].get() - y) / range).clamp(0.0, 1.0);
            shared.edit(p, PARAMS[p].from_normalized(n), Gesture::Drag);
            true
        }
        MouseEvent::Up => {
            let d = sc[SC_DRAG_PARAM].get() as usize;
            if d > 0 {
                let p = d - 1;
                shared.edit(p, shared.get(p), Gesture::End);
                sc[SC_DRAG_PARAM].set(0.0);
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, shift } => {
            let Some(i) = knob_at(x, y) else {
                return false;
            };
            let p = voice_param(v, PANEL_KNOBS[i]);
            let step = if shift { 0.002 } else { 0.02 };
            let n = (shared.normalized(p) + dy.signum() * step).clamp(0.0, 1.0);
            shared.edit(p, PARAMS[p].from_normalized(n), Gesture::Single);
            true
        }
        MouseEvent::Move => false,
    }
}

fn tools_mouse(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let pat = pattern_shown(shared);
    let (len, res) = seq::header(shared, pat);
    let MouseEvent::Down { shift, .. } = ev else {
        if let MouseEvent::Wheel { dy, .. } = ev {
            if y < 24.0 {
                let l = (len as i32 + if dy > 0.0 { 1 } else { -1 }).clamp(1, MAX_STEPS as i32);
                seq::set_header(shared, pat, l as usize, res);
                return true;
            }
        }
        return false;
    };
    let by = if shift { 4 } else { 1 };
    if T_MINUS.contains(x, y) {
        seq::set_header(shared, pat, len.saturating_sub(by).max(1), res);
        return true;
    }
    if T_PLUS.contains(x, y) {
        seq::set_header(shared, pat, (len + by).min(MAX_STEPS), res);
        return true;
    }
    for k in 0..RES_NAMES.len() {
        if res_rect(k).contains(x, y) {
            seq::set_header(shared, pat, len, k);
            return true;
        }
    }
    for k in 0..3 {
        if tool_rect(k).contains(x, y) {
            seq::set_ui(shared, seq::selected_voice(shared), k);
            return true;
        }
    }
    for k in 0..3 {
        if op_rect(k).contains(x, y) {
            match k {
                0 => {
                    let mut w = [0u32; 1 + VOICES * seq::PLANES];
                    w[0] = shared.data_get(seq::HEADER_BASE + pat);
                    for v in 0..VOICES {
                        let lane = Lane::read(shared, pat, v);
                        w[1 + v * seq::PLANES..1 + (v + 1) * seq::PLANES].copy_from_slice(&lane.0);
                    }
                    if let Ok(mut c) = CLIP.lock() {
                        *c = Some(w);
                    }
                }
                1 => {
                    let w = CLIP.lock().ok().and_then(|c| *c);
                    if let Some(w) = w {
                        shared.data_set(seq::HEADER_BASE + pat, w[0]);
                        for v in 0..VOICES {
                            let mut lane = Lane::default();
                            lane.0.copy_from_slice(
                                &w[1 + v * seq::PLANES..1 + (v + 1) * seq::PLANES],
                            );
                            lane.write(shared, pat, v);
                        }
                    }
                }
                _ => {
                    for v in 0..VOICES {
                        Lane::default().write(shared, pat, v);
                    }
                }
            }
            return true;
        }
    }
    for k in 0..2 {
        if shift_rect(k).contains(x, y) {
            // Rotate every voice of the pattern by one step.
            for v in 0..VOICES {
                let lane = Lane::read(shared, pat, v);
                let mut out = Lane::default();
                for s in 0..len {
                    let to = if k == 0 {
                        (s + len - 1) % len
                    } else {
                        (s + 1) % len
                    };
                    out.set(to, lane.get(s));
                }
                out.write(shared, pat, v);
            }
            return true;
        }
    }
    false
}

/// Every parameter the editor reaches (widgets and the displays).
pub fn used_params() -> Vec<bool> {
    let mut used = vec![false; PARAMS.len()];
    for w in editor_spec().widgets {
        match w {
            Widget::Knob { param, .. }
            | Widget::Switch { param, .. }
            | Widget::Toggle { param, .. } => used[param] = true,
            _ => {}
        }
    }
    for v in 0..VOICES {
        for f in DISPLAY_FIELDS {
            used[voice_param(v, f)] = true;
        }
        // The mixer's solo buttons.
        used[solo_param(v)] = true;
    }
    // The song view's SONG MODE button.
    used[SONG] = true;
    used
}

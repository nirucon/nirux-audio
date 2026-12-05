//! The Help page (F1 or ?): every keyboard shortcut and the mouse on the
//! timeline, in two columns.
use crate::lab::widgets::{caption, ink, txt};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;

pub const ID_HELP: u32 = 22;

pub const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "EVERYWHERE",
        &[
            ("Space", "Play or stop"),
            ("B", "Before or after, at equal loudness"),
            ("Shift+B", "Leave before/after (the master as it is)"),
            ("R", "The reference track"),
            ("Ctrl+Z / Ctrl+Y", "Undo / redo (also Ctrl+Shift+Z)"),
            ("Ctrl+S", "Save the project"),
            ("Ctrl+O / Ctrl+N", "Open / new project"),
            ("Ctrl+R", "Render every deliverable"),
            ("Ctrl+1 ... Ctrl+9", "Go to a page"),
            ("F1 or ?", "This page (again: back)"),
            ("Drop files", "Mixes or a folder from a file manager"),
        ],
    ),
    (
        "LISTENING (HEARD AT ONCE, LEVEL MATCHED)",
        &[
            ("L", "Loop the loudest 15 s (Timeline: Shift+L)"),
            ("Drag the position bar", "Loop that range (kept per track)"),
            ("[ / ]", "The style before / after (same target)"),
            ("1 / 2 / 3", "Dynamic / Balanced / Loud"),
            ("Alt+1 ... Alt+4", "Variant 1 to 4"),
            ("P", "Listen through all styles in turn"),
            ("F / C", "Star what plays / compare the starred"),
            ("Hold D", "Delta: only what the master changes"),
            ("Hold O", "The original mix, level matched"),
        ],
    ),
    (
        "TEXT FIELDS",
        &[
            ("Click", "Edit in place; Shift+click selects"),
            ("Tab / Shift+Tab", "Next / previous field"),
            ("Enter / Escape", "Keep / undo the typing"),
            ("Ctrl+A, C, X, V", "Select all, copy, cut, paste"),
            ("Middle click", "Paste the selection (X primary)"),
            ("Wheel on a number", "Change it (Shift: finer)"),
        ],
    ),
    (
        "ALBUM",
        &[
            ("Up / Down", "Select a track"),
            ("Enter", "Play from the selected track"),
            ("Ctrl+C / Ctrl+V", "Copy / paste track settings"),
        ],
    ),
    (
        "TIMELINE",
        &[
            ("Home / End", "Playhead to the start / end"),
            ("Left / Right", "Nudge the selected clip (Shift: 1 s)"),
            ("Up / Down", "Previous / next clip"),
            ("S", "Split at the playhead"),
            ("M", "CD index mark at the playhead"),
            ("T", "Track start (index 1) at the playhead"),
            ("Delete", "Join the selected clip to the one before"),
            ("+ / -", "Zoom in / out; 0: the whole album"),
            ("G", "Snap on or off (CD frames, edges, grid)"),
            ("L", "Play the selected range (loop off)"),
            ("Ctrl+C / Ctrl+V", "Copy / paste settings"),
        ],
    ),
    (
        "TIMELINE MOUSE",
        &[
            ("Click the ruler", "Move the playhead; double: play"),
            ("Drag the ruler", "Select a range"),
            ("Drag a clip", "Move it and what follows (ripple)"),
            ("Drag out of the lane", "Up or down, then drop: reorder"),
            ("Drag a clip's edge", "Trim; the audio stays in place"),
            ("Drag a corner handle", "Fade in or out"),
            ("Drag the gain line", "Clip gain (Shift: fine)"),
            ("Drag a marker", "CD start, pregap or index mark"),
            ("Wheel / Shift+wheel", "Scroll / zoom"),
        ],
    ),
];

pub fn draw(c: &mut Canvas, rect: R, pal: &Palette) {
    let x0 = rect.x + 16.0;
    let col_w = (rect.w - 48.0) / 2.0;
    caption(
        c,
        x0,
        rect.y + 10.0,
        pal,
        "KEYBOARD AND MOUSE (F1 OR ? AGAIN: BACK TO THE PAGE)",
    );
    let mut col = 0usize;
    let mut y = rect.y + 34.0;
    let rows_per_col = ((rect.h - 50.0) / 15.0) as usize;
    let mut used = 0usize;
    for (title, rows) in SHORTCUTS {
        if used + rows.len() + 2 > rows_per_col && col == 0 {
            col = 1;
            y = rect.y + 34.0;
            used = 0;
        }
        let x = x0 + col as f32 * (col_w + 16.0);
        caption(c, x, y, pal, title);
        y += 15.0;
        used += 1;
        for (k, what) in rows.iter() {
            c.text(Face::Mono, 9.0, x, y, Align::Left, ink(pal), 1.0, k);
            txt(c, x + 170.0, y - 1.0, pal, 0.85, what);
            y += 15.0;
            used += 1;
        }
        y += 8.0;
        used += 1;
    }
}

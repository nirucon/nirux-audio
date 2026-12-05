//! The Master page's right panel: ASSIST (the style, the target in words
//! with its LUFS, the suggestion from the mixes, matching a reference)
//! or PRESETS (presets, snapshots, templates as in 0.13). The choice is
//! kept while the app runs.
use crate::lab::app::{app, Pending};
use crate::lab::easy_ops::describe;
use crate::lab::fields::{self, FieldId};
use crate::lab::summary::wrap;
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, ink, panel, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::easy::{Target, STYLES};
use nirumasterlab_core::params::*;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::lab::sound::ID_SOUND as ID;

const TAB_ASSIST: u32 = 101;
const TAB_PRESETS: u32 = 102;
const PREV_STYLE: u32 = 103;
const NEXT_STYLE: u32 = 104;
const TARGET: u32 = 105;
const APPLY: u32 = 106;
const REF_TRACK: u32 = 107;
const PREVIOUS: u32 = 108;
const MATCH: u32 = 109;
const CLEAR: u32 = 110;

const TAB_LISTEN: u32 = 111;

/// The side shown: 0 ASSIST, 1 LISTEN, 2 PRESETS & SNAPSHOTS.
static SIDE: AtomicUsize = AtomicUsize::new(0);

fn header(c: &mut Canvas, rect: R, pal: &Palette) -> R {
    let side = SIDE.load(Ordering::Relaxed);
    let w = (rect.w - 12.0) / 3.0;
    for (k, (label, cmd, help)) in [
        (
            "ASSIST",
            TAB_ASSIST,
            "Style, target, suggestion, reference match",
        ),
        (
            "LISTEN",
            TAB_LISTEN,
            "Listen through the styles, stars, blind, the listening log",
        ),
        (
            "PRESETS & SNAPSHOTS",
            TAB_PRESETS,
            "Presets, snapshots, templates",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        btn(
            c,
            ID,
            R::new(rect.x + k as f32 * (w + 6.0), rect.y, w, 20.0),
            pal,
            label,
            side == k,
            Act::Cmd(cmd),
            help,
        );
    }
    R::new(rect.x, rect.y + 24.0, rect.w, rect.h - 24.0)
}

pub fn draw_panel(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let body = R::new(rect.x, rect.y + 24.0, rect.w, rect.h - 24.0);
    match SIDE.load(Ordering::Relaxed) {
        2 => crate::lab::sound::draw(c, body, shared, pal),
        1 => {
            clear_hits(ID);
            crate::lab::listen_view::draw_tab(c, body, shared, pal);
        }
        _ => {
            clear_hits(ID);
            draw(c, body, shared, pal);
        }
    }
    header(c, rect, pal);
}

pub fn mouse_panel(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    if let MouseEvent::Down { button: 1, .. } = ev {
        let side = match find(ID, x, y).map(|h| h.1) {
            Some(Act::Cmd(TAB_ASSIST)) => Some(0),
            Some(Act::Cmd(TAB_LISTEN)) => Some(1),
            Some(Act::Cmd(TAB_PRESETS)) => Some(2),
            _ => None,
        };
        if let Some(k) = side {
            SIDE.store(k, Ordering::Relaxed);
            changed();
            return true;
        }
    }
    match SIDE.load(Ordering::Relaxed) {
        2 => crate::lab::sound::mouse(ev, x, y, rect, shared),
        1 => {
            let MouseEvent::Down { button: 1, .. } = ev else {
                return false;
            };
            find(ID, x, y).is_some_and(|h| crate::lab::listen_view::tab_mouse(h.1))
        }
        _ => mouse(ev, x, y, shared),
    }
}

/// Show a side of the panel (tests and the GUI smoke test).
pub fn show_side(k: usize) {
    SIDE.store(k.min(2), Ordering::Relaxed);
}

fn changed() {
    if let Some(a) = app() {
        a.changed();
    }
}

fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(a) = app() else { return };
    let x = rect.x + 8.0;
    let w = rect.w - 16.0;
    // Style and target.
    let style = a.style_now();
    let s = &STYLES[style];
    let lufs = shared.get(LOUDNESS);
    let word = s.word_of(lufs);
    let top = R::new(rect.x + 2.0, rect.y + 2.0, rect.w - 4.0, 88.0);
    panel(c, top, pal, "STYLE AND TARGET");
    btn(
        c,
        ID,
        R::new(x, top.y + 18.0, 22.0, 20.0),
        pal,
        "<",
        false,
        Act::Cmd(PREV_STYLE),
        "The style before (its preset)",
    );
    c.text(
        Face::Sans,
        11.0,
        x + 30.0,
        top.y + 21.0,
        Align::Left,
        ink(pal),
        1.0,
        s.name,
    );
    let pw = c.text_width(Face::Sans, 11.0, s.name, 0.0);
    btn(
        c,
        ID,
        R::new(x + 38.0 + pw, top.y + 18.0, 22.0, 20.0),
        pal,
        ">",
        false,
        Act::Cmd(NEXT_STYLE),
        "The next style (its preset)",
    );
    fields::field(
        c,
        ID,
        R::new(rect.right() - 98.0, top.y + 7.0, 88.0, 31.0),
        pal,
        "EXACT LUFS",
        FieldId::TargetLufs,
        &format!("{lufs:.1}"),
        "The loudness target in LUFS (typed or wheel)",
    );
    let tw = (w - 12.0) / 3.0;
    for (n, t) in Target::ALL.into_iter().enumerate() {
        let r = R::new(x + n as f32 * (tw + 6.0), top.y + 40.0, tw, 22.0);
        let label = format!("{} {:.1}", t.name().to_uppercase(), s.lufs_of(t));
        btn(
            c,
            ID,
            r,
            pal,
            &label,
            word == Some(t),
            Act::Pick(TARGET, n),
            t.help(),
        );
    }
    // The style's presets: its variants.
    crate::lab::listen_view::chips(
        c,
        ID,
        R::new(x, top.y + 66.0, w, 18.0),
        pal,
        style,
        &shared.preset_name(),
    );
    // Between songs (track or album level), one row.
    crate::lab::between::draw_assist(c, ID, R::new(x, top.bottom() + 4.0, w, 22.0), pal);
    // The suggestion, then the reference match: the match keeps room for
    // its buttons (and its line when a match is on) and the suggestion
    // takes what is left (two reasons when there is room, one at least).
    // An active match also needs its line and amount (62 px).
    let match_on = a.state().project.matched.active();
    let need = if match_on { 62.0 } else { 46.0 };
    let mid_y = top.bottom() + 30.0;
    let mid_h = (rect.bottom() - mid_y - 4.0 - need).clamp(32.0, 54.0);
    let mid = R::new(top.x, mid_y, top.w, mid_h);
    panel(c, mid, pal, "SUGGESTED FROM THE MIXES");
    match a.suggestion() {
        Some(sg) => {
            let mut y = mid.y + 18.0;
            let max = (((mid.h - 20.0) / 13.0) as usize).max(1);
            for (k, r) in sg.reasons.iter().enumerate().take(max) {
                let l = fit(c, r, 9.0, w - 72.0);
                c.text(
                    Face::Sans,
                    9.0,
                    x,
                    y,
                    Align::Left,
                    ink(pal),
                    if k == 0 { 1.0 } else { 0.7 },
                    &l,
                );
                y += 13.0;
            }
            btn(
                c,
                ID,
                R::new(mid.right() - 70.0, mid.y + 11.0, 62.0, 19.0),
                pal,
                "APPLY",
                false,
                Act::Cmd(APPLY),
                "Load it; Ctrl+Z undoes it. REF (R) plays level matched",
            );
        }
        None => {
            c.text(
                Face::Sans,
                9.0,
                x,
                mid.y + 20.0,
                Align::Left,
                ink(pal),
                0.6,
                "Waiting for the mixes to be measured",
            );
        }
    }
    // The reference match.
    let bot = R::new(
        top.x,
        mid.bottom() + 4.0,
        top.w,
        (rect.bottom() - mid.bottom() - 6.0).max(40.0),
    );
    panel(c, bot, pal, "MATCH A REFERENCE");
    let (matched, src) = {
        let st = a.state();
        (
            st.project.matched.clone(),
            st.match_ref.as_ref().map(|m| m.label.clone()),
        )
    };
    let have_ref = a.match_reference().is_some();
    let bw = (w - 18.0 - 70.0) / 3.0;
    let by = bot.y + 16.0;
    btn(
        c,
        ID,
        R::new(x, by, bw, 20.0),
        pal,
        "REF TRACK...",
        false,
        Act::Cmd(REF_TRACK),
        "A reference track (also on the Album page)",
    );
    btn(
        c,
        ID,
        R::new(x + bw + 6.0, by, bw, 20.0),
        pal,
        "PREVIOUS ALBUM...",
        false,
        Act::Cmd(PREVIOUS),
        "A folder of masters or a .nmlab project",
    );
    btn(
        c,
        ID,
        R::new(x + 2.0 * (bw + 6.0), by, bw, 20.0),
        pal,
        "MATCH",
        matched.active(),
        Act::Cmd(MATCH),
        "Match its tone and loudness",
    );
    btn(
        c,
        ID,
        R::new(bot.right() - 70.0, by, 62.0, 20.0),
        pal,
        "CLEAR",
        false,
        Act::Cmd(CLEAR),
        "Take the match off",
    );
    let ay = by + 23.0;
    let label = if matched.gains.is_empty() {
        match (&src, have_ref) {
            (Some(l), _) => format!("Ready: {l}"),
            (None, true) => "Ready: the album's reference track".into(),
            _ => "Choose a reference track or your previous album".into(),
        }
    } else {
        let name = std::path::Path::new(&matched.source)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        format!("{name}: {}", describe(&matched.gains))
    };
    let lines = wrap(c, &label, 9.0, w - 130.0);
    // As many lines as the panel holds (one on a small window).
    // (None when the panel only holds its buttons: the buttons say it.)
    let fits = (((bot.bottom() - ay - 2.0) / 13.0).floor().max(0.0) as usize).min(2);
    for (k, l) in lines.iter().take(fits).enumerate() {
        let y = ay + k as f32 * 13.0;
        c.text(Face::Sans, 9.0, x, y, Align::Left, ink(pal), 0.85, l);
    }
    if !matched.gains.is_empty() && fits > 0 {
        caption(c, bot.right() - 122.0, ay + 4.0, pal, "AMOUNT %");
        fields::field(
            c,
            ID,
            R::new(bot.right() - 68.0, ay - 2.0, 60.0, 18.0),
            pal,
            "",
            FieldId::MatchAmount,
            &format!("{:.0}", matched.amount * 100.0),
            "How far toward the reference (tone and loudness)",
        );
    }
}

fn mouse(ev: MouseEvent, x: f32, y: f32, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(ID, x, y) else {
        return false;
    };
    if crate::lab::between::assist_click(a, act) {
        a.changed();
        return true;
    }
    if crate::lab::listen_view::chip_click(act) {
        return true;
    }
    match act {
        // The style before or after (in the listed order), heard at
        // once, mix adapted, at the same target word.
        Act::Cmd(PREV_STYLE) => a.step_style(-1),
        Act::Cmd(NEXT_STYLE) => a.step_style(1),
        Act::Pick(TARGET, n) => a.audition_target(Target::ALL[n.min(2)], false),
        Act::Cmd(APPLY) => {
            if let Some(s) = a.suggestion() {
                a.apply_suggestion(&s);
            }
        }
        Act::Cmd(REF_TRACK) => {
            crate::lab::views::command(a, crate::lab::views::Cmd::AddRef, shared)
        }
        Act::Cmd(PREVIOUS) => {
            let mut exts: Vec<&str> = nirumasterlab_core::decode::EXTS.to_vec();
            exts.push(nirumasterlab_core::project::EXT);
            a.browse(
                Pending::MatchSource,
                "Your previous album: a folder of masters or a project",
                &exts,
                true,
                "match",
            );
        }
        Act::Cmd(MATCH) => {
            let amt = {
                let m = &a.state().project.matched;
                if m.gains.is_empty() {
                    1.0
                } else {
                    m.amount
                }
            };
            a.match_now(amt);
        }
        Act::Cmd(CLEAR) => a.clear_match(),
        _ => return false,
    }
    a.changed();
    true
}

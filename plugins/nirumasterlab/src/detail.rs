//! The detail layer (0.15): an ON switch on every stage, band solo
//! ("listen"), the Bands page (the EQ curve, the multiband's bands, the
//! M/S EQ), the Output page (the chain at a glance, the limiter's
//! character, dither, punch) and the live analysis. The plugin and the
//! app share it: the plugin shows the pages as its own tabs, the app as
//! Advanced's sub-pages.
//!
//! Solo is listening only: it lives in a display slot
//! (`ui::scope::SOLO`), never in a parameter, so it is never saved,
//! never rendered and never part of a measurement.
use crate::lab::widgets::{btn, clear_hits, find, Act};
use crate::ui::{self, scope};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::gui::Widget;
use niruaudio::shared::Shared;
use nirumasterlab_core::solo as listen;
use nirumasterlab_core::params::*;

/// Display ids (clear of the app's own, which count up from 10).
pub const ID_CURVE: u32 = 100;
pub const ID_ANALYSIS: u32 = 101;
pub const ID_ANALYSIS_SIDE: u32 = 102;
pub const ID_SUBTABS: u32 = 103;
pub const ID_NOTES: u32 = 104;
/// A solo button: this plus the `listen` code.
pub const ID_SOLO: u32 = 110;

/// Whether a display id is the detail layer's.
pub fn owns(id: u32) -> bool {
    (ID_CURVE..=ID_NOTES).contains(&id) || (ID_SOLO..ID_SOLO + listen::COUNT).contains(&id)
}

// ---------------------------------------------------------------- solo

/// The band soloed now (`listen` codes).
pub fn solo(shared: &Shared) -> u32 {
    ui::slot(shared, scope::SOLO).max(0.0) as u32
}

pub fn set_solo(shared: &Shared, code: u32) {
    if let Some(a) = shared.scope.get(scope::SOLO) {
        a.set(code.min(listen::COUNT - 1) as f32);
    }
}

/// Solo `code`, or nothing when it already is (one band at a time).
pub fn toggle_solo(shared: &Shared, code: u32) {
    set_solo(shared, if solo(shared) == code { 0 } else { code });
}

// ---------------------------------------------------------------- widgets

fn toggle(param: usize, x: f32, y: f32, w: f32, label: &'static str) -> Widget {
    Widget::Toggle {
        param,
        rect: R::new(x, y, w, 18.0),
        label,
    }
}

fn knob(param: usize, x: f32, y: f32, label: &'static str) -> Widget {
    Widget::Knob {
        param,
        x,
        y,
        size: 34.0,
        label,
    }
}

fn group(x: f32, y: f32, w: f32, h: f32, label: &'static str) -> Widget {
    Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    }
}

fn disp(id: u32, x: f32, y: f32, w: f32, h: f32) -> Widget {
    Widget::Display {
        rect: R::new(x, y, w, h),
        id,
    }
}

/// The ON switches in the Advanced page's group headers (its groups are
/// at (ox, oy), as `advanced_widgets` places them).
pub fn advanced_switches(ox: f32, oy: f32) -> Vec<Widget> {
    let x = |v: f32| ox + v;
    let y = |v: f32| oy + v;
    vec![
        // Level: the soft clip and the limiter.
        toggle(CLIP_ON, x(170.0), y(5.0), 70.0, "Clip"),
        toggle(LIMITER_ON, x(246.0), y(5.0), 78.0, "Limiter"),
        // EQ.
        toggle(EQ_ON, x(878.0), y(5.0), 64.0, "On"),
        // Dynamics: the dynamic EQ, the multiband, the glue.
        toggle(DYN_ON, x(330.0), y(163.0), 86.0, "Dyn EQ"),
        toggle(MB_ON, x(422.0), y(163.0), 96.0, "Multiband"),
        toggle(GLUE_ON, x(524.0), y(163.0), 80.0, "Glue"),
        // Stereo.
        toggle(WIDTH_ON, x(868.0), y(163.0), 74.0, "Width"),
        // Colour.
        toggle(COLOUR_ON, x(782.0), y(321.0), 80.0, "Colour"),
        toggle(TAPE_ON, x(868.0), y(321.0), 74.0, "Tape"),
    ]
}

/// The Bands page from (ox, oy): 948 by 444.
pub fn bands_widgets(ox: f32, oy: f32) -> Vec<Widget> {
    let x = |v: f32| ox + v;
    let y = |v: f32| oy + v;
    let mut w = vec![disp(ID_CURVE, x(0.0), y(0.0), 948.0, 136.0)];
    // The multiband: crossovers and the amount, then a group per band.
    let gy = 144.0;
    w.push(group(x(0.0), y(gy), 178.0, 148.0, "Multiband"));
    w.push(toggle(MB_ON, x(104.0), y(gy + 5.0), 66.0, "On"));
    w.push(knob(MB_AMOUNT, x(34.0), y(gy + 62.0), "Amount"));
    w.push(knob(MB_XLOW, x(89.0), y(gy + 62.0), "X low"));
    w.push(knob(MB_XHIGH, x(144.0), y(gy + 62.0), "X high"));
    for (b, (name, code)) in [
        ("Low band", listen::MB_LOW),
        ("Mid band", listen::MB_MID),
        ("High band", listen::MB_HIGH),
    ]
    .into_iter()
    .enumerate()
    {
        let bx = 186.0 + 254.0 * b as f32;
        w.push(group(x(bx), y(gy), 246.0, 148.0, name));
        let p = MB_BANDS[b];
        for (i, (o, n)) in [
            (B_THR, "Thr"),
            (B_RATIO, "Ratio"),
            (B_ATTACK, "Attack"),
            (B_RELEASE, "Release"),
            (B_GAIN, "Gain"),
        ]
        .into_iter()
        .enumerate()
        {
            w.push(knob(p + o, x(bx + 27.0 + 48.0 * i as f32), y(gy + 62.0), n));
        }
        w.push(disp(
            ID_SOLO + code,
            x(bx + 246.0 - 74.0),
            y(gy + 5.0),
            66.0,
            18.0,
        ));
    }
    // The M/S EQ: the mid, then the side with its low cut and the
    // de-esser's channel.
    let my = 300.0;
    let names = [
        (M_LOW_HZ, "Low Hz"),
        (M_LOW, "Low"),
        (M_BELL_HZ, "Bell Hz"),
        (M_BELL, "Bell"),
        (M_HIGH_HZ, "High Hz"),
        (M_HIGH, "High"),
    ];
    w.push(group(
        x(0.0),
        y(my),
        420.0,
        144.0,
        "M/S EQ: mid (the centre)",
    ));
    w.push(toggle(MS_ON, x(332.0), y(my + 5.0), 80.0, "M/S EQ"));
    for (i, (o, n)) in names.into_iter().enumerate() {
        w.push(knob(MS_MID + o, x(36.0 + 66.0 * i as f32), y(my + 58.0), n));
    }
    for (k, code) in [listen::MID_LOW, listen::MID_BELL, listen::MID_HIGH]
        .into_iter()
        .enumerate()
    {
        w.push(disp(
            ID_SOLO + code,
            x(36.0 + 132.0 * k as f32),
            y(my + 112.0),
            66.0,
            20.0,
        ));
    }
    w.push(group(
        x(428.0),
        y(my),
        520.0,
        144.0,
        "M/S EQ: side (the width)",
    ));
    w.push(knob(SIDE_CUT, x(462.0), y(my + 58.0), "Low cut"));
    for (i, (o, n)) in names.into_iter().enumerate() {
        w.push(knob(
            MS_SIDE + o,
            x(526.0 + 66.0 * i as f32),
            y(my + 58.0),
            n,
        ));
    }
    for (k, code) in [listen::SIDE_LOW, listen::SIDE_BELL, listen::SIDE_HIGH]
        .into_iter()
        .enumerate()
    {
        w.push(disp(
            ID_SOLO + code,
            x(526.0 + 132.0 * k as f32),
            y(my + 112.0),
            66.0,
            20.0,
        ));
    }
    w
}

/// The Output page from (ox, oy): 948 by 444.
pub fn output_widgets(ox: f32, oy: f32) -> Vec<Widget> {
    let x = |v: f32| ox + v;
    let y = |v: f32| oy + v;
    let mut w = vec![group(
        x(0.0),
        y(0.0),
        948.0,
        64.0,
        "Chain: every stage on or off, in signal order",
    )];
    let n = STAGE_SWITCHES.len() as f32;
    let step = (948.0 - 24.0) / n;
    for (k, (p, name)) in STAGE_SWITCHES.iter().enumerate() {
        w.push(Widget::Toggle {
            param: *p,
            rect: R::new(x(12.0 + step * k as f32), y(30.0), step - 6.0, 22.0),
            label: name,
        });
    }
    // The limiter: its character and look-ahead (and the ceiling and
    // release, also on Advanced).
    w.push(group(x(0.0), y(72.0), 470.0, 148.0, "Limiter"));
    w.push(toggle(LIMITER_ON, x(384.0), y(77.0), 78.0, "On"));
    for (i, (p, n)) in [
        (CEILING, "Ceiling"),
        (LIM_RELEASE, "Release"),
        (LIM_LOOKAHEAD, "Look-ahead"),
    ]
    .into_iter()
    .enumerate()
    {
        w.push(knob(p, x(48.0 + 72.0 * i as f32), y(72.0 + 62.0), n));
    }
    w.push(Widget::Switch {
        param: LIM_CHARACTER,
        rect: R::new(x(14.0), y(72.0 + 114.0), 442.0, 24.0),
        label: "Character",
    });
    // Dither: the kind and the noise shaping curve.
    w.push(group(x(0.0), y(228.0), 470.0, 148.0, "Dither (on export)"));
    w.push(Widget::Switch {
        param: DITHER,
        rect: R::new(x(14.0), y(228.0 + 52.0), 442.0, 24.0),
        label: "Dither",
    });
    w.push(Widget::Switch {
        param: DITHER_SHAPE,
        rect: R::new(x(14.0), y(228.0 + 110.0), 442.0, 24.0),
        label: "Noise shaping curve (Shaped, 16 and 24 bit)",
    });
    // Punch: the attack of each hit lifted (after the glue).
    w.push(group(
        x(478.0),
        y(72.0),
        470.0,
        148.0,
        "Punch (after the glue)",
    ));
    w.push(knob(PUNCH, x(530.0), y(72.0 + 62.0), "Punch"));
    w.push(Widget::Switch {
        param: PUNCH_SPEED,
        rect: R::new(x(600.0), y(72.0 + 56.0), 330.0, 24.0),
        label: "Speed",
    });
    w.push(disp(ID_NOTES, x(478.0), y(228.0), 470.0, 216.0));
    w
}

// ---------------------------------------------------------------- displays

fn ink(pal: &Palette) -> niruaudio::gui::theme::Rgb {
    pal.lcd_on
}

fn caption(c: &mut Canvas, x: f32, y: f32, pal: &Palette, a: f32, text: &str) {
    c.text_spaced(Face::Sans, 7.5, x, y, Align::Left, ink(pal), a, text, 0.6);
}

/// The stages switched off now (names).
pub fn bypassed(shared: &Shared) -> Vec<&'static str> {
    STAGE_SWITCHES
        .iter()
        .filter(|(p, _)| PARAMS[*p].default >= 0.5 && shared.get(*p) < 0.5)
        .map(|(_, n)| *n)
        .collect()
}

/// Lines for the notes panel and the live checks: (level 0 pass,
/// 1 warn, 2 fail, 3 info; text).
pub fn notes(shared: &Shared) -> Vec<(u8, String)> {
    let mut v = Vec::new();
    if shared.get(LIMITER_ON) < 0.5 {
        v.push((
            2,
            "Limiter off: peaks are not held under the ceiling (only at 0 dBFS). Renders will fail the true peak check.".into(),
        ));
    }
    let off: Vec<&str> = bypassed(shared)
        .into_iter()
        .filter(|n| *n != "Limiter")
        .collect();
    if !off.is_empty() {
        v.push((1, format!("Switched off: {}", off.join(", "))));
    }
    let s = solo(shared);
    if s != listen::NONE {
        v.push((
            3,
            format!(
                "Solo: {} (listening only; click it again to hear everything)",
                listen::name(s).1.to_lowercase()
            ),
        ));
    }
    v
}

/// Dither only once: where the master could be quantised twice.
pub fn dither_notes(shared: &Shared) -> Vec<(u8, String)> {
    let mut v = Vec::new();
    let dither = shared.get(DITHER).round() as usize;
    let Some(a) = crate::lab::app::app() else {
        v.push((
            3,
            "Dither only once: this plugin dithers only its CD preview, never its output. Dither once, at the end of the DAW's export, and nothing after it.".into(),
        ));
        return v;
    };
    // Read what is needed and let the state go at once.
    let (post, bits16, digital) = {
        let st = a.state();
        let p = &st.project;
        (
            p.inserts.iter().filter(|i| i.post && !i.bypass).count(),
            p.deliver.digital_bits <= 16,
            p.deliver.digital,
        )
    };
    if post > 0 && dither != 1 {
        v.push((
            1,
            format!(
                "Dither only once: {post} plugin insert{} after the master. If one of them dithers too, switch its dither off (NIRUMASTERLAB dithers last, on export).",
                if post == 1 { "" } else { "s" }
            ),
        ));
    }
    if dither == 1 && digital && bits16 {
        v.push((
            1,
            "Dither is Off with 16-bit files: quiet fades and reverb tails can turn grainy. Auto or Shaped is safer.".into(),
        ));
    }
    v.push((
        3,
        "Every file is dithered once, from the 32-bit master, at its own word length. Do not dither a file again (a 16-bit file into another tool, or a DAW's export dither on top).".into(),
    ));
    v
}

fn notes_draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    ui::glass(c, rect, pal);
    caption(c, rect.x + 12.0, rect.y + 10.0, pal, 0.75, "NOTES");
    let mut y = rect.y + 30.0;
    let mut lines = notes(shared);
    lines.extend(dither_notes(shared));
    if lines.is_empty() {
        c.text(
            Face::Sans,
            9.5,
            rect.x + 12.0,
            y,
            Align::Left,
            ink(pal),
            0.7,
            "Every stage is on; nothing soloed.",
        );
    }
    for (lvl, t) in lines {
        let col = match lvl {
            2 => pal.warn,
            _ => ink(pal),
        };
        for line in wrap(c, &t, rect.w - 24.0) {
            c.text(
                Face::Sans,
                9.5,
                rect.x + 12.0,
                y,
                Align::Left,
                col,
                0.95,
                &line,
            );
            y += 14.0;
        }
        y += 6.0;
    }
}

/// Words wrapped to a width.
pub fn wrap(c: &mut Canvas, text: &str, w: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let t = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if !cur.is_empty() && c.text_width(Face::Sans, 9.5, &t, 0.0) > w {
            out.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = t;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn solo_draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(id);
    let code = id - ID_SOLO;
    let (label, help) = listen::name(code);
    btn(
        c,
        id,
        rect,
        pal,
        label,
        solo(shared) == code,
        Act::Pick(1, code as usize),
        help,
    );
}

/// The app's sub-page row on Advanced: Advanced, Bands, Output.
pub const SUBPAGES: [(&str, &str); 3] = [
    ("ADVANCED", "Level, EQ, dynamics, stereo, colour"),
    ("BANDS", "The EQ curve, the multiband's bands, the M/S EQ"),
    (
        "OUTPUT",
        "The chain on and off, limiter character, dither, punch",
    ),
];

/// The app pages of the sub-page row (Advanced is the app's page 3).
pub const APP_SUBPAGES: [usize; 3] = [3, 12, 13];

/// The app's tab a page belongs to (Bands and Output are Advanced's).
pub fn tab_page(page: usize) -> usize {
    if APP_SUBPAGES[1..].contains(&page) {
        APP_SUBPAGES[0]
    } else {
        page
    }
}

/// The sub-page shown (an index of `SUBPAGES`), from the app's page.
pub fn subpage(shared: &Shared) -> usize {
    let p = ui::slot(shared, scope::PAGE).max(0.0) as usize;
    APP_SUBPAGES.iter().position(|x| *x == p).unwrap_or(0)
}

fn subtabs_draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_SUBTABS);
    let cur = subpage(shared);
    let mut x = rect.x;
    for (k, (name, help)) in SUBPAGES.iter().enumerate() {
        let w = 110.0;
        btn(
            c,
            ID_SUBTABS,
            R::new(x, rect.y, w, rect.h),
            pal,
            name,
            k == cur,
            Act::Pick(2, k),
            help,
        );
        x += w + 4.0;
    }
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        ID_NOTES => notes_draw(c, rect, shared, pal),
        ID_SUBTABS => subtabs_draw(c, rect, shared, pal),
        ID_CURVE => crate::curve::draw(c, rect, shared, pal),
        ID_ANALYSIS | ID_ANALYSIS_SIDE => crate::analysis_view::draw(c, rect, shared, pal, true),
        _ if id >= ID_SOLO => solo_draw(id, c, rect, shared, pal),
        _ => {}
    }
}

pub fn background(id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    match id {
        ID_CURVE => crate::curve::background(c, rect, pal),
        _ => {
            let _ = (c, rect, pal);
        }
    }
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let solo = solo(shared) as u64;
    let switches = STAGE_SWITCHES
        .iter()
        .enumerate()
        .fold(0u64, |m, (k, (p, _))| {
            m | ((shared.get(*p) >= 0.5) as u64) << k
        });
    match id {
        ID_CURVE => crate::curve::look(shared) ^ solo << 56,
        ID_SUBTABS => subpage(shared) as u64 | 0x5ab0_0000,
        ID_ANALYSIS | ID_ANALYSIS_SIDE => crate::analysis_view::look(shared) ^ id as u64,
        _ => {
            let d = (shared.get(DITHER) as u64) << 8 | shared.get(DITHER_SHAPE) as u64;
            (solo << 40 | switches << 20 | id as u64 | d << 50) ^ crate::lab::views::look_base()
        }
    }
}

/// Mouse on a detail display; `x`, `y` relative to `rect`.
pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(id, x + rect.x, y + rect.y) else {
        return false;
    };
    match act {
        Act::Pick(1, code) => {
            toggle_solo(shared, code as u32);
            true
        }
        Act::Pick(2, k) => {
            if let Some(a) = shared.scope.get(scope::PAGE) {
                a.set(APP_SUBPAGES[k.min(2)] as f32);
            }
            true
        }
        _ => false,
    }
}

/// Hover help; `x`, `y` relative to `rect`.
pub fn help(id: u32, x: f32, y: f32, rect: R) -> Option<String> {
    if id == ID_ANALYSIS || id == ID_ANALYSIS_SIDE {
        return Some(crate::analysis_view::help());
    }
    find(id, x + rect.x, y + rect.y)
        .map(|(_, _, h)| h.to_string())
        .filter(|h| !h.is_empty())
}

/// A solo chip drawn inside another display (its clicks come back to
/// `mouse` as solo picks).
pub fn solo_chip(c: &mut Canvas, id: u32, r: R, pal: &Palette, shared: &Shared, code: u32) {
    let (label, help) = listen::name(code);
    btn(
        c,
        id,
        r,
        pal,
        label,
        solo(shared) == code,
        Act::Pick(1, code as usize),
        help,
    );
}

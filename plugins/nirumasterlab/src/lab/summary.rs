//! "Ready to release": the summary bar on every page (a light per
//! deliverable and one for the mixes coming in, the bundle, RENDER) and
//! the Ready page behind it (every warning with what to do and a FIX
//! button where one exists; the mix input check with how to render from
//! REAPER; PROBLEM SPOTS, `spots_view`).
use crate::lab::app::app;
use crate::lab::spots_view;
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, hit, ink, Act};
use crate::lab::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use nirumasterlab_core::checks::Level;
use nirumasterlab_core::easy::Bundle;
use nirumasterlab_core::readiness::{Issue, REAPER_HELP};
use std::sync::atomic::Ordering;

pub const ID_SUMMARY: u32 = 24;
pub const ID_READY: u32 = 25;

const LIGHT: u32 = 1;
const RENDER: u32 = 2;
pub const FIX: u32 = 3;
const CANCEL: u32 = 4;
const OPEN: u32 = 5;
const MIXES: u32 = 6;
/// 0.60: the PROBLEM SPOTS entry, a place of an issue, a fix for places.
const SPOTS: u32 = 7;
const PLACE: u32 = 8;
const PLACE_FIX: u32 = 9;

/// Green, amber and red lights.
pub const GREEN: Rgb = Rgb(112, 196, 96);
pub const RED: Rgb = Rgb(226, 86, 64);

pub fn colour(l: Level) -> Rgb {
    match l {
        Level::Pass | Level::Info => GREEN,
        Level::Warn => crate::lab::views::AMBER,
        Level::Fail => RED,
    }
}

fn word(l: Level) -> &'static str {
    match l {
        Level::Pass | Level::Info => "OK",
        Level::Warn => "CHECK",
        Level::Fail => "FIX",
    }
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut k = crate::lab::views::look_base() ^ (id as u64).rotate_left(50);
    k ^= shared.generation().rotate_left(33);
    k ^= shared.drag_over.load(Ordering::Relaxed) as u64 * 0x5151;
    k ^= (page(shared) as u64) << 56;
    k
}

/// A lamp with a ring.
pub fn lamp(c: &mut Canvas, x: f32, y: f32, col: Rgb) {
    c.circle(x, y, 5.0, Rgb::BLACK, 0.45);
    c.circle(x, y, 4.0, col, 1.0);
    c.circle(x - 1.2, y - 1.2, 1.3, Rgb(255, 255, 255), 0.35);
}

/// The worst level of the mix input check, if any issue.
fn mixes_level(a: &crate::lab::app::App) -> Option<Level> {
    a.input_issues()
        .iter()
        .flat_map(|(_, v)| v.iter().map(|i| i.level))
        .max()
}

/// "MEASURING 3/10" with an amber light; returns its width.
fn measuring_chip(
    c: &mut Canvas,
    x: f32,
    y: f32,
    h: f32,
    cy: f32,
    _pal: &Palette,
    (done, total): (usize, usize),
) -> f32 {
    let label = format!("MEASURING {done}/{total}");
    let w = c.text_width(Face::Sans, 8.0, &label, 0.6) + 26.0;
    let r = R::new(x, y, w, h);
    c.rrect(r, 3.0, Rgb::BLACK, 0.18);
    lamp(c, r.x + 9.0, cy, crate::lab::views::AMBER);
    c.text_spaced(
        Face::Sans,
        8.0,
        r.x + 18.0,
        cy - 5.0,
        Align::Left,
        crate::lab::views::AMBER,
        0.95,
        &label,
        0.6,
    );
    hit(
        ID_SUMMARY,
        r,
        Act::Cmd(MIXES + 100),
        "The masters are measured again with the settings now; the lights follow",
    );
    w
}

pub fn draw_bar(c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) {
    clear_hits(ID_SUMMARY);
    let Some(a) = app() else { return };
    let id = ID_SUMMARY;
    let y = rect.y + 2.0;
    let cy = rect.cy();
    c.text_spaced(
        Face::Sans,
        7.5,
        rect.x + 10.0,
        cy - 4.5,
        Align::Left,
        ink(pal),
        0.8,
        "READY TO RELEASE",
        0.7,
    );
    let mut x = rect.x + 122.0;
    let n = a.state().project.tracks.len();
    if n == 0 {
        c.text(
            Face::Sans,
            9.0,
            x,
            cy - 5.5,
            Align::Left,
            ink(pal),
            0.75,
            "Drop your mixes on the window, or ADD on the Start or Album page",
        );
    } else if !a.measured() {
        measuring_chip(c, x, y, rect.h - 4.0, cy, pal, a.measuring());
    } else {
        // 0.15: while the masters are measured again (the settings moved)
        // the lights still show the last measurement: say so, in amber.
        let (done, total) = a.measuring();
        if done < total {
            x += measuring_chip(c, x, y, rect.h - 4.0, cy, pal, (done, total)) + 6.0;
        }
        let st = a.readiness();
        for (k, s) in st.iter().enumerate() {
            let label = format!("{} {}", s.kind.name().to_uppercase(), word(s.level));
            let w = c.text_width(Face::Sans, 8.0, &label, 0.6) + 26.0;
            let r = R::new(x, y, w, rect.h - 4.0);
            c.rrect(r, 3.0, Rgb::BLACK, 0.18);
            lamp(c, r.x + 9.0, cy, colour(s.level));
            c.text_spaced(
                Face::Sans,
                8.0,
                r.x + 18.0,
                cy - 5.0,
                Align::Left,
                ink(pal),
                0.95,
                &label,
                0.6,
            );
            hit(id, r, Act::Pick(LIGHT, k), "Details and fixes");
            x += w + 6.0;
        }
        let ml = mixes_level(a);
        let label = match ml {
            Some(l) if l >= Level::Warn => "MIXES CHECK",
            _ => "MIXES OK",
        };
        let w = c.text_width(Face::Sans, 8.0, label, 0.6) + 26.0;
        let r = R::new(x, y, w, rect.h - 4.0);
        c.rrect(r, 3.0, Rgb::BLACK, 0.18);
        lamp(c, r.x + 9.0, cy, colour(ml.unwrap_or(Level::Pass)));
        c.text_spaced(
            Face::Sans,
            8.0,
            r.x + 18.0,
            cy - 5.0,
            Align::Left,
            ink(pal),
            0.95,
            label,
            0.6,
        );
        hit(
            id,
            r,
            Act::Cmd(MIXES),
            "The mixes coming in: limited, clipped, headroom",
        );
    }
    // Right: the bundle and RENDER.
    let rendering = a.rendering.load(Ordering::Relaxed);
    let rb = R::new(rect.right() - 96.0, y, 92.0, rect.h - 4.0);
    if rendering {
        btn(
            c,
            id,
            rb,
            pal,
            "CANCEL",
            true,
            Act::Cmd(CANCEL),
            "Stop the render",
        );
        let f = a.progress.fraction();
        let t = format!("{:.0} %  {}", f * 100.0, a.progress.stage());
        let t = fit(c, &t, 8.0, 260.0);
        c.text(
            Face::Sans,
            8.0,
            rb.x - 8.0,
            cy - 5.0,
            Align::Right,
            ink(pal),
            0.85,
            &t,
        );
    } else {
        btn(
            c,
            id,
            rb,
            pal,
            "RENDER ALL",
            false,
            Act::Cmd(RENDER),
            "Render every deliverable (Ctrl+R)",
        );
        let d = a.state().project.deliver.clone();
        let bundle = Bundle::detect(&d)
            .map(|b| b.name().to_uppercase())
            .unwrap_or_else(|| "YOUR OWN SET".into());
        let dir = a.masters_dir();
        let home = std::env::var("HOME").unwrap_or_default();
        let mut shown = dir.to_string_lossy().to_string();
        if !home.is_empty() && shown.starts_with(&home) {
            shown = format!("~{}", &shown[home.len()..]);
        }
        let t = fit(
            c,
            &format!("{bundle}  >  {shown}"),
            8.0,
            (rb.x - x - 20.0).max(40.0),
        );
        c.text(
            Face::Sans,
            8.0,
            rb.x - 8.0,
            cy - 5.0,
            Align::Right,
            ink(pal),
            0.7,
            &t,
        );
        let tw = c.text_width(Face::Sans, 8.0, &t, 0.0);
        hit(
            id,
            R::new(rb.x - 8.0 - tw, y, tw, rect.h - 4.0),
            Act::Cmd(OPEN),
            "Deliverables (Deliver page)",
        );
    }
}

/// Word wrap to a width.
pub fn wrap(c: &mut Canvas, text: &str, size: f32, w: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let next = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if c.text_width(Face::Sans, size, &next, 0.0) > w && !line.is_empty() {
            out.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = next;
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// The issues shown on the Ready page for the selected entry.
fn selected_issues(a: &crate::lab::app::App) -> (String, Vec<Issue>) {
    let st = a.readiness();
    let k = a.state().ready_kind;
    if k < st.len() {
        return (st[k].kind.name().to_string(), st[k].issues.clone());
    }
    let names: Vec<String> = a.state().project.tracks.iter().map(|t| t.name()).collect();
    let mut v = Vec::new();
    for (i, issues) in a.input_issues() {
        for mut x in issues {
            x.text = format!("{}: {}", names.get(i).cloned().unwrap_or_default(), x.text);
            v.push(x);
        }
    }
    ("Mixes".into(), v)
}

pub fn draw_ready(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_READY);
    let Some(a) = app() else { return };
    let _ = shared;
    let id = ID_READY;
    let left = R::new(rect.x + 10.0, rect.y + 10.0, 260.0, rect.h - 20.0);
    caption(c, left.x, left.y, pal, "READY TO RELEASE");
    let st = if a.measured() {
        a.readiness()
    } else {
        Vec::new()
    };
    let sel = a.state().ready_kind;
    let mut y = left.y + 16.0;
    for (k, s) in st.iter().enumerate() {
        let r = R::new(left.x, y, left.w, 40.0);
        if k == sel {
            c.rrect(r, 3.0, pal.accent, 0.18);
        }
        lamp(c, r.x + 12.0, r.y + 13.0, colour(s.level));
        c.text(
            Face::Sans,
            11.0,
            r.x + 26.0,
            r.y + 6.0,
            Align::Left,
            ink(pal),
            1.0,
            &format!("{}  {}", s.kind.name(), word(s.level)),
        );
        let warn = s.issues.iter().filter(|i| i.level >= Level::Warn).count();
        let sub = format!(
            "{}{}",
            if warn == 0 {
                "every check passed".to_string()
            } else {
                format!("{warn} to look at")
            },
            if s.rendered {
                ", from the render"
            } else {
                ", before the render"
            }
        );
        c.text(
            Face::Sans,
            8.5,
            r.x + 26.0,
            r.y + 22.0,
            Align::Left,
            ink(pal),
            0.65,
            &sub,
        );
        hit(id, r, Act::Pick(LIGHT, k), "Show its checks");
        y += 44.0;
    }
    if st.is_empty() {
        c.text(
            Face::Sans,
            9.5,
            left.x,
            y,
            Align::Left,
            ink(pal),
            0.7,
            if a.state().project.tracks.is_empty() {
                "No songs yet"
            } else {
                "Measuring the masters..."
            },
        );
        y += 44.0;
    }
    // The mixes coming in.
    let r = R::new(left.x, y, left.w, 40.0);
    if sel >= st.len() && sel != spots_view::KIND {
        c.rrect(r, 3.0, pal.accent, 0.18);
    }
    let ml = mixes_level(a).unwrap_or(Level::Pass);
    lamp(c, r.x + 12.0, r.y + 13.0, colour(ml));
    c.text(
        Face::Sans,
        11.0,
        r.x + 26.0,
        r.y + 6.0,
        Align::Left,
        ink(pal),
        1.0,
        &format!("Mixes  {}", if ml >= Level::Warn { "CHECK" } else { "OK" }),
    );
    c.text(
        Face::Sans,
        8.5,
        r.x + 26.0,
        r.y + 22.0,
        Align::Left,
        ink(pal),
        0.65,
        "what came in from the mix",
    );
    hit(id, r, Act::Cmd(MIXES), "The mixes coming in");
    // 0.60: PROBLEM SPOTS.
    let r = R::new(left.x, y + 44.0, left.w, 40.0);
    if sel == spots_view::KIND {
        c.rrect(r, 3.0, pal.accent, 0.18);
    }
    let (sl, sub) = spots_view::entry(a);
    lamp(c, r.x + 12.0, r.y + 13.0, colour(sl));
    c.text(
        Face::Sans,
        11.0,
        r.x + 26.0,
        r.y + 6.0,
        Align::Left,
        ink(pal),
        1.0,
        "Problem spots",
    );
    c.text(
        Face::Sans,
        8.5,
        r.x + 26.0,
        r.y + 22.0,
        Align::Left,
        ink(pal),
        0.65,
        &sub,
    );
    hit(
        id,
        r,
        Act::Cmd(SPOTS),
        "Places in the mixes that need a decision: play, fix only there, undo",
    );
    // RENDER.
    let rb = R::new(left.x, left.bottom() - 30.0, 120.0, 26.0);
    if a.rendering.load(Ordering::Relaxed) {
        btn(
            c,
            id,
            rb,
            pal,
            "CANCEL",
            true,
            Act::Cmd(CANCEL),
            "Stop the render",
        );
    } else {
        btn(
            c,
            id,
            rb,
            pal,
            "RENDER ALL",
            false,
            Act::Cmd(RENDER),
            "Render every deliverable",
        );
    }
    // Right: the checks of the selected entry.
    let right = R::new(
        left.right() + 20.0,
        rect.y + 10.0,
        rect.right() - left.right() - 30.0,
        rect.h - 20.0,
    );
    if sel == spots_view::KIND {
        spots_view::draw(c, id, right, pal, a);
        return;
    }
    let (what, issues) = selected_issues(a);
    caption(
        c,
        right.x,
        right.y,
        pal,
        &format!("{}: WHAT TO LOOK AT", what.to_uppercase()),
    );
    let mut y = right.y + 18.0;
    let tw = right.w - 190.0;
    let shown: Vec<&Issue> = issues
        .iter()
        .filter(|i| i.level >= Level::Warn || what == "Mixes")
        .collect();
    if shown.is_empty() {
        c.text(
            Face::Sans,
            11.0,
            right.x,
            y,
            Align::Left,
            ink(pal),
            0.9,
            "Nothing to fix here.",
        );
        y += 22.0;
    }
    for (k, i) in issues.iter().enumerate() {
        if !(i.level >= Level::Warn || what == "Mixes") {
            continue;
        }
        if y > right.bottom() - 40.0 {
            break;
        }
        lamp(c, right.x + 6.0, y + 7.0, colour(i.level));
        let lines = wrap(c, &i.text, 10.0, tw);
        for (n, l) in lines.iter().take(2).enumerate() {
            c.text(
                Face::Sans,
                10.0,
                right.x + 18.0,
                y + n as f32 * 14.0,
                Align::Left,
                ink(pal),
                1.0,
                l,
            );
        }
        let mut yy = y + 14.0 * lines.len().min(2) as f32;
        let hint = match (&i.fix, i.hint.is_empty()) {
            (Some(f), true) => format!("Suggestion: {}", f.label()),
            (_, false) => i.hint.clone(),
            _ => String::new(),
        };
        if !hint.is_empty() {
            let l = fit(c, &hint, 8.5, tw);
            c.text(
                Face::Sans,
                8.5,
                right.x + 18.0,
                yy,
                Align::Left,
                ink(pal),
                0.65,
                &l,
            );
            yy += 13.0;
        }
        // 0.60: where it happens; a click loops the place.
        if !i.at.is_empty() {
            let mut cx = right.x + 18.0;
            for (n, sp) in i.at.iter().enumerate().take(6) {
                let label = nirumasterlab_core::checks::clock(sp.start);
                let w = c.text_width(Face::Mono, 8.5, &label, 0.0) + 14.0;
                if cx + w > right.x + 18.0 + tw {
                    break;
                }
                let r = R::new(cx, yy, w, 16.0);
                c.rrect(r, 3.0, crate::lab::views::AMBER, 0.22);
                c.text(
                    Face::Mono,
                    8.5,
                    r.cx(),
                    r.y + 3.0,
                    Align::Center,
                    ink(pal),
                    0.95,
                    &label,
                );
                hit(
                    id,
                    r,
                    Act::Row(PLACE, k * 100 + n),
                    "Where it happens: click to loop it (B: before and after)",
                );
                cx += w + 4.0;
            }
            if i.at.len() > 6 {
                c.text(
                    Face::Sans,
                    8.5,
                    cx,
                    yy + 3.0,
                    Align::Left,
                    ink(pal),
                    0.6,
                    &format!("+{}", i.at.len() - 6),
                );
            }
            yy += 20.0;
        }
        if i.place_fix.is_some() {
            btn(
                c,
                id,
                R::new(right.right() - 180.0, y + 24.0, 180.0, 22.0),
                pal,
                "FIX ONLY THERE",
                false,
                Act::Pick(PLACE_FIX, k),
                "Fix it only at those places (one step; Ctrl+Z undoes it)",
            );
            yy = yy.max(y + 48.0);
        }
        if let Some(f) = &i.fix {
            let label = format!("FIX: {}", f.label().to_uppercase());
            let bw = (c.text_width(Face::Sans, 8.0, &label, 0.7) + 20.0).min(180.0);
            btn(
                c,
                id,
                R::new(right.right() - bw, y - 2.0, bw, 22.0),
                pal,
                &label,
                false,
                Act::Pick(FIX, k),
                "Apply it now (heard at once; Ctrl+Z undoes it)",
            );
        }
        y = yy.max(y + 26.0) + 8.0;
    }
    if what == "Mixes" {
        y += 8.0;
        caption(c, right.x, y, pal, "HOW TO RENDER A MIX FOR MASTERING");
        y += 14.0;
        for l in wrap(c, REAPER_HELP, 9.5, right.w - 10.0) {
            c.text(Face::Sans, 9.5, right.x, y, Align::Left, ink(pal), 0.85, &l);
            y += 14.0;
        }
    }
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, _rect: R, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    if let MouseEvent::Wheel { dy, .. } = ev {
        if id == ID_READY && a.state().ready_kind == spots_view::KIND {
            spots_view::scroll(dy);
            a.changed();
            return true;
        }
        return false;
    }
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(id, x, y) else {
        return false;
    };
    if id == ID_READY && spots_view::click(a, act) {
        return true;
    }
    match act {
        Act::Cmd(SPOTS) => {
            a.state().ready_kind = spots_view::KIND;
            set_page(shared, PAGE_READY);
        }
        Act::Row(PLACE, code) => {
            let (_, issues) = selected_issues(a);
            let span = issues
                .get(code / 100)
                .and_then(|i| i.at.get(code % 100))
                .cloned();
            if let Some(sp) = span {
                match sp.in_track() {
                    Some((t, s0, s1)) => a.play_place(t, s0, s1),
                    None => a.set_loop_range(sp.start, sp.end.max(sp.start + 3.0)),
                }
            }
        }
        Act::Pick(PLACE_FIX, k) => {
            let (_, issues) = selected_issues(a);
            if let Some(f) = issues.get(k).and_then(|i| i.place_fix.clone()) {
                a.apply_fix(&f);
            }
        }
        Act::Pick(LIGHT, k) => {
            a.state().ready_kind = k;
            set_page(shared, PAGE_READY);
        }
        Act::Cmd(MIXES) => {
            a.state().ready_kind = usize::MAX;
            set_page(shared, PAGE_READY);
        }
        Act::Cmd(RENDER) => crate::lab::views::command(a, crate::lab::views::Cmd::Render, shared),
        Act::Cmd(CANCEL) => crate::lab::views::command(a, crate::lab::views::Cmd::Cancel, shared),
        Act::Cmd(OPEN) => set_page(shared, PAGE_DELIVER),
        Act::Pick(FIX, k) => {
            let (_, issues) = selected_issues(a);
            if let Some(f) = issues.get(k).and_then(|i| i.fix.clone()) {
                a.apply_fix(&f);
            }
        }
        _ => return false,
    }
    a.changed();
    true
}

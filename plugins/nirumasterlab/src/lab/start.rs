//! The Start page (0.60): five steps from mixes to files, each a plain
//! question with big controls. 1 FILES (drop or add the mixes), 2 WHAT
//! IS IT (single, EP or album, the names, where it goes), 3 TRACKS AND
//! JOINS (order, titles, gaps and crossfades), 4 SOUND (the style and
//! target the mixes suggest, "what bothers you" in plain words with a
//! level matched A/B) and 5 DELIVER (what will be made, the checks, one
//! RENDER button, the versions, the client package and the client's
//! feedback). The step buttons along the top show where you are and what
//! is left; BACK and NEXT at the bottom. Every other page stays one
//! click away for the detail; a normal job never needs them.
//!
//! The keyboard: Tab or Down to the next control, Shift+Tab or Up to the
//! one before, Enter presses it (or types in a field), Alt+Right and
//! Alt+Left (or Page Down and Page Up) go to the next step and back.
//! The rules (what each step needs, the destinations, the complaints) are
//! `nirumasterlab_core::flow`; the actions `lab/flow_ops`.
use crate::lab::app::app;
use crate::lab::fields::{self, FieldId};
use crate::lab::summary::{colour, lamp, wrap, GREEN};
use crate::lab::widgets::{btn, caption, clear_hits, controls, find, fit, hit, ink, mmss, Act};
use crate::lab::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{button, MouseEvent};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use nirumasterlab_core::checks::Level;
use nirumasterlab_core::easy::{Target, STYLES};
use nirumasterlab_core::flow::{self, Bother, Dest, Kind, Step};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const ID_START: u32 = 26;

const ADD_FILES: u32 = 1;
const ADD_FOLDER: u32 = 2;
pub const STYLE: u32 = 3;
pub const TARGET: u32 = 4;
const SKIP: u32 = 7;
const FULL: u32 = 8;
const REMOVE: u32 = 9;
/// A step's button (`Act::Pick(GOTO, step)`).
pub const GOTO: u32 = 10;
pub const NEXT: u32 = 11;
pub const BACK: u32 = 12;
/// Single, EP, album (`Pick(KIND, 0)` is "from the lengths").
pub const KIND: u32 = 13;
/// Where it goes (`Pick(DEST, index in Dest::ALL)`).
pub const DEST: u32 = 14;
const SELECT: u32 = 15;
/// A song's join (`Pick(JOIN, song * 3 + 0 gap, 1 none, 2 crossfade)`).
const JOIN: u32 = 16;
const MOVE_UP: u32 = 17;
const MOVE_DOWN: u32 = 18;
pub const MARKER: u32 = 19;
/// What bothers you (`Pick(BOTHER, index in Bother::ALL)`).
pub const BOTHER: u32 = 20;
/// The complaints' A/B (`Pick(AB, 0 A without, 1 B with)`).
pub const AB: u32 = 21;
const PLAY: u32 = 22;
/// Another page (`Pick(PAGE, page)`).
const PAGE: u32 = 23;
pub const RENDER: u32 = 24;
const CANCEL: u32 = 25;
const OPEN: u32 = 26;
/// A check's FIX (`Pick(FIXIT, k)`: the k-th fix shown).
const FIXIT: u32 = 27;
const KEEP: u32 = 28;
/// A version: hear it, go back to it, pick it for the comparison.
const HEAR: u32 = 30;
const RESTORE: u32 = 31;
const COMPARE: u32 = 32;
/// The client package (`Pick(PACKAGE, 0 MP3 320, 1 V0)`).
pub const PACKAGE: u32 = 33;
const FEEDBACK: u32 = 34;
const NOTE_PLAY: u32 = 35;
const NOTE_DONE: u32 = 36;
const SUGGEST: u32 = 38;

/// The control the keyboard is on (an index into the page's controls in
/// drawing order; `usize::MAX`: none).
static FOCUS: AtomicUsize = AtomicUsize::new(usize::MAX);

const GAP: f32 = 14.0;

/// The "left to do" colour on a button: amber, darker on a light theme.
fn warn_on(pal: &Palette) -> Rgb {
    if pal.light {
        Rgb(150, 78, 0)
    } else {
        crate::lab::views::AMBER
    }
}

/// Big plain text.
fn say(c: &mut Canvas, x: f32, y: f32, size: f32, pal: &Palette, a: f32, s: &str) {
    c.text(Face::Sans, size, x, y, Align::Left, ink(pal), a, s);
}

/// Wrapped plain text; gives the y under it.
fn para(c: &mut Canvas, x: f32, y: f32, w: f32, size: f32, pal: &Palette, a: f32, s: &str) -> f32 {
    let mut y = y;
    for l in wrap(c, s, size, w) {
        say(c, x, y, size, pal, a, &l);
        y += size + 4.0;
    }
    y
}

/// A big button: the kit's button, its label centred at `size`.
#[allow(clippy::too_many_arguments)]
fn big(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    label: &str,
    size: f32,
    lit: bool,
    act: Act,
    help: &'static str,
) {
    button(c, r, pal, false, lit);
    c.text_spaced(
        Face::Sans,
        size,
        r.cx(),
        r.cy() - size * 0.6,
        Align::Center,
        pal.text,
        1.0,
        label,
        1.0,
    );
    hit(ID_START, r, act, help);
}

/// A tick box with a label and a second line.
#[allow(clippy::too_many_arguments)]
fn tick(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    on: bool,
    label: &str,
    sub: &str,
    act: Act,
    help: &'static str,
) {
    button(c, r, pal, false, on);
    let b = R::new(r.x + 8.0, r.cy() - 7.0, 14.0, 14.0);
    if on {
        c.rrect(b, 2.0, pal.accent, 1.0);
        let mark = if pal.accent.luma() > 0.55 {
            Rgb::BLACK
        } else {
            Rgb::WHITE
        };
        c.line(
            b.x + 3.0,
            b.cy(),
            b.x + 6.0,
            b.bottom() - 3.0,
            mark,
            1.0,
            2.0,
        );
        c.line(
            b.x + 6.0,
            b.bottom() - 3.0,
            b.right() - 2.5,
            b.y + 3.0,
            mark,
            1.0,
            2.0,
        );
    } else {
        c.rrect(b, 2.0, Rgb::BLACK, 0.25);
        c.rrect_stroke(b, 2.0, pal.text, 0.6, 1.0);
    }
    let x = b.right() + 9.0;
    if sub.is_empty() {
        c.text_spaced(
            Face::Sans,
            9.5,
            x,
            r.cy() - 6.0,
            Align::Left,
            pal.text,
            1.0,
            label,
            0.6,
        );
    } else {
        c.text_spaced(
            Face::Sans,
            9.5,
            x,
            r.y + 5.0,
            Align::Left,
            pal.text,
            1.0,
            label,
            0.6,
        );
        let s = fit(c, sub, 8.0, r.right() - x - 6.0);
        c.text(
            Face::Sans,
            8.0,
            x,
            r.y + 19.0,
            Align::Left,
            pal.text,
            0.65,
            &s,
        );
    }
    hit(ID_START, r, act, help);
}

/// A short summary of a step for its button.
fn step_line(
    a: &crate::lab::app::App,
    s: Step,
    p: &nirumasterlab_core::project::Project,
) -> String {
    match s {
        Step::Files => {
            if p.tracks.is_empty() {
                return "no mixes yet".into();
            }
            // Songs, counting the ones track markers start.
            let n = p.songs().len();
            let mut files: Vec<&str> = p.tracks.iter().map(|t| t.file.as_str()).collect();
            files.sort_unstable();
            files.dedup();
            format!(
                "{n} song{}, {} file{}",
                if n == 1 { "" } else { "s" },
                files.len(),
                if files.len() == 1 { "" } else { "s" }
            )
        }
        Step::What => {
            let k = flow::kind_of(p, &a.flow_lengths());
            if p.album.title.trim().is_empty() {
                k.name().to_string()
            } else {
                format!("{}: {}", k.name(), p.album.title.trim())
            }
        }
        Step::Tracks => {
            let total: f64 = a.flow_lengths().iter().sum();
            format!("{} in all", mmss(total))
        }
        Step::Sound => {
            if p.style.trim().is_empty() {
                "no style yet".into()
            } else {
                let lufs = a.shared.get(nirumasterlab_core::params::LOUDNESS);
                format!("{}, {lufs:.1} LUFS", p.style)
            }
        }
        Step::Deliver => match p.versions.last() {
            Some(v) => format!("{} kept", v.label()),
            None => "not rendered yet".into(),
        },
    }
}

/// The page.
pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_START);
    let Some(a) = app() else { return };
    let step = a.flow_step();
    let facts = a.flow_facts();
    let p = a.state().project.clone();

    // ---- The steps along the top.
    let side = 150.0;
    let bar = R::new(
        rect.x + 10.0,
        rect.y + 8.0,
        rect.w - 20.0 - side - 10.0,
        46.0,
    );
    let bw = (bar.w - 4.0 * 8.0) / 5.0;
    for s in Step::ALL {
        let r = R::new(bar.x + s.index() as f32 * (bw + 8.0), bar.y, bw, bar.h);
        let cur = s == step;
        let done = flow::done(s, &p, &facts);
        let open = flow::can_enter(s, &p);
        button(c, r, pal, false, cur);
        let (cx, cy) = (r.x + 18.0, r.cy());
        if done {
            c.circle(cx, cy, 11.0, GREEN, 0.95);
            c.line(cx - 5.0, cy, cx - 1.5, cy + 4.0, pal.lcd_bg, 1.0, 2.2);
            c.line(cx - 1.5, cy + 4.0, cx + 5.5, cy - 4.5, pal.lcd_bg, 1.0, 2.2);
        } else {
            c.circle(cx, cy, 11.0, pal.accent, if cur { 0.95 } else { 0.35 });
            c.text(
                Face::Sans,
                12.0,
                cx,
                cy - 7.5,
                Align::Center,
                pal.lcd_bg,
                1.0,
                &format!("{}", s.index() + 1),
            );
        }
        let tx = r.x + 36.0;
        c.text_spaced(
            Face::Sans,
            10.0,
            tx,
            r.y + 8.0,
            Align::Left,
            pal.text,
            if open { 1.0 } else { 0.45 },
            s.name(),
            0.8,
        );
        let left = flow::todo(s, &p, &facts);
        let line = if done {
            step_line(a, s, &p)
        } else if !left.is_empty() && open {
            format!("left: {}", left.join(", "))
        } else if open {
            format!("to look at: {}", step_line(a, s, &p))
        } else {
            "after step 1".into()
        };
        let line = fit(c, &line, 8.0, r.right() - tx - 6.0);
        c.text(
            Face::Sans,
            8.0,
            tx,
            r.y + 25.0,
            Align::Left,
            if !done && open && !left.is_empty() {
                warn_on(pal)
            } else {
                pal.text
            },
            if open { 0.8 } else { 0.4 },
            &line,
        );
        hit(
            ID_START,
            r,
            Act::Pick(GOTO, s.index()),
            "Go to this step (Alt+Left and Alt+Right step through them)",
        );
    }
    let pf = prefs::get();
    btn(
        c,
        ID_START,
        R::new(rect.right() - 10.0 - side, bar.y, side, 21.0),
        pal,
        "FULL APP >",
        false,
        Act::Cmd(FULL),
        "Every page (the Album page): the steps stay on Start",
    );
    btn(
        c,
        ID_START,
        R::new(rect.right() - 10.0 - side, bar.y + 25.0, side, 21.0),
        pal,
        "OPEN ON THE ALBUM PAGE",
        pf.skip_quickstart,
        Act::Cmd(SKIP),
        "Open projects on the Album page instead of these steps (remembered)",
    );

    // ---- The question and what is left.
    let qy = bar.bottom() + 12.0;
    c.text(
        Face::Sans,
        15.0,
        rect.x + 12.0,
        qy,
        Align::Left,
        ink(pal),
        1.0,
        &format!("{}. {}", step.index() + 1, step.question()),
    );
    let left = flow::todo(step, &p, &facts);
    let fails = step == Step::Deliver
        && facts.rendered
        && a.measured()
        && a.readiness().iter().any(|s| s.level == Level::Fail);
    let (msg, col) = if left.is_empty() && fails {
        (
            "Rendered, but a check says FIX: see the list, then RENDER again.".to_string(),
            crate::lab::views::AMBER,
        )
    } else if left.is_empty() {
        (
            match step {
                Step::Deliver => "Done: the files are made.".to_string(),
                _ => "Nothing left here: NEXT when you are happy.".to_string(),
            },
            GREEN,
        )
    } else {
        (
            format!("Left: {}.", left.join(", ")),
            crate::lab::views::AMBER,
        )
    };
    c.text(
        Face::Sans,
        10.0,
        rect.right() - 12.0,
        qy + 4.0,
        Align::Right,
        col,
        0.95,
        &msg,
    );

    // ---- The step.
    let body = R::new(
        rect.x + 12.0,
        qy + 28.0,
        rect.w - 24.0,
        rect.bottom() - qy - 28.0 - 50.0,
    );
    match step {
        Step::Files => draw_files(c, body, shared, pal, a),
        Step::What => draw_what(c, body, pal, a, &p),
        Step::Tracks => draw_tracks(c, body, pal, a, &p),
        Step::Sound => draw_sound(c, body, shared, pal, a, &p),
        Step::Deliver => draw_deliver(c, body, pal, a, &p),
    }

    // ---- BACK and NEXT.
    let ny = rect.bottom() - 42.0;
    if step != Step::Files {
        big(
            c,
            R::new(rect.x + 12.0, ny, 150.0, 34.0),
            pal,
            "< BACK",
            11.0,
            false,
            Act::Cmd(BACK),
            "The step before (Alt+Left)",
        );
    }
    let done_n = flow::progress(&p, &facts);
    let hint = format!(
        "{done_n} of 5 steps done.  Space plays, Tab and Enter work this page, Alt+Left and Alt+Right change steps."
    );
    c.text(
        Face::Sans,
        8.5,
        rect.cx(),
        ny + 12.0,
        Align::Center,
        ink(pal),
        0.6,
        &hint,
    );
    if let Some(n) = step.next() {
        let can = flow::can_enter(n, &p);
        big(
            c,
            R::new(rect.right() - 12.0 - 260.0, ny, 260.0, 34.0),
            pal,
            &format!("NEXT: {} >", n.name()),
            11.0,
            can && left.is_empty(),
            Act::Cmd(NEXT),
            "The next step (Alt+Right)",
        );
    }

    // ---- The keyboard's control.
    let k = FOCUS.load(Ordering::Relaxed);
    let all = controls(ID_START);
    if let Some((r, _)) = all.get(k) {
        c.rrect_stroke(
            R::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0),
            4.0,
            pal.led,
            0.95,
            2.0,
        );
    }
}

// ---------------------------------------------------------------- 1 FILES

fn draw_files(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette, a: &crate::lab::app::App) {
    let lw = ((r.w - GAP) * 0.42).round();
    let left = R::new(r.x, r.y, lw, r.h);
    let right = R::new(r.x + lw + GAP, r.y, r.w - lw - GAP, r.h);
    // The drop zone.
    let zone = R::new(left.x, left.y, left.w, 150.0);
    let over = shared.drag_over.load(Ordering::Relaxed);
    c.rrect(
        zone,
        6.0,
        if over { pal.accent } else { Rgb::BLACK },
        if over { 0.35 } else { 0.2 },
    );
    c.rrect_stroke(zone, 6.0, ink(pal), 0.35, 1.0);
    c.text(
        Face::Sans,
        14.0,
        zone.cx(),
        zone.y + 26.0,
        Align::Center,
        ink(pal),
        1.0,
        if over {
            "Drop them here"
        } else {
            "Drop the mix files or their folder here"
        },
    );
    c.text(
        Face::Sans,
        9.5,
        zone.cx(),
        zone.y + 50.0,
        Align::Center,
        ink(pal),
        0.65,
        "(anywhere on the window works, from any file manager)",
    );
    let bw = (zone.w - 50.0) / 2.0;
    big(
        c,
        R::new(zone.x + 18.0, zone.y + 86.0, bw, 40.0),
        pal,
        "ADD FILES",
        11.0,
        false,
        Act::Cmd(ADD_FILES),
        "Choose mix files",
    );
    big(
        c,
        R::new(zone.x + 32.0 + bw, zone.y + 86.0, bw, 40.0),
        pal,
        "ADD FOLDER",
        11.0,
        false,
        Act::Cmd(ADD_FOLDER),
        "Every mix in a folder, in name order",
    );
    let mut y = zone.bottom() + 16.0;
    caption(c, left.x, y, pal, "GOOD TO KNOW");
    y += 14.0;
    for s in [
        "Mixes as 24-bit or 32-bit float WAV (FLAC, MP3 and Ogg open too), with no limiter on the master, peaking around -3 dBFS. From REAPER: the action NIRUX - Send to MASTERLAB does it all.",
        "One file that holds several songs? Step 3 is where the songs get their order, names and joins.",
        "Remove a mix with the x on its row. Order and names come in step 3.",
    ] {
        y = para(c, left.x, y, left.w, 9.5, pal, 0.8, s) + 6.0;
    }

    // The mixes.
    caption(c, right.x, right.y, pal, "YOUR MIXES");
    let issues = a.input_issues();
    let (rows, lens): (Vec<(String, String)>, Vec<f64>) = {
        let st = a.state();
        let lay = st.layout();
        (
            st.project
                .tracks
                .iter()
                .map(|t| {
                    let f = std::path::Path::new(&t.file)
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    (t.name(), f)
                })
                .collect(),
            lay.tracks.iter().map(|s| s.end - s.start).collect(),
        )
    };
    let mut y = right.y + 16.0;
    if rows.is_empty() {
        say(
            c,
            right.x,
            y + 10.0,
            11.0,
            pal,
            0.7,
            "No mixes yet: drop them on the window.",
        );
        return;
    }
    let max_rows = ((right.bottom() - y - 20.0) / 26.0).max(1.0) as usize;
    for (i, (title, file)) in rows.iter().enumerate().take(max_rows) {
        let rr = R::new(right.x, y, right.w, 24.0);
        if i % 2 == 0 {
            c.rrect(rr, 3.0, Rgb::BLACK, 0.15);
        }
        let mine = issues.iter().find(|x| x.0 == i).map(|x| &x.1);
        let lvl = mine
            .and_then(|v| v.iter().map(|x| x.level).max())
            .unwrap_or(Level::Pass);
        lamp(
            c,
            rr.x + 9.0,
            rr.cy(),
            colour(if lvl == Level::Info { Level::Pass } else { lvl }),
        );
        let t = fit(c, &format!("{}  {title}", i + 1), 10.5, rr.w * 0.38);
        say(c, rr.x + 20.0, rr.y + 5.0, 10.5, pal, 1.0, &t);
        let f = fit(c, file, 8.5, rr.w * 0.27);
        say(c, rr.x + rr.w * 0.40, rr.y + 7.0, 8.5, pal, 0.6, &f);
        c.text(
            Face::Mono,
            9.0,
            rr.x + rr.w * 0.74,
            rr.y + 7.0,
            Align::Right,
            ink(pal),
            0.8,
            &lens.get(i).map(|s| mmss(*s)).unwrap_or_default(),
        );
        let note = mine
            .and_then(|v| v.iter().find(|x| x.level >= Level::Warn))
            .map(|x| x.text.clone())
            .unwrap_or_else(|| "fine".into());
        let n = fit(c, &note, 8.0, rr.w * 0.22 - 24.0);
        c.text(
            Face::Sans,
            8.0,
            rr.x + rr.w * 0.76,
            rr.y + 7.0,
            Align::Left,
            if lvl >= Level::Warn {
                crate::lab::views::AMBER
            } else {
                ink(pal)
            },
            0.85,
            &n,
        );
        btn(
            c,
            ID_START,
            R::new(rr.right() - 22.0, rr.y + 3.0, 18.0, 18.0),
            pal,
            "x",
            false,
            Act::Pick(REMOVE, i),
            "Remove this mix",
        );
        y += 26.0;
    }
    if rows.len() > max_rows {
        say(
            c,
            right.x,
            y + 2.0,
            9.0,
            pal,
            0.6,
            &format!("and {} more (step 3 lists them all)", rows.len() - max_rows),
        );
    }
}

// ---------------------------------------------------------------- 2 WHAT IS IT

fn draw_what(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    a: &crate::lab::app::App,
    p: &nirumasterlab_core::project::Project,
) {
    let lw = ((r.w - GAP) * 0.45).round();
    let left = R::new(r.x, r.y, lw, r.h);
    let right = R::new(r.x + lw + GAP, r.y, r.w - lw - GAP, r.h);
    caption(c, left.x, left.y, pal, "IT IS A");
    let lens = a.flow_lengths();
    let auto = flow::kind_for(&lens);
    let chosen = Kind::parse(&p.album.kind);
    let kw = (left.w - 3.0 * 8.0) / 4.0;
    let ky = left.y + 13.0;
    big(
        c,
        R::new(left.x, ky, kw, 34.0),
        pal,
        &format!("AUTO ({})", auto.name().to_uppercase()),
        9.5,
        chosen.is_none(),
        Act::Pick(KIND, 0),
        "From the songs' lengths, as the stores count them",
    );
    for (n, k) in Kind::ALL.into_iter().enumerate() {
        big(
            c,
            R::new(left.x + (n + 1) as f32 * (kw + 8.0), ky, kw, 34.0),
            pal,
            &k.name().to_uppercase(),
            10.5,
            chosen == Some(k),
            Act::Pick(KIND, n + 1),
            "Single (1 to 3 songs), EP (up to 6 songs under 30 minutes) or album",
        );
    }
    let mut y = ky + 48.0;
    let fh = 38.0;
    let half = (left.w - 10.0) / 2.0;
    fields::field(
        c,
        ID_START,
        R::new(left.x, y, left.w, fh),
        pal,
        "ARTIST",
        FieldId::AlbumArtist,
        &p.album.artist,
        "Who it is by (in every file's tags)",
    );
    y += fh + 10.0;
    fields::field(
        c,
        ID_START,
        R::new(left.x, y, left.w, fh),
        pal,
        "TITLE",
        FieldId::AlbumTitle,
        &p.album.title,
        "The release's title (the masters folder is named after it)",
    );
    y += fh + 10.0;
    fields::field(
        c,
        ID_START,
        R::new(left.x, y, half, fh),
        pal,
        "YEAR",
        FieldId::AlbumYear,
        &p.album.year,
        "The year (four digits)",
    );
    fields::field(
        c,
        ID_START,
        R::new(left.x + half + 10.0, y, half, fh),
        pal,
        "GENRE",
        FieldId::AlbumGenre,
        &p.album.genre,
        "The genre: a style's name in it (Black Metal) also picks the sound in step 4",
    );
    y += fh + 16.0;
    para(
        c,
        left.x,
        y,
        left.w,
        9.5,
        pal,
        0.75,
        "Track titles come in step 3. Label, catalogue number, ISRC and the rest are on the Album page when you need them.",
    );

    caption(
        c,
        right.x,
        right.y,
        pal,
        "WHERE DOES IT GO? (TICK EVERY ONE)",
    );
    let ticked = flow::destinations(p);
    let th = ((right.h - 60.0) / 6.0).clamp(30.0, 40.0);
    for (n, d) in Dest::ALL.into_iter().enumerate() {
        tick(
            c,
            R::new(right.x, right.y + 13.0 + n as f32 * (th + 6.0), right.w, th),
            pal,
            ticked.contains(&d),
            &d.name().to_uppercase(),
            d.help(),
            Act::Pick(DEST, n),
            "Tick where the release goes: the files for it are made",
        );
    }
    let y = right.y + 13.0 + 6.0 * (th + 6.0) + 4.0;
    para(
        c,
        right.x,
        y,
        right.w,
        8.5,
        pal,
        0.65,
        "12-inch and 7-inch are one vinyl master: tick the one you cut. Rates, ceilings, AAC and Opus: the Deliver page.",
    );
}

// ---------------------------------------------------------------- 3 TRACKS AND JOINS

fn draw_tracks(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    a: &crate::lab::app::App,
    p: &nirumasterlab_core::project::Project,
) {
    let (lay, sel, marker) = {
        let st = a.state();
        (st.layout(), st.selected, st.marker)
    };
    // One row per song: a track marker starts a song inside a track's
    // file, so the numbers are the album's (as the files and the CD).
    let songs = nirumasterlab_core::timeline::song_spans(p, &lay);
    // The selected song: the selected marker's (when it is still there)
    // or the selected track's first.
    let sel_song = match marker {
        Some((ti, k)) if ti == sel && p.tracks.get(ti).is_some_and(|t| k < t.markers.len()) => {
            (ti, k + 1)
        }
        _ => (sel, 0),
    };
    let sel_row = songs
        .iter()
        .position(|s| (s.track, s.song) == sel_song)
        .unwrap_or(0);
    // The columns.
    let x_no = r.x + 4.0;
    let x_title = r.x + 30.0;
    let w_title = (r.w * 0.30).round();
    let x_from = x_title + w_title + 12.0;
    let w_from = (r.w * 0.19).round();
    let x_start = x_from + w_from + 10.0;
    let x_len = x_start + 70.0;
    let x_join = x_len + 70.0;
    let w_join = r.right() - 64.0 - x_join;
    let y0 = r.y;
    for (x, t) in [
        (x_no, "#"),
        (x_title, "TITLE (CLICK TO TYPE)"),
        (x_from, "FROM THE FILE"),
        (x_start, "STARTS"),
        (x_len, "LENGTH"),
        (x_join, "JOIN BEFORE IT"),
        (r.right() - 60.0, "ORDER"),
    ] {
        caption(c, x, y0, pal, t);
    }
    let detail_h = 92.0;
    let rows_h = r.h - 16.0 - detail_h;
    let row_h = 28.0;
    let max_rows = (rows_h / row_h).max(1.0) as usize;
    // Keep the selected row in view.
    let first = sel_row.saturating_sub(max_rows.saturating_sub(1));
    let mut y = y0 + 14.0;
    for (n, s) in songs.iter().enumerate().skip(first).take(max_rows) {
        let (i, k) = (s.track, s.song);
        let Some(t) = p.tracks.get(i) else { continue };
        let Some(ts) = lay.tracks.get(i) else {
            continue;
        };
        let rr = R::new(r.x, y, r.w, row_h - 2.0);
        let on = n == sel_row;
        c.rrect(
            rr,
            3.0,
            if on { pal.accent } else { Rgb::BLACK },
            if on {
                0.2
            } else if n % 2 == 0 {
                0.14
            } else {
                0.0
            },
        );
        hit(ID_START, rr, Act::Pick(SELECT, n), "Select this song");
        say(c, x_no, rr.y + 6.0, 11.0, pal, 1.0, &format!("{}", n + 1));
        let tr = R::new(x_title, rr.y + 2.0, w_title, rr.h - 4.0);
        if on {
            let (id, value) = if k == 0 {
                (FieldId::TrackTitle, t.title.clone())
            } else {
                (FieldId::MarkerTitle, t.markers[k - 1].title.clone())
            };
            fields::field(
                c,
                ID_START,
                tr,
                pal,
                "",
                id,
                &value,
                "The song's title (CD-Text and tags)",
            );
        } else {
            let s = fit(c, &t.song_title(k), 10.5, w_title);
            say(c, x_title + 4.0, rr.y + 6.0, 10.5, pal, 1.0, &s);
        }
        let file = std::path::Path::new(&t.file)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let from = if k > 0 {
            // Where the marker is in the file (the track's own clip).
            format!(
                "{file}, from {}",
                nirumasterlab_core::client::clock(t.start + t.markers[k - 1].at)
            )
        } else if t.start > 0.0 || t.end > 0.0 {
            format!(
                "{file}, {}-{}",
                nirumasterlab_core::client::clock(t.start),
                if t.end > 0.0 {
                    nirumasterlab_core::client::clock(t.end)
                } else {
                    "end".into()
                }
            )
        } else {
            file
        };
        let from = fit(c, &from, 8.5, w_from);
        say(c, x_from, rr.y + 8.0, 8.5, pal, 0.7, &from);
        // A track's first song starts at its index 1, a marker's song on
        // the marker.
        let starts = if k == 0 { ts.index1 } else { s.start };
        c.text(
            Face::Mono,
            9.5,
            x_start,
            rr.y + 7.0,
            Align::Left,
            ink(pal),
            0.9,
            &mmss(starts),
        );
        c.text(
            Face::Mono,
            9.5,
            x_len,
            rr.y + 7.0,
            Align::Left,
            ink(pal),
            0.9,
            &mmss(s.end - s.start),
        );
        if k > 0 {
            say(
                c,
                x_join,
                rr.y + 8.0,
                8.5,
                pal,
                0.55,
                "inside the file: no gap (a song start)",
            );
        } else if i > 0 {
            let jw = (w_join - 8.0) / 3.0;
            let kind = if t.crossfade > 0.0 {
                2
            } else if t.gap > 0.0 {
                0
            } else {
                1
            };
            let labels = [
                if kind == 0 {
                    format!("{:.1} S GAP", t.gap)
                } else {
                    "GAP".into()
                },
                "NO GAP".to_string(),
                if kind == 2 {
                    format!("{:.1} S CROSSFADE", t.crossfade)
                } else {
                    "CROSSFADE".into()
                },
            ];
            for (j, l) in labels.iter().enumerate() {
                btn(
                    c,
                    ID_START,
                    R::new(x_join + j as f32 * (jw + 4.0), rr.y + 3.0, jw, rr.h - 6.0),
                    pal,
                    l,
                    j == kind,
                    Act::Pick(JOIN, i * 3 + j),
                    "Gap: silence between (2 s); no gap: one runs into the next; crossfade: they overlap (3 s)",
                );
            }
        } else {
            say(c, x_join, rr.y + 8.0, 8.5, pal, 0.55, "the first song");
        }
        // The order moves whole files (a file's songs stay together).
        if k == 0 {
            btn(
                c,
                ID_START,
                R::new(r.right() - 60.0, rr.y + 3.0, 28.0, rr.h - 6.0),
                pal,
                "UP",
                false,
                Act::Pick(MOVE_UP, i),
                "Move this song up (with the songs after it in the same file)",
            );
            btn(
                c,
                ID_START,
                R::new(r.right() - 30.0, rr.y + 3.0, 28.0, rr.h - 6.0),
                pal,
                "DN",
                false,
                Act::Pick(MOVE_DOWN, i),
                "Move this song down (with the songs after it in the same file)",
            );
        }
        y += row_h;
    }
    if songs.len() > max_rows {
        say(
            c,
            r.x,
            y + 2.0,
            8.5,
            pal,
            0.6,
            &format!(
                "Songs {} to {} of {}: Up and Down on the Album page, or select a song here",
                first + 1,
                (first + max_rows).min(songs.len()),
                songs.len()
            ),
        );
    }
    // The selected song in detail.
    let d = R::new(r.x, r.bottom() - detail_h, r.w, detail_h);
    c.rrect(d, 4.0, Rgb::BLACK, 0.18);
    let Some(t) = p.tracks.get(sel) else { return };
    let (_, k) = sel_song;
    caption(
        c,
        d.x + 10.0,
        d.y + 8.0,
        pal,
        &format!("SONG {}: {}", sel_row + 1, t.song_title(k).to_uppercase()),
    );
    let fw = 110.0;
    if k > 0 {
        // A song from a track marker: its own artist, ISRC and start.
        for (j, (label, id, help)) in [
            (
                "ARTIST",
                FieldId::MarkerArtist,
                "The song's artist (empty: the track's)",
            ),
            ("ISRC", FieldId::MarkerIsrc, "The song's ISRC"),
            (
                "STARTS AT (IN THE TRACK)",
                FieldId::MarkerAt,
                "Where the song starts in the track (m:ss.mmm); the Timeline snaps it to the attack",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let m = &t.markers[k - 1];
            let value = match id {
                FieldId::MarkerArtist => m.artist.clone(),
                FieldId::MarkerIsrc => m.isrc.clone(),
                _ => format!("{}:{:06.3}", (m.at / 60.0) as u32, m.at % 60.0),
            };
            fields::field(
                c,
                ID_START,
                R::new(d.x + 10.0 + j as f32 * (fw + 10.0), d.y + 24.0, fw, 34.0),
                pal,
                label,
                id,
                &value,
                help,
            );
        }
    } else {
        if sel > 0 {
            fields::field(
                c,
                ID_START,
                R::new(d.x + 10.0, d.y + 24.0, fw, 34.0),
                pal,
                "GAP BEFORE (S)",
                FieldId::Num(crate::lab::app::Num::Gap),
                &format!("{:.1}", t.gap),
                "Silence before the song (seconds; the CD pregap)",
            );
            fields::field(
                c,
                ID_START,
                R::new(d.x + 20.0 + fw, d.y + 24.0, fw, 34.0),
                pal,
                "CROSSFADE (S)",
                FieldId::Num(crate::lab::app::Num::Crossfade),
                &format!("{:.1}", t.crossfade),
                "Overlap with the song before (seconds, equal power)",
            );
        }
        fields::field(
            c,
            ID_START,
            R::new(d.x + 30.0 + 2.0 * fw, d.y + 24.0, fw, 34.0),
            pal,
            "FADE OUT (S)",
            FieldId::Num(crate::lab::app::Num::FadeOut),
            &format!("{:.1}", t.fade_out),
            "Fade at the end of the file's last song (seconds)",
        );
    }
    let mx = d.x + 40.0 + 3.0 * fw + 10.0;
    big(
        c,
        R::new(mx, d.y + 24.0, 230.0, 34.0),
        pal,
        "+ MARKER: A SONG STARTS HERE",
        9.5,
        false,
        Act::Cmd(MARKER),
        "A new song starts at the playhead inside this file (play, stop where it starts, press)",
    );
    para(
        c,
        mx + 244.0,
        d.y + 22.0,
        d.right() - mx - 254.0,
        8.5,
        pal,
        0.7,
        "One file holding several songs: play to where the next song starts and press + MARKER (Shift+M on the Timeline). It is mastered as one piece and cut on the sample. The Timeline (Ctrl+3) moves and snaps it.",
    );
    let ph = a.playhead();
    say(
        c,
        d.x + 10.0,
        d.bottom() - 18.0,
        8.5,
        pal,
        0.6,
        &format!(
            "Playhead {}. Times in STARTS are on the whole release, as the CD and the player count them.",
            nirumasterlab_core::client::clock(ph)
        ),
    );
}

// ---------------------------------------------------------------- 4 SOUND

fn draw_sound(
    c: &mut Canvas,
    r: R,
    shared: &Shared,
    pal: &Palette,
    a: &crate::lab::app::App,
    p: &nirumasterlab_core::project::Project,
) {
    let lw = ((r.w - GAP) * 0.55).round();
    let left = R::new(r.x, r.y, lw, r.h);
    let right = R::new(r.x + lw + GAP, r.y, r.w - lw - GAP, r.h);
    a.flow_sound_ready();
    let sugg = a.suggestion();
    let style_now = (!p.style.trim().is_empty()).then(|| a.style_now());
    // The suggestion in words.
    let line = match (&sugg, style_now) {
        (Some(s), _) => format!(
            "The mixes suggest {} ({}). {}",
            STYLES[s.style].name,
            s.target.name(),
            s.reasons.first().cloned().unwrap_or_default()
        ),
        (None, _) if p.tracks.is_empty() => "Add the mixes first (step 1).".into(),
        (None, _) => "Listening to the mixes: the suggestion comes in a moment...".into(),
    };
    let line = fit(c, &line, 9.5, left.w - 150.0);
    say(c, left.x, left.y, 9.5, pal, 0.9, &line);
    if let Some(s) = &sugg {
        btn(
            c,
            ID_START,
            R::new(left.right() - 140.0, left.y - 4.0, 140.0, 20.0),
            pal,
            "USE THE SUGGESTION",
            style_now == Some(s.style),
            Act::Cmd(SUGGEST),
            "The style and target the mixes suggest, heard at once",
        );
    }
    // The styles, by group.
    let cols = 4;
    let sw = (left.w - 3.0 * 5.0) / cols as f32;
    let bh = 20.0;
    let mut gy = left.y + 22.0;
    for (g, gname) in nirumasterlab_core::easy::GROUPS.iter().enumerate() {
        let shown: Vec<usize> = nirumasterlab_core::easy::listed()
            .into_iter()
            .filter(|&k| STYLES[k].group == g)
            .collect();
        caption(c, left.x, gy, pal, &gname.to_uppercase());
        gy += 11.0;
        for (n, &k) in shown.iter().enumerate() {
            let rr = R::new(
                left.x + (n % cols) as f32 * (sw + 5.0),
                gy + (n / cols) as f32 * (bh + 3.0),
                sw,
                bh,
            );
            let s = &STYLES[k];
            let star = sugg.as_ref().is_some_and(|x| x.style == k);
            let label = if star {
                format!("{} *", s.name.to_uppercase())
            } else {
                s.name.to_uppercase()
            };
            let label = fit(c, &label, 8.0, sw - 18.0);
            btn(
                c,
                ID_START,
                rr,
                pal,
                &label,
                style_now == Some(k),
                Act::Pick(STYLE, k),
                "Hear this style on your mixes ([ and ] step through them; * the mixes suggest it)",
            );
        }
        gy += shown.len().div_ceil(cols) as f32 * (bh + 3.0) + 4.0;
    }
    let style = style_now.or(sugg.as_ref().map(|s| s.style)).unwrap_or(0);
    let ty = gy + 2.0;
    caption(c, left.x, ty, pal, "HOW LOUD (1 2 3)");
    let word = STYLES[style].word_of(a.shared.get(nirumasterlab_core::params::LOUDNESS));
    let tw = (left.w - 12.0) / 3.0;
    for (n, t) in Target::ALL.into_iter().enumerate() {
        let rr = R::new(left.x + n as f32 * (tw + 6.0), ty + 12.0, tw, 30.0);
        button(c, rr, pal, false, word == Some(t) && style_now.is_some());
        c.text_spaced(
            Face::Sans,
            9.5,
            rr.cx(),
            rr.y + 4.0,
            Align::Center,
            pal.text,
            1.0,
            &t.name().to_uppercase(),
            0.8,
        );
        c.text(
            Face::Sans,
            8.0,
            rr.cx(),
            rr.y + 17.0,
            Align::Center,
            pal.text,
            0.65,
            &format!("{:.1} LUFS", STYLES[style].lufs_of(t)),
        );
        hit(ID_START, rr, Act::Pick(TARGET, n), t.help());
    }
    let by = ty + 50.0;
    if by + 36.0 < left.bottom() {
        crate::lab::between::draw_start(c, ID_START, R::new(left.x, by, left.w, 36.0), pal, style);
    }
    let vy = by + 44.0;
    if vy + 34.0 < left.bottom() {
        caption(
            c,
            left.x,
            vy,
            pal,
            &format!("OTHER TAKES ON {}", STYLES[style].name.to_uppercase()),
        );
        crate::lab::listen_view::chips(
            c,
            ID_START,
            R::new(left.x, vy + 12.0, left.w, 22.0),
            pal,
            style,
            &shared.preset_name(),
        );
    }

    // What bothers you.
    caption(
        c,
        right.x,
        right.y,
        pal,
        "WHAT BOTHERS YOU? (TICK IT, HEAR IT AT ONCE)",
    );
    let ticked = &p.flow.bothers;
    let tw = (right.w - 8.0) / 2.0;
    let th = 28.0;
    for (n, b) in Bother::ALL.into_iter().enumerate() {
        let rr = R::new(
            right.x + (n % 2) as f32 * (tw + 8.0),
            right.y + 13.0 + (n / 2) as f32 * (th + 5.0),
            tw,
            th,
        );
        tick(
            c,
            rr,
            pal,
            ticked.contains(&b),
            &b.name().to_uppercase(),
            "",
            Act::Pick(BOTHER, n),
            "Tick what bothers you: the master changes for it, heard at once",
        );
    }
    let mut y = right.y + 13.0 + 5.0 * (th + 5.0) + 4.0;
    // The change in words.
    let what: Vec<&str> = ticked.iter().map(|b| b.help()).collect();
    if !what.is_empty() {
        let s = fit(c, &what.join("; "), 8.5, right.w);
        say(c, right.x, y, 8.5, pal, 0.75, &s);
    }
    y += 16.0;
    caption(c, right.x, y, pal, "COMPARE AT THE SAME LOUDNESS");
    let hw = (right.w - 8.0 - 110.0) / 2.0;
    let on = !ticked.is_empty();
    let without = crate::lab::flow_ops::without();
    big(
        c,
        R::new(right.x, y + 12.0, hw, 34.0),
        pal,
        "A: WITHOUT THE FIXES",
        9.5,
        on && without,
        Act::Pick(AB, 0),
        "The sound before what you ticked, at the same loudness",
    );
    big(
        c,
        R::new(right.x + hw + 4.0, y + 12.0, hw, 34.0),
        pal,
        "B: WITH THE FIXES",
        9.5,
        on && !without,
        Act::Pick(AB, 1),
        "The sound with what you ticked, at the same loudness",
    );
    let playing = a.ctl.playing.load(Ordering::Relaxed);
    big(
        c,
        R::new(right.right() - 106.0, y + 12.0, 106.0, 34.0),
        pal,
        if playing { "STOP" } else { "PLAY" },
        10.5,
        playing,
        Act::Cmd(PLAY),
        "Play or stop (Space): it loops the loudest part of the song",
    );
    y += 54.0;
    let ly = para(
        c,
        right.x,
        y,
        right.w,
        8.5,
        pal,
        0.7,
        "B (Before/after) compares the master with the mix, also at the same loudness. Hold D to hear only what the master changes.",
    );
    // The detail, one click away.
    let dy = (ly + 4.0).min(right.bottom() - 46.0);
    caption(c, right.x, dy, pal, "MORE CONTROL (EVERY KNOB)");
    let pw = (right.w - 12.0) / 3.0;
    for (n, (label, pg, help)) in [
        (
            "MASTER PAGE",
            PAGE_MASTER,
            "The knobs, meters and listening (Ctrl+4)",
        ),
        (
            "DETAIL",
            PAGE_ADVANCED,
            "Every setting of the chain (Ctrl+7)",
        ),
        (
            "TONAL BALANCE",
            PAGE_TONAL,
            "The spectrum against the style's curve (Ctrl+8)",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        btn(
            c,
            ID_START,
            R::new(right.x + n as f32 * (pw + 6.0), dy + 12.0, pw, 26.0),
            pal,
            label,
            false,
            Act::Pick(PAGE, pg),
            help,
        );
    }
}

// ---------------------------------------------------------------- 5 DELIVER

/// What the deliverables make, in plain lines.
pub fn made_lines(p: &nirumasterlab_core::project::Project) -> Vec<String> {
    let d = &p.deliver;
    let mut v = Vec::new();
    if d.digital {
        let mut f = Vec::new();
        if d.wav {
            f.push("WAV");
        }
        if d.flac {
            f.push("FLAC");
        }
        if d.mp3 {
            f.push(if d.mp3_mode == "320" {
                "MP3 320"
            } else {
                "MP3 V0"
            });
        }
        if d.aac {
            f.push("AAC");
        }
        if d.opus {
            f.push("Opus");
        }
        v.push(format!(
            "Digital: {}, {}-bit {} kHz, with the streaming check",
            f.join(", "),
            d.digital_bits,
            d.digital_rate as f64 / 1000.0
        ));
    }
    if d.cd {
        v.push("CD: a DDP image for the plant, CUE/BIN, CD-Text, the plant papers".into());
    }
    if d.vinyl {
        v.push(format!(
            "Vinyl: {}-inch at {} rpm, a 24-bit WAV per side and a timing sheet",
            d.vinyl_size, d.vinyl_rpm
        ));
    }
    if d.tape {
        v.push(format!(
            "Cassette: {} sides{}, and a timing sheet",
            d.tape_kind,
            if d.tape_tones {
                " with reference tones"
            } else {
                ""
            }
        ));
    }
    if v.is_empty() {
        v.push("Nothing yet: tick where it goes in step 2".into());
    }
    v.push("Reports (text, web page) and checksums with every one".into());
    v
}

fn draw_deliver(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    a: &crate::lab::app::App,
    p: &nirumasterlab_core::project::Project,
) {
    let cw = ((r.w - 2.0 * GAP) / 3.0).round();
    let c1 = R::new(r.x, r.y, cw, r.h);
    let c2 = R::new(c1.right() + GAP, r.y, cw, r.h);
    let c3 = R::new(c2.right() + GAP, r.y, r.right() - c2.right() - GAP, r.h);

    // ---- What will be made, the checks, RENDER.
    caption(c, c1.x, c1.y, pal, "WHAT WILL BE MADE");
    let mut y = c1.y + 14.0;
    for l in made_lines(p) {
        y = para(
            c,
            c1.x + 10.0,
            y,
            c1.w - 10.0,
            9.5,
            pal,
            0.9,
            &format!("- {l}"),
        ) + 2.0;
    }
    let dir = a.masters_dir();
    let home = std::env::var("HOME").unwrap_or_default();
    let mut shown = dir.to_string_lossy().to_string();
    if !home.is_empty() && shown.starts_with(&home) {
        shown = format!("~{}", &shown[home.len()..]);
    }
    y = para(
        c,
        c1.x,
        y + 4.0,
        c1.w,
        9.0,
        pal,
        0.7,
        &format!("Into {shown}/"),
    ) + 6.0;
    caption(c, c1.x, y, pal, "READY TO RELEASE");
    y += 14.0;
    let statuses = if a.measured() {
        a.readiness()
    } else {
        Vec::new()
    };
    if statuses.is_empty() {
        say(c, c1.x, y, 9.5, pal, 0.7, "Measuring the masters...");
        y += 18.0;
    }
    let mut fix_k = 0usize;
    let render_y = c1.bottom() - 52.0;
    for s in &statuses {
        if y > render_y - 30.0 {
            break;
        }
        lamp(c, c1.x + 6.0, y + 7.0, colour(s.level));
        let word = match s.level {
            Level::Fail => "FIX",
            Level::Warn => "CHECK",
            _ => "OK",
        };
        say(
            c,
            c1.x + 16.0,
            y,
            10.5,
            pal,
            1.0,
            &format!("{}: {word}", s.kind.name()),
        );
        y += 16.0;
        for i in s.issues.iter().filter(|i| i.level >= Level::Warn).take(2) {
            if y > render_y - 26.0 {
                break;
            }
            let fx = i.fix.is_some();
            let tw = c1.w - 16.0 - if fx { 52.0 } else { 0.0 };
            let t = fit(c, &i.text, 8.5, tw);
            say(c, c1.x + 16.0, y, 8.5, pal, 0.8, &t);
            if fx {
                btn(
                    c,
                    ID_START,
                    R::new(c1.right() - 48.0, y - 3.0, 48.0, 17.0),
                    pal,
                    "FIX",
                    false,
                    Act::Pick(FIXIT, fix_k),
                    "Fix it in one step (Ctrl+Z takes it back)",
                );
                fix_k += 1;
            }
            y += 15.0;
        }
    }
    let rendering = a.rendering.load(Ordering::Relaxed);
    let rb = R::new(c1.x, render_y, c1.w - 130.0, 46.0);
    if rendering {
        let (frac, what) = (a.progress.fraction(), a.progress.stage());
        button(c, rb, pal, false, true);
        c.rrect(
            R::new(
                rb.x + 3.0,
                rb.bottom() - 7.0,
                (rb.w - 6.0) * frac.clamp(0.0, 1.0),
                4.0,
            ),
            2.0,
            pal.accent,
            0.9,
        );
        c.text_spaced(
            Face::Sans,
            12.0,
            rb.cx(),
            rb.y + 8.0,
            Align::Center,
            pal.text,
            1.0,
            &format!("RENDERING {:.0} %", frac * 100.0),
            1.0,
        );
        let w = fit(c, &what, 8.0, rb.w - 10.0);
        c.text(
            Face::Sans,
            8.0,
            rb.cx(),
            rb.y + 26.0,
            Align::Center,
            pal.text,
            0.7,
            &w,
        );
        btn(
            c,
            ID_START,
            R::new(rb.right() + 8.0, rb.y, 122.0, 46.0),
            pal,
            "CANCEL",
            false,
            Act::Cmd(CANCEL),
            "Stop the render",
        );
    } else {
        big(
            c,
            rb,
            pal,
            "RENDER",
            14.0,
            true,
            Act::Cmd(RENDER),
            "Make every file (Ctrl+R); the folder opens when it is done",
        );
        btn(
            c,
            ID_START,
            R::new(rb.right() + 8.0, rb.y, 122.0, 46.0),
            pal,
            "OPEN THE FOLDER",
            false,
            Act::Cmd(OPEN),
            "Open the masters folder",
        );
    }

    // ---- The versions.
    caption(c, c2.x, c2.y, pal, "VERSIONS (EVERY RENDER KEEPS ONE)");
    let mut y = c2.y + 14.0;
    let vs = &p.versions;
    if vs.is_empty() {
        y = para(
            c,
            c2.x,
            y,
            c2.w,
            9.0,
            pal,
            0.7,
            "None yet. Every render keeps its settings as v1, v2...: go back to one, or compare two at the same loudness.",
        );
    }
    let (ca, cb, con) = crate::lab::flow_ops::compared();
    let show = 6usize;
    for v in vs.iter().rev().take(show) {
        let rr = R::new(c2.x, y, c2.w, 30.0);
        let picked = v.number == ca || v.number == cb;
        c.rrect(
            rr,
            3.0,
            if picked { pal.accent } else { Rgb::BLACK },
            if picked { 0.2 } else { 0.14 },
        );
        let lab = format!("{}{}", v.label(), if v.number == con { " >" } else { "" });
        say(c, rr.x + 6.0, rr.y + 3.0, 11.0, pal, 1.0, &lab);
        let lufs = v.lufs.map(|l| format!("  {l:.1} LUFS")).unwrap_or_default();
        let sub = fit(c, &format!("{}{lufs}", v.created), 8.0, rr.w - 190.0);
        say(c, rr.x + 44.0, rr.y + 3.0, 8.0, pal, 0.6, &sub);
        let note = if v.note.is_empty() {
            "(no note)"
        } else {
            v.note.as_str()
        };
        let note = fit(c, note, 8.5, rr.w - 190.0);
        say(c, rr.x + 44.0, rr.y + 16.0, 8.5, pal, 0.9, &note);
        btn(
            c,
            ID_START,
            R::new(rr.right() - 140.0, rr.y + 5.0, 50.0, 20.0),
            pal,
            "HEAR",
            v.number == con,
            Act::Pick(HEAR, v.number as usize),
            "Hear this version's sound on the songs now, level matched (picked for A/B)",
        );
        btn(
            c,
            ID_START,
            R::new(rr.right() - 86.0, rr.y + 5.0, 82.0, 20.0),
            pal,
            "GO BACK",
            false,
            Act::Pick(RESTORE, v.number as usize),
            "Every setting as this version had it (one undo step)",
        );
        y += 33.0;
    }
    if vs.len() > show {
        say(
            c,
            c2.x,
            y,
            8.0,
            pal,
            0.6,
            &format!("and {} older", vs.len() - show),
        );
        y += 12.0;
    }
    if let Some(last) = vs.last() {
        y += 2.0;
        fields::field(
            c,
            ID_START,
            R::new(c2.x, y, c2.w, 36.0),
            pal,
            &format!("WHAT CHANGED IN {}", last.label().to_uppercase()),
            FieldId::VersionNote,
            &last.note,
            "A short note of what changed (it goes in the client's summary)",
        );
        y += 42.0;
    }
    let bw = (c2.w - 6.0) / 2.0;
    btn(
        c,
        ID_START,
        R::new(c2.x, y, bw, 26.0),
        pal,
        "KEEP AS A VERSION NOW",
        false,
        Act::Cmd(KEEP),
        "Keep the settings now as a version (without rendering)",
    );
    btn(
        c,
        ID_START,
        R::new(c2.x + bw + 6.0, y, bw, 26.0),
        pal,
        "COMPARE A/B",
        con != 0,
        Act::Cmd(COMPARE),
        "Switch between the two versions picked (the newest two), at the same loudness",
    );

    // ---- The client package and the feedback.
    caption(c, c3.x, c3.y, pal, "SEND TO THE CLIENT");
    let y = para(
        c,
        c3.x,
        c3.y + 14.0,
        c3.w,
        8.5,
        pal,
        0.75,
        "A folder and a .zip: MP3 previews, a summary (text and PDF) with the loudness on each platform, and a feedback sheet with times.",
    );
    let bw = (c3.w - 6.0) / 2.0;
    big(
        c,
        R::new(c3.x, y + 2.0, bw, 32.0),
        pal,
        "PACKAGE MP3 320",
        9.0,
        false,
        Act::Pick(PACKAGE, 0),
        "Make the client package with MP3 320 kbit/s previews",
    );
    big(
        c,
        R::new(c3.x + bw + 6.0, y + 2.0, bw, 32.0),
        pal,
        "PACKAGE MP3 V0",
        9.0,
        false,
        Act::Pick(PACKAGE, 1),
        "Make the client package with MP3 V0 previews (smaller)",
    );
    let y = y + 42.0;
    big(
        c,
        R::new(c3.x, y, c3.w, 30.0),
        pal,
        "READ THE CLIENT'S FEEDBACK...",
        9.0,
        false,
        Act::Cmd(FEEDBACK),
        "Choose the filled-in Feedback.txt: its comments become notes at their times",
    );
    let mut y = y + 38.0;
    let open: Vec<(usize, &nirumasterlab_core::client::Note)> = p
        .notes
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.done)
        .collect();
    caption(
        c,
        c3.x,
        y,
        pal,
        &format!(
            "NOTES ({} OPEN, {} DONE)",
            open.len(),
            p.notes.len() - open.len()
        ),
    );
    y += 13.0;
    if p.notes.is_empty() {
        para(
            c,
            c3.x,
            y,
            c3.w,
            8.5,
            pal,
            0.6,
            "The client's comments show here and as flags on the Timeline.",
        );
    }
    for (k, n) in open.iter() {
        if y + 22.0 > c3.bottom() {
            break;
        }
        let rr = R::new(c3.x, y, c3.w, 22.0);
        c.rrect(rr, 3.0, Rgb::BLACK, 0.14);
        let head = if n.track > 0 {
            format!("{} {}", n.track, n.when())
        } else {
            n.when()
        };
        say(c, rr.x + 5.0, rr.y + 5.0, 9.0, pal, 1.0, &head);
        let t = fit(c, &n.text, 8.5, rr.w - 150.0);
        say(c, rr.x + 70.0, rr.y + 5.0, 8.5, pal, 0.85, &t);
        btn(
            c,
            ID_START,
            R::new(rr.right() - 92.0, rr.y + 2.0, 42.0, 18.0),
            pal,
            "PLAY",
            false,
            Act::Pick(NOTE_PLAY, *k),
            "Play from the note's time",
        );
        btn(
            c,
            ID_START,
            R::new(rr.right() - 46.0, rr.y + 2.0, 44.0, 18.0),
            pal,
            "DONE",
            false,
            Act::Pick(NOTE_DONE, *k),
            "Mark the note dealt with",
        );
        y += 24.0;
    }
}

// ---------------------------------------------------------------- input

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(ID_START, x, y) else {
        return false;
    };
    // The keyboard's control follows a click.
    if let Some(k) = controls(ID_START).iter().position(|(_, c)| *c == act) {
        FOCUS.store(k, Ordering::Relaxed);
    }
    activate(a, act, shared)
}

/// Do what a control does (a click or Enter on it).
fn activate(a: &crate::lab::app::App, act: Act, shared: &Shared) -> bool {
    if crate::lab::between::clicked(act).is_some() {
        let style = if a.state().project.style.is_empty() {
            a.suggestion().map(|s| s.style).unwrap_or(0)
        } else {
            a.style_now()
        };
        crate::lab::between::start_click(a, act, style);
        if let Some(v) = crate::lab::between::clicked(act) {
            if !a.state().project.tracks.is_empty() {
                a.set_between(v);
            }
        }
        a.changed();
        return true;
    }
    if crate::lab::listen_view::chip_click(act) {
        return true;
    }
    match act {
        Act::Cmd(ADD_FILES) => views::command(a, views::Cmd::AddFile, shared),
        Act::Cmd(ADD_FOLDER) => views::command(a, views::Cmd::AddFolder, shared),
        Act::Pick(REMOVE, i) => a.remove_track(i),
        Act::Pick(GOTO, s) => a.flow_go(Step::from_index(s)),
        Act::Cmd(NEXT) => a.flow_next(),
        Act::Cmd(BACK) => a.flow_back(),
        Act::Pick(KIND, n) => a.flow_kind(n.checked_sub(1).map(|k| Kind::ALL[k.min(2)])),
        Act::Pick(DEST, n) => a.flow_dest(Dest::ALL[n.min(5)]),
        Act::Pick(SELECT, n) => a.select_song(n),
        Act::Pick(JOIN, k) => {
            let (i, kind) = (k / 3, k % 3);
            a.edit("Join", |p, _| {
                if let Some(t) = p.tracks.get_mut(i) {
                    match kind {
                        0 => {
                            t.crossfade = 0.0;
                            if t.gap <= 0.0 {
                                t.gap = 2.0;
                            }
                        }
                        1 => {
                            t.crossfade = 0.0;
                            t.gap = 0.0;
                        }
                        _ => {
                            t.gap = 0.0;
                            if t.crossfade <= 0.0 {
                                t.crossfade = 3.0;
                            }
                        }
                    }
                }
            });
            a.select(i);
            a.state().marker = None;
        }
        Act::Pick(MOVE_UP, i) if i > 0 => {
            a.move_track(i, i - 1);
            a.select(i - 1);
            a.state().marker = None;
        }
        Act::Pick(MOVE_DOWN, i) => {
            if i + 1 < a.state().project.tracks.len() {
                a.move_track(i, i + 1);
                a.select(i + 1);
                a.state().marker = None;
            }
        }
        Act::Cmd(MARKER) => a.flow_marker(),
        Act::Cmd(SUGGEST) => {
            if let Some(s) = a.suggestion() {
                a.flow_style(s.style);
            }
        }
        Act::Pick(STYLE, k) => {
            if a.state().project.tracks.is_empty() {
                a.state().qs_style = Some(k);
            } else {
                a.flow_style(k);
            }
        }
        Act::Pick(TARGET, n) => {
            let t = Target::ALL[n.min(2)];
            if a.state().project.tracks.is_empty() {
                a.state().qs_target = Some(t);
            } else if a.state().project.style.is_empty() {
                a.audition_target(t, true);
            } else {
                a.audition_target(t, false);
            }
        }
        Act::Pick(BOTHER, n) => a.flow_bother(Bother::ALL[n.min(Bother::ALL.len() - 1)]),
        Act::Pick(AB, n) => a.flow_ab(n == 0),
        Act::Cmd(PLAY) => views::command(a, views::Cmd::Play, shared),
        Act::Pick(PAGE, pg) => set_page(shared, pg),
        Act::Cmd(RENDER) => a.flow_render(shared),
        Act::Cmd(CANCEL) => views::command(a, views::Cmd::Cancel, shared),
        Act::Cmd(OPEN) => {
            let done = a.state().outcome.as_ref().map(|o| o.folder.clone());
            let dir = done.unwrap_or_else(|| a.masters_dir());
            if dir.exists() {
                crate::lab::flow_ops::open_path(&dir);
            } else {
                a.status("Nothing rendered yet: RENDER makes the folder");
            }
        }
        Act::Pick(FIXIT, k) => {
            let fixes: Vec<_> = a
                .readiness()
                .into_iter()
                .flat_map(|s| {
                    s.issues
                        .into_iter()
                        .filter(|i| i.level >= Level::Warn)
                        .take(2)
                        .filter_map(|i| i.fix)
                        .collect::<Vec<_>>()
                })
                .collect();
            if let Some(f) = fixes.get(k) {
                a.apply_fix(f);
            }
        }
        Act::Cmd(KEEP) => {
            let n = a.keep_version("");
            a.status(&format!("Kept as v{n}: add a note of what changed"));
        }
        Act::Pick(HEAR, n) => {
            a.pick_compare(n as u32);
            a.hear_version(n as u32);
        }
        Act::Pick(RESTORE, n) => a.restore_version(n as u32),
        Act::Cmd(COMPARE) => a.compare_versions(),
        Act::Pick(PACKAGE, n) => {
            if let Some(arc) = app() {
                crate::lab::flow_ops::start_package(
                    arc,
                    if n == 1 {
                        nirumasterlab_core::codec::Mp3Mode::V0
                    } else {
                        nirumasterlab_core::codec::Mp3Mode::Cbr320
                    },
                );
            }
        }
        Act::Cmd(FEEDBACK) => a.browse(
            crate::lab::app::Pending::Feedback,
            "The client's feedback (Feedback.txt)",
            &["txt", "text", "md"],
            false,
            "feedback",
        ),
        Act::Pick(NOTE_PLAY, k) => a.play_note(k),
        Act::Pick(NOTE_DONE, k) => a.toggle_note_done(k),
        Act::Cmd(SKIP) => prefs::update(|p| p.skip_quickstart = !p.skip_quickstart),
        Act::Cmd(FULL) => set_page(shared, PAGE_ALBUM),
        _ => return false,
    }
    a.changed();
    true
}

/// The page's keys: Tab, Shift+Tab, Up and Down move the keyboard's
/// control, Enter presses it, Alt+Right and Alt+Left (Page Down, Page Up)
/// change steps, Escape lets go of the control.
pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let all = controls(ID_START);
    let n = all.len();
    let cur = FOCUS.load(Ordering::Relaxed);
    let step = |d: isize| {
        if n == 0 {
            return;
        }
        let k = if cur >= n {
            if d > 0 {
                0
            } else {
                n - 1
            }
        } else {
            (cur as isize + d).rem_euclid(n as isize) as usize
        };
        FOCUS.store(k, Ordering::Relaxed);
    };
    match ev.key {
        Some(Key::Right) | Some(Key::PageDown) if ev.alt || ev.key == Some(Key::PageDown) => {
            FOCUS.store(usize::MAX, Ordering::Relaxed);
            a.flow_next();
        }
        Some(Key::Left) | Some(Key::PageUp) if ev.alt || ev.key == Some(Key::PageUp) => {
            FOCUS.store(usize::MAX, Ordering::Relaxed);
            a.flow_back();
        }
        Some(Key::Tab) => step(if ev.shift { -1 } else { 1 }),
        Some(Key::Down) => step(1),
        Some(Key::Up) => step(-1),
        Some(Key::Escape) if cur != usize::MAX => FOCUS.store(usize::MAX, Ordering::Relaxed),
        Some(Key::Enter) => match all.get(cur) {
            Some((r, Act::Field(f))) => {
                fields::press(*f, r.x + r.w - 2.0, false, false, shared);
            }
            Some((_, act)) => {
                let act = *act;
                activate(a, act, shared);
            }
            None => a.flow_next(),
        },
        _ => return false,
    }
    a.changed();
    true
}

/// A new project or step: the keyboard's control starts over.
pub fn reset_focus() {
    FOCUS.store(usize::MAX, Ordering::Relaxed);
}

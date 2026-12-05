//! The quick start: four steps to a master. 1 the songs (dropped on the
//! window or added), 2 the style (the one the mixes suggest is marked)
//! and how loud, 3 what you release on, 4 MASTER ALBUM. The result plays
//! straight away with the summary bar showing what is ready; every page
//! stays there for fine-tuning. It opens on first launch and with New;
//! "Open on the Album page" skips it from then on (remembered).
use crate::lab::app::app;
use crate::lab::fields::{self, FieldId};
use crate::lab::summary::{colour, lamp, wrap};
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, hit, ink, mmss, Act};
use crate::lab::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{button, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::Shared;
use nirumasterlab_core::checks::Level;
use nirumasterlab_core::easy::{Bundle, Target, STYLES};
use std::sync::atomic::Ordering;

pub const ID_START: u32 = 26;

const ADD_FILES: u32 = 1;
const ADD_FOLDER: u32 = 2;
pub const STYLE: u32 = 3;
pub const TARGET: u32 = 4;
pub const BUNDLE: u32 = 5;
pub const MASTER: u32 = 6;
const SKIP: u32 = 7;
const FULL: u32 = 8;
const REMOVE: u32 = 9;

/// A step's heading: a big number and a title.
fn step(c: &mut Canvas, x: f32, y: f32, pal: &Palette, n: &str, title: &str) {
    c.circle(x + 11.0, y + 11.0, 11.0, pal.accent, 0.9);
    c.text(
        Face::Sans,
        12.0,
        x + 11.0,
        y + 3.0,
        Align::Center,
        pal.lcd_bg,
        1.0,
        n,
    );
    c.text_spaced(
        Face::Sans,
        10.0,
        x + 30.0,
        y + 4.0,
        Align::Left,
        ink(pal),
        1.0,
        title,
        1.0,
    );
}

/// A choice button that can be wide and carry a second line.
#[allow(clippy::too_many_arguments)]
fn choice(
    c: &mut Canvas,
    r: R,
    pal: &Palette,
    label: &str,
    sub: &str,
    lit: bool,
    act: Act,
    help: &'static str,
) {
    button(c, r, pal, false, lit);
    if lit {
        c.circle(r.x + 9.0, r.y + r.h * 0.5, 3.0, pal.led, 1.0);
    }
    let x = r.x + if lit { 18.0 } else { 10.0 };
    if sub.is_empty() {
        c.text_spaced(
            Face::Sans,
            8.5,
            x,
            r.y + r.h * 0.5 - 5.5,
            Align::Left,
            pal.text,
            0.95,
            label,
            0.6,
        );
    } else {
        c.text_spaced(
            Face::Sans,
            8.5,
            x,
            r.y + 4.0,
            Align::Left,
            pal.text,
            0.95,
            label,
            0.6,
        );
        let s = fit(c, sub, 7.5, r.w - (x - r.x) - 6.0);
        c.text(
            Face::Sans,
            7.5,
            x,
            r.y + 16.0,
            Align::Left,
            pal.text,
            0.6,
            &s,
        );
    }
    hit(ID_START, r, act, help);
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_START);
    let Some(a) = app() else { return };
    let id = ID_START;
    let pf = prefs::get();
    // Title.
    c.text_spaced(
        Face::Sans,
        14.0,
        rect.x + 14.0,
        rect.y + 10.0,
        Align::Left,
        ink(pal),
        1.0,
        "QUICK START",
        1.5,
    );
    c.text(
        Face::Sans,
        9.5,
        rect.x + 140.0,
        rect.y + 13.0,
        Align::Left,
        ink(pal),
        0.7,
        "Four steps to a master. Every other page stays there for fine-tuning.",
    );
    btn(
        c,
        id,
        R::new(rect.right() - 104.0, rect.y + 8.0, 94.0, 22.0),
        pal,
        "FULL APP >",
        false,
        Act::Cmd(FULL),
        "The Album page and every tab",
    );
    btn(
        c,
        id,
        R::new(rect.right() - 304.0, rect.y + 8.0, 194.0, 22.0),
        pal,
        "OPEN ON THE ALBUM PAGE",
        pf.skip_quickstart,
        Act::Cmd(SKIP),
        "Skip the quick start from now on (remembered)",
    );
    let top = rect.y + 42.0;
    let h = rect.bottom() - top - 10.0;
    let gap = 14.0;
    let w1 = ((rect.w - 28.0 - 2.0 * gap) * 0.37).round();
    let w2 = ((rect.w - 28.0 - 2.0 * gap) * 0.33).round();
    let w3 = rect.w - 28.0 - 2.0 * gap - w1 - w2;
    let c1 = R::new(rect.x + 14.0, top, w1, h);
    let c2 = R::new(c1.right() + gap, top, w2, h);
    let c3 = R::new(c2.right() + gap, top, w3, h);

    // ---- 1: the songs.
    step(c, c1.x, c1.y, pal, "1", "YOUR SONGS");
    let al = a.state().project.album.title.clone();
    fields::field(
        c,
        id,
        R::new(c1.x, c1.y + 30.0, c1.w, 32.0),
        pal,
        "ALBUM TITLE",
        FieldId::AlbumTitle,
        &al,
        "The album's title (the masters folder is named after it)",
    );
    let zone = R::new(c1.x, c1.y + 72.0, c1.w, 58.0);
    let over = shared.drag_over.load(Ordering::Relaxed);
    c.rrect(
        zone,
        5.0,
        if over { pal.accent } else { Rgb::BLACK },
        if over { 0.35 } else { 0.18 },
    );
    let mut dx = zone.x + 4.0;
    while dx < zone.right() - 4.0 {
        c.line(
            dx,
            zone.y + 1.0,
            (dx + 6.0).min(zone.right() - 4.0),
            zone.y + 1.0,
            ink(pal),
            0.4,
            1.0,
        );
        c.line(
            dx,
            zone.bottom() - 1.0,
            (dx + 6.0).min(zone.right() - 4.0),
            zone.bottom() - 1.0,
            ink(pal),
            0.4,
            1.0,
        );
        dx += 10.0;
    }
    c.text(
        Face::Sans,
        10.5,
        zone.cx(),
        zone.y + 10.0,
        Align::Center,
        ink(pal),
        if over { 1.0 } else { 0.85 },
        if over {
            "Drop them here"
        } else {
            "Drop mixes or a folder on the window"
        },
    );
    let bw = (zone.w - 30.0) / 2.0;
    btn(
        c,
        id,
        R::new(zone.x + 10.0, zone.y + 30.0, bw, 20.0),
        pal,
        "ADD FILES",
        false,
        Act::Cmd(ADD_FILES),
        "Add mixes",
    );
    btn(
        c,
        id,
        R::new(zone.x + 20.0 + bw, zone.y + 30.0, bw, 20.0),
        pal,
        "ADD FOLDER",
        false,
        Act::Cmd(ADD_FOLDER),
        "Every mix in a folder, in name order",
    );
    // The track list with the input check.
    let issues = a.input_issues();
    let (titles, lens): (Vec<String>, Vec<f64>) = {
        let st = a.state();
        let lay = st.layout();
        (
            st.project.tracks.iter().map(|t| t.name()).collect(),
            lay.tracks.iter().map(|s| s.end - s.start).collect(),
        )
    };
    let mut y = zone.bottom() + 10.0;
    let rows = ((c1.bottom() - y - 24.0) / 19.0).max(1.0) as usize;
    if titles.is_empty() {
        for l in wrap(c, "Render the mixes from REAPER as 24-bit or 32-bit float WAV with no limiter on the master, peaking around -3 dBFS, or run the REAPER action NIRUX - Send to MASTERLAB.", 9.0, c1.w) {
            c.text(Face::Sans, 9.0, c1.x, y, Align::Left, ink(pal), 0.65, &l);
            y += 13.0;
        }
    }
    for (i, t) in titles.iter().enumerate().take(rows) {
        let r = R::new(c1.x, y, c1.w, 18.0);
        let mine = issues.iter().find(|x| x.0 == i).map(|x| &x.1);
        let lvl = mine
            .and_then(|v| v.iter().map(|x| x.level).max())
            .unwrap_or(Level::Pass);
        lamp(
            c,
            r.x + 6.0,
            r.cy(),
            colour(if lvl == Level::Info { Level::Pass } else { lvl }),
        );
        let note = mine
            .and_then(|v| v.iter().find(|x| x.level >= Level::Warn))
            .map(|x| x.text.clone())
            .unwrap_or_default();
        let name = fit(c, &format!("{}  {}", i + 1, t), 9.5, r.w * 0.5);
        c.text(
            Face::Sans,
            9.5,
            r.x + 16.0,
            r.y + 3.0,
            Align::Left,
            ink(pal),
            1.0,
            &name,
        );
        c.text(
            Face::Mono,
            8.5,
            r.x + r.w * 0.5 + 30.0,
            r.y + 4.0,
            Align::Right,
            ink(pal),
            0.7,
            &lens.get(i).map(|s| mmss(*s)).unwrap_or_default(),
        );
        if !note.is_empty() {
            let n = fit(c, &note, 8.0, r.w * 0.5 - 52.0);
            c.text(
                Face::Sans,
                8.0,
                r.x + r.w * 0.5 + 36.0,
                r.y + 4.0,
                Align::Left,
                crate::lab::views::AMBER,
                0.95,
                &n,
            );
        }
        c.text(
            Face::Sans,
            9.0,
            r.right() - 4.0,
            r.y + 2.0,
            Align::Right,
            ink(pal),
            0.5,
            "x",
        );
        hit(
            id,
            R::new(r.right() - 14.0, r.y, 14.0, 18.0),
            Act::Pick(REMOVE, i),
            "Remove this song",
        );
        y += 19.0;
    }
    if titles.len() > rows {
        c.text(
            Face::Sans,
            8.5,
            c1.x,
            y,
            Align::Left,
            ink(pal),
            0.6,
            &format!("and {} more (Album page)", titles.len() - rows),
        );
    }

    // ---- 2: the style and the loudness.
    step(c, c2.x, c2.y, pal, "2", "STYLE");
    let sugg = a.suggestion();
    let (qs_style, qs_target, qs_bundle) = {
        let st = a.state();
        (st.qs_style, st.qs_target, st.qs_bundle)
    };
    let chosen = qs_style.or(sugg.as_ref().map(|s| s.style));
    let line = match &sugg {
        Some(s) => s.reasons.first().cloned().unwrap_or_default(),
        None if titles.is_empty() => "The mixes suggest a style once they are in".into(),
        None => "Listening to the mixes...".into(),
    };
    let line = fit(c, &line, 8.5, c2.w);
    c.text(
        Face::Sans,
        8.5,
        c2.x,
        c2.y + 28.0,
        Align::Left,
        ink(pal),
        0.75,
        &line,
    );
    let cols = 2;
    let sw = (c2.w - 6.0) / cols as f32;
    let bh = 20.0;
    // The styles by group ("Heavy and dark", "General"), each under its
    // caption, in the order every list uses (`easy::listed`).
    let mut gy = c2.y + 40.0;
    for (g, gname) in nirumasterlab_core::easy::GROUPS.iter().enumerate() {
        let shown_styles: Vec<usize> = nirumasterlab_core::easy::listed()
            .into_iter()
            .filter(|&k| STYLES[k].group == g)
            .collect();
        caption(c, c2.x, gy, pal, &gname.to_uppercase());
        gy += 11.0;
        for (n, &k) in shown_styles.iter().enumerate() {
            let r = R::new(
                c2.x + (n % cols) as f32 * (sw + 6.0),
                gy + (n / cols) as f32 * (bh + 3.0),
                sw,
                bh,
            );
            let s = &STYLES[k];
            let suggested = sugg.as_ref().is_some_and(|x| x.style == k);
            let label = if suggested {
                format!("{} *", s.name.to_uppercase())
            } else {
                s.name.to_uppercase()
            };
            choice(
                c,
                r,
                pal,
                &label,
                "",
                chosen == Some(k),
                Act::Pick(STYLE, k),
                "Choose this style (* the mixes suggest it)",
            );
        }
        gy += shown_styles.len().div_ceil(cols) as f32 * (bh + 3.0) + 4.0;
    }
    let ty = gy + 4.0;
    caption(c, c2.x, ty, pal, "HOW LOUD");
    let style = chosen.unwrap_or(0);
    let tgt = qs_target.unwrap_or(STYLES[style].default);
    let tw = (c2.w - 12.0) / 3.0;
    for (n, t) in Target::ALL.into_iter().enumerate() {
        let r = R::new(c2.x + n as f32 * (tw + 6.0), ty + 12.0, tw, 30.0);
        choice(
            c,
            r,
            pal,
            &t.name().to_uppercase(),
            &format!("{:.1} LUFS", STYLES[style].lufs_of(t)),
            t == tgt,
            Act::Pick(TARGET, n),
            t.help(),
        );
    }
    if ty + 50.0 < c2.bottom() {
        let help = fit(c, tgt.help(), 8.0, c2.w);
        c.text(
            Face::Sans,
            8.0,
            c2.x,
            ty + 48.0,
            Align::Left,
            ink(pal),
            0.6,
            &help,
        );
    }
    if ty + 100.0 < c2.bottom() {
        crate::lab::between::draw_start(c, id, R::new(c2.x, ty + 64.0, c2.w, 36.0), pal, style);
    }
    // 0.15: the style's presets (its variants), and how to listen.
    let vy = ty + 108.0;
    if vy + 36.0 < c2.bottom() {
        caption(
            c,
            c2.x,
            vy,
            pal,
            &format!("VARIANTS OF {}", STYLES[style].name.to_uppercase()),
        );
        crate::lab::listen_view::chips(
            c,
            ID_START,
            R::new(c2.x, vy + 12.0, c2.w, 22.0),
            pal,
            style,
            &shared.preset_name(),
        );
        for (k, l) in [
            "A click plays it at once (from the loudest 15 s, looped), level matched.",
            "[ ] step the styles, 1 2 3 the targets, P listens through them all.",
        ]
        .iter()
        .enumerate()
        {
            if vy + 48.0 + k as f32 * 12.0 > c2.bottom() {
                break;
            }
            let t = fit(c, l, 8.0, c2.w);
            c.text(
                Face::Sans,
                8.0,
                c2.x,
                vy + 40.0 + k as f32 * 12.0,
                Align::Left,
                ink(pal),
                0.6,
                &t,
            );
        }
    }

    // ---- 3: what you release on; 4: master.
    step(c, c3.x, c3.y, pal, "3", "RELEASE ON");
    let chosen_b = qs_bundle
        .or_else(|| Bundle::parse(&pf.bundle))
        .unwrap_or(Bundle::BandcampStreaming);
    for (n, b) in Bundle::ALL.into_iter().enumerate() {
        let r = R::new(c3.x, c3.y + 30.0 + n as f32 * 34.0, c3.w, 30.0);
        choice(
            c,
            r,
            pal,
            &b.name().to_uppercase(),
            b.help(),
            b == chosen_b,
            Act::Pick(BUNDLE, n),
            "What gets made",
        );
    }
    let my = c3.y + 30.0 + 7.0 * 34.0 + 10.0;
    step(c, c3.x, my, pal, "4", "MASTER");
    let mb = R::new(
        c3.x,
        my + 28.0,
        c3.w,
        (c3.bottom() - my - 50.0).clamp(34.0, 52.0),
    );
    button(c, mb, pal, false, true);
    c.text_spaced(
        Face::Sans,
        13.0,
        mb.cx(),
        mb.cy() - 8.0,
        Align::Center,
        pal.text,
        1.0,
        "MASTER ALBUM",
        1.5,
    );
    hit(id, mb, Act::Cmd(MASTER), "Apply it all and listen");
    let dir = a.masters_dir();
    let home = std::env::var("HOME").unwrap_or_default();
    let mut shown = dir.to_string_lossy().to_string();
    if !home.is_empty() && shown.starts_with(&home) {
        shown = format!("~{}", &shown[home.len()..]);
    }
    let t = fit(c, &format!("Masters go to {shown}/"), 8.0, c3.w);
    c.text(
        Face::Sans,
        8.0,
        c3.x,
        mb.bottom() + 6.0,
        Align::Left,
        ink(pal),
        0.6,
        &t,
    );
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(ID_START, x, y) else {
        return false;
    };
    if crate::lab::between::clicked(act).is_some() {
        let qs = a.state().qs_style;
        let style = qs.or_else(|| a.suggestion().map(|s| s.style)).unwrap_or(0);
        crate::lab::between::start_click(a, act, style);
        // Heard at once when the songs are in (one undo step), as the
        // style and target clicks are.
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
        // 0.15: heard at once (mix adapted, as MASTER ALBUM makes it),
        // keeping the target word chosen; with no songs only chosen.
        Act::Pick(STYLE, k) => {
            if a.state().project.tracks.is_empty() {
                a.state().qs_style = Some(k);
            } else {
                let t = a
                    .state()
                    .qs_target
                    .unwrap_or(STYLES[k.min(STYLES.len() - 1)].default);
                a.audition_style(k, t);
            }
        }
        Act::Pick(TARGET, n) => {
            let t = Target::ALL[n.min(2)];
            if a.state().project.tracks.is_empty() {
                a.state().qs_target = Some(t);
            } else {
                a.audition_target(t, true);
            }
        }
        Act::Pick(BUNDLE, n) => {
            let b = Bundle::ALL[n.min(6)];
            a.state().qs_bundle = Some(b);
            prefs::update(|p| p.bundle = b.key().into());
        }
        Act::Cmd(MASTER) => a.master_album(),
        Act::Cmd(SKIP) => prefs::update(|p| p.skip_quickstart = !p.skip_quickstart),
        Act::Cmd(FULL) => set_page(shared, PAGE_ALBUM),
        _ => return false,
    }
    a.changed();
    true
}

//! The Tonal page: the master's long-term spectrum (the selected track or
//! the whole album) against the style's target curve and its tolerance,
//! and against the reference track; the style chooser; and the monitor
//! calibration (the reference noise level and SPL, the target SPL).
use crate::lab::app::app;
use crate::lab::fields::{self, FieldId};
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, ink, mono, panel, txt, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::tonal;
use std::sync::atomic::{AtomicBool, Ordering};

pub const ID_TONAL: u32 = 18;

const STYLE: u32 = 1;
const SCOPE: u32 = 2;
const AUTO_STYLE: u32 = 3;
const PANEL: u32 = 4;
const REF_ROW: u32 = 5;
const REF_ADD: u32 = 10;
const REF_REMOVE: u32 = 11;
const REF_UP: u32 = 12;
const REF_DOWN: u32 = 13;
const REF_PLAY: u32 = 14;

/// Show the album's average instead of the selected track.
static ALBUM: AtomicBool = AtomicBool::new(false);
/// The right column shows the reference list instead of the styles.
static REFS: AtomicBool = AtomicBool::new(false);

/// Show the reference list (the REFERENCES tab of the right column).
pub fn show_references(on: bool) {
    REFS.store(on, Ordering::Relaxed);
}

/// The style used: the project's, else the preset's category.
pub fn style(shared: &Shared, p: &nirumasterlab_core::project::Project) -> String {
    if !p.style.is_empty() {
        return p.style.clone();
    }
    tonal::style_of_preset(&shared.preset_name()).unwrap_or_else(|| "Doom".into())
}

/// The power mean of the spectra of several tracks.
pub fn average(specs: &[&Vec<(f32, f32)>]) -> Vec<(f32, f32)> {
    let Some(first) = specs.first() else {
        return Vec::new();
    };
    first
        .iter()
        .map(|(f, _)| {
            let vals: Vec<f32> = specs
                .iter()
                .filter_map(|s| s.iter().find(|p| (p.0 - f).abs() < 0.01 * f).map(|p| p.1))
                .collect();
            let p: f32 =
                vals.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / vals.len().max(1) as f32;
            (*f, 10.0 * p.max(1e-12).log10())
        })
        .collect()
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    clear_hits(ID_TONAL);
    let Some(a) = app() else { return };
    let st = a.state();
    let album = ALBUM.load(Ordering::Relaxed);
    let style_name = style(shared, &st.project);
    let spec: Vec<(f32, f32)> = if album {
        let all: Vec<&Vec<(f32, f32)>> = (0..st.project.tracks.len())
            .filter_map(|i| st.info(i).map(|x| &x.tonal))
            .filter(|v| !v.is_empty())
            .collect();
        average(&all)
    } else {
        st.info(st.selected)
            .map(|x| x.tonal.clone())
            .unwrap_or_default()
    };
    let reference = st.ref_spectrum.clone();
    let has_ref = !reference.is_empty();
    let sel = st.selected;
    let title = st
        .project
        .tracks
        .get(sel)
        .map(|t| t.name())
        .unwrap_or_default();
    drop(st);
    let target = tonal::target_for(&style_name);
    // The graph.
    let gw = rect.w - 330.0;
    let g = R::new(rect.x + 44.0, rect.y + 40.0, gw - 54.0, rect.h - 210.0);
    caption(
        c,
        rect.x + 10.0,
        rect.y + 10.0,
        pal,
        &format!(
            "TONAL BALANCE: {} AGAINST THE {} TARGET{}",
            if album {
                "THE ALBUM (AVERAGE)".to_string()
            } else {
                format!("TRACK {} {}", sel + 1, title.to_uppercase())
            },
            nirumasterlab_core::easy::style_label(&style_name).to_uppercase(),
            if has_ref { " AND THE REFERENCE" } else { "" }
        ),
    );
    c.rrect_stroke(g, 2.0, ink(pal), 0.2, 1.0);
    let (lo, hi) = (-30.0f32, 12.0f32);
    let fx = |f: f32| g.x + g.w * ((f / 20.0).ln() / (1000.0f32).ln()).clamp(0.0, 1.0);
    let fy = |d: f32| g.bottom() - g.h * ((d - lo) / (hi - lo)).clamp(0.0, 1.0);
    for f in [
        31.5f32, 63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
    ] {
        let x = fx(f);
        c.line(x, g.y, x, g.bottom(), ink(pal), 0.07, 1.0);
        let label = if f >= 1000.0 {
            format!("{}k", f / 1000.0)
        } else {
            format!("{f}")
        };
        mono(c, x, g.bottom() + 3.0, Align::Center, pal, 0.6, &label);
    }
    let mut d = lo;
    while d <= hi {
        c.line(
            g.x,
            fy(d),
            g.right(),
            fy(d),
            ink(pal),
            if d == 0.0 { 0.2 } else { 0.06 },
            1.0,
        );
        mono(
            c,
            g.x - 4.0,
            fy(d) - 6.0,
            Align::Right,
            pal,
            0.5,
            &format!("{d:.0}"),
        );
        d += 6.0;
    }
    if let Some(t) = target {
        // The tolerance band and the target.
        let upper: Vec<(f32, f32)> = t
            .curve
            .iter()
            .zip(&t.tolerance)
            .map(|((f, v), tol)| (fx(*f), fy(v + tol)))
            .collect();
        let mut band = upper.clone();
        band.extend(
            t.curve
                .iter()
                .zip(&t.tolerance)
                .rev()
                .map(|((f, v), tol)| (fx(*f), fy(v - tol))),
        );
        c.polygon(&band, pal.accent, 0.12);
        let pts: Vec<(f32, f32)> = t.curve.iter().map(|(f, v)| (fx(*f), fy(*v))).collect();
        c.polyline(&pts, pal.accent, 0.9, 1.5);
    }
    if has_ref {
        let pts: Vec<(f32, f32)> = reference
            .iter()
            .filter(|p| p.0 >= 20.0 && p.1 > -80.0)
            .map(|(f, v)| (fx(*f), fy(*v)))
            .collect();
        c.polyline(&pts, ink(pal), 0.35, 1.2);
    }
    if !spec.is_empty() {
        let pts: Vec<(f32, f32)> = spec
            .iter()
            .filter(|p| p.0 >= 20.0 && p.1 > -80.0)
            .map(|(f, v)| (fx(*f), fy(*v)))
            .collect();
        c.polyline(&pts, ink(pal), 1.0, 2.0);
    } else {
        txt(
            c,
            g.x + 12.0,
            g.y + 12.0,
            pal,
            0.6,
            "No master measured yet: add mixes and wait a moment.",
        );
    }
    // The legend.
    let ly = g.bottom() + 20.0;
    c.line(g.x, ly + 6.0, g.x + 24.0, ly + 6.0, ink(pal), 1.0, 2.0);
    txt(c, g.x + 30.0, ly, pal, 0.8, "Master");
    c.line(
        g.x + 100.0,
        ly + 6.0,
        g.x + 124.0,
        ly + 6.0,
        pal.accent,
        0.9,
        1.5,
    );
    txt(
        c,
        g.x + 130.0,
        ly,
        pal,
        0.8,
        &format!(
            "{} target and tolerance",
            nirumasterlab_core::easy::style_label(&style_name)
        ),
    );
    if has_ref {
        c.line(
            g.x + 340.0,
            ly + 6.0,
            g.x + 364.0,
            ly + 6.0,
            ink(pal),
            0.35,
            1.2,
        );
        txt(c, g.x + 370.0, ly, pal, 0.8, "Reference (level matched)");
    }
    // The verdict.
    if let (Some(t), false) = (target, spec.is_empty()) {
        let rep = tonal::compare(&spec, t, has_ref.then_some(&reference[..]));
        let mut y = ly + 22.0;
        for s in rep.summary.iter().take(6) {
            txt(c, g.x, y, pal, 0.95, s);
            y += 15.0;
        }
        txt(
            c,
            g.x,
            y,
            pal,
            0.7,
            &format!(
                "Tilt against the target: {:+.2} dB per octave",
                rep.tilt_db_per_octave
            ),
        );
    }
    // The master against the chosen reference: tone, width, punch.
    if let Some((name, d)) = crate::lab::refs::difference(a, album) {
        let dx = g.x + g.w * 0.5;
        let mut y = ly + 22.0;
        caption(
            c,
            dx,
            y,
            pal,
            &format!("AGAINST THE REFERENCE: {}", name.to_uppercase()),
        );
        for l in d.lines() {
            y += 15.0;
            let l = fit(c, &l, 9.5, g.right() - dx);
            txt(c, dx, y, pal, 0.95, &l);
        }
    }
    // The right column: scope, styles, calibration.
    let x = rect.right() - 310.0;
    let w = 300.0;
    btn(
        c,
        ID_TONAL,
        R::new(x, rect.y + 8.0, 96.0, 22.0),
        pal,
        "TRACK",
        !album,
        Act::Pick(SCOPE, 0),
        "The selected track's master",
    );
    btn(
        c,
        ID_TONAL,
        R::new(x + 100.0, rect.y + 8.0, 96.0, 22.0),
        pal,
        "ALBUM",
        album,
        Act::Pick(SCOPE, 1),
        "The average of every track's master",
    );
    let auto = app()
        .map(|a| a.state().project.style.is_empty())
        .unwrap_or(true);
    btn(
        c,
        ID_TONAL,
        R::new(x + 200.0, rect.y + 8.0, 96.0, 22.0),
        pal,
        "FROM PRESET",
        auto,
        Act::Cmd(AUTO_STYLE),
        "The target follows the preset's style",
    );
    let sy = rect.y + 40.0;
    let rows_h = rect.h - 240.0;
    panel(c, R::new(x, sy, w, rows_h), pal, "");
    let refs_on = REFS.load(Ordering::Relaxed);
    for (k, (label, help)) in [
        ("STYLE TARGET", "The styles' tonal targets"),
        ("REFERENCES", "Your reference tracks: add, pick, order"),
    ]
    .into_iter()
    .enumerate()
    {
        btn(
            c,
            ID_TONAL,
            R::new(x + 6.0 + k as f32 * 116.0, sy + 5.0, 112.0, 18.0),
            pal,
            label,
            refs_on == (k == 1),
            Act::Pick(PANEL, k),
            help,
        );
    }
    if refs_on {
        references(c, R::new(x, sy + 26.0, w, rows_h - 26.0), pal);
    } else {
        let styles: Vec<String> = crate::lab::sound::styles();
        let sy = sy + 12.0;
        let rows_h = rows_h - 12.0;
        let per = ((rows_h - 22.0) / 16.0).max(1.0) as usize;
        let cols = styles.len().div_ceil(per).max(1);
        let cw = (w - 16.0) / cols as f32;
        for (k, s) in styles.iter().enumerate() {
            let col = k / per;
            let row = k % per;
            let r = R::new(
                x + 8.0 + col as f32 * cw,
                sy + 18.0 + row as f32 * 16.0,
                cw - 4.0,
                15.0,
            );
            if *s == style_name {
                c.rrect(r, 2.0, ink(pal), 0.15);
            }
            let label = fit(c, nirumasterlab_core::easy::style_label(s), 9.0, cw - 8.0);
            c.text(
                Face::Sans,
                9.0,
                r.x + 3.0,
                r.y + 1.0,
                Align::Left,
                ink(pal),
                0.95,
                &label,
            );
            crate::lab::widgets::hit(ID_TONAL, r, Act::Pick(STYLE, k), "Use this style's target");
        }
    }
    // Calibration.
    let cy = rect.bottom() - 190.0;
    panel(c, R::new(x, cy, w, 186.0), pal, "MONITOR CALIBRATION");
    let mon = crate::lab::monitor::shared();
    let half = (w - 24.0) / 2.0;
    let num = |v: f32| format!("{v:.1}");
    fields::field(
        c,
        ID_TONAL,
        R::new(x + 8.0, cy + 18.0, half, 30.0),
        pal,
        "NOISE LEVEL DBFS",
        FieldId::MonRefDbfs,
        &num(mon.ref_dbfs.get()),
        "The calibration noise's RMS (dBFS)",
    );
    fields::field(
        c,
        ID_TONAL,
        R::new(x + 16.0 + half, cy + 18.0, half, 30.0),
        pal,
        "IT READS DB SPL",
        FieldId::MonRefSpl,
        &num(mon.ref_spl.get()),
        "What one speaker measures with the noise at volume 0 (C, slow)",
    );
    fields::field(
        c,
        ID_TONAL,
        R::new(x + 8.0, cy + 58.0, half, 30.0),
        pal,
        "TARGET DB SPL",
        FieldId::MonTargetSpl,
        &num(mon.target_spl.get()),
        "Your listening level (79 for small rooms)",
    );
    fields::field(
        c,
        ID_TONAL,
        R::new(x + 16.0 + half, cy + 58.0, half, 30.0),
        pal,
        "DIM DB",
        FieldId::MonDim,
        &num(mon.dim_db.get()),
        "How far DIM turns down",
    );
    let lines = [
        "1. NOISE in the monitor strip plays pink noise.".to_string(),
        "2. Measure one speaker at the listening place".to_string(),
        "   (C weighted, slow) and type the reading above.".to_string(),
        format!(
            "Program at {:.1} LUFS plays at {:.0} dB SPL now.",
            mon.target_lufs(),
            mon.target_spl.get()
        ),
    ];
    for (k, l) in lines.iter().enumerate() {
        c.text(
            Face::Sans,
            8.5,
            x + 8.0,
            cy + 100.0 + k as f32 * 14.0,
            Align::Left,
            ink(pal),
            0.75,
            l,
        );
    }
}

/// The reference list: buttons, then one row per reference.
fn references(c: &mut Canvas, r: R, pal: &Palette) {
    let Some(a) = app() else { return };
    let (list, loaded, sel, playing) = {
        let st = a.state();
        (
            st.project.references.clone(),
            st.loaded_ref,
            st.project.reference_sel,
            a.ctl.reference.load(Ordering::Relaxed),
        )
    };
    let bw = (r.w - 16.0 - 16.0) / 5.0;
    for (k, (label, cmd, help, lit)) in [
        ("ADD", REF_ADD, "Add a reference track", false),
        (
            "REMOVE",
            REF_REMOVE,
            "Take the chosen reference out of the list",
            false,
        ),
        ("UP", REF_UP, "Move the chosen reference up", false),
        ("DOWN", REF_DOWN, "Move the chosen reference down", false),
        (
            "PLAY",
            REF_PLAY,
            "Hear the reference, level matched, at the same place (R)",
            playing,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        btn(
            c,
            ID_TONAL,
            R::new(r.x + 8.0 + k as f32 * (bw + 4.0), r.y + 4.0, bw, 20.0),
            pal,
            label,
            lit,
            Act::Cmd(cmd),
            help,
        );
    }
    let mut y = r.y + 32.0;
    if list.is_empty() {
        txt(
            c,
            r.x + 8.0,
            y,
            pal,
            0.6,
            "No references yet: ADD one or more",
        );
        txt(
            c,
            r.x + 8.0,
            y + 15.0,
            pal,
            0.6,
            "finished masters you like.",
        );
    }
    let chosen = loaded.unwrap_or(sel);
    let p = a.state().project.clone();
    for (k, f) in list.iter().enumerate() {
        if y + 16.0 > r.bottom() - 34.0 {
            break;
        }
        let row = R::new(r.x + 6.0, y, r.w - 12.0, 16.0);
        if k == chosen {
            c.rrect(row, 2.0, ink(pal), 0.15);
        }
        let known = crate::lab::refs::known(&p.resolve(f));
        let lufs = known
            .map(|x| format!("{:.1} LUFS", x.lufs))
            .unwrap_or_default();
        let name = format!("{}  {}", k + 1, crate::lab::refs::name_of(f));
        let name = fit(c, &name, 9.0, row.w - 80.0);
        c.text(
            Face::Sans,
            9.0,
            row.x + 3.0,
            row.y + 1.0,
            Align::Left,
            ink(pal),
            0.95,
            &name,
        );
        mono(
            c,
            row.right() - 4.0,
            row.y + 1.0,
            Align::Right,
            pal,
            0.7,
            &lufs,
        );
        crate::lab::widgets::hit(
            ID_TONAL,
            row,
            Act::Pick(REF_ROW, k),
            "Choose this reference (Shift+R the next, Alt+R the one before)",
        );
        y += 17.0;
    }
    c.text(
        Face::Sans,
        8.5,
        r.x + 8.0,
        r.bottom() - 28.0,
        Align::Left,
        ink(pal),
        0.65,
        "Shift+R next, Alt+R before, R master/reference:",
    );
    c.text(
        Face::Sans,
        8.5,
        r.x + 8.0,
        r.bottom() - 15.0,
        Align::Left,
        ink(pal),
        0.65,
        "level matched, at the same place in the song.",
    );
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, _shared: &Shared) -> bool {
    let Some(a) = app() else { return false };
    let found = find(ID_TONAL, x, y);
    match ev {
        MouseEvent::Down { button: 1, .. } => {
            let Some((_, act, _)) = found else {
                return false;
            };
            match act {
                Act::Pick(SCOPE, k) => ALBUM.store(k == 1, Ordering::Relaxed),
                Act::Pick(STYLE, k) => {
                    let s = crate::lab::sound::styles()
                        .get(k)
                        .cloned()
                        .unwrap_or_default();
                    a.edit("Tonal target", |p, _| p.style = s);
                }
                Act::Cmd(AUTO_STYLE) => a.edit("Tonal target", |p, _| p.style.clear()),
                Act::Pick(PANEL, k) => REFS.store(k == 1, Ordering::Relaxed),
                Act::Pick(REF_ROW, k) => crate::lab::refs::pick(a, k),
                Act::Cmd(REF_ADD) => crate::lab::refs::add(a),
                Act::Cmd(cmd @ (REF_REMOVE | REF_UP | REF_DOWN | REF_PLAY)) => {
                    let k = {
                        let st = a.state();
                        st.loaded_ref.unwrap_or(st.project.reference_sel)
                    };
                    match cmd {
                        REF_REMOVE => crate::lab::refs::remove(a, k),
                        REF_UP => crate::lab::refs::move_ref(a, k, -1),
                        REF_DOWN => crate::lab::refs::move_ref(a, k, 1),
                        _ => crate::lab::views::command(a, crate::lab::views::Cmd::Ref, _shared),
                    }
                }
                _ => return false,
            }
            a.changed();
            true
        }
        MouseEvent::Wheel { dy, shift } => match found {
            Some((_, Act::Field(f), _)) => crate::lab::views::wheel_field(a, f, dy, shift),
            _ => false,
        },
        _ => false,
    }
}

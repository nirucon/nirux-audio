//! The PULSE editor: the step grid (eight voices), the pattern and scene
//! choices, the selected voice's settings, and PULSE's strip on MIX.
//! Everything works with a left click, a drag or the scroll wheel (a
//! touchpad): no right-click-only actions.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]
use crate::damb::scope;
use crate::params::*;
use crate::pulse::{self, Step, DEFAULT_VEL, RES_NAMES};
use crate::ui::{self, key_cap, mono, txt, AMBER, GREEN, INK, INK_DIM, RED, SLOT};
use crate::ui2::PULSE_COLOR;
use niruaudio::gui::canvas::{Align, Canvas, R};
use niruaudio::gui::editor::{self, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{BrowseRequest, Gesture, Shared};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

/// The PULSE page's display.
pub const PULSE: u32 = 34;

/// Tools for the grid.
pub const TOOLS: [&str; 4] = ["STEP", "VEL", "PROB", "RATCHET"];
const T_STEP: usize = 0;
const T_VEL: usize = 1;
const T_PROB: usize = 2;
const T_RATCHET: usize = 3;

static EDIT_PAT: AtomicUsize = AtomicUsize::new(0);
static STEP_PAGE: AtomicUsize = AtomicUsize::new(0);
static SEL_VOICE: AtomicUsize = AtomicUsize::new(0);
static TOOL: AtomicUsize = AtomicUsize::new(0);
static GEN: AtomicU64 = AtomicU64::new(0);
/// Times the whole page was drawn (for the drawing cost tests).
pub(crate) static DRAWN: AtomicU64 = AtomicU64::new(0);
/// A drag painting steps: (tool, the value it paints).
static PAINT: Mutex<Option<(usize, Step)>> = Mutex::new(None);
static LAST_DOWN: Mutex<Option<(f32, f32, std::time::Instant)>> = Mutex::new(None);

fn bump() {
    GEN.fetch_add(1, Ordering::Relaxed);
}

pub fn edit_pattern() -> usize {
    EDIT_PAT.load(Ordering::Relaxed)
}

pub fn selected_voice() -> usize {
    SEL_VOICE.load(Ordering::Relaxed)
}

pub fn set_selected_voice(v: usize) {
    SEL_VOICE.store(v.min(PULSE_VOICES - 1), Ordering::Relaxed);
    bump();
}

pub fn set_edit_pattern(p: usize) {
    EDIT_PAT.store(p.min(PULSE_PATTERNS - 1), Ordering::Relaxed);
    bump();
}

pub fn set_tool(t: usize) {
    TOOL.store(t.min(TOOLS.len() - 1), Ordering::Relaxed);
    bump();
}

// ------------------------------------------------------------- layout

pub struct PulseLayout {
    pub run: R,
    pub fill: R,
    /// Patterns 1..8, VAR and FILL.
    pub pats: [R; PULSE_PATTERNS],
    pub res: [R; 4],
    pub pages: [R; 4],
    /// The scene map: the pattern each scene plays.
    pub scenes: [R; SCENE_COUNT],
    pub tools: [R; 4],
    /// The voices' rows: name, mute, length - and +.
    pub names: [R; PULSE_VOICES],
    pub mutes: [R; PULSE_VOICES],
    pub len_dn: [R; PULSE_VOICES],
    pub len_up: [R; PULSE_VOICES],
    pub grid: R,
    pub cell_w: f32,
    pub cell_h: f32,
    /// The selected voice's panel.
    pub panel: R,
    pub variants: R,
    /// Knobs: (centre x, centre y, parameter row).
    pub knobs: [(f32, f32, usize); 8],
    pub choke: R,
    pub load: R,
    pub clear: R,
    pub import: R,
}

pub const KNOB: f32 = 34.0;
const KNOB_ROWS: [usize; 8] = [
    PV_TUNE, PV_DECAY, PV_TONE, PV_DRIVE, PV_PAN, PV_LEVEL, PV_VEL, PV_FX,
];
const KNOB_LABELS: [&str; 8] = [
    "Tune", "Decay", "Tone", "Drive", "Pan", "Level", "Velocity", "FX Send",
];

pub fn layout(r: R) -> PulseLayout {
    let x = r.x + 6.0;
    let y0 = r.y + 6.0;
    let run = R::new(x, y0, 66.0, 28.0);
    let fill = R::new(x + 70.0, y0, 52.0, 28.0);
    let px = x + 134.0;
    let pats = std::array::from_fn(|i| {
        let w = if i < 8 { 30.0 } else { 40.0 };
        let xx = if i < 8 {
            px + i as f32 * 32.0
        } else {
            px + 8.0 * 32.0 + (i - 8) as f32 * 42.0
        };
        R::new(xx, y0, w, 28.0)
    });
    let rx = px + 8.0 * 32.0 + 2.0 * 42.0 + 12.0;
    let res = std::array::from_fn(|i| R::new(rx + i as f32 * 42.0, y0, 40.0, 28.0));
    let gx = x + 124.0;
    let cell_w = 30.0;
    let cell_h = 28.0;
    let grid = R::new(gx, r.y + 74.0, cell_w * 16.0, cell_h * PULSE_VOICES as f32);
    // The step pages under the grid, at its right.
    let pgx = grid.right() - 4.0 * 52.0 + 2.0;
    let pages =
        std::array::from_fn(|i| R::new(pgx + i as f32 * 52.0, grid.bottom() + 6.0, 50.0, 20.0));
    let scenes = std::array::from_fn(|i| R::new(gx + i as f32 * 30.0, r.y + 42.0, 28.0, 24.0));
    let tx = gx + 8.0 * 30.0 + 10.0;
    let tools = std::array::from_fn(|i| {
        let w = if i == T_RATCHET { 58.0 } else { 42.0 };
        let xx = tx + [0.0, 44.0, 88.0, 132.0][i];
        R::new(xx, r.y + 42.0, w, 24.0)
    });
    let row = |v: usize| grid.y + v as f32 * cell_h;
    let names = std::array::from_fn(|v| R::new(x, row(v) + 2.0, 74.0, cell_h - 4.0));
    let mutes = std::array::from_fn(|v| R::new(x + 76.0, row(v) + 5.0, 18.0, cell_h - 10.0));
    let len_dn = std::array::from_fn(|v| R::new(x + 96.0, row(v) + 5.0, 10.0, cell_h - 10.0));
    let len_up = std::array::from_fn(|v| R::new(x + 108.0, row(v) + 5.0, 10.0, cell_h - 10.0));
    let panel = R::new(
        grid.right() + 14.0,
        r.y + 42.0,
        r.right() - grid.right() - 20.0,
        r.h - 48.0,
    );
    let variants = R::new(panel.x + 8.0, panel.y + 30.0, panel.w - 16.0, 24.0);
    let kw = (panel.w - 16.0) / 4.0;
    let knobs = std::array::from_fn(|i| {
        let cx = panel.x + 8.0 + kw * ((i % 4) as f32 + 0.5);
        let cy = panel.y + 98.0 + (i / 4) as f32 * 70.0;
        (cx, cy, KNOB_ROWS[i])
    });
    let choke = R::new(panel.x + 52.0, panel.y + 190.0, panel.w - 60.0, 22.0);
    let load = R::new(panel.x + 8.0, panel.y + 222.0, 70.0, 24.0);
    let clear = R::new(panel.x + 82.0, panel.y + 222.0, 24.0, 24.0);
    let import = R::new(panel.right() - 104.0, panel.y + 222.0, 96.0, 24.0);
    PulseLayout {
        run,
        fill,
        pats,
        res,
        pages,
        scenes,
        tools,
        names,
        mutes,
        len_dn,
        len_up,
        grid,
        cell_w,
        cell_h,
        panel,
        variants,
        knobs,
        choke,
        load,
        clear,
        import,
    }
}

fn pat_name(p: usize) -> String {
    match p {
        PAT_VAR => "VAR".into(),
        PAT_FILL => "FILL".into(),
        _ => format!("{}", p + 1),
    }
}

/// The step under (x, y): (voice, step index).
fn cell_at(l: &PulseLayout, x: f32, y: f32) -> Option<(usize, usize)> {
    if !l.grid.contains(x, y) {
        return None;
    }
    let v = ((y - l.grid.y) / l.cell_h) as usize;
    let c = ((x - l.grid.x) / l.cell_w) as usize;
    let s = STEP_PAGE.load(Ordering::Relaxed) * 16 + c.min(15);
    Some((v.min(PULSE_VOICES - 1), s))
}

/// The step a voice is on now (when the edited pattern is playing).
fn playhead(shared: &Shared, v: usize, len: usize) -> Option<usize> {
    let sc = &shared.scope;
    let playing = sc[scope::PULSE_PAT].get() as usize;
    if sc[scope::PULSE_RUN].get() < 0.5 || playing != edit_pattern() + 1 {
        return None;
    }
    let k = sc[scope::PULSE_K].get() as i64;
    (v < PULSE_VOICES).then(|| k.rem_euclid(len.max(1) as i64) as usize)
}

// ------------------------------------------------------------- drawing

/// A voice's name on the left of the grid, lit by `flash` (0..1) when it
/// plays.
/// The name is the pad's (0.23, `kit::pad_name`), shortened to fit; a
/// missing sample marks the tile in red.
fn name_tile(c: &mut Canvas, nm: R, shared: &Shared, v: usize, selected: bool, flash: f32) {
    let name = crate::kit::short_name(&crate::kit::pad_name(shared, v), 11);
    let missing = shared
        .scope
        .get(scope::PAD_MISSING)
        .is_some_and(|m| (m.get() as u32) >> v & 1 == 1);
    c.rrect(
        nm,
        3.0,
        if selected {
            PULSE_COLOR.mix(Rgb::BLACK, 0.35)
        } else {
            Rgb(40, 38, 36)
        },
        1.0,
    );
    if flash > 0.05 {
        c.rrect(nm, 3.0, PULSE_COLOR, 0.35 * flash.min(1.0));
    }
    txt(
        c,
        nm.x + 6.0,
        nm.y + 17.0,
        9.5,
        Align::Left,
        if missing {
            RED
        } else if selected {
            INK
        } else {
            INK_DIM
        },
        &name,
    );
    if missing {
        c.rrect_stroke(nm, 3.0, RED, 0.9, 1.2);
    }
}

/// The cell of step `s` of voice `v` on the shown step page, if shown.
fn step_cell(l: &PulseLayout, v: usize, s: usize) -> Option<R> {
    let col = s.checked_sub(STEP_PAGE.load(Ordering::Relaxed) * 16)?;
    (col < 16).then(|| {
        R::new(
            l.grid.x + col as f32 * l.cell_w + 1.5,
            l.grid.y + v as f32 * l.cell_h + 1.5,
            l.cell_w - 3.0,
            l.cell_h - 3.0,
        )
    })
}

/// A voice's flash, as the overlay's look counts it.
fn flash_step(shared: &Shared, v: usize) -> u32 {
    let f = shared.scope[scope::PULSE_VLEV + v].get().min(1.0);
    if f > 0.05 {
        (f * 8.0).ceil() as u32
    } else {
        0
    }
}

/// What moves while PULSE plays, drawn over the page's cached picture:
/// the playhead and the voices' names flashing with their hits. Only
/// these strips are drawn again on every step (`overlay_look`).
pub fn overlay(c: &mut Canvas, r: R, shared: &Shared) -> Vec<R> {
    let l = layout(r);
    let ep = edit_pattern();
    let sel = selected_voice();
    let (_, lens) = pulse::header(shared, ep);
    let mut out = Vec::new();
    for v in 0..PULSE_VOICES {
        let fl = flash_step(shared, v);
        if fl > 0 && crate::ui_kit::renaming(crate::ui_kit::Place::Pulse) != Some(v) {
            name_tile(c, l.names[v], shared, v, v == sel, fl as f32 / 8.0);
            out.push(l.names[v]);
        }
        if let Some(cell) = playhead(shared, v, lens[v]).and_then(|s| step_cell(&l, v, s)) {
            c.rrect_stroke(cell, 2.5, AMBER, 0.95, 1.5);
            out.push(cell.grow(2.0));
        }
    }
    out
}

/// The overlay's look (never 0: the page always has its overlay).
pub fn overlay_look(shared: &Shared) -> u64 {
    let sc = &shared.scope;
    let mut h = 1u64;
    let ep = edit_pattern();
    let shown = sc[scope::PULSE_RUN].get() >= 0.5 && sc[scope::PULSE_PAT].get() as usize == ep + 1;
    if shown {
        h = h
            .wrapping_mul(31)
            .wrapping_add(sc[scope::PULSE_K].get() as i64 as u64 + 2);
    }
    for v in 0..PULSE_VOICES {
        h = h
            .wrapping_mul(31)
            .wrapping_add(flash_step(shared, v) as u64);
    }
    h.max(1)
}

pub fn draw(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    DRAWN.fetch_add(1, Ordering::Relaxed);
    let l = layout(r);
    let v = shared.snapshot();
    let sc = &shared.scope;
    let running = sc[scope::PULSE_RUN].get() > 0.5;
    let playing = sc[scope::PULSE_PAT].get() as usize;
    let ep = edit_pattern();
    let sel = selected_voice();
    let tool = TOOL.load(Ordering::Relaxed);
    let page = STEP_PAGE.load(Ordering::Relaxed);
    let run_on = v[P_RUN] >= 0.5;
    key_cap(
        c,
        l.run,
        run_on.then_some(GREEN),
        if run_on { "PLAYING" } else { "STOPPED" },
        9.0,
    );
    editor::lamp(
        c,
        l.run.right() - 8.0,
        l.run.y + 7.0,
        2.6,
        pal,
        running && playing > 0,
    );
    key_cap(c, l.fill, None, "FILL", 9.0);
    mono(
        c,
        l.pats[0].x,
        l.pats[0].y - 2.0,
        7.5,
        Align::Left,
        INK_DIM,
        "",
    );
    for (p, b) in l.pats.iter().enumerate() {
        let used = pulse::pattern_used(shared, p);
        let lit = if p == ep { Some(PULSE_COLOR) } else { None };
        key_cap(c, *b, lit, &pat_name(p), 9.5);
        if used {
            c.circle(b.right() - 5.0, b.y + 5.0, 1.8, GREEN, 1.0);
        }
        if running && playing == p + 1 {
            c.rrect_stroke(b.grow(1.5), 3.0, AMBER, 0.9, 1.4);
        }
    }
    let (res, lens) = pulse::header(shared, ep);
    for (i, b) in l.res.iter().enumerate() {
        key_cap(c, *b, (i == res).then_some(pal.accent), RES_NAMES[i], 8.5);
    }
    for (i, b) in l.pages.iter().enumerate() {
        let lbl = format!("{}-{}", i * 16 + 1, i * 16 + 16);
        key_cap(c, *b, (i == page).then_some(pal.accent), &lbl, 8.0);
    }
    // The scenes and their patterns.
    mono(
        c,
        l.names[0].x,
        l.scenes[0].cy() + 3.0,
        8.0,
        Align::Left,
        INK_DIM,
        "SCENE PATTERN",
    );
    let cur_scene = v[SCENE] as usize;
    for (s, b) in l.scenes.iter().enumerate() {
        let p = pulse::scene_pattern(shared, s);
        let lbl = p
            .map(|p| format!("{}", p + 1))
            .unwrap_or_else(|| "-".into());
        key_cap(c, *b, (s == cur_scene).then_some(pal.accent), &lbl, 9.0);
        mono(
            c,
            b.cx(),
            b.y - 2.0,
            6.5,
            Align::Center,
            INK_DIM,
            &format!("S{}", s + 1),
        );
    }
    for (i, b) in l.tools.iter().enumerate() {
        key_cap(c, *b, (i == tool).then_some(AMBER), TOOLS[i], 8.5);
    }
    // The grid.
    c.rrect(l.grid.grow(3.0), 4.0, SLOT, 1.0);
    for vi in 0..PULSE_VOICES {
        let y = l.grid.y + vi as f32 * l.cell_h;
        // The name (its flash is the overlay's).
        if !crate::ui_kit::draw_rename(c, l.names[vi], vi, crate::ui_kit::Place::Pulse, pal) {
            name_tile(c, l.names[vi], shared, vi, vi == sel, 0.0);
        }
        let muted = v[pv(vi, PV_MUTE)] > 0.5;
        key_cap(c, l.mutes[vi], muted.then_some(RED), "M", 8.0);
        key_cap(c, l.len_dn[vi], None, "", 6.0);
        key_cap(c, l.len_up[vi], None, "", 6.0);
        mono(
            c,
            l.len_dn[vi].cx(),
            l.len_dn[vi].cy() + 3.0,
            7.0,
            Align::Center,
            INK,
            "-",
        );
        mono(
            c,
            l.len_up[vi].cx(),
            l.len_up[vi].cy() + 3.0,
            7.0,
            Align::Center,
            INK,
            "+",
        );
        let len = lens[vi];
        let lane = pulse::read_lane(shared, ep, vi);
        for col in 0..16 {
            let s = page * 16 + col;
            let cell = R::new(
                l.grid.x + col as f32 * l.cell_w + 1.5,
                y + 1.5,
                l.cell_w - 3.0,
                l.cell_h - 3.0,
            );
            let beyond = s >= len;
            let beat = col % 4 == 0;
            let base = if beyond {
                Rgb(18, 17, 17)
            } else if beat {
                Rgb(54, 50, 46)
            } else {
                Rgb(40, 38, 36)
            };
            c.rrect(cell, 2.5, base, 1.0);
            let st = pulse::lane_step(&lane, s);
            if st.vel > 0 {
                let f = st.vel as f32 / 7.0;
                let h = (cell.h - 4.0) * f;
                let fillr = R::new(cell.x + 2.0, cell.bottom() - 2.0 - h, cell.w - 4.0, h);
                let alpha = if beyond {
                    0.25
                } else {
                    [1.0, 0.75, 0.55, 0.38][st.prob as usize & 3]
                };
                c.rrect(fillr, 2.0, PULSE_COLOR.mix(Rgb::WHITE, 0.1), alpha);
                if st.ratchet > 0 {
                    for k in 0..st.ratchet.min(3) {
                        c.rect(
                            R::new(cell.x + 3.0 + k as f32 * 4.0, cell.y + 3.0, 2.0, 4.0),
                            INK,
                            0.9,
                        );
                    }
                }
                if st.prob > 0 {
                    mono(
                        c,
                        cell.right() - 3.0,
                        cell.y + 9.0,
                        6.5,
                        Align::Right,
                        INK,
                        &format!("{}", [100, 75, 50, 25][st.prob as usize & 3]),
                    );
                }
            }
        }
        mono(
            c,
            l.grid.right() + 4.0,
            y + 18.0,
            7.0,
            Align::Left,
            INK_DIM,
            &format!("{len}"),
        );
    }
    // The selected voice.
    let p = l.panel;
    c.rrect(p, 5.0, Rgb::BLACK, 0.35);
    c.rrect_stroke(p, 5.0, PULSE_COLOR, 0.25, 1.0);
    txt(
        c,
        p.x + 10.0,
        p.y + 18.0,
        11.0,
        Align::Left,
        PULSE_COLOR,
        &format!(
            "{}  {}",
            sel + 1,
            crate::kit::short_name(&crate::kit::pad_name(shared, sel), 26).to_uppercase()
        ),
    );
    let var = (v[pv(sel, PV_VARIANT)] as usize).min(3);
    let seg = l.variants.w / 4.0;
    for i in 0..4 {
        let b = R::new(
            l.variants.x + i as f32 * seg + 1.0,
            l.variants.y,
            seg - 2.0,
            l.variants.h,
        );
        key_cap(
            c,
            b,
            (i == var).then_some(pal.accent),
            PULSE_VARIANT_NAMES[sel][i],
            8.5,
        );
    }
    let hot = ui::hot();
    for (cx, cy, row) in l.knobs {
        let id = pv(sel, row);
        let pi = &PARAMS[id];
        let bip = row == PV_TUNE || row == PV_PAN;
        let lbl = KNOB_LABELS[KNOB_ROWS.iter().position(|r| *r == row).unwrap_or(0)];
        editor::knob(
            c,
            cx,
            cy,
            KNOB,
            lbl,
            pi.to_normalized(v[id]),
            bip,
            &pi.format(v[id]),
            pal,
            hot == Some(id),
        );
    }
    mono(
        c,
        p.x + 10.0,
        l.choke.cy() + 3.0,
        8.0,
        Align::Left,
        INK_DIM,
        "CHOKE",
    );
    let ch_now = v[pv(sel, PV_CHOKE)] as usize;
    let seg = l.choke.w / 4.0;
    for i in 0..4 {
        let b = R::new(
            l.choke.x + i as f32 * seg + 1.0,
            l.choke.y,
            seg - 2.0,
            l.choke.h,
        );
        key_cap(c, b, (i == ch_now).then_some(pal.accent), CHOKES[i], 8.5);
    }
    key_cap(c, l.load, None, "SAMPLE", 8.5);
    key_cap(c, l.clear, None, "X", 9.0);
    key_cap(c, l.import, None, "NIRUBEAT KIT", 8.5);
    let path = shared.string(STR_PULSE + sel);
    let shown = if path.is_empty() {
        "Synthesized".to_string()
    } else {
        std::path::Path::new(&path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(path)
    };
    mono(
        c,
        p.x + 10.0,
        l.load.bottom() + 16.0,
        8.0,
        Align::Left,
        INK,
        &shown,
    );
}

/// PULSE's strip on MIX: a play light, the pattern and the bar position,
/// its meter, level, mute and PLAY.
pub(crate) fn draw_strip(
    c: &mut Canvas,
    s: &ui::Strip,
    v: &[f32],
    shared: &Shared,
    pal: &Palette,
    hot: Option<usize>,
) {
    let sc = &shared.scope;
    let p = s.plate;
    let muted = v[P_MUTE] > 0.5;
    let dim = if muted { 0.45 } else { 0.0 };
    c.rrect(p, 3.0, Rgb(226, 214, 190).mix(Rgb(40, 38, 36), dim), 1.0);
    c.rrect_stroke(p, 3.0, Rgb(90, 80, 64), 1.0, 1.0);
    c.rrect(s.open.grow(-2.0), 2.0, PULSE_COLOR, 0.9);
    mono(
        c,
        s.open.cx(),
        p.y + 16.0,
        9.0,
        Align::Center,
        Rgb(24, 18, 14),
        "P",
    );
    let ay = p.y + 28.0;
    let ax = s.open.cx();
    c.polyline(
        &[(ax - 2.0, ay - 4.0), (ax + 2.5, ay), (ax - 2.0, ay + 4.0)],
        Rgb(24, 18, 14),
        0.9,
        1.4,
    );
    txt(
        c,
        p.x + 25.0,
        p.y + 17.0,
        11.0,
        Align::Left,
        Rgb(28, 22, 18),
        "PULSE",
    );
    let running = sc[scope::PULSE_RUN].get() > 0.5;
    let pat = sc[scope::PULSE_PAT].get() as usize;
    let info = if running && pat > 0 {
        let p = pat_name(pat - 1);
        if pat - 1 < 8 {
            format!("Pattern {p}")
        } else {
            p
        }
    } else if v[P_RUN] >= 0.5 {
        "waiting".into()
    } else {
        "stopped".into()
    };
    txt(
        c,
        p.x + 25.0,
        p.y + 33.0,
        9.5,
        Align::Left,
        Rgb(96, 80, 62),
        &info,
    );
    // The beat in the bar: four dots.
    if running && pat > 0 {
        let b = sc[scope::PULSE_BAR].get() as usize;
        for k in 0..4 {
            c.circle(
                p.right() - 30.0 + k as f32 * 6.0,
                p.bottom() - 8.0,
                1.8,
                if k == b { RED } else { Rgb(120, 104, 84) },
                1.0,
            );
        }
    }
    editor::lamp(c, s.lamp.0, s.lamp.1, 3.2, pal, running && pat > 0);
    let db = ui::meter_db(sc[scope::PULSE_METER].get());
    ui::ladder(c, s.ladder, db, db, pal);
    let n = PARAMS[P_LEVEL].to_normalized(v[P_LEVEL]);
    ui::draw_cap(c, ui::fader_cap(s.fader, n), hot == Some(P_LEVEL));
    mono(
        c,
        s.fader.cx() - 6.0,
        s.fader.bottom() + 11.0,
        8.0,
        Align::Center,
        INK,
        &PARAMS[P_LEVEL].format(v[P_LEVEL]),
    );
    key_cap(c, s.mute, muted.then_some(RED), "MUTE", 9.0);
    key_cap(c, s.solo, (v[P_RUN] >= 0.5).then_some(GREEN), "PLAY", 9.0);
}

pub fn look(shared: &Shared) -> u64 {
    take_kit(shared);
    let ep = edit_pattern();
    let b = pulse::pattern_base(ep);
    let mut h = GEN.load(Ordering::Relaxed) ^ shared.generation().wrapping_mul(0x9e37);
    for i in 0..PAT_WORDS {
        h = h
            .wrapping_mul(31)
            .wrapping_add(shared.data_get(b + i) as u64);
    }
    for s in 0..SCENE_COUNT {
        h = h
            .wrapping_mul(31)
            .wrapping_add(shared.data_get(PULSE_MAP + s) as u64);
    }
    // The playhead and the flashing names are the overlay's.
    let sc = &shared.scope;
    for i in [scope::PULSE_RUN, scope::PULSE_PAT] {
        h = h.wrapping_mul(31).wrapping_add(sc[i].get() as u64);
    }
    // 0.23: the pads' names and missing samples, a rename being typed.
    for v in 0..PULSE_VOICES {
        for k in 0..PAD_NAME_WORDS + 2 {
            h = h
                .wrapping_mul(31)
                .wrapping_add(shared.data_get(pad_word(v, k)) as u64);
        }
    }
    h = h
        .wrapping_mul(31)
        .wrapping_add(sc[scope::PAD_MISSING].get() as u64);
    h ^= crate::ui_kit::typing_look();
    h ^ shared.strings_gen.load(Ordering::Acquire).wrapping_mul(7)
}

/// What the MIX strip shows changes.
pub fn strip_look(shared: &Shared) -> u64 {
    let sc = &shared.scope;
    let q = |x: f32, s: f32| (x * s).round() as i64 as u64;
    q(sc[scope::PULSE_RUN].get(), 1.0)
        ^ q(sc[scope::PULSE_PAT].get(), 1.0) << 4
        ^ q(sc[scope::PULSE_BAR].get().floor(), 1.0) << 12
        ^ q(ui::meter_db(sc[scope::PULSE_METER].get()).max(-60.0), 0.5) << 20
}

// ------------------------------------------------------------- the mouse

fn knob_at(l: &PulseLayout, x: f32, y: f32) -> Option<usize> {
    l.knobs
        .iter()
        .find(|(cx, cy, _)| (x - cx).hypot(y - cy) < KNOB * 0.62)
        .map(|k| pv(selected_voice(), k.2))
}

fn paint(shared: &Shared, v: usize, s: usize, tool: usize, val: Step, y_frac: f32) {
    let ep = edit_pattern();
    let mut st = pulse::step(shared, ep, v, s);
    match tool {
        T_STEP => st = val,
        T_VEL => {
            // The top fifth of the cell is 7, the bottom fifth 1.
            let f = ((y_frac - 0.2) / 0.6).clamp(0.0, 1.0);
            st.vel = (1.0 + (1.0 - f) * 6.0).round() as u32;
        }
        T_PROB => {
            if st.vel > 0 {
                st.prob = val.prob;
            }
        }
        _ => {
            if st.vel > 0 {
                st.ratchet = val.ratchet;
            }
        }
    }
    pulse::set_step(shared, ep, v, s, st);
    bump();
}

/// Returns Some(handled) for the events PULSE takes; None lets ui.rs's
/// generic drag (knobs) run.
pub fn mouse(ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> Option<bool> {
    let l = layout(r);
    match ev {
        MouseEvent::Down { double, .. } => {
            let double = {
                let mut last = LAST_DOWN.lock().unwrap_or_else(|e| e.into_inner());
                let near = last.is_some_and(|(lx, ly, t): (f32, f32, std::time::Instant)| {
                    (lx - x).hypot(ly - y) < 6.0 && t.elapsed().as_millis() < 400
                });
                *last = Some((x, y, std::time::Instant::now()));
                double && near
            };
            // A rename on a lane: a press in its field moves the caret,
            // anywhere else keeps the name (0.23).
            if let Some(rv) = crate::ui_kit::renaming(crate::ui_kit::Place::Pulse) {
                if crate::ui_kit::rename_press(shared, x, y, l.names[rv]) {
                    return Some(true);
                }
            }
            Some(down(&l, x, y, double, shared))
        }
        MouseEvent::Drag => {
            let p = *PAINT.lock().unwrap_or_else(|e| e.into_inner());
            let (tool, val) = p?;
            let yy = y.clamp(l.grid.y, l.grid.bottom() - 1.0);
            let xx = x.clamp(l.grid.x, l.grid.right() - 1.0);
            if let Some((v, s)) = cell_at(&l, xx, yy) {
                let frac = (yy - (l.grid.y + v as f32 * l.cell_h)) / l.cell_h;
                paint(shared, v, s, tool, val, frac);
            }
            Some(true)
        }
        MouseEvent::Up => {
            let had = PAINT.lock().unwrap_or_else(|e| e.into_inner()).take();
            if had.is_some() {
                shared.data_gesture(false);
                Some(true)
            } else {
                None
            }
        }
        MouseEvent::Wheel { dy, .. } => Some(wheel(&l, dy, x, y, shared)),
        _ => None,
    }
}

fn cycle_scene_pattern(shared: &Shared, s: usize, d: i32) {
    // 1..8, then none.
    let cur = pulse::scene_pattern(shared, s)
        .map(|p| p as i32)
        .unwrap_or(8);
    let n = (cur + d).rem_euclid(9);
    pulse::set_scene_pattern(shared, s, (n < 8).then_some(n as usize));
    bump();
}

fn down(l: &PulseLayout, x: f32, y: f32, double: bool, shared: &Shared) -> bool {
    let ep = edit_pattern();
    if l.run.contains(x, y) {
        ui::edit(
            shared,
            P_RUN,
            if shared.get(P_RUN) >= 0.5 { 0.0 } else { 1.0 },
        );
        return true;
    }
    if l.fill.contains(x, y) {
        shared.scope[scope::PULSE_FILL].set(1.0);
        shared.wake();
        shared.set_status("PULSE: FILL ON THE NEXT BAR");
        return true;
    }
    for (p, b) in l.pats.iter().enumerate() {
        if b.contains(x, y) {
            set_edit_pattern(p);
            return true;
        }
    }
    for (i, b) in l.res.iter().enumerate() {
        if b.contains(x, y) {
            let (_, lens) = pulse::header(shared, ep);
            pulse::set_header(shared, ep, i, &lens);
            bump();
            return true;
        }
    }
    for (i, b) in l.pages.iter().enumerate() {
        if b.contains(x, y) {
            STEP_PAGE.store(i, Ordering::Relaxed);
            bump();
            return true;
        }
    }
    for (s, b) in l.scenes.iter().enumerate() {
        if b.contains(x, y) {
            cycle_scene_pattern(shared, s, 1);
            return true;
        }
    }
    for (i, b) in l.tools.iter().enumerate() {
        if b.contains(x, y) {
            set_tool(i);
            return true;
        }
    }
    for v in 0..PULSE_VOICES {
        if l.names[v].contains(x, y) {
            set_selected_voice(v);
            if double {
                // Rename the pad (0.23).
                crate::ui_kit::start_rename(shared, v, crate::ui_kit::Place::Pulse);
                return true;
            }
            // Hear it.
            crate::live::play_pulse(shared, v, 0.85);
            shared.wake();
            return true;
        }
        if l.mutes[v].contains(x, y) {
            let id = pv(v, PV_MUTE);
            ui::edit(shared, id, if shared.get(id) > 0.5 { 0.0 } else { 1.0 });
            return true;
        }
        if l.len_dn[v].contains(x, y) || l.len_up[v].contains(x, y) {
            let (res, mut lens) = pulse::header(shared, ep);
            let d: i32 = if l.len_up[v].contains(x, y) { 1 } else { -1 };
            lens[v] = (lens[v] as i32 + d).clamp(1, PAT_STEPS as i32) as usize;
            pulse::set_header(shared, ep, res, &lens);
            bump();
            return true;
        }
    }
    if let Some((v, s)) = cell_at(l, x, y) {
        let tool = TOOL.load(Ordering::Relaxed);
        let st = pulse::step(shared, ep, v, s);
        let val = match tool {
            T_STEP => {
                if st.vel > 0 {
                    Step::default()
                } else {
                    Step {
                        vel: DEFAULT_VEL,
                        ..Default::default()
                    }
                }
            }
            T_PROB => Step {
                prob: (st.prob + 1) % 4,
                ..st
            },
            T_RATCHET => Step {
                ratchet: (st.ratchet + 1) % 4,
                ..st
            },
            _ => st,
        };
        let frac = (y - (l.grid.y + v as f32 * l.cell_h)) / l.cell_h;
        // The click and the drag that follows are one undo step.
        shared.data_gesture(true);
        paint(shared, v, s, tool, val, frac);
        *PAINT.lock().unwrap_or_else(|e| e.into_inner()) = Some((tool, val));
        return true;
    }
    // The selected voice's panel.
    let sel = selected_voice();
    let seg = l.variants.w / 4.0;
    if l.variants.contains(x, y) {
        let i = ((x - l.variants.x) / seg) as usize;
        ui::edit(shared, pv(sel, PV_VARIANT), i.min(3) as f32);
        crate::live::play_pulse(shared, sel, 0.85);
        shared.wake();
        return true;
    }
    if l.choke.contains(x, y) {
        let i = ((x - l.choke.x) / (l.choke.w / 4.0)) as usize;
        ui::edit(shared, pv(sel, PV_CHOKE), i.min(3) as f32);
        return true;
    }
    if let Some(id) = knob_at(l, x, y) {
        if double {
            ui::edit(shared, id, PARAMS[id].default);
        } else {
            ui::begin_drag(shared, id, y, 160.0);
        }
        return true;
    }
    if l.load.contains(x, y) {
        let start = niruaudio::files::library_dir("samples")
            .filter(|d| d.is_dir())
            .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))
            .unwrap_or_default();
        shared.request_browse(BrowseRequest {
            slot: STR_PULSE + sel,
            start,
            exts: crate::audiofile::EXTS
                .iter()
                .map(|e| e.to_string())
                .collect(),
            folders: false,
            title: format!("A SAMPLE FOR PAD {}", sel + 1),
            key: "nirudamb-pulse".into(),
        });
        return true;
    }
    if l.clear.contains(x, y) {
        crate::ui_kit::clear_sample(shared, sel);
        return true;
    }
    if l.import.contains(x, y) {
        let start = niruaudio::preset::user_dir("nirubeat")
            .filter(|d| d.is_dir())
            .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))
            .unwrap_or_default();
        shared.request_browse(BrowseRequest {
            slot: STR_PULSE_KIT,
            start,
            exts: vec!["toml".into()],
            folders: false,
            title: "IMPORT A NIRUBEAT KIT".into(),
            key: "nirudamb-nirubeat".into(),
        });
        return true;
    }
    false
}

fn wheel(l: &PulseLayout, dy: f32, x: f32, y: f32, shared: &Shared) -> bool {
    let d: i32 = if dy > 0.0 { 1 } else { -1 };
    if let Some((v, s)) = cell_at(l, x, y) {
        let ep = edit_pattern();
        let mut st = pulse::step(shared, ep, v, s);
        st.vel = (st.vel as i32 + d).clamp(0, 7) as u32;
        pulse::set_step(shared, ep, v, s, st);
        bump();
        return true;
    }
    for (s, b) in l.scenes.iter().enumerate() {
        if b.contains(x, y) {
            cycle_scene_pattern(shared, s, d);
            return true;
        }
    }
    for v in 0..PULSE_VOICES {
        if l.len_dn[v].contains(x, y) || l.len_up[v].contains(x, y) || l.names[v].contains(x, y) {
            let ep = edit_pattern();
            let (res, mut lens) = pulse::header(shared, ep);
            lens[v] = (lens[v] as i32 + d).clamp(1, PAT_STEPS as i32) as usize;
            pulse::set_header(shared, ep, res, &lens);
            bump();
            return true;
        }
    }
    if let Some(id) = knob_at(l, x, y) {
        let n = (PARAMS[id].to_normalized(shared.get(id)) + d as f32 * 0.02).clamp(0.0, 1.0);
        shared.edit(id, PARAMS[id].from_normalized(n), Gesture::Single);
        return true;
    }
    false
}

pub fn help(x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    let l = layout(r);
    // A lane's full name and file (0.23).
    if let Some(v) = l.names.iter().position(|b| b.contains(x, y)) {
        let path = shared.string(STR_PULSE + v);
        let file = if path.is_empty() {
            "synthesized".to_string()
        } else {
            std::path::Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or(path)
        };
        return Some(format!(
            "{} ({file}): click hears it, double-click or F2 renames, scroll: its length",
            crate::kit::pad_name(shared, v)
        ));
    }
    let s = if l.run.contains(x, y) {
        "Play or stop PULSE (it follows the host's transport)"
    } else if l.fill.contains(x, y) {
        "Play the FILL pattern on the next bar"
    } else if l.pats.iter().any(|b| b.contains(x, y)) {
        "The pattern to edit: 1 to 8, the variation, the fill"
    } else if l.res.iter().any(|b| b.contains(x, y)) {
        "The step length of this pattern"
    } else if l.pages.iter().any(|b| b.contains(x, y)) {
        "Which 16 of the 64 steps the grid shows"
    } else if l.scenes.iter().any(|b| b.contains(x, y)) {
        "The pattern each scene plays (- for none): click or scroll"
    } else if l.tools.iter().any(|b| b.contains(x, y)) {
        "What a click on a step does: on/off, velocity, chance, ratchet"
    } else if l.names.iter().any(|b| b.contains(x, y)) {
        "Select the voice (and hear it); scroll: its length"
    } else if l.mutes.iter().any(|b| b.contains(x, y)) {
        "Mute the voice"
    } else if l.len_dn.iter().chain(&l.len_up).any(|b| b.contains(x, y)) {
        "The voice's own length in steps (polymeter)"
    } else if l.grid.contains(x, y) {
        "Click: set a step, drag: paint, scroll: velocity"
    } else if l.variants.contains(x, y) {
        "The voice's synthesized sound"
    } else if l.choke.contains(x, y) {
        "Voices in one choke group cut each other"
    } else if l.load.contains(x, y) {
        "Load a sample for this voice: WAV, AIFF, FLAC, OGG or MP3"
    } else if l.clear.contains(x, y) {
        "Back to the synthesized sound"
    } else if l.import.contains(x, y) {
        "Take the samples of a NIRUBEAT kit for the eight voices"
    } else if knob_at(&l, x, y).is_some() {
        "Drag or scroll; double-click: default"
    } else {
        return None;
    };
    Some(s.into())
}

// ------------------------------------------------------------- NIRUBEAT kits

/// The eight PULSE samples a NIRUBEAT kit (preset) gives ("" none):
/// each sample on the voice that suits it (`kitfile::to_pulse`), a
/// relative path read from the kit's folder.
pub fn kit_samples(text: &str, dir: Option<&std::path::Path>) -> [String; PULSE_VOICES] {
    let m = niruaudio::engines::beat::kitfile::to_pulse(text);
    std::array::from_fn(|v| {
        m[v].as_deref()
            .map(|p| niruaudio::preset::resolve_path(p, dir))
            .unwrap_or_default()
    })
}

/// A kit the browser picked: its samples into the voices.
pub fn take_kit(shared: &Shared) {
    let path = shared.string(STR_PULSE_KIT);
    if path.is_empty() {
        return;
    }
    shared.set_string(STR_PULSE_KIT, "");
    let p = std::path::Path::new(&path);
    match std::fs::read_to_string(p) {
        Ok(t) => {
            let s = kit_samples(&t, p.parent());
            let n = s.iter().filter(|x| !x.is_empty()).count();
            if n == 0 {
                shared.set_status("THAT KIT HAS NO SAMPLES (ITS SOUNDS ARE SYNTHESIZED)");
                return;
            }
            for (v, x) in s.iter().enumerate() {
                if !x.is_empty() {
                    shared.set_string(STR_PULSE + v, x);
                }
            }
            shared.set_status(&format!("PULSE: {n} SAMPLES FROM THE KIT"));
        }
        Err(_) => shared.set_status("COULD NOT READ THE KIT"),
    }
}

//! The KIT page (0.23): PULSE's eight pads with their names, samples and
//! edits, and the kit tools: a folder as a kit (with a preview to move the
//! files between lanes), kits saved apart from patches, Find again for
//! missing samples, Collect, and CHOP TO PULSE (a loop, a file or a field
//! recording cut at its hits). Also the inline rename of a pad, here and
//! on the PULSE page. Everything works with the mouse and the keyboard.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]
use crate::chop;
use crate::damb::scope;
use crate::kit::{self, FolderEntry, FolderPlan, PadEdit, RR_NAMES, RR_OFF};
use crate::params::*;
use crate::ui::{key_cap, mono, txt, AMBER, GREEN, INK, INK_DIM, RED, SLOT};
use crate::ui2::PULSE_COLOR;
use crate::ui_pulse::{selected_voice, set_selected_voice};
use niruaudio::gui::canvas::{Align, Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::{caret_on, draw_text_field, EditResult, FieldState, TextEdit};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{BrowseRequest, Shared};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// The KIT page's display.
pub const KIT: u32 = 36;

/// The keysym of F2.
const F2: u32 = 0xffbf;

static GEN: AtomicU64 = AtomicU64::new(0);

fn bump() {
    GEN.fetch_add(1, Ordering::Relaxed);
}

/// Where a rename happens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Kit,
    Pulse,
}

/// A dialog over the KIT page.
enum Dialog {
    None,
    Folder {
        plan: Box<FolderPlan>,
        /// A picked sound: lane (0..8) or spare (8 + k).
        picked: Option<usize>,
        scroll: usize,
    },
    Kits {
        list: Vec<(String, PathBuf)>,
        sel: usize,
        scroll: usize,
    },
    Save(TextEdit),
    Chop(Box<ChopUi>),
}

/// CHOP TO PULSE's dialog.
pub struct ChopUi {
    pub name: String,
    pub ch: Vec<Vec<f32>>,
    pub rate: f32,
    pub an: chop::Analysis,
    pub sens: f32,
    pub count: usize,
    pub spans: Vec<(usize, usize)>,
    pub peaks: Vec<(f32, f32)>,
}

impl ChopUi {
    pub fn new(name: &str, ch: Vec<Vec<f32>>, rate: f32) -> ChopUi {
        let m = chop::mono(&ch);
        let an = chop::analyse(&m, rate);
        let peaks = kit::overview("", &m, rate, 1).peaks;
        let mut c = ChopUi {
            name: name.to_string(),
            ch,
            rate,
            an,
            sens: 0.5,
            count: 8,
            spans: Vec::new(),
            peaks,
        };
        c.update();
        c
    }

    pub fn update(&mut self) {
        let o = chop::onsets(&self.an, self.sens, self.count);
        self.spans = chop::slices(&self.an, &o);
    }
}

/// A field from the edit row the keyboard moves (Tab, Left/Right).
const FIELDS: [&str; 4] = ["START", "END", "FADE IN", "FADE OUT"];

struct KitUi {
    rename: Option<(usize, TextEdit, Place)>,
    dialog: Dialog,
    field: usize,
    /// A marker dragged on the waveform: 0 start, 1 end.
    drag: Option<usize>,
    /// The field recording's length (`kit::FIELD_SECS` index).
    secs: usize,
    /// A worker's job running ("" none) and its result.
    busy: String,
}

static UI: Mutex<KitUi> = Mutex::new(KitUi {
    rename: None,
    dialog: Dialog::None,
    field: 0,
    drag: None,
    secs: 2,
    busy: String::new(),
});

/// What a worker thread hands back.
enum Work {
    Found(Vec<(usize, String)>, usize),
    Collected(kit::Collected),
    Decoded(Result<(String, Vec<Vec<f32>>, f32), String>),
}

static WORK: Mutex<Option<Work>> = Mutex::new(None);

fn ui() -> std::sync::MutexGuard<'static, KitUi> {
    UI.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a rename (or a dialog's name field) takes the keys.
pub fn typing() -> bool {
    let u = ui();
    u.rename.is_some() || matches!(u.dialog, Dialog::Save(_))
}

/// Whether a dialog is open on the KIT page.
pub fn dialog_open() -> bool {
    !matches!(ui().dialog, Dialog::None)
}

/// The pad being renamed on `place` (and its field).
pub fn renaming(place: Place) -> Option<usize> {
    ui().rename.as_ref().filter(|r| r.2 == place).map(|r| r.0)
}

/// Start renaming pad `v` (F2, a double-click).
pub fn start_rename(shared: &Shared, v: usize, place: Place) {
    let mut e = TextEdit::new(&kit::pad_name(shared, v)).with_max_len(kit::NAME_BYTES);
    e.select_all();
    ui().rename = Some((v, e, place));
    shared.set_text_focus(true);
    bump();
    shared.wake();
}

fn end_rename(shared: &Shared, keep: bool) {
    let r = ui().rename.take();
    shared.set_text_focus(false);
    if let (Some((v, e, _)), true) = (r, keep) {
        let t = e.text().trim().to_string();
        // The file's own name typed back, or nothing: the name follows the
        // file again.
        let auto = kit::auto_name(
            &shared.string(STR_PULSE + v),
            kit::pad_edit(shared, v).rr != RR_OFF,
        )
        .unwrap_or_else(|| PULSE_NAMES[v].to_string());
        kit::set_user_name(shared, v, if t == auto { "" } else { &t });
        shared.set_status(if t.is_empty() || t == auto {
            "THE PAD IS NAMED AFTER ITS FILE"
        } else {
            "PAD RENAMED"
        });
    }
    bump();
    shared.wake();
}

/// Draw the rename field over `r` (the name's place) when pad `v` is being
/// renamed there.
pub fn draw_rename(c: &mut Canvas, r: R, v: usize, place: Place, pal: &Palette) -> bool {
    let u = ui();
    match &u.rename {
        Some((rv, e, p)) if *rv == v && *p == place => {
            draw_text_field(c, r, Some(e), "", true, caret_on(), FieldState::Normal, pal);
            true
        }
        _ => false,
    }
}

/// A part of the looks that changes while a field is edited (the caret).
pub fn typing_look() -> u64 {
    let u = ui();
    match &u.rename {
        Some((v, e, _)) => {
            let mut h = *v as u64 * 31 + e.caret() as u64 * 7 + e.anchor() as u64 * 131;
            for b in e.text().bytes() {
                h = h.wrapping_mul(31).wrapping_add(b as u64);
            }
            h ^ (caret_on() as u64) << 40
        }
        None => 0,
    }
}

// ---------------------------------------------------------------- layout

pub struct KitLayout {
    pub tools: [R; 7],
    pub rows: [R; PULSE_VOICES],
    pub names: [R; PULSE_VOICES],
    pub row_load: [R; PULSE_VOICES],
    pub row_clear: [R; PULSE_VOICES],
    pub panel: R,
    pub title: R,
    pub rename: R,
    pub auto: R,
    pub wave: R,
    /// The edit row: (minus, value, plus) per field.
    pub steps: [(R, R, R); 4],
    pub reverse: R,
    pub rr: R,
    pub play: R,
    pub load: R,
    pub clear: R,
    pub find: R,
    pub hint: R,
}

pub const TOOL_NAMES: [&str; 7] = [
    "FOLDER AS KIT",
    "LOAD KIT",
    "SAVE KIT",
    "NIRUBEAT KIT",
    "CHOP TO PULSE",
    "FIND AGAIN",
    "COLLECT",
];
const T_FOLDER: usize = 0;
const T_LOAD: usize = 1;
const T_SAVE: usize = 2;
const T_NIRUBEAT: usize = 3;
const T_CHOP: usize = 4;
const T_FIND: usize = 5;
const T_COLLECT: usize = 6;

pub fn layout(r: R) -> KitLayout {
    let x0 = r.x + 10.0;
    let y0 = r.y + 8.0;
    let tw = (r.w - 20.0 - 6.0 * 6.0) / 7.0;
    let tools = std::array::from_fn(|i| R::new(x0 + i as f32 * (tw + 6.0), y0, tw, 24.0));
    let lw = 420.0;
    let rh = 47.0;
    let ly = r.y + 42.0;
    let rows = std::array::from_fn(|v| R::new(x0, ly + v as f32 * rh, lw, rh - 4.0));
    let names = std::array::from_fn(|v| R::new(x0 + 28.0, ly + v as f32 * rh + 3.0, 236.0, 20.0));
    let row_load =
        std::array::from_fn(|v| R::new(x0 + lw - 92.0, ly + v as f32 * rh + 10.0, 62.0, 22.0));
    let row_clear =
        std::array::from_fn(|v| R::new(x0 + lw - 26.0, ly + v as f32 * rh + 10.0, 22.0, 22.0));
    let px = x0 + lw + 12.0;
    let pw = r.right() - 10.0 - px;
    let panel = R::new(px, ly, pw, 8.0 * rh - 4.0);
    let title = R::new(px + 10.0, ly + 8.0, pw - 190.0, 24.0);
    let rename = R::new(panel.right() - 176.0, ly + 8.0, 80.0, 22.0);
    let auto = R::new(panel.right() - 92.0, ly + 8.0, 84.0, 22.0);
    let wave = R::new(px + 10.0, ly + 40.0, pw - 20.0, 120.0);
    let sy = wave.bottom() + 12.0;
    let gw = (pw - 20.0) / 2.0;
    let steps = std::array::from_fn(|i| {
        let gx = px + 10.0 + (i % 2) as f32 * gw;
        let gy = sy + (i / 2) as f32 * 32.0;
        (
            R::new(gx + 70.0, gy, 22.0, 22.0),
            R::new(gx + 94.0, gy, gw - 150.0, 22.0),
            R::new(gx + gw - 54.0, gy, 22.0, 22.0),
        )
    });
    let ry = sy + 70.0;
    let reverse = R::new(px + 10.0, ry, 90.0, 24.0);
    let rr = R::new(px + 196.0, ry, pw - 206.0, 24.0);
    let by = ry + 34.0;
    let play = R::new(px + 10.0, by, 90.0, 26.0);
    let load = R::new(px + 106.0, by, 90.0, 26.0);
    let clear = R::new(px + 202.0, by, 60.0, 26.0);
    let find = R::new(panel.right() - 110.0, by, 100.0, 26.0);
    let hint = R::new(x0, r.bottom() - 22.0, r.w - 20.0, 16.0);
    KitLayout {
        tools,
        rows,
        names,
        row_load,
        row_clear,
        panel,
        title,
        rename,
        auto,
        wave,
        steps,
        reverse,
        rr,
        play,
        load,
        clear,
        find,
        hint,
    }
}

// ---------------------------------------------------------------- drawing

fn missing_bits(shared: &Shared) -> u32 {
    shared
        .scope
        .get(scope::PAD_MISSING)
        .map(|s| s.get() as u32)
        .unwrap_or(0)
}

fn layers(shared: &Shared, v: usize) -> usize {
    shared
        .scope
        .get(scope::PAD_LAYERS + v)
        .map(|s| s.get() as usize)
        .unwrap_or(0)
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn field_text(e: &PadEdit, f: usize) -> String {
    match f {
        0 => format!("{:.1} %", e.start * 100.0),
        1 => format!("{:.1} %", e.end * 100.0),
        2 => format!("{} MS", e.fade_in_ms.round() as u32),
        _ => format!("{} MS", e.fade_out_ms.round() as u32),
    }
}

pub fn draw(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let l = layout(r);
    let sel = selected_voice();
    let miss = missing_bits(shared);
    for (i, b) in l.tools.iter().enumerate() {
        let lit = match i {
            T_FIND if miss != 0 => Some(RED),
            _ => None,
        };
        key_cap(c, *b, lit, TOOL_NAMES[i], 8.0);
    }
    // The pads.
    c.rrect(
        R::new(
            l.rows[0].x - 3.0,
            l.rows[0].y - 3.0,
            l.rows[0].w + 6.0,
            l.panel.h + 6.0,
        ),
        4.0,
        SLOT,
        1.0,
    );
    for v in 0..PULSE_VOICES {
        let row = l.rows[v];
        let on = v == sel;
        c.rrect(
            row,
            3.0,
            if on {
                PULSE_COLOR.mix(Rgb::BLACK, 0.55)
            } else {
                Rgb(34, 32, 30)
            },
            1.0,
        );
        mono(
            c,
            row.x + 13.0,
            row.y + 26.0,
            12.0,
            Align::Center,
            if on { PULSE_COLOR } else { INK_DIM },
            &format!("{}", v + 1),
        );
        let path = shared.string(STR_PULSE + v);
        let own = !kit::user_name(shared, v).is_empty();
        if !draw_rename(c, l.names[v], v, Place::Kit, pal) {
            let name = kit::pad_name(shared, v);
            txt(
                c,
                l.names[v].x + 2.0,
                l.names[v].y + 15.0,
                11.5,
                Align::Left,
                if on { INK } else { INK.mix(INK_DIM, 0.3) },
                &kit::short_name(&name, 30),
            );
        }
        let missing = miss >> v & 1 == 1;
        let (line, col) = if path.is_empty() {
            ("SYNTHESIZED".to_string(), INK_DIM)
        } else if missing {
            (format!("MISSING  {}", file_name(&path)), RED)
        } else {
            let n = layers(shared, v);
            let rr = if n > 1 {
                format!("  ROUND ROBIN x{n}")
            } else {
                String::new()
            };
            (
                format!("{}{rr}", kit::short_name(&file_name(&path), 34)),
                INK_DIM,
            )
        };
        mono(c, row.x + 30.0, row.y + 36.0, 7.5, Align::Left, col, &line);
        if own {
            mono(
                c,
                row.x + 272.0,
                row.y + 14.0,
                6.5,
                Align::Left,
                AMBER,
                "OWN NAME",
            );
        }
        if missing {
            c.rrect_stroke(row.shrink(0.5), 3.0, RED, 0.9, 1.2);
        }
        key_cap(c, l.row_load[v], None, "SAMPLE", 8.0);
        key_cap(c, l.row_clear[v], None, "X", 8.5);
    }
    // The selected pad.
    let p = l.panel;
    c.rrect(p, 5.0, Rgb::BLACK, 0.35);
    c.rrect_stroke(p, 5.0, PULSE_COLOR, 0.25, 1.0);
    // (A rename is typed in the pad's row.)
    {
        txt(
            c,
            l.title.x,
            l.title.y + 17.0,
            13.0,
            Align::Left,
            PULSE_COLOR,
            &format!(
                "{}  {}",
                sel + 1,
                kit::short_name(&kit::pad_name(shared, sel), 28).to_uppercase()
            ),
        );
    }
    key_cap(c, l.rename, None, "RENAME", 8.0);
    key_cap(c, l.auto, None, "FILE'S NAME", 8.0);
    let e = kit::pad_edit(shared, sel);
    draw_wave(c, l.wave, shared, sel, &e);
    let field = ui().field;
    for (i, (m, v, pl)) in l.steps.iter().enumerate() {
        mono(
            c,
            m.x - 66.0,
            m.cy() + 3.0,
            7.5,
            Align::Left,
            if i == field { AMBER } else { INK_DIM },
            FIELDS[i],
        );
        key_cap(c, *m, None, "-", 9.0);
        c.rrect(*v, 2.5, SLOT, 1.0);
        if i == field {
            c.rrect_stroke(*v, 2.5, AMBER, 0.7, 1.0);
        }
        mono(
            c,
            v.cx(),
            v.cy() + 3.5,
            9.0,
            Align::Center,
            INK,
            &field_text(&e, i),
        );
        key_cap(c, *pl, None, "+", 9.0);
    }
    key_cap(c, l.reverse, e.reverse.then_some(AMBER), "REVERSE", 8.5);
    mono(
        c,
        l.rr.x - 86.0,
        l.rr.cy() + 3.0,
        7.5,
        Align::Left,
        INK_DIM,
        "ROUND ROBIN",
    );
    let seg = l.rr.w / 3.0;
    for (i, n) in RR_NAMES.iter().enumerate() {
        let b = R::new(l.rr.x + i as f32 * seg + 1.0, l.rr.y, seg - 2.0, l.rr.h);
        key_cap(c, b, (i == e.rr as usize).then_some(pal.accent), n, 8.0);
    }
    key_cap(c, l.play, Some(GREEN), "PLAY", 9.0);
    key_cap(c, l.load, None, "SAMPLE...", 8.5);
    key_cap(c, l.clear, None, "CLEAR", 8.5);
    let path = shared.string(STR_PULSE + sel);
    let missing = miss >> sel & 1 == 1;
    key_cap(c, l.find, missing.then_some(RED), "FIND AGAIN", 8.5);
    // About the file.
    let iy = l.play.bottom() + 18.0;
    let ov = overview(shared, sel);
    let info = if path.is_empty() {
        "THE SYNTHESIZED SOUND (LOAD A SAMPLE, A FOLDER OR A KIT)".to_string()
    } else if missing {
        "THE FILE IS NOT THERE: FIND AGAIN LOOKS BY NAME, SIZE AND CONTENT".to_string()
    } else if let Some(o) = &ov {
        format!(
            "{} HZ   {:.2} S   {}",
            o.rate.round() as u32,
            o.frames as f32 / o.rate.max(1.0),
            if o.layers > 1 {
                format!("{} LAYERS", o.layers)
            } else {
                "ONE LAYER".to_string()
            }
        )
    } else {
        "LOADING".to_string()
    };
    mono(
        c,
        p.x + 10.0,
        iy,
        7.5,
        Align::Left,
        if missing { RED } else { INK_DIM },
        &info,
    );
    if !path.is_empty() {
        mono(
            c,
            p.x + 10.0,
            iy + 14.0,
            7.0,
            Align::Left,
            INK_DIM,
            &tail(&path, 82),
        );
    }
    // Busy work and the field recording.
    let busy = ui().busy.clone();
    let rs = shared.scope[scope::RS_STATE].get();
    let hint = if !busy.is_empty() {
        busy
    } else if rs == crate::live::RS_RECORDING && chop_open() {
        format!(
            "RECORDING THE INPUT  {} %",
            (shared.scope[scope::RS_PROGRESS].get() * 100.0) as u32
        )
    } else {
        "1-8 PAD  SPACE PLAY  F2 RENAME  TAB/ARROWS EDIT  R REVERSE  O ROUND ROBIN  F FOLDER  K KIT  C CHOP  G FIND"
            .into()
    };
    mono(
        c,
        l.hint.x,
        l.hint.y + 11.0,
        7.5,
        Align::Left,
        INK_DIM,
        &hint,
    );
    // A dialog over the page.
    draw_dialog(c, r, shared, pal);
}

/// The end of a long path, "..." in front.
fn tail(s: &str, n: usize) -> String {
    let k = s.chars().count();
    if k <= n {
        s.to_string()
    } else {
        format!("...{}", s.chars().skip(k - n + 3).collect::<String>())
    }
}

fn overview(shared: &Shared, v: usize) -> Option<std::sync::Arc<kit::Overview>> {
    let h = crate::live::handoff_for(shared)?;
    let o = h.kit.overviews.lock().ok()?;
    o[v].clone()
}

fn draw_peaks(c: &mut Canvas, w: R, peaks: &[(f32, f32)], col: Rgb) {
    let n = peaks.len().max(1);
    let mid = w.cy();
    let half = w.h * 0.46;
    for (i, (lo, hi)) in peaks.iter().enumerate() {
        let x = w.x + (i as f32 + 0.5) * w.w / n as f32;
        let a = mid - hi.clamp(-1.0, 1.0) * half;
        let b = mid - lo.clamp(-1.0, 1.0) * half;
        c.line(x, a, x, b.max(a + 1.0), col, 0.9, (w.w / n as f32).max(1.0));
    }
}

fn draw_wave(c: &mut Canvas, w: R, shared: &Shared, v: usize, e: &PadEdit) {
    c.rrect(w, 3.0, SLOT, 1.0);
    let path = shared.string(STR_PULSE + v);
    let Some(o) = overview(shared, v).filter(|o| o.path == path) else {
        mono(
            c,
            w.cx(),
            w.cy() + 3.0,
            8.0,
            Align::Center,
            INK_DIM,
            if path.is_empty() {
                "NO SAMPLE"
            } else {
                "NO WAVEFORM"
            },
        );
        return;
    };
    draw_peaks(c, w, &o.peaks, PULSE_COLOR.mix(INK, 0.2));
    let xs = w.x + e.start * w.w;
    let xe = w.x + e.end * w.w;
    // What is cut away, dimmed.
    c.rect(R::new(w.x, w.y, xs - w.x, w.h), Rgb::BLACK, 0.6);
    c.rect(R::new(xe, w.y, w.right() - xe, w.h), Rgb::BLACK, 0.6);
    // The fades as ramps.
    let len_s = o.frames as f32 / o.rate.max(1.0) * (e.end - e.start).max(1e-6);
    let fi = (e.fade_in_ms * 0.001 / len_s).min(1.0) * (xe - xs);
    let fo = (e.fade_out_ms * 0.001 / len_s).min(1.0) * (xe - xs);
    if fi > 0.5 {
        c.line(xs, w.bottom() - 2.0, xs + fi, w.y + 2.0, AMBER, 0.9, 1.2);
    }
    if fo > 0.5 {
        c.line(xe - fo, w.y + 2.0, xe, w.bottom() - 2.0, AMBER, 0.9, 1.2);
    }
    for (x, t) in [(xs, "S"), (xe, "E")] {
        c.line(x, w.y, x, w.bottom(), AMBER, 1.0, 1.5);
        c.rrect(R::new(x - 6.0, w.y, 12.0, 12.0), 2.0, AMBER, 1.0);
        mono(c, x, w.y + 9.5, 7.0, Align::Center, Rgb(20, 16, 12), t);
    }
    if e.reverse {
        mono(
            c,
            w.right() - 6.0,
            w.bottom() - 6.0,
            8.0,
            Align::Right,
            AMBER,
            "REVERSED",
        );
    }
    if o.layers > 1 {
        mono(
            c,
            w.x + 6.0,
            w.bottom() - 6.0,
            7.5,
            Align::Left,
            INK_DIM,
            &format!("LAYER 1 OF {}", o.layers),
        );
    }
}

fn chop_open() -> bool {
    matches!(ui().dialog, Dialog::Chop(_))
}

// ------------------------------------------------------------ dialogs

pub struct DlgLayout {
    pub frame: R,
    pub ok: R,
    pub cancel: R,
    pub lanes: [R; PULSE_VOICES],
    pub lane_x: [R; PULSE_VOICES],
    pub spare: R,
    pub browse: R,
    pub field: R,
    /// Chop: the sources, the field recording's length and RECORD, the
    /// waveform, sensitivity and slices (- value +).
    pub loops: [R; CHANNELS],
    pub file: R,
    pub secs: [R; 3],
    pub rec: R,
    pub wave: R,
    pub sens: [R; 3],
    pub count: [R; 3],
}

pub const SPARE_ROW: f32 = 22.0;
pub const KITS_ROW: f32 = 26.0;

pub fn dlg_layout(r: R) -> DlgLayout {
    let f = R::new(r.x + 30.0, r.y + 14.0, r.w - 60.0, r.h - 28.0);
    let ok = R::new(f.right() - 214.0, f.bottom() - 36.0, 100.0, 26.0);
    let cancel = R::new(f.right() - 108.0, f.bottom() - 36.0, 96.0, 26.0);
    let lanes =
        std::array::from_fn(|v| R::new(f.x + 12.0, f.y + 40.0 + v as f32 * 44.0, 440.0, 40.0));
    let lane_x = std::array::from_fn(|v| {
        R::new(
            f.x + 12.0 + 440.0 - 28.0,
            f.y + 49.0 + v as f32 * 44.0,
            22.0,
            22.0,
        )
    });
    let spare = R::new(f.x + 470.0, f.y + 40.0, f.w - 482.0, 8.0 * 44.0 - 4.0);
    let browse = R::new(f.x + 12.0, f.bottom() - 36.0, 120.0, 26.0);
    let field = R::new(f.x + 12.0, f.y + 60.0, f.w - 24.0, 30.0);
    let loops =
        std::array::from_fn(|c| R::new(f.x + 70.0 + c as f32 * 64.0, f.y + 38.0, 60.0, 24.0));
    let file = R::new(f.x + 70.0 + 6.0 * 64.0 + 8.0, f.y + 38.0, 70.0, 24.0);
    let sx = file.right() + 20.0;
    let secs = [
        R::new(sx, f.y + 38.0, 22.0, 24.0),
        R::new(sx + 24.0, f.y + 38.0, 50.0, 24.0),
        R::new(sx + 76.0, f.y + 38.0, 22.0, 24.0),
    ];
    let rec = R::new(
        sx + 104.0,
        f.y + 38.0,
        f.right() - 12.0 - (sx + 104.0),
        24.0,
    );
    let wave = R::new(f.x + 12.0, f.y + 74.0, f.w - 24.0, 200.0);
    let wy = wave.bottom() + 14.0;
    let sens = [
        R::new(f.x + 110.0, wy, 22.0, 24.0),
        R::new(f.x + 134.0, wy, 70.0, 24.0),
        R::new(f.x + 206.0, wy, 22.0, 24.0),
    ];
    let count = [
        R::new(f.x + 330.0, wy, 22.0, 24.0),
        R::new(f.x + 354.0, wy, 50.0, 24.0),
        R::new(f.x + 406.0, wy, 22.0, 24.0),
    ];
    DlgLayout {
        frame: f,
        ok,
        cancel,
        lanes,
        lane_x,
        spare,
        browse,
        field,
        loops,
        file,
        secs,
        rec,
        wave,
        sens,
        count,
    }
}

fn frame(c: &mut Canvas, r: R, d: &DlgLayout, title: &str) {
    c.rect(r, Rgb::BLACK, 0.55);
    c.rrect(d.frame, 6.0, Rgb(22, 21, 20), 0.98);
    c.rrect_stroke(d.frame, 6.0, PULSE_COLOR, 0.6, 1.2);
    txt(
        c,
        d.frame.x + 14.0,
        d.frame.y + 24.0,
        12.0,
        Align::Left,
        PULSE_COLOR,
        title,
    );
}

fn entry_line(e: &FolderEntry) -> String {
    let f = file_name(&e.path.to_string_lossy());
    if e.layers > 1 {
        format!("{}  x{}", kit::short_name(&f, 28), e.layers)
    } else {
        kit::short_name(&f, 32)
    }
}

fn draw_dialog(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let d = dlg_layout(r);
    let u = ui();
    match &u.dialog {
        Dialog::None => {}
        Dialog::Folder {
            plan,
            picked,
            scroll,
        } => {
            let dir = plan
                .dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            frame(
                c,
                r,
                &d,
                &format!(
                    "FOLDER AS KIT: {}",
                    kit::short_name(&dir, 40).to_uppercase()
                ),
            );
            mono(
                c,
                d.spare.x,
                d.frame.y + 24.0,
                7.5,
                Align::Left,
                INK_DIM,
                "CLICK A SOUND TO HEAR AND PICK IT, THEN A LANE TO PUT IT THERE",
            );
            for v in 0..PULSE_VOICES {
                let b = d.lanes[v];
                let on = *picked == Some(v);
                c.rrect(
                    b,
                    3.0,
                    if on {
                        PULSE_COLOR.mix(Rgb::BLACK, 0.45)
                    } else {
                        Rgb(34, 32, 30)
                    },
                    1.0,
                );
                mono(
                    c,
                    b.x + 12.0,
                    b.y + 25.0,
                    11.0,
                    Align::Center,
                    INK_DIM,
                    &format!("{}", v + 1),
                );
                mono(
                    c,
                    b.x + 28.0,
                    b.y + 12.0,
                    6.5,
                    Align::Left,
                    INK_DIM,
                    &PULSE_NAMES[v].to_uppercase(),
                );
                match &plan.lanes[v] {
                    Some(e) => {
                        txt(
                            c,
                            b.x + 28.0,
                            b.y + 27.0,
                            10.5,
                            Align::Left,
                            INK,
                            &kit::short_name(&e.name, 22),
                        );
                        mono(
                            c,
                            b.x + 200.0,
                            b.y + 27.0,
                            7.0,
                            Align::Left,
                            INK_DIM,
                            &entry_line(e),
                        );
                        key_cap(c, d.lane_x[v], None, "X", 8.0);
                    }
                    None => txt(
                        c,
                        b.x + 28.0,
                        b.y + 27.0,
                        10.0,
                        Align::Left,
                        INK_DIM,
                        "(keeps its sound)",
                    ),
                }
            }
            c.rrect(d.spare, 3.0, SLOT, 1.0);
            mono(
                c,
                d.spare.x + 8.0,
                d.spare.y + 14.0,
                7.5,
                Align::Left,
                INK_DIM,
                &format!("NOT ON A LANE: {}", plan.spare.len()),
            );
            let rows = ((d.spare.h - 22.0) / SPARE_ROW) as usize;
            for (k, e) in plan.spare.iter().enumerate().skip(*scroll).take(rows) {
                let y = d.spare.y + 20.0 + (k - scroll) as f32 * SPARE_ROW;
                let b = R::new(d.spare.x + 4.0, y, d.spare.w - 8.0, SPARE_ROW - 2.0);
                if *picked == Some(8 + k) {
                    c.rrect(b, 2.0, PULSE_COLOR.mix(Rgb::BLACK, 0.45), 1.0);
                }
                txt(
                    c,
                    b.x + 6.0,
                    b.y + 14.0,
                    9.5,
                    Align::Left,
                    INK,
                    &kit::short_name(&e.name, 20),
                );
                mono(
                    c,
                    b.x + 150.0,
                    b.y + 14.0,
                    7.0,
                    Align::Left,
                    INK_DIM,
                    &entry_line(e),
                );
            }
            key_cap(c, d.ok, Some(GREEN), "APPLY", 9.0);
            key_cap(c, d.cancel, None, "CANCEL", 9.0);
        }
        Dialog::Kits { list, sel, scroll } => {
            frame(c, r, &d, "LOAD A KIT");
            if list.is_empty() {
                mono(
                    c,
                    d.frame.x + 14.0,
                    d.frame.y + 60.0,
                    8.5,
                    Align::Left,
                    INK_DIM,
                    "NO KITS SAVED YET: SAVE KIT KEEPS THE PADS AS ONE",
                );
            }
            let rows = ((d.frame.h - 90.0) / KITS_ROW) as usize;
            for (k, (name, p)) in list.iter().enumerate().skip(*scroll).take(rows) {
                let b = R::new(
                    d.frame.x + 12.0,
                    d.frame.y + 40.0 + (k - scroll) as f32 * KITS_ROW,
                    d.frame.w - 24.0,
                    KITS_ROW - 3.0,
                );
                c.rrect(
                    b,
                    2.5,
                    if k == *sel {
                        PULSE_COLOR.mix(Rgb::BLACK, 0.45)
                    } else {
                        Rgb(34, 32, 30)
                    },
                    1.0,
                );
                txt(c, b.x + 8.0, b.y + 16.0, 10.5, Align::Left, INK, name);
                mono(
                    c,
                    b.right() - 8.0,
                    b.y + 15.0,
                    7.0,
                    Align::Right,
                    INK_DIM,
                    &tail(&p.to_string_lossy(), 60),
                );
            }
            key_cap(c, d.browse, None, "OTHER FILE...", 8.5);
            key_cap(c, d.ok, Some(GREEN), "LOAD", 9.0);
            key_cap(c, d.cancel, None, "CANCEL", 9.0);
        }
        Dialog::Save(e) => {
            frame(c, r, &d, "SAVE THE PADS AS A KIT");
            mono(
                c,
                d.field.x,
                d.field.y - 8.0,
                8.0,
                Align::Left,
                INK_DIM,
                "THE KIT'S NAME (ENTER SAVES, ESC CANCELS)",
            );
            draw_text_field(
                c,
                d.field,
                Some(e),
                "",
                true,
                caret_on(),
                FieldState::Normal,
                pal,
            );
            if let Some(dir) = kit::kits_dir() {
                mono(
                    c,
                    d.field.x,
                    d.field.bottom() + 18.0,
                    7.5,
                    Align::Left,
                    INK_DIM,
                    &format!("IN {}", tail(&dir.to_string_lossy(), 80)),
                );
            }
            key_cap(c, d.ok, Some(GREEN), "SAVE", 9.0);
            key_cap(c, d.cancel, None, "CANCEL", 9.0);
        }
        Dialog::Chop(ch) => {
            frame(
                c,
                r,
                &d,
                &format!(
                    "CHOP TO PULSE: {}",
                    kit::short_name(&ch.name, 40).to_uppercase()
                ),
            );
            draw_chop_sources(c, &d, shared, u.secs);
            c.rrect(d.wave, 3.0, SLOT, 1.0);
            draw_peaks(c, d.wave, &ch.peaks, INK_DIM);
            let len = ch.an.len.max(1) as f32;
            for (k, (a, b)) in ch.spans.iter().enumerate() {
                let xa = d.wave.x + *a as f32 / len * d.wave.w;
                let xb = d.wave.x + *b as f32 / len * d.wave.w;
                let col = if k % 2 == 0 { PULSE_COLOR } else { AMBER };
                c.rect(
                    R::new(xa, d.wave.y, (xb - xa).max(1.0), d.wave.h),
                    col,
                    0.16,
                );
                c.line(xa, d.wave.y, xa, d.wave.bottom(), col, 1.0, 1.5);
                mono(
                    c,
                    xa + 4.0,
                    d.wave.y + 12.0,
                    9.0,
                    Align::Left,
                    col,
                    &format!("{}", k + 1),
                );
            }
            mono(c, d.wave.x, d.wave.bottom() + 12.0 + 24.0 + 14.0, 7.5, Align::Left, INK_DIM,
                "CLICK A SLICE (OR 1 TO 8) TO HEAR IT  LEFT/RIGHT SENSITIVITY  UP/DOWN SLICES  ENTER APPLIES");
            mono(
                c,
                d.frame.x + 14.0,
                d.sens[0].cy() + 3.0,
                7.5,
                Align::Left,
                INK_DIM,
                "SENSITIVITY",
            );
            stepper(
                c,
                &d.sens,
                &format!("{} %", (ch.sens * 100.0).round() as u32),
            );
            mono(
                c,
                d.count[0].x - 50.0,
                d.count[0].cy() + 3.0,
                7.5,
                Align::Left,
                INK_DIM,
                "SLICES",
            );
            stepper(c, &d.count, &format!("{}", ch.count));
            mono(
                c,
                d.count[2].right() + 16.0,
                d.count[0].cy() + 3.0,
                7.5,
                Align::Left,
                INK,
                &format!(
                    "{} FOUND: PADS 1 TO {} GET THEM",
                    ch.spans.len(),
                    ch.spans.len()
                ),
            );
            key_cap(c, d.ok, Some(GREEN), "APPLY", 9.0);
            key_cap(c, d.cancel, None, "CANCEL", 9.0);
        }
    }
}

fn stepper(c: &mut Canvas, b: &[R; 3], value: &str) {
    key_cap(c, b[0], None, "-", 9.0);
    c.rrect(b[1], 2.5, SLOT, 1.0);
    mono(
        c,
        b[1].cx(),
        b[1].cy() + 3.5,
        9.0,
        Align::Center,
        INK,
        value,
    );
    key_cap(c, b[2], None, "+", 9.0);
}

fn draw_chop_sources(c: &mut Canvas, d: &DlgLayout, shared: &Shared, secs: usize) {
    mono(
        c,
        d.frame.x + 14.0,
        d.loops[0].cy() + 3.0,
        7.5,
        Align::Left,
        INK_DIM,
        "FROM",
    );
    for k in 0..CHANNELS {
        let has = crate::live::loop_audio(shared, k).is_some();
        key_cap(
            c,
            d.loops[k],
            has.then_some(PULSE_COLOR.mix(Rgb::BLACK, 0.2)),
            &format!("LOOP {}", k + 1),
            8.0,
        );
    }
    key_cap(c, d.file, None, "FILE...", 8.0);
    stepper(
        c,
        &d.secs,
        &format!("{} S", kit::FIELD_SECS[secs.min(kit::FIELD_SECS.len() - 1)]),
    );
    let rs = shared.scope[scope::RS_STATE].get();
    let label = if rs == crate::live::RS_RECORDING || rs == crate::live::RS_ARMED {
        format!(
            "RECORDING {} %",
            (shared.scope[scope::RS_PROGRESS].get() * 100.0) as u32
        )
    } else {
        "RECORD THE INPUT".to_string()
    };
    key_cap(
        c,
        d.rec,
        (rs == crate::live::RS_RECORDING).then_some(RED),
        &label,
        8.0,
    );
}

// ---------------------------------------------------------------- the look

pub fn look(shared: &Shared) -> u64 {
    poll(shared);
    let mut h = GEN.load(Ordering::Relaxed) ^ shared.generation().wrapping_mul(0x9e37);
    for v in 0..PULSE_VOICES {
        for k in 0..PAD_WORDS {
            h = h
                .wrapping_mul(31)
                .wrapping_add(shared.data_get(pad_word(v, k)) as u64);
        }
    }
    h ^= shared.strings_gen.load(Ordering::Acquire).wrapping_mul(7);
    if let Some(hd) = crate::live::handoff_for(shared) {
        h ^= hd.kit.overview_gen.load(Ordering::Acquire).wrapping_mul(13);
    }
    let sc = &shared.scope;
    for i in [scope::PAD_MISSING, scope::RS_STATE] {
        h = h.wrapping_mul(31).wrapping_add(sc[i].get() as u64);
    }
    if chop_open() {
        h = h
            .wrapping_mul(31)
            .wrapping_add((sc[scope::RS_PROGRESS].get() * 50.0) as u64);
    }
    for v in 0..PULSE_VOICES {
        h = h
            .wrapping_mul(31)
            .wrapping_add(sc[scope::PAD_LAYERS + v].get() as u64);
    }
    h ^ typing_look() ^ dialog_look()
}

fn dialog_look() -> u64 {
    let u = ui();
    match &u.dialog {
        Dialog::Save(e) => {
            let mut h = 17 + e.caret() as u64;
            for b in e.text().bytes() {
                h = h.wrapping_mul(31).wrapping_add(b as u64);
            }
            h ^ (caret_on() as u64) << 41
        }
        _ => 0,
    }
}

/// Requests from the browsers and the workers' results (from the look:
/// the editor's thread).
pub fn poll(shared: &Shared) {
    crate::ui_pulse::take_kit(shared);
    let take = |slot: usize| {
        let s = shared.string(slot);
        if !s.is_empty() {
            shared.set_string(slot, "");
        }
        s
    };
    let folder = take(STR_KIT_FOLDER);
    if !folder.is_empty() {
        open_folder(shared, Path::new(&folder));
    }
    let file = take(STR_KIT_FILE);
    if !file.is_empty() {
        match kit::read_kit(Path::new(&file)) {
            Ok(k) => {
                kit::apply_kit(shared, &k);
                ui().dialog = Dialog::None;
                shared.set_status(&format!("KIT {} LOADED", k.name.to_uppercase()));
            }
            Err(e) => shared.set_status(&format!("COULD NOT READ THE KIT: {e}")),
        }
        bump();
    }
    let dest = take(STR_COLLECT);
    if !dest.is_empty() {
        start_collect(shared, PathBuf::from(dest));
    }
    let chop_file = take(STR_CHOP);
    if !chop_file.is_empty() {
        start_decode(shared, chop_file);
    }
    let find_in = take(STR_FIND);
    if !find_in.is_empty() {
        start_find(shared, Some(PathBuf::from(find_in)));
    }
    if let Some(h) = crate::live::handoff_for(shared) {
        let done = h.kit.field_done.lock().ok().and_then(|mut d| d.take());
        if let Some(p) = done {
            start_decode(shared, p);
        }
    }
    let w = WORK.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(w) = w else { return };
    ui().busy.clear();
    match w {
        Work::Found(found, total) => {
            for (slot, p) in &found {
                shared.set_string(*slot, p);
            }
            if total == 0 {
                shared.set_status("NOTHING IS MISSING");
            } else if found.len() == total {
                shared.set_status(&format!("FOUND ALL {total} MISSING SAMPLES"));
            } else {
                shared.set_status(&format!(
                    "FOUND {} OF {total} MISSING SAMPLES: TRY A FOLDER (SHIFT+G)",
                    found.len()
                ));
            }
        }
        Work::Collected(res) => {
            for (slot, p) in &res.slots {
                shared.set_string(*slot, p);
            }
            if let Some(s) = &res.set {
                shared.set_string(STR_SET, &s.to_string_lossy());
            }
            let msg = if res.failed.is_empty() {
                format!("COLLECTED: {} FILES COPIED", res.copied)
            } else {
                format!(
                    "COLLECTED {} FILES, {} NOT FOUND",
                    res.copied,
                    res.failed.len()
                )
            };
            shared.set_status(&msg);
        }
        Work::Decoded(r) => match r {
            Ok((name, ch, rate)) => {
                ui().dialog = Dialog::Chop(Box::new(ChopUi::new(&name, ch, rate)));
            }
            Err(e) => shared.set_status(&format!("CANNOT CHOP THAT: {e}")),
        },
    }
    bump();
    shared.wake();
}

fn open_folder(shared: &Shared, dir: &Path) {
    let plan = kit::plan_folder(dir);
    if plan.lanes.iter().all(Option::is_none) {
        shared.set_status("NO AUDIO FILES IN THAT FOLDER");
        return;
    }
    ui().dialog = Dialog::Folder {
        plan: Box::new(plan),
        picked: None,
        scroll: 0,
    };
    bump();
}

fn start_find(shared: &Shared, extra: Option<PathBuf>) {
    let miss = kit::missing(shared);
    if miss.is_empty() {
        shared.set_status("NOTHING IS MISSING");
        return;
    }
    ui().busy = "LOOKING FOR THE MISSING SAMPLES...".into();
    let roots = kit::find_roots(&miss, extra.as_deref());
    std::thread::spawn(move || {
        let found = kit::find_again(&miss, &roots);
        *WORK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Work::Found(found, miss.len()));
    });
    bump();
}

fn start_collect(shared: &Shared, dest: PathBuf) {
    let files: Vec<(usize, String, bool)> = kit::patch_files(shared)
        .into_iter()
        .map(|(slot, p)| {
            let rr = (STR_PULSE..STR_PULSE + PULSE_VOICES).contains(&slot)
                && kit::pad_edit(shared, slot - STR_PULSE).rr != RR_OFF;
            (slot, p, rr)
        })
        .collect();
    let set = shared.string(STR_SET);
    ui().busy = "COLLECTING...".into();
    std::thread::spawn(move || {
        let set_data = (!set.is_empty())
            .then(|| {
                let p = PathBuf::from(niruaudio::preset::resolve_path(&set, None));
                std::fs::read_to_string(&p)
                    .ok()
                    .map(|t| (p, crate::live::parse_set(&t)))
            })
            .flatten();
        let known = crate::live::known_patches(crate::FACTORY);
        let res = match &set_data {
            Some((p, (name, refs))) => kit::collect(&dest, &files, Some((p, name, refs)), &known),
            None => kit::collect(&dest, &files, None, &known),
        };
        *WORK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Work::Collected(res));
    });
    bump();
}

fn start_decode(shared: &Shared, path: String) {
    ui().busy = "READING THE SOUND...".into();
    let _ = shared;
    std::thread::spawn(move || {
        let p = Path::new(&path);
        let name = p
            .file_stem()
            .map(|s| kit::tidy_name(&s.to_string_lossy()))
            .unwrap_or_default();
        let r = crate::audiofile::decode(p).map(|(ch, rate)| (name, ch, rate as f32));
        *WORK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Work::Decoded(r));
    });
}

// ---------------------------------------------------------------- actions

fn play(shared: &Shared, v: usize) {
    crate::live::play_pulse(shared, v, 0.85);
    shared.wake();
}

fn select(shared: &Shared, v: usize, hear: bool) {
    set_selected_voice(v);
    if hear {
        play(shared, v);
    }
    bump();
}

fn browse_sample(shared: &Shared, v: usize) {
    let cur = shared.string(STR_PULSE + v);
    let start = Path::new(&cur)
        .parent()
        .filter(|d| d.is_dir())
        .map(Path::to_path_buf)
        .or_else(|| niruaudio::files::library_dir("samples").filter(|d| d.is_dir()))
        .or_else(niruaudio::preset::home)
        .unwrap_or_default();
    shared.request_browse(BrowseRequest {
        slot: STR_PULSE + v,
        start,
        exts: crate::audiofile::EXTS
            .iter()
            .map(|s| s.to_string())
            .collect(),
        folders: false,
        title: format!("A SAMPLE FOR PAD {}", v + 1),
        key: "nirudamb-pulse".into(),
    });
}

pub fn clear_sample(shared: &Shared, v: usize) {
    shared.set_string(STR_PULSE + v, "");
    shared.data_gesture(true);
    for w in [PAD_EDIT, PAD_EDIT + 1, PAD_SIZE, PAD_HASH] {
        shared.data_edit(pad_word(v, w), 0);
    }
    shared.data_gesture(false);
    shared.set_status(&format!("PAD {}: BACK TO THE SYNTHESIZED SOUND", v + 1));
}

fn home_or(d: Option<PathBuf>) -> PathBuf {
    d.filter(|d| d.is_dir())
        .or_else(niruaudio::preset::home)
        .unwrap_or_default()
}

fn tool(shared: &Shared, t: usize, shift: bool) {
    match t {
        T_FOLDER => {
            let cur = shared.string(STR_PULSE + selected_voice());
            let start = home_or(
                Path::new(&cur)
                    .parent()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
                    .or_else(|| niruaudio::files::library_dir("samples")),
            );
            shared.request_folder(STR_KIT_FOLDER, &start);
        }
        T_LOAD => {
            ui().dialog = Dialog::Kits {
                list: kit::list_kits(),
                sel: 0,
                scroll: 0,
            };
        }
        T_SAVE => {
            let mut e = TextEdit::new("My kit").with_max_len(60);
            e.select_all();
            ui().dialog = Dialog::Save(e);
            shared.set_text_focus(true);
        }
        T_NIRUBEAT => {
            let start = home_or(niruaudio::preset::user_dir("nirubeat"));
            shared.request_browse(BrowseRequest {
                slot: STR_PULSE_KIT,
                start,
                exts: vec!["toml".into()],
                folders: false,
                title: "IMPORT A NIRUBEAT KIT".into(),
                key: "nirudamb-nirubeat".into(),
            });
        }
        T_CHOP => open_chop(shared),
        T_FIND => {
            if shift {
                shared.request_folder(STR_FIND, &home_or(None));
            } else {
                start_find(shared, None);
            }
        }
        _ => {
            let set = shared.string(STR_SET);
            let start = home_or(
                Path::new(&set)
                    .parent()
                    .map(Path::to_path_buf)
                    .or_else(|| niruaudio::preset::home().map(|h| h.join("Music"))),
            );
            shared.set_status("CHOOSE OR MAKE THE FOLDER TO COLLECT INTO (NEXT TO THE SET)");
            shared.request_folder(STR_COLLECT, &start);
        }
    }
    bump();
    shared.wake();
}

/// CHOP TO PULSE: opens on the first looper with a loop, else asks for a
/// file.
fn open_chop(shared: &Shared) {
    for c in 0..CHANNELS {
        if let Some(a) = crate::live::loop_audio(shared, c) {
            chop_loop(shared, c, &a);
            return;
        }
    }
    let empty = ChopUi::new(
        "NOTHING YET: A LOOP, A FILE OR THE INPUT",
        vec![vec![0.0; 64]],
        48_000.0,
    );
    ui().dialog = Dialog::Chop(Box::new(empty));
}

fn chop_loop(shared: &Shared, c: usize, a: &crate::looper::LoopAudio) {
    let _ = shared;
    let ch = vec![a.l.clone(), a.r.clone()];
    ui().dialog = Dialog::Chop(Box::new(ChopUi::new(
        &format!("Loop {}", c + 1),
        ch,
        a.rate,
    )));
}

fn browse_chop(shared: &Shared) {
    let start = home_or(niruaudio::files::library_dir("nirudamb").map(|d| d.join("resampled")));
    shared.request_browse(BrowseRequest {
        slot: STR_CHOP,
        start,
        exts: crate::audiofile::EXTS
            .iter()
            .map(|s| s.to_string())
            .collect(),
        folders: false,
        title: "A SOUND TO CHOP TO PULSE".into(),
        key: "nirudamb-chop".into(),
    });
}

/// Hear slice `k` of the chop dialog (a short file the preview plays).
fn hear_slice(shared: &Shared, ch: &ChopUi, k: usize) {
    let Some(span) = ch.spans.get(k) else { return };
    let Some(dir) = kit::chops_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let p = dir.join(".audition.wav");
    let cut = chop::cut(&ch.ch, *span, ch.rate);
    if std::fs::write(&p, niruaudio::wav::write(ch.rate as u32, 32, true, &cut)).is_ok() {
        shared.request_preview(&p.to_string_lossy());
    }
}

/// Apply the chop: the slices written and on pads 1 to N (named after
/// the sound, their edits cleared).
fn apply_chop(shared: &Shared, ch: &ChopUi) -> bool {
    if ch.an.len < 256 || ch.spans.is_empty() {
        shared.set_status("NOTHING TO CHOP YET");
        return false;
    }
    let Some(dir) = kit::chops_dir() else {
        return false;
    };
    let name = kit::safe_name(if ch.name.is_empty() { "Chop" } else { &ch.name });
    let dir = dir.join(format!("{name} {}", kit::stamp()));
    match chop::write_slices(&ch.ch, ch.rate, &ch.spans, &dir, &name) {
        Ok(files) => {
            let mut plan = FolderPlan {
                dir: dir.clone(),
                ..Default::default()
            };
            for (k, f) in files.iter().enumerate().take(PULSE_VOICES) {
                plan.lanes[k] = Some(FolderEntry {
                    path: PathBuf::from(f),
                    name: kit::tidy_name(&format!("{name} {}", k + 1)),
                    layers: 1,
                    rule: None,
                });
            }
            let n = kit::apply_plan(shared, &plan);
            shared.set_status(&format!("CHOPPED INTO {n} PADS"));
            true
        }
        Err(e) => {
            shared.set_status(&format!("COULD NOT WRITE THE SLICES: {e}"));
            false
        }
    }
}

fn step_field(shared: &Shared, f: usize, d: f32) {
    let v = selected_voice();
    let mut e = kit::pad_edit(shared, v);
    match f {
        0 => e.start = (e.start + d * 0.01).clamp(0.0, (e.end - 0.002).max(0.0)),
        1 => e.end = (e.end + d * 0.01).clamp((e.start + 0.002).min(1.0), 1.0),
        2 => e.fade_in_ms = (e.fade_in_ms + d * 10.0).clamp(0.0, 255.0 * kit::FADE_IN_STEP_MS),
        _ => e.fade_out_ms = (e.fade_out_ms + d * 25.0).clamp(0.0, 255.0 * kit::FADE_OUT_STEP_MS),
    }
    kit::set_pad_edit(shared, v, &e);
    bump();
}

fn set_rr(shared: &Shared, rr: u8) {
    let v = selected_voice();
    let mut e = kit::pad_edit(shared, v);
    e.rr = rr.min(2);
    kit::set_pad_edit(shared, v, &e);
    let n = kit::rr_layers(Path::new(&shared.string(STR_PULSE + v))).len();
    if rr != RR_OFF && n < 2 {
        shared.set_status("NO OTHER LAYERS BESIDE IT (NAME THEM LIKE KICK_1, KICK_2)");
    }
    bump();
}

fn toggle_reverse(shared: &Shared) {
    let v = selected_voice();
    let mut e = kit::pad_edit(shared, v);
    e.reverse = !e.reverse;
    kit::set_pad_edit(shared, v, &e);
    bump();
}

fn auto_name(shared: &Shared) {
    let v = selected_voice();
    kit::set_user_name(shared, v, "");
    shared.set_status("THE PAD IS NAMED AFTER ITS FILE");
    bump();
}

// ---------------------------------------------------------------- the mouse

static LAST_DOWN: Mutex<Option<(f32, f32, std::time::Instant)>> = Mutex::new(None);

fn is_double(x: f32, y: f32) -> bool {
    let mut last = LAST_DOWN.lock().unwrap_or_else(|e| e.into_inner());
    let near = last.is_some_and(|(lx, ly, t): (f32, f32, std::time::Instant)| {
        (lx - x).hypot(ly - y) < 6.0 && t.elapsed().as_millis() < 400
    });
    *last = Some((x, y, std::time::Instant::now()));
    near
}

/// A press on the rename field (caret) or elsewhere (ends the rename,
/// keeping it). True when taken.
pub fn rename_press(shared: &Shared, x: f32, y: f32, field: R) -> bool {
    let inside = field.contains(x, y);
    let mut u = ui();
    if let Some((_, e, _)) = u.rename.as_mut() {
        if inside {
            e.press(x, false, false);
            bump();
            return true;
        }
    } else {
        return false;
    }
    drop(u);
    end_rename(shared, true);
    false
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let l = layout(r);
    match ev {
        MouseEvent::Down { .. } => {
            let double = is_double(x, y);
            if dialog_open() {
                return dialog_down(shared, r, x, y);
            }
            let sel = selected_voice();
            if renaming(Place::Kit).is_some() {
                let rv = renaming(Place::Kit).unwrap_or(sel);
                let f = l.names[rv];
                if rename_press(shared, x, y, f) {
                    return true;
                }
            }
            down(shared, &l, x, y, double)
        }
        MouseEvent::Drag => {
            let d = ui().drag;
            if let Some(h) = d {
                let v = selected_voice();
                let mut e = kit::pad_edit(shared, v);
                let t = ((x - l.wave.x) / l.wave.w).clamp(0.0, 1.0);
                if h == 0 {
                    e.start = t.min((e.end - 0.002).max(0.0));
                } else {
                    e.end = t.max((e.start + 0.002).min(1.0));
                }
                kit::set_pad_edit(shared, v, &e);
                bump();
                return true;
            }
            false
        }
        MouseEvent::Up => {
            if ui().drag.take().is_some() {
                shared.data_gesture(false);
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => wheel(shared, r, &l, x, y, dy),
        _ => false,
    }
}

fn down(shared: &Shared, l: &KitLayout, x: f32, y: f32, double: bool) -> bool {
    let sel = selected_voice();
    for (i, b) in l.tools.iter().enumerate() {
        if b.contains(x, y) {
            tool(shared, i, false);
            return true;
        }
    }
    for v in 0..PULSE_VOICES {
        if l.row_load[v].contains(x, y) {
            select(shared, v, false);
            browse_sample(shared, v);
            return true;
        }
        if l.row_clear[v].contains(x, y) {
            select(shared, v, false);
            clear_sample(shared, v);
            return true;
        }
        if l.rows[v].contains(x, y) {
            if double && l.names[v].contains(x, y) {
                select(shared, v, false);
                start_rename(shared, v, Place::Kit);
            } else {
                select(shared, v, true);
            }
            return true;
        }
    }
    if l.title.contains(x, y) && double || l.rename.contains(x, y) {
        start_rename(shared, sel, Place::Kit);
        return true;
    }
    if l.auto.contains(x, y) {
        auto_name(shared);
        return true;
    }
    if l.wave.contains(x, y) {
        let e = kit::pad_edit(shared, sel);
        if double {
            let p = PadEdit {
                start: 0.0,
                end: 1.0,
                ..e
            };
            kit::set_pad_edit(shared, sel, &p);
            bump();
            return true;
        }
        let t = (x - l.wave.x) / l.wave.w;
        let h = if (t - e.start).abs() <= (t - e.end).abs() {
            0
        } else {
            1
        };
        ui().drag = Some(h);
        shared.data_gesture(true);
        let mut e2 = e;
        if h == 0 {
            e2.start = t.clamp(0.0, (e.end - 0.002).max(0.0));
        } else {
            e2.end = t.clamp((e.start + 0.002).min(1.0), 1.0);
        }
        kit::set_pad_edit(shared, sel, &e2);
        bump();
        return true;
    }
    for (i, (m, v, p)) in l.steps.iter().enumerate() {
        if m.contains(x, y) || p.contains(x, y) || v.contains(x, y) {
            ui().field = i;
            if m.contains(x, y) {
                step_field(shared, i, -1.0);
            } else if p.contains(x, y) {
                step_field(shared, i, 1.0);
            }
            bump();
            return true;
        }
    }
    if l.reverse.contains(x, y) {
        toggle_reverse(shared);
        return true;
    }
    if l.rr.contains(x, y) {
        let i = ((x - l.rr.x) / (l.rr.w / 3.0)) as u8;
        set_rr(shared, i.min(2));
        return true;
    }
    if l.play.contains(x, y) {
        play(shared, sel);
        return true;
    }
    if l.load.contains(x, y) {
        browse_sample(shared, sel);
        return true;
    }
    if l.clear.contains(x, y) {
        clear_sample(shared, sel);
        return true;
    }
    if l.find.contains(x, y) {
        tool(shared, T_FIND, false);
        return true;
    }
    false
}

fn wheel(shared: &Shared, r: R, l: &KitLayout, x: f32, y: f32, dy: f32) -> bool {
    let d = if dy > 0.0 { 1.0 } else { -1.0 };
    if dialog_open() {
        let dl = dlg_layout(r);
        let mut u = ui();
        match &mut u.dialog {
            Dialog::Folder { plan, scroll, .. } if dl.spare.contains(x, y) => {
                let max = plan.spare.len().saturating_sub(1);
                *scroll = (*scroll as i32 - d as i32).clamp(0, max as i32) as usize;
            }
            Dialog::Kits { list, scroll, .. } => {
                let max = list.len().saturating_sub(1);
                *scroll = (*scroll as i32 - d as i32).clamp(0, max as i32) as usize;
            }
            Dialog::Chop(ch) => {
                if dl.sens.iter().any(|b| b.contains(x, y)) {
                    ch.sens = (ch.sens + 0.05 * d).clamp(0.0, 1.0);
                    ch.update();
                } else if dl.count.iter().any(|b| b.contains(x, y)) {
                    ch.count =
                        (ch.count as i32 + d as i32).clamp(1, chop::MAX_SLICES as i32) as usize;
                    ch.update();
                }
            }
            _ => {}
        }
        bump();
        return true;
    }
    for (i, (m, v, p)) in l.steps.iter().enumerate() {
        if m.contains(x, y) || v.contains(x, y) || p.contains(x, y) {
            ui().field = i;
            step_field(shared, i, d);
            return true;
        }
    }
    if l.wave.contains(x, y) {
        // The nearest marker.
        let e = kit::pad_edit(shared, selected_voice());
        let t = (x - l.wave.x) / l.wave.w;
        let f = if (t - e.start).abs() <= (t - e.end).abs() {
            0
        } else {
            1
        };
        step_field(shared, f, d * 0.5);
        return true;
    }
    for v in 0..PULSE_VOICES {
        if l.rows[v].contains(x, y) {
            let n = (selected_voice() as i32 - d as i32).clamp(0, PULSE_VOICES as i32 - 1);
            select(shared, n as usize, false);
            return true;
        }
    }
    false
}

fn dialog_down(shared: &Shared, r: R, x: f32, y: f32) -> bool {
    let d = dlg_layout(r);
    let mut u = ui();
    let close = |u: &mut KitUi| {
        u.dialog = Dialog::None;
    };
    if d.cancel.contains(x, y) || !d.frame.contains(x, y) {
        close(&mut u);
        drop(u);
        shared.set_text_focus(false);
        shared.stop_preview();
        bump();
        return true;
    }
    match &mut u.dialog {
        Dialog::None => {}
        Dialog::Folder {
            plan,
            picked,
            scroll,
        } => {
            if d.ok.contains(x, y) {
                let n = kit::apply_plan(shared, plan);
                shared.set_status(&format!("{n} PADS FROM THE FOLDER"));
                close(&mut u);
                bump();
                return true;
            }
            for v in 0..PULSE_VOICES {
                if d.lane_x[v].contains(x, y) && plan.lanes[v].is_some() {
                    if let Some(e) = plan.lanes[v].take() {
                        plan.spare.insert(0, e);
                    }
                    *picked = None;
                    bump();
                    return true;
                }
                if d.lanes[v].contains(x, y) {
                    folder_pick(shared, plan, picked, v);
                    bump();
                    return true;
                }
            }
            if d.spare.contains(x, y) {
                let k = ((y - d.spare.y - 20.0) / SPARE_ROW).floor();
                if k >= 0.0 {
                    let k = k as usize + *scroll;
                    if k < plan.spare.len() {
                        folder_pick(shared, plan, picked, 8 + k);
                    }
                }
                bump();
                return true;
            }
        }
        Dialog::Kits { list, sel, scroll } => {
            if d.browse.contains(x, y) {
                let start = home_or(kit::kits_dir());
                shared.request_browse(BrowseRequest {
                    slot: STR_KIT_FILE,
                    start,
                    exts: vec!["kit".into()],
                    folders: false,
                    title: "A NIRUDAMB KIT".into(),
                    key: "nirudamb-kits".into(),
                });
                return true;
            }
            let row = ((y - d.frame.y - 40.0) / KITS_ROW).floor();
            let k = if row >= 0.0 {
                row as usize + *scroll
            } else {
                usize::MAX
            };
            if k < list.len() && x > d.frame.x + 12.0 && x < d.frame.right() - 12.0 {
                *sel = k;
            }
            if d.ok.contains(x, y) || k < list.len() {
                if let Some((_, p)) = list.get(*sel) {
                    shared.set_string(STR_KIT_FILE, &p.to_string_lossy());
                }
                close(&mut u);
            }
            bump();
            return true;
        }
        Dialog::Save(_) => {
            if d.ok.contains(x, y) {
                drop(u);
                save_from_dialog(shared);
                return true;
            }
        }
        Dialog::Chop(ch) => {
            for c in 0..CHANNELS {
                if d.loops[c].contains(x, y) {
                    match crate::live::loop_audio(shared, c) {
                        Some(a) => {
                            **ch = ChopUi::new(
                                &format!("Loop {}", c + 1),
                                vec![a.l.clone(), a.r.clone()],
                                a.rate,
                            );
                        }
                        None => shared.set_status(&format!("LOOPER {} HAS NO LOOP", c + 1)),
                    }
                    bump();
                    return true;
                }
            }
            if d.file.contains(x, y) {
                drop(u);
                browse_chop(shared);
                return true;
            }
            if d.secs[0].contains(x, y) || d.secs[2].contains(x, y) {
                let s = if d.secs[0].contains(x, y) { -1 } else { 1 };
                u.secs = (u.secs as i32 + s).clamp(0, kit::FIELD_SECS.len() as i32 - 1) as usize;
                bump();
                return true;
            }
            if d.rec.contains(x, y) {
                let secs = kit::FIELD_SECS[u.secs.min(kit::FIELD_SECS.len() - 1)];
                drop(u);
                field_record(shared, secs);
                return true;
            }
            for (b, k) in [(d.sens, 0), (d.count, 1)] {
                if b[0].contains(x, y) || b[2].contains(x, y) {
                    let s = if b[0].contains(x, y) { -1.0 } else { 1.0 };
                    if k == 0 {
                        ch.sens = (ch.sens + 0.05 * s).clamp(0.0, 1.0);
                    } else {
                        ch.count =
                            (ch.count as i32 + s as i32).clamp(1, chop::MAX_SLICES as i32) as usize;
                    }
                    ch.update();
                    bump();
                    return true;
                }
            }
            if d.wave.contains(x, y) {
                let pos = ((x - d.wave.x) / d.wave.w * ch.an.len as f32) as usize;
                if let Some(k) = ch.spans.iter().position(|(a, b)| pos >= *a && pos < *b) {
                    hear_slice(shared, ch, k);
                }
                return true;
            }
            if d.ok.contains(x, y) {
                if apply_chop(shared, ch) {
                    close(&mut u);
                }
                bump();
                return true;
            }
        }
    }
    true
}

/// A pick in the folder preview: the first click picks (and plays) a
/// sound, the second puts it on a lane (swapping with what was there).
fn folder_pick(shared: &Shared, plan: &mut FolderPlan, picked: &mut Option<usize>, at: usize) {
    let path_of = |plan: &FolderPlan, i: usize| -> Option<PathBuf> {
        if i < 8 {
            plan.lanes[i].as_ref().map(|e| e.path.clone())
        } else {
            plan.spare.get(i - 8).map(|e| e.path.clone())
        }
    };
    match *picked {
        Some(p) if p == at => *picked = None,
        Some(p) if at < 8 => {
            // Move p onto lane `at`; what was there goes where p was.
            let moving = if p < 8 {
                plan.lanes[p].take()
            } else if p - 8 < plan.spare.len() {
                Some(plan.spare.remove(p - 8))
            } else {
                None
            };
            let old = std::mem::replace(&mut plan.lanes[at], moving);
            if let Some(o) = old {
                if p < 8 {
                    plan.lanes[p] = Some(o);
                } else {
                    plan.spare.insert((p - 8).min(plan.spare.len()), o);
                }
            }
            *picked = None;
        }
        _ => {
            if let Some(path) = path_of(plan, at) {
                *picked = Some(at);
                shared.request_preview(&path.to_string_lossy());
            }
        }
    }
}

fn save_from_dialog(shared: &Shared) {
    let name = match &ui().dialog {
        Dialog::Save(e) => e.text().trim().to_string(),
        _ => return,
    };
    if name.is_empty() {
        shared.set_status("A KIT NEEDS A NAME");
        return;
    }
    match kit::save_kit(shared, &name) {
        Ok(_) => shared.set_status(&format!("KIT {} SAVED", name.to_uppercase())),
        Err(e) => shared.set_status(&format!("KIT NOT SAVED: {e}")),
    }
    ui().dialog = Dialog::None;
    shared.set_text_focus(false);
    bump();
}

fn field_record(shared: &Shared, secs: u32) {
    match crate::live::handoff_for(shared) {
        Some(h) => {
            h.kit.field_secs.store(secs, Ordering::Release);
            shared.set_status(&format!("RECORDING THE INPUT FOR {secs} S..."));
        }
        None => shared.set_status("NO ENGINE TO RECORD WITH"),
    }
    bump();
    shared.wake();
}

// ---------------------------------------------------------------- keys

/// Keys of the KIT page and of a rename anywhere (the first say: a rename
/// or a dialog takes every key).
pub fn key(ev: &KeyEvent, shared: &Shared, page: u8, keys: bool) -> bool {
    // A rename takes every key.
    if ui().rename.is_some() {
        let res = {
            let mut u = ui();
            match u.rename.as_mut() {
                Some((_, e, _)) => e.handle_key(ev, shared),
                None => EditResult::Ignored,
            }
        };
        match res {
            EditResult::Submit => end_rename(shared, true),
            EditResult::Cancel => end_rename(shared, false),
            _ => bump(),
        }
        return true;
    }
    // (Not `if let` on the guard: it would stay locked in the body.)
    let saving = matches!(ui().dialog, Dialog::Save(_));
    if saving {
        let res = {
            let mut u = ui();
            match &mut u.dialog {
                Dialog::Save(e) => e.handle_key(ev, shared),
                _ => EditResult::Ignored,
            }
        };
        match res {
            EditResult::Submit => save_from_dialog(shared),
            EditResult::Cancel => {
                ui().dialog = Dialog::None;
                shared.set_text_focus(false);
            }
            _ => {}
        }
        bump();
        return true;
    }
    let sel = selected_voice();
    // F2 renames the selected pad on the PULSE and KIT pages.
    if ev.sym == F2 && (page == crate::PAGE_PULSE || page == crate::PAGE_KIT) {
        let place = if page == crate::PAGE_KIT {
            Place::Kit
        } else {
            Place::Pulse
        };
        start_rename(shared, sel, place);
        return true;
    }
    if page != crate::PAGE_KIT || ev.ctrl || ev.alt {
        return false;
    }
    if dialog_open() {
        return dialog_key(ev, shared);
    }
    if keys {
        return false;
    }
    let field = ui().field;
    match ev.key {
        Some(Key::Up) => {
            select(shared, sel.saturating_sub(1), false);
            return true;
        }
        Some(Key::Down) => {
            select(shared, (sel + 1).min(PULSE_VOICES - 1), false);
            return true;
        }
        Some(Key::Tab) => {
            ui().field = (field + if ev.shift { 3 } else { 1 }) % 4;
            bump();
            return true;
        }
        Some(Key::Left) | Some(Key::Right) => {
            let d = if ev.key == Some(Key::Left) { -1.0 } else { 1.0 };
            step_field(shared, field, if ev.shift { d * 0.1 } else { d });
            return true;
        }
        Some(Key::Enter) => {
            play(shared, sel);
            return true;
        }
        Some(Key::Delete) | Some(Key::Backspace) => {
            clear_sample(shared, sel);
            return true;
        }
        _ => {}
    }
    let Some(t) = ev.text.as_deref().and_then(|t| t.chars().next()) else {
        return false;
    };
    match t {
        '1'..='8' => select(shared, (t as u8 - b'1') as usize, true),
        ' ' => play(shared, sel),
        'r' | 'R' => toggle_reverse(shared),
        'o' | 'O' => {
            let e = kit::pad_edit(shared, sel);
            set_rr(shared, (e.rr + 1) % 3);
        }
        'a' | 'A' => auto_name(shared),
        's' | 'S' => browse_sample(shared, sel),
        'x' | 'X' => clear_sample(shared, sel),
        'f' | 'F' => tool(shared, T_FOLDER, false),
        'k' => tool(shared, T_LOAD, false),
        'K' => tool(shared, T_SAVE, false),
        'c' => tool(shared, T_CHOP, false),
        'C' => tool(shared, T_COLLECT, false),
        'g' => tool(shared, T_FIND, false),
        'G' => tool(shared, T_FIND, true),
        'b' | 'B' => tool(shared, T_NIRUBEAT, false),
        _ => return false,
    }
    true
}

fn dialog_key(ev: &KeyEvent, shared: &Shared) -> bool {
    let mut u = ui();
    if ev.key == Some(Key::Escape) {
        u.dialog = Dialog::None;
        drop(u);
        shared.stop_preview();
        bump();
        return true;
    }
    let digit = ev
        .text
        .as_deref()
        .and_then(|t| t.chars().next())
        .filter(|c| ('1'..='8').contains(c))
        .map(|c| (c as u8 - b'1') as usize)
        .or_else(|| {
            let base = if ev.base != 0 { ev.base } else { ev.sym };
            (0x31..=0x38)
                .contains(&base)
                .then(|| (base - 0x31) as usize)
        });
    match &mut u.dialog {
        Dialog::Folder { plan, picked, .. } => {
            if ev.key == Some(Key::Enter) {
                let n = kit::apply_plan(shared, plan);
                shared.set_status(&format!("{n} PADS FROM THE FOLDER"));
                u.dialog = Dialog::None;
            } else if let Some(k) = digit {
                // 1 to 8 picks (and plays) a lane; Shift+1 to 8 puts the
                // picked sound there.
                if ev.shift && picked.is_some() {
                    folder_pick(shared, plan, picked, k);
                } else {
                    *picked = None;
                    folder_pick(shared, plan, picked, k);
                }
            } else {
                return true;
            }
        }
        Dialog::Kits { list, sel, scroll } => match ev.key {
            Some(Key::Up) => *sel = sel.saturating_sub(1),
            Some(Key::Down) => *sel = (*sel + 1).min(list.len().saturating_sub(1)),
            Some(Key::Enter) => {
                if let Some((_, p)) = list.get(*sel) {
                    shared.set_string(STR_KIT_FILE, &p.to_string_lossy());
                }
                u.dialog = Dialog::None;
            }
            _ => {
                let _ = scroll;
            }
        },
        Dialog::Chop(ch) => match ev.key {
            Some(Key::Left) | Some(Key::Right) => {
                let d = if ev.key == Some(Key::Left) {
                    -0.05
                } else {
                    0.05
                };
                ch.sens = (ch.sens + d).clamp(0.0, 1.0);
                ch.update();
            }
            Some(Key::Up) | Some(Key::Down) => {
                let d = if ev.key == Some(Key::Down) { -1 } else { 1 };
                ch.count = (ch.count as i32 + d).clamp(1, chop::MAX_SLICES as i32) as usize;
                ch.update();
            }
            Some(Key::Enter) => {
                if apply_chop(shared, ch) {
                    u.dialog = Dialog::None;
                }
            }
            _ => {
                if let Some(k) = digit {
                    hear_slice(shared, ch, k);
                }
            }
        },
        _ => {}
    }
    drop(u);
    bump();
    true
}

// ---------------------------------------------------------------- help

pub fn help(x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    let l = layout(r);
    if dialog_open() {
        let d = dlg_layout(r);
        let s = if d.ok.contains(x, y) {
            "Apply (Enter)"
        } else if d.cancel.contains(x, y) {
            "Close without changing anything (Esc)"
        } else if chop_open() && d.wave.contains(x, y) {
            "Click a slice to hear it"
        } else if chop_open() && d.loops.iter().any(|b| b.contains(x, y)) {
            "Chop this looper's loop"
        } else if chop_open() && d.rec.contains(x, y) {
            "Record the audio input for the seconds set, then chop it"
        } else {
            return None;
        };
        return Some(s.into());
    }
    for v in 0..PULSE_VOICES {
        if l.rows[v].contains(x, y) {
            let name = kit::pad_name(shared, v);
            let path = shared.string(STR_PULSE + v);
            return Some(if l.row_load[v].contains(x, y) {
                format!("Load a sample for pad {}", v + 1)
            } else if l.row_clear[v].contains(x, y) {
                "Back to the synthesized sound".into()
            } else if path.is_empty() {
                format!("{}: click plays it, double-click renames", name)
            } else {
                format!("{name}  ({})", tail(&path, 70))
            });
        }
    }
    let s = if let Some(i) = l.tools.iter().position(|b| b.contains(x, y)) {
        [
            "Load a folder as a kit: files go to lanes by their names (F)",
            "Load a saved kit (K)",
            "Save the eight pads as a kit of their own (Shift+K)",
            "Take the samples of a NIRUBEAT kit (B)",
            "Cut a loop, a file or the input at its hits into pads (C)",
            "Look for missing samples by name, size and content (G; Shift+G: in a folder)",
            "Copy every sample (and the set's patches) into one folder (Shift+C)",
        ][i]
    } else if l.wave.contains(x, y) {
        "Drag a marker: where the pad starts and ends; double-click: the whole file"
    } else if l
        .steps
        .iter()
        .any(|(a, b, c)| a.contains(x, y) || b.contains(x, y) || c.contains(x, y))
    {
        "Click - or +, or scroll (Tab picks, Left/Right move)"
    } else if l.reverse.contains(x, y) {
        "Play the pad backwards (R)"
    } else if l.rr.contains(x, y) {
        "Round robin: kick_1, kick_2... beside the file play in turn or at random (O)"
    } else if l.rename.contains(x, y) || l.title.contains(x, y) {
        "Rename the pad (F2; Enter keeps, Esc cancels)"
    } else if l.auto.contains(x, y) {
        "Name the pad after its file again (A)"
    } else if l.play.contains(x, y) {
        "Hear the pad (Space), even with the transport stopped"
    } else if l.find.contains(x, y) {
        "Find the missing file again"
    } else {
        return None;
    };
    Some(s.into())
}

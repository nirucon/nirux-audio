//! The editor: 980 x 560 logical pixels. A tab row (KIT, MIXER,
//! HUMANIZE, MAPPING), one large display that draws the active view and
//! a meter row for the sixteen outputs. Every control in the views is
//! drawn here (the kit's widgets are fixed per editor, the views are
//! not): value cells, knobs, faders, pan sliders, buttons and the kit
//! browser. Each view is a static list of items with rects, used for
//! drawing, the mouse and the hover help.
use crate::engine::*;
use crate::formats;
use crate::loader;
use crate::mapping::{self, Target, MAPS};
use crate::params::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::param::ParamInfo;
use niruaudio::shared::{Gesture, Shared};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub mod ds;

pub const MAIN: u32 = 0;
pub const TABS: u32 = 1;
pub const METERS: u32 = 2;
pub const W: f32 = 980.0;
pub const H: f32 = 560.0;
pub const TABS_R: R = R::new(16.0, 64.0, 948.0, 26.0);
pub const MAIN_R: R = R::new(16.0, 96.0, 948.0, 386.0);
pub const METERS_R: R = R::new(16.0, 488.0, 948.0, 52.0);
pub const VIEW_NAMES: [&str; 4] = ["KIT", "MIXER", "HUMANIZE", "MAPPING"];
pub const KIT_VIEW: usize = 0;
pub const MIXER_VIEW: usize = 1;
pub const HUMAN_VIEW: usize = 2;
pub const MAP_VIEW: usize = 3;
/// The library folder under `~/.local/share/nirux-audio/`.
pub const LIBRARY: &str = "drumkits";

pub fn editor_spec() -> EditorSpec {
    EditorSpec {
        width: W,
        height: H,
        tagline: "ACOUSTIC DRUMS",
        widgets: vec![
            Widget::Display {
                rect: TABS_R,
                id: TABS,
            },
            Widget::Display {
                rect: MAIN_R,
                id: MAIN,
            },
            Widget::Display {
                rect: METERS_R,
                id: METERS,
            },
        ],
        ..Default::default()
    }
}

pub fn view(shared: &Shared) -> usize {
    (shared.scope[SC_VIEW].get().max(0.0) as usize).min(MAP_VIEW)
}

// ---------------------------------------------------------------- items

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    View(usize),
    Source(usize),
    Rescan,
    OpenLibrary,
    Builtin,
    /// The kit's file browser, with the shared places.
    Places,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// A value: drag up and down, the wheel, double-click for default.
    Cell {
        r: R,
        p: usize,
        label: &'static str,
    },
    Knob {
        x: f32,
        y: f32,
        size: f32,
        p: usize,
        label: &'static str,
    },
    Fader {
        r: R,
        p: usize,
    },
    Pan {
        r: R,
        p: usize,
    },
    Toggle {
        r: R,
        p: usize,
        label: &'static str,
    },
    /// One choice of a choice parameter.
    Radio {
        r: R,
        p: usize,
        v: u8,
        label: &'static str,
    },
    Button {
        r: R,
        act: Act,
        label: &'static str,
    },
}

impl Item {
    pub fn rect(&self) -> R {
        match *self {
            Item::Knob { x, y, size, .. } => {
                let r = size * 0.5;
                R::new(x - r - 14.0, y - r - 16.0, size + 28.0, size + 32.0)
            }
            Item::Cell { r, .. }
            | Item::Fader { r, .. }
            | Item::Pan { r, .. }
            | Item::Toggle { r, .. }
            | Item::Radio { r, .. }
            | Item::Button { r, .. } => r,
        }
    }
    pub fn param(&self) -> Option<usize> {
        match *self {
            Item::Cell { p, .. }
            | Item::Knob { p, .. }
            | Item::Fader { p, .. }
            | Item::Pan { p, .. }
            | Item::Toggle { p, .. }
            | Item::Radio { p, .. } => Some(p),
            Item::Button { .. } => None,
        }
    }
}

/// The browser's list and the kit view's columns.
pub const LIST_R: R = R::new(26.0, 132.0, 310.0, 288.0);
pub const ROW_H: f32 = 18.0;
pub const LIST_ROWS: usize = 16;
const COL_X: [f32; 6] = [640.0, 694.0, 748.0, 802.0, 856.0, 910.0];
const COL_NAMES: [&str; 6] = ["LEVEL", "TUNE", "DECAY", "OH", "ROOM", "BLEED"];
const COL_FIELDS: [usize; 6] = [P_LEVEL, P_TUNE, P_DECAY, P_OH, P_ROOM, P_BLEED];
const TABLE_Y: f32 = 170.0;
const TABLE_ROW: f32 = 23.0;
/// 2.0: nineteen channels and the main output.
pub const STRIPS: usize = BUSES + 1;
pub const STRIP_W: f32 = 948.0 / STRIPS as f32;

pub fn strip_x(i: usize) -> f32 {
    MAIN_R.x + i as f32 * STRIP_W
}

fn kit_items() -> Vec<Item> {
    let mut v = vec![
        Item::Button {
            r: R::new(26.0, 106.0, 64.0, 20.0),
            act: Act::Source(0),
            label: "KITS",
        },
        Item::Button {
            r: R::new(94.0, 106.0, 72.0, 20.0),
            act: Act::Source(1),
            label: "BROWSE",
        },
        Item::Button {
            r: R::new(170.0, 106.0, 70.0, 20.0),
            act: Act::Builtin,
            label: "BUILT-IN",
        },
        Item::Button {
            r: R::new(244.0, 106.0, 92.0, 20.0),
            act: Act::Rescan,
            label: "RESCAN",
        },
        Item::Button {
            r: R::new(26.0, 450.0, 104.0, 20.0),
            act: Act::OpenLibrary,
            label: "KIT FOLDER",
        },
        Item::Button {
            r: R::new(134.0, 450.0, 96.0, 20.0),
            act: Act::Places,
            label: "PLACES...",
        },
    ];
    for p in 0..PIECES {
        let y = TABLE_Y + p as f32 * TABLE_ROW;
        for (k, f) in COL_FIELDS.iter().enumerate() {
            v.push(Item::Cell {
                r: R::new(COL_X[k], y + 1.0, 50.0, TABLE_ROW - 3.0),
                p: piece_param(p, *f),
                label: "",
            });
        }
    }
    v
}

fn mixer_items() -> Vec<Item> {
    let mut v = Vec::new();
    let y = MAIN_R.y;
    for b in 0..BUSES {
        let x = strip_x(b);
        let w = STRIP_W;
        v.push(Item::Cell {
            r: R::new(x + 5.0, y + 38.0, w - 10.0, 26.0),
            p: bus_param(b, B_HP),
            label: "HP",
        });
        v.push(Item::Cell {
            r: R::new(x + 5.0, y + 68.0, w - 10.0, 26.0),
            p: bus_param(b, B_PUNCH),
            label: "PUNCH",
        });
        v.push(Item::Cell {
            r: R::new(x + 5.0, y + 98.0, w - 10.0, 26.0),
            p: bus_param(b, B_SAT),
            label: "SAT",
        });
        v.push(Item::Pan {
            r: R::new(x + 7.0, y + 136.0, w - 14.0, 12.0),
            p: bus_param(b, B_PAN),
        });
        v.push(Item::Fader {
            r: R::new(x + w * 0.5 - 9.0, y + 162.0, 18.0, 140.0),
            p: bus_param(b, B_LEVEL),
        });
        v.push(Item::Toggle {
            r: R::new(x + 5.0, y + 326.0, (w - 14.0) * 0.5, 18.0),
            p: bus_param(b, B_MUTE),
            label: "M",
        });
        v.push(Item::Toggle {
            r: R::new(x + w * 0.5 + 2.0, y + 326.0, (w - 14.0) * 0.5, 18.0),
            p: bus_param(b, B_SOLO),
            label: "S",
        });
        v.push(Item::Toggle {
            r: R::new(x + 5.0, y + 350.0, w - 10.0, 18.0),
            p: bus_param(b, B_MAIN),
            label: "MAIN",
        });
    }
    let x = strip_x(BUSES);
    v.push(Item::Cell {
        r: R::new(x + 5.0, y + 38.0, STRIP_W - 10.0, 26.0),
        p: DYNAMICS,
        label: "DYN",
    });
    v.push(Item::Toggle {
        r: R::new(x + 5.0, y + 350.0, STRIP_W - 10.0, 18.0),
        p: AUDIENCE,
        label: "MIRROR",
    });
    v.push(Item::Cell {
        r: R::new(x + 5.0, y + 68.0, STRIP_W - 10.0, 26.0),
        p: VARIATION,
        label: "VAR",
    });
    v.push(Item::Fader {
        r: R::new(x + STRIP_W * 0.5 - 9.0, y + 162.0, 18.0, 140.0),
        p: OUTPUT,
    });
    v
}

fn human_items() -> Vec<Item> {
    let mut v = Vec::new();
    for (k, name) in DRUMMERS.iter().enumerate() {
        let (col, row) = (k % 2, k / 2);
        v.push(Item::Radio {
            r: R::new(
                26.0 + col as f32 * 140.0,
                126.0 + row as f32 * 32.0,
                132.0,
                26.0,
            ),
            p: DRUMMER,
            v: k as u8,
            label: name,
        });
    }
    for (k, name) in FEELS.iter().enumerate() {
        v.push(Item::Radio {
            r: R::new(26.0 + k as f32 * 94.0, 254.0, 88.0, 24.0),
            p: FEEL,
            v: k as u8,
            label: name,
        });
    }
    v.push(Item::Cell {
        r: R::new(26.0, 306.0, 120.0, 28.0),
        p: TAKE,
        label: "TAKE",
    });
    v.push(Item::Toggle {
        r: R::new(156.0, 310.0, 150.0, 22.0),
        p: LOOKAHEAD,
        label: "LOOK-AHEAD",
    });
    v.push(Item::Knob {
        x: 384.0,
        y: 172.0,
        size: 60.0,
        p: HUMANIZE,
        label: "Humanize",
    });
    for (k, (p, l)) in [
        (TIMING, "Timing"),
        (VELOCITY, "Velocity"),
        (ACCENT, "Accent"),
        (DRIFT, "Drift"),
        (VARIATION, "Variation"),
        (DYNAMICS, "Dynamics"),
    ]
    .iter()
    .enumerate()
    {
        v.push(Item::Knob {
            x: 480.0 + k as f32 * 82.0,
            y: 176.0,
            size: 44.0,
            p: *p,
            label: l,
        });
    }
    v
}

fn map_items() -> Vec<Item> {
    let mut v = Vec::new();
    for (k, name) in MAPPINGS.iter().enumerate() {
        v.push(Item::Radio {
            r: R::new(26.0 + k as f32 * 104.0, 108.0, 98.0, 24.0),
            p: MAPPING,
            v: k as u8,
            label: name,
        });
    }
    v.push(Item::Toggle {
        r: R::new(26.0, 142.0, 130.0, 22.0),
        p: HAT_CC,
        label: "HI-HAT CC4",
    });
    v.push(Item::Radio {
        r: R::new(756.0, 142.0, 66.0, 22.0),
        p: STREAM,
        v: 0,
        label: "AUTO",
    });
    v.push(Item::Radio {
        r: R::new(826.0, 142.0, 66.0, 22.0),
        p: STREAM,
        v: 1,
        label: "STREAM",
    });
    v.push(Item::Radio {
        r: R::new(896.0, 142.0, 58.0, 22.0),
        p: STREAM,
        v: 2,
        label: "RAM",
    });
    v
}

pub fn items(view: usize) -> &'static [Item] {
    static I: OnceLock<[Vec<Item>; 4]> = OnceLock::new();
    let all = I.get_or_init(|| [kit_items(), mixer_items(), human_items(), map_items()]);
    &all[view.min(3)]
}

pub fn tab_rect(k: usize) -> R {
    R::new(
        TABS_R.x + 4.0 + k as f32 * 96.0,
        TABS_R.y + 3.0,
        90.0,
        TABS_R.h - 6.0,
    )
}

/// Every parameter some view edits (tests).
pub fn used_params() -> Vec<bool> {
    let mut u = vec![false; COUNT];
    for v in 0..4 {
        for it in items(v) {
            if let Some(p) = it.param() {
                u[p] = true;
            }
        }
    }
    u
}

// -------------------------------------------------------------- browser

#[derive(Clone, Debug, PartialEq)]
pub enum EntryKind {
    Up,
    Dir,
    Kit(&'static str),
    /// 2.0: a kit map of a NIRU-DS pack (`path` is the pack).
    PackKit(String),
    /// 2.0: a kit of the user's kit library (`path` is its file).
    MyKit,
    /// 2.0: "Reading drum packs..." while the packs are read.
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
}

#[derive(Default)]
struct Browse {
    key: usize,
    source: usize,
    dir: PathBuf,
    entries: Vec<Entry>,
    kits: Option<Vec<Entry>>,
    gen: u64,
    /// 2.0: the NIRU-DS kit view (`ds`).
    ds: ds::State,
}

static BROWSE: Mutex<Vec<Browse>> = Mutex::new(Vec::new());

fn with_browse<T>(shared: &Shared, f: impl FnOnce(&mut Browse) -> T) -> T {
    let key = shared as *const Shared as usize;
    let mut all = BROWSE.lock().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|b| b.key == key) {
        all.retain(|b| b.key != 0);
        if all.len() > 16 {
            all.remove(0);
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| "/".into());
        all.push(Browse {
            key,
            dir: home,
            ..Default::default()
        });
    }
    let b = all.iter_mut().find(|b| b.key == key).expect("browse state");
    f(b)
}

fn kind_label(k: formats::Kind) -> &'static str {
    match k {
        formats::Kind::DrumGizmo => "DRUMGIZMO",
        formats::Kind::Sfz => "SFZ",
        formats::Kind::Hydrogen => "HYDROGEN",
        formats::Kind::Folder => "WAV",
    }
}

/// Where kits are looked for: the library, DrumGizmo's and Hydrogen's.
pub fn kit_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(l) = niruaudio::files::library_dir(LIBRARY) {
        v.push(l);
    }
    if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
        v.push(h.join(".local/share/drumgizmo"));
        v.push(h.join("drumgizmo"));
        v.push(h.join(".hydrogen/data/drumkits"));
        v.push(h.join(".local/share/hydrogen/data/drumkits"));
    }
    v.push("/usr/share/drumgizmo".into());
    v.push("/usr/share/hydrogen/data/drumkits".into());
    v.push("/usr/local/share/hydrogen/data/drumkits".into());
    v
}

/// Find kits one or two folders down in `dirs`.
pub fn scan_kits(dirs: &[PathBuf]) -> Vec<Entry> {
    let mut out = Vec::new();
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else {
            continue;
        };
        let mut subs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        subs.sort();
        for s in subs.into_iter().take(400) {
            let name = s
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            if s.is_file() && s.extension().is_some_and(|e| e.eq_ignore_ascii_case("sfz")) {
                out.push(Entry {
                    name: name.clone(),
                    path: s.clone(),
                    kind: EntryKind::Kit("SFZ"),
                });
                continue;
            }
            if !s.is_dir() {
                continue;
            }
            // A DrumGizmo kit folder may hold several kit files (full, basic).
            let mut found = kit_files(&s);
            if found.is_empty() {
                if let Some((k, _)) = formats::detect(&s) {
                    found.push(Entry {
                        name: name.clone(),
                        path: s.clone(),
                        kind: EntryKind::Kit(kind_label(k)),
                    });
                }
            }
            out.extend(found);
            if out.len() > 500 {
                return out;
            }
        }
    }
    out
}

/// The kit files directly in a folder (DrumGizmo .xml, .sfz).
fn kit_files(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    let folder = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    files
        .into_iter()
        .filter(|p| {
            !p.file_name()
                .is_some_and(|n| n.to_string_lossy().to_lowercase().contains("midimap"))
        })
        .filter_map(|p| {
            let (k, _) = formats::detect(&p)?;
            if k == formats::Kind::Folder {
                return None;
            }
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = if k == formats::Kind::Hydrogen {
                folder.clone()
            } else {
                format!("{folder} / {stem}")
            };
            Some(Entry {
                name,
                path: p,
                kind: EntryKind::Kit(kind_label(k)),
            })
        })
        // A folder of SFZ files (such as the kits `nirux-audio kits`
        // writes for each group of drum machines) lists them all.
        .take(256)
        .collect()
}

fn list_dir(dir: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    if let Some(p) = dir.parent() {
        out.push(Entry {
            name: "..".into(),
            path: p.to_path_buf(),
            kind: EntryKind::Up,
        });
    }
    out.extend(kit_files(dir));
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut subs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subs.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    for s in subs.into_iter().take(1000) {
        let name = s
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        out.push(Entry {
            name,
            path: s,
            kind: EntryKind::Dir,
        });
    }
    // WAV or FLAC files here: the folder itself is a kit.
    if formats::detect(dir).is_some_and(|(k, _)| k == formats::Kind::Folder) {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        out.insert(
            1.min(out.len()),
            Entry {
                name: format!("{name} (this folder)"),
                path: dir.to_path_buf(),
                kind: EntryKind::Kit("WAV"),
            },
        );
    }
    out
}

fn entries(b: &mut Browse) -> &[Entry] {
    if b.source == 0 {
        // 2.0: the packs' kit maps and the user's kits first (the packs
        // are read in the background: the list grows as they come).
        if ds::index_changed(b) || b.kits.is_none() {
            let mut v = ds::kit_entries();
            v.extend(scan_kits(&kit_dirs()));
            b.kits = Some(v);
        }
        b.kits.as_deref().unwrap_or(&[])
    } else {
        if b.entries.is_empty() {
            b.entries = list_dir(&b.dir);
        }
        &b.entries
    }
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

fn lamp(c: &mut Canvas, x: f32, y: f32, r: f32, pal: &Palette, on: f32) {
    c.circle(x, y, r, pal.led_off, 1.0);
    if on > 0.02 {
        c.circle(x, y, r * 2.2, pal.led, 0.16 * on);
        c.circle(x, y, r, pal.led, on.min(1.0));
    }
}

fn screen(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r, 4.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(r, 4.0, Rgb::BLACK, 0.4, 1.0);
}

fn inset(c: &mut Canvas, r: R, pal: &Palette) {
    c.rrect(r, 3.0, pal.inset, 1.0);
    c.rrect_stroke(r, 3.0, Rgb::BLACK, if pal.light { 0.18 } else { 0.4 }, 1.0);
}

#[allow(clippy::too_many_arguments)]
fn knob(
    c: &mut Canvas,
    x: f32,
    y: f32,
    size: f32,
    p: &ParamInfo,
    v: f32,
    label: &str,
    pal: &Palette,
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
    c.arc(x, y, ring, lo, hi, pal.accent, 0.9, 3.0);
    let cap = r * 0.7;
    c.disc(x, y, cap, pal.knob_hi, pal.knob);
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
        pal.label,
        1.0,
        &fmt(p, v),
    );
}

/// A value as the views show it (tune in semitones, short units).
pub fn fmt(p: &ParamInfo, v: f32) -> String {
    if p.key.ends_with("_tune") {
        if v.abs() < 0.005 {
            return "0 st".into();
        }
        return format!("{v:+.1} st");
    }
    if p.key == "take" {
        return format!("{}", v.round() as i32 + 1);
    }
    let s = p.format(v);
    s.replace(" dB", "")
        .replace(" %", "%")
        .replace(" kHz", "k")
        .replace(" Hz", "")
}

fn cell(c: &mut Canvas, r: R, p: &ParamInfo, v: f32, label: &str, pal: &Palette) {
    inset(c, r, pal);
    let changed = (v - p.default).abs() > 1e-4;
    let col = if changed { pal.accent } else { pal.text };
    if label.is_empty() {
        c.text(
            Face::Mono,
            9.0,
            r.cx(),
            r.cy() - 6.0,
            Align::Center,
            col,
            1.0,
            &fmt(p, v),
        );
    } else {
        c.text_spaced(
            Face::Sans,
            7.0,
            r.cx(),
            r.y + 2.0,
            Align::Center,
            pal.label,
            1.0,
            label,
            0.6,
        );
        c.text(
            Face::Mono,
            8.5,
            r.cx(),
            r.y + 12.5,
            Align::Center,
            col,
            1.0,
            &fmt(p, v),
        );
    }
}

fn fader(c: &mut Canvas, r: R, p: &ParamInfo, v: f32, pal: &Palette) {
    let slot = R::new(r.cx() - 2.0, r.y, 4.0, r.h);
    c.rrect(slot, 2.0, Rgb::BLACK, 0.55);
    // Scale marks: +12, 0, -12, -24, -48.
    for db in [12.0f32, 0.0, -12.0, -24.0, -36.0] {
        if db > p.max || db < p.min {
            continue;
        }
        let y = r.bottom() - p.to_normalized(db) * r.h;
        c.rect(R::new(r.x - 3.0, y, 4.0, 1.0), pal.label, 0.7);
        c.rect(R::new(r.right() - 1.0, y, 4.0, 1.0), pal.label, 0.7);
    }
    let n = p.to_normalized(v);
    let y = r.bottom() - n * r.h;
    let cap = R::new(r.x, y - 6.0, r.w, 12.0);
    c.rrect(cap.grow(0.5), 2.5, Rgb::BLACK, 0.5);
    c.gradient(cap, 2.0, pal.knob_hi, pal.knob);
    c.rect(
        R::new(cap.x + 2.0, cap.cy() - 0.5, cap.w - 4.0, 1.0),
        pal.accent,
        0.9,
    );
}

fn pan(c: &mut Canvas, r: R, p: &ParamInfo, v: f32, pal: &Palette) {
    inset(c, r, pal);
    let n = p.to_normalized(v);
    let cx = r.x + 2.0 + n * (r.w - 4.0);
    let mid = r.cx();
    let (a, b) = if cx < mid { (cx, mid) } else { (mid, cx) };
    c.rect(
        R::new(a, r.y + 3.0, (b - a).max(1.0), r.h - 6.0),
        pal.accent,
        0.8,
    );
    c.rect(R::new(cx - 1.0, r.y + 1.0, 2.0, r.h - 2.0), pal.text, 1.0);
}

fn draw_item(c: &mut Canvas, it: &Item, shared: &Shared, pal: &Palette) {
    let get = |p: usize| shared.get(p);
    match *it {
        Item::Cell { r, p, label } => cell(c, r, &PARAMS[p], get(p), label, pal),
        Item::Knob {
            x,
            y,
            size,
            p,
            label,
        } => knob(c, x, y, size, &PARAMS[p], get(p), label, pal),
        Item::Fader { r, p } => fader(c, r, &PARAMS[p], get(p), pal),
        Item::Pan { r, p } => pan(c, r, &PARAMS[p], get(p), pal),
        Item::Toggle { r, p, label } => button(c, r, pal, get(p) >= 0.5, label),
        Item::Radio { r, p, v, label } => button(c, r, pal, get(p).round() as u8 == v, label),
        Item::Button { r, act, label } => {
            let lit = match act {
                Act::Source(s) => with_browse(shared, |b| b.source == s),
                Act::Builtin => {
                    shared.string(0).is_empty() && shared.string(loader::S_KITSPEC).is_empty()
                }
                _ => false,
            };
            button(c, r, pal, lit, label)
        }
    }
}

/// A cell of the 1.x piece table (hidden for a NIRU-DS kit, which shows
/// its own drums there).
fn is_piece_cell(it: &Item) -> bool {
    matches!(it, Item::Cell { p, .. } if (PIECE0..BUS0).contains(p))
}

fn clip_text(c: &mut Canvas, face: Face, size: f32, max_w: f32, text: &str) -> String {
    if c.text_width(face, size, text, 0.0) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let s: String = chars[..n].iter().collect::<String>() + "...";
        if c.text_width(face, size, &s, 0.0) <= max_w {
            return s;
        }
    }
    String::new()
}

fn mb(bytes: usize) -> String {
    let m = bytes as f64 / 1048576.0;
    if m >= 1000.0 {
        format!("{:.1} GB", m / 1024.0)
    } else if m >= 10.0 {
        format!("{m:.0} MB")
    } else {
        format!("{m:.1} MB")
    }
}

pub fn background(_id: u32, c: &mut Canvas, rect: R, pal: &Palette) {
    c.rect(rect, pal.chassis, 1.0);
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        TABS => draw_tabs(c, rect, shared, pal),
        METERS => draw_meters(c, rect, shared, pal),
        _ => {
            c.rrect(rect, 6.0, pal.panel, 1.0);
            c.rrect_stroke(
                rect,
                6.0,
                Rgb::BLACK,
                if pal.light { 0.15 } else { 0.35 },
                1.0,
            );
            match view(shared) {
                KIT_VIEW => draw_kit(c, shared, pal),
                MIXER_VIEW => draw_mixer(c, shared, pal),
                HUMAN_VIEW => draw_human(c, shared, pal),
                _ => draw_map(c, shared, pal),
            }
            let ds_kit = view(shared) == KIT_VIEW && ds::active(shared);
            for it in items(view(shared)) {
                if ds_kit && is_piece_cell(it) {
                    continue;
                }
                draw_item(c, it, shared, pal);
            }
            if view(shared) == KIT_VIEW {
                ds::draw_dialog(c, shared, pal);
            }
            if view(shared) == MIXER_VIEW {
                for (i, u) in unused_outputs(shared).iter().enumerate() {
                    if *u {
                        let x = strip_x(i);
                        c.rect(
                            R::new(x + 1.0, MAIN_R.y + 30.0, STRIP_W - 2.0, MAIN_R.h - 36.0),
                            pal.panel,
                            0.55,
                        );
                    }
                }
            }
        }
    }
}

fn draw_tabs(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 5.0, pal.panel, 1.0);
    let v = view(shared);
    for (k, n) in VIEW_NAMES.iter().enumerate() {
        button(c, tab_rect(k), pal, k == v, n);
    }
    // The kit line: name, RAM, voices.
    let info = loader::info(shared)
        .map(|i| i.lock().map(|i| i.clone()).unwrap_or_default())
        .unwrap_or_default();
    let sc = &shared.scope;
    let state = sc[SC_STATE].get() as i32;
    let text = match state {
        1 => format!("LOADING {:.0} %", sc[SC_PROGRESS].get() * 100.0),
        3 => format!("ERROR: {}", info.error.to_uppercase()),
        _ => format!(
            "{}  {}  {}{}",
            info.name.to_uppercase(),
            info.format.to_uppercase(),
            mb(info.ram),
            if info.streaming { "  STREAMING" } else { "" }
        ),
    };
    let r = R::new(rect.x + 400.0, rect.y + 3.0, rect.w - 404.0, rect.h - 6.0);
    screen(c, r, pal);
    let t = clip_text(c, Face::Mono, 9.0, r.w - 16.0, &text);
    c.text(
        Face::Mono,
        9.0,
        r.x + 8.0,
        r.cy() - 6.0,
        Align::Left,
        if state == 3 { pal.warn } else { pal.lcd_on },
        1.0,
        &t,
    );
    if state == 1 {
        let w = (r.w - 4.0) * sc[SC_PROGRESS].get().clamp(0.0, 1.0);
        c.rect(R::new(r.x + 2.0, r.bottom() - 4.0, w, 2.0), pal.lcd_on, 0.9);
    }
}

#[allow(clippy::needless_range_loop)]
fn draw_meters(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 5.0, pal.panel, 1.0);
    let unused = unused_outputs(shared);
    for i in 0..STRIPS {
        let x = rect.x + i as f32 * STRIP_W;
        let (name, slot, out) = if i < BUSES {
            (
                BUS_SHORT[i],
                SC_METER + 1 + i,
                format!("{}/{}", 3 + 2 * i, 4 + 2 * i),
            )
        } else {
            ("MAIN", SC_METER, "1/2".to_string())
        };
        c.text_spaced(
            Face::Sans,
            7.5,
            x + STRIP_W * 0.5,
            rect.y + 3.0,
            Align::Center,
            pal.label,
            1.0,
            name,
            0.5,
        );
        let m = R::new(x + 6.0, rect.y + 16.0, STRIP_W - 12.0, 16.0);
        screen(c, m, pal);
        let lvl = shared.scope[slot].get();
        let db = 20.0 * lvl.max(1e-6).log10();
        let segs = 12;
        let lit = (((db + 48.0) / 48.0).clamp(0.0, 1.0) * segs as f32).round() as usize;
        let sw = (m.w - 6.0) / segs as f32;
        for s in 0..segs {
            let col = if s >= segs - 1 { pal.warn } else { pal.lcd_on };
            let on = s < lit;
            c.rect(
                R::new(m.x + 3.0 + s as f32 * sw, m.y + 4.0, sw - 1.2, m.h - 8.0),
                if on { col } else { pal.lcd_dim },
                if on { 1.0 } else { 0.5 },
            );
        }
        c.text(
            Face::Mono,
            7.0,
            x + STRIP_W * 0.5,
            rect.y + 36.0,
            Align::Center,
            pal.label,
            0.9,
            &out,
        );
        if unused.get(i).copied().unwrap_or(false) {
            c.rect(
                R::new(x + 1.0, rect.y + 1.0, STRIP_W - 2.0, rect.h - 2.0),
                pal.panel,
                0.6,
            );
        }
    }
}

/// 2.0: the channels the loaded kit does not play into (`outputs_used`),
/// drawn dimmed in the mixer and the meters.
pub fn unused_outputs(shared: &Shared) -> Vec<bool> {
    let t = shared.string(loader::S_OUTPUTS);
    if t.is_empty() {
        return vec![false; STRIPS];
    }
    let used: Vec<usize> = t.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (0..STRIPS)
        .map(|i| i < BUSES && !used.contains(&i))
        .collect()
}

#[allow(clippy::needless_range_loop)]
fn draw_kit(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    if ds::swapping(shared) {
        ds::draw_swap(c, shared, pal);
    } else {
        draw_browser(c, shared, pal);
    }
    draw_kit_right(c, shared, pal);
}

fn draw_browser(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    // The browser.
    let rows: Vec<Entry> = with_browse(shared, |b| entries(b).to_vec());
    let (source, dir) = with_browse(shared, |b| (b.source, b.dir.clone()));
    screen(c, LIST_R, pal);
    let scroll = sc[SC_SCROLL].get().max(0.0) as usize;
    let current = shared.string(0);
    if rows.is_empty() {
        let msg = if source == 0 {
            "No kits found yet. Run nirux samples sync to get the drum packs, BROWSE to a kit, or put kits in the kit folder."
        } else {
            "Empty folder"
        };
        for (k, line) in wrap(c, msg, LIST_R.w - 20.0).iter().enumerate() {
            c.text(
                Face::Sans,
                10.0,
                LIST_R.x + 10.0,
                LIST_R.y + 10.0 + k as f32 * 15.0,
                Align::Left,
                pal.lcd_on,
                0.9,
                line,
            );
        }
    }
    for (k, e) in rows.iter().skip(scroll).take(LIST_ROWS).enumerate() {
        let y = LIST_R.y + 3.0 + k as f32 * ROW_H;
        let loaded = match e.kind {
            EntryKind::PackKit(_) | EntryKind::MyKit => ds::is_loaded(shared, e),
            _ => {
                !current.is_empty()
                    && shared.string(loader::S_KITMAP).is_empty()
                    && shared.string(loader::S_KITSPEC).is_empty()
                    && Path::new(&current) == e.path
            }
        };
        if loaded {
            c.rect(
                R::new(LIST_R.x + 2.0, y, LIST_R.w - 4.0, ROW_H - 1.0),
                pal.lcd_on,
                0.16,
            );
        }
        let (name, tag) = match &e.kind {
            EntryKind::Up => ("..  (up)".to_string(), ""),
            EntryKind::Dir => (format!("{}/", e.name), ""),
            EntryKind::Kit(t) => (e.name.clone(), *t),
            EntryKind::PackKit(_) => (e.name.clone(), "PACK"),
            EntryKind::MyKit => (e.name.clone(), "MY KIT"),
            EntryKind::Note => (e.name.clone(), ""),
        };
        let tw = if tag.is_empty() { 0.0 } else { 72.0 };
        let n = clip_text(c, Face::Sans, 10.0, LIST_R.w - 20.0 - tw, &name);
        let col = if matches!(
            e.kind,
            EntryKind::Kit(_) | EntryKind::PackKit(_) | EntryKind::MyKit
        ) {
            pal.lcd_on
        } else {
            pal.lcd_on.mix(pal.lcd_bg, 0.3)
        };
        c.text(
            Face::Sans,
            10.0,
            LIST_R.x + 8.0,
            y + 2.0,
            Align::Left,
            col,
            1.0,
            &n,
        );
        if !tag.is_empty() {
            c.text(
                Face::Mono,
                7.5,
                LIST_R.right() - 8.0,
                y + 4.0,
                Align::Right,
                pal.lcd_on,
                0.7,
                tag,
            );
        }
    }
    if rows.len() > LIST_ROWS {
        let frac = LIST_ROWS as f32 / rows.len() as f32;
        let h = (LIST_R.h - 6.0) * frac;
        let y = LIST_R.y
            + 3.0
            + (LIST_R.h - 6.0 - h) * (scroll as f32 / (rows.len() - LIST_ROWS) as f32).min(1.0);
        c.rect(R::new(LIST_R.right() - 4.0, y, 2.0, h), pal.lcd_on, 0.5);
    }
    let where_ = if source == 0 {
        "Drum packs, your kits, DrumGizmo and Hydrogen kits".to_string()
    } else {
        dir.to_string_lossy().into_owned()
    };
    let w = clip_text(c, Face::Sans, 8.5, LIST_R.w, &where_);
    c.text(
        Face::Sans,
        8.5,
        LIST_R.x,
        LIST_R.bottom() + 6.0,
        Align::Left,
        pal.label,
        1.0,
        &w,
    );
    // Load progress.
    let state = sc[SC_STATE].get() as i32;
    let bar = R::new(236.0, 452.0, 100.0, 16.0);
    screen(c, bar, pal);
    let (txt, f) = match state {
        1 => ("LOADING".to_string(), sc[SC_PROGRESS].get()),
        3 => ("FAILED".to_string(), 0.0),
        _ => (format!("{} VOICES", sc[SC_VOICES].get() as i32), 1.0),
    };
    if state == 1 {
        c.rect(
            R::new(
                bar.x + 2.0,
                bar.y + 2.0,
                (bar.w - 4.0) * f.clamp(0.0, 1.0),
                bar.h - 4.0,
            ),
            pal.lcd_on,
            0.35,
        );
    }
    c.text(
        Face::Mono,
        8.0,
        bar.cx(),
        bar.y + 3.0,
        Align::Center,
        pal.lcd_on,
        1.0,
        &txt,
    );
}

#[allow(clippy::needless_range_loop)]
fn draw_kit_right(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let sc = &shared.scope;
    let state = sc[SC_STATE].get() as i32;
    if ds::active(shared) {
        ds::draw(c, shared, pal);
        return;
    }
    // The kit.
    let info = loader::info(shared)
        .map(|i| i.lock().map(|i| i.clone()).unwrap_or_default())
        .unwrap_or_default();
    let x = 356.0;
    {
        let t__ = clip_text(c, Face::Sans, 13.0, 600.0, &info.name);
        c.text(Face::Sans, 13.0, x, 104.0, Align::Left, pal.text, 1.0, &t__);
    }
    let line = format!(
        "{}   {:.1} kHz{}   {} mics   {} hits   RAM {} of {}{}",
        info.format,
        info.rate / 1000.0,
        if info.to_rate > 0.0 {
            format!(" to {:.1}", info.to_rate / 1000.0)
        } else {
            String::new()
        },
        info.mics.len(),
        info.samples,
        mb(info.ram),
        mb(info.full),
        if info.streaming {
            format!("   streaming, {:.0} ms heads", info.head_ms)
        } else {
            "   all in RAM".into()
        }
    );
    {
        let t__ = clip_text(c, Face::Sans, 9.0, 600.0, &line);
        c.text(Face::Sans, 9.0, x, 124.0, Align::Left, pal.label, 1.0, &t__);
    }
    let warn = if !info.error.is_empty() && state == 3 {
        info.error.clone()
    } else {
        info.warnings.first().cloned().unwrap_or_default()
    };
    if !warn.is_empty() {
        // 2.0.1: 10 px, as the missing-pack note: at 9 px the Sans space
        // (under 2 px) vanished and words ran together ("packNIRU-DS").
        {
            let t__ = clip_text(c, Face::Sans, 10.0, 600.0, &warn);
            c.text(Face::Sans, 10.0, x, 137.5, Align::Left, pal.warn, 1.0, &t__);
        }
    } else if info.format == "Built-in" {
        c.text(
            Face::Sans,
            9.0,
            x,
            138.0,
            Align::Left,
            pal.accent,
            1.0,
            "First step: pick a kit on the left (the drum packs come first).",
        );
    } else if !info.room_mics {
        c.text(
            Face::Sans,
            9.0,
            x,
            138.0,
            Align::Left,
            pal.label,
            0.8,
            "No room mics: the Room channel is NIRUDRUMS' own room.",
        );
    }
    engraved(c, x, TABLE_Y - 14.0, Align::Left, pal, "Piece", 7.5);
    engraved(c, 452.0, TABLE_Y - 14.0, Align::Left, pal, "Loaded", 7.5);
    for (k, n) in COL_NAMES.iter().enumerate() {
        engraved(
            c,
            COL_X[k] + 25.0,
            TABLE_Y - 14.0,
            Align::Center,
            pal,
            n,
            7.5,
        );
    }
    for p in 0..PIECES {
        let y = TABLE_Y + p as f32 * TABLE_ROW;
        if p % 2 == 0 {
            c.rect(
                R::new(x - 4.0, y, 608.0, TABLE_ROW),
                Rgb::BLACK,
                if pal.light { 0.04 } else { 0.1 },
            );
        }
        let pi = info.pieces.get(p).cloned().unwrap_or_default();
        let on = pi.hits > 0;
        lamp(
            c,
            x + 4.0,
            y + TABLE_ROW * 0.5,
            3.0,
            pal,
            if on { 0.5 } else { 0.0 },
        );
        c.text(
            Face::Sans,
            10.0,
            x + 14.0,
            y + 4.5,
            Align::Left,
            if on { pal.text } else { pal.label },
            if on { 1.0 } else { 0.6 },
            PIECE_NAMES[p],
        );
        let desc = if on {
            format!(
                "{} hits  {} vel  {} rr  {} mic{}",
                pi.hits,
                pi.layers,
                pi.rr.max(1),
                pi.mics,
                if pi.mics == 1 { "" } else { "s" }
            )
        } else {
            "not in this kit".into()
        };
        {
            let t__ = clip_text(c, Face::Mono, 8.0, 182.0, &desc);
            c.text(
                Face::Mono,
                8.0,
                452.0,
                y + 6.0,
                Align::Left,
                pal.label,
                if on { 1.0 } else { 0.5 },
                &t__,
            );
        }
    }
}

fn wrap(c: &mut Canvas, text: &str, w: f32) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let t = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if c.text_width(Face::Sans, 10.0, &t, 0.0) > w && !line.is_empty() {
            out.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = t;
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

#[allow(clippy::needless_range_loop)]
fn draw_mixer(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let y = MAIN_R.y;
    for i in 0..STRIPS {
        let x = strip_x(i);
        if i > 0 {
            c.rect(
                R::new(x, y + 6.0, 1.0, MAIN_R.h - 12.0),
                Rgb::BLACK,
                if pal.light { 0.12 } else { 0.3 },
            );
        }
        let name = if i < BUSES { BUS_SHORT[i] } else { "MAIN" };
        c.text_spaced(
            Face::Sans,
            8.5,
            x + STRIP_W * 0.5,
            y + 8.0,
            Align::Center,
            pal.text,
            1.0,
            name,
            0.5,
        );
        let out = if i < BUSES {
            format!("OUT {}/{}", 3 + 2 * i, 4 + 2 * i)
        } else {
            "OUT 1/2".into()
        };
        c.text(
            Face::Mono,
            7.0,
            x + STRIP_W * 0.5,
            y + 22.0,
            Align::Center,
            pal.label,
            0.9,
            &out,
        );
        let p = if i < BUSES {
            bus_param(i, B_LEVEL)
        } else {
            OUTPUT
        };
        let v = shared.get(p);
        c.text(
            Face::Mono,
            8.0,
            x + STRIP_W * 0.5,
            y + 307.0,
            Align::Center,
            pal.label,
            1.0,
            &fmt(&PARAMS[p], v),
        );
        if i < BUSES {
            c.text_spaced(
                Face::Sans,
                6.5,
                x + STRIP_W * 0.5,
                y + 150.0,
                Align::Center,
                pal.label,
                0.9,
                "PAN",
                0.5,
            );
        } else {
            c.text(
                Face::Sans,
                8.0,
                x + STRIP_W * 0.5,
                y + 108.0,
                Align::Center,
                pal.label,
                0.9,
                "Output",
            );
        }
    }
}

fn draw_human(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    engraved(c, 26.0, 108.0, Align::Left, pal, "Drummer", 8.0);
    engraved(c, 26.0, 236.0, Align::Left, pal, "Feel", 8.0);
    let notes = [
        "NIRUDRUMS reports 25 ms of latency that the",
        "host makes up, so a hit can land before or",
        "after the note in the MIDI item. Humanize 0",
        "plays exactly on the grid. The same song",
        "position always plays the same way; TAKE",
        "picks another performance.",
    ];
    for (k, l) in notes.iter().enumerate() {
        c.text(
            Face::Sans,
            9.0,
            26.0,
            354.0 + k as f32 * 14.0,
            Align::Left,
            pal.label,
            0.9,
            l,
        );
    }
    // The timing of the last hits.
    let r = R::new(330.0, 252.0, 624.0, 220.0);
    screen(c, r, pal);
    let rows: [(&str, &[usize]); 7] = [
        ("KICK", &[0]),
        ("SNARE", &[1]),
        ("TOMS", &[2, 3, 4, 5]),
        ("HI-HAT", &[6]),
        ("RIDE", &[7]),
        ("CYMBALS", &[8, 9, 10, 11]),
        ("PERC", &[12]),
    ];
    let left = r.x + 70.0;
    let width = r.w - 90.0;
    let xof = |ms: f32| left + (ms.clamp(-25.0, 25.0) + 25.0) / 50.0 * width;
    for ms in [-20.0f32, -10.0, 0.0, 10.0, 20.0] {
        let x = xof(ms);
        c.rect(
            R::new(x, r.y + 8.0, 1.0, r.h - 30.0),
            pal.lcd_on,
            if ms == 0.0 { 0.5 } else { 0.15 },
        );
        let t = if ms == 0.0 {
            "GRID".to_string()
        } else {
            format!("{ms:+.0}")
        };
        c.text(
            Face::Mono,
            7.5,
            x,
            r.bottom() - 18.0,
            Align::Center,
            pal.lcd_on,
            0.7,
            &t,
        );
    }
    c.text(
        Face::Mono,
        7.5,
        r.x + 8.0,
        r.bottom() - 18.0,
        Align::Left,
        pal.lcd_on,
        0.7,
        "EARLY  MS  LATE",
    );
    let rh = (r.h - 30.0) / rows.len() as f32;
    for (k, (name, _)) in rows.iter().enumerate() {
        c.text(
            Face::Mono,
            7.5,
            r.x + 8.0,
            r.y + 8.0 + k as f32 * rh + rh * 0.5 - 5.0,
            Align::Left,
            pal.lcd_on,
            0.8,
            name,
        );
    }
    let sc = &shared.scope;
    let newest = (sc[SC_RING_POS].get() as i64 % 100) as usize;
    for k in 0..RING {
        let slot = (newest + RING - 1 - k) % RING;
        let piece = sc[SC_RING + slot * 3].get() as usize;
        let ms = sc[SC_RING + slot * 3 + 1].get();
        let vel = sc[SC_RING + slot * 3 + 2].get();
        if vel <= 0.0 {
            continue;
        }
        let Some(row) = rows.iter().position(|(_, ps)| ps.contains(&piece)) else {
            continue;
        };
        let y = r.y + 8.0 + row as f32 * rh + rh * 0.5;
        let age = 1.0 - k as f32 / RING as f32;
        c.circle(xof(ms), y, 1.5 + 3.0 * vel, pal.lcd_on, 0.25 + 0.7 * age);
    }
}

fn draw_map(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    // Hi-hat openness.
    let open = shared.scope[SC_HAT].get();
    let m = R::new(166.0, 142.0, 200.0, 22.0);
    screen(c, m, pal);
    c.rect(
        R::new(
            m.x + 2.0,
            m.y + 2.0,
            (m.w - 4.0) * open.clamp(0.0, 1.0),
            m.h - 4.0,
        ),
        pal.lcd_on,
        0.35,
    );
    c.text(
        Face::Mono,
        8.0,
        m.x + 6.0,
        m.y + 5.0,
        Align::Left,
        pal.lcd_on,
        1.0,
        &format!("PEDAL OPEN {:.0} %", open * 100.0),
    );
    let last = shared.scope[SC_LASTKEY].get() as u8;
    let lk = R::new(376.0, 142.0, 220.0, 22.0);
    screen(c, lk, pal);
    let map = shared.get(MAPPING).round() as usize;
    let info = loader::info(shared)
        .map(|i| i.lock().map(|i| i.clone()).unwrap_or_default())
        .unwrap_or_default();
    let entries: Vec<(u8, String, bool)> = if map >= mapping::KIT_MAP {
        if info.key_map.is_empty() {
            MAPS[0]
                .entries
                .iter()
                .map(|(k, t)| (*k, mapping::target_name(*t), true))
                .collect()
        } else {
            info.key_map
                .iter()
                .map(|(k, n)| (*k, n.clone(), true))
                .collect()
        }
    } else {
        MAPS[map]
            .entries
            .iter()
            .map(|(k, t)| {
                let has = match t {
                    Target::Art(a) | Target::Flam(a) => {
                        info.arts.get(*a as usize).copied().unwrap_or(false)
                    }
                    _ => true,
                };
                (*k, mapping::target_name(*t), has)
            })
            .collect()
    };
    let name_of = |k: u8| {
        entries
            .iter()
            .find(|e| e.0 == k)
            .map(|e| e.1.clone())
            .unwrap_or_else(|| "-".into())
    };
    {
        let t__ = clip_text(
            c,
            Face::Mono,
            8.0,
            lk.w - 12.0,
            &format!(
                "LAST {} {} {}",
                last,
                mapping::key_name(last),
                name_of(last)
            ),
        );
        c.text(
            Face::Mono,
            8.0,
            lk.x + 6.0,
            lk.y + 5.0,
            Align::Left,
            pal.lcd_on,
            1.0,
            &t__,
        );
    }
    engraved(c, 606.0, 148.0, Align::Left, pal, "Disk streaming", 7.5);
    // The notes in columns.
    let grid = R::new(26.0, 176.0, 928.0, 262.0);
    screen(c, grid, pal);
    let scroll = shared.scope[SC_MSCROLL].get().max(0.0) as usize;
    let per_col = 14;
    let cols = 4;
    let cw = grid.w / cols as f32;
    for (k, (key, name, has)) in entries
        .iter()
        .skip(scroll * per_col)
        .take(per_col * cols)
        .enumerate()
    {
        let (col, row) = (k / per_col, k % per_col);
        let x = grid.x + 8.0 + col as f32 * cw;
        let y = grid.y + 6.0 + row as f32 * 18.0;
        if *key == last {
            c.rect(R::new(x - 4.0, y - 1.0, cw - 8.0, 17.0), pal.lcd_on, 0.18);
        }
        c.text(
            Face::Mono,
            8.5,
            x,
            y + 2.0,
            Align::Left,
            pal.lcd_on,
            0.7,
            &format!("{key:>3} {:<4}", mapping::key_name(*key)),
        );
        let t = clip_text(c, Face::Sans, 9.5, cw - 80.0, name);
        c.text(
            Face::Sans,
            9.5,
            x + 68.0,
            y + 1.0,
            Align::Left,
            pal.lcd_on,
            if *has { 1.0 } else { 0.45 },
            &t,
        );
    }
    let foot = if map >= mapping::KIT_MAP {
        "The kit's own note map (DrumGizmo midimap, SFZ keys, Hydrogen order)."
    } else {
        "Dim: not in this kit, played by the nearest piece. REAPER note names: MIDINoteNames/NIRUDRUMS.txt."
    };
    c.text(
        Face::Sans,
        9.0,
        26.0,
        446.0,
        Align::Left,
        pal.label,
        1.0,
        foot,
    );
}

// ---------------------------------------------------------------- looks

fn mix(h: &mut u64, v: u64) {
    *h ^= v;
    *h = h.wrapping_mul(0x100000001b3);
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let sc = &shared.scope;
    let mut h = 0xcbf29ce484222325u64;
    match id {
        TABS => {
            mix(&mut h, view(shared) as u64);
            mix(&mut h, sc[SC_GEN].get().to_bits() as u64);
            mix(&mut h, sc[SC_STATE].get().to_bits() as u64);
            mix(&mut h, (sc[SC_PROGRESS].get() * 50.0) as u64);
        }
        METERS => {
            for ch in shared.string(loader::S_OUTPUTS).bytes() {
                mix(&mut h, ch as u64);
            }
            for k in 0..STRIPS {
                let db = 20.0 * sc[SC_METER + k].get().max(1e-6).log10();
                mix(
                    &mut h,
                    (((db + 48.0) / 48.0).clamp(0.0, 1.0) * 12.0).round() as u64,
                );
            }
        }
        _ => {
            let v = view(shared);
            mix(&mut h, v as u64);
            for p in 0..COUNT {
                mix(&mut h, shared.get(p).to_bits() as u64);
            }
            mix(&mut h, sc[SC_GEN].get().to_bits() as u64);
            mix(&mut h, sc[SC_STATE].get().to_bits() as u64);
            match v {
                KIT_VIEW => {
                    mix(&mut h, (sc[SC_PROGRESS].get() * 100.0) as u64);
                    mix(&mut h, sc[SC_SCROLL].get().to_bits() as u64);
                    mix(&mut h, sc[SC_VOICES].get().to_bits() as u64);
                    mix(&mut h, with_browse(shared, |b| b.gen));
                    for ch in shared.string(0).bytes() {
                        mix(&mut h, ch as u64);
                    }
                    ds::look(&mut h, shared);
                }
                HUMAN_VIEW => mix(&mut h, sc[SC_RING_POS].get().to_bits() as u64),
                MAP_VIEW => {
                    mix(&mut h, sc[SC_KEYGEN].get().to_bits() as u64);
                    mix(&mut h, (sc[SC_HAT].get() * 50.0) as u64);
                    mix(&mut h, sc[SC_MSCROLL].get().to_bits() as u64);
                }
                _ => {}
            }
        }
    }
    h
}

// ---------------------------------------------------------------- mouse

#[derive(Clone, Copy, Debug)]
struct Drag {
    p: usize,
    x: f32,
    y: f32,
    n: f32,
    kind: u8,
    r: R,
}

static DRAG: Mutex<Option<Drag>> = Mutex::new(None);

fn set_norm(shared: &Shared, p: usize, n: f32, g: Gesture) {
    let info = &PARAMS[p];
    shared.edit(p, info.from_normalized(n.clamp(0.0, 1.0)), g);
}

pub fn hit_item(view: usize, x: f32, y: f32) -> Option<&'static Item> {
    items(view).iter().find(|it| it.rect().contains(x, y))
}

pub fn list_row(x: f32, y: f32) -> Option<usize> {
    if !LIST_R.contains(x, y) {
        return None;
    }
    let k = ((y - LIST_R.y - 3.0) / ROW_H).floor();
    (k >= 0.0 && (k as usize) < LIST_ROWS).then_some(k as usize)
}

fn act(shared: &Shared, a: Act) {
    match a {
        Act::View(v) => shared.scope[SC_VIEW].set(v as f32),
        Act::Source(s) => {
            with_browse(shared, |b| {
                b.source = s;
                // KITS looks again: a kit added since shows up.
                if s == 0 {
                    b.kits = None;
                }
                b.gen += 1;
            });
            shared.scope[SC_SCROLL].set(0.0);
        }
        Act::Rescan => {
            crate::pack::INDEX.rescan();
            with_browse(shared, |b| {
                b.kits = None;
                b.entries.clear();
                b.gen += 1;
            });
        }
        Act::Builtin => {
            ds::push_undo(shared);
            shared.set_strings(&[
                (loader::S_KIT, ""),
                (loader::S_KITMAP, ""),
                (loader::S_CHARACTER, ""),
                (loader::S_KITSPEC, ""),
            ]);
        }
        Act::Places => {
            // The drum machine collection when there is one (the browser
            // starts in the folder used last anyway).
            let drums = niruaudio::filebrowse::home().join("Music/Drum-machines");
            let start = if drums.is_dir() {
                drums
            } else {
                with_browse(shared, |b| b.dir.clone())
            };
            shared.request_browse(niruaudio::shared::BrowseRequest {
                slot: 0,
                start,
                exts: vec!["sfz".into(), "xml".into()],
                folders: true,
                title: "Choose a kit (a file or a folder)".into(),
                key: "kit".into(),
            });
        }
        Act::OpenLibrary => {
            if let Some(l) = niruaudio::files::library_dir(LIBRARY) {
                let _ = std::fs::create_dir_all(&l);
                let _ = std::process::Command::new("xdg-open")
                    .arg(&l)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
        }
    }
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    // The editor gives positions inside the display; items use editor
    // coordinates.
    let (x, y) = (x + rect.x, y + rect.y);
    if id == TABS {
        if let MouseEvent::Down { .. } = ev {
            for k in 0..VIEW_NAMES.len() {
                if tab_rect(k).contains(x, y) {
                    act(shared, Act::View(k));
                    return true;
                }
            }
        }
        return false;
    }
    if id != MAIN {
        return false;
    }
    let v = view(shared);
    if v == KIT_VIEW {
        if let Some(r) = ds::mouse(ev, x, y, shared) {
            return r;
        }
    }
    match ev {
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            if v == KIT_VIEW {
                if let Some(row) = list_row(x, y) {
                    let scroll = shared.scope[SC_SCROLL].get().max(0.0) as usize;
                    let e = with_browse(shared, |b| entries(b).get(scroll + row).cloned());
                    if let Some(e) = e {
                        match e.kind {
                            EntryKind::Up | EntryKind::Dir => with_browse(shared, |b| {
                                b.dir = e.path.clone();
                                b.entries.clear();
                                b.source = 1;
                                b.gen += 1;
                            }),
                            EntryKind::Kit(_) => {
                                ds::push_undo(shared);
                                shared.set_strings(&[
                                    (loader::S_KIT, &e.path.to_string_lossy()),
                                    (loader::S_KITMAP, ""),
                                    (loader::S_CHARACTER, ""),
                                    (loader::S_KITSPEC, ""),
                                ]);
                            }
                            EntryKind::PackKit(ref k) => ds::pick_pack_kit(shared, &e.path, k),
                            EntryKind::MyKit => ds::pick_my_kit(shared, &e.path),
                            EntryKind::Note => {}
                        }
                        if matches!(e.kind, EntryKind::Up | EntryKind::Dir) {
                            shared.scope[SC_SCROLL].set(0.0);
                        }
                    }
                    return true;
                }
            }
            let Some(it) = hit_item(v, x, y) else {
                return false;
            };
            if v == KIT_VIEW && is_piece_cell(it) && ds::active(shared) {
                return false;
            }
            match *it {
                Item::Button { act: a, .. } => {
                    act(shared, a);
                    true
                }
                Item::Toggle { p, .. } => {
                    shared.edit(
                        p,
                        if shared.get(p) >= 0.5 { 0.0 } else { 1.0 },
                        Gesture::Single,
                    );
                    true
                }
                Item::Radio { p, v, .. } => {
                    shared.edit(p, v as f32, Gesture::Single);
                    true
                }
                Item::Cell { p, .. }
                | Item::Knob { p, .. }
                | Item::Fader { p, .. }
                | Item::Pan { p, .. } => {
                    if double || button == 3 {
                        shared.edit(p, PARAMS[p].default, Gesture::Single);
                        return true;
                    }
                    let kind = match it {
                        Item::Fader { .. } => 1,
                        Item::Pan { .. } => 2,
                        _ => 0,
                    };
                    let r = it.rect();
                    let n0 = shared.normalized(p);
                    let n = match kind {
                        1 => 1.0 - (y - r.y) / r.h,
                        2 => (x - r.x) / r.w,
                        _ => n0,
                    };
                    set_norm(shared, p, n, Gesture::Begin);
                    *DRAG.lock().unwrap_or_else(|e| e.into_inner()) = Some(Drag {
                        p,
                        x,
                        y,
                        n,
                        kind: kind + if shift { 10 } else { 0 },
                        r,
                    });
                    true
                }
            }
        }
        MouseEvent::Drag => {
            let d = *DRAG.lock().unwrap_or_else(|e| e.into_inner());
            let Some(d) = d else { return false };
            let fine = d.kind >= 10;
            let n = match d.kind % 10 {
                1 => 1.0 - (y - d.r.y) / d.r.h,
                2 => (x - d.r.x) / d.r.w,
                _ => d.n + (d.y - y) / if fine { 800.0 } else { 160.0 },
            };
            let _ = d.x;
            set_norm(shared, d.p, n, Gesture::Drag);
            true
        }
        MouseEvent::Up => {
            let d = DRAG.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(d) = d {
                shared.edit(d.p, shared.get(d.p), Gesture::End);
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, shift } => {
            if v == KIT_VIEW && LIST_R.contains(x, y) {
                let n = with_browse(shared, |b| entries(b).len());
                let s = shared.scope[SC_SCROLL].get() - dy.signum() * 3.0;
                let max = n.saturating_sub(LIST_ROWS) as f32;
                shared.scope[SC_SCROLL].set(s.clamp(0.0, max));
                return true;
            }
            if v == MAP_VIEW && y > 176.0 {
                let s = shared.scope[SC_MSCROLL].get() - dy.signum();
                shared.scope[SC_MSCROLL].set(s.clamp(0.0, 3.0));
                return true;
            }
            let Some(it) = hit_item(v, x, y) else {
                return false;
            };
            if v == KIT_VIEW && is_piece_cell(it) && ds::active(shared) {
                return false;
            }
            let Some(p) = it.param() else { return false };
            let info = &PARAMS[p];
            let step = if info.is_stepped() {
                1.0 / info.steps() as f32
            } else if shift {
                0.005
            } else {
                0.025
            };
            set_norm(
                shared,
                p,
                shared.normalized(p) + dy.signum() * step,
                Gesture::Single,
            );
            true
        }
        MouseEvent::Move => false,
    }
}

/// The browser's rows (tests and help).
pub fn browser_entry(shared: &Shared, row: usize) -> Option<Entry> {
    let scroll = shared.scope[SC_SCROLL].get().max(0.0) as usize;
    with_browse(shared, |b| entries(b).get(scroll + row).cloned())
}

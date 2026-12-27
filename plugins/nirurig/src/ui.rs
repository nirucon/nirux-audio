#![allow(clippy::needless_range_loop)]
//! The editor: three pages. SIMPLE has the preset browser, the chain at a
//! glance, the tuner and four big knobs (GAIN, TONE, ROOM, MIX). RIG has
//! the pedalboard (click a pedal's name to change it, drag a pedal to
//! reorder, stomp the footswitch), the amp with its own face per family
//! and the cab with two mics to drag over the cone. POST has dual, the
//! effects after the cab and the output.
use crate::engine::{self, SC_GEN};
use crate::params::*;
use crate::voicing::{builtin_amps, builtin_cabs, AmpVoicing, Tubes};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{knob, label, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::preset::{parse_preset, Preset};
use niruaudio::shared::{Gesture, Shared};
use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock};

pub const D_PRESETS: u32 = 0;
pub const D_CHAIN: u32 = 1;
pub const D_TUNER: u32 = 2;
pub const D_PEDALS: u32 = 3;
pub const D_AMP: u32 = 4;
pub const D_CAB: u32 = 5;
pub const D_PACKS: u32 = 6;
/// The post delay's Time knob (drawn here: it shows the time with Long).
pub const D_DLY_TIME: u32 = 7;
/// The post reverb's IR (the IR space, 1.3).
pub const D_REV_IR: u32 = 8;
/// A selector for a choice parameter: `SEL0 + param`.
pub const SEL0: u32 = 1000;

pub const PAGES: &[&str] = &["SIMPLE", "RIG", "POST", "LIVE", "MIDI"];
pub const PAGE_SIMPLE: u8 = 0;
pub const PAGE_RIG: u8 = 1;
pub const PAGE_POST: u8 = 2;
/// 1.4: banks, set lists and switching; the MIDI controller.
pub const PAGE_LIVE: u8 = 3;
pub const PAGE_MIDI: u8 = 4;
pub const TABS: R = R::new(16.0, 60.0, 550.0, 24.0);
/// The scope slot holding the page.
pub const SC_PAGE: usize = 12;

pub const W: f32 = 1100.0;
pub const H: f32 = 724.0;

pub const R_PRESETS: R = R::new(16.0, 94.0, 560.0, 618.0);
pub const R_CHAIN: R = R::new(588.0, 94.0, 496.0, 132.0);
pub const R_TUNER: R = R::new(588.0, 236.0, 496.0, 96.0);
pub const R_PEDALS: R = R::new(16.0, 94.0, 1068.0, 206.0);
pub const R_AMP: R = R::new(16.0, 310.0, 652.0, 214.0);
pub const R_CAB: R = R::new(680.0, 310.0, 404.0, 214.0);
pub const R_PACKS: R = R::new(588.0, 520.0, 496.0, 192.0);
/// Around the post delay's Time knob (centre 420, 440; 44 across).
pub const R_DLY_TIME: R = R::new(384.0, 392.0, 72.0, 96.0);
pub const R_REV_IR: R = R::new(756.0, 340.0, 310.0, 24.0);
const DLY_KNOB: (f32, f32, f32) = (420.0, 440.0, 44.0);

fn rgb(c: (u8, u8, u8)) -> Rgb {
    Rgb(c.0, c.1, c.2)
}

/// The editor layout.
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let sw = |param, x, y, w, label| Widget::Switch {
        param,
        rect: R::new(x, y, w, 26.0),
        label,
    };
    let tg = |param, x, y, w, label| Widget::Toggle {
        param,
        rect: R::new(x, y, w, 22.0),
        label,
    };
    let sel = |param: usize, x, y, w| Widget::Display {
        rect: R::new(x, y, w, 36.0),
        id: SEL0 + param as u32,
    };
    let group = |x, y, w, h, label| Widget::Group {
        rect: R::new(x, y, w, h),
        label,
    };
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    let mut add = |page: u8, list: Vec<Widget>| {
        pages.extend(std::iter::repeat_n(page, list.len()));
        w.extend(list);
    };
    // ---- SIMPLE ---------------------------------------------------------------
    add(
        PAGE_SIMPLE,
        vec![
            Widget::Display {
                rect: R_PRESETS,
                id: D_PRESETS,
            },
            Widget::Display {
                rect: R_CHAIN,
                id: D_CHAIN,
            },
            Widget::Display {
                rect: R_TUNER,
                id: D_TUNER,
            },
            group(588.0, 344.0, 496.0, 368.0, ""),
            knob(GAIN, 650.0, 430.0, 88.0, "GAIN"),
            knob(TONE, 774.0, 430.0, 88.0, "TONE"),
            knob(ROOM, 898.0, 430.0, 88.0, "ROOM"),
            knob(FX_MIX, 1022.0, 430.0, 88.0, "MIX"),
            knob(INPUT, 650.0, 610.0, 44.0, "Input"),
            knob(GATE, 774.0, 610.0, 44.0, "Gate"),
            knob(OUTPUT, 1022.0, 610.0, 44.0, "Output"),
            tg(TUNER, 850.0, 600.0, 96.0, "Tuner"),
            tg(DUAL, 850.0, 660.0, 96.0, "Dual"),
        ],
    );
    // ---- RIG -------------------------------------------------------------------------
    add(
        PAGE_RIG,
        vec![
            Widget::Display {
                rect: R_PEDALS,
                id: D_PEDALS,
            },
            Widget::Display {
                rect: R_AMP,
                id: D_AMP,
            },
            Widget::Display {
                rect: R_CAB,
                id: D_CAB,
            },
            group(16.0, 534.0, 212.0, 178.0, "INPUT"),
            knob(INPUT, 64.0, 598.0, 42.0, "Input"),
            knob(GATE, 172.0, 598.0, 42.0, "Gate"),
            tg(TUNER, 64.0, 670.0, 116.0, "Tuner mute"),
            group(236.0, 534.0, 432.0, 178.0, "AMP"),
            knob(SAG, 284.0, 598.0, 42.0, "Sag"),
            knob(AMP_LEVEL, 380.0, 598.0, 42.0, "Level"),
            sw(QUALITY, 440.0, 586.0, 96.0, "Quality"),
            Widget::File {
                slot: STR_NAM,
                rect: R::new(252.0, 660.0, 400.0, 36.0),
                label: "NAM capture (amp: NAM Capture)",
                exts: &["nam"],
                library: "nam",
                link: Some(("Get captures at tone3000.com", "https://www.tone3000.com")),
            },
            group(680.0, 534.0, 404.0, 178.0, "MICS"),
            sel(MIC_A, 696.0, 560.0, 190.0),
            sel(MIC_B, 696.0, 604.0, 190.0),
            knob(MIC_A_AXIS, 930.0, 590.0, 36.0, "A axis"),
            knob(MIC_B_AXIS, 1030.0, 590.0, 36.0, "B axis"),
            knob(CAB_LOW, 930.0, 670.0, 36.0, "Low cut"),
            knob(CAB_HIGH, 1030.0, 670.0, 36.0, "High cut"),
            Widget::File {
                slot: STR_IR,
                rect: R::new(696.0, 656.0, 190.0, 36.0),
                label: "User IR",
                exts: &["wav"],
                library: "ir",
                link: None,
            },
        ],
    );
    // ---- POST ------------------------------------------------------------------------
    add(
        PAGE_POST,
        vec![
            group(
                16.0,
                94.0,
                1068.0,
                112.0,
                "DUAL: TWO AMPS AND CABS, LEFT AND RIGHT",
            ),
            tg(DUAL, 40.0, 144.0, 96.0, "Dual"),
            sel(AMP_B, 170.0, 138.0, 220.0),
            sel(CAB_B, 410.0, 138.0, 220.0),
            knob(GAIN_B, 730.0, 160.0, 44.0, "Gain B"),
            knob(WIDTH, 850.0, 160.0, 44.0, "Width"),
            group(16.0, 216.0, 348.0, 290.0, "MODULATION"),
            tg(MOD_ON, 36.0, 250.0, 90.0, "On"),
            sel(MOD_MODE, 140.0, 244.0, 206.0),
            knob(MOD_RATE, 74.0, 400.0, 52.0, "Rate"),
            knob(MOD_DEPTH, 190.0, 400.0, 52.0, "Depth"),
            knob(MOD_MIX, 306.0, 400.0, 52.0, "Mix"),
            group(376.0, 216.0, 348.0, 290.0, "DELAY"),
            tg(DLY_ON, 396.0, 250.0, 90.0, "On"),
            sel(DLY_MODE, 500.0, 244.0, 206.0),
            sel(DLY_SYNC, 500.0, 290.0, 206.0),
            sel(DLY_STEREO, 500.0, 336.0, 206.0),
            tg(DLY_LONG, 396.0, 343.0, 90.0, "Long x5"),
            Widget::Display {
                rect: R_DLY_TIME,
                id: D_DLY_TIME,
            },
            knob(DLY_FB, 506.0, 440.0, 44.0, "Feedback"),
            knob(DLY_CHAR, 592.0, 440.0, 44.0, "Character"),
            knob(DLY_MIX, 678.0, 440.0, 44.0, "Mix"),
            group(736.0, 216.0, 348.0, 290.0, "REVERB"),
            tg(REV_ON, 756.0, 250.0, 90.0, "On"),
            sel(REV_SPACE, 860.0, 244.0, 206.0),
            sel(REV_SHIMMER, 860.0, 290.0, 206.0),
            tg(REV_FREEZE, 756.0, 296.0, 90.0, "Freeze"),
            Widget::Display {
                rect: R_REV_IR,
                id: D_REV_IR,
            },
            knob(REV_DECAY, 820.0, 420.0, 52.0, "Decay"),
            knob(REV_MIX, 1000.0, 420.0, 52.0, "Mix"),
            group(16.0, 516.0, 560.0, 196.0, "OUTPUT"),
            knob(ROOM, 76.0, 600.0, 52.0, "Room"),
            knob(TONE, 182.0, 600.0, 52.0, "Tone"),
            knob(FX_MIX, 288.0, 600.0, 52.0, "FX mix"),
            knob(OUTPUT, 394.0, 600.0, 52.0, "Output"),
            tg(TUNER, 450.0, 660.0, 110.0, "Tuner mute"),
            Widget::Display {
                rect: R_PACKS,
                id: D_PACKS,
            },
        ],
    );
    // ---- LIVE, MIDI and the stage view (1.4) -----------------------------------
    use crate::ui_live::{D_LIVE, D_MIDI, D_STAGE, R_LIVE, R_STAGE};
    add(
        PAGE_LIVE,
        vec![Widget::Display {
            rect: R_LIVE,
            id: D_LIVE,
        }],
    );
    add(
        PAGE_MIDI,
        vec![Widget::Display {
            rect: R_LIVE,
            id: D_MIDI,
        }],
    );
    add(
        niruaudio::gui::editor::MODAL_PAGE,
        vec![Widget::Display {
            rect: R_STAGE,
            id: D_STAGE,
        }],
    );
    EditorSpec {
        width: W,
        height: H,
        tagline: "GUITAR RIG",
        widgets: w,
        pages: PAGES,
        page_tabs: TABS,
        page_slot: SC_PAGE,
        widget_page: pages,
        modal: Some(crate::ui_live::modal),
        param_menu: Some(crate::ui_live::param_menu),
        param_pick: Some(crate::ui_live::param_pick),
        ..Default::default()
    }
}

// ---- Shared helpers -----------------------------------------------------------------

fn v(shared: &Shared, i: usize) -> f32 {
    shared.get(i)
}

fn norm(shared: &Shared, i: usize) -> f32 {
    PARAMS[i].to_normalized(shared.get(i))
}

fn set(shared: &Shared, i: usize, value: f32) {
    shared.edit(i, value, Gesture::Single);
}

fn step_choice(shared: &Shared, i: usize, d: i32, len: usize) {
    let cur = shared.get(i).round() as i32;
    let n = len as i32;
    set(shared, i, ((cur + d).rem_euclid(n)) as f32);
}

fn hash_f(h: &mut impl Hasher, x: f32) {
    x.to_bits().hash(h);
}

/// A drag in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A knob: param, start y, start normalized value.
    Knob(usize, f32, f32),
    /// A pedal being moved: slot, start x, now x.
    Pedal(usize, f32, f32),
    /// A mic on the cone: 0 A, 1 B.
    Mic(usize),
    /// A horizontal bar: param, its rect's x and width.
    Bar(usize, f32, f32),
}

static DRAG: Mutex<Option<Drag>> = Mutex::new(None);
static SCROLL: Mutex<f32> = Mutex::new(0.0);

fn drag() -> Option<Drag> {
    *DRAG.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_drag(d: Option<Drag>) {
    *DRAG.lock().unwrap_or_else(|e| e.into_inner()) = d;
}

/// Knob drags: down begins, moves follow, up ends. Returns handled.
fn knob_mouse(ev: MouseEvent, y: f32, shared: &Shared, hit: Option<usize>) -> bool {
    match ev {
        MouseEvent::Down {
            button: 1, double, ..
        } => {
            let Some(p) = hit else {
                return false;
            };
            if double {
                set(shared, p, PARAMS[p].default);
                return true;
            }
            shared.edit(p, shared.get(p), Gesture::Begin);
            set_drag(Some(Drag::Knob(p, y, norm(shared, p))));
            true
        }
        MouseEvent::Wheel { dy, shift } => {
            let Some(p) = hit else {
                return false;
            };
            let step = if shift { 0.005 } else { 0.03 };
            let n = (norm(shared, p) + dy.signum() * step).clamp(0.0, 1.0);
            set(shared, p, PARAMS[p].from_normalized(n));
            true
        }
        MouseEvent::Drag => {
            if let Some(Drag::Knob(p, y0, n0)) = drag() {
                let n = (n0 + (y0 - y) / 200.0).clamp(0.0, 1.0);
                shared.edit(p, PARAMS[p].from_normalized(n), Gesture::Drag);
                return true;
            }
            false
        }
        MouseEvent::Up => {
            if let Some(Drag::Knob(p, ..)) = drag() {
                shared.edit(p, shared.get(p), Gesture::End);
                set_drag(None);
                return true;
            }
            false
        }
        _ => false,
    }
}

// ---- Presets (SIMPLE) -------------------------------------------------------------

fn factory() -> &'static [Preset] {
    static P: OnceLock<Vec<Preset>> = OnceLock::new();
    P.get_or_init(|| {
        crate::FACTORY
            .iter()
            .map(|t| parse_preset(&PARAMS, t, true))
            .collect()
    })
}

struct UserCache {
    at: Option<std::time::Instant>,
    list: Vec<Preset>,
    /// When the packs folder last changed, as last seen.
    packs_at: Option<std::time::SystemTime>,
    /// The usable packs: (the link's folder name, the pack's name).
    packs: Vec<(String, String)>,
}

static USER: Mutex<UserCache> = Mutex::new(UserCache {
    at: None,
    list: Vec::new(),
    packs_at: None,
    packs: Vec::new(),
});

/// How many pack captures each user preset names that are missing
/// (worked out when the user list is read, every few seconds).
static MISSING: Mutex<Option<std::collections::HashMap<String, usize>>> = Mutex::new(None);

fn user_missing() -> std::collections::HashMap<String, usize> {
    MISSING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

/// The user's presets (the pack links included) and the usable packs.
fn user_presets() -> (Vec<Preset>, Vec<(String, String)>) {
    let mut u = USER.lock().unwrap_or_else(|e| e.into_inner());
    let stale = u.at.is_none_or(|t| t.elapsed().as_secs() >= 3);
    if stale {
        // A pack installed (or removed) while the host runs: its presets
        // are linked in now, not at the next start. Only when the packs
        // folder changed (a folder added or taken away changes its time).
        let packs_at = crate::packs::packs_root()
            .and_then(|r| std::fs::metadata(r).ok())
            .and_then(|m| m.modified().ok());
        if packs_at != u.packs_at {
            if u.packs_at.is_some() || packs_at.is_some() {
                crate::packs::link_presets();
            }
            u.packs_at = packs_at;
        }
        u.list = niruaudio::preset::user_dir("nirurig")
            .map(|d| niruaudio::preset::list_user(&PARAMS, &d))
            .unwrap_or_default();
        let missing: std::collections::HashMap<String, usize> = u
            .list
            .iter()
            .map(|p| (p.name.clone(), crate::packs::preset_missing(p)))
            .filter(|(_, n)| *n > 0)
            .collect();
        *MISSING.lock().unwrap_or_else(|e| e.into_inner()) = Some(missing);
        u.packs = crate::packs::list()
            .into_iter()
            .filter(|p| p.problem.is_none())
            .map(|p| (crate::packs::link_name(&p.name), p.name))
            .collect();
        u.at = Some(std::time::Instant::now());
    }
    (u.list.clone(), u.packs.clone())
}

// ---- The preset browser ---------------------------------------------------------------
//
// A source column (Favorites, Recent, Factory, one entry per pack, User),
// the presets of the chosen source by category (each folds), a search
// over every preset (name, category and the description line), and the
// description of the preset under the keyboard. Click a preset to load it;
// the arrows move, Enter loads, typing searches once the panel was clicked.

/// Where presets come from (the source column).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Src {
    Favorites,
    Recent,
    Factory,
    Pack(String),
    User,
    /// 1.4: the banks in footswitch order, and a set list's songs (its
    /// file name); a click plays through the live layer's switch.
    Banks,
    Setlist(String),
}

impl Src {
    fn title(&self) -> String {
        match self {
            Src::Favorites => "FAVORITES".into(),
            Src::Recent => "RECENT".into(),
            Src::Factory => "FACTORY".into(),
            Src::Pack(n) => n.to_uppercase(),
            Src::User => "USER".into(),
            Src::Banks => "BANKS".into(),
            Src::Setlist(f) => {
                let name = live_lists()
                    .sets
                    .iter()
                    .find(|(file, _, _)| file == f)
                    .map(|(_, n, _)| n.clone())
                    .unwrap_or_else(|| f.clone());
                format!("SET: {}", name.to_uppercase())
            }
        }
    }
}

/// The banks and set lists as the browser shows them (from the live
/// layer of the instance last drawn; empty without one).
#[derive(Clone, Default)]
struct LiveLists {
    /// (name, presets) of each bank.
    banks: Vec<Page>,
    /// (file, name, songs) of each set list.
    sets: Vec<(String, String, Vec<Page>)>,
}

/// A bank or a song: its name and presets.
type Page = (String, Vec<String>);

static LIVE_LISTS: Mutex<Option<LiveLists>> = Mutex::new(None);

fn live_lists() -> LiveLists {
    LIVE_LISTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

fn refresh_live_lists(shared: &Shared) {
    let v = crate::live::ctl(shared).map(|c| {
        let n = c.nav();
        LiveLists {
            banks: n
                .bank_list()
                .into_iter()
                .map(|b| (b.name, b.presets))
                .collect(),
            sets: n
                .setlists
                .iter()
                .map(|s| {
                    (
                        s.file.clone(),
                        s.name.clone(),
                        s.songs
                            .iter()
                            .map(|g| (g.name.clone(), g.scenes.clone()))
                            .collect(),
                    )
                })
                .collect(),
        }
    });
    *LIVE_LISTS.lock().unwrap_or_else(|e| e.into_inner()) = v;
}

/// The pages (banks or songs) of a live source: (name, presets).
fn live_pages(src: &Src) -> Option<Vec<(String, Vec<String>)>> {
    let l = live_lists();
    match src {
        Src::Banks => Some(l.banks),
        Src::Setlist(f) => l
            .sets
            .into_iter()
            .find(|(file, _, _)| file == f)
            .map(|(_, _, songs)| songs),
        _ => None,
    }
}

/// The browser's state (the editor thread only).
struct Browse {
    /// None: the source of the loaded preset, chosen at the first look.
    src: Option<Src>,
    query: String,
    /// Keys go to the browser (after a click in it, until Escape).
    focus: bool,
    /// The preset the keyboard is on (its description is shown).
    sel: Option<String>,
    /// Folded categories: (source, category).
    folded: Vec<(Src, String)>,
    /// The row under the mouse.
    hover: Option<usize>,
}

static BROWSE: Mutex<Browse> = Mutex::new(Browse {
    src: None,
    query: String::new(),
    focus: false,
    sel: None,
    folded: Vec::new(),
    hover: None,
});

fn browse() -> std::sync::MutexGuard<'static, Browse> {
    BROWSE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Favorites and recent presets: the files the editor's star and preset
/// menu use (in memory only in tests, so nothing of the user's changes).
struct Lists {
    at: Option<std::time::Instant>,
    fav: niruaudio::browser::NameList,
    recent: niruaudio::browser::NameList,
}

static LISTS: Mutex<Lists> = Mutex::new(Lists {
    at: None,
    fav: niruaudio::browser::NameList {
        path: None,
        names: Vec::new(),
    },
    recent: niruaudio::browser::NameList {
        path: None,
        names: Vec::new(),
    },
});

fn lists() -> std::sync::MutexGuard<'static, Lists> {
    let mut l = LISTS.lock().unwrap_or_else(|e| e.into_inner());
    if l.at.is_none() && !cfg!(test) {
        let slug = crate::INFO.slug;
        l.fav.path = Some(niruaudio::browser::favorites_path(slug));
        l.recent.path = Some(niruaudio::browser::recent_path(slug));
    }
    // Another window (or the header's star) may have changed them.
    if l.at.is_none_or(|t| t.elapsed().as_millis() >= 700) {
        l.fav.reload();
        l.recent.reload();
        l.at = Some(std::time::Instant::now());
    }
    l
}

fn toggle_favorite(name: &str) {
    let mut l = lists();
    if l.fav.path.is_some() {
        let _ = l.fav.toggle(name);
    } else if let Some(i) = l.fav.names.iter().position(|n| n == name) {
        l.fav.names.remove(i);
    } else {
        l.fav.names.push(name.to_string());
    }
}

fn push_recent(name: &str) {
    let mut l = lists();
    if l.recent.path.is_some() {
        let _ = l.recent.push_front(name, niruaudio::browser::RECENT);
    } else {
        l.recent.names.retain(|n| n != name);
        l.recent.names.insert(0, name.to_string());
        l.recent.names.truncate(niruaudio::browser::RECENT);
    }
}

/// A preset and where it comes from.
struct Item {
    p: Preset,
    src: Src,
    /// Pack captures it names that are not on this machine.
    missing: usize,
}

/// Every preset: the factory ones, then the user folder (a pack's presets
/// are linked in under the pack's name).
fn library() -> Vec<Item> {
    let mut out: Vec<Item> = factory()
        .iter()
        .map(|p| Item {
            p: p.clone(),
            src: Src::Factory,
            missing: 0,
        })
        .collect();
    let (list, packs) = user_presets();
    let missing = user_missing();
    let dir = niruaudio::preset::user_dir("nirurig");
    for p in list {
        let top = p
            .path
            .as_deref()
            .zip(dir.as_deref())
            .and_then(|(f, d)| f.strip_prefix(d).ok())
            .and_then(|r| r.components().next())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_default();
        let src = match packs.iter().find(|(link, _)| *link == top) {
            Some((_, name)) => Src::Pack(name.clone()),
            None => Src::User,
        };
        let missing = missing.get(&p.name).copied().unwrap_or(0);
        out.push(Item { p, src, missing });
    }
    out
}

/// The sources in the column, with their counts.
fn sources(lib: &[Item], l: &Lists) -> Vec<(Src, usize)> {
    let count = |s: &Src| lib.iter().filter(|i| &i.src == s).count();
    let in_lib = |names: &[String]| {
        names
            .iter()
            .filter(|n| lib.iter().any(|i| &i.p.name == *n))
            .count()
    };
    let mut v = vec![
        (Src::Favorites, in_lib(&l.fav.names)),
        (Src::Recent, in_lib(&l.recent.names)),
    ];
    // 1.4: the banks and the set lists, what plays live.
    let ll = live_lists();
    if !ll.banks.is_empty() {
        let n = ll
            .banks
            .iter()
            .map(|(_, p)| p.iter().filter(|s| !s.is_empty()).count())
            .sum();
        v.push((Src::Banks, n));
    }
    for (file, _, songs) in ll.sets {
        v.push((Src::Setlist(file), songs.len()));
    }
    v.push((Src::Factory, count(&Src::Factory)));
    let mut packs: Vec<String> = Vec::new();
    for i in lib {
        if let Src::Pack(n) = &i.src {
            if !packs.contains(n) {
                packs.push(n.clone());
            }
        }
    }
    packs.sort_by_key(|n| n.to_lowercase());
    for n in packs {
        let s = Src::Pack(n);
        let c = count(&s);
        v.push((s, c));
    }
    let users = count(&Src::User);
    if users > 0 {
        v.push((Src::User, users));
    }
    v
}

/// A row of the list: a category heading or a preset (index in the library).
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Head {
        cat: String,
        count: usize,
        folded: bool,
    },
    Item(usize),
}

fn matches(p: &Preset, words: &[String]) -> bool {
    let hay = format!("{} {} {}", p.name, p.category, p.comment).to_lowercase();
    words.iter().all(|w| hay.contains(w.as_str()))
}

/// The rows the browser shows for `b`.
fn view(lib: &[Item], b: &Browse, l: &Lists, src: &Src) -> Vec<Row> {
    let words: Vec<String> = b
        .query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let picked: Vec<usize> = if !words.is_empty() {
        (0..lib.len())
            .filter(|&i| matches(&lib[i].p, &words))
            .collect()
    } else {
        match src {
            Src::Favorites => (0..lib.len())
                .filter(|&i| l.fav.contains(&lib[i].p.name))
                .collect(),
            Src::Recent => {
                // In the order they were loaded, no headings.
                let mut v = Vec::new();
                for n in &l.recent.names {
                    if let Some(i) = lib.iter().position(|it| &it.p.name == n) {
                        if !v.contains(&i) {
                            v.push(i);
                        }
                    }
                }
                return v.into_iter().map(Row::Item).collect();
            }
            s @ (Src::Banks | Src::Setlist(_)) => {
                // In playing order: a heading per bank (or song), then its
                // presets.
                let mut out = Vec::new();
                for (k, (name, presets)) in
                    live_pages(s).unwrap_or_default().into_iter().enumerate()
                {
                    let items: Vec<usize> = presets
                        .iter()
                        .filter_map(|n| lib.iter().position(|it| &it.p.name == n))
                        .collect();
                    let cat = format!("{} {}", k + 1, name.to_uppercase());
                    let folded = b.folded.contains(&(s.clone(), cat.clone()));
                    out.push(Row::Head {
                        cat,
                        count: items.len(),
                        folded,
                    });
                    if !folded {
                        out.extend(items.into_iter().map(Row::Item));
                    }
                }
                return out;
            }
            s => (0..lib.len()).filter(|&i| &lib[i].src == s).collect(),
        }
    };
    let mut cats: Vec<String> = Vec::new();
    for &i in &picked {
        if !cats.contains(&lib[i].p.category) {
            cats.push(lib[i].p.category.clone());
        }
    }
    let mut out = Vec::new();
    for c in cats {
        let items: Vec<usize> = picked
            .iter()
            .copied()
            .filter(|&i| lib[i].p.category == c)
            .collect();
        let folded = words.is_empty() && b.folded.contains(&(src.clone(), c.clone()));
        out.push(Row::Head {
            cat: c,
            count: items.len(),
            folded,
        });
        if !folded {
            out.extend(items.into_iter().map(Row::Item));
        }
    }
    out
}

/// The source to show: the chosen one, or the loaded preset's.
fn current_src(b: &mut Browse, lib: &[Item], shared: &Shared) -> Src {
    if let Some(s) = &b.src {
        return s.clone();
    }
    let name = shared.preset_name();
    let s = lib
        .iter()
        .find(|i| i.p.name == name)
        .map(|i| i.src.clone())
        .unwrap_or(Src::Factory);
    b.src = Some(s.clone());
    s
}

const ROW_H: f32 = 22.0;
const SRC_H: f32 = 26.0;
const SRC_W: f32 = 170.0;
const FOOT_H: f32 = 62.0;

/// The parts of the panel.
struct Geo {
    search: R,
    sources: R,
    list: R,
    foot: R,
}

fn geo(rect: R) -> Geo {
    let top = rect.y + 40.0;
    let foot = R::new(
        rect.x + 12.0,
        rect.bottom() - FOOT_H - 6.0,
        rect.w - 24.0,
        FOOT_H,
    );
    let sw = (rect.w * 0.45).min(250.0);
    Geo {
        search: R::new(rect.right() - 12.0 - sw, rect.y + 7.0, sw, 24.0),
        sources: R::new(rect.x + 8.0, top, SRC_W, foot.y - top - 6.0),
        list: R::new(
            rect.x + 18.0 + SRC_W,
            top,
            rect.w - SRC_W - 40.0,
            foot.y - top - 6.0,
        ),
        foot,
    }
}

fn src_rect(g: &Geo, i: usize) -> R {
    // A gap after Recent: the lists of their own above, the banks below.
    let gap = if i >= 2 { 9.0 } else { 0.0 };
    R::new(
        g.sources.x,
        g.sources.y + i as f32 * SRC_H + gap,
        g.sources.w,
        SRC_H - 2.0,
    )
}

/// Sources past the column's height scroll (the wheel over it): the
/// first `SRC_SCROLL` after Recent are hidden.
static SRC_SCROLL: Mutex<usize> = Mutex::new(0);

/// Source `i` on screen (None: scrolled away or below the column).
fn src_at(g: &Geo, i: usize, n: usize) -> Option<R> {
    let fit = ((g.sources.h - 9.0) / SRC_H).floor().max(3.0) as usize;
    let max = n.saturating_sub(fit);
    let sc = (*SRC_SCROLL.lock().unwrap_or_else(|e| e.into_inner())).min(max);
    let pos = if i < 2 {
        i
    } else if i < 2 + sc {
        return None;
    } else {
        i - sc
    };
    let r = src_rect(g, pos);
    (r.bottom() <= g.sources.bottom() + 1.0).then_some(r)
}

/// How many rows fit in the list.
fn visible(g: &Geo) -> usize {
    (g.list.h / ROW_H).floor().max(1.0) as usize
}

/// The rows on screen: (row index, rect).
fn row_rects(g: &Geo, n: usize, scroll: usize) -> Vec<(usize, R)> {
    (scroll..n.min(scroll + visible(g)))
        .map(|i| {
            let y = g.list.y + (i - scroll) as f32 * ROW_H;
            (i, R::new(g.list.x, y, g.list.w, ROW_H))
        })
        .collect()
}

fn max_scroll(g: &Geo, n: usize) -> usize {
    n.saturating_sub(visible(g))
}

fn get_scroll() -> usize {
    SCROLL.lock().unwrap_or_else(|e| e.into_inner()).max(0.0) as usize
}

fn set_scroll(v: usize) {
    *SCROLL.lock().unwrap_or_else(|e| e.into_inner()) = v as f32;
}

/// A five-pointed star.
fn star(c: &mut Canvas, cx: f32, cy: f32, r: f32, col: Rgb, a: f32, filled: bool) {
    let pts: Vec<(f32, f32)> = (0..10)
        .map(|k| {
            let ang = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            let rr = if k % 2 == 0 { r } else { r * 0.45 };
            (cx + rr * ang.cos(), cy + rr * ang.sin())
        })
        .collect();
    if filled {
        // As triangles from the centre (the polygon is not convex).
        for k in 0..10 {
            let a0 = pts[k];
            let a1 = pts[(k + 1) % 10];
            c.polygon(&[(cx, cy), a0, a1], col, a);
        }
    } else {
        let mut ring = pts.clone();
        ring.push(pts[0]);
        c.polyline(&ring, col, a, 1.0);
    }
}

/// A triangle pointing down (open) or right (folded).
fn fold_mark(c: &mut Canvas, x: f32, y: f32, folded: bool, col: Rgb) {
    let s = 3.5;
    if folded {
        c.polygon(
            &[(x - s * 0.6, y - s), (x + s * 0.9, y), (x - s * 0.6, y + s)],
            col,
            0.9,
        );
    } else {
        c.polygon(
            &[(x - s, y - s * 0.6), (x + s, y - s * 0.6), (x, y + s * 0.9)],
            col,
            0.9,
        );
    }
}

/// `text` cut to `w` with an ellipsis.
fn fit(c: &mut Canvas, face: Face, size: f32, text: &str, w: f32) -> String {
    fit_spaced(c, face, size, text, w, 0.0)
}

/// `fit` for text drawn with letter spacing.
fn fit_spaced(c: &mut Canvas, face: Face, size: f32, text: &str, w: f32, sp: f32) -> String {
    if c.text_width(face, size, text, sp) <= w {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while !s.is_empty() && c.text_width(face, size, &format!("{s}..."), sp) > w {
        s.pop();
    }
    format!("{}...", s.trim_end())
}

/// Words of `text` in lines of at most `w`, at most `max` lines.
fn wrap(c: &mut Canvas, size: f32, text: &str, w: f32, max: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let next = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if c.text_width(Face::Sans, size, &next, 0.0) > w && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.len() > max {
        let rest = lines[max - 1..].join(" ");
        lines.truncate(max - 1);
        lines.push(fit(c, Face::Sans, size, &rest, w));
    }
    lines
}

fn draw_presets(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 8.0, pal.inset, 1.0);
    label(
        c,
        rect.x + 14.0,
        rect.y + 12.0,
        Align::Left,
        pal,
        "PRESETS",
        9.0,
    );
    let g = geo(rect);
    refresh_live_lists(shared);
    let lib = library();
    let l = lists();
    let mut b = browse();
    let src = current_src(&mut b, &lib, shared);
    let searching = !b.query.trim().is_empty();
    let rows = view(&lib, &b, &l, &src);
    let cur = shared.preset_name();
    // ---- Search field -------------------------------------------------------
    let sr = g.search;
    c.rrect(sr, 5.0, Rgb::BLACK, 0.28);
    c.rrect_stroke(
        sr,
        5.0,
        if b.focus { pal.accent } else { pal.edge },
        if b.focus { 0.8 } else { 1.0 },
        1.0,
    );
    let (mx, my) = (sr.x + 13.0, sr.cy() - 1.0);
    c.ring(mx, my, 4.0, pal.label, 0.9, 1.3);
    c.line(mx + 3.0, my + 3.0, mx + 6.5, my + 6.5, pal.label, 0.9, 1.5);
    let tx = sr.x + 24.0;
    if b.query.is_empty() {
        c.text(
            Face::Sans,
            11.0,
            tx,
            sr.y + 6.0,
            Align::Left,
            pal.label,
            0.6,
            if b.focus {
                "Type to search"
            } else {
                "Search name, type, description"
            },
        );
    } else {
        let q = fit(c, Face::Sans, 11.5, &b.query, sr.w - 50.0);
        let w = c.text(
            Face::Sans,
            11.5,
            tx,
            sr.y + 5.5,
            Align::Left,
            pal.text,
            1.0,
            &q,
        );
        if b.focus {
            c.line(
                tx + w + 2.0,
                sr.y + 6.0,
                tx + w + 2.0,
                sr.bottom() - 6.0,
                pal.accent,
                0.9,
                1.2,
            );
        }
        // A clear button.
        let (cx, cy) = (sr.right() - 12.0, sr.cy());
        c.line(cx - 3.5, cy - 3.5, cx + 3.5, cy + 3.5, pal.label, 0.9, 1.3);
        c.line(cx - 3.5, cy + 3.5, cx + 3.5, cy - 3.5, pal.label, 0.9, 1.3);
    }
    if b.focus && b.query.is_empty() {
        c.line(
            tx - 2.0,
            sr.y + 6.0,
            tx - 2.0,
            sr.bottom() - 6.0,
            pal.accent,
            0.9,
            1.2,
        );
    }
    // ---- Sources --------------------------------------------------------------
    let srcs = sources(&lib, &l);
    let n_src = srcs.len();
    for (i, (s, n)) in srcs.iter().enumerate() {
        let Some(r) = src_at(&g, i, n_src) else {
            continue;
        };
        let on = !searching && *s == src;
        if on {
            c.rrect(r, 4.0, pal.accent, 0.22);
            c.rrect(R::new(r.x, r.y + 4.0, 3.0, r.h - 8.0), 1.5, pal.accent, 1.0);
        }
        let col = if on { pal.text } else { pal.label };
        let mut x = r.x + 12.0;
        if *s == Src::Favorites {
            star(
                c,
                x + 4.0,
                r.cy(),
                5.0,
                pal.accent,
                if on { 1.0 } else { 0.8 },
                true,
            );
            x += 14.0;
        }
        let count = n.to_string();
        let cw = c.text_width(Face::Sans, 10.0, &count, 0.0);
        let t = fit_spaced(
            c,
            Face::Sans,
            10.5,
            &s.title(),
            r.right() - x - cw - 16.0,
            0.6,
        );
        c.text_spaced(
            Face::Sans,
            10.5,
            x,
            r.y + 6.0,
            Align::Left,
            col,
            1.0,
            &t,
            0.6,
        );
        c.text(
            Face::Sans,
            10.0,
            r.right() - 8.0,
            r.y + 7.0,
            Align::Right,
            pal.label,
            0.7,
            &count,
        );
        if i == 1 {
            let y = r.bottom() + 5.5;
            c.line(r.x + 8.0, y, r.right() - 8.0, y, pal.edge, 1.0, 1.0);
        }
    }
    let dx = g.list.x - 10.0;
    c.line(dx, g.sources.y, dx, g.sources.bottom(), pal.edge, 1.0, 1.0);
    // ---- The list -------------------------------------------------------------
    let n = rows.len();
    let ms = max_scroll(&g, n);
    let scroll = get_scroll().min(ms);
    if rows.is_empty() {
        let msg = if searching {
            format!("Nothing matches \"{}\"", b.query.trim())
        } else {
            match src {
                Src::Favorites => {
                    "No favorites yet: star a preset in the header, or right click it here".into()
                }
                Src::Recent => "Presets you load show up here".into(),
                _ => "No presets here".into(),
            }
        };
        for (k, line) in wrap(c, 11.0, &msg, g.list.w - 20.0, 3).iter().enumerate() {
            c.text(
                Face::Sans,
                11.0,
                g.list.x + 10.0,
                g.list.y + 12.0 + k as f32 * 16.0,
                Align::Left,
                pal.label,
                0.8,
                line,
            );
        }
    }
    let old_clip = c.clip;
    c.clip = Some(g.list);
    for (i, r) in row_rects(&g, n, scroll) {
        match &rows[i] {
            Row::Head { cat, count, folded } => {
                if b.hover == Some(i) {
                    c.rrect(r.shrink(1.0), 4.0, pal.accent, 0.08);
                }
                fold_mark(c, r.x + 8.0, r.cy(), *folded, pal.accent);
                c.text_spaced(
                    Face::Sans,
                    10.0,
                    r.x + 18.0,
                    r.y + 6.0,
                    Align::Left,
                    pal.accent,
                    1.0,
                    &cat.to_uppercase(),
                    0.6,
                );
                c.text(
                    Face::Sans,
                    10.0,
                    r.right() - 12.0,
                    r.y + 6.5,
                    Align::Right,
                    pal.label,
                    0.6,
                    &count.to_string(),
                );
            }
            Row::Item(k) => {
                let p = &lib[*k].p;
                let on = p.name == cur;
                let sel = b.focus && b.sel.as_deref() == Some(p.name.as_str());
                let body = R::new(r.x, r.y + 1.0, r.w - 4.0, r.h - 2.0);
                if on {
                    c.rrect(body, 4.0, pal.accent, 0.25);
                } else if b.hover == Some(i) {
                    c.rrect(body, 4.0, pal.accent, 0.08);
                }
                if sel {
                    c.rrect_stroke(body, 4.0, pal.accent, 0.9, 1.0);
                }
                let fav = l.fav.contains(&p.name);
                let mut room = r.w - 52.0;
                if searching {
                    // Where a hit comes from, on the right.
                    let from = lib[*k].src.title();
                    let fw = c.text_width(Face::Sans, 8.5, &from, 0.5);
                    c.text_spaced(
                        Face::Sans,
                        8.5,
                        r.right() - 32.0,
                        r.y + 7.0,
                        Align::Right,
                        pal.label,
                        0.55,
                        &from,
                        0.5,
                    );
                    room -= fw + 12.0;
                }
                let t = fit(c, Face::Sans, 12.0, &p.name, room);
                c.text(
                    Face::Sans,
                    12.0,
                    r.x + 18.0,
                    r.y + 4.0,
                    Align::Left,
                    if on { pal.text } else { pal.label },
                    1.0,
                    &t,
                );
                if lib[*k].missing > 0 {
                    // Captures not fetched: a warning mark before the star.
                    let (mx, my) = (r.right() - 32.0, r.cy());
                    c.circle(mx, my, 5.5, pal.warn, 0.9);
                    c.text(
                        Face::Sans,
                        9.0,
                        mx,
                        my - 5.5,
                        Align::Center,
                        Rgb::BLACK,
                        1.0,
                        "!",
                    );
                }
                let (sx, sy) = (r.right() - 16.0, r.cy());
                if fav {
                    star(c, sx, sy, 5.0, pal.accent, 0.95, true);
                } else if b.hover == Some(i) || sel {
                    star(c, sx, sy, 5.0, pal.label, 0.5, false);
                }
            }
        }
    }
    c.clip = old_clip;
    // The scroll bar.
    if ms > 0 {
        let tr = R::new(g.list.right() + 6.0, g.list.y + 2.0, 3.0, g.list.h - 4.0);
        c.rrect(tr, 1.5, Rgb::BLACK, 0.3);
        let vis = visible(&g) as f32;
        let h = (tr.h * vis / n as f32).max(18.0);
        let y = tr.y + (tr.h - h) * scroll as f32 / ms as f32;
        c.rrect(R::new(tr.x, y, tr.w, h), 1.5, pal.accent, 0.7);
    }
    // ---- The description ------------------------------------------------------------
    let f = g.foot;
    c.line(f.x, f.y - 3.0, f.right(), f.y - 3.0, pal.edge, 1.0, 1.0);
    let shown = b
        .sel
        .clone()
        .filter(|_| b.focus)
        .unwrap_or_else(|| cur.clone());
    if let Some(it) = lib.iter().find(|i| i.p.name == shown) {
        let head = it.p.name.to_uppercase();
        let w = c.text_spaced(
            Face::Sans,
            10.5,
            f.x + 6.0,
            f.y + 6.0,
            Align::Left,
            pal.text,
            1.0,
            &head,
            0.6,
        );
        let wher = format!("{}  /  {}", it.src.title(), it.p.category.to_uppercase());
        c.text_spaced(
            Face::Sans,
            9.0,
            f.x + 18.0 + w,
            f.y + 7.5,
            Align::Left,
            pal.label,
            0.7,
            &wher,
            0.5,
        );
        let mut text = if it.p.comment.is_empty() {
            "No description.".to_string()
        } else {
            it.p.comment.clone()
        };
        if it.missing > 0 {
            text = format!(
                "{} capture{} missing here (run tools/t3k fetch): it plays without. {text}",
                it.missing,
                if it.missing == 1 { "" } else { "s" }
            );
        }
        for (k, line) in wrap(c, 11.0, &text, f.w - 12.0, 2).iter().enumerate() {
            c.text(
                Face::Sans,
                11.0,
                f.x + 6.0,
                f.y + 24.0 + k as f32 * 15.0,
                Align::Left,
                pal.label,
                0.95,
                line,
            );
        }
    }
}

/// Load a preset from the browser.
fn load_preset(shared: &Shared, p: &Preset) {
    shared.apply(&p.values, &p.name, true);
    for &slot in PRESET_STRINGS {
        shared.set_string(slot, p.string(STRINGS[slot]).unwrap_or(""));
    }
    push_recent(&p.name);
}

/// A click on a preset of the BANKS or a set list source: played as a
/// footswitch would (the second rig, the crossfade). False: not live.
fn play_live(shared: &Shared, src: &Src, rows: &[Row], i: usize, name: &str) -> bool {
    let Some(ctl) = crate::live::ctl(shared) else {
        return false;
    };
    let file = match src {
        Src::Banks => String::new(),
        Src::Setlist(f) => f.clone(),
        _ => return false,
    };
    let Some(pages) = live_pages(src) else {
        return false;
    };
    let page = rows[..i]
        .iter()
        .filter(|r| matches!(r, Row::Head { .. }))
        .count()
        .saturating_sub(1);
    let Some(slot) = pages
        .get(page)
        .and_then(|(_, p)| p.iter().position(|n| n == name))
    else {
        return false;
    };
    if ctl.nav().state.setlist != file {
        ctl.edit_nav(|n| {
            n.state.setlist = file;
            n.pending = None;
        });
    }
    ctl.request(crate::midi::Cmd::Goto(page as u16, slot as u16));
    push_recent(name);
    true
}

/// The row at `y` in the list, if any.
fn row_at(g: &Geo, n: usize, x: f32, y: f32) -> Option<(usize, R)> {
    row_rects(g, n, get_scroll().min(max_scroll(g, n)))
        .into_iter()
        .find(|(_, r)| r.contains(x, y))
}

fn presets_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let g = geo(rect);
    refresh_live_lists(shared);
    let lib = library();
    let l = lists();
    let mut b = browse();
    let src = current_src(&mut b, &lib, shared);
    let rows = view(&lib, &b, &l, &src);
    drop(l);
    match ev {
        MouseEvent::Move => {
            let h = row_at(&g, rows.len(), x, y).map(|(i, _)| i);
            if h != b.hover {
                b.hover = h;
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            if g.sources.contains(x, y) {
                let n = sources(&lib, &lists()).len();
                let fit = ((g.sources.h - 9.0) / SRC_H).floor().max(3.0) as usize;
                let max = n.saturating_sub(fit) as i64;
                let mut sc = SRC_SCROLL.lock().unwrap_or_else(|e| e.into_inner());
                *sc = ((*sc).min(max as usize) as i64 - dy.signum() as i64).clamp(0, max) as usize;
                return true;
            }
            if !g.list.grow(4.0).contains(x, y) {
                return false;
            }
            let ms = max_scroll(&g, rows.len());
            let s = get_scroll().min(ms) as i64 - 3 * dy.signum() as i64;
            set_scroll(s.clamp(0, ms as i64) as usize);
            b.hover = None;
            true
        }
        MouseEvent::Down { button, .. } => {
            b.focus = true;
            if g.search.contains(x, y) {
                if !b.query.is_empty() && x > g.search.right() - 24.0 {
                    b.query.clear();
                    set_scroll(0);
                }
                return true;
            }
            let srcs = sources(&lib, &lists());
            for (i, (s, _)) in srcs.iter().enumerate() {
                if src_at(&g, i, srcs.len()).is_some_and(|r| r.contains(x, y)) {
                    b.src = Some(s.clone());
                    b.query.clear();
                    b.sel = None;
                    set_scroll(0);
                    return true;
                }
            }
            let Some((i, r)) = row_at(&g, rows.len(), x, y) else {
                return rect.contains(x, y);
            };
            match &rows[i] {
                Row::Head { cat, .. } => {
                    if button == 1 {
                        let key = (src.clone(), cat.clone());
                        if let Some(k) = b.folded.iter().position(|f| *f == key) {
                            b.folded.remove(k);
                        } else {
                            b.folded.push(key);
                        }
                    }
                }
                Row::Item(k) => {
                    let p = &lib[*k].p;
                    b.sel = Some(p.name.clone());
                    let on_star = x > r.right() - 28.0;
                    if button == 3 || (button == 1 && on_star) {
                        toggle_favorite(&p.name);
                    } else if button == 1 {
                        let live = b.query.trim().is_empty();
                        drop(b);
                        if !(live && play_live(shared, &src, &rows, i, &p.name)) {
                            load_preset(shared, p);
                        }
                    }
                }
            }
            true
        }
        _ => false,
    }
}

/// Keys for the browser (after a click in it, on the SIMPLE page):
/// typing searches, up and down move, Enter loads, Escape clears the
/// search and then lets go of the keyboard.
pub fn key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
    use niruaudio::gui::keys::Key;
    // 1.4: F11 (the stage view), Escape (a learn, the stage view).
    if crate::ui_live::key(ev, shared) {
        return true;
    }
    if picker().is_some() && matches!(ev.key, Some(Key::Escape)) {
        set_picker(None);
        return true;
    }
    if shared.scope[SC_PAGE].get() as u8 != PAGE_SIMPLE {
        return false;
    }
    let mut b = browse();
    if !b.focus || ev.ctrl || ev.alt || ev.paste.is_some() {
        if let (true, Some(t)) = (b.focus, &ev.paste) {
            b.query.push_str(t.lines().next().unwrap_or(""));
            set_scroll(0);
            return true;
        }
        return false;
    }
    let lib = library();
    let l = lists();
    let src = current_src(&mut b, &lib, shared);
    let rows = view(&lib, &b, &l, &src);
    drop(l);
    let items: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| matches!(r, Row::Item(_)).then_some(i))
        .collect();
    let name_of = |row: usize| match rows[row] {
        Row::Item(k) => lib[k].p.name.clone(),
        _ => String::new(),
    };
    let at = b
        .sel
        .as_ref()
        .and_then(|s| items.iter().position(|&i| name_of(i) == *s));
    let go = |b: &mut Browse, pos: usize| {
        if let Some(&row) = items.get(pos) {
            b.sel = Some(name_of(row));
            // Keep it in view (the panel's own size is known only when
            // drawn: the standard one is used, the draw clamps).
            let g = geo(R_PRESETS);
            let vis = visible(&g);
            let s = get_scroll();
            if row < s + 1 {
                set_scroll(row.saturating_sub(1));
            } else if row >= s + vis {
                set_scroll(row + 1 - vis);
            }
        }
    };
    match ev.key {
        Some(Key::Escape) => {
            if b.query.is_empty() {
                b.focus = false;
            } else {
                b.query.clear();
                set_scroll(0);
            }
            true
        }
        Some(Key::Down) => {
            let p = at
                .map(|a| (a + 1).min(items.len().saturating_sub(1)))
                .unwrap_or(0);
            go(&mut b, p);
            true
        }
        Some(Key::Up) => {
            let p = at.map(|a| a.saturating_sub(1)).unwrap_or(0);
            go(&mut b, p);
            true
        }
        Some(Key::PageDown) => {
            let p = at
                .map(|a| (a + 10).min(items.len().saturating_sub(1)))
                .unwrap_or(0);
            go(&mut b, p);
            true
        }
        Some(Key::PageUp) => {
            let p = at.map(|a| a.saturating_sub(10)).unwrap_or(0);
            go(&mut b, p);
            true
        }
        Some(Key::Home) => {
            go(&mut b, 0);
            true
        }
        Some(Key::End) => {
            go(&mut b, items.len().saturating_sub(1));
            true
        }
        Some(Key::Enter) => {
            let pick = at.or(if items.is_empty() { None } else { Some(0) });
            if let Some(pos) = pick {
                if let Row::Item(k) = rows[items[pos]] {
                    b.sel = Some(lib[k].p.name.clone());
                    drop(b);
                    load_preset(shared, &lib[k].p);
                }
            }
            true
        }
        Some(Key::Backspace) => {
            b.query.pop();
            set_scroll(0);
            b.sel = None;
            true
        }
        Some(_) => false,
        None => match &ev.text {
            Some(t) if !t.chars().any(char::is_control) => {
                b.query.push_str(t);
                set_scroll(0);
                b.sel = None;
                true
            }
            _ => false,
        },
    }
}

/// Pictures only (the `snap` example): open the browser on a source
/// ("factory", "favorites", "recent", "user" or a pack's name) with a
/// search typed and the keyboard on `sel`.
#[doc(hidden)]
pub fn preview_browser(src: &str, query: &str, sel: Option<&str>) {
    let mut b = browse();
    b.src = Some(match src.to_lowercase().as_str() {
        "favorites" => Src::Favorites,
        "recent" => Src::Recent,
        "factory" => Src::Factory,
        "user" => Src::User,
        "banks" => Src::Banks,
        s if s.starts_with("set:") => Src::Setlist(s[4..].to_string()),
        _ => Src::Pack(src.to_string()),
    });
    b.query = query.to_string();
    b.focus = sel.is_some() || !query.is_empty();
    b.sel = sel.map(str::to_string);
}

/// What the browser's look depends on besides the parameters.
fn browser_look(h: &mut impl Hasher) {
    let b = browse();
    format!(
        "{:?}{}{}{:?}{:?}{:?}",
        b.src, b.query, b.focus, b.sel, b.folded, b.hover
    )
    .hash(h);
    drop(b);
    let l = lists();
    l.fav.names.hash(h);
    l.recent.names.hash(h);
    SRC_SCROLL.lock().unwrap_or_else(|e| e.into_inner()).hash(h);
    let ll = live_lists();
    ll.banks.hash(h);
    ll.sets.hash(h);
}

// ---- The chain at a glance ------------------------------------------------------

fn chain_blocks(rect: R) -> Vec<(R, &'static str, u8)> {
    let names: [(&str, u8); 7] = [
        ("PEDALS", PAGE_RIG),
        ("AMP", PAGE_RIG),
        ("LOOP", PAGE_RIG),
        ("CAB", PAGE_RIG),
        ("MOD", PAGE_POST),
        ("DELAY", PAGE_POST),
        ("REVERB", PAGE_POST),
    ];
    let w = (rect.w - 24.0 - 6.0 * 8.0) / 7.0;
    names
        .iter()
        .enumerate()
        .map(|(i, &(n, p))| {
            (
                R::new(rect.x + 12.0 + i as f32 * (w + 8.0), rect.y + 62.0, w, 52.0),
                n,
                p,
            )
        })
        .collect()
}

fn amp_name(shared: &Shared, a: usize) -> String {
    if a < BUILTIN_AMPS {
        builtin_amps()[a].name.clone()
    } else if a == AMP_NAM {
        let p = engine::amp_capture_ref(&|i| shared.string(i));
        let f = std::path::Path::new(&p)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if f.is_empty() {
            "NAM (none)".into()
        } else {
            f
        }
    } else {
        pack_amp(shared)
            .map(|v| v.name.clone())
            .unwrap_or_else(|| "PACK (none)".into())
    }
}

fn cab_name(shared: &Shared, c: usize) -> String {
    if c < BUILTIN_CABS {
        builtin_cabs()[c].name.clone()
    } else if c == CAB_USER {
        let p = engine::cab_ir_ref(&|i| shared.string(i));
        std::path::Path::new(&p)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "USER IR (none)".into())
    } else if c == CAB_OFF {
        "NO CAB".into()
    } else {
        let r = shared.string(STR_PACK_CAB);
        crate::packs::find_cab(&r)
            .map(|(c, _)| c.name)
            .unwrap_or_else(|_| "PACK (none)".into())
    }
}

fn draw_chain(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 8.0, pal.inset, 1.0);
    label(
        c,
        rect.x + 14.0,
        rect.y + 10.0,
        Align::Left,
        pal,
        "THE RIG",
        9.0,
    );
    let amp = v(shared, AMP) as usize;
    let cab = v(shared, CAB) as usize;
    let mut desc = format!(
        "{}  ch {}  into  {}",
        amp_name(shared, amp),
        CHANNELS[(v(shared, CHANNEL) as usize).min(3)],
        cab_name(shared, cab)
    );
    if v(shared, DUAL) > 0.5 {
        desc.push_str(&format!(
            "   |   {} into {}",
            amp_name(shared, v(shared, AMP_B) as usize),
            cab_name(shared, v(shared, CAB_B) as usize)
        ));
    }
    c.text(
        Face::Sans,
        12.0,
        rect.x + 14.0,
        rect.y + 32.0,
        Align::Left,
        pal.text,
        1.0,
        &desc,
    );
    let pedals_on = (0..PRE_SLOTS).any(|s| slot_kind_on(shared, s));
    let loop_on = (PRE_SLOTS..SLOTS).any(|s| slot_kind_on(shared, s));
    for (r, n, _) in chain_blocks(rect) {
        let on = match n {
            "PEDALS" => pedals_on,
            "LOOP" => loop_on,
            "CAB" => cab != CAB_OFF,
            "MOD" => v(shared, MOD_ON) > 0.5,
            "DELAY" => v(shared, DLY_ON) > 0.5,
            "REVERB" => v(shared, REV_ON) > 0.5,
            _ => true,
        };
        c.rrect(
            r,
            6.0,
            if on { pal.accent } else { pal.panel },
            if on { 0.85 } else { 1.0 },
        );
        c.rrect_stroke(r, 6.0, pal.edge, 1.0, 1.0);
        c.text(
            Face::Sans,
            10.5,
            r.cx(),
            r.cy() - 6.0,
            Align::Center,
            if on { Rgb::WHITE } else { pal.label },
            1.0,
            n,
        );
    }
}

fn slot_kind_on(shared: &Shared, s: usize) -> bool {
    let b = slot_base(s);
    let list = slot_kinds(s);
    let k = list[(shared.get(b + S_TYPE).max(0.0) as usize).min(list.len() - 1)];
    k != Kind::Empty && shared.get(b + S_ON) > 0.5
}

fn chain_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    if let MouseEvent::Down { button: 1, .. } = ev {
        for (r, _, p) in chain_blocks(rect) {
            if r.contains(x, y) {
                shared.scope[SC_PAGE].set(p as f32);
                return true;
            }
        }
    }
    false
}

// ---- Tuner ------------------------------------------------------------------------------

fn draw_tuner(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 8.0, pal.lcd_bg, 1.0);
    label(
        c,
        rect.x + 14.0,
        rect.y + 10.0,
        Align::Left,
        pal,
        "TUNER",
        9.0,
    );
    let r = crate::tuner::reading(shared);
    let mid = rect.x + rect.w * 0.5 + 40.0;
    let y = rect.y + rect.h * 0.62;
    let span = rect.w * 0.30;
    c.line(mid - span, y, mid + span, y, pal.lcd_dim, 1.0, 1.0);
    for k in -5..=5 {
        let x = mid + span * k as f32 / 5.0;
        let h = if k == 0 { 14.0 } else { 6.0 };
        c.line(x, y - h, x, y + h, pal.lcd_dim, 1.0, 1.0);
    }
    match r {
        Some(r) => {
            let ok = r.cents.abs() < 3.0;
            let col = if ok { pal.lcd_on } else { pal.warn };
            c.text(
                Face::Sans,
                34.0,
                rect.x + 70.0,
                rect.y + 26.0,
                Align::Center,
                col,
                1.0,
                &format!("{}{}", r.name(), r.octave()),
            );
            let x = mid + span * (r.cents / 50.0).clamp(-1.0, 1.0);
            c.rrect(R::new(x - 3.0, y - 18.0, 6.0, 36.0), 3.0, col, 1.0);
            c.text(
                Face::Mono,
                11.0,
                rect.right() - 14.0,
                rect.y + 10.0,
                Align::Right,
                pal.lcd_on,
                1.0,
                &format!("{:.1} Hz  {:+.0} c", r.hz, r.cents),
            );
        }
        None => {
            c.text(
                Face::Sans,
                34.0,
                rect.x + 70.0,
                rect.y + 26.0,
                Align::Center,
                pal.lcd_dim,
                1.0,
                "-",
            );
        }
    }
}

// ---- Pedals (RIG) -----------------------------------------------------------------

const PED_W: f32 = 158.0;
const PED_STEP: f32 = 166.0;
const AMP_GAP: f32 = 56.0;

pub fn pedal_rect(rect: R, s: usize) -> R {
    let x = if s < PRE_SLOTS {
        rect.x + 8.0 + s as f32 * PED_STEP
    } else {
        rect.x + 8.0 + PRE_SLOTS as f32 * PED_STEP + AMP_GAP + (s - PRE_SLOTS) as f32 * PED_STEP
    };
    R::new(x, rect.y + 8.0, PED_W, rect.h - 16.0)
}

fn pedal_knob_pos(r: R, k: usize) -> (f32, f32) {
    let x = r.x + if k % 2 == 0 { r.w * 0.28 } else { r.w * 0.72 };
    let y = r.y + if k < 2 { 70.0 } else { 136.0 };
    (x, y)
}

fn pedal_name_rect(r: R) -> R {
    R::new(r.x, r.y, r.w, 30.0)
}

/// RELIC's capture line, under its name (where other pedals say what
/// they are).
fn capture_rect(r: R) -> R {
    R::new(r.x + 8.0, r.y + 19.0, r.w - 16.0, 15.0)
}

/// The text slot and kind of capture a pedal of `kind` in slot `s` plays
/// (RELIC a NAM capture, GROTTO an IR), if any.
fn capture_of(kind: Kind, s: usize) -> Option<(usize, crate::packs::CaptureKind)> {
    match kind {
        Kind::NamPedal => Some((slot_nam(s), crate::packs::CaptureKind::Nam)),
        Kind::IrVerb => Some((slot_ir(s), crate::packs::CaptureKind::Ir)),
        _ => None,
    }
}

/// The capture of slot `s`'s RELIC or GROTTO as shown: its name and status
/// (0 none, 1 playing, 2 failed, 3 missing).
fn slot_capture(shared: &Shared, s: usize, kind: Kind) -> (String, u32) {
    let (r, st) = if kind == Kind::IrVerb {
        (
            shared.string(slot_ir(s)),
            shared.scope[engine::SC_SLOT_IR0 + s].get() as u32,
        )
    } else {
        (
            shared.string(slot_nam(s)),
            shared.scope[engine::SC_SLOT_NAM0 + s].get() as u32,
        )
    };
    (capture_label(&r), if r.is_empty() { 0 } else { st })
}

/// A capture reference's short name: the file's stem.
fn capture_label(r: &str) -> String {
    std::path::Path::new(r)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Step text slot `slot` through the pack captures of `kind` (`d` = +-1);
/// `keep_file`: the user's own file is the first entry (an empty slot).
fn step_capture(shared: &Shared, slot: usize, kind: crate::packs::CaptureKind, d: i32) -> bool {
    let list = crate::packs::capture_catalog(kind);
    if list.is_empty() {
        shared.set_status("No pack captures yet: they go in a pack's nam/ and irs/ folders");
        return false;
    }
    let cur = shared.string(slot);
    let i = list
        .iter()
        .position(|(r, _)| *r == cur)
        .map(|i| i as i32)
        .unwrap_or(if d > 0 { -1 } else { 0 });
    let n = list.len() as i32;
    shared.set_string(slot, &list[((i + d).rem_euclid(n)) as usize].0);
    true
}

/// The accent on a pedal (dark ink on light pedals).
fn kp_accent(light: bool, pal: &Palette) -> Rgb {
    if light {
        Rgb(30, 30, 30)
    } else {
        pal.accent
    }
}

/// The text under a pedal's knob `k`: GROTTO's LENGTH in seconds of the
/// IR it plays, else `knob_text` or the percentage.
fn pedal_knob_text(shared: &Shared, s: usize, kind: Kind, k: usize) -> String {
    let p = slot_base(s) + S_A + k;
    let v = shared.get(p);
    let si = slot_sync_index(&shared.snapshot(), s);
    if k == 0 && si > 0 && syncs(kind) {
        return DLY_SYNCS[si].to_string();
    }
    if kind == Kind::IrVerb && k == 0 {
        let full = shared.scope[engine::SC_SLOT_IR_SECS0 + s].get();
        if full > 0.0 {
            return fmt_ms(full * crate::irverb::length_share(v) * 1000.0);
        }
    }
    knob_text(kind, k, v).unwrap_or_else(|| PARAMS[p].format(v))
}

/// The SYNC chip, left of the footswitch (pedals that sync).
fn sync_rect(r: R) -> R {
    R::new(r.x + 8.0, r.bottom() - 24.0, 44.0, 16.0)
}

fn pedal_switch(r: R) -> (f32, f32) {
    (r.cx(), r.bottom() - 16.0)
}

fn kind_of(shared: &Shared, s: usize) -> Kind {
    let list = slot_kinds(s);
    list[(shared.get(slot_base(s) + S_TYPE).max(0.0) as usize).min(list.len() - 1)]
}

fn draw_pedals(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 8.0, pal.inset, 1.0);
    // The amp between the pedals and the loop.
    let ax = rect.x + 8.0 + PRE_SLOTS as f32 * PED_STEP;
    c.text(
        Face::Sans,
        10.0,
        ax + AMP_GAP * 0.5 - 4.0,
        rect.cy() - 18.0,
        Align::Center,
        pal.label,
        1.0,
        "AMP",
    );
    c.line(
        ax + 4.0,
        rect.cy(),
        ax + AMP_GAP - 12.0,
        rect.cy(),
        pal.label,
        0.8,
        1.5,
    );
    c.text(
        Face::Sans,
        9.0,
        ax + AMP_GAP * 0.5 - 4.0,
        rect.cy() + 6.0,
        Align::Center,
        pal.label,
        0.8,
        "LOOP",
    );
    let dragging = match drag() {
        Some(Drag::Pedal(s, x0, x1)) => Some((s, x1 - x0)),
        _ => None,
    };
    for s in 0..SLOTS {
        let mut r = pedal_rect(rect, s);
        if let Some((ds, dx)) = dragging {
            if ds == s {
                r = R::new(r.x + dx, r.y - 4.0, r.w, r.h);
            }
        }
        draw_pedal(c, r, shared, s, pal);
    }
    if let Some((ds, dx)) = dragging {
        if let Some(t) = drop_target(rect, ds, pedal_rect(rect, ds).cx() + dx) {
            let r = pedal_rect(rect, t);
            c.rrect_stroke(r.grow(3.0), 9.0, pal.accent, 1.0, 2.0);
        }
    }
    if let Some(p) = picker() {
        draw_picker(c, rect, shared, pal, p);
    }
}

fn draw_pedal(c: &mut Canvas, r: R, shared: &Shared, s: usize, pal: &Palette) {
    let kind = kind_of(shared, s);
    let info = kind_info(kind);
    let b = slot_base(s);
    if kind == Kind::Empty {
        c.rrect_stroke(r, 8.0, pal.edge, 1.0, 1.0);
        c.text(
            Face::Sans,
            22.0,
            r.cx(),
            r.cy() - 26.0,
            Align::Center,
            pal.label,
            0.7,
            "+",
        );
        c.text(
            Face::Sans,
            10.0,
            r.cx(),
            r.cy() + 6.0,
            Align::Center,
            pal.label,
            0.8,
            if s < PRE_SLOTS { "PEDAL" } else { "LOOP" },
        );
        c.text(
            Face::Sans,
            9.0,
            r.cx(),
            r.cy() + 22.0,
            Align::Center,
            pal.label,
            0.6,
            "click to choose",
        );
        return;
    }
    let col = rgb(info.color);
    let on = shared.get(b + S_ON) > 0.5;
    c.rrect(
        R::new(r.x + 2.0, r.y + 3.0, r.w, r.h),
        9.0,
        Rgb::BLACK,
        0.35,
    );
    c.gradient(r, 9.0, col.mix(Rgb::WHITE, 0.12), col.mix(Rgb::BLACK, 0.25));
    c.rrect_stroke(r, 9.0, Rgb::BLACK, 0.5, 1.0);
    let light = (info.color.0 as u32 + info.color.1 as u32 + info.color.2 as u32) > 420;
    let ink = if light {
        Rgb(20, 20, 22)
    } else {
        Rgb(236, 232, 224)
    };
    c.text(
        Face::Sans,
        12.5,
        r.cx(),
        r.y + 6.0,
        Align::Center,
        ink,
        1.0,
        info.name,
    );
    if capture_of(kind, s).is_none() {
        c.text(
            Face::Sans,
            8.0,
            r.cx(),
            r.y + 21.0,
            Align::Center,
            ink,
            0.7,
            info.what,
        );
    } else {
        let cr = capture_rect(r);
        let (name, st) = slot_capture(shared, s, kind);
        c.rrect(cr, 4.0, Rgb::BLACK, 0.45);
        let choose = if kind == Kind::IrVerb {
            "CHOOSE AN IR"
        } else {
            "CHOOSE A CAPTURE"
        };
        let (text, col) = match st {
            _ if name.is_empty() => (choose.to_string(), ink),
            3 => (format!("{} MISSING", name.to_uppercase()), pal.warn),
            2 => (format!("{} FAILED", name.to_uppercase()), pal.warn),
            _ => (name.to_uppercase(), ink),
        };
        let t = fit(c, Face::Sans, 8.5, &text, cr.w - 8.0);
        c.text(
            Face::Sans,
            8.5,
            cr.cx(),
            cr.y + 2.5,
            Align::Center,
            col,
            0.9,
            &t,
        );
    }
    for k in 0..4 {
        let (x, y) = pedal_knob_pos(r, k);
        let p = b + S_A + k;
        let hot = matches!(drag(), Some(Drag::Knob(q, ..)) if q == p);
        let mut kp = *pal;
        kp.label = ink;
        kp.accent = if light { Rgb(30, 30, 30) } else { pal.accent };
        knob(
            c,
            x,
            y,
            30.0,
            info.knobs[k],
            norm(shared, p),
            false,
            &pedal_knob_text(shared, s, kind, k),
            &kp,
            hot,
        );
    }
    if syncs(kind) {
        let sr = sync_rect(r);
        let si = (shared.get(slot_sync(s)).max(0.0) as usize).min(DLY_SYNCS.len() - 1);
        c.rrect(sr, 4.0, Rgb::BLACK, if si > 0 { 0.6 } else { 0.3 });
        if si > 0 {
            c.rrect_stroke(sr, 4.0, kp_accent(light, pal), 0.9, 1.0);
        }
        c.text(
            Face::Sans,
            8.5,
            sr.cx(),
            sr.y + 3.0,
            Align::Center,
            // On the dark chip: light ink on every pedal.
            Rgb(236, 232, 224),
            if si > 0 { 1.0 } else { 0.6 },
            if si > 0 { DLY_SYNCS[si] } else { "SYNC" },
        );
    }
    let (sx, sy) = pedal_switch(r);
    c.circle(sx, sy, 10.0, Rgb(30, 30, 32), 1.0);
    c.disc(sx, sy, 8.0, Rgb(200, 200, 205), Rgb(110, 110, 115));
    let led = if on {
        Rgb(255, 50, 40)
    } else {
        Rgb(70, 20, 20)
    };
    c.circle(r.right() - 16.0, sy, 4.0, led, 1.0);
    if on {
        c.circle(r.right() - 16.0, sy, 8.0, led, 0.25);
    }
}

// ---- The pedal type picker -----------------------------------------------------------
//
// A click on a slot's name (or on an empty slot) opens a panel over the
// pedal board with the kinds that slot takes, in groups. A click on one
// picks it; Escape, the close mark, or a click anywhere else closes it. The
// wheel and a right click on the name still step through the kinds.

#[derive(Clone, Copy, Debug, PartialEq)]
struct Picker {
    slot: usize,
    /// The kind (index in the slot's list) under the mouse.
    hover: Option<usize>,
}

static PICKER: Mutex<Option<Picker>> = Mutex::new(None);

fn picker() -> Option<Picker> {
    *PICKER.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_picker(p: Option<Picker>) {
    *PICKER.lock().unwrap_or_else(|e| e.into_inner()) = p;
}

/// The picker's groups, in order. Every kind but Empty is in exactly one.
const PICK_GROUPS: [(&str, &[Kind]); 7] = [
    (
        "DRIVE",
        &[
            Kind::Overdrive,
            Kind::Distortion,
            Kind::Fuzz,
            Kind::Chainsaw,
            Kind::DoomFuzz,
            Kind::Boost,
        ],
    ),
    (
        "PITCH AND DYNAMICS",
        &[
            Kind::Octave,
            Kind::Compressor,
            Kind::Swell,
            Kind::Freeze,
            Kind::Wah,
        ],
    ),
    (
        "MODULATION",
        &[Kind::Chorus, Kind::Flanger, Kind::Phaser, Kind::Tremolo],
    ),
    (
        "DELAY",
        &[
            Kind::TapeDelay,
            Kind::DigitalDelay,
            Kind::AmbientDelay,
            Kind::ModernDelay,
        ],
    ),
    (
        "REVERB",
        &[
            Kind::Spring,
            Kind::DarkPlate,
            Kind::Cloud,
            Kind::ReverseVerb,
            Kind::IrVerb,
        ],
    ),
    (
        "SYNTH",
        &[
            Kind::EnvFilter,
            Kind::StepFilter,
            Kind::RingMod,
            Kind::SquareSynth,
        ],
    ),
    ("CAPTURE", &[Kind::NamPedal]),
];

const PICK_ROW: f32 = 22.0;

/// Where the picker's parts are for `slot` over the pedal board `rect`.
struct PickGeo {
    panel: R,
    close: R,
    empty: R,
    /// Group titles: (x, y, column width, title).
    heads: Vec<(f32, f32, f32, &'static str)>,
    /// Items: (rect, index in the slot's kind list).
    items: Vec<(R, usize)>,
}

fn pick_geo(rect: R, slot: usize) -> PickGeo {
    let panel = R::new(rect.x + 4.0, rect.y + 4.0, rect.w - 8.0, rect.h - 8.0);
    let close = R::new(panel.right() - 30.0, panel.y + 6.0, 22.0, 22.0);
    let empty = R::new(close.x - 112.0, panel.y + 7.0, 104.0, 20.0);
    let list = slot_kinds(slot);
    let groups: Vec<(&'static str, Vec<usize>)> = PICK_GROUPS
        .iter()
        .map(|(t, kinds)| {
            let idx: Vec<usize> = kinds
                .iter()
                .filter_map(|k| list.iter().position(|x| x == k))
                .collect();
            (*t, idx)
        })
        .filter(|(_, idx)| !idx.is_empty())
        .collect();
    let n = groups.len().max(1) as f32;
    let col_w = (panel.w - 24.0) / n;
    let mut heads = Vec::new();
    let mut items = Vec::new();
    for (c, (title, idx)) in groups.into_iter().enumerate() {
        let x = panel.x + 12.0 + c as f32 * col_w;
        heads.push((x, panel.y + 38.0, col_w - 10.0, title));
        for (r, i) in idx.into_iter().enumerate() {
            let y = panel.y + 54.0 + r as f32 * PICK_ROW;
            items.push((R::new(x, y, col_w - 10.0, PICK_ROW - 2.0), i));
        }
    }
    PickGeo {
        panel,
        close,
        empty,
        heads,
        items,
    }
}

fn slot_title(slot: usize) -> String {
    if slot < PRE_SLOTS {
        format!("PEDAL {}", slot + 1)
    } else {
        format!("LOOP {}", slot - PRE_SLOTS + 1)
    }
}

fn draw_picker(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette, p: Picker) {
    let g = pick_geo(rect, p.slot);
    let cur = kind_of(shared, p.slot);
    let list = slot_kinds(p.slot);
    let pn = g.panel;
    c.rrect(
        R::new(pn.x + 2.0, pn.y + 3.0, pn.w, pn.h),
        8.0,
        Rgb::BLACK,
        0.4,
    );
    c.rrect(pn, 8.0, pal.inset, 1.0);
    c.rrect(pn, 8.0, Rgb::BLACK, 0.25);
    c.rrect_stroke(pn, 8.0, pal.accent, 0.6, 1.0);
    label(
        c,
        pn.x + 14.0,
        pn.y + 12.0,
        Align::Left,
        pal,
        &format!("{}: CHOOSE A PEDAL", slot_title(p.slot)),
        9.0,
    );
    // Empty the slot.
    let e = g.empty;
    let is_empty = cur == Kind::Empty;
    if is_empty {
        c.rrect(e, 4.0, pal.accent, 0.25);
    } else if p.hover == Some(0) {
        c.rrect(e, 4.0, pal.accent, 0.08);
    }
    c.rrect_stroke(e, 4.0, pal.edge, 1.0, 1.0);
    c.text_spaced(
        Face::Sans,
        8.5,
        e.cx(),
        e.y + 5.5,
        Align::Center,
        if is_empty { pal.text } else { pal.label },
        0.9,
        "EMPTY SLOT",
        0.8,
    );
    // Close.
    let x = g.close;
    let (cx, cy) = (x.cx(), x.cy());
    c.line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, pal.label, 0.9, 1.5);
    c.line(cx - 4.5, cy + 4.5, cx + 4.5, cy - 4.5, pal.label, 0.9, 1.5);
    c.line(
        pn.x + 10.0,
        pn.y + 32.0,
        pn.right() - 10.0,
        pn.y + 32.0,
        pal.edge,
        1.0,
        1.0,
    );
    for (hx, hy, w, title) in &g.heads {
        let t = fit_spaced(c, Face::Sans, 9.0, title, *w, 0.8);
        c.text_spaced(
            Face::Sans,
            9.0,
            *hx + 4.0,
            *hy,
            Align::Left,
            pal.accent,
            0.9,
            &t,
            0.8,
        );
    }
    for (r, i) in &g.items {
        let kind = list[*i];
        let info = kind_info(kind);
        let on = kind == cur;
        if on {
            c.rrect(*r, 4.0, pal.accent, 0.25);
        } else if p.hover == Some(*i) {
            c.rrect(*r, 4.0, pal.accent, 0.08);
        }
        // The enclosure colour.
        let sw = R::new(r.x + 5.0, r.y + 5.0, 8.0, r.h - 10.0);
        c.rrect(sw, 2.0, rgb(info.color), 1.0);
        c.rrect_stroke(sw, 2.0, Rgb::BLACK, 0.5, 1.0);
        let what = info.what.to_uppercase();
        let ww = c.text_width(Face::Sans, 8.0, &what, 0.5);
        let room = r.w - 22.0 - 8.0;
        let show_what = ww + 60.0 < room;
        let name_room = if show_what { room - ww - 8.0 } else { room };
        let t = fit(c, Face::Sans, 12.0, info.name, name_room);
        c.text(
            Face::Sans,
            12.0,
            r.x + 20.0,
            r.y + 3.0,
            Align::Left,
            if on { pal.text } else { pal.label },
            1.0,
            &t,
        );
        if show_what {
            c.text_spaced(
                Face::Sans,
                8.0,
                r.right() - 6.0,
                r.y + 6.0,
                Align::Right,
                pal.label,
                0.55,
                &what,
                0.5,
            );
        }
    }
}

/// What the picker under the mouse would pick: Some(index), 0 is Empty.
fn pick_at(g: &PickGeo, x: f32, y: f32) -> Option<usize> {
    if g.empty.contains(x, y) {
        return Some(0);
    }
    g.items
        .iter()
        .find(|(r, _)| r.contains(x, y))
        .map(|(_, i)| *i)
}

fn picker_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared, p: Picker) -> bool {
    let g = pick_geo(rect, p.slot);
    match ev {
        MouseEvent::Move => {
            let hover = pick_at(&g, x, y);
            if hover != p.hover {
                set_picker(Some(Picker { hover, ..p }));
            }
            true
        }
        MouseEvent::Down { button, .. } => {
            if button == 1 {
                if let Some(i) = pick_at(&g, x, y) {
                    pick(shared, p.slot, i);
                    set_picker(None);
                    return true;
                }
                if g.panel.contains(x, y) && !g.close.contains(x, y) {
                    return true;
                }
            }
            set_picker(None);
            true
        }
        _ => true,
    }
}

/// Put kind `i` (of the slot's list) in `slot`; a pedal put in an empty
/// slot is switched on.
fn pick(shared: &Shared, slot: usize, i: usize) {
    let b = slot_base(slot);
    let was_empty = kind_of(shared, slot) == Kind::Empty;
    if shared.get(b + S_TYPE) != i as f32 {
        set(shared, b + S_TYPE, i as f32);
        // The 1.2 pedals start from their own settings.
        if let Some(d) = slot_kinds(slot).get(i).and_then(|k| kind_defaults(*k)) {
            for (k, v) in d.iter().enumerate() {
                set(shared, b + S_A + k, *v);
            }
        }
    }
    if was_empty && i > 0 && shared.get(b + S_ON) < 0.5 {
        set(shared, b + S_ON, 1.0);
    }
}

/// For pictures of the editor: text slots and display states to show
/// (set at the next draw).
#[doc(hidden)]
pub fn preview_state(strings: Vec<(usize, String)>, scope: Vec<(usize, f32)>) {
    *PREVIEW.lock().unwrap_or_else(|e| e.into_inner()) = Some((strings, scope));
}

type Preview = (Vec<(usize, String)>, Vec<(usize, f32)>);
static PREVIEW: Mutex<Option<Preview>> = Mutex::new(None);

fn apply_preview(shared: &Shared) {
    if let Some((strings, scope)) = PREVIEW.lock().unwrap_or_else(|e| e.into_inner()).take() {
        for (i, v) in strings {
            shared.set_string(i, &v);
        }
        for (i, v) in scope {
            if let Some(s) = shared.scope.get(i) {
                s.set(v);
            }
        }
    }
}

/// For pictures of the editor: open the picker on `slot`.
#[doc(hidden)]
pub fn preview_picker(slot: usize, hover: Option<usize>) {
    set_picker(Some(Picker {
        slot: slot.min(SLOTS - 1),
        hover,
    }));
}

/// Which slot a pedal dragged to `x` lands in (only within its group).
fn drop_target(rect: R, from: usize, x: f32) -> Option<usize> {
    let group: Vec<usize> = if from < PRE_SLOTS {
        (0..PRE_SLOTS).collect()
    } else {
        (PRE_SLOTS..SLOTS).collect()
    };
    group.into_iter().filter(|&t| t != from).find(|&t| {
        let r = pedal_rect(rect, t);
        x >= r.x && x <= r.right()
    })
}

/// Swap two slots' settings (one undo step per parameter, as a host sees it).
pub fn swap_slots(shared: &Shared, a: usize, b: usize) {
    if a == b || (a < PRE_SLOTS) != (b < PRE_SLOTS) {
        return;
    }
    let (ba, bb) = (slot_base(a), slot_base(b));
    for k in 0..SLOT_LEN {
        let (va, vb) = (shared.get(ba + k), shared.get(bb + k));
        if va != vb {
            set(shared, ba + k, vb);
            set(shared, bb + k, va);
        }
    }
    let (ya, yb) = (shared.get(slot_sync(a)), shared.get(slot_sync(b)));
    if ya != yb {
        set(shared, slot_sync(a), yb);
        set(shared, slot_sync(b), ya);
    }
    // A NAM pedal takes its capture along, GROTTO its IR.
    for (ia, ib) in [(slot_nam(a), slot_nam(b)), (slot_ir(a), slot_ir(b))] {
        let (sa, sb) = (shared.string(ia), shared.string(ib));
        if sa != sb {
            shared.set_string(ia, &sb);
            shared.set_string(ib, &sa);
        }
    }
}

fn pedals_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    if let Some(p) = picker() {
        return picker_mouse(ev, x, y, rect, shared, p);
    }
    // Knobs first (drags, wheel).
    let hit_knob = (0..SLOTS).find_map(|s| {
        if kind_of(shared, s) == Kind::Empty {
            return None;
        }
        let r = pedal_rect(rect, s);
        (0..4).find_map(|k| {
            let (kx, ky) = pedal_knob_pos(r, k);
            ((x - kx).powi(2) + (y - ky).powi(2) < 17.0f32.powi(2))
                .then_some(slot_base(s) + S_A + k)
        })
    });
    match ev {
        MouseEvent::Drag => {
            if let Some(Drag::Pedal(s, x0, _)) = drag() {
                set_drag(Some(Drag::Pedal(s, x0, x)));
                return true;
            }
            knob_mouse(ev, y, shared, hit_knob)
        }
        MouseEvent::Up => {
            if let Some(Drag::Pedal(s, x0, x1)) = drag() {
                set_drag(None);
                if (x1 - x0).abs() > 12.0 {
                    if let Some(t) = drop_target(rect, s, pedal_rect(rect, s).cx() + x1 - x0) {
                        swap_slots(shared, s, t);
                    }
                }
                return true;
            }
            knob_mouse(ev, y, shared, hit_knob)
        }
        MouseEvent::Wheel { dy, .. } => {
            if hit_knob.is_some() {
                return knob_mouse(ev, y, shared, hit_knob);
            }
            for s in 0..SLOTS {
                if syncs(kind_of(shared, s)) && sync_rect(pedal_rect(rect, s)).contains(x, y) {
                    let d = if dy > 0.0 { -1 } else { 1 };
                    step_choice(shared, slot_sync(s), d, DLY_SYNCS.len());
                    return true;
                }
                if let Some((slot, ck)) = capture_of(kind_of(shared, s), s) {
                    if capture_rect(pedal_rect(rect, s)).contains(x, y) {
                        let d = if dy > 0.0 { -1 } else { 1 };
                        step_capture(shared, slot, ck, d);
                        return true;
                    }
                }
            }
            for s in 0..SLOTS {
                if pedal_name_rect(pedal_rect(rect, s)).contains(x, y) {
                    step_choice(
                        shared,
                        slot_base(s) + S_TYPE,
                        if dy > 0.0 { -1 } else { 1 },
                        slot_kinds(s).len(),
                    );
                    return true;
                }
            }
            false
        }
        MouseEvent::Down { button, shift, .. } => {
            if button == 1 && hit_knob.is_some() {
                return knob_mouse(ev, y, shared, hit_knob);
            }
            // 1.4: a right (or middle) click on a knob learns it for MIDI
            // (Shift: forgets it); a middle click on a pedal its switch.
            if let (2 | 3, Some(p)) = (button, hit_knob) {
                crate::ui_live::learn_display(shared, p, shift);
                return true;
            }
            for s in 0..SLOTS {
                let r = pedal_rect(rect, s);
                if !r.contains(x, y) {
                    continue;
                }
                if button == 2 {
                    crate::ui_live::learn_display(shared, slot_base(s) + S_ON, shift);
                    return true;
                }
                let b = slot_base(s);
                let n = slot_kinds(s).len();
                let empty = kind_of(shared, s) == Kind::Empty;
                if syncs(kind_of(shared, s)) && sync_rect(r).contains(x, y) {
                    let d = if button == 3 { -1 } else { 1 };
                    step_choice(shared, slot_sync(s), d, DLY_SYNCS.len());
                    return true;
                }
                if let Some((slot, ck)) = capture_of(kind_of(shared, s), s) {
                    if capture_rect(r).contains(x, y) {
                        let d = if button == 3 { -1 } else { 1 };
                        step_capture(shared, slot, ck, d);
                        return true;
                    }
                }
                if empty || pedal_name_rect(r).contains(x, y) {
                    if button == 1 {
                        set_picker(Some(Picker {
                            slot: s,
                            hover: None,
                        }));
                        return true;
                    }
                    step_choice(shared, b + S_TYPE, if button == 3 { -1 } else { 1 }, n);
                    if empty {
                        set(shared, b + S_ON, 1.0);
                    }
                    return true;
                }
                let (sx, sy) = pedal_switch(r);
                if (x - sx).powi(2) + (y - sy).powi(2) < 14.0f32.powi(2) || button == 3 {
                    set(
                        shared,
                        b + S_ON,
                        if shared.get(b + S_ON) > 0.5 { 0.0 } else { 1.0 },
                    );
                    return true;
                }
                if button == 1 {
                    set_drag(Some(Drag::Pedal(s, x, x)));
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

// ---- The amp (RIG) ---------------------------------------------------------------------

fn pack_amp(shared: &Shared) -> Option<AmpVoicing> {
    static CACHE: Mutex<Option<(String, Option<AmpVoicing>)>> = Mutex::new(None);
    let r = shared.string(STR_PACK_AMP);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if c.as_ref().map(|x| &x.0) != Some(&r) {
        *c = Some((r.clone(), crate::packs::find_amp(&r).ok()));
    }
    c.as_ref().and_then(|x| x.1.clone())
}

const AMP_KNOBS: [(usize, &str); 7] = [
    (GAIN, "GAIN"),
    (BASS, "BASS"),
    (MID, "MIDDLE"),
    (TREBLE, "TREBLE"),
    (PRESENCE, "PRESENCE"),
    (DEPTH, "DEPTH"),
    (MASTER, "MASTER"),
];

fn amp_knob_pos(rect: R, k: usize) -> (f32, f32) {
    (rect.x + 62.0 + k as f32 * 88.0, rect.y + 160.0)
}

fn chan_rect(rect: R, i: usize) -> R {
    R::new(
        rect.right() - 324.0 + i as f32 * 78.0,
        rect.y + 64.0,
        72.0,
        30.0,
    )
}

fn amp_arrows(rect: R) -> (R, R, R) {
    (
        R::new(rect.x + 14.0, rect.y + 14.0, 24.0, 40.0),
        R::new(rect.x + 40.0, rect.y + 10.0, 230.0, 48.0),
        R::new(rect.x + 272.0, rect.y + 14.0, 24.0, 40.0),
    )
}

fn tubes_rect(rect: R) -> R {
    R::new(rect.right() - 324.0, rect.y + 16.0, 150.0, 30.0)
}

fn bright_rect(rect: R) -> R {
    R::new(rect.right() - 168.0, rect.y + 16.0, 72.0, 30.0)
}

fn draw_amp(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let a = (v(shared, AMP) as usize).min(AMPS.len() - 1);
    let stand_in = a == AMP_NAM && shared.scope[engine::SC_NAM_FALLBACK].get() > 0.5;
    let vo: Option<AmpVoicing> = if a < BUILTIN_AMPS {
        Some(builtin_amps()[a].clone())
    } else if a == AMP_PACK {
        pack_amp(shared)
    } else if stand_in {
        Some(builtin_amps()[engine::NAM_STAND_IN].clone())
    } else {
        None
    };
    let (panel, face, lamp, logo, text) = match &vo {
        Some(v) => (
            rgb(v.panel),
            rgb(v.face),
            rgb(v.lamp),
            rgb(v.logo),
            rgb(v.text),
        ),
        None => (
            Rgb(18, 22, 26),
            Rgb(34, 40, 46),
            Rgb(90, 200, 160),
            Rgb(220, 240, 232),
            Rgb(190, 210, 204),
        ),
    };
    // Tolex, piping, the face plate.
    c.rrect(
        R::new(rect.x + 2.0, rect.y + 4.0, rect.w, rect.h),
        12.0,
        Rgb::BLACK,
        0.4,
    );
    c.gradient(
        rect,
        12.0,
        panel.mix(Rgb::WHITE, 0.08),
        panel.mix(Rgb::BLACK, 0.3),
    );
    let fp = R::new(rect.x + 10.0, rect.y + 104.0, rect.w - 20.0, rect.h - 114.0);
    c.gradient(
        fp,
        6.0,
        face.mix(Rgb::WHITE, 0.1),
        face.mix(Rgb::BLACK, 0.15),
    );
    c.rrect_stroke(fp, 6.0, Rgb::BLACK, 0.5, 1.0);
    let (la, name_r, ra) = amp_arrows(rect);
    c.text(
        Face::Sans,
        18.0,
        la.cx(),
        la.y + 8.0,
        Align::Center,
        logo,
        0.7,
        "<",
    );
    c.text(
        Face::Sans,
        18.0,
        ra.cx(),
        ra.y + 8.0,
        Align::Center,
        logo,
        0.7,
        ">",
    );
    let title = amp_name(shared, a).to_uppercase();
    c.text_spaced(
        Face::Sans,
        26.0,
        name_r.x + 8.0,
        name_r.y + 4.0,
        Align::Left,
        logo,
        1.0,
        &title,
        2.0,
    );
    let from_pack = !shared.string(STR_PACK_NAM).is_empty();
    let tag = match (&vo, a) {
        (Some(_), AMP_NAM) => {
            let who = builtin_amps()[engine::NAM_STAND_IN].name.to_uppercase();
            if shared.scope[engine::SC_NAM].get() as u32 == 3 {
                format!("CAPTURE MISSING (RUN TOOLS/T3K FETCH): {who} STANDS IN")
            } else {
                format!("CAPTURE DID NOT LOAD: {who} STANDS IN")
            }
        }
        (Some(v), _) => v.tagline.clone(),
        (None, AMP_NAM) => match shared.scope[engine::SC_NAM].get() as u32 {
            1 if from_pack => "NAM CAPTURE FROM A PACK: CLICK THE NAME FOR THE NEXT".into(),
            1 => "NAM CAPTURE".into(),
            2 => "NAM CAPTURE: COULD NOT LOAD".into(),
            _ => "NAM CAPTURE: LOAD A .NAM FILE BELOW, OR CLICK FOR A PACK CAPTURE".into(),
        },
        _ => "PACK AMP".into(),
    };
    c.text(
        Face::Sans,
        9.5,
        name_r.x + 10.0,
        name_r.y + 36.0,
        Align::Left,
        logo,
        0.75,
        &tag,
    );
    // The jewel lamp.
    c.circle(rect.x + 318.0, rect.y + 36.0, 9.0, Rgb::BLACK, 0.6);
    c.circle(rect.x + 318.0, rect.y + 36.0, 7.0, lamp, 1.0);
    c.circle(rect.x + 318.0, rect.y + 36.0, 14.0, lamp, 0.2);
    // Channels.
    let chans: Vec<String> = match &vo {
        Some(v) => v.channels.iter().map(|c| c.name.clone()).collect(),
        None => vec![],
    };
    let ch = v(shared, CHANNEL) as usize;
    for (i, n) in chans.iter().enumerate().take(4) {
        let r = chan_rect(rect, i);
        let on = i == ch.min(chans.len() - 1);
        c.rrect(
            r,
            5.0,
            if on { lamp } else { Rgb::BLACK },
            if on { 0.85 } else { 0.35 },
        );
        c.text(
            Face::Sans,
            9.5,
            r.cx(),
            r.y + 9.0,
            Align::Center,
            if on { Rgb::BLACK } else { logo },
            1.0,
            n,
        );
    }
    if let Some(v) = &vo {
        let t = match shared.get(TUBES) as usize {
            1 => Tubes::T6L6,
            2 => Tubes::El34,
            3 => Tubes::Both,
            _ => v.tubes,
        };
        let r = tubes_rect(rect);
        c.rrect(r, 5.0, Rgb::BLACK, 0.35);
        c.text(
            Face::Sans,
            9.5,
            r.cx(),
            r.y + 9.0,
            Align::Center,
            logo,
            1.0,
            &format!("TUBES  {}", t.label()),
        );
        let br = bright_rect(rect);
        let on = shared.get(BRIGHT) > 0.5;
        c.rrect(
            br,
            5.0,
            if on { lamp } else { Rgb::BLACK },
            if on { 0.85 } else { 0.35 },
        );
        c.text(
            Face::Sans,
            9.5,
            br.cx(),
            br.y + 9.0,
            Align::Center,
            if on { Rgb::BLACK } else { logo },
            1.0,
            "BRIGHT",
        );
    }
    // Knobs on the face plate.
    let mut kp = *pal;
    kp.label = text;
    kp.accent = lamp;
    for (k, (p, lab)) in AMP_KNOBS.iter().enumerate() {
        if vo.is_none() && *p != GAIN {
            continue;
        }
        let (x, y) = amp_knob_pos(rect, k);
        let hot = matches!(drag(), Some(Drag::Knob(q, ..)) if q == *p);
        knob(
            c,
            x,
            y,
            46.0,
            lab,
            norm(shared, *p),
            false,
            &PARAMS[*p].format(shared.get(*p)),
            &kp,
            hot,
        );
    }
    if vo.is_none() {
        c.text(
            Face::Sans,
            10.0,
            rect.x + 140.0,
            rect.y + 154.0,
            Align::Left,
            text,
            0.8,
            "The capture is the whole amp: GAIN drives it, shape the tone with a pedal",
        );
    }
}

fn amp_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let a = (v(shared, AMP) as usize).min(AMPS.len() - 1);
    let stand_in = a == AMP_NAM && shared.scope[engine::SC_NAM_FALLBACK].get() > 0.5;
    let modelled = a < BUILTIN_AMPS || a == AMP_PACK || stand_in;
    let hit = AMP_KNOBS.iter().enumerate().find_map(|(k, (p, _))| {
        if !modelled && *p != GAIN {
            return None;
        }
        let (kx, ky) = amp_knob_pos(rect, k);
        ((x - kx).powi(2) + (y - ky).powi(2) < 26.0f32.powi(2)).then_some(*p)
    });
    if let (
        MouseEvent::Down {
            button: 2 | 3,
            shift,
            ..
        },
        Some(p),
    ) = (ev, hit)
    {
        // 1.4: MIDI learn on an amp knob (Shift: forget).
        crate::ui_live::learn_display(shared, p, shift);
        return true;
    }
    if let MouseEvent::Down { button, .. } = ev {
        let (la, name_r, ra) = amp_arrows(rect);
        let d = if la.contains(x, y) || (button == 3 && name_r.contains(x, y)) {
            Some(-1)
        } else if ra.contains(x, y) || name_r.contains(x, y) {
            Some(1)
        } else {
            None
        };
        if let Some(d) = d {
            if a == AMP_PACK && name_r.contains(x, y) {
                // Step through the packs' amps.
                let root = crate::packs::packs_root();
                let (amps, _) = root
                    .map(|r| crate::packs::catalog_in(&r, crate::packs::RIG_VERSION))
                    .unwrap_or_default();
                if !amps.is_empty() {
                    let cur = shared.string(STR_PACK_AMP);
                    let i = amps
                        .iter()
                        .position(|(r, _)| *r == cur)
                        .map(|i| i as i32)
                        .unwrap_or(-1);
                    let n = amps.len() as i32;
                    shared.set_string(STR_PACK_AMP, &amps[((i + d).rem_euclid(n)) as usize].0);
                    return true;
                }
            }
            if a == AMP_NAM
                && name_r.contains(x, y)
                && step_capture(shared, STR_PACK_NAM, crate::packs::CaptureKind::Nam, d)
            {
                return true;
            }
            step_choice(shared, AMP, d, AMPS.len());
            return true;
        }
        if modelled && button == 1 {
            let n = builtin_amps()
                .get(if stand_in { engine::NAM_STAND_IN } else { a })
                .map(|v| v.channels.len())
                .or_else(|| pack_amp(shared).map(|v| v.channels.len()))
                .unwrap_or(1);
            for i in 0..n.min(4) {
                if chan_rect(rect, i).contains(x, y) {
                    set(shared, CHANNEL, i as f32);
                    return true;
                }
            }
            if tubes_rect(rect).contains(x, y) {
                step_choice(shared, TUBES, 1, TUBE_NAMES.len());
                return true;
            }
            if bright_rect(rect).contains(x, y) {
                set(
                    shared,
                    BRIGHT,
                    if shared.get(BRIGHT) > 0.5 { 0.0 } else { 1.0 },
                );
                return true;
            }
        }
    }
    knob_mouse(ev, y, shared, hit)
}

// ---- The cab (RIG) ----------------------------------------------------------------------

fn cone(rect: R) -> (f32, f32, f32) {
    (rect.x + 107.0, rect.y + 107.0, 88.0)
}

/// Mic A sits left of the centre, mic B right (only the distance from the
/// centre matters).
fn mic_xy(rect: R, which: usize, pos: f32) -> (f32, f32) {
    let (cx, cy, r) = cone(rect);
    let ang = if which == 0 { 200f32 } else { -20f32 }.to_radians();
    (cx + r * pos * ang.cos(), cy - r * pos * ang.sin())
}

fn bar_rect(rect: R, i: usize) -> R {
    R::new(rect.x + 236.0, rect.y + 92.0 + i as f32 * 36.0, 152.0, 14.0)
}

const BARS: [(usize, &str); 3] = [
    (MIC_A_DIST, "A DISTANCE"),
    (MIC_B_DIST, "B DISTANCE"),
    (MIC_BLEND, "A  BLEND  B"),
];

fn cab_arrows(rect: R) -> (R, R, R) {
    (
        R::new(rect.x + 228.0, rect.y + 12.0, 20.0, 34.0),
        R::new(rect.x + 250.0, rect.y + 10.0, 120.0, 38.0),
        R::new(rect.x + 372.0, rect.y + 12.0, 20.0, 34.0),
    )
}

fn draw_cab(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let ci = (v(shared, CAB) as usize).min(CABS.len() - 1);
    let cab = if ci < BUILTIN_CABS {
        Some(builtin_cabs()[ci].clone())
    } else {
        None
    };
    let (tolex, grille, piping) = cab
        .as_ref()
        .map(|c| (rgb(c.tolex), rgb(c.grille), rgb(c.piping)))
        .unwrap_or((Rgb(20, 20, 22), Rgb(46, 46, 50), Rgb(120, 120, 126)));
    c.rrect(
        R::new(rect.x + 2.0, rect.y + 4.0, rect.w, rect.h),
        10.0,
        Rgb::BLACK,
        0.4,
    );
    c.rrect(rect, 10.0, tolex, 1.0);
    let g = R::new(rect.x + 10.0, rect.y + 10.0, 194.0, 194.0);
    c.rrect(g, 6.0, grille, 1.0);
    // Grille weave.
    let mut yy = g.y + 3.0;
    while yy < g.bottom() {
        c.line(g.x + 2.0, yy, g.right() - 2.0, yy, Rgb::BLACK, 0.12, 1.0);
        yy += 4.0;
    }
    c.rrect_stroke(g, 6.0, piping, 0.8, 1.5);
    let (cx, cy, r) = cone(rect);
    if ci != CAB_OFF {
        c.circle(cx, cy, r, Rgb::BLACK, 0.45);
        c.ring(cx, cy, r, Rgb(10, 10, 10), 0.6, 3.0);
        for k in 1..5 {
            c.ring(cx, cy, r * k as f32 / 5.0, Rgb::BLACK, 0.2, 1.0);
        }
        c.disc(cx, cy, r * 0.22, Rgb(60, 60, 62), Rgb(20, 20, 22));
    } else {
        c.text(
            Face::Sans,
            14.0,
            cx,
            cy - 8.0,
            Align::Center,
            pal.label,
            1.0,
            "NO CAB",
        );
    }
    // The mics: B under A in the drawing order.
    for which in [1usize, 0] {
        let (pp, mp) = if which == 0 {
            (MIC_A_POS, MIC_A)
        } else {
            (MIC_B_POS, MIC_B)
        };
        let blend = shared.get(MIC_BLEND) / 100.0;
        let weight = if which == 0 { 1.0 - blend } else { blend };
        let (mx, my) = mic_xy(rect, which, shared.get(pp) / 100.0);
        let col = if which == 0 {
            Rgb(255, 84, 60)
        } else {
            Rgb(70, 170, 255)
        };
        let a = 0.35 + 0.65 * weight.clamp(0.0, 1.0);
        c.circle(mx, my, 11.0, Rgb::BLACK, 0.5 * a);
        c.circle(mx, my, 9.0, col, a);
        c.ring(mx, my, 9.0, Rgb::WHITE, 0.6 * a, 1.0);
        let short = MICS[(shared.get(mp) as usize).min(MICS.len() - 1)];
        c.text(
            Face::Sans,
            9.0,
            mx,
            my - 6.0,
            Align::Center,
            Rgb::WHITE,
            a,
            if which == 0 { "A" } else { "B" },
        );
        let _ = short;
    }
    let ink = Rgb(226, 220, 206);
    let (la, nr, ra) = cab_arrows(rect);
    c.text(
        Face::Sans,
        16.0,
        la.cx(),
        la.y + 8.0,
        Align::Center,
        ink,
        0.8,
        "<",
    );
    c.text(
        Face::Sans,
        16.0,
        ra.cx(),
        ra.y + 8.0,
        Align::Center,
        ink,
        0.8,
        ">",
    );
    c.text(
        Face::Sans,
        13.0,
        nr.cx(),
        nr.y + 4.0,
        Align::Center,
        Rgb(236, 232, 224),
        1.0,
        &cab_name(shared, ci),
    );
    let mics = format!(
        "{}  +  {}",
        MICS[(shared.get(MIC_A) as usize).min(2)],
        MICS[(shared.get(MIC_B) as usize).min(2)]
    );
    c.text(
        Face::Sans,
        9.0,
        nr.cx(),
        nr.y + 24.0,
        Align::Center,
        ink,
        0.9,
        &mics,
    );
    for (i, (p, lab)) in BARS.iter().enumerate() {
        let b = bar_rect(rect, i);
        c.text(Face::Sans, 8.5, b.x, b.y - 13.0, Align::Left, ink, 0.9, lab);
        c.text(
            Face::Mono,
            8.5,
            b.right(),
            b.y - 13.0,
            Align::Right,
            ink,
            0.9,
            &if *p == MIC_BLEND {
                format!("{:.0} %", shared.get(*p))
            } else {
                format!("{:.1} cm", shared.get(*p))
            },
        );
        c.rrect(b, 7.0, Rgb::BLACK, 0.5);
        let n = norm(shared, *p);
        let col = match i {
            0 => Rgb(255, 84, 60),
            1 => Rgb(70, 170, 255),
            _ => pal.accent,
        };
        c.rrect(R::new(b.x, b.y, (b.w * n).max(14.0), b.h), 7.0, col, 0.85);
    }
    let st = shared.scope[engine::SC_IR].get() as u32;
    if ci == CAB_USER || ci == CAB_PACK {
        let t = match st {
            1 => "IR LOADED",
            2 => "IR COULD NOT LOAD",
            _ => "LOAD A WAV BELOW",
        };
        c.text(
            Face::Sans,
            9.0,
            rect.x + 236.0,
            rect.bottom() - 18.0,
            Align::Left,
            ink,
            0.9,
            t,
        );
    } else if ci < BUILTIN_CABS {
        c.text(
            Face::Sans,
            8.5,
            rect.x + 236.0,
            rect.bottom() - 18.0,
            Align::Left,
            ink,
            0.7,
            "drag the mics over the cone",
        );
    }
}

fn cab_mouse(ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let (cx, cy, r) = cone(rect);
    match ev {
        MouseEvent::Down { button, .. } => {
            let (la, nr, ra) = cab_arrows(rect);
            if la.contains(x, y) || (button == 3 && nr.contains(x, y)) {
                step_choice(shared, CAB, -1, CABS.len());
                return true;
            }
            if ra.contains(x, y) || nr.contains(x, y) {
                step_choice(shared, CAB, 1, CABS.len());
                return true;
            }
            for (i, (p, _)) in BARS.iter().enumerate() {
                let b = bar_rect(rect, i).grow(4.0);
                if b.contains(x, y) {
                    shared.edit(*p, shared.get(*p), Gesture::Begin);
                    set_drag(Some(Drag::Bar(*p, b.x + 4.0, b.w - 8.0)));
                    return cab_mouse(MouseEvent::Drag, x, y, rect, shared);
                }
            }
            for which in [0usize, 1] {
                let pp = if which == 0 { MIC_A_POS } else { MIC_B_POS };
                let (mx, my) = mic_xy(rect, which, shared.get(pp) / 100.0);
                if (x - mx).powi(2) + (y - my).powi(2) < 13.0f32.powi(2) {
                    shared.edit(pp, shared.get(pp), Gesture::Begin);
                    set_drag(Some(Drag::Mic(which)));
                    return true;
                }
            }
            false
        }
        MouseEvent::Drag => match drag() {
            Some(Drag::Mic(which)) => {
                let pp = if which == 0 { MIC_A_POS } else { MIC_B_POS };
                let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / r;
                shared.edit(pp, (d * 100.0).clamp(0.0, 100.0), Gesture::Drag);
                true
            }
            Some(Drag::Bar(p, bx, bw)) => {
                let n = ((x - bx) / bw).clamp(0.0, 1.0);
                shared.edit(p, PARAMS[p].from_normalized(n), Gesture::Drag);
                true
            }
            _ => false,
        },
        MouseEvent::Up => match drag() {
            Some(Drag::Mic(which)) => {
                let pp = if which == 0 { MIC_A_POS } else { MIC_B_POS };
                shared.edit(pp, shared.get(pp), Gesture::End);
                set_drag(None);
                true
            }
            Some(Drag::Bar(p, ..)) => {
                shared.edit(p, shared.get(p), Gesture::End);
                set_drag(None);
                true
            }
            _ => false,
        },
        MouseEvent::Wheel { dy, .. } => {
            // Over a mic: its distance.
            for which in [0usize, 1] {
                let (pp, pd) = if which == 0 {
                    (MIC_A_POS, MIC_A_DIST)
                } else {
                    (MIC_B_POS, MIC_B_DIST)
                };
                let (mx, my) = mic_xy(rect, which, shared.get(pp) / 100.0);
                if (x - mx).powi(2) + (y - my).powi(2) < 13.0f32.powi(2) {
                    let n = (norm(shared, pd) + dy.signum() * 0.04).clamp(0.0, 1.0);
                    set(shared, pd, PARAMS[pd].from_normalized(n));
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

// ---- Packs (POST) -----------------------------------------------------------------------

fn draw_packs(c: &mut Canvas, rect: R, _shared: &Shared, pal: &Palette) {
    static CACHE: Mutex<Option<(std::time::Instant, Vec<crate::packs::Pack>)>> = Mutex::new(None);
    let packs = {
        let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_none_or(|(t, _)| t.elapsed().as_secs() >= 5) {
            *g = Some((std::time::Instant::now(), crate::packs::list()));
        }
        g.as_ref().map(|x| x.1.clone()).unwrap_or_default()
    };
    c.rrect(rect, 8.0, pal.inset, 1.0);
    label(
        c,
        rect.x + 14.0,
        rect.y + 10.0,
        Align::Left,
        pal,
        "PRESET PACKS",
        9.0,
    );
    if packs.is_empty() {
        c.text(
            Face::Sans,
            10.5,
            rect.x + 14.0,
            rect.y + 36.0,
            Align::Left,
            pal.label,
            1.0,
            "None yet: packs go in ~/.local/share/nirux-audio/packs",
        );
        return;
    }
    for (i, p) in packs.iter().take(7).enumerate() {
        let y = rect.y + 32.0 + i as f32 * 22.0;
        let ok = p.problem.is_none();
        let missing = if ok {
            crate::packs::missing_note(p)
        } else {
            None
        };
        c.circle(
            rect.x + 20.0,
            y + 8.0,
            4.0,
            if ok && missing.is_none() {
                pal.led
            } else {
                pal.warn
            },
            1.0,
        );
        c.text(
            Face::Sans,
            11.0,
            rect.x + 32.0,
            y + 1.0,
            Align::Left,
            pal.text,
            1.0,
            &format!("{}  {}", p.name, p.version),
        );
        let note = p
            .problem
            .clone()
            .or_else(|| missing.clone())
            .unwrap_or_else(|| "ready".into());
        let warn = !ok || missing.is_some();
        c.text(
            Face::Sans,
            9.5,
            rect.right() - 14.0,
            y + 2.0,
            Align::Right,
            if warn { pal.warn } else { pal.label },
            1.0,
            &note,
        );
    }
}

// ---- Selectors -------------------------------------------------------------------------

fn choice_name(p: usize, v: f32) -> &'static str {
    match PARAMS[p].kind {
        niruaudio::param::Kind::Choice(o) => o[(v.max(0.0) as usize).min(o.len() - 1)],
        _ => "",
    }
}

fn draw_sel(p: usize, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    c.rrect(rect, 6.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(rect, 6.0, pal.edge, 1.0, 1.0);
    c.text(
        Face::Sans,
        8.0,
        rect.x + 10.0,
        rect.y + 4.0,
        Align::Left,
        pal.label,
        1.0,
        &PARAMS[p].name.to_uppercase(),
    );
    c.text(
        Face::Sans,
        12.0,
        rect.cx(),
        rect.y + 15.0,
        Align::Center,
        pal.lcd_on,
        1.0,
        choice_name(p, shared.get(p)),
    );
    c.text(
        Face::Sans,
        13.0,
        rect.x + 12.0,
        rect.y + 14.0,
        Align::Center,
        pal.lcd_dim,
        1.0,
        "<",
    );
    c.text(
        Face::Sans,
        13.0,
        rect.right() - 12.0,
        rect.y + 14.0,
        Align::Center,
        pal.lcd_dim,
        1.0,
        ">",
    );
}

fn sel_mouse(p: usize, ev: MouseEvent, x: f32, rect: R, shared: &Shared) -> bool {
    let n = PARAMS[p].steps() as usize + 1;
    match ev {
        MouseEvent::Down { button, .. } => {
            let back = button == 3 || x < rect.x + rect.w * 0.3;
            step_choice(shared, p, if back { -1 } else { 1 }, n);
            true
        }
        MouseEvent::Wheel { dy, .. } => {
            step_choice(shared, p, if dy > 0.0 { -1 } else { 1 }, n);
            true
        }
        _ => false,
    }
}

// ---- Dispatch ----------------------------------------------------------------------------

pub fn background(_id: u32, _c: &mut Canvas, _rect: R, _pal: &Palette) {}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    apply_preview(shared);
    if crate::ui_live::draw(id, c, shared, pal) {
        return;
    }
    match id {
        D_PRESETS => draw_presets(c, rect, shared, pal),
        D_CHAIN => draw_chain(c, rect, shared, pal),
        D_TUNER => draw_tuner(c, rect, shared, pal),
        D_PEDALS => draw_pedals(c, rect, shared, pal),
        D_AMP => draw_amp(c, rect, shared, pal),
        D_CAB => draw_cab(c, rect, shared, pal),
        D_PACKS => draw_packs(c, rect, shared, pal),
        D_DLY_TIME => draw_dly_time(c, shared, pal),
        D_REV_IR => draw_rev_ir(c, rect, shared, pal),
        id if id >= SEL0 && ((id - SEL0) as usize) < COUNT => {
            draw_sel((id - SEL0) as usize, c, rect, shared, pal)
        }
        _ => {}
    }
}

/// A file picked for the NAM amp or the User IR wins over a pack capture:
/// a change of `nam` (or `ir`) clears `pack_nam` (or `pack_ir`). Per
/// instance (NIRUDAW runs many in one process).
fn watch_files(shared: &Shared) {
    type Seen = std::collections::HashMap<usize, [String; 2]>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let id = shared as *const Shared as usize;
    let now = [shared.string(STR_NAM), shared.string(STR_IR)];
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(Default::default);
    if let Some(before) = map.get(&id) {
        for (k, pack) in [STR_PACK_NAM, STR_PACK_IR].into_iter().enumerate() {
            if before[k] != now[k] && !now[k].is_empty() && !shared.string(pack).is_empty() {
                shared.set_string(pack, "");
            }
        }
    }
    map.insert(id, now);
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    apply_preview(shared);
    watch_files(shared);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    hash_f(&mut h, shared.scope[SC_GEN].get());
    crate::ui_live::look(id, shared, &mut h);
    format!("{:?}", drag()).hash(&mut h);
    if picker().is_some() && shared.scope[SC_PAGE].get() as u8 != PAGE_RIG {
        // Left behind on another page: closed.
        set_picker(None);
    }
    match id {
        D_PEDALS => {
            format!("{:?}", picker()).hash(&mut h);
        }
        D_TUNER => {
            hash_f(&mut h, shared.scope[engine::SC_TUNE_W].get());
        }
        D_PRESETS => {
            shared.preset_name().hash(&mut h);
            hash_f(&mut h, *SCROLL.lock().unwrap_or_else(|e| e.into_inner()));
            user_presets().0.len().hash(&mut h);
            browser_look(&mut h);
        }
        D_PACKS => {
            (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() / 5)
                .unwrap_or(0))
            .hash(&mut h);
        }
        _ => {}
    }
    for x in shared.snapshot() {
        hash_f(&mut h, x);
    }
    shared.strings().hash(&mut h);
    h.finish()
}

/// The mouse in display `id`. The editor passes `x`, `y` relative to the
/// display's `rect` (`Plugin::display_mouse`); the handlers below lay their
/// controls out in absolute editor coordinates (as they are drawn), so the
/// point is moved back into that space first.
pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let (x, y) = (rect.x + x, rect.y + y);
    if id != D_PEDALS && matches!(ev, MouseEvent::Down { .. }) && picker().is_some() {
        set_picker(None);
    }
    if let Some(done) = crate::ui_live::mouse(id, ev, x, y, shared) {
        return done;
    }
    match id {
        D_PRESETS => presets_mouse(ev, x, y, rect, shared),
        D_CHAIN => chain_mouse(ev, x, y, rect, shared),
        D_PEDALS => pedals_mouse(ev, x, y, rect, shared),
        D_AMP => amp_mouse(ev, x, y, rect, shared),
        D_CAB => cab_mouse(ev, x, y, rect, shared),
        D_DLY_TIME => {
            let (kx, ky, size) = DLY_KNOB;
            let r = size * 0.5 + 6.0;
            let hit = ((x - kx).powi(2) + (y - ky).powi(2) < r * r).then_some(DLY_TIME);
            if let (
                MouseEvent::Down {
                    button: 2 | 3,
                    shift,
                    ..
                },
                Some(p),
            ) = (ev, hit)
            {
                crate::ui_live::learn_display(shared, p, shift);
                return true;
            }
            knob_mouse(ev, y, shared, hit)
        }
        D_REV_IR => rev_ir_mouse(ev, shared),
        id if id >= SEL0 && ((id - SEL0) as usize) < COUNT => {
            sel_mouse((id - SEL0) as usize, ev, x, rect, shared)
        }
        _ => false,
    }
}

/// Hover help for display `id`; `x`, `y` are relative to `rect`, as in
/// `mouse`.
pub fn help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let (x, y) = (rect.x + x, rect.y + y);
    if matches!(
        id,
        crate::ui_live::D_LIVE | crate::ui_live::D_MIDI | crate::ui_live::D_STAGE
    ) {
        return crate::ui_live::help(id, x, y, shared);
    }
    match id {
        D_PEDALS => {
            for s in 0..SLOTS {
                let r = pedal_rect(rect, s);
                if r.contains(x, y) {
                    let k = kind_info(kind_of(shared, s));
                    if k.kind == Kind::NamPedal && capture_rect(r).contains(x, y) {
                        return Some(
                            "The pedal's capture: click for the next pack capture, right click or the wheel to go back"
                                .into(),
                        );
                    }
                    if syncs(k.kind) && sync_rect(r).contains(x, y) {
                        return Some(
                            "Tempo sync: click for the next note value (the time or rate follows the song's tempo), right click or the wheel to go back; SYNC is off"
                                .into(),
                        );
                    }
                    if k.kind == Kind::IrVerb && capture_rect(r).contains(x, y) {
                        return Some(
                            "The pedal's IR: click for the next pack IR, right click or the wheel to go back"
                                .into(),
                        );
                    }
                    return Some(if k.kind == Kind::Empty {
                        "Click to choose a pedal; right click goes back".into()
                    } else {
                        format!(
                            "{}: {}. Click the name to change, drag to move, stomp to bypass",
                            k.name, k.help
                        )
                    });
                }
            }
            None
        }
        D_AMP => Some(
            "Click the name to change amp (NAM Capture: the next pack capture); channels, tubes and bright on the right"
                .into(),
        ),
        D_CAB => Some("Drag a mic over the cone; the wheel over a mic sets its distance".into()),
        D_PRESETS => Some(
            "Click to load, right click or the star for a favorite; type to search, arrows and Enter"
                .into(),
        ),
        D_CHAIN => Some("Click a block to open its page".into()),
        D_TUNER => Some("Play an open string; Tuner mute silences the output".into()),
        D_PACKS => Some("Preset packs and whether this NIRURIG can use them".into()),
        D_DLY_TIME => Some("Time between echoes; Long makes it x5 (10 s)".into()),
        D_REV_IR => Some(
            "The IR space's impulse response: click for the next pack IR (and the IR space), right click or the wheel to go back; Decay trims it"
                .into(),
        ),
        id if id >= SEL0 && ((id - SEL0) as usize) < COUNT => Some(format!(
            "{}: click or scroll to change",
            PARAMS[(id - SEL0) as usize].help
        )),
        _ => None,
    }
}

/// The post reverb's IR line: the pack IR the IR space plays.
fn draw_rev_ir(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let live = shared.get(REV_SPACE).max(0.0) as usize == REV_IR;
    let a = if live { 1.0 } else { 0.5 };
    c.rrect(rect, 5.0, pal.inset, 1.0);
    c.text(
        Face::Sans,
        9.0,
        rect.x + 8.0,
        rect.y + 7.0,
        Align::Left,
        pal.label,
        a,
        "IR",
    );
    let r = shared.string(STR_REV_IR);
    let st = shared.scope[engine::SC_REV_IR].get() as u32;
    let name = capture_label(&r);
    let (text, col) = if name.is_empty() {
        ("click to choose a pack IR".to_string(), pal.label)
    } else if !live {
        (name.to_uppercase(), pal.label)
    } else {
        match st {
            3 => (format!("{} MISSING", name.to_uppercase()), pal.warn),
            2 => (format!("{} FAILED", name.to_uppercase()), pal.warn),
            _ => {
                let full = shared.scope[engine::SC_REV_IR_SECS].get();
                let plays = full.min(shared.get(REV_DECAY) / 1000.0);
                if full > 0.0 {
                    (
                        format!("{}  {}", name.to_uppercase(), fmt_ms(plays * 1000.0)),
                        pal.text,
                    )
                } else {
                    (name.to_uppercase(), pal.text)
                }
            }
        }
    };
    let t = fit(c, Face::Sans, 10.0, &text, rect.w - 40.0);
    c.text(
        Face::Sans,
        10.0,
        rect.x + 30.0,
        rect.y + 6.0,
        Align::Left,
        col,
        a,
        &t,
    );
}

/// A click on the IR line steps through the pack IRs and picks the IR
/// space.
fn rev_ir_mouse(ev: MouseEvent, shared: &Shared) -> bool {
    let d = match ev {
        MouseEvent::Down { button: 3, .. } => -1,
        MouseEvent::Down { button: 1, .. } => 1,
        MouseEvent::Wheel { dy, .. } => {
            if dy > 0.0 {
                -1
            } else {
                1
            }
        }
        _ => return false,
    };
    let live = shared.get(REV_SPACE).max(0.0) as usize == REV_IR;
    let has = !shared.string(STR_REV_IR).is_empty();
    // The first click on a chosen IR only picks the IR space.
    if !(has && !live && matches!(ev, MouseEvent::Down { .. })) {
        step_capture(shared, STR_REV_IR, crate::packs::CaptureKind::Ir, d);
    }
    if !live && !shared.string(STR_REV_IR).is_empty() {
        set(shared, REV_SPACE, REV_IR as f32);
    }
    true
}

/// The post delay's Time knob: its value as played (x5 with Long).
fn draw_dly_time(c: &mut Canvas, shared: &Shared, pal: &Palette) {
    let (x, y, size) = DLY_KNOB;
    let hot = matches!(drag(), Some(Drag::Knob(p, ..)) if p == DLY_TIME);
    let v = shared.snapshot();
    let text = if v.len() > DLY_SYNC && v[DLY_SYNC] >= 0.5 {
        DLY_SYNCS[(v[DLY_SYNC] as usize).min(DLY_SYNCS.len() - 1)].to_string()
    } else if v.len() == COUNT {
        fmt_ms(post_delay_ms(&v))
    } else {
        PARAMS[DLY_TIME].format(shared.get(DLY_TIME))
    };
    knob(
        c,
        x,
        y,
        size,
        "Time",
        norm(shared, DLY_TIME),
        false,
        &text,
        pal,
        hot,
    );
}

// ---- Click tests ----------------------------------------------------------------------

/// Clicks through the real editor (`Editor::mouse_down` and friends, so the
/// same device-to-logical and display-relative path as a host window) on
/// the centre of every control NIRURIG draws, at scale 1.0 and 1.5.
#[cfg(test)]
mod click_tests {
    use super::*;
    use niruaudio::gui::probe::Probe;
    use std::sync::Arc;

    /// The displays keep drags and the preset scroll in statics.
    static SERIAL: Mutex<()> = Mutex::new(());

    const SCALES: [f32; 2] = [1.0, 1.5];

    /// The editor driven as a host window drives it, plus NIRURIG's state.
    struct Ui {
        p: Probe,
        shared: Arc<Shared>,
    }

    impl Ui {
        fn new(scale: f32) -> Ui {
            let p = Probe::new::<crate::NiruRig>(scale);
            assert_eq!(p.scale(), scale);
            *SCROLL.lock().unwrap_or_else(|e| e.into_inner()) = 0.0;
            set_drag(None);
            set_picker(None);
            let shared = p.shared.clone();
            Ui { p, shared }
        }

        fn down(&mut self, button: u8, x: f32, y: f32) {
            self.p.down(button, x, y);
        }

        fn up(&mut self, button: u8) {
            self.p.up(button);
        }

        fn click(&mut self, button: u8, x: f32, y: f32) {
            self.p.click(button, x, y);
        }

        fn page(&mut self, k: u8) {
            self.p.page(k as usize);
            assert_eq!(self.shared.scope[SC_PAGE].get(), k as f32);
        }

        fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
            self.p.drag(from, to);
        }

        fn wheel_at(&mut self, x: f32, y: f32, dy: f32) {
            self.p.wheel_at(x, y, dy);
        }

        fn rect(&self, id: u32) -> R {
            self.p.display_rect(id).expect("display")
        }

        fn get(&self, p: usize) -> f32 {
            self.shared.get(p)
        }

        fn put(&self, p: usize, v: f32) {
            self.shared.set(p, v);
        }
    }

    fn guard() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The browser starts on the factory presets, nothing folded.
    fn fresh_browser() {
        let mut b = browse();
        b.src = Some(Src::Factory);
        b.query.clear();
        b.focus = false;
        b.sel = None;
        b.folded.clear();
        b.hover = None;
        drop(b);
        set_scroll(0);
    }

    /// The rows the browser shows now.
    fn shown(u: &Ui) -> (Vec<Item>, Vec<Row>) {
        let lib = library();
        let l = lists();
        let mut b = browse();
        let src = current_src(&mut b, &lib, &u.shared);
        let rows = view(&lib, &b, &l, &src);
        drop(b);
        drop(l);
        (lib, rows)
    }

    fn key(u: &Ui, k: niruaudio::gui::keys::KeyEvent) -> bool {
        super::key(&k, &u.shared)
    }

    /// The owner's bug: at any scale, clicking a preset loads that preset
    /// (it used to load the one about four rows up, and the top row did
    /// nothing). Now with the source column, scrolling and folding.
    #[test]
    fn every_preset_row_loads_its_preset() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_SIMPLE);
            fresh_browser();
            let rect = u.rect(D_PRESETS);
            let g = geo(rect);
            let (lib, rows) = shown(&u);
            assert!(rows.len() > visible(&g), "the factory list scrolls");
            let mut clicked: Vec<String> = Vec::new();
            let mut scroll = 0;
            loop {
                for (i, r) in row_rects(&g, rows.len(), scroll) {
                    let Row::Item(k) = rows[i] else { continue };
                    let p = &lib[k].p;
                    u.shared.apply(&p.values, "elsewhere", false);
                    u.click(1, r.x + 40.0, r.cy());
                    assert_eq!(u.shared.preset_name(), p.name, "scale {s}");
                    if !clicked.contains(&p.name) {
                        clicked.push(p.name.clone());
                    }
                }
                if scroll >= max_scroll(&g, rows.len()) {
                    break;
                }
                u.wheel_at(g.list.cx(), g.list.cy(), -1.0);
                let now = get_scroll();
                assert!(now > scroll, "the wheel scrolls");
                scroll = now;
            }
            assert_eq!(
                clicked.len(),
                factory().len(),
                "every factory preset, scale {s}"
            );
            // Recent remembers what was loaded, newest first.
            let l = lists();
            assert_eq!(l.recent.names.len(), niruaudio::browser::RECENT);
            drop(l);
            // A heading folds its category and opens it again.
            fresh_browser();
            let (_, rows) = shown(&u);
            let (i, r) = row_rects(&g, rows.len(), 0)
                .into_iter()
                .find(|(i, _)| matches!(rows[*i], Row::Head { .. }))
                .unwrap();
            let Row::Head { count, .. } = rows[i] else {
                unreachable!()
            };
            u.click(1, r.cx(), r.cy());
            let (_, folded) = shown(&u);
            assert_eq!(folded.len(), rows.len() - count, "scale {s}");
            u.click(1, r.cx(), r.cy());
            assert_eq!(shown(&u).1.len(), rows.len());
        }
    }

    #[test]
    fn the_browser_searches_steps_and_keeps_favorites() {
        use niruaudio::gui::keys::{Key, KeyEvent};
        let _g = guard();
        let mut u = Ui::new(1.0);
        u.page(PAGE_SIMPLE);
        fresh_browser();
        let rect = u.rect(D_PRESETS);
        let g = geo(rect);
        // Keys are the editor's until the panel is clicked.
        assert!(!key(&u, KeyEvent::text("b")));
        u.click(1, g.search.cx(), g.search.cy());
        for ch in "bells".chars() {
            assert!(key(&u, KeyEvent::text(&ch.to_string())));
        }
        let (lib, rows) = shown(&u);
        let names: Vec<&str> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Item(k) => Some(lib[*k].p.name.as_str()),
                _ => None,
            })
            .collect();
        assert!(names.contains(&"Distant Bells"), "{names:?}");
        // The description line is searched too.
        let words = ["chainsaw".to_string()];
        assert!(lib
            .iter()
            .any(|i| !i.p.name.to_lowercase().contains("chainsaw") && matches(&i.p, &words)));
        // Down and Enter load the first hit.
        assert!(key(&u, KeyEvent::key(Key::Down)));
        assert!(key(&u, KeyEvent::key(Key::Enter)));
        assert_eq!(u.shared.preset_name(), names[0]);
        // Escape clears the search, a second one lets the keys go.
        assert!(key(&u, KeyEvent::key(Key::Escape)));
        assert!(browse().query.is_empty());
        assert!(key(&u, KeyEvent::key(Key::Escape)));
        assert!(!key(&u, KeyEvent::key(Key::Down)));
        // A right click makes a favorite; the Favorites source lists it.
        fresh_browser();
        let (lib, rows) = shown(&u);
        let (i, r) = row_rects(&g, rows.len(), 0)
            .into_iter()
            .find(|(i, _)| matches!(rows[*i], Row::Item(_)))
            .unwrap();
        let Row::Item(k) = rows[i] else {
            unreachable!()
        };
        let name = lib[k].p.name.clone();
        let was = lists().fav.contains(&name);
        u.click(3, r.x + 40.0, r.cy());
        assert_eq!(lists().fav.contains(&name), !was);
        let r0 = src_rect(&g, 0);
        u.click(1, r0.cx(), r0.cy());
        let (lib, rows) = shown(&u);
        let favs: Vec<&str> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Item(k) => Some(lib[*k].p.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(favs.contains(&name.as_str()), !was);
        if !was {
            toggle_favorite(&name);
        }
        // Another page: the keys are the editor's again.
        u.page(PAGE_RIG);
        assert!(!key(&u, KeyEvent::text("x")));
    }

    #[test]
    fn the_post_delay_time_knob_turns_and_shows_long_times() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_POST);
            let (x, y, _) = DLY_KNOB;
            u.put(DLY_TIME, 380.0);
            let before = u.get(DLY_TIME);
            u.drag((x, y), (x, y - 40.0));
            assert!(u.get(DLY_TIME) > before, "scale {s}");
            u.put(DLY_TIME, 1500.0);
            u.put(DLY_LONG, 1.0);
            let v = u.shared.snapshot();
            assert_eq!(fmt_ms(post_delay_ms(&v)), "7.50 s");
        }
    }

    #[test]
    fn the_pedal_picker_lists_each_slots_kinds_in_groups_and_picks() {
        let _g = guard();
        // Every kind a slot takes (but Empty) is in exactly one group.
        for slot in 0..SLOTS {
            for k in slot_kinds(slot).iter().skip(1) {
                let n = PICK_GROUPS.iter().filter(|(_, ks)| ks.contains(k)).count();
                assert_eq!(n, 1, "{k:?}");
            }
        }
        for s in [0.75, 1.0, 1.5] {
            let mut u = Ui::new(s);
            u.page(PAGE_RIG);
            let rect = u.rect(D_PEDALS);
            for slot in 0..SLOTS {
                let b = slot_base(slot);
                let list = slot_kinds(slot);
                let g = pick_geo(rect, slot);
                // Each item once, all inside the panel, the panel inside
                // the board and so inside the window at any scale.
                assert_eq!(g.items.len(), list.len() - 1, "slot {slot}");
                assert!(g.panel.right() <= rect.right() && g.panel.bottom() <= rect.bottom());
                for (r, _) in &g.items {
                    assert!(
                        r.x >= g.panel.x
                            && r.right() <= g.panel.right()
                            && r.bottom() <= g.panel.bottom(),
                        "slot {slot}: {r:?} in {:?}",
                        g.panel
                    );
                }
                for (_, w) in g.heads.iter().map(|h| (h.0, h.2)) {
                    assert!(w > 120.0);
                }
                // Open on the name, pick every kind in turn by its row.
                u.put(b + S_TYPE, 1.0);
                let nr = pedal_name_rect(pedal_rect(rect, slot));
                for &(ir, i) in &g.items {
                    u.click(1, nr.cx(), nr.cy());
                    assert!(picker().is_some(), "slot {slot} at {s}");
                    u.click(1, ir.cx(), ir.cy());
                    assert_eq!(u.get(b + S_TYPE), i as f32, "slot {slot} kind {i} at {s}");
                    assert!(picker().is_none());
                }
                // EMPTY SLOT empties it.
                u.click(1, nr.cx(), nr.cy());
                u.click(1, g.empty.cx(), g.empty.cy());
                assert_eq!(kind_of(&u.shared, slot), Kind::Empty);
                // Escape closes without a change.
                u.put(b + S_TYPE, 2.0);
                u.click(1, nr.cx(), nr.cy());
                assert!(key(
                    &u,
                    niruaudio::gui::keys::KeyEvent::key(niruaudio::gui::keys::Key::Escape)
                ));
                assert!(picker().is_none());
                assert_eq!(u.get(b + S_TYPE), 2.0);
                // The close mark, a click on the panel's empty part, and
                // a right click.
                u.click(1, nr.cx(), nr.cy());
                u.click(1, g.panel.x + 20.0, g.panel.bottom() - 6.0);
                assert!(picker().is_some());
                u.click(1, g.close.cx(), g.close.cy());
                assert!(picker().is_none());
                u.click(1, nr.cx(), nr.cy());
                u.click(3, g.panel.cx(), g.panel.cy());
                assert!(picker().is_none());
                assert_eq!(u.get(b + S_TYPE), 2.0);
            }
            // A click on another control closes it.
            let nr = pedal_name_rect(pedal_rect(rect, 0));
            u.click(1, nr.cx(), nr.cy());
            assert!(picker().is_some());
            let amp = u.rect(D_AMP);
            u.click(1, amp.x + 4.0, amp.bottom() - 4.0);
            assert!(picker().is_none(), "at {s}");
        }
    }

    #[test]
    fn every_chain_block_opens_its_page() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            let rect = u.rect(D_CHAIN);
            for (r, name, p) in chain_blocks(rect) {
                u.page(PAGE_SIMPLE);
                u.down(1, r.cx(), r.cy());
                u.up(1);
                assert_eq!(u.shared.scope[SC_PAGE].get(), p as f32, "{name} at {s}");
                u.p.editor.tick();
            }
        }
    }

    #[test]
    fn every_pedal_control_answers_where_it_is_drawn() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_RIG);
            let rect = u.rect(D_PEDALS);
            for slot in 0..SLOTS {
                let b = slot_base(slot);
                let n = slot_kinds(slot).len();
                let r = pedal_rect(rect, slot);
                // An empty slot: a click anywhere opens the picker, a
                // click on a pedal there puts it in and switches it on.
                u.put(b + S_TYPE, 0.0);
                u.put(b + S_ON, 0.0);
                assert_eq!(kind_of(&u.shared, slot), Kind::Empty);
                u.click(1, r.cx(), r.cy());
                assert_eq!(picker().map(|p| p.slot), Some(slot), "slot {slot} at {s}");
                let g = pick_geo(rect, slot);
                let (ir, _) = *g.items.iter().find(|(_, i)| *i == 1).unwrap();
                u.click(1, ir.cx(), ir.cy());
                assert_eq!(u.get(b + S_TYPE), 1.0, "slot {slot} at {s}");
                assert_eq!(u.get(b + S_ON), 1.0);
                assert!(picker().is_none());
                // The wheel on the name steps the kind, right click goes back.
                let nr = pedal_name_rect(r);
                u.wheel_at(nr.cx(), nr.cy(), -1.0);
                assert_eq!(u.get(b + S_TYPE), 2.0 % n as f32);
                u.click(3, nr.cx(), nr.cy());
                assert_eq!(u.get(b + S_TYPE), 1.0);
                assert!(picker().is_none());
                // The footswitch.
                let (sx, sy) = pedal_switch(r);
                u.click(1, sx, sy);
                assert_eq!(u.get(b + S_ON), 0.0, "slot {slot} switch at {s}");
                u.click(1, sx, sy);
                assert_eq!(u.get(b + S_ON), 1.0);
                // Each knob drags up.
                for k in 0..4 {
                    let p = b + S_A + k;
                    u.put(p, PARAMS[p].from_normalized(0.5));
                    let (kx, ky) = pedal_knob_pos(r, k);
                    u.drag((kx, ky), (kx, ky - 40.0));
                    assert!(
                        norm(&u.shared, p) > 0.6,
                        "slot {slot} knob {k} at {s}: {}",
                        norm(&u.shared, p)
                    );
                    u.wheel_at(kx, ky, -1.0);
                    assert!(norm(&u.shared, p) < 0.7, "slot {slot} knob {k} wheel");
                }
            }
            // Drag pedal 1 onto pedal 2: they swap.
            let (b0, b1) = (slot_base(0), slot_base(1));
            u.put(b0 + S_TYPE, 1.0);
            u.put(b1 + S_TYPE, 3.0);
            let (r0, r1) = (pedal_rect(rect, 0), pedal_rect(rect, 1));
            u.drag((r0.cx(), r0.y + 103.0), (r1.cx(), r1.y + 103.0));
            assert_eq!((u.get(b0 + S_TYPE), u.get(b1 + S_TYPE)), (3.0, 1.0), "{s}");
            // Help names the pedal under the mouse, given as the editor
            // gives it (relative to the display).
            for slot in 0..SLOTS {
                let r = pedal_rect(rect, slot);
                let t = help(D_PEDALS, r.cx() - rect.x, r.cy() - rect.y, rect, &u.shared).unwrap();
                let k = kind_info(kind_of(&u.shared, slot));
                assert!(t.starts_with(k.name), "slot {slot}: {t}");
            }
        }
    }

    #[test]
    fn every_amp_control_answers_where_it_is_drawn() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_RIG);
            let rect = u.rect(D_AMP);
            let (la, name, ra) = amp_arrows(rect);
            u.put(AMP, 1.0);
            u.click(1, la.cx(), la.cy());
            assert_eq!(u.get(AMP), 0.0, "left arrow at {s}");
            u.click(1, ra.cx(), ra.cy());
            assert_eq!(u.get(AMP), 1.0, "right arrow");
            u.click(1, name.cx(), name.cy());
            assert_eq!(u.get(AMP), 2.0, "name");
            u.click(3, name.cx(), name.cy());
            assert_eq!(u.get(AMP), 1.0, "name, right click");
            for a in 0..BUILTIN_AMPS {
                u.put(AMP, a as f32);
                let n = builtin_amps()[a].channels.len().min(4);
                for i in (0..n).rev() {
                    let c = chan_rect(rect, i);
                    u.click(1, c.cx(), c.cy());
                    assert_eq!(u.get(CHANNEL), i as f32, "amp {a} channel {i} at {s}");
                }
            }
            u.put(AMP, 0.0);
            let t = tubes_rect(rect);
            let before = u.get(TUBES);
            u.click(1, t.cx(), t.cy());
            assert_eq!(u.get(TUBES), (before + 1.0) % TUBE_NAMES.len() as f32);
            let br = bright_rect(rect);
            let before = u.get(BRIGHT) > 0.5;
            u.click(1, br.cx(), br.cy());
            assert_eq!(u.get(BRIGHT) > 0.5, !before, "bright at {s}");
            for (k, (p, label)) in AMP_KNOBS.iter().enumerate() {
                u.put(*p, PARAMS[*p].from_normalized(0.5));
                let (kx, ky) = amp_knob_pos(rect, k);
                u.drag((kx, ky), (kx, ky - 40.0));
                assert!(norm(&u.shared, *p) > 0.6, "{label} at {s}");
            }
        }
    }

    #[test]
    fn every_cab_control_answers_where_it_is_drawn() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            u.page(PAGE_RIG);
            let rect = u.rect(D_CAB);
            let (la, name, ra) = cab_arrows(rect);
            u.put(CAB, 1.0);
            u.click(1, la.cx(), la.cy());
            assert_eq!(u.get(CAB), 0.0, "left arrow at {s}");
            u.click(1, ra.cx(), ra.cy());
            assert_eq!(u.get(CAB), 1.0, "right arrow");
            u.click(1, name.cx(), name.cy());
            assert_eq!(u.get(CAB), 2.0, "name");
            for (i, (p, label)) in BARS.iter().enumerate() {
                u.put(*p, PARAMS[*p].from_normalized(0.0));
                let b = bar_rect(rect, i);
                u.click(1, b.cx(), b.cy());
                let n = norm(&u.shared, *p);
                assert!((n - 0.5).abs() < 0.06, "{label} at {s}: {n}");
            }
            let (cx, cy, r) = cone(rect);
            for (which, pp, pd) in [(0, MIC_A_POS, MIC_A_DIST), (1, MIC_B_POS, MIC_B_DIST)] {
                u.put(pp, 20.0);
                let (mx, my) = mic_xy(rect, which, 0.2);
                u.drag((mx, my), (cx + r * 0.7, cy));
                let got = u.get(pp);
                assert!((got - 70.0).abs() < 3.0, "mic {which} at {s}: {got}");
                let (mx, my) = mic_xy(rect, which, got / 100.0);
                let before = norm(&u.shared, pd);
                u.wheel_at(mx, my, if before > 0.5 { -1.0 } else { 1.0 });
                assert!(
                    (norm(&u.shared, pd) - before).abs() > 0.01,
                    "mic {which} wheel"
                );
            }
        }
    }

    #[test]
    fn every_selector_answers_where_it_is_drawn() {
        let _g = guard();
        for s in SCALES {
            let mut u = Ui::new(s);
            let sels: Vec<(usize, R, u8)> =
                u.p.displays()
                    .into_iter()
                    .filter(|d| d.0 >= SEL0)
                    .map(|(id, r, pg)| ((id - SEL0) as usize, r, pg))
                    .collect();
            assert!(sels.len() >= 9);
            for (p, r, pg) in sels {
                u.page(pg);
                let n = PARAMS[p].steps() as usize + 1;
                u.put(p, 0.0);
                u.click(1, r.x + r.w * 0.85, r.cy());
                assert_eq!(u.get(p), 1.0 % n as f32, "{} right at {s}", PARAMS[p].name);
                u.click(1, r.x + r.w * 0.1, r.cy());
                assert_eq!(u.get(p), 0.0, "{} left at {s}", PARAMS[p].name);
            }
        }
    }
}

//! NIRURACK's editor: four slots (a unit, its setting, the knobs) over a
//! strip with the rack's meters, Compare and Output, and the unit browser
//! over the whole rack while it is open.
//!
//! Mouse: click a slot's unit to open the browser for it, right click it
//! to empty the slot; the arrows (or the wheel over the setting) step the
//! unit's settings; the credit's link opens the capture's TONE3000 page.
//! Keys: Ctrl+B is Compare (A/B against the dry signal) everywhere; in the
//! browser typing searches, Up and Down move, Enter loads (on TONE3000 it
//! searches), Escape clears the search and then closes.
use crate::catalog::{self, Cat, Unit, CATS};
use crate::engine::{self, sc, SC_BROWSE, SC_GEN};
use crate::params::*;
use crate::t3k;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{label, MouseEvent, MODAL_PAGE};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::gui::{EditorSpec, Widget};
use niruaudio::shared::{Gesture, Shared};
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

pub const W: f32 = 1000.0;
pub const H: f32 = 560.0;

/// Slot header displays: `D_SLOT0 + s`.
pub const D_SLOT0: u32 = 0;
pub const D_GLOBAL: u32 = 10;
pub const D_BROWSER: u32 = 11;

const SLOT_W: f32 = 230.0;
const SLOT_STEP: f32 = 246.0;
const TOP: f32 = 62.0;

pub fn slot_x(s: usize) -> f32 {
    16.0 + s as f32 * SLOT_STEP
}

pub fn slot_rect(s: usize) -> R {
    R::new(slot_x(s) + 8.0, TOP + 8.0, SLOT_W - 16.0, 176.0)
}

pub const R_GLOBAL: R = R::new(24.0, 464.0, 500.0, 78.0);
pub const R_BROWSER: R = R::new(16.0, TOP, 968.0, 486.0);

/// The editor layout.
pub fn editor_spec() -> EditorSpec {
    let knob = |param, x, y, size, label| Widget::Knob {
        param,
        x,
        y,
        size,
        label,
    };
    let mut w: Vec<Widget> = Vec::new();
    let mut pages: Vec<u8> = Vec::new();
    for s in 0..SLOTS {
        let x = slot_x(s);
        let list = vec![
            Widget::Group {
                rect: R::new(x, TOP, SLOT_W, 384.0),
                label: "",
            },
            Widget::Display {
                rect: slot_rect(s),
                id: D_SLOT0 + s as u32,
            },
            knob(sp(s, S_INPUT), x + 42.0, 300.0, 46.0, "Input"),
            knob(sp(s, S_DRIVE), x + 115.0, 300.0, 46.0, "Drive"),
            knob(sp(s, S_OUTPUT), x + 188.0, 300.0, 46.0, "Output"),
            knob(sp(s, S_MIX), x + 62.0, 396.0, 40.0, "Mix"),
            Widget::Toggle {
                param: sp(s, S_ON),
                rect: R::new(x + 118.0, 384.0, 96.0, 22.0),
                label: "On",
            },
        ];
        pages.extend(std::iter::repeat_n(0u8, list.len()));
        w.extend(list);
    }
    let rest = vec![
        Widget::Group {
            rect: R::new(16.0, 456.0, 968.0, 92.0),
            label: "",
        },
        Widget::Display {
            rect: R_GLOBAL,
            id: D_GLOBAL,
        },
        knob(OUTPUT, 572.0, 506.0, 44.0, "Output"),
        Widget::Toggle {
            param: AUTO_GAIN,
            rect: R::new(626.0, 470.0, 124.0, 22.0),
            label: "Auto gain",
        },
        Widget::Toggle {
            param: COMPARE,
            rect: R::new(626.0, 508.0, 124.0, 22.0),
            label: "A/B dry",
        },
        Widget::Switch {
            param: REFERENCE,
            rect: R::new(766.0, 494.0, 206.0, 26.0),
            label: "Reference",
        },
    ];
    pages.extend(std::iter::repeat_n(0u8, rest.len()));
    w.extend(rest);
    w.push(Widget::Display {
        rect: R_BROWSER,
        id: D_BROWSER,
    });
    pages.push(MODAL_PAGE);
    EditorSpec {
        width: W,
        height: H,
        tagline: "OUTBOARD RACK",
        widgets: w,
        widget_page: pages,
        modal: Some(modal),
        ..Default::default()
    }
}

/// The browser covers the rack while it is open.
pub fn modal(shared: &Shared) -> Option<u32> {
    (shared.scope[SC_BROWSE].get() >= 1.0).then_some(D_BROWSER)
}

fn rgb(c: (u8, u8, u8)) -> Rgb {
    Rgb(c.0, c.1, c.2)
}

fn hash_f(h: &mut impl Hasher, x: f32) {
    x.to_bits().hash(h);
}

/// `text` cut to `w` with an ellipsis.
fn fit(c: &mut Canvas, face: Face, size: f32, text: &str, w: f32) -> String {
    if c.text_width(face, size, text, 0.0) <= w {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while !s.is_empty() && c.text_width(face, size, &format!("{s}..."), 0.0) > w {
        s.pop();
    }
    format!("{}...", s.trim_end())
}

fn text_in(c: &mut Canvas, r: R, size: f32, align: Align, col: Rgb, a: f32, t: &str) -> f32 {
    let x = match align {
        Align::Left => r.x,
        Align::Center => r.cx(),
        Align::Right => r.right(),
    };
    let t = fit(c, Face::Sans, size, t, r.w);
    c.text(Face::Sans, size, x, r.cy() - size * 0.62, align, col, a, &t)
}

fn btn(c: &mut Canvas, r: R, pal: &Palette, text: &str, on: bool, enabled: bool) {
    let (bg, fg) = if on {
        (pal.accent, pal.lcd_bg)
    } else {
        (pal.inset, pal.text)
    };
    let a = if enabled { 1.0 } else { 0.4 };
    c.rrect(r, 5.0, bg, a);
    c.rrect_stroke(r, 5.0, pal.edge, 0.8, 1.0);
    let size = (r.h * 0.42).clamp(9.0, 13.0);
    text_in(c, r.shrink(5.0), size, Align::Center, fg, a, text);
}

fn tag(c: &mut Canvas, x: f32, y: f32, text: &str, col: Rgb, pal: &Palette) -> f32 {
    let w = c.text_width(Face::Sans, 9.0, text, 0.6) + 12.0;
    let r = R::new(x, y, w, 16.0);
    c.rrect(r, 3.0, col, 0.18);
    c.rrect_stroke(r, 3.0, col, 0.8, 1.0);
    c.text_spaced(
        Face::Sans,
        9.0,
        r.cx(),
        r.cy() - 9.0 * 0.62,
        Align::Center,
        if pal.light { pal.text } else { col },
        1.0,
        text,
        0.6,
    );
    w
}

fn cat_colour(cat: Cat, pal: &Palette) -> Rgb {
    match cat {
        Cat::Channel => pal.accent,
        Cat::CompColour => rgb((214, 150, 70)),
        Cat::Tape => rgb((176, 120, 200)),
        Cat::Bus => rgb((90, 170, 200)),
        Cat::Master => rgb((210, 190, 110)),
        Cat::User => pal.label,
    }
}

fn set_param(shared: &Shared, i: usize, v: f32) {
    shared.edit(i, v, Gesture::Single);
}

/// Open a link in the browser (never in tests).
fn open_url(url: &str) {
    if url.is_empty() || !url.starts_with("https://") {
        return;
    }
    #[cfg(not(test))]
    {
        let _ = std::process::Command::new("xdg-open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(test)]
    {
        *OPENED.lock().unwrap_or_else(|e| e.into_inner()) = url.to_string();
    }
}

#[cfg(test)]
pub static OPENED: Mutex<String> = Mutex::new(String::new());

// ---- A slot ---------------------------------------------------------------------

/// The unit and setting slot `s` names, as the catalog knows them.
pub fn slot_unit(shared: &Shared, s: usize) -> (String, String, Option<Unit>) {
    let (u, set) = engine::wanted(shared, s);
    let (cat, _) = catalog::catalog();
    let unit = cat.unit(&u).cloned();
    (u, set, unit)
}

struct SlotGeo {
    unit: R,
    tags_y: f32,
    prev: R,
    next: R,
    setting: R,
    credit_y: f32,
    link: R,
    info_y: f32,
}

fn slot_geo(r: R) -> SlotGeo {
    SlotGeo {
        unit: R::new(r.x, r.y + 18.0, r.w, 36.0),
        tags_y: r.y + 62.0,
        prev: R::new(r.x, r.y + 86.0, 26.0, 26.0),
        next: R::new(r.right() - 26.0, r.y + 86.0, 26.0, 26.0),
        setting: R::new(r.x + 30.0, r.y + 86.0, r.w - 60.0, 26.0),
        credit_y: r.y + 120.0,
        link: R::new(r.x, r.y + 136.0, r.w, 16.0),
        info_y: r.y + 156.0,
    }
}

/// The setting of `u` slot `s` plays: its index.
fn setting_index(u: &Unit, set: &str) -> usize {
    u.setting(set).map(|(i, _)| i).unwrap_or(0)
}

/// Step slot `s`'s setting by `d` (wrapping). True when it moved.
pub fn step_setting(shared: &Shared, s: usize, d: i32) -> bool {
    let (_, set, unit) = slot_unit(shared, s);
    let Some(u) = unit else {
        return false;
    };
    let n = u.settings.len() as i32;
    if n < 2 {
        return false;
    }
    let i = setting_index(&u, &set) as i32;
    let j = (i + d).rem_euclid(n) as usize;
    shared.set_string(str_set(s), &u.settings[j].id);
    true
}

/// Put `unit` (its first setting) in slot `s`, or empty it.
pub fn choose_unit(shared: &Shared, s: usize, unit: Option<&Unit>) {
    match unit {
        Some(u) => {
            shared.set_string(str_unit(s), &u.id);
            shared.set_string(
                str_set(s),
                u.settings.first().map(|x| x.id.as_str()).unwrap_or(""),
            );
        }
        None => {
            shared.set_string(str_unit(s), "");
            shared.set_string(str_set(s), "");
        }
    }
    engine::bump(shared);
}

fn draw_slot(s: usize, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let g = slot_geo(r);
    let st = shared.scope[sc(s, engine::SL_STATUS)].get();
    let (uid, set, unit) = slot_unit(shared, s);
    let on = shared.get(sp(s, S_ON)) >= 0.5;
    // The number, a lamp and the cost.
    label(
        c,
        r.x + 2.0,
        r.y + 1.0,
        Align::Left,
        pal,
        &format!("SLOT {}", s + 1),
        9.0,
    );
    let lamp = if st == engine::ST_PLAYING && on {
        pal.led
    } else if st == engine::ST_MISSING || st == engine::ST_FAILED {
        pal.warn
    } else {
        pal.led_off
    };
    c.circle(r.x + 52.0, r.y + 6.5, 3.5, lamp, 1.0);
    if st == engine::ST_PLAYING {
        let cpu = shared.scope[sc(s, engine::SL_CPU)].get();
        c.text(
            Face::Mono,
            9.5,
            r.right(),
            r.y,
            Align::Right,
            pal.label,
            0.9,
            &format!("CPU {cpu:.1} %"),
        );
    }
    // The unit: a button that opens the browser.
    let u = g.unit;
    c.rrect(u, 6.0, Rgb::BLACK, 0.32);
    c.rrect_stroke(u, 6.0, pal.edge, 1.0, 1.0);
    let (name, col, alpha) = match &unit {
        Some(x) => (x.name.clone(), pal.text, 1.0),
        None if uid.is_empty() => ("CHOOSE A UNIT".to_string(), pal.label, 0.75),
        None => (
            catalog::UNIT_NAMES
                .iter()
                .find(|(u, _)| *u == uid)
                .map(|(_, n)| n.to_string())
                .unwrap_or_else(|| uid.to_uppercase()),
            pal.warn,
            1.0,
        ),
    };
    text_in(c, u.shrink(10.0), 15.0, Align::Left, col, alpha, &name);
    // A small down mark: it opens a list.
    let (mx, my) = (u.right() - 14.0, u.cy());
    c.polygon(
        &[(mx - 4.0, my - 2.0), (mx + 4.0, my - 2.0), (mx, my + 3.0)],
        pal.label,
        0.9,
    );
    // Tags.
    let mut x = r.x;
    if let Some(un) = &unit {
        // COLOUR ONLY says it for a compressor: no COMP COLOUR beside it.
        if !(un.colour_only && un.cat == Cat::CompColour) {
            x += tag(c, x, g.tags_y, un.cat.name(), cat_colour(un.cat, pal), pal) + 5.0;
        }
        let stereo = un
            .setting(&set)
            .map(|(_, z)| z.stereo())
            .unwrap_or_else(|| un.settings.first().is_some_and(|z| z.stereo()));
        x += tag(
            c,
            x,
            g.tags_y,
            if stereo { "STEREO PAIR" } else { "DUAL MONO" },
            pal.label,
            pal,
        ) + 5.0;
        if un.colour_only {
            tag(c, x, g.tags_y, "COLOUR ONLY", pal.warn, pal);
        }
    }
    // The setting with its arrows.
    let n = unit.as_ref().map(|x| x.settings.len()).unwrap_or(0);
    let i = unit.as_ref().map(|x| setting_index(x, &set)).unwrap_or(0);
    for (b, left) in [(g.prev, true), (g.next, false)] {
        let a = if n > 1 { 1.0 } else { 0.35 };
        c.rrect(b, 5.0, pal.inset, a);
        c.rrect_stroke(b, 5.0, pal.edge, 0.8, 1.0);
        let (cx, cy) = (b.cx(), b.cy());
        let pts = if left {
            [(cx + 3.0, cy - 5.0), (cx + 3.0, cy + 5.0), (cx - 4.0, cy)]
        } else {
            [(cx - 3.0, cy - 5.0), (cx - 3.0, cy + 5.0), (cx + 4.0, cy)]
        };
        c.polygon(&pts, pal.text, a);
    }
    let sr = g.setting;
    c.rrect(sr, 5.0, pal.lcd_bg, 1.0);
    let set_name = unit
        .as_ref()
        .and_then(|x| x.settings.get(i))
        .map(|z| z.name.clone())
        .unwrap_or_else(|| "-".into());
    text_in(
        c,
        R::new(sr.x + 6.0, sr.y, sr.w - 40.0, sr.h),
        11.0,
        Align::Left,
        pal.lcd_on,
        1.0,
        &set_name,
    );
    if n > 0 {
        c.text(
            Face::Mono,
            9.5,
            sr.right() - 5.0,
            sr.cy() - 6.0,
            Align::Right,
            pal.lcd_dim,
            1.0,
            &format!("{}/{n}", i + 1),
        );
    }
    // The credit and the link.
    if let Some(un) = &unit {
        let z = un.settings.get(i);
        let creator = z.map(|z| z.creator.as_str()).unwrap_or("");
        let lic = catalog::license_text(z.map(|z| z.license.as_str()).unwrap_or(""));
        let line = if lic.is_empty() {
            format!("by {creator}")
        } else {
            format!("by {creator}, {lic}")
        };
        text_in(
            c,
            R::new(r.x, g.credit_y, r.w, 14.0),
            10.0,
            Align::Left,
            pal.label,
            1.0,
            &line,
        );
        let url = z.map(|z| z.url.as_str()).unwrap_or("");
        if !url.is_empty() {
            let short = url
                .trim_start_matches("https://")
                .trim_start_matches("www.");
            let w = text_in(c, g.link, 10.0, Align::Left, pal.accent, 1.0, short);
            c.line(
                g.link.x,
                g.link.bottom() - 1.0,
                g.link.x + w.min(g.link.w),
                g.link.bottom() - 1.0,
                pal.accent,
                0.6,
                1.0,
            );
        }
    }
    // Status and numbers.
    let info = if st == engine::ST_MISSING || (unit.is_none() && !uid.is_empty()) {
        match catalog::known_pack(&uid) {
            Some(p) => format!("NOT INSTALLED: pack {p}"),
            None => "NOT INSTALLED HERE".to_string(),
        }
    } else if st == engine::ST_FAILED {
        "THE CAPTURE DOES NOT LOAD".into()
    } else if st == engine::ST_LOADING {
        "LOADING...".into()
    } else if st == engine::ST_PLAYING {
        let cal = shared.scope[sc(s, engine::SL_CALIB)].get();
        let lat = shared.scope[sc(s, engine::SL_LATENCY)].get();
        let auto = shared.get(AUTO_GAIN) >= 0.5;
        let mut t = if auto {
            format!("LEVEL {cal:+.1} dB")
        } else {
            "LEVEL AS CAPTURED".to_string()
        };
        let dbu = shared.scope[sc(s, engine::SL_DBU)].get();
        if dbu.is_finite() {
            t.push_str(&format!("  0 dBFS = {dbu:+.0} dBu"));
        }
        if lat >= 1.0 {
            t.push_str(&format!("  LAT {lat:.0}"));
        }
        if !on {
            t = format!("BYPASSED  {t}");
        }
        t
    } else {
        "EMPTY: A WIRE".into()
    };
    let col = if st == engine::ST_MISSING || st == engine::ST_FAILED {
        pal.warn
    } else {
        pal.label
    };
    text_in(
        c,
        R::new(r.x, g.info_y, r.w, 14.0),
        9.5,
        Align::Left,
        col,
        1.0,
        &info,
    );
}

fn slot_mouse(s: usize, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let g = slot_geo(r);
    match ev {
        MouseEvent::Down { button, .. } => {
            if g.unit.contains(x, y) {
                if button == 3 {
                    choose_unit(shared, s, None);
                } else {
                    open_browser(shared, s);
                }
                return true;
            }
            if g.prev.contains(x, y) {
                return step_setting(shared, s, -1) || true;
            }
            if g.next.contains(x, y) || (button == 1 && g.setting.contains(x, y)) {
                return step_setting(shared, s, 1) || true;
            }
            if g.link.contains(x, y) {
                let (_, set, unit) = slot_unit(shared, s);
                if let Some(u) = unit {
                    let i = setting_index(&u, &set);
                    if let Some(z) = u.settings.get(i) {
                        open_url(&z.url);
                    }
                }
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            if g.setting.grow(4.0).contains(x, y) || g.unit.contains(x, y) {
                step_setting(shared, s, if dy > 0.0 { -1 } else { 1 });
                return true;
            }
            false
        }
        _ => false,
    }
}

// ---- The rack's strip -----------------------------------------------------------

fn meter(c: &mut Canvas, r: R, v: f32, pal: &Palette) {
    c.rrect(r, 2.0, Rgb::BLACK, 0.4);
    let db = 20.0 * v.max(1e-9).log10();
    let t = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    if t > 0.0 {
        let col = if db > -1.0 {
            pal.warn
        } else if db > -12.0 {
            rgb((210, 190, 110))
        } else {
            pal.led
        };
        c.rrect(R::new(r.x, r.y, r.w * t, r.h), 2.0, col, 0.9);
    }
}

fn draw_global(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    let m = &shared.meters;
    label(c, r.x, r.y + 2.0, Align::Left, pal, "IN", 9.0);
    label(c, r.x, r.y + 30.0, Align::Left, pal, "OUT", 9.0);
    let w = 200.0;
    for ch in 0..2 {
        meter(
            c,
            R::new(r.x + 34.0, r.y + 2.0 + ch as f32 * 9.0, w, 6.0),
            m.in_rms[ch].get(),
            pal,
        );
        meter(
            c,
            R::new(r.x + 34.0, r.y + 30.0 + ch as f32 * 9.0, w, 6.0),
            m.out_rms[ch].get(),
            pal,
        );
    }
    let cpu = shared.scope[engine::SC_CPU].get();
    let lat = shared.scope[engine::SC_LATENCY].get();
    let x = r.x + 252.0;
    c.text(
        Face::Mono,
        10.0,
        x,
        r.y + 1.0,
        Align::Left,
        pal.text,
        1.0,
        &format!("CPU {cpu:.1} %"),
    );
    c.text(
        Face::Mono,
        10.0,
        x,
        r.y + 17.0,
        Align::Left,
        pal.label,
        1.0,
        &format!("LATENCY {lat:.0} SAMPLES"),
    );
    let cmp = shared.get(COMPARE) >= 0.5;
    let matched = shared.scope[engine::SC_MATCH].get();
    let t = if cmp {
        format!("B: DRY, MATCHED {matched:+.1} dB")
    } else {
        "A: RACK  (Ctrl+B: dry)".to_string()
    };
    c.text(
        Face::Mono,
        10.0,
        x,
        r.y + 33.0,
        Align::Left,
        if cmp { pal.warn } else { pal.label },
        1.0,
        &t,
    );
    let (cat, _) = catalog::catalog();
    let installed = cat.units.iter().filter(|u| !u.builtin).count();
    let t = if installed == 0 {
        "NO RACK PACK HERE: NIRU WIRE ONLY".to_string()
    } else {
        format!("{installed} UNITS INSTALLED")
    };
    c.text(
        Face::Mono,
        9.0,
        x,
        r.y + 52.0,
        Align::Left,
        pal.label,
        0.8,
        &t,
    );
}

// ---- The browser -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    All,
    Starred,
    Cat(Cat),
    Tone3000,
}

pub fn tabs() -> Vec<Tab> {
    let mut v = vec![Tab::All, Tab::Starred];
    v.extend(CATS.iter().map(|c| Tab::Cat(*c)));
    v.push(Tab::Tone3000);
    v
}

fn tab_name(t: Tab) -> &'static str {
    match t {
        Tab::All => "ALL",
        Tab::Starred => "STARRED",
        Tab::Cat(c) => c.name(),
        Tab::Tone3000 => "ADD FROM TONE3000",
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Browse {
    pub tab: Tab,
    pub query: String,
    /// The unit id (or tone id on TONE3000) the keys are on.
    pub sel: Option<String>,
    pub hover: Option<usize>,
    pub scroll: usize,
}

static BROWSE: Mutex<Browse> = Mutex::new(Browse {
    tab: Tab::All,
    query: String::new(),
    sel: None,
    hover: None,
    scroll: 0,
});

fn browse() -> std::sync::MutexGuard<'static, Browse> {
    BROWSE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Open the browser for slot `s`, on the slot's unit.
pub fn open_browser(shared: &Shared, s: usize) {
    let (uid, _, unit) = slot_unit(shared, s);
    let mut b = browse();
    b.query.clear();
    b.scroll = 0;
    b.hover = None;
    b.tab = Tab::All;
    b.sel = (!uid.is_empty()).then_some(uid);
    let _ = unit;
    drop(b);
    shared.scope[SC_BROWSE].set(s as f32 + 1.0);
    engine::bump(shared);
}

/// Pictures: the browser's tab and search.
pub fn preview_browser(tab: Tab, query: &str) {
    let mut b = browse();
    b.tab = tab;
    b.query = query.to_string();
    b.scroll = 0;
    b.hover = None;
}

pub fn close_browser(shared: &Shared) {
    shared.scope[SC_BROWSE].set(0.0);
    engine::bump(shared);
}

fn browser_slot(shared: &Shared) -> Option<usize> {
    let v = shared.scope[SC_BROWSE].get();
    (v >= 1.0).then(|| (v as usize - 1).min(SLOTS - 1))
}

fn matches(u: &Unit, words: &[String]) -> bool {
    let hay = format!(
        "{} {} {} {} {}",
        u.name,
        u.title,
        u.creator(),
        u.cat.name(),
        u.settings
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    )
    .to_lowercase();
    words.iter().all(|w| hay.contains(w.as_str()))
}

/// The units the browser lists now.
pub fn listed(b: &Browse) -> Vec<Unit> {
    let (cat, _) = catalog::catalog();
    let words: Vec<String> = b
        .query
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect();
    let favs = catalog::favourites();
    cat.units
        .iter()
        .filter(|u| match b.tab {
            Tab::All => true,
            Tab::Starred => favs.contains(&u.id),
            Tab::Cat(c) => u.cat == c,
            Tab::Tone3000 => false,
        })
        .filter(|u| matches(u, &words))
        .cloned()
        .collect()
}

struct BrGeo {
    tabs: R,
    search: R,
    empty_btn: R,
    close_btn: R,
    list: R,
    detail: R,
}

const ROW_H: f32 = 24.0;
const TAB_H: f32 = 30.0;

fn br_geo(r: R) -> BrGeo {
    BrGeo {
        tabs: R::new(r.x + 10.0, r.y + 46.0, 176.0, r.h - 56.0),
        search: R::new(r.x + 196.0, r.y + 10.0, 470.0, 28.0),
        empty_btn: R::new(r.right() - 230.0, r.y + 10.0, 110.0, 28.0),
        close_btn: R::new(r.right() - 110.0, r.y + 10.0, 100.0, 28.0),
        list: R::new(r.x + 196.0, r.y + 46.0, r.w - 206.0, r.h - 150.0),
        detail: R::new(r.x + 196.0, r.bottom() - 98.0, r.w - 206.0, 88.0),
    }
}

fn tab_rect(g: &BrGeo, i: usize, n: usize) -> R {
    let y = if i + 1 == n {
        // TONE3000 at the bottom, apart from the categories.
        g.tabs.bottom() - TAB_H
    } else {
        g.tabs.y + i as f32 * TAB_H
    };
    R::new(g.tabs.x, y, g.tabs.w, TAB_H - 4.0)
}

fn visible_rows(g: &BrGeo) -> usize {
    ((g.list.h - 4.0) / ROW_H).floor().max(1.0) as usize
}

fn row_rect(g: &BrGeo, k: usize) -> R {
    R::new(
        g.list.x + 2.0,
        g.list.y + 2.0 + k as f32 * ROW_H,
        g.list.w - 4.0,
        ROW_H - 2.0,
    )
}

fn search_field(c: &mut Canvas, r: R, query: &str, hint: &str, pal: &Palette) {
    c.rrect(r, 5.0, Rgb::BLACK, 0.28);
    c.rrect_stroke(r, 5.0, pal.accent, 0.8, 1.0);
    let (mx, my) = (r.x + 13.0, r.cy() - 1.0);
    c.ring(mx, my, 4.0, pal.label, 0.9, 1.3);
    c.line(mx + 3.0, my + 3.0, mx + 6.5, my + 6.5, pal.label, 0.9, 1.5);
    let tx = r.x + 26.0;
    let w = if query.is_empty() {
        c.text(
            Face::Sans,
            11.0,
            tx,
            r.cy() - 7.0,
            Align::Left,
            pal.label,
            0.6,
            hint,
        );
        0.0
    } else {
        let q = fit(c, Face::Sans, 11.5, query, r.w - 50.0);
        c.text(
            Face::Sans,
            11.5,
            tx,
            r.cy() - 7.0,
            Align::Left,
            pal.text,
            1.0,
            &q,
        )
    };
    let cx = if query.is_empty() {
        tx - 2.0
    } else {
        tx + w + 2.0
    };
    c.line(cx, r.y + 7.0, cx, r.bottom() - 7.0, pal.accent, 0.9, 1.2);
}

fn star(c: &mut Canvas, cx: f32, cy: f32, rad: f32, col: Rgb, filled: bool) {
    let mut pts = Vec::new();
    for k in 0..10 {
        let a = std::f32::consts::PI * (k as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
        let rr = if k % 2 == 0 { rad } else { rad * 0.45 };
        pts.push((cx + rr * a.cos(), cy + rr * a.sin()));
    }
    if filled {
        c.polygon(&pts, col, 1.0);
    } else {
        pts.push(pts[0]);
        c.polyline(&pts, col, 0.8, 1.0);
    }
}

fn draw_browser(c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    c.rrect(r, 8.0, pal.chassis, 1.0);
    c.rrect(r, 8.0, pal.inset, 0.9);
    c.rrect_stroke(r, 8.0, pal.edge, 1.0, 1.0);
    let g = br_geo(r);
    let s = browser_slot(shared).unwrap_or(0);
    let b = browse().clone();
    label(
        c,
        r.x + 14.0,
        r.y + 18.0,
        Align::Left,
        pal,
        &format!("SLOT {}: UNIT", s + 1),
        10.0,
    );
    let t3 = b.tab == Tab::Tone3000;
    search_field(
        c,
        g.search,
        &b.query,
        if t3 {
            "Search TONE3000's outboard captures, Enter to search"
        } else {
            "Type to search units, settings, creators"
        },
        pal,
    );
    btn(c, g.empty_btn, pal, "EMPTY SLOT", false, true);
    btn(c, g.close_btn, pal, "CLOSE", false, true);
    // Tabs.
    let all = tabs();
    let n = all.len();
    let (cat, _) = catalog::catalog();
    let favs = catalog::favourites();
    for (i, t) in all.iter().enumerate() {
        let tr = tab_rect(&g, i, n);
        let on = *t == b.tab;
        if on {
            c.rrect(tr, 4.0, pal.accent, 0.22);
            c.rrect(
                R::new(tr.x, tr.y + 4.0, 3.0, tr.h - 8.0),
                1.5,
                pal.accent,
                1.0,
            );
        }
        let count = match t {
            Tab::All => cat.units.len(),
            Tab::Starred => favs.len(),
            Tab::Cat(k) => cat.units.iter().filter(|u| u.cat == *k).count(),
            Tab::Tone3000 => 0,
        };
        text_in(
            c,
            R::new(tr.x + 12.0, tr.y, tr.w - 46.0, tr.h),
            11.0,
            Align::Left,
            if on { pal.text } else { pal.label },
            1.0,
            tab_name(*t),
        );
        if *t != Tab::Tone3000 {
            c.text(
                Face::Mono,
                9.5,
                tr.right() - 8.0,
                tr.cy() - 6.0,
                Align::Right,
                pal.label,
                0.8,
                &count.to_string(),
            );
        }
    }
    c.rrect(g.list, 6.0, Rgb::BLACK, 0.22);
    if t3 {
        draw_t3k(c, &g, &b, pal);
        return;
    }
    let rows = listed(&b);
    let vis = visible_rows(&g);
    let scroll = b.scroll.min(rows.len().saturating_sub(vis));
    let playing = engine::wanted(shared, s).0;
    if rows.is_empty() {
        let t = if cat.units.len() <= 1 {
            "No rack pack on this machine yet: the outboard units come with the pack nirurack-outboard, your own .nam files go in ~/.local/share/nirux-audio/rack/user/"
        } else if b.tab == Tab::Starred {
            "No starred units: click a unit's star"
        } else {
            "Nothing matches"
        };
        let mut y = g.list.y + 30.0;
        for line in wrap(c, 11.0, t, g.list.w - 40.0, 3) {
            c.text(
                Face::Sans,
                11.0,
                g.list.cx(),
                y,
                Align::Center,
                pal.label,
                0.9,
                &line,
            );
            y += 16.0;
        }
    }
    for (k, u) in rows.iter().enumerate().skip(scroll).take(vis) {
        let rr = row_rect(&g, k - scroll);
        let sel = b.sel.as_deref() == Some(u.id.as_str());
        if sel {
            c.rrect(rr, 4.0, pal.accent, 0.25);
        } else if b.hover == Some(k) {
            c.rrect(rr, 4.0, pal.accent, 0.1);
        }
        let fav = favs.contains(&u.id);
        star(
            c,
            rr.x + 12.0,
            rr.cy(),
            6.0,
            if fav { pal.accent } else { pal.label },
            fav,
        );
        let name = if u.id == playing {
            format!("{}  (in this slot)", u.name)
        } else {
            u.name.clone()
        };
        text_in(
            c,
            R::new(rr.x + 26.0, rr.y, 250.0, rr.h),
            12.0,
            Align::Left,
            pal.text,
            1.0,
            &name,
        );
        let mut x = rr.x + 282.0;
        x += tag(c, x, rr.y + 3.0, u.cat.name(), cat_colour(u.cat, pal), pal) + 4.0;
        if u.stereo() {
            x += tag(c, x, rr.y + 3.0, "STEREO", pal.label, pal) + 4.0;
        }
        if u.colour_only {
            x += tag(c, x, rr.y + 3.0, "COLOUR ONLY", pal.warn, pal) + 4.0;
        }
        let settings = format!(
            "{} setting{}",
            u.settings.len(),
            if u.settings.len() == 1 { "" } else { "s" }
        );
        x = x.max(rr.x + 520.0);
        text_in(
            c,
            R::new(x, rr.y, 80.0, rr.h),
            10.0,
            Align::Left,
            pal.label,
            1.0,
            &settings,
        );
        text_in(
            c,
            R::new(x + 84.0, rr.y, rr.right() - x - 90.0, rr.h),
            10.0,
            Align::Left,
            pal.label,
            1.0,
            &format!("by {}", u.creator()),
        );
    }
    // The detail of the unit the keys are on (or the one hovered).
    let focus = b.hover.and_then(|k| rows.get(k)).or_else(|| {
        rows.iter()
            .find(|u| Some(u.id.as_str()) == b.sel.as_deref())
    });
    let d = g.detail;
    c.rrect(d, 6.0, Rgb::BLACK, 0.18);
    if let Some(u) = focus {
        text_in(
            c,
            R::new(d.x + 12.0, d.y + 6.0, d.w - 24.0, 16.0),
            12.0,
            Align::Left,
            pal.text,
            1.0,
            &u.title,
        );
        let lic = catalog::license_text(u.license());
        let src = if u.builtin {
            "built in".to_string()
        } else if u.pack.is_empty() {
            "your own captures".to_string()
        } else {
            format!("pack {}", u.pack)
        };
        let line = format!(
            "by {}{}  ·  {}  ·  {} settings",
            u.creator(),
            if lic.is_empty() {
                String::new()
            } else {
                format!(", {lic}")
            },
            src,
            u.settings.len()
        );
        text_in(
            c,
            R::new(d.x + 12.0, d.y + 26.0, d.w - 24.0, 14.0),
            10.0,
            Align::Left,
            pal.label,
            1.0,
            &line,
        );
        if !u.url().is_empty() {
            let short = u
                .url()
                .trim_start_matches("https://")
                .trim_start_matches("www.");
            text_in(
                c,
                R::new(d.x + 12.0, d.y + 44.0, d.w - 24.0, 14.0),
                10.0,
                Align::Left,
                pal.accent,
                1.0,
                short,
            );
        }
        if u.colour_only {
            text_in(
                c,
                R::new(d.x + 12.0, d.y + 62.0, d.w - 24.0, 14.0),
                10.0,
                Align::Left,
                pal.warn,
                1.0,
                "COLOUR ONLY: a NAM capture keeps a compressor's tone and saturation, not its attack and release",
            );
        }
    } else {
        text_in(
            c,
            R::new(d.x + 12.0, d.y + 8.0, d.w - 24.0, 14.0),
            10.0,
            Align::Left,
            pal.label,
            1.0,
            "Click a unit to load it  ·  the star keeps it under STARRED  ·  Up/Down, Enter  ·  Esc closes",
        );
    }
}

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
    lines.truncate(max);
    lines
}

fn add_rect(rr: R) -> R {
    R::new(rr.right() - 64.0, rr.y + 2.0, 60.0, rr.h - 4.0)
}

fn draw_t3k(c: &mut Canvas, g: &BrGeo, b: &Browse, pal: &Palette) {
    let st = t3k::state();
    let off = match &st.reach {
        t3k::Reach::Off(why) => Some(why.clone()),
        _ => None,
    };
    let d = g.detail;
    c.rrect(d, 6.0, Rgb::BLACK, 0.18);
    if let Some(why) = &off {
        let mut y = g.list.y + 40.0;
        for line in [
            "ADD FROM TONE3000 IS NOT AVAILABLE".to_string(),
            why.clone(),
            "The rack works as before; installed units are under the other tabs.".to_string(),
        ] {
            c.text(
                Face::Sans,
                12.0,
                g.list.cx(),
                y,
                Align::Center,
                pal.label,
                0.85,
                &line,
            );
            y += 20.0;
        }
    } else if st.reach == t3k::Reach::Checking {
        c.text(
            Face::Sans,
            12.0,
            g.list.cx(),
            g.list.y + 40.0,
            Align::Center,
            pal.label,
            0.85,
            "Looking for the TONE3000 helper...",
        );
    }
    let vis = visible_rows(g);
    let scroll = b.scroll.min(st.hits.len().saturating_sub(vis));
    if off.is_none() {
        for (k, hit) in st.hits.iter().enumerate().skip(scroll).take(vis) {
            let rr = row_rect(g, k - scroll);
            if b.hover == Some(k) || b.sel.as_deref() == Some(hit.id.to_string().as_str()) {
                c.rrect(rr, 4.0, pal.accent, 0.12);
            }
            text_in(
                c,
                R::new(rr.x + 10.0, rr.y, 380.0, rr.h),
                12.0,
                Align::Left,
                pal.text,
                1.0,
                &hit.title,
            );
            let lic = catalog::license_text(&hit.license);
            text_in(
                c,
                R::new(rr.x + 400.0, rr.y, rr.w - 480.0, rr.h),
                10.0,
                Align::Left,
                pal.label,
                1.0,
                &format!("by {}, {lic}, {} downloads", hit.creator, hit.downloads),
            );
            let running = st.running.contains(&hit.id);
            btn(
                c,
                add_rect(rr),
                pal,
                if running { "..." } else { "ADD" },
                false,
                !running,
            );
        }
    }
    let note = if off.is_some() {
        String::new()
    } else if st.note.is_empty() {
        "Type the gear (1176, Pultec, tape, Neve) and press Enter. ADD fetches that tone's captures to the pack nirurack-user (only what you add, for your own use) and lists it under USER.".to_string()
    } else {
        st.note.clone()
    };
    let mut y = d.y + 8.0;
    for line in wrap(c, 10.0, &note, d.w - 24.0, 3) {
        c.text(
            Face::Sans,
            10.0,
            d.x + 12.0,
            y,
            Align::Left,
            pal.label,
            1.0,
            &line,
        );
        y += 15.0;
    }
    c.text(
        Face::Sans,
        9.0,
        d.x + 12.0,
        d.bottom() - 18.0,
        Align::Left,
        pal.label,
        0.7,
        "TONE3000's terms: captures are for your own music, never shared on. Credit the creators.",
    );
}

fn browser_mouse(ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    let g = br_geo(r);
    let Some(s) = browser_slot(shared) else {
        return false;
    };
    let mut b = browse();
    let t3 = b.tab == Tab::Tone3000;
    let n_rows = if t3 {
        t3k::state().hits.len()
    } else {
        listed(&b).len()
    };
    let vis = visible_rows(&g);
    let row_at = |b: &Browse, x: f32, y: f32| -> Option<usize> {
        if !g.list.contains(x, y) {
            return None;
        }
        let k = ((y - g.list.y - 2.0) / ROW_H).floor();
        if k < 0.0 {
            return None;
        }
        let i = k as usize + b.scroll.min(n_rows.saturating_sub(vis));
        (i < n_rows && (k as usize) < vis).then_some(i)
    };
    match ev {
        MouseEvent::Move => {
            let h = row_at(&b, x, y);
            if h != b.hover {
                b.hover = h;
                return true;
            }
            false
        }
        MouseEvent::Wheel { dy, .. } => {
            if g.list.contains(x, y) {
                let max = n_rows.saturating_sub(vis) as i64;
                b.scroll = ((b.scroll.min(max as usize) as i64) - 3 * dy.signum() as i64)
                    .clamp(0, max) as usize;
                b.hover = None;
                return true;
            }
            false
        }
        MouseEvent::Down { button, .. } => {
            if g.close_btn.contains(x, y) {
                drop(b);
                close_browser(shared);
                return true;
            }
            if g.empty_btn.contains(x, y) {
                drop(b);
                choose_unit(shared, s, None);
                close_browser(shared);
                return true;
            }
            if g.search.contains(x, y) {
                if !b.query.is_empty() && x > g.search.right() - 24.0 {
                    b.query.clear();
                    b.scroll = 0;
                }
                return true;
            }
            let all = tabs();
            for (i, t) in all.iter().enumerate() {
                if tab_rect(&g, i, all.len()).contains(x, y) {
                    b.tab = *t;
                    b.scroll = 0;
                    b.hover = None;
                    if *t == Tab::Tone3000 {
                        drop(b);
                        t3k::check(true);
                    }
                    return true;
                }
            }
            let Some(i) = row_at(&b, x, y) else {
                return true; // the modal browser takes every click
            };
            if t3 {
                let st = t3k::state();
                let Some(hit) = st.hits.get(i).cloned() else {
                    return true;
                };
                b.sel = Some(hit.id.to_string());
                let rr = row_rect(&g, i - b.scroll.min(n_rows.saturating_sub(vis)));
                if add_rect(rr).contains(x, y) && !st.running.contains(&hit.id) {
                    drop(b);
                    if let Err(e) = t3k::request(&hit, t3k::guess_category(&hit.title)) {
                        shared.set_status(&e);
                    }
                }
                return true;
            }
            let rows = listed(&b);
            let Some(u) = rows.get(i) else {
                return true;
            };
            let rr = row_rect(&g, i - b.scroll.min(n_rows.saturating_sub(vis)));
            if button == 3 || x < rr.x + 24.0 {
                catalog::toggle_favourite(&u.id);
                return true;
            }
            b.sel = Some(u.id.clone());
            let u = u.clone();
            drop(b);
            choose_unit(shared, s, Some(&u));
            close_browser(shared);
            true
        }
        _ => true,
    }
}

/// Keys: Ctrl+B is Compare everywhere; the rest only while the browser is
/// open.
pub fn key(ev: &niruaudio::gui::keys::KeyEvent, shared: &Shared) -> bool {
    use niruaudio::gui::keys::Key;
    if ev.ctrl_letter('b') {
        let on = shared.get(COMPARE) >= 0.5;
        set_param(shared, COMPARE, if on { 0.0 } else { 1.0 });
        return true;
    }
    let Some(s) = browser_slot(shared) else {
        return false;
    };
    let mut b = browse();
    if let Some(p) = &ev.paste {
        b.query.push_str(p.lines().next().unwrap_or(""));
        b.scroll = 0;
        return true;
    }
    if ev.ctrl || ev.alt {
        return false;
    }
    let t3 = b.tab == Tab::Tone3000;
    let ids: Vec<String> = if t3 {
        t3k::state().hits.iter().map(|h| h.id.to_string()).collect()
    } else {
        listed(&b).into_iter().map(|u| u.id).collect()
    };
    let at = b.sel.as_ref().and_then(|x| ids.iter().position(|i| i == x));
    let vis = visible_rows(&br_geo(R_BROWSER));
    let go = |b: &mut Browse, pos: usize| {
        if let Some(id) = ids.get(pos) {
            b.sel = Some(id.clone());
            if pos < b.scroll {
                b.scroll = pos;
            } else if pos >= b.scroll + vis {
                b.scroll = pos + 1 - vis;
            }
        }
    };
    match ev.key {
        Some(Key::Escape) => {
            if b.query.is_empty() {
                drop(b);
                close_browser(shared);
            } else {
                b.query.clear();
                b.scroll = 0;
            }
            true
        }
        Some(Key::Down) => {
            let p = at
                .map(|a| (a + 1).min(ids.len().saturating_sub(1)))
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
                .map(|a| (a + 10).min(ids.len().saturating_sub(1)))
                .unwrap_or(0);
            go(&mut b, p);
            true
        }
        Some(Key::PageUp) => {
            let p = at.map(|a| a.saturating_sub(10)).unwrap_or(0);
            go(&mut b, p);
            true
        }
        Some(Key::Enter) => {
            if t3 {
                let q = b.query.clone();
                drop(b);
                t3k::check(false);
                t3k::search(&q);
                return true;
            }
            let pick = at.or((!ids.is_empty()).then_some(0));
            if let Some(p) = pick {
                let rows = listed(&b);
                drop(b);
                if let Some(u) = rows.get(p) {
                    choose_unit(shared, s, Some(u));
                    close_browser(shared);
                }
            }
            true
        }
        Some(Key::Backspace) => {
            b.query.pop();
            b.scroll = 0;
            true
        }
        Some(_) => false,
        None => match &ev.text {
            Some(t) if !t.chars().any(char::is_control) => {
                b.query.push_str(t);
                b.scroll = 0;
                if !t3 {
                    b.sel = None;
                }
                true
            }
            _ => false,
        },
    }
}

// ---- Dispatch --------------------------------------------------------------------

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    match id {
        D_GLOBAL => draw_global(c, rect, shared, pal),
        D_BROWSER => draw_browser(c, rect, shared, pal),
        id if (id as usize) < SLOTS => draw_slot(id as usize, c, rect, shared, pal),
        _ => {}
    }
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    hash_f(&mut h, shared.scope[SC_GEN].get());
    let (_, cat_gen) = catalog::catalog();
    cat_gen.hash(&mut h);
    shared
        .strings_gen
        .load(std::sync::atomic::Ordering::Acquire)
        .hash(&mut h);
    match id {
        D_GLOBAL => {
            let m = &shared.meters;
            for ch in 0..2 {
                ((m.in_rms[ch].get().max(1e-9).log10() * 40.0) as i32).hash(&mut h);
                ((m.out_rms[ch].get().max(1e-9).log10() * 40.0) as i32).hash(&mut h);
            }
            ((shared.scope[engine::SC_CPU].get() * 10.0) as i32).hash(&mut h);
            ((shared.scope[engine::SC_MATCH].get() * 10.0) as i32).hash(&mut h);
            hash_f(&mut h, shared.scope[engine::SC_LATENCY].get());
            hash_f(&mut h, shared.get(COMPARE));
        }
        D_BROWSER => {
            browse().hash(&mut h);
            t3k::state().gen.hash(&mut h);
            catalog::favourites().hash(&mut h);
        }
        id if (id as usize) < SLOTS => {
            let s = id as usize;
            for k in 0..engine::SC_PER {
                let v = shared.scope[sc(s, k)].get();
                if k == engine::SL_CPU {
                    ((v * 10.0) as i32).hash(&mut h);
                } else {
                    hash_f(&mut h, v);
                }
            }
            hash_f(&mut h, shared.get(sp(s, S_ON)));
            hash_f(&mut h, shared.get(AUTO_GAIN));
        }
        _ => {}
    }
    h.finish()
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let (x, y) = (rect.x + x, rect.y + y);
    match id {
        D_BROWSER => browser_mouse(ev, x, y, rect, shared),
        id if (id as usize) < SLOTS => slot_mouse(id as usize, ev, x, y, rect, shared),
        _ => false,
    }
}

pub fn help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let (x, y) = (rect.x + x, rect.y + y);
    if (id as usize) < SLOTS {
        let s = id as usize;
        let g = slot_geo(rect);
        if g.unit.contains(x, y) {
            return Some("Click: choose a unit. Right click: empty the slot".into());
        }
        if g.prev.contains(x, y) || g.next.contains(x, y) || g.setting.contains(x, y) {
            let (_, set, unit) = slot_unit(shared, s);
            let name = unit
                .as_ref()
                .and_then(|u| u.settings.get(setting_index(u, &set)))
                .map(|z| z.name.clone())
                .unwrap_or_default();
            return Some(format!(
                "{name} (arrows or the wheel: the captured settings)"
            ));
        }
        if g.link.contains(x, y) {
            return Some("Open the capture's page on TONE3000".into());
        }
    }
    if id == D_GLOBAL {
        return Some("Ctrl+B: hear the dry signal at the rack's level".into());
    }
    None
}

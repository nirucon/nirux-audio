//! The Mix view (F3): a strip per track (trim, instrument and effect
//! slots, sends with pre and post, pan, fader, meter, mute, solo, phase),
//! the busses after the tracks, and the master with loudness, true peak,
//! the limiter and Export. See docs/NIRUDAW-DESIGN.md, 8.
use super::app::{PanelKind, Req, Reqs};
use super::view::*;
use super::widgets::{self as w, Glyph};
use crate::ipc::ToEngine;
use crate::model::*;
use crate::ops::{MasterField, Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::Rgb;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

const SLOT_H: f32 = 19.0;
const SLOTS: usize = 5;
const SEND_H: f32 = 21.0;
const SENDS: usize = 3;
const MASTER_W: f32 = 168.0;
/// The Mix header (the look buttons).
const HEADER_H: f32 = 26.0;

/// The Mix view's look: everything per strip, narrow strips for many
/// tracks, or a vintage desk (`console`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MixMode {
    #[default]
    Default,
    Compact,
    Console,
}

impl MixMode {
    pub const ALL: [MixMode; 3] = [MixMode::Default, MixMode::Compact, MixMode::Console];

    pub fn name(self) -> &'static str {
        match self {
            MixMode::Default => "DEFAULT",
            MixMode::Compact => "COMPACT",
            MixMode::Console => "CONSOLE",
        }
    }

    pub fn next(self, back: bool) -> MixMode {
        let i = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        Self::ALL[(i + if back { 2 } else { 1 }) % 3]
    }
}

/// The parameter a plugin's macro knob in the Mix turns: its first
/// controller knob, else its mix, amount or drive (continuous ones only).
pub fn macro_param(e: &crate::plugins::Entry) -> Option<usize> {
    let float = |i: usize| {
        e.params.get(i).is_some_and(|p| {
            matches!(p.kind, niruaudio::param::Kind::Float { .. }) && p.automatable
        })
    };
    if let Some(k) = e.hw_knobs.first() {
        if float(k.param) {
            return Some(k.param);
        }
    }
    ["mix", "amount", "drive", "wet", "depth", "size", "tone"]
        .iter()
        .filter_map(|k| e.param(k))
        .find(|&i| float(i))
}

// 1.6.2 folders
/// A folder strip's open/close arrow (top right of the strip).
fn fold_r(g: &StripG) -> R {
    R::new(g.all.right() - 18.0, g.all.y + 7.0, 15.0, 15.0)
}

/// A folder's strip: its arrow and a band in its colour along the top;
/// a track in a folder: the folder's colour along its top edge, so the
/// strips of one folder read as one block.
fn fold_mark(c: &mut Canvas, g: &StripG, t: &Track, ctx: &Ctx) {
    let pal = ctx.pal;
    let a = g.all;
    if let Some(f) = t.x.parent.and_then(|f| ctx.project.track(f)) {
        let col = w::track_color(f.color, pal);
        c.rect(R::new(a.x - 2.0, a.y - 3.0, a.w + 4.0, 2.0), col, 0.9);
    }
    if t.x.folder {
        let col = w::track_color(t.color, pal);
        c.rect(R::new(a.x - 2.0, a.y - 3.0, a.w + 4.0, 2.0), col, 1.0);
        let r = fold_r(g);
        c.rrect(r, 3.0, Rgb::BLACK, 0.35);
        super::folders_ui::arrow(c, r.cx(), r.cy(), !t.x.mix_closed, pal.text);
        if t.x.mix_closed {
            // How many strips it holds, under the arrow.
            let n = ctx.project.descendants(t.id).len();
            c.text(
                Face::Sans,
                7.5,
                r.cx(),
                r.bottom() + 1.0,
                Align::Center,
                pal.label,
                1.0,
                &format!("+{n}"),
            );
        }
    }
}

/// 1.17 mix: GAIN STAGE from the averages heard while playing (one undo
/// step), or what it needs first.
pub fn gain_stage(p: &Project, out: &mut Vec<Action>) {
    match crate::mixlevel::stage_op(p, &super::mixlook::long_avg) {
        Some((op, n)) => {
            out.push(Action::Op(op));
            out.push(Action::Say(format!(
                "GAIN STAGE: {n} channel trim{} set for about {:.0} dBFS on average (Ctrl+Z undoes)",
                if n == 1 { "" } else { "s" },
                crate::mixlevel::STAGE_DB
            )));
            super::mixlook::reset_avg();
        }
        None => out.push(Action::Say(
            "GAIN STAGE: play the song for a few seconds first (or the trims are already near -18 dBFS)"
                .into(),
        )),
    }
    out.push(Action::Redraw);
}

/// Where a strip's controls are.
#[derive(Clone, Copy, Debug, Default)]
struct StripG {
    all: R,
    name: R,
    trim: R,
    slots: R,
    sends: R,
    pan: R,
    fader: R,
    meter: R,
    db: R,
    mute: R,
    solo: R,
    phase: R,
    /// 1.6.5 ui: COMPACT's FX chip (how many inserts; click: the list).
    fx: R,
}

fn strip_geo(x: f32, wd: f32, r: R) -> StripG {
    let all = R::new(x, r.y + 4.0, wd - 4.0, r.h - 8.0);
    let ix = all.x + 6.0;
    let iw = all.w - 12.0;
    let mut y = all.y + 4.0;
    let name = R::new(all.x, all.y, all.w, 24.0);
    y += 26.0;
    let trim = R::new(ix, y, iw, 34.0);
    y += 38.0;
    let slots = R::new(ix, y, iw, SLOT_H * (SLOTS as f32 + 1.0));
    y += slots.h + 6.0;
    let sends = R::new(ix, y, iw, 12.0 + SEND_H * (SENDS as f32 + 1.0));
    y += sends.h + 4.0;
    let pan = R::new(ix, y, iw, 36.0);
    y += 40.0;
    let bottom = all.bottom() - 4.0;
    let buttons_y = bottom - 20.0;
    let db = R::new(ix, buttons_y - 18.0, iw, 14.0);
    let fh = (db.y - 4.0 - y).max(60.0);
    let fw = (iw * 0.55).min(80.0);
    let mw = (iw * 0.1).clamp(12.0, 18.0).round();
    let fx = (ix + 2.0)
        .max(ix + (iw - fw - 6.0 - mw) * 0.5 - 6.0)
        .round();
    let fader = R::new(fx, y, fw, fh);
    let meter = R::new(fader.right() + 6.0, y + 8.0, mw, fh - 16.0);
    let bw = (iw - 8.0) / 3.0;
    let mute = R::new(ix, buttons_y, bw, 18.0);
    let solo = R::new(ix + bw + 4.0, buttons_y, bw, 18.0);
    let phase = R::new(ix + 2.0 * (bw + 4.0), buttons_y, bw, 18.0);
    StripG {
        all,
        name,
        trim,
        slots,
        sends,
        pan,
        fader,
        meter,
        db,
        mute,
        solo,
        phase,
        fx: R::default(),
    }
}

/// 1.6.3 rec: the middle of a COMPACT strip's tag row (BUS, G, V1), clear
/// of the name above and of the fader scale's top label below.
const COMPACT_TAG_Y: f32 = 26.0;

/// A narrow strip: name, fader, meter, mute and solo.
fn compact_geo(x: f32, wd: f32, r: R) -> StripG {
    let all = R::new(x, r.y + 4.0, wd - 3.0, r.h - 8.0);
    let name = R::new(all.x, all.y, all.w, 22.0);
    let bottom = all.bottom() - 4.0;
    let buttons_y = bottom - 18.0;
    let db = R::new(all.x + 2.0, buttons_y - 16.0, all.w - 4.0, 12.0);
    // 1.6.5 ui: the FX chip over the level.
    let fx = R::new(all.x + 3.0, db.y - 17.0, all.w - 6.0, 14.0);
    // 1.6.6 mix: the insert chips over the FX chip, when the strip is
    // tall enough (the same on every strip, so the faders line up).
    let rows = compact_chip_rows(all.h);
    let slots = R::new(
        all.x + 3.0,
        fx.y - 3.0 - rows as f32 * CHIP_H,
        all.w - 6.0,
        rows as f32 * CHIP_H,
    );
    // 1.6.1 int: a row for the BUS, group and VCA tags (y + 22 to 34)
    // above the fader, so they no longer sit on its scale.
    let y = all.y + 40.0;
    let fh = (slots.y - 4.0 - y).max(60.0);
    let mw = 8.0;
    let fader = R::new(all.x + 2.0, y, all.w - mw - 8.0, fh);
    let meter = R::new(fader.right() + 2.0, y + 8.0, mw, fh - 16.0);
    let bw = (all.w - 6.0) / 2.0;
    StripG {
        all,
        name,
        fader,
        meter,
        db,
        mute: R::new(all.x + 2.0, buttons_y, bw, 16.0),
        solo: R::new(all.x + 4.0 + bw, buttons_y, bw, 16.0),
        fx,
        slots,
        ..StripG::default()
    }
}

// 1.6.6 mix
/// How many insert chips a COMPACT strip this high shows (none on a very
/// short one, where the fader needs the room).
fn compact_chip_rows(h: f32) -> usize {
    if h >= 560.0 {
        COMPACT_CHIPS
    } else if h >= 440.0 {
        3
    } else if h >= 340.0 {
        2
    } else {
        0
    }
}

// 1.6.3 edmix
/// The free room right of the last channel: one bay with the TRACK and
/// BUS buttons at its top. (Up to 1.6.2 it was a row of blanking plates
/// the width of a channel, which read as broken, empty channels.) The
/// buttons show when the bay is wide enough for them.
pub(super) fn free_bay_buttons(bay: R, top: f32) -> Option<(R, R)> {
    if bay.w < 60.0 || bay.h < 120.0 {
        return None;
    }
    let w = (bay.w - 16.0).min(132.0);
    let x = bay.cx() - w * 0.5;
    let t = R::new(x.round(), top.round(), w.round(), 24.0);
    let b = R::new(t.x, t.bottom() + 6.0, t.w, 24.0);
    Some((t, b))
}

/// What + TRACK (`bus`: false) or + BUS in the free bay does: the new
/// track panel (N), or a new bus at the end (Ctrl+B).
pub(super) fn free_bay_act(bus: bool, ctx: &Ctx, reqs: &Reqs, out: &mut Vec<Action>) {
    if bus {
        let n = ctx
            .project
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Bus)
            .count()
            + 1;
        out.push(Action::Op(Op::AddTrack {
            kind: TrackKind::Bus,
            name: format!("BUS {n}"),
            plugin: None,
            index: None,
        }));
    } else {
        reqs.borrow_mut().push(Req::Open(PanelKind::NewTrack));
    }
    out.push(Action::Redraw);
}

/// The free bay's quiet plate (no vents: they read as menu marks).
fn free_plate(c: &mut Canvas, r: R, pal: &niruaudio::gui::theme::Palette) {
    if r.w < 8.0 || r.h < 40.0 {
        return;
    }
    c.rrect(r, 3.0, pal.chassis_lo.mix(Rgb::BLACK, 0.12), 1.0);
    c.rrect_stroke(r, 3.0, pal.edge, 0.35, 1.0);
    c.rect(
        R::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, 1.0),
        Rgb::WHITE,
        0.04,
    );
}

/// The Mix header's info items joined.
fn join_info<'a>(items: impl Iterator<Item = &'a str>) -> String {
    items.collect::<Vec<_>>().join("   ·   ")
}

/// The info that fits `room` (1.6.3 edmix): items leave lowest priority
/// first; the last one left is cut with an ellipsis. True: something was
/// left out or cut.
pub(super) fn fit_info(c: &mut Canvas, items: &[(u8, String)], room: f32) -> (String, bool) {
    let mut keep: Vec<&(u8, String)> = items.iter().collect();
    loop {
        let t = join_info(keep.iter().map(|i| i.1.as_str()));
        if c.text_width(Face::Sans, 9.0, &t, 0.0) <= room {
            return (t, keep.len() < items.len());
        }
        if keep.len() <= 1 {
            return (w::fit(c, Face::Sans, 9.0, room, &t), true);
        }
        let low = keep
            .iter()
            .enumerate()
            .min_by_key(|(_, i)| i.0)
            .map(|(k, _)| k)
            .unwrap_or(0);
        keep.remove(low);
    }
}

/// The master strip's extra places.
#[derive(Clone, Copy, Debug, Default)]
struct MasterG {
    all: R,
    lcd: R,
    limiter: R,
    ceiling: R,
    heat: R,
    heat_ab: R,
    slots: R,
    fader: R,
    meter: R,
    db: R,
    export: R,
    // 1.8.0 master
    /// MASTER...: the master presets.
    presets: R,
}

fn master_geo(x: f32, r: R) -> MasterG {
    let all = R::new(x, r.y + 4.0, MASTER_W - 6.0, r.h - 8.0);
    let ix = all.x + 8.0;
    let iw = all.w - 16.0;
    let mut y = all.y + 30.0;
    let lcd = R::new(ix, y, iw, 78.0);
    y += 84.0;
    let limiter = R::new(ix, y, 58.0, 22.0);
    let ceiling = R::new(ix + 64.0, y - 4.0, iw - 64.0, 34.0);
    y += 38.0;
    let heat = R::new(ix, y, iw - 34.0, 30.0);
    let heat_ab = R::new(ix + iw - 30.0, y + 6.0, 30.0, 18.0);
    y += 36.0;
    let slots = R::new(ix, y, iw, SLOT_H * 4.0);
    y += slots.h + 8.0;
    // 1.8.0 master: MASTER... beside EXPORT.
    let half = (iw - 6.0) * 0.5;
    let presets = R::new(ix, all.bottom() - 30.0, half, 24.0);
    let export = R::new(ix + half + 6.0, all.bottom() - 30.0, half, 24.0);
    let db = R::new(ix, export.y - 20.0, iw, 14.0);
    let fh = (db.y - 4.0 - y).max(60.0);
    let fader = R::new(ix + 4.0, y, iw * 0.45, fh);
    let meter = R::new(fader.right() + 10.0, y + 8.0, 22.0, fh - 16.0);
    MasterG {
        all,
        lcd,
        limiter,
        ceiling,
        heat,
        heat_ab,
        slots,
        fader,
        meter,
        db,
        export,
        presets,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum KnobWhat {
    Trim,
    Pan,
    Send(usize),
    Ceiling,
}

#[derive(Clone, Debug, PartialEq)]
enum MixDrag {
    Knob {
        track: u32,
        what: KnobWhat,
        y0: f32,
        v0: f32,
    },
    /// Track 0: the master.
    Fader {
        track: u32,
        y0: f32,
        p0: f32,
    },
    Slot {
        id: u32,
        from: usize,
        to: usize,
        y0: f32,
    },
    /// 1.11.0 nav: the scroll bar's thumb, held `grab` px from its start.
    Bar {
        grab: f32,
    },
    /// A plugin's macro knob (parameter `i` of slot `slot`).
    Macro {
        slot: u32,
        i: usize,
        y0: f32,
        n0: f32,
    },
    Heat {
        y0: f32,
        v0: f32,
    },
    // 1.8.0 master
    /// A master character's AMOUNT (its index in `Master::look`).
    Amount {
        index: usize,
        y0: f32,
        v0: f32,
    },
}

/// The engine's name for a control a hand holds (`ToEngine::Touch`).
fn touch_param(d: &MixDrag) -> Option<String> {
    match d {
        // Track 0 is the master.
        MixDrag::Fader { track, .. } => Some(format!("volume:{track}")),
        MixDrag::Knob {
            track,
            what: KnobWhat::Pan,
            ..
        } => Some(format!("pan:{track}")),
        MixDrag::Knob {
            track,
            what: KnobWhat::Send(i),
            ..
        } => Some(format!("send:{track}:{i}")),
        _ => None,
    }
}

// 1.6.6 mix
/// COMPACT: insert chips this high (one row), and how many a strip shows
/// over its FX chip.
const CHIP_H: f32 = 15.0;
const COMPACT_CHIPS: usize = 4;

thread_local! {
    /// SHOW IN MIXER: the channel to scroll to when Mix draws next.
    static REVEAL: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// Scroll Mix to track `id`'s channel the next time it draws.
pub fn reveal_later(id: u32) {
    REVEAL.with(|c| c.set(Some(id)));
}

#[derive(Default, Clone, Copy)]
struct Hold {
    l: f32,
    r: f32,
    hl: f32,
    hr: f32,
    at: Option<Instant>,
    /// The last frame that moved it (time-based fall).
    seen: Option<Instant>,
}

/// The plugin of a slot the macro knob turns (remembered while dragging).
fn ctx_entry(v: &MixView, slot: u32) -> Option<&'static crate::plugins::Entry> {
    v.macro_entry.borrow().get(&slot).copied()
}

pub struct MixView {
    reqs: Reqs,
    macro_entry: RefCell<HashMap<u32, &'static crate::plugins::Entry>>,
    scroll: f32,
    drag: Option<MixDrag>,
    /// 1.6.6 mix: an insert's menu or an empty send's (on every look).
    menu: Option<super::menu::Menu<super::inserts::MixAct>>,
    /// The track menu (a right click on a channel's name).
    track_menu: Option<super::trackmenu::TrackMenu>,
    /// The slot clicked last (Delete removes it).
    slot_sel: Option<u32>,
    hover_slot: Option<u32>,
    /// 1.19 mix: the ROUTING page (Ctrl+Alt+X) over the channels.
    pub routing: Option<super::routing::Routing>,
    /// 1.19 cpu: the insert chips as drawn last (slot, rectangle), for
    /// the hover's load tooltip.
    chip_rects: RefCell<Vec<(u32, R)>>,
    meters: RefCell<HashMap<u32, Hold>>,
    last_r: std::cell::Cell<R>,
    // 1.6.3 edmix
    /// The mouse over the free bay (its buttons light).
    bay_hover: Option<(f32, f32)>,
    /// 1.11.0 nav: the mouse over the scroll bar (it lights).
    bar_hot: bool,
    /// The mouse over the header's info text (cut short: the whole text
    /// as a tooltip).
    info_tip: bool,
    /// The info text was cut short when last drawn.
    info_cut: std::cell::Cell<bool>,
    /// The look (kept per screen setup by the frame).
    pub mode: MixMode,
    pub console: super::console::Console,
    /// Plugin values for the macro knobs: slot -> (state hash, values),
    /// and values just set by hand (shown until the state has them).
    macro_vals: RefCell<HashMap<u32, (u64, Vec<f32>)>>,
    macro_over: RefCell<HashMap<u32, (f32, Instant)>>,
    /// The REF button's look as last drawn, and whether the engine has
    /// changed it since (a full draw then, not a button on every tick).
    ref_drawn: std::cell::Cell<u64>,
    ref_stale: std::cell::Cell<bool>,
    // 1.6.1 outs
    /// The cue mix the strips show (None: the main mix).
    pub cue: Option<u8>,
    /// The project as that cue sees it: (engine version, cue, project).
    cue_cache: RefCell<Option<(u64, u8, std::rc::Rc<Project>)>>,
    // 1.5.0 left
    /// The confirm for the files of deleted takes (DISK panel's DELETE
    /// UNUSED TAKES, or an answer that came after leaving Record).
    media: super::taketools::MediaConfirm,
    // 1.6.5 tracks
    /// A channel's name being typed (RENAME in its menu, or a
    /// double-click on the name): the track and the field.
    rename: Option<(u32, niruaudio::gui::textfield::TextEdit)>,
    /// The strips' area as last drawn.
    body_r: std::cell::Cell<R>,
    // 1.17 mix
    /// Strips whose name did not show whole when last drawn, and the one
    /// under the mouse (its whole name as a tooltip).
    name_cut: RefCell<HashMap<u32, bool>>,
    name_hover: Option<u32>,
    /// The mix version button under the mouse, and a version's NAME or
    /// NOTE being typed in the header (slot, note, the field).
    ver_hover: Option<u8>,
    ver_edit: Option<(u8, bool, niruaudio::gui::textfield::TextEdit)>,
    /// MIX LEVEL's hint shows (the header's layout makes room for it).
    hot: std::cell::Cell<bool>,
}

impl MixView {
    /// 1.6.6 mix: show an insert's or a send's menu (the pictures).
    #[cfg(test)]
    pub fn show_menu(&mut self, m: super::menu::Menu<super::inserts::MixAct>) {
        self.menu = Some(m);
    }

    /// 1.6.5 tracks: type a new name for track `id` on its channel.
    pub fn start_rename(&mut self, id: u32, ctx: &Ctx) {
        if let Some(t) = ctx.project.track(id) {
            self.track_menu = None;
            self.menu = None;
            let mut ed = niruaudio::gui::textfield::TextEdit::new(&t.name).with_max_len(32);
            ed.select_all();
            self.rename = Some((id, ed));
            self.reveal(id, ctx);
        }
    }

    /// 1.6.5 tracks: a channel's name rectangle as drawn (None: not on
    /// screen).
    fn name_rect(&self, body: R, ctx: &Ctx, id: u32) -> Option<R> {
        if self.mode == MixMode::Console {
            return self.console.tape_of(body, ctx, id);
        }
        self.strips(body, ctx)
            .into_iter()
            .find(|(i, _)| ctx.project.tracks.get(*i).map(|t| t.id) == Some(id))
            .map(|(_, g)| R::new(g.name.x + 2.0, g.name.y + 3.0, g.name.w - 4.0, 18.0))
    }

    /// 1.6.5 tracks: scroll so track `id`'s channel shows.
    fn reveal(&mut self, id: u32, ctx: &Ctx) {
        let body = self.body_r.get();
        if self.mode == MixMode::Console {
            self.console.reveal(ctx, body, id);
            return;
        }
        let shown = ctx.project.mix_shown();
        let Some(k) = shown
            .iter()
            .position(|i| ctx.project.tracks.get(*i).map(|t| t.id) == Some(id))
        else {
            return;
        };
        let n = shown.len();
        let cp = self.compact();
        let (a, _) = Self::area(body, n, cp);
        let sw = Self::strip_w(body, n, cp);
        let x = 6.0 + k as f32 * sw;
        if x - 6.0 < self.scroll {
            self.scroll = (x - 6.0).max(0.0);
        } else if x + sw > self.scroll + a.w {
            self.scroll = x + sw - a.w;
        }
    }

    /// 1.6.5 tracks: keys while a name is typed: Enter keeps it, Escape
    /// leaves it, Tab keeps it and goes on to the next channel shown
    /// (Shift+Tab: the one before; at the last one it stops).
    fn rename_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let Some((id, ed)) = &mut self.rename else {
            return false;
        };
        let id = *id;
        let commit = |ed: &niruaudio::gui::textfield::TextEdit, out: &mut Vec<Action>| {
            let name = ed.text().trim().to_string();
            if ctx
                .project
                .track(id)
                .is_some_and(|t| !name.is_empty() && name != t.name)
            {
                out.push(Action::Op(Op::SetTrack {
                    id,
                    field: TrackField::Name(name),
                }));
            }
        };
        match k.key {
            Some(Key::Escape) => self.rename = None,
            Some(Key::Enter) => {
                commit(ed, out);
                self.rename = None;
            }
            Some(Key::Tab) if !k.ctrl && !k.alt => {
                commit(ed, out);
                self.rename = None;
                let order = super::folders_ui::mix_order(ctx.project);
                if let Some(next) = super::folders_ui::rename_next(&order, id, k.shift) {
                    out.push(Action::SelectTrack(Some(next)));
                    self.start_rename(next, ctx);
                }
            }
            _ => {
                super::record::edit_key(ed, k);
            }
        }
        out.push(Action::Redraw);
        true
    }
    /// What a click or key on the track menu did.
    fn track_menu_out(
        &mut self,
        tm: super::trackmenu::TrackMenu,
        o: super::trackmenu::Out,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        use super::trackmenu::Out;
        match o {
            Out::Keep => self.track_menu = Some(tm),
            Out::Close => {}
            // 1.7.0 timing: done, and the menu stays.
            Out::Apply(p) => {
                if let Some(t) = ctx.project.track(tm.track) {
                    super::trackmenu::act(t, ctx.project, &[], p, out);
                }
                self.track_menu = Some(tm);
            }
            Out::Pick(p) => {
                if let Some(t) = ctx.project.track(tm.track) {
                    if self.console.strip_pick(t, p, ctx, out) {
                        out.push(Action::Redraw);
                        return;
                    }
                    if super::trackmenu::act(t, ctx.project, &ctx.ui.picked(), p, out) {
                        // 1.6.5 tracks: renamed here, on its channel.
                        self.start_rename(t.id, ctx);
                    }
                }
            }
        }
        out.push(Action::Redraw);
    }

    /// The track menu's rectangle while it is open (it stays on top).
    pub fn track_menu_rect(&self) -> Option<R> {
        self.track_menu.as_ref().map(|m| m.at)
    }

    pub fn new(reqs: Reqs) -> MixView {
        MixView {
            macro_entry: RefCell::new(HashMap::new()),
            scroll: 0.0,
            drag: None,
            menu: None,
            track_menu: None,
            slot_sel: None,
            hover_slot: None,
            routing: None,
            chip_rects: RefCell::new(Vec::new()),
            meters: RefCell::new(HashMap::new()),
            last_r: std::cell::Cell::new(R::default()),
            bay_hover: None,
            bar_hot: false,
            info_tip: false,
            info_cut: std::cell::Cell::new(false),
            rename: None,
            body_r: std::cell::Cell::new(R::default()),
            name_cut: RefCell::new(HashMap::new()),
            name_hover: None,
            ver_hover: None,
            ver_edit: None,
            hot: std::cell::Cell::new(false),
            mode: MixMode::Default,
            console: super::console::Console::new(reqs.clone()),
            ref_drawn: std::cell::Cell::new(0),
            ref_stale: std::cell::Cell::new(false),
            cue: None,
            cue_cache: RefCell::new(None),
            media: Default::default(),
            macro_vals: RefCell::new(HashMap::new()),
            macro_over: RefCell::new(HashMap::new()),
            reqs,
        }
    }

    fn compact(&self) -> bool {
        self.mode == MixMode::Compact
    }

    /// The header (with the cue toolbar under it while a cue is shown)
    /// and the rest.
    pub(super) fn split(&self, r: R) -> (R, R) {
        let h = HEADER_H
            + if self.cue.is_some() {
                super::outs_ui::CUE_ROW_H
            } else {
                0.0
            };
        (R::new(r.x, r.y, r.w, h), R::new(r.x, r.y + h, r.w, r.h - h))
    }

    // 1.6.1 outs
    /// The header line itself (without the cue toolbar).
    fn hdr_line(hdr: R) -> R {
        R::new(hdr.x, hdr.y, hdr.w, HEADER_H)
    }

    fn outs_geo(&self, hdr: R) -> super::outs_ui::HdrG {
        let hl = Self::hdr_line(hdr);
        let mut g = super::outs_ui::layout(
            hl,
            Self::mode_buttons(hl)[2].1.right() + super::mixvers_ui::width(),
        );
        // 1.17 mix: MIX LEVEL's hint takes room from REF on a narrow
        // header (a laptop), so GAIN STAGE and the cross fit.
        if self.hot.get() {
            let want = 300.0 - (g.info.1 - g.info.0);
            // (1.20 listen: REF may go down to 90 px for it.)
            let give = want.min(g.ref_r.w - 90.0).max(0.0);
            if give > 0.0 {
                g.ref_r.w -= give;
                for c in g.cues.iter_mut() {
                    c.x -= give;
                }
                g.info.0 -= give;
            }
        }
        g
    }

    // 1.17 mix
    /// The mix versions' buttons A, B, C after the look buttons.
    fn ver_rects(hdr: R) -> [R; crate::mixversions::SLOTS as usize] {
        let hl = Self::hdr_line(hdr);
        super::mixvers_ui::rects(hl, Self::mode_buttons(hl)[2].1.right())
    }

    /// The project the strips show: the cue's levels in the cue view.
    fn cue_shown(&self, ctx: &Ctx) -> Option<std::rc::Rc<Project>> {
        let k = self.cue?;
        let mut c = self.cue_cache.borrow_mut();
        if let Some((v, ck, p)) = c.as_ref() {
            if *v == ctx.version && *ck == k {
                return Some(p.clone());
            }
        }
        let p = std::rc::Rc::new(super::outs_ui::cue_project(ctx.project, k));
        *c = Some((ctx.version, k, p.clone()));
        Some(p)
    }

    /// What the header shows (a full draw when it changes).
    fn hdr_look(&self, ctx: &Ctx) -> u64 {
        self.hot.set(Self::hot_by(ctx).is_some());
        Self::ref_look(ctx)
            ^ super::outs_ui::look(ctx, self.cue).wrapping_mul(0x2545_F491)
            ^ super::mixvers_ui::look(ctx.project).wrapping_mul(0x9E37_79B1)
            ^ (Self::hot_by(ctx).unwrap_or(-1.0) as i64 as u64).wrapping_mul(0x5851_F42D)
            // 1.19 cpu: the insert chips' load bars (four times a second).
            ^ super::fxcpu::look(ctx.status).wrapping_mul(0x2127_599B)
    }

    // 1.17 mix
    /// MIX LEVEL: how many dB the channels should come down (None: the
    /// hint is not shown).
    fn hot_by(ctx: &Ctx) -> Option<f32> {
        if crate::mixlevel::dismissed(ctx.project) {
            return None;
        }
        let tp = crate::model::gain_to_db(ctx.status.true_peak);
        crate::mixlevel::hot_by(ctx.project, ctx.status.lufs_i, tp)
    }

    /// MIX LEVEL's places in the header's info room: the words, GAIN
    /// STAGE and the dismiss cross.
    fn hint_geo(hdr: R, og: &super::outs_ui::HdrG) -> Option<(R, R, R)> {
        let (x0, x1) = og.info;
        if x1 - x0 < 150.0 {
            return None;
        }
        let y = hdr.y + 4.0;
        let h = HEADER_H - 8.0;
        let close = R::new(x1 - 18.0, y, 16.0, h);
        let stage = R::new(close.x - 4.0 - 78.0, y, 78.0, h);
        let text = R::new(x0, y, (stage.x - 6.0 - x0).max(0.0), h);
        Some((text, stage, close))
    }

    fn mode_buttons(hdr: R) -> [(MixMode, R); 3] {
        let bw = 84.0;
        let x0 = hdr.x + 8.0;
        let mk = |i: usize| R::new(x0 + i as f32 * (bw + 4.0), hdr.y + 4.0, bw, hdr.h - 8.0);
        [
            (MixMode::Default, mk(0)),
            (MixMode::Compact, mk(1)),
            (MixMode::Console, mk(2)),
        ]
    }

    /// A pick in a Mix menu: 1.20 LISTEN and REF here (they need the
    /// monitor and reference state), the rest by `inserts::act`.
    fn pick(&mut self, a: &super::inserts::MixAct, ctx: &Ctx, out: &mut Vec<Action>) {
        use super::inserts::MixAct;
        match a {
            MixAct::Listen(l) => {
                let st = super::outs_ui::toggled(
                    ctx.status.monitor,
                    super::outs_ui::HdrHit::ListenSet(*l),
                );
                out.push(Action::Send(ToEngine::SetMonitor { state: st }));
                let names = ["A", "B", "C"].map(String::from);
                out.push(Action::Say(super::outs_ui::say(&st, &names)));
            }
            MixAct::Xover { lo, hi } => {
                let x = crate::outs::crossover(*lo, *hi);
                super::outs_ui::set_xover(x);
                out.push(Action::Send(ToEngine::SetOutputs {
                    change: crate::outs::OutputsChange::Crossover { lo: x[0], hi: x[1] },
                }));
                out.push(Action::Say(format!(
                    "LISTEN band solo: LOW under {} Hz, MID to {} Hz, HIGH above",
                    x[0], x[1]
                )));
            }
            MixAct::Ref(super::refs_ui::RefAct::Compare) => {
                use super::app::{PanelKind, Req};
                self.reqs.borrow_mut().push(Req::Open(PanelKind::Compare));
            }
            MixAct::Ref(r) => {
                if let Some(m) = super::refs_ui::send(r) {
                    out.push(Action::Send(m));
                }
            }
            _ => super::inserts::act(a, ctx.project, &self.reqs, out),
        }
    }

    /// The REF button (Mix A/B with a reference song).
    fn ref_rect(&self, hdr: R) -> R {
        self.outs_geo(hdr).ref_r
    }

    fn draw_ref(c: &mut Canvas, rr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        c.gradient(rr.grow(2.0), 0.0, pal.chassis_hi, pal.chassis_lo);
        // 1.20 refs: which of the slots, and whether it loops.
        let (label, lit) = super::refs_ui::label(&ctx.status.reference);
        w::button(c, rr, pal, &label, false, lit);
    }

    fn ref_look(ctx: &Ctx) -> u64 {
        match &ctx.status.reference {
            None => 1,
            Some(r) => {
                let (label, _) = super::refs_ui::label(&ctx.status.reference);
                2 + r.on as u64 * 3
                    + label
                        .bytes()
                        .fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64))
            }
        }
    }

    fn draw_header(&self, c: &mut Canvas, full: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let hdr = Self::hdr_line(full);
        c.gradient(hdr, 0.0, pal.chassis_hi, pal.chassis_lo);
        c.rect(
            R::new(hdr.x, hdr.bottom() - 1.0, hdr.w, 1.0),
            Rgb::BLACK,
            0.5,
        );
        for (m, r) in Self::mode_buttons(hdr) {
            w::button(c, r, pal, m.name(), false, self.mode == m);
        }
        // 1.17 mix: the mix versions.
        super::mixvers_ui::draw(c, &Self::ver_rects(hdr), ctx.project, self.ver_hover, pal);
        Self::draw_ref(c, self.ref_rect(hdr), ctx);
        // 1.6.1 outs: the cue chooser and the monitor section.
        let og = self.outs_geo(hdr);
        super::outs_ui::draw(c, &og, ctx, self.cue);
        if let Some(k) = self.cue {
            let row = R::new(full.x, full.y + HEADER_H, full.w, super::outs_ui::CUE_ROW_H);
            super::outs_ui::draw_row(c, row, ctx, k);
        }
        // 1.6.3 edmix: what fits of the info, the least needed left out
        // first (V: next look, then the track count); cut short, the
        // whole text shows as a tooltip.
        // 1.17 mix: MIX LEVEL's hint takes the info's place.
        if let (Some(by), Some((tr, sr, xr))) = (Self::hot_by(ctx), Self::hint_geo(hdr, &og)) {
            let full = format!("MIX LEVEL: {}", crate::mixlevel::hint_text(by));
            let short = [
                full.clone(),
                format!("MIX HOT: lower the channels about {by:.0} dB"),
                format!("MIX HOT: -{by:.0} dB"),
            ];
            let shown = short
                .iter()
                .find(|t| c.text_width(Face::Sans, 9.0, t, 0.0) <= tr.w)
                .cloned()
                .unwrap_or_else(|| w::fit(c, Face::Sans, 9.0, tr.w, &short[2]));
            self.info_cut.set(shown != full);
            c.text(
                Face::Sans,
                9.0,
                tr.x,
                hdr.y + 8.0,
                Align::Left,
                Rgb(236, 176, 64),
                1.0,
                &shown,
            );
            w::button(c, sr, pal, "GAIN STAGE", false, false);
            w::button(c, xr, pal, "×", false, false);
            return;
        }
        let items = self.info_items(ctx);
        let room = (og.info.1 - og.info.0).max(0.0);
        let (info, cut) = fit_info(c, &items, room);
        self.info_cut.set(cut);
        c.text(
            Face::Sans,
            9.0,
            og.info.0,
            hdr.y + 8.0,
            Align::Left,
            pal.label,
            1.0,
            &info,
        );
    }

    // 1.6.3 edmix
    /// The header's info: (priority, text) in reading order; the lowest
    /// priority goes first when the room is short.
    fn info_items(&self, ctx: &Ctx) -> Vec<(u8, String)> {
        let h = ctx.project.master.heat;
        let mut v = vec![
            (0, "V: next look".to_string()),
            (1, format!("{} tracks", ctx.project.tracks.len())),
        ];
        // 1.6.2 folders
        let hidden = ctx.project.tracks.len() - ctx.project.mix_shown().len();
        if hidden > 0 {
            v.push((2, format!("{hidden} NOT SHOWN")));
        }
        if h.on() {
            v.push((3, format!("HEAT {:.0}%", h.amount * 100.0)));
        }
        if self.console.compare {
            v.push((4, "A/B: HEAT HEARD CLEAN".into()));
        }
        v
    }

    /// The whole info text (the tooltip).
    fn info_full(&self, ctx: &Ctx) -> String {
        if let Some(by) = Self::hot_by(ctx) {
            return format!(
                "MIX LEVEL: {} GAIN STAGE sets each channel's trim so its average sits near {:.0} dBFS (one undo step); × hides this for the project.",
                crate::mixlevel::hint_text(by),
                crate::mixlevel::STAGE_DB
            );
        }
        join_info(self.info_items(ctx).iter().map(|i| i.1.as_str()))
    }

    /// The macro knob's value (0..1) of a slot, and the parameter.
    fn macro_value(&self, s: &Slot) -> Option<(usize, f32)> {
        let e = crate::plugins::find(&s.plugin)?;
        let i = macro_param(e)?;
        if let Some((v, at)) = self.macro_over.borrow().get(&s.id) {
            if at.elapsed().as_millis() < 2500 {
                return Some((i, e.params[i].to_normalized(*v)));
            }
        }
        use std::hash::{Hash, Hasher};
        let mut hs = std::collections::hash_map::DefaultHasher::new();
        s.state.hash(&mut hs);
        let h = hs.finish();
        let mut cache = self.macro_vals.borrow_mut();
        let ent = cache.entry(s.id).or_insert((h ^ 1, Vec::new()));
        if ent.0 != h {
            *ent = (h, niruaudio::preset::parse(e.params, &s.state).1);
        }
        let v = ent.1.get(i).copied().unwrap_or(e.params[i].default);
        Some((i, e.params[i].to_normalized(v)))
    }

    fn macro_rect(rr: R) -> R {
        R::new(rr.right() - 28.0, rr.y + 1.0, rr.h - 2.0, rr.h - 2.0)
    }

    fn set_macro(
        &self,
        slot: u32,
        i: usize,
        n: f32,
        g: crate::ipc::ParamGesture,
        out: &mut Vec<Action>,
    ) {
        let Some(e) = ctx_entry(self, slot) else {
            return;
        };
        let p = &e.params[i];
        let v = p.from_normalized(n.clamp(0.0, 1.0));
        self.macro_over
            .borrow_mut()
            .insert(slot, (v, Instant::now()));
        out.push(Action::Send(ToEngine::SetParam {
            slot,
            param: p.key.into(),
            value: v,
            gesture: g,
        }));
        out.push(Action::Say(format!(
            "{} {}: {}",
            e.name,
            p.name,
            p.format(v)
        )));
    }

    fn mouse_main(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let (hdr, body) = self.split(r);
        let hdr = Self::hdr_line(hdr);
        let shown = self.cue_shown(ctx);
        let cctx = shown.as_deref().map(|p| Ctx { project: p, ..*ctx });
        let ctx = cctx.as_ref().unwrap_or(ctx);
        if self.media.mouse(m, out) {
            return true;
        }
        // 1.6.6 mix: an insert's or a send's menu takes the mouse.
        if let Some(mut mm) = self.menu.take() {
            match m.ev {
                MouseEv::Down { button, .. } => {
                    let inside = mm.contains(m.x, m.y);
                    match mm.click(m.x, m.y) {
                        super::menu::Out::Keep => self.menu = Some(mm),
                        super::menu::Out::Close => {}
                        super::menu::Out::Pick(a) => self.pick(&a, ctx, out),
                    }
                    out.push(Action::Redraw);
                    // A right click elsewhere opens what is under it.
                    if inside || button != 3 {
                        return true;
                    }
                }
                MouseEv::Move => {
                    if mm.hover_at(m.x, m.y) {
                        out.push(Action::Redraw);
                    }
                    self.menu = Some(mm);
                    return false;
                }
                MouseEv::Wheel { dy, .. } => {
                    if mm.wheel(m.x, m.y, dy) {
                        out.push(Action::Redraw);
                    }
                    self.menu = Some(mm);
                    return true;
                }
                // 1.11.0 nav: a menu steps by whole wheel clicks.
                MouseEv::Smooth { .. } => {
                    self.menu = Some(mm);
                    return false;
                }
                _ => {
                    self.menu = Some(mm);
                    return true;
                }
            }
        }
        // The track menu takes the mouse while it is open.
        if let Some(mut tm) = self.track_menu.take() {
            match m.ev {
                MouseEv::Down { .. } => {
                    let o = tm.click(m.x, m.y);
                    self.track_menu_out(tm, o, ctx, out);
                }
                MouseEv::Move => {
                    if tm.hover_at(m.x, m.y) {
                        out.push(Action::Redraw);
                    }
                    self.track_menu = Some(tm);
                    return false;
                }
                // 1.7.0 timing: the wheel on TIME OFFSET.
                MouseEv::Wheel { dy, .. } => {
                    let o = tm.wheel(m.x, m.y, dy, m.mods.alt);
                    self.track_menu_out(tm, o, ctx, out);
                }
                // 1.11.0 nav: a menu steps by whole wheel clicks.
                MouseEv::Smooth { .. } => {
                    self.track_menu = Some(tm);
                    return false;
                }
                _ => self.track_menu = Some(tm),
            }
            return true;
        }
        // A right click anywhere on a channel (but its plugin slots and
        // sends, which have their own): its track menu with the strip's.
        if let MouseEv::Down { button: 3, .. } = m.ev {
            // 1.6.6 mix: an insert chip has its own menu.
            let id = if self.mode == MixMode::Console {
                self.console
                    .strip_at(body, ctx, m.x, m.y)
                    .filter(|_| !self.console.chip_at(body, ctx, m.x, m.y))
            } else {
                self.strips(body, ctx)
                    .into_iter()
                    .find(|(i, g)| {
                        let t = &ctx.project.tracks[*i];
                        // 1.12.0 auto: the fader and the pan have their
                        // own menu (SHOW AUTOMATION LANE).
                        g.all.contains(m.x, m.y)
                            && !(g.sends.contains(m.x, m.y)
                                || g.fader.grow(6.0).contains(m.x, m.y)
                                || g.pan.contains(m.x, m.y)
                                || (self.compact() && self.compact_chip(g, t, m.x, m.y).is_some())
                                || (!self.compact() && g.slots.contains(m.x, m.y)))
                    })
                    .and_then(|(i, _)| ctx.project.tracks.get(i).map(|t| t.id))
            };
            if let Some(t) = id.and_then(|id| ctx.project.track(id)) {
                self.menu = None;
                self.console.unhover();
                self.track_menu = Some(
                    super::trackmenu::TrackMenu::open(t, m.x, m.y, r)
                        .with_quick(t, true)
                        .with_strip(self.console.clipboard.is_some())
                        .with_groups(ctx.project, ctx.status.groups_off)
                        .with_vcas(ctx.project)
                        .with_drums(ctx.project)
                        .with_folders(ctx.project, true)
                        .with_picked(ctx.project, &ctx.ui.picked()),
                );
                out.push(Action::SelectTrack(Some(t.id)));
                out.push(Action::Redraw);
                return true;
            }
        }
        if let MouseEv::Down { .. } = m.ev {
            if hdr.contains(m.x, m.y) {
                // 1.20 listen: a right click on LISTEN turns it off.
                if matches!(m.ev, MouseEv::Down { button: 3, .. })
                    && self.outs_geo(hdr).listen.contains(m.x, m.y)
                {
                    let st = super::outs_ui::toggled(
                        ctx.status.monitor,
                        super::outs_ui::HdrHit::ListenSet(crate::outs::Listen::Off),
                    );
                    out.push(Action::Send(ToEngine::SetMonitor { state: st }));
                    return true;
                }
                if self.ref_rect(hdr).contains(m.x, m.y) {
                    let button = match m.ev {
                        MouseEv::Down { button, .. } => button,
                        _ => 1,
                    };
                    match (&ctx.status.reference, button) {
                        // 1.20 refs: a right click opens the REF menu.
                        (_, 3) => {
                            let hl = Self::hdr_line(hdr);
                            self.menu = Some(super::refs_ui::menu(
                                &ctx.status.reference,
                                &crate::refs::library_songs(),
                                self.ref_rect(hdr),
                                R::new(hl.x, hl.y, hl.w, self.body_r.get().bottom() - hl.y),
                            ));
                            out.push(Action::Redraw);
                        }
                        (Some(r), _) => out.push(Action::Send(ToEngine::RefListen { on: !r.on })),
                        (None, _) => out.push(Action::Say(
                            "Drop a song file (WAV, FLAC, MP3, Ogg) on Mix to compare with it"
                                .into(),
                        )),
                    }
                    return true;
                }
                for (mode, br) in Self::mode_buttons(hdr) {
                    if br.contains(m.x, m.y) && mode != self.mode {
                        out.push(Action::Ui(UiChange::MixMode(mode)));
                    }
                }
                return true;
            }
        }
        if self.mode == MixMode::Console {
            let taken = self.console.mouse(m, body, ctx, out);
            // 1.10.0 console: the insert clicked there is the one Delete
            // removes and Enter opens, as in DEFAULT.
            if self.console.sel_slot.is_some() {
                self.slot_sel = self.console.sel_slot;
            }
            // 1.6.6 mix: a menu the desk opened (an insert's, a send's).
            if let Some(mm) = self.console.menu_req.take() {
                self.menu = Some(mm);
                out.push(Action::Redraw);
            }
            taken
        } else {
            self.body_mouse(m, body, ctx, out)
        }
    }

    fn key_main(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        if self.media.key(k, out) {
            return true;
        }
        // 1.17 mix: a version's NAME or NOTE being typed.
        if let Some((slot, note, ed)) = &mut self.ver_edit {
            let (slot, note) = (*slot, *note);
            match k.key {
                Some(Key::Escape) => self.ver_edit = None,
                Some(Key::Enter) => {
                    if let Some(op) = super::mixvers_ui::edit_op(ctx.project, slot, note, ed.text())
                    {
                        out.push(Action::Op(op));
                    }
                    self.ver_edit = None;
                }
                _ => {
                    super::record::edit_key(ed, k);
                }
            }
            out.push(Action::Redraw);
            return true;
        }
        if self.rename_key(k, ctx, out) {
            return true;
        }
        if let Some(mut tm) = self.track_menu.take() {
            let o = tm.key(k);
            self.track_menu_out(tm, o, ctx, out);
            return true;
        }
        // 1.6.6 mix: an insert's or a send's menu.
        if let Some(mut mm) = self.menu.take() {
            match mm.key(k) {
                super::menu::Out::Keep => self.menu = Some(mm),
                super::menu::Out::Close => {}
                super::menu::Out::Pick(a) => self.pick(&a, ctx, out),
            }
            out.push(Action::Redraw);
            return true;
        }
        // 1.19 mix: Ctrl+Alt+X: the ROUTING page (Escape: back).
        if k.ctrl && k.alt && !k.shift && k.ch().map(|c| c.to_ascii_lowercase()) == Some('x') {
            self.routing = match self.routing.take() {
                Some(_) => None,
                None => {
                    out.push(Action::Say(
                        "ROUTING: every send on one page (Esc or Ctrl+Alt+X: back to the channels)"
                            .into(),
                    ));
                    Some(super::routing::Routing::default())
                }
            };
            out.push(Action::Redraw);
            return true;
        }
        if self.routing.is_some() && k.key == Some(Key::Escape) {
            self.routing = None;
            out.push(Action::Redraw);
            return true;
        }
        // Ctrl+Alt+D: a copy of the selected track (as in Record).
        if k.ctrl && k.alt && !k.shift && k.ch().map(|c| c.to_ascii_lowercase()) == Some('d') {
            match ctx.ui.track.filter(|id| ctx.project.track(*id).is_some()) {
                Some(id) => out.push(Action::Op(Op::DuplicateTrack {
                    id,
                    clips: true,
                    index: None,
                    states: Vec::new(),
                })),
                None => out.push(Action::Say("select a track first".into())),
            }
            return true;
        }
        if k.ch().map(|c| c.to_ascii_lowercase()) == Some('v') && !k.ctrl && !k.alt {
            out.push(Action::Ui(UiChange::MixMode(self.mode.next(k.shift))));
            return true;
        }
        if self.mode == MixMode::Console {
            if let Some(Key::Left) | Some(Key::Right) = k.key {
                let taken = self.body_key(k, ctx, out);
                if let Some(Action::SelectTrack(Some(id))) = out.last() {
                    let id = *id;
                    let r = self.last_r.get();
                    self.console.reveal(ctx, r, id);
                }
                return taken;
            }
        }
        self.body_key(k, ctx, out)
    }

    pub fn animating(&self) -> bool {
        if self.mode == MixMode::Console {
            return self.console.animating();
        }
        self.meters
            .borrow()
            .values()
            .any(|h| h.l > 0.001 || h.r > 0.001 || h.hl > 0.001 || h.hr > 0.001)
    }

    /// A strip's width: the narrowest that holds everything, wider when
    /// there is room (up to 210), so a few tracks fill the view and
    /// do not leave a hole before the master.
    fn strip_w(r: R, n: usize, compact: bool) -> f32 {
        if compact {
            let room = (r.w - MASTER_W - 8.0) / n.max(1) as f32;
            return room.floor().clamp(56.0, 76.0);
        }
        let min = if r.w >= 1600.0 { 122.0 } else { 106.0 };
        let room = (r.w - MASTER_W - 8.0) / n.max(1) as f32;
        room.floor().clamp(min, 210.0)
    }

    /// The strips' area (left of the master) and the content width.
    fn area(r: R, n: usize, compact: bool) -> (R, f32) {
        let a = R::new(r.x, r.y, r.w - MASTER_W, r.h);
        (a, n as f32 * Self::strip_w(r, n, compact) + 8.0)
    }

    fn overflow(r: R, n: usize, compact: bool) -> bool {
        let (a, content) = Self::area(r, n, compact);
        content > a.w
    }

    /// 1.11.0 nav: the scroll bar of the look shown, for the whole view
    /// rectangle `r` (tests).
    #[cfg(test)]
    pub(super) fn nav_bar(&self, r: R, ctx: &Ctx) -> super::scrollbar::Bar {
        let (_, body) = self.split(r);
        if self.mode == MixMode::Console {
            self.console.scroll_bar(body, ctx)
        } else {
            self.scroll_bar(body, ctx.project.mix_shown().len())
        }
    }

    /// 1.11.0 nav: the channels' scroll bar under the strips (shown only
    /// when they do not fit).
    fn scroll_bar(&self, r: R, n: usize) -> super::scrollbar::Bar {
        let (a, content) = Self::area(r, n, self.compact());
        let t = super::scrollbar::THICK;
        super::scrollbar::Bar::new(
            R::new(a.x + 4.0, a.bottom() - t - 2.5, a.w - 8.0, t),
            false,
            content as f64,
            a.w as f64,
            self.scroll as f64,
        )
    }

    fn strips(&self, r: R, ctx: &Ctx) -> Vec<(usize, StripG)> {
        // 1.6.2 folders: hidden tracks and closed folders' tracks have
        // no strip.
        let shown = ctx.project.mix_shown();
        let n = shown.len();
        let cp = self.compact();
        let (a, _) = Self::area(r, n, cp);
        let sw = Self::strip_w(r, n, cp);
        let bar = if Self::overflow(r, n, cp) { 12.0 } else { 0.0 };
        let sr = R::new(a.x, a.y, a.w, a.h - bar);
        let geo = if cp { compact_geo } else { strip_geo };
        shown
            .into_iter()
            .enumerate()
            .map(|(k, i)| (i, geo(a.x + 6.0 + k as f32 * sw - self.scroll, sw, sr)))
            .filter(|(_, g)| g.all.right() > a.x && g.all.x < a.right())
            .collect()
    }

    /// The free bay right of the last strip (None: the strips fill the
    /// width).
    pub(super) fn free_bay(&self, r: R, n: usize) -> Option<R> {
        let (a, _) = Self::area(r, n, self.compact());
        let sw = Self::strip_w(r, n, self.compact());
        let end = (a.x + 6.0 + n as f32 * sw - self.scroll).max(a.x + 6.0);
        (end + 24.0 < a.right()).then(|| {
            R::new(
                end.round(),
                r.y + 4.0,
                (a.right() - 4.0 - end).round() - 3.0,
                r.h - 8.0,
            )
        })
    }

    fn master(&self, r: R) -> MasterG {
        master_geo(r.right() - MASTER_W + 2.0, r)
    }

    fn slot_rows(t: &Track) -> Vec<Option<&Slot>> {
        let mut v: Vec<Option<&Slot>> = Vec::new();
        if t.kind == TrackKind::Instrument {
            v.push(t.instrument.as_ref());
        }
        for s in &t.fx {
            v.push(Some(s));
        }
        v
    }

    // 1.6.6 mix
    /// How many insert chips a COMPACT strip shows.
    fn compact_rows(&self, g: &StripG) -> usize {
        (g.slots.h / CHIP_H).round() as usize
    }

    /// COMPACT: the rectangle of insert chip `k`.
    fn compact_chip_rect(g: &StripG, k: usize) -> R {
        R::new(
            g.slots.x,
            g.slots.y + k as f32 * CHIP_H,
            g.slots.w,
            CHIP_H - 2.0,
        )
    }

    /// COMPACT: the insert chip at (x, y) of track `t`'s strip: its
    /// index among the inserts and its rectangle.
    fn compact_chip(&self, g: &StripG, t: &Track, x: f32, y: f32) -> Option<(usize, R)> {
        if !self.compact() || !g.slots.contains(x, y) {
            return None;
        }
        let n = super::console::inserts(t).len().min(self.compact_rows(g));
        (0..n)
            .map(|k| (k, Self::compact_chip_rect(g, k)))
            .find(|(_, r)| r.contains(x, y))
    }

    fn draw_slot(&self, c: &mut Canvas, r: R, s: Option<&Slot>, instrument: bool, ctx: &Ctx) {
        let pal = ctx.pal;
        match s {
            Some(s) => {
                let e = crate::plugins::find(&s.plugin);
                let sel = self.slot_sel == Some(s.id);
                c.rrect(
                    r,
                    3.0,
                    if instrument {
                        pal.accent.mix(pal.inset, 0.7)
                    } else {
                        pal.inset
                    },
                    1.0,
                );
                if sel {
                    c.rrect_stroke(r, 3.0, pal.accent, 1.0, 1.2);
                }
                // 1.6.6 mix: what kind of effect it is.
                if !instrument {
                    super::inserts::draw_slot_mark(c, r, s);
                }
                w::lamp(c, r.x + 7.5, r.cy(), 3.0, pal, !s.bypass);
                let _ = e;
                let name = crate::plugins::slot_name(s);
                // 1.19 cpu + mix: the load bar, the MIX below 100 %.
                super::fxcpu::draw_bar(c, r, ctx.status, s.id);
                self.chip_rects.borrow_mut().push((s.id, r));
                let hov = self.hover_slot == Some(s.id);
                let mixed = !hov
                    && !(!instrument && r.w >= 80.0 && self.macro_value(s).is_some())
                    && super::fxcpu::draw_mix_tag(c, r, ctx.project, s.id, pal.accent);
                let tw = r.w
                    - 18.0
                    - if hov {
                        12.0
                    } else if mixed {
                        22.0
                    } else {
                        0.0
                    };
                w::text_in(
                    c,
                    R::new(r.x + 14.0, r.y, tw, r.h),
                    Face::Sans,
                    8.5,
                    Align::Left,
                    if s.bypass { pal.label } else { pal.text },
                    1.0,
                    &name,
                );
                if self.hover_slot == Some(s.id) {
                    w::glyph(c, Glyph::Close, r.right() - 7.0, r.cy(), 8.0, pal.label);
                }
                if !instrument && r.w >= 80.0 {
                    if let Some((_, n)) = self.macro_value(s) {
                        let k = Self::macro_rect(r);
                        let hot = matches!(&self.drag, Some(MixDrag::Macro { slot, .. }) if *slot == s.id);
                        c.rect(
                            R::new(k.x - 3.0, r.y + 1.0, k.w + 4.0, r.h - 2.0),
                            pal.inset,
                            1.0,
                        );
                        w::small_knob(c, k.cx(), k.cy(), k.w, n, false, pal, hot);
                    }
                }
            }
            None => {
                c.rrect_stroke(r.shrink(0.5), 3.0, pal.label, 0.35, 1.0);
                let t = if instrument { "+ INSTRUMENT" } else { "+ FX" };
                c.text_spaced(
                    Face::Sans,
                    8.0,
                    r.cx(),
                    r.y + 4.0,
                    Align::Center,
                    pal.label,
                    1.0,
                    t,
                    0.8,
                );
            }
        }
    }

    // 1.6.1 route
    /// A VCA fader's strip: its name, the VCA tag, how many it moves and
    /// who (when there is room), the fader, mute and solo; no meter, no
    /// effects or sends (it has no sound of its own).
    fn draw_vca(&mut self, c: &mut Canvas, g: &StripG, t: &Track, ctx: &Ctx, compact: bool) {
        let pal = ctx.pal;
        let sel = ctx.ui.is_picked(t.id);
        let a = g.all;
        c.gradient(
            a,
            if compact { 3.0 } else { 4.0 },
            pal.chassis_hi
                .mix(pal.accent, if sel { 0.14 } else { 0.06 }),
            pal.chassis_lo,
        );
        c.rrect_stroke(a, if compact { 3.0 } else { 4.0 }, Rgb::BLACK, 0.5, 1.0);
        let col = w::track_color(t.color, pal);
        c.rrect(R::new(a.x + 3.0, a.y + 3.0, a.w - 6.0, 3.0), 1.5, col, 1.0);
        w::text_in(
            c,
            R::new(a.x + 3.0, a.y + 8.0, a.w - 6.0, 14.0),
            Face::Sans,
            if compact { 8.5 } else { 10.0 },
            Align::Center,
            if sel { pal.accent } else { pal.text },
            1.0,
            &w::track_name(t),
        );
        let members: Vec<String> = ctx
            .project
            .vca_members(t.id)
            .map(|m| w::track_name(m))
            .collect();
        let tw = c.text_width(Face::Sans, 7.5, "VCA", 0.8) + 8.0;
        if compact {
            // 1.6.1 int: one row above the fader: the tag and how many
            // tracks it moves ("x2"), clear of the fader's scale.
            let n = format!("x{}", members.len());
            let nw = c.text_width(Face::Sans, 7.5, &n, 0.0) + 3.0;
            let x0 = a.cx() - (tw + nw) * 0.5;
            w::vca_tag(c, x0, a.y + COMPACT_TAG_Y, "VCA", pal);
            c.text(
                Face::Sans,
                7.5,
                x0 + tw + 3.0,
                a.y + COMPACT_TAG_Y - 4.5,
                Align::Left,
                pal.label,
                1.0,
                &n,
            );
        } else {
            w::vca_tag(c, a.cx() - tw * 0.5, a.y + 30.0, "VCA", pal);
            let count = match members.len() {
                0 => "NO MEMBERS".to_string(),
                1 => "1 MEMBER".to_string(),
                n => format!("{n} MEMBERS"),
            };
            w::text_in(
                c,
                R::new(a.x + 3.0, a.y + 38.0, a.w - 6.0, 12.0),
                Face::Sans,
                7.5,
                Align::Center,
                pal.label,
                1.0,
                &count,
            );
        }
        if !compact {
            let mut y = g.slots.y;
            for name in members.iter() {
                if y + 12.0 > g.fader.y - 8.0 {
                    break;
                }
                w::text_in(
                    c,
                    R::new(g.slots.x, y, g.slots.w, 12.0),
                    Face::Sans,
                    8.0,
                    Align::Center,
                    pal.text,
                    0.8,
                    name,
                );
                y += 13.0;
            }
            if members.is_empty() {
                w::text_in(
                    c,
                    R::new(g.slots.x, g.slots.y, g.slots.w, 24.0),
                    Face::Sans,
                    7.5,
                    Align::Center,
                    pal.label,
                    0.8,
                    "track menu: FOLLOW VCA",
                );
            }
        }
        let fh = matches!(&self.drag, Some(MixDrag::Fader { track, .. }) if *track == t.id);
        w::fader(c, g.fader, t.volume_db, pal, fh);
        c.text(
            Face::Mono,
            if compact { 7.5 } else { 8.5 },
            g.db.cx(),
            g.db.y,
            Align::Center,
            pal.text,
            1.0,
            &if compact {
                w::db_text(t.volume_db)
            } else {
                format!("{} dB", w::db_text(t.volume_db))
            },
        );
        w::toggle(c, g.mute, pal, "M", t.mute, Rgb(226, 170, 60));
        w::toggle(c, g.solo, pal, "S", t.solo, Rgb(120, 190, 120));
    }

    fn draw_compact(&mut self, c: &mut Canvas, g: &StripG, t: &Track, ctx: &Ctx) {
        if t.kind == TrackKind::Vca {
            return self.draw_vca(c, g, t, ctx, true);
        }
        let pal = ctx.pal;
        let sel = ctx.ui.is_picked(t.id);
        let a = g.all;
        c.gradient(
            a,
            3.0,
            pal.chassis_hi.mix(pal.accent, if sel { 0.10 } else { 0.0 }),
            pal.chassis_lo,
        );
        c.rrect_stroke(a, 3.0, Rgb::BLACK, 0.5, 1.0);
        let col = w::track_color(t.color, pal);
        c.rrect(R::new(a.x + 3.0, a.y + 3.0, a.w - 6.0, 3.0), 1.5, col, 1.0);
        // A bus: its tag under the name, so a narrow strip keeps the name.
        let bus = t.kind == TrackKind::Bus;
        // 1.17 mix: a folder's tint and FOLDER tag; its name clear of
        // the folder arrow, shrunk before it is cut.
        let folder = t.x.folder;
        if folder {
            super::mixlook::folder_tint(c, a, 3.0, col);
        }
        // 1.19 mix: a return's or a group's plate and tint.
        let role = super::mixlook::role(ctx.project, t).filter(|_| bus && !folder);
        if let Some(rl) = role {
            super::mixlook::role_tint(c, a, 3.0, rl, col);
        }
        let name_r = if folder {
            R::new(a.x + 3.0, a.y + 7.0, (a.w - 24.0).max(8.0), 13.0)
        } else {
            R::new(a.x + 3.0, a.y + 7.0, a.w - 6.0, 13.0)
        };
        let cut = super::mixlook::draw_name(
            c,
            name_r,
            t,
            8.5,
            6.5,
            if folder { Align::Left } else { Align::Center },
            if sel { pal.accent } else { pal.text },
            1.0,
        );
        self.name_cut.borrow_mut().insert(t.id, cut);
        let mut tx = a.x + 4.0;
        if folder {
            tx += super::mixlook::folder_tag(c, tx, a.y + COMPACT_TAG_Y, col, false) + 3.0;
        } else if let Some(rl) = role {
            tx += super::mixlook::role_tag(c, tx, a.y + COMPACT_TAG_Y, rl, col, false) + 3.0;
        } else if bus {
            tx += w::bus_tag(c, tx, a.y + COMPACT_TAG_Y, pal, false) + 3.0;
        }
        // 1.5.0 left: the edit group's tag, beside BUS when both.
        if let Some(gid) = t.x.group {
            tx += w::group_tag(c, tx, a.y + COMPACT_TAG_Y, gid, ctx.status.groups_off, pal) + 3.0;
        }
        // 1.6.1 route: the VCA it follows.
        if let Some(v) = w::vca_label(t, ctx.project) {
            w::vca_tag(c, tx, a.y + COMPACT_TAG_Y, &v, pal);
        }
        let fh = matches!(&self.drag, Some(MixDrag::Fader { track, .. }) if *track == t.id);
        w::fader(c, g.fader, t.volume_db, pal, fh);
        w::meter(c, g.meter, &[0.0, 0.0], &[], pal);
        if w::shows_input(t) {
            w::input_mark(c, g.meter.cx(), g.meter.bottom() + 3.0);
        }
        c.text(
            Face::Mono,
            7.5,
            g.db.cx(),
            g.db.y,
            Align::Center,
            pal.text,
            1.0,
            &w::db_text(t.volume_db),
        );
        mod_mark(c, g.fader, t, ctx);
        w::toggle(c, g.mute, pal, "M", t.mute, Rgb(226, 170, 60));
        w::toggle(c, g.solo, pal, "S", t.solo, Rgb(120, 190, 120));
        // 1.6.6 mix: the first inserts as chips over the FX chip.
        if g.slots.h > 0.0 {
            let ins = super::console::inserts(t);
            for (k, sl) in ins.iter().take(self.compact_rows(g)).enumerate() {
                let cr = Self::compact_chip_rect(g, k);
                let sel = self.slot_sel == Some(sl.id);
                c.rrect(cr, 2.5, pal.inset, 1.0);
                if sel {
                    c.rrect_stroke(cr, 2.5, pal.accent, 1.0, 1.0);
                }
                super::inserts::draw_slot_mark(c, cr, sl);
                w::lamp(c, cr.x + 7.5, cr.cy(), 2.5, pal, !sl.bypass);
                // 1.19 cpu: the load bar.
                super::fxcpu::draw_bar(c, cr, ctx.status, sl.id);
                let full = crate::plugins::slot_name(sl);
                w::text_in(
                    c,
                    R::new(cr.x + 14.0, cr.y, cr.w - 15.0, cr.h),
                    Face::Sans,
                    7.5,
                    Align::Left,
                    if sl.bypass { pal.label } else { pal.text },
                    1.0,
                    super::record::short_plugin_name(&full.to_uppercase()),
                );
            }
        }
        // 1.6.5 ui: the FX chip: how many inserts (lit when one is
        // bypassed), or + FX to add the first.
        if g.fx.w > 0.0 {
            let ins = super::console::inserts(t);
            let off = ins.iter().any(|s| s.bypass);
            let label = if ins.is_empty() {
                "+ FX".to_string()
            } else {
                format!("FX {}", ins.len())
            };
            w::button(c, g.fx, pal, "", false, !ins.is_empty() && !off);
            w::text_in(
                c,
                g.fx.shrink(2.0),
                Face::Sans,
                7.5,
                Align::Center,
                if off {
                    Rgb(236, 168, 52)
                } else if ins.is_empty() {
                    pal.label
                } else {
                    pal.text
                },
                1.0,
                &label,
            );
        }
    }

    fn draw_strip(&mut self, c: &mut Canvas, g: &StripG, t: &Track, ctx: &Ctx) {
        if self.compact() {
            return self.draw_compact(c, g, t, ctx);
        }
        if t.kind == TrackKind::Vca {
            return self.draw_vca(c, g, t, ctx, false);
        }
        let pal = ctx.pal;
        let sel = ctx.ui.is_picked(t.id);
        let a = g.all;
        let bus = t.kind == TrackKind::Bus;
        c.gradient(
            a,
            4.0,
            pal.chassis_hi.mix(pal.accent, if sel { 0.08 } else { 0.0 }),
            pal.chassis_lo,
        );
        c.rrect_stroke(a, 4.0, Rgb::BLACK, 0.5, 1.0);
        // 1.17 mix: a folder looks like one (a tint in its colour).
        let folder = t.x.folder;
        if folder {
            super::mixlook::folder_tint(c, a, 4.0, w::track_color(t.color, pal));
        }
        // 1.19 mix: a return's or a group's plate and tint.
        let role = super::mixlook::role(ctx.project, t).filter(|_| bus && !folder);
        if let Some(rl) = role {
            super::mixlook::role_tint(c, a, 4.0, rl, w::track_color(t.color, pal));
        }
        if bus && !folder {
            c.rect(
                R::new(a.x + 1.0, a.y + 24.0, a.w - 2.0, 1.0),
                pal.accent,
                0.35,
            );
        }
        // Name plate.
        let col = w::track_color(t.color, pal);
        c.rrect(
            R::new(g.name.x + 3.0, g.name.y + 3.0, g.name.w - 6.0, 4.0),
            2.0,
            col,
            1.0,
        );
        let bus = t.kind == TrackKind::Bus;
        // 1.17 mix: a folder's FOLDER tag where a bus has BUS, its name
        // between the tag and the folder arrow, shrunk before it is cut.
        let name_r = if folder {
            let tw = super::mixlook::folder_tag(c, g.name.x + 5.0, g.name.y + 15.0, col, false);
            let x0 = g.name.x + 5.0 + tw + 3.0;
            R::new(
                x0,
                g.name.y + 8.0,
                (g.name.right() - 22.0 - x0).max(8.0),
                14.0,
            )
        } else {
            let inset = if role.is_some() {
                46.0
            } else if bus {
                34.0
            } else {
                6.0
            };
            R::new(
                g.name.x + inset,
                g.name.y + 8.0,
                g.name.w - 2.0 * inset,
                14.0,
            )
        };
        let cut = super::mixlook::draw_name(
            c,
            name_r,
            t,
            10.0,
            7.0,
            Align::Center,
            if sel { pal.accent } else { pal.text },
            1.0,
        );
        self.name_cut.borrow_mut().insert(t.id, cut);
        if let Some(rl) = role {
            super::mixlook::role_tag(c, g.name.x + 6.0, g.name.y + 15.0, rl, col, false);
        } else if bus && !folder {
            w::bus_tag(c, g.name.x + 6.0, g.name.y + 15.0, pal, false);
        }
        if let Some(gid) = t.x.group {
            w::group_tag(
                c,
                g.name.x + 6.0,
                g.name.y + 15.0,
                gid,
                ctx.status.groups_off,
                pal,
            );
        }
        // 1.6.1 route: the VCA it follows, at the plate's right end.
        if let Some(v) = w::vca_label(t, ctx.project) {
            let tw = c.text_width(Face::Sans, 7.5, &v, 0.8) + 8.0;
            w::vca_tag(c, g.name.right() - 6.0 - tw, g.name.y + 15.0, &v, pal);
        }
        // Trim.
        let kn = |db: f32| (db + 24.0) / 48.0;
        w::small_knob(
            c,
            g.trim.x + 14.0,
            g.trim.cy(),
            24.0,
            kn(t.gain_db),
            true,
            pal,
            self.hot(t.id, KnobWhat::Trim),
        );
        c.text_spaced(
            Face::Sans,
            8.0,
            g.trim.x + 32.0,
            g.trim.y + 6.0,
            Align::Left,
            pal.label,
            1.0,
            "TRIM",
            1.0,
        );
        c.text(
            Face::Mono,
            8.0,
            g.trim.x + 32.0,
            g.trim.y + 17.0,
            Align::Left,
            pal.text,
            1.0,
            &format!("{} dB", w::db_text(t.gain_db)),
        );
        // Slots.
        let rows = Self::slot_rows(t);
        let inst = t.kind == TrackKind::Instrument;
        for k in 0..=SLOTS {
            let rr = R::new(
                g.slots.x,
                g.slots.y + k as f32 * SLOT_H,
                g.slots.w,
                SLOT_H - 2.0,
            );
            if k < rows.len() {
                if k == SLOTS && rows.len() > SLOTS + 1 {
                    c.text(
                        Face::Sans,
                        8.0,
                        rr.cx(),
                        rr.y + 3.0,
                        Align::Center,
                        pal.label,
                        1.0,
                        &format!("+{} more", rows.len() - SLOTS),
                    );
                    break;
                }
                self.draw_slot(c, rr, rows[k], inst && k == 0, ctx);
            } else {
                if k == rows.len() {
                    self.draw_slot(c, rr, None, false, ctx);
                }
                break;
            }
        }
        if let Some(MixDrag::Slot { id, to, .. }) = &self.drag {
            if t.slots().any(|s| s.id == *id) {
                let off = if inst { 1 } else { 0 };
                let y = g.slots.y + (*to + off) as f32 * SLOT_H - 1.5;
                c.rect(R::new(g.slots.x, y, g.slots.w, 2.0), pal.accent, 1.0);
            }
        }
        // Sends.
        if !bus
            || !t.sends.is_empty()
            || ctx
                .project
                .tracks
                .iter()
                .filter(|b| b.kind == TrackKind::Bus)
                .count()
                > 1
        {
            c.text_spaced(
                Face::Sans,
                8.0,
                g.sends.x,
                g.sends.y,
                Align::Left,
                pal.label,
                1.0,
                "SENDS",
                1.0,
            );
            for (i, s) in t.sends.iter().take(SENDS).enumerate() {
                let rr = R::new(
                    g.sends.x,
                    g.sends.y + 12.0 + i as f32 * SEND_H,
                    g.sends.w,
                    SEND_H - 2.0,
                );
                let to = ctx
                    .project
                    .track(s.to)
                    .map(|b| w::track_name(b))
                    .unwrap_or_else(|| "?".into());
                w::small_knob(
                    c,
                    rr.x + 8.0,
                    rr.cy(),
                    16.0,
                    w::fader_pos(s.level_db),
                    false,
                    pal,
                    self.hot(t.id, KnobWhat::Send(i)),
                );
                w::text_in(
                    c,
                    R::new(rr.x + 19.0, rr.y, rr.w - 46.0, rr.h),
                    Face::Sans,
                    8.5,
                    Align::Left,
                    pal.text,
                    1.0,
                    &to,
                );
                let pr = R::new(rr.right() - 26.0, rr.y + 3.0, 26.0, rr.h - 6.0);
                w::toggle(
                    c,
                    pr,
                    pal,
                    if s.pre { "PRE" } else { "POST" },
                    s.pre,
                    pal.accent,
                );
            }
            let k = t.sends.len().min(SENDS);
            if t.sends.len() < SENDS || k < SENDS {
                let rr = R::new(
                    g.sends.x,
                    g.sends.y + 12.0 + k as f32 * SEND_H,
                    g.sends.w,
                    SEND_H - 4.0,
                );
                c.rrect_stroke(rr.shrink(0.5), 3.0, pal.label, 0.35, 1.0);
                c.text_spaced(
                    Face::Sans,
                    8.0,
                    rr.cx(),
                    rr.y + 3.5,
                    Align::Center,
                    pal.label,
                    1.0,
                    "+ SEND",
                    0.8,
                );
            }
            if t.sends.len() > SENDS {
                c.text(
                    Face::Sans,
                    7.5,
                    g.sends.right(),
                    g.sends.y,
                    Align::Right,
                    pal.label,
                    1.0,
                    &format!("{} more", t.sends.len() - SENDS),
                );
            }
        }
        // Pan.
        w::small_knob(
            c,
            g.pan.cx(),
            g.pan.y + 14.0,
            26.0,
            (t.pan + 1.0) * 0.5,
            true,
            pal,
            self.hot(t.id, KnobWhat::Pan),
        );
        let pt = if t.pan.abs() < 0.005 {
            "C".to_string()
        } else if t.pan < 0.0 {
            format!("L{:.0}", -t.pan * 100.0)
        } else {
            format!("R{:.0}", t.pan * 100.0)
        };
        c.text(
            Face::Mono,
            7.5,
            g.pan.cx(),
            g.pan.y + 28.0,
            Align::Center,
            pal.label,
            1.0,
            &pt,
        );
        c.text_spaced(
            Face::Sans,
            8.0,
            g.pan.x,
            g.pan.y + 2.0,
            Align::Left,
            pal.label,
            1.0,
            "PAN",
            1.0,
        );
        // Fader, meter, readout, buttons.
        let fh = matches!(&self.drag, Some(MixDrag::Fader { track, .. }) if *track == t.id);
        w::fader(c, g.fader, t.volume_db, pal, fh);
        w::meter(c, g.meter, &[0.0, 0.0], &[], pal);
        if w::shows_input(t) {
            w::input_mark(c, g.meter.cx(), g.meter.bottom() + 3.0);
        }
        c.text(
            Face::Mono,
            8.5,
            g.db.cx(),
            g.db.y,
            Align::Center,
            pal.text,
            1.0,
            &format!("{} dB", w::db_text(t.volume_db)),
        );
        mod_mark(c, g.fader, t, ctx);
        w::toggle(c, g.mute, pal, "M", t.mute, Rgb(226, 170, 60));
        w::toggle(c, g.solo, pal, "S", t.solo, Rgb(120, 190, 120));
        w::toggle(c, g.phase, pal, "Ø", t.phase, pal.accent);
    }

    fn hot(&self, track: u32, what: KnobWhat) -> bool {
        matches!(&self.drag, Some(MixDrag::Knob { track: t, what: w, .. }) if *t == track && *w == what)
    }

    fn draw_master(&mut self, c: &mut Canvas, g: &MasterG, ctx: &Ctx) {
        let pal = ctx.pal;
        let m = &ctx.project.master;
        let a = g.all;
        c.gradient(a, 4.0, pal.chassis_hi.mix(pal.accent, 0.05), pal.chassis_lo);
        c.rrect_stroke(a, 4.0, Rgb::BLACK, 0.55, 1.0);
        c.retro_dots(a.x + 10.0, a.y + 8.0, 1.5, 1.0, pal.text, None, "MASTER");
        w::lcd(c, g.lcd, pal);
        // The limiter.
        w::toggle(c, g.limiter, pal, "LIMIT", m.limiter, pal.accent);
        let n = (m.ceiling_db + 6.0) / 6.0;
        w::small_knob(
            c,
            g.ceiling.x + 14.0,
            g.ceiling.cy(),
            24.0,
            n,
            false,
            pal,
            self.hot(0, KnobWhat::Ceiling),
        );
        c.text_spaced(
            Face::Sans,
            8.0,
            g.ceiling.x + 30.0,
            g.ceiling.y + 6.0,
            Align::Left,
            pal.label,
            1.0,
            "CEILING",
            0.8,
        );
        c.text(
            Face::Mono,
            8.0,
            g.ceiling.x + 30.0,
            g.ceiling.y + 17.0,
            Align::Left,
            pal.text,
            1.0,
            &format!("{:.1} dB", m.ceiling_db),
        );
        // HEAT.
        let h = m.heat;
        w::small_knob(
            c,
            g.heat.x + 14.0,
            g.heat.cy(),
            24.0,
            h.amount,
            false,
            pal,
            matches!(&self.drag, Some(MixDrag::Heat { .. })),
        );
        if h.on() {
            c.circle(
                g.heat.x + 14.0,
                g.heat.cy(),
                14.0,
                Rgb(255, 90, 40),
                0.10 + 0.2 * h.amount,
            );
        }
        c.text_spaced(
            Face::Sans,
            8.0,
            g.heat.x + 30.0,
            g.heat.y + 4.0,
            Align::Left,
            if h.on() { Rgb(240, 120, 70) } else { pal.label },
            1.0,
            "HEAT",
            0.8,
        );
        c.text(
            Face::Mono,
            8.0,
            g.heat.x + 30.0,
            g.heat.y + 15.0,
            Align::Left,
            pal.text,
            1.0,
            &if h.on() {
                format!("{:.0}%", h.amount * 100.0)
            } else {
                "off".into()
            },
        );
        w::toggle(
            c,
            g.heat_ab,
            pal,
            "A/B",
            self.console.compare,
            Rgb(110, 200, 240),
        );
        // Master effects.
        for k in 0..4 {
            let rr = R::new(
                g.slots.x,
                g.slots.y + k as f32 * SLOT_H,
                g.slots.w,
                SLOT_H - 2.0,
            );
            match m.fx.get(k) {
                // 1.8.0 master: a character shows its AMOUNT.
                Some(s) if (k < 3 || m.fx.len() == 4) && m.look.character_of(s.id).is_some() => {
                    let i = m.look.character_of(s.id).unwrap_or(0);
                    self.draw_character(c, rr, s, i, &m.look.characters[i], pal);
                }
                Some(s) if k < 3 || m.fx.len() == 4 => self.draw_slot(c, rr, Some(s), false, ctx),
                Some(_) => {
                    c.text(
                        Face::Sans,
                        8.0,
                        rr.cx(),
                        rr.y + 3.0,
                        Align::Center,
                        pal.label,
                        1.0,
                        &format!("+{} more", m.fx.len() - 3),
                    );
                }
                None => {
                    self.draw_slot(c, rr, None, false, ctx);
                    break;
                }
            }
        }
        let fh = matches!(&self.drag, Some(MixDrag::Fader { track: 0, .. }));
        w::fader(c, g.fader, m.volume_db, pal, fh);
        w::meter(c, g.meter, &[0.0, 0.0], &[], pal);
        c.text(
            Face::Mono,
            8.5,
            g.db.cx(),
            g.db.y,
            Align::Center,
            pal.text,
            1.0,
            &format!("{} dB", w::db_text(m.volume_db)),
        );
        w::button(c, g.export, pal, "EXPORT", false, false);
        w::button(c, g.presets, pal, "MASTER...", false, !m.look.is_empty());
    }

    // 1.8.0 master
    /// A character's row on the master: its name, AMOUNT in % and a knob
    /// that turns it (drag, wheel; a double-click: 50 %).
    fn draw_character(
        &self,
        c: &mut Canvas,
        r: R,
        s: &Slot,
        index: usize,
        ch: &crate::masters::Character,
        pal: &niruaudio::gui::theme::Palette,
    ) {
        c.rrect(r, 3.0, pal.inset, 1.0);
        if self.slot_sel == Some(s.id) {
            c.rrect_stroke(r, 3.0, pal.accent, 1.0, 1.2);
        }
        super::inserts::draw_mark(c, r, &s.plugin, !s.bypass);
        w::lamp(c, r.x + 7.5, r.cy(), 3.0, pal, !s.bypass);
        let label = format!("{} {:.0}%", ch.name, ch.amount * 100.0);
        w::text_in(
            c,
            R::new(r.x + 14.0, r.y, r.w - 46.0, r.h),
            Face::Sans,
            8.5,
            Align::Left,
            if s.bypass { pal.label } else { pal.accent },
            1.0,
            &label,
        );
        if r.w >= 80.0 {
            let k = Self::macro_rect(r);
            let hot = matches!(&self.drag, Some(MixDrag::Amount { index: i, .. }) if *i == index);
            w::small_knob(c, k.cx(), k.cy(), k.w, ch.amount, false, pal, hot);
        }
    }

    /// AMOUNT of master character `index` to `v`, with what to say.
    pub(super) fn set_amount(index: usize, v: f32, ctx: &Ctx, out: &mut Vec<Action>) {
        let p = ctx.project;
        if let Some(op) = crate::masters::amount_op(p, index, v) {
            let name = p.master.look.characters[index].name.clone();
            out.push(Action::Op(op));
            out.push(Action::Say(format!(
                "{name} AMOUNT {:.0} %",
                v.clamp(0.0, 1.0) * 100.0
            )));
        }
    }
}

impl MixView {
    fn body_draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        self.last_r.set(r);
        let pal = ctx.pal;
        let n = ctx.project.mix_shown().len();
        let (a, content) = Self::area(r, n, self.compact());
        self.scroll = self.scroll.clamp(0.0, (content - a.w).max(0.0));
        c.rect(r, pal.chassis_lo.mix(Rgb::BLACK, 0.15), 1.0);
        for (i, g) in self.strips(r, ctx) {
            let t = ctx.project.tracks[i].clone();
            // Strips cut at the master's edge are drawn whole underneath it.
            self.draw_strip(c, &g, &t, ctx);
            // 1.6.2 folders
            if t.x.folder || t.x.parent.is_some() {
                fold_mark(c, &g, &t, ctx);
            }
        }
        // 1.6.3 edmix: the room after the last channel is one free bay
        // with + TRACK and + BUS.
        if let Some(bay) = self.free_bay(r, n) {
            free_plate(c, bay, pal);
            if let Some((t, b)) = free_bay_buttons(bay, bay.y + 30.0) {
                let hot = |q: R| self.bay_hover.is_some_and(|(x, y)| q.contains(x, y));
                w::button(c, t, pal, "+ TRACK", hot(t), false);
                w::button(c, b, pal, "+ BUS", hot(b), false);
                c.text(
                    Face::Sans,
                    8.5,
                    b.cx(),
                    b.bottom() + 8.0,
                    Align::Center,
                    pal.label,
                    0.8,
                    "N  ·  Ctrl+B",
                );
            }
        }
        if n == 0 {
            c.text(
                Face::Sans,
                13.0,
                a.cx(),
                a.cy(),
                Align::Center,
                pal.label,
                1.0,
                "No tracks yet: N adds one, Ctrl+B a bus.",
            );
        }
        // The scroll bar (1.11.0 nav: ui/scrollbar.rs).
        let hot = self.bar_hot || matches!(self.drag, Some(MixDrag::Bar { .. }));
        self.scroll_bar(r, n).draw(c, pal, hot);
        // The master.
        let mr = R::new(r.right() - MASTER_W, r.y, MASTER_W, r.h);
        c.rect(mr, pal.chassis_lo, 1.0);
        c.rect(R::new(mr.x, r.y, 1.0, r.h), Rgb::BLACK, 0.5);
        let g = self.master(r);
        self.draw_master(c, &g, ctx);
    }

    fn body_overlay(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) -> Vec<R> {
        let pal = ctx.pal;
        let mut out = Vec::new();
        let now = Instant::now();
        let mut meters = self.meters.borrow_mut();
        let mut upd = |id: u32, l: f32, rr: f32| -> Hold {
            let h = meters.entry(id).or_default();
            let (dt, _) = super::glide::since(h.seen);
            h.seen = Some(now);
            h.l = super::glide::fall(h.l, l, dt);
            h.r = super::glide::fall(h.r, rr, dt);
            if l >= h.hl || rr >= h.hr {
                h.hl = h.hl.max(l);
                h.hr = h.hr.max(rr);
                h.at = Some(now);
            } else if h
                .at
                .is_none_or(|t| now.duration_since(t).as_millis() > 1500)
            {
                h.hl = super::glide::hold_fall(h.hl, dt);
                h.hr = super::glide::hold_fall(h.hr, dt);
            }
            *h
        };
        let master_x = r.right() - MASTER_W;
        // 1.17 mix: the average (RMS) and the clip mark with the peaks.
        super::mixlook::step_all(ctx.status);
        for (i, g) in self.strips(r, ctx) {
            let t = &ctx.project.tracks[i];
            let m = ctx.status.meters.iter().find(|m| m.id == t.id);
            // Input only for armed or monitoring tracks, in its own colour.
            let (l, rr, input) = w::track_level(t, m);
            let h = upd(t.id, l, rr);
            if g.meter.right() >= master_x || g.meter.x <= r.x || t.kind == TrackKind::Vca {
                continue;
            }
            let b = super::mixlook::ball(t.id);
            if h.l > 0.0 || h.r > 0.0 || h.hl > 0.0 || h.hr > 0.0 {
                let led = if input { w::INPUT_LED } else { pal.led };
                w::meter_in(c, g.meter, None, &[h.l, h.r], &[h.hl, h.hr], pal, led);
                if !input {
                    super::mixlook::rms_over(c, g.meter, b.rms());
                }
                out.push(g.meter.grow(1.0));
            }
            if b.clip && !input {
                super::mixlook::clip_mark(c, g.meter, true);
                out.push(super::mixlook::clip_rect(g.meter).grow(1.0));
            }
        }
        let g = self.master(r);
        let st = ctx.status;
        let h = upd(0, st.master[0], st.master[1]);
        let b = super::mixlook::ball(0);
        if h.l > 0.0 || h.r > 0.0 || h.hl > 0.0 || h.hr > 0.0 {
            w::meter(c, g.meter, &[h.l, h.r], &[h.hl, h.hr], pal);
            super::mixlook::rms_over(c, g.meter, b.rms());
            out.push(g.meter.grow(1.0));
        }
        if b.clip {
            super::mixlook::clip_mark(c, g.meter, true);
            out.push(super::mixlook::clip_rect(g.meter).grow(1.0));
        }
        // Loudness in the master's LCD.
        let lr = g.lcd.shrink(3.0);
        c.rect(lr, pal.lcd_bg, 1.0);
        let fmt = |v: f32| {
            if v <= -69.0 || !v.is_finite() {
                " --.-".to_string()
            } else {
                format!("{v:5.1}")
            }
        };
        let tp = crate::model::gain_to_db(st.true_peak);
        let rows = [
            ("M", fmt(st.lufs_m)),
            ("S", fmt(st.lufs_s)),
            ("I", fmt(st.lufs_i)),
            ("TP", fmt(tp)),
        ];
        for (k, (lab, v)) in rows.iter().enumerate() {
            let y = lr.y + 3.0 + k as f32 * 18.0;
            c.text_spaced(
                Face::Sans,
                8.0,
                lr.x + 4.0,
                y + 2.5,
                Align::Left,
                pal.lcd_on,
                0.75,
                lab,
                0.6,
            );
            let warn = *lab == "TP" && tp > -1.0 && st.true_peak > 0.0;
            let vh = 12.0;
            let vx = lr.right() - 34.0 - super::seg::width(" -88.8", vh);
            super::seg::text(
                c,
                vx + super::seg::width(" -88.8", vh) - super::seg::width(v, vh),
                y + 1.5,
                vh,
                if warn { pal.warn } else { pal.lcd_on },
                Some((pal.lcd_on, 0.06)),
                v,
            );
            c.text_spaced(
                Face::Sans,
                7.5,
                lr.right() - 3.0,
                y + 3.5,
                Align::Right,
                pal.lcd_on,
                0.6,
                if *lab == "TP" { "dBTP" } else { "LUFS" },
                0.3,
            );
        }
        if st.reduction > 0.1 {
            c.text(
                Face::Mono,
                7.5,
                lr.right() - 3.0,
                lr.bottom() - 10.0,
                Align::Right,
                pal.warn,
                1.0,
                &format!("GR {:.1}", st.reduction),
            );
        }
        out.push(lr);
        out
    }

    fn body_overlay_look(&self, _r: R, ctx: &Ctx) -> u64 {
        let st = ctx.status;
        let mut h: u64 = 7;
        let mut mix = |v: f32| h = h.wrapping_mul(31).wrapping_add((v * 300.0) as u64);
        for t in &ctx.project.tracks {
            let (l, r, input) = w::track_level(t, st.meters.iter().find(|m| m.id == t.id));
            mix(l);
            mix(r);
            mix(input as u8 as f32);
        }
        mix(st.master[0]);
        mix(st.master[1]);
        mix(st.lufs_m);
        mix(st.lufs_s);
        mix(st.lufs_i);
        mix(st.true_peak);
        for v in self.meters.borrow().values() {
            mix(v.l + v.r * 3.0 + v.hl * 7.0 + v.hr * 11.0);
        }
        h ^ super::mixlook::look()
    }

    fn body_mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        self.last_r.set(r);
        match m.ev {
            MouseEv::Down { button, double } => {
                // 1.6.3 edmix: + TRACK and + BUS in the free bay.
                let n = ctx.project.mix_shown().len();
                if let Some(bay) = self.free_bay(r, n).filter(|_| self.menu.is_none()) {
                    if bay.contains(m.x, m.y) {
                        if let Some((t, b)) = free_bay_buttons(bay, bay.y + 30.0) {
                            if button == 1 && (t.contains(m.x, m.y) || b.contains(m.x, m.y)) {
                                free_bay_act(b.contains(m.x, m.y), ctx, &self.reqs, out);
                            }
                        }
                        return true;
                    }
                }
                let taken = self.down(m, button, double, r, ctx, out);
                // A hand holds a control: the engine writes automation.
                if let Some(param) = self.drag.as_ref().and_then(touch_param) {
                    out.push(Action::Send(ToEngine::Touch {
                        slot: 0,
                        param,
                        on: true,
                    }));
                }
                taken
            }
            MouseEv::Drag => self.dragged(m, r, ctx, out),
            MouseEv::Up { .. } => {
                if let Some(param) = self.drag.as_ref().and_then(touch_param) {
                    out.push(Action::Send(ToEngine::Touch {
                        slot: 0,
                        param,
                        on: false,
                    }));
                }
                if let Some(MixDrag::Macro { slot, i, .. }) = &self.drag {
                    let (slot, i) = (*slot, *i);
                    let n = ctx
                        .project
                        .slot(slot)
                        .and_then(|s| self.macro_value(s))
                        .map(|(_, n)| n)
                        .unwrap_or(0.0);
                    self.set_macro(slot, i, n, crate::ipc::ParamGesture::End, out);
                }
                if let Some(MixDrag::Slot { id, from, to, y0 }) = self.drag.take() {
                    if from != to {
                        let index = if to > from { to - 1 } else { to };
                        out.push(Action::Op(Op::MoveSlot { id, index }));
                    } else if (m.y - y0).abs() < 4.0 {
                        // 1.6.6 mix: a click (no drag) opens it.
                        out.push(Action::Send(ToEngine::OpenEditor {
                            slot: id,
                            toggle: true,
                        }));
                    }
                    out.push(Action::Redraw);
                } else if self.drag.take().is_some() {
                    out.push(Action::Redraw);
                }
                true
            }
            // 1.11.0 nav: smooth scrolling moves the channels; over a
            // fader or knob it comes as whole clicks (false).
            MouseEv::Smooth { dx, dy } => {
                if dy != 0.0 && !m.mods.shift && self.wheel_control(m, dy, r, ctx).is_some() {
                    return false;
                }
                let d = if dx != 0.0 { dx } else { -dy };
                self.scroll += d * 60.0;
                out.push(Action::Redraw);
                true
            }
            MouseEv::Wheel { dx, dy } => {
                // 1.19 mix: Alt+wheel on an insert: its MIX.
                if m.mods.alt && dy != 0.0 {
                    if let Some(id) = self.hover_slot {
                        let a = super::fxcpu::wheel_mix(ctx.project, id, dy, m.mods.ctrl);
                        if !a.is_empty() {
                            out.extend(a);
                            return true;
                        }
                    }
                }
                // Over a fader or knob: change it; elsewhere scroll.
                if dy != 0.0 && !m.mods.shift {
                    if let Some(a) = self.wheel_control(m, dy, r, ctx) {
                        out.push(a);
                        return true;
                    }
                }
                let d = if dx != 0.0 { dx } else { -dy };
                self.scroll += d * 60.0;
                out.push(Action::Redraw);
                true
            }
            MouseEv::Move => {
                let mut hs = None;
                // 1.17 mix: the name under the mouse (its tooltip).
                let nh = self
                    .strips(r, ctx)
                    .into_iter()
                    .find(|(_, g)| {
                        R::new(g.name.x + 2.0, g.name.y + 3.0, g.name.w - 4.0, 18.0)
                            .contains(m.x, m.y)
                    })
                    .and_then(|(i, _)| ctx.project.tracks.get(i).map(|t| t.id));
                if nh != self.name_hover {
                    self.name_hover = nh;
                    out.push(Action::Redraw);
                }
                for (i, g) in self.strips(r, ctx) {
                    if g.slots.contains(m.x, m.y) && !self.compact() {
                        let t = &ctx.project.tracks[i];
                        let k = ((m.y - g.slots.y) / SLOT_H).floor() as usize;
                        hs = Self::slot_rows(t).get(k).copied().flatten().map(|s| s.id);
                    }
                }
                let mg = self.master(r);
                if mg.slots.contains(m.x, m.y) {
                    let k = ((m.y - mg.slots.y) / SLOT_H).floor() as usize;
                    hs = ctx.project.master.fx.get(k).map(|s| s.id);
                }
                if hs != self.hover_slot {
                    self.hover_slot = hs;
                    out.push(Action::Redraw);
                }
                // 1.11.0 nav: the scroll bar lights under the mouse.
                let bar = self.scroll_bar(r, ctx.project.mix_shown().len());
                let on_bar = bar.needed() && bar.at.grow(3.0).contains(m.x, m.y);
                if on_bar != self.bar_hot {
                    self.bar_hot = on_bar;
                    out.push(Action::Redraw);
                }
                // 1.6.3 edmix: the free bay's buttons light under the mouse.
                let n = ctx.project.mix_shown().len();
                let bh = self
                    .free_bay(r, n)
                    .and_then(|bay| free_bay_buttons(bay, bay.y + 30.0))
                    .and_then(|(t, b)| {
                        [t, b]
                            .into_iter()
                            .find(|q| q.contains(m.x, m.y))
                            .map(|q| (q.cx(), q.cy()))
                    });
                if bh != self.bay_hover {
                    self.bay_hover = bh;
                    out.push(Action::Redraw);
                }
                false
            }
            MouseEv::Leave => {
                if self.hover_slot.take().is_some()
                    | self.name_hover.take().is_some()
                    | self.bay_hover.take().is_some()
                    | std::mem::take(&mut self.bar_hot)
                {
                    out.push(Action::Redraw);
                }
                false
            }
        }
    }

    fn body_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        match k.key {
            Some(Key::Delete) | Some(Key::Backspace) => {
                self.console.sel_slot = None;
                if let Some(id) = self.slot_sel.take() {
                    if ctx.project.slot(id).is_some() {
                        out.push(Action::Op(Op::RemoveSlot { id }));
                        return true;
                    }
                }
                false
            }
            Some(Key::Enter) => {
                if let Some(id) = self.slot_sel {
                    out.push(Action::Send(ToEngine::OpenEditor {
                        slot: id,
                        toggle: false,
                    }));
                    return true;
                }
                false
            }
            Some(Key::Left) | Some(Key::Right) if !k.ctrl && !k.alt => {
                // 1.6.2 folders: through the strips Mix shows.
                let shown = ctx.project.mix_shown();
                let n = shown.len();
                if n == 0 {
                    return false;
                }
                let cur = ctx
                    .ui
                    .track
                    .and_then(|id| shown.iter().position(|i| ctx.project.tracks[*i].id == id));
                let k = match (cur, k.key == Some(Key::Left)) {
                    (None, _) => 0,
                    (Some(i), true) => i.saturating_sub(1),
                    (Some(i), false) => (i + 1).min(n - 1),
                };
                let (i, k) = (shown[k], k);
                // Keep it in sight.
                let r = self.last_r.get();
                let (a, _) = Self::area(r, n, self.compact());
                let sw = Self::strip_w(r, n, self.compact());
                let x = 6.0 + k as f32 * sw;
                if x - self.scroll < 0.0 {
                    self.scroll = x - 6.0;
                } else if x + sw - self.scroll > a.w {
                    self.scroll = x + sw - a.w + 6.0;
                }
                out.push(Action::SelectTrack(Some(ctx.project.tracks[i].id)));
                true
            }
            Some(Key::Up) | Some(Key::Down) if !k.alt => {
                // The selected track's fader by 1 dB (Shift 0.1, Ctrl 6).
                let Some(t) = ctx.ui.track.and_then(|id| ctx.project.track(id)) else {
                    return false;
                };
                let step = if k.shift {
                    0.1
                } else if k.ctrl {
                    6.0
                } else {
                    1.0
                };
                let d = if k.key == Some(Key::Up) { step } else { -step };
                let v = if t.volume_db <= -100.0 {
                    -60.0
                } else {
                    (t.volume_db + d).clamp(-144.0, 6.0)
                };
                out.push(Action::Op(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Volume(v),
                }));
                true
            }
            _ => false,
        }
    }

    fn body_hint(&self, ctx: &Ctx) -> String {
        // 1.9.0 hw: a hardware insert under the mouse says how it is.
        if let Some(s) = self.hover_slot.and_then(|id| ctx.project.slot(id)) {
            if s.plugin == crate::hwinsert::SLUG {
                let name = crate::plugins::slot_name(s);
                return match super::inserts::hw_note(s) {
                    Some(n) => format!("{name}: {n}  ·  click: its panel (PING, PRINT, CAPTURE)"),
                    None => format!(
                        "{name}: your gear, out and back in  ·  click: its panel  ·  right-click: PING, REARM, PRINT"
                    ),
                };
            }
        }
        "Drag faders and knobs (Shift fine)  ·  click a plugin to open it, right-click for its menu  ·  ? all keys"
            .into()
    }

    fn body_keys(&self, _ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
        vec![
            ("Drag, wheel", "Faders and knobs"),
            ("Shift+drag", "Fine"),
            // 1.11.0 nav
            (
                "Wheel, touchpad, bar at the bottom",
                "Scroll the channels (drag the bar, click beside it to page)",
            ),
            ("Double-click a control", "Back to its default"),
            ("Click a plugin", "Open its editor"),
            ("Click a plugin's light", "Bypass it"),
            ("Drag a plugin", "Reorder"),
            (
                "Right-click a plugin",
                "Bypass, replace, remove, copy to the selected channels",
            ),
            (
                "Click an empty send",
                "A new reverb or delay return, or a bus",
            ),
            ("Up / Down", "The selected track's fader"),
            ("Left / Right", "Select a track"),
            (
                "Right-click a channel's name",
                "Duplicate, rename, freeze, template, delete, colour",
            ),
            ("Ctrl+Alt+D", "Duplicate the selected track"),
            ("Delete", "Remove the selected plugin"),
            // 1.9.0 hw
            (
                "Click a HARDWARE INSERT",
                "Its panel: OUT, IN, SEND, RETURN, MIX, PHASE, PING (P), PRINT, CAPTURE",
            ),
            ("Escape (a real-time render)", "Cancel it"),
        ]
    }
}

impl View for MixView {
    fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        // 1.17 mix: NAME... or NOTE... from a version's menu.
        if let Some((slot, note)) = super::mixvers_ui::take_edit() {
            let mut ed = niruaudio::gui::textfield::TextEdit::new(&super::mixvers_ui::edit_start(
                ctx.project,
                slot,
                note,
            ))
            .with_max_len(if note { 120 } else { 40 });
            ed.select_all();
            self.ver_edit = Some((slot, note, ed));
        }
        let (hdr, body) = self.split(r);
        self.ref_drawn.set(self.hdr_look(ctx));
        self.ref_stale.set(false);
        self.draw_header(c, hdr, ctx);
        // 1.6.1 outs: the cue view's strips show the cue.
        let shown = self.cue_shown(ctx);
        let cctx = shown.as_deref().map(|p| Ctx { project: p, ..*ctx });
        let ctx = cctx.as_ref().unwrap_or(ctx);
        self.body_r.set(body);
        // 1.6.6 tracks: SHOW IN MIXER scrolls to the channel.
        if let Some(id) = REVEAL.with(|c| c.take()) {
            if self.mode == MixMode::Console {
                self.last_r.set(body);
            }
            self.reveal(id, ctx);
        }
        self.chip_rects.borrow_mut().clear();
        if let Some(rt) = &self.routing {
            // 1.19 mix: the ROUTING page instead of the channels.
            self.last_r.set(body);
            rt.draw(c, body, ctx);
        } else if self.mode == MixMode::Console {
            self.last_r.set(body);
            self.console.draw(c, body, ctx);
        } else {
            self.body_draw(c, body, ctx);
        }
        // 1.19 cpu: the insert under the mouse: its share of the block,
        // its latency, ahead or live, its MIX.
        if self.mode != MixMode::Console && self.track_menu.is_none() && self.menu.is_none() {
            let hit = self.hover_slot.and_then(|id| {
                self.chip_rects
                    .borrow()
                    .iter()
                    .find(|x| x.0 == id)
                    .map(|x| (id, x.1))
            });
            if let Some((id, cr)) = hit {
                if let Some(tip) = super::fxcpu::tip(ctx.status, ctx.project, id) {
                    w::tooltip(c, cr, body, ctx.pal, &tip);
                }
            }
        }
        // 1.6.5 tracks: the name being typed, over its channel.
        if let Some((id, ed)) = &self.rename {
            if let Some(nr) = self.name_rect(body, ctx, *id) {
                w::on_top(nr.grow(2.0));
                niruaudio::gui::textfield::draw_text_field(
                    c,
                    nr,
                    Some(ed),
                    "",
                    true,
                    true,
                    Default::default(),
                    ctx.pal,
                );
            }
        }
        if let Some(tm) = &self.track_menu {
            tm.draw(c, ctx.pal);
        }
        if let Some(mm) = &self.menu {
            mm.draw(c, ctx.pal);
        }
        self.media.poll(r);
        if self.media.is_open() {
            self.track_menu = None;
            self.menu = None;
        }
        self.media.draw(c, ctx.pal);
        // 1.6.3 edmix: the whole info when it was cut short.
        if self.info_tip && self.info_cut.get() && self.track_menu.is_none() {
            let og = self.outs_geo(Self::hdr_line(hdr));
            let at = R::new(
                og.info.0,
                hdr.y + 4.0,
                (og.info.1 - og.info.0).max(1.0),
                18.0,
            );
            w::tooltip(c, at, r, ctx.pal, &self.info_full(ctx));
        }
        // 1.17 mix: a version's NAME or NOTE typed over the info.
        if let Some((slot, note, ed)) = &self.ver_edit {
            let og = self.outs_geo(Self::hdr_line(hdr));
            let label = super::mixvers_ui::edit_label(*slot, *note);
            let lw = c.text_width(Face::Sans, 9.0, &label, 0.0) + 6.0;
            let x0 = og.info.0;
            let fr = R::new(
                x0 + lw,
                hdr.y + 4.0,
                (og.info.1 - x0 - lw).clamp(80.0, 320.0),
                HEADER_H - 8.0,
            );
            w::on_top(R::new(x0, fr.y, fr.right() - x0, fr.h).grow(2.0));
            c.rect(
                R::new(x0, fr.y, fr.right() - x0, fr.h),
                ctx.pal.chassis_hi,
                1.0,
            );
            c.text(
                Face::Sans,
                9.0,
                x0,
                hdr.y + 8.0,
                Align::Left,
                super::mixvers_ui::FIELD_EDGE,
                1.0,
                &label,
            );
            niruaudio::gui::textfield::draw_text_field(
                c,
                fr,
                Some(ed),
                "",
                true,
                true,
                Default::default(),
                ctx.pal,
            );
        } else if let (Some(slot), None, None) = (self.ver_hover, &self.track_menu, &self.menu) {
            let vr = Self::ver_rects(hdr)[slot as usize];
            w::tooltip(
                c,
                vr,
                r,
                ctx.pal,
                &super::mixvers_ui::tip(ctx.project, slot),
            );
        }
        // 1.17 mix: a strip's whole name when it did not show whole.
        if self.mode != MixMode::Console && self.track_menu.is_none() && self.menu.is_none() {
            let cut = self
                .name_hover
                .filter(|id| self.name_cut.borrow().get(id).copied().unwrap_or(false));
            if let Some((id, t)) = cut.and_then(|id| ctx.project.track(id).map(|t| (id, t))) {
                if let Some(nr) = self.name_rect(body, ctx, id) {
                    w::tooltip(c, nr, body, ctx.pal, &super::mixlook::name_tip(t));
                }
            }
        }
    }

    fn overlay(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) -> Vec<R> {
        let (hdr, body) = self.split(r);
        // 1.6.1 outs: the correlation meter moves while playing.
        let corr = self.outs_geo(hdr).corr;
        if let Some(cr) = corr {
            super::outs_ui::draw_corr(c, cr, ctx.status.correlation, ctx.pal);
        }
        let shown = self.cue_shown(ctx);
        let cctx = shown.as_deref().map(|p| Ctx { project: p, ..*ctx });
        let ctx = cctx.as_ref().unwrap_or(ctx);
        let mut v = if self.mode == MixMode::Console {
            self.console.overlay(c, body, ctx)
        } else {
            self.body_overlay(c, body, ctx)
        };
        v.extend(corr);
        v
    }

    /// The REF button follows the engine (a key or the drop): a full draw
    /// when it changed.
    fn needs_draw(&self) -> bool {
        self.ref_stale.get()
    }

    fn overlay_look(&self, r: R, ctx: &Ctx) -> u64 {
        let (_, body) = self.split(r);
        let rl = self.hdr_look(ctx);
        if rl != self.ref_drawn.get() {
            self.ref_stale.set(true);
        }
        let rl =
            rl.wrapping_mul(0x9E37_79B9) ^ super::outs_ui::corr_look(ctx).wrapping_mul(0x1000_0001);
        let shown = self.cue_shown(ctx);
        let cctx = shown.as_deref().map(|p| Ctx { project: p, ..*ctx });
        let ctx = cctx.as_ref().unwrap_or(ctx);
        if self.mode == MixMode::Console {
            // The needles move on their own: every tick while they do.
            self.console.overlay_look() ^ self.body_overlay_look(body, ctx) ^ rl
        } else {
            self.body_overlay_look(body, ctx) ^ rl
        }
    }

    // 1.17 mix: a version's NAME or NOTE takes the keys as typed.
    fn typing(&self) -> bool {
        self.ver_edit.is_some()
    }

    fn mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let (hdr, body) = self.split(r);
        // 1.19 mix: the ROUTING page takes the channels' place.
        if let Some(rt) = self.routing.as_mut() {
            if !hdr.contains(m.x, m.y) || !matches!(m.ev, MouseEv::Down { .. } | MouseEv::Move) {
                return rt.mouse(m, body, ctx, out);
            }
        }
        // 1.17 mix: the header's places as drawn (MIX LEVEL's room).
        self.hot.set(Self::hot_by(ctx).is_some());
        // 1.17 mix: a press elsewhere keeps what was typed.
        if let (MouseEv::Down { .. }, Some((slot, note, ed))) = (m.ev, &self.ver_edit) {
            if let Some(op) = super::mixvers_ui::edit_op(ctx.project, *slot, *note, ed.text()) {
                out.push(Action::Op(op));
            }
            self.ver_edit = None;
            out.push(Action::Redraw);
        }
        // 1.6.3 edmix: the header info's tooltip.
        if matches!(m.ev, MouseEv::Move | MouseEv::Leave) {
            let hl = Self::hdr_line(hdr);
            let og = self.outs_geo(hl);
            let over = matches!(m.ev, MouseEv::Move)
                && hl.contains(m.x, m.y)
                && m.x >= og.info.0
                && m.x < og.info.1
                && self.info_cut.get();
            if over != self.info_tip {
                self.info_tip = over;
                out.push(Action::Redraw);
            }
        }
        // 1.17 mix: the mix versions A, B, C.
        let vrs = Self::ver_rects(hdr);
        if matches!(m.ev, MouseEv::Move | MouseEv::Leave) {
            let vh = matches!(m.ev, MouseEv::Move)
                .then(|| super::mixvers_ui::hit(&vrs, m.x, m.y))
                .flatten();
            if vh != self.ver_hover {
                self.ver_hover = vh;
                out.push(Action::Redraw);
            }
        }
        if let MouseEv::Down { button, .. } = m.ev {
            if self.menu.is_none() && self.track_menu.is_none() {
                if let Some(slot) = super::mixvers_ui::hit(&vrs, m.x, m.y) {
                    self.ver_edit = None;
                    match super::mixvers_ui::click(ctx.project, slot, button) {
                        Some(a) => super::mixvers_ui::act(a, ctx.project, &self.reqs, out),
                        None => {
                            let vr = vrs[slot as usize];
                            self.menu = Some(super::menu::Menu::titled(
                                &format!("MIX {}", crate::mixversions::letter(slot)),
                                super::mixvers_ui::menu_rows(ctx.project, slot),
                                vr.x,
                                vr.bottom() + 2.0,
                                r,
                            ));
                        }
                    }
                    out.push(Action::Redraw);
                    return true;
                }
            }
        }
        // 1.17 mix: MIX LEVEL's GAIN STAGE and dismiss.
        if let MouseEv::Down { button: 1, .. } = m.ev {
            let hl = Self::hdr_line(hdr);
            if hl.contains(m.x, m.y) && Self::hot_by(ctx).is_some() {
                if let Some((_, sr, xr)) = Self::hint_geo(hl, &self.outs_geo(hl)) {
                    if sr.contains(m.x, m.y) {
                        gain_stage(ctx.project, out);
                        return true;
                    }
                    if xr.contains(m.x, m.y) {
                        out.push(Action::Op(crate::mixlevel::dismiss_op(ctx.project)));
                        out.push(Action::Say(
                            "MIX LEVEL hidden for this project (Ctrl+Z shows it again)".into(),
                        ));
                        return true;
                    }
                }
            }
        }
        // 1.6.1 outs: the header's cue chooser, monitor and cue toolbar.
        if let MouseEv::Down { button: 1, .. } = m.ev {
            if hdr.contains(m.x, m.y) {
                if let Some(h) = super::outs_ui::hit(&self.outs_geo(hdr), m.x, m.y) {
                    match h {
                        super::outs_ui::HdrHit::Cue(k) => {
                            out.push(Action::Ui(UiChange::CueView(k)));
                        }
                        // 1.20 listen: LISTEN opens its menu.
                        super::outs_ui::HdrHit::Listen => {
                            let g = self.outs_geo(hdr);
                            let hl = Self::hdr_line(hdr);
                            self.menu = Some(super::outs_ui::listen_menu(
                                &ctx.status.monitor,
                                super::outs_ui::xover(),
                                g.listen,
                                R::new(hl.x, hl.y, hl.w, self.body_r.get().bottom() - hl.y),
                            ));
                            out.push(Action::Redraw);
                        }
                        _ => {
                            let st = super::outs_ui::toggled(ctx.status.monitor, h);
                            out.push(Action::Send(ToEngine::SetMonitor { state: st }));
                            let names = ["A", "B", "C"].map(String::from);
                            out.push(Action::Say(super::outs_ui::say(&st, &names)));
                        }
                    }
                    return true;
                }
                if let Some(k) = self.cue {
                    let row = R::new(hdr.x, hdr.y + HEADER_H, hdr.w, super::outs_ui::CUE_ROW_H);
                    if let Some(h) = super::outs_ui::row_hit(row, m.x, m.y) {
                        out.push(Action::Op(super::outs_ui::row_op(h, ctx.project, k)));
                        return true;
                    }
                }
            }
        }
        // 1.6.5 tracks: a press outside the name being typed keeps it.
        if let (MouseEv::Down { .. }, Some((id, ed))) = (m.ev, &self.rename) {
            let inside = self
                .name_rect(self.body_r.get(), ctx, *id)
                .is_some_and(|nr| nr.contains(m.x, m.y));
            if inside {
                return true;
            }
            let (id, name) = (*id, ed.text().trim().to_string());
            if ctx
                .project
                .track(id)
                .is_some_and(|t| !name.is_empty() && name != t.name)
            {
                out.push(Action::Op(Op::SetTrack {
                    id,
                    field: TrackField::Name(name),
                }));
            }
            self.rename = None;
            out.push(Action::Redraw);
        }
        let from = out.len();
        let taken = self.mouse_main(m, r, ctx, out);
        if let Some(k) = self.cue {
            super::outs_ui::remap(&mut out[from..], k);
        }
        taken
    }

    fn key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let from = out.len();
        let shown = self.cue_shown(ctx);
        let cctx = shown.as_deref().map(|p| Ctx { project: p, ..*ctx });
        let taken = self.key_main(k, cctx.as_ref().unwrap_or(ctx), out);
        if let Some(c) = self.cue {
            super::outs_ui::remap(&mut out[from..], c);
        }
        taken
    }

    fn hint(&self, ctx: &Ctx) -> String {
        self.body_hint(ctx)
    }

    fn keys(&self, ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
        let mut k = self.body_keys(ctx);
        k.push(("V / Shift+V", "Next look: DEFAULT, COMPACT, CONSOLE"));
        // 1.19 mix
        k.push(("Ctrl+Alt+X", "ROUTING: every track's sends on one page"));
        k.push(("Alt+wheel on an insert", "Its MIX (Ctrl: 1 % steps)"));
        k.push(("Click a scribble strip", "CONSOLE: that channel wider"));
        k
    }
}

impl MixView {
    fn knob_value(t: &Track, what: KnobWhat, p: &Project) -> f32 {
        match what {
            KnobWhat::Trim => t.gain_db,
            KnobWhat::Pan => t.pan,
            KnobWhat::Send(i) => t
                .sends
                .get(i)
                .map(|s| w::fader_pos(s.level_db))
                .unwrap_or(0.0),
            KnobWhat::Ceiling => p.master.ceiling_db,
        }
    }

    fn knob_op(track: u32, what: KnobWhat, v: f32, t: Option<&Track>) -> Option<Op> {
        Some(match what {
            KnobWhat::Trim => Op::SetTrack {
                id: track,
                field: TrackField::Gain(v.clamp(-24.0, 24.0)),
            },
            KnobWhat::Pan => Op::SetTrack {
                id: track,
                field: TrackField::Pan(v.clamp(-1.0, 1.0)),
            },
            KnobWhat::Send(i) => {
                let s = t?.sends.get(i)?;
                Op::SetSend {
                    track,
                    index: i,
                    level_db: w::fader_db(v.clamp(0.0, 1.0)),
                    pre: s.pre,
                }
            }
            KnobWhat::Ceiling => Op::SetMaster {
                field: MasterField::Ceiling(v.clamp(-6.0, 0.0)),
            },
        })
    }

    /// Value change per pixel of a knob drag.
    fn knob_rate(what: KnobWhat) -> f32 {
        match what {
            KnobWhat::Trim => 0.2,
            KnobWhat::Pan => 0.01,
            KnobWhat::Send(_) => 0.005,
            KnobWhat::Ceiling => 0.05,
        }
    }

    fn knob_default(what: KnobWhat) -> f32 {
        match what {
            KnobWhat::Trim | KnobWhat::Pan => 0.0,
            KnobWhat::Send(_) => w::fader_pos(-12.0),
            KnobWhat::Ceiling => -1.0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        r: R,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        let n = ctx.project.mix_shown().len();
        // Scroll bar (1.11.0 nav: the thumb drags, the trough pages).
        let bar = self.scroll_bar(r, n);
        if bar.needed() && bar.at.grow(3.0).contains(x, y) {
            let bx = x.clamp(bar.at.x, bar.at.right() - 0.01);
            if let Some((hit, pos)) = bar.press(bx, bar.at.cy()) {
                self.scroll = pos as f32;
                if let super::scrollbar::Hit::Thumb { grab } = hit {
                    self.drag = Some(MixDrag::Bar { grab });
                }
            }
            out.push(Action::Redraw);
            return true;
        }
        let mg = self.master(r);
        // 1.17 mix: a click on a meter forgets its clip mark (Shift: every
        // meter's).
        if button == 1 {
            let on = |mr: R| {
                mr.grow(1.0).contains(x, y)
                    || super::mixlook::clip_rect(mr).grow(2.0).contains(x, y)
            };
            let hit = if x >= r.right() - MASTER_W {
                on(mg.meter).then_some(0)
            } else {
                self.strips(r, ctx)
                    .into_iter()
                    .find(|(_, g)| on(g.meter))
                    .and_then(|(i, _)| ctx.project.tracks.get(i).map(|t| t.id))
            };
            if let Some(id) = hit {
                super::mixlook::clear_clip(if m.mods.shift { None } else { Some(id) });
                out.push(Action::Redraw);
                return true;
            }
        }
        if x >= r.right() - MASTER_W {
            return self.master_down(m, button, double, &mg, ctx, out);
        }
        for (i, g) in self.strips(r, ctx) {
            if !g.all.contains(x, y) {
                continue;
            }
            let t = &ctx.project.tracks[i];
            let id = t.id;
            // 1.6.2 folders: a folder strip's arrow shows or hides the
            // strips of its tracks.
            if t.x.folder && button == 1 && fold_r(&g).contains(x, y) {
                out.push(Action::Op(Op::SetTrack {
                    id,
                    field: crate::ops::TrackField::MixCollapsed(!t.x.mix_closed),
                }));
                out.push(Action::Redraw);
                return true;
            }
            // 1.6.5 tracks: Ctrl+click and Shift+click on a channel's
            // name pick channels; a double-click types a new name.
            if button == 1 && g.name.contains(x, y) && !m.mods.alt {
                if m.mods.ctrl || m.mods.shift {
                    let order = super::folders_ui::mix_order(ctx.project);
                    out.push(ctx.ui.pick_click(&order, id, m.mods.ctrl, m.mods.shift));
                    out.push(Action::Redraw);
                    return true;
                }
                if double {
                    out.push(Action::SelectTrack(Some(id)));
                    self.start_rename(id, ctx);
                    out.push(Action::Redraw);
                    return true;
                }
            }
            if ctx.ui.track != Some(id) {
                out.push(Action::SelectTrack(Some(id)));
            }
            let set = |f: TrackField| Action::Op(Op::SetTrack { id, field: f });
            let set_bypass = |slot: u32, on: bool| Action::Op(Op::BypassSlot { id: slot, on });
            // 1.6.1 route: a VCA fader has a fader, mute and solo only.
            if t.kind == TrackKind::Vca
                && !(g.mute.contains(x, y)
                    || g.solo.contains(x, y)
                    || g.fader.grow(6.0).contains(x, y)
                    || g.name.contains(x, y))
            {
                return true;
            }
            if g.mute.contains(x, y) {
                out.push(set(TrackField::Mute(!t.mute)));
            } else if g.solo.contains(x, y) {
                out.push(set(TrackField::Solo(!t.solo)));
            } else if g.phase.contains(x, y) {
                out.push(set(TrackField::Phase(!t.phase)));
            } else if let Some((k, cr)) = self.compact_chip(&g, t, x, y) {
                // 1.6.6 mix: an insert chip: its light bypasses it, a
                // click opens it, a right click gives its menu.
                if let Some(sl) = super::console::inserts(t).get(k).copied() {
                    self.slot_sel = Some(sl.id);
                    if button == 3 {
                        self.menu = Some(super::inserts::chip_menu(
                            ctx.project,
                            id,
                            sl,
                            &ctx.ui.picked(),
                            (x, y),
                            self.last_r.get(),
                        ));
                    } else if x < cr.x + 12.0 {
                        out.push(set_bypass(sl.id, !sl.bypass));
                    } else {
                        out.push(Action::Send(ToEngine::OpenEditor {
                            slot: sl.id,
                            toggle: !double,
                        }));
                    }
                    out.push(Action::Redraw);
                }
            } else if g.fx.contains(x, y) {
                // 1.6.5 ui: COMPACT's FX chip: the track's plugins (the FX
                // panel), or the picker when it has none.
                let kind = if super::console::inserts(t).is_empty() {
                    PanelKind::Picker {
                        track: id,
                        instrument: false,
                        index: None,
                    }
                } else {
                    PanelKind::Chain { track: id }
                };
                self.reqs.borrow_mut().push(Req::Open(kind));
            } else if g.fader.grow(6.0).contains(x, y) {
                // 1.12.0 auto: a right click: SHOW AUTOMATION LANE.
                if button == 3 {
                    self.menu = Some(super::inserts::lane_menu(
                        t,
                        Target::Volume,
                        (x, y),
                        self.last_r.get(),
                    ));
                    out.push(Action::Redraw);
                } else if double {
                    out.push(set(TrackField::Volume(0.0)));
                } else {
                    self.drag = Some(MixDrag::Fader {
                        track: id,
                        y0: y,
                        p0: w::fader_pos(t.volume_db),
                    });
                }
            } else if g.trim.contains(x, y) {
                self.knob_down(id, KnobWhat::Trim, double, y, ctx, out);
            } else if g.pan.contains(x, y) {
                if button == 3 {
                    self.menu = Some(super::inserts::lane_menu(
                        t,
                        Target::Pan,
                        (x, y),
                        self.last_r.get(),
                    ));
                    out.push(Action::Redraw);
                } else {
                    self.knob_down(id, KnobWhat::Pan, double, y, ctx, out);
                }
            } else if !self.compact() && g.slots.contains(x, y) {
                let rows = Self::slot_rows(t);
                let k = ((y - g.slots.y) / SLOT_H).floor() as usize;
                let inst = t.kind == TrackKind::Instrument;
                match rows.get(k) {
                    Some(Some(s)) if button == 3 => {
                        // 1.6.6 mix: the insert's menu.
                        self.slot_sel = Some(s.id);
                        self.menu = Some(super::inserts::chip_menu(
                            ctx.project,
                            id,
                            s,
                            &ctx.ui.picked(),
                            (x, y),
                            self.last_r.get(),
                        ));
                        out.push(Action::Redraw);
                    }
                    Some(Some(s)) => {
                        let rr = R::new(
                            g.slots.x,
                            g.slots.y + k as f32 * SLOT_H,
                            g.slots.w,
                            SLOT_H - 2.0,
                        );
                        let fx = !(inst && k == 0);
                        if fx && rr.w >= 80.0 && Self::macro_rect(rr).grow(2.0).contains(x, y) {
                            if let Some((i, n)) = self.macro_value(s) {
                                if let Some(e) = crate::plugins::find(&s.plugin) {
                                    self.macro_entry.borrow_mut().insert(s.id, e);
                                }
                                let id = s.id;
                                if double {
                                    let d = crate::plugins::find(&s.plugin)
                                        .map(|e| e.params[i].to_normalized(e.params[i].default))
                                        .unwrap_or(n);
                                    self.set_macro(id, i, d, crate::ipc::ParamGesture::Single, out);
                                } else {
                                    self.set_macro(id, i, n, crate::ipc::ParamGesture::Begin, out);
                                    self.drag = Some(MixDrag::Macro {
                                        slot: id,
                                        i,
                                        y0: y,
                                        n0: n,
                                    });
                                }
                                out.push(Action::Redraw);
                                return true;
                            }
                        }
                        self.slot_down(
                            m,
                            button,
                            double,
                            s,
                            rr,
                            t.id,
                            inst && k == 0,
                            k - usize::from(inst),
                            out,
                        );
                    }
                    Some(None) => self.reqs.borrow_mut().push(Req::Open(PanelKind::Picker {
                        track: id,
                        instrument: true,
                        index: None,
                    })),
                    None if k == rows.len() => {
                        self.reqs.borrow_mut().push(Req::Open(PanelKind::Picker {
                            track: id,
                            instrument: false,
                            index: None,
                        }))
                    }
                    None => {}
                }
            } else if g.sends.contains(x, y) && y > g.sends.y + 12.0 {
                let k = ((y - g.sends.y - 12.0) / SEND_H).floor() as usize;
                if k < t.sends.len().min(SENDS) {
                    let s = &t.sends[k];
                    let rr = R::new(
                        g.sends.x,
                        g.sends.y + 12.0 + k as f32 * SEND_H,
                        g.sends.w,
                        SEND_H - 2.0,
                    );
                    // 1.12.0 auto: a right click gives the send's menu
                    // (SHOW AUTOMATION LANE, REMOVE SEND); it used to
                    // remove the send at once, with its automation.
                    if button == 3 {
                        self.menu = Some(super::inserts::send_edit_menu(
                            ctx.project,
                            t,
                            k,
                            (x, y + 8.0),
                            self.last_r.get(),
                        ));
                        out.push(Action::Redraw);
                    } else if x > rr.right() - 28.0 {
                        out.push(Action::Op(Op::SetSend {
                            track: id,
                            index: k,
                            level_db: s.level_db,
                            pre: !s.pre,
                        }));
                    } else {
                        self.knob_down(id, KnobWhat::Send(k), double, y, ctx, out);
                    }
                } else if k == t.sends.len().min(SENDS) {
                    // 1.6.6 mix: a new reverb or delay return, or a bus.
                    self.menu = Some(super::inserts::send_menu(
                        ctx.project,
                        t,
                        (x, y + 6.0),
                        self.last_r.get(),
                    ));
                    out.push(Action::Redraw);
                }
            } else if double && g.name.contains(x, y) {
                out.push(Action::Show(ViewId::Record));
            }
            return true;
        }
        false
    }

    fn knob_down(
        &mut self,
        track: u32,
        what: KnobWhat,
        double: bool,
        y: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let t = ctx.project.track(track).map(|t| &**t);
        if double {
            let v = Self::knob_default(what);
            if let Some(op) = Self::knob_op(track, what, v, t) {
                out.push(Action::Op(op));
            }
            return;
        }
        let v0 = match t {
            Some(t) => Self::knob_value(t, what, ctx.project),
            None => ctx.project.master.ceiling_db,
        };
        self.drag = Some(MixDrag::Knob {
            track,
            what,
            y0: y,
            v0,
        });
        out.push(Action::Redraw);
    }

    #[allow(clippy::too_many_arguments)]
    fn slot_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        s: &Slot,
        rr: R,
        track: u32,
        instrument: bool,
        fx_index: usize,
        out: &mut Vec<Action>,
    ) {
        self.slot_sel = Some(s.id);
        let _ = (button, track);
        if double {
            // 1.6.6 mix: the first click opened it; it stays open.
            out.push(Action::Send(ToEngine::OpenEditor {
                slot: s.id,
                toggle: false,
            }));
        } else if m.x < rr.x + 13.0 {
            out.push(Action::Op(Op::BypassSlot {
                id: s.id,
                on: !s.bypass,
            }));
        } else if m.x > rr.right() - 13.0 {
            out.push(Action::Op(Op::RemoveSlot { id: s.id }));
        } else if instrument {
            // 1.6.6 mix: a click opens it (an instrument does not move).
            out.push(Action::Send(ToEngine::OpenEditor {
                slot: s.id,
                toggle: true,
            }));
        } else {
            // A click opens it when let go where it was (1.6.6 mix), a
            // drag moves it.
            self.drag = Some(MixDrag::Slot {
                id: s.id,
                from: fx_index,
                to: fx_index,
                y0: m.y,
            });
        }
        out.push(Action::Redraw);
    }

    #[allow(clippy::too_many_arguments)]
    fn master_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        g: &MasterG,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        let ms = &ctx.project.master;
        if g.presets.contains(x, y) {
            // 1.8.0 master
            self.reqs
                .borrow_mut()
                .push(Req::Open(PanelKind::MasterPresets));
        } else if g.export.contains(x, y) {
            self.reqs.borrow_mut().push(Req::Open(PanelKind::Export));
        } else if g.limiter.contains(x, y) {
            out.push(Action::Op(Op::SetMaster {
                field: MasterField::Limiter(!ms.limiter),
            }));
        } else if g.ceiling.contains(x, y) {
            self.knob_down(0, KnobWhat::Ceiling, double, y, ctx, out);
        } else if g.heat_ab.contains(x, y) {
            self.console.compare = !self.console.compare;
            out.push(Action::Send(ToEngine::HeatCompare {
                on: self.console.compare,
            }));
            out.push(Action::Redraw);
        } else if g.heat.contains(x, y) {
            if double {
                let mut h = ms.heat;
                h.amount = 0.0;
                out.push(Action::Op(Op::SetMaster {
                    field: MasterField::Heat(h),
                }));
            } else {
                self.drag = Some(MixDrag::Heat {
                    y0: y,
                    v0: ms.heat.amount,
                });
                out.push(Action::Redraw);
            }
        } else if g.fader.grow(6.0).contains(x, y) {
            if double {
                out.push(Action::Op(Op::SetMaster {
                    field: MasterField::Volume(0.0),
                }));
            } else {
                self.drag = Some(MixDrag::Fader {
                    track: 0,
                    y0: y,
                    p0: w::fader_pos(ms.volume_db),
                });
            }
        } else if g.slots.contains(x, y) {
            let k = ((y - g.slots.y) / SLOT_H).floor() as usize;
            // 1.10.0 console: "+N more" opens the FX panel (the master's
            // effects), not the hidden fourth one.
            if k == 3 && ms.fx.len() > 4 {
                self.reqs
                    .borrow_mut()
                    .push(Req::Open(PanelKind::Chain { track: 0 }));
                return true;
            }
            match ms.fx.get(k) {
                // 1.6.6 mix: the insert's menu.
                Some(s) if button == 3 => {
                    self.slot_sel = Some(s.id);
                    self.menu = Some(super::inserts::chip_menu(
                        ctx.project,
                        0,
                        s,
                        &[],
                        (x, y),
                        self.last_r.get(),
                    ));
                    out.push(Action::Redraw);
                }
                Some(s) => {
                    let rr = R::new(
                        g.slots.x,
                        g.slots.y + k as f32 * SLOT_H,
                        g.slots.w,
                        SLOT_H - 2.0,
                    );
                    // 1.8.0 master: a character's knob turns its AMOUNT.
                    if let Some(i) = ms.look.character_of(s.id) {
                        if rr.w >= 80.0 && Self::macro_rect(rr).grow(2.0).contains(x, y) {
                            self.slot_sel = Some(s.id);
                            if double {
                                Self::set_amount(i, crate::masters::START_AMOUNT, ctx, out);
                            } else {
                                self.drag = Some(MixDrag::Amount {
                                    index: i,
                                    y0: y,
                                    v0: ms.look.characters[i].amount,
                                });
                            }
                            out.push(Action::Redraw);
                            return true;
                        }
                    }
                    let s = s.clone();
                    self.slot_down(m, button, double, &s, rr, 0, false, k, out);
                }
                None if k == ms.fx.len() => {
                    self.reqs.borrow_mut().push(Req::Open(PanelKind::Picker {
                        track: 0,
                        instrument: false,
                        index: None,
                    }))
                }
                None => {}
            }
        }
        true
    }

    fn dragged(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let Some(d) = self.drag.clone() else {
            return false;
        };
        let fine = if m.mods.shift { 0.1 } else { 1.0 };
        match d {
            MixDrag::Knob {
                track,
                what,
                y0,
                v0,
            } => {
                let v = v0 + (y0 - m.y) * Self::knob_rate(what) * fine;
                let t = ctx.project.track(track).map(|t| &**t);
                if let Some(op) = Self::knob_op(track, what, v, t) {
                    out.push(Action::Op(op));
                }
            }
            MixDrag::Fader { track, y0, p0 } => {
                let h = if track == 0 {
                    self.master(r).fader.h
                } else {
                    self.strips(r, ctx)
                        .first()
                        .map(|(_, g)| g.fader.h)
                        .unwrap_or(200.0)
                };
                let p = (p0 + (y0 - m.y) / (h - 16.0).max(20.0) * fine).clamp(0.0, 1.0);
                let mut db = w::fader_db(p);
                if !m.mods.shift {
                    db = (db * 10.0).round() / 10.0;
                }
                if track == 0 {
                    out.push(Action::Op(Op::SetMaster {
                        field: MasterField::Volume(db),
                    }));
                } else {
                    out.push(Action::Op(Op::SetTrack {
                        id: track,
                        field: TrackField::Volume(db),
                    }));
                }
            }
            MixDrag::Slot { id, from, y0, .. } => {
                let n = ctx
                    .project
                    .slot_track(id)
                    .map(|t| t.fx.len())
                    .unwrap_or(ctx.project.master.fx.len());
                let moved = ((m.y - y0) / SLOT_H).round() as i64;
                let to = (from as i64 + moved + if moved > 0 { 1 } else { 0 }).clamp(0, n as i64)
                    as usize;
                self.drag = Some(MixDrag::Slot { id, from, to, y0 });
                out.push(Action::Redraw);
            }
            MixDrag::Macro { slot, i, y0, n0 } => {
                let n = n0 + (y0 - m.y) * 0.005 * fine;
                self.set_macro(slot, i, n, crate::ipc::ParamGesture::Drag, out);
                out.push(Action::Redraw);
            }
            MixDrag::Amount { index, y0, v0 } => {
                let v = (v0 + (y0 - m.y) * 0.004 * fine).clamp(0.0, 1.0);
                Self::set_amount(index, (v * 100.0).round() / 100.0, ctx, out);
            }
            MixDrag::Heat { y0, v0 } => {
                let mut h = ctx.project.master.heat;
                h.amount = (v0 + (y0 - m.y) * 0.004 * fine).clamp(0.0, 1.0);
                out.push(Action::Op(Op::SetMaster {
                    field: MasterField::Heat(h),
                }));
            }
            MixDrag::Bar { grab } => {
                let n = ctx.project.mix_shown().len();
                self.scroll = self.scroll_bar(r, n).drag_to(m.x, grab) as f32;
                out.push(Action::Redraw);
            }
        }
        true
    }

    fn wheel_control(&self, m: &Mouse, dy: f32, r: R, ctx: &Ctx) -> Option<Action> {
        let step = if m.mods.ctrl { 0.1 } else { 0.5 };
        let mg = self.master(r);
        if mg.fader.grow(6.0).contains(m.x, m.y) {
            let db = (ctx.project.master.volume_db + dy * step).clamp(-60.0, 6.0);
            return Some(Action::Op(Op::SetMaster {
                field: MasterField::Volume(db),
            }));
        }
        // 1.8.0 master: the wheel on a character's row steps AMOUNT.
        if mg.slots.contains(m.x, m.y) {
            let k = ((m.y - mg.slots.y) / SLOT_H).floor() as usize;
            let look = &ctx.project.master.look;
            if let Some(i) = ctx
                .project
                .master
                .fx
                .get(k)
                .and_then(|s| look.character_of(s.id))
            {
                let d = if m.mods.ctrl { 0.01 } else { 0.05 };
                let v = look.characters[i].amount + dy.signum() * d;
                return crate::masters::amount_op(ctx.project, i, (v * 100.0).round() / 100.0)
                    .map(Action::Op);
            }
        }
        for (i, g) in self.strips(r, ctx) {
            let t = &ctx.project.tracks[i];
            if g.fader.grow(6.0).contains(m.x, m.y) {
                let db = (t.volume_db.max(-60.0) + dy * step).clamp(-60.0, 6.0);
                return Some(Action::Op(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Volume(db),
                }));
            }
            if g.pan.contains(m.x, m.y) {
                return Some(Action::Op(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Pan((t.pan + dy * 0.05).clamp(-1.0, 1.0)),
                }));
            }
            if g.trim.contains(m.x, m.y) {
                return Some(Action::Op(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Gain((t.gain_db + dy * step).clamp(-24.0, 24.0)),
                }));
            }
        }
        None
    }
}

/// 1.6.1 mod: the mark of a track a modulator moves: "~" its fader,
/// "~P" its pan (1.10.0 console: shared with the desk).
pub(super) fn mod_text(t: &crate::model::Track, ctx: &Ctx) -> Option<&'static str> {
    use crate::model::Target;
    let p = ctx.project;
    if p.mods.is_empty() {
        return None;
    }
    let vol = crate::modulate::moved(p, t.id, &Target::Volume);
    let pan = crate::modulate::moved(p, t.id, &Target::Pan);
    match (vol, pan) {
        (true, true) => Some("~ ~P"),
        (true, false) => Some("~"),
        (false, true) => Some("~P"),
        _ => None,
    }
}

/// 1.6.1 mod: a "~" at the top of a fader a modulator moves (and its
/// pan: "~P").
fn mod_mark(c: &mut Canvas, fader: R, t: &crate::model::Track, ctx: &Ctx) {
    let Some(mark) = mod_text(t, ctx) else {
        return;
    };
    c.text(
        Face::Sans,
        10.0,
        fader.cx(),
        fader.y - 12.0,
        Align::Center,
        ctx.pal.accent,
        1.0,
        mark,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_fits_a_small_laptop() {
        // 768 high, minus the top bar and the status line.
        let r = R::new(0.0, 50.0, 1366.0, 768.0 - 72.0);
        let g = strip_geo(6.0, MixView::strip_w(r, 12, false), r);
        assert_eq!(MixView::strip_w(r, 12, false), 106.0);
        // Eight tracks at 1920 fill the width.
        let wide = R::new(0.0, 50.0, 1920.0, 1008.0);
        let sw = MixView::strip_w(wide, 8, false);
        assert!(sw * 8.0 + MASTER_W + 8.0 > 1920.0 - 90.0, "{sw}");
        assert!(g.fader.h >= 150.0, "fader {}", g.fader.h);
        assert!(g.pan.bottom() <= g.fader.y);
        assert!(g.db.bottom() <= g.mute.y);
        assert!(g.mute.bottom() <= g.all.bottom());
        let m = master_geo(1200.0, r);
        assert!(m.fader.h >= 150.0, "master fader {}", m.fader.h);
        assert!(m.db.bottom() <= m.export.y);
        // Eleven strips need a scroll at 1366 but not at 1920 wide.
        assert!(MixView::overflow(r, 12, false));
        assert!(!MixView::overflow(
            R::new(0.0, 0.0, 1920.0, 1000.0),
            8,
            false
        ));
    }

    // 1.6.1 route
    #[test]
    fn a_vca_strip_draws_in_every_look_and_only_its_fader_mute_and_solo_answer() {
        use super::super::view::{Mouse, MouseEv};
        let d = crate::ui::edit_tests::tmpdir("mix-vca");
        let mut fx = crate::ui::edit_tests::demo(&d);
        let members: Vec<u32> =
            fx.p.tracks
                .iter()
                .filter(|t| t.kind != TrackKind::Bus)
                .take(2)
                .map(|t| t.id)
                .collect();
        crate::ops::apply(
            &mut fx.p,
            &Op::NewVca {
                name: String::new(),
                members: members.clone(),
            },
        )
        .unwrap();
        let v = fx.p.tracks.last().unwrap().id;
        let shots = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
        let r = R::new(0.0, 41.0, 1600.0, 860.0);
        for mode in MixMode::ALL {
            let mut mv = MixView::new(Default::default());
            mv.mode = mode;
            let mut pm = tiny_skia::Pixmap::new(1600, 900).unwrap();
            let mut fonts = niruaudio::gui::canvas::Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            let ctx = fx.ctx();
            View::draw(&mut mv, &mut c, r, &ctx);
            View::overlay(&mut mv, &mut c, r, &ctx);
            if let Some(dir) = &shots {
                let _ = std::fs::create_dir_all(dir);
                pm.save_png(dir.join(format!("route-vca-{}.png", mode.name().to_lowercase())))
                    .unwrap();
            }
            if mode == MixMode::Console {
                continue;
            }
            let i = fx.p.tracks.len() - 1;
            let (_, g) = mv
                .strips(r, &ctx)
                .into_iter()
                .find(|(k, _)| *k == i)
                .expect("the VCA strip is on screen");
            let press = |mv: &mut MixView, x: f32, y: f32| {
                let m = Mouse {
                    x,
                    y,
                    ev: MouseEv::Down {
                        button: 1,
                        double: false,
                    },
                    mods: Default::default(),
                };
                let mut out = Vec::new();
                mv.mouse(&m, r, &ctx, &mut out);
                mv.drag = None;
                out
            };
            // Trim, pan and the effect slots do nothing on a VCA.
            for at in [g.trim, g.pan, g.slots] {
                if at.w > 0.0 && at.h > 0.0 && !g.fader.grow(6.0).contains(at.cx(), at.cy()) {
                    let out = press(&mut mv, at.cx(), at.cy());
                    assert!(
                        !out.iter().any(|a| matches!(a, Action::Op(_))),
                        "{mode:?} {at:?}: {out:?}"
                    );
                }
            }
            let out = press(&mut mv, g.mute.cx(), g.mute.cy());
            assert!(out.iter().any(|a| matches!(a,
                Action::Op(Op::SetTrack { id, field: TrackField::Mute(true) }) if *id == v)));
        }
        // Members carry the tag.
        let t = fx.p.track(members[0]).unwrap();
        assert_eq!(w::vca_label(t, &fx.p).as_deref(), Some("V1"));
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.10.0 console
    /// DEFAULT's "+N more" on the master opens the FX panel of the master
    /// (it used to act on the hidden fourth effect).
    #[test]
    fn the_masters_more_row_opens_its_fx_panel() {
        use super::super::view::{Mouse, MouseEv};
        let d = crate::ui::edit_tests::tmpdir("mix-master-more");
        let mut fx = crate::ui::edit_tests::demo(&d);
        for i in 0..5u32 {
            fx.p.master.fx.push(Slot {
                id: 960 + i,
                plugin: "nirucomp".into(),
                state: String::new(),
                bypass: false,
            });
        }
        let reqs: Reqs = Default::default();
        let mut mv = MixView::new(reqs.clone());
        let r = R::new(0.0, 67.0, 1366.0, 677.0);
        let g = mv.master(r);
        let y = g.slots.y + 3.0 * SLOT_H + 5.0;
        let m = Mouse {
            x: g.slots.cx(),
            y,
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            mods: Default::default(),
        };
        let mut out = Vec::new();
        let ctx = fx.ctx();
        mv.down(&m, 1, false, r, &ctx, &mut out);
        assert!(reqs
            .borrow()
            .contains(&Req::Open(PanelKind::Chain { track: 0 })));
        assert!(!out.iter().any(|a| matches!(a, Action::Op(_))), "{out:?}");
        assert!(mv.drag.is_none());
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.12.0 auto
    /// A right click on a fader, a pan or a send (DEFAULT and COMPACT)
    /// gives SHOW AUTOMATION LANE; a send's right click no longer removes
    /// it at once. With NIRUDAW_SHOTS the menus are saved (NOIR, CARL
    /// LARSSON).
    #[test]
    fn a_right_click_on_a_control_shows_its_automation_lane() {
        use super::super::view::{Mouse, MouseEv};
        let d = crate::ui::edit_tests::tmpdir("mix-auto-lane");
        let shots = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
        for theme in ["niru-noir", "niru-carl-larsson"] {
            let mut fx = crate::ui::edit_tests::demo(&d);
            fx.theme(theme);
            let a = fx.p.tracks[0].id;
            crate::ops::apply(
                &mut fx.p,
                &Op::AddTrack {
                    kind: TrackKind::Bus,
                    name: "VERB".into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
            let bus = fx.p.tracks.last().unwrap().id;
            crate::ops::apply(
                &mut fx.p,
                &Op::AddSend {
                    track: a,
                    to: bus,
                    level_db: -12.0,
                    pre: false,
                },
            )
            .unwrap();
            for (w, h) in [(1366u32, 768u32), (1920, 1080)] {
                let r = R::new(0.0, 41.0, w as f32, h as f32 - 65.0);
                for mode in [MixMode::Default, MixMode::Compact] {
                    let mut mv = MixView::new(Default::default());
                    mv.mode = mode;
                    let ctx = fx.ctx();
                    // The strips are under the look buttons.
                    let (_, body) = mv.split(r);
                    let (_, g) = mv
                        .strips(body, &ctx)
                        .into_iter()
                        .find(|(k, _)| *k == 0)
                        .expect("the first strip");
                    let mut spots = vec![("fader", g.fader.cx(), g.fader.cy(), Target::Volume)];
                    // (COMPACT has no pan knob.)
                    if g.pan.w > 0.0 {
                        spots.push(("pan", g.pan.cx(), g.pan.cy(), Target::Pan));
                    }
                    if mode == MixMode::Default {
                        spots.push((
                            "send",
                            g.sends.cx(),
                            g.sends.y + 12.0 + 8.0,
                            Target::Send(0),
                        ));
                    }
                    for (what, x, y, target) in spots {
                        let m = Mouse {
                            x,
                            y,
                            ev: MouseEv::Down {
                                button: 3,
                                double: false,
                            },
                            mods: Default::default(),
                        };
                        let mut out = Vec::new();
                        mv.menu = None;
                        mv.mouse(&m, r, &ctx, &mut out);
                        assert!(
                            !out.iter()
                                .any(|a| matches!(a, Action::Op(Op::RemoveSend { .. }))),
                            "{what}: {out:?}"
                        );
                        let menu = mv.menu.as_ref().unwrap_or_else(|| {
                            panic!("{mode:?} {what}: a menu at {x},{y}: {out:?}")
                        });
                        let show = menu.rows.iter().any(|row| {
                            matches!(row, super::super::menu::Row::Item {
                                act: Some(super::super::inserts::MixAct::ShowLane { track, target: tg }),
                                ..
                            } if *track == a && *tg == target)
                        });
                        assert!(show, "{mode:?} {what}: SHOW AUTOMATION LANE");
                        if let Some(dir) = &shots {
                            let _ = std::fs::create_dir_all(dir);
                            let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
                            let mut fonts = niruaudio::gui::canvas::Fonts::new();
                            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                            c.rect(R::new(0.0, 0.0, w as f32, h as f32), fx.pal.chassis, 1.0);
                            View::draw(&mut mv, &mut c, r, &ctx);
                            View::overlay(&mut mv, &mut c, r, &ctx);
                            drop(c);
                            pm.save_png(dir.join(format!(
                                "auto-mix-{}-{what}-{theme}-{w}x{h}.png",
                                mode.name().to_lowercase()
                            )))
                            .unwrap();
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(d);
    }
}

// 1.17 mix
#[cfg(test)]
#[path = "mix117_tests.rs"]
mod mix117_tests;

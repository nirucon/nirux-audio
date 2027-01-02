//! The Record view (F1): track headers at the left, the timeline at the
//! right with the ruler (loop, punch, markers), the parts lane and the
//! clips (notes in MIDI clips, waveforms in audio clips), automation lanes
//! under their tracks. See docs/NIRUDAW-DESIGN.md, 8.
use super::app::{PanelKind, Req, Reqs};
use super::lanes::{StackAct, TopRow};
use super::lyrics_lane::{self, Lane as LyricsLane};
use super::peaks::{self, PeakCache};
use super::shapes::{self, Shape};
use super::sizes::{self, SizeAct};
use super::tempo_lane::{self, THit};
use super::view::*;
use super::widgets::{self as w, Glyph};
use crate::ipc::{AutoMode, ToEngine, TransportCmd};
use crate::model::*;
use crate::ops::{Op, TrackField};
use crate::tempo::TempoMap;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::TextEdit;
use niruaudio::gui::theme::{Palette, Rgb};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

#[path = "songform.rs"]
mod form;
#[path = "record_stack.rs"]
mod stack;
// 1.19 editx
#[path = "record_editx.rs"]
mod editx;
// 1.11.0 merge: far out, the narrow clips as blocks.
#[path = "record_lod.rs"]
mod lod;

/// The ruler's height (the rows above the tracks: ui/lanes.rs).
const RULER: f32 = 26.0;
// 1.11.0 tools
/// F10's keysym (Shift+F10: the selection's menu).
const F10: u32 = 0xffbe + 9;
/// How much taller a track gets for each step of Alt+plus, the zoom
/// group's button and Ctrl+Alt+wheel.
const TRACKS_STEP: f32 = 1.15;
/// A clip or track (its id) and where its menu opens.
type Anchor = (u32, f32, f32);
/// A shape being drawn: its start, end and points (beats, normalised).
type ShapeDraw = (f64, f64, Vec<(f64, f32)>);

/// A take's lane in a comp.
const COMP_LANE: f32 = 22.0;
/// An automation lane and the row that adds one.
const LANE: f32 = 46.0;
const ADD_LANE: f32 = 22.0;
/// The grid values the grid button steps through (beats).

#[derive(Clone, Copy, Debug, PartialEq)]
enum RowKind {
    Track(usize),
    /// Track index, lane index.
    Lane(usize, usize),
    AddLane(usize),
    // 1.6.2 folders
    /// The thin row where hidden tracks are (the index of the first of
    /// them): a click shows them again.
    Hidden(usize),
}

/// The furthest the timeline zooms out (pixels per beat): hours of music
/// fit the screen (1.5 before 1.10.1 stopped at about 600 bars).
const MIN_PPB: f32 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    kind: RowKind,
    y: f32,
    h: f32,
    /// 1.6.2 folders: how far the header's contents sit in (a track in
    /// a folder is indented under it).
    indent: f32,
}

// 1.6.2 folders
/// The thin row of hidden tracks.
const HIDDEN_ROW: f32 = 15.0;
/// The indent per folder level (at most `MAX_INDENT` levels drawn).
const INDENT: f32 = 11.0;
const MAX_INDENT: usize = 3;

/// The view's layout for one rectangle.
struct Geo {
    hw: f32,
    tool: R,
    ruler: R,
    parts: R,
    /// The rows above the tracks (ui/lanes.rs) and two of them.
    stack: super::lanes::Stack,
    mini: R,
    /// The FORM row (songform.rs; empty when hidden).
    form: R,
    /// 1.5.1 clock: the TIME row (empty when hidden).
    time: R,
    tempo: R,
    /// The SONGS row (songs_lane).
    songs: R,
    /// The LYRICS & CHORDS lane (under the parts).
    lyrics: R,
    /// The area of the rows (headers and lanes), clipped.
    body: R,
    rows: Vec<Row>,
    /// The height of every row together.
    total: f32,
}

impl Geo {
    fn tl(&self) -> R {
        R::new(
            self.body.x + self.hw,
            self.body.y,
            self.body.w - self.hw,
            self.body.h,
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Drag {
    /// Clips moving: the clip under the mouse, where it started, the beat
    /// offset and track offset now.
    Move {
        start: (f32, f32),
        beats: f64,
        tracks: i32,
        moved: bool,
        /// Alt: a copy lands there (a click without a move splits at
        /// `at`).
        copy: bool,
        at: f64,
    },
    /// A selection inside an audio clip (Ctrl+drag): frames from its
    /// start.
    Range {
        clip: u32,
        f0: u64,
        f1: u64,
        /// The beats and heights it spans (1.4.1: across clips and
        /// tracks).
        b0: f64,
        b1: f64,
        y0: f32,
        y1: f32,
    },
    /// The contents of an audio clip slipped inside it (Ctrl+Alt+drag):
    /// where the drag began and the frames moved.
    Slip {
        clip: u32,
        x0: f32,
        d: i64,
    },
    Trim {
        clip: u32,
        left: bool,
        beat: f64,
    },
    Fade {
        clip: u32,
        left: bool,
        frames: u64,
    },
    Gain {
        clip: u32,
        db: f32,
    },
    Band {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    },
    /// 1.19 editx: RAZOR: the lit ranges dragged along time (Alt: a
    /// copy lands there).
    RazorMove {
        x0: f32,
        x: f32,
        copy: bool,
    },
    /// 1.6.2 snap: Ctrl+drag on an empty part of the lanes: a time range
    /// over the tracks it crosses.
    TimeRange {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    },
    /// A new MIDI clip drawn on an empty instrument lane: the track, the
    /// row's top and height, where the drag began, where it is now (Alt:
    /// on the grid, else on bars).
    NewClip {
        track: u32,
        row_y: f32,
        row_h: f32,
        x0: f32,
        y0: f32,
        x1: f32,
        fine: bool,
    },
    /// A MIDI clip's loop handle: repeat it to `beat`.
    Repeat {
        clip: u32,
        beat: f64,
    },
    Locate,
    Loop {
        a: f64,
        b: f64,
        punch: bool,
    },
    /// 1.5.0 recmode: an edge of the punch range dragged (`inn`: the in).
    PunchEdge {
        inn: bool,
        beat: f64,
    },
    Marker {
        id: u32,
        beat: f64,
    },
    Part {
        id: u32,
        mode: u8,
        d: f64,
        grab: f64,
    },
    /// A song moved (mode 0) or one of its ends (1 start, 2 end).
    Song {
        id: u32,
        mode: u8,
        d: f64,
        grab: f64,
    },
    Point {
        track: u32,
        lane: usize,
        index: usize,
        /// 1.12.0 auto: the lane's points as the drag began (with the
        /// point just added): the drag moves the point in these, so a
        /// move that comes before the engine's answer never moves (or
        /// loses) another point.
        base: Vec<(f64, f32)>,
    },
    /// A shape drawn in an automation lane: from (b0, y0) to (b1, y1).
    Shape {
        track: u32,
        lane: usize,
        b0: f64,
        y0: f32,
        b1: f64,
        y1: f32,
    },
    /// A comp boundary's crossfade dragged (1.4.1): `mode` 0 moves the
    /// boundary, 1 changes its length (`side` the edge, -1 or 1); the
    /// values where it began and where they are.
    Xf {
        clip: u32,
        idx: usize,
        mode: u8,
        side: f32,
        x0: f32,
        at0: f64,
        ms0: f32,
        at: f64,
        ms: f32,
    },
    /// A take's lane swiped in a comp: the clip, the take, the x where it
    /// began and where it is.
    Swipe {
        clip: u32,
        take: usize,
        x0: f32,
        x1: f32,
    },
    TrackHeight {
        id: u32,
        h: f32,
        y0: f32,
    },
    /// 1.11.0 nav: the SONG row as navigator: the window shown moved
    /// (`anchor`: the beat under the mouse from the window's start) or
    /// one of its edges dragged (`anchor`: the other edge's beat), over
    /// the song's length as it was at the press (`len`).
    Mini {
        mode: stack::MiniMode,
        len: f64,
        anchor: f64,
    },
    /// 1.11.0 nav: the tracks' scroll bar's thumb, held `grab` px from
    /// its top.
    VBar {
        grab: f32,
    },
    /// A gain envelope point of an audio clip dragged (1.4.1): the clip's
    /// rectangle at the press, the point, the clip as it was and as it is.
    Env {
        cr: R,
        i: usize,
        base: Box<Clip>,
        cur: Box<Clip>,
    },
    /// An overlap crossfade's length dragged (1.4.1): the later clip,
    /// where its crossfade starts (x), pixels per frame, the whole
    /// overlap (frames) and the length now (None: the whole overlap).
    XFade {
        clip: u32,
        x0: f32,
        ppf: f32,
        max: u64,
        len: Option<u64>,
    },
    /// A tempo point (or meter tag) dragged: the map as it would be,
    /// what moves, where the drag began and its axis once known
    /// (0 none yet, 1 BPM, 2 place).
    Tempo {
        time: Time,
        hit: THit,
        x0: f32,
        y0: f32,
        beat0: f64,
        bpm0: f64,
        axis: u8,
    },
    /// A part dragged as a section of the song: where the music goes
    /// (an insertion point, None: nowhere yet), the mouse x, Alt (copy).
    Section {
        id: u32,
        x0: f32,
        x: f32,
        to: Option<f64>,
        copy: bool,
    },
    TrackMove {
        id: u32,
        to: usize,
        /// Alt held: a copy of the track goes there (DUPLICATE TRACK).
        copy: bool,
        /// 1.6.2 folders: dropped on the middle of a folder's header, it
        /// goes into that folder (at its end).
        into: Option<u32>,
    },
    /// 1.11.0 nav: a middle-button drag pans the timeline (the music
    /// follows the mouse both ways): where it began and the scroll then.
    Scroll {
        x0: f32,
        y0: f32,
        sx: f64,
        sy: f32,
    },
    /// A tile of the FORM row dragged: where it goes in (a tile index,
    /// None: nowhere yet), the mouse x, Alt (copy).
    Form {
        id: u32,
        x0: f32,
        x: f32,
        slot: Option<usize>,
        copy: bool,
    },
    /// A lyric or chord moving: its beat now, and the mouse's beat less
    /// the item's when the drag began.
    Lyric {
        id: u32,
        beat: f64,
        off: f64,
    },
    // 1.5.2 lyrics
    /// A synced word moving (line, word, its beat now).
    LyricWord {
        id: u32,
        k: usize,
        beat: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Rename {
    Clip(u32),
    Track(u32),
    Part(u32),
    Marker(u32),
    /// A tempo point's BPM, a meter tag's meter (indexes in `Time`).
    Tempo(usize),
    Meter(usize),
    // 1.5.0 tempo
    /// A new tempo change at a beat (true: ramp into it), a new meter.
    NewTempo(f64, bool),
    NewMeter(f64),
    /// A lyric or chord, or a new one at a beat.
    Lyric(u32),
    NewLyric(f64, LyricKind),
    /// A song's name, tempo (BPM) or key (`SongField`).
    Song(u32, SongField),
    /// 1.6.3 rec: a saved view's name (its slot, 1 to 4).
    View(u8),
    /// 1.11.0 proj: comp `i` of a clip.
    Comp(u32, usize),
}

/// What a song's text field edits.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SongField {
    Name,
    Bpm,
    Key,
}

/// A list to pick an automation target from.
struct Menu {
    track: u32,
    items: Vec<(String, MenuAct)>,
    at: R,
    scroll: usize,
    hover: Option<usize>,
}

/// A track drag that has not moved yet.
const NOWHERE: usize = usize::MAX;

/// What a menu row does.
#[derive(Clone, Debug)]
// An op is as big as a clip (1.4.1: comp crossfades); menus are few.
#[allow(clippy::large_enum_variant)]
enum MenuAct {
    /// 1.6.2 snap: messages to the engine in one go (EXTEND TO RANGE on
    /// each track), and forget the time range.
    SendAll(Vec<ToEngine>),
    ClearRange,
    /// An automation lane for this target.
    Lane(Target),
    // 1.12.0 auto
    /// A row of a lane's menu (the menu's track, this target).
    LaneDo(Target, LaneAct),
    /// A new MIDI clip (start, length in beats).
    NewClip(f64, f64),
    /// A colour (palette index) for what the menu was opened on.
    Color(ColorOf, u8),
    /// A clip effect into a new take of these clips.
    ClipFx(Vec<u32>, crate::clipfx::ClipFx),
    // 1.10.0 texture
    /// A texture clip effect's dialog for a clip (and the other clips
    /// APPLY does it on).
    FxTool(u32, Vec<u32>, super::cliptools::Tool),
    /// Part morphing: keep the mixer as the part's snapshot, forget it,
    /// or the bars the glide into the part takes.
    PartSnap(u32),
    PartClear(u32),
    PartMorph(u32, u32),
    /// An arrangement edit (insert, delete or copy bars) or a part gone.
    Do(Op),
    /// A message to the engine (a part pasted from another project).
    Send(ToEngine),
    /// A row above the tracks (parts, tempo, meter: ui/lanes.rs).
    Stack(StackAct),
    /// The ruler in bars or in time.
    RulerTime,
    /// 1.5.1 clock: the TIME row on or off.
    TimeRow,
    /// Edit a lyric or chord; write a new one at a beat.
    LyricEdit(u32),
    LyricNew(f64, LyricKind),
    /// A song's row: a text field, go to it, its colours, the export
    /// panel (`songs_menu_act`).
    SongEdit(u32, SongMenu),
    /// 1.6.2 sizes: a row of the SIZE menu.
    Size(SizeAct),
    // 1.6.6 tracks
    /// The empty room's menu: a new track of a kind, FROM TEMPLATE...,
    /// and PASTE STRIP as a new track.
    NewTrack(super::newtrack::Fresh),
    FromTemplate,
    /// 1.12.0 bass: the new track panel on BASS.
    NewBass,
    PasteStrip,
    // 1.8.0 strips
    /// NEW TRACK FROM STRIP...: the strip picker for a new track.
    FromStrip,
}

// 1.12.0 auto
/// What a row of an automation lane's menu (a right click on it) does.
#[derive(Clone, Debug, PartialEq)]
enum LaneAct {
    /// CLEAR SELECTION RANGE: the points in the time range (else the
    /// loop) go, what is around stays.
    ClearRange(f64, f64),
    /// CLEAR LANE...: asks first (`ClearSure`).
    Clear,
    ClearSure,
    /// COPY POINTS (the time range, else the whole lane), PASTE POINTS
    /// at the play position.
    Copy(Option<(f64, f64)>),
    Paste(f64),
    /// The lane on or off.
    On(bool),
    /// LANE HEIGHT: pixels (0: the default).
    Height(u16),
    /// REMOVE LANE...: asks first (`RemoveSure`).
    Remove,
    RemoveSure,
    /// HIDE LANES: the track's lanes closed.
    Hide,
    /// Nothing (a CANCEL row).
    Cancel,
}

/// The song menu rows that are not plain ops.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SongMenu {
    Field(SongField),
    Go,
    Colour,
    Album,
    /// 1.19 export: RELEASE INFO... (the Export panel's tab).
    Info,
}

/// What a colour menu colours.
#[derive(Clone, Debug, PartialEq)]
enum ColorOf {
    /// These clips (the selection and the one clicked).
    Clips(Vec<u32>),
    Marker(u32),
    Part(u32),
    Song(u32),
}

/// The palette as menu rows.
/// Clips and markers can go back to no colour of their own (255).
fn color_items(of: ColorOf) -> Vec<(String, MenuAct)> {
    let back = match of {
        ColorOf::Clips(_) => Some("THE TRACK'S COLOUR"),
        ColorOf::Marker(_) => Some("NO COLOUR"),
        _ => None,
    };
    let mut v: Vec<(String, MenuAct)> = super::edit::PALETTE
        .iter()
        .enumerate()
        .map(|(i, (name, _))| (name.to_string(), MenuAct::Color(of.clone(), i as u8)))
        .collect();
    if let Some(b) = back {
        v.push((b.to_string(), MenuAct::Color(of, NO_COLOR)));
    }
    v
}

/// Where a clip's gain label sits: at the right end of its line, just
/// below it (above it near the bottom), always inside the clip's body.
fn gain_label_rect(x1: f32, inner: R, gy: f32, tw: f32) -> R {
    let (w, h) = (tw + 8.0, 12.0);
    let x = (x1 - 3.0 - w).max(inner.x + 2.0);
    let mut y = gy + 3.0;
    if y + h > inner.bottom() - 1.0 {
        y = gy - 3.0 - h;
    }
    let y = y.clamp(inner.y + 1.0, (inner.bottom() - h - 1.0).max(inner.y + 1.0));
    R::new(x.round(), y.round(), w.round(), h)
}

/// The part of a meter at `mr` (grown by its well) inside `body`, if any.
fn meter_clip(mr: R, body: R) -> Option<R> {
    let a = mr.grow(1.0);
    let (x0, y0) = (a.x.max(body.x), a.y.max(body.y));
    let (x1, y1) = (a.right().min(body.right()), a.bottom().min(body.bottom()));
    (x1 > x0 && y1 > y0).then(|| R::new(x0, y0, x1 - x0, y1 - y0))
}

/// "No colour of its own" in a colour menu.
const NO_COLOR: u8 = 255;

#[derive(Default)]
struct MeterHold {
    level: f32,
    hold: f32,
    at: Option<Instant>,
    /// The last frame that moved it (time-based fall).
    seen: Option<Instant>,
}

pub struct RecordView {
    reqs: Reqs,
    /// The sample panel (B) and whether it holds the mouse or the keys.
    pub samples: super::samples::Samples,
    panel_grab: bool,
    panel_keys: bool,
    pub peaks: Rc<RefCell<PeakCache>>,
    /// The beat at the timeline's left edge, and pixels per beat.
    scroll_x: f64,
    ppb: f32,
    /// A zoom gliding to (scroll_x, ppb).
    glide: Option<(super::glide::Glide, (f64, f32))>,
    scroll_y: f32,
    /// 1.6.2 sizes: track heights gliding to a new size, and the heights
    /// FOCUS goes back to.
    vglide: Option<sizes::VGlide>,
    focus_prev: Option<Vec<(u32, u16)>>,
    // 1.6.6 tracks
    /// The track selected when the empty room below the tracks was
    /// clicked (a double-click there copies it).
    empty_sel: Option<u32>,
    drag: Option<Drag>,
    hover: Option<(f32, f32)>,
    /// The tooltip shown: its text and the control it explains.
    tip: Option<(String, R)>,
    // 1.19 editx
    /// The note and lock marks drawn (where, what the tooltip says).
    ex_marks: Vec<(R, String)>,
    /// RAZOR: the time ranges added with Ctrl+Shift+drag (besides
    /// `trange`).
    trange_more: Vec<(f64, f64, Vec<u32>)>,
    /// 1.5.1 clock: the GO TO already shown.
    goto_seen: u64,
    /// While drawing a growing clip: its peaks (timeline sample of the
    /// first, frames per peak, the peaks) and the record header.
    live_wave: Option<(i64, u32, Vec<[f32; 2]>)>,
    live_head: bool,
    // 1.12.0 auto
    /// The lane whose name was clicked last: (track, target).
    lane_sel: Option<(u32, Target)>,
    /// A lane's X clicked once (a lane with points): (track, target,
    /// when). A second click on it soon after removes the lane.
    lane_arm: Option<(u32, Target, std::time::Instant)>,
    /// COPY POINTS of the lane menu.
    lane_copy: Option<super::autolanes::Copied>,
    menu: Option<Menu>,
    /// The track menu (a right click on a header).
    track_menu: Option<super::trackmenu::TrackMenu>,
    // 1.7.0 timing
    /// Where each header shows its TIME OFFSET mark (Alt+wheel there).
    offset_marks: HashMap<u32, R>,
    // 1.16 feel
    /// Where each header shows its FEEL chip ("HH 70%"; a click opens
    /// the FEEL chooser on it).
    feel_marks: HashMap<u32, R>,
    /// The clip menu (a right click on a clip) and the clip clicked.
    clip_menu: Option<(u32, super::menu::Menu<super::clipmenu::ClipAct>)>,
    rename: Option<(Rename, TextEdit, R)>,
    meters: RefCell<HashMap<u32, MeterHold>>,
    /// The playhead left the picture: the next draw pages.
    follow: Cell<bool>,
    /// 1.11.0 nav: the view was scrolled or zoomed by hand while
    /// playing: following waits until play starts again (or the follow
    /// key, Ctrl+Shift+F, brings it back).
    follow_paused: Cell<bool>,
    /// Playing at the last look (a new start ends the pause).
    was_playing: Cell<bool>,
    /// 1.11.0 nav: the mouse over the tracks' scroll bar, and the SONG
    /// row's window part under the mouse (both light).
    vbar_hot: bool,
    mini_hot: Option<stack::MiniMode>,
    /// A selection inside an audio clip (Ctrl+drag).
    sel: Option<super::clipmenu::Sel>,
    /// The other clips the selection reaches (1.4.1): with `sel` the
    /// range edits work on all of them.
    sel_more: Vec<super::clipmenu::Sel>,
    /// The clip edge under the mouse (clip, left edge): drawn lit.
    edge_hot: Option<(u32, bool)>,
    last_r: Cell<R>,
    ruler_time: bool,
    /// Tracks whose clips show their takes as lanes to comp from.
    comp_open: HashSet<u32>,
    /// While recording: the takes each track had when it began (1.4.1:
    /// a TAKES track whose clips got new takes opens its lanes after).
    rec_takes: Option<HashMap<u32, usize>>,
    rec_wait: u32,
    /// The automation drawing tool, the period of SINE and DRIFT (bars),
    /// and the seed of the next DRIFT.
    shape: Shape,
    period_bars: u32,
    seed: u64,
    /// What the mouse is on in the TEMPO row.
    tempo_hot: THit,
    /// The LYRICS & CHORDS lane.
    lyrics: LyricsLane,
    /// The selected and the copied part, the FORM row (songform.rs).
    parts_ui: form::PartsUi,
    /// 1.6.2 snap: the time range (beats) and the tracks it covers, for
    /// GLUE TO RANGE and EXTEND TO RANGE.
    trange: Option<(f64, f64, Vec<u32>)>,
}

/// A drag shorter than this (pixels) is a click, not a new clip.
const NEW_CLIP_PX: f32 = 6.0;

/// The span of a new clip drawn from beat `a` to `b`: whole bars (at
/// least one), or the grid with `fine`; whole seconds in free time.
fn clip_span(a: f64, b: f64, ctx: &Ctx, fine: bool) -> (f64, f64) {
    let tm = ctx.tm;
    if tm.free || ctx.project.free_time() {
        let s = a.floor();
        return (s, (b.ceil() - s).max(1.0));
    }
    // 1.6.2 snap: whole bars in SNAP BAR, the grid in SNAP GRID (Alt
    // swaps the two), exactly as dragged in FREE (a 64th at least).
    use super::snap::SnapMode;
    let mode = match (ctx.ui.snap_mode(), fine) {
        (SnapMode::Grid, false) | (SnapMode::Bar, true) => SnapMode::Grid,
        (SnapMode::Free, _) => SnapMode::Free,
        _ => SnapMode::Bar,
    };
    // A click (double-click, the menu) makes a bar in any mode.
    let mode = if (b - a).abs() < 1e-9 {
        SnapMode::Bar
    } else {
        mode
    };
    if mode == SnapMode::Free {
        return (a, (b - a).max(1.0 / 16.0));
    }
    if mode == SnapMode::Grid {
        let g = active_grid(ctx);
        let s = crate::ui::edit::snap_beat(tm, a, g, true);
        let mut e = crate::ui::edit::snap_beat(tm, b, g, true);
        if e < b - 1e-9 {
            e += g;
        }
        let e = e.max(s + g);
        return (s, e - s);
    }
    let s = tm.bar_start(tm.bar_of(a).0);
    let mut e = tm.next_bar_line(b + 1e-6);
    if e <= s + 1e-9 {
        e = tm.next_bar_line(s + 1e-6);
    }
    (s, e - s)
}

/// "2 bars", "1 bar 2 beats", "4.0 s".
fn span_label(start: f64, len: f64, ctx: &Ctx) -> String {
    let tm = ctx.tm;
    if tm.free || ctx.project.free_time() {
        return format!("{len:.1} s");
    }
    let a = tm.bar_of(start);
    let b = tm.bar_of(start + len - 1e-6);
    let bars = b.0 - a.0 + 1;
    let whole = (tm.bar_start(a.0 + bars) - (start + len)).abs() < 1e-6
        && (tm.bar_start(a.0) - start).abs() < 1e-6;
    if whole {
        format!("{bars} bar{}", if bars == 1 { "" } else { "s" })
    } else {
        let beats = len;
        format!("{beats:.2} beats")
    }
}

/// Make an empty MIDI clip and open it to draw in.
fn new_clip(track: u32, start: f64, len: f64, out: &mut Vec<Action>) {
    out.push(Action::Op(Op::AddClip {
        track,
        clip: Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 0,
            start,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len,
                takes: vec![crate::model::MidiTake {
                    notes: Vec::new(),
                    cc: Vec::new(),
                }],
            },
        },
    }));
    out.push(Action::EditNewClip { track, start });
}

/// The beat snapped by the snap mode (1.6.2 snap: SNAP GRID, SNAP BAR or
/// FREE; Shift inverts it; magnetic points win when nearer), never in
/// free time. The zoom and Shift come from `snap::set_view` at the start
/// of the event.
fn snap(b: f64, ctx: &Ctx, free: bool) -> f64 {
    use super::snap as sn;
    if free || ctx.tm.free {
        sn::set_guide(None);
        return b;
    }
    let (ppb, inv) = sn::view();
    let mut mode = ctx.ui.snap_mode();
    if inv {
        mode = sn::inverted(mode, ctx.ui.bar);
    }
    let grid = sn::active(ctx.ui.grid, ctx.ui.adaptive, ppb);
    let mags = if ctx.ui.magnetic && mode != sn::SnapMode::Free {
        magnets(ctx)
    } else {
        Vec::new()
    };
    let (v, hit) = sn::place(ctx.tm, b, mode, grid, ppb, &mags);
    sn::set_guide(hit);
    v
}

/// The grid Record uses now (ADAPTIVE follows the zoom).
fn active_grid(ctx: &Ctx) -> f64 {
    super::snap::active(ctx.ui.grid, ctx.ui.adaptive, super::snap::view().0)
}

/// 1.6.2 snap: the points a drag catches: the edges of the clips not
/// selected (the selection is what moves), markers, the play position
/// and the loop's edges.
fn magnets(ctx: &Ctx) -> Vec<f64> {
    let p = ctx.project;
    let mut v = Vec::new();
    for t in &p.tracks {
        // 1.6.2: a hidden track (or one in a closed folder) is not a magnet.
        if p.hidden_in_record(t.id) || p.in_closed_folder(t.id) {
            continue;
        }
        for c in &t.clips {
            if !ctx.ui.clips.contains(&c.id) {
                v.push(c.start);
                v.push(clip_end(c, ctx.tm));
            }
        }
    }
    v.extend(p.markers.iter().map(|m| m.beat));
    v.push(ctx.status.beat);
    if p.looping.end > p.looping.start {
        v.push(p.looping.start);
        v.push(p.looping.end);
    }
    v
}

/// What the status line says for a snap mode.
pub fn snap_say(m: super::snap::SnapMode) -> &'static str {
    match m {
        super::snap::SnapMode::Grid => {
            "SNAP GRID: clicks, clips, splits and new clips go to the grid (Shift: free)"
        }
        super::snap::SnapMode::Bar => {
            "SNAP BAR: clicks, clips, splits and new clips go to the bar lines (Shift: free)"
        }
        super::snap::SnapMode::Free => "FREE: exactly where you click (Shift: to the grid)",
    }
}

fn grid_say(adapt: bool, g: f64) -> String {
    if adapt {
        format!(
            "Grid ADAPTIVE: follows the zoom ({} feel; keys 1 to 7 fix a grid)",
            match super::snap::feel(g) {
                super::snap::Feel::Straight => "straight",
                super::snap::Feel::Triplet => "triplet",
                super::snap::Feel::Dotted => "dotted",
            }
        )
    } else {
        format!("Grid {} (0: ADAPTIVE)", super::snap::name(g))
    }
}

/// The grid button's cycle: ADAPT, 1/1, 1/2 ... 1/64 and ADAPT again in
/// the grid's feel (`back`: the other way).
fn grid_cycle(adapt: bool, g: f64, back: bool) -> (bool, f64) {
    use super::snap::{feel, STRAIGHT};
    let f = feel(g).factor();
    let s = super::snap::straight(g);
    let i = STRAIGHT
        .iter()
        .position(|v| (v - s).abs() < 1e-9)
        .unwrap_or(4);
    match (adapt, back) {
        (true, false) => (false, STRAIGHT[0] * f),
        (true, true) => (false, STRAIGHT[STRAIGHT.len() - 1] * f),
        (false, false) if i + 1 >= STRAIGHT.len() => (true, g),
        (false, false) => (false, STRAIGHT[i + 1] * f),
        (false, true) if i == 0 => (true, g),
        (false, true) => (false, STRAIGHT[i - 1] * f),
    }
}

/// The grid button's label: the grid in use ("1/16", "1/8T").
pub fn grid_label(ctx: &Ctx) -> String {
    super::snap::name(active_grid(ctx))
}

/// The name of an automation target on a track.
pub fn target_name(t: &Track, target: &Target, p: &Project) -> String {
    match target {
        Target::Volume => "VOLUME".into(),
        Target::Pan => "PAN".into(),
        Target::Send(i) => {
            let to = t
                .sends
                .get(*i)
                .and_then(|s| p.track(s.to))
                .map(|b| w::track_name(b))
                .unwrap_or_else(|| format!("{}", i + 1));
            format!("SEND {to}")
        }
        Target::Param(slot, key) => {
            let s = p.slot(*slot);
            let e = s.and_then(|s| crate::plugins::find(&s.plugin));
            let pname = e
                .and_then(|e| e.params.iter().find(|q| q.key == key.as_str()))
                .map(|q| q.name.to_string())
                .unwrap_or_else(|| key.clone());
            let plug = e.map(|e| e.name).unwrap_or("?");
            format!("{plug}: {pname}")
        }
    }
}

/// A lane value to 0..1 (the lane's height) and back.
pub fn lane_norm(target: &Target, v: f32, p: &Project) -> f32 {
    match target {
        Target::Volume | Target::Send(_) => w::fader_pos(v),
        Target::Pan => (v + 1.0) * 0.5,
        Target::Param(slot, key) => param_info(p, *slot, key)
            .map(|q| q.to_normalized(v))
            .unwrap_or(v),
    }
}

pub fn lane_value(target: &Target, n: f32, p: &Project) -> f32 {
    let n = n.clamp(0.0, 1.0);
    match target {
        Target::Volume | Target::Send(_) => w::fader_db(n),
        Target::Pan => n * 2.0 - 1.0,
        Target::Param(slot, key) => param_info(p, *slot, key)
            .map(|q| q.from_normalized(n))
            .unwrap_or(n),
    }
}

fn param_info<'a>(p: &Project, slot: u32, key: &str) -> Option<&'a niruaudio::param::ParamInfo> {
    let s = p.slot(slot)?;
    let e = crate::plugins::find(&s.plugin)?;
    e.params.iter().find(|q| q.key == key)
}

fn lane_text(target: &Target, v: f32, p: &Project) -> String {
    match target {
        Target::Volume | Target::Send(_) => format!("{} dB", w::db_text(v)),
        Target::Pan => {
            if v.abs() < 0.01 {
                "C".into()
            } else if v < 0.0 {
                format!("L{:.0}", -v * 100.0)
            } else {
                format!("R{:.0}", v * 100.0)
            }
        }
        Target::Param(slot, key) => param_info(p, *slot, key)
            .map(|q| q.format(v))
            .unwrap_or_else(|| format!("{v:.2}")),
    }
}

/// A clip trimmed at one edge to `beat` (absolute).
/// A MIDI clip repeated up to `beat` (the loop handle): its source keeps
/// its length, the clip grows to `beat`; back to the source's end or
/// before: no repeats.
pub fn repeat_clip(c: &Clip, beat: f64) -> Option<Clip> {
    let mut n = c.clone();
    let ClipData::Midi { len, looped, .. } = &mut n.data else {
        return None;
    };
    let src = looped.unwrap_or(*len).max(1e-3);
    let to = (beat - c.start).max(src);
    if to <= src + 1e-6 {
        *looped = None;
        *len = src;
    } else {
        *looped = Some(src);
        *len = to;
    }
    Some(n)
}

pub fn trim_clip(c: &Clip, left: bool, beat: f64, tm: &TempoMap) -> Option<Clip> {
    let end = clip_end(c, tm);
    let mut n = c.clone();
    let mut n_shift: Option<f64> = None;
    if left {
        // A looped clip trimmed at the start: its repeats become notes.
        crate::model::unloop(&mut n);
    }
    match &mut n.data {
        ClipData::Midi { len, takes, .. } => {
            if left {
                let b = beat.min(end - 1e-3);
                let d = b - c.start;
                for t in takes.iter_mut() {
                    for note in t.notes.iter_mut() {
                        note.0 -= d;
                    }
                    t.notes.retain(|x| x.end() > 0.0);
                    for l in t.cc.iter_mut() {
                        for p in l.points.iter_mut() {
                            p.0 -= d;
                        }
                    }
                }
                n.start = b;
                *len = end - b;
                n_shift = Some(d);
            } else {
                *len = (beat - c.start).max(1e-3);
            }
        }
        ClipData::Audio {
            frames,
            takes,
            fade_in,
            fade_out,
            ..
        } => {
            let s0 = tm.beat_to_sample(c.start);
            if left {
                let s1 = tm.beat_to_sample(beat);
                let mut d = (s1 - s0).round() as i64;
                // Not before the start of the shortest source.
                let min_src = takes.iter().map(|t| t.src).min().unwrap_or(0) as i64;
                d = d.max(-min_src).min(*frames as i64 - 64);
                for t in takes.iter_mut() {
                    t.src = (t.src as i64 + d).max(0) as u64;
                }
                *frames = (*frames as i64 - d) as u64;
                n.start = tm.sample_to_beat(s0 + d as f64);
                n_shift = Some(d as f64);
            } else {
                let s1 = tm.beat_to_sample(beat);
                *frames = ((s1 - s0).round() as i64).max(64) as u64;
            }
            *fade_in = (*fade_in).min(*frames);
            *fade_out = (*fade_out).min(*frames - *fade_in);
        }
    }
    if let Some(d) = n_shift {
        crate::comp::shift(&mut n, d);
    }
    crate::comp::tidy(&mut n);
    Some(n)
}

/// A small loop: a ring with an arrowhead (a clip's loop handle).
fn loop_glyph(c: &mut Canvas, hx: f32, top: f32, ink: Rgb, a: f32) {
    let lr = R::new(hx - 5.0, top + 4.0, 10.0, 7.0);
    c.rrect_stroke(lr, 3.0, ink, a, 1.2);
    c.polygon(
        &[
            (lr.right() - 3.0, lr.y - 2.0),
            (lr.right() + 1.0, lr.y),
            (lr.right() - 3.0, lr.y + 2.0),
        ],
        ink,
        a,
    );
}

/// Copies of clips `ids` moved by `beats` and `tracks` places (to a track
/// of the same kind; else they stay on their own): Alt+drag.
fn copy_ops(ctx: &Ctx, ids: &[u32], beats: f64, tracks: i32) -> Vec<Op> {
    let p = ctx.project;
    let mut ops = Vec::new();
    for (ti, t) in p.tracks.iter().enumerate() {
        let to = ti as i32 + tracks;
        let dest = (to >= 0)
            .then(|| p.tracks.get(to as usize))
            .flatten()
            .filter(|d| d.kind == t.kind)
            .map(|d| d.id)
            .unwrap_or(t.id);
        for c in t.clips.iter().filter(|c| ids.contains(&c.id)) {
            let mut n = (**c).clone();
            n.id = 0;
            n.start = (n.start + beats).max(0.0);
            ops.push(Op::AddClip {
                track: dest,
                clip: n,
            });
        }
    }
    ops
}

// 1.6.3 rec
/// A track's instrument name ("NIRUSVARTSYNTH", or "+ INSTRUMENT") and
/// its preset ("Spirit Throat Chant", a * when changed; "" without one).
fn chip_names(t: &Track) -> (String, String) {
    match &t.instrument {
        Some(i) => {
            let name = crate::plugins::find(&i.plugin)
                .map(|e| e.name.to_string())
                .unwrap_or_else(|| i.plugin.to_uppercase());
            let (p, changed) = super::presets::state_preset(&i.state);
            (name, format!("{p}{}", if changed { "*" } else { "" }))
        }
        None => ("+ INSTRUMENT".into(), String::new()),
    }
}

/// The suite's plugins without their "NIRU" ("SVARTSYNTH").
pub fn short_plugin_name(full: &str) -> &str {
    match full.strip_prefix("NIRU") {
        Some(rest) if rest.len() >= 3 => rest,
        _ => full,
    }
}

/// The plugin name for a chip: the whole name when it `fits`, else the
/// short one, cut with an ellipsis when even that is too long.
pub fn chip_plugin_name(full: &str, fits: &mut dyn FnMut(&str) -> bool) -> String {
    if fits(full) {
        return full.to_string();
    }
    let short = short_plugin_name(full);
    if fits(short) {
        return short.to_string();
    }
    let mut s: String = short.to_string();
    while !s.is_empty() {
        s.pop();
        let t = format!("{s}\u{2026}");
        if fits(&t) {
            return t;
        }
    }
    String::new()
}

/// About how wide a chip label is (8.5 px Sans; capitals wider).
fn est_w(s: &str) -> f32 {
    s.chars()
        .map(|c| {
            if c.is_uppercase() || c.is_ascii_digit() {
                5.0
            } else {
                4.3
            }
        })
        .sum()
}

/// The instrument chip's width in `room` (it and the preset field): the
/// whole name when both fit, else the short name's when both fit, else
/// a share (40 % of the room at least) that leaves the preset its name
/// or 60 % of the room.
fn inst_chip_w(full: &str, preset: &str, room: f32) -> f32 {
    let pad = 11.0;
    let preset_w = (est_w(preset) + 26.0).max(60.0);
    let full_w = est_w(full) + pad;
    let short_w = est_w(short_plugin_name(full)) + pad;
    let w = if full_w + 4.0 + preset_w <= room {
        full_w
    } else if short_w + 4.0 + preset_w <= room {
        short_w
    } else {
        // Both cut: the preset keeps at least 55 % of the room.
        (room - 4.0 - preset_w).max(room * 0.4).min(short_w)
    };
    w.clamp(40.0, (room - 34.0).max(40.0)).floor()
}

/// A two-line toolbar chip: a small label over the value (SNAP over
/// GRID, SIZE over M).
fn two_line_chip(c: &mut Canvas, r: R, pal: &Palette, top: &str, main: &str, lit: bool) {
    w::button(c, r, pal, "", false, lit);
    let col = if lit { pal.accent } else { pal.text };
    let top = w::fit(c, Face::Sans, 6.0, r.w - 2.0, top);
    c.text_spaced(
        Face::Sans,
        6.0,
        r.cx(),
        r.y + 2.0,
        Align::Center,
        pal.label,
        0.9,
        &top,
        0.5,
    );
    let main = w::fit(c, Face::Sans, 8.5, r.w - 4.0, main);
    c.text_spaced(
        Face::Sans,
        8.5,
        r.cx(),
        r.y + r.h * 0.42,
        Align::Center,
        col,
        1.0,
        &main,
        0.5,
    );
}

/// How far the take badge's left edge is from the clip's right end.
const BADGE_RIGHT: f32 = 52.0;

// 1.11.0 proj
/// The comp chip's width (comp lanes' header).
const COMP_CHIP_W: f32 = 64.0;

/// The comp chip fits beside the badge with room for some name.
fn comp_chip_fits(h: &Head) -> bool {
    h.badge && h.name_w >= COMP_CHIP_W + 4.0 + 14.0
}

/// A clip header's parts (1.6.3): the take badge shown, and the width
/// the name has (under 14 px: no name).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Head {
    badge: bool,
    name_w: f32,
}

/// What fits in a clip header `vis_w` wide (the part in sight), in
/// order: the loop icon, the take badge, the name. `end`: the clip's
/// right end is in sight (both sit there).
fn head_layout(vis_w: f32, end: bool, icon: bool, badge: bool) -> Head {
    let icon = icon && end && vis_w > 24.0;
    // The badge and 5 px of the clip left of it.
    let badge = badge && end && vis_w >= BADGE_RIGHT + 5.0;
    let right = if badge {
        BADGE_RIGHT + 4.0
    } else if icon {
        // The loop icon: 14 px from the end, and its arrow.
        18.0
    } else {
        5.0
    };
    Head {
        badge,
        name_w: (vis_w - 5.0 - right).max(0.0),
    }
}

/// The plugin line of a track header.
#[derive(Clone, Copy)]
struct Chips {
    inst: Option<R>,
    preset: Option<R>,
    /// Vary the preset a little (instruments with a preset field).
    vary: Option<R>,
    fx: R,
}

impl RecordView {
    pub fn new(reqs: Reqs, peaks: Rc<RefCell<PeakCache>>) -> RecordView {
        RecordView {
            reqs,
            samples: super::samples::Samples::new(),
            panel_grab: false,
            panel_keys: false,
            peaks,
            scroll_x: 0.0,
            ppb: 24.0,
            glide: None,
            scroll_y: 0.0,
            vglide: None,
            focus_prev: None,
            empty_sel: None,
            drag: None,
            hover: None,
            tip: None,
            ex_marks: Vec::new(),
            trange_more: Vec::new(),
            goto_seen: 0,
            live_wave: None,
            live_head: false,
            lane_sel: None,
            lane_arm: None,
            lane_copy: None,
            menu: None,
            track_menu: None,
            offset_marks: HashMap::new(),
            feel_marks: HashMap::new(),
            clip_menu: None,
            rename: None,
            meters: RefCell::new(HashMap::new()),
            follow: Cell::new(false),
            follow_paused: Cell::new(false),
            was_playing: Cell::new(false),
            vbar_hot: false,
            mini_hot: None,
            sel: None,
            sel_more: Vec::new(),
            edge_hot: None,
            last_r: Cell::new(R::default()),
            ruler_time: false,
            tempo_hot: THit::Empty,
            comp_open: HashSet::new(),
            rec_takes: None,
            rec_wait: 0,
            shape: Shape::Point,
            period_bars: 4,
            seed: 0x5eed_1234,
            lyrics: LyricsLane::default(),
            parts_ui: Default::default(),
            trange: None,
        }
    }

    /// Whether the meters are still moving (peak holds falling).
    pub fn animating(&self) -> bool {
        self.meters
            .borrow()
            .values()
            .any(|m| m.level > 0.001 || m.hold > 0.001)
    }

    /// A text field has the keyboard (the frame's keys wait).
    pub fn editing(&self) -> bool {
        // 1.19 browse: the sample panel's search field too.
        self.rename.is_some() || (self.samples.open && self.samples.searching)
    }

    fn geo(&self, r: R, ctx: &Ctx) -> Geo {
        let hw = if r.w < 900.0 { 186.0 } else { 232.0 };
        // 1.6.5 tracks: empty SONGS, PARTS and LYRICS rows are thin (a
        // lyric being typed keeps its row whole).
        let typing = matches!(
            &self.rename,
            Some((Rename::Lyric(_) | Rename::NewLyric(..), _, _))
        );
        let lh = if ctx.project.lyrics.is_empty() && !typing {
            super::lanes::THIN
        } else {
            lyrics_lane::height(ctx.project)
        };
        let stack = super::lanes::Stack::with_thin(
            r.x + hw,
            r.y,
            r.w - hw,
            ctx.project.free_time(),
            lh,
            self.form_shown(ctx),
            ctx.ui.time_row,
            ctx.project.songs.is_empty(),
            ctx.project.parts.is_empty(),
        );
        let form = stack.get(TopRow::Form);
        let time = stack.get(TopRow::Time);
        let tool = R::new(r.x, r.y, hw, stack.h);
        let ruler = stack.get(TopRow::Ruler);
        let parts = stack.get(TopRow::Parts);
        let (mini, tempo) = (stack.get(TopRow::Mini), stack.get(TopRow::Tempo));
        let (songs, lyrics) = (stack.get(TopRow::Songs), stack.get(TopRow::Lyrics));
        let body = R::new(r.x, r.y + stack.h, r.w, r.h - stack.h);
        let mut rows = Vec::new();
        let mut y = body.y - self.scroll_y;
        // 1.6.2 folders: tracks in closed folders are out of sight, hidden
        // ones leave a thin row (one per run).
        let p = ctx.project;
        let tree = p.has_folders();
        let any_hidden = p.tracks.iter().any(|t| t.x.hide & HIDE_RECORD != 0);
        for (i, t) in ctx.project.tracks.iter().enumerate() {
            let indent = if tree {
                p.depth(t.id).min(MAX_INDENT) as f32 * INDENT
            } else {
                0.0
            };
            if (tree || any_hidden) && p.hidden_in_record(t.id) {
                let mine = t.x.hide & HIDE_RECORD != 0 && !p.in_closed_folder(t.id);
                let joined = matches!(
                    rows.last(),
                    Some(Row {
                        kind: RowKind::Hidden(_),
                        ..
                    })
                );
                if mine && !joined {
                    rows.push(Row {
                        kind: RowKind::Hidden(i),
                        y,
                        h: HIDDEN_ROW,
                        indent,
                    });
                    y += HIDDEN_ROW;
                }
                continue;
            }
            let mut h = self.track_h(t);
            if self.comp_open.contains(&t.id) {
                // Room for every take's lane (at most 8 shown).
                let n = t.clips.iter().map(|c| c.takes()).max().unwrap_or(1).min(8);
                if n > 1 {
                    h = h.max(17.0 + COMP_LANE * n as f32 + 2.0);
                }
            }
            rows.push(Row {
                kind: RowKind::Track(i),
                y,
                h,
                indent,
            });
            y += h;
            // 1.12.0 auto: open lanes are saved with the project.
            if t.x.auto_open {
                let lh = super::autolanes::lane_h(t);
                for li in 0..t.automation.len() {
                    rows.push(Row {
                        kind: RowKind::Lane(i, li),
                        y,
                        h: lh,
                        indent,
                    });
                    y += lh;
                }
                rows.push(Row {
                    kind: RowKind::AddLane(i),
                    y,
                    h: ADD_LANE,
                    indent,
                });
                y += ADD_LANE;
            }
        }
        let total = y + self.scroll_y - body.y;
        Geo {
            hw,
            tool,
            ruler,
            songs,
            parts,
            stack,
            mini,
            form,
            time,
            tempo,
            lyrics,
            body,
            rows,
            total,
        }
    }

    fn x_of(&self, g: &Geo, beat: f64) -> f32 {
        g.ruler.x + ((beat - self.scroll_x) * self.ppb as f64) as f32
    }

    fn beat_of(&self, g: &Geo, x: f32) -> f64 {
        self.scroll_x + ((x - g.ruler.x) / self.ppb) as f64
    }

    /// The track and beat at a point of the timeline (file drops).
    pub fn drop_at(&self, x: f32, y: f32, ctx: &Ctx) -> Option<(u32, f64)> {
        let r = self.last_r.get();
        let g = self.geo(r, ctx);
        if !g.tl().contains(x, y) {
            return None;
        }
        super::snap::set_view(self.ppb, false);
        let beat = snap(self.beat_of(&g, x).max(0.0), ctx, ctx.project.free_time());
        let row = g.rows.iter().find(|row| y >= row.y && y < row.y + row.h)?;
        let ti = match row.kind {
            RowKind::Track(i) | RowKind::Lane(i, _) | RowKind::AddLane(i) => i,
            RowKind::Hidden(_) => return None,
        };
        let t = ctx.project.tracks.get(ti)?;
        Some((t.id, beat))
    }

    // 1.11.0 proj
    /// The beat at a point of the timeline below the tracks (file drops
    /// there), snapped as `drop_at`.
    pub fn drop_beat(&self, x: f32, y: f32, ctx: &Ctx) -> Option<f64> {
        let g = self.geo(self.last_r.get(), ctx);
        if !g.tl().contains(x, y) {
            return None;
        }
        super::snap::set_view(self.ppb, false);
        Some(snap(
            self.beat_of(&g, x).max(0.0),
            ctx,
            ctx.project.free_time(),
        ))
    }

    /// Several files dropped: a menu of where they go (each row sends
    /// its message).
    pub fn ask_drop(&mut self, x: f32, y: f32, items: Vec<(String, ToEngine)>) {
        let items: Vec<(String, MenuAct)> = items
            .into_iter()
            .map(|(l, m)| (l, MenuAct::Send(m)))
            .collect();
        let r = self.last_r.get();
        let h = items.len() as f32 * 20.0 + 8.0;
        self.menu = Some(Menu {
            track: 0,
            items,
            at: R::new(x.min(r.right() - 250.0), y.min(r.bottom() - h), 240.0, h),
            scroll: 0,
            hover: Some(0),
        });
    }

    /// The clips that grow while recording (on the overlay, under the
    /// playhead): audio with the peaks so far, MIDI with the notes so far,
    /// drawn as the clip will look, with a record-coloured header.
    fn draw_growing(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) -> Vec<R> {
        let rec = ctx.rec;
        if !rec.on {
            return Vec::new();
        }
        let tm = ctx.tm;
        let now = tm.beat_to_sample(ctx.status.beat).round() as i64;
        let tl = g.tl();
        let mut out = Vec::new();
        let rows: Vec<Row> = g.rows.clone();
        for row in &rows {
            let RowKind::Track(ti) = row.kind else {
                continue;
            };
            if row.y + row.h < g.body.y || row.y > g.body.bottom() {
                continue;
            }
            let t = ctx.project.tracks[ti].clone();
            let clip = if let Some(wv) = rec.waves.get(&t.id) {
                let (s0, p) = rec.span(wv);
                if p.is_empty() {
                    continue;
                }
                let frames = p.len() as u64 * wv.step as u64;
                self.live_wave = Some((s0, wv.step, p.to_vec()));
                Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: u32::MAX,
                    start: tm.sample_to_beat(s0.max(0) as f64),
                    name: "rec".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Audio {
                        frames,
                        takes: vec![crate::model::AudioTake {
                            file: String::new(),
                            src: 0,
                        }],
                        fade_in: 0,
                        fade_out: 0,
                        gain_db: 0.0,
                        fade_curve: 0,
                        looped: None,
                        ext: Default::default(),
                    },
                }
            } else if rec.midi_tracks.contains(&t.id) {
                let notes = rec.notes(now);
                let first = match rec.loop_start {
                    Some(ls) if rec.pass > 0 => ls,
                    _ => notes.iter().map(|n| n.0).min().unwrap_or(now),
                };
                if now <= first {
                    continue;
                }
                let mut b0 = tm.sample_to_beat(first.max(0) as f64);
                if rec.loop_start.is_none() || rec.pass == 0 {
                    // As the clip will be: from the bar line before.
                    b0 = if tm.free {
                        b0.floor()
                    } else {
                        tm.bar_start(tm.bar_of(b0).0)
                    };
                }
                let len = (tm.sample_to_beat(now as f64) - b0).max(1e-3);
                let notes: Vec<crate::model::Note> = notes
                    .iter()
                    .map(|n| {
                        let a = tm.sample_to_beat(n.0.max(0) as f64) - b0;
                        let e = tm.sample_to_beat(n.1.max(0) as f64) - b0;
                        crate::model::Note(a.max(0.0), (e - a).max(1e-3), n.2, n.3, 0)
                    })
                    .collect();
                Clip {
                    color: None,
                    comp: Vec::new(),
                    x: Default::default(),
                    id: u32::MAX,
                    start: b0,
                    name: "rec".into(),
                    mute: false,
                    take: 0,
                    data: ClipData::Midi {
                        looped: None,
                        len,
                        takes: vec![crate::model::MidiTake {
                            notes,
                            cc: Vec::new(),
                        }],
                    },
                }
            } else {
                continue;
            };
            let cr = self.clip_rect(g, row, &clip, tm);
            self.live_head = true;
            self.draw_clip(c, cr, &clip, &t, tl, ctx, false);
            self.live_head = false;
            self.live_wave = None;
            let x0 = cr.x.max(tl.x);
            let x1 = cr.right().min(tl.right());
            if x1 > x0 {
                out.push(R::new(x0 - 1.0, cr.y - 1.0, x1 - x0 + 2.0, cr.h + 2.0));
            }
        }
        out
    }

    // 1.5.2 lyrics
    /// Tests: show beats a..b over about w pixels.
    #[cfg(test)]
    pub(crate) fn show_beats(&mut self, a: f64, b: f64, w: f32) {
        self.scroll_x = a.max(0.0);
        self.ppb = (w as f64 / (b - a).max(1e-6)) as f32;
        self.glide = None;
    }

    // 1.5.2 lyrics
    /// Tests: open a track's comp lanes.
    #[cfg(test)]
    pub(crate) fn open_comp_lanes(&mut self, track: u32) {
        self.comp_open.insert(track);
    }

    // 1.5.2 lyrics
    /// Tests: the point on clip `clip`'s comp lane `take` at `beat`.
    #[cfg(test)]
    pub(crate) fn comp_lane_point(
        &self,
        r: R,
        ctx: &Ctx,
        clip: u32,
        beat: f64,
        take: usize,
    ) -> (f32, f32) {
        let g = self.geo(r, ctx);
        let (t, c) = ctx.project.find_clip(clip).expect("clip");
        let ti = ctx.project.track_index(t.id).expect("track");
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(ti))
            .expect("row");
        let cr = self.clip_rect(&g, &row, c, ctx.tm);
        let n = c.takes().min(8);
        let lh = ((cr.h - 17.0) / n as f32).floor().max(6.0);
        (self.x_of(&g, beat), cr.y + 16.0 + lh * (take as f32 + 0.5))
    }

    // 1.5.2 lyrics
    /// Tests: whether the clip menu is open, and its first row's act.
    #[cfg(test)]
    pub(crate) fn clip_menu_open(&self) -> Option<u32> {
        self.clip_menu.as_ref().map(|m| m.0)
    }

    // 1.5.2 integ
    /// Tests: the clip menu closed.
    #[cfg(test)]
    pub(crate) fn close_clip_menu(&mut self) {
        self.clip_menu = None;
    }

    // 1.5.2 integ
    /// Tests: the open clip menu's title and the acts of its rows.
    #[cfg(test)]
    pub(crate) fn clip_menu_acts(&self) -> Option<(String, Vec<super::clipmenu::ClipAct>)> {
        self.clip_menu.as_ref().map(|(_, m)| {
            let acts = m
                .rows
                .iter()
                .filter_map(|r| match r {
                    super::menu::Row::Item { act: Some(a), .. } => Some(a.clone()),
                    _ => None,
                })
                .collect();
            (m.title.clone(), acts)
        })
    }

    fn clip_rect(&self, g: &Geo, row: &Row, c: &Clip, tm: &TempoMap) -> R {
        let x0 = self.x_of(g, c.start);
        let x1 = self.x_of(g, clip_end(c, tm));
        R::new(x0, row.y + 1.0, (x1 - x0).max(2.0), row.h - 2.0)
    }

    /// Keys on the selection inside an audio clip: Delete closes the gap,
    /// Shift+Delete leaves silence, Ctrl+C/X copy or cut it, S splits at
    /// its edges, Escape drops it.
    fn sel_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        use super::clipmenu::{ClipAct, Local};
        use crate::audioedit::RangeEdit;
        let Some(s) = self.sel else {
            return false;
        };
        if ctx.project.find_clip(s.clip).is_none() {
            self.sel = None;
            return false;
        }
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        let a = match (k.key, ch) {
            (Some(Key::Escape), _) => {
                self.sel = None;
                return true;
            }
            (Some(Key::Delete), _) | (Some(Key::Backspace), _) if !k.ctrl && !k.alt => {
                ClipAct::Range(
                    s,
                    if k.shift {
                        RangeEdit::Silence
                    } else {
                        RangeEdit::Delete
                    },
                )
            }
            (_, Some('c')) if k.ctrl && !k.shift && !k.alt => ClipAct::RangeCopy(s, false),
            (_, Some('x')) if k.ctrl && !k.shift && !k.alt => ClipAct::RangeCopy(s, true),
            (_, Some('s')) if !k.ctrl && !k.alt && !k.shift => ClipAct::Range(s, RangeEdit::Split),
            _ => return false,
        };
        if super::clipmenu::act_across(&a, &self.sels(), ctx, out) == Local::ClearSel {
            self.sel = None;
        }
        true
    }

    /// S over a clip: split it at the mouse (snapped; at a zero crossing
    /// when that is on). False when the mouse is on no clip.
    fn split_at_mouse(&mut self, g: &Geo, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let Some((x, y)) = self.hover else {
            return false;
        };
        let Some((_, clip, _)) = self.clip_at(g, x, y, ctx) else {
            return false;
        };
        let b = snap(self.beat_of(g, x), ctx, ctx.project.free_time());
        if b <= clip.start || b >= clip_end(clip, ctx.tm) {
            return false;
        }
        let at = super::clipmenu::zero_beat(clip.id, b, ctx);
        out.push(Action::Op(Op::SplitClips {
            ids: vec![clip.id],
            at,
        }));
        out.push(Action::Say("split at the mouse".into()));
        true
    }

    /// The take under the mouse: a comp lane's, else the one the clip
    /// under the mouse plays, else the selected clip's.
    fn take_at_mouse(&self, g: &Geo, ctx: &Ctx) -> Option<(u32, usize)> {
        if let Some((x, y)) = self.hover {
            if let Some((ti, clip, cr)) = self.clip_at(g, x, y, ctx) {
                let t = &ctx.project.tracks[ti];
                if self.comp_view(t, clip) && y > cr.y + 16.0 {
                    let n = clip.takes().min(8);
                    let lh = ((cr.h - 17.0) / n as f32).floor().max(6.0);
                    let k = (((y - cr.y - 16.0) / lh) as usize).min(n - 1);
                    return Some((clip.id, k));
                }
                let u = Self::comp_units(clip, self.beat_of(g, x), ctx);
                return Some((clip.id, crate::comp::take_at(clip, u)));
            }
        }
        let id = *ctx.ui.clips.first()?;
        let (_, c) = ctx.project.find_clip(id)?;
        Some((id, c.take))
    }

    /// Alt+0..5: rate the take under the mouse.
    fn rate_at_mouse(&self, g: &Geo, stars: u8, ctx: &Ctx, out: &mut Vec<Action>) {
        match self.take_at_mouse(g, ctx) {
            Some((id, k)) => super::taketools::rate(id, k, stars, ctx, out),
            None => out.push(Action::Say("point at a take (Alt+T shows them)".into())),
        }
    }

    /// The selection inside an audio clip on this row (Ctrl+drag): lit,
    /// with its length.
    fn draw_range(&self, c: &mut Canvas, g: &Geo, row: &Row, t: &Track, tl: R, ctx: &Ctx) {
        let sels: Vec<super::clipmenu::Sel> = match self.drag {
            Some(Drag::Range {
                clip,
                f0,
                f1,
                b0,
                b1,
                y0,
                y1,
            }) => {
                let mut v = vec![super::clipmenu::Sel::new(clip, f0, f1)];
                v.extend(self.range_others(g, ctx, clip, (b0, b1), (y0, y1)));
                v
            }
            _ => self.sels(),
        };
        for s in sels {
            if t.clip(s.clip).is_some() {
                self.draw_one_range(c, g, row, t, tl, ctx, s);
            }
        }
    }

    /// The selection and the other clips it reaches (none without one).
    fn sels(&self) -> Vec<super::clipmenu::Sel> {
        match self.sel {
            Some(s) => {
                let mut v = vec![s];
                v.extend(self.sel_more.iter().copied().filter(|o| o.clip != s.clip));
                v
            }
            None => Vec::new(),
        }
    }

    /// The other audio clips a range from clip `first` over beats `b`
    /// and heights `y` reaches: clips on the tracks it spans and the
    /// selected clips, where they overlap it.
    fn range_others(
        &self,
        g: &Geo,
        ctx: &Ctx,
        first: u32,
        (b0, b1): (f64, f64),
        (y0, y1): (f32, f32),
    ) -> Vec<super::clipmenu::Sel> {
        let (lo, hi) = (b0.min(b1), b0.max(b1));
        if hi - lo < 1e-6 {
            return Vec::new();
        }
        let (ya, yb) = (y0.min(y1), y0.max(y1));
        let mut v = Vec::new();
        for row in &g.rows {
            let RowKind::Track(ti) = row.kind else {
                continue;
            };
            let spans = row.y < yb + 0.5 && row.y + row.h > ya - 0.5;
            let t = &ctx.project.tracks[ti];
            for c in &t.clips {
                if c.id == first || c.is_midi() {
                    continue;
                }
                if !spans && !ctx.ui.clips.contains(&c.id) {
                    continue;
                }
                let n = match &c.data {
                    ClipData::Audio { frames, .. } => *frames as i64,
                    _ => 0,
                };
                let fa = crate::audioedit::frame_at(c, lo, ctx.tm).clamp(0, n) as u64;
                let fb = crate::audioedit::frame_at(c, hi, ctx.tm).clamp(0, n) as u64;
                if fb > fa + 32 {
                    v.push(super::clipmenu::Sel::new(c.id, fa, fb));
                }
            }
        }
        v
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_one_range(
        &self,
        c: &mut Canvas,
        g: &Geo,
        row: &Row,
        t: &Track,
        tl: R,
        ctx: &Ctx,
        s: super::clipmenu::Sel,
    ) {
        let Some(clip) = t.clip(s.clip) else {
            return;
        };
        let cr = self.clip_rect(g, row, clip, ctx.tm);
        let xa = self.x_of(g, crate::audioedit::beat_at(clip, s.f0, ctx.tm));
        let xb = self.x_of(g, crate::audioedit::beat_at(clip, s.f1, ctx.tm));
        let (xa, xb) = (xa.max(tl.x).max(cr.x), xb.min(tl.right()).min(cr.right()));
        if xb <= xa {
            return;
        }
        let pal = ctx.pal;
        let r = R::new(xa, cr.y + 15.0, (xb - xa).max(1.0), cr.h - 15.0);
        c.rect(r, pal.accent, if pal.light { 0.22 } else { 0.28 });
        c.rect(R::new(xa, r.y, 1.0, r.h), pal.accent, 0.95);
        c.rect(R::new(xb - 1.0, r.y, 1.0, r.h), pal.accent, 0.95);
        if r.w > 44.0 {
            let secs = s.len() as f64 / ctx.project.sample_rate.max(1) as f64;
            let text = format!("{secs:.2} s");
            let tw = c.text_width(Face::Mono, 7.5, &text, 0.0);
            let lr = R::new(r.x + 3.0, r.bottom() - 13.0, tw + 8.0, 11.0);
            if lr.right() < r.right() {
                c.rrect(lr, 2.0, Rgb::BLACK, 0.6);
                c.text(
                    Face::Mono,
                    7.5,
                    lr.x + 4.0,
                    lr.y + 1.5,
                    Align::Left,
                    Rgb::WHITE,
                    0.95,
                    &text,
                );
            }
        }
    }

    /// The x of frame `f` of `clip` drawn in `cr`.
    fn x_of_clip_frame(&self, cr: R, clip: &Clip, f: u64, ctx: &Ctx) -> f32 {
        let b = crate::audioedit::beat_at(clip, f, ctx.tm);
        cr.x + ((b - clip.start) * self.ppb as f64) as f32
    }

    /// The tooltip over a clip edge with a hidden handle (1.5.1): how
    /// much more audio drags out there.
    fn handle_tip(&self, g: &Geo, ctx: &Ctx, x: f32, y: f32) -> Option<(String, R)> {
        let (_, clip, cr) = self.clip_at(g, x, y, ctx)?;
        if y <= cr.y + 13.0 {
            return None;
        }
        let left = x - cr.x < 6.0;
        if !left && cr.right() - x >= 6.0 {
            return None;
        }
        let (l, r) = super::handles::of(clip, self.file_len(clip, ctx));
        let n = if left { l } else { r };
        (n > 0).then(|| {
            let ex = if left { cr.x } else { cr.right() - 6.0 };
            (
                super::handles::tip(n, ctx.project.sample_rate),
                R::new(ex, cr.y + 15.0, 6.0, (cr.h - 16.0).max(1.0)),
            )
        })
    }

    /// The length of an audio clip's file (frames), from its overview.
    fn file_len(&self, c: &Clip, ctx: &Ctx) -> Option<u64> {
        let tk = c.audio()?;
        let p = self.peaks.borrow_mut().get(ctx.dir, &tk.file)?;
        Some(p.data.first().map(|d| d.len()).unwrap_or(0) as u64 * p.step)
    }

    fn track_row<'a>(&self, g: &'a Geo, ti: usize) -> Option<&'a Row> {
        g.rows.iter().find(|r| r.kind == RowKind::Track(ti))
    }

    /// The clip under a point: (track index, clip).
    /// The overlap crossfade whose end is under (x, y) on track row `row`.
    fn xfade_hit(
        &self,
        g: &Geo,
        row: &Row,
        x: f32,
        y: f32,
        ctx: &Ctx,
    ) -> Option<super::cliptools::XSpan> {
        let RowKind::Track(ti) = row.kind else {
            return None;
        };
        let t = ctx.project.tracks.get(ti)?;
        super::cliptools::xfade_spans(t, |c| self.clip_rect(g, row, c, ctx.tm), ctx, None)
            .into_iter()
            .rev()
            .find(|s| (x - s.r.right()).abs() <= 4.0 && y >= s.r.y && y < s.r.bottom())
    }

    /// Clip `clip`'s overlap crossfade at `len` frames (None: the whole
    /// overlap), one undo step when it changes.
    fn set_xfade(&self, clip: u32, len: Option<u64>, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some((_, c)) = ctx.project.find_clip(clip) else {
            return;
        };
        let mut n = (**c).clone();
        if let ClipData::Audio { ext, .. } = &mut n.data {
            if ext.xfade == len {
                return;
            }
            ext.xfade = len;
        }
        out.push(Action::Op(Op::SetClip { clip: n }));
        out.push(Action::Redraw);
    }

    // 1.5.1 tune
    /// The tooltip of a TUNING CHECK mark under a point (its amber strip
    /// along a clip's bottom).
    fn tune_tip(&self, g: &Geo, ctx: &Ctx, x: f32, y: f32) -> Option<(String, R)> {
        let (_, c, cr) = self.clip_at(g, x, y, ctx)?;
        if y < cr.bottom() - 10.0 {
            return None;
        }
        let tk = c.audio()?;
        let info = c.x.info.get(c.take)?;
        for m in &info.tune {
            let a = (m.a - tk.src as f64).max(0.0) as u64;
            let b = (m.b - tk.src as f64).max(0.0) as u64;
            let xa = self.x_of_clip_frame(cr, c, a, ctx);
            let xb = self.x_of_clip_frame(cr, c, b, ctx).max(xa + 2.0);
            if x >= xa - 1.0 && x <= xb + 1.0 {
                let text = format!(
                    "Out of tune: {} (TUNING CHECK; CLIP MARKS in the clip menu)",
                    crate::tuning::label(m, ctx.project.sample_rate)
                );
                return Some((text, R::new(xa, cr.bottom() - 6.0, xb - xa, 6.0)));
            }
        }
        None
    }

    fn clip_at<'a>(
        &self,
        g: &Geo,
        x: f32,
        y: f32,
        ctx: &'a Ctx,
    ) -> Option<(usize, &'a Arc<Clip>, R)> {
        for row in &g.rows {
            if let RowKind::Track(ti) = row.kind {
                if y < row.y || y >= row.y + row.h {
                    continue;
                }
                let t = &ctx.project.tracks[ti];
                for c in t.clips.iter().rev() {
                    let cr = self.clip_rect(g, row, c, ctx.tm);
                    if cr.contains(x, y) {
                        return Some((ti, c, cr));
                    }
                }
            }
        }
        None
    }

    /// 1.11.0 nav: smooth scrolling (a touchpad): the tracks and the
    /// timeline move by the delta (40 px and 8 % of the view per wheel
    /// click, as the wheel), Ctrl zooms smoothly at the mouse. Where the
    /// wheel steps something (menus, the tempo row, a header's chips and
    /// marks, Alt, Ctrl+Alt for the heights) it comes as whole wheel
    /// clicks instead (false).
    fn smooth(
        &mut self,
        m: &Mouse,
        dx: f32,
        dy: f32,
        g: &Geo,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        if self.menu.is_some()
            || self.track_menu.is_some()
            || self.clip_menu.is_some()
            || m.mods.alt
            || g.tempo.contains(m.x, m.y)
            || self.wheel_steps_header(m, g, ctx)
        {
            return false;
        }
        if m.mods.ctrl {
            if dy == 0.0 {
                return true;
            }
            let at = if g.tl().contains(m.x, m.y) || g.ruler.contains(m.x, m.y) {
                m.x
            } else {
                g.ruler.x
            };
            self.zoom(g, 1.25f32.powf(dy), at);
            self.hand_scrolled(ctx, out);
        } else {
            if dx != 0.0 {
                let span = (g.ruler.w / self.ppb) as f64;
                self.scroll_x = (self.scroll_x + dx as f64 * span * 0.08).max(0.0);
                self.glide = None;
                self.hand_scrolled(ctx, out);
            }
            if dy != 0.0 {
                let max_y = (g.total - g.body.h + 40.0).max(0.0);
                self.scroll_y = (self.scroll_y - dy * 40.0).clamp(0.0, max_y);
            }
        }
        out.push(Action::Redraw);
        true
    }

    /// Whether the wheel at the mouse steps something in a track header
    /// (the TIME OFFSET mark, the preset or VARY chip) rather than
    /// scrolling.
    fn wheel_steps_header(&self, m: &Mouse, g: &Geo, ctx: &Ctx) -> bool {
        if m.x >= g.body.x + g.hw {
            return false;
        }
        let Some((row, ti)) = g
            .rows
            .iter()
            .find(|r| m.y >= r.y && m.y < r.y + r.h)
            .and_then(|r| match r.kind {
                RowKind::Track(ti) => Some((*r, ti)),
                _ => None,
            })
        else {
            return false;
        };
        let t = &ctx.project.tracks[ti];
        let on_mark = self
            .offset_marks
            .get(&t.id)
            .is_some_and(|r| r.grow(2.0).contains(m.x, m.y));
        let chips = self.chip_rects(g, &row, t);
        let on_preset = t.instrument.is_some()
            && chips
                .as_ref()
                .and_then(|c| c.preset)
                .is_some_and(|r| r.contains(m.x, m.y));
        let on_vary = chips
            .as_ref()
            .and_then(|c| c.vary)
            .is_some_and(|r| r.contains(m.x, m.y));
        on_mark || on_preset || on_vary
    }

    /// 1.11.0 nav: a new start of play ends a follow pause.
    fn note_play_start(&self, ctx: &Ctx) {
        let playing = ctx.status.playing;
        if playing && !self.was_playing.get() {
            self.follow_paused.set(false);
        }
        self.was_playing.set(playing);
    }

    /// 1.11.0 nav: the timeline was scrolled or zoomed by hand: while
    /// playing with following on, following pauses (said once) so the
    /// view stays where it was put.
    fn hand_scrolled(&self, ctx: &Ctx, out: &mut Vec<Action>) {
        if ctx.status.playing && ctx.ui.follow && !self.follow_paused.replace(true) {
            out.push(Action::Say(
                "Following paused while you look around: play again or Ctrl+Shift+F brings it back"
                    .into(),
            ));
        }
    }

    /// 1.11.0 nav: the tracks' scroll bar at the right of the tracks
    /// (needed only when the tracks do not fit; the scroll goes 40 px
    /// past the last one, as the wheel does).
    fn vbar(&self, g: &Geo) -> super::scrollbar::Bar {
        let t = super::scrollbar::THICK;
        let total = if g.total > g.body.h {
            g.total + 40.0
        } else {
            0.0
        };
        super::scrollbar::Bar::new(
            R::new(g.body.right() - t - 1.0, g.body.y + 2.0, t, g.body.h - 4.0),
            true,
            total as f64,
            g.body.h as f64,
            self.scroll_y as f64,
        )
    }

    fn ensure_visible(&mut self, g: &Geo, beat: f64) {
        let x = self.x_of(g, beat);
        if x < g.ruler.x || x > g.ruler.right() - 8.0 {
            let span = (g.ruler.w / self.ppb) as f64;
            self.scroll_x = (beat - span * 0.1).max(0.0);
        }
    }

    // ------------------------------------------------- 1.6.2 sizes

    /// A track's header height as drawn (gliding to a new size).
    fn track_h(&self, t: &Track) -> f32 {
        if let Some(h) = self.vglide.as_ref().and_then(|v| v.height(t.id)) {
            return h;
        }
        crate::views::clamp(t.height) as f32
    }

    /// A frame of a size glide: the scroll follows; done once the
    /// project has the new heights.
    fn vglide_step(&mut self, ctx: &Ctx) {
        let Some(v) = &self.vglide else {
            return;
        };
        let (s, done) = v.step(ctx.project);
        self.scroll_y = s.max(0.0);
        if done {
            self.vglide = None;
        }
    }

    /// The heights shown now and where a size change takes them, as a
    /// glide; the scroll goes to `scroll`.
    fn glide_heights(&mut self, op: &Op, scroll: f32, ctx: &Ctx) {
        let Op::SetHeights { heights } = op else {
            return;
        };
        let from: Vec<(u32, f32)> = ctx
            .project
            .tracks
            .iter()
            .map(|t| (t.id, self.track_h(t)))
            .collect();
        let to: Vec<(u32, f32)> = from
            .iter()
            .map(|(id, h)| {
                let n = heights
                    .iter()
                    .find(|x| x.0 == *id)
                    .map(|x| crate::views::clamp(x.1) as f32)
                    .unwrap_or_else(|| {
                        self.vglide
                            .as_ref()
                            .and_then(|v| v.target().iter().find(|x| x.0 == *id).map(|x| x.1))
                            .unwrap_or(*h)
                    });
                (*id, n)
            })
            .collect();
        self.vglide = sizes::VGlide::new(from, to, (self.scroll_y, scroll.max(0.0)));
    }

    /// The heights a running glide ends at (or the project's).
    fn target_heights(&self, ctx: &Ctx) -> Vec<(u32, u16)> {
        ctx.project
            .tracks
            .iter()
            .map(|t| {
                let h = self
                    .vglide
                    .as_ref()
                    .and_then(|v| v.target().iter().find(|x| x.0 == t.id).map(|x| x.1 as u16))
                    .unwrap_or(t.height);
                (t.id, h)
            })
            .collect()
    }

    /// Where the view must scroll so the track at `y` stays under the
    /// mouse once the tracks have `heights`.
    fn anchored_scroll(&self, g: &Geo, y: f32, heights: &[(u32, u16)], ctx: &Ctx) -> f32 {
        let mut top_new = 0.0;
        for row in &g.rows {
            let (old_h, new_h, id) = match row.kind {
                RowKind::Track(ti) => {
                    let t = &ctx.project.tracks[ti];
                    let base = self.track_h(t);
                    // A row kept taller by its comp lanes stays that tall.
                    let comp = if row.h > base + 0.5 { row.h } else { 0.0 };
                    let n = heights
                        .iter()
                        .find(|x| x.0 == t.id)
                        .map(|x| crate::views::clamp(x.1) as f32)
                        .unwrap_or(base)
                        .max(comp);
                    (row.h, n, Some(t.id))
                }
                _ => (row.h, row.h, None),
            };
            if id.is_some() && y >= row.y && y < row.y + old_h {
                let frac = (y - row.y) / old_h.max(1.0);
                return (g.body.y + top_new + frac * new_h - y).max(0.0);
            }
            top_new += new_h;
        }
        self.scroll_y
    }

    /// `Ctrl+Alt+wheel`: every track a little taller or smaller, the one
    /// under the mouse kept in place.
    fn zoom_tracks(&mut self, g: &Geo, f: f32, y: f32, ctx: &Ctx, out: &mut Vec<Action>) {
        let base = self.target_heights(ctx);
        let heights: Vec<(u32, u16)> = base
            .iter()
            .map(|(id, h)| {
                let n = (*h as f32 * f).round() as u16;
                // Always at least a pixel's step.
                let n = if f > 1.0 {
                    n.max(h + 1)
                } else {
                    n.min(h.saturating_sub(1))
                };
                (*id, crate::views::clamp(n))
            })
            .collect();
        let Some(op) = sizes::changes(ctx.project, &heights) else {
            return;
        };
        self.focus_prev = None;
        let scroll = self.anchored_scroll(g, y, &heights, ctx);
        self.glide_heights(&op, scroll, ctx);
        out.push(Action::Op(op));
        out.push(Action::Redraw);
    }

    /// The SIZE chip and the FOCUS chip (in the PARTS row of the tool
    /// column).
    fn size_chips(&self, g: &Geo) -> Option<(R, R)> {
        // 1.6.3 rec: in the toolbar with + TRACK (they size tracks), no
        // longer on the PARTS row.
        let b = self.tool_layout(g);
        Some((b[4], b[5]))
    }

    /// The SIZE menu at the chip.
    fn open_size_menu(&mut self, at: R, ctx: &Ctx, out: &mut Vec<Action>) {
        let sel = sizes::selected(
            ctx.project,
            ctx.ui.track,
            &ctx.ui.tracks,
            &ctx.ui.clips,
            !ctx.status.groups_off,
        );
        let items = sizes::menu_items(ctx.project, !sel.is_empty(), self.focus_prev.is_some())
            .into_iter()
            .map(|(l, a)| (l, MenuAct::Size(a)))
            .collect();
        self.open_menu(items, (at.x, at.bottom() + 2.0, 250.0), out);
    }

    /// Do a SIZE action (the menu, the chips, the keys).
    fn size_act(&mut self, act: &SizeAct, ctx: &Ctx, out: &mut Vec<Action>) {
        let p = ctx.project;
        let sel = sizes::selected(
            p,
            ctx.ui.track,
            &ctx.ui.tracks,
            &ctx.ui.clips,
            !ctx.status.groups_off,
        );
        let r = self.last_r.get();
        let g = self.geo(r, ctx);
        let mut scroll = self.scroll_y;
        let none_selected = |out: &mut Vec<Action>| {
            out.push(Action::Say(
                "select a track (or clips) first: sizes for the selected tracks".into(),
            ))
        };
        let op = match act {
            SizeAct::All(sz) => {
                self.focus_prev = None;
                out.push(Action::Say(format!("All tracks {}", sz.name())));
                sizes::set(p, &sizes::all(p), sz.height())
            }
            SizeAct::Selected(sz) => {
                if sel.is_empty() {
                    none_selected(out);
                    None
                } else {
                    self.focus_prev = None;
                    sizes::set(p, &sel, sz.height())
                }
            }
            SizeAct::Step { up, selected } => {
                let ids = if *selected {
                    sel.clone()
                } else {
                    sizes::all(p)
                };
                if ids.is_empty() {
                    none_selected(out);
                    None
                } else {
                    self.focus_prev = None;
                    // From where a glide on its way ends.
                    let mut q = p.clone();
                    for (id, h) in self.target_heights(ctx) {
                        if let Some(t) = q.track_mut(id) {
                            t.height = h;
                        }
                    }
                    sizes::step(&q, &ids, *up)
                }
            }
            SizeAct::Fit => {
                self.focus_prev = None;
                // 1.6.2: only the tracks shown (not hidden, not in a closed
                // folder) share the window.
                let shown: Vec<u32> = g
                    .rows
                    .iter()
                    .filter_map(|r| match r.kind {
                        RowKind::Track(i) => p.tracks.get(i).map(|t| t.id),
                        _ => None,
                    })
                    .collect();
                let n = shown.len();
                let lanes: f32 = g
                    .rows
                    .iter()
                    .filter(|r| !matches!(r.kind, RowKind::Track(_)))
                    .map(|r| r.h)
                    .sum();
                let h = sizes::fit_height(n, g.body.h - lanes - 2.0);
                scroll = 0.0;
                out.push(Action::Say(format!(
                    "FIT: {n} tracks at {h} px{}",
                    if h == crate::views::Size::Compact.height()
                        && (h as f32) * (n as f32) > g.body.h
                    {
                        " (COMPACT, the rest scrolls)"
                    } else {
                        ""
                    }
                )));
                sizes::set(p, &shown, h)
            }
            SizeAct::Focus => match self.focus_prev.take() {
                Some(prev) => {
                    out.push(Action::Say("FOCUS off: the sizes from before".into()));
                    sizes::changes(p, &prev)
                }
                None if sel.is_empty() => {
                    none_selected(out);
                    None
                }
                None => {
                    let (prev, now) = sizes::focus(p, &sel);
                    self.focus_prev = Some(prev);
                    out.push(Action::Say(
                        "FOCUS: the selected tracks LARGE, the rest COMPACT (again: back)".into(),
                    ));
                    // The first focused track stays where it was.
                    if let Some(row) = g.rows.iter().find(
                        |r| matches!(r.kind, RowKind::Track(ti) if sel.contains(&p.tracks[ti].id)),
                    ) {
                        scroll = self.anchored_scroll(&g, row.y + 1.0, &now, ctx);
                        if scroll > 0.0 {
                            scroll = (scroll - (row.y - g.body.y).max(0.0)).max(0.0);
                        }
                    }
                    let op = sizes::changes(p, &now);
                    if op.is_none() {
                        self.focus_prev = None;
                    }
                    op
                }
            },
            SizeAct::SaveView(slot) => {
                // 1.19 editx: the frame adds the layout (views, windows,
                // panels, split) to the view saved.
                out.push(Action::Ui(UiChange::Layout(*slot, true)));
                let op = sizes::save(p, *slot, self.scroll_y, self.scroll_x, self.ppb);
                out.push(Action::Say(format!(
                    "Saved VIEW {slot}: F{} brings it back",
                    slot + 4
                )));
                out.push(Action::Op(op));
                None
            }
            SizeAct::Recall(slot) => match p.views.iter().find(|v| v.slot == *slot) {
                Some(v) => {
                    self.focus_prev = None;
                    self.glide = None;
                    self.scroll_x = v.scroll_x.max(0.0);
                    if v.ppb > 0.0 {
                        self.ppb = v.ppb.clamp(MIN_PPB, 480.0);
                    }
                    scroll = v.scroll_y;
                    out.push(Action::Say(v.name.clone()));
                    // 1.19 editx: and the rest of the layout.
                    if v.layout.is_some() {
                        out.push(Action::Ui(UiChange::Layout(*slot, false)));
                    }
                    let op = sizes::changes(p, &v.heights);
                    if op.is_none() {
                        self.scroll_y = scroll.max(0.0);
                    }
                    op
                }
                None => {
                    out.push(Action::Say(format!(
                        "no VIEW {slot} yet: Shift+F{} saves the view as it is",
                        slot + 4
                    )));
                    None
                }
            },
            SizeAct::RenameView(slot) => {
                if let Some(v) = p.views.iter().find(|v| v.slot == *slot) {
                    let mut ed = TextEdit::new(&v.name).with_max_len(40);
                    ed.select_all();
                    self.rename = Some((Rename::View(*slot), ed, R::default()));
                    out.push(Action::Say(format!(
                        "Type a name for VIEW {slot} (F{}); Enter keeps it, empty: its own name",
                        slot + 4
                    )));
                }
                None
            }
            // 1.19 editx
            SizeAct::Layouts => {
                out.push(Action::Say(
                    "A VIEW (F5 to F8) keeps the track sizes, scroll and zoom, and the layout: the view, the Mix look, detached windows and their places, the open panel and the Edit split (Shift+F5 to F8 saves)".into(),
                ));
                None
            }
            SizeAct::DeleteView(slot) => {
                if let Some(op) = sizes::delete(p, *slot) {
                    out.push(Action::Op(op));
                    out.push(Action::Say(format!("VIEW {slot} forgotten")));
                }
                None
            }
        };
        if let Some(op) = op {
            self.glide_heights(&op, scroll, ctx);
            out.push(Action::Op(op));
        }
        out.push(Action::Redraw);
    }

    /// A size key (Record): None when `k` is not one.
    fn size_key(&self, k: &KeyEvent) -> Option<SizeAct> {
        const F5: u32 = 0xffc2;
        if (F5..F5 + crate::views::SLOTS as u32).contains(&k.sym) && !k.ctrl && !k.alt {
            let slot = (k.sym - F5) as u8 + 1;
            return Some(if k.shift {
                SizeAct::SaveView(slot)
            } else {
                SizeAct::Recall(slot)
            });
        }
        match (k.key, k.ch().map(|c| c.to_ascii_lowercase())) {
            (Some(Key::Up), _) | (Some(Key::Down), _) if k.ctrl && k.alt => Some(SizeAct::Step {
                up: k.key == Some(Key::Up),
                selected: k.shift,
            }),
            (_, Some('f')) if k.ctrl && k.alt && !k.shift => Some(SizeAct::Fit),
            (_, Some('f')) if k.alt && !k.ctrl && !k.shift => Some(SizeAct::Focus),
            _ => None,
        }
    }

    /// The zoom keys: zoom (`f`), then glide there from where it was.
    fn zoom_glide(&mut self, g: &Geo, f: impl FnOnce(&mut Self)) {
        // From where it is (a glide on its way too), to where the zoom
        // puts its target.
        let before = (self.scroll_x, self.ppb);
        if let Some((_, (s, p))) = self.glide.take() {
            self.scroll_x = s;
            self.ppb = p;
        }
        f(self);
        let w = g.ruler.w.max(1.0) as f64;
        let from = [before.0, before.0 + w / before.1 as f64, 0.0, 0.0];
        let to = [self.scroll_x, self.scroll_x + w / self.ppb as f64, 0.0, 0.0];
        if let Some(gl) = super::glide::Glide::new(from, to) {
            self.glide = Some((gl, (self.scroll_x, self.ppb)));
            self.scroll_x = before.0;
            self.ppb = before.1;
        }
    }

    /// A frame of a running zoom glide.
    fn glide_step(&mut self, w: f32) {
        let Some((gl, (s, p))) = self.glide else {
            return;
        };
        let (v, done) = gl.now();
        if done {
            self.scroll_x = s;
            self.ppb = p;
            self.glide = None;
        } else {
            self.scroll_x = v[0].max(0.0);
            self.ppb = (w.max(1.0) as f64 / (v[1] - v[0]).max(1e-6)) as f32;
        }
    }

    fn zoom(&mut self, g: &Geo, factor: f32, at_x: f32) {
        let b = self.beat_of(g, at_x);
        self.ppb = (self.ppb * factor).clamp(MIN_PPB, 480.0);
        self.scroll_x = (b - ((at_x - g.ruler.x) / self.ppb) as f64).max(0.0);
    }

    /// Zoom to the selected clips (the loop or the whole song without).
    fn zoom_selection(&mut self, g: &Geo, ctx: &Ctx) {
        let mut a = f64::MAX;
        let mut e = f64::MIN;
        for t in &ctx.project.tracks {
            for c in t.clips.iter().filter(|c| ctx.ui.clips.contains(&c.id)) {
                a = a.min(c.start);
                e = e.max(clip_end(c, ctx.tm));
            }
        }
        if a > e {
            return self.zoom_fit(g, ctx);
        }
        let len = (e - a).max(0.5);
        let margin = len * 0.05;
        self.ppb = (g.ruler.w / (len + 2.0 * margin) as f32).clamp(MIN_PPB, 480.0);
        self.scroll_x = (a - margin).max(0.0);
    }

    fn zoom_fit(&mut self, g: &Geo, ctx: &Ctx) {
        let end = ctx.project.end_beat(ctx.tm).max(16.0);
        self.ppb = ((g.ruler.w - 20.0) / end as f32).clamp(MIN_PPB, 480.0);
        self.scroll_x = 0.0;
    }

    // ------------------------------------------------------------ drawing

    // 1.5.0 recmode
    /// The punch range as the ruler shows it (a drag shows what it will
    /// set) and whether recording uses it (PUNCH RANGE, or a drag).
    fn punch_shown(&self, ctx: &Ctx) -> (Range, bool) {
        let p = ctx.project.punch;
        let used = crate::recmode::mode(ctx.project) == crate::recmode::RecMode::Range;
        match self.drag {
            Some(Drag::Loop { a, b, punch: true }) if (b - a).abs() > 1e-6 => (
                Range {
                    on: true,
                    start: a.min(b),
                    end: a.max(b),
                },
                true,
            ),
            Some(Drag::PunchEdge { inn, beat }) => {
                let (s, e) = if inn {
                    (beat.min(p.end), p.end)
                } else {
                    (p.start, beat.max(p.start))
                };
                (
                    Range {
                        on: true,
                        start: s,
                        end: e,
                    },
                    true,
                )
            }
            _ => (p, used),
        }
    }

    /// The punch range edge under `x` (true: the in), only while PUNCH
    /// RANGE uses it.
    fn punch_edge_at(&self, g: &Geo, ctx: &Ctx, x: f32) -> Option<bool> {
        let p = ctx.project;
        if crate::recmode::mode(p) != crate::recmode::RecMode::Range || !crate::recmode::range_on(p)
        {
            return None;
        }
        let (x0, x1) = (self.x_of(g, p.punch.start), self.x_of(g, p.punch.end));
        let (d0, d1) = ((x - x0).abs(), (x - x1).abs());
        if d0.min(d1) > 5.0 {
            return None;
        }
        Some(d0 <= d1)
    }

    /// The ruler menu's punch rows: the record mode, the range from the
    /// loop, the selected clips or the selection, and REMOVE.
    fn punch_menu(&self, ctx: &Ctx) -> Vec<(String, MenuAct)> {
        use crate::recmode::{self as rm, RecMode};
        let p = ctx.project;
        let mut v = Vec::new();
        let now = rm::mode(p);
        for m in RecMode::ALL {
            if m == now {
                continue;
            }
            if let Some(op) = rm::set_mode_op(p, m) {
                v.push((format!("REC MODE {}", m.name()), MenuAct::Do(op)));
            }
        }
        if p.looping.end > p.looping.start {
            if let Some(op) = rm::set_range_op(p, p.looping.start, p.looping.end) {
                v.push(("PUNCH RANGE FROM THE LOOP".into(), MenuAct::Do(op)));
            }
        }
        if let Some((a, b)) = rm::clips_span(p, &ctx.ui.clips, ctx.tm) {
            if let Some(op) = rm::set_range_op(p, a, b) {
                v.push((
                    "PUNCH RANGE FROM THE SELECTED CLIPS".into(),
                    MenuAct::Do(op),
                ));
            }
        }
        if let Some((a, b)) = self.selection_span(ctx) {
            if let Some(op) = rm::set_range_op(p, a, b) {
                v.push(("PUNCH RANGE FROM THE SELECTION".into(), MenuAct::Do(op)));
            }
        }
        if let Some(op) = rm::clear_range_op(p) {
            v.push(("REMOVE THE PUNCH RANGE (ALT+CLICK)".into(), MenuAct::Do(op)));
        }
        v
    }

    /// The time selection (Ctrl+drag over audio) in beats.
    fn selection_span(&self, ctx: &Ctx) -> Option<(f64, f64)> {
        self.time_selection(ctx.project, ctx.tm)
    }

    /// 1.11.0 export: the time selection (Ctrl+drag over audio) in beats,
    /// for Export's SELECTION.
    pub fn time_selection(&self, p: &crate::model::Project, tm: &TempoMap) -> Option<(f64, f64)> {
        let mut span: Option<(f64, f64)> = None;
        for s in self.sels() {
            let Some((_, c)) = p.find_clip(s.clip) else {
                continue;
            };
            let s0 = tm.beat_to_sample(c.start);
            let a = tm.sample_to_beat(s0 + s.f0.min(s.f1) as f64);
            let b = tm.sample_to_beat(s0 + s.f0.max(s.f1) as f64);
            span = Some(match span {
                Some((x, y)) => (x.min(a), y.max(b)),
                None => (a, b),
            });
        }
        span.filter(|(a, b)| b > a)
    }

    fn draw_ruler(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let pal = ctx.pal;
        let r = g.ruler;
        c.gradient(
            r,
            0.0,
            pal.panel.mix(Rgb::WHITE, 0.04),
            pal.panel.mix(Rgb::BLACK, 0.12),
        );
        c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.5);
        let free = ctx.project.free_time() || self.ruler_time;
        let tm = ctx.tm;
        let b0 = self.scroll_x.max(0.0);
        let b1 = self.beat_of(g, r.right());
        if free {
            // Seconds: a label every 1, 5, 10, 30 or 60 s.
            let s0 = tm.beat_to_secs(b0);
            let s1 = tm.beat_to_secs(b1);
            let px_per_s = (g.ruler.w as f64 / (s1 - s0).max(1e-6)) as f32;
            let step = [
                1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0,
            ]
            .into_iter()
            .find(|s| *s as f32 * px_per_s >= 60.0)
            .unwrap_or(3600.0);
            let mut s = (s0 / step).floor() * step;
            while s <= s1 {
                let x = self.x_of(g, tm.secs_to_beat(s)).floor();
                if x >= r.x {
                    c.rect(R::new(x, r.y + 12.0, 1.0, r.h - 12.0), pal.label, 0.6);
                    c.text(
                        Face::Mono,
                        8.5,
                        x + 3.0,
                        r.y + 11.0,
                        Align::Left,
                        pal.label,
                        1.0,
                        &crate::tempo::format_secs(s).replace(".000", ""),
                    );
                }
                s += step;
            }
        } else {
            let (bar0, _, _) = tm.bar_of(b0);
            let bar_px = (tm.bar_len(b0) * self.ppb as f64) as f32;
            let every = [1i64, 2, 4, 8, 16, 32, 64, 128, 256, 512]
                .into_iter()
                .find(|n| *n as f32 * bar_px >= 34.0)
                .unwrap_or(1024);
            // Small ticks no closer than 4 px when zoomed far out.
            let minor = [1i64, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024]
                .into_iter()
                .find(|n| *n as f32 * bar_px >= 4.0)
                .unwrap_or(1024)
                .min(every);
            let mut bar = bar0 - bar0.rem_euclid(minor);
            loop {
                let b = tm.bar_start(bar);
                if b > b1 {
                    break;
                }
                let x = self.x_of(g, b).floor();
                if x >= r.x - 1.0 {
                    let major = bar % every == 0;
                    let top = if major { r.y + 11.0 } else { r.y + 18.0 };
                    c.rect(
                        R::new(x, top, 1.0, r.bottom() - top),
                        pal.label,
                        if major { 0.7 } else { 0.35 },
                    );
                    if major {
                        c.text(
                            Face::Mono,
                            8.5,
                            x + 3.0,
                            r.y + 11.0,
                            Align::Left,
                            pal.text,
                            0.9,
                            &format!("{}", bar + 1),
                        );
                    }
                }
                bar += minor;
            }
        }
        // Loop and punch ranges along the top.
        let lp = ctx.project.looping;
        if lp.end > lp.start {
            let (x0, x1) = (self.x_of(g, lp.start), self.x_of(g, lp.end));
            let lr = R::new(
                x0.max(r.x),
                r.y + 1.0,
                (x1.min(r.right()) - x0.max(r.x)).max(0.0),
                5.0,
            );
            if lr.w > 0.0 {
                c.rrect(lr, 2.0, pal.accent, if lp.on { 0.9 } else { 0.3 });
            }
        }
        // The punch range (1.5.0 recmode): bright with edges to grab in
        // PUNCH RANGE, dim while it is kept but not used; PUNCH CLIP
        // shows the selected clips' span in red. A drag shows what it
        // will set.
        let mode = crate::recmode::mode(ctx.project);
        let (pu, used) = self.punch_shown(ctx);
        let band = |c: &mut Canvas, a: f64, b: f64, col: Rgb, alpha: f32, edges: bool| {
            let (x0, x1) = (self.x_of(g, a), self.x_of(g, b));
            let pr = R::new(
                x0.max(r.x),
                r.y + 7.0,
                (x1.min(r.right()) - x0.max(r.x)).max(0.0),
                4.0,
            );
            if pr.w > 0.0 {
                c.rect(pr, col, alpha);
            }
            if edges {
                for x in [x0, x1] {
                    if x >= r.x && x <= r.right() {
                        c.rect(R::new(x.round() - 1.0, r.y + 3.0, 2.0, 12.0), col, 0.95);
                    }
                }
            }
        };
        if pu.end > pu.start {
            let lit = pu.on && used;
            band(
                c,
                pu.start,
                pu.end,
                pal.warn,
                if lit { 0.9 } else { 0.3 },
                lit,
            );
        }
        if mode == crate::recmode::RecMode::Clip {
            if let Some((a, b)) = crate::recmode::clips_span(ctx.project, &ctx.ui.clips, tm) {
                band(c, a, b, Rgb(236, 64, 48), 0.9, true);
            }
        }
        // Markers: a flag with the name.
        for m in &ctx.project.markers {
            let x = self.x_of(g, m.beat);
            if x < r.x - 60.0 || x > r.right() {
                continue;
            }
            let mc = m
                .color
                .map(|i| w::track_color(i, pal))
                .unwrap_or(pal.lcd_on);
            c.rect(R::new(x, r.bottom() - 9.0, 1.0, 9.0), mc, 0.9);
            c.polygon(
                &[
                    (x, r.bottom() - 9.0),
                    (x + 7.0, r.bottom() - 9.0),
                    (x, r.bottom() - 1.0),
                ],
                mc,
                1.0,
            );
            let name = m.name.clone();
            c.text(
                Face::Sans,
                8.0,
                x + 8.0,
                r.bottom() - 11.0,
                Align::Left,
                mc,
                1.0,
                &name,
            );
        }
    }

    /// The SONGS row (`songs_lane`), with a song drag shown as it goes.
    fn draw_songs(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let (sx, ppb, x0) = (self.scroll_x, self.ppb as f64, g.ruler.x);
        let x_of = move |b: f64| x0 + ((b - sx) * ppb) as f32;
        let preview;
        let songs = match self.drag {
            Some(Drag::Song { id, mode, d, .. }) if d.abs() > 1e-9 => {
                preview = crate::songs::drag(&ctx.project.songs, id, mode, d);
                &preview
            }
            _ => &ctx.project.songs,
        };
        super::songs_lane::draw(c, g.songs, ctx, songs, &x_of);
    }

    /// A press on the SONGS row: drag a song or its ends, double-click to
    /// rename (or make one on an empty stretch), right-click for its menu
    /// (Ctrl: its colour).
    #[allow(clippy::too_many_arguments)]
    fn songs_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        g: &Geo,
        ctx: &Ctx,
        free: bool,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        let p = ctx.project;
        let beat = self.beat_of(g, x).max(0.0);
        let (sx, ppb, x0) = (self.scroll_x, self.ppb as f64, g.ruler.x);
        let x_of = move |b: f64| x0 + ((b - sx) * ppb) as f32;
        match super::songs_lane::hit(&p.songs, x, &x_of) {
            Some((i, mode)) => {
                let s = &p.songs[i];
                if button == 3 && m.mods.ctrl {
                    self.open_color_menu(ColorOf::Song(s.id), x, y, out);
                } else if button == 3 {
                    let items = song_items(s, ctx);
                    self.open_menu(items, (x, y, 300.0), out);
                } else if double {
                    self.song_field(s.id, SongField::Name, ctx, out);
                } else if button == 1 {
                    self.drag = Some(Drag::Song {
                        id: s.id,
                        mode,
                        d: 0.0,
                        grab: beat,
                    });
                }
            }
            None if button == 3 => {
                let mut items = Vec::new();
                if let Some(song) = crate::songs::from_loop(p) {
                    let (a, b) = (song.start, song.end);
                    items.push((
                        format!("MAKE A SONG FROM THE LOOP ({})", self.span_text(ctx, a, b)),
                        MenuAct::Do(Op::SetSongs {
                            songs: crate::songs::add(&p.songs, song),
                        }),
                    ));
                }
                if let Some(song) = crate::songs::from_parts(p, beat) {
                    let (a, b) = (song.start, song.end);
                    items.push((
                        format!("MAKE A SONG FROM THE PARTS ({})", self.span_text(ctx, a, b)),
                        MenuAct::Do(Op::SetSongs {
                            songs: crate::songs::add(&p.songs, song),
                        }),
                    ));
                }
                let (start, len) = crate::arrange::bars_at(p, beat, 8);
                items.push((
                    "NEW SONG HERE (8 BARS)".into(),
                    MenuAct::Do(Op::SetSongs {
                        songs: crate::songs::add(
                            &p.songs,
                            Song {
                                id: 0,
                                name: crate::songs::new_name(&p.songs),
                                start,
                                end: start + len,
                                key: String::new(),
                                color: p.songs.len() as u8,
                            },
                        ),
                    }),
                ));
                if !p.songs.is_empty() {
                    items.push((
                        "EXPORT ALBUM (ONE FILE PER SONG)...".into(),
                        MenuAct::SongEdit(0, SongMenu::Album),
                    ));
                }
                self.open_menu(items, (x, y, 320.0), out);
            }
            None if double => {
                let song = crate::songs::from_parts(p, beat)
                    .filter(|s| beat >= s.start && beat < s.end)
                    .unwrap_or_else(|| {
                        let (start, len) = if free {
                            (beat.floor(), 60.0)
                        } else {
                            crate::arrange::bars_at(p, beat, 8)
                        };
                        Song {
                            id: 0,
                            name: crate::songs::new_name(&p.songs),
                            start,
                            end: start + len,
                            key: String::new(),
                            color: p.songs.len() as u8,
                        }
                    });
                out.push(Action::Op(Op::SetSongs {
                    songs: crate::songs::add(&p.songs, song),
                }));
                out.push(Action::Say(
                    "A new song: drag it or its ends, double-click to rename, right-click for tempo, meter and key".into(),
                ));
            }
            None => {}
        }
        true
    }

    /// "BARS 9-24" (or the time in free time).
    fn span_text(&self, ctx: &Ctx, a: f64, b: f64) -> String {
        if ctx.project.free_time() {
            return format!(
                "{} - {}",
                crate::tempo::format_secs(ctx.tm.beat_to_secs(a)),
                crate::tempo::format_secs(ctx.tm.beat_to_secs(b))
            );
        }
        let ba = ctx.tm.bar_of(a + 1e-9).0 + 1;
        let bb = ctx.tm.bar_of((b - 1e-6).max(a)).0 + 1;
        format!("BARS {ba}-{bb}")
    }

    /// A text field over song `id` for its name, tempo or key.
    fn song_field(&mut self, id: u32, f: SongField, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(s) = ctx.project.songs.iter().find(|s| s.id == id) else {
            return;
        };
        let text = match f {
            SongField::Name => s.name.clone(),
            SongField::Bpm => {
                let b = crate::songs::tempo_of(&ctx.project.time, s.start);
                format!("{}", (b * 100.0).round() / 100.0)
            }
            SongField::Key => s.key.clone(),
        };
        self.rename = Some((
            Rename::Song(id, f),
            TextEdit::new(&text).with_max_len(32),
            R::default(),
        ));
        out.push(Action::Redraw);
    }

    fn song_menu_act(&mut self, id: u32, what: SongMenu, ctx: &Ctx, out: &mut Vec<Action>) {
        match what {
            SongMenu::Field(f) => self.song_field(id, f, ctx, out),
            SongMenu::Go => {
                if let Some(s) = ctx.project.songs.iter().find(|s| s.id == id) {
                    out.push(Action::Send(ToEngine::Transport {
                        cmd: TransportCmd::Locate { beat: s.start },
                    }));
                }
            }
            SongMenu::Colour => {
                let r = self.last_r.get();
                let (x, y) = self.hover.unwrap_or((r.cx(), r.cy()));
                self.open_color_menu(ColorOf::Song(id), x, y, out);
            }
            SongMenu::Album => {
                // 1.11.0 export: Export opens on SONGS.
                super::panels::open_on_songs();
                self.reqs.borrow_mut().push(Req::Open(PanelKind::Export))
            }
            SongMenu::Info => {
                // 1.19 export: Export opens on RELEASE INFO.
                super::panels::open_on_info();
                self.reqs.borrow_mut().push(Req::Open(PanelKind::Export))
            }
        }
    }

    fn draw_parts(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let pal = ctx.pal;
        let r = g.parts;
        c.rect(r, pal.inset, 1.0);
        c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.4);
        if ctx.project.parts.is_empty() && r.h > super::lanes::THIN {
            // Say what the row is for until it has parts.
            c.text(
                Face::Sans,
                9.0,
                r.x + 8.0,
                r.cy() - 5.5,
                Align::Left,
                pal.label,
                0.9,
                "Double-click or right-click to add parts (INTRO, VERSE, CHORUS ...), then drag them to rearrange the song",
            );
        }
        for (i, p) in ctx.project.parts.iter().enumerate() {
            let (x0, x1) = (self.x_of(g, p.start), self.x_of(g, p.end));
            if x1 < r.x || x0 > r.right() {
                continue;
            }
            let col = w::track_color(p.color, pal);
            let pr = self.part_rect(g, p);
            if pr.w <= 1.0 {
                continue;
            }
            let live = ctx.status.part == i as i64;
            c.rrect(pr, 3.0, col, if live { 0.95 } else { 0.78 });
            let looped = Self::part_looped(ctx, p);
            if looped {
                c.rrect_stroke(pr.grow(1.0), 3.5, pal.accent, 1.0, 1.5);
            }
            if self.parts_ui.sel == Some(p.id) {
                c.rrect_stroke(pr, 3.0, pal.text, 0.95, 1.5);
            } else if self
                .parts_ui
                .sel
                .is_some_and(|s| form::linked_with(ctx, s, p.id))
            {
                c.rrect_stroke(pr, 3.0, pal.text, 0.5, 1.0);
            }
            // Part morphing: the glide in as a rising wedge, a dot for a
            // snapshot.
            if let Some(sc) = ctx.project.scene(p.id) {
                if sc.morph_bars > 0 && !ctx.project.free_time() {
                    let gb = p.start + ctx.tm.bar_len(p.start) * sc.morph_bars as f64;
                    let gx = self.x_of(g, gb.min(p.end)).min(pr.right());
                    if gx > pr.x + 2.0 {
                        c.polygon(
                            &[(pr.x, pr.bottom()), (gx, pr.y), (gx, pr.bottom())],
                            Rgb::BLACK,
                            0.22,
                        );
                    }
                }
                if sc.snap.is_some() && pr.w > 14.0 {
                    let hold_w = if p.hold { 16.0 } else { 0.0 };
                    c.circle(
                        pr.right() - hold_w - 6.0,
                        pr.y + pr.h * 0.5,
                        2.5,
                        Rgb::WHITE,
                        0.85,
                    );
                }
            }
            let ink = if col.luma() > 0.5 {
                Rgb(24, 22, 20)
            } else {
                Rgb::WHITE
            };
            let hold_w = if p.hold { 16.0 } else { 0.0 };
            let lr = self.part_loop_rect(pr, p);
            let loop_w = if lr.is_some() { 18.0 } else { 0.0 };
            // A linked part's chain mark (1.5.0) left of the hold and loop
            // signs.
            let links = form::link_count(ctx, p.id);
            let link_w = if links >= 2 && pr.w - hold_w - loop_w > 80.0 {
                form::draw_link_badge(c, pr.right() - hold_w - loop_w - 4.0, pr.cy(), links, ink);
                form::LINK_BADGE_W + 4.0
            } else {
                0.0
            };
            if let Some(lr) = lr {
                if looped {
                    c.rrect(lr, 2.0, pal.accent, 0.95);
                }
                w::glyph(c, Glyph::Loop, lr.cx(), lr.cy(), 9.0, ink);
            }
            let name = w::fit(
                c,
                Face::Sans,
                10.0,
                (pr.w - 8.0 - hold_w - loop_w - link_w).max(0.0),
                &p.name,
            );
            c.text_spaced(
                Face::Sans,
                10.0,
                pr.x + 5.0,
                pr.cy() - 6.0,
                Align::Left,
                ink,
                1.0,
                &name,
                0.5,
            );
            if p.hold && pr.w > 30.0 {
                let hx = pr.right() - 10.0;
                c.rrect(
                    R::new(hx - 6.0, pr.y + 2.0, 12.0, pr.h - 4.0),
                    2.0,
                    Rgb::BLACK,
                    0.3,
                );
                c.text(
                    Face::Sans,
                    8.0,
                    hx,
                    pr.cy() - 5.0,
                    Align::Center,
                    ink,
                    1.0,
                    "H",
                );
            }
        }
    }

    fn draw_tool(&mut self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let pal = ctx.pal;
        let r = g.tool;
        w::plate(c, r, pal);
        c.rect(R::new(r.right() - 1.0, r.y, 1.0, r.h), Rgb::BLACK, 0.5);
        for (i, rr) in self.tool_buttons(g).iter().enumerate() {
            match i {
                0 | 1 => {
                    // 1.6.2 snap: SNAP over GRID, BAR or FREE; the grid
                    // under ADAPT (following the zoom) or GRID.
                    let free_time = ctx.project.free_time();
                    let (top, main, lit) = if i == 0 {
                        let m = ctx.ui.snap_mode();
                        let main = match m {
                            super::snap::SnapMode::Grid => "GRID",
                            super::snap::SnapMode::Bar => "BAR",
                            super::snap::SnapMode::Free => "FREE",
                        };
                        (
                            "SNAP",
                            main.to_string(),
                            m != super::snap::SnapMode::Free && !free_time,
                        )
                    } else {
                        let top = if ctx.ui.adaptive { "ADAPT" } else { "GRID" };
                        (top, grid_label(ctx), false)
                    };
                    two_line_chip(c, *rr, pal, top, &main, lit);
                }
                2 => {
                    // Automation writing: lit when armed, red while it writes.
                    let label = match ctx.status.auto_mode {
                        AutoMode::Off => "AUTO",
                        AutoMode::Touch => "TOUCH",
                        AutoMode::Latch => "LATCH",
                    };
                    let on = ctx.status.auto_mode != AutoMode::Off;
                    let col = if ctx.status.playing {
                        pal.warn
                    } else {
                        pal.accent
                    };
                    w::toggle(c, *rr, pal, label, on, col);
                }
                _ => {
                    // 1.6.3 rec: + TRACK leads the track group.
                    two_line_chip(c, *rr, pal, "TRACK", "+", false);
                }
            }
        }
        // 1.19 editx: RIPPLE, lit when on.
        let lay = self.tool_layout(g);
        let rip = ctx.ui.ripple;
        two_line_chip(
            c,
            lay[6],
            pal,
            "RIPPLE",
            rip.label(),
            rip != crate::editx::RippleMode::Off,
        );
        // A line before the track group.
        c.rect(
            R::new(lay[3].x - 3.0, lay[3].y + 3.0, 1.0, lay[3].h - 6.0),
            Rgb::BLACK,
            0.35,
        );
        // Each row's name at the left of it.
        for (row, rr) in &g.stack.rows {
            let label = row.label();
            if label.is_empty() {
                continue;
            }
            c.rect(R::new(r.x, rr.y, r.w - 1.0, 1.0), Rgb::BLACK, 0.18);
            c.text_spaced(
                Face::Sans,
                7.5,
                r.x + 8.0,
                rr.cy() - 5.0,
                Align::Left,
                pal.label,
                1.0,
                label,
                1.2,
            );
        }
        // 1.6.2 sizes: SIZE and FOCUS (1.6.3: in the track group).
        if let Some((sr, fr)) = self.size_chips(g) {
            let size = sizes::chip_label(ctx.project);
            let size = size.trim_start_matches("SIZE ");
            two_line_chip(c, sr, pal, "SIZE", size, false);
            let on = self.focus_prev.is_some();
            two_line_chip(c, fr, pal, "FOCUS", if on { "ON" } else { "OFF" }, on);
        }
        if g.tempo.h > 0.0 {
            // The song's tempo and meter, or how many changes it has.
            let tt = &ctx.project.time;
            let changes = tt.tempo.len() + tt.meter.len();
            let t = if changes <= 2 {
                let (n, d) = ctx.tm.meter_at(0.0);
                format!("{} BPM  {n}/{d}", tempo_lane::bpm_text(ctx.tm.bpm_at(0.0)))
            } else if changes == 3 {
                "1 CHANGE".to_string()
            } else {
                format!("{} CHANGES", changes - 2)
            };
            c.text(
                Face::Mono,
                8.0,
                r.right() - 8.0,
                g.tempo.cy() - 5.0,
                Align::Right,
                pal.label,
                1.0,
                &t,
            );
        }
        super::songs_lane::label(c, r, g.songs, ctx);
    }

    fn tool_buttons(&self, g: &Geo) -> [R; 4] {
        let b = self.tool_layout(g);
        [b[0], b[1], b[2], b[3]]
    }

    /// The toolbar: SNAP, the grid, RIPPLE (1.19; index 6), AUTO, then
    /// the track group: + TRACK, SIZE and FOCUS (1.6.3 rec; two-line
    /// chips like SNAP and the grid).
    fn tool_layout(&self, g: &Geo) -> [R; 7] {
        let r = g.tool;
        let y = g.ruler.y + 3.0;
        let h = RULER - 6.0;
        // In the order drawn: SNAP, GRID, RIPPLE, AUTO, + TRACK, SIZE,
        // FOCUS; `at` is each one's index in the result.
        let at = [0usize, 1, 6, 2, 3, 4, 5];
        let (ws, gap, group, edge) = if r.w >= 220.0 {
            ([34.0, 36.0, 32.0, 30.0, 20.0, 24.0, 28.0], 2.0, 2.0, 5.0)
        } else {
            ([26.0, 28.0, 26.0, 24.0, 20.0, 20.0, 22.0], 1.0, 1.0, 4.0)
        };
        let mut x = r.x + edge;
        let mut out = [R::default(); 7];
        for (i, wd) in ws.iter().enumerate() {
            if i == 4 {
                // A little more space before the track group.
                x += group;
            }
            out[at[i]] = R::new(x, y, *wd, h);
            x += wd + gap;
        }
        // What is left goes to + TRACK's chip.
        let spare = (r.right() - edge - (x - gap)).max(0.0);
        out[3].w += spare;
        out[4].x += spare;
        out[5].x += spare;
        out
    }

    /// Header controls of a track row: arm, monitor, mute, solo, lanes,
    /// input.
    fn header_buttons(&self, g: &Geo, row: &Row) -> [R; 6] {
        let x = g.body.x + 10.0 + row.indent;
        let y = row.y + 24.0;
        let (s, h) = (21.0, 18.0);
        let mut out = [R::default(); 6];
        // 1.6.2 sizes: COMPACT is one line, the name and then arm, mute
        // and solo at the right before the meter (monitor, the lanes and
        // the input are in the larger sizes).
        if sizes::is_compact(row.h) {
            let y = row.y + ((row.h - h) * 0.5).floor();
            let right = g.body.x + g.hw - 18.0;
            out[3] = R::new(right - s, y, s, h);
            out[2] = R::new(right - 2.0 * s - 3.0, y, s, h);
            out[0] = R::new(right - 3.0 * s - 6.0, y, s, h);
            // 1.12.0 auto: the lanes button in COMPACT too (else a
            // compact track's automation could not be opened by mouse).
            out[4] = R::new(right - 4.0 * s - 9.0, y, s, h);
            return out;
        }
        for (i, o) in out.iter_mut().enumerate().take(5) {
            *o = R::new(x + i as f32 * (s + 3.0), y, s, h);
        }
        // 1.6.2: an indented header gives the input button less, and it
        // stops before the meter (narrow windows).
        let ix = x + 5.0 * (s + 3.0) + 4.0;
        let iw = (g.body.x + g.hw - 16.0 - ix).clamp(18.0, 52.0);
        out[5] = R::new(ix, y, iw, h);
        out
    }

    // 1.6.2 folders
    /// The open/closed arrow of a folder's header.
    fn folder_arrow(&self, g: &Geo, row: &Row) -> R {
        R::new(g.body.x + 8.0 + row.indent, row.y + 4.0, 13.0, 17.0)
    }

    /// The plugin line of a track header (tall enough rows): the
    /// instrument chip, the preset field (its arrows at the ends) and the
    /// FX button. Audio tracks and buses: only the FX button.
    fn chip_rects(&self, g: &Geo, row: &Row, t: &Track) -> Option<Chips> {
        if row.h < 58.0 {
            return None;
        }
        let x0 = g.body.x + 10.0 + row.indent;
        let right = g.body.x + g.hw - 18.0;
        let (y, h) = (row.y + 46.0, 16.0);
        let fx = R::new(right - 44.0, y, 44.0, h);
        if t.kind != TrackKind::Instrument {
            return Some(Chips {
                inst: None,
                preset: None,
                vary: None,
                fx,
            });
        }
        let vary = R::new(fx.x - 4.0 - 18.0, y, 18.0, h);
        let fx_x = vary.x;
        let room = fx_x - 4.0 - x0;
        // 1.6.3 rec: the instrument chip as wide as its name needs (the
        // short name when the preset needs the room), the preset the rest.
        let (full, preset) = chip_names(t);
        let iw = inst_chip_w(&full, &preset, room);
        let inst = R::new(x0, y, iw, h);
        let pr = R::new(
            x0 + iw + 4.0,
            y,
            (fx_x - 4.0 - (x0 + iw + 4.0)).max(30.0),
            h,
        );
        Some(Chips {
            inst: Some(inst),
            preset: Some(pr),
            vary: Some(vary),
            fx,
        })
    }

    fn draw_chips(&self, c: &mut Canvas, ch: &Chips, t: &Track, ctx: &Ctx) {
        let pal = ctx.pal;
        if let (Some(ir), Some(pr)) = (ch.inst, ch.preset) {
            let open = t
                .instrument
                .as_ref()
                .is_some_and(|s| ctx.editors.contains(&s.id));
            let (full, _) = chip_names(t);
            // 1.6.3 rec: the whole name, else the short one ("SVARTSYNTH").
            let name = chip_plugin_name(&full, &mut |s: &str| {
                c.text_width(Face::Sans, 8.5, s, 0.0) <= ir.w - 10.0
            });
            let bypassed = t.instrument.as_ref().is_some_and(|i| i.bypass);
            let bg = if open { pal.accent } else { pal.inset };
            c.rrect(ir, 3.0, bg, 1.0);
            c.rrect_stroke(ir, 3.0, pal.chassis_lo, 0.9, 1.0);
            w::text_in(
                c,
                R::new(ir.x + 5.0, ir.y + 2.5, ir.w - 10.0, 12.0),
                Face::Sans,
                8.5,
                Align::Left,
                if open {
                    Rgb::BLACK
                } else if bypassed {
                    pal.label
                } else {
                    pal.text
                },
                1.0,
                &name,
            );
            // The preset field: < name >.
            c.rrect(pr, 3.0, pal.inset, 1.0);
            c.rrect_stroke(pr, 3.0, pal.chassis_lo, 0.9, 1.0);
            if let Some(i) = &t.instrument {
                let (p, changed) = super::presets::state_preset(&i.state);
                // The arrows: small filled triangles.
                let (cy, hh) = (pr.cy(), 3.5);
                for (x, d) in [(pr.x + 7.0, -1.0f32), (pr.right() - 7.0, 1.0)] {
                    c.polygon(
                        &[
                            (x - 2.5 * d, cy - hh),
                            (x + 2.5 * d, cy),
                            (x - 2.5 * d, cy + hh),
                        ],
                        pal.label,
                        0.9,
                    );
                }
                w::text_in(
                    c,
                    R::new(pr.x + 12.0, pr.y + 2.5, pr.w - 24.0, 12.0),
                    Face::Sans,
                    8.5,
                    Align::Center,
                    pal.accent,
                    1.0,
                    &format!("{p}{}", if changed { "*" } else { "" }),
                );
            }
        }
        // VARY: a die (three pips).
        if let (Some(vr), Some(_)) = (ch.vary, &t.instrument) {
            c.rrect(vr, 3.0, pal.inset, 1.0);
            c.rrect_stroke(vr, 3.0, pal.chassis_lo, 0.9, 1.0);
            let (cx, cy) = (vr.cx(), vr.cy());
            for (dx, dy) in [(-3.5f32, -3.5f32), (0.0, 0.0), (3.5, 3.5)] {
                c.circle(cx + dx, cy + dy, 1.4, pal.accent, 1.0);
            }
        }
        // FX n, with a mark when a slot is bypassed.
        let n = t.fx.len();
        let any_bypass = t.slots().any(|s| s.bypass);
        let frozen = t.frozen.is_some();
        let label = if frozen {
            "FROZEN".to_string()
        } else if n == 0 {
            "FX".to_string()
        } else {
            format!("FX {n}")
        };
        // Low-latency recording leaves some of them out now: LL.
        let ll = ctx
            .status
            .ll_bypassed
            .iter()
            .filter(|(id, _)| *id == t.id)
            .count();
        let label = if ll > 0 {
            format!("LL {ll}/{n}")
        } else {
            label
        };
        w::button(c, ch.fx, pal, &label, false, frozen || ll > 0);
        if any_bypass {
            c.circle(ch.fx.right() - 4.0, ch.fx.y + 4.0, 2.5, pal.warn, 1.0);
        }
    }

    // 1.12.0 auto
    /// The tooltip over a lane header: the lamp, the X, the name.
    #[allow(clippy::too_many_arguments)]
    fn lane_tip(
        &self,
        g: &Geo,
        row: &Row,
        ti: usize,
        li: usize,
        ctx: &Ctx,
        x: f32,
        y: f32,
    ) -> Option<(String, R)> {
        let t = ctx.project.tracks.get(ti)?;
        let lane = t.automation.get(li)?;
        let hr = R::new(g.body.x, row.y, g.hw, row.h);
        let name = target_name(t, &lane.target, ctx.project);
        if (hr.x + 8.0..hr.x + 24.0).contains(&x) && y < row.y + 19.0 {
            let r = R::new(hr.x + 8.0, row.y + 3.0, 16.0, 16.0);
            return Some((
                if lane.on {
                    format!("{name} lane on: click turns it OFF (the points are kept)")
                } else {
                    format!("{name} lane OFF: click turns it on")
                },
                r,
            ));
        }
        if x > hr.right() - 24.0 && y < row.y + 20.0 {
            let r = R::new(hr.right() - 22.0, row.y + 4.0, 14.0, 14.0);
            return Some((
                format!(
                    "Remove the {name} lane (a lane with points asks again; Ctrl+Z brings it back)"
                ),
                r,
            ));
        }
        Some((
            format!("{name}: right click for the lane's menu (clear, copy, paste, height, remove)"),
            R::new(hr.x + 26.0, row.y + 2.0, (hr.w - 52.0).max(10.0), 16.0),
        ))
    }

    /// The tooltip for a point over a track header's controls.
    fn header_tip(&self, g: &Geo, ctx: &Ctx, x: f32, y: f32) -> Option<(String, R)> {
        if x > g.body.x + g.hw || y < g.body.y {
            return None;
        }
        let row = g.rows.iter().find(|r| y >= r.y && y < r.y + r.h)?;
        let ti = match row.kind {
            RowKind::Track(ti) => ti,
            // 1.12.0 auto: what a lane header's parts do.
            RowKind::Lane(ti, li) => return self.lane_tip(g, row, ti, li, ctx, x, y),
            _ => return None,
        };
        let t = &ctx.project.tracks[ti];
        if let Some(ch) = self.chip_rects(g, row, t) {
            // 1.6.3 rec: the whole names (the chips cut them).
            let (full, preset) = chip_names(t);
            if let Some(ir) = ch.inst.filter(|r| r.contains(x, y)) {
                let text = if t.instrument.is_some() {
                    format!("{full}: click opens its window (F), right click swaps it")
                } else {
                    "Choose an instrument for this track".into()
                };
                return Some((text, ir));
            }
            if let Some(pr) = ch.preset.filter(|r| r.contains(x, y)) {
                return Some((
                    format!(
                        "Preset {preset}: the arrows or the wheel step (Ctrl+Left/Right), click for the list"
                    ),
                    pr,
                ));
            }
            if ch.fx.contains(x, y) {
                let ll: Vec<String> = ctx
                    .status
                    .ll_bypassed
                    .iter()
                    .filter(|(id, _)| *id == t.id)
                    .filter_map(|(_, s)| t.fx.iter().find(|x| x.id == *s))
                    .map(|s| {
                        crate::plugins::find(&s.plugin)
                            .map(|e| e.name.to_string())
                            .unwrap_or_else(|| s.plugin.to_uppercase())
                    })
                    .collect();
                if !ll.is_empty() {
                    return Some((
                        format!(
                            "Low latency bypasses {} while armed (Ctrl+Alt+L)",
                            ll.join(", ")
                        ),
                        ch.fx,
                    ));
                }
                return Some(("The plugins of this track (Shift+F)".into(), ch.fx));
            }
            if let Some(vr) = ch.vary.filter(|r| r.contains(x, y)) {
                return Some((
                    format!(
                        "Vary the preset a little, {:.0}% (Alt+V; the wheel sets how much)",
                        super::presets::vary_amount() * 100.0
                    ),
                    vr,
                ));
            }
        }
        let b = self.header_buttons(g, row);
        let i = b.iter().position(|r| r.contains(x, y))?;
        let bus = matches!(t.kind, TrackKind::Bus | TrackKind::Vca);
        let text = match i {
            0 if !bus && t.x.rec_safe => {
                "Record safe: this track cannot be armed (track menu)".to_string()
            }
            0 if !bus => format!("Record arm: {} (R)", if t.arm { "armed" } else { "off" }),
            1 if !bus => match t.monitor {
                Monitor::Auto => "Monitor input: auto, while armed (I)".to_string(),
                Monitor::On => "Monitor input: always on (I)".to_string(),
                Monitor::Off => "Monitor input: off (I)".to_string(),
            },
            2 => format!("Mute{} (M)", if t.mute { ": muted" } else { "" }),
            3 => format!("Solo{} (Alt+S)", if t.solo { ": soloed" } else { "" }),
            // 1.12.0 auto: how many lanes and which.
            4 => super::autolanes::summary(t, ctx.project),
            5 if t.kind == TrackKind::Audio => {
                "Audio input: click for the next, right click for the previous".to_string()
            }
            5 if t.kind == TrackKind::Instrument => "Plays from every MIDI input".to_string(),
            _ => return None,
        };
        Some((text, b[i]))
    }

    // 1.6.3 rec
    /// The tooltip of a toolbar chip.
    fn tool_tip(&self, g: &Geo, x: f32, y: f32) -> Option<(String, R)> {
        let b = self.tool_layout(g);
        let i = b.iter().position(|r| r.contains(x, y))?;
        let text = match i {
            0 => "Snap: GRID, BAR or FREE (click; right click goes back; Shift while dragging: the other)",
            1 => "The grid: ADAPT follows the zoom, or a fixed grid (click; keys 1 to 7, 0 ADAPTIVE, Shift+T triplets)",
            2 => "Automation: AUTO plays it, TOUCH and LATCH write it (click; right click goes back)",
            6 => "RIPPLE: OFF, TRACK (later clips on the track follow a delete, move or trim) or ALL (everything later follows: tracks, markers, automation, parts, tempo); Alt+P",
            3 => "Add a track (N, Ctrl+T)",
            4 => "Track sizes and the saved views F5 to F8 (right click: all one size smaller; Ctrl+Alt+Up/Down)",
            _ => "FOCUS: the selected tracks LARGE, the rest COMPACT; again: the sizes before (Alt+F)",
        };
        Some((text.to_string(), b[i]))
    }

    /// The header's meter; an input meter leaves room for its "IN" mark.
    fn meter_rect(&self, g: &Geo, row: &Row, t: &Track) -> R {
        let top = if w::shows_input(t) { 14.0 } else { 5.0 };
        R::new(g.body.x + g.hw - 12.0, row.y + top, 6.0, row.h - top - 5.0)
    }

    fn draw_header(&mut self, c: &mut Canvas, g: &Geo, row: &Row, t: &Track, ctx: &Ctx) {
        let pal = ctx.pal;
        let hr = R::new(g.body.x, row.y, g.hw, row.h);
        let sel = ctx.ui.track == Some(t.id);
        // 1.6.5 tracks: picked tracks light up more, with an edge.
        let picked = ctx.ui.tracks.len() > 1 && ctx.ui.tracks.contains(&t.id);
        let (a0, a1) = if picked {
            (0.20, 0.14)
        } else if sel {
            (0.10, 0.06)
        } else {
            (0.0, 0.0)
        };
        c.gradient(
            hr,
            0.0,
            pal.chassis_hi.mix(pal.accent, a0),
            pal.chassis.mix(pal.accent, a1),
        );
        if picked {
            c.rect(
                R::new(hr.right() - 4.0, hr.y + 1.0, 3.0, hr.h - 2.0),
                pal.accent,
                0.85,
            );
        }
        c.rect(R::new(hr.x, hr.bottom() - 1.0, hr.w, 1.0), Rgb::BLACK, 0.45);
        c.rect(R::new(hr.right() - 1.0, hr.y, 1.0, hr.h), Rgb::BLACK, 0.5);
        let col = w::track_color(t.color, pal);
        c.rect(R::new(hr.x, hr.y, 5.0, hr.h - 1.0), col, 1.0);
        // 1.6.2 folders: the brackets of the folders it is in, and a
        // folder's arrow before its name.
        if t.x.parent.is_some() {
            super::folders_ui::brackets(c, ctx.project, t, hr.x + 7.0, hr, INDENT, pal);
        }
        let mut nx = hr.x + 10.0 + row.indent;
        if t.x.folder {
            let ar = self.folder_arrow(g, row);
            super::folders_ui::arrow(c, ar.cx(), ar.cy(), !t.x.collapsed, pal.text);
            nx = ar.right() + 2.0;
        }
        // The name (or its field while renaming).
        let name_r = if sizes::is_compact(row.h) {
            let b = self.header_buttons(g, row);
            // 1.12.0 auto: the lanes button comes first.
            let end = b[4].x;
            R::new(
                nx,
                hr.y + ((row.h - 17.0) * 0.5).floor(),
                (end - 4.0 - nx).max(20.0),
                17.0,
            )
        } else {
            R::new(nx, hr.y + 4.0, hr.right() - 20.0 - nx, 17.0)
        };
        let renaming = matches!(&self.rename, Some((Rename::Track(id), _, _)) if *id == t.id);
        if renaming {
            if let Some((_, ed, rr)) = &mut self.rename {
                *rr = name_r;
                w::on_top(name_r.grow(2.0));
                niruaudio::gui::textfield::draw_text_field(
                    c,
                    name_r,
                    Some(ed),
                    "",
                    true,
                    true,
                    Default::default(),
                    pal,
                );
            }
        } else {
            // The name as given; a bus says so with a tag, as in Mix.
            let name = w::track_name(t);
            let bus = matches!(t.kind, TrackKind::Bus | TrackKind::Vca);
            // 1.6.1 route: the VCA tag (a VCA fader, or the one it follows).
            let vtag = if t.kind == TrackKind::Vca {
                Some("VCA".to_string())
            } else {
                w::vca_label(t, ctx.project)
            };
            let room = if t.x.folder {
                name_r.w - 58.0
            } else if bus {
                name_r.w - 34.0
            } else {
                name_r.w
            } - if t.x.group.is_some() { 26.0 } else { 0.0 }
                - if vtag.is_some() && t.kind != TrackKind::Vca {
                    26.0
                } else {
                    0.0
                }
                // 1.7.0 timing
                - if t.x.time_offset_ms != 0.0 { 48.0 } else { 0.0 }
                // 1.16 feel
                - if t.x.feel.is_some() { 52.0 } else { 0.0 }
                // 1.19 editx: the padlock and the note mark.
                - if t.x.lock { 14.0 } else { 0.0 }
                - if t.x.notes.trim().is_empty() { 0.0 } else { 14.0 };
            let shown = w::fit(c, Face::Sans, 11.5, room, &name);
            w::text_in(
                c,
                name_r,
                Face::Sans,
                11.5,
                Align::Left,
                if sel { pal.accent } else { pal.text },
                1.0,
                &shown,
            );
            let mut tx = name_r.x + c.text_width(Face::Sans, 11.5, &shown, 0.0) + 6.0;
            if t.x.folder {
                let n = ctx.project.descendants(t.id).len();
                tx += super::folders_ui::tag(c, tx, name_r.cy(), n, pal) + 3.0;
            } else if t.kind == TrackKind::Bus {
                tx += w::bus_tag(c, tx, name_r.cy(), pal, false) + 3.0;
            }
            // Its edit group.
            if let Some(gid) = t.x.group {
                tx += w::group_tag(c, tx, name_r.cy(), gid, ctx.status.groups_off, pal) + 3.0;
            }
            if let Some(v) = vtag {
                tx += w::vca_tag(c, tx, name_r.cy(), &v, pal) + 3.0;
            }
            // 1.7.0 timing: the TIME OFFSET, when it has one.
            match super::trackmenu::offset_mark(t) {
                Some(m) => {
                    let tw = w::vca_tag(c, tx, name_r.cy(), &m, pal);
                    self.offset_marks
                        .insert(t.id, R::new(tx, (name_r.cy() - 6.0).round(), tw, 12.0));
                }
                None => {
                    self.offset_marks.remove(&t.id);
                }
            }
            // 1.16 feel: the FEEL chip, faint while FEEL is off.
            match super::feelui::chip(t) {
                Some(m) => {
                    let x0 = tx
                        + self
                            .offset_marks
                            .get(&t.id)
                            .map(|r| r.w + 3.0)
                            .unwrap_or(0.0);
                    let on = ctx.project.feel.as_ref().is_some_and(|f| f.on)
                        && t.x.feel.is_some_and(|f| f.on);
                    let tw = c.text_width(Face::Sans, 7.5, &m, 0.8) + 8.0;
                    let r = R::new(x0, (name_r.cy() - 6.0).round(), tw, 12.0);
                    c.rrect(r, 2.5, pal.accent, if on { 0.55 } else { 0.15 });
                    c.text_spaced(
                        Face::Sans,
                        7.5,
                        r.x + 4.0,
                        r.y + 1.5,
                        Align::Left,
                        pal.text,
                        if on { 1.0 } else { 0.6 },
                        &m,
                        0.8,
                    );
                    self.feel_marks.insert(t.id, r);
                }
                None => {
                    self.feel_marks.remove(&t.id);
                }
            }
            // 1.19 editx: the padlock and the note after the tags.
            let mx = self
                .feel_marks
                .get(&t.id)
                .or_else(|| self.offset_marks.get(&t.id))
                .map(|r| r.right() + 3.0)
                .unwrap_or(tx);
            self.ex_header_marks(c, t, mx, name_r.cy(), pal);
        }
        let b = self.header_buttons(g, row);
        let hov = |r: R| self.tip.as_ref().is_some_and(|(_, tr)| *tr == r);
        // 1.6.2 folders: a folder's arm arms the tracks in it.
        if t.x.folder && !crate::folders::armable(ctx.project, t.id).is_empty() {
            w::icon_toggle(
                c,
                b[0],
                pal,
                Glyph::Arm,
                super::folders_ui::armed(ctx.project, t.id),
                Rgb(214, 64, 52),
                hov(b[0]),
                false,
                "",
            );
        }
        if !matches!(t.kind, TrackKind::Bus | TrackKind::Vca) {
            w::icon_toggle(
                c,
                b[0],
                pal,
                if t.x.rec_safe {
                    Glyph::Lock
                } else {
                    Glyph::Arm
                },
                t.arm,
                Rgb(214, 64, 52),
                hov(b[0]),
                false,
                "",
            );
            let (on, slash, badge) = match t.monitor {
                Monitor::Auto => (false, false, "A"),
                Monitor::On => (true, false, ""),
                Monitor::Off => (false, true, ""),
            };
            if b[1].w > 0.0 {
                w::icon_toggle(
                    c,
                    b[1],
                    pal,
                    Glyph::Speaker,
                    on,
                    pal.led,
                    hov(b[1]),
                    slash,
                    badge,
                );
            }
        }
        w::toggle(c, b[2], pal, "M", t.mute, Rgb(226, 170, 60));
        w::toggle(c, b[3], pal, "S", t.solo, Rgb(120, 190, 120));
        if b[4].w > 0.0 {
            // 1.12.0 auto: closed lanes with points glow (an accent edge
            // and their count), so a track's automation is never out of
            // mind.
            let open = t.x.auto_open;
            let has = super::autolanes::has_automation(t);
            let n = t.automation.len().min(9).to_string();
            w::icon_toggle(
                c,
                b[4],
                pal,
                Glyph::Curve,
                open,
                pal.accent,
                hov(b[4]),
                false,
                if has && !open { &n } else { "" },
            );
            if has && !open {
                c.rrect_stroke(b[4], 3.0, pal.accent, 0.95, 1.4);
            }
        }
        if !matches!(t.kind, TrackKind::Bus | TrackKind::Vca) && b[5].w > 0.0 {
            // 1.6.5 io: with the channel's name ("IN 1  GUITAR DI").
            let inp = input_label(&t.input.audio);
            // 1.16 drums2: a kit output says whose output it plays; a
            // baked track, that it is baked.
            let kit =
                t.x.aux_from
                    .and_then(|a| ctx.project.track(a.track))
                    .map(|s| format!("FROM {}", s.name));
            let label = if t.kind == TrackKind::Instrument {
                "MIDI".to_string()
            } else if let Some(k) = kit {
                k
            } else if t.x.baked.is_some() {
                "BAKED".to_string()
            } else {
                inp
            };
            w::button(c, b[5], pal, &label, false, false);
        }
        // Instrument, preset and effects.
        if let Some(ch) = self.chip_rects(g, row, t) {
            self.draw_chips(c, &ch, t, ctx);
        }
        // 1.6.2 sizes: LARGE and XL say what the track is and where it
        // goes.
        if sizes::has_info(row.h) {
            let ir = R::new(hr.x + 10.0, hr.y + 68.0, hr.w - 30.0, 11.0);
            let line = sizes::info_line(ctx.project, t);
            let shown = w::fit(c, Face::Sans, 8.0, ir.w, &line);
            w::text_in(c, ir, Face::Sans, 8.0, Align::Left, pal.label, 1.0, &shown);
        }
        let mr = self.meter_rect(g, row, t);
        w::meter_in(c, mr, Some(g.body), &[0.0], &[], pal, pal.led);
        if w::shows_input(t) {
            let mx = mr.cx();
            if row.y + 4.0 >= g.body.y && row.y + 13.0 <= g.body.bottom() {
                w::input_mark(c, mx, row.y + 4.0);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_clip(
        &mut self,
        c: &mut Canvas,
        cr: R,
        clip: &Clip,
        t: &Track,
        tl: R,
        ctx: &Ctx,
        ghost: bool,
    ) {
        let pal = ctx.pal;
        if cr.right() < tl.x || cr.x > tl.right() {
            return;
        }
        // Clip to the timeline by hand, on whole pixels (crisp edges).
        let vx0 = cr.x.max(tl.x).round();
        let vx1 = cr.right().min(tl.right()).round();
        if vx1 - vx0 < 1.0 {
            return;
        }
        let vr = R::new(vx0, cr.y.round(), vx1 - vx0, cr.h.round());
        let col = w::track_color(clip.color.unwrap_or(t.color), pal);
        let sel = ctx.ui.clips.contains(&clip.id);
        let lane_bg = pal.inset.mix(pal.chassis_lo, 0.5);
        let body_a = if clip.mute {
            0.35
        } else if ghost {
            0.5
        } else {
            0.78
        };
        let body = col.mix(lane_bg, 0.62);
        c.rrect(vr, 4.0, body, body_a);
        // A soft light from the top of the body.
        c.rect(
            R::new(vr.x + 1.0, vr.y + 15.0, vr.w - 2.0, 1.0),
            Rgb::WHITE,
            if pal.light { 0.25 } else { 0.06 },
        );
        // The header band: rounded at the top, square where it meets the
        // body (opaque, so the two shapes do not show their overlap).
        let head_col = if self.live_head {
            pal.warn.mix(col, 0.25)
        } else if clip.mute {
            col.mix(lane_bg, 0.6)
        } else if ghost {
            col.mix(lane_bg, 0.35)
        } else {
            col
        };
        let head = R::new(vr.x, vr.y, vr.w, 15.0);
        c.rrect(head, 4.0, head_col, 1.0);
        c.rect(R::new(vr.x, vr.y + 8.0, vr.w, 7.0), head_col, 1.0);
        c.rect(
            R::new(vr.x + 3.0, vr.y + 1.0, (vr.w - 6.0).max(0.0), 1.0),
            Rgb::WHITE,
            0.22,
        );
        let ink = if head_col.luma() > 0.5 {
            Rgb(24, 22, 20)
        } else {
            Rgb::WHITE
        };
        let takes = clip.takes();
        // 1.6.3 rec: the loop icon first, then the take badge, then the
        // name in what is left; nothing draws over anything else.
        let icon = match clip.data {
            ClipData::Midi { .. } => true,
            ClipData::Audio { .. } => clip.comp.is_empty() && !ghost,
        };
        let mut head = head_layout(vr.w, cr.right() <= vx1 + 0.5, icon, takes > 1);
        // 1.11.0 proj: on comp lanes, the comp chip left of the badge.
        let chip = self.comp_view(t, clip) && !ghost && comp_chip_fits(&head);
        if chip {
            head.name_w -= COMP_CHIP_W + 4.0;
        }
        if head.name_w >= 14.0 {
            let nm = if clip.name.is_empty() {
                w::track_name(t)
            } else {
                clip.name.clone()
            };
            let nm = w::fit(c, Face::Sans, 9.0, head.name_w, &nm);
            c.text(
                Face::Sans,
                9.0,
                vr.x + 5.0,
                vr.y + 1.5,
                Align::Left,
                ink,
                if clip.mute { 0.6 } else { 1.0 },
                &nm,
            );
        }
        if head.badge {
            let br = self.badge_rect(cr);
            c.rrect(br, 2.0, Rgb::BLACK, 0.45);
            c.text(
                Face::Mono,
                8.0,
                br.cx(),
                br.y + 1.0,
                Align::Center,
                Rgb::WHITE,
                1.0,
                &if clip.comp.is_empty() {
                    format!("T{}/{}", clip.take + 1, takes)
                } else if crate::comps::count(clip) > 1 {
                    format!("C{}", crate::comps::active(clip) + 1)
                } else {
                    "COMP".to_string()
                },
            );
        }
        if chip {
            let r = self.comp_chip_rect(cr);
            c.rrect(r, 2.0, pal.accent, 0.55);
            let label = w::fit(
                c,
                Face::Sans,
                8.0,
                r.w - 12.0,
                &crate::comps::name(clip, crate::comps::active(clip)),
            );
            c.text(
                Face::Sans,
                8.0,
                r.x + 4.0,
                r.y + 1.0,
                Align::Left,
                Rgb::WHITE,
                1.0,
                &label,
            );
            c.text(
                Face::Sans,
                7.0,
                r.right() - 7.0,
                r.y + 1.5,
                Align::Left,
                Rgb::WHITE,
                0.9,
                "v",
            );
        }
        let inner = R::new(cr.x, cr.y + 16.0, cr.w, cr.h - 17.0);
        // Notes and waves in the track's colour, lighter than the body.
        let fg = if pal.light {
            col.mix(Rgb::BLACK, 0.35)
        } else {
            col.mix(Rgb::WHITE, 0.45)
        };
        let fg_a = if clip.mute { 0.45 } else { 1.0 };
        if self.comp_view(t, clip) && !ghost {
            self.draw_comp(c, cr, vr, clip, ctx, col, fg);
            if sel {
                c.rrect_stroke(vr.shrink(1.0), 3.5, pal.accent, 1.0, 2.0);
            } else {
                c.rrect_stroke(vr.shrink(0.5), 4.0, Rgb::BLACK, 0.45, 1.0);
            }
            return;
        }
        match &clip.data {
            ClipData::Midi { len, .. } => {
                if let Some(m) = clip.midi() {
                    // The first controller lane as a faint line behind the
                    // notes (a drone's slow mod wheel shows).
                    if let Some(l) = m.cc.iter().find(|l| l.points.len() >= 2 && l.cc < 128) {
                        let ih = inner.h - 6.0;
                        let pts: Vec<(f32, f32)> = l
                            .points
                            .iter()
                            .filter(|p| p.0 <= *len)
                            .map(|p| {
                                (
                                    cr.x + (p.0 * self.ppb as f64) as f32,
                                    inner.bottom() - 3.0 - p.1.clamp(0.0, 1.0) * ih,
                                )
                            })
                            .filter(|p| p.0 >= vx0 - 0.5 && p.0 <= vx1 + 0.5)
                            // 1.11.0 nav: a sliver of a clip at the
                            // view's edge (under 2 px) must not panic.
                            .map(|(x, y)| (x.clamp(vx0 + 1.0, (vx1 - 1.0).max(vx0 + 1.0)), y))
                            .collect();
                        c.polyline(&pts, fg, 0.3 * fg_a, 1.2);
                    }
                    if !m.notes.is_empty() && inner.h > 6.0 {
                        let lo = m.notes.iter().map(|n| n.key()).min().unwrap_or(60) as f32;
                        let hi = m.notes.iter().map(|n| n.key()).max().unwrap_or(60) as f32;
                        // At least an octave, centred on what is played.
                        let range = (hi - lo).max(12.0);
                        let lo = (lo + hi) * 0.5 - range * 0.5;
                        let ih = inner.h - 6.0;
                        let nh = (ih / (range + 1.0)).clamp(2.0, 6.0);
                        // A looped clip: the source, then its repeats
                        // (dimmed), each cut where the next begins.
                        let src = clip.loop_len().unwrap_or(*len);
                        let copies = ((*len / src.max(1e-6)) - 1e-9).ceil().max(1.0) as usize;
                        for k in 0..copies.min(512) {
                            let off = k as f64 * src;
                            let end = (off + src).min(*len);
                            let fg_a = if k > 0 { fg_a * 0.45 } else { fg_a };
                            if cr.x + (off * self.ppb as f64) as f32 > vx1 {
                                break;
                            }
                            if (cr.x + (end * self.ppb as f64) as f32) < vx0 {
                                continue;
                            }
                            for n in &m.notes {
                                if n.start() >= src || n.start() + off >= end {
                                    continue;
                                }
                                let x0 = cr.x + ((n.start() + off) * self.ppb as f64) as f32;
                                let x1 = cr.x + ((n.end() + off).min(end) * self.ppb as f64) as f32;
                                let (x0, x1) = (x0.max(vx0 + 1.0), x1.min(vx1 - 1.0));
                                if x1 <= x0 {
                                    continue;
                                }
                                let y = inner.bottom()
                                    - 3.0
                                    - (n.key() as f32 - lo + 0.5) / (range + 1.0) * ih
                                    - nh * 0.5;
                                let vel = 0.55 + 0.45 * n.vel() as f32 / 127.0;
                                let nr = R::new(x0, y, (x1 - x0 - 0.5).max(1.5), nh);
                                if nr.w >= 4.0 {
                                    c.rrect(nr, (nh * 0.4).min(1.5), fg, fg_a * vel);
                                } else {
                                    c.rect(nr, fg, fg_a * vel);
                                }
                            }
                            if k > 0 {
                                // Where a repeat begins.
                                let x = (cr.x + (off * self.ppb as f64) as f32).round();
                                if x > vx0 && x < vx1 {
                                    c.rect(R::new(x, vr.y + 15.0, 1.0, vr.h - 15.0), ink, 0.35);
                                }
                            }
                        }
                    }
                }
                // The loop handle: the top right corner (drag it to
                // repeat the clip).
                if vr.w > 24.0 && cr.right() <= vx1 + 0.5 {
                    let a = if clip.loop_len().is_some() { 1.0 } else { 0.55 };
                    loop_glyph(c, cr.right() - 9.0, vr.y, ink, a);
                }
            }
            ClipData::Audio {
                frames,
                fade_in,
                fade_out,
                gain_db,
                ..
            } => {
                let take = clip.audio().cloned();
                let peaks = take
                    .as_ref()
                    .and_then(|tk| self.peaks.borrow_mut().get(ctx.dir, &tk.file));
                let s0 = ctx.tm.beat_to_sample(clip.start);
                let mid = inner.cy();
                let amp = inner.h * 0.46 * crate::model::db_to_gain(*gain_db).min(2.0);
                if let Some((ls, step, lp)) = self.live_wave.take() {
                    // A recording in progress: its peaks as they came.
                    let dx = 1.0 / c.scale.clamp(1.0, 2.0);
                    let b0 = ctx.tm.sample_to_beat(ls as f64);
                    let step = step.max(1) as f64;
                    let mut cols = Vec::new();
                    let mut x = vx0 + 1.0;
                    while x < vx1 - 1.0 {
                        let a = b0 + ((x - cr.x) / self.ppb) as f64;
                        let b = a + (dx / self.ppb) as f64;
                        let ia = ((ctx.tm.beat_to_sample(a) - ls as f64) / step).max(0.0) as usize;
                        let ib = ((ctx.tm.beat_to_sample(b) - ls as f64) / step).ceil() as usize;
                        if ia >= lp.len() {
                            break;
                        }
                        let (mut lo, mut hi) = (0f32, 0f32);
                        for p in &lp[ia..ib.clamp(ia + 1, lp.len())] {
                            lo = lo.min(p[0]);
                            hi = hi.max(p[1]);
                        }
                        cols.push((
                            x + dx * 0.5,
                            mid - hi.max(0.0) * amp - 0.5,
                            mid - lo.min(0.0) * amp + 0.5,
                        ));
                        x += dx;
                    }
                    w::envelope(c, &cols, fg, 0.7 * fg_a, 0.85 * fg_a);
                } else if let (Some(p), Some(tk)) = (peaks, take) {
                    // A comp draws each stretch from the take that plays
                    // there (1.4.1: a punch shows old, new, old).
                    let comp_pk: Vec<(Option<std::sync::Arc<crate::engine::media::Peaks>>, u64)> =
                        match &clip.data {
                            ClipData::Audio { takes, .. } if !clip.comp.is_empty() => takes
                                .iter()
                                .map(|t| (self.peaks.borrow_mut().get(ctx.dir, &t.file), t.src))
                                .collect(),
                            _ => Vec::new(),
                        };
                    let pick = |f: f64| -> (&crate::engine::media::Peaks, u64) {
                        if comp_pk.is_empty() {
                            return (&p, tk.src);
                        }
                        match comp_pk.get(crate::comp::take_at(clip, f)) {
                            Some((Some(q), src)) => (q, *src),
                            _ => (&p, tk.src),
                        }
                    };
                    let dx = 1.0 / c.scale.clamp(1.0, 2.0);
                    let b_start = ctx.tm.sample_to_beat(s0);
                    let fpp = ctx.tm.samples_per_beat(clip.start) / self.ppb as f64;
                    let fine = fpp * (dx as f64) < p.step as f64;
                    // A looped clip draws its source again in every repeat.
                    let lp = crate::audioedit::audio_loop(clip);
                    let map = |f: f64| -> f64 {
                        match lp {
                            Some((l, ph)) => (f + ph as f64) % l as f64,
                            None => f,
                        }
                    };
                    let mut cols = Vec::new();
                    let mut hot: Vec<f32> = Vec::new();
                    let mut x = vx0 + 1.0;
                    while x < vx1 - 1.0 {
                        let xm = x + dx * 0.5;
                        let (lo, hi) = if fine {
                            let b = b_start + ((xm - cr.x) / self.ppb) as f64;
                            let f = ctx.tm.beat_to_sample(b) - s0;
                            if f >= *frames as f64 {
                                break;
                            }
                            let (pp, src) = pick(f.max(0.0));
                            peaks::at(pp, None, src as f64 + map(f.max(0.0)))
                        } else {
                            let a = b_start + ((x - cr.x) / self.ppb) as f64;
                            let b = a + (dx / self.ppb) as f64;
                            let fa = (ctx.tm.beat_to_sample(a) - s0).max(0.0) as u64;
                            let fb = ((ctx.tm.beat_to_sample(b) - s0).max(0.0) as u64).min(*frames);
                            if fa >= *frames {
                                break;
                            }
                            let sa = map(fa as f64) as u64;
                            let mut sb = sa + fb.saturating_sub(fa).max(1);
                            if let Some((l, _)) = lp {
                                sb = sb.min(l).max(sa + 1);
                            }
                            let (pp, src) = pick(fa as f64);
                            peaks::span(pp, src + sa, src + sb)
                        };
                        // Full scale in the file: a red mark (clipped).
                        if (hi >= 0.995 || lo <= -0.995) && hot.last().is_none_or(|h| xm - h >= 2.0)
                        {
                            hot.push(xm);
                        }
                        cols.push((
                            xm,
                            mid - hi.max(0.0) * amp - 0.5,
                            mid - lo.min(0.0) * amp + 0.5,
                        ));
                        x += dx;
                    }
                    w::envelope(c, &cols, fg, 0.7 * fg_a, 0.85 * fg_a);
                    for hx in hot {
                        c.rect(R::new(hx - 0.5, inner.y, 1.5, 3.0), pal.warn, 0.95);
                        c.rect(
                            R::new(hx - 0.5, inner.bottom() - 3.0, 1.5, 3.0),
                            pal.warn,
                            0.95,
                        );
                    }
                    // Where the input clipped while this take was
                    // recorded (1.4.1): a red flag (Alt+K goes there).
                    if let Some(info) = clip.x.info.get(clip.take) {
                        let red = Rgb(222, 44, 36);
                        for &f in &info.clips {
                            let off = f - tk.src as f64;
                            if off < 0.0 || off >= *frames as f64 {
                                continue;
                            }
                            let xm = self.x_of_clip_frame(cr, clip, off as u64, ctx).round();
                            if xm < vx0 || xm > vx1 {
                                continue;
                            }
                            c.rect(R::new(xm, inner.y, 1.0, inner.h), red, 0.35);
                            c.polygon(
                                &[
                                    (xm - 3.5, inner.y),
                                    (xm + 4.5, inner.y),
                                    (xm + 0.5, inner.y + 5.0),
                                ],
                                red,
                                1.0,
                            );
                        }
                    }
                    // 1.5.1 tune: where TUNING CHECK found the take out of
                    // tune, an amber strip along the bottom.
                    if let Some(info) = clip.x.info.get(clip.take) {
                        let amber = Rgb(240, 160, 40);
                        for m in &info.tune {
                            let (a, b) = (m.a - tk.src as f64, m.b - tk.src as f64);
                            if b <= 0.0 || a >= *frames as f64 {
                                continue;
                            }
                            let xa = self
                                .x_of_clip_frame(cr, clip, a.max(0.0) as u64, ctx)
                                .max(vx0);
                            let xb = self
                                .x_of_clip_frame(cr, clip, (b as u64).min(*frames), ctx)
                                .min(vx1);
                            if xb <= xa {
                                continue;
                            }
                            c.rect(R::new(xa, inner.y, xb - xa, inner.h), amber, 0.10);
                            c.rect(
                                R::new(xa, inner.bottom() - 4.0, (xb - xa).max(2.0), 3.0),
                                amber,
                                0.95,
                            );
                            if xb - xa > 44.0 && inner.h > 24.0 {
                                c.text(
                                    Face::Sans,
                                    8.0,
                                    xa + 2.0,
                                    inner.bottom() - 15.0,
                                    Align::Left,
                                    amber,
                                    1.0,
                                    &format!(
                                        "{} {:+.0}",
                                        nirutuner::tunings::note_name(m.note),
                                        m.cents
                                    ),
                                );
                            }
                        }
                    }
                    // Where each repeat of a loop begins.
                    if let Some((l, ph)) = lp {
                        let mut f = l - ph;
                        let mut k = 0;
                        while f < *frames && k < 4096 {
                            let xb = self.x_of_clip_frame(cr, clip, f, ctx).round();
                            if xb > vx1 {
                                break;
                            }
                            if xb > vx0 {
                                c.rect(R::new(xb, vr.y + 15.0, 1.0, vr.h - 15.0), ink, 0.35);
                            }
                            f += l;
                            k += 1;
                        }
                    }
                } else {
                    c.rect(R::new(vx0, mid, vx1 - vx0, 1.0), ink, 0.4);
                }
                // Fades and the gain line.
                let spb = ctx.tm.samples_per_beat(clip.start) as f32;
                let fi = cr.x + *fade_in as f32 / spb * self.ppb;
                let fo = cr.right() - *fade_out as f32 / spb * self.ppb;
                if *fade_in > 0 {
                    c.line(cr.x, inner.bottom(), fi, inner.y, ink, 0.8, 1.2);
                }
                if *fade_out > 0 {
                    c.line(fo, inner.y, cr.right(), inner.bottom(), ink, 0.8, 1.2);
                }
                for x in [fi, fo] {
                    if x >= vx0 && x <= vx1 {
                        c.rect(R::new(x - 3.0, inner.y - 1.0, 6.0, 6.0), ink, 0.9);
                    }
                }
                let gy = self.gain_y(cr, *gain_db);
                c.rect(R::new(vx0, gy, vx1 - vx0, 1.0), ink, 0.35);
                if gain_db.abs() > 0.05 && vr.w > 60.0 {
                    // On a small dark plate beside the line, kept inside
                    // the clip, so it never reads as part of the wave.
                    let text = format!("{} dB", w::db_text(*gain_db));
                    let tw = c.text_width(Face::Mono, 7.5, &text, 0.0);
                    let lr = gain_label_rect(vx1, inner, gy, tw);
                    c.rrect(lr, 3.0, Rgb::BLACK, 0.6);
                    c.text(
                        Face::Mono,
                        7.5,
                        lr.right() - 4.0,
                        lr.y + 2.0,
                        Align::Right,
                        Rgb::WHITE,
                        0.9,
                        &text,
                    );
                }
                // The loop handle (drag it to loop the audio).
                if vr.w > 24.0 && cr.right() <= vx1 + 0.5 && clip.comp.is_empty() && !ghost {
                    let a = if crate::audioedit::repeats(clip) {
                        1.0
                    } else {
                        0.55
                    };
                    loop_glyph(c, cr.right() - 9.0, vr.y, ink, a);
                }
            }
        }
        // The comp's boundaries and their crossfades (1.4.1).
        if !ghost && !clip.is_midi() && clip.comp.len() > 1 {
            let area = R::new(cr.x, cr.bottom() - 12.0, cr.w, 11.0);
            self.draw_xf(c, cr, area, vr, clip, ctx, fg);
        }
        // Hidden handles (1.5.1): a notch where more audio can be dragged
        // out.
        if !ghost && !self.comp_view(t, clip) {
            let h = super::handles::of(clip, self.file_len(clip, ctx));
            super::handles::draw(c, cr, vx0, vx1, h, ink);
        }
        // The edge under the mouse: trim it.
        if let (Some((id, left)), false) = (self.edge_hot, ghost) {
            if id == clip.id {
                let ex = if left { cr.x } else { cr.right() - 3.0 };
                if ex >= vx0 - 1.0 && ex <= vx1 {
                    c.rect(R::new(ex, vr.y + 15.0, 3.0, vr.h - 16.0), pal.accent, 0.9);
                }
            }
        }
        if sel {
            c.rrect_stroke(vr.shrink(1.0), 3.5, pal.accent, 1.0, 2.0);
        } else {
            c.rrect_stroke(vr.shrink(0.5), 4.0, Rgb::BLACK, 0.45, 1.0);
        }
        // 1.19 editx: the note and the padlock.
        if !ghost {
            self.ex_clip_marks(c, vr, clip, t, fg);
            // 1.21 import: a clip from an MP3 or an Ogg file says so.
            if let ClipData::Audio { ext, .. } = &clip.data {
                if let Some(f) = &ext.lossy {
                    self.lossy_badge(c, vr, f);
                }
            }
        }
    }

    /// Whether `clip` shows its takes as comp lanes.
    fn comp_view(&self, t: &Track, clip: &Clip) -> bool {
        clip.takes() > 1 && self.comp_open.contains(&t.id)
    }

    /// The comp lanes of a clip: one per take (at most 8), the sections
    /// that play lit in the track's colour, the others dim.
    #[allow(clippy::too_many_arguments)]
    fn draw_comp(
        &mut self,
        c: &mut Canvas,
        cr: R,
        vr: R,
        clip: &Clip,
        ctx: &Ctx,
        col: Rgb,
        fg: Rgb,
    ) {
        let pal = ctx.pal;
        let n = clip.takes().min(8);
        let inner = R::new(vr.x, cr.y + 16.0, vr.w, cr.h - 17.0);
        let lh = (inner.h / n as f32).floor().max(6.0);
        let secs = crate::comp::sections(clip);
        let swipe = match &self.drag {
            Some(Drag::Swipe {
                clip: id,
                take,
                x0,
                x1,
            }) if *id == clip.id => Some((*take, x0.min(*x1), x0.max(*x1))),
            _ => None,
        };
        let s0 = ctx.tm.beat_to_sample(clip.start);
        for k in 0..n {
            let lr = R::new(inner.x, inner.y + k as f32 * lh, inner.w, lh);
            c.rect(lr, Rgb::BLACK, if k % 2 == 0 { 0.18 } else { 0.26 });
            for &(a, b, tk) in secs.iter().filter(|s| s.2 == k) {
                let xa = self.comp_x(cr, clip, a, ctx).max(lr.x);
                let xb = self.comp_x(cr, clip, b, ctx).min(lr.right());
                if xb > xa {
                    let sr = R::new(xa, lr.y + 1.0, xb - xa, lr.h - 2.0);
                    c.rrect(sr, 2.0, col, 0.55);
                    c.rrect_stroke(sr.shrink(0.5), 2.0, col.mix(Rgb::WHITE, 0.4), 0.9, 1.0);
                    let _ = tk;
                }
            }
            // The take's sound, faint where it is not in the comp.
            let wr = lr.shrink(2.0);
            match &clip.data {
                ClipData::Audio { takes, frames, .. } => {
                    let Some(tk) = takes.get(k) else { continue };
                    if let Some(pk) = self.peaks.borrow_mut().get(ctx.dir, &tk.file) {
                        let mid = wr.cy();
                        let amp = wr.h * 0.5;
                        let mut cols = Vec::new();
                        let mut x = wr.x + 1.0;
                        while x < wr.right() - 1.0 {
                            let a = clip.start + ((x - cr.x) / self.ppb) as f64;
                            let b = a + (1.0 / self.ppb) as f64;
                            let fa = (ctx.tm.beat_to_sample(a) - s0).max(0.0) as u64;
                            let fb = ((ctx.tm.beat_to_sample(b) - s0).max(0.0) as u64).min(*frames);
                            if fa >= *frames {
                                break;
                            }
                            let (lo, hi) = peaks::span(&pk, tk.src + fa, tk.src + fb.max(fa + 1));
                            cols.push((x + 0.5, mid - hi.max(0.0) * amp, mid - lo.min(0.0) * amp));
                            x += 1.0;
                        }
                        w::envelope(c, &cols, fg, 0.55, 0.75);
                    }
                }
                ClipData::Midi { takes, .. } => {
                    let Some(tk) = takes.get(k) else { continue };
                    let lo = tk.notes.iter().map(|q| q.key()).min().unwrap_or(60) as f32;
                    let hi = tk.notes.iter().map(|q| q.key()).max().unwrap_or(60) as f32;
                    let range = (hi - lo).max(6.0);
                    for q in &tk.notes {
                        let x0 = (cr.x + (q.start() * self.ppb as f64) as f32).max(wr.x);
                        let x1 = (cr.x + (q.end() * self.ppb as f64) as f32).min(wr.right());
                        if x1 <= x0 {
                            continue;
                        }
                        let y = wr.bottom() - (q.key() as f32 - lo) / range * (wr.h - 2.0) - 2.0;
                        c.rect(R::new(x0, y, (x1 - x0).max(1.0), 2.0), fg, 0.85);
                    }
                }
            }
            super::taketools::draw_lane_label(c, lr, clip, k, pal.light);
            if let Some((st, xa, xb)) = swipe.filter(|s| s.0 == k) {
                let sr = R::new(
                    xa.max(lr.x),
                    lr.y,
                    (xb.min(lr.right()) - xa.max(lr.x)).max(1.0),
                    lr.h,
                );
                c.rrect(sr, 2.0, pal.accent, 0.35);
                c.rrect_stroke(sr.shrink(0.5), 2.0, pal.accent, 1.0, 1.2);
                let _ = st;
            }
        }
        // 1.5.2 lyrics: where the lyric lines start, numbered (right
        // click a lane there: that line from a take).
        if !clip.is_midi() {
            let spans = crate::lyricsync::line_spans(&ctx.project.lyrics, clip, ctx.tm);
            let mut last = f32::MIN;
            for l in &spans {
                let x = self.comp_x(cr, clip, l.a, ctx).round();
                if x < vr.x || x > vr.right() {
                    continue;
                }
                c.rect(R::new(x, inner.y, 1.0, inner.h), pal.text, 0.35);
                // 1.5.2 integ: on a dark plate (it read faintly over a
                // light take colour), clear of the first lane's T1 plate.
                let label = format!("L{}", l.number);
                let tw = c.text_width(Face::Mono, 7.5, &label, 0.0) + 4.0;
                let t1 = c.text_width(Face::Mono, 8.0, "T1", 0.0) + 8.0;
                let lx = line_label_x(x, inner.x, t1);
                if lx > last + 2.0 && lx + tw <= vr.right() {
                    c.rrect(R::new(lx, inner.y + 1.0, tw, 10.0), 2.0, Rgb::BLACK, 0.82);
                    c.text(
                        Face::Mono,
                        7.5,
                        lx + 2.0,
                        inner.y + 1.5,
                        Align::Left,
                        pal.text,
                        0.95,
                        &label,
                    );
                    last = lx + tw;
                }
            }
        }
        self.draw_xf(c, cr, inner, vr, clip, ctx, fg);
    }

    /// A recording on a TAKES track that put new takes on its clips opens
    /// that track's take lanes when it ends (REPLACE tracks keep them
    /// closed: the old takes stay hidden).
    fn watch_takes(&mut self, ctx: &Ctx) {
        let count = |t: &Track| t.clips.iter().map(|c| c.takes()).sum::<usize>();
        match (&self.rec_takes, ctx.status.recording) {
            (None, true) => {
                self.rec_takes = Some(
                    ctx.project
                        .tracks
                        .iter()
                        .filter(|t| t.arm && t.kind == TrackKind::Audio)
                        .map(|t| (t.id, count(t)))
                        .collect(),
                );
            }
            (Some(before), false) => {
                let mut open = Vec::new();
                for (id, n) in before {
                    if let Some(t) = ctx.project.track(*id) {
                        if t.x.rec_mode == 0 && count(t) > *n {
                            open.push(*id);
                        }
                    }
                }
                // The new takes come with the next project the engine
                // sends: wait for them a little.
                if !open.is_empty() || self.rec_wait > 40 {
                    self.comp_open.extend(open);
                    self.rec_takes = None;
                    self.rec_wait = 0;
                } else {
                    self.rec_wait += 1;
                }
            }
            _ => {}
        }
    }

    /// The crossfades of a clip's comp boundaries as drawn: (comp index,
    /// x, half width in px, ms, curve). The one dragged shows where it
    /// goes.
    fn xf_marks(&self, cr: R, clip: &Clip, ctx: &Ctx) -> Vec<(usize, f32, f32, f32, u8)> {
        if clip.is_midi() || clip.comp.len() < 2 {
            return Vec::new();
        }
        let spb = ctx.tm.samples_per_beat(clip.start) as f32;
        let mut v = Vec::with_capacity(clip.comp.len());
        for i in 1..clip.comp.len() {
            let mut at = clip.comp[i].0;
            let (mut ms, curve) = crate::comp::xf_of(clip, at);
            if let Some(Drag::Xf {
                clip: id,
                idx,
                at: a2,
                ms: m2,
                ..
            }) = &self.drag
            {
                if *id == clip.id && *idx == i {
                    at = *a2;
                    ms = *m2;
                }
            }
            let x = self.comp_x(cr, clip, at, ctx);
            let hw = (ms / 1000.0 * ctx.tm.rate as f32 / spb * self.ppb * 0.5).max(1.5);
            v.push((i, x, hw, ms, curve));
        }
        v
    }

    /// The comp boundary crossfade under (x, y): (comp index, mode 0 move
    /// or 1 length, the edge). On comp lanes anywhere in the lanes, else
    /// in the bottom strip of the clip.
    fn xf_hit(
        &self,
        t: &Track,
        cr: R,
        clip: &Clip,
        x: f32,
        y: f32,
        ctx: &Ctx,
    ) -> Option<(usize, u8, f32)> {
        if clip.is_midi() || clip.comp.len() < 2 {
            return None;
        }
        let ok = if self.comp_view(t, clip) {
            y > cr.y + 16.0
        } else {
            y > cr.bottom() - 12.0 && y <= cr.bottom()
        };
        if !ok {
            return None;
        }
        // The last drawn wins.
        super::xfbox::hit(&self.xf_marks(cr, clip, ctx), x)
    }

    /// The comp boundaries' crossfades over `area`: the two fades as
    /// curves in a box as long as the crossfade, the boundary line and a
    /// grab tab at the bottom (its length in ms once there is room).
    #[allow(clippy::too_many_arguments)]
    fn draw_xf(&self, c: &mut Canvas, cr: R, area: R, vr: R, clip: &Clip, ctx: &Ctx, ink: Rgb) {
        let pal = ctx.pal;
        for (i, x, hw, ms, curve) in self.xf_marks(cr, clip, ctx) {
            if x + hw < vr.x || x - hw > vr.right() {
                continue;
            }
            let hot = matches!(&self.drag, Some(Drag::Xf { clip: id, idx, .. }) if *id == clip.id && *idx == i);
            super::xfbox::draw(c, pal, x, hw, area, ms, curve, hot, ink);
        }
    }

    /// The x of comp offset `u` (frames or beats) of a clip at `cr`.
    fn comp_x(&self, cr: R, clip: &Clip, u: f64, ctx: &Ctx) -> f32 {
        let beats = match clip.data {
            ClipData::Midi { .. } => u,
            ClipData::Audio { .. } => {
                let s0 = ctx.tm.beat_to_sample(clip.start);
                ctx.tm.sample_to_beat(s0 + u) - clip.start
            }
        };
        cr.x + (beats * self.ppb as f64) as f32
    }

    /// The comp offset (frames or beats) at beat `b` of a clip.
    fn comp_units(clip: &Clip, b: f64, ctx: &Ctx) -> f64 {
        match clip.data {
            ClipData::Midi { .. } => b - clip.start,
            ClipData::Audio { .. } => {
                (ctx.tm.beat_to_sample(b) - ctx.tm.beat_to_sample(clip.start)).round()
            }
        }
    }

    /// The take badge (left of the loop corner).
    fn badge_rect(&self, cr: R) -> R {
        R::new(cr.right() - BADGE_RIGHT, cr.y + 1.0, 32.0, 11.0)
    }

    // 1.11.0 proj
    /// The comp chip on the comp lanes' header (left of the badge): a
    /// click lists the comps.
    fn comp_chip_rect(&self, cr: R) -> R {
        let b = self.badge_rect(cr);
        R::new(b.x - COMP_CHIP_W - 4.0, b.y, COMP_CHIP_W, b.h)
    }

    fn gain_y(&self, cr: R, db: f32) -> f32 {
        // 0 dB a quarter down the body, -24 at the bottom, +12 at the top.
        let inner_top = cr.y + 15.0;
        let h = cr.h - 17.0;
        let n = if db >= 0.0 {
            0.25 - db / 12.0 * 0.25
        } else {
            0.25 + (-db / 24.0) * 0.75
        };
        inner_top + n.clamp(0.0, 1.0) * h
    }

    fn gain_from_y(&self, cr: R, y: f32) -> f32 {
        let inner_top = cr.y + 15.0;
        let h = (cr.h - 17.0).max(1.0);
        let n = ((y - inner_top) / h).clamp(0.0, 1.0);
        if n <= 0.25 {
            (0.25 - n) / 0.25 * 12.0
        } else {
            -(n - 0.25) / 0.75 * 24.0
        }
    }

    fn draw_lane(&mut self, c: &mut Canvas, g: &Geo, row: &Row, t: &Track, li: usize, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(lane) = t.automation.get(li) else {
            return;
        };
        let hr = R::new(g.body.x, row.y, g.hw, row.h);
        c.rect(hr, pal.panel, 1.0);
        // 1.12.0 auto: the lane clicked last is lit.
        let selected = self
            .lane_sel
            .as_ref()
            .is_some_and(|(tr, tg)| *tr == t.id && *tg == lane.target);
        if selected {
            c.rect(hr, pal.accent, 0.12);
        }
        c.rect(R::new(hr.x, hr.bottom() - 1.0, hr.w, 1.0), Rgb::BLACK, 0.35);
        c.rect(R::new(hr.right() - 1.0, hr.y, 1.0, hr.h), Rgb::BLACK, 0.5);
        let col = w::track_color(t.color, pal);
        c.rect(R::new(hr.x, hr.y, 5.0, hr.h - 1.0), col, 0.5);
        let mut name = target_name(t, &lane.target, ctx.project);
        // 1.6.1 mod: a modulator moves it around the lane.
        if crate::modulate::moved(ctx.project, t.id, &lane.target) {
            name.push_str("  ~");
        }
        w::text_in(
            c,
            R::new(hr.x + 26.0, hr.y + 4.0, hr.w - 52.0, 14.0),
            Face::Sans,
            9.5,
            Align::Left,
            pal.text,
            1.0,
            &name,
        );
        w::lamp(c, hr.x + 16.0, hr.y + 11.0, 3.5, pal, lane.on);
        let (sr, pr) = Self::shape_chips(hr);
        // 1.12.0 auto: OFF in words (the lane keeps its points).
        if !lane.on {
            let or = R::new(sr.x - 34.0, sr.y, 28.0, 15.0);
            c.rrect(or, 3.0, pal.warn, 0.85);
            w::text_in(
                c,
                or,
                Face::Sans,
                8.0,
                Align::Center,
                Rgb(20, 18, 16),
                1.0,
                "OFF",
            );
        }
        w::button(
            c,
            sr,
            pal,
            self.shape.name(),
            self.shape != Shape::Point,
            false,
        );
        if self.shape.periodic() {
            let txt = format!(
                "{} BAR{}",
                self.period_bars,
                if self.period_bars == 1 { "" } else { "S" }
            );
            w::button(c, pr, pal, &txt, false, false);
        }
        let xr = R::new(hr.right() - 22.0, hr.y + 4.0, 14.0, 14.0);
        // 1.12.0 auto: a lane with points asks again: its X turns into
        // REMOVE? for a second click.
        if self.lane_armed(t.id, &lane.target) {
            let rr = R::new(hr.right() - 70.0, hr.y + 3.0, 64.0, 16.0);
            c.rrect(rr, 3.0, pal.warn, 0.95);
            w::text_in(
                c,
                rr,
                Face::Sans,
                8.5,
                Align::Center,
                Rgb(20, 18, 16),
                1.0,
                "REMOVE?",
            );
        } else {
            w::glyph(c, Glyph::Close, xr.cx(), xr.cy(), 10.0, pal.label);
        }
        let v = lane.value_at(ctx.status.beat).unwrap_or(0.0);
        c.text(
            Face::Mono,
            8.5,
            hr.x + 26.0,
            hr.y + 22.0,
            Align::Left,
            pal.label,
            1.0,
            &lane_text(&lane.target, v, ctx.project),
        );
        // The lane.
        let tl = g.tl();
        let lr = R::new(tl.x, row.y, tl.w, row.h);
        c.rect(lr, pal.inset, 0.85);
        c.rect(R::new(lr.x, lr.bottom() - 1.0, lr.w, 1.0), Rgb::BLACK, 0.35);
        let inner = lr.shrink(4.0);
        let pts: Vec<(f32, f32)> = lane
            .points
            .iter()
            .map(|(b, v)| {
                (
                    self.x_of(g, *b),
                    inner.bottom() - lane_norm(&lane.target, *v, ctx.project) * inner.h,
                )
            })
            .collect();
        if pts.is_empty() {
            c.text(
                Face::Sans,
                8.5,
                inner.x + 6.0,
                inner.y + 2.0,
                Align::Left,
                pal.label,
                0.8,
                "click to add a point",
            );
            return;
        }
        let mut line = Vec::with_capacity(pts.len() + 2);
        line.push((tl.x, pts[0].1));
        for p in &pts {
            line.push((p.0.clamp(tl.x - 2.0, tl.right() + 2.0), p.1));
        }
        line.push((tl.right(), pts[pts.len() - 1].1));
        // 1.12.0 auto: an OFF lane is still drawn (greyer, thinner) with
        // OFF in it: its points are kept and nothing plays them.
        let a = if lane.on { 1.0 } else { 0.55 };
        let lc = if lane.on {
            col
        } else {
            col.mix(pal.label, 0.6)
        };
        c.polyline(&line, lc, a, if lane.on { 1.6 } else { 1.2 });
        if !lane.on {
            c.text(
                Face::Sans,
                8.5,
                inner.x + 6.0,
                inner.y + 2.0,
                Align::Left,
                pal.warn,
                0.9,
                "OFF: the points are kept, the control sets the value (click the lamp to turn it on)",
            );
        }
        // Many points (a drawn shape): the dots only when they are apart.
        let dense = pts.len() > 2 && pts.windows(2).any(|w| (w[1].0 - w[0].0).abs() < 7.0);
        for p in &pts {
            if p.0 >= tl.x && p.0 <= tl.right() && !dense {
                c.circle(p.0, p.1, 3.2, lc.mix(Rgb::WHITE, 0.3), a);
            }
        }
        self.draw_shape_preview(c, g, t, li, ctx, inner);
    }

    // 1.12.0 auto
    /// The band along the bottom of a track row where its closed main
    /// lane is previewed (None: no automation, or the row is too low).
    fn auto_preview_band(row: &Row, tl: R) -> Option<R> {
        if row.h < 22.0 {
            return None;
        }
        let h = (row.h * 0.22).clamp(8.0, 16.0);
        Some(R::new(tl.x, row.y + row.h - h - 2.0, tl.w, h))
    }

    /// A closed track's main lane (VOLUME, else the first) as a thin
    /// line in the bottom band of its row, over the clips.
    fn draw_auto_preview(&self, c: &mut Canvas, g: &Geo, row: &Row, t: &Track, tl: R, ctx: &Ctx) {
        let Some(lane) = super::autolanes::main_lane(t) else {
            return;
        };
        let Some(band) = Self::auto_preview_band(row, tl) else {
            return;
        };
        let pal = ctx.pal;
        let y_of = |v: f32| band.bottom() - lane_norm(&lane.target, v, ctx.project) * band.h;
        let mut line = Vec::with_capacity(lane.points.len() + 2);
        line.push((tl.x, y_of(lane.points[0].1)));
        for (b, v) in &lane.points {
            line.push((
                self.x_of(g, *b).clamp(tl.x - 2.0, tl.right() + 2.0),
                y_of(*v),
            ));
        }
        line.push((tl.right(), y_of(lane.points[lane.points.len() - 1].1)));
        let col = if lane.on { pal.accent } else { pal.label };
        c.polyline(&line, Rgb::BLACK, 0.45, 2.6);
        c.polyline(&line, col, if lane.on { 0.95 } else { 0.6 }, 1.2);
    }

    /// The shape chip (POINTS, RAMP, SINE, DRIFT) and the period chip of
    /// a lane header.
    fn shape_chips(hr: R) -> (R, R) {
        let y = hr.y + hr.h - 19.0;
        (
            R::new(hr.right() - 112.0, y, 50.0, 15.0),
            R::new(hr.right() - 58.0, y, 50.0, 15.0),
        )
    }

    /// The shape being drawn in this lane, with its span.
    #[allow(clippy::too_many_arguments)]
    fn draw_shape_preview(
        &self,
        c: &mut Canvas,
        g: &Geo,
        t: &Track,
        li: usize,
        ctx: &Ctx,
        inner: R,
    ) {
        let Some(Drag::Shape {
            track,
            lane,
            b0,
            y0,
            b1,
            y1,
        }) = &self.drag
        else {
            return;
        };
        if *track != t.id || *lane != li {
            return;
        }
        let pal = ctx.pal;
        let Some((a, b, pts)) = self.shape_points(g, ctx, *track, *lane, (*b0, *y0), (*b1, *y1))
        else {
            return;
        };
        let (xa, xb) = (self.x_of(g, a), self.x_of(g, b));
        let span = R::new(xa, inner.y - 3.0, (xb - xa).max(1.0), inner.h + 6.0);
        c.rect(span, pal.accent, 0.12);
        let line: Vec<(f32, f32)> = pts
            .iter()
            .map(|(q, v)| (self.x_of(g, *q), inner.bottom() - v * inner.h))
            .collect();
        c.polyline(&line, pal.accent, 1.0, 2.0);
        let text = format!(
            "{} {}",
            span_label(a, b - a, ctx).to_uppercase(),
            self.shape.name()
        );
        let tw = c.text_width(Face::Sans, 10.0, &text, 0.0) + 12.0;
        let tr = R::new(xa + 4.0, inner.y, tw, 16.0);
        c.rrect(tr, 3.0, Rgb::BLACK, 0.6);
        c.text(
            Face::Sans,
            10.0,
            tr.x + 6.0,
            tr.y + 2.0,
            Align::Left,
            Rgb::WHITE,
            1.0,
            &text,
        );
    }

    // 1.6.2 folders
    /// A folder's lane: its colour, and with the folder closed a summary
    /// of its tracks' clips (a thin bar per track, in the track's colour).
    fn draw_folder_lane(&self, c: &mut Canvas, g: &Geo, row: &Row, t: &Track, tl: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let col = w::track_color(t.color, pal);
        let top = row.y.max(tl.y);
        let bottom = (row.y + row.h - 1.0).min(tl.bottom());
        if bottom <= top {
            return;
        }
        c.rect(R::new(tl.x, top, tl.w, bottom - top), col, 0.07);
        if !t.x.collapsed {
            return;
        }
        let p = ctx.project;
        let kids: Vec<&Arc<Track>> = p
            .descendants(t.id)
            .into_iter()
            .filter_map(|k| p.track(k))
            .filter(|k| !k.clips.is_empty())
            .collect();
        if kids.is_empty() {
            return;
        }
        let y0 = row.y + 6.0;
        let room = (row.h - 12.0).max(6.0);
        let bar = (room / kids.len() as f32).clamp(2.0, 7.0);
        for (k, kt) in kids.iter().enumerate() {
            let y = y0 + k as f32 * bar;
            if y + bar > row.y + row.h - 4.0 || y + bar > bottom || y < top {
                continue;
            }
            let kc = w::track_color(kt.color, pal);
            for clip in &kt.clips {
                let x0 = self.x_of(g, clip.start).max(tl.x);
                let x1 = self.x_of(g, clip_end(clip, ctx.tm)).min(tl.right());
                if x1 > x0 {
                    c.rect(R::new(x0, y, (x1 - x0).max(1.0), bar - 1.0), kc, 0.85);
                }
            }
        }
    }

    /// The thin row where hidden tracks are: "2 HIDDEN: CLICK, GUIDE VOX",
    /// a click shows them again.
    fn draw_hidden_row(&mut self, c: &mut Canvas, g: &Geo, row: &Row, first: usize, ctx: &Ctx) {
        let pal = ctx.pal;
        let p = ctx.project;
        let hid = |t: &Track| t.x.hide & HIDE_RECORD != 0;
        let label = crate::folders::hidden_runs(p, hid)
            .into_iter()
            .find(|(f, _)| *f == first)
            .map(|(_, run)| crate::folders::hidden_label(p, &run))
            .unwrap_or_default();
        let full = R::new(g.body.x, row.y, g.body.w, row.h);
        c.rect(full, pal.inset, 0.9);
        let dash = pal.label;
        let mut x = full.x;
        while x < full.right() {
            c.rect(R::new(x, row.y + row.h - 1.0, 4.0, 1.0), dash, 0.5);
            x += 8.0;
        }
        let tx = g.body.x + 8.0 + row.indent;
        w::glyph(
            c,
            Glyph::Play,
            tx + 3.0,
            row.y + row.h * 0.5,
            7.0,
            pal.accent,
        );
        let room = g.body.w - (tx - g.body.x) - 20.0;
        let shown = w::fit(
            c,
            Face::Sans,
            9.0,
            room,
            &format!("{label}   (click to show)"),
        );
        w::text_in(
            c,
            R::new(tx + 10.0, row.y, room, row.h),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            1.0,
            &shown,
        );
    }

    fn draw_add_lane(&mut self, c: &mut Canvas, g: &Geo, row: &Row, ctx: &Ctx) {
        let pal = ctx.pal;
        let hr = R::new(g.body.x, row.y, g.hw, row.h);
        c.rect(hr, pal.panel, 1.0);
        c.rect(R::new(hr.right() - 1.0, hr.y, 1.0, hr.h), Rgb::BLACK, 0.5);
        let br = R::new(hr.x + 24.0, hr.y + 3.0, 92.0, row.h - 6.0);
        w::button(c, br, pal, "+ LANE", false, false);
        let tl = g.tl();
        c.rect(R::new(tl.x, row.y, tl.w, row.h), pal.inset, 0.6);
        c.rect(
            R::new(g.body.x, row.y + row.h - 1.0, g.body.w, 1.0),
            Rgb::BLACK,
            0.4,
        );
    }

    fn draw_menu(&mut self, c: &mut Canvas, pal: &Palette) {
        let Some(m) = &self.menu else { return };
        let r = m.at;
        w::on_top(r.grow(3.0));
        c.rrect(r.grow(2.0), 5.0, Rgb::BLACK, 0.45);
        c.rrect(r, 4.0, pal.chassis_hi, 1.0);
        c.rrect_stroke(r, 4.0, pal.edge, 1.0, 1.0);
        let rows = ((r.h - 8.0) / 20.0).floor() as usize;
        for (k, (name, _)) in m.items.iter().skip(m.scroll).take(rows).enumerate() {
            let ir = R::new(r.x + 4.0, r.y + 4.0 + k as f32 * 20.0, r.w - 8.0, 20.0);
            if m.hover == Some(k + m.scroll) {
                c.rrect(ir, 3.0, pal.accent, 0.25);
            }
            // A colour row: its swatch, then the name beside it.
            let mut tx = 6.0;
            if let Some((_, MenuAct::Color(_, ci))) = m
                .items
                .get(k + m.scroll)
                .filter(|i| !matches!(i.1, MenuAct::Color(_, NO_COLOR)))
            {
                c.rrect(
                    R::new(ir.x + 6.0, ir.cy() - 5.0, 10.0, 10.0),
                    2.0,
                    w::track_color(*ci, pal),
                    1.0,
                );
                tx = 22.0;
            }
            // A key after a tab: at the right, in the label colour.
            let (name, hint) = stack::split_hint(name.trim_start());
            let hw = if hint.is_empty() {
                0.0
            } else {
                let hw = c.text_width(Face::Sans, 9.0, hint, 0.0) + 10.0;
                w::text_in(
                    c,
                    R::new(ir.right() - hw - 6.0, ir.y, hw, ir.h),
                    Face::Sans,
                    9.0,
                    Align::Right,
                    pal.label,
                    1.0,
                    hint,
                );
                hw
            };
            w::text_in(
                c,
                R::new(ir.x + tx, ir.y, ir.w - tx - 6.0 - hw, ir.h),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                name,
            );
        }
    }

    /// The targets a track's lane can take (not yet used).
    fn lane_targets(t: &Track, p: &Project) -> Vec<(String, MenuAct)> {
        let mut v = vec![Target::Volume, Target::Pan];
        for i in 0..t.sends.len() {
            v.push(Target::Send(i));
        }
        for s in t.slots() {
            if let Some(e) = crate::plugins::find(&s.plugin) {
                for q in e.params.iter().filter(|q| q.automatable) {
                    v.push(Target::Param(s.id, q.key.to_string()));
                }
            }
        }
        v.into_iter()
            .filter(|tg| t.lane(tg).is_none())
            .map(|tg| (target_name(t, &tg, p), MenuAct::Lane(tg)))
            .collect()
    }

    // 1.12.0 auto
    /// Whether the X of track `track`'s lane `target` waits for its
    /// second click (REMOVE?): for a few seconds.
    fn lane_armed(&self, track: u32, target: &Target) -> bool {
        self.lane_arm.as_ref().is_some_and(|(tr, tg, at)| {
            *tr == track && tg == target && at.elapsed() < std::time::Duration::from_secs(6)
        })
    }

    /// The lane goes (one undo step) and the status line says how to get
    /// it back.
    fn remove_lane(&mut self, t: &Track, target: &Target, ctx: &Ctx, out: &mut Vec<Action>) {
        self.lane_arm = None;
        if self
            .lane_sel
            .as_ref()
            .is_some_and(|(tr, tg)| *tr == t.id && tg == target)
        {
            self.lane_sel = None;
        }
        out.push(Action::Op(Op::RemoveLane {
            track: t.id,
            target: target.clone(),
        }));
        out.push(Action::Say(format!(
            "{} lane removed (Ctrl+Z brings it back)",
            target_name(t, target, ctx.project)
        )));
    }

    /// A lane's menu (a right click on its header or in it): CLEAR
    /// SELECTION RANGE, CLEAR LANE..., COPY and PASTE POINTS, ON or OFF,
    /// LANE HEIGHT, HIDE LANES and REMOVE LANE....
    fn open_lane_menu(
        &mut self,
        t: &Track,
        li: usize,
        x: f32,
        y: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let Some(lane) = t.automation.get(li) else {
            return;
        };
        let tg = lane.target.clone();
        let range = self
            .trange
            .as_ref()
            .filter(|(_, _, tracks)| tracks.contains(&t.id))
            .map(|(a, b, _)| (*a, *b))
            .or_else(|| {
                let l = ctx.project.looping;
                (l.on && l.end > l.start).then_some((l.start, l.end))
            });
        let at = snap(ctx.status.beat.max(0.0), ctx, ctx.project.free_time());
        let mut items: Vec<(String, MenuAct)> = Vec::new();
        let row = |s: &str, a: LaneAct| (s.to_string(), MenuAct::LaneDo(tg.clone(), a));
        if let Some((a, b)) = range {
            items.push(row(
                &format!("CLEAR SELECTION RANGE\t{}", span_label(a, b - a, ctx)),
                LaneAct::ClearRange(a, b),
            ));
        }
        if !lane.points.is_empty() {
            items.push(row(
                &format!("CLEAR LANE ({} POINTS)...", lane.points.len()),
                LaneAct::Clear,
            ));
            items.push(row(
                if range.is_some() {
                    "COPY POINTS IN THE RANGE"
                } else {
                    "COPY POINTS"
                },
                LaneAct::Copy(range),
            ));
        }
        if self.lane_copy.is_some() {
            items.push(row("PASTE POINTS AT THE PLAY POSITION", LaneAct::Paste(at)));
        }
        items.push(row(
            if lane.on {
                "TURN LANE OFF (KEEP THE POINTS)"
            } else {
                "TURN LANE ON"
            },
            LaneAct::On(!lane.on),
        ));
        let now = t.x.auto_h;
        for (name, h) in super::autolanes::HEIGHTS {
            let on = (now == 0 && h == 46) || now == h;
            items.push(row(
                &format!("LANE HEIGHT: {name}{}", if on { "\t*" } else { "" }),
                LaneAct::Height(if h == 46 { 0 } else { h }),
            ));
        }
        items.push(row(
            &format!("HIDE LANES\t{}", super::autolanes::KEY_TOGGLE),
            LaneAct::Hide,
        ));
        items.push(row("REMOVE LANE...", LaneAct::Remove));
        self.open_menu(items, (x, y, 270.0), out);
        if let Some(m) = &mut self.menu {
            m.track = t.id;
        }
    }

    /// Do a row of a lane's menu.
    fn lane_act(
        &mut self,
        track: u32,
        tg: &Target,
        act: LaneAct,
        xy: (f32, f32),
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let Some(t) = ctx.project.track(track) else {
            return;
        };
        let Some(lane) = t.lane(tg) else {
            return;
        };
        let name = target_name(t, tg, ctx.project);
        let set = |points: Vec<(f64, f32)>, on: bool| {
            Action::Op(Op::SetLane {
                track,
                lane: Lane {
                    target: tg.clone(),
                    points,
                    on,
                },
            })
        };
        let confirm = |this: &mut Self, what: &str, sure: LaneAct, out: &mut Vec<Action>| {
            let (x, y) = xy;
            this.open_menu(
                vec![
                    (what.to_string(), MenuAct::LaneDo(tg.clone(), sure)),
                    (
                        "CANCEL".to_string(),
                        MenuAct::LaneDo(tg.clone(), LaneAct::Cancel),
                    ),
                ],
                (x, y, 270.0),
                out,
            );
            if let Some(m) = &mut this.menu {
                m.track = track;
            }
        };
        match act {
            LaneAct::ClearRange(a, b) => {
                out.push(set(
                    super::autolanes::clear_range(&lane.points, a, b),
                    lane.on,
                ));
                out.push(Action::Say(format!(
                    "{name}: the range cleared (Ctrl+Z undoes it)"
                )));
            }
            LaneAct::Clear => confirm(
                self,
                &format!("CLEAR ALL {} POINTS OF {name}", lane.points.len()),
                LaneAct::ClearSure,
                out,
            ),
            LaneAct::ClearSure => {
                // The value at the play position stays as one point, so
                // the sound does not jump.
                let v = lane
                    .value_at(ctx.status.beat)
                    .unwrap_or_else(|| super::autolanes::value_now(t, tg, ctx.project));
                out.push(set(vec![(0.0, v)], lane.on));
                out.push(Action::Say(format!(
                    "{name} lane cleared (Ctrl+Z brings the points back)"
                )));
            }
            LaneAct::Copy(span) => {
                self.lane_copy = super::autolanes::copy_span(lane, span, ctx.project);
                let n = self.lane_copy.as_ref().map(|c| c.points.len()).unwrap_or(0);
                out.push(Action::Say(format!(
                    "{name}: {n} points copied (PASTE POINTS in a lane's menu puts them at the play position)"
                )));
            }
            LaneAct::Paste(at) => {
                if let Some(c) = &self.lane_copy {
                    out.push(set(
                        super::autolanes::paste_span(lane, c, at, ctx.project),
                        lane.on,
                    ));
                    out.push(Action::Say(format!(
                        "{name}: points pasted (Ctrl+Z undoes it)"
                    )));
                }
            }
            LaneAct::On(on) => {
                out.push(set(lane.points.clone(), on));
                out.push(Action::Say(format!(
                    "{name} lane {}",
                    if on {
                        "on: it plays again"
                    } else {
                        "OFF: its points are kept, the control sets the value"
                    }
                )));
            }
            LaneAct::Height(h) => out.push(Action::Op(Op::SetTrack {
                id: track,
                field: crate::ops::TrackField::AutoH(h),
            })),
            LaneAct::Hide => super::autolanes::toggle(t, ctx.project, out),
            LaneAct::Remove => {
                if lane.points.len() > 1 {
                    confirm(
                        self,
                        &format!("REMOVE THE {name} LANE ({} POINTS)", lane.points.len()),
                        LaneAct::RemoveSure,
                        out,
                    )
                } else {
                    let t = t.clone();
                    self.remove_lane(&t, tg, ctx, out);
                }
            }
            LaneAct::RemoveSure => {
                let t = t.clone();
                self.remove_lane(&t, tg, ctx, out);
            }
            LaneAct::Cancel => {}
        }
        out.push(Action::Redraw);
    }
}

impl RecordView {
    fn body_draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        self.last_r.set(r);
        self.ex_marks.clear();
        // 1.6.2 snap: the zoom the ADAPTIVE grid follows.
        super::snap::set_view(self.ppb, false);
        let pal = ctx.pal;
        self.vglide_step(ctx);
        let mut g = self.geo(r, ctx);
        self.glide_step(g.ruler.w);
        // Follow the playhead by pages while playing (unless switched
        // off: 1.5.1 clock).
        self.note_play_start(ctx);
        let following = ctx.ui.follow && !self.follow_paused.get();
        if (self.follow.replace(false) && following)
            || (ctx.status.playing && following && {
                let x = self.x_of(&g, ctx.status.beat);
                x < g.ruler.x || x > g.ruler.right()
            })
        {
            self.ensure_visible(&g, ctx.status.beat);
        }
        // 1.5.1 clock: GO TO shows where it went.
        if ctx.ui.goto.0 != self.goto_seen {
            self.goto_seen = ctx.ui.goto.0;
            self.ensure_visible(&g, ctx.ui.goto.1);
        }
        // Keep the vertical scroll in range.
        let max_y = (g.total - g.body.h + 40.0).max(0.0);
        if self.scroll_y > max_y {
            self.scroll_y = max_y;
            g = self.geo(r, ctx);
        }
        c.rect(r, pal.chassis_lo, 1.0);
        let tl = g.tl();
        // Lanes and their grid.
        c.rect(tl, pal.inset.mix(pal.chassis_lo, 0.5), 1.0);
        let free = ctx.project.free_time();
        if !free {
            // 1.6.2 snap: bars, beats and the active grid from each bar
            // line (bars strongest; lines closer than 6 px left out).
            let b0 = self.scroll_x.max(0.0);
            let b1 = self.beat_of(&g, tl.right());
            let beat_px = self.ppb;
            let step = if ctx.ui.snap {
                super::snap::active(ctx.ui.grid, ctx.ui.adaptive, beat_px)
            } else {
                1.0
            };
            let (mut bar, _, _) = ctx.tm.bar_of(b0);
            // 1.11.0 merge: far out, the bar lines no closer than 4 px
            // (as the ruler's ticks): a line for every bar of an album
            // was a grey wash and most of the frame's time.
            let bar_px = (ctx.tm.bar_len(b0) * beat_px as f64) as f32;
            let every = [1i64, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024]
                .into_iter()
                .find(|n| *n as f32 * bar_px >= 4.0)
                .unwrap_or(1024);
            bar -= bar.rem_euclid(every);
            let mut guard = 0;
            loop {
                let bs = ctx.tm.bar_start(bar);
                if bs > b1 || guard > 20_000 {
                    break;
                }
                guard += 1;
                let len = ctx.tm.bar_len(bs).max(1e-3);
                let bx = self.x_of(&g, bs).floor();
                if bx >= tl.x && bar % every == 0 {
                    c.rect(R::new(bx, tl.y, 1.0, tl.h), Rgb::BLACK, 0.38);
                }
                let fine = step < len - 1e-9 && step * beat_px as f64 >= 6.0;
                let beats = beat_px >= 10.0;
                if fine || beats {
                    let d = if fine { step } else { 1.0 };
                    let mut k = 1u32;
                    loop {
                        let b = bs + d * k as f64;
                        if b >= bs + len - 1e-6 || b > b1 {
                            break;
                        }
                        k += 1;
                        if b < b0 {
                            continue;
                        }
                        let on_beat = ((b - bs) - (b - bs).round()).abs() < 1e-6;
                        if !on_beat && !fine || on_beat && !beats && !fine {
                            continue;
                        }
                        let x = self.x_of(&g, b).floor();
                        if x >= tl.x {
                            c.rect(
                                R::new(x, tl.y, 1.0, tl.h),
                                Rgb::BLACK,
                                if on_beat { 0.16 } else { 0.08 },
                            );
                        }
                    }
                }
                bar += 1;
            }
        }
        // Loop range shading.
        let lp = ctx.project.looping;
        if lp.on && lp.end > lp.start {
            let (x0, x1) = (
                self.x_of(&g, lp.start).max(tl.x),
                self.x_of(&g, lp.end).min(tl.right()),
            );
            if x1 > x0 {
                c.rect(R::new(x0, tl.y, x1 - x0, tl.h), pal.accent, 0.05);
            }
        }
        let rows = g.rows.clone();
        for row in &rows {
            if row.y + row.h < g.body.y || row.y > g.body.bottom() {
                continue;
            }
            match row.kind {
                RowKind::Track(ti) => {
                    let t = ctx.project.tracks[ti].clone();
                    c.rect(
                        R::new(tl.x, row.y + row.h - 1.0, tl.w, 1.0),
                        Rgb::BLACK,
                        0.3,
                    );
                    // 1.6.2 folders: a folder's lane is tinted in its
                    // colour; closed, it shows where its tracks play.
                    if t.x.folder {
                        self.draw_folder_lane(c, &g, row, &t, tl, ctx);
                    }
                    // 1.11.0 merge: clips too narrow to show more draw as
                    // blocks per pixel column (record_lod.rs).
                    let mut blocks = lod::Lod::new(tl);
                    for clip in &t.clips {
                        let cr = self.clip_rect(&g, row, clip, ctx.tm);
                        if cr.right() < tl.x || cr.x > tl.right() {
                            continue;
                        }
                        if self.lod_narrow(cr, &t, clip) {
                            self.lod_add(&mut blocks, cr, clip, &t, ctx);
                            continue;
                        }
                        // A slip in progress: the contents where they go.
                        if let Some(Drag::Slip { clip: id, d, .. }) = self.drag {
                            if id == clip.id {
                                let n = crate::audioedit::slip(clip, d, self.file_len(clip, ctx));
                                self.draw_clip(c, cr, &n, &t, tl, ctx, false);
                                continue;
                            }
                        }
                        self.draw_clip(c, cr, clip, &t, tl, ctx, false);
                        // An envelope point being dragged: its line as it goes.
                        let env_clip = match &self.drag {
                            Some(Drag::Env { cur, .. }) if cur.id == clip.id => &**cur,
                            _ => &**clip,
                        };
                        super::cliptools::draw_env_on_clip(c, cr, env_clip, tl, ctx);
                    }
                    self.lod_draw(c, &blocks, row, ctx);
                    // 1.12.0 auto: closed lanes show their main lane as a
                    // thin line along the bottom of the row.
                    if !t.x.auto_open {
                        self.draw_auto_preview(c, &g, row, &t, tl, ctx);
                    }
                    self.draw_range(c, &g, row, &t, tl, ctx);
                    super::cliptools::draw_xfades(
                        c,
                        &t,
                        |clip| self.clip_rect(&g, row, clip, ctx.tm),
                        tl,
                        ctx,
                        match &self.drag {
                            Some(Drag::XFade { clip, len, .. }) => Some((*clip, *len)),
                            _ => None,
                        },
                    );
                    self.draw_header(c, &g, row, &t, ctx);
                }
                RowKind::Lane(ti, li) => {
                    let t = ctx.project.tracks[ti].clone();
                    self.draw_lane(c, &g, row, &t, li, ctx);
                }
                RowKind::AddLane(_) => self.draw_add_lane(c, &g, row, ctx),
                RowKind::Hidden(i) => self.draw_hidden_row(c, &g, row, i, ctx),
            }
        }
        // A move in progress: the clips where they would land.
        if let Some(Drag::Move {
            beats,
            tracks,
            moved: true,
            ..
        }) = &self.drag
        {
            let (beats, tracks) = (*beats, *tracks);
            for (ti, t) in ctx.project.tracks.iter().enumerate() {
                let to = ti as i32 + tracks;
                let Some(row) = (to >= 0)
                    .then(|| self.track_row(&g, to as usize))
                    .flatten()
                    .copied()
                else {
                    continue;
                };
                for clip in t.clips.iter().filter(|c| ctx.ui.clips.contains(&c.id)) {
                    let mut moved = (**clip).clone();
                    moved.start += beats;
                    let cr = self.clip_rect(&g, &row, &moved, ctx.tm);
                    self.draw_clip(c, cr, &moved, t, tl, ctx, true);
                }
            }
        }
        // A new clip being drawn: its span and length.
        if let Some(Drag::NewClip {
            row_y,
            row_h,
            x0,
            x1,
            fine,
            ..
        }) = &self.drag
        {
            if (x1 - x0).abs() >= NEW_CLIP_PX {
                let a = self.beat_of(&g, x0.min(*x1)).max(0.0);
                let b = self.beat_of(&g, x0.max(*x1)).max(0.0);
                let (start, len) = clip_span(a, b, ctx, *fine);
                let xa = self.x_of(&g, start).round();
                let xb = self.x_of(&g, start + len).round();
                let cr = R::new(xa, (row_y + 1.0).round(), xb - xa, (row_h - 2.0).round());
                c.rrect(cr, 4.0, pal.accent, 0.18);
                c.rrect_stroke(cr.shrink(0.5), 4.0, pal.accent, 0.9, 1.0);
                let text = span_label(start, len, ctx);
                let tw = c.text_width(Face::Sans, 11.0, &text, 0.0) + 14.0;
                let tr = R::new(cr.x + 4.0, cr.y + 4.0, tw, 18.0);
                c.rrect(tr, 3.0, Rgb::BLACK, 0.55);
                c.text(
                    Face::Sans,
                    11.0,
                    tr.x + 7.0,
                    tr.y + 2.5,
                    Align::Left,
                    Rgb::WHITE,
                    1.0,
                    &text,
                );
            }
        }
        // 1.6.2 snap: the time range (and the one being drawn), and the
        // guide line where a drag caught a magnetic point.
        self.draw_trange(c, &g, ctx);
        if let Some(b) = super::snap::guide().filter(|_| self.drag.is_some()) {
            let x = self.x_of(&g, b).round();
            let tl = g.tl();
            if x >= tl.x && x <= tl.right() {
                c.rect(R::new(x, tl.y, 1.0, tl.h), pal.accent, 0.7);
            }
        }
        // A trim or fade in progress.
        if let Some(Drag::Band { x0, y0, x1, y1 }) = &self.drag {
            let br = R::new(x0.min(*x1), y0.min(*y1), (x1 - x0).abs(), (y1 - y0).abs());
            c.rect(br, pal.accent, 0.12);
            c.rrect_stroke(br, 1.0, pal.accent, 0.8, 1.0);
        }
        if let Some(Drag::TrackMove { to, copy, into, .. }) = self
            .drag
            .as_ref()
            .filter(|d| !matches!(d, Drag::TrackMove { to: NOWHERE, .. }))
        {
            let hit = rows
                .iter()
                .find(|r| matches!(r.kind, RowKind::Track(i) | RowKind::Hidden(i) if i == *to))
                .copied();
            let y = hit
                .map(|r| r.y)
                .unwrap_or(g.body.y + g.total - self.scroll_y);
            // 1.6.2 folders: into a folder, its header lights up; between
            // tracks, the line starts at the depth it lands on.
            if let (Some(f), Some(r)) = (into, hit) {
                let fr = R::new(g.body.x + 1.0, r.y + 1.0, g.body.w - 2.0, r.h - 2.0);
                c.rrect_stroke(fr, 3.0, pal.accent, 1.0, 2.0);
                let name = ctx
                    .project
                    .track(*f)
                    .map(|t| w::track_name(t))
                    .unwrap_or_default();
                let label = format!("INTO {name}");
                let tw = c.text_width(Face::Sans, 10.0, &label, 0.0) + 14.0;
                let tr = R::new(g.body.x + g.hw + 8.0, r.y + r.h * 0.5 - 9.0, tw, 18.0);
                c.rrect(tr, 3.0, pal.accent, 1.0);
                c.text(
                    Face::Sans,
                    10.0,
                    tr.cx(),
                    tr.y + 3.0,
                    Align::Center,
                    Rgb::BLACK,
                    1.0,
                    &label,
                );
            } else {
                let depth = ctx
                    .project
                    .tracks
                    .get(*to)
                    .map(|n| ctx.project.depth(n.id).min(MAX_INDENT))
                    .unwrap_or(0);
                let x = g.body.x + depth as f32 * INDENT;
                c.rect(
                    R::new(x, y - 1.0, g.body.w - (x - g.body.x), 2.0),
                    pal.accent,
                    1.0,
                );
            }
            if *copy {
                // Alt: a copy goes there.
                let tr = R::new(g.body.x + 10.0, y - 9.0, 52.0, 18.0);
                c.rrect(tr, 3.0, pal.accent, 1.0);
                c.text(
                    Face::Sans,
                    10.0,
                    tr.cx(),
                    tr.y + 3.0,
                    Align::Center,
                    Rgb::BLACK,
                    1.0,
                    "+ COPY",
                );
            }
        }
        // An empty project says what to do.
        if ctx.project.tracks.is_empty() {
            c.text(
                Face::Sans,
                13.0,
                tl.cx(),
                tl.y + 40.0,
                Align::Center,
                pal.label,
                1.0,
                "No tracks yet. Press N for a new track, Ctrl+B for a bus,",
            );
            c.text(
                Face::Sans,
                13.0,
                tl.cx(),
                tl.y + 60.0,
                Align::Center,
                pal.label,
                1.0,
                "or drop audio files here.",
            );
        }
        // Header column below the last track.
        let below = g.body.y + g.total - self.scroll_y;
        if below < g.body.bottom() {
            let hr = R::new(
                g.body.x,
                below.max(g.body.y),
                g.hw,
                g.body.bottom() - below.max(g.body.y),
            );
            c.rect(hr, pal.chassis_lo, 1.0);
            c.rect(R::new(hr.right() - 1.0, hr.y, 1.0, hr.h), Rgb::BLACK, 0.5);
        }
        // 1.11.0 nav: the tracks' scroll bar.
        let hot = self.vbar_hot || matches!(self.drag, Some(Drag::VBar { .. }));
        self.vbar(&g).draw(c, pal, hot);
        // The rows above (ui/lanes.rs).
        self.draw_stack(c, &g, ctx);
        self.draw_tool(c, &g, ctx);
        self.draw_zoom_group(c, &g, ctx);
        self.draw_lyrics(c, &g, ctx);
        // Part, marker or track rename field on top.
        let clip_field = match &self.rename {
            Some((Rename::Clip(id) | Rename::Comp(id, _), _, _)) => g.rows.iter().find_map(|row| {
                let RowKind::Track(ti) = row.kind else {
                    return None;
                };
                let cl = ctx.project.tracks[ti].clips.iter().find(|c| c.id == *id)?;
                let cr = self.clip_rect(&g, row, cl, ctx.tm);
                Some(R::new(
                    cr.x.max(g.tl().x),
                    cr.y,
                    cr.w.clamp(120.0, 220.0),
                    18.0,
                ))
            }),
            _ => None,
        };
        let size_chip = self.size_chips(&g).map(|c| c.0);
        if let Some((what, ed, rr)) = &mut self.rename {
            match what {
                Rename::Part(id) => {
                    if let Some(p) = ctx.project.parts.iter().find(|p| p.id == *id) {
                        let x0 = (g.ruler.x + ((p.start - self.scroll_x) * self.ppb as f64) as f32)
                            .max(g.parts.x);
                        *rr = R::new(x0, g.parts.y + 1.0, 140.0, g.parts.h - 2.0);
                    }
                }
                Rename::Marker(id) => {
                    if let Some(m) = ctx.project.markers.iter().find(|m| m.id == *id) {
                        let x0 = (g.ruler.x + ((m.beat - self.scroll_x) * self.ppb as f64) as f32)
                            .max(g.ruler.x);
                        *rr = R::new(x0, g.ruler.y + 6.0, 140.0, g.ruler.h - 7.0);
                    }
                }
                Rename::Clip(_) | Rename::Comp(..) => {
                    if let Some(r) = clip_field {
                        *rr = r;
                    }
                }
                Rename::Tempo(_)
                | Rename::Meter(_)
                | Rename::NewTempo(..)
                | Rename::NewMeter(_) => {
                    let t = &ctx.project.time;
                    let beat = match *what {
                        Rename::NewTempo(b, _) | Rename::NewMeter(b) => Some(b),
                        Rename::Tempo(i) => t.tempo.get(i).map(|p| p.beat),
                        Rename::Meter(i) => t
                            .meter
                            .get(i)
                            .map(|m| ctx.tm.next_bar_line(m.beat.max(0.0))),
                        _ => None,
                    };
                    if let Some(b) = beat {
                        let x0 = (g.ruler.x + ((b - self.scroll_x) * self.ppb as f64) as f32)
                            .clamp(g.tempo.x, (g.tempo.right() - 70.0).max(g.tempo.x));
                        *rr = R::new(x0, g.tempo.y + 1.0, 70.0, g.tempo.h - 2.0);
                    }
                }
                Rename::Song(id, f) => {
                    if let Some(s) = ctx.project.songs.iter().find(|s| s.id == *id) {
                        let x0 = (g.ruler.x + ((s.start - self.scroll_x) * self.ppb as f64) as f32)
                            .max(g.songs.x);
                        let wd = if *f == SongField::Bpm { 70.0 } else { 160.0 };
                        *rr = R::new(x0, g.songs.y, wd, g.songs.h);
                    }
                }
                Rename::Lyric(id) => {
                    if let Some(l) = ctx.project.lyrics.iter().find(|l| l.id == *id) {
                        let x = (g.ruler.x + ((l.beat - self.scroll_x) * self.ppb as f64) as f32)
                            .max(g.lyrics.x);
                        *rr = LyricsLane::field_rect(g.lyrics, ctx.project, l.kind, x);
                        rr.x = rr.x.min(g.lyrics.right() - rr.w - 2.0);
                    }
                }
                Rename::NewLyric(beat, kind) => {
                    let x = (g.ruler.x + ((*beat - self.scroll_x) * self.ppb as f64) as f32)
                        .max(g.lyrics.x);
                    *rr = LyricsLane::field_rect(g.lyrics, ctx.project, *kind, x);
                    rr.w = rr.w.max(320.0);
                    rr.x = rr.x.min(g.lyrics.right() - rr.w - 2.0);
                }
                Rename::View(_) => {
                    // Under the SIZE chip, the tool column wide.
                    if let Some(sr) = size_chip {
                        *rr = R::new(g.tool.x + 6.0, sr.bottom() + 3.0, g.tool.w - 12.0, 18.0);
                    }
                }
                Rename::Track(_) => {}
            }
            if !matches!(what, Rename::Track(_)) {
                w::on_top(rr.grow(2.0));
                niruaudio::gui::textfield::draw_text_field(
                    c,
                    *rr,
                    Some(ed),
                    "",
                    true,
                    true,
                    Default::default(),
                    pal,
                );
            }
        }
        self.draw_menu(c, pal);
        if let Some(tm) = &self.track_menu {
            tm.draw(c, pal);
        }
        if let Some((_, cm)) = &self.clip_menu {
            cm.draw(c, pal);
        }
        if self.menu.is_none()
            && self.track_menu.is_none()
            && self.clip_menu.is_none()
            && self.drag.is_none()
        {
            if let Some((text, at)) = &self.tip {
                w::tooltip(c, *at, r, pal, text);
            }
        }
    }

    fn body_overlay(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) -> Vec<R> {
        let g = self.geo(r, ctx);
        let pal = ctx.pal;
        let mut out = Vec::new();
        let x = self.x_of(&g, ctx.status.beat);
        let tl = g.tl();
        if x >= tl.x && x <= tl.right() {
            let pr = R::new(x - 1.0, g.ruler.y, 3.0, r.bottom() - g.ruler.y);
            let col = if ctx.status.recording {
                pal.warn
            } else {
                pal.text
            };
            // On whole pixels: a crisp line, the marker centred on it.
            let x = x.floor();
            c.rect(R::new(x, g.ruler.y, 1.0, r.bottom() - g.ruler.y), col, 0.9);
            c.polygon(
                &[
                    (x - 5.0, g.ruler.y),
                    (x + 6.0, g.ruler.y),
                    (x + 0.5, g.ruler.y + 7.0),
                ],
                col,
                1.0,
            );
            out.push(R::new(pr.x - 5.0, pr.y, pr.w + 10.0, pr.h));
        }
        let col = if ctx.status.recording {
            pal.warn
        } else {
            pal.text
        };
        out.extend(self.mini_playhead(c, &g, ctx, col));
        out.extend(self.draw_growing(c, &g, ctx));
        // Meters in the headers.
        let mut meters = self.meters.borrow_mut();
        for row in &g.rows {
            let RowKind::Track(ti) = row.kind else {
                continue;
            };
            if row.y + row.h < g.body.y || row.y > g.body.bottom() {
                continue;
            }
            let t = &ctx.project.tracks[ti];
            let m = ctx.status.meters.iter().find(|m| m.id == t.id);
            let (l, rr, input) = w::track_level(t, m);
            let v = l.max(rr);
            let e = meters.entry(t.id).or_default();
            let (dt, now) = super::glide::since(e.seen);
            e.seen = Some(now);
            e.level = super::glide::fall(e.level, v, dt);
            if v >= e.hold {
                e.hold = v;
                e.at = Some(now);
            } else if e
                .at
                .is_none_or(|t| now.duration_since(t).as_millis() > 1500)
            {
                e.hold = super::glide::hold_fall(e.hold, dt);
            }
            if e.level > 0.0 || e.hold > 0.0 {
                // Only the part inside the track list (a half-hidden last
                // row's meter never reaches the Edit panel below).
                let mr = self.meter_rect(&g, row, t);
                let led = if input { w::INPUT_LED } else { pal.led };
                if let Some(vis) = meter_clip(mr, g.body) {
                    w::meter_in(c, mr, Some(g.body), &[e.level], &[e.hold], pal, led);
                    out.push(vis);
                }
            }
            // The tuner (1.4.1): an armed audio track, standing still.
            if let Some(tr) = ctx.status.tuner.iter().find(|r| r.track == t.id) {
                if !ctx.status.playing {
                    let r = self.tuner_rect(&g, row, t);
                    if r.y >= g.body.y && r.bottom() <= g.body.bottom() {
                        draw_tuner(c, r, tr, pal);
                        out.push(r);
                    }
                }
            }
        }
        out
    }

    /// Where an armed audio track's tuner shows: the empty left of its
    /// plugin line, or the right of the name line in a low row.
    fn tuner_rect(&self, g: &Geo, row: &Row, t: &Track) -> R {
        match self.chip_rects(g, row, t) {
            Some(ch) => {
                let x0 = g.body.x + 10.0;
                R::new(
                    x0,
                    ch.fx.y,
                    (ch.fx.x - 6.0 - x0).clamp(60.0, 150.0),
                    ch.fx.h,
                )
            }
            None => R::new(g.body.x + g.hw - 18.0 - 96.0, row.y + 4.0, 92.0, 16.0),
        }
    }

    fn body_overlay_look(&self, r: R, ctx: &Ctx) -> u64 {
        let g = self.geo(r, ctx);
        let x = self.x_of(&g, ctx.status.beat);
        self.note_play_start(ctx);
        if ctx.status.playing
            && ctx.ui.follow
            && !self.follow_paused.get()
            && (x > g.ruler.right() || x < g.ruler.x)
        {
            self.follow.set(true);
        }
        let mut h = x.round() as i64 as u64;
        let meters = self.meters.borrow();
        for t in &ctx.project.tracks {
            let m = ctx.status.meters.iter().find(|m| m.id == t.id);
            let (l, rr, input) = w::track_level(t, m);
            let held = meters
                .get(&t.id)
                .map(|e| (e.level * 200.0) as u64 ^ ((e.hold * 200.0) as u64) << 9)
                .unwrap_or(0);
            h = h
                .wrapping_mul(31)
                .wrapping_add((l.max(rr) * 200.0) as u64 ^ held ^ (input as u64) << 30);
        }
        for e in meters.values() {
            h = h
                .wrapping_mul(31)
                .wrapping_add((e.level * 200.0) as u64 + ((e.hold * 200.0) as u64) * 7);
        }
        for tr in &ctx.status.tuner {
            h = h
                .wrapping_mul(31)
                .wrapping_add((tr.track as u64) << 8 ^ (tr.cents as i64 + 64) as u64)
                .wrapping_add(tr.note.bytes().map(|b| b as u64).sum::<u64>() << 20);
        }
        h ^ (ctx.status.recording as u64) << 40
    }

    fn body_needs_draw(&self) -> bool {
        self.follow.get() || self.glide.is_some() || self.vglide.is_some()
    }

    fn body_mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        self.last_r.set(r);
        let g = self.geo(r, ctx);
        let free = ctx.project.free_time();
        // 1.6.2 snap: this view's zoom, and Shift inverts the snap.
        super::snap::set_view(self.ppb, m.mods.shift);
        if matches!(m.ev, MouseEv::Down { .. } | MouseEv::Up { .. }) {
            super::snap::set_guide(None);
        }
        match m.ev {
            // 1.11.0 nav: smooth scrolling (a touchpad).
            MouseEv::Smooth { dx, dy } => self.smooth(m, dx, dy, &g, ctx, out),
            MouseEv::Wheel { dx, dy } => {
                // 1.6.3: a clip menu taller than the window scrolls.
                if let Some((_, cm)) = self
                    .clip_menu
                    .as_mut()
                    .filter(|(_, cm)| cm.contains(m.x, m.y))
                {
                    if cm.wheel(m.x, m.y, dy) {
                        out.push(Action::Redraw);
                    }
                    return true;
                }
                if let Some(mut tm) = self.track_menu.take_if(|tm| tm.at.contains(m.x, m.y)) {
                    // 1.7.0 timing: the wheel on TIME OFFSET.
                    let o = tm.wheel(m.x, m.y, dy, m.mods.alt);
                    self.track_menu_out(tm, o, ctx, out);
                    return true;
                }
                if let Some(menu) = &mut self.menu {
                    if menu.at.contains(m.x, m.y) {
                        let rows = ((menu.at.h - 8.0) / 20.0).floor() as usize;
                        let max = menu.items.len().saturating_sub(rows);
                        menu.scroll = if dy > 0.0 {
                            menu.scroll.saturating_sub(3)
                        } else {
                            (menu.scroll + 3).min(max)
                        };
                        out.push(Action::Redraw);
                        return true;
                    }
                }
                if dy != 0.0 && !m.mods.ctrl && self.tempo_wheel(m, dy, &g, ctx, out) {
                    return true;
                }
                if m.x < g.body.x + g.hw && dy != 0.0 && !m.mods.ctrl {
                    let hit = g
                        .rows
                        .iter()
                        .find(|r| m.y >= r.y && m.y < r.y + r.h)
                        .and_then(|r| match r.kind {
                            RowKind::Track(ti) => Some((*r, ti)),
                            _ => None,
                        });
                    if let Some((row, ti)) = hit {
                        let t = &ctx.project.tracks[ti];
                        // 1.7.0 timing: Alt+wheel on the TIME OFFSET mark
                        // steps it by 0.1 ms (Alt+Shift: 1 ms).
                        let on_mark = self
                            .offset_marks
                            .get(&t.id)
                            .is_some_and(|r| r.grow(2.0).contains(m.x, m.y));
                        if m.mods.alt && on_mark {
                            let step = if m.mods.shift { 1.0 } else { 0.1 };
                            let v = clamp_time_offset(
                                t.x.time_offset_ms + if dy > 0.0 { step } else { -step },
                            );
                            out.push(Action::Op(Op::SetTrack {
                                id: t.id,
                                field: TrackField::TimeOffset(v),
                            }));
                            out.push(Action::Say(format!(
                                "{}: {}",
                                w::track_name(t),
                                super::trackmenu::offset_say(v)
                            )));
                            out.push(Action::Redraw);
                            return true;
                        }
                        let on = self
                            .chip_rects(&g, &row, t)
                            .and_then(|c| c.preset)
                            .is_some_and(|r| r.contains(m.x, m.y));
                        if let (true, Some(i)) = (on, &t.instrument) {
                            self.step_preset(i, if dy > 0.0 { -1 } else { 1 }, out);
                            return true;
                        }
                        let on_vary = self
                            .chip_rects(&g, &row, t)
                            .and_then(|c| c.vary)
                            .is_some_and(|r| r.contains(m.x, m.y));
                        if on_vary {
                            let a = super::presets::vary_amount_step(if dy > 0.0 { 1 } else { -1 });
                            out.push(Action::Say(format!("Vary amount {:.0}%", a * 100.0)));
                            return true;
                        }
                    }
                }
                // 1.6.2 sizes: Ctrl+Alt+wheel zooms the tracks' heights.
                if m.mods.ctrl && m.mods.alt && dy != 0.0 {
                    let f = if dy > 0.0 {
                        TRACKS_STEP
                    } else {
                        1.0 / TRACKS_STEP
                    };
                    self.zoom_tracks(&g, f, m.y, ctx, out);
                    return true;
                }
                if m.mods.ctrl {
                    let at = if g.tl().contains(m.x, m.y) || g.ruler.contains(m.x, m.y) {
                        m.x
                    } else {
                        g.ruler.x
                    };
                    self.zoom(&g, if dy > 0.0 { 1.25 } else { 0.8 }, at);
                    self.hand_scrolled(ctx, out);
                } else if dx != 0.0 {
                    let span = (g.ruler.w / self.ppb) as f64;
                    self.scroll_x = (self.scroll_x + dx as f64 * span * 0.08).max(0.0);
                    self.hand_scrolled(ctx, out);
                } else {
                    let max_y = (g.total - g.body.h + 40.0).max(0.0);
                    self.scroll_y = (self.scroll_y - dy * 40.0).clamp(0.0, max_y);
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Down { button, double } => {
                self.tip = None;
                self.down(m, button, double, &g, ctx, free, out)
            }
            MouseEv::Drag => self.dragged(m, &g, ctx, free, out),
            MouseEv::Up { .. } => self.up(m, &g, ctx, out),
            MouseEv::Move => {
                if let Some(tm) = &mut self.track_menu {
                    if tm.hover_at(m.x, m.y) {
                        out.push(Action::Redraw);
                    }
                    return false;
                }
                if let Some((_, cm)) = &mut self.clip_menu {
                    if cm.hover_at(m.x, m.y) {
                        out.push(Action::Redraw);
                    }
                    if let Some(n) = cm.hover_swatch() {
                        out.push(Action::Say(n.to_string()));
                    }
                    return false;
                }
                if let Some(menu) = &mut self.menu {
                    let k = if menu.at.contains(m.x, m.y) {
                        let i = ((m.y - menu.at.y - 4.0) / 20.0).floor();
                        (i >= 0.0)
                            .then(|| i as usize + menu.scroll)
                            .filter(|i| *i < menu.items.len())
                    } else {
                        None
                    };
                    if k != menu.hover {
                        menu.hover = k;
                        out.push(Action::Redraw);
                    }
                }
                self.hover = Some((m.x, m.y));
                // 1.11.0 nav: the tracks' scroll bar and the SONG row's
                // window light under the mouse.
                let vb = self.vbar(&g);
                let vh = vb.needed() && vb.at.grow(2.0).contains(m.x, m.y);
                let mh = if g.mini.contains(m.x, m.y) {
                    self.mini_part(&g, ctx, m.x)
                } else {
                    None
                };
                if vh != self.vbar_hot || mh != self.mini_hot {
                    self.vbar_hot = vh;
                    self.mini_hot = mh;
                    out.push(Action::Redraw);
                }
                let edge = if self.drag.is_none() {
                    self.clip_at(&g, m.x, m.y, ctx).and_then(|(_, clip, cr)| {
                        let left = m.x - cr.x < 6.0;
                        (m.y > cr.y + 13.0 && (left || cr.right() - m.x < 6.0))
                            .then_some((clip.id, left))
                    })
                } else {
                    self.edge_hot
                };
                if edge != self.edge_hot {
                    self.edge_hot = edge;
                    out.push(Action::Redraw);
                }
                let hot = if self.drag.is_none() {
                    tempo_lane::hit(g.tempo, &self.tl(&g), &ctx.project.time, ctx.tm, m.x, m.y)
                } else {
                    self.tempo_hot
                };
                if hot != self.tempo_hot {
                    self.tempo_hot = hot;
                    out.push(Action::Redraw);
                }
                let tip = if self.drag.is_none() {
                    self.ex_tip(m.x, m.y)
                        .or_else(|| self.header_tip(&g, ctx, m.x, m.y))
                        .or_else(|| self.tool_tip(&g, m.x, m.y))
                        .or_else(|| self.zoom_tip(&g, ctx, m.x, m.y))
                        .or_else(|| self.stack_tip(&g, ctx, m.x, m.y))
                        .or_else(|| self.handle_tip(&g, ctx, m.x, m.y))
                        .or_else(|| self.tune_tip(&g, ctx, m.x, m.y))
                } else {
                    None
                };
                if tip != self.tip {
                    self.tip = tip;
                    out.push(Action::Redraw);
                }
                false
            }
            MouseEv::Leave => {
                self.hover = None;
                let lit = std::mem::take(&mut self.vbar_hot) | self.mini_hot.take().is_some();
                if self.tip.take().is_some() | lit {
                    out.push(Action::Redraw);
                }
                false
            }
        }
    }

    fn body_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        super::snap::set_view(self.ppb, false);
        if self.track_tab(k, ctx, out) {
            return true;
        }
        if self.lyric_tab(k, ctx, out) {
            return true;
        }
        if let Some((what, ed, _)) = &mut self.rename {
            return rename_key(what.clone(), ed, k, ctx, out)
                .map(|done| {
                    if done {
                        self.rename = None;
                    }
                    out.push(Action::Redraw);
                })
                .is_some();
        }
        if let Some(mut tm) = self.track_menu.take() {
            let o = tm.key(k);
            self.track_menu_out(tm, o, ctx, out);
            return true;
        }
        if let Some((clip, mut cm)) = self.clip_menu.take() {
            let o = cm.key(k);
            self.clip_menu_out(clip, cm, o, ctx, out);
            return true;
        }
        if self.menu.is_some() && k.key == Some(Key::Escape) {
            self.menu = None;
            out.push(Action::Redraw);
            return true;
        }
        // 1.11.0 tools: Shift+F10 opens the selection's menu; Alt+plus and
        // Alt+minus make every track taller or shorter (Ctrl+Alt+wheel).
        if k.shift && !k.ctrl && !k.alt && k.sym == F10 {
            self.context_menu(ctx, out);
            return true;
        }
        if k.alt && !k.ctrl {
            let f = match k.ch() {
                Some('+') | Some('=') => Some(TRACKS_STEP),
                Some('-') => Some(1.0 / TRACKS_STEP),
                _ => None,
            };
            if let Some(f) = f {
                let g = self.geo(self.last_r.get(), ctx);
                self.zoom_tracks(&g, f, g.body.y, ctx, out);
                return true;
            }
        }
        // 1.11.0 nav: while following is paused (the view was scrolled by
        // hand while playing), the follow key brings it back and shows the
        // playhead; otherwise it goes on to the frame (on or off).
        if k.ctrl
            && k.shift
            && !k.alt
            && k.ch().map(|c| c.to_ascii_lowercase()) == Some('f')
            && ctx.ui.follow
            && self.follow_paused.replace(false)
        {
            self.follow.set(true);
            out.push(Action::Say("Following the playhead again".into()));
            out.push(Action::Redraw);
            return true;
        }
        // 1.11.0 proj: Enter takes a file drop's lit row (else its first).
        if let (Some(m), Some(Key::Enter)) = (&self.menu, k.key) {
            let row = m.items.get(m.hover.unwrap_or(0));
            if let Some((_, MenuAct::Send(msg @ ToEngine::ImportFiles { .. }))) = row {
                out.push(Action::Send(msg.clone()));
                self.menu = None;
                out.push(Action::Redraw);
                return true;
            }
        }
        // 1.6.2 sizes: the size keys and the views (F5 to F8).
        if let Some(act) = self.size_key(k) {
            self.size_act(&act, ctx, out);
            return true;
        }
        // 1.19 editx: markers, lock, ripple, razor delete.
        if self.ex_key(k, ctx, out) {
            return true;
        }
        // Ctrl+Alt+D: a copy of the selected track (with its clips).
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
        if self.sel_key(k, ctx, out) {
            out.push(Action::Redraw);
            return true;
        }
        // A selected or copied part (songform.rs).
        if self.part_key(k, ctx, out) {
            return true;
        }
        // 1.6.2 snap: the grid and GLUE.
        if self.snap_key(k, ctx, out) {
            out.push(Action::Redraw);
            return true;
        }
        let r = self.last_r.get();
        let g = self.geo(r, ctx);
        let sel = ctx.ui.clips.clone();
        let plain = !k.ctrl && !k.alt;
        match (k.key, k.ch().map(|c| c.to_ascii_lowercase())) {
            // 1.12.0 auto: Alt+A the selected track's lanes, Ctrl+Shift+A
            // every track with automation, Ctrl+Alt+Shift+A none.
            (_, Some('a')) if k.alt && !k.ctrl && !k.shift => {
                match ctx.ui.track.and_then(|id| ctx.project.track(id)) {
                    Some(t) => super::autolanes::toggle(t, ctx.project, out),
                    None => out.push(Action::Say("select a track first".into())),
                }
            }
            (_, Some('a')) if k.ctrl && k.shift => {
                super::autolanes::all(ctx.project, !k.alt, out);
            }
            (Some(Key::Delete), _) | (Some(Key::Backspace), _) if !sel.is_empty() && !k.ctrl => {
                out.push(Action::Op(Op::RemoveClips { ids: sel }));
                out.push(Action::SelectClips(Vec::new()));
            }
            (Some(Key::Escape), _) if !sel.is_empty() => out.push(Action::SelectClips(Vec::new())),
            (Some(Key::Left), _) | (Some(Key::Right), _)
                if !sel.is_empty() && !k.ctrl && (!k.alt || k.shift) =>
            {
                // The grid; Shift: 10 ms; Alt+Shift: 1 ms.
                let first = ctx
                    .project
                    .tracks
                    .iter()
                    .flat_map(|t| t.clips.iter())
                    .filter(|c| sel.contains(&c.id))
                    .map(|c| c.start)
                    .fold(f64::MAX, f64::min);
                let step = if k.shift {
                    let ms = if k.alt { 1.0 } else { 10.0 };
                    let b = if first == f64::MAX { 0.0 } else { first };
                    let s0 = ctx.tm.beat_to_sample(b);
                    ctx.tm.sample_to_beat(s0 + ms * ctx.tm.rate / 1000.0) - b
                } else if ctx.project.free_time() {
                    1.0
                } else {
                    active_grid(ctx)
                };
                let d = if k.key == Some(Key::Left) {
                    -step.min(if first == f64::MAX { step } else { first })
                } else {
                    step
                };
                if d.abs() < 1e-12 {
                    return true;
                }
                out.push(Action::Op(Op::MoveClips {
                    ids: sel,
                    beats: d,
                    tracks: 0,
                }));
            }
            (Some(Key::Up), _) | (Some(Key::Down), _) if plain => {
                // 1.6.2 folders: hidden tracks (and closed folders'
                // tracks) are stepped over.
                let down = k.key == Some(Key::Down);
                if let Some(id) = super::folders_ui::step_shown(ctx.project, ctx.ui.track, down) {
                    out.push(Action::SelectTrack(Some(id)));
                }
            }
            (_, Some('s')) if plain && !k.shift && self.split_at_mouse(&g, ctx, out) => {}
            (_, Some('s')) if plain && !k.shift => {
                let at = ctx.status.beat;
                let ids: Vec<u32> = if sel.is_empty() {
                    ctx.ui
                        .track
                        .and_then(|t| ctx.project.track(t))
                        .map(|t| {
                            t.clips
                                .iter()
                                .filter(|c| c.start < at && clip_end(c, ctx.tm) > at)
                                .map(|c| c.id)
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    sel
                };
                if ids.is_empty() {
                    out.push(Action::Say("nothing to split at the play position".into()));
                } else {
                    out.push(Action::Op(Op::SplitClips { ids, at }));
                }
            }
            (_, Some('j')) if plain && sel.len() >= 2 => {
                // 1.6.3 rec: JOIN merges MIDI clips; audio needs GLUE.
                let midi_pairs = ctx.project.tracks.iter().any(|t| {
                    t.clips
                        .iter()
                        .filter(|c| c.is_midi() && sel.contains(&c.id))
                        .count()
                        >= 2
                });
                if midi_pairs {
                    out.push(Action::Op(Op::JoinClips { ids: sel }))
                } else {
                    out.push(Action::Say(
                        "JOIN (J) merges MIDI clips on a track; for audio use GLUE (Ctrl+J), which renders one new clip"
                            .into(),
                    ))
                }
            }
            (_, Some('d')) if k.ctrl && !sel.is_empty() => {
                out.push(Action::Op(Op::DuplicateClips { ids: sel }))
            }
            (_, Some('a')) if k.ctrl => {
                let all: Vec<u32> = ctx
                    .project
                    .tracks
                    .iter()
                    .flat_map(|t| t.clips.iter().map(|c| c.id))
                    .collect();
                out.push(Action::SelectClips(all));
            }
            (_, Some('c')) | (_, Some('x')) if k.ctrl && !k.shift && !sel.is_empty() => {
                self.parts_ui.clip = None;
                let clips: Vec<(u32, Clip)> = ctx
                    .project
                    .tracks
                    .iter()
                    .flat_map(|t| {
                        t.clips
                            .iter()
                            .filter(|c| sel.contains(&c.id))
                            .map(move |c| (t.id, (**c).clone()))
                    })
                    .collect();
                let n = clips.len();
                super::clipmenu::set_clipboard(clips);
                if k.ch().is_some_and(|c| c.eq_ignore_ascii_case(&'x')) {
                    out.push(Action::Op(Op::RemoveClips { ids: sel }));
                    out.push(Action::SelectClips(Vec::new()));
                }
                out.push(Action::Say(format!("{n} clip(s) copied")));
            }
            (_, Some('v')) if k.ctrl && !super::clipmenu::clipboard().is_empty() => {
                let ops = super::clipmenu::paste_ops(ctx.status.beat, ctx.ui.track);
                out.push(Action::Op(Op::Batch { ops }));
            }
            (Some(Key::Insert), _) if k.ctrl && !k.alt => {
                // Bars of empty time: as many as the loop, or one at the
                // play position.
                let (s, e) = crate::arrange::range_at(ctx.project, ctx.status.beat);
                out.push(Action::Op(Op::InsertTime { at: s, len: e - s }));
            }
            (Some(Key::Delete), _) if k.ctrl && !k.alt => {
                let (s, e) = crate::arrange::range_at(ctx.project, ctx.status.beat);
                out.push(Action::Op(Op::DeleteTime { start: s, end: e }));
            }
            (_, Some('d')) if k.alt && !k.ctrl => {
                // Copy the part at the play position (or the loop, or
                // the bar) after itself.
                let at = ctx.status.beat;
                let l = &ctx.project.looping;
                let (s, e) = match ctx
                    .project
                    .parts
                    .iter()
                    .find(|q| at >= q.start && at < q.end)
                {
                    Some(q) if !(l.on && l.end > l.start) => (q.start, q.end),
                    _ => crate::arrange::range_at(ctx.project, at),
                };
                out.push(Action::Op(Op::CopyTime {
                    start: s,
                    end: e,
                    to: e,
                }));
            }
            (_, Some(d)) if k.alt && !k.ctrl && !k.shift && ('0'..='5').contains(&d) => {
                // Alt+0..5: stars for the take under the mouse.
                self.rate_at_mouse(&g, d as u8 - b'0', ctx, out);
            }
            // 1.11.0 proj: the next named comp of the selected clip (or
            // the clip at the play position on the selected track).
            (_, Some('t' | 'T')) if k.alt && k.shift && !k.ctrl => {
                let clip = cycle_target(ctx);
                match clip {
                    Some(c) if crate::comps::count(&c) > 1 => {
                        super::comps_ui::cycle(&c, out);
                    }
                    Some(_) => out.push(Action::Say(
                        "one comp only: COMPS > NEW COMP FROM ... in the clip menu".into(),
                    )),
                    None => out.push(Action::Say("select a clip with takes first".into())),
                }
            }
            (_, Some('t')) if k.alt && !k.ctrl => {
                // Comp lanes for the selected track.
                let Some(t) = ctx.ui.track.and_then(|id| ctx.project.track(id)) else {
                    out.push(Action::Say("select a track first".into()));
                    return true;
                };
                if self.comp_open.remove(&t.id) {
                    out.push(Action::Say(format!("{}: takes closed", t.name)));
                } else {
                    self.comp_open.insert(t.id);
                    let stacked = t.clips.iter().any(|c| c.takes() > 1);
                    out.push(Action::Say(if stacked {
                        format!("{}: drag across a take to put it in the comp; click a take for a whole section", t.name)
                    } else {
                        format!("{}: no clip has more than one take yet (Shift+E records on top)", t.name)
                    }));
                }
            }
            (Some(Key::Insert), _) if plain => {
                // A new MIDI clip on the selected instrument track: the
                // loop when it is on, else the bar at the play position.
                let t = ctx
                    .ui
                    .track
                    .and_then(|id| ctx.project.track(id))
                    .filter(|t| t.kind == TrackKind::Instrument);
                let Some(t) = t else {
                    out.push(Action::Say("select an instrument track first".into()));
                    return true;
                };
                let l = &ctx.project.looping;
                let (start, len) = if l.on && l.end > l.start {
                    (l.start, l.end - l.start)
                } else {
                    clip_span(ctx.status.beat, ctx.status.beat, ctx, false)
                };
                new_clip(t.id, start, len, out);
            }
            (Some(Key::Enter), _) if plain && !k.shift => {
                if let Some(id) = sel.first() {
                    out.push(Action::EditClip(Some(*id)));
                } else {
                    out.push(Action::Say("select a clip to edit".into()));
                }
            }
            (_, Some('+')) | (_, Some('=')) if !k.ctrl => {
                self.zoom_glide(&g, |v| v.zoom(&g, 1.25, g.ruler.x))
            }
            (_, Some('-')) if !k.ctrl => self.zoom_glide(&g, |v| v.zoom(&g, 0.8, g.ruler.x)),
            (_, Some('z')) if plain && k.shift => {
                self.zoom_glide(&g, |v| v.zoom_selection(&g, ctx))
            }
            (_, Some('z')) if plain => self.zoom_glide(&g, |v| v.zoom_fit(&g, ctx)),
            (_, Some('n')) if plain && k.shift => {
                // Rename the selected clip.
                let clip = ctx.project.tracks.iter().find_map(|t| {
                    t.clips
                        .iter()
                        .find(|c| sel.len() == 1 && c.id == sel[0])
                        .map(|c| (t.name.clone(), (**c).clone()))
                });
                match clip {
                    Some((tn, c)) => {
                        let name = if c.name.is_empty() {
                            tn
                        } else {
                            c.name.clone()
                        };
                        self.rename = Some((
                            Rename::Clip(c.id),
                            TextEdit::new(&name).with_max_len(40),
                            R::default(),
                        ));
                    }
                    None => out.push(Action::Say("select one clip to rename".into())),
                }
            }
            (_, Some('t')) if plain && !k.shift => {
                // Next take of the selected clips.
                let mut ops = Vec::new();
                for id in &sel {
                    if let Some((_, c)) = ctx.project.find_clip(*id) {
                        if c.takes() > 1 {
                            let mut n = (**c).clone();
                            n.take = (c.take + 1) % c.takes();
                            ops.push(Op::SetClip { clip: n });
                        }
                    }
                }
                if ops.is_empty() {
                    return false;
                }
                out.push(Action::Op(Op::Batch { ops }));
            }
            _ => return false,
        }
        out.push(Action::Redraw);
        true
    }

    fn body_typing(&self) -> bool {
        self.rename.is_some()
    }

    fn body_hint(&self, ctx: &Ctx) -> String {
        // 1.5.1 clock: a range in a clip says how long it is.
        if let Some(sel) = &self.sel {
            if let Some(clip) = ctx.project.tracks.iter().find_map(|t| t.clip(sel.clip)) {
                let tm = ctx.tm;
                let rate = ctx.project.sample_rate.max(1) as f64;
                let s0 = tm.beat_to_secs(clip.start) + sel.f0 as f64 / rate;
                let s1 = tm.beat_to_secs(clip.start) + sel.f1 as f64 / rate;
                return format!(
                    "Range {}  ·  Delete, Ctrl+C/X, S split, right-click: the range menu",
                    super::clock::length(tm, tm.secs_to_beat(s0), tm.secs_to_beat(s1))
                );
            }
        }
        "Drag clips to move  ·  Enter edit  ·  drag an empty instrument lane: new clip  ·  E record  ·  ? all keys".into()
    }

    // 1.6.2 snap
    /// 1..7 the grid (1/1 .. 1/64, in its feel), 0 ADAPTIVE, Shift+T
    /// straight, triplet, dotted; Ctrl+J GLUE (the time range, else the
    /// selected clips); Escape forgets the time range.
    fn snap_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        if k.key == Some(Key::Escape) && self.trange.is_some() && !k.ctrl && !k.alt {
            self.trange = None;
            self.trange_more.clear();
            out.push(Action::Say("Range cleared".into()));
            return true;
        }
        if k.ctrl && !k.alt && !k.shift && ch == Some('j') {
            match self.trange.take() {
                Some(r) => out.push(Action::Send(ToEngine::Glue {
                    ids: Vec::new(),
                    range: Some(r),
                })),
                None => out.push(Action::Send(ToEngine::Glue {
                    ids: ctx.ui.clips.clone(),
                    range: None,
                })),
            }
            return true;
        }
        if k.ctrl || k.alt || k.key.is_some() {
            return false;
        }
        let grid = ctx.ui.grid;
        if k.shift && ch == Some('t') {
            let f = super::snap::feel(grid).next();
            let g = super::snap::with_feel(grid, f);
            out.push(Action::Ui(UiChange::Adaptive(false)));
            out.push(Action::Ui(UiChange::Grid(g)));
            out.push(Action::Say(grid_say(false, g)));
            return true;
        }
        if k.shift {
            return false;
        }
        let base = char::from_u32(k.base).filter(|c| c.is_ascii_digit());
        let Some(d) = base.or(ch).and_then(|c| c.to_digit(10)) else {
            return false;
        };
        if d == 0 {
            out.push(Action::Ui(UiChange::Adaptive(true)));
            out.push(Action::Say(grid_say(true, grid)));
            return true;
        }
        match super::snap::of_digit(d, grid) {
            Some(g) => {
                out.push(Action::Ui(UiChange::Adaptive(false)));
                out.push(Action::Ui(UiChange::Grid(g)));
                out.push(Action::Say(grid_say(false, g)));
                true
            }
            None => false,
        }
    }

    fn body_keys(&self, _ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
        vec![
            (
                "Alt+N",
                "Snap: GRID, BAR or FREE (Shift while dragging: the other way)",
            ),
            ("1 .. 7", "Grid 1/1, 1/2, 1/4, 1/8, 1/16, 1/32, 1/64"),
            ("0", "ADAPTIVE grid: follows the zoom"),
            ("Shift+T", "Grid straight, triplet, dotted"),
            (
                "Ctrl+drag on an empty lane",
                "A time range: right-click it to glue or extend",
            ),
            (
                "Ctrl+J",
                "GLUE the selected clips (or the clips in the range)",
            ),
            (
                "Ctrl+Alt+Up / Down",
                "All tracks one size bigger / smaller (Shift: the selected)",
            ),
            ("Ctrl+Alt+wheel", "Zoom the tracks' heights"),
            ("Ctrl+Alt+F", "FIT: every track in the window"),
            (
                "Alt+F",
                "FOCUS: the selected tracks LARGE, the rest COMPACT (again: back)",
            ),
            ("F5 to F8", "A saved view (Shift+F5 to F8 saves one)"),
            ("Click, drag", "Select and move clips"),
            ("Drag clip edges", "Trim"),
            ("Drag on an empty lane", "A new MIDI clip that long"),
            ("Double-click an empty lane", "A new MIDI clip, one bar"),
            ("Double-click a clip", "Edit it"),
            (
                "Right-click a clip",
                "The clip menu: split, fades, gain, takes, render, export, loop, part",
            ),
            (
                "Ctrl+right-click a clip",
                "Its colour (the selected clips too)",
            ),
            ("Ctrl+right-click a marker or part", "Its colour"),
            (
                "Right-click a track header",
                "Insert below, add effect, show in mixer, arm, duplicate, rename, freeze, render, edit group, template, delete, colour",
            ),
            (
                "Double-click below the tracks",
                "One more track like the selected one (its rig, effects, next input)",
            ),
            (
                "Right-click below the tracks",
                "New audio, MIDI or NIRURIG track, bus, folder, from a template, paste strip",
            ),
            (
                "Ctrl+Alt+D",
                "Duplicate the selected track (with its clips)",
            ),
            (
                "Ctrl+Alt+G",
                "Group editing off for a while, on again (edit groups)",
            ),
            (
                "Alt+drag a track header",
                "A copy of the track where it lands",
            ),
            (
                "Left / Right",
                "Nudge the selected clips (Shift: 10 ms, Alt+Shift: 1 ms)",
            ),
            (
                "Alt+drag a clip",
                "A copy where it lands (Alt+click: split there)",
            ),
            (
                "Ctrl+drag in audio",
                "Select a range: Delete, Ctrl+C/X, S, right-click",
            ),
            ("Ctrl+Alt+drag in audio", "Slip the audio inside the clip"),
            (
                "Drag a clip's loop corner",
                "Loop it (audio too: no copies)",
            ),
            ("S over a clip", "Split at the mouse (on a zero crossing)"),
            ("Ctrl+Insert", "Insert bars (the loop's length, or one bar)"),
            (
                "Ctrl+Delete",
                "Delete bars (the loop, or the bar) across all tracks",
            ),
            (
                "Alt+D",
                "Copy the part (or the loop, or the bar) after itself",
            ),
            (
                "Right-click a part",
                "Copy it after itself, insert or delete its bars",
            ),
            ("Right-click the ruler", "Insert, delete or copy bars there"),
            (
                "Double-click the lyrics lane",
                "Write a line (Shift: a chord, Tab: the next bar)",
            ),
            ("Alt+T", "Takes as lanes: drag across a take to comp it"),
            (
                "Alt+Shift+T",
                "The next named comp plays (COMPS in the clip menu, the comp chip)",
            ),
            (
                "Alt+1 to Alt+5",
                "Stars for the take under the mouse (Alt+0: none)",
            ),
            (
                "Lane POINTS chip",
                "RAMP, SINE or DRIFT drawn over whole bars",
            ),
            // 1.12.0 auto
            (
                "Alt+A",
                "Show or hide the selected track's automation lanes",
            ),
            ("Ctrl+Shift+A", "Show every track's automation"),
            ("Ctrl+Alt+Shift+A", "Hide every automation lane"),
            (
                "Right-click a lane",
                "Clear the range or the lane, copy, paste, height, remove",
            ),
            (
                "Right-click a fader, pan or send (Mix)",
                "SHOW AUTOMATION LANE: opens it in Record",
            ),
            ("Up / Down", "Select a track"),
            ("Double-click a name", "Rename"),
            ("Ctrl+wheel", "Zoom"),
            // 1.11.0 nav
            (
                "Shift+wheel, touchpad sideways",
                "Scroll along the song (a touchpad scrolls smoothly)",
            ),
            (
                "SONG row",
                "Drag the window to scroll, its edges to zoom; click outside it to jump",
            ),
            (
                "Bar at the right",
                "Drag it, or click above or below to page the tracks",
            ),
            ("Middle-drag", "Pan the music with the mouse"),
            (
                "Ctrl+Shift+F",
                "Following paused by a hand scroll: follow again (else on or off)",
            ),
        ]
    }
}

impl View for RecordView {
    fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        self.watch_takes(ctx);
        // 1.6.6 tracks: a track just made is scrolled into view.
        if let Some(id) = REVEAL.with(|c| c.get()) {
            if ctx.project.track(id).is_some() {
                REVEAL.with(|c| c.set(None));
                self.reveal_track(id, ctx);
            }
        }
        // 1.12.0 auto: a lane shown from Mix (or a command) comes in sight.
        if let Some(id) = REVEAL_LANES.with(|c| c.get()) {
            match ctx.project.track(id) {
                Some(t) if t.x.auto_open => {
                    REVEAL_LANES.with(|c| c.set(None));
                    self.reveal_lanes(id, ctx);
                }
                Some(_) => {}
                None => REVEAL_LANES.with(|c| c.set(None)),
            }
        }
        let (main, side) = self.samples.split(r);
        // The files of deleted takes: ask before they go.
        if let Some(rep) = super::taketools::take_pending() {
            self.menu = None;
            self.track_menu = None;
            self.clip_menu = Some((0, super::taketools::media_menu(&rep, main)));
        }
        self.body_draw(c, main, ctx);
        if let Some(s) = side {
            self.samples.draw(c, s, ctx);
        }
        if let Some((_, x, y)) = &self.samples.dragging {
            let hint = self.drop_hint(*x, *y, main, ctx);
            self.samples.draw_ghost(c, ctx, &hint);
        }
    }

    fn overlay(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) -> Vec<R> {
        let (main, _) = self.samples.split(r);
        self.body_overlay(c, main, ctx)
    }

    fn overlay_look(&self, r: R, ctx: &Ctx) -> u64 {
        let (main, _) = self.samples.split(r);
        self.body_overlay_look(main, ctx)
    }

    fn mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let (main, side) = self.samples.split(r);
        if self.panel_grab {
            match m.ev {
                MouseEv::Drag => {
                    let s = side.unwrap_or_default();
                    return self.samples.mouse(m, s, out);
                }
                MouseEv::Up { .. } => {
                    self.panel_grab = false;
                    if let Some((p, x, y)) = self.samples.dragging.take() {
                        self.drop_sample(p, x, y, main, ctx, out);
                        out.push(Action::Redraw);
                    }
                    let s = side.unwrap_or_default();
                    self.samples.mouse(m, s, out);
                    return true;
                }
                _ => {}
            }
        }
        if let Some(s) = side {
            if s.contains(m.x, m.y) {
                if let MouseEv::Down { .. } = m.ev {
                    self.panel_grab = true;
                    self.panel_keys = true;
                }
                return self.samples.mouse(m, s, out);
            }
        }
        if let MouseEv::Down { .. } = m.ev {
            self.panel_keys = false;
            self.samples.searching = false;
        }
        self.body_mouse(m, main, ctx, out)
    }

    fn key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        if !self.body_typing() && self.track_menu.is_none() && self.clip_menu.is_none() {
            // 1.19 browse: the search field types its own B.
            if self.samples.open
                && self.panel_keys
                && self.samples.searching
                && self.samples.key(k, out)
            {
                return true;
            }
            if k.ch().map(|c| c.to_ascii_lowercase()) == Some('b') && !k.ctrl && !k.alt {
                self.samples.open = !self.samples.open;
                self.panel_keys = self.samples.open;
                if !self.samples.open {
                    out.push(Action::Send(ToEngine::Audition { path: None }));
                }
                out.push(Action::Redraw);
                return true;
            }
            if self.samples.open && self.panel_keys && self.samples.key(k, out) {
                return true;
            }
            if k.alt && !k.ctrl && k.ch().map(|c| c.to_ascii_lowercase()) == Some('x') {
                if ctx.ui.clips.is_empty() {
                    out.push(Action::Say("select a clip first".into()));
                } else {
                    let r = self.last_r.get();
                    let (x, y) = self
                        .hover
                        .filter(|(x, y)| r.contains(*x, *y))
                        .unwrap_or((r.cx(), r.y + 80.0));
                    self.open_fx_menu(ctx.ui.clips.clone(), x, y, ctx, out);
                }
                return true;
            }
        }
        self.body_key(k, ctx, out)
    }

    fn typing(&self) -> bool {
        // 1.19 browse: the sample panel's search field.
        self.body_typing() || (self.samples.open && self.panel_keys && self.samples.searching)
    }

    fn needs_draw(&self) -> bool {
        self.body_needs_draw()
    }

    fn hint(&self, ctx: &Ctx) -> String {
        self.body_hint(ctx)
    }

    fn keys(&self, ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
        let mut k = self.body_keys(ctx);
        k.push(("B", "The sample panel (click hears, drag onto a track)"));
        k
    }
}

impl RecordView {
    /// What a dropped file would do at (x, y).
    fn drop_hint(&self, x: f32, y: f32, main: R, ctx: &Ctx) -> String {
        if !main.contains(x, y) {
            return String::new();
        }
        match self
            .drop_at(x, y, ctx)
            .and_then(|(t, _)| ctx.project.track(t))
        {
            Some(t) if t.kind == TrackKind::Audio => format!("onto {}", t.name),
            _ => "a new NIRUSAMPLE track".into(),
        }
    }

    /// A file from the sample panel let go at (x, y).
    fn drop_sample(
        &mut self,
        path: std::path::PathBuf,
        x: f32,
        y: f32,
        main: R,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        if !main.contains(x, y) {
            return;
        }
        let at = self.drop_at(x, y, ctx);
        match at.and_then(|(t, b)| ctx.project.track(t).map(|t| (t, b))) {
            Some((t, beat)) if t.kind == TrackKind::Audio => {
                out.push(Action::Send(ToEngine::Import {
                    path,
                    track: t.id,
                    beat,
                }));
            }
            Some((t, _)) => {
                let index = ctx.project.track_index(t.id).map(|i| i + 1);
                out.push(Action::Send(ToEngine::SampleTrack { path, index }));
            }
            None => out.push(Action::Send(ToEngine::SampleTrack { path, index: None })),
        }
    }
}

/// Enter in a lyric field: the lane with the item changed, written or
/// (empty text) gone. None for other fields.
fn lyric_rename(what: &Rename, text: &str, ctx: &Ctx) -> Option<Op> {
    let mut lyrics = ctx.project.lyrics.clone();
    match what {
        Rename::Lyric(id) => {
            if text.is_empty() {
                lyrics.retain(|l| l.id != *id);
            } else if let Some(l) = lyrics.iter_mut().find(|l| l.id == *id) {
                // 1.5.2 lyrics: synced words follow the edit.
                l.words = lyrics_lane::words_after_edit(&l.words, &l.text, text);
                l.text = text.to_string();
            }
        }
        Rename::NewLyric(beat, kind) => {
            let tm = ctx.tm;
            let more = lyrics_lane::new_items(text, *beat, *kind, &|b| tm.next_bar_line(b + 1e-6));
            if more.is_empty() {
                return None;
            }
            lyrics.extend(more);
        }
        _ => return None,
    }
    Some(Op::SetLyrics { lyrics })
}

// 1.11.0 proj
/// The clip Alt+Shift+T cycles the comps of: the selected clip with
/// takes, else the one at the play position on the selected track.
fn cycle_target(ctx: &Ctx) -> Option<Clip> {
    let p = ctx.project;
    if let [id] = ctx.ui.clips.as_slice() {
        if let Some((_, c)) = p.find_clip(*id).filter(|(_, c)| c.takes() > 1) {
            return Some((**c).clone());
        }
    }
    let at = ctx.status.beat;
    let t = ctx.ui.track.and_then(|id| p.track(id))?;
    t.clips
        .iter()
        .find(|c| c.takes() > 1 && c.start <= at && clip_end(c, ctx.tm) > at)
        .map(|c| (**c).clone())
}

/// Keys for a rename field: Some(true) when done, Some(false) when the
/// key was taken.
fn rename_key(
    what: Rename,
    ed: &mut TextEdit,
    k: &KeyEvent,
    ctx: &Ctx,
    out: &mut Vec<Action>,
) -> Option<bool> {
    // Pasted lines into a new lyric: one line per bar.
    if let (Rename::NewLyric(..), Some(p)) = (&what, &k.paste) {
        if p.contains('\n') {
            let lines: Vec<&str> = p.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            ed.insert(&lines.join(" / "));
            return Some(false);
        }
    }
    match k.key {
        Some(Key::Escape) => return Some(true),
        Some(Key::Enter) => {
            let name = ed.text().trim().to_string();
            if let Some(op) = lyric_rename(&what, &name, ctx) {
                out.push(Action::Op(op));
                return Some(true);
            }
            // 1.11.0 proj: a comp's name (empty: its number again).
            if let Rename::Comp(id, i) = what {
                if let Some((_, c)) = ctx.project.find_clip(id) {
                    let mut n = (**c).clone();
                    if crate::comps::rename(&mut n, i, &name) {
                        out.push(Action::Say(format!("{} plays", crate::comps::label(&n))));
                        out.push(Action::Op(Op::SetClip { clip: n }));
                    }
                }
                return Some(true);
            }
            // 1.6.3 rec: a saved view (empty: its own name again).
            if let Rename::View(slot) = what {
                if let Some(op) = sizes::rename(ctx.project, slot, &name) {
                    out.push(Action::Op(op));
                    out.push(Action::Say(if name.is_empty() {
                        format!("VIEW {slot} has its own name again")
                    } else {
                        format!("VIEW {slot} is {name} (F{})", slot + 4)
                    }));
                }
                return Some(true);
            }
            if !name.is_empty() {
                match what {
                    Rename::Track(id) => out.push(Action::Op(Op::SetTrack {
                        id,
                        field: TrackField::Name(name),
                    })),
                    Rename::Clip(id) => {
                        if let Some((_, c)) = ctx.project.find_clip(id) {
                            let mut n = (**c).clone();
                            n.name = name;
                            out.push(Action::Op(Op::SetClip { clip: n }));
                        }
                    }
                    Rename::Part(id) => {
                        let mut parts = ctx.project.parts.clone();
                        if let Some(p) = parts.iter_mut().find(|p| p.id == id) {
                            p.name = name;
                        }
                        out.push(Action::Op(Op::SetParts { parts }));
                    }
                    Rename::Song(id, f) => song_field_done(id, f, &name, ctx, out),
                    Rename::Marker(id) => {
                        let mut markers = ctx.project.markers.clone();
                        if let Some(m) = markers.iter_mut().find(|m| m.id == id) {
                            m.name = name;
                        }
                        out.push(Action::Op(Op::SetMarkers { markers }));
                    }
                    Rename::Tempo(_)
                    | Rename::Meter(_)
                    | Rename::NewTempo(..)
                    | Rename::NewMeter(_) => stack::time_typed(&what, &name, ctx, out),
                    Rename::Lyric(_)
                    | Rename::NewLyric(..)
                    | Rename::View(_)
                    | Rename::Comp(..) => {}
                }
            }
            return Some(true);
        }
        _ => {}
    }
    edit_key(ed, k);
    Some(false)
}

/// 1.6.5 tracks: a track name's field, the name selected (typing
/// replaces it; an arrow key keeps it).
fn track_field(name: &str) -> TextEdit {
    let mut ed = TextEdit::new(name).with_max_len(32);
    ed.select_all();
    ed
}

/// The editing keys of a one-line field (without the X selections).
pub fn edit_key(ed: &mut TextEdit, k: &KeyEvent) -> bool {
    if let Some(p) = &k.paste {
        return ed.insert(p);
    }
    match k.key {
        Some(Key::Left) => ed.left(k.ctrl, k.shift),
        Some(Key::Right) => ed.right(k.ctrl, k.shift),
        Some(Key::Home) => ed.home(k.shift),
        Some(Key::End) => ed.end(k.shift),
        Some(Key::Backspace) => {
            ed.backspace(k.ctrl);
        }
        Some(Key::Delete) => {
            ed.delete(k.ctrl);
        }
        Some(_) => return false,
        None => {
            if k.ctrl_letter('a') {
                ed.select_all();
            } else if k.ctrl || k.alt {
                return false;
            } else if let Some(t) = &k.text {
                ed.insert(t);
            } else {
                return false;
            }
        }
    }
    true
}

impl RecordView {
    // 1.6.6 tracks
    /// A press on the empty room below the last track (headers or
    /// lanes): a double-click makes a track like the selected one at the
    /// end, a right click opens the new track menu. True: taken.
    fn empty_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        if button == 3 {
            self.track_menu = None;
            self.clip_menu = None;
            let mut items: Vec<(String, MenuAct)> = vec![
                (
                    "NEW AUDIO TRACK".into(),
                    MenuAct::NewTrack(super::newtrack::Fresh::Audio),
                ),
                (
                    "NEW MIDI TRACK".into(),
                    MenuAct::NewTrack(super::newtrack::Fresh::Midi),
                ),
                (
                    "NEW TRACK WITH NIRURIG".into(),
                    MenuAct::NewTrack(super::newtrack::Fresh::Rig),
                ),
                ("NEW BASS TRACK (NIRUBASS)...".into(), MenuAct::NewBass),
                (
                    "NEW BUS".into(),
                    MenuAct::NewTrack(super::newtrack::Fresh::Bus),
                ),
                (
                    "NEW FOLDER".into(),
                    MenuAct::NewTrack(super::newtrack::Fresh::Folder),
                ),
                ("FROM TEMPLATE...".into(), MenuAct::FromTemplate),
                ("NEW TRACK FROM STRIP...".into(), MenuAct::FromStrip),
            ];
            if super::console::copied_strip().is_some() {
                items.push(("PASTE STRIP AS A NEW TRACK".into(), MenuAct::PasteStrip));
            }
            self.open_menu(items, (m.x, m.y, 220.0), out);
            return true;
        }
        if button != 1 {
            return false;
        }
        if !double {
            // The track selected before this click (the click itself
            // clears it in the headers) is the one a double-click copies.
            self.empty_sel = ctx.ui.track;
            return false;
        }
        let sel = self.empty_sel.take().or(ctx.ui.track);
        let inputs = INPUTS.with(|c| c.get());
        let made = super::newtrack::like(ctx.project, sel, None, inputs);
        self.new_track_made(made, out);
        true
    }

    /// A track just made: select it, say so and scroll to it.
    fn new_track_made(&mut self, m: super::newtrack::Made, out: &mut Vec<Action>) {
        out.push(Action::Op(m.op));
        out.push(Action::SelectTrack(Some(m.id)));
        out.push(Action::Say(m.say));
        reveal_later(m.id);
        out.push(Action::Redraw);
    }

    /// A row of the empty room's menu.
    fn empty_act(&mut self, act: &MenuAct, ctx: &Ctx, out: &mut Vec<Action>) {
        let inputs = INPUTS.with(|c| c.get());
        match act {
            MenuAct::NewTrack(k) => {
                let m = super::newtrack::fresh(ctx.project, *k, None, inputs);
                self.new_track_made(m, out);
            }
            MenuAct::FromTemplate => {
                super::panels::new_track_tab(3);
                self.reqs.borrow_mut().push(Req::Open(PanelKind::NewTrack));
            }
            MenuAct::NewBass => {
                super::panels::new_track_tab(4);
                self.reqs.borrow_mut().push(Req::Open(PanelKind::NewTrack));
            }
            MenuAct::FromStrip => self.reqs.borrow_mut().push(Req::Open(PanelKind::Strips {
                track: None,
                save: false,
            })),
            MenuAct::PasteStrip => {
                let made = super::console::copied_strip()
                    .and_then(|v| super::newtrack::paste_strip(ctx.project, &v, None, inputs));
                if let Some(m) = made {
                    self.new_track_made(m, out);
                }
            }
            _ => {}
        }
    }

    /// The track menu for `t` at (x, y).
    fn open_track_menu(&mut self, t: &Track, x: f32, y: f32, ctx: &Ctx, out: &mut Vec<Action>) {
        self.menu = None;
        self.track_menu = Some(
            super::trackmenu::TrackMenu::open(t, x, y, self.last_r.get())
                .with_quick(t, false)
                .with_groups(ctx.project, ctx.status.groups_off)
                .with_vcas(ctx.project)
                .with_drums(ctx.project)
                .with_folders(ctx.project, false)
                .with_sizes()
                .with_picked(ctx.project, &ctx.ui.picked()),
        );
        out.push(Action::Redraw);
    }

    // 1.11.0 tools
    /// Where the selected clip is on screen (its header's left, kept in
    /// the timeline), and the track row of the selected track.
    fn sel_anchor(&self, ctx: &Ctx) -> (Option<Anchor>, Option<Anchor>) {
        let g = self.geo(self.last_r.get(), ctx);
        let tl = g.tl();
        let keep = |x: f32, y: f32| {
            (
                x.clamp(tl.x + 4.0, (tl.right() - 40.0).max(tl.x + 4.0)),
                y.clamp(tl.y + 4.0, (tl.bottom() - 40.0).max(tl.y + 4.0)),
            )
        };
        let clip = ctx.ui.clips.iter().find_map(|id| {
            let (t, c) = ctx.project.find_clip(*id)?;
            let ti = ctx.project.track_index(t.id)?;
            let row = g.rows.iter().find(|r| r.kind == RowKind::Track(ti));
            let (x, y) = match row {
                Some(row) => {
                    let cr = self.clip_rect(&g, row, c, ctx.tm);
                    (cr.x + 12.0, cr.y + 14.0)
                }
                None => (tl.x + 40.0, tl.y + 20.0),
            };
            let (x, y) = keep(x, y);
            Some((c.id, x, y))
        });
        let track = ctx.ui.track.and_then(|id| {
            let ti = ctx.project.track_index(id)?;
            let y = g
                .rows
                .iter()
                .find(|r| r.kind == RowKind::Track(ti))
                .map(|r| r.y + 20.0)
                .unwrap_or(g.body.y + 20.0)
                .clamp(g.body.y + 4.0, (g.body.bottom() - 40.0).max(g.body.y + 4.0));
            Some((id, g.body.x + 40.0, y))
        });
        (clip, track)
    }

    /// Shift+F10 (and TOOLS > EDIT > MENU OF THE SELECTION): the selected
    /// clip's menu at the clip, else the selected track's at its header.
    pub fn context_menu(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        match self.sel_anchor(ctx) {
            (Some((id, x, y)), _) => {
                if let Some((_, c)) = ctx.project.find_clip(id) {
                    let c = (**c).clone();
                    self.open_clip_menu_at(&c, x, y, None, ctx, out);
                }
            }
            (None, Some((id, x, y))) => {
                if let Some(t) = ctx.project.track(id).cloned() {
                    self.open_track_menu(&t, x, y, ctx, out);
                }
            }
            (None, None) => out.push(Action::Say("Select a clip or a track first".into())),
        }
    }

    /// A row of the selected clip's menu run from TOOLS or COMMANDS, as
    /// if picked in the clip's menu.
    pub fn pick_clip_act(&mut self, a: super::clipmenu::ClipAct, ctx: &Ctx, out: &mut Vec<Action>) {
        match self.sel_anchor(ctx).0 {
            Some((id, x, y)) => self.clip_pick(id, a, (x, y), ctx, out),
            None => out.push(Action::Say("Select a clip in Record first".into())),
        }
    }

    /// A row of the selected track's menu run from TOOLS or COMMANDS: the
    /// track menu opens at the header and takes the pick there (a row
    /// with a page shows the page).
    pub fn pick_track_item(
        &mut self,
        it: super::trackmenu::Item,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let Some((id, x, y)) = self.sel_anchor(ctx).1 else {
            out.push(Action::Say("Select a track first".into()));
            return;
        };
        let Some(t) = ctx.project.track(id).cloned() else {
            return;
        };
        self.open_track_menu(&t, x, y, ctx, out);
        if let Some(mut tm) = self.track_menu.take() {
            let o = tm.choose_item(it);
            self.track_menu_out(tm, o, ctx, out);
        }
    }

    /// The zoom group at the right end of the ruler (1.11.0 tools, for
    /// laptops without a wheel, `zoomgroup`): zoom out, zoom in, FIT, SEL,
    /// then every track shorter and taller. None when the ruler is narrow.
    fn zoom_group(&self, g: &Geo) -> Option<Vec<R>> {
        super::zoomgroup::layout(g.ruler, &super::zoomgroup::RECORD)
    }

    fn draw_zoom_group(&self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let Some(b) = self.zoom_group(g) else {
            return;
        };
        let hover = self
            .hover
            .and_then(|(x, y)| super::zoomgroup::hit(&b, x, y));
        super::zoomgroup::draw(c, g.ruler, &b, &super::zoomgroup::RECORD, ctx.pal, hover);
    }

    /// A zoom group button pressed: its action's key, as if typed.
    fn zoom_button(&mut self, i: usize, ctx: &Ctx, out: &mut Vec<Action>) {
        if let Some(k) = super::zoomgroup::RECORD
            .get(i)
            .and_then(super::zoomgroup::press)
        {
            <Self as View>::key(self, &k, ctx, out);
        }
        out.push(Action::Redraw);
    }

    fn zoom_tip(&self, g: &Geo, ctx: &Ctx, x: f32, y: f32) -> Option<(String, R)> {
        let b = self.zoom_group(g)?;
        let i = super::zoomgroup::hit(&b, x, y)?;
        let text = super::zoomgroup::tip(&ctx.ui.keys, &super::zoomgroup::RECORD[i]);
        Some((text, b[i]))
    }

    /// The track menu's rectangle while it is open (it stays on top).
    pub fn track_menu_rect(&self) -> Option<R> {
        self.track_menu.as_ref().map(|m| m.at)
    }

    /// The clip menu opened at beat `here` (SPLIT HERE); a selection in
    /// the clip puts its rows first.
    fn open_clip_menu_at(
        &mut self,
        clip: &Clip,
        x: f32,
        y: f32,
        here: Option<f64>,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        self.menu = None;
        self.track_menu = None;
        // A right click on another clip of a selection across clips opens
        // the selection's menu (its first clip's).
        let first = self
            .sel
            .filter(|s| s.clip != clip.id && self.sel_more.iter().any(|m| m.clip == clip.id))
            .and_then(|s| {
                ctx.project
                    .tracks
                    .iter()
                    .flat_map(|t| t.clips.iter())
                    .find(|c| c.id == s.clip)
                    .map(|c| (**c).clone())
            });
        let clip = first.as_ref().unwrap_or(clip);
        // The rows see the selection as it will be after this click.
        let mut ui = ctx.ui.clone();
        if !ui.clips.contains(&clip.id) {
            ui.clips = vec![clip.id];
        }
        let c2 = Ctx { ui: &ui, ..*ctx };
        let others = match self.sel {
            Some(s) if s.clip == clip.id => self.sels().len().saturating_sub(1),
            _ => 0,
        };
        let rows = super::clipmenu::rows_across(clip, &c2, here, self.sel, others);
        self.clip_menu = Some((
            clip.id,
            super::menu::Menu::open(rows, x + 2.0, y + 2.0, self.last_r.get()),
        ));
        out.push(Action::Redraw);
    }

    /// The clip menu's rectangles while it is open.
    pub fn clip_menu_rects(&self) -> Vec<R> {
        self.clip_menu
            .as_ref()
            .map(|(_, m)| m.rects())
            .unwrap_or_default()
    }

    /// What a click or key on the clip menu did.
    fn clip_menu_out(
        &mut self,
        clip: u32,
        cm: super::menu::Menu<super::clipmenu::ClipAct>,
        o: super::menu::Out<super::clipmenu::ClipAct>,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        use super::menu::Out;
        let a = match o {
            Out::Keep => {
                self.clip_menu = Some((clip, cm));
                out.push(Action::Redraw);
                return;
            }
            Out::Close => {
                out.push(Action::Redraw);
                return;
            }
            Out::Pick(a) => a,
        };
        self.clip_pick(clip, a, (cm.at.x, cm.at.y), ctx, out);
    }

    /// A row of the clip menu picked (the menu, TOOLS or COMMANDS) for
    /// `clip` (and the selection it is in); `_at`: where a menu that
    /// follows would open (1.19: EXPORT CLIP... opens the Export panel).
    fn clip_pick(
        &mut self,
        clip: u32,
        a: super::clipmenu::ClipAct,
        _at: (f32, f32),
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        use super::clipmenu::Local;
        // The pick works on the selection as the menu showed it.
        let mut ui = ctx.ui.clone();
        if !ui.clips.contains(&clip) {
            ui.clips = vec![clip];
        }
        let c2 = Ctx { ui: &ui, ..*ctx };
        use super::clipmenu::ClipAct as CA;
        let across = matches!(
            a,
            CA::Range(..) | CA::RangeCopy(..) | CA::RangeFx(..) | CA::RangeLoop(..)
        ) && self.sels().len() > 1;
        let local = if across {
            super::clipmenu::act_across(&a, &self.sels(), &c2, out)
        } else {
            super::clipmenu::act(&a, clip, &c2, out)
        };
        match local {
            Local::None => {}
            Local::Rename(id) => {
                if let Some((t, c)) = ctx.project.find_clip(id) {
                    let name = if c.name.is_empty() {
                        t.name.clone()
                    } else {
                        c.name.clone()
                    };
                    self.rename = Some((
                        Rename::Clip(id),
                        TextEdit::new(&name).with_max_len(40),
                        R::default(),
                    ));
                }
            }
            // 1.11.0 proj
            Local::RenameComp(id, i) => {
                if let Some((_, c)) = ctx.project.find_clip(id) {
                    self.rename = Some((
                        Rename::Comp(id, i),
                        TextEdit::new(&crate::comps::name(c, i)).with_max_len(40),
                        R::default(),
                    ));
                }
            }
            Local::CompLanes(t) => {
                if !self.comp_open.remove(&t) {
                    self.comp_open.insert(t);
                }
            }
            // 1.19 export: EXPORT CLIP... opens the Export panel on EACH
            // CLIP with the clips.
            Local::Export(_track, clips) => {
                super::panels::open_on_clips(clips);
            }
            Local::Color(ids, ci) => Self::apply_color(&ColorOf::Clips(ids), ci, ctx, out),
            Local::ClearSel => self.sel = None,
        }
        out.push(Action::Redraw);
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
            // 1.6.2 sizes: the track, or the selection it is in.
            Out::Pick(super::trackmenu::Pick::Item(super::trackmenu::Item::SizeTo(k))) => {
                let sz = crate::views::SIZES[(k as usize).min(3)];
                let sel = sizes::selected(
                    ctx.project,
                    ctx.ui.track,
                    &ctx.ui.tracks,
                    &ctx.ui.clips,
                    !ctx.status.groups_off,
                );
                let ids = if sel.contains(&tm.track) {
                    sel
                } else {
                    // 1.6.2: a folder takes its tracks along.
                    sizes::with_subtrees(ctx.project, &[tm.track])
                };
                if let Some(op) = sizes::set(ctx.project, &ids, sz.height()) {
                    self.focus_prev = None;
                    let s = self.scroll_y;
                    self.glide_heights(&op, s, ctx);
                    out.push(Action::Op(op));
                }
            }
            Out::Pick(p) => {
                if let Some(t) = ctx.project.track(tm.track) {
                    if super::trackmenu::act(t, ctx.project, &ctx.ui.picked(), p, out) {
                        self.start_rename(t.id, ctx);
                    }
                }
            }
        }
        out.push(Action::Redraw);
    }

    /// Rename track `id` in its header.
    pub fn start_rename(&mut self, id: u32, ctx: &Ctx) {
        if let Some(t) = ctx.project.track(id) {
            self.rename = Some((Rename::Track(id), track_field(&t.name), R::default()));
        }
    }

    /// A menu of `items` at (x, y), `w` wide.
    fn open_menu(
        &mut self,
        items: Vec<(String, MenuAct)>,
        at: (f32, f32, f32),
        out: &mut Vec<Action>,
    ) {
        let (x, y, w) = at;
        let r = self.last_r.get();
        let h = (items.len() as f32 * 20.0 + 8.0).min(r.h - 20.0);
        self.menu = Some(Menu {
            track: 0,
            items,
            at: R::new(x.min(r.right() - w - 10.0), y.min(r.bottom() - h), w, h),
            scroll: 0,
            hover: None,
        });
        out.push(Action::Redraw);
    }

    // 1.6.2 snap
    /// The time range of a Ctrl+drag from `a` to `b`: snapped beats and
    /// the tracks of the rows it crosses (None: too small).
    fn time_range_of(
        &self,
        g: &Geo,
        a: (f32, f32),
        b: (f32, f32),
        ctx: &Ctx,
    ) -> Option<(f64, f64, Vec<u32>)> {
        if (a.0 - b.0).abs() < 4.0 {
            return None;
        }
        let free = ctx.project.free_time();
        let b0 = snap(self.beat_of(g, a.0.min(b.0)).max(0.0), ctx, free);
        let b1 = snap(self.beat_of(g, a.0.max(b.0)).max(0.0), ctx, free);
        if b1 - b0 < 1e-6 {
            return None;
        }
        let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
        let mut tracks: Vec<u32> = Vec::new();
        for row in &g.rows {
            if row.y + row.h <= y0 || row.y > y1 {
                continue;
            }
            let ti = match row.kind {
                RowKind::Track(i) | RowKind::Lane(i, _) | RowKind::AddLane(i) => i,
                RowKind::Hidden(_) => continue,
            };
            if let Some(t) = ctx.project.tracks.get(ti) {
                if !tracks.contains(&t.id) && !matches!(t.kind, TrackKind::Vca | TrackKind::Bus) {
                    tracks.push(t.id);
                }
            }
        }
        (!tracks.is_empty()).then_some((b0, b1, tracks))
    }

    /// Whether (x, y) is inside the time range.
    fn in_trange(&self, g: &Geo, x: f32, y: f32, ctx: &Ctx) -> bool {
        // 1.19 editx: any of the razor ranges.
        self.all_ranges()
            .iter()
            .any(|r| self.in_range(g, x, y, (r.0, r.1, &r.2), ctx))
    }

    fn in_range(&self, g: &Geo, x: f32, y: f32, r: (f64, f64, &[u32]), ctx: &Ctx) -> bool {
        let (b0, b1, tracks) = (&r.0, &r.1, r.2);
        let b = self.beat_of(g, x);
        if b < *b0 || b > *b1 {
            return false;
        }
        g.rows.iter().any(|row| {
            let ti = match row.kind {
                RowKind::Track(i) | RowKind::Lane(i, _) | RowKind::AddLane(i) => i,
                RowKind::Hidden(_) => return false,
            };
            y >= row.y
                && y < row.y + row.h
                && ctx
                    .project
                    .tracks
                    .get(ti)
                    .is_some_and(|t| tracks.contains(&t.id))
        })
    }

    fn draw_trange(&self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let pal = ctx.pal;
        // While drawing: the rectangle as dragged (with the ranges kept
        // by Ctrl+Shift).
        if let Some(Drag::TimeRange { x0, y0, x1, y1 }) = &self.drag {
            let r = R::new(
                x0.min(*x1),
                y0.min(*y1),
                (x1 - x0).abs(),
                (y1 - y0).abs().max(2.0),
            );
            c.rect(r, pal.accent, 0.16);
            c.rect(R::new(r.x, r.y, 1.0, r.h), pal.accent, 0.9);
            c.rect(R::new(r.right() - 1.0, r.y, 1.0, r.h), pal.accent, 0.9);
        }
        // 1.19 editx: every razor range; dragged, where it lands.
        let d = self.razor_drag_by(g, ctx);
        for (b0, b1, tracks) in self.all_ranges() {
            self.draw_razor_range(c, g, ctx, (b0 + d, b1 + d, &tracks));
        }
    }

    fn draw_razor_range(&self, c: &mut Canvas, g: &Geo, ctx: &Ctx, r: (f64, f64, &[u32])) {
        let pal = ctx.pal;
        let tl = g.tl();
        let (b0, b1, tracks) = (&r.0, &r.1, r.2);
        let (xa, xb) = (
            self.x_of(g, *b0).max(tl.x),
            self.x_of(g, *b1).min(tl.right()),
        );
        if xb <= xa {
            return;
        }
        for row in &g.rows {
            let ti = match row.kind {
                RowKind::Track(i) | RowKind::Lane(i, _) | RowKind::AddLane(i) => i,
                RowKind::Hidden(_) => continue,
            };
            if !ctx
                .project
                .tracks
                .get(ti)
                .is_some_and(|t| tracks.contains(&t.id))
            {
                continue;
            }
            let y0 = row.y.max(tl.y);
            let y1 = (row.y + row.h).min(tl.bottom());
            if y1 <= y0 {
                continue;
            }
            let r = R::new(xa, y0, xb - xa, y1 - y0);
            c.rect(r, pal.accent, 0.14);
            c.rect(R::new(xa, y0, 1.0, r.h), pal.accent, 0.9);
            c.rect(R::new(xb - 1.0, y0, 1.0, r.h), pal.accent, 0.9);
        }
    }

    /// The time range's menu.
    fn open_range_menu(&mut self, x: f32, y: f32, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some((b0, b1, tracks)) = self.trange.clone() else {
            return;
        };
        // EXTEND: per track, the selected clip there, else its only clip
        // that reaches into or next to the range.
        let mut ext = Vec::new();
        for t in ctx.project.tracks.iter().filter(|t| tracks.contains(&t.id)) {
            let sel: Vec<&std::sync::Arc<Clip>> = t
                .clips
                .iter()
                .filter(|c| ctx.ui.clips.contains(&c.id))
                .collect();
            let pick = if sel.len() == 1 {
                Some(sel[0])
            } else {
                let near: Vec<_> = t
                    .clips
                    .iter()
                    .filter(|c| c.start < b1 && clip_end(c, ctx.tm) > b0)
                    .collect();
                (near.len() == 1).then(|| near[0])
            };
            if let Some(c) = pick {
                ext.push(ToEngine::Extend { clip: c.id, b0, b1 });
            }
        }
        // 1.19 editx: RAZOR: what is in the ranges (clips of any kind,
        // open automation) out, in one step.
        let mut items = vec![(
            "DELETE WHAT IS IN THE RANGE  (DELETE)".to_string(),
            MenuAct::Do(Op::Razor {
                ranges: self.razor_spans(),
                by: 0.0,
                copy: false,
            }),
        )];
        items.push((
            "GLUE TO RANGE".to_string(),
            MenuAct::Send(ToEngine::Glue {
                ids: Vec::new(),
                range: Some((b0, b1, tracks.clone())),
            }),
        ));
        if !ext.is_empty() {
            items.push(("EXTEND CLIP TO RANGE".to_string(), MenuAct::SendAll(ext)));
        }
        items.push((
            "LOOP THE RANGE".to_string(),
            MenuAct::Do(Op::SetLoop {
                range: Range {
                    on: true,
                    start: b0,
                    end: b1,
                },
            }),
        ));
        items.push(("CLEAR THE RANGE".to_string(), MenuAct::ClearRange));
        self.open_menu(items, (x, y, 200.0), out);
    }

    // 1.6.5 io
    /// Track `t`'s IN menu at (x, y): each shown input (a named one with
    /// its name, a stereo pair as one row), the one in use first marked;
    /// none on a device without inputs (the hint says why).
    fn open_input_menu(&mut self, t: &Track, x: f32, y: f32, _ctx: &Ctx, out: &mut Vec<Action>) {
        let entries = input_entries(ctx_inputs(_ctx));
        if entries.is_empty() {
            out.push(Action::Say(crate::devices::NO_INPUTS_HINT.into()));
            return;
        }
        let id = t.id;
        let set = |chans: &[u16], name: &str| {
            MenuAct::Do(Op::SetTrack {
                id,
                field: TrackField::Input(crate::model::Input {
                    audio: chans.to_vec(),
                    name: (!name.is_empty()).then(|| name.to_string()),
                }),
            })
        };
        let mut items: Vec<(String, MenuAct)> = Vec::new();
        // A track on a hidden channel still shows where it is.
        if !entries.iter().any(|e| e.chans == t.input.audio) && !t.input.audio.is_empty() {
            let name = t.input.name.clone().unwrap_or_default();
            items.push((
                format!("> {}  (HIDDEN)", input_label(&t.input.audio)),
                set(&t.input.audio, &name),
            ));
        }
        for e in &entries {
            let mark = if e.chans == t.input.audio { "> " } else { "" };
            items.push((format!("{mark}{}", e.label), set(&e.chans, &e.name)));
        }
        let r = self.last_r.get();
        let h = (items.len() as f32 * 20.0 + 8.0).min(r.h - 20.0);
        self.menu = Some(Menu {
            track: id,
            items,
            at: R::new(x.min(r.right() - 230.0), y.min(r.bottom() - h), 220.0, h),
            scroll: 0,
            hover: None,
        });
        out.push(Action::Say(
            "IN: the channels this track records. Name them in Settings, I/O".into(),
        ));
        out.push(Action::Redraw);
    }

    /// The palette as a menu at (x, y).
    /// The clip effects menu for `ids` (each effect makes a new take).
    fn open_fx_menu(&mut self, ids: Vec<u32>, x: f32, y: f32, ctx: &Ctx, out: &mut Vec<Action>) {
        let mut items: Vec<(String, MenuAct)> = crate::clipfx::ClipFx::menu()
            .into_iter()
            .map(|fx| (fx.name().to_uppercase(), MenuAct::ClipFx(ids.clone(), fx)))
            .collect();
        // 1.10.0 texture: the effects with a dialog (for the first clip,
        // APPLY does it on all); a MIDI clip gets VARISPEED only.
        if let Some(first) = ids.first().copied() {
            let audio = ctx
                .project
                .find_clip(first)
                .is_some_and(|(_, c)| matches!(c.data, ClipData::Audio { .. }));
            for t in super::cliptools::texture::TOOLS {
                if audio || t == super::cliptools::Tool::Varispeed {
                    items.push((
                        format!("{}...", t.name()),
                        MenuAct::FxTool(first, ids[1..].to_vec(), t),
                    ));
                }
            }
        }
        let r = self.last_r.get();
        let h = (items.len() as f32 * 20.0 + 8.0).min(r.h - 20.0);
        self.menu = Some(Menu {
            track: 0,
            items,
            at: R::new(x.min(r.right() - 180.0), y.min(r.bottom() - h), 170.0, h),
            scroll: 0,
            hover: None,
        });
        out.push(Action::Say(
            "Clip effects: each one renders a new take (T switches takes back)".into(),
        ));
        out.push(Action::Redraw);
    }

    fn open_color_menu(&mut self, of: ColorOf, x: f32, y: f32, out: &mut Vec<Action>) {
        let track = 0;
        let items = color_items(of);
        let r = self.last_r.get();
        let h = (items.len() as f32 * 20.0 + 8.0).min(r.h - 20.0);
        self.menu = Some(Menu {
            track,
            items,
            at: R::new(x.min(r.right() - 160.0), y.min(r.bottom() - h), 150.0, h),
            scroll: 0,
            hover: None,
        });
        out.push(Action::Redraw);
    }

    fn apply_color(of: &ColorOf, ci: u8, ctx: &Ctx, out: &mut Vec<Action>) {
        let p = ctx.project;
        match of {
            ColorOf::Part(_) | ColorOf::Song(_) if ci == NO_COLOR => {}
            ColorOf::Song(id) => {
                let mut songs = p.songs.clone();
                for q in songs.iter_mut().filter(|q| q.id == *id) {
                    q.color = ci;
                }
                out.push(Action::Op(Op::SetSongs { songs }));
            }
            ColorOf::Clips(ids) => {
                let ops: Vec<Op> = p
                    .tracks
                    .iter()
                    .flat_map(|t| t.clips.iter())
                    .filter(|c| ids.contains(&c.id))
                    .map(|c| {
                        let mut n = (**c).clone();
                        n.color = (ci != NO_COLOR).then_some(ci);
                        Op::SetClip { clip: n }
                    })
                    .collect();
                if ops.len() == 1 {
                    out.extend(ops.into_iter().map(Action::Op));
                } else if !ops.is_empty() {
                    out.push(Action::Op(Op::Batch { ops }));
                }
            }
            ColorOf::Marker(id) => {
                let mut markers = p.markers.clone();
                for m in markers.iter_mut().filter(|m| m.id == *id) {
                    m.color = (ci != NO_COLOR).then_some(ci);
                }
                out.push(Action::Op(Op::SetMarkers { markers }));
            }
            ColorOf::Part(id) => {
                let mut parts = p.parts.clone();
                for q in parts.iter_mut().filter(|q| q.id == *id) {
                    q.color = ci;
                }
                out.push(Action::Op(Op::SetParts { parts }));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        g: &Geo,
        ctx: &Ctx,
        free: bool,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        // A field being renamed: a click elsewhere ends it.
        if let Some((_, ed, rr)) = &mut self.rename {
            if rr.contains(x, y) {
                ed.press(x, m.mods.shift, double);
                out.push(Action::Redraw);
                return true;
            }
            // A lyric line is kept when the click goes elsewhere.
            if let Some((what, ed, _)) = &self.rename {
                if let Some(op) = lyric_rename(what, ed.text().trim(), ctx) {
                    out.push(Action::Op(op));
                }
            }
            self.rename = None;
            out.push(Action::Redraw);
        }
        // A right click outside an open menu closes it and opens the menu
        // of what is under the mouse (as desktop menus do).
        let reopen = button == 3
            && (self
                .track_menu
                .as_ref()
                .is_some_and(|m| !m.at.contains(x, y))
                || self
                    .clip_menu
                    .as_ref()
                    .is_some_and(|(_, m)| !m.contains(x, y))
                || self.menu.as_ref().is_some_and(|m| !m.at.contains(x, y)));
        if reopen {
            self.track_menu = None;
            self.clip_menu = None;
            self.menu = None;
            out.push(Action::Redraw);
        }
        // The track menu.
        if let Some(mut tm) = self.track_menu.take() {
            let o = tm.click(x, y);
            self.track_menu_out(tm, o, ctx, out);
            return true;
        }
        // The clip menu.
        if let Some((clip, mut cm)) = self.clip_menu.take() {
            let o = cm.click(x, y);
            self.clip_menu_out(clip, cm, o, ctx, out);
            return true;
        }
        // The target menu.
        if let Some(menu) = self.menu.take() {
            if menu.at.contains(x, y) {
                if let Some(i) = menu.hover {
                    if let Some((_, MenuAct::NewClip(start, len))) = menu.items.get(i) {
                        new_clip(menu.track, *start, *len, out);
                    } else if let Some((_, MenuAct::ClipFx(ids, fx))) = menu.items.get(i) {
                        for id in ids {
                            out.push(Action::Send(ToEngine::ClipFx { clip: *id, fx: *fx }));
                        }
                    } else if let Some((_, MenuAct::FxTool(clip, also, t))) = menu.items.get(i) {
                        super::cliptools::open_for(*clip, *t, also.clone());
                        out.push(Action::Redraw);
                    } else if let Some((_, MenuAct::Color(of, ci))) = menu.items.get(i) {
                        Self::apply_color(of, *ci, ctx, out);
                    } else if let Some((_, act)) = menu.items.get(i).filter(|it| {
                        matches!(
                            it.1,
                            MenuAct::PartSnap(_) | MenuAct::PartClear(_) | MenuAct::PartMorph(..)
                        )
                    }) {
                        part_menu_act(act, ctx, out);
                    } else if let Some((_, MenuAct::LyricEdit(id))) = menu.items.get(i) {
                        self.edit_lyric(*id, ctx);
                    } else if let Some((_, MenuAct::LyricNew(b, kind))) = menu.items.get(i) {
                        self.rename = Some((
                            Rename::NewLyric(*b, *kind),
                            TextEdit::new("").with_max_len(4000),
                            R::default(),
                        ));
                    } else if let Some((_, MenuAct::Do(op))) = menu.items.get(i) {
                        // 1.19 editx: a razor edit uses its ranges up.
                        if matches!(op, Op::Razor { .. }) {
                            self.trange = None;
                            self.trange_more.clear();
                        }
                        out.push(Action::Op(op.clone()));
                    } else if let Some((_, MenuAct::Send(m))) = menu.items.get(i) {
                        out.push(Action::Send(m.clone()));
                        if matches!(m, ToEngine::Glue { .. }) {
                            self.trange = None;
                        }
                    } else if let Some((_, MenuAct::SendAll(ms))) = menu.items.get(i) {
                        out.extend(ms.iter().cloned().map(Action::Send));
                        self.trange = None;
                    } else if let Some((_, MenuAct::ClearRange)) = menu.items.get(i) {
                        self.trange = None;
                        self.trange_more.clear();
                    } else if let Some((_, MenuAct::Stack(act))) = menu.items.get(i) {
                        let act = act.clone();
                        self.stack_act(&act, (menu.at.x, menu.at.y), ctx, out);
                    } else if let Some((_, MenuAct::SongEdit(id, what))) = menu.items.get(i) {
                        let (id, what) = (*id, *what);
                        self.song_menu_act(id, what, ctx, out);
                    } else if let Some((_, MenuAct::Size(act))) = menu.items.get(i) {
                        let act = act.clone();
                        self.size_act(&act, ctx, out);
                    } else if let Some((_, act)) = menu.items.get(i).filter(|it| {
                        matches!(
                            it.1,
                            MenuAct::NewTrack(_)
                                | MenuAct::FromTemplate
                                | MenuAct::NewBass
                                | MenuAct::PasteStrip
                                | MenuAct::FromStrip
                        )
                    }) {
                        let act = act.clone();
                        self.empty_act(&act, ctx, out);
                    } else if let Some((_, MenuAct::RulerTime)) = menu.items.get(i) {
                        self.ruler_time = !self.ruler_time;
                    } else if let Some((_, MenuAct::TimeRow)) = menu.items.get(i) {
                        out.push(Action::Ui(UiChange::TimeRow(!ctx.ui.time_row)));
                    } else if let Some((_, MenuAct::LaneDo(tg, act))) = menu.items.get(i) {
                        let (tg, act) = (tg.clone(), act.clone());
                        self.lane_act(menu.track, &tg, act, (menu.at.x, menu.at.y), ctx, out);
                    } else if let Some((_, MenuAct::Lane(tg))) = menu.items.get(i) {
                        // 1.12.0 auto: a new lane starts where the control
                        // is now (adding a lane never changes the sound).
                        let v = ctx
                            .project
                            .track(menu.track)
                            .map(|t| super::autolanes::value_now(t, tg, ctx.project))
                            .unwrap_or(0.0);
                        out.push(Action::Op(Op::SetLane {
                            track: menu.track,
                            lane: Lane {
                                target: tg.clone(),
                                points: vec![(snap(ctx.status.beat, ctx, free), v)],
                                on: true,
                            },
                        }));
                    }
                }
            }
            out.push(Action::Redraw);
            return true;
        }
        // 1.11.0 tools: the zoom group at the ruler's right end.
        if let Some(i) = self
            .zoom_group(g)
            .and_then(|b| super::zoomgroup::hit(&b, x, y))
        {
            self.zoom_button(i, ctx, out);
            return true;
        }
        // Toolbar.
        if g.tool.contains(x, y) {
            // 1.6.2 sizes: SIZE (a click: the menu; right click: one step
            // smaller, Shift: bigger) and FOCUS.
            if let Some((sr, fr)) = self.size_chips(g) {
                if sr.contains(x, y) {
                    if button == 3 {
                        let act = SizeAct::Step {
                            up: false,
                            selected: false,
                        };
                        self.size_act(&act, ctx, out);
                    } else {
                        self.open_size_menu(sr, ctx, out);
                    }
                    return true;
                }
                if fr.contains(x, y) {
                    self.size_act(&SizeAct::Focus, ctx, out);
                    return true;
                }
            }
            // 1.19 editx: RIPPLE OFF, TRACK, ALL (right click goes back).
            let rr = self.tool_layout(g)[6];
            if rr.contains(x, y) {
                let m = ctx.ui.ripple.step(button == 3);
                out.push(Action::Ui(UiChange::Ripple(m)));
                out.push(Action::Say(m.say().into()));
                return true;
            }
            let b = self.tool_buttons(g);
            if b[0].contains(x, y) {
                // 1.6.2 snap: GRID, BAR, FREE (right click goes back).
                let m = ctx.ui.snap_mode().step(button == 3);
                out.push(Action::Ui(UiChange::SnapMode(m)));
                out.push(Action::Say(snap_say(m).into()));
            } else if b[1].contains(x, y) {
                let (adapt, g) = grid_cycle(ctx.ui.adaptive, ctx.ui.grid, button == 3);
                if adapt != ctx.ui.adaptive {
                    out.push(Action::Ui(UiChange::Adaptive(adapt)));
                }
                out.push(Action::Ui(UiChange::Grid(g)));
                out.push(Action::Say(grid_say(adapt, g)));
            } else if b[2].contains(x, y) {
                // Off, touch, latch (right click goes back).
                let order = [AutoMode::Off, AutoMode::Touch, AutoMode::Latch];
                let i = order
                    .iter()
                    .position(|m| *m == ctx.status.auto_mode)
                    .unwrap_or(0);
                let n = if button == 3 {
                    (i + 2) % 3
                } else {
                    (i + 1) % 3
                };
                out.push(Action::Send(ToEngine::AutoMode { mode: order[n] }));
                out.push(Action::Say(
                    match order[n] {
                        AutoMode::Off => "Automation: plays back, nothing is written",
                        AutoMode::Touch => "Automation TOUCH: a control writes while you hold it",
                        AutoMode::Latch => {
                            "Automation LATCH: a control writes from its first move until stop"
                        }
                    }
                    .into(),
                ));
            } else if b[3].contains(x, y) {
                self.reqs.borrow_mut().push(Req::Open(PanelKind::NewTrack));
                out.push(Action::Redraw);
            }
            return true;
        }
        // 1.11.0 nav: the tracks' scroll bar (the thumb drags, the trough
        // pages).
        let vb = self.vbar(g);
        if vb.needed() && vb.at.grow(2.0).contains(x, y) {
            let by = y.clamp(vb.at.y, vb.at.bottom() - 0.01);
            if let Some((hit, pos)) = vb.press(vb.at.cx(), by) {
                self.scroll_y = pos as f32;
                if let super::scrollbar::Hit::Thumb { grab } = hit {
                    self.drag = Some(Drag::VBar { grab });
                }
            }
            out.push(Action::Redraw);
            return true;
        }
        // A part stays selected while the clicks are on parts.
        if !g.parts.contains(x, y) && !g.form.contains(x, y) && self.parts_ui.sel.take().is_some() {
            out.push(Action::Redraw);
        }
        // The song overview, the song's form and the tempo row
        // (record_stack.rs, songform.rs).
        if g.mini.contains(x, y) && button == 3 {
            self.form_row_menu(x, y, out);
            return true;
        }
        if g.mini.contains(x, y) {
            self.mini_down(double, g, ctx, x, out);
            return true;
        }
        if g.form.contains(x, y) {
            return self.form_down(m, button, double, g, ctx, out);
        }
        if g.tempo.contains(x, y) {
            return self.tempo_down(m, button, double, g, ctx, out);
        }
        // 1.5.1 clock: the TIME row: a click goes to that time (a drag
        // follows the mouse), a right click hides the row.
        if g.time.contains(x, y) {
            if button == 3 {
                self.open_menu(
                    vec![(
                        "HIDE THE TIME ROW  (CTRL+ALT+T)".to_string(),
                        MenuAct::TimeRow,
                    )],
                    (x, y, 240.0),
                    out,
                );
            } else {
                out.push(Action::Send(ToEngine::Transport {
                    cmd: TransportCmd::Locate {
                        beat: self.beat_of(g, x).max(0.0),
                    },
                }));
                self.drag = Some(Drag::Locate);
            }
            return true;
        }
        // Ruler.
        if g.ruler.contains(x, y) {
            let beat = self.beat_of(g, x).max(0.0);
            let sb = snap(beat, ctx, free);
            // A marker flag?
            let mk = ctx.project.markers.iter().find(|mk| {
                let mx = self.x_of(g, mk.beat);
                x >= mx - 2.0 && x <= mx + 9.0 && y >= g.ruler.bottom() - 11.0
            });
            if let Some(mk) = mk {
                if button == 3 && m.mods.ctrl {
                    self.open_color_menu(ColorOf::Marker(mk.id), x, y, out);
                } else if button == 3 {
                    let markers: Vec<Marker> = ctx
                        .project
                        .markers
                        .iter()
                        .filter(|q| q.id != mk.id)
                        .cloned()
                        .collect();
                    out.push(Action::Op(Op::SetMarkers { markers }));
                } else if double {
                    self.rename = Some((
                        Rename::Marker(mk.id),
                        TextEdit::new(&mk.name).with_max_len(40),
                        R::default(),
                    ));
                    out.push(Action::Redraw);
                } else {
                    self.drag = Some(Drag::Marker {
                        id: mk.id,
                        beat: mk.beat,
                    });
                }
                return true;
            }
            if double {
                let mut markers = ctx.project.markers.clone();
                let id = ctx.project.next_id + 1000 + markers.len() as u32;
                markers.push(Marker {
                    color: None,
                    id,
                    name: format!("M{}", markers.len() + 1),
                    beat: sb,
                });
                markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
                out.push(Action::Op(Op::SetMarkers { markers }));
                return true;
            }
            // 1.5.0 recmode: the punch range's edges drag.
            if button == 1 && !m.mods.ctrl && !m.mods.alt && !double {
                if let Some(inn) = self.punch_edge_at(g, ctx, x) {
                    let p = ctx.project.punch;
                    self.drag = Some(Drag::PunchEdge {
                        inn,
                        beat: if inn { p.start } else { p.end },
                    });
                    return true;
                }
            }
            if m.mods.ctrl || m.mods.alt || y < g.ruler.y + 7.0 {
                self.drag = Some(Drag::Loop {
                    a: sb,
                    b: sb,
                    punch: m.mods.alt,
                });
                return true;
            }
            if button == 3 {
                let (bar, len) = crate::arrange::bars_at(ctx.project, beat, 1);
                let (_, len4) = crate::arrange::bars_at(ctx.project, beat, 4);
                let n = ctx.tm.bar_of(bar).0 + 1;
                let mut items = vec![
                    (
                        if self.ruler_time {
                            "SHOW BARS"
                        } else {
                            "SHOW TIME"
                        }
                        .to_string(),
                        MenuAct::RulerTime,
                    ),
                    // 1.5.1 clock
                    (
                        if ctx.ui.time_row {
                            "HIDE THE TIME ROW  (CTRL+ALT+T)"
                        } else {
                            "SHOW THE TIME ROW  (CTRL+ALT+T)"
                        }
                        .to_string(),
                        MenuAct::TimeRow,
                    ),
                    (
                        format!("INSERT 1 BAR BEFORE BAR {n}"),
                        MenuAct::Do(Op::InsertTime { at: bar, len }),
                    ),
                    (
                        format!("INSERT 4 BARS BEFORE BAR {n}"),
                        MenuAct::Do(Op::InsertTime { at: bar, len: len4 }),
                    ),
                    (
                        format!("DELETE BAR {n}"),
                        MenuAct::Do(Op::DeleteTime {
                            start: bar,
                            end: bar + len,
                        }),
                    ),
                    (
                        format!("COPY BAR {n} AFTER ITSELF"),
                        MenuAct::Do(Op::CopyTime {
                            start: bar,
                            end: bar + len,
                            to: bar + len,
                        }),
                    ),
                ];
                // 1.5.0 tempo: tempo and signature changes from the ruler.
                if !free {
                    items.splice(1..1, stack::add_items(ctx.tm, bar, false));
                }
                items.extend(self.punch_menu(ctx));
                self.open_menu(items, (x, y, 260.0), out);
                return true;
            }
            out.push(Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Locate { beat: sb },
            }));
            self.drag = Some(Drag::Locate);
            return true;
        }
        // The SONGS row.
        if g.songs.contains(x, y) {
            return self.songs_down(m, button, double, g, ctx, free, out);
        }
        // The LYRICS & CHORDS lane.
        if g.lyrics.contains(x, y) {
            return self.lyrics_down(m, button, double, g, ctx, free, out);
        }
        // Parts lane: a part is a section of the song (record_stack.rs).
        if g.parts.contains(x, y) {
            let beat = self.beat_of(g, x).max(0.0);
            let hit = ctx.project.parts.iter().find(|p| {
                let (x0, x1) = (self.x_of(g, p.start), self.x_of(g, p.end));
                x >= x0 && x < x1
            });
            match hit {
                Some(p) => {
                    self.part_pick(p.id, ctx, out);
                    let (x0, x1) = (self.x_of(g, p.start), self.x_of(g, p.end));
                    let pr = self.part_rect(g, p);
                    if button == 3 && m.mods.ctrl {
                        self.open_color_menu(ColorOf::Part(p.id), x, y, out);
                        return true;
                    }
                    if button == 3 {
                        let items = self.part_menu(p, ctx);
                        self.open_menu(items, (x, y, 310.0), out);
                    } else if self.part_loop_rect(pr, p).is_some_and(|l| l.contains(x, y)) {
                        self.stack_act(&StackAct::PartLoop(p.id), (x, y), ctx, out);
                    } else if p.hold && x > x1 - 17.0 && x1 - x0 > 30.0 || (!p.hold && m.mods.shift)
                    {
                        let mut parts = ctx.project.parts.clone();
                        if let Some(q) = parts.iter_mut().find(|q| q.id == p.id) {
                            q.hold = !q.hold;
                        }
                        out.push(Action::Op(Op::SetParts { parts }));
                    } else if double {
                        self.rename = Some((
                            Rename::Part(p.id),
                            TextEdit::new(&p.name).with_max_len(24),
                            R::default(),
                        ));
                        out.push(Action::Redraw);
                    } else if x - x0 < 6.0 || x1 - x < 6.0 || m.mods.ctrl {
                        // An edge: resize the part; Ctrl: move only the part.
                        let mode = if m.mods.ctrl {
                            0
                        } else if x - x0 < 6.0 {
                            1
                        } else {
                            2
                        };
                        self.drag = Some(Drag::Part {
                            id: p.id,
                            mode,
                            d: 0.0,
                            grab: beat,
                        });
                    } else {
                        // The middle: the section with its music.
                        self.drag = Some(Drag::Section {
                            id: p.id,
                            x0: x,
                            x,
                            to: None,
                            copy: m.mods.alt,
                        });
                    }
                }
                None if double => {
                    self.stack_act(&StackAct::NewPart(beat, "PART"), (x, y), ctx, out);
                }
                None if button == 3 => {
                    let tm = ctx.tm;
                    let bar = if free {
                        beat.floor()
                    } else {
                        tm.bar_start(tm.bar_of(beat).0)
                    };
                    let n = tm.bar_of(bar).0 + 1;
                    let mut items: Vec<(String, MenuAct)> = stack::PART_NAMES
                        .iter()
                        .map(|name| {
                            (
                                format!(
                                    "NEW PART AT BAR {n}: {}",
                                    stack::quick_name(&ctx.project.parts, name, None)
                                ),
                                MenuAct::Stack(StackAct::NewPart(bar, name)),
                            )
                        })
                        .collect();
                    self.paste_items(bar, ctx, &mut items);
                    self.open_menu(items, (x, y, 260.0), out);
                }
                None => {}
            }
            return true;
        }
        if !g.body.contains(x, y) {
            return false;
        }
        let row = g.rows.iter().find(|r| y >= r.y && y < r.y + r.h).copied();
        // Headers.
        // 1.6.6 tracks: the empty room below the last track.
        let below = y >= g.rows.last().map(|r| r.y + r.h).unwrap_or(g.body.y);
        if row.is_none() && below && self.empty_down(m, button, double, ctx, out) {
            return true;
        }
        if x < g.body.x + g.hw {
            let Some(row) = row else {
                out.push(Action::SelectTrack(None));
                return true;
            };
            if !matches!(row.kind, RowKind::Lane(..)) {
                self.lane_arm = None;
            }
            return self.header_down(m, button, double, g, &row, ctx, out);
        }
        // 1.12.0 auto: a click anywhere else keeps the lane (REMOVE? goes).
        self.lane_arm = None;
        // 1.19 editx: RAZOR ranges (drag them, Ctrl+Shift+drag adds one,
        // Ctrl+drag over MIDI makes one).
        if self.ex_down(m, button, double, g, row.as_ref(), ctx, out) {
            return true;
        }
        // Timeline.
        match row.map(|r| r.kind) {
            Some(RowKind::Lane(ti, li)) => {
                let row = row.unwrap_or(Row {
                    kind: RowKind::Lane(ti, li),
                    y,
                    h: LANE,
                    indent: 0.0,
                });
                return self.lane_down(m, double, g, &row, ti, li, ctx, free, out);
            }
            // 1.6.2 folders: the hidden tracks' row shows them.
            Some(RowKind::Hidden(_)) => {
                if let Some(r) = row {
                    return self.header_down(m, button, double, g, &r, ctx, out);
                }
                return true;
            }
            Some(RowKind::AddLane(_)) | None => {
                if button == 1 {
                    self.drag = Some(Drag::Band {
                        x0: x,
                        y0: y,
                        x1: x,
                        y1: y,
                    });
                    if !m.mods.shift {
                        out.push(Action::SelectClips(Vec::new()));
                    }
                }
                return true;
            }
            Some(RowKind::Track(_)) => {}
        }
        if button == 2 {
            self.drag = Some(Drag::Scroll {
                x0: x,
                y0: y,
                sx: self.scroll_x,
                sy: self.scroll_y,
            });
            return true;
        }
        // The end of an overlap crossfade: drag it for the length
        // (double-click: the whole overlap again).
        if let (1, false, false, Some(row)) = (button, m.mods.ctrl, m.mods.alt, row) {
            if let Some(hit) = self.xfade_hit(g, &row, x, y, ctx) {
                if double {
                    self.set_xfade(hit.clip, None, ctx, out);
                    out.push(Action::Say("crossfade: the whole overlap".into()));
                } else {
                    self.drag = Some(Drag::XFade {
                        clip: hit.clip,
                        x0: hit.r.x,
                        ppf: hit.ppf,
                        max: hit.max,
                        len: ctx
                            .project
                            .find_clip(hit.clip)
                            .and_then(|(_, c)| match &c.data {
                                ClipData::Audio { ext, .. } => ext.xfade,
                                _ => None,
                            }),
                    });
                    out.push(Action::Redraw);
                }
                return true;
            }
        }
        match self.clip_at(g, x, y, ctx) {
            Some((ti, clip, cr)) => {
                let t = &ctx.project.tracks[ti];
                if ctx.ui.track != Some(t.id) {
                    out.push(Action::SelectTrack(Some(t.id)));
                }
                // The gain envelope (1.4.1): drag a point, double-click
                // takes it away, Shift+click on the line adds one.
                if button == 1 && !m.mods.ctrl && !m.mods.alt {
                    use super::cliptools::{env_point_added, rec_env_hit, EnvHit};
                    match rec_env_hit(cr, clip, x, y) {
                        Some(EnvHit::Point(i)) if double => {
                            let mut n = (**clip).clone();
                            if let ClipData::Audio { ext, .. } = &mut n.data {
                                ext.env.remove(i);
                            }
                            out.push(Action::Op(Op::SetClip { clip: n }));
                            out.push(Action::Say("envelope point taken away".into()));
                            return true;
                        }
                        Some(EnvHit::Point(i)) => {
                            self.drag = Some(Drag::Env {
                                cr,
                                i,
                                base: Box::new((**clip).clone()),
                                cur: Box::new((**clip).clone()),
                            });
                            return true;
                        }
                        Some(EnvHit::Line(f)) if m.mods.shift => {
                            let (n, i) = env_point_added(clip, f);
                            self.drag = Some(Drag::Env {
                                cr,
                                i,
                                base: Box::new((**clip).clone()),
                                cur: Box::new(n),
                            });
                            out.push(Action::Redraw);
                            return true;
                        }
                        _ => {}
                    }
                }
                if double {
                    out.push(Action::SelectClips(vec![clip.id]));
                    out.push(Action::EditClip(Some(clip.id)));
                    return true;
                }
                if button == 3 && m.mods.ctrl {
                    let mut ids = ctx.ui.clips.clone();
                    if !ids.contains(&clip.id) {
                        ids = vec![clip.id];
                    }
                    self.open_color_menu(ColorOf::Clips(ids), x, y, out);
                    return true;
                }
                if button == 3 && m.mods.alt {
                    let mut ids = ctx.ui.clips.clone();
                    if !ids.contains(&clip.id) {
                        ids = vec![clip.id];
                    }
                    // 1.10.0 texture: the clip clicked first (its dialog).
                    ids.retain(|i| *i != clip.id);
                    ids.insert(0, clip.id);
                    self.open_fx_menu(ids, x, y, ctx, out);
                    return true;
                }
                // A comp boundary's crossfade: drag it (or its edges),
                // right click for its length and shape.
                if let Some((idx, mode, side)) = self.xf_hit(t, cr, clip, x, y, ctx) {
                    let at = clip.comp[idx].0;
                    let (ms, curve) = crate::comp::xf_of(clip, at);
                    if button == 3 {
                        self.menu = None;
                        self.track_menu = None;
                        let rows = super::clipmenu::xf_rows(at, ms, curve);
                        self.clip_menu = Some((
                            clip.id,
                            super::menu::Menu::titled(
                                &format!("CROSSFADE {ms:.0} MS"),
                                rows,
                                x + 2.0,
                                y + 2.0,
                                self.last_r.get(),
                            ),
                        ));
                        out.push(Action::Redraw);
                        return true;
                    }
                    if button == 1 {
                        self.drag = Some(Drag::Xf {
                            clip: clip.id,
                            idx,
                            mode,
                            side,
                            x0: x,
                            at0: at,
                            ms0: ms,
                            at,
                            ms,
                        });
                        out.push(Action::Say(if mode == 0 {
                            "drag the comp boundary; its crossfade moves along".into()
                        } else {
                            "drag the crossfade's edge: 5 to 200 ms".into()
                        }));
                        return true;
                    }
                }
                // 1.5.2 lyrics: right click on a comp lane under a lyric
                // line: that line from a take.
                if self.comp_view(t, clip)
                    && button == 3
                    && !m.mods.alt
                    && !m.mods.ctrl
                    && y > cr.y + 16.0
                {
                    let u = Self::comp_units(clip, self.beat_of(g, x), ctx);
                    let spans = crate::lyricsync::line_spans(&ctx.project.lyrics, clip, ctx.tm);
                    if let Some(l) = spans.iter().find(|l| u >= l.a && u < l.b) {
                        self.menu = None;
                        self.track_menu = None;
                        let rows = super::clipmenu::line_take_rows(clip, l);
                        self.clip_menu = Some((
                            clip.id,
                            super::menu::Menu::titled(
                                &super::clipmenu::line_label(l),
                                rows,
                                x + 2.0,
                                y + 2.0,
                                self.last_r.get(),
                            ),
                        ));
                        out.push(Action::Redraw);
                        return true;
                    }
                }
                if button == 3 {
                    // The clip menu (the selection when the clip is in
                    // it), anywhere on the clip.
                    if !ctx.ui.clips.contains(&clip.id) {
                        out.push(Action::SelectClips(vec![clip.id]));
                    }
                    let here = snap(self.beat_of(g, x), ctx, free);
                    self.open_clip_menu_at(clip, x, y, Some(here), ctx, out);
                    return true;
                }
                if button == 1 && !clip.is_midi() && m.mods.ctrl && y > cr.y + 15.0 {
                    let f =
                        crate::audioedit::frame_at(clip, self.beat_of(g, x), ctx.tm).max(0) as u64;
                    if m.mods.alt {
                        // Ctrl+Alt+drag: slip the contents inside the clip.
                        self.drag = Some(Drag::Slip {
                            clip: clip.id,
                            x0: x,
                            d: 0,
                        });
                    } else {
                        // Ctrl+drag: select a range of the audio.
                        let b = self.beat_of(g, x);
                        self.drag = Some(Drag::Range {
                            clip: clip.id,
                            f0: f,
                            f1: f,
                            b0: b,
                            b1: b,
                            y0: y,
                            y1: y,
                        });
                    }
                    if !ctx.ui.clips.contains(&clip.id) {
                        out.push(Action::SelectClips(vec![clip.id]));
                    }
                    return true;
                }
                if button == 1 && self.sel.is_some() {
                    self.sel = None;
                    out.push(Action::Redraw);
                }
                // 1.11.0 proj: the comp chip lists the comps.
                if self.comp_view(t, clip)
                    && comp_chip_fits(&head_layout(cr.w, true, false, true))
                    && self.comp_chip_rect(cr).contains(x, y)
                {
                    let rows = super::comps_ui::rows(clip, None, &ctx.ui.keys.label("cycle_comp"));
                    let m = super::menu::Menu::titled("COMPS", rows, x, y, self.last_r.get());
                    self.clip_menu = Some((clip.id, m));
                    if !ctx.ui.clips.contains(&clip.id) {
                        out.push(Action::SelectClips(vec![clip.id]));
                    }
                    out.push(Action::Redraw);
                    return true;
                }
                // Take badge (1.6.3: only where it is drawn).
                if clip.takes() > 1
                    && head_layout(cr.w, true, false, true).badge
                    && self.badge_rect(cr).contains(x, y)
                {
                    let mut n = (**clip).clone();
                    n.take = if m.mods.shift {
                        (clip.take + clip.takes() - 1) % clip.takes()
                    } else {
                        (clip.take + 1) % clip.takes()
                    };
                    let say = if n.comp.is_empty() {
                        format!("take {} of {}", n.take + 1, clip.takes())
                    } else {
                        n.comp.clear();
                        n.take = clip.take;
                        format!(
                            "comp off: take {} of {} plays (Ctrl+Z brings the comp back)",
                            n.take + 1,
                            clip.takes()
                        )
                    };
                    out.push(Action::Op(Op::SetClip { clip: n }));
                    out.push(Action::Say(say));
                    return true;
                }
                // A comp lane: swipe the take in.
                if self.comp_view(t, clip)
                    && button == 1
                    && y > cr.y + 16.0
                    && x - cr.x >= 6.0
                    && cr.right() - x >= 6.0
                {
                    let n = clip.takes().min(8);
                    let lh = ((cr.h - 17.0) / n as f32).floor().max(6.0);
                    let take = (((y - cr.y - 16.0) / lh) as usize).min(n - 1);
                    self.drag = Some(Drag::Swipe {
                        clip: clip.id,
                        take,
                        x0: x,
                        x1: x,
                    });
                    if !ctx.ui.clips.contains(&clip.id) {
                        out.push(Action::SelectClips(vec![clip.id]));
                    }
                    return true;
                }
                if let ClipData::Audio {
                    fade_in,
                    fade_out,
                    gain_db,
                    ..
                } = &clip.data
                {
                    let spb = ctx.tm.samples_per_beat(clip.start) as f32;
                    let fi = cr.x + *fade_in as f32 / spb * self.ppb;
                    let fo = cr.right() - *fade_out as f32 / spb * self.ppb;
                    if y < cr.y + 22.0 && y > cr.y + 12.0 {
                        if (x - fi).abs() < 5.0 {
                            self.drag = Some(Drag::Fade {
                                clip: clip.id,
                                left: true,
                                frames: *fade_in,
                            });
                            return true;
                        }
                        if (x - fo).abs() < 5.0 {
                            self.drag = Some(Drag::Fade {
                                clip: clip.id,
                                left: false,
                                frames: *fade_out,
                            });
                            return true;
                        }
                    }
                    if (y - self.gain_y(cr, *gain_db)).abs() < 4.0
                        && x > cr.x + 8.0
                        && x < cr.right() - 8.0
                    {
                        self.drag = Some(Drag::Gain {
                            clip: clip.id,
                            db: *gain_db,
                        });
                        return true;
                    }
                }
                if y <= cr.y + 14.0
                    && cr.right() - x < 16.0
                    && x <= cr.right()
                    && clip.comp.is_empty()
                {
                    self.drag = Some(Drag::Repeat {
                        clip: clip.id,
                        beat: clip_end(clip, ctx.tm),
                    });
                    if !ctx.ui.clips.contains(&clip.id) {
                        out.push(Action::SelectClips(vec![clip.id]));
                    }
                    out.push(Action::Say(
                        if clip.is_midi() {
                            "Drag to repeat the clip (the copies play its notes)"
                        } else {
                            "Drag to loop the clip (it plays its audio again, no copies)"
                        }
                        .into(),
                    ));
                    return true;
                }
                if y > cr.y + 13.0 && (x - cr.x < 6.0 || cr.right() - x < 6.0) {
                    let left = x - cr.x < 6.0;
                    let beat = if left {
                        clip.start
                    } else {
                        clip_end(clip, ctx.tm)
                    };
                    self.drag = Some(Drag::Trim {
                        clip: clip.id,
                        left,
                        beat,
                    });
                    if !ctx.ui.clips.contains(&clip.id) {
                        out.push(Action::SelectClips(vec![clip.id]));
                    }
                    return true;
                }
                let mut sel = ctx.ui.clips.clone();
                if m.mods.shift {
                    if let Some(i) = sel.iter().position(|c| *c == clip.id) {
                        sel.remove(i);
                    } else {
                        sel.push(clip.id);
                    }
                    out.push(Action::SelectClips(sel));
                    return true;
                }
                if !sel.contains(&clip.id) {
                    out.push(Action::SelectClips(vec![clip.id]));
                }
                self.drag = Some(Drag::Move {
                    start: (x, y),
                    beats: 0.0,
                    tracks: 0,
                    moved: false,
                    copy: m.mods.alt,
                    at: self.beat_of(g, x),
                });
                true
            }
            None => {
                if let Some(Row {
                    kind: RowKind::Track(ti),
                    ..
                }) = row
                {
                    let id = ctx.project.tracks[ti].id;
                    if ctx.ui.track != Some(id) {
                        out.push(Action::SelectTrack(Some(id)));
                    }
                }
                // 1.6.2 snap: right click in the time range: its menu;
                // Ctrl+drag: a new time range; a click elsewhere drops it.
                if button == 3 && self.in_trange(g, x, y, ctx) {
                    self.open_range_menu(x, y, ctx, out);
                    return true;
                }
                if button == 1 && m.mods.ctrl && !m.mods.alt && !double {
                    self.trange = None;
                    self.drag = Some(Drag::TimeRange {
                        x0: x,
                        y0: y,
                        x1: x,
                        y1: y,
                    });
                    return true;
                }
                if button == 1 && self.trange.is_some() {
                    self.trange = None;
                    out.push(Action::Redraw);
                }
                let inst = match row {
                    Some(Row {
                        kind: RowKind::Track(ti),
                        y: ry,
                        h: rh,
                        ..
                    }) if ctx.project.tracks[ti].kind == TrackKind::Instrument => {
                        Some((ctx.project.tracks[ti].id, ry, rh))
                    }
                    _ => None,
                };
                if button == 3 {
                    if let Some((track, _, _)) = inst {
                        // Right click: a new MIDI clip here (a bar, or
                        // four).
                        let b = self.beat_of(g, x).max(0.0);
                        let (start, len) = clip_span(b, b, ctx, false);
                        let items = vec![
                            ("NEW MIDI CLIP".to_string(), MenuAct::NewClip(start, len)),
                            (
                                "NEW MIDI CLIP, 4 BARS".to_string(),
                                MenuAct::NewClip(start, len * 4.0),
                            ),
                        ];
                        let r = self.last_r.get();
                        let h = items.len() as f32 * 20.0 + 8.0;
                        self.menu = Some(Menu {
                            track,
                            items,
                            at: R::new(x.min(r.right() - 200.0), y.min(r.bottom() - h), 190.0, h),
                            scroll: 0,
                            hover: None,
                        });
                        out.push(Action::Redraw);
                    }
                    return true;
                }
                if double {
                    if let Some((track, _, _)) = inst {
                        // A bar-long MIDI clip, opened to draw in.
                        let b = self.beat_of(g, x).max(0.0);
                        let (start, len) = clip_span(b, b, ctx, m.mods.alt);
                        new_clip(track, start, len, out);
                        return true;
                    }
                    let beat = snap(self.beat_of(g, x).max(0.0), ctx, free);
                    out.push(Action::Send(ToEngine::Transport {
                        cmd: TransportCmd::Locate { beat },
                    }));
                    return true;
                }
                if !m.mods.shift {
                    out.push(Action::SelectClips(Vec::new()));
                }
                if let (Some((track, row_y, row_h)), false) = (inst, m.mods.shift) {
                    self.drag = Some(Drag::NewClip {
                        track,
                        row_y,
                        row_h,
                        x0: x,
                        y0: y,
                        x1: x,
                        fine: m.mods.alt,
                    });
                    return true;
                }
                self.drag = Some(Drag::Band {
                    x0: x,
                    y0: y,
                    x1: x,
                    y1: y,
                });
                true
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn header_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        g: &Geo,
        row: &Row,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        match row.kind {
            RowKind::Track(ti) => {
                let t = &ctx.project.tracks[ti];
                let id = t.id;
                // 1.16 feel: the FEEL chip opens the chooser on this track.
                if button == 1
                    && self
                        .feel_marks
                        .get(&id)
                        .is_some_and(|r| r.grow(2.0).contains(x, y))
                {
                    out.push(Action::SelectTrack(Some(id)));
                    out.push(Action::Feel(Some(id)));
                    return true;
                }
                // The height grab: the bottom 4 px, except where a
                // plugin chip reaches into it (the chip wins).
                let on_chip = self.chip_rects(g, row, t).is_some_and(|ch| {
                    [ch.inst, ch.preset, ch.vary, Some(ch.fx)]
                        .iter()
                        .flatten()
                        .any(|r| r.contains(x, y))
                });
                if y > row.y + row.h - 4.0 && !on_chip {
                    self.drag = Some(Drag::TrackHeight {
                        id,
                        h: row.h,
                        y0: y,
                    });
                    return true;
                }
                if x < g.body.x + 6.0 {
                    if button == 3 {
                        out.push(Action::SelectTrack(Some(id)));
                        self.open_track_menu(t, x, y, ctx, out);
                    } else {
                        let n = super::edit::PALETTE.len() as u8;
                        out.push(Action::Op(Op::SetTrack {
                            id,
                            field: TrackField::Color((t.color + 1) % n),
                        }));
                    }
                    return true;
                }
                // 1.6.2 folders: the arrow opens and closes a folder.
                if t.x.folder && button == 1 && self.folder_arrow(g, row).contains(x, y) {
                    out.push(Action::Op(Op::SetTrack {
                        id,
                        field: TrackField::Collapsed(!t.x.collapsed),
                    }));
                    return true;
                }
                if let Some(ch) = self.chip_rects(g, row, t) {
                    if self.chip_down(&ch, x, y, button, m.mods.ctrl, t, out) {
                        out.push(Action::SelectTrack(Some(id)));
                        return true;
                    }
                }
                let b = self.header_buttons(g, row);
                let set = |f: TrackField| Action::Op(Op::SetTrack { id, field: f });
                if t.x.folder && b[0].contains(x, y) {
                    match super::folders_ui::arm_folder(ctx.project, id) {
                        Some(op) => out.push(Action::Op(op)),
                        None => out.push(Action::Say(
                            "Nothing in this folder records (add audio or instrument tracks)"
                                .into(),
                        )),
                    }
                } else if !matches!(t.kind, TrackKind::Bus | TrackKind::Vca)
                    && b[0].contains(x, y)
                    && t.x.rec_safe
                {
                    out.push(Action::Say(
                        "Record safe: this track cannot be armed (its track menu unlocks it)"
                            .into(),
                    ));
                } else if !matches!(t.kind, TrackKind::Bus | TrackKind::Vca) && b[0].contains(x, y)
                {
                    out.push(set(TrackField::Arm(!t.arm)));
                } else if !matches!(t.kind, TrackKind::Bus | TrackKind::Vca) && b[1].contains(x, y)
                {
                    let n = match t.monitor {
                        Monitor::Auto => Monitor::On,
                        Monitor::On => Monitor::Off,
                        Monitor::Off => Monitor::Auto,
                    };
                    out.push(set(TrackField::Monitor(n)));
                } else if b[2].contains(x, y) {
                    out.push(set(TrackField::Mute(!t.mute)));
                } else if b[3].contains(x, y) {
                    out.push(set(TrackField::Solo(!t.solo)));
                } else if b[4].contains(x, y) {
                    // 1.12.0 auto: saved with the project.
                    super::autolanes::toggle(t, ctx.project, out);
                    out.push(Action::Redraw);
                } else if t.kind == TrackKind::Audio
                    && b[5].contains(x, y)
                    && t.x.aux_from.is_some()
                {
                    // 1.16 drums2: a kit output has no input to pick.
                    let src =
                        t.x.aux_from
                            .and_then(|a| ctx.project.track(a.track))
                            .map(|s| s.name.clone())
                            .unwrap_or_default();
                    out.push(Action::Say(format!(
                        "{} plays an output of {src} (KIT OUTPUTS). Right click: BAKE TO AUDIO when the drums are done",
                        t.name
                    )));
                } else if t.kind == TrackKind::Audio && b[5].contains(x, y) {
                    // 1.6.5 io: the inputs by name, in a menu.
                    self.open_input_menu(t, b[5].x, b[5].bottom(), ctx, out);
                } else if double && y < row.y + 22.0 && !m.mods.ctrl && !m.mods.shift {
                    self.rename = Some((Rename::Track(id), track_field(&t.name), R::default()));
                    out.push(Action::Redraw);
                } else if button == 3 {
                    // Right click: the track's menu (1.6.5: on a picked
                    // track it works on all of them).
                    out.push(Action::SelectTrack(Some(id)));
                    self.open_track_menu(t, x, y, ctx, out);
                } else if button == 1 && (m.mods.ctrl || m.mods.shift) && !m.mods.alt {
                    // 1.6.5 tracks: Ctrl+click adds or drops the track,
                    // Shift+click takes the tracks from the selected one.
                    let order = super::folders_ui::record_order(ctx.project);
                    out.push(ctx.ui.pick_click(&order, id, m.mods.ctrl, m.mods.shift));
                    out.push(Action::Redraw);
                } else {
                    // 1.6.5 tracks: a press on one of the picked tracks
                    // keeps them (to drag them together); a click without
                    // a drag selects it alone (on the release).
                    if !(ctx.ui.tracks.len() > 1 && ctx.ui.tracks.contains(&id)) {
                        out.push(Action::SelectTrack(Some(id)));
                    }
                    if button == 1 {
                        // `to` is set by the first move (a click moves nothing).
                        self.drag = Some(Drag::TrackMove {
                            id,
                            to: NOWHERE,
                            copy: m.mods.alt,
                            into: None,
                        });
                    }
                }
                true
            }
            RowKind::Lane(ti, li) => {
                let t = &ctx.project.tracks[ti];
                let Some(lane) = t.automation.get(li) else {
                    return true;
                };
                let hr = R::new(g.body.x, row.y, g.hw, row.h);
                let (sr, pr) = Self::shape_chips(hr);
                if sr.contains(x, y) {
                    self.shape = self.shape.next(button == 3);
                    out.push(Action::Say(match self.shape {
                        Shape::Point => "Automation: click adds a point, drag moves it".into(),
                        s => format!(
                            "Automation: drag draws a {} over whole bars (up or down: its depth)",
                            s.name()
                        ),
                    }));
                    out.push(Action::Redraw);
                    return true;
                }
                if self.shape.periodic() && pr.contains(x, y) {
                    let i = shapes::PERIODS
                        .iter()
                        .position(|p| *p == self.period_bars)
                        .unwrap_or(2);
                    let n = shapes::PERIODS.len();
                    let k = if button == 3 {
                        (i + n - 1) % n
                    } else {
                        (i + 1) % n
                    };
                    self.period_bars = shapes::PERIODS[k];
                    out.push(Action::Redraw);
                    return true;
                }
                // 1.12.0 auto: a right click: the lane's menu.
                if button == 3 {
                    self.lane_sel = Some((t.id, lane.target.clone()));
                    self.open_lane_menu(t, li, x, y, ctx, out);
                    return true;
                }
                let armed = self.lane_armed(t.id, &lane.target);
                let x_hit = if armed {
                    x > hr.right() - 72.0 && y < row.y + 21.0
                } else {
                    x > hr.right() - 24.0 && y < row.y + 20.0
                };
                if x_hit {
                    // 1.12.0 auto: nothing drawn goes in one click: a lane
                    // with points asks again (REMOVE?), then it goes and
                    // Ctrl+Z brings it back.
                    if lane.points.len() > 1 && !armed {
                        self.lane_arm =
                            Some((t.id, lane.target.clone(), std::time::Instant::now()));
                        out.push(Action::Say(format!(
                            "Remove the {} lane and its {} points? Click REMOVE? to remove it (Ctrl+Z brings it back), anywhere else keeps it",
                            target_name(t, &lane.target, ctx.project),
                            lane.points.len()
                        )));
                    } else {
                        self.remove_lane(t, &lane.target, ctx, out);
                    }
                    out.push(Action::Redraw);
                    return true;
                }
                self.lane_arm = None;
                // The lamp alone turns the lane on or off (not the name
                // beside it).
                if (hr.x + 8.0..hr.x + 24.0).contains(&x)
                    && (row.y + 3.0..row.y + 19.0).contains(&y)
                {
                    let mut l = lane.clone();
                    l.on = !l.on;
                    out.push(Action::Say(format!(
                        "{} lane {}",
                        target_name(t, &lane.target, ctx.project),
                        if l.on {
                            "on: it plays again"
                        } else {
                            "OFF: its points are kept, the control sets the value"
                        }
                    )));
                    out.push(Action::Op(Op::SetLane {
                        track: t.id,
                        lane: l,
                    }));
                } else {
                    // Anywhere else on the header (the name): the lane is
                    // selected, nothing changes.
                    self.lane_sel = Some((t.id, lane.target.clone()));
                    out.push(Action::SelectTrack(Some(t.id)));
                    out.push(Action::Say(format!(
                        "{} lane: right click for its menu (clear, copy, paste, height)",
                        target_name(t, &lane.target, ctx.project)
                    )));
                }
                out.push(Action::Redraw);
                true
            }
            // 1.6.2 folders: show the hidden tracks of this row.
            RowKind::Hidden(first) => {
                let p = ctx.project;
                let hid = |t: &Track| t.x.hide & HIDE_RECORD != 0;
                if let Some((_, run)) = crate::folders::hidden_runs(p, hid)
                    .into_iter()
                    .find(|(f, _)| *f == first)
                {
                    let ops: Vec<Op> = run
                        .iter()
                        .filter_map(|i| p.tracks.get(*i))
                        .map(|t| Op::SetTrack {
                            id: t.id,
                            field: TrackField::Hide(t.x.hide & !HIDE_RECORD),
                        })
                        .collect();
                    let n = ops.len();
                    out.push(Action::Op(Op::Batch { ops }));
                    out.push(Action::Say(format!(
                        "{n} hidden track{} shown again",
                        if n == 1 { "" } else { "s" }
                    )));
                }
                true
            }
            RowKind::AddLane(ti) => {
                let t = &ctx.project.tracks[ti];
                let items = Self::lane_targets(t, ctx.project);
                if items.is_empty() {
                    out.push(Action::Say("every target has a lane".into()));
                    return true;
                }
                let r = self.last_r.get();
                let h = (items.len() as f32 * 20.0 + 8.0)
                    .min((r.bottom() - row.y - 4.0).max(200.0))
                    .min(r.h - 20.0);
                let top = (row.y + row.h).min(r.bottom() - h);
                self.menu = Some(Menu {
                    track: t.id,
                    items,
                    at: R::new(g.body.x + 24.0, top, 260.0, h),
                    scroll: 0,
                    hover: None,
                });
                out.push(Action::Redraw);
                true
            }
        }
    }

    /// A click on the plugin line of a header (true: it was on it).
    #[allow(clippy::too_many_arguments)]
    fn chip_down(
        &mut self,
        ch: &Chips,
        x: f32,
        y: f32,
        button: u8,
        ctrl: bool,
        t: &Track,
        out: &mut Vec<Action>,
    ) -> bool {
        if ch.fx.contains(x, y) {
            self.reqs
                .borrow_mut()
                .push(Req::Open(PanelKind::Chain { track: t.id }));
            return true;
        }
        if ch.vary.is_some_and(|r| r.contains(x, y)) {
            if let Some(i) = &t.instrument {
                out.push(Action::Send(super::presets::vary_msg(i.id)));
            }
            return true;
        }
        if ch.inst.is_some_and(|r| r.contains(x, y)) {
            match &t.instrument {
                Some(i) if button == 1 && !ctrl => out.push(Action::Send(ToEngine::OpenEditor {
                    slot: i.id,
                    toggle: true,
                })),
                _ => self.reqs.borrow_mut().push(Req::Open(PanelKind::Picker {
                    track: t.id,
                    instrument: true,
                    index: None,
                })),
            }
            return true;
        }
        if let Some(pr) = ch.preset.filter(|r| r.contains(x, y)) {
            let Some(i) = &t.instrument else {
                return true;
            };
            if x < pr.x + 14.0 || x > pr.right() - 14.0 {
                let d = if x < pr.x + 14.0 { -1 } else { 1 };
                self.step_preset(i, d, out);
            } else {
                self.reqs.borrow_mut().push(Req::Open(PanelKind::Presets {
                    slot: i.id,
                    plugin: i.plugin.clone(),
                }));
            }
            return true;
        }
        false
    }

    fn step_preset(&self, slot: &crate::model::Slot, d: i32, out: &mut Vec<Action>) {
        match super::presets::step_msg(slot, d) {
            Some((m, name)) => {
                out.push(Action::Send(m));
                out.push(Action::Say(format!("Preset {name}")));
            }
            None => out.push(Action::Say("this plugin has no presets".into())),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lane_down(
        &mut self,
        m: &Mouse,
        double: bool,
        g: &Geo,
        row: &Row,
        ti: usize,
        li: usize,
        ctx: &Ctx,
        free: bool,
        out: &mut Vec<Action>,
    ) -> bool {
        let t = &ctx.project.tracks[ti];
        let Some(lane) = t.automation.get(li) else {
            return true;
        };
        // 1.12.0 auto: a right click gives the lane's menu (it used to add
        // a point); Ctrl+drag makes a time range over the lanes.
        let button = match m.ev {
            MouseEv::Down { button, .. } => button,
            _ => 1,
        };
        if button == 3 {
            self.lane_sel = Some((t.id, lane.target.clone()));
            let t = t.clone();
            self.open_lane_menu(&t, li, m.x, m.y, ctx, out);
            return true;
        }
        if button != 1 {
            return true;
        }
        if m.mods.ctrl && !m.mods.alt && !double {
            self.trange = None;
            self.drag = Some(Drag::TimeRange {
                x0: m.x,
                y0: m.y,
                x1: m.x,
                y1: m.y,
            });
            return true;
        }
        self.lane_sel = Some((t.id, lane.target.clone()));
        let inner = R::new(g.tl().x, row.y, g.tl().w, row.h).shrink(4.0);
        if self.shape != Shape::Point && !double {
            self.drag = Some(Drag::Shape {
                track: t.id,
                lane: li,
                b0: self.beat_of(g, m.x).max(0.0),
                y0: m.y,
                b1: self.beat_of(g, m.x).max(0.0),
                y1: m.y,
            });
            return true;
        }
        let hit = lane.points.iter().position(|(b, v)| {
            let px = self.x_of(g, *b);
            let py = inner.bottom() - lane_norm(&lane.target, *v, ctx.project) * inner.h;
            (px - m.x).abs() < 6.0 && (py - m.y).abs() < 6.0
        });
        let mut l = lane.clone();
        match hit {
            Some(i) if double => {
                l.points.remove(i);
                out.push(Action::Op(Op::SetLane {
                    track: t.id,
                    lane: l,
                }));
            }
            Some(i) => {
                self.drag = Some(Drag::Point {
                    track: t.id,
                    lane: li,
                    index: i,
                    base: l.points.clone(),
                })
            }
            None => {
                let b = snap(self.beat_of(g, m.x).max(0.0), ctx, free);
                let v = lane_value(&lane.target, (inner.bottom() - m.y) / inner.h, ctx.project);
                l.points.push((b, v));
                l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
                let index = l
                    .points
                    .iter()
                    .position(|p| p.0 == b && p.1 == v)
                    .unwrap_or(0);
                let base = l.points.clone();
                out.push(Action::Op(Op::SetLane {
                    track: t.id,
                    lane: l,
                }));
                self.drag = Some(Drag::Point {
                    track: t.id,
                    lane: li,
                    index,
                    base,
                });
            }
        }
        true
    }

    fn dragged(
        &mut self,
        m: &Mouse,
        g: &Geo,
        ctx: &Ctx,
        free: bool,
        out: &mut Vec<Action>,
    ) -> bool {
        if let Some((_, ed, _)) = &mut self.rename {
            ed.drag(m.x);
            out.push(Action::Redraw);
            return true;
        }
        let Some(drag) = self.drag.clone() else {
            return false;
        };
        let beat = self.beat_of(g, m.x).max(0.0);
        let sb = snap(beat, ctx, free);
        match drag {
            Drag::Move { start, .. } => {
                let moved = (m.x - start.0).abs() > 3.0 || (m.y - start.1).abs() > 3.0;
                let raw = ((m.x - start.0) / self.ppb) as f64;
                let first = ctx
                    .project
                    .tracks
                    .iter()
                    .flat_map(|t| t.clips.iter())
                    .filter(|c| ctx.ui.clips.contains(&c.id))
                    .map(|c| c.start)
                    .fold(f64::MAX, f64::min);
                let first = if first == f64::MAX { 0.0 } else { first };
                // Snap the first clip's new start, never before zero.
                let beats = (snap(first + raw, ctx, free).max(0.0)) - first;
                let row_of = |y: f32| {
                    g.rows.iter().position(|r| {
                        y >= r.y && y < r.y + r.h && matches!(r.kind, RowKind::Track(_))
                    })
                };
                let tracks = match (row_of(start.1), row_of(m.y)) {
                    (Some(a), Some(b)) => {
                        let ta = match g.rows[a].kind {
                            RowKind::Track(i) => i as i32,
                            _ => 0,
                        };
                        let tb = match g.rows[b].kind {
                            RowKind::Track(i) => i as i32,
                            _ => 0,
                        };
                        tb - ta
                    }
                    _ => match &self.drag {
                        Some(Drag::Move { tracks, .. }) => *tracks,
                        _ => 0,
                    },
                };
                let (copy, at) = match &self.drag {
                    Some(Drag::Move { copy, at, .. }) => (*copy, *at),
                    _ => (false, 0.0),
                };
                self.drag = Some(Drag::Move {
                    start,
                    beats,
                    tracks,
                    moved,
                    copy,
                    at,
                });
            }
            Drag::Trim { clip, left, .. } => {
                self.drag = Some(Drag::Trim {
                    clip,
                    left,
                    beat: sb,
                })
            }
            Drag::Range {
                clip, f0, b0, y0, ..
            } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    let n = match &c.data {
                        ClipData::Audio { frames, .. } => *frames as i64,
                        _ => 0,
                    };
                    let b = if m.mods.shift { beat } else { sb };
                    let f1 = crate::audioedit::frame_at(c, b, ctx.tm).clamp(0, n) as u64;
                    self.drag = Some(Drag::Range {
                        clip,
                        f0,
                        f1,
                        b0,
                        b1: b,
                        y0,
                        y1: m.y,
                    });
                    let secs = f0.abs_diff(f1) as f64 / ctx.project.sample_rate.max(1) as f64;
                    out.push(Action::Say(format!("selection {secs:.3} s")));
                }
                out.push(Action::Redraw);
            }
            Drag::Slip { clip, x0, .. } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    let spb = ctx.tm.samples_per_beat(c.start);
                    let k = if m.mods.shift { 0.1 } else { 1.0 };
                    let d = ((m.x - x0) as f64 / self.ppb as f64 * spb * k).round() as i64;
                    self.drag = Some(Drag::Slip { clip, x0, d });
                    let ms = d as f64 * 1000.0 / ctx.project.sample_rate.max(1) as f64;
                    out.push(Action::Say(format!("slip {ms:+.0} ms (Shift: fine)")));
                }
                out.push(Action::Redraw);
            }
            Drag::Repeat { clip, .. } => {
                self.drag = Some(Drag::Repeat { clip, beat: sb });
                out.push(Action::Redraw);
            }
            Drag::Fade { clip, left, .. } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    if let ClipData::Audio { frames, .. } = &c.data {
                        let s0 = ctx.tm.beat_to_sample(c.start);
                        let s = ctx.tm.beat_to_sample(beat);
                        let f = if left {
                            s - s0
                        } else {
                            s0 + *frames as f64 - s
                        };
                        self.drag = Some(Drag::Fade {
                            clip,
                            left,
                            frames: (f.max(0.0) as u64).min(*frames),
                        });
                    }
                }
            }
            Drag::Gain { clip, .. } => {
                if let Some((t, c)) = ctx.project.find_clip(clip) {
                    if let Some(ti) = ctx.project.track_index(t.id) {
                        if let Some(row) = self.track_row(g, ti) {
                            let cr = self.clip_rect(g, row, c, ctx.tm);
                            let mut db = self.gain_from_y(cr, m.y);
                            if m.mods.shift {
                                db = (db * 2.0).round() / 2.0;
                            }
                            self.drag = Some(Drag::Gain { clip, db });
                        }
                    }
                }
            }
            Drag::Band { x0, y0, .. } => {
                self.drag = Some(Drag::Band {
                    x0,
                    y0,
                    x1: m.x,
                    y1: m.y,
                })
            }
            Drag::TimeRange { x0, y0, .. } => {
                self.drag = Some(Drag::TimeRange {
                    x0,
                    y0,
                    x1: m.x,
                    y1: m.y,
                });
                out.push(Action::Redraw);
            }
            // 1.19 editx
            Drag::RazorMove { x0, .. } => {
                self.drag = Some(Drag::RazorMove {
                    x0,
                    x: m.x,
                    copy: m.mods.alt,
                });
                out.push(Action::Redraw);
            }
            Drag::NewClip {
                track,
                row_y,
                row_h,
                x0,
                y0,
                ..
            } => {
                // Off the lane, up or down: a selection band after all.
                if m.y < row_y - 6.0 || m.y > row_y + row_h + 6.0 {
                    self.drag = Some(Drag::Band {
                        x0,
                        y0,
                        x1: m.x,
                        y1: m.y,
                    });
                } else {
                    self.drag = Some(Drag::NewClip {
                        track,
                        row_y,
                        row_h,
                        x0,
                        y0,
                        x1: m.x.max(g.tl().x),
                        fine: m.mods.alt,
                    });
                }
            }
            Drag::Locate => {
                out.push(Action::Send(ToEngine::Transport {
                    cmd: TransportCmd::Locate { beat: sb },
                }));
                return true;
            }
            Drag::Xf {
                clip,
                idx,
                mode,
                side,
                x0,
                at0,
                ms0,
                ..
            } => {
                let spb = ctx.tm.samples_per_beat(ctx.status.beat.max(0.0)) as f32;
                let frames = (m.x - x0) / self.ppb.max(1e-3) * spb;
                let (mut at, mut ms) = (at0, ms0);
                if mode == 0 {
                    at = (at0 + frames as f64).max(1.0);
                } else {
                    let d = side * 2.0 * frames / ctx.tm.rate as f32 * 1000.0;
                    ms = (ms0 + d).clamp(crate::comp::XF_MIN_MS, crate::comp::XF_MAX_MS);
                }
                self.drag = Some(Drag::Xf {
                    clip,
                    idx,
                    mode,
                    side,
                    x0,
                    at0,
                    ms0,
                    at,
                    ms,
                });
                out.push(Action::Redraw);
            }
            Drag::Swipe { clip, take, x0, .. } => {
                self.drag = Some(Drag::Swipe {
                    clip,
                    take,
                    x0,
                    x1: m.x,
                })
            }
            Drag::Shape {
                track,
                lane,
                b0,
                y0,
                ..
            } => {
                self.drag = Some(Drag::Shape {
                    track,
                    lane,
                    b0,
                    y0,
                    b1: beat,
                    y1: m.y,
                })
            }
            Drag::Loop { a, punch, .. } => {
                self.drag = Some(Drag::Loop { a, b: sb, punch });
                if punch {
                    out.push(Action::Redraw);
                }
            }
            Drag::PunchEdge { inn, .. } => {
                self.drag = Some(Drag::PunchEdge { inn, beat: sb });
                out.push(Action::Redraw);
            }
            Drag::Marker { id, .. } => self.drag = Some(Drag::Marker { id, beat: sb }),
            Drag::Lyric { id, off, .. } => {
                let b = snap((beat - off).max(0.0), ctx, free);
                self.drag = Some(Drag::Lyric { id, beat: b, off });
            }
            // 1.5.2 lyrics: a word moves freely between its neighbours.
            Drag::LyricWord { id, k, .. } => {
                if let Some(l) = ctx.project.lyrics.iter().find(|l| l.id == id) {
                    let lo = l.beat + if k > 1 { l.words[k - 1] } else { 0.0 } + 0.02;
                    let hi = l
                        .words
                        .get(k + 1)
                        .map(|w| l.beat + w - 0.02)
                        .unwrap_or(f64::MAX);
                    let b = beat.clamp(lo, hi.max(lo));
                    self.drag = Some(Drag::LyricWord { id, k, beat: b });
                    out.push(Action::Redraw);
                }
            }
            Drag::Part { id, mode, grab, .. } => {
                let d = snap(beat - grab, ctx, free);
                let d = if free {
                    d
                } else {
                    (d / ctx.tm.bar_len(grab)).round() * ctx.tm.bar_len(grab)
                };
                self.drag = Some(Drag::Part { id, mode, d, grab });
            }
            Drag::Song { id, mode, grab, .. } => {
                let d = snap(beat - grab, ctx, free);
                let d = if free {
                    d
                } else {
                    (d / ctx.tm.bar_len(grab)).round() * ctx.tm.bar_len(grab)
                };
                self.drag = Some(Drag::Song { id, mode, d, grab });
                out.push(Action::Redraw);
            }
            Drag::Point {
                track,
                lane,
                index,
                base,
            } => {
                if let Some(t) = ctx.project.track(track) {
                    if let Some(l) = t.automation.get(lane) {
                        let row = g.rows.iter().find(|r| matches!(r.kind, RowKind::Lane(ti, li) if li == lane && ctx.project.tracks[ti].id == track));
                        if let Some(row) = row {
                            let inner = R::new(g.tl().x, row.y, g.tl().w, row.h).shrink(4.0);
                            let mut l = l.clone();
                            l.points = base;
                            if index < l.points.len() {
                                let lo = if index > 0 {
                                    l.points[index - 1].0
                                } else {
                                    0.0
                                };
                                let hi = l.points.get(index + 1).map(|p| p.0).unwrap_or(f64::MAX);
                                let v = lane_value(
                                    &l.target,
                                    (inner.bottom() - m.y) / inner.h,
                                    ctx.project,
                                );
                                l.points[index] = (sb.clamp(lo, hi), v);
                                out.push(Action::Op(Op::SetLane { track, lane: l }));
                            }
                        }
                    }
                }
                return true;
            }
            Drag::TrackHeight { id, h, y0 } => {
                let nh =
                    (h + m.y - y0).clamp(crate::views::MIN_H as f32, crate::views::MAX_H as f32);
                if ctx.project.track(id).is_some_and(|t| t.height != nh as u16) {
                    out.push(Action::Op(Op::SetTrack {
                        id,
                        field: TrackField::Height(nh as u16),
                    }));
                }
                return true;
            }
            Drag::TrackMove { id, copy, .. } => {
                let mut to = ctx.project.tracks.len();
                let mut into = None;
                let p = ctx.project;
                for row in &g.rows {
                    let (RowKind::Track(i) | RowKind::Hidden(i)) = row.kind else {
                        continue;
                    };
                    // 1.6.2 folders: the middle of a folder's header drops
                    // into it (not into itself or a folder inside it).
                    let t = &p.tracks[i];
                    if t.x.folder
                        && matches!(row.kind, RowKind::Track(_))
                        && t.id != id
                        && !p.ancestors(t.id).contains(&id)
                        && m.y >= row.y + row.h * 0.3
                        && m.y < row.y + row.h * 0.7
                    {
                        into = Some(t.id);
                        to = i;
                        break;
                    }
                    if m.y < row.y + row.h * 0.5 {
                        to = i;
                        break;
                    }
                }
                self.drag = Some(Drag::TrackMove {
                    id,
                    to,
                    copy: copy || m.mods.alt,
                    into,
                });
            }
            Drag::Scroll { x0, y0, sx, sy } => {
                self.scroll_x = (sx - ((m.x - x0) / self.ppb) as f64).max(0.0);
                let max_y = (g.total - g.body.h + 40.0).max(0.0);
                self.scroll_y = (sy - (m.y - y0)).clamp(0.0, max_y);
                if (m.x - x0).abs() > 2.0 {
                    self.hand_scrolled(ctx, out);
                }
            }
            Drag::Mini { mode, len, anchor } => {
                self.mini_drag(g, mode, len, anchor, m.x);
                self.hand_scrolled(ctx, out);
            }
            Drag::VBar { grab } => {
                self.scroll_y = self.vbar(g).drag_to(m.y, grab) as f32;
            }
            Drag::Env { cr, i, base, .. } => {
                if let ClipData::Audio { frames, .. } = &base.data {
                    let f = super::cliptools::rec_env_frame(cr, *frames, m.x);
                    let db = super::cliptools::rec_env_db(cr, m.y);
                    let cur = super::cliptools::env_point_moved(&base, i, f, db);
                    out.push(Action::Say(format!("envelope {db:+.1} dB")));
                    self.drag = Some(Drag::Env {
                        cr,
                        i,
                        base,
                        cur: Box::new(cur),
                    });
                }
            }
            Drag::XFade {
                clip, x0, ppf, max, ..
            } => {
                let rate = ctx.project.sample_rate.max(1) as u64;
                let f = (((m.x - x0) / ppf.max(1e-9)).max(0.0) as u64).max(rate / 1000);
                let len = (f < max).then_some(f);
                out.push(Action::Say(match len {
                    Some(f) => format!("crossfade {:.0} ms", f as f64 * 1000.0 / rate as f64),
                    None => "crossfade: the whole overlap".into(),
                }));
                self.drag = Some(Drag::XFade {
                    clip,
                    x0,
                    ppf,
                    max,
                    len,
                });
            }
            Drag::Form { .. } => self.form_dragged(m, g, ctx),
            Drag::Tempo { .. } => self.tempo_dragged(m, g, ctx),
            Drag::Section { id, x0, .. } => {
                let copy = m.mods.alt;
                let to = ctx
                    .project
                    .parts
                    .iter()
                    .find(|q| q.id == id)
                    .filter(|_| (m.x - x0).abs() > 4.0)
                    .and_then(|q| self.section_to(g, ctx, q, m.x, copy));
                self.drag = Some(Drag::Section {
                    id,
                    x0,
                    x: m.x,
                    to,
                    copy,
                });
            }
        }
        out.push(Action::Redraw);
        true
    }

    fn up(&mut self, _m: &Mouse, g: &Geo, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        if self.rename.is_some() {
            return true;
        }
        let Some(drag) = self.drag.take() else {
            return false;
        };
        match drag {
            Drag::Move {
                beats,
                tracks,
                moved,
                copy,
                at,
                ..
            } => {
                if copy && !moved {
                    // Alt+click: split there.
                    let b = snap(at, ctx, ctx.project.free_time());
                    if let Some((_, c)) = ctx
                        .project
                        .tracks
                        .iter()
                        .flat_map(|t| t.clips.iter().map(move |c| (t, c)))
                        .find(|(_, c)| {
                            ctx.ui.clips.contains(&c.id) && c.start < b && clip_end(c, ctx.tm) > b
                        })
                    {
                        let at = super::clipmenu::zero_beat(c.id, b, ctx);
                        out.push(Action::Op(Op::SplitClips {
                            ids: vec![c.id],
                            at,
                        }));
                    }
                } else if copy && (beats.abs() > 1e-9 || tracks != 0) {
                    out.push(Action::Op(Op::Batch {
                        ops: copy_ops(ctx, &ctx.ui.clips, beats, tracks),
                    }));
                    out.push(Action::Say("copied (Alt+drag)".into()));
                } else if moved && (beats.abs() > 1e-9 || tracks != 0) {
                    out.push(Action::Op(Op::MoveClips {
                        ids: ctx.ui.clips.clone(),
                        beats,
                        tracks,
                    }));
                }
            }
            Drag::Range {
                clip,
                f0,
                f1,
                b0,
                b1,
                y0,
                y1,
            } => {
                let s = super::clipmenu::Sel::new(clip, f0, f1);
                self.sel_more = self.range_others(g, ctx, clip, (b0, b1), (y0, y1));
                self.sel = (s.len() >= 32 || !self.sel_more.is_empty()).then_some(s);
                if self.sel.is_some() && !self.sel_more.is_empty() {
                    out.push(Action::Say(format!(
                        "a selection on {} clips: right-click it for its edits (Delete, Ctrl+C, S)",
                        self.sel_more.len() + 1
                    )));
                } else if self.sel.is_some() {
                    out.push(Action::Say(
                        "right-click the selection for its edits (Delete, Ctrl+C, S)".into(),
                    ));
                }
            }
            Drag::Slip { clip, d, .. } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    if d != 0 {
                        let n = crate::audioedit::slip(c, d, self.file_len(c, ctx));
                        if n != **c {
                            out.push(Action::Op(Op::SetClip { clip: n }));
                        }
                    }
                }
            }
            Drag::Repeat { clip, beat } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    if !c.is_midi() {
                        let end = crate::audioedit::frame_at(c, beat, ctx.tm).max(64) as u64;
                        if let Some(n) = crate::audioedit::repeat_audio(c, end) {
                            if n != **c {
                                let say = match (crate::audioedit::audio_loop(&n), &n.data) {
                                    (Some((l, _)), ClipData::Audio { frames, .. }) => {
                                        format!("plays {:.1} times", *frames as f64 / l as f64)
                                    }
                                    _ => "not looped".to_string(),
                                };
                                out.push(Action::Op(Op::SetClip { clip: n }));
                                out.push(Action::Say(say));
                            }
                        }
                        out.push(Action::Redraw);
                        return true;
                    }
                    if let Some(n) = repeat_clip(c, beat) {
                        if n != **c {
                            let say = match (&n.data, n.loop_len()) {
                                (ClipData::Midi { len, .. }, Some(src)) => {
                                    format!("plays {:.1} times", len / src)
                                }
                                _ => "not repeated".to_string(),
                            };
                            out.push(Action::Op(Op::SetClip { clip: n }));
                            out.push(Action::Say(say));
                        }
                    }
                }
            }
            Drag::Trim { clip, left, beat } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    if let Some(n) = trim_clip(c, left, beat, ctx.tm) {
                        if n != **c {
                            out.push(Action::Op(Op::SetClip { clip: n }));
                        }
                    }
                }
            }
            Drag::Fade { clip, left, frames } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    let mut n = (**c).clone();
                    if let ClipData::Audio {
                        fade_in,
                        fade_out,
                        frames: len,
                        ..
                    } = &mut n.data
                    {
                        if left {
                            *fade_in = frames.min(*len - *fade_out);
                        } else {
                            *fade_out = frames.min(*len - *fade_in);
                        }
                    }
                    out.push(Action::Op(Op::SetClip { clip: n }));
                }
            }
            Drag::Gain { clip, db } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    let mut n = (**c).clone();
                    if let ClipData::Audio { gain_db, .. } = &mut n.data {
                        *gain_db = db;
                    }
                    out.push(Action::Op(Op::SetClip { clip: n }));
                }
            }
            Drag::NewClip {
                track,
                x0,
                x1,
                fine,
                ..
            } => {
                // A click (under the threshold) only cleared the selection.
                if (x1 - x0).abs() >= NEW_CLIP_PX {
                    let a = self.beat_of(g, x0.min(x1)).max(0.0);
                    let b = self.beat_of(g, x0.max(x1)).max(0.0);
                    let (start, len) = clip_span(a, b, ctx, fine);
                    new_clip(track, start, len, out);
                }
            }
            // 1.19 editx
            Drag::RazorMove { x0, x, copy } => self.razor_move_up(g, x0, x, copy, ctx, out),
            Drag::TimeRange { x0, y0, x1, y1 } => {
                self.trange = self.time_range_of(g, (x0, y0), (x1, y1), ctx);
                if let Some((a, b, tracks)) = &self.trange {
                    out.push(Action::Say(format!(
                        "Range {} on {}: right-click it for GLUE TO RANGE and EXTEND TO RANGE (Ctrl+J glues)",
                        span_label(*a, b - a, ctx),
                        if tracks.len() == 1 {
                            "1 track".to_string()
                        } else {
                            format!("{} tracks", tracks.len())
                        }
                    )));
                }
                out.push(Action::Redraw);
            }
            Drag::Band { x0, y0, x1, y1 } => {
                let br = R::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
                if br.w > 3.0 || br.h > 3.0 {
                    let mut sel = ctx.ui.clips.clone();
                    for row in &g.rows {
                        if let RowKind::Track(ti) = row.kind {
                            for c in &ctx.project.tracks[ti].clips {
                                if self.clip_rect(g, row, c, ctx.tm).intersects(&br)
                                    && !sel.contains(&c.id)
                                {
                                    sel.push(c.id);
                                }
                            }
                        }
                    }
                    out.push(Action::SelectClips(sel));
                }
            }
            Drag::Loop { a, b, punch } => {
                let (s, e) = if a <= b { (a, b) } else { (b, a) };
                if punch {
                    // 1.5.0 recmode: a punch range set is used (PUNCH
                    // RANGE); an Alt+click without a drag removes it.
                    if e - s > 1e-6 {
                        if let Some(op) = crate::recmode::set_range_op(ctx.project, s, e) {
                            out.push(Action::Op(op));
                            out.push(Action::Say("REC MODE PUNCH RANGE".into()));
                        }
                    } else if let Some(op) = crate::recmode::clear_range_op(ctx.project) {
                        out.push(Action::Op(op));
                        out.push(Action::Say("punch range removed".into()));
                    }
                } else if e - s > 1e-6 {
                    let range = Range {
                        on: true,
                        start: s,
                        end: e,
                    };
                    out.push(Action::Op(Op::SetLoop { range }));
                }
            }
            Drag::PunchEdge { inn, beat } => {
                let p = ctx.project.punch;
                let (s, e) = if inn { (beat, p.end) } else { (p.start, beat) };
                if e - s > 1e-6 && ((s - p.start).abs() > 1e-9 || (e - p.end).abs() > 1e-9) {
                    if let Some(op) = crate::recmode::set_range_op(ctx.project, s, e) {
                        out.push(Action::Op(op));
                    }
                }
                out.push(Action::Redraw);
            }
            Drag::Lyric { id, beat, .. } => {
                let mut lyrics = ctx.project.lyrics.clone();
                if let Some(l) = lyrics.iter_mut().find(|l| l.id == id) {
                    if (l.beat - beat).abs() > 1e-9 {
                        l.beat = beat;
                        out.push(Action::Op(Op::SetLyrics { lyrics }));
                    }
                }
            }
            // 1.5.2 lyrics
            Drag::LyricWord { id, k, beat } => {
                self.lyrics.word_moving.set(None);
                let mut lyrics = ctx.project.lyrics.clone();
                if let Some(l) = lyrics.iter_mut().find(|l| l.id == id) {
                    if let Some(w) = l.words.get_mut(k) {
                        let off = (beat - l.beat).max(0.0);
                        if (*w - off).abs() > 1e-9 {
                            *w = off;
                            out.push(Action::Op(Op::SetLyrics { lyrics }));
                        }
                    }
                }
            }
            Drag::Marker { id, beat } => {
                let mut markers = ctx.project.markers.clone();
                if let Some(m) = markers.iter_mut().find(|m| m.id == id) {
                    if (m.beat - beat).abs() > 1e-9 {
                        m.beat = beat;
                        markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
                        out.push(Action::Op(Op::SetMarkers { markers }));
                    }
                }
            }
            Drag::Song { id, mode, d, .. } => {
                if d.abs() > 1e-9 {
                    let songs = crate::songs::drag(&ctx.project.songs, id, mode, d);
                    if songs != ctx.project.songs {
                        out.push(Action::Op(Op::SetSongs { songs }));
                    }
                }
            }
            Drag::Part { id, mode, d, .. } => {
                if d.abs() > 1e-9 {
                    let mut parts = ctx.project.parts.clone();
                    if let Some(p) = parts.iter_mut().find(|p| p.id == id) {
                        match mode {
                            1 => p.start = (p.start + d).min(p.end - 0.25).max(0.0),
                            2 => p.end = (p.end + d).max(p.start + 0.25),
                            _ => {
                                let len = p.end - p.start;
                                p.start = (p.start + d).max(0.0);
                                p.end = p.start + len;
                            }
                        }
                    }
                    parts.sort_by(|a, b| a.start.total_cmp(&b.start));
                    out.push(Action::Op(Op::SetParts { parts }));
                }
            }
            // 1.6.5 tracks: the picked tracks dragged together (into a
            // folder, or onto a line), one undo step.
            Drag::TrackMove { id, to, copy, into }
                if to != NOWHERE
                    && !copy
                    && ctx.ui.tracks.len() > 1
                    && ctx.ui.tracks.contains(&id) =>
            {
                let p = ctx.project;
                let ids = ctx.ui.tracks.clone();
                let op = match into {
                    Some(f) => super::folders_ui::into_many(p, &ids, f),
                    None => super::folders_ui::drop_many(p, &ids, to),
                };
                if let Some(op) = op {
                    out.push(Action::Op(op));
                    let n = super::folders_ui::roots(p, &ids).len();
                    out.push(Action::Say(match into.and_then(|f| p.track(f)) {
                        Some(f) => format!("{n} tracks are in {} now", w::track_name(f)),
                        None => format!("{n} tracks moved"),
                    }));
                }
            }
            Drag::TrackMove { id, to, copy, into } if to != NOWHERE => {
                if let Some(from) = ctx.project.track_index(id) {
                    let p = ctx.project;
                    if copy {
                        // Alt+drag: a copy lands where the line was.
                        let index = match into {
                            Some(f) => p.track_index(f).map(|i| p.subtree_end(i)),
                            None => Some(to),
                        };
                        out.push(Action::Op(Op::DuplicateTrack {
                            id,
                            clips: true,
                            index,
                            states: Vec::new(),
                        }));
                        return true;
                    }
                    // 1.6.2 folders: the line makes it a sibling of the
                    // track below it; a folder's middle puts it inside.
                    if into.is_some() || p.has_folders() {
                        let parent = into.or_else(|| p.tracks.get(to).and_then(|n| n.x.parent));
                        let cur = p.folder_of(id);
                        let end = p.subtree_end(from);
                        let same = parent == cur && (to == from || to == end);
                        if !same {
                            out.push(Action::Op(Op::SetParent {
                                id,
                                parent,
                                index: if into.is_some() { None } else { Some(to) },
                            }));
                        }
                        return true;
                    }
                    let index = if to > from { to - 1 } else { to };
                    if index != from {
                        out.push(Action::Op(Op::MoveTrack { id, index }));
                    }
                }
            }
            // A click on one of the picked tracks (no drag): it alone.
            Drag::TrackMove { id, .. } => {
                if ctx.ui.tracks.len() > 1 {
                    out.push(Action::SelectTracks {
                        tracks: Vec::new(),
                        primary: Some(id),
                    });
                }
            }
            Drag::Xf {
                clip,
                idx,
                mode,
                at,
                ms,
                ..
            } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    let mut n = (**c).clone();
                    let say = if mode == 0 {
                        let gap = (ms as f64 / 1000.0 * ctx.tm.rate).max(2.0);
                        crate::comp::move_boundary(&mut n, idx, at, gap);
                        "comp boundary moved".to_string()
                    } else {
                        let a = n.comp.get(idx).map(|s| s.0).unwrap_or(0.0);
                        let (_, cv) = crate::comp::xf_of(&n, a);
                        crate::comp::set_xf(&mut n, a, ms, cv);
                        format!("crossfade {ms:.0} ms")
                    };
                    if n != **c {
                        out.push(Action::Say(say));
                        out.push(Action::Op(Op::SetClip { clip: n }));
                    }
                }
            }
            Drag::Swipe { clip, take, x0, x1 } => {
                if let Some((_, c)) = ctx.project.find_clip(clip) {
                    let free = ctx.project.free_time();
                    let mut n = (**c).clone();
                    if (x1 - x0).abs() < 3.0 {
                        // A click: the whole section under it from this take.
                        let u = Self::comp_units(c, self.beat_of(g, x0), ctx);
                        let secs = crate::comp::sections(c);
                        if let Some(&(a, b, _)) = secs.iter().find(|s| u >= s.0 && u < s.1) {
                            crate::comp::swipe(&mut n, a, b, take);
                        }
                    } else {
                        let a = snap(self.beat_of(g, x0.min(x1)), ctx, free);
                        let b = snap(self.beat_of(g, x0.max(x1)), ctx, free);
                        let (ua, ub) = (Self::comp_units(c, a, ctx), Self::comp_units(c, b, ctx));
                        crate::comp::swipe(&mut n, ua, ub, take);
                    }
                    if n != **c {
                        out.push(Action::Say(format!(
                            "take {} into the comp ({} sections)",
                            take + 1,
                            crate::comp::sections(&n).len()
                        )));
                        out.push(Action::Op(Op::SetClip { clip: n }));
                    }
                }
            }
            Drag::Shape {
                track,
                lane,
                b0,
                y0,
                b1,
                y1,
            } => {
                if let Some(op) = self.shape_op(g, ctx, track, lane, (b0, y0), (b1, y1)) {
                    self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    out.push(Action::Op(op));
                }
            }
            Drag::Point { .. } | Drag::TrackHeight { .. } | Drag::Locate | Drag::Scroll { .. } => {}
            Drag::Mini { .. } | Drag::VBar { .. } => {}
            Drag::Env { base, cur, .. } => {
                if cur != base {
                    out.push(Action::Op(Op::SetClip { clip: *cur }));
                }
            }
            Drag::XFade { clip, len, .. } => self.set_xfade(clip, len, ctx, out),
            Drag::Form {
                id,
                x0,
                x,
                slot,
                copy,
            } => self.form_released(id, (x0, x), slot, copy, ctx, out),
            Drag::Tempo { time, .. } => {
                if time != ctx.project.time {
                    out.push(Action::Op(Op::Retime { time, step: false }));
                }
            }
            Drag::Section {
                id,
                x0,
                x,
                to,
                copy,
            } => {
                if let Some(p) = ctx.project.parts.iter().find(|q| q.id == id) {
                    let (start, end) = (p.start, p.end);
                    match to {
                        Some(to) if copy => out.push(Action::Op(Op::CopyTime { start, end, to })),
                        Some(to) => out.push(Action::Op(Op::MoveTime { start, end, to })),
                        // A click: the playhead to the part.
                        None if (x - x0).abs() <= 4.0 => {
                            out.push(Action::Send(ToEngine::Transport {
                                cmd: TransportCmd::Locate { beat: start },
                            }))
                        }
                        None => {}
                    }
                }
            }
        }
        out.push(Action::Redraw);
        true
    }

    /// The lane row of track `track`, lane `lane`.
    fn lane_row<'a>(&self, g: &'a Geo, ctx: &Ctx, track: u32, lane: usize) -> Option<&'a Row> {
        g.rows.iter().find(|r| {
            matches!(r.kind, RowKind::Lane(ti, li) if li == lane && ctx.project.tracks.get(ti).is_some_and(|t| t.id == track))
        })
    }

    /// A shape's span: whole bars from where it began (at least one; whole
    /// seconds in free time).
    fn shape_span(ctx: &Ctx, b0: f64, b1: f64) -> (f64, f64) {
        let (a, b) = (b0.min(b1).max(0.0), b0.max(b1).max(0.0));
        if ctx.project.free_time() {
            return (a.floor(), b.ceil().max(a.floor() + 1.0));
        }
        let s = ctx.tm.bar_start(ctx.tm.bar_of(a).0);
        let mut e = ctx.tm.next_bar_line(b - 1e-6);
        if e <= s + 1e-9 {
            e = ctx.tm.next_bar_line(s + 1e-6);
        }
        (s, e)
    }

    /// The points of the shape being drawn (beats, normalised values).
    fn shape_points(
        &self,
        g: &Geo,
        ctx: &Ctx,
        track: u32,
        lane: usize,
        from: (f64, f32),
        to: (f64, f32),
    ) -> Option<ShapeDraw> {
        let row = self.lane_row(g, ctx, track, lane)?;
        let inner = R::new(g.tl().x, row.y, g.tl().w, row.h).shrink(4.0);
        let norm = |y: f32| ((inner.bottom() - y) / inner.h).clamp(0.0, 1.0);
        let (a, b) = Self::shape_span(ctx, from.0, to.0);
        // A ramp runs the way it was drawn.
        let (v0, v1) = if self.shape == Shape::Ramp && to.0 < from.0 {
            (norm(to.1), norm(from.1))
        } else {
            (norm(from.1), norm(to.1))
        };
        let period = if ctx.project.free_time() {
            self.period_bars as f64 * 4.0
        } else {
            self.period_bars as f64 * ctx.tm.bar_len(a)
        };
        let pts = shapes::points(self.shape, a, b, v0, v1, period, self.seed);
        Some((a, b, pts))
    }

    /// The SetLane of a finished shape.
    fn shape_op(
        &self,
        g: &Geo,
        ctx: &Ctx,
        track: u32,
        lane: usize,
        from: (f64, f32),
        to: (f64, f32),
    ) -> Option<Op> {
        let t = ctx.project.track(track)?;
        let l = t.automation.get(lane)?;
        let (_, _, pts) = self.shape_points(g, ctx, track, lane, from, to)?;
        if pts.len() < 2 {
            return None;
        }
        let pts: Vec<(f64, f32)> = pts
            .into_iter()
            .map(|(b, v)| (b, lane_value(&l.target, v, ctx.project)))
            .collect();
        let mut nl = l.clone();
        shapes::replace(&mut nl.points, pts);
        Some(Op::SetLane { track, lane: nl })
    }
}

/// The LYRICS & CHORDS lane (ui/lyrics_lane.rs draws it).
impl RecordView {
    fn draw_lyrics(&self, c: &mut Canvas, g: &Geo, ctx: &Ctx) {
        let moving = match self.drag {
            Some(Drag::Lyric { id, beat, .. }) => Some((id, beat)),
            _ => None,
        };
        let editing = match &self.rename {
            Some((Rename::Lyric(id), _, _)) => Some(*id),
            _ => None,
        };
        // 1.5.2 lyrics
        self.lyrics.word_moving.set(match self.drag {
            Some(Drag::LyricWord { id, k, beat }) => Some((id, k, beat)),
            _ => None,
        });
        let x_of = |b: f64| self.x_of(g, b);
        // No playhead light here: the lane is drawn with the view, not
        // with every frame.
        self.lyrics.draw(
            c,
            g.lyrics,
            ctx.pal,
            ctx.project,
            &x_of,
            f64::NEG_INFINITY,
            moving,
            editing,
        );
        LyricsLane::draw_label(c, g.tool.x + 8.0, g.lyrics, ctx.pal, ctx.project);
    }

    fn edit_lyric(&mut self, id: u32, ctx: &Ctx) {
        if let Some(l) = ctx.project.lyrics.iter().find(|l| l.id == id) {
            self.rename = Some((
                Rename::Lyric(id),
                TextEdit::new(&l.text).with_max_len(240),
                R::default(),
            ));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lyrics_down(
        &mut self,
        m: &Mouse,
        button: u8,
        double: bool,
        g: &Geo,
        ctx: &Ctx,
        free: bool,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        let raw = self.beat_of(g, x).max(0.0);
        let beat = snap(raw, ctx, free);
        let hit = match self.lyrics.hit(g.lyrics, ctx.project, x, y) {
            // 1.5.2 lyrics: a word drags on its own; double/right-click
            // works on its line.
            Some(lyrics_lane::Hit::Word(id, k)) => {
                if button == 1 && !double {
                    if let Some(l) = ctx.project.lyrics.iter().find(|l| l.id == id) {
                        let b = l.beat + l.words.get(k).copied().unwrap_or(0.0);
                        self.drag = Some(Drag::LyricWord { id, k, beat: b });
                    }
                    return true;
                }
                Some(lyrics_lane::Hit::Item(id))
            }
            h => h,
        };
        match hit {
            Some(lyrics_lane::Hit::Item(id)) => {
                let Some(l) = ctx.project.lyrics.iter().find(|l| l.id == id).cloned() else {
                    return true;
                };
                if button == 3 {
                    let others: Vec<LyricItem> = ctx
                        .project
                        .lyrics
                        .iter()
                        .filter(|q| q.id != id)
                        .cloned()
                        .collect();
                    let mut flipped = ctx.project.lyrics.clone();
                    let to = match l.kind {
                        LyricKind::Lyric => LyricKind::Chord,
                        LyricKind::Chord => LyricKind::Lyric,
                    };
                    if let Some(q) = flipped.iter_mut().find(|q| q.id == id) {
                        q.kind = to;
                    }
                    let what = match l.kind {
                        LyricKind::Lyric => "LINE",
                        LyricKind::Chord => "CHORD",
                    };
                    let items = vec![
                        (format!("EDIT THE {what}"), MenuAct::LyricEdit(id)),
                        (
                            match to {
                                LyricKind::Chord => "MAKE IT A CHORD".to_string(),
                                LyricKind::Lyric => "MAKE IT A LYRIC LINE".to_string(),
                            },
                            MenuAct::Do(Op::SetLyrics { lyrics: flipped }),
                        ),
                        (
                            format!("DELETE THE {what}"),
                            MenuAct::Do(Op::SetLyrics { lyrics: others }),
                        ),
                    ];
                    self.open_menu(items, (x, y, 220.0), out);
                } else if double {
                    self.edit_lyric(id, ctx);
                    out.push(Action::Redraw);
                } else {
                    self.drag = Some(Drag::Lyric {
                        id,
                        beat: l.beat,
                        off: raw - l.beat,
                    });
                }
            }
            Some(lyrics_lane::Hit::Empty(kind)) => {
                let kind = if m.mods.shift { LyricKind::Chord } else { kind };
                if button == 3 {
                    let mut items = vec![
                        (
                            "WRITE A LYRIC LINE HERE".to_string(),
                            MenuAct::LyricNew(beat, LyricKind::Lyric),
                        ),
                        (
                            "WRITE A CHORD HERE".to_string(),
                            MenuAct::LyricNew(beat, LyricKind::Chord),
                        ),
                    ];
                    if !ctx.project.lyrics.is_empty() {
                        items.push((
                            "CLEAR ALL LYRICS AND CHORDS".to_string(),
                            MenuAct::Do(Op::SetLyrics { lyrics: Vec::new() }),
                        ));
                    }
                    self.open_menu(items, (x, y, 240.0), out);
                } else if double {
                    self.rename = Some((
                        Rename::NewLyric(beat, kind),
                        TextEdit::new("").with_max_len(4000),
                        R::default(),
                    ));
                    out.push(Action::Redraw);
                }
            }
            Some(lyrics_lane::Hit::Word(..)) | None => {}
        }
        true
    }

    /// 1.6.5 tracks: Tab in a track's name field keeps it and renames
    /// the next track shown (Shift+Tab: the one before), its name
    /// selected; at the last (first) track it just keeps the name.
    fn track_tab(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        if k.key != Some(Key::Tab) || k.ctrl || k.alt {
            return false;
        }
        let Some((Rename::Track(id), ed, _)) = &self.rename else {
            return false;
        };
        let id = *id;
        let name = ed.text().trim().to_string();
        if let Some(t) = ctx.project.track(id) {
            if !name.is_empty() && name != t.name {
                out.push(Action::Op(Op::SetTrack {
                    id,
                    field: TrackField::Name(name),
                }));
            }
        }
        let order = super::folders_ui::record_order(ctx.project);
        self.rename = None;
        if let Some(next) = super::folders_ui::rename_next(&order, id, k.shift) {
            if let Some(t) = ctx.project.track(next) {
                self.rename = Some((Rename::Track(next), track_field(&t.name), R::default()));
                out.push(Action::SelectTrack(Some(next)));
                self.reveal_track(next, ctx);
            }
        }
        out.push(Action::Redraw);
        true
    }

    /// 1.6.5 tracks: scroll so track `id`'s header shows.
    // 1.12.0 auto
    /// Scroll so track `id`'s row and as many of its lanes as fit are in
    /// sight (the row first).
    pub(crate) fn reveal_lanes(&mut self, id: u32, ctx: &Ctx) {
        let g = self.geo(self.last_r.get(), ctx);
        let Some(ti) = ctx.project.track_index(id) else {
            return;
        };
        let mine: Vec<&Row> = g
            .rows
            .iter()
            .filter(|r| match r.kind {
                RowKind::Track(i) | RowKind::Lane(i, _) | RowKind::AddLane(i) => i == ti,
                RowKind::Hidden(_) => false,
            })
            .collect();
        let (Some(first), Some(last)) = (mine.first(), mine.last()) else {
            return;
        };
        let top = first.y;
        let bottom = (last.y + last.h).min(top + g.body.h);
        let max_y = (g.total - g.body.h).max(0.0);
        if top < g.body.y {
            self.scroll_y = (self.scroll_y - (g.body.y - top)).clamp(0.0, max_y);
        } else if bottom > g.body.bottom() {
            self.scroll_y = (self.scroll_y + (bottom - g.body.bottom())).clamp(0.0, max_y);
        }
    }

    fn reveal_track(&mut self, id: u32, ctx: &Ctx) {
        let g = self.geo(self.last_r.get(), ctx);
        let Some(row) = g.rows.iter().find(|r| {
            matches!(r.kind, RowKind::Track(i) if ctx.project.tracks.get(i).map(|t| t.id) == Some(id))
        }) else {
            return;
        };
        let max_y = (g.total - g.body.h).max(0.0);
        if row.y < g.body.y {
            self.scroll_y = (self.scroll_y - (g.body.y - row.y)).clamp(0.0, max_y);
        } else if row.y + row.h > g.body.bottom() {
            self.scroll_y = (self.scroll_y + (row.y + row.h - g.body.bottom())).clamp(0.0, max_y);
        }
    }

    /// Tab in a lyric field: keep it and write the next one a bar on.
    fn lyric_tab(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        if k.key != Some(Key::Tab) || k.ctrl || k.alt {
            return false;
        }
        let Some((what, ed, _)) = &self.rename else {
            return false;
        };
        let (beat, kind) = match what {
            Rename::NewLyric(b, kind) => {
                // After the last bar the line spread to.
                let n = ed.text().split(" / ").count().max(1);
                let mut b = *b;
                for _ in 0..n {
                    b = ctx.tm.next_bar_line(b + 1e-6);
                }
                (b, *kind)
            }
            Rename::Lyric(id) => match ctx.project.lyrics.iter().find(|l| l.id == *id) {
                Some(l) => (ctx.tm.next_bar_line(l.beat + 1e-6), l.kind),
                None => return false,
            },
            _ => return false,
        };
        if let Some(op) = lyric_rename(what, ed.text().trim(), ctx) {
            out.push(Action::Op(op));
        }
        self.rename = Some((
            Rename::NewLyric(beat, kind),
            TextEdit::new("").with_max_len(4000),
            R::default(),
        ));
        out.push(Action::Redraw);
        true
    }
}

/// The device's input channels (2 when unknown).
fn ctx_inputs(_ctx: &Ctx) -> u16 {
    INPUTS.with(|c| c.get()).max(1)
}

// 1.6.6 tracks
thread_local! {
    /// A new track to scroll into view once the engine has made it.
    static REVEAL: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Scroll Record to track `id` as soon as it is in the project.
pub fn reveal_later(id: u32) {
    REVEAL.with(|c| c.set(Some(id)));
}

// 1.12.0 auto
thread_local! {
    static REVEAL_LANES: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Scroll Record to track `id` and its automation lanes as soon as they
/// are open.
pub fn reveal_lanes_later(id: u32) {
    REVEAL_LANES.with(|c| c.set(Some(id)));
}

thread_local! {
    /// The current device's input count, set by the frame.
    pub static INPUTS: Cell<u16> = const { Cell::new(2) };
    // 1.6.5 io
    /// The device in use's channels (names, pairs, hidden), set by the
    /// frame when they change.
    static IO: std::cell::RefCell<Option<crate::iomap::IoView>> =
        const { std::cell::RefCell::new(None) };
}

// 1.6.5 io
/// Keep the device's channels for the IN buttons and menus (from the
/// frame; copied only when they changed).
pub fn set_io(view: &Option<crate::iomap::IoView>) {
    IO.with(|c| {
        if *c.borrow() != *view {
            *c.borrow_mut() = view.clone();
        }
    });
}

/// "IN 1  GUITAR DI", "IN 3/4  SYNTH", "IN 2" (no name, or no device
/// known).
pub fn input_label(chans: &[u16]) -> String {
    IO.with(|c| match c.borrow().as_ref() {
        Some(v) => v.label(true, chans),
        None => match chans {
            [] => "IN -".to_string(),
            [a] => format!("IN {}", a + 1),
            [a, b, ..] => format!("IN {}/{}", a + 1, b + 1),
        },
    })
}

/// The choices for a track's IN: the device's shown inputs by name, or
/// (no device known) each of `count` channels and each pair.
fn input_entries(count: u16) -> Vec<crate::iomap::Entry> {
    IO.with(|c| match c.borrow().as_ref() {
        Some(v) => v.entries(true),
        None => (0..count)
            .map(|i| vec![i])
            .chain(
                (0..count.saturating_sub(1))
                    .step_by(2)
                    .map(|i| vec![i, i + 1]),
            )
            .map(|chans| crate::iomap::Entry {
                label: input_label(&chans),
                name: String::new(),
                chans,
            })
            .collect(),
    })
}

/// A song's menu: its fields, tempo and meter (in the tempo map at its
/// start), go and loop, colour, delete.
fn song_items(s: &Song, ctx: &Ctx) -> Vec<(String, MenuAct)> {
    let p = ctx.project;
    let id = s.id;
    let mut v = vec![
        (
            format!("GO TO {}", s.name.to_uppercase()),
            MenuAct::SongEdit(id, SongMenu::Go),
        ),
        (
            "LOOP THE SONG".to_string(),
            MenuAct::Do(Op::SetLoop {
                range: Range {
                    on: true,
                    start: s.start,
                    end: s.end,
                },
            }),
        ),
        (
            "RENAME".to_string(),
            MenuAct::SongEdit(id, SongMenu::Field(SongField::Name)),
        ),
    ];
    if !p.free_time() {
        let bpm = crate::songs::tempo_of(&p.time, s.start);
        v.push((
            format!("TEMPO: {bpm:.0} BPM..."),
            MenuAct::SongEdit(id, SongMenu::Field(SongField::Bpm)),
        ));
        let now = crate::songs::meter_of(&p.time, s.start);
        for (n, d) in crate::songs::METERS {
            let mark = if (n, d) == now { "> " } else { "  " };
            v.push((
                format!("{mark}METER {n}/{d}"),
                MenuAct::Do(Op::Retime {
                    time: crate::songs::set_meter(&p.time, s.start, s.end, n, d, p.sample_rate),
                    step: false,
                }),
            ));
        }
    }
    v.push((
        if s.key.trim().is_empty() {
            "KEY...".to_string()
        } else {
            format!("KEY: {}...", s.key.trim().to_uppercase())
        },
        MenuAct::SongEdit(id, SongMenu::Field(SongField::Key)),
    ));
    v.push(("COLOUR...".into(), MenuAct::SongEdit(id, SongMenu::Colour)));
    v.push((
        "EXPORT ALBUM (ONE FILE PER SONG)...".into(),
        MenuAct::SongEdit(id, SongMenu::Album),
    ));
    // 1.19 export: titles, ISRCs, pregaps and the album's info.
    v.push((
        "RELEASE INFO...".into(),
        MenuAct::SongEdit(id, SongMenu::Info),
    ));
    let rest: Vec<Song> = p.songs.iter().filter(|q| q.id != id).cloned().collect();
    v.push((
        "DELETE THE SONG (KEEP THE BARS)".into(),
        MenuAct::Do(Op::SetSongs { songs: rest }),
    ));
    v.push((
        "DELETE THE SONG AND ITS BARS".into(),
        MenuAct::Do(Op::DeleteTime {
            start: s.start,
            end: s.end,
        }),
    ));
    v
}

/// A song's text field done: the name, the tempo (a change at its start)
/// or the key ("-" clears it).
fn song_field_done(id: u32, f: SongField, text: &str, ctx: &Ctx, out: &mut Vec<Action>) {
    let p = ctx.project;
    let Some(s) = p.songs.iter().find(|s| s.id == id) else {
        return;
    };
    match f {
        SongField::Bpm => match text.trim().replace(',', ".").parse::<f64>() {
            Ok(b) if (10.0..=400.0).contains(&b) => out.push(Action::Op(Op::Retime {
                time: crate::songs::set_tempo(&p.time, s.start, s.end, b),
                step: false,
            })),
            _ => out.push(Action::Say("A tempo is 10 to 400 BPM".into())),
        },
        SongField::Name | SongField::Key => {
            let mut songs = p.songs.clone();
            if let Some(q) = songs.iter_mut().find(|q| q.id == id) {
                if f == SongField::Name {
                    q.name = text.to_string();
                } else {
                    q.key = if text.trim() == "-" {
                        String::new()
                    } else {
                        text.to_string()
                    };
                }
            }
            out.push(Action::Op(Op::SetSongs { songs }));
        }
    }
}

/// A part menu row: snapshot through the engine (it reads the plugins),
/// the rest as Ops on the project.
fn part_menu_act(act: &MenuAct, ctx: &Ctx, out: &mut Vec<Action>) {
    let scene = |id: u32| {
        ctx.project.scene(id).cloned().unwrap_or(PartScene {
            part: id,
            ..Default::default()
        })
    };
    match act {
        MenuAct::PartSnap(id) => out.push(Action::Send(ToEngine::PartSnap { part: *id })),
        MenuAct::PartClear(id) => {
            let mut sc = scene(*id);
            sc.snap = None;
            out.push(Action::Op(Op::SetPartScene { scene: sc }));
        }
        MenuAct::PartMorph(id, bars) => {
            let mut sc = scene(*id);
            sc.morph_bars = *bars;
            out.push(Action::Op(Op::SetPartScene { scene: sc }));
        }
        _ => {}
    }
}

/// The header tuner: the note, a needle on a -50..+50 cent scale (green
/// within 3 cents) and the cents.
fn draw_tuner(c: &mut Canvas, r: R, tr: &crate::ipc::TunerRead, pal: &Palette) {
    let near = tr.cents.abs() <= 3.0;
    let col = if near { Rgb(110, 210, 110) } else { pal.warn };
    c.rrect(r, 3.0, pal.inset, 1.0);
    c.rrect_stroke(r, 3.0, pal.chassis_lo, 0.9, 1.0);
    let nw = 26.0;
    w::text_in(
        c,
        R::new(r.x + 4.0, r.y + 1.5, nw, r.h - 3.0),
        Face::Sans,
        9.5,
        Align::Left,
        col,
        1.0,
        &tr.note,
    );
    let cw = 24.0;
    w::text_in(
        c,
        R::new(r.right() - cw - 3.0, r.y + 2.5, cw, r.h - 4.0),
        Face::Sans,
        8.0,
        Align::Right,
        pal.label,
        1.0,
        &format!("{:+}", tr.cents as i32),
    );
    // The scale and the needle.
    let sx0 = r.x + nw + 6.0;
    let sx1 = r.right() - cw - 6.0;
    if sx1 - sx0 < 12.0 {
        return;
    }
    let cy = r.cy();
    c.rect(R::new(sx0, cy, sx1 - sx0, 1.0), pal.label, 0.5);
    let mid = ((sx0 + sx1) * 0.5).floor();
    c.rect(R::new(mid, r.y + 3.0, 1.0, r.h - 6.0), pal.label, 0.8);
    let x = (mid + tr.cents / 50.0 * (sx1 - sx0) * 0.5)
        .clamp(sx0, sx1)
        .floor();
    c.rect(R::new(x - 1.0, r.y + 2.0, 3.0, r.h - 4.0), col, 1.0);
}

// 1.5.2 integ
/// Where a lyric line's L label starts: just right of its mark, but
/// never on the first lane's T1 plate (from `lane_x + 4`, `plate_w`
/// wide).
fn line_label_x(mark_x: f32, lane_x: f32, plate_w: f32) -> f32 {
    (mark_x + 2.0).max(lane_x + 4.0 + plate_w + 2.0)
}

#[cfg(test)]
mod tests {

    // 1.5.2 integ
    #[test]
    fn a_lyric_lines_label_keeps_off_the_take_label() {
        // A line far in: right of its mark.
        assert_eq!(line_label_x(300.0, 100.0, 22.0), 302.0);
        // A line at the clip's start: past the T1 plate, not on it.
        let x = line_label_x(100.0, 100.0, 22.0);
        assert!(x >= 100.0 + 4.0 + 22.0, "{x}");
    }
    use super::*;

    #[test]
    fn the_loop_handle_repeats_a_clip_and_back() {
        let c = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 1,
            start: 4.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 4.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 1.0, 60, 100, 0)],
                    cc: vec![],
                }],
            },
        };
        let r = repeat_clip(&c, 18.0).unwrap();
        assert_eq!(r.loop_len(), Some(4.0));
        assert_eq!(
            r.played_midi().unwrap().notes.len(),
            4,
            "0, 4, 8, 12 (cut at 14)"
        );
        // Dragged back: no repeats.
        let b = repeat_clip(&r, 6.0).unwrap();
        assert_eq!(b.loop_len(), None);
        assert!(matches!(b.data, ClipData::Midi { len, looped: None, .. } if len == 4.0));
    }

    fn key_ev(t: &str, ctrl: bool, alt: bool) -> KeyEvent {
        let mut k = KeyEvent::text(t);
        k.ctrl = ctrl;
        k.alt = alt;
        k
    }

    #[test]
    fn takes_open_as_lanes_and_a_swipe_comps_them() {
        let dir = crate::ui::edit_tests::tmpdir("comp");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.track = Some(4);
        fx.ui.view = ViewId::Record;
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        v.mouse(
            &mouse(MouseEv::Move, 1.0, 1.0, false),
            r,
            &fx.ctx(),
            &mut out,
        );
        let g0 = v.geo(r, &fx.ctx());
        assert!(v.key(&key_ev("t", false, true), &fx.ctx(), &mut out));
        assert!(v.comp_open.contains(&4));
        let ctx = fx.ctx();
        let g = v.geo(r, &ctx);
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(3))
            .unwrap();
        let before = g0
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(3))
            .unwrap();
        assert!(row.h >= 17.0 + 2.0 * COMP_LANE, "{} {}", row.h, before.h);
        let clip = ctx
            .project
            .find_clip(crate::ui::edit_tests::AUDIO)
            .unwrap()
            .1
            .clone();
        let cr = v.clip_rect(&g, &row, &clip, ctx.tm);
        // Swipe take 2 (the second lane) across the middle third.
        let y = cr.y + 16.0 + COMP_LANE * 1.5;
        let (a, b) = (cr.x + cr.w / 3.0, cr.x + cr.w * 2.0 / 3.0);
        let out = gesture(&mut v, &ctx, &[(a, y), ((a + b) / 2.0, y), (b, y)], false);
        let n = out
            .iter()
            .find_map(|o| match o {
                Action::Op(Op::SetClip { clip }) => Some(clip.clone()),
                _ => None,
            })
            .expect("a comp");
        assert_eq!(clip.take, 0);
        let takes: Vec<usize> = n.comp.iter().map(|s| s.1).collect();
        assert_eq!(takes, vec![0, 1, 0], "{:?}", n.comp);
        assert!(n.comp[1].0 > 0.0 && n.comp[2].0 > n.comp[1].0);
        assert_eq!(crate::comp::sections(&n).len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sine_drawn_in_a_lane_spans_whole_bars_in_one_op() {
        let dir = crate::ui::edit_tests::tmpdir("shape");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        Arc::make_mut(&mut fx.p.tracks[0]).automation.push(Lane {
            target: Target::Volume,
            points: vec![(0.0, -6.0), (200.0, -6.0)],
            on: true,
        });
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        Arc::make_mut(&mut fx.p.tracks[0]).x.auto_open = true;
        v.ppb = 6.0;
        let ctx = fx.ctx();
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        v.mouse(&mouse(MouseEv::Move, 1.0, 1.0, false), r, &ctx, &mut out);
        let g = v.geo(r, &ctx);
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Lane(0, 0))
            .unwrap();
        let hr = R::new(g.body.x, row.y, g.hw, row.h);
        let (sr, _) = RecordView::shape_chips(hr);
        // POINTS -> RAMP -> SINE.
        gesture(&mut v, &ctx, &[(sr.cx(), sr.cy())], false);
        gesture(&mut v, &ctx, &[(sr.cx(), sr.cy())], false);
        assert_eq!(v.shape, Shape::Sine);
        let y0 = row.y + row.h * 0.5;
        let (xa, xb) = (v.x_of(&g, 4.5), v.x_of(&g, 61.0));
        let out = gesture(&mut v, &ctx, &[(xa, y0), (xb, y0 - 10.0)], false);
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|o| match o {
                Action::Op(op) => Some(op),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1, "{ops:?}");
        let Op::SetLane { lane, .. } = ops[0] else {
            panic!("{ops:?}")
        };
        // Bars 2..16 (72 BPM 4/4: bar 1 starts at 4, 60 is in bar 15).
        let pts: Vec<f64> = lane.points.iter().map(|p| p.0).collect();
        assert!(pts.contains(&4.0) && pts.contains(&64.0), "{pts:?}");
        assert!(lane.points.len() > 40);
        assert!(lane.points.iter().any(|p| p.1 > -6.0) && lane.points.iter().any(|p| p.1 < -6.0));
        // The point at 200 is kept.
        assert_eq!(lane.points.last().unwrap().0, 200.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn arrangement_keys_and_menus_make_one_op_each() {
        let dir = crate::ui::edit_tests::tmpdir("arrange");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        fx.st.beat = 20.0;
        let ctx = fx.ctx();
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        v.mouse(&mouse(MouseEv::Move, 1.0, 1.0, false), r, &ctx, &mut out);
        let press = |v: &mut RecordView, k: KeyEvent| {
            let mut out = Vec::new();
            assert!(v.key(&k, &ctx, &mut out));
            out.into_iter()
                .filter_map(|o| match o {
                    Action::Op(op) => Some(op),
                    _ => None,
                })
                .collect::<Vec<Op>>()
        };
        let ins = KeyEvent {
            key: Some(Key::Insert),
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(
            press(&mut v, ins),
            vec![Op::InsertTime { at: 20.0, len: 4.0 }]
        );
        let del = KeyEvent {
            key: Some(Key::Delete),
            ctrl: true,
            ..Default::default()
        };
        assert_eq!(
            press(&mut v, del),
            vec![Op::DeleteTime {
                start: 20.0,
                end: 24.0
            }]
        );
        // The part at the play position (Build, 16..32) after itself.
        assert_eq!(
            press(&mut v, key_ev("d", false, true)),
            vec![Op::CopyTime {
                start: 16.0,
                end: 32.0,
                to: 32.0
            }]
        );
        // Right-click on a part: its menu.
        let g = v.geo(r, &ctx);
        let x = v.x_of(&g, 20.0);
        let mut out = Vec::new();
        v.mouse(
            &mouse(
                MouseEv::Down {
                    button: 3,
                    double: false,
                },
                x,
                g.parts.cy(),
                false,
            ),
            r,
            &ctx,
            &mut out,
        );
        let m = v.menu.as_ref().expect("part menu");
        // Names first, then the arrangement, then morphing (SNAP).
        assert!(matches!(
            m.items[0].1,
            MenuAct::Stack(StackAct::PartNames(_))
        ));
        assert!(m
            .items
            .iter()
            .any(|it| matches!(it.1, MenuAct::PartSnap(_))));
        let copy = m
            .items
            .iter()
            .find(|it| matches!(it.1, MenuAct::Do(Op::CopyTime { .. })))
            .expect("DUPLICATE in the part menu");
        assert!(
            copy.0.starts_with("DUPLICATE Build (Build 2 AFTER IT)"),
            "{:?}",
            copy.0
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dragged_part_moves_or_copies_its_section_and_the_tempo_row_edits_the_map() {
        let dir = crate::ui::edit_tests::tmpdir("sections");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let ops = |out: Vec<Action>| -> Vec<Op> {
            out.into_iter()
                .filter_map(|o| match o {
                    Action::Op(op) => Some(op),
                    _ => None,
                })
                .collect()
        };
        {
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            v.zoom_fit(&g, &ctx);
            // The rows stack up: overview, ruler, tempo, parts, then tracks.
            assert!(g.mini.bottom() <= g.ruler.y + 0.01);
            assert!(g.ruler.bottom() <= g.tempo.y + 0.01);
            assert!(g.tempo.bottom() <= g.songs.y + 0.01);
            assert!(g.songs.bottom() <= g.parts.y + 0.01);
            assert_eq!(g.lyrics.y, g.parts.bottom());
            assert_eq!(g.body.y, g.lyrics.bottom());
            let g = v.geo(r, &ctx);
            let y = g.parts.cy();
            // Intro (0..16) dragged to the end of Core (64): moved there.
            let pts = [
                (v.x_of(&g, 8.0), y),
                (v.x_of(&g, 30.0), y),
                (v.x_of(&g, 64.0) + 2.0, y),
            ];
            let out = gesture(&mut v, &ctx, &pts, false);
            assert_eq!(
                ops(out),
                vec![Op::MoveTime {
                    start: 0.0,
                    end: 16.0,
                    to: 64.0
                }]
            );
            // With Alt: a copy.
            let mut out = Vec::new();
            let (x0, x1) = (v.x_of(&g, 20.0), v.x_of(&g, 80.0) + 1.0);
            let down = MouseEv::Down {
                button: 1,
                double: false,
            };
            v.mouse(&mouse(down, x0, y, true), r, &ctx, &mut out);
            v.mouse(&mouse(MouseEv::Drag, x1, y, true), r, &ctx, &mut out);
            v.mouse(
                &mouse(MouseEv::Up { button: 1 }, x1, y, true),
                r,
                &ctx,
                &mut out,
            );
            assert_eq!(
                ops(out),
                vec![Op::CopyTime {
                    start: 16.0,
                    end: 32.0,
                    to: 80.0
                }]
            );
            // A click: the playhead to the part.
            let pts = [(v.x_of(&g, 40.0), y)];
            let out = gesture(&mut v, &ctx, &pts, false);
            assert!(out.iter().any(|a| matches!(
                a,
                Action::Send(ToEngine::Transport {
                    cmd: TransportCmd::Locate { beat }
                }) if *beat == 32.0
            )));
        }
        // TEMPO: a double-click opens the field for a change at the bar
        // line (with the tempo there); Return adds it.
        let out = {
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            let pts = [(v.x_of(&g, 32.3), g.tempo.cy())];
            let mut out = gesture(&mut v, &ctx, &pts, true);
            assert!(ops(std::mem::take(&mut out)).is_empty());
            assert!(matches!(
                v.rename.as_ref().map(|r| &r.0),
                Some(Rename::NewTempo(b, false)) if *b == 32.0
            ));
            let enter = KeyEvent {
                key: Some(Key::Enter),
                ..Default::default()
            };
            v.key(&enter, &ctx, &mut out);
            out
        };
        let o = ops(out);
        assert_eq!(o.len(), 1, "{o:?}");
        fx.apply(&[Action::Op(o[0].clone())]);
        assert_eq!(fx.p.time.tempo.len(), 2);
        assert_eq!(fx.p.time.tempo[1].beat, 32.0);
        // Dragged up 20 px: 10 BPM faster, one Op when it ends.
        let out = {
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            let x = v.x_of(&g, 32.0);
            let range = tempo_lane::bpm_range(&ctx.project.time);
            let f = ((72.0 - range.0) / (range.1 - range.0)) as f32;
            let py = g.tempo.bottom() - 4.0 - f * (g.tempo.h - 8.0);
            gesture(
                &mut v,
                &ctx,
                &[(x, py), (x, py - 10.0), (x, py - 20.0)],
                false,
            )
        };
        let o = ops(out);
        assert_eq!(o.len(), 1, "{o:?}");
        let Op::Retime { time, .. } = &o[0] else {
            panic!("{o:?}")
        };
        assert_eq!(time.tempo[1].bpm, 82.0);
        assert_eq!(time.tempo[1].beat, 32.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn mouse(ev: MouseEv, x: f32, y: f32, alt: bool) -> Mouse {
        Mouse {
            ev,
            x,
            y,
            mods: Mods {
                shift: false,
                ctrl: false,
                alt,
            },
        }
    }

    /// 1.6.5 tracks: Tab keeps a track's name and renames the next one
    /// (its name selected), Shift+Tab the one before; Ctrl+click and
    /// Shift+click on headers pick tracks, a plain click one again, and
    /// the picked ones drag into a folder together.
    #[test]
    fn tab_renames_along_the_tracks_and_ctrl_click_picks_headers() {
        let dir = crate::ui::edit_tests::tmpdir("tab165");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        v.last_r.set(r);
        let order = crate::ui::folders_ui::record_order(&fx.p);
        assert!(order.len() >= 3);
        let name = |p: &Project, id: u32| p.track(id).unwrap().name.clone();
        let (a, b) = (order[0], order[1]);
        v.start_rename(a, &fx.ctx());
        let mut out = Vec::new();
        // The name is selected: typing replaces it.
        v.key(&key_ev("GIT", false, false), &fx.ctx(), &mut out);
        v.key(&KeyEvent::key(Key::Tab), &fx.ctx(), &mut out);
        assert!(matches!(&v.rename, Some((Rename::Track(id), _, _)) if *id == b));
        // The next name is selected: typing replaces it.
        v.key(&key_ev("BASS", false, false), &fx.ctx(), &mut out);
        let mut back = KeyEvent::key(Key::Tab);
        back.shift = true;
        v.key(&back, &fx.ctx(), &mut out);
        assert!(matches!(&v.rename, Some((Rename::Track(id), _, _)) if *id == a));
        v.key(&KeyEvent::key(Key::Escape), &fx.ctx(), &mut out);
        assert!(v.rename.is_none());
        fx.apply(&out);
        assert_eq!(name(&fx.p, a), "GIT");
        assert_eq!(name(&fx.p, b), "BASS");
        // Tab at the last track keeps the name and stops.
        let last = *order.last().unwrap();
        v.start_rename(last, &fx.ctx());
        let mut out = Vec::new();
        v.key(&KeyEvent::key(Key::Tab), &fx.ctx(), &mut out);
        assert!(v.rename.is_none());

        // Picking: Ctrl+click two headers, Shift+click a range.
        fx.ui.track = Some(a);
        let g = v.geo(r, &fx.ctx());
        let row_of = |p: &Project, g: &Geo, id: u32| {
            *g.rows
                .iter()
                .find(|row| matches!(row.kind, RowKind::Track(i) if p.tracks[i].id == id))
                .unwrap()
        };
        let click = |v: &mut RecordView,
                     fx: &crate::ui::edit_tests::Fx,
                     id: u32,
                     ctrl: bool,
                     shift: bool| {
            let g = v.geo(r, &fx.ctx());
            let row = row_of(&fx.p, &g, id);
            let mut m = mouse(
                MouseEv::Down {
                    button: 1,
                    double: false,
                },
                g.body.x + g.hw * 0.55,
                row.y + 10.0,
                false,
            );
            m.mods.ctrl = ctrl;
            m.mods.shift = shift;
            let mut out = Vec::new();
            v.mouse(&m, r, &fx.ctx(), &mut out);
            m.ev = MouseEv::Up { button: 1 };
            v.mouse(&m, r, &fx.ctx(), &mut out);
            out
        };
        let _ = row_of(&fx.p, &g, a);
        let c = order[2];
        let out = click(&mut v, &fx, c, true, false);
        fx.apply(&out);
        assert_eq!(fx.ui.tracks, vec![a, c]);
        assert_eq!(fx.ui.track, Some(c));
        let out = click(&mut v, &fx, a, false, true);
        fx.apply(&out);
        assert_eq!(fx.ui.track, Some(c));
        let mut got = fx.ui.tracks.clone();
        got.sort();
        let mut want = vec![a, b, c];
        want.sort();
        assert_eq!(got, want);
        // The picked tracks count as selected for SIZE and FOCUS.
        let sel = sizes::selected(&fx.p, fx.ui.track, &fx.ui.tracks, &[], false);
        assert!(want.iter().all(|id| sel.contains(id)));
        // A plain click (no drag) on one of them: it alone.
        let out = click(&mut v, &fx, b, false, false);
        fx.apply(&out);
        assert!(fx.ui.tracks.is_empty());
        assert_eq!(fx.ui.track, Some(b));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Down, moves and up on the view; the actions they made.
    fn gesture(v: &mut RecordView, ctx: &Ctx, pts: &[(f32, f32)], double: bool) -> Vec<Action> {
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        let (x, y) = pts[0];
        let down = MouseEv::Down { button: 1, double };
        v.mouse(&mouse(down, x, y, false), r, ctx, &mut out);
        for &(x, y) in &pts[1..] {
            v.mouse(&mouse(MouseEv::Drag, x, y, false), r, ctx, &mut out);
        }
        let (x, y) = *pts.last().unwrap();
        v.mouse(
            &mouse(MouseEv::Up { button: 1 }, x, y, false),
            r,
            ctx,
            &mut out,
        );
        out
    }

    /// TEMPO (1.5.0): changes added from the menus with their own field
    /// (a jump, a ramp, a signature), the wheel steps a point, Alt+click
    /// deletes, the ruler offers the same rows; every edit is a Retime
    /// that keeps audio in time.
    #[test]
    fn tempo_and_signature_changes_are_added_typed_wheeled_and_deleted() {
        let dir = crate::ui::edit_tests::tmpdir("tempo150");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let ops = |out: &[Action]| -> Vec<Op> {
            out.iter()
                .filter_map(|o| match o {
                    Action::Op(op) => Some(op.clone()),
                    _ => None,
                })
                .collect()
        };
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let base = fx.p.time.tempo[0].bpm;
        // Type into the field a menu row opened, then Return.
        let typed =
            |v: &mut RecordView, fx: &mut crate::ui::edit_tests::Fx, act: StackAct, text: &str| {
                let ctx = fx.ctx();
                let mut out = Vec::new();
                v.stack_act(&act, (100.0, 100.0), &ctx, &mut out);
                assert!(v.rename.is_some(), "{act:?} opens a field");
                v.key(&KeyEvent::text(text), &ctx, &mut out);
                v.key(&enter, &ctx, &mut out);
                let o = ops(&out);
                assert_eq!(o.len(), 1, "{o:?}");
                assert!(matches!(o[0], Op::Retime { step: false, .. }), "{o:?}");
                fx.apply(&[Action::Op(o[0].clone())]);
            };
        {
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            v.zoom_fit(&g, &ctx);
            // Right click on the row: the add rows come first.
            let mut out = Vec::new();
            let down = MouseEv::Down {
                button: 3,
                double: false,
            };
            v.mouse(
                &mouse(down, v.x_of(&g, 16.3), g.tempo.cy(), false),
                r,
                &ctx,
                &mut out,
            );
            let items: Vec<String> = v
                .menu
                .as_ref()
                .unwrap()
                .items
                .iter()
                .map(|i| i.0.clone())
                .collect();
            assert!(
                items[0].starts_with("ADD TEMPO CHANGE AT BAR 5..."),
                "{items:?}"
            );
            assert!(items[1].starts_with("ADD TEMPO RAMP TO BAR 5"), "{items:?}");
            assert!(
                items[2].starts_with("ADD SIGNATURE CHANGE AT BAR 5"),
                "{items:?}"
            );
            assert!(matches!(
                v.menu.as_ref().unwrap().items[0].1,
                MenuAct::Stack(StackAct::TempoNew(b, false)) if b == 16.0
            ));
            v.menu = None;
            // The ruler's menu has them too.
            let mut out = Vec::new();
            v.mouse(
                &mouse(down, v.x_of(&g, 16.3), g.ruler.y + 10.0, false),
                r,
                &ctx,
                &mut out,
            );
            let items: Vec<String> = v
                .menu
                .as_ref()
                .unwrap()
                .items
                .iter()
                .map(|i| i.0.clone())
                .collect();
            assert!(
                items
                    .iter()
                    .any(|i| i.starts_with("ADD SIGNATURE CHANGE AT BAR 5")),
                "{items:?}"
            );
            assert!(
                items
                    .iter()
                    .any(|i| i.starts_with("ADD TEMPO CHANGE AT BAR 5")),
                "{items:?}"
            );
            v.menu = None;
        }
        // A jump at bar 5, a ramp into bar 9, a signature at bar 3.
        typed(&mut v, &mut fx, StackAct::TempoNew(16.0, false), "140");
        assert_eq!(fx.p.time.tempo.len(), 2);
        assert_eq!(
            (fx.p.time.tempo[1].beat, fx.p.time.tempo[1].bpm),
            (16.0, 140.0)
        );
        assert!(!fx.p.time.tempo[0].ramp);
        typed(&mut v, &mut fx, StackAct::TempoNew(32.0, true), "90");
        let t = &fx.p.time.tempo;
        assert_eq!(t.len(), 3);
        assert!(t[1].ramp && !t[2].ramp, "{t:?}");
        assert_eq!((t[2].beat, t[2].bpm), (32.0, 90.0));
        typed(&mut v, &mut fx, StackAct::MeterNew(8.0), "7/8");
        let m = &fx.p.time.meter;
        assert_eq!(
            (m[m.len() - 1].beat, m[m.len() - 1].num, m[m.len() - 1].den),
            (8.0, 7, 8)
        );
        // A bad tempo adds nothing.
        {
            let ctx = fx.ctx();
            let mut out = Vec::new();
            v.stack_act(&StackAct::TempoNew(48.0, false), (1.0, 1.0), &ctx, &mut out);
            v.key(&KeyEvent::text("9000"), &ctx, &mut out);
            v.key(&enter, &ctx, &mut out);
            assert!(ops(&out).is_empty());
        }
        // The wheel on the bar 5 point: one BPM up, a small step.
        let out = {
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            let range = tempo_lane::bpm_range(&ctx.project.time);
            let f = ((140.0 - range.0) / (range.1 - range.0)) as f32;
            let py = g.tempo.bottom() - 4.0 - f * (g.tempo.h - 8.0);
            let mut out = Vec::new();
            v.mouse(
                &mouse(
                    MouseEv::Wheel { dx: 0.0, dy: 1.0 },
                    v.x_of(&g, 16.0),
                    py,
                    false,
                ),
                r,
                &ctx,
                &mut out,
            );
            out
        };
        let o = ops(&out);
        assert_eq!(o.len(), 1, "{o:?}");
        let Op::Retime { time, step: true } = &o[0] else {
            panic!("{o:?}")
        };
        assert_eq!(time.tempo[1].bpm, 141.0);
        assert!(o[0].merge_key().is_some());
        fx.apply(&[Action::Op(o[0].clone())]);
        // Alt+click on the bar 9 point deletes it (the ramp then leads
        // nowhere and plays as a steady tempo).
        let out = {
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            let range = tempo_lane::bpm_range(&ctx.project.time);
            let f = ((90.0 - range.0) / (range.1 - range.0)) as f32;
            let py = g.tempo.bottom() - 4.0 - f * (g.tempo.h - 8.0);
            let down = MouseEv::Down {
                button: 1,
                double: false,
            };
            let mut out = Vec::new();
            v.mouse(&mouse(down, v.x_of(&g, 32.0), py, true), r, &ctx, &mut out);
            out
        };
        let o = ops(&out);
        let Some(Op::Retime { time, .. }) = o.first() else {
            panic!("{o:?}")
        };
        assert_eq!(time.tempo.len(), 2);
        assert_eq!(base, time.tempo[0].bpm);
    }

    /// 1.5.0 recmode: an Alt+drag on the ruler sets the punch range and
    /// switches to PUNCH RANGE, its edge drags, an Alt+click removes it
    /// (back to FROM CURSOR); the ruler menu sets it from the loop.
    #[test]
    fn the_punch_range_is_set_dragged_and_removed_on_the_ruler() {
        use crate::recmode::{mode, RecMode};
        let dir = crate::ui::edit_tests::tmpdir("punch-ruler");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        fx.p.click.record_mode = Some(RecMode::Clip.index());
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        v.mouse(
            &mouse(MouseEv::Move, 1.0, 1.0, false),
            r,
            &fx.ctx(),
            &mut out,
        );
        let g = v.geo(r, &fx.ctx());
        let y = g.ruler.y + 9.0;
        let run =
            |v: &mut RecordView, fx: &mut crate::ui::edit_tests::Fx, a: f64, b: f64, alt: bool| {
                let ctx = fx.ctx();
                let (xa, xb) = (v.x_of(&g, a), v.x_of(&g, b));
                let mut out = Vec::new();
                let down = MouseEv::Down {
                    button: 1,
                    double: false,
                };
                v.mouse(&mouse(down, xa, y, alt), r, &ctx, &mut out);
                v.mouse(&mouse(MouseEv::Drag, xb, y, alt), r, &ctx, &mut out);
                v.mouse(
                    &mouse(MouseEv::Up { button: 1 }, xb, y, alt),
                    r,
                    &ctx,
                    &mut out,
                );
                let ops: Vec<Op> = out
                    .into_iter()
                    .filter_map(|o| match o {
                        Action::Op(op) => Some(op),
                        _ => None,
                    })
                    .collect();
                assert!(ops.len() <= 1, "one undo step: {ops:?}");
                for op in &ops {
                    crate::ops::apply(&mut fx.p, op).unwrap();
                }
                ops.len()
            };
        assert_eq!(run(&mut v, &mut fx, 8.0, 16.0, true), 1);
        assert_eq!(
            (fx.p.punch.start, fx.p.punch.end, fx.p.punch.on),
            (8.0, 16.0, true)
        );
        assert_eq!(mode(&fx.p), RecMode::Range, "setting a range uses it");
        // Its out edge drags.
        assert_eq!(run(&mut v, &mut fx, 16.0, 20.0, false), 1);
        assert_eq!((fx.p.punch.start, fx.p.punch.end), (8.0, 20.0));
        // An Alt+click removes it.
        assert_eq!(run(&mut v, &mut fx, 30.0, 30.0, true), 1);
        assert!(!fx.p.punch.on);
        assert_eq!(mode(&fx.p), RecMode::Cursor);
        // The ruler menu: from the loop.
        fx.p.looping = Range {
            on: true,
            start: 4.0,
            end: 12.0,
        };
        let items = v.punch_menu(&fx.ctx());
        let (_, act) = items
            .iter()
            .find(|(t, _)| t == "PUNCH RANGE FROM THE LOOP")
            .expect("the row");
        let MenuAct::Do(op) = act else { panic!() };
        crate::ops::apply(&mut fx.p, op).unwrap();
        assert_eq!(
            (fx.p.punch.start, fx.p.punch.end, fx.p.punch.on),
            (4.0, 12.0, true)
        );
        assert_eq!(mode(&fx.p), RecMode::Range);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Record (1.4.1): a Ctrl+drag from one audio clip down over another
    /// track selects across both clips; Delete closes the gap in both by
    /// the same amount as one undo step.
    #[test]
    fn a_range_across_clips_edits_them_all_at_once() {
        use crate::ui::edit_tests::AUDIO;
        let dir = crate::ui::edit_tests::tmpdir("rec-across");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        let ti =
            fx.p.tracks
                .iter()
                .position(|t| t.clips.iter().any(|c| c.id == AUDIO))
                .unwrap();
        // A second mic: the same clip on a copy of the track, a beat later.
        let mut t2 = (*fx.p.tracks[ti]).clone();
        t2.id = 77;
        t2.name = "ROOM".into();
        let mut c2 = (*t2.clips[0]).clone();
        c2.id = 99;
        c2.start += 1.0;
        t2.clips = vec![Arc::new(c2.clone())];
        fx.p.tracks.push(Arc::new(t2));
        fx.ui.view = ViewId::Record;
        let ctx = fx.ctx();
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let g = v.geo(r, &ctx);
        let row_of = |ti: usize| {
            *g.rows
                .iter()
                .find(|row| row.kind == RowKind::Track(ti))
                .unwrap()
        };
        let (ra, rb) = (row_of(ti), row_of(ctx.project.tracks.len() - 1));
        let a = ctx.project.find_clip(AUDIO).unwrap().1.clone();
        let (b0, b1) = (a.start + 3.0, a.start + 5.0);
        let (x0, x1) = (v.x_of(&g, b0), v.x_of(&g, b1));
        let ctrl = |ev, x, y| Mouse {
            ev,
            x,
            y,
            mods: Mods {
                shift: true,
                ctrl: true,
                alt: false,
            },
        };
        let mut out = Vec::new();
        let ya = ra.y + ra.h * 0.7;
        let yb = rb.y + rb.h * 0.7;
        v.mouse(
            &ctrl(
                MouseEv::Down {
                    button: 1,
                    double: false,
                },
                x0,
                ya,
            ),
            r,
            &ctx,
            &mut out,
        );
        v.mouse(&ctrl(MouseEv::Drag, x1, yb), r, &ctx, &mut out);
        v.mouse(&ctrl(MouseEv::Up { button: 1 }, x1, yb), r, &ctx, &mut out);
        let sels = v.sels();
        assert_eq!(sels.len(), 2, "{sels:?}");
        assert_eq!(sels[1].clip, 99);
        let mut out = Vec::new();
        v.key(&KeyEvent::key(Key::Delete), &ctx, &mut out);
        let ops: Vec<&Op> = out
            .iter()
            .filter_map(|x| match x {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(ops.len(), 1, "one undo step: {ops:?}");
        let Op::Batch { ops } = ops[0] else {
            panic!("{ops:?}")
        };
        // The pieces after the range start where it began, on both tracks.
        let starts: Vec<f64> = ops
            .iter()
            .filter_map(|o| match o {
                Op::AddClip { clip, .. } | Op::SetClip { clip } => Some(clip.start),
                _ => None,
            })
            .collect();
        // (At the zero crossing of the clip clicked, the same on both.)
        let moved: Vec<f64> = starts
            .iter()
            .copied()
            .filter(|s| (*s - b0).abs() < 0.02)
            .collect();
        assert_eq!(moved.len(), 2, "{starts:?}");
        assert_eq!(moved[0], moved[1], "sample-aligned: {starts:?}");
        assert!(v.sels().is_empty(), "the selection is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Record (1.4.1): a gain envelope point drags and a double-click
    /// takes it away; the end of an overlap crossfade drags its length.
    #[test]
    fn record_drags_envelope_points_and_crossfades() {
        use crate::ui::edit_tests::AUDIO;
        let dir = crate::ui::edit_tests::tmpdir("rec-env");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.p.xfades = true;
        let rate = fx.p.sample_rate as u64;
        // The voice clip with an envelope, and a copy starting over it.
        let ti =
            fx.p.tracks
                .iter()
                .position(|t| t.clips.iter().any(|c| c.id == AUDIO))
                .unwrap();
        let mut t = (*fx.p.tracks[ti]).clone();
        let mut a = (*t.clips[0]).clone();
        if let ClipData::Audio { ext, .. } = &mut a.data {
            ext.env = vec![(rate, 0.0), (rate * 2, -6.0)];
        }
        let mut b = a.clone();
        b.id = 99;
        b.start = a.start + 2.0;
        if let ClipData::Audio { ext, .. } = &mut b.data {
            ext.env.clear();
        }
        t.clips = vec![Arc::new(a.clone()), Arc::new(b.clone())];
        fx.p.tracks[ti] = Arc::new(t);
        fx.ui.view = ViewId::Record;
        let ctx = fx.ctx();
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let g = v.geo(r, &ctx);
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(ti))
            .unwrap();
        let cr = v.clip_rect(&g, &row, &a, ctx.tm);
        let ClipData::Audio { frames, .. } = &a.data else {
            panic!()
        };
        let ppf = cr.w / *frames as f32;
        let (px, py) = (
            cr.x + rate as f32 * ppf,
            super::super::cliptools::rec_env_y(cr, 0.0),
        );
        let out = gesture(&mut v, &ctx, &[(px, py), (px + 6.0, py - 12.0)], false);
        let moved = out
            .iter()
            .find_map(|x| match x {
                Action::Op(Op::SetClip { clip }) if clip.id == AUDIO => Some(clip.clone()),
                _ => None,
            })
            .expect("the point moved");
        let ClipData::Audio { ext, .. } = &moved.data else {
            panic!()
        };
        assert_eq!(ext.env.len(), 2);
        assert!(ext.env[0].1 > 1.0, "louder: {:?}", ext.env);
        assert!(ext.env[0].0 > rate, "later: {:?}", ext.env);
        // A double-click takes it away.
        let out = gesture(&mut v, &ctx, &[(px, py)], true);
        assert!(out.iter().any(|x| matches!(
            x,
            Action::Op(Op::SetClip { clip }) if clip.id == AUDIO
                && matches!(&clip.data, ClipData::Audio { ext, .. } if ext.env.len() == 1)
        )));
        // The crossfade where the copy starts: drag its end in.
        let hit = super::super::cliptools::xfade_spans(
            &ctx.project.tracks[ti],
            |c| v.clip_rect(&g, &row, c, ctx.tm),
            &ctx,
            None,
        );
        assert_eq!(hit.len(), 1);
        let h = hit[0];
        assert_eq!(h.clip, 99);
        let y = h.r.cy();
        let out = gesture(&mut v, &ctx, &[(h.r.right(), y), (h.r.x + 40.0, y)], false);
        let n = out
            .iter()
            .find_map(|x| match x {
                Action::Op(Op::SetClip { clip }) if clip.id == 99 => Some(clip.clone()),
                _ => None,
            })
            .expect("a crossfade length");
        let ClipData::Audio { ext, .. } = &n.data else {
            panic!()
        };
        let want = (40.0 / h.ppf) as u64;
        let got = ext.xfade.expect("a length");
        assert!(got.abs_diff(want) < rate / 100, "{got} vs {want}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_drag_on_an_empty_instrument_lane_draws_a_new_clip() {
        let dir = crate::ui::edit_tests::tmpdir("newclip");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        // 1.6.2 snap: SNAP BAR draws whole bars (SNAP GRID: below).
        fx.ui.bar = true;
        let ctx = fx.ctx();
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        v.mouse(&mouse(MouseEv::Move, 1.0, 1.0, false), r, &ctx, &mut out);
        let g = v.geo(r, &ctx);
        // The first instrument track, after the end of the song.
        let (ti, row) = g
            .rows
            .iter()
            .find_map(|row| match row.kind {
                RowKind::Track(i) if ctx.project.tracks[i].kind == TrackKind::Instrument => {
                    Some((i, *row))
                }
                _ => None,
            })
            .unwrap();
        let id = ctx.project.tracks[ti].id;
        let end = ctx.project.end_beat(ctx.tm);
        let bar = ctx.tm.bar_len(0.0);
        // Scroll so the end of the song is on screen.
        v.scroll_x = (end - bar).max(0.0);
        let y = row.y + row.h * 0.5;
        let x_of = |v: &RecordView, b: f64| v.x_of(&g, b);
        let a = x_of(&v, end + bar * 1.2);
        let b = x_of(&v, end + bar * 2.6);
        let out = gesture(&mut v, &ctx, &[(a, y), ((a + b) / 2.0, y), (b, y)], false);
        let made: Vec<(u32, f64, f64)> = out
            .iter()
            .filter_map(|o| match o {
                Action::Op(Op::AddClip { track, clip }) => match &clip.data {
                    ClipData::Midi { len, .. } => Some((*track, clip.start, *len)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(made.len(), 1, "{out:?}");
        let (t, start, len) = made[0];
        assert_eq!(t, id);
        // Whole bars: from the bar the drag began in to the end of the
        // bar it ended in (two bars).
        let first = ctx.tm.bar_start(ctx.tm.bar_of(end + bar * 1.2).0);
        assert!((start - first).abs() < 1e-6, "{start} {first}");
        assert!((len - 2.0 * bar).abs() < 1e-6, "{len}");
        assert!(out
            .iter()
            .any(|o| matches!(o, Action::EditNewClip { track, .. } if *track == id)));
        // A click (no drag) makes no clip.
        let out = gesture(&mut v, &ctx, &[(a, y), (a + 2.0, y)], false);
        assert!(!out
            .iter()
            .any(|o| matches!(o, Action::Op(Op::AddClip { .. }))));
        // A double-click makes one bar.
        let out = gesture(&mut v, &ctx, &[(b, y)], true);
        let len = out.iter().find_map(|o| match o {
            Action::Op(Op::AddClip { clip, .. }) => match &clip.data {
                ClipData::Midi { len, .. } => Some(*len),
                _ => None,
            },
            _ => None,
        });
        assert_eq!(len, Some(bar));
        // 1.6.2 snap: SNAP GRID draws on the grid, FREE as dragged.
        let mut fx2 = crate::ui::edit_tests::demo(&dir);
        fx2.ui.adaptive = false;
        fx2.ui.grid = 0.25;
        let ctx2 = fx2.ctx();
        let out = gesture(&mut v, &ctx2, &[(a, y), ((a + b) / 2.0, y), (b, y)], false);
        let got = out.iter().find_map(|o| match o {
            Action::Op(Op::AddClip { clip, .. }) => match &clip.data {
                ClipData::Midi { len, .. } => Some((clip.start, *len)),
                _ => None,
            },
            _ => None,
        });
        let (gs, gl) = got.expect("a clip on the grid");
        assert!(gs > first + 1e-6, "{gs} starts inside the bar");
        assert!(((gs * 4.0) - (gs * 4.0).round()).abs() < 1e-6, "{gs}");
        assert!(((gl * 4.0) - (gl * 4.0).round()).abs() < 1e-6, "{gl}");
        let mut fx3 = crate::ui::edit_tests::demo(&dir);
        fx3.ui.snap = false;
        let ctx3 = fx3.ctx();
        let out = gesture(&mut v, &ctx3, &[(a, y), ((a + b) / 2.0, y), (b, y)], false);
        let got = out.iter().find_map(|o| match o {
            Action::Op(Op::AddClip { clip, .. }) => Some(clip.start),
            _ => None,
        });
        let fs = got.expect("a free clip");
        let want = v.beat_of(&g, a);
        assert!((fs - want).abs() < 1e-3, "{fs} {want}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 1.6.2 snap
    #[test]
    fn the_snap_chip_cycles_and_the_grid_keys_follow() {
        let dir = crate::ui::edit_tests::tmpdir("snapchip");
        let fx = crate::ui::edit_tests::demo(&dir);
        let ctx = fx.ctx();
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        v.mouse(&mouse(MouseEv::Move, 1.0, 1.0, false), r, &ctx, &mut out);
        let g = v.geo(r, &ctx);
        let b = v.tool_buttons(&g);
        let modes = |out: &[Action]| -> Vec<super::super::snap::SnapMode> {
            out.iter()
                .filter_map(|a| match a {
                    Action::Ui(UiChange::SnapMode(m)) => Some(*m),
                    _ => None,
                })
                .collect()
        };
        // GRID (the default) -> BAR on a click, -> FREE on a right click.
        assert_eq!(ctx.ui.snap_mode(), super::super::snap::SnapMode::Grid);
        let out = gesture(&mut v, &ctx, &[(b[0].cx(), b[0].cy())], false);
        assert_eq!(modes(&out), vec![super::super::snap::SnapMode::Bar]);
        let mut out = Vec::new();
        let down = MouseEv::Down {
            button: 3,
            double: false,
        };
        v.mouse(&mouse(down, b[0].cx(), b[0].cy(), false), r, &ctx, &mut out);
        let up = MouseEv::Up { button: 3 };
        v.mouse(&mouse(up, b[0].cx(), b[0].cy(), false), r, &ctx, &mut out);
        assert_eq!(modes(&out), vec![super::super::snap::SnapMode::Free]);
        // Keys: 5 is 1/16, 0 ADAPTIVE, Shift+T triplets.
        let key = |v: &mut RecordView, t: &str, shift: bool| {
            let mut k = key_ev(t, false, false);
            k.shift = shift;
            let mut out = Vec::new();
            v.key(&k, &ctx, &mut out);
            out
        };
        let out = key(&mut v, "5", false);
        assert!(
            out.iter()
                .any(|a| matches!(a, Action::Ui(UiChange::Grid(g)) if *g == 0.25)),
            "{out:?}"
        );
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Ui(UiChange::Adaptive(false)))));
        let out = key(&mut v, "0", false);
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Ui(UiChange::Adaptive(true)))));
        let out = key(&mut v, "T", true);
        assert!(
            out.iter().any(|a| matches!(a, Action::Ui(UiChange::Grid(g)) if (*g - 0.25 * 2.0 / 3.0).abs() < 1e-9)),
            "{out:?}"
        );
        // The chip names the ADAPTIVE grid at this zoom.
        super::super::snap::set_view(v.ppb, false);
        let l = grid_label(&ctx);
        assert!(l.contains('/'), "{l}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_ctrl_drag_on_empty_lanes_makes_a_time_range_ctrl_j_glues_it() {
        let dir = crate::ui::edit_tests::tmpdir("trange");
        let fx = crate::ui::edit_tests::demo(&dir);
        let ctx = fx.ctx();
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        v.mouse(&mouse(MouseEv::Move, 1.0, 1.0, false), r, &ctx, &mut out);
        let g = v.geo(r, &ctx);
        let row = *g
            .rows
            .iter()
            .find(|row| matches!(row.kind, RowKind::Track(_)))
            .unwrap();
        let end = ctx.project.end_beat(ctx.tm);
        let bar = ctx.tm.bar_len(0.0);
        v.scroll_x = (end - bar).max(0.0);
        let y = row.y + row.h * 0.5;
        let a = v.x_of(&g, end + bar * 0.5);
        let b = v.x_of(&g, end + bar * 2.0);
        let ctrl = |ev, x, y| Mouse {
            ev,
            x,
            y,
            mods: Mods {
                shift: false,
                ctrl: true,
                alt: false,
            },
        };
        let mut out = Vec::new();
        let down = MouseEv::Down {
            button: 1,
            double: false,
        };
        v.mouse(&ctrl(down, a, y), r, &ctx, &mut out);
        v.mouse(&ctrl(MouseEv::Drag, b, y), r, &ctx, &mut out);
        v.mouse(&ctrl(MouseEv::Up { button: 1 }, b, y), r, &ctx, &mut out);
        let (b0, b1, tracks) = v.trange.clone().expect("a time range");
        assert!(b1 > b0 && b0 >= end, "{b0} {b1}");
        assert_eq!(tracks.len(), 1);
        assert!(!out
            .iter()
            .any(|o| matches!(o, Action::Op(Op::AddClip { .. }))));
        let mut out = Vec::new();
        v.key(&key_ev("j", true, false), &ctx, &mut out);
        assert!(
            out.iter()
                .any(|o| matches!(o, Action::Send(ToEngine::Glue { range: Some(_), .. }))),
            "{out:?}"
        );
        assert!(v.trange.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shift_turns_the_snap_the_other_way_and_magnets_catch() {
        let dir = crate::ui::edit_tests::tmpdir("snapshift");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.adaptive = false;
        fx.ui.grid = 1.0;
        fx.ui.magnetic = false;
        let ctx = fx.ctx();
        super::super::snap::set_view(40.0, false);
        let free = ctx.project.free_time();
        assert_eq!(snap(2.3, &ctx, free), 2.0);
        super::super::snap::set_view(40.0, true);
        assert!((snap(2.3, &ctx, free) - 2.3).abs() < 1e-9, "Shift: free");
        // FREE with Shift snaps to the grid.
        fx.ui.snap = false;
        let ctx = fx.ctx();
        assert_eq!(snap(2.3, &ctx, free), 2.0);
        super::super::snap::set_view(40.0, false);
        assert!((snap(2.3, &ctx, free) - 2.3).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 1.6.2 int: a clip on a track hidden in Record is not a magnet.
    #[test]
    fn a_hidden_tracks_clips_are_no_magnets() {
        let dir = crate::ui::edit_tests::tmpdir("snaphidden");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.clips.clear();
        // A clip edge no other magnet shares.
        let others = |p: &Project, id: u32| -> Vec<f64> {
            let mut v: Vec<f64> = p.markers.iter().map(|m| m.beat).collect();
            v.extend([0.0, p.looping.start, p.looping.end]);
            for t in p.tracks.iter().filter(|t| t.id != id) {
                for c in &t.clips {
                    v.push(c.start);
                }
            }
            v
        };
        let mut pick = None;
        for t in &fx.p.tracks {
            let o = others(&fx.p, t.id);
            if let Some(c) = t
                .clips
                .iter()
                .find(|c| o.iter().all(|b| (b - c.start).abs() > 1e-6))
            {
                pick = Some((t.id, c.start));
                break;
            }
        }
        let (id, edge) = pick.expect("a clip with an edge of its own");
        let has = |fx: &crate::ui::edit_tests::Fx| {
            let ctx = fx.ctx();
            magnets(&ctx).iter().any(|b| (*b - edge).abs() < 1e-9)
        };
        assert!(has(&fx), "a shown clip edge is a magnet");
        let t = std::sync::Arc::make_mut(fx.p.tracks.iter_mut().find(|t| t.id == id).unwrap());
        t.x.hide = crate::model::HIDE_RECORD;
        assert!(!has(&fx), "a hidden clip edge is no magnet");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_songs_row_makes_moves_and_retimes_songs() {
        let dir = crate::ui::edit_tests::tmpdir("songsrow");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.p.parts.clear();
        fx.p.songs.clear();
        fx.p.time = Time::default();
        fx.tm = TempoMap::new(&fx.p.time, fx.p.sample_rate);
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        v.scroll_x = 0.0;
        let (y, xs) = {
            let ctx = fx.ctx();
            let mut out = Vec::new();
            v.mouse(&mouse(MouseEv::Move, 1.0, 1.0, false), r, &ctx, &mut out);
            let g = v.geo(r, &ctx);
            assert!(g.songs.bottom() <= g.parts.y && g.ruler.bottom() <= g.songs.y);
            assert!(g.parts.bottom() <= g.body.y);
            (g.songs.cy(), [8.5, 20.0, 24.0].map(|b| v.x_of(&g, b)))
        };
        // A double-click on an empty stretch: a song of 8 bars at bar 3.
        let out = gesture(&mut v, &fx.ctx(), &[(xs[0], y)], true);
        fx.apply(&out);
        assert_eq!(fx.p.songs.len(), 1, "{out:?}");
        let s = fx.p.songs[0].clone();
        assert_eq!((s.start, s.end, s.name.as_str()), (8.0, 40.0, "SONG 1"));
        // Dragged by its middle one bar later.
        let out = gesture(&mut v, &fx.ctx(), &[(xs[1], y), (xs[2], y)], false);
        fx.apply(&out);
        assert_eq!((fx.p.songs[0].start, fx.p.songs[0].end), (12.0, 44.0));
        // Its end one bar further.
        let (ex, ex2) = {
            let ctx = fx.ctx();
            let g = v.geo(r, &ctx);
            (v.x_of(&g, 44.0) - 2.0, v.x_of(&g, 48.0) - 2.0)
        };
        let out = gesture(&mut v, &fx.ctx(), &[(ex, y), (ex2, y)], false);
        fx.apply(&out);
        assert_eq!((fx.p.songs[0].start, fx.p.songs[0].end), (12.0, 48.0));
        // Its tempo: a change at its start, back to 120 at its end.
        let id = fx.p.songs[0].id;
        let mut out = Vec::new();
        song_field_done(id, SongField::Bpm, "90", &fx.ctx(), &mut out);
        song_field_done(id, SongField::Key, "d minor", &fx.ctx(), &mut out);
        fx.apply(&out);
        assert_eq!(crate::songs::tempo_of(&fx.p.time, 12.0), 90.0);
        assert_eq!(crate::songs::tempo_of(&fx.p.time, 48.0), 120.0);
        assert_eq!(fx.p.songs[0].key, "d minor");
        let ctx = fx.ctx();
        let info = super::super::songs_lane::info(&ctx, &ctx.project.songs[0]);
        assert_eq!(info, "90 BPM · 4/4 · D MINOR");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tm() -> TempoMap {
        TempoMap::new(&Time::default(), 48000)
    }

    #[test]
    fn trimming_a_midi_clip_keeps_the_notes_in_place() {
        let c = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 1,
            start: 4.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: None,
                len: 8.0,
                takes: vec![MidiTake {
                    notes: vec![Note(0.5, 0.5, 60, 100, 0), Note(3.0, 1.0, 62, 100, 0)],
                    cc: vec![],
                }],
            },
        };
        let n = trim_clip(&c, true, 6.0, &tm()).unwrap();
        assert_eq!(n.start, 6.0);
        let m = n.midi().unwrap();
        // The first note ended before the new start and is gone; the
        // second still plays at beat 7.
        assert_eq!(m.notes.len(), 1);
        assert_eq!(n.start + m.notes[0].start(), 7.0);
        assert_eq!(clip_end(&n, &tm()), 12.0);
        let r = trim_clip(&c, false, 10.0, &tm()).unwrap();
        assert_eq!(clip_end(&r, &tm()), 10.0);
    }

    #[test]
    fn trimming_an_audio_clip_moves_its_source() {
        let c = Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 1,
            start: 2.0,
            name: String::new(),
            mute: false,
            take: 0,
            data: ClipData::Audio {
                frames: 96000,
                takes: vec![AudioTake {
                    file: "a.wav".into(),
                    src: 0,
                }],
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
        };
        // 120 BPM: a beat is 24000 frames.
        let n = trim_clip(&c, true, 3.0, &tm()).unwrap();
        assert_eq!(n.start, 3.0);
        match &n.data {
            ClipData::Audio { frames, takes, .. } => {
                assert_eq!(*frames, 72000);
                assert_eq!(takes[0].src, 24000);
            }
            _ => unreachable!(),
        }
        // Not before the start of the file.
        let e = trim_clip(&c, true, 0.0, &tm()).unwrap();
        assert_eq!(e.start, 2.0);
    }

    #[test]
    fn lane_values_round_trip() {
        let p = Project::new("t");
        for (t, v) in [
            (Target::Volume, -6.0f32),
            (Target::Pan, 0.5),
            (Target::Send(0), -20.0),
        ] {
            let n = lane_norm(&t, v, &p);
            assert!((lane_value(&t, n, &p) - v).abs() < 0.01);
        }
    }

    fn full_meters(fx: &mut crate::ui::edit_tests::Fx) {
        fx.st.meters =
            fx.p.tracks
                .iter()
                .map(|t| crate::ipc::TrackMeter {
                    id: t.id,
                    l: 1.0,
                    r: 1.0,
                    input: 1.0,
                    gr: 0.0,
                    harm: -120.0,
                })
                .collect();
    }

    #[test]
    fn a_half_hidden_rows_meter_stays_inside_the_track_list() {
        use niruaudio::gui::canvas::{Canvas, Fonts};
        let dir = crate::ui::edit_tests::tmpdir("meterclip");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        full_meters(&mut fx);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        // Cut the list in the middle of the second track's row.
        let g = v.geo(R::new(0.0, 0.0, 1366.0, 2000.0), &fx.ctx());
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(1))
            .unwrap();
        let r = R::new(0.0, 0.0, 1366.0, (row.y + row.h * 0.5).round());
        let mut pm = tiny_skia::Pixmap::new(1366, 900).unwrap();
        let mut fonts = Fonts::new();
        {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            v.draw(&mut c, r, &fx.ctx());
        }
        // What lies below the view (the Edit panel there) is marked.
        let w = pm.width() as usize;
        let below = r.bottom() as usize;
        for px in pm.data_mut()[below * w * 4..].chunks_mut(4) {
            px.copy_from_slice(&[1, 2, 3, 255]);
        }
        let drawn = {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            v.overlay(&mut c, r, &fx.ctx())
        };
        let g = v.geo(r, &fx.ctx());
        assert!(drawn.iter().all(|d| d.bottom() <= g.body.bottom() + 0.01));
        assert!(
            pm.data()[below * w * 4..]
                .chunks(4)
                .all(|px| px == [1, 2, 3, 255]),
            "a meter drew below the track list"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_track_menu_and_tooltips_are_kept_on_top() {
        use niruaudio::gui::canvas::{Canvas, Fonts};
        let dir = crate::ui::edit_tests::tmpdir("ontop");
        let fx = crate::ui::edit_tests::demo(&dir);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, r, &fx.ctx());
        let g = v.geo(r, &fx.ctx());
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(0))
            .unwrap();
        let mut out = Vec::new();
        v.mouse(
            &mouse(
                MouseEv::Down {
                    button: 3,
                    double: false,
                },
                g.body.x + 60.0,
                row.y + 8.0,
                false,
            ),
            r,
            &fx.ctx(),
            &mut out,
        );
        let at = v.track_menu_rect().expect("the track menu");
        let _ = w::take_on_top();
        v.draw(&mut c, r, &fx.ctx());
        let tops = w::take_on_top();
        assert!(
            tops.iter().any(|t| t.x <= at.x
                && t.y <= at.y
                && t.right() >= at.right()
                && t.bottom() >= at.bottom()),
            "{tops:?} {at:?}"
        );
        // A tooltip is kept on top too.
        w::tooltip(
            &mut c,
            R::new(100.0, 100.0, 20.0, 20.0),
            r,
            fx.ctx().pal,
            "tip",
        );
        assert_eq!(w::take_on_top().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_right_click_on_a_clip_opens_the_clip_menu_on_top() {
        use crate::ui::clipmenu::ClipAct;
        use crate::ui::menu::Row;
        use niruaudio::gui::canvas::{Canvas, Fonts};
        let dir = crate::ui::edit_tests::tmpdir("clipmenu");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1280.0, 640.0);
        let mut pm = tiny_skia::Pixmap::new(1280, 640).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, r, &fx.ctx());
        let g = v.geo(r, &fx.ctx());
        let ti = fx.p.track_index(2).unwrap();
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(ti))
            .unwrap();
        let (x, y) = (v.x_of(&g, 1.0), row.y + row.h * 0.5);
        let mut out = Vec::new();
        v.mouse(
            &mouse(
                MouseEv::Down {
                    button: 3,
                    double: false,
                },
                x,
                y,
                false,
            ),
            r,
            &fx.ctx(),
            &mut out,
        );
        assert!(
            out.iter().all(|a| !matches!(a, Action::Op(_))),
            "a right click changes nothing by itself"
        );
        assert!(out.iter().any(
            |a| matches!(a, Action::SelectClips(v) if v == &vec![crate::ui::edit_tests::MELODY])
        ));
        fx.ui.clips = vec![crate::ui::edit_tests::MELODY];
        let rects = v.clip_menu_rects();
        let at = rects[0];
        assert!(at.right() <= r.right() && at.bottom() <= r.bottom());
        let _ = w::take_on_top();
        v.draw(&mut c, r, &fx.ctx());
        let tops = w::take_on_top();
        assert!(tops
            .iter()
            .any(|t| t.x <= at.x && t.bottom() >= at.bottom()));
        // DELETE from the menu: one op.
        let (_, m) = v.clip_menu.as_ref().unwrap();
        let i = m
            .rows
            .iter()
            .position(|r| {
                matches!(
                    r,
                    Row::Item {
                        act: Some(ClipAct::Delete),
                        ..
                    }
                )
            })
            .unwrap();
        let dr = m.row_rect(i);
        let mut out = Vec::new();
        v.mouse(
            &mouse(
                MouseEv::Down {
                    button: 1,
                    double: false,
                },
                dr.cx(),
                dr.cy(),
                false,
            ),
            r,
            &fx.ctx(),
            &mut out,
        );
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Op(Op::RemoveClips { ids }) if ids == &vec![crate::ui::edit_tests::MELODY])));
        assert!(v.clip_menu.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_clips_take_menus_ranges_copies_splits_and_loops() {
        use crate::ui::edit_tests::{AUDIO, MELODY};
        let dir = crate::ui::edit_tests::tmpdir("rec-audio14");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.zero = false;
        fx.ui.snap = false;
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1280.0, 640.0);
        let row_of = |v: &RecordView, fx: &crate::ui::edit_tests::Fx, id: u32| {
            let g = v.geo(r, &fx.ctx());
            let ti = fx.p.track_index(fx.p.find_clip(id).unwrap().0.id).unwrap();
            *g.rows
                .iter()
                .find(|row| row.kind == RowKind::Track(ti))
                .unwrap()
        };
        let m = |ev, x, y, ctrl, alt| Mouse {
            ev,
            x,
            y,
            mods: Mods {
                shift: false,
                ctrl,
                alt,
            },
        };
        let down = |b: u8| MouseEv::Down {
            button: b,
            double: false,
        };
        let run = |v: &mut RecordView, fx: &crate::ui::edit_tests::Fx, ms: &[Mouse]| {
            let mut out = Vec::new();
            for e in ms {
                v.mouse(e, r, &fx.ctx(), &mut out);
            }
            out
        };
        let opn = |out: &[Action]| out.iter().filter(|a| matches!(a, Action::Op(_))).count();
        let row = row_of(&v, &fx, AUDIO);
        let g = v.geo(r, &fx.ctx());
        let body = row.y + row.h * 0.75;
        let (x6, x7, x8) = (v.x_of(&g, 6.0), v.x_of(&g, 7.0), v.x_of(&g, 8.0));
        let xm = v.x_of(&g, fx.clip(MELODY).start + 1.0);
        // A right click low on the wave opens the clip menu; a right click
        // on another clip while it is open opens that clip's menu.
        run(&mut v, &fx, &[m(down(3), x6, body, false, false)]);
        assert_eq!(v.clip_menu.as_ref().map(|c| c.0), Some(AUDIO));
        let mrow = row_of(&v, &fx, MELODY);
        run(
            &mut v,
            &fx,
            &[m(down(3), xm, mrow.y + mrow.h * 0.8, false, false)],
        );
        assert_eq!(v.clip_menu.as_ref().map(|c| c.0), Some(MELODY), "reopened");
        v.clip_menu = None;
        // Ctrl+drag selects a range; Delete takes it out (one step).
        fx.ui.clips = vec![AUDIO];
        run(
            &mut v,
            &fx,
            &[
                m(down(1), x6, body, true, false),
                m(MouseEv::Drag, x7, body, true, false),
                m(MouseEv::Drag, x8, body, true, false),
                m(MouseEv::Up { button: 1 }, x8, body, true, false),
            ],
        );
        let s = v.sel.expect("a range");
        assert_eq!(s.clip, AUDIO);
        let mut out = Vec::new();
        v.key(&KeyEvent::key(Key::Delete), &fx.ctx(), &mut out);
        assert_eq!(opn(&out), 1);
        fx.apply(&out);
        assert!(v.sel.is_none());
        let n =
            fx.p.track(fx.p.find_clip(AUDIO).unwrap().0.id)
                .unwrap()
                .clips
                .len();
        // Alt+drag copies the clip; Alt+click splits it.
        let row = row_of(&v, &fx, AUDIO);
        let body = row.y + row.h * 0.75;
        let x = v.x_of(&g, 5.0);
        let out = run(
            &mut v,
            &fx,
            &[
                m(down(1), x, body, false, true),
                m(MouseEv::Drag, x + 40.0, body, false, true),
                m(MouseEv::Drag, x + 300.0, body, false, true),
                m(MouseEv::Up { button: 1 }, x + 300.0, body, false, true),
            ],
        );
        assert!(out.iter().any(
            |a| matches!(a, Action::Op(Op::Batch { ops }) if matches!(ops[0], Op::AddClip { .. }))
        ));
        fx.apply(&out);
        let tid = fx.p.find_clip(AUDIO).unwrap().0.id;
        assert_eq!(fx.p.track(tid).unwrap().clips.len(), n + 1);
        let out = run(
            &mut v,
            &fx,
            &[
                m(down(1), x, body, false, true),
                m(MouseEv::Up { button: 1 }, x, body, false, true),
            ],
        );
        assert!(out.iter().any(|a| matches!(a, Action::Op(Op::SplitClips { ids, at }) if ids == &vec![AUDIO] && (*at - 5.0).abs() < 0.02)));
        // The loop corner of an audio clip loops it (no copies).
        let c = fx.clip(AUDIO);
        let cr = v.clip_rect(&g, &row, &c, &fx.tm);
        let out = run(
            &mut v,
            &fx,
            &[
                m(down(1), cr.right() - 6.0, cr.y + 6.0, false, false),
                m(MouseEv::Drag, cr.right() + 100.0, cr.y + 6.0, false, false),
                m(
                    MouseEv::Up { button: 1 },
                    cr.right() + 100.0,
                    cr.y + 6.0,
                    false,
                    false,
                ),
            ],
        );
        fx.apply(&out);
        assert!(crate::audioedit::repeats(&fx.clip(AUDIO)), "{out:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn meters_show_the_input_only_while_armed_or_monitoring() {
        let mut t = Track::new(1, "VOC", TrackKind::Audio);
        let m = crate::ipc::TrackMeter {
            id: 1,
            l: 0.0,
            r: 0.0,
            input: 0.5,
            gr: 0.0,
            harm: -120.0,
        };
        // Stopped, not armed, monitoring on auto: the room is not shown.
        assert_eq!(w::track_level(&t, Some(&m)), (0.0, 0.0, false));
        t.arm = true;
        assert_eq!(w::track_level(&t, Some(&m)), (0.5, 0.5, true));
        t.arm = false;
        t.monitor = Monitor::On;
        assert_eq!(w::track_level(&t, Some(&m)), (0.5, 0.5, true));
        t.monitor = Monitor::Off;
        assert!(!w::track_level(&t, Some(&m)).2);
        // An instrument's meter is its playback, armed or not.
        let mut i = Track::new(2, "SYNTH", TrackKind::Instrument);
        i.arm = true;
        assert!(!w::shows_input(&i));
    }

    #[test]
    fn the_gain_label_sits_inside_the_clip() {
        let inner = R::new(100.0, 50.0, 300.0, 60.0);
        for gy in [50.0, 60.0, 80.0, 105.0, 110.0] {
            let l = gain_label_rect(400.0, inner, gy, 40.0);
            assert!(l.x >= inner.x && l.right() <= inner.right(), "{l:?}");
            assert!(l.y >= inner.y && l.bottom() <= inner.bottom(), "{gy} {l:?}");
            // Beside the line, not across it.
            assert!(
                gy <= l.y || gy >= l.bottom() || l.y <= inner.y + 1.0,
                "{gy} {l:?}"
            );
        }
    }

    #[test]
    fn a_stopped_project_with_only_room_on_its_inputs_goes_quiet() {
        use niruaudio::gui::canvas::{Canvas, Fonts};
        let dir = crate::ui::edit_tests::tmpdir("quiet");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        // Stopped: every input hears the room, nothing plays, nothing armed.
        full_meters(&mut fx);
        for m in fx.st.meters.iter_mut() {
            m.l = 0.0;
            m.r = 0.0;
        }
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        v.draw(&mut c, r, &fx.ctx());
        v.overlay(&mut c, r, &fx.ctx());
        assert!(!v.animating(), "Record keeps the frame ticking");
        let mut mv = crate::ui::mix::MixView::new(Default::default());
        mv.draw(&mut c, r, &fx.ctx());
        mv.overlay(&mut c, r, &fx.ctx());
        assert!(!mv.animating(), "Mix keeps the frame ticking");
        // Armed, the input is what the meter shows (and it moves).
        let audio =
            fx.p.tracks
                .iter()
                .position(|t| t.kind == TrackKind::Audio)
                .unwrap();
        std::sync::Arc::make_mut(&mut fx.p.tracks[audio]).arm = true;
        v.overlay(&mut c, r, &fx.ctx());
        assert!(v.animating());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 1.5.1 clock
    #[test]
    fn the_time_row_sits_under_the_ruler_goes_to_its_time_and_stays_still() {
        use niruaudio::gui::canvas::{Canvas, Fonts};
        let dir = crate::ui::edit_tests::tmpdir("timerow");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        assert!(fx.ui.time_row, "the TIME row is on by default");
        let g = v.geo(r, &fx.ctx());
        assert_eq!(g.time.y, g.ruler.bottom());
        assert!(g.time.h > 0.0);
        // Stopped: drawing it asks for no frames, and the moving layer
        // looks the same twice (nothing per frame).
        v.draw(&mut c, r, &fx.ctx());
        v.overlay(&mut c, r, &fx.ctx());
        assert!(!v.animating(), "the TIME row keeps the frame ticking");
        assert_eq!(v.overlay_look(r, &fx.ctx()), v.overlay_look(r, &fx.ctx()));
        // A click goes to the exact time under the mouse (no snap).
        let x = v.x_of(&g, 5.37);
        let mut out = Vec::new();
        v.mouse(
            &mouse(
                MouseEv::Down {
                    button: 1,
                    double: false,
                },
                x,
                g.time.cy(),
                false,
            ),
            r,
            &fx.ctx(),
            &mut out,
        );
        let beat = out.iter().find_map(|a| match a {
            Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Locate { beat },
            }) => Some(*beat),
            _ => None,
        });
        assert!((beat.expect("locates") - 5.37).abs() < 0.05, "{beat:?}");
        // The tooltip names the bar and the time there.
        let tip = v
            .stack_tip(&g, &fx.ctx(), x, g.ruler.cy())
            .expect("a tip")
            .0;
        assert!(tip.starts_with("BAR 2.2") && tip.contains("BPM"), "{tip}");
        // Switched off, the row is gone and the tracks move up.
        fx.ui.time_row = false;
        let g2 = v.geo(r, &fx.ctx());
        assert_eq!(g2.time.h, 0.0);
        assert_eq!(g2.body.y, g.body.y - g.time.h);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_lyrics_lane_writes_moves_and_deletes_lines() {
        use niruaudio::gui::canvas::Fonts;
        let dir = crate::ui::edit_tests::tmpdir("lyrics");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut out = Vec::new();
        v.mouse(
            &mouse(MouseEv::Move, 1.0, 1.0, false),
            r,
            &fx.ctx(),
            &mut out,
        );
        let g = v.geo(r, &fx.ctx());
        // 1.6.5 tracks: the empty lane is thin.
        assert_eq!(g.lyrics.h, crate::ui::lanes::THIN);
        assert_eq!(g.body.y, g.lyrics.bottom());
        v.scroll_x = 0.0;
        let bar = fx.tm.bar_len(0.0);
        let (x, y) = (v.x_of(&g, bar), g.lyrics.cy());
        // A double-click on the empty lane opens a line there.
        gesture(&mut v, &fx.ctx(), &[(x, y)], true);
        assert!(
            matches!(&v.rename, Some((Rename::NewLyric(b, LyricKind::Lyric), _, _)) if (b - bar).abs() < 1e-9)
        );
        // Pasted lines: one per bar.
        let mut out = Vec::new();
        v.key(
            &KeyEvent::paste("the first line\nthe second line\n"),
            &fx.ctx(),
            &mut out,
        );
        v.key(&KeyEvent::key(Key::Enter), &fx.ctx(), &mut out);
        fx.apply(&out);
        let lines = |p: &Project| -> Vec<(f64, String)> {
            p.lyrics.iter().map(|l| (l.beat, l.text.clone())).collect()
        };
        assert_eq!(
            lines(&fx.p),
            vec![
                (bar, "the first line".to_string()),
                (2.0 * bar, "the second line".to_string())
            ]
        );
        // The lane now has two rows; draw it so the items can be hit.
        let g = v.geo(r, &fx.ctx());
        assert_eq!(g.lyrics.h, lyrics_lane::FULL_H);
        let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
        let mut fonts = Fonts::new();
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, r, &fx.ctx());
        // Drag the second line a bar on.
        let y = g.lyrics.bottom() - 6.0;
        let x0 = v.x_of(&g, 2.0 * bar) + 10.0;
        let x1 = v.x_of(&g, 3.0 * bar) + 10.0;
        let out = gesture(&mut v, &fx.ctx(), &[(x0, y), (x1, y)], false);
        fx.apply(&out);
        assert_eq!(lines(&fx.p)[1], (3.0 * bar, "the second line".to_string()));
        // Shift+double-click on the chord row writes a chord.
        let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
        v.draw(&mut c, r, &fx.ctx());
        let mut out = Vec::new();
        let mut m = mouse(
            MouseEv::Down {
                button: 1,
                double: true,
            },
            x,
            g.lyrics.y + 4.0,
            false,
        );
        m.mods.shift = false;
        v.mouse(&m, r, &fx.ctx(), &mut out);
        assert!(matches!(
            &v.rename,
            Some((Rename::NewLyric(_, LyricKind::Chord), _, _))
        ));
        v.key(&key_ev("A", false, false), &fx.ctx(), &mut out);
        v.key(&key_ev("m", false, false), &fx.ctx(), &mut out);
        v.key(&KeyEvent::key(Key::Enter), &fx.ctx(), &mut out);
        fx.apply(&out);
        let chord =
            fx.p.lyrics
                .iter()
                .find(|l| l.kind == LyricKind::Chord)
                .unwrap();
        assert_eq!((chord.beat, chord.text.as_str()), (bar, "Am"));
        // Editing a line to nothing deletes it; undo would bring it back
        // (one Op).
        let id =
            fx.p.lyrics
                .iter()
                .find(|l| l.text == "the first line")
                .unwrap()
                .id;
        v.edit_lyric(id, &fx.ctx());
        let mut out = Vec::new();
        v.key(&key_ev("a", true, false), &fx.ctx(), &mut out);
        v.key(&KeyEvent::key(Key::Backspace), &fx.ctx(), &mut out);
        v.key(&KeyEvent::key(Key::Enter), &fx.ctx(), &mut out);
        let ops = out.iter().filter(|a| matches!(a, Action::Op(_))).count();
        assert_eq!(ops, 1);
        fx.apply(&out);
        assert!(fx.p.lyrics.iter().all(|l| l.id != id));
        let _ = std::fs::remove_dir_all(dir);
    }

    // 1.6.2 folders
    #[test]
    fn folders_indent_close_hide_and_take_dropped_tracks_in_record() {
        use crate::model::{HIDE_MIX, HIDE_RECORD};
        let dir = crate::ui::edit_tests::tmpdir("folders-rec");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        // DRONE and MELODY into a folder.
        fx.apply(&[Action::Op(Op::NewFolder {
            ids: vec![1, 2],
            name: "PADS".into(),
            index: None,
        })]);
        let f = fx.p.tracks[0].id;
        assert!(fx.p.tracks[0].x.folder);
        let mut v = RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())));
        let r = R::new(0.0, 0.0, 1366.0, 800.0);
        let g = v.geo(r, &fx.ctx());
        let row = |g: &Geo, i: usize| *g.rows.iter().find(|x| x.kind == RowKind::Track(i)).unwrap();
        assert_eq!(row(&g, 0).indent, 0.0);
        assert_eq!(row(&g, 1).indent, INDENT);
        assert_eq!(row(&g, 2).indent, INDENT);
        assert_eq!(row(&g, 3).indent, 0.0);
        // It draws (brackets, arrow, tag, lane) without trouble.
        let mut pm = tiny_skia::Pixmap::new(1366, 800).unwrap();
        let mut fonts = niruaudio::gui::canvas::Fonts::new();
        {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            v.draw(&mut c, r, &fx.ctx());
        }
        // The arrow closes it: its tracks leave the list.
        let fr = row(&g, 0);
        let ar = v.folder_arrow(&g, &fr);
        let mut out = Vec::new();
        v.mouse(
            &mouse(
                MouseEv::Down {
                    button: 1,
                    double: false,
                },
                ar.cx(),
                ar.cy(),
                false,
            ),
            r,
            &fx.ctx(),
            &mut out,
        );
        assert!(out.contains(&Action::Op(Op::SetTrack {
            id: f,
            field: TrackField::Collapsed(true)
        })));
        fx.apply(&out);
        let g = v.geo(r, &fx.ctx());
        assert!(g
            .rows
            .iter()
            .all(|x| !matches!(x.kind, RowKind::Track(1) | RowKind::Track(2))));
        {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            v.draw(&mut c, r, &fx.ctx());
        }
        fx.apply(&[Action::Op(Op::SetTrack {
            id: f,
            field: TrackField::Collapsed(false),
        })]);
        // BEAT hidden in Record: a thin row instead, a click shows it.
        let beat = fx.p.tracks[3].id;
        fx.apply(&[Action::Op(Op::SetTrack {
            id: beat,
            field: TrackField::Hide(HIDE_RECORD | HIDE_MIX),
        })]);
        let g = v.geo(r, &fx.ctx());
        let hid = *g
            .rows
            .iter()
            .find(|x| x.kind == RowKind::Hidden(3))
            .unwrap();
        assert_eq!(hid.h, HIDDEN_ROW);
        assert!(g.rows.iter().all(|x| x.kind != RowKind::Track(3)));
        let mut out = Vec::new();
        v.mouse(
            &mouse(
                MouseEv::Down {
                    button: 1,
                    double: false,
                },
                g.body.x + 40.0,
                hid.y + hid.h * 0.5,
                false,
            ),
            r,
            &fx.ctx(),
            &mut out,
        );
        fx.apply(&out);
        assert_eq!(
            fx.p.track(beat).unwrap().x.hide,
            HIDE_MIX,
            "shown in Record again"
        );
        // Up and Down step over a hidden track.
        fx.apply(&[Action::Op(Op::SetTrack {
            id: beat,
            field: TrackField::Hide(HIDE_RECORD),
        })]);
        fx.ui.track = Some(2);
        let mut out = Vec::new();
        let down = niruaudio::gui::keys::KeyEvent {
            key: Some(Key::Down),
            ..Default::default()
        };
        v.key(&down, &fx.ctx(), &mut out);
        assert!(out.contains(&Action::SelectTrack(Some(4))), "{out:?}");
        // VOICE dragged onto the middle of the folder's header goes in.
        fx.apply(&[Action::Op(Op::SetTrack {
            id: beat,
            field: TrackField::Hide(0),
        })]);
        let g = v.geo(r, &fx.ctx());
        let voice = row(&g, 4);
        let fr = row(&g, 0);
        let x = g.body.x + 120.0;
        let mut out = Vec::new();
        v.mouse(
            &mouse(
                MouseEv::Down {
                    button: 1,
                    double: false,
                },
                x,
                voice.y + 10.0,
                false,
            ),
            r,
            &fx.ctx(),
            &mut out,
        );
        v.mouse(
            &mouse(MouseEv::Drag, x, fr.y + fr.h * 0.5, false),
            r,
            &fx.ctx(),
            &mut out,
        );
        {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            v.draw(&mut c, r, &fx.ctx());
        }
        v.mouse(
            &mouse(MouseEv::Up { button: 1 }, x, fr.y + fr.h * 0.5, false),
            r,
            &fx.ctx(),
            &mut out,
        );
        assert!(
            out.contains(&Action::Op(Op::SetParent {
                id: 4,
                parent: Some(f),
                index: None
            })),
            "{out:?}"
        );
        fx.apply(&out);
        assert_eq!(fx.p.folder_of(4), Some(f));
        assert_eq!(fx.p.tracks[3].id, 4, "at the folder's end");
        let _ = std::fs::remove_dir_all(dir);
    }
}

// 1.6.2 sizes
#[cfg(test)]
mod sizes_tests {
    use super::*;
    use crate::views::{Size, SIZES};

    fn mv(x: f32, y: f32) -> Mouse {
        Mouse {
            ev: MouseEv::Move,
            x,
            y,
            mods: Default::default(),
        }
    }

    fn key(k: Option<Key>, ch: Option<&str>, ctrl: bool, alt: bool, shift: bool) -> KeyEvent {
        let mut e = match ch {
            Some(t) => KeyEvent::text(t),
            None => KeyEvent::default(),
        };
        e.key = k;
        e.ctrl = ctrl;
        e.alt = alt;
        e.shift = shift;
        e
    }

    fn fkey(n: u32, shift: bool) -> KeyEvent {
        KeyEvent {
            sym: 0xffbe + n - 1,
            shift,
            ..Default::default()
        }
    }

    fn heights_of(out: &[Action]) -> Vec<(u32, u16)> {
        out.iter()
            .find_map(|a| match a {
                Action::Op(Op::SetHeights { heights }) => Some(heights.clone()),
                _ => None,
            })
            .expect("a size change")
    }

    fn apply(fx: &mut crate::ui::edit_tests::Fx, out: &[Action]) {
        for a in out {
            if let Action::Op(op) = a {
                crate::ops::apply(&mut fx.p, op).unwrap();
            }
        }
    }

    fn view() -> RecordView {
        RecordView::new(Default::default(), Rc::new(RefCell::new(PeakCache::new())))
    }

    #[test]
    fn every_size_lays_its_header_out_without_overlaps() {
        let dir = crate::ui::edit_tests::tmpdir("sizes-layout");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        for w in [800.0f32, 1366.0, 1920.0] {
            for sz in SIZES {
                for t in fx.p.tracks.iter_mut() {
                    Arc::make_mut(t).height = sz.height();
                }
                let v = view();
                let ctx = fx.ctx();
                let g = v.geo(R::new(0.0, 0.0, w, 1000.0), &ctx);
                for row in g
                    .rows
                    .iter()
                    .filter(|r| matches!(r.kind, RowKind::Track(_)))
                {
                    let RowKind::Track(ti) = row.kind else {
                        unreachable!()
                    };
                    let t = &ctx.project.tracks[ti];
                    let hr = R::new(g.body.x, row.y, g.hw, row.h);
                    let mut rects: Vec<R> = v
                        .header_buttons(&g, row)
                        .into_iter()
                        .filter(|r| r.w > 0.0)
                        .collect();
                    if let Some(ch) = v.chip_rects(&g, row, t) {
                        rects.extend(
                            [ch.inst, ch.preset, ch.vary, Some(ch.fx)]
                                .into_iter()
                                .flatten(),
                        );
                    }
                    rects.push(v.meter_rect(&g, row, t));
                    for (i, a) in rects.iter().enumerate() {
                        assert!(
                            a.x >= hr.x
                                && a.right() <= hr.right()
                                && a.y >= hr.y
                                && a.bottom() <= hr.bottom() + 0.01,
                            "{} {w}: {a:?} outside {hr:?}",
                            sz.name()
                        );
                        for b in &rects[i + 1..] {
                            let o = a.x < b.right()
                                && b.x < a.right()
                                && a.y < b.bottom()
                                && b.y < a.bottom();
                            assert!(!o, "{} {w}: {a:?} on {b:?}", sz.name());
                        }
                    }
                    if sz == Size::Compact {
                        // Arm, mute and solo at least; the name before them.
                        let b = v.header_buttons(&g, row);
                        assert!(b[0].w > 0.0 && b[2].w > 0.0 && b[3].w > 0.0);
                        assert!(b[0].x - (hr.x + 10.0) >= 40.0, "room for the name at {w}");
                    }
                    if sizes::has_info(row.h) {
                        assert!(hr.y + 68.0 + 11.0 <= hr.bottom());
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_size_draws_at_both_screen_sizes() {
        use niruaudio::gui::canvas::{Canvas, Fonts};
        let dir = crate::ui::edit_tests::tmpdir("sizes-draw");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        let mut fonts = Fonts::new();
        for (w, h) in [(1920u32, 1080u32), (1366, 768)] {
            for sz in SIZES {
                for t in fx.p.tracks.iter_mut() {
                    Arc::make_mut(t).height = sz.height();
                }
                let mut v = view();
                Arc::make_mut(&mut fx.p.tracks[0]).x.auto_open = true;
                let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                v.draw(&mut c, R::new(0.0, 0.0, w as f32, h as f32), &fx.ctx());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_keys_step_fit_focus_and_back() {
        let dir = crate::ui::edit_tests::tmpdir("sizes-keys");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = view();
        let mut out = Vec::new();
        v.mouse(&mv(1.0, 1.0), r, &fx.ctx(), &mut out);
        let before: Vec<(u32, u16)> = fx.p.tracks.iter().map(|t| (t.id, t.height)).collect();
        // All one size smaller: COMPACT.
        let mut out = Vec::new();
        assert!(v.key(
            &key(Some(Key::Down), None, true, true, false),
            &fx.ctx(),
            &mut out
        ));
        let hs = heights_of(&out);
        assert!(hs.iter().all(|x| x.1 == 32) && hs.len() == fx.p.tracks.len());
        apply(&mut fx, &out);
        v.vglide = None;
        // The selected track one size bigger.
        fx.ui.track = Some(fx.p.tracks[1].id);
        let mut out = Vec::new();
        v.key(
            &key(Some(Key::Up), None, true, true, true),
            &fx.ctx(),
            &mut out,
        );
        assert_eq!(heights_of(&out), vec![(fx.p.tracks[1].id, 64)]);
        apply(&mut fx, &out);
        v.vglide = None;
        // FIT: all the same, filling the list.
        let mut out = Vec::new();
        v.key(
            &key(None, Some("f"), true, true, false),
            &fx.ctx(),
            &mut out,
        );
        apply(&mut fx, &out);
        v.vglide = None;
        let h0 = fx.p.tracks[0].height;
        assert!(fx.p.tracks.iter().all(|t| t.height == h0));
        let g = v.geo(r, &fx.ctx());
        assert!(
            g.total <= g.body.h + 1.0 || h0 == 32,
            "{} {}",
            g.total,
            g.body.h
        );
        assert!(h0 > 64, "a few demo tracks fill the window: {h0}");
        // FOCUS, and back to exactly what it was.
        let fitted: Vec<(u32, u16)> = fx.p.tracks.iter().map(|t| (t.id, t.height)).collect();
        let mut out = Vec::new();
        v.key(
            &key(None, Some("f"), false, true, false),
            &fx.ctx(),
            &mut out,
        );
        apply(&mut fx, &out);
        v.vglide = None;
        let sel = fx.p.tracks[1].id;
        for t in &fx.p.tracks {
            if t.id == sel {
                assert!(t.height >= 110);
            } else {
                assert_eq!(t.height, 32);
            }
        }
        assert!(v.focus_prev.is_some());
        let mut out = Vec::new();
        v.key(
            &key(None, Some("f"), false, true, false),
            &fx.ctx(),
            &mut out,
        );
        apply(&mut fx, &out);
        let now: Vec<(u32, u16)> = fx.p.tracks.iter().map(|t| (t.id, t.height)).collect();
        assert_eq!(now, fitted);
        assert!(v.focus_prev.is_none());
        assert_ne!(before, now);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ctrl_alt_wheel_zooms_the_tracks_and_keeps_the_one_under_the_mouse() {
        let dir = crate::ui::edit_tests::tmpdir("sizes-wheel");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        let r = R::new(0.0, 0.0, 1366.0, 400.0);
        let mut v = view();
        let mut out = Vec::new();
        v.mouse(&mv(1.0, 1.0), r, &fx.ctx(), &mut out);
        let g = v.geo(r, &fx.ctx());
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(2))
            .unwrap();
        let y = row.y + row.h * 0.5;
        for _ in 0..3 {
            let m = Mouse {
                ev: MouseEv::Wheel { dx: 0.0, dy: 1.0 },
                x: 600.0,
                y,
                mods: Mods {
                    ctrl: true,
                    alt: true,
                    shift: false,
                },
            };
            let mut out = Vec::new();
            assert!(v.mouse(&m, r, &fx.ctx(), &mut out));
            let hs = heights_of(&out);
            assert!(hs
                .iter()
                .all(|(id, h)| *h > fx.p.track(*id).unwrap().height));
            apply(&mut fx, &out);
            let to = v.vglide.as_ref().unwrap().scroll_to();
            v.vglide = None;
            v.scroll_y = to;
        }
        let g = v.geo(r, &fx.ctx());
        let now = g
            .rows
            .iter()
            .find(|row| y >= row.y && y < row.y + row.h)
            .unwrap();
        assert_eq!(
            now.kind,
            RowKind::Track(2),
            "the track under the mouse stays"
        );
        // The heights stay in range however far it goes.
        for _ in 0..30 {
            let m = Mouse {
                ev: MouseEv::Wheel { dx: 0.0, dy: -1.0 },
                x: 600.0,
                y,
                mods: Mods {
                    ctrl: true,
                    alt: true,
                    shift: false,
                },
            };
            let mut out = Vec::new();
            v.mouse(&m, r, &fx.ctx(), &mut out);
            apply(&mut fx, &out);
            v.vglide = None;
        }
        assert!(fx.p.tracks.iter().all(|t| t.height == crate::views::MIN_H));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn views_save_with_shift_f5_and_come_back_with_f5() {
        let dir = crate::ui::edit_tests::tmpdir("sizes-views");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.track = Some(fx.p.tracks[0].id);
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = view();
        let mut out = Vec::new();
        v.mouse(&mv(1.0, 1.0), r, &fx.ctx(), &mut out);
        // FOCUS, zoomed in, then saved as VIEW 2.
        let mut out = Vec::new();
        v.key(
            &key(None, Some("f"), false, true, false),
            &fx.ctx(),
            &mut out,
        );
        apply(&mut fx, &out);
        v.vglide = None;
        v.ppb = 60.0;
        v.scroll_x = 8.0;
        let saved: Vec<(u32, u16)> = fx.p.tracks.iter().map(|t| (t.id, t.height)).collect();
        let mut out = Vec::new();
        v.key(&fkey(6, true), &fx.ctx(), &mut out);
        apply(&mut fx, &out);
        assert_eq!(fx.p.views.len(), 1);
        assert_eq!(fx.p.views[0].slot, 2);
        assert!(
            fx.p.views[0].name.starts_with("VIEW 2: DRONE"),
            "{}",
            fx.p.views[0].name
        );
        // Something else, then F6.
        let mut out = Vec::new();
        v.key(
            &key(Some(Key::Up), None, true, true, false),
            &fx.ctx(),
            &mut out,
        );
        apply(&mut fx, &out);
        v.vglide = None;
        v.ppb = 10.0;
        v.scroll_x = 0.0;
        let mut out = Vec::new();
        v.key(&fkey(6, false), &fx.ctx(), &mut out);
        apply(&mut fx, &out);
        let now: Vec<(u32, u16)> = fx.p.tracks.iter().map(|t| (t.id, t.height)).collect();
        assert_eq!(now, saved);
        assert_eq!((v.ppb, v.scroll_x), (60.0, 8.0));
        // An empty slot says how to fill it.
        let mut out = Vec::new();
        v.key(&fkey(5, false), &fx.ctx(), &mut out);
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Say(s) if s.contains("Shift+F5"))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_size_chip_opens_its_menu_and_the_track_menu_sizes_a_track() {
        let dir = crate::ui::edit_tests::tmpdir("sizes-menu");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = view();
        let mut out = Vec::new();
        v.mouse(&mv(1.0, 1.0), r, &fx.ctx(), &mut out);
        let g = v.geo(r, &fx.ctx());
        let (sr, fr) = v.size_chips(&g).expect("the chips");
        assert!(!sr.contains(fr.x, fr.y));
        // Nothing else of the tool column under them.
        for b in v.tool_buttons(&g) {
            assert!(
                !(b.x < sr.right() && sr.x < b.right() && b.y < sr.bottom() && sr.y < b.bottom())
            );
        }
        let down = |x: f32, y: f32, b: u8| Mouse {
            ev: MouseEv::Down {
                button: b,
                double: false,
            },
            x,
            y,
            mods: Default::default(),
        };
        let mut out = Vec::new();
        v.mouse(&down(sr.cx(), sr.cy(), 1), r, &fx.ctx(), &mut out);
        let menu = v.menu.as_ref().expect("the SIZE menu");
        assert!(menu.items.iter().any(|(l, a)| l == "ALL TRACKS LARGE"
            && matches!(a, MenuAct::Size(SizeAct::All(Size::Large)))));
        // ALL TRACKS LARGE from the menu.
        let i = menu
            .items
            .iter()
            .position(|(l, _)| l == "ALL TRACKS LARGE")
            .unwrap();
        let at = menu.at;
        let y = at.y + 4.0 + i as f32 * 20.0 + 10.0;
        let mut out = Vec::new();
        v.mouse(&mv(at.cx(), y), r, &fx.ctx(), &mut out);
        v.mouse(&down(at.cx(), y, 1), r, &fx.ctx(), &mut out);
        apply(&mut fx, &out);
        assert!(fx.p.tracks.iter().all(|t| t.height == 110));
        // The track menu: TRACK SIZE > COMPACT for one track.
        let t = fx.p.tracks[0].clone();
        v.open_track_menu(&t, 100.0, 200.0, &fx.ctx(), &mut Vec::new());
        let tm = v.track_menu.as_ref().unwrap();
        assert!(tm.items.contains(&super::super::trackmenu::Item::Sizes));
        let mut out = Vec::new();
        let tm = v.track_menu.take().unwrap();
        v.track_menu_out(
            tm,
            super::super::trackmenu::Out::Pick(super::super::trackmenu::Pick::Item(
                super::super::trackmenu::Item::SizeTo(0),
            )),
            &fx.ctx(),
            &mut out,
        );
        assert_eq!(heights_of(&out), vec![(t.id, 32)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 1.6.3 rec
    #[test]
    fn plugin_names_shorten_to_fit_and_the_preset_gets_the_rest() {
        // 6 px a character, for the test.
        let fits = |w: f32| move |s: &str| s.chars().count() as f32 * 6.0 <= w;
        assert_eq!(
            chip_plugin_name("NIRUSVARTSYNTH", &mut fits(90.0)),
            "NIRUSVARTSYNTH"
        );
        assert_eq!(
            chip_plugin_name("NIRUSVARTSYNTH", &mut fits(70.0)),
            "SVARTSYNTH"
        );
        assert_eq!(
            chip_plugin_name("NIRUSVARTSYNTH", &mut fits(36.0)),
            "SVART\u{2026}"
        );
        assert_eq!(
            chip_plugin_name("SURGE XT", &mut fits(30.0)),
            "SURG\u{2026}"
        );
        assert_eq!(short_plugin_name("NIRUDRONE"), "DRONE");
        assert_eq!(short_plugin_name("NIRUAM"), "NIRUAM", "too short to cut");
        assert_eq!(short_plugin_name("+ INSTRUMENT"), "+ INSTRUMENT");
        // Room for both: the whole name; else the short one, and the
        // preset has the rest.
        let room = 134.0;
        let w = inst_chip_w("NIRUDRONE", "Init", room);
        assert!(w >= est_w("NIRUDRONE"), "{w}");
        let w = inst_chip_w("NIRUSVARTSYNTH", "Spirit Throat Chant", room);
        assert!(
            w >= est_w("SVARTSYNTH") && w < est_w("NIRUSVARTSYNTH"),
            "{w}"
        );
        assert!(
            room - w - 4.0 >= 60.0,
            "the preset keeps room: {}",
            room - w
        );
        // Narrow headers keep both chips usable.
        let w = inst_chip_w("NIRUSVARTSYNTH", "Spirit Throat Chant", 88.0);
        assert!((40.0..=54.0).contains(&w), "{w}");
    }

    #[test]
    fn the_chip_tooltips_name_the_plugin_and_preset_in_full() {
        let dir = crate::ui::edit_tests::tmpdir("rec163-tips");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        let t = Arc::make_mut(&mut fx.p.tracks[1]);
        if let Some(i) = t.instrument.as_mut() {
            i.state = "preset = \"Spirit Throat Chant\"\nmodified = 1\n".into();
        }
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = view();
        let mut out = Vec::new();
        v.mouse(&mv(1.0, 1.0), r, &fx.ctx(), &mut out);
        let ctx = fx.ctx();
        let g = v.geo(r, &ctx);
        let row = *g
            .rows
            .iter()
            .find(|row| row.kind == RowKind::Track(1))
            .unwrap();
        let ch = v.chip_rects(&g, &row, &ctx.project.tracks[1]).unwrap();
        let (ir, pr) = (ch.inst.unwrap(), ch.preset.unwrap());
        assert!(ir.right() < pr.x && pr.right() <= ch.vary.unwrap().x);
        let tip = v.header_tip(&g, &ctx, ir.cx(), ir.cy()).unwrap().0;
        assert!(tip.starts_with("NIRUSVARTSYNTH"), "{tip}");
        let tip = v.header_tip(&g, &ctx, pr.cx(), pr.cy()).unwrap().0;
        assert!(tip.contains("Spirit Throat Chant*"), "{tip}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_short_clips_header_drops_what_does_not_fit_in_order() {
        // Wide: the loop icon, the badge and a name beside them.
        let h = head_layout(200.0, true, true, true);
        assert!(h.badge && h.name_w > 100.0 && h.name_w <= 200.0 - 5.0 - BADGE_RIGHT - 4.0);
        // No takes: the name stops before the loop icon.
        let h = head_layout(80.0, true, true, false);
        assert!(!h.badge && h.name_w <= 80.0 - 5.0 - 18.0);
        // Too short for the badge and a name: the badge, no name.
        let h = head_layout(60.0, true, true, true);
        assert!(h.badge && h.name_w < 14.0);
        // Shorter: the icon only.
        let h = head_layout(40.0, true, true, true);
        assert!(!h.badge && h.name_w < 14.0 + 5.0);
        // The end out of sight: no badge, the whole width for the name.
        let h = head_layout(300.0, false, true, true);
        assert!(!h.badge && h.name_w >= 290.0);
        // The badge never reaches the name: its left edge is right of it.
        for vis in [57.0f32, 61.0, 75.0, 120.0, 400.0] {
            let h = head_layout(vis, true, true, true);
            if h.badge && h.name_w >= 14.0 {
                assert!(5.0 + h.name_w <= vis - BADGE_RIGHT, "{vis}");
            }
        }
    }

    #[test]
    fn size_and_focus_sit_in_the_toolbar_with_add_track() {
        let dir = crate::ui::edit_tests::tmpdir("rec163-tools");
        let fx = crate::ui::edit_tests::demo(&dir);
        for w in [800.0f32, 1280.0, 1366.0, 1920.0] {
            let r = R::new(0.0, 0.0, w, 700.0);
            let mut v = view();
            let mut out = Vec::new();
            v.mouse(&mv(1.0, 1.0), r, &fx.ctx(), &mut out);
            let g = v.geo(r, &fx.ctx());
            let lay = v.tool_layout(&g);
            let mut b = lay;
            // 1.19 editx: RIPPLE (index 6) sits after the grid.
            b.sort_by(|a, c| a.x.total_cmp(&c.x));
            for (i, x) in b.iter().enumerate() {
                assert!(
                    x.x >= g.tool.x && x.right() <= g.tool.right() - 4.0,
                    "{w} {i}"
                );
                assert!(x.w >= 20.0, "{w} {i}: {}", x.w);
                assert_eq!(x.y, b[0].y, "one row");
                if i > 0 {
                    assert!(x.x >= b[i - 1].right(), "{w} {i}");
                }
            }
            let (sr, fr) = v.size_chips(&g).unwrap();
            assert_eq!((sr, fr), (lay[4], lay[5]));
            assert!(!g.parts.contains(sr.cx(), sr.cy()));
            assert!(v
                .tool_tip(&g, fr.cx(), fr.cy())
                .unwrap()
                .0
                .starts_with("FOCUS"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_view_takes_a_typed_name_and_keeps_it() {
        let dir = crate::ui::edit_tests::tmpdir("rec163-views");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.view = ViewId::Record;
        let r = R::new(0.0, 0.0, 1366.0, 700.0);
        let mut v = view();
        let mut out = Vec::new();
        v.mouse(&mv(1.0, 1.0), r, &fx.ctx(), &mut out);
        let mut out = Vec::new();
        v.key(&fkey(6, true), &fx.ctx(), &mut out);
        apply(&mut fx, &out);
        assert!(fx.p.views[0].name.starts_with("VIEW 2"));
        // The SIZE menu has RENAME VIEW 2...
        let items = sizes::menu_items(&fx.p, false, false);
        assert!(items
            .iter()
            .any(|(l, a)| l == "RENAME VIEW 2..." && *a == SizeAct::RenameView(2)));
        // Typing a name.
        let mut out = Vec::new();
        v.size_act(&SizeAct::RenameView(2), &fx.ctx(), &mut out);
        assert!(v.editing());
        for k in [
            KeyEvent::text("V"),
            KeyEvent::text("O"),
            KeyEvent::text("X"),
            key(Some(Key::Enter), None, false, false, false),
        ] {
            let mut out = Vec::new();
            v.key(&k, &fx.ctx(), &mut out);
            apply(&mut fx, &out);
        }
        assert!(!v.editing());
        assert_eq!(fx.p.views[0].name, "VOX");
        assert!(fx.p.views[0].named);
        // Saving the view again keeps the name; the project keeps it.
        let mut out = Vec::new();
        v.key(&fkey(6, true), &fx.ctx(), &mut out);
        apply(&mut fx, &out);
        assert_eq!(fx.p.views[0].name, "VOX");
        let text = serde_json::to_string(&fx.p.views).unwrap();
        let back: Vec<crate::views::SavedView> = serde_json::from_str(&text).unwrap();
        assert_eq!(back[0].name, "VOX");
        assert!(back[0].named);
        // An old project without the flag still reads.
        let old: Vec<crate::views::SavedView> =
            serde_json::from_str(r#"[{"slot":1,"name":"VIEW 1: ALL MEDIUM"}]"#).unwrap();
        assert!(!old[0].named);
        // An empty name gives the view its own name again.
        let op = sizes::rename(&fx.p, 2, "  ").unwrap();
        crate::ops::apply(&mut fx.p, &op).unwrap();
        assert!(fx.p.views[0].name.starts_with("VIEW 2") && !fx.p.views[0].named);
        assert!(sizes::rename(&fx.p, 3, "X").is_none(), "no VIEW 3");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adaptive_in_edit_goes_coarser_zoomed_out_and_never_finer() {
        let dir = crate::ui::edit_tests::tmpdir("rec163-edit-adapt");
        let mut fx = crate::ui::edit_tests::demo(&dir);
        fx.ui.grid = 0.25;
        let mut e = crate::ui::edit::EditView::new();
        for adapt in [false, true] {
            fx.ui.adaptive = adapt;
            let ctx = fx.ctx();
            // Zoomed in: the chosen 1/16 either way (not 1/32 or 1/64).
            e.ppb = 400.0;
            assert_eq!(e.snap_grid(&ctx), 0.25);
            // Zoomed out: ADAPTIVE lines stay 14 px apart.
            e.ppb = 6.0;
            let g = e.snap_grid(&ctx);
            if adapt {
                assert!(g as f32 * e.ppb >= crate::ui::snap::ADAPT_PX, "{g}");
            } else {
                assert_eq!(g, 0.25);
            }
            // Quantize and steps keep the chosen grid.
            assert_eq!(e.grid(&ctx), 0.25);
        }
        // A triplet grid stays a triplet.
        fx.ui.grid = 1.0 / 6.0;
        fx.ui.adaptive = true;
        e.ppb = 8.0;
        let g = e.snap_grid(&fx.ctx());
        assert!(crate::ui::edit::is_triplet(g), "{g}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// 1.6.3 rec
#[cfg(test)]
#[path = "record_proj_shots.rs"]
mod proj_shots;
#[cfg(test)]
#[path = "record_shots.rs"]
mod record_shots; // 1.11.0 proj

// 1.11.0 tools
#[cfg(test)]
#[path = "record_tools_tests.rs"]
mod record_tools_tests;

// 1.12.0 auto
#[cfg(test)]
#[path = "record_auto_tests.rs"]
mod record_auto_tests;

// 1.7.0 timing
#[cfg(test)]
#[path = "timing_shots.rs"]
mod timing_shots;

// 1.11.0 nav
#[cfg(test)]
#[path = "record_nav_tests.rs"]
mod nav_tests;

//! The Edit view (F2, and the bottom half of Record): the piano roll of a
//! MIDI clip with its controller lanes, or the audio clip editor
//! (docs/NIRUDAW-DESIGN.md, 8). Keyboard first: every edit has a key.
//!
//! The view never changes the project itself. A gesture (a drag, a key)
//! is previewed in the view and becomes one `Op::SetClip` when it ends,
//! so undo takes back one gesture at a time. Until the engine sends the
//! changed project back, the view keeps drawing its own copy.
use super::view::{Action, Ctx, Mouse, MouseEv, UiChange, View};
use crate::ipc::{ToEngine, TransportCmd};
use crate::midiedit;
use crate::model::{
    clip_end, Clip, ClipData, MidiTake, Note, Track, TrackKind, CC_PITCHBEND, CC_PRESSURE,
};
use crate::ops::Op;
use crate::scales::{self, Scale};
use crate::tempo::TempoMap;
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use std::sync::Arc;

#[path = "notemenu.rs"]
pub(super) mod notemenu;
#[path = "edit_tools.rs"]
pub(super) mod tools;

#[path = "cclanes.rs"]
pub(super) mod cclanes;

// 1.7.0 edit
#[path = "edit_vel.rs"]
mod vel;

// 1.16 drummer
#[path = "edit_drummer.rs"]
pub(super) mod drummer;

// 1.17 loop ghosts
#[path = "edit_loop.rs"]
pub(super) mod loopghost;

/// 1.9.0 edit: lane heights sent to a track (`EditView::lanes_wait`).
pub(super) type LanesWait = (u32, u16, Vec<(u8, u16)>, u64);

/// The velocity lane's number in `EditView::lanes` (controller lanes use
/// the `CcLane` numbers: 0..127, 128 pitch bend, 129 pressure).
pub const LANE_VEL: u8 = 255;

/// How long a note sounds when it is heard while editing (ms).
pub const AUDITION_MS: u32 = 300;
/// A note heard while the mouse holds it: it ends when the button is let
/// go (at most this long, at least `HOLD_MIN_MS`).
pub const HOLD_MAX_MS: u32 = 8000;
pub const HOLD_MIN_MS: u32 = 150;

pub(super) const HEADER_H: f32 = 30.0;
/// The room the clip's title has left of the header's buttons, and the
/// least it keeps when the buttons need the room.
pub(super) const TITLE_W: f32 = 190.0;
pub(super) const TITLE_MIN: f32 = 112.0;

/// Fit a row of header buttons (left to right, with their gaps) between
/// `min_x` and `right`: shift it left (into the title's room), then
/// narrow every button and gap together. The row's new right end.
pub(super) fn fit_row(v: &mut [(Hw, R)], min_x: f32, right: f32) -> f32 {
    let (Some(first), Some(last)) = (v.first().map(|i| i.1), v.last().map(|i| i.1)) else {
        return min_x;
    };
    let over = last.right() - right;
    if over <= 0.0 {
        return last.right() + 4.0;
    }
    let shift = over.min((first.x - min_x).max(0.0));
    let x0 = first.x - shift;
    let span = last.right() - first.x;
    let k = ((right - x0) / span).clamp(0.55, 1.0);
    for (_, r) in v.iter_mut() {
        let nx = x0 + (r.x - first.x) * k;
        *r = R::new(nx.round(), r.y, (r.w * k).floor(), r.h);
    }
    v.last().map(|i| i.1.right() + 4.0).unwrap_or(min_x)
}
// 1.17 toolbar
/// The MIDI and drum header: the buttons in groups (VIEW, WRITE, GRID,
/// PLAY) under small labels.
pub(super) const HEADER_H_GROUPS: f32 = 44.0;
/// A narrow Edit: the groups on two rows (VIEW and WRITE, GRID and PLAY).
pub(super) const HEADER_H_TWO: f32 = 80.0;
/// Room between two groups.
const GROUP_GAP: f32 = 14.0;
/// Where a group row's buttons start below its labels, and their height.
const GROUP_TOP: f32 = 15.0;
const GROUP_BH: f32 = 23.0;
/// The buttons narrow at most this much before the groups wrap.
const GROUP_SQUEEZE: f32 = 0.82;
pub(super) const QSTRIP_H: f32 = 28.0;
pub(super) const RULER_H: f32 = 22.0;
pub(super) const KEYS_W: f32 = 76.0;
pub(super) const KEYS_W_NAMES: f32 = 136.0;
/// Drum mode: the row names.
pub(super) const KEYS_W_DRUM: f32 = 168.0;
const LANE_H: f32 = 62.0;
// 1.7.0 edit
/// The lanes the piano roll starts with.
pub(super) const DEFAULT_LANES: [u8; 3] = [LANE_VEL, 1, CC_PITCHBEND];
/// A dragged lane area: the least per lane.
const LANE_MIN: f32 = 26.0;
/// Pixels the pointer moves before a band (rubber band) starts.
pub(super) const BAND_START: f32 = 3.0;
/// Pixels from a velocity stem that grab it.
pub(super) const STEM_GRAB: f32 = 4.0;
/// Pixels around the line over the lanes that grab it.
const SPLIT_GRAB: f32 = 3.0;
/// HITS: the velocity lane's tallest (1.6.3 edmix).
const DRUM_LANE_MAX: f32 = 120.0;
/// Pixels from a note's edge that grab the edge instead of the body.
const EDGE: f32 = 6.0;
/// The order "+ LANE" adds lanes in.
pub(super) const LANE_ORDER: [u8; 17] = [
    LANE_VEL,
    1,
    CC_PITCHBEND,
    70,
    71,
    72,
    73,
    74,
    75,
    76,
    77,
    CC_PRESSURE,
    11,
    64,
    2,
    7,
    crate::model::CC_PROGRAM,
];

/// The track and clip colours (an index is kept in the project; the first
/// eight are the colours of 1.0).
pub const PALETTE: [(&str, Rgb); 16] = [
    ("AMBER", Rgb(232, 168, 72)),
    ("SKY", Rgb(112, 168, 204)),
    ("BRICK", Rgb(206, 112, 104)),
    ("MOSS", Rgb(132, 182, 118)),
    ("LILAC", Rgb(168, 140, 212)),
    ("TEAL", Rgb(88, 180, 168)),
    ("STRAW", Rgb(212, 190, 118)),
    ("ROSE", Rgb(204, 128, 172)),
    ("RUST", Rgb(184, 98, 56)),
    ("PINE", Rgb(74, 130, 96)),
    ("NAVY", Rgb(86, 110, 170)),
    ("PLUM", Rgb(140, 86, 130)),
    ("SAND", Rgb(196, 170, 140)),
    ("SLATE", Rgb(130, 140, 150)),
    ("BLOOD", Rgb(160, 50, 48)),
    ("BONE", Rgb(222, 214, 196)),
];

/// The colours of tracks (`Track::color`, 0..7).
pub fn track_color(i: u8, pal: &Palette) -> Rgb {
    let c = PALETTE[(i as usize) % PALETTE.len()].1;
    if pal.light {
        c.mix(Rgb::BLACK, 0.18)
    } else {
        c
    }
}

/// A key's name, C4 = 60.
pub fn key_name(k: u8) -> String {
    const N: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", N[(k % 12) as usize], k as i32 / 12 - 1)
}

pub(super) const ROOTS: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub(super) fn black(k: u8) -> bool {
    matches!(k % 12, 1 | 3 | 6 | 8 | 10)
}

/// A lane's name; `knobs` names K1 to K8 when the instrument has them.
pub fn lane_name(cc: u8, knobs: &[niruaudio::hw::HwKnob]) -> String {
    match cc {
        LANE_VEL => "VELOCITY".into(),
        1 => "MOD WHEEL".into(),
        CC_PITCHBEND => "PITCH BEND".into(),
        CC_PRESSURE => "PRESSURE".into(),
        crate::model::CC_POLY => "POLY AT".into(),
        crate::model::CC_PROGRAM => "PROGRAM".into(),
        70..=77 => {
            let i = (cc - 70) as usize;
            match knobs.get(i).filter(|k| !k.label.is_empty()) {
                Some(k) => format!("K{} {}", i + 1, k.label.to_uppercase()),
                None => format!("K{} (CC {cc})", i + 1),
            }
        }
        2 => "BREATH".into(),
        7 => "VOLUME".into(),
        11 => "EXPRESSION".into(),
        64 => "SUSTAIN".into(),
        _ => format!("CC {cc}"),
    }
}

/// The grid as text: "1/16", "1/8T", "1 BAR".
pub fn grid_name(g: f64) -> String {
    super::snap::name(g)
}

/// Whether the grid is a triplet grid.
pub fn is_triplet(g: f64) -> bool {
    grid_name(g).ends_with('T')
}

/// Snap an absolute beat to the grid, counted from the bar line before
/// it (so grids stay on the beat after a meter change). `floor` rounds
/// down instead of to the nearest line.
pub fn snap_beat(tm: &TempoMap, beat: f64, grid: f64, floor: bool) -> f64 {
    if tm.free || grid <= 0.0 {
        return beat;
    }
    let bar = tm.bar_of(beat.max(0.0)).0;
    let bs = tm.bar_start(bar);
    let n = (beat - bs) / grid;
    let n = if floor { (n + 1e-6).floor() } else { n.round() };
    bs + n * grid
}

/// What is under the pointer in the piano roll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Body,
    Left,
    Right,
}

/// A control in the header strips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hw {
    TakePrev,
    TakeNext,
    Root,
    Scale,
    Lock,
    Ghosts,
    Grid,
    Triplet,
    Snap,
    Draw,
    /// Hear notes while drawing and moving them.
    Hear,
    /// Step input from the MIDI keyboard.
    Step,
    Follow,
    QToggle,
    AddLane,
    QStrength,
    QEnds,
    QHuman,
    QApply,
    HApply,
    Gain,
    FadeIn,
    FadeOut,
    /// Audio: snap edits to zero crossings.
    Zero,
    /// Audio: the wave's vertical zoom.
    VZoom,
    // 1.10.0 quant
    /// Audio: the warp markers.
    Warp,
    /// NOTES or HITS (drum mode).
    Hits,
    /// HITS: only the rows with hits.
    Used,
    /// HITS: every drum track in one grid.
    Kit,
    // 1.16 drummer
    /// HITS: the DRUMMER menu (B).
    Drummer,
    /// HITS: the hi-hat openness lane (CC4).
    HatLane,
    /// The Generate strip (NIRUOMEN) and its controls.
    Gen,
    GStyle,
    GRoot,
    GScale,
    GDensity,
    GRegister,
    GSeed,
    GApply,
    GNew,
    /// The quantize strip (1.4): swing, what moves, a groove, record
    /// quantize.
    QSwing,
    QGroove,
    QRec,
    /// The note inspector strip (1.4) and its fields.
    Inspect,
    IStart,
    ILen,
    IKey,
    IVel,
    ICh,
    /// Chance (percent) and ratchet (hits) of the selected notes (1.4).
    IChance,
    IRatchet,
    IMute,
    // 1.6.3 edmix
    /// HITS: the velocity lane under the rows.
    VelLane,
    // 1.7.0 edit
    /// HITS: the velocity of a new hit (wheel or drag).
    HitVel,
    // 1.19 spectrum
    /// Audio: the spectrogram instead of the wave.
    Spectrum,
}

/// Where everything is (logical pixels), from `EditView::layout`.
#[derive(Clone, Debug, Default)]
pub struct Geo {
    pub r: R,
    pub audio: bool,
    /// Drum mode (HITS): rows of hits instead of the piano roll.
    pub hits: bool,
    pub header: R,
    pub qstrip: Option<R>,
    pub gstrip: Option<R>,
    /// The note inspector strip.
    pub istrip: Option<R>,
    pub ruler: R,
    pub keys: R,
    pub roll: R,
    /// (lane, label cell, area).
    pub lanes: Vec<(u8, R, R)>,
    pub items: Vec<(Hw, R)>,
    // 1.17 toolbar
    /// The header's button groups: (label, the plate around them).
    pub groups: Vec<(&'static str, R)>,
}

#[derive(Clone, Debug)]
pub(super) enum Drag {
    /// Notes follow the pointer (`copy`: Alt, the originals stay).
    Move {
        x0: f32,
        y0: f32,
        base: Clip,
        sel: Vec<usize>,
        anchor: f64,
        copy: bool,
        moved: bool,
        hit: usize,
        /// Shift was held; the note was selected before the click (a
        /// Shift+click without a move takes it out again).
        shift: bool,
        was_sel: bool,
        /// The pitch change last heard.
        heard: i32,
    },
    /// A note edge (`right`, or the start) with the selection.
    Resize {
        x0: f32,
        base: Clip,
        sel: Vec<usize>,
        right: bool,
        anchor: f64,
        /// The clicked note's length (left edge: how far it can go).
        len: f64,
        created: bool,
    },
    Band {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        prev: Vec<usize>,
        // 1.7.0 edit
        /// The pointer has moved `BAND_START` pixels: the band shows and
        /// selects (a Ctrl+click without a move changes nothing).
        live: bool,
    },
    // 1.7.0 edit
    /// The velocity lane: the grabbed notes' velocities move together
    /// (Alt: spread around their average), from `base` every frame.
    VelRel {
        /// Where it was pressed (a click without a move sets the
        /// velocity there, as painting does).
        x0: f32,
        y0: f32,
        /// The lane's value range in pixels.
        span: f32,
        /// The clips written (the shown one alone, or ALL DRUMS' clips by
        /// track), and the grabbed notes (clip, note) in them.
        base: Vec<(u32, Clip)>,
        group: Vec<(usize, usize)>,
        /// The grabbed stem (clip, note): its new velocity is the next.
        grab: (usize, usize),
        kit: bool,
        /// The readout: the change ("+12" or "x1.25") and the range.
        shown: Option<(String, u8, u8)>,
        /// 1.9.0 edit: a double-click started it: every grabbed note
        /// takes the one velocity the pointer is at ("VEL 96").
        same: bool,
    },
    /// Ctrl+drag in the velocity lane: select the notes in a time span
    /// across every key (Ctrl+Shift adds).
    VelBand {
        x0: f32,
        x1: f32,
        prev: Vec<usize>,
        live: bool,
    },
    /// ALL DRUMS' velocity lane painted (or a line drawn) over several
    /// clips: one Batch when let go.
    KitVel {
        base: Vec<(u32, Clip)>,
        /// (absolute beat, value 0..1).
        start: (f64, f32),
        last: (f64, f32),
        line: bool,
    },
    /// The line between the roll and the lanes dragged: the lanes' height
    /// (1.9.0 edit: `lane`, one lane's top edge: that lane alone, at most
    /// `max`). `moved`: a click without a move keeps everything.
    LaneSplit {
        y0: f32,
        h0: f32,
        track: u32,
        lane: Option<u8>,
        max: f32,
        moved: bool,
    },
    /// HITS: Ctrl+drag selects the hits in the rows and cells it covers
    /// (Ctrl+Shift adds); a Ctrl+click on a hit toggles it.
    HitBand {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        prev: Vec<usize>,
        live: bool,
        toggle: Option<usize>,
    },
    /// HITS: the selected hits dragged by grid cells (and rows), Alt
    /// copies. A press without a move is a click (delete, or Alt: the
    /// accent).
    HitMove {
        x0: f32,
        y0: f32,
        base: Clip,
        sel: Vec<usize>,
        hit: usize,
        row: usize,
        copy: bool,
        moved: bool,
    },
    Pan {
        x0: f32,
        y0: f32,
        b0: f64,
        r0: f32,
    },
    Erase {
        base: Clip,
    },
    Lane {
        cc: u8,
        base: Clip,
        start: (f64, f32),
        last: (f64, f32),
        line: bool,
        erase: bool,
    },
    Piano {
        key: u8,
    },
    Ruler,
    ClipEnd {
        base: Clip,
    },
    /// Audio: trims, fades and the gain line.
    Audio {
        what: AudioGrab,
        base: Clip,
    },
    /// A value in the quantize strip.
    Value {
        hw: Hw,
        y0: f32,
        v0: f32,
    },
    /// Shift+drag in the ruler: the range Generate writes over (from
    /// this beat, absolute).
    GenRange {
        b0: f64,
    },
    /// An inspector field dragged up or down: the selection changes by
    /// steps (one undo step when let go).
    Inspect {
        hw: Hw,
        y0: f32,
        base: Clip,
        sel: Vec<usize>,
        fine: bool,
    },
    /// Ctrl+drag a selected note's edge: the selection stretches in time
    /// from its other end.
    Stretch {
        x0: f32,
        base: Clip,
        sel: Vec<usize>,
        right: bool,
        /// The selection's span (clip relative).
        span: (f64, f64),
    },
    /// Drum mode: hits drawn (or deleted) along a row.
    Hits {
        row: usize,
        erase: bool,
        accent: bool,
        /// The last cell (beat) done.
        last: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioGrab {
    TrimStart,
    TrimEnd,
    FadeIn,
    FadeOut,
    Gain,
    /// A gain envelope point (its index), and the envelope line.
    EnvPoint(usize),
    EnvLine,
}

#[derive(Clone, Debug)]
struct Pending {
    /// The project's clip when the edit was sent.
    base: Option<Clip>,
    clip: Clip,
    version: u64,
}

/// The Edit view. Create it with `EditView::new()`; the frame gives it
/// the `UiState::edit_clip` through `Ctx`.
pub struct EditView {
    /// The absolute beat at the roll's left edge, and pixels per beat.
    pub(super) scroll_b: f64,
    pub(super) ppb: f32,
    /// Row height and rows scrolled down from key 127.
    pub(super) row_h: f32,
    pub(super) scroll_rows: f32,
    /// A zoom gliding to (scroll_b, ppb, row_h, scroll_rows).
    pub(super) glide: Option<(super::glide::Glide, (f64, f32, f32, f32))>,
    // 1.11.0 nav (edit_nav.rs)
    /// A scroll bar's thumb dragged, the bar under the mouse (true: the
    /// vertical one), following paused by a hand scroll while playing
    /// and whether it was playing at the last look.
    pub(super) nav_drag: Option<super::edit_nav::NavDrag>,
    pub(super) nav_hot: Option<bool>,
    pub(super) follow_paused: bool,
    pub(super) was_playing: bool,
    /// The clip the zoom was fitted to.
    fitted: Option<u32>,
    pub(super) follow: bool,
    pub(super) draw_mode: bool,
    /// Selected notes (indices into the shown take).
    pub(super) sel: Vec<usize>,
    pub(super) last_len: f64,
    pub(super) last_vel: u8,
    pub(super) drag: Option<Drag>,
    /// A gesture's result while the mouse is down.
    pub(super) preview: Option<Clip>,
    pending: Option<Pending>,
    clipboard: Vec<Note>,
    /// The lanes under the roll (`LANE_VEL` or a `CcLane` number).
    pub(super) lanes: Vec<u8>,
    pub(super) qstrip: bool,
    /// The Generate strip, its settings (the key follows the roll's
    /// scale until changed here), the range (clip, absolute beats) and
    /// the last suggestion (clip, the notes before it, the notes after).
    pub(super) gstrip: bool,
    pub(super) gen: crate::generate::Settings,
    pub(super) gen_key_set: bool,
    pub(super) gen_range: Option<(u32, f64, f64)>,
    gen_last: Option<(u32, Vec<Note>, Vec<Note>)>,
    /// What quantize moves, the swing (0.5 straight), the groove
    /// quantize follows instead of the grid (None: the grid).
    pub(super) q_mode: crate::notetools::QMode,
    pub(super) swing: f32,
    pub(super) groove: Option<crate::notetools::Groove>,
    /// The note inspector strip, and a field being typed in.
    pub(super) istrip: bool,
    pub(super) ityping: Option<(Hw, niruaudio::gui::textfield::TextEdit)>,
    /// Only the scale's rows (empty: every key), and the setting.
    pub(super) rows: Vec<u8>,
    pub(super) scale_view: bool,
    /// Notes coloured by velocity (cold soft, hot loud).
    pub(super) vel_colors: bool,
    /// The next clip shown keeps the zoom (Alt+click on a ghost note).
    pub(super) keep_zoom: bool,
    /// Humanize amount 0..1 (of the grid in time, of 24 in velocity).
    pub(super) human: f32,
    pub(super) hover: Option<(f32, f32)>,
    // 1.6.3 edmix, 1.7.0 perf
    /// The waveform cache, whose worker thread loads the overviews: the
    /// frame's, shared with Record (`with_peaks`), or its own, made when
    /// first needed (tests, bench). Never loaded on the UI thread.
    pub(super) peaks: Option<std::rc::Rc<std::cell::RefCell<super::peaks::PeakCache>>>,
    /// The file the audio editor waits for: cancelled when it shows
    /// another clip before it arrived.
    pub(super) wave_file: Option<String>,
    /// HITS: the velocity lane shows (VELOCITY in the header).
    pub(super) drum_vel: bool,
    // 1.16 drummer
    /// HITS: the hi-hat openness lane (CC4) shown (None: when the take
    /// has CC4 already).
    pub(super) drum_cc4: Option<bool>,
    pub(super) geo: Geo,
    want_draw: bool,
    seed: u64,
    /// The last playhead x the overlay drew (for `overlay_look`).
    pub(super) last_head: Option<i32>,
    /// Hear notes while drawing and moving them (on at the start).
    pub(super) hear: bool,
    /// The note heard while the mouse holds it.
    held: std::cell::Cell<Option<u8>>,
    /// Step input (on: the cursor, the keys held).
    pub(super) step: Option<midiedit::StepInput>,
    /// The clip step input writes in.
    step_clip: Option<u32>,
    /// Drum mode: every drum track in one grid (ALL DRUMS).
    pub(super) kit: bool,
    /// Drum mode: rows scrolled down.
    pub(super) drum_scroll: f32,
    /// Drum mode: the rows shown at the last sync or draw (the vertical
    /// scroll bar sizes itself by it).
    pub(super) drum_n: usize,
    /// Drum rows by default: (clip, it had hits when it was first shown).
    pub(super) drum_auto: Option<(u32, bool)>,
    /// Drum mode: the clips a gesture changes (track, clip; id 0: new).
    pub(super) drum_work: Vec<(u32, Clip)>,
    pub(super) drum_pending: Option<super::drum::DrumPending>,
    /// Drum mode: a row name being typed (track, key, field, where).
    pub(super) drum_rename: Option<(u32, u8, niruaudio::gui::textfield::TextEdit, R)>,
    /// Drum mode: a plain hit's velocity.
    pub(super) hit_vel: u8,
    // 1.17 human velocities
    /// New hits get a player's velocities (VEL HUMAN); off: `hit_vel`.
    pub(super) vel_human: bool,
    /// The VEL chip was dragged (a click without a drag toggles HUMAN).
    vel_moved: bool,
    // 1.7.0 edit
    /// The lanes' height while (and after) the line over them is dragged,
    /// until the track has it: (track, pixels).
    pub(super) lanes_live: Option<(u32, f32)>,
    // 1.9.0 edit
    /// One lane's height while its top edge is dragged: (track, lane,
    /// pixels).
    pub(super) lane_live: Option<(u32, u8, f32)>,
    /// The lanes' heights sent to the track, drawn until the track has
    /// them: (track, `lanes_h`, `lane_hs`, the project version then).
    pub(super) lanes_wait: Option<LanesWait>,
    /// The lanes were set to the velocity lane alone for a drum track.
    lanes_drum: bool,
    /// The note menu (a right click in the roll).
    pub(super) note_menu: Option<super::menu::Menu<notemenu::NoteAct>>,
    // 1.9.0 edit
    /// VELOCITY > SET...: the number typed for the selected notes and
    /// where its box is.
    pub(super) vel_entry: Option<(niruaudio::gui::textfield::TextEdit, R)>,
    /// The controller lane menu (a right click on a lane's name): the
    /// lane and the menu.
    pub(super) lane_menu: Option<(usize, super::menu::Menu<cclanes::LaneAct>)>,
    /// A right press in the roll that has not moved yet: a click opens
    /// the note menu, a drag erases.
    rclick: Option<(f32, f32)>,
    /// The audio editor's menu, selection and wave zoom.
    pub(super) au: super::edit_audio::AudioEdit,
    // 1.16 drummer
    /// DRUMMER's kit cache, LIMB CHECK.
    pub(super) dr: drummer::DrummerUi,
}

impl Default for EditView {
    fn default() -> Self {
        Self::new()
    }
}

impl EditView {
    /// 1.6.3 edmix: load waveforms on the frame's peak worker (shared
    /// with Record), so a long file never stalls the UI thread.
    pub fn with_peaks(
        mut self,
        peaks: std::rc::Rc<std::cell::RefCell<super::peaks::PeakCache>>,
    ) -> EditView {
        self.peaks = Some(peaks);
        self
    }
}

impl EditView {
    pub fn new() -> EditView {
        EditView {
            scroll_b: 0.0,
            ppb: 40.0,
            row_h: 12.0,
            scroll_rows: 127.0 - 84.0,
            glide: None,
            nav_drag: None,
            nav_hot: None,
            follow_paused: false,
            was_playing: false,
            fitted: None,
            follow: true,
            draw_mode: false,
            sel: Vec::new(),
            last_len: 1.0,
            last_vel: 100,
            drag: None,
            preview: None,
            pending: None,
            clipboard: Vec::new(),
            lanes: DEFAULT_LANES.to_vec(),
            qstrip: false,
            gstrip: false,
            gen: crate::generate::Settings::default(),
            gen_key_set: false,
            gen_range: None,
            gen_last: None,
            q_mode: crate::notetools::QMode::Starts,
            swing: 0.5,
            groove: None,
            istrip: false,
            ityping: None,
            rows: Vec::new(),
            scale_view: false,
            vel_colors: false,
            keep_zoom: false,
            human: 0.15,
            hover: None,
            peaks: None,
            wave_file: None,
            drum_vel: true,
            drum_cc4: None,
            geo: Geo::default(),
            want_draw: false,
            seed: 0x5eed,
            last_head: None,
            hear: true,
            held: std::cell::Cell::new(None),
            step: None,
            step_clip: None,
            kit: false,
            drum_scroll: 0.0,
            drum_n: 0,
            drum_auto: None,
            drum_work: Vec::new(),
            drum_pending: None,
            drum_rename: None,
            hit_vel: super::drum::HIT_VEL,
            vel_human: true,
            vel_moved: false,
            lanes_live: None,
            lane_live: None,
            lanes_wait: None,
            lanes_drum: false,
            note_menu: None,
            vel_entry: None,
            lane_menu: None,
            rclick: None,
            au: Default::default(),
            dr: Default::default(),
        }
    }

    /// The selected notes (indices into the shown take's notes).
    pub fn selection(&self) -> &[usize] {
        &self.sel
    }

    // ----- the clip shown -----

    /// The clip and its track in the project.
    pub(super) fn project_clip<'a>(&self, ctx: &Ctx<'a>) -> Option<(&'a Arc<Track>, &'a Clip)> {
        let id = ctx.ui.edit_clip?;
        ctx.project.find_clip(id).map(|(t, c)| (t, c.as_ref()))
    }

    /// The clip as the view shows it: the gesture's preview, an edit not
    /// back from the engine yet, or the project's.
    pub(super) fn clip<'a>(&'a self, ctx: &Ctx<'a>) -> Option<&'a Clip> {
        let id = ctx.ui.edit_clip?;
        if let Some(p) = self.preview.as_ref().filter(|c| c.id == id) {
            return Some(p);
        }
        if let Some(p) = self.pending.as_ref().filter(|p| p.clip.id == id) {
            return Some(&p.clip);
        }
        self.project_clip(ctx).map(|(_, c)| c)
    }

    pub(super) fn track<'a>(&self, ctx: &Ctx<'a>) -> Option<&'a Arc<Track>> {
        self.project_clip(ctx).map(|(t, _)| t)
    }

    pub(super) fn take<'a>(&'a self, ctx: &Ctx<'a>) -> Option<&'a MidiTake> {
        self.clip(ctx).and_then(|c| c.midi())
    }

    /// The instrument's plugin entry (note names, knob labels).
    pub(super) fn entry(&self, ctx: &Ctx) -> Option<&'static crate::plugins::Entry> {
        let t = self.track(ctx)?;
        crate::plugins::find(&t.instrument.as_ref()?.plugin)
    }

    // 1.12.0 bass
    /// Names of MIDI keys for the keys column: the instrument's (a drum
    /// machine's voices), or NIRUBASS's keyswitches.
    pub(super) fn key_names(&self, ctx: &Ctx) -> &'static [(u8, &'static str)] {
        match self.entry(ctx).map(|e| e.note_names) {
            Some(n) if !n.is_empty() => n,
            _ if self.track(ctx).is_some_and(|t| crate::bass::is_bass(t)) => {
                crate::bass::key_names()
            }
            _ => &[],
        }
    }

    pub(super) fn scale(&self, ctx: &Ctx) -> Option<(u8, &'static Scale)> {
        let (root, name) = ctx.ui.scale.as_ref()?;
        scales::find(name).map(|s| (*root % 12, s))
    }

    /// Drop the local copy once the engine has the edit (or something
    /// else changed the clip), fit the zoom to a newly shown clip, keep
    /// the selection inside the take.
    fn sync(&mut self, r: R, ctx: &Ctx) {
        if let Some(p) = &self.pending {
            let cur = self.project_clip(ctx).map(|(_, c)| c.clone());
            if cur != p.base || ctx.version > p.version + 90 {
                self.pending = None;
            }
        }
        self.drum_sync(ctx);
        self.sync_rows(ctx);
        // 1.7.0 edit: the dragged lane height, until the track has it
        // (1.9.0: the heights sent wait for the track in `lanes_wait`).
        if !matches!(self.drag, Some(Drag::LaneSplit { .. })) {
            self.lanes_live = None;
            self.lane_live = None;
        }
        if let Some((id, h, hs, version)) = &self.lanes_wait {
            let done = ctx
                .project
                .track(*id)
                .is_none_or(|t| t.x.lanes_h == *h && t.x.lane_hs == *hs);
            if done || ctx.version > version + 90 {
                self.lanes_wait = None;
            }
        }
        self.geo = self.layout(r, ctx);
        self.drum_n = if self.geo.hits {
            self.drum_rows(ctx).len()
        } else {
            0
        };
        if ctx.ui.edit_clip != self.fitted {
            self.fitted = ctx.ui.edit_clip;
            self.sel.clear();
            self.drag = None;
            self.preview = None;
            self.drum_scroll = 0.0;
            self.drum_rename = None;
            // 1.7.0 edit: a drum or one-shot track starts with the
            // velocity lane alone; the next other track gets the usual
            // lanes back (unless they were changed meanwhile).
            let drumish = self.track(ctx).is_some_and(|t| t.hits() || t.auto_hits());
            if drumish && self.lanes == DEFAULT_LANES {
                self.lanes = vec![LANE_VEL];
                self.lanes_drum = true;
            } else if !drumish && self.lanes_drum {
                if self.lanes == [LANE_VEL] {
                    self.lanes = DEFAULT_LANES.to_vec();
                }
                self.lanes_drum = false;
            }
            if let Some(c) = self.clip(ctx).cloned() {
                if let Some(t) = c.midi() {
                    for l in &t.cc {
                        if !self.lanes.contains(&l.cc) {
                            self.lanes.push(l.cc);
                        }
                    }
                    self.geo = self.layout(r, ctx);
                }
                if !std::mem::take(&mut self.keep_zoom) {
                    self.fit(&c, ctx);
                }
            }
        }
        let n = self.take(ctx).map(|t| t.notes.len()).unwrap_or(0);
        self.sel.retain(|&i| i < n);
        self.clamp_rows();
        // The drum grid starts at the clip: no empty column before it.
        if self.geo.hits {
            if let Some(c) = self.clip(ctx) {
                self.scroll_b = self.scroll_b.max(c.start);
            }
        }
    }

    /// Zoom so the whole clip shows, rows around its notes.
    pub fn fit(&mut self, c: &Clip, ctx: &Ctx) {
        let roll = self.geo.roll;
        let end = clip_end(c, ctx.tm);
        let len = (end - c.start).max(1.0);
        let margin = len * 0.04;
        // The drum grid starts at the clip (the margin goes to the end).
        let before = if self.geo.hits { 0.0 } else { margin };
        self.scroll_b = (c.start - before).max(0.0);
        self.ppb = ((roll.w as f64 / (len + before + margin)) as f32).clamp(2.0, 400.0);
        if let Some(t) = c.midi() {
            // 1.12.0 bass: a bass fits its played notes (the keyswitches
            // are far above) and starts on its own range.
            let bass = self.track(ctx).and_then(|t| crate::bass::track_setup(t));
            let (lo, hi) = t
                .notes
                .iter()
                .filter(|n| bass.is_none() || !crate::bass::is_keyswitch(n.2))
                .fold((127u8, 0u8), |(a, b), n| (a.min(n.2), b.max(n.2)));
            let (lo, hi) = match bass {
                _ if lo <= hi => (lo, hi),
                Some((cfg, _)) => crate::bass::view_keys(&cfg),
                None => (48, 72),
            };
            let span = (self.row_of(lo) - self.row_of(hi)).abs() + 7.0;
            self.row_h = (roll.h / span).clamp(7.0, 16.0);
            let mid = (self.row_of(lo) + self.row_of(hi)) / 2.0;
            self.scroll_rows = mid - roll.h / self.row_h / 2.0;
        }
        self.clamp_rows();
    }

    pub(super) fn clamp_rows(&mut self) {
        let vis = self.geo.roll.h / self.row_h.max(1.0);
        self.scroll_rows = self.scroll_rows.clamp(0.0, (self.n_rows() - vis).max(0.0));
        self.scroll_b = self.scroll_b.max(-1.0);
    }

    // ----- layout and coordinates -----

    /// Where the parts of the view go in `r`.
    pub fn layout(&self, r: R, ctx: &Ctx) -> Geo {
        let audio = self.clip(ctx).is_some_and(|c| !c.is_midi());
        let hits = !audio && self.hits_on(ctx);
        // 1.17 toolbar: groups under labels, on two rows when narrow.
        let hh = if audio {
            HEADER_H
        } else if self.group_rows(r.w, hits, ctx) > 1 {
            HEADER_H_TWO
        } else {
            HEADER_H_GROUPS
        };
        let header = R::new(r.x, r.y, r.w, hh);
        let mut y = r.y + hh;
        let qstrip = if self.qstrip && !audio {
            y += QSTRIP_H;
            Some(R::new(r.x, y - QSTRIP_H, r.w, QSTRIP_H))
        } else {
            None
        };
        let gstrip = if self.gstrip && !audio && !hits {
            y += QSTRIP_H;
            Some(R::new(r.x, y - QSTRIP_H, r.w, QSTRIP_H))
        } else {
            None
        };
        let istrip = if self.istrip && !audio && !hits {
            y += QSTRIP_H;
            Some(R::new(r.x, y - QSTRIP_H, r.w, QSTRIP_H))
        } else {
            None
        };
        let kw = if audio {
            0.0
        } else if hits {
            KEYS_W_DRUM
        } else if !self.key_names(ctx).is_empty() {
            KEYS_W_NAMES
        } else {
            KEYS_W
        };
        let ruler = R::new(r.x + kw, y, r.w - kw, RULER_H);
        y += RULER_H;
        let rest = (r.bottom() - y).max(0.0);
        // 1.6.3 edmix: drums get a velocity lane, taller when the rows
        // leave room (1.7.0 edit: ALL DRUMS too, over its clips).
        let drum_vel = hits && self.drum_vel;
        let drum_cc4 = hits && !self.kit && self.hat_lane_on(ctx);
        let n = if audio || hits {
            drum_vel as usize + drum_cc4 as usize
        } else {
            self.lanes.len()
        };
        // 1.7.0 edit: the height the line over the lanes was dragged to
        // (kept per track), else the default.
        let chosen = self.lanes_h_chosen(ctx);
        let default = if drum_vel || drum_cc4 {
            let rows = self.drum_rows(ctx).len() as f32;
            (rest - rows * super::drum::ROW_MAX_FEW)
                .clamp(LANE_H, DRUM_LANE_MAX)
                .min(rest * 0.42)
        } else {
            (n as f32 * LANE_H).min(rest * 0.42)
        };
        let lanes_h = match chosen {
            _ if n == 0 => 0.0,
            Some(h) => fit_lanes(h, n, rest),
            None => default,
        };
        // 1.9.0 edit: the piano roll's lanes sized one by one.
        let hs = if audio || hits {
            Vec::new()
        } else {
            self.lane_heights(ctx, lanes_h, default, rest)
        };
        let lanes_h = if hs.is_empty() {
            lanes_h
        } else {
            hs.iter().sum()
        };
        let roll = R::new(r.x + kw, y, r.w - kw, rest - lanes_h);
        let keys = R::new(r.x, y, kw, roll.h);
        let mut lanes = Vec::new();
        if drum_vel || drum_cc4 {
            let mut ly = roll.bottom();
            let each = lanes_h / n.max(1) as f32;
            let both = [(drum_vel, LANE_VEL), (drum_cc4, 4u8)];
            for (_, cc) in both.into_iter().filter(|b| b.0) {
                lanes.push((
                    cc,
                    R::new(r.x, ly, kw, each),
                    R::new(r.x + kw, ly, r.w - kw, each),
                ));
                ly += each;
            }
        }
        if !audio && !hits {
            let mut ly = roll.bottom();
            for (&cc, &lane_h) in self.lanes.iter().zip(&hs) {
                lanes.push((
                    cc,
                    R::new(r.x, ly, kw, lane_h),
                    R::new(r.x + kw, ly, r.w - kw, lane_h),
                ));
                ly += lane_h;
            }
        }
        let mut g = Geo {
            r,
            audio,
            hits,
            header,
            qstrip,
            gstrip,
            istrip,
            ruler,
            keys,
            roll,
            lanes,
            items: Vec::new(),
            groups: Vec::new(),
        };
        (g.items, g.groups) = self.items(&g, ctx);
        g
    }

    // 1.16 drummer
    /// HITS: whether the hi-hat openness lane (CC4) shows: as chosen,
    /// else when the take has CC4 points.
    pub(super) fn hat_lane_on(&self, ctx: &Ctx) -> bool {
        self.drum_cc4.unwrap_or_else(|| {
            self.take(ctx)
                .and_then(|t| t.lane(4))
                .is_some_and(|l| !l.points.is_empty())
        })
    }

    // 1.7.0 edit
    /// The lanes' height chosen for the shown track (dragged now, or
    /// kept in the track), if any.
    pub(super) fn lanes_h_chosen(&self, ctx: &Ctx) -> Option<f32> {
        let t = self.track(ctx)?;
        match self.lanes_live {
            Some((id, h)) if id == t.id => Some(h),
            _ => {
                let s = self.lanes_saved(t).0;
                (s > 0).then_some(s as f32)
            }
        }
    }

    // 1.9.0 edit
    /// The track's lane heights (`lanes_h`, `lane_hs`), or the ones just
    /// sent to it while it does not have them yet.
    pub(super) fn lanes_saved<'a>(&'a self, t: &'a Track) -> (u16, &'a [(u8, u16)]) {
        match &self.lanes_wait {
            Some((id, h, hs, _)) if *id == t.id => (*h, hs),
            _ => (t.x.lanes_h, &t.x.lane_hs),
        }
    }

    /// The piano roll's lanes' heights in `self.lanes` order: the shared
    /// height (`total` over them, as before) unless some lane has its
    /// own; then a lane is its own height or the shared one's share
    /// (`default` when none was chosen), all scaled to the line over
    /// them while it is dragged, and never so tall the roll goes.
    fn lane_heights(&self, ctx: &Ctx, total: f32, default: f32, rest: f32) -> Vec<f32> {
        let n = self.lanes.len();
        if n == 0 {
            return Vec::new();
        }
        let Some(t) = self.track(ctx) else {
            return vec![total / n as f32; n];
        };
        let (shared, saved) = self.lanes_saved(t);
        let own = |cc: u8| -> Option<f32> {
            match self.lane_live {
                Some((id, c, h)) if id == t.id && c == cc => Some(h),
                _ => saved
                    .iter()
                    .find(|l| l.0 == cc)
                    .map(|l| l.1 as f32)
                    .filter(|h| *h > 0.0),
            }
        };
        if self.lanes.iter().all(|&cc| own(cc).is_none()) {
            return vec![total / n as f32; n];
        }
        let base = if shared > 0 { shared as f32 } else { default };
        let def = base / n as f32;
        let mut hs: Vec<f32> = self
            .lanes
            .iter()
            .map(|&cc| own(cc).unwrap_or(def).max(LANE_MIN))
            .collect();
        let sum: f32 = hs.iter().sum();
        let target = match self.lanes_live {
            Some((id, h)) if id == t.id => fit_lanes(h, n, rest),
            _ => sum.min(rest * 0.75),
        };
        if sum > 0.0 && (target - sum).abs() > 0.01 {
            let f = target / sum;
            hs.iter_mut().for_each(|h| *h *= f);
        }
        hs
    }

    /// The pointer is over the velocity lane (no gesture on).
    fn on_vel_lane(&self) -> bool {
        self.drag.is_none()
            && self.hover.is_some_and(|(x, y)| {
                self.geo
                    .lanes
                    .iter()
                    .any(|l| l.0 == LANE_VEL && l.2.contains(x, y))
            })
    }

    /// The line over the lanes (the roll's bottom edge) is at `y`.
    pub(super) fn on_split(&self, x: f32, y: f32) -> bool {
        let g = &self.geo;
        !g.audio
            && !g.lanes.is_empty()
            && x >= g.r.x
            && x <= g.r.right()
            && (y - g.roll.bottom()).abs() <= SPLIT_GRAB
    }

    // 1.9.0 edit
    /// The top edge of a lane below the first is at `y`: its index in
    /// `geo.lanes` (not over the lane name's close mark).
    pub(super) fn on_edge(&self, x: f32, y: f32) -> Option<usize> {
        let g = &self.geo;
        if g.audio || g.hits || x < g.r.x || x > g.r.right() {
            return None;
        }
        g.lanes
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(i, (_, label, _))| {
                let close = R::new(label.right() - 18.0, label.y + 2.0, 16.0, 16.0);
                // Mostly below the edge: the lane above keeps its lowest
                // stems (velocity 1) to grab.
                (y >= label.y - 1.0 && y <= label.y + SPLIT_GRAB && !close.contains(x, y))
                    .then_some(i)
            })
    }

    // 1.17 toolbar
    /// The header's button groups with their buttons' widths: VIEW (what
    /// shows), WRITE (how new notes go in), GRID and PLAY.
    fn group_plan(&self, hits: bool) -> Vec<(&'static str, Vec<(Hw, f32)>)> {
        let view = if hits {
            vec![
                (Hw::Hits, 58.0),
                (Hw::Used, 92.0),
                (Hw::Kit, 86.0),
                (Hw::VelLane, 78.0),
                (Hw::HatLane, 74.0),
                (Hw::Ghosts, 64.0),
            ]
        } else {
            vec![
                (Hw::Hits, 58.0),
                (Hw::Root, 66.0),
                (Hw::Scale, 120.0),
                (Hw::Lock, 48.0),
                (Hw::Ghosts, 64.0),
            ]
        };
        let write = if hits {
            vec![
                (Hw::Draw, 52.0),
                (Hw::Step, 50.0),
                (Hw::HitVel, 84.0),
                (Hw::Drummer, 92.0),
            ]
        } else {
            vec![(Hw::Draw, 52.0), (Hw::Step, 50.0), (Hw::Gen, 78.0)]
        };
        vec![
            ("VIEW", view),
            ("WRITE", write),
            (
                "GRID",
                vec![
                    (Hw::Grid, 54.0),
                    (Hw::Triplet, 70.0),
                    (Hw::Snap, 52.0),
                    (Hw::QToggle, 74.0),
                ],
            ),
            ("PLAY", vec![(Hw::Hear, 50.0), (Hw::Follow, 64.0)]),
        ]
    }

    /// One row of groups, or two when one would squeeze the buttons too
    /// much (a narrow Edit, the split's pane, takes).
    pub(super) fn group_rows(&self, w: f32, hits: bool, ctx: &Ctx) -> usize {
        let plan = self.group_plan(hits);
        let n: usize = plan.iter().map(|g| g.1.len()).sum();
        let natural: f32 = plan
            .iter()
            .flat_map(|g| g.1.iter().map(|b| b.1))
            .sum::<f32>()
            + 4.0 * (n - 1) as f32
            + GROUP_GAP * (plan.len() - 1) as f32;
        let takes = if self.clip(ctx).is_some_and(|c| c.takes() > 1) {
            108.0
        } else {
            0.0
        };
        let lane = if hits { 0.0 } else { 78.0 };
        let room = w - 16.0 - TITLE_MIN - takes - lane;
        if natural * GROUP_SQUEEZE <= room {
            1
        } else {
            2
        }
    }

    /// The header's controls (fixed widths, so events and drawing agree
    /// without measuring text), and the groups' plates.
    #[allow(clippy::type_complexity)]
    fn items(&self, g: &Geo, ctx: &Ctx) -> (Vec<(Hw, R)>, Vec<(&'static str, R)>) {
        let mut v = Vec::new();
        let mut plates = Vec::new();
        let h = g.header;
        let (y, bh) = if g.audio {
            (h.y + 4.0, h.h - 8.0)
        } else {
            (h.y + GROUP_TOP, GROUP_BH)
        };
        let mut x = h.x + 8.0 + TITLE_W;
        let put = |v: &mut Vec<(Hw, R)>, x: &mut f32, hw: Hw, w: f32| {
            v.push((hw, R::new(*x, y, w, bh)));
            *x += w + 4.0;
        };
        if self.clip(ctx).is_some_and(|c| c.takes() > 1) {
            put(&mut v, &mut x, Hw::TakePrev, 22.0);
            x += 52.0;
            put(&mut v, &mut x, Hw::TakeNext, 22.0);
            x += 6.0;
        }
        if g.audio {
            x += 8.0;
            put(&mut v, &mut x, Hw::Gain, 108.0);
            put(&mut v, &mut x, Hw::FadeIn, 112.0);
            put(&mut v, &mut x, Hw::FadeOut, 118.0);
            x += 8.0;
            put(&mut v, &mut x, Hw::Snap, 52.0);
            put(&mut v, &mut x, Hw::Zero, 64.0);
            put(&mut v, &mut x, Hw::Follow, 64.0);
            put(&mut v, &mut x, Hw::VZoom, 70.0);
            put(&mut v, &mut x, Hw::Warp, 52.0); // 1.10.0 quant
            put(&mut v, &mut x, Hw::Spectrum, 76.0); // 1.19 spectrum
            fit_row(&mut v, h.x + 8.0 + TITLE_MIN, h.right() - 8.0);
            return (v, plates);
        }
        // 1.17 toolbar: the groups, on one row or two.
        let plan = self.group_plan(g.hits);
        let two = h.h > HEADER_H_GROUPS + 1.0;
        let rows: Vec<&[(&'static str, Vec<(Hw, f32)>)]> = if two {
            vec![&plan[..2], &plan[2..]]
        } else {
            vec![&plan[..]]
        };
        let x0 = x;
        let lane = if g.hits { 0.0 } else { 78.0 };
        let mut first_end = x;
        for (ri, row_groups) in rows.iter().enumerate() {
            let ry = y + ri as f32 * (GROUP_TOP + GROUP_BH);
            let mut row: Vec<(Hw, R)> = if ri == 0 {
                std::mem::take(&mut v)
            } else {
                Vec::new()
            };
            let mut x = if ri == 0 { x0 } else { h.x + 8.0 + TITLE_W };
            let mut ranges = Vec::new();
            for (label, buttons) in row_groups.iter() {
                let a = row.len();
                for (hw, w) in buttons {
                    row.push((*hw, R::new(x, ry, *w, bh)));
                    x += w + 4.0;
                }
                ranges.push((*label, a, row.len()));
                x += GROUP_GAP - 4.0;
            }
            let right = h.right() - 8.0 - if ri == 0 { lane } else { 0.0 };
            let end = fit_row(&mut row, h.x + 8.0 + TITLE_MIN, right);
            if ri == 0 {
                first_end = end;
            }
            for (label, a, b) in ranges {
                if let (Some(f), Some(l)) = (row.get(a), row.get(b.max(1) - 1)) {
                    plates.push((
                        label,
                        R::new(
                            f.1.x - 4.0,
                            ry - GROUP_TOP + 2.0,
                            l.1.right() - f.1.x + 8.0,
                            GROUP_TOP + bh,
                        ),
                    ));
                }
            }
            v.extend(row);
        }
        let add = R::new(h.right() - 78.0, y, 70.0, bh);
        if add.x > first_end && !g.hits {
            v.push((Hw::AddLane, add));
        }
        if let Some(q) = g.gstrip {
            let (y, bh) = (q.y + 4.0, q.h - 8.0);
            let mut x = q.x + 160.0;
            for (hw, w, gap) in [
                (Hw::GStyle, 92.0, 6.0),
                (Hw::GRoot, 62.0, 4.0),
                (Hw::GScale, 150.0, 6.0),
                (Hw::GDensity, 132.0, 6.0),
                (Hw::GRegister, 96.0, 6.0),
                (Hw::GSeed, 76.0, 16.0),
                (Hw::GApply, 132.0, 6.0),
                (Hw::GNew, 168.0, 6.0),
            ] {
                v.push((hw, R::new(x, y, w, bh)));
                x += w + gap;
            }
        }
        if let Some(q) = g.qstrip {
            let (y, bh) = (q.y + 4.0, q.h - 8.0);
            let mut x = q.x + 160.0;
            let mut row = Vec::new();
            for (hw, w, gap) in [
                (Hw::QStrength, 124.0, 6.0),
                (Hw::QEnds, 98.0, 6.0),
                (Hw::QSwing, 104.0, 6.0),
                (Hw::QGroove, 132.0, 6.0),
                (Hw::QApply, 84.0, 24.0),
                (Hw::QRec, 92.0, 70.0),
                (Hw::QHuman, 118.0, 6.0),
                (Hw::HApply, 104.0, 6.0),
            ] {
                row.push((hw, R::new(x, y, w, bh)));
                x += w + gap;
            }
            fit_row(&mut row, q.x + 160.0, q.right() - 8.0);
            v.extend(row);
        }
        if let Some(q) = g.istrip {
            v.extend(self.inspector_items(q));
        }
        (v, plates)
    }

    pub(super) fn x_of(&self, beat: f64) -> f32 {
        self.geo.roll.x + ((beat - self.scroll_b) * self.ppb as f64) as f32
    }

    pub(super) fn beat_at(&self, x: f32) -> f64 {
        self.scroll_b + ((x - self.geo.roll.x) / self.ppb) as f64
    }

    /// The top of key `k`'s row.
    pub(super) fn y_of(&self, k: u8) -> f32 {
        self.geo.roll.y + (self.row_of(k) - self.scroll_rows) * self.row_h
    }

    /// Key `k`'s row from the top (key 127, or the scale's highest key in
    /// the scale view; a key outside the scale shares the row below it).
    pub(super) fn row_of(&self, k: u8) -> f32 {
        if self.rows.is_empty() {
            return (127 - k.min(127)) as f32;
        }
        self.rows
            .iter()
            .position(|&r| r <= k)
            .unwrap_or(self.rows.len() - 1) as f32
    }

    /// How many rows the roll has.
    pub(super) fn n_rows(&self) -> f32 {
        if self.rows.is_empty() {
            128.0
        } else {
            self.rows.len() as f32
        }
    }

    /// Whether key `k` has a row of its own (every key, or the scale's).
    pub(super) fn has_row(&self, k: u8) -> bool {
        self.rows.is_empty() || self.rows.contains(&k)
    }

    pub(super) fn key_at(&self, y: f32) -> u8 {
        let i = ((y - self.geo.roll.y) / self.row_h + self.scroll_rows).floor();
        if self.rows.is_empty() {
            return (127.0 - i).clamp(0.0, 127.0) as u8;
        }
        self.rows[(i.max(0.0) as usize).min(self.rows.len() - 1)]
    }

    /// The rectangle of a note of a clip starting at `start`.
    pub(super) fn note_rect(&self, start: f64, n: &Note) -> R {
        let x0 = self.x_of(start + n.0);
        let x1 = self.x_of(start + n.end());
        R::new(x0, self.y_of(n.2), (x1 - x0).max(2.0), self.row_h)
    }

    /// The note under (x, y) and which part of it (the last drawn wins).
    pub fn hit_note(&self, ctx: &Ctx, x: f32, y: f32) -> Option<(usize, Zone)> {
        let c = self.clip(ctx)?;
        let t = c.midi()?;
        let key = self.key_at(y);
        if !self.geo.roll.contains(x, y) {
            return None;
        }
        for (i, n) in t.notes.iter().enumerate().rev() {
            if n.2 != key {
                continue;
            }
            let r = self.note_rect(c.start, n);
            if x < r.x - 1.0 || x > r.right() + 1.0 {
                continue;
            }
            let edge = EDGE.min(r.w / 3.0);
            let z = if x >= r.right() - edge {
                Zone::Right
            } else if x <= r.x + edge && r.w > 12.0 {
                Zone::Left
            } else {
                Zone::Body
            };
            return Some((i, z));
        }
        None
    }

    pub(super) fn grid(&self, ctx: &Ctx) -> f64 {
        ctx.ui.grid.max(1.0 / 64.0)
    }

    // 1.6.3 rec
    /// The grid edits snap to and the lines show. With ADAPTIVE on (the
    /// grid chip in Record) it follows the zoom like Record's, but never
    /// finer than the chosen grid: zoomed out it goes to coarser lines
    /// that stay apart. Quantize, steps and new note lengths keep the
    /// chosen grid (`grid`).
    pub(super) fn snap_grid(&self, ctx: &Ctx) -> f64 {
        let g = self.grid(ctx);
        if ctx.ui.adaptive {
            super::snap::adaptive(g, self.ppb).max(g)
        } else {
            g
        }
    }

    fn snap(&self, ctx: &Ctx, beat: f64, floor: bool) -> f64 {
        if ctx.ui.snap {
            snap_beat(ctx.tm, beat, self.snap_grid(ctx), floor)
        } else {
            beat
        }
    }

    /// The selection, or every note when nothing is selected.
    fn sel_or_all(&self, ctx: &Ctx) -> Vec<usize> {
        if self.sel.is_empty() {
            (0..self.take(ctx).map(|t| t.notes.len()).unwrap_or(0)).collect()
        } else {
            self.sel.clone()
        }
    }

    // ----- edits -----

    /// Send a changed clip as one Op (nothing when it did not change).
    pub(super) fn commit(&mut self, mut c: Clip, ctx: &Ctx, out: &mut Vec<Action>) {
        if let ClipData::Midi { len, takes, looped } = &mut c.data {
            // The clip grows to the bar line after its last note.
            let end = takes
                .get(c.take.min(takes.len().saturating_sub(1)))
                .map(|t| t.notes.iter().fold(0.0f64, |a, n| a.max(n.end())))
                .unwrap_or(0.0);
            match looped {
                // A looped clip: its source grows; the repeats follow.
                Some(src) if end > *src + 1e-9 => {
                    *src = ctx.tm.next_bar_line(c.start + end) - c.start;
                    *len = len.max(*src);
                }
                Some(_) => {}
                None if end > *len + 1e-9 => {
                    *len = ctx.tm.next_bar_line(c.start + end) - c.start;
                }
                None => {}
            }
        }
        let base = self.project_clip(ctx).map(|(_, c)| c.clone());
        if Some(&c) == self.clip(ctx) && self.preview.is_none() {
            return;
        }
        if base.as_ref() == Some(&c) {
            self.pending = None;
            return;
        }
        out.push(Action::Op(Op::SetClip { clip: c.clone() }));
        self.pending = Some(Pending {
            base,
            clip: c,
            version: ctx.version,
        });
    }

    /// Run `f` on a copy of the shown take; commit the result and take
    /// the selection it returns.
    fn edit_take(
        &mut self,
        ctx: &Ctx,
        out: &mut Vec<Action>,
        f: impl FnOnce(&mut MidiTake, &[usize]) -> Option<Vec<usize>>,
        all: bool,
    ) -> bool {
        let Some(mut c) = self.clip(ctx).cloned() else {
            return false;
        };
        let sel = if all {
            self.sel_or_all(ctx)
        } else {
            self.sel.clone()
        };
        let Some(t) = c.midi_mut() else {
            return false;
        };
        if let Some(s) = f(t, &sel) {
            self.sel = s;
        }
        self.commit(c, ctx, out);
        out.push(Action::Redraw);
        true
    }

    /// Hear a note drawn, moved or chosen: a short note on the track's
    /// instrument (nothing when hearing is off).
    /// With the mouse (`on`, then `on == false` when it is let go) the
    /// note sounds while it is held; a new pitch ends the one before.
    pub(super) fn audition(&self, key: u8, on: bool, ctx: &Ctx, out: &mut Vec<Action>) {
        if let Some(k) = self.held.take() {
            out.push(Action::Send(ToEngine::NoteRelease {
                key: k,
                min_ms: HOLD_MIN_MS,
            }));
        }
        if !on || !self.hear {
            return;
        }
        self.held.set(Some(key & 127));
        out.push(Action::Send(ToEngine::Note {
            key: key & 127,
            vel: self.last_vel.max(1),
            ms: HOLD_MAX_MS,
            track: self.hear_track(ctx),
        }));
    }

    /// Hear a note chosen from the keyboard: a short one.
    pub(super) fn audition_short(&self, key: u8, ctx: &Ctx, out: &mut Vec<Action>) {
        if !self.hear {
            return;
        }
        out.push(Action::Send(ToEngine::Note {
            key: key & 127,
            vel: self.last_vel.max(1),
            ms: AUDITION_MS,
            track: self.hear_track(ctx),
        }));
    }

    /// The track whose instrument the Edit view sounds: the clip's own,
    /// armed or not (another armed track must not take the notes).
    fn hear_track(&self, ctx: &Ctx) -> Option<u32> {
        self.track(ctx)
            .filter(|t| t.kind == TrackKind::Instrument)
            .map(|t| t.id)
    }

    /// A key of the piano at the left: it sounds while it is held.
    fn piano_key(&self, key: u8, on: bool, ctx: &Ctx, out: &mut Vec<Action>) {
        let data = if on {
            [0x90, key & 127, self.last_vel.max(1)]
        } else {
            [0x80, key & 127, 0]
        };
        out.push(Action::Send(ToEngine::Midi {
            data,
            track: self.hear_track(ctx),
        }));
    }

    fn toggle_hear(&mut self, out: &mut Vec<Action>) {
        self.hear = !self.hear;
        out.push(Action::Say(
            if self.hear {
                "Notes sound while you draw and move them"
            } else {
                "Notes are silent while you draw and move them"
            }
            .into(),
        ));
    }

    /// Step input on (the cursor at the play position, on the grid, or
    /// after the selected notes) or off.
    pub(super) fn toggle_step(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        if self.step.is_some() {
            self.step_off(out);
            out.push(Action::Say("Step input off".into()));
            return;
        }
        let Some(c) = self.clip(ctx).cloned() else {
            return;
        };
        if !c.is_midi() {
            out.push(Action::Say("Step input writes in MIDI clips".into()));
            return;
        }
        let after_sel = self
            .take(ctx)
            .and_then(|t| self.sel.iter().map(|&i| t.notes[i].end()).reduce(f64::max));
        let at = match after_sel {
            Some(e) => e,
            None => (self.snap(ctx, ctx.status.beat, false) - c.start).max(0.0),
        };
        self.step = Some(midiedit::StepInput::new(at));
        self.step_clip = Some(c.id);
        out.push(Action::Send(ToEngine::StepInput { on: true }));
        out.push(Action::Say(
            "Step input: play notes or chords, 0 rests, Left/Right move the cursor, Insert ends"
                .into(),
        ));
    }

    fn step_off(&mut self, out: &mut Vec<Action>) {
        if self.step.take().is_some() {
            out.push(Action::Send(ToEngine::StepInput { on: false }));
        }
        self.step_clip = None;
    }

    /// Notes from the keyboard while step input is on.
    fn step_notes(&mut self, notes: &[(u8, u8)], ctx: &Ctx, out: &mut Vec<Action>) {
        if self.step.is_none() || self.clip(ctx).map(|c| c.id) != self.step_clip {
            self.step_off(out);
            return;
        }
        let grid = self.grid(ctx);
        let mut add: Vec<Note> = Vec::new();
        if let Some(st) = self.step.as_mut() {
            for &(k, v) in notes {
                if let Some(n) = st.note(k, v, grid) {
                    add.extend(n);
                }
            }
        }
        if add.is_empty() {
            return;
        }
        self.last_vel = add[0].3;
        self.edit_take(ctx, out, |t, _| Some(add_notes(t, &add)), false);
        self.reveal_cursor(ctx);
        out.push(Action::Redraw);
    }

    /// Scroll so the step cursor shows.
    fn reveal_cursor(&mut self, ctx: &Ctx) {
        let (Some(st), Some(c)) = (self.step.as_ref(), self.clip(ctx)) else {
            return;
        };
        let x = self.x_of(c.start + st.cursor);
        let roll = self.geo.roll;
        if x > roll.right() - 40.0 || x < roll.x {
            self.scroll_b = c.start + st.cursor - (roll.w * 0.25 / self.ppb) as f64;
        }
    }

    /// Fit the view to the selected notes (all of them with none).
    fn zoom_selection(&mut self, ctx: &Ctx) {
        let Some(c) = self.clip(ctx).cloned() else {
            return;
        };
        let Some(t) = c.midi() else {
            self.fit(&c, ctx);
            return;
        };
        let idx: Vec<usize> = if self.sel.is_empty() {
            (0..t.notes.len()).collect()
        } else {
            self.sel.clone()
        };
        if idx.is_empty() {
            self.fit(&c, ctx);
            return;
        }
        let a = idx.iter().map(|&i| t.notes[i].0).fold(f64::MAX, f64::min);
        let e = idx
            .iter()
            .map(|&i| t.notes[i].end())
            .fold(f64::MIN, f64::max);
        let (lo, hi) = idx.iter().fold((127u8, 0u8), |(l, h), &i| {
            (l.min(t.notes[i].2), h.max(t.notes[i].2))
        });
        let roll = self.geo.roll;
        let len = (e - a).max(0.25);
        let margin = len * 0.08;
        self.scroll_b = c.start + a - margin;
        self.ppb = ((roll.w as f64 / (len + 2.0 * margin)) as f32).clamp(2.0, 400.0);
        let span = (self.row_of(lo) - self.row_of(hi)).abs() + 5.0;
        self.row_h = (roll.h / span).clamp(7.0, 28.0);
        let mid = (self.row_of(lo) + self.row_of(hi)) / 2.0;
        self.scroll_rows = mid - roll.h / self.row_h / 2.0;
        self.clamp_rows();
    }

    fn set_take(&mut self, ctx: &Ctx, d: i32, out: &mut Vec<Action>) {
        let Some(mut c) = self.clip(ctx).cloned() else {
            return;
        };
        let n = c.takes() as i32;
        if n < 2 {
            return;
        }
        c.take = (c.take as i32 + d).rem_euclid(n) as usize;
        self.sel.clear();
        out.push(Action::Say(format!("Take {} of {n}", c.take + 1)));
        self.commit(c, ctx, out);
    }

    /// What the roll shows: beats left and right, rows top and bottom.
    fn window(&self) -> [f64; 4] {
        let roll = self.geo.roll;
        [
            self.scroll_b,
            self.scroll_b + (roll.w.max(1.0) / self.ppb) as f64,
            self.scroll_rows as f64,
            (self.scroll_rows + roll.h.max(1.0) / self.row_h) as f64,
        ]
    }

    /// The zoom keys: zoom (`f`), then glide there from where it was.
    fn zoom_glide(&mut self, f: impl FnOnce(&mut Self)) {
        let from = self.window();
        let before = (self.scroll_b, self.ppb, self.row_h, self.scroll_rows);
        if let Some((_, (b, p, h, s))) = self.glide.take() {
            self.scroll_b = b;
            self.ppb = p;
            self.row_h = h;
            self.scroll_rows = s;
        }
        f(self);
        let to = self.window();
        if let Some(gl) = super::glide::Glide::new(from, to) {
            self.glide = Some((gl, (self.scroll_b, self.ppb, self.row_h, self.scroll_rows)));
            (self.scroll_b, self.ppb, self.row_h, self.scroll_rows) = before;
        }
    }

    /// A frame of a running zoom glide.
    fn glide_step(&mut self) {
        let Some((gl, (b, p, h, s))) = self.glide else {
            return;
        };
        let (v, done) = gl.now();
        if done {
            (self.scroll_b, self.ppb, self.row_h, self.scroll_rows) = (b, p, h, s);
            self.glide = None;
        } else {
            let roll = self.geo.roll;
            self.scroll_b = v[0];
            self.ppb = (roll.w.max(1.0) as f64 / (v[1] - v[0]).max(1e-6)) as f32;
            self.scroll_rows = v[2] as f32;
            self.row_h = (roll.h.max(1.0) as f64 / (v[3] - v[2]).max(1e-3)) as f32;
        }
    }

    /// Zoom time by `f` around x.
    pub fn zoom_x(&mut self, f: f32, x: f32) {
        let b = self.beat_at(x);
        self.ppb = (self.ppb * f).clamp(2.0, 600.0);
        self.scroll_b = b - ((x - self.geo.roll.x) / self.ppb) as f64;
        self.clamp_rows();
    }

    /// Zoom rows by `f` around y.
    pub fn zoom_y(&mut self, f: f32, y: f32) {
        let row = (y - self.geo.roll.y) / self.row_h + self.scroll_rows;
        self.row_h = (self.row_h * f).clamp(5.0, 40.0);
        self.scroll_rows = row - (y - self.geo.roll.y) / self.row_h;
        self.clamp_rows();
    }

    fn ui(&self, out: &mut Vec<Action>, ch: UiChange) {
        out.push(Action::Ui(ch));
    }

    /// The grid one step finer (`d` < 0) or coarser, keeping triplets.
    fn grid_step(&self, ctx: &Ctx, d: i32) -> f64 {
        super::snap::step(self.grid(ctx), d)
    }

    // ----- header controls -----

    fn header_click(&mut self, hw: Hw, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) {
        let back = matches!(m.ev, MouseEv::Down { button: 3, .. });
        let up = match m.ev {
            MouseEv::Wheel { dx, dy } => {
                if dy != 0.0 {
                    dy > 0.0
                } else {
                    dx > 0.0
                }
            }
            _ => !back,
        };
        let d: i32 = if up { 1 } else { -1 };
        match hw {
            Hw::TakePrev => self.set_take(ctx, -1, out),
            Hw::TakeNext => self.set_take(ctx, 1, out),
            Hw::Root => {
                let (root, name) = ctx
                    .ui
                    .scale
                    .clone()
                    .unwrap_or((0, scales::all()[0].name.to_string()));
                let root = (root as i32 + d).rem_euclid(12) as u8;
                self.ui(out, UiChange::Scale(Some((root, name))));
            }
            Hw::Scale => {
                let all = scales::all();
                let i = ctx
                    .ui
                    .scale
                    .as_ref()
                    .and_then(|(_, n)| all.iter().position(|s| s.name == n.as_str()));
                // None, then every scale in order, then None again.
                let cur = i.map(|i| i as i32 + 1).unwrap_or(0);
                let next = (cur + d).rem_euclid(all.len() as i32 + 1);
                let root = ctx.ui.scale.as_ref().map(|s| s.0).unwrap_or(0);
                let v = (next > 0).then(|| (root, all[next as usize - 1].name.to_string()));
                if v.is_none() && ctx.ui.scale_lock {
                    self.ui(out, UiChange::ScaleLock(false));
                }
                self.ui(out, UiChange::Scale(v));
            }
            Hw::Lock => {
                let on = !ctx.ui.scale_lock;
                if on && ctx.ui.scale.is_none() {
                    out.push(Action::Say("Choose a scale first".into()));
                } else {
                    self.ui(out, UiChange::ScaleLock(on));
                }
            }
            Hw::Ghosts => self.ui(out, UiChange::Ghosts(!ctx.ui.ghosts)),
            Hw::Grid => self.ui(out, UiChange::Grid(self.grid_step(ctx, -d))),
            Hw::Triplet => {
                let g = self.grid(ctx);
                let v = if is_triplet(g) {
                    g * 1.5
                } else {
                    g * 2.0 / 3.0
                };
                self.ui(out, UiChange::Grid(v));
            }
            Hw::Snap => self.ui(out, UiChange::Snap(!ctx.ui.snap)),
            Hw::Draw => self.draw_mode = !self.draw_mode,
            Hw::Hear => self.toggle_hear(out),
            Hw::Step => self.toggle_step(ctx, out),
            Hw::Follow => self.toggle_follow(),
            Hw::QToggle => self.qstrip = !self.qstrip,
            Hw::AddLane => self.add_lane(None),
            Hw::QStrength => {
                let v = (ctx.ui.strength + 0.05 * d as f32).clamp(0.0, 1.0);
                self.ui(out, UiChange::Strength(v));
            }
            Hw::QEnds => {
                self.q_mode = if d < 0 {
                    self.q_mode.prev()
                } else {
                    self.q_mode.next()
                }
            }
            Hw::QHuman => self.human = (self.human + 0.05 * d as f32).clamp(0.0, 1.0),
            Hw::QApply => {
                self.quantize(ctx, out);
            }
            Hw::HApply => {
                self.humanize(ctx, out);
            }
            Hw::Gain | Hw::FadeIn | Hw::FadeOut => self.audio_header(hw, d, m, ctx, out),
            Hw::Zero | Hw::VZoom | Hw::Warp | Hw::Spectrum => self.audio_toggle(hw, up, ctx, out),
            Hw::Hits => self.toggle_hits(ctx, out),
            Hw::Used => self.toggle_used_rows(ctx, out),
            // 1.16 drummer
            Hw::Drummer => {
                let (x, y) = self.drummer_menu_at();
                self.open_drummer_menu(x, y, ctx, out);
            }
            Hw::HatLane => self.drum_cc4 = Some(!self.hat_lane_on(ctx)),
            Hw::Kit => {
                self.kit = !self.kit;
                self.drum_scroll = 0.0;
            }
            Hw::VelLane => self.drum_vel = !self.drum_vel,
            Hw::HitVel => {
                let by = if m.mods.shift { 1 } else { 4 };
                // 1.17: a step sets a fixed velocity (HUMAN off).
                self.hit_vel = (self.hit_vel as i32 + by * d).clamp(1, 127) as u8;
                self.vel_human = false;
                out.push(Action::Say(format!("New hits: velocity {}", self.hit_vel)));
            }
            Hw::Gen => self.gstrip = !self.gstrip,
            Hw::GStyle => self.gen.style = self.gen.style.step(d),
            Hw::GRoot => {
                self.gen = self.gen_settings(ctx);
                self.gen.root = (self.gen.root as i32 + d).rem_euclid(12) as u8;
                self.gen_key_set = true;
            }
            Hw::GScale => {
                self.gen = self.gen_settings(ctx);
                let n = crate::generate::SCALES as i32;
                self.gen.scale = (self.gen.scale as i32 + d).rem_euclid(n) as usize;
                self.gen_key_set = true;
            }
            Hw::GDensity => {
                self.gen.density = ((self.gen.density + 0.05 * d as f32) * 20.0).round() / 20.0;
                self.gen.density = self.gen.density.clamp(0.0, 1.0);
            }
            Hw::GRegister => self.gen.register = (self.gen.register + d).clamp(1, 6),
            Hw::GSeed => self.gen.seed = (self.gen.seed as i64 + d as i64).clamp(1, 999) as u32,
            Hw::GApply => {
                self.generate(ctx, out, false);
            }
            Hw::GNew => {
                self.generate(ctx, out, true);
            }
            Hw::QSwing
            | Hw::QGroove
            | Hw::QRec
            | Hw::Inspect
            | Hw::IStart
            | Hw::ILen
            | Hw::IKey
            | Hw::IVel
            | Hw::ICh
            | Hw::IChance
            | Hw::IRatchet
            | Hw::IMute => self.tools_click(hw, d, m, ctx, out),
        }
        out.push(Action::Redraw);
    }

    /// Add `cc` (None: the next lane not shown) under the roll.
    pub fn add_lane(&mut self, cc: Option<u8>) {
        let cc = cc.or_else(|| LANE_ORDER.iter().copied().find(|c| !self.lanes.contains(c)));
        if let Some(cc) = cc {
            if !self.lanes.contains(&cc) {
                self.lanes.push(cc);
            }
        }
    }

    pub(super) fn quantize(&mut self, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let s = ctx.ui.strength;
        self.quantize_at(s, ctx, out)
    }

    /// The Generate settings in use: the roll's key and scale unless the
    /// strip's own were chosen.
    pub(super) fn gen_settings(&self, ctx: &Ctx) -> crate::generate::Settings {
        let mut s = self.gen.clone();
        if !self.gen_key_set {
            if let Some((root, name)) = &ctx.ui.scale {
                if let Some(i) = crate::generate::scale_index(name) {
                    s.root = *root % 12;
                    s.scale = i;
                }
            }
        }
        s
    }

    /// The stretch Generate writes over (absolute beats): the range drawn
    /// with Shift in the ruler, else the clip (its source when looped).
    pub(super) fn gen_span(&self, c: &Clip) -> (f64, f64) {
        let len = match &c.data {
            ClipData::Midi { len, looped, .. } => looped.unwrap_or(*len),
            _ => 0.0,
        };
        let (a, b) = (c.start, c.start + len);
        match self.gen_range {
            Some((id, x, y)) if id == c.id && y > x => (x.max(a), y.min(b)),
            _ => (a, b),
        }
    }

    /// Write NIRUOMEN's suggestion over the range (one undo step). Again
    /// right after (a new seed, or other settings): the last suggestion
    /// is replaced, not stacked.
    pub(super) fn generate(&mut self, ctx: &Ctx, out: &mut Vec<Action>, new_seed: bool) -> bool {
        let Some(mut c) = self.clip(ctx).cloned() else {
            return false;
        };
        if !c.is_midi() {
            out.push(Action::Say(
                "Generate writes notes: open a MIDI clip".into(),
            ));
            return false;
        }
        if new_seed {
            self.gen.seed = self.gen.seed % 999 + 1;
        }
        let s = self.gen_settings(ctx);
        let (from, to) = self.gen_span(&c);
        if to - from < 1e-6 {
            out.push(Action::Say("the range is empty".into()));
            return false;
        }
        let (num, den) = ctx.tm.meter_at(from);
        let bar = num as f64 * 4.0 / den.max(1) as f64;
        let made = crate::generate::generate(&s, from, to, bar, c.start);
        let id = c.id;
        let Some(t) = c.midi_mut() else {
            return false;
        };
        let base = match &self.gen_last {
            Some((cid, base, after)) if *cid == id && t.notes == *after => base.clone(),
            _ => t.notes.clone(),
        };
        let n = made.len();
        t.notes = base.clone();
        t.notes.extend(made);
        t.sort();
        self.gen_last = Some((id, base, t.notes.clone()));
        self.sel.clear();
        self.commit(c, ctx, out);
        out.push(Action::Say(format!(
            "Generated {n} notes: {}, {} {}, seed {} (Alt+Shift+G: another seed, Ctrl+Z: take them back)",
            s.style.name().to_lowercase(),
            ROOTS[(s.root % 12) as usize],
            crate::generate::scale_name(s.scale).to_lowercase(),
            s.seed
        )));
        out.push(Action::Redraw);
        true
    }

    pub(super) fn humanize(&mut self, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let time = self.grid(ctx) * 0.25 * self.human as f64;
        let vel = (24.0 * self.human).round() as u8;
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let seed = self.seed;
        out.push(Action::Say(format!("Humanize {:.0}%", self.human * 100.0)));
        self.edit_take(
            ctx,
            out,
            |t, sel| Some(midiedit::humanize(t, sel, time, vel, seed)),
            true,
        )
    }
}

impl View for EditView {
    fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        self.sync(r, ctx);
        self.glide_step();
        self.want_draw = false;
        // 1.7.0 perf: no audio clip shown, nothing to wait for.
        if !self.geo.audio || self.clip(ctx).is_none() {
            self.leave_wave();
        }
        if self.geo.audio {
            if let Some(rep) = super::taketools::take_pending() {
                self.au.menu = Some(super::taketools::media_menu(&rep, self.geo.r));
            }
        }
        self.draw_all(c, ctx);
        // 1.11.0 nav: the scroll bars (under the menus).
        if self.clip(ctx).is_some() {
            self.nav_draw(c, ctx);
        }
        if let Some(m) = &self.note_menu {
            m.draw(c, ctx.pal);
        }
        if let Some(m) = &self.au.menu {
            m.draw(c, ctx.pal);
        }
        if let Some((_, m)) = &self.lane_menu {
            m.draw(c, ctx.pal);
        }
        self.draw_vel_entry(c, ctx);
    }

    fn overlay(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) -> Vec<R> {
        if self.geo.r != r {
            self.sync(r, ctx);
        }
        if self.clip(ctx).is_none() {
            return Vec::new();
        }
        let beat = ctx.status.beat;
        // 1.11.0 nav: a hand scroll while playing pauses following.
        if self.following(ctx) && self.drag.is_none() && self.nav_drag.is_none() {
            let roll = self.geo.roll;
            let x = self.x_of(beat);
            if x > roll.right() - 8.0 || x < roll.x {
                // Turn the page: the playhead starts near the left edge
                // (not before the clip when it is inside it).
                self.scroll_b = beat - (roll.w * 0.05 / self.ppb) as f64;
                if let Some(c) = self.clip(ctx) {
                    if beat >= c.start {
                        self.scroll_b = self.scroll_b.max(c.start.min(beat));
                    }
                }
                self.want_draw = true;
                return Vec::new();
            }
        }
        self.draw_head(c, ctx)
    }

    fn overlay_look(&self, _r: R, ctx: &Ctx) -> u64 {
        let x = self.x_of(ctx.status.beat);
        let roll = self.geo.roll;
        if x < roll.x || x > roll.right() {
            return u64::MAX;
        }
        (x * 2.0).round() as u64
    }

    fn needs_draw(&self) -> bool {
        self.want_draw || self.glide.is_some() || self.au.warp.busy()
    }

    fn mouse(&mut self, m: &Mouse, r: R, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        if self.geo.r != r || matches!(m.ev, MouseEv::Down { .. }) {
            self.sync(r, ctx);
        }
        if self.clip(ctx).is_none() {
            return false;
        }
        // 1.9.0 edit: a press while the velocity is typed: inside the
        // box nothing, elsewhere it closes without a change.
        if let Some((_, box_r)) = &self.vel_entry {
            if matches!(m.ev, MouseEv::Down { .. }) {
                if !box_r.contains(m.x, m.y) {
                    self.vel_entry = None;
                }
                out.push(Action::Redraw);
                return true;
            }
        }
        if let Some((i, mut lm)) = self.lane_menu.take() {
            match m.ev {
                MouseEv::Down { .. } => {
                    let o = lm.click(m.x, m.y);
                    self.lane_menu = Some((i, lm));
                    self.lane_menu_out(o, ctx, out);
                }
                MouseEv::Move => {
                    if lm.hover_at(m.x, m.y) {
                        out.push(Action::Redraw);
                    }
                    self.lane_menu = Some((i, lm));
                }
                _ => self.lane_menu = Some((i, lm)),
            }
            return true;
        }
        if let Some(mut nm) = self.note_menu.take() {
            match m.ev {
                MouseEv::Down { .. } => {
                    let o = nm.click(m.x, m.y);
                    self.note_menu = Some(nm);
                    self.note_menu_out(o, ctx, out);
                }
                MouseEv::Move => {
                    if nm.hover_at(m.x, m.y) {
                        out.push(Action::Redraw);
                    }
                    self.note_menu = Some(nm);
                }
                _ => self.note_menu = Some(nm),
            }
            return true;
        }
        // 1.11.0 tools: the zoom group at the ruler's right end.
        if self.zoom_group_mouse(m, ctx, out) {
            return true;
        }
        // 1.11.0 nav: the scroll bars first.
        if self.nav_mouse(m, ctx, out) {
            return true;
        }
        if self.geo.audio {
            return self.audio_mouse(m, ctx, out);
        }
        // 1.7.0 edit: the line over the lanes sizes them (1.9.0: a
        // lane's top edge sizes that lane alone; a double-click resets).
        if matches!(m.ev, MouseEv::Down { button: 1, .. })
            && !self.geo.items.iter().any(|(_, r)| r.contains(m.x, m.y))
        {
            let double = matches!(m.ev, MouseEv::Down { double: true, .. });
            let edge = self.on_edge(m.x, m.y);
            let taken = if let Some(i) = edge {
                self.edge_down(i, m.y, double, ctx, out)
            } else if self.on_split(m.x, m.y) {
                self.split_down(m.y, m.mods.alt, double, ctx, out)
            } else {
                false
            };
            if taken {
                out.push(Action::Redraw);
                return true;
            }
        }
        // 1.17 loop ghosts: a repeat goes to its source, another clip
        // of the track opens.
        if self.drag.is_none() {
            if let Some(t) = self.loop_mouse(m, ctx, out) {
                return t;
            }
        }
        if self.geo.hits {
            if let Some(t) = super::drum::drum_mouse(self, m, ctx, out) {
                return t;
            }
        }
        self.midi_mouse(m, ctx, out)
    }

    fn key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let r = self.geo.r;
        self.sync(r, ctx);
        if self.clip(ctx).is_none() {
            return false;
        }
        if let Some((i, mut lm)) = self.lane_menu.take() {
            let o = lm.key(k);
            self.lane_menu = Some((i, lm));
            self.lane_menu_out(o, ctx, out);
            return true;
        }
        if let Some(mut nm) = self.note_menu.take() {
            let o = nm.key(k);
            self.note_menu = Some(nm);
            self.note_menu_out(o, ctx, out);
            return true;
        }
        let gk = k.ch().map(|c| c.to_ascii_lowercase()) == Some('g') && !k.ctrl;
        let taken = if self.vel_entry.is_some() {
            self.vel_entry_key(k, ctx, out)
        } else if self.drum_rename.is_some() {
            self.drum_rename_key(k, ctx, out)
        } else if self.ityping.is_some() {
            self.inspector_key(k, ctx, out)
        } else if !self.geo.audio && !self.geo.hits && self.tools_key(k, ctx, out) {
            true
        } else if gk && k.alt && !self.geo.audio {
            self.generate(ctx, out, k.shift)
        } else if gk && k.shift && !self.geo.audio && !self.geo.hits {
            self.gstrip = !self.gstrip;
            true
        } else if self.geo.audio {
            self.audio_key(k, ctx, out)
        } else if !k.ctrl
            && !k.alt
            && k.shift
            && k.ch().map(|c| c.to_ascii_lowercase()) == Some('d')
        {
            self.toggle_hits(ctx, out);
            true
        } else if !k.ctrl && !k.alt && k.ch().map(|c| c.to_ascii_lowercase()) == Some('b') {
            // 1.16 drummer: B the DRUMMER menu, Shift+B LIMB CHECK.
            if !self.geo.hits {
                out.push(Action::Say(
                    "DRUMMER works on drum hits: Shift+D shows them".into(),
                ));
            } else if k.shift {
                self.drummer_act(drummer::DrumAct::LimbCheck, ctx, out);
            } else {
                let (x, y) = self.drummer_menu_at();
                self.open_drummer_menu(x, y, ctx, out);
            }
            true
        } else {
            self.midi_key(k, ctx, out)
        };
        if taken && !out.iter().any(|a| matches!(a, Action::Redraw)) {
            out.push(Action::Redraw);
        }
        taken
    }

    fn hint(&self, ctx: &Ctx) -> String {
        // 1.11.0 tools: a zoom button says what it does and its key.
        if let Some(t) = self.zoom_group_tip(ctx) {
            return t;
        }
        // 1.10.0 quant
        if self.au.warp.on && self.clip(ctx).is_some_and(|c| !c.is_midi()) {
            return "WARP: drag a marker to move its hit (Shift: off the grid)  ·  Alt+click or double-click adds one  ·  Delete removes the one under the mouse  ·  double-click a marker puts it back  ·  Shift+W leaves"
                .into();
        }
        if self.clip(ctx).is_some_and(|c| !c.is_midi()) {
            return "Drag the wave to select  ·  edges trim  ·  corners fade  ·  the line is gain (Shift+click: a point)  ·  right-click for edits  ·  ? all keys"
                .into();
        }
        // 1.7.0 edit: the hint follows the mode and where the pointer is.
        if self.on_vel_lane() {
            return "Drag a stem: the selected velocities move together (Alt spreads, Shift fine)  ·  double-click a stem and drag: one velocity for all  ·  Ctrl+drag selects  ·  drag elsewhere paints (Shift: a line)  ·  right click: VELOCITY, SET..."
                .into();
        }
        if self
            .hover
            .is_some_and(|(x, y)| self.on_edge(x, y).is_some())
        {
            return "Drag the edge to size this lane on its own  ·  double-click: back to the shared height".into();
        }
        if self.hover.is_some_and(|(x, y)| self.on_split(x, y)) {
            return "Drag the line to size the lanes (the track keeps it)  ·  Alt+drag: the first lane alone  ·  double-click: the default heights".into();
        }
        if self.geo.hits && self.drummer_kit_changed(ctx) {
            return "The kit changed since DRUMMER wrote this part: B, FIT TO KIT moves every hit to its drum in this kit (Ctrl+Z undoes)".into();
        }
        if self.geo.hits {
            // 1.17: short, whole parts; the rest is behind ? (the status
            // line keeps whole parts and "? all keys" when narrow).
            return "Click a hit on or off  ·  Alt+click accent  ·  Ctrl+drag selects  ·  drag selected hits to move (Alt copies)  ·  B DRUMMER  ·  Shift+D notes  ·  ? all keys"
                .into();
        }
        if self.draw_mode {
            "Click draws  ·  Ctrl+drag selects  ·  drag a note moves the selection  ·  D select mode  ·  ? all keys"
                .into()
        } else {
            "Drag selects (Shift adds)  ·  double-click draws  ·  drag a note moves the selection  ·  D draw mode  ·  ? all keys"
                .into()
        }
    }

    fn set_draw_mode(&mut self, on: bool) {
        self.draw_mode = on;
    }

    fn typing(&self) -> bool {
        self.drum_rename.is_some() || self.ityping.is_some() || self.vel_entry.is_some()
    }

    fn keys(&self, ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
        if self.clip(ctx).is_some_and(|c| !c.is_midi()) {
            return vec![
                ("Drag the edges", "Trim"),
                ("Drag the top corners", "Fade in and out"),
                ("Drag the line", "Gain"),
                ("Shift+click the line", "A gain envelope point"),
                ("Double-click a point", "Take it away"),
                ("Up / Down", "Gain in steps"),
                ("Drag on the wave", "Select a range (Shift: off the grid)"),
                ("Right click", "The clip menu, the selection's edits first"),
                (
                    "Delete / Shift+Delete",
                    "The selection out (close the gap) / silent",
                ),
                (
                    "Ctrl+C / X / V",
                    "Copy, cut the selection; paste at the playhead",
                ),
                ("S", "Split at the mouse (or the selection's edges)"),
                (
                    "Alt+click / Alt+drag",
                    "Split there / slip the audio inside",
                ),
                (
                    "Left / Right",
                    "Nudge the clip (Shift 10 ms, Alt+Shift 1 ms)",
                ),
                ("Alt+wheel", "The wave taller or lower (WAVE)"),
                // 1.11.0 nav
                (
                    "Shift+wheel, touchpad, the bar",
                    "Scroll (drag the bar, click beside it to page); F follows again",
                ),
                ("Q", "Quantize audio (the selection or the clip)"),
                // 1.11.0 quant2, tempo-from
                (
                    "Alt+Q",
                    "Timing check: each hit coloured by how far it is off, a report per song",
                ),
                (
                    "Alt+Shift+Q",
                    "Tempo map from track (the map follows the playing)",
                ),
            ];
        }
        if self.geo.hits {
            return vec![
                (
                    "Click",
                    "A hit on or off (VEL HUMAN: a player's velocity; VEL n: that one)",
                ),
                // 1.17
                (
                    "Click VEL",
                    "HUMAN or a fixed velocity (drag or wheel sets the value)",
                ),
                ("ROWS: USED / ALL", "The drums with hits, or every drum"),
                (
                    "Click a loop repeat",
                    "Back to the source (the repeats play it, edit it there)",
                ),
                ("Drag along a row", "A run of hits (right drag deletes)"),
                ("Alt+click", "Accent on or off"),
                (
                    "Ctrl+drag",
                    "Select the hits in the rows and cells (Ctrl+Shift adds)",
                ),
                ("Ctrl+click a hit", "Select it or take it out"),
                (
                    "Drag a selected hit",
                    "Move the selection by cells and rows (Alt copies, Shift one axis)",
                ),
                (
                    "Drag a velocity stem",
                    "The selected velocities together (Alt spreads, Shift fine)",
                ),
                ("Ctrl+drag in the velocity lane", "Select by time"),
                (
                    "Double-click a velocity stem and drag",
                    "The selected notes all to the one velocity (VEL 96)",
                ),
                (
                    "Right click in the velocity lane",
                    "VELOCITY: set (SET... types a value), scale, spread, ramps",
                ),
                ("Arrows", "Move the selection by the grid and keys"),
                (
                    "Alt+Left / Right",
                    "Push or pull the selection by 1/128 (Shift 5 ms)",
                ),
                ("Ctrl+Up / Down", "Velocity"),
                ("Ctrl+A / Tab", "Select all / the next hit"),
                ("Ctrl+D, C, X, V", "Duplicate, copy, cut, paste"),
                (
                    "Drag the line over the lanes",
                    "The lanes' height (double-click: the default)",
                ),
                // 1.16 drummer
                (
                    "B",
                    "DRUMMER: grooves, fills, phrases, .mid by role, FIT TO KIT",
                ),
                ("Shift+B", "LIMB CHECK on or off (marks only)"),
                ("Shift+D", "Notes instead of hits"),
                // 1.16.1 drum scroll
                (
                    "Wheel, touchpad, the bar at the right",
                    "Scroll the rows (drag the bar, click beside it to page)",
                ),
                ("PgUp / PgDn", "A page of rows up or down"),
                ("Up / Down", "A row up or down (with no hits selected)"),
            ];
        }
        vec![
            ("Click (DRAW)", "Draw a note (D: select mode)"),
            (
                "Drag on empty space",
                "Select (Shift adds; Ctrl+drag in DRAW)",
            ),
            ("Ctrl+Shift+drag", "Add to the selection"),
            ("Shift+click", "Add a note to the selection"),
            (
                "Drag a note",
                "Move the selection (Alt copies, Shift one axis)",
            ),
            ("Ctrl+click a note", "Split it there"),
            ("Double-click", "Draw or delete a note"),
            (
                "Drag a velocity stem",
                "The selected velocities together (Alt spreads, Shift fine)",
            ),
            ("Ctrl+drag in the velocity lane", "Select by time"),
            (
                "Double-click a velocity stem and drag",
                "The selected notes all to the one velocity (VEL 96)",
            ),
            (
                "Right click in the velocity lane",
                "VELOCITY: set (SET... types a value), scale, spread, ramps",
            ),
            ("Drag the line over the lanes", "The lanes' height"),
            (
                "Drag a lane's top edge",
                "That lane alone (Alt on the line: the first; double-click resets)",
            ),
            (
                "Right click",
                "The note menu (copy, quantize, velocity, chords, insert bar)",
            ),
            ("Right drag", "Erase the notes it passes"),
            ("Arrows", "Move by the grid and semitones"),
            ("Shift+arrows", "By a bar, by an octave"),
            ("Alt+Left / Right", "Shorter, longer"),
            ("Ctrl+Up / Down", "Velocity"),
            ("1 to 7 / T", "Grid / triplets"),
            ("Ctrl+D, C, X, V", "Duplicate, copy, cut, paste"),
            ("S / J / G", "Split at the play position / join / legato"),
            ("Tab", "The next note"),
            ("Shift+M", "Mute or unmute the selected notes"),
            (
                "Shift+I",
                "The note inspector (position, length, key, velocity, channel)",
            ),
            ("Shift+K", "Only the scale's rows"),
            ("Shift+V", "Notes coloured by velocity"),
            ("Ctrl+I", "Invert the selection"),
            (
                "Ctrl+drag a selected note's edge",
                "Stretch the selection in time",
            ),
            (
                "Alt+click a ghost note",
                "Edit that track's clip (zoom kept)",
            ),
            ("Insert", "Step input on or off (0 rest)"),
            ("A", "Hear notes on or off"),
            ("+ / - / Shift+Z", "Zoom, to the selection"),
            // 1.11.0 nav
            (
                "Shift+wheel, touchpad, the bars",
                "Scroll (drag a bar, click beside it to page); F follows again",
            ),
        ]
    }

    fn notes_in(&mut self, notes: &[(u8, u8)], ctx: &Ctx, out: &mut Vec<Action>) {
        self.step_notes(notes, ctx, out);
    }

    fn shown(&mut self, on: bool, _ctx: &Ctx, out: &mut Vec<Action>) {
        if !on {
            self.step_off(out);
        }
    }
}

// ----- MIDI events -----

impl EditView {
    fn midi_mouse(&mut self, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let (x, y) = (m.x, m.y);
        match m.ev {
            // 1.11.0 nav: smooth scrolling (edit_nav.rs).
            MouseEv::Smooth { dx, dy } => self.smooth(m, dx, dy, ctx, out),
            MouseEv::Down { button, double } => self.midi_down(button, double, m, ctx, out),
            MouseEv::Drag => {
                self.midi_drag(x, y, m, ctx, out);
                out.push(Action::Redraw);
                true
            }
            MouseEv::Up { .. } => {
                self.midi_up(ctx, out);
                out.push(Action::Redraw);
                true
            }
            MouseEv::Move => {
                let item = |h: Option<(f32, f32)>| {
                    h.and_then(|(x, y)| {
                        self.geo
                            .items
                            .iter()
                            .find(|(_, r)| r.contains(x, y))
                            .map(|i| i.0)
                    })
                };
                let keys = self.geo.keys;
                let key = |v: &Self, h: Option<(f32, f32)>| {
                    h.filter(|&(x, y)| keys.contains(x, y))
                        .map(|(_, y)| v.key_at(y))
                };
                let old = item(self.hover);
                let old_key = key(self, self.hover);
                // 1.7.0 edit: the stem under the pointer shows its velocity.
                let stem =
                    |v: &Self, h: Option<(f32, f32)>| h.and_then(|(x, y)| v.hover_stem(ctx, x, y));
                let old_stem = stem(self, self.hover);
                let old_split = self.hover.is_some_and(|(x, y)| self.on_split(x, y));
                self.hover = Some((x, y));
                if item(self.hover) != old
                    || key(self, self.hover) != old_key
                    || stem(self, self.hover) != old_stem
                    || self.on_split(x, y) != old_split
                {
                    out.push(Action::Redraw);
                }
                true
            }
            MouseEv::Leave => {
                if self
                    .hover
                    .take()
                    .is_some_and(|(x, y)| self.geo.keys.contains(x, y))
                {
                    out.push(Action::Redraw);
                }
                false
            }
            MouseEv::Wheel { dx, dy } => {
                let g = self.geo.clone();
                if let Some(&(hw, _)) = g.items.iter().find(|(_, r)| r.contains(x, y)) {
                    self.header_click(hw, m, ctx, out);
                    return true;
                }
                self.wheel(dx, dy, m, ctx);
                out.push(Action::Redraw);
                true
            }
        }
    }

    /// Scroll and zoom (Ctrl: time zoom, Ctrl+Shift: row zoom, Shift:
    /// across).
    fn wheel(&mut self, dx: f32, dy: f32, m: &Mouse, _ctx: &Ctx) {
        let d = if dy != 0.0 { dy } else { dx };
        if m.mods.ctrl && m.mods.shift {
            self.zoom_y(if d > 0.0 { 1.15 } else { 1.0 / 1.15 }, m.y);
        } else if m.mods.ctrl {
            self.zoom_x(if d > 0.0 { 1.2 } else { 1.0 / 1.2 }, m.x);
            self.hand_scrolled(_ctx);
        } else if dx != 0.0
            || m.mods.shift
            || !self.geo.keys.union(&self.geo.roll).contains(m.x, m.y)
        {
            // 1.11.0 nav: right (dx > 0, Shift+wheel down) is later, as
            // in Record; the plain wheel outside the roll: down is later.
            self.scroll_b += (if dx != 0.0 { dx } else { -dy } * 60.0 / self.ppb) as f64;
            self.hand_scrolled(_ctx);
        } else {
            self.scroll_rows -= d * 3.0;
        }
        self.clamp_rows();
    }

    fn midi_down(
        &mut self,
        button: u8,
        double: bool,
        m: &Mouse,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (x, y) = (m.x, m.y);
        let g = self.geo.clone();
        if self.ityping.is_some() {
            // A click anywhere else ends the typing (Enter keeps it).
            let on = self.ityping.as_ref().map(|t| t.0);
            if !g
                .items
                .iter()
                .any(|(h, r)| Some(*h) == on && r.contains(x, y))
            {
                self.ityping = None;
                out.push(Action::Redraw);
            }
        }
        if let Some(&(hw, _)) = g.items.iter().find(|(_, r)| r.contains(x, y)) {
            if tools::is_field(hw) && button == 1 {
                return self.inspector_down(hw, double, m, ctx, out);
            }
            if matches!(hw, Hw::QStrength | Hw::QHuman | Hw::GDensity | Hw::HitVel) && button == 1 {
                let v0 = match hw {
                    Hw::QStrength => ctx.ui.strength,
                    Hw::GDensity => self.gen.density,
                    Hw::HitVel => (self.hit_vel as f32 - 1.0) / 126.0,
                    _ => self.human,
                };
                self.vel_moved = false;
                self.drag = Some(Drag::Value { hw, y0: y, v0 });
                return true;
            }
            self.header_click(hw, m, ctx, out);
            return true;
        }
        if !g.r.contains(x, y) {
            return false;
        }
        if button == 2 {
            self.drag = Some(Drag::Pan {
                x0: x,
                y0: y,
                b0: self.scroll_b,
                r0: self.scroll_rows,
            });
            return true;
        }
        let clip = self.clip(ctx).cloned().expect("a clip");
        if g.ruler.contains(x, y) {
            let end = self.x_of(clip_end(&clip, ctx.tm));
            if (x - end).abs() <= EDGE && button == 1 {
                self.drag = Some(Drag::ClipEnd { base: clip });
                return true;
            }
            let b = self.snap(ctx, self.beat_at(x), false).max(0.0);
            if m.mods.shift && button == 1 {
                // The range Generate writes over.
                self.gen_range = None;
                self.drag = Some(Drag::GenRange { b0: b });
                out.push(Action::Redraw);
                return true;
            }
            out.push(Action::Send(ToEngine::Transport {
                cmd: TransportCmd::Locate { beat: b },
            }));
            self.drag = Some(Drag::Ruler);
            return true;
        }
        if g.keys.contains(x, y) {
            let key = self.key_at(y);
            if button == 1 {
                self.piano_key(key, true, ctx, out);
                self.drag = Some(Drag::Piano { key });
                // Select every note of the key (Shift adds).
                if let Some(t) = clip.midi() {
                    let of: Vec<usize> = (0..t.notes.len())
                        .filter(|&i| t.notes[i].2 == key)
                        .collect();
                    if m.mods.shift {
                        for i in of {
                            if !self.sel.contains(&i) {
                                self.sel.push(i);
                            }
                        }
                    } else {
                        self.sel = of;
                    }
                }
                out.push(Action::Redraw);
            }
            return true;
        }
        for (i, (cc, label, area)) in g.lanes.iter().enumerate() {
            // 1.6.3 edmix: the drums' velocity lane is not one of
            // `lanes`: its close mark hides it, the rest of its label
            // does nothing.
            if g.hits && label.contains(x, y) {
                let close = R::new(label.right() - 18.0, label.y + 2.0, 16.0, 16.0);
                if button == 1 && close.contains(x, y) {
                    if *cc == 4 {
                        self.drum_cc4 = Some(false);
                    } else {
                        self.drum_vel = false;
                    }
                }
                out.push(Action::Redraw);
                return true;
            }
            if label.contains(x, y) && button == 3 {
                // The lane menu: controller, shapes, thinning.
                self.open_lane_menu(i, x, y, ctx, out);
                return true;
            }
            if label.contains(x, y) {
                self.lane_label_click(i, *cc, *label, x, y, button);
                out.push(Action::Redraw);
                return true;
            }
            // 1.7.0 edit: a stem moves the velocities together, Ctrl
            // selects by time, ALL DRUMS paints over its clips.
            if area.contains(x, y) && *cc == LANE_VEL && button == 1 && self.vel_down(*area, m, ctx)
            {
                out.push(Action::Redraw);
                return true;
            }
            // 1.9.0 edit: a right click in the velocity lane: the
            // VELOCITY menu (set, SET..., scale, spread, ramps).
            if area.contains(x, y) && *cc == LANE_VEL && button == 3 {
                self.open_vel_menu(x, y, out);
                return true;
            }
            if area.contains(x, y) {
                let v = lane_value(*cc, *area, y);
                let b = self.beat_at(x) - clip.start;
                let mut d = Drag::Lane {
                    cc: *cc,
                    base: clip.clone(),
                    start: (b, v),
                    last: (b, v),
                    line: m.mods.shift,
                    erase: button == 3,
                };
                self.lane_apply(&mut d, b, v, ctx);
                self.drag = Some(d);
                out.push(Action::Redraw);
                return true;
            }
        }
        if !g.roll.contains(x, y) {
            return true;
        }
        let hit = self.hit_note(ctx, x, y);
        if button == 3 {
            // A right click: the note menu (on its Up); a right drag
            // erases the notes it passes over.
            let _ = hit;
            self.rclick = Some((x, y));
            self.drag = Some(Drag::Erase { base: clip });
            return true;
        }
        if button != 1 {
            return true;
        }
        match hit {
            Some((i, zone)) if m.mods.ctrl && zone != Zone::Body && self.sel.contains(&i) => {
                // Ctrl+drag a selected note's edge: stretch the selection.
                if let Some(span) = clip
                    .midi()
                    .and_then(|t| crate::notetools::span(t, &self.sel))
                {
                    self.drag = Some(Drag::Stretch {
                        x0: x,
                        base: clip.clone(),
                        sel: self.sel.clone(),
                        right: zone == Zone::Right,
                        span,
                    });
                }
            }
            Some((i, _)) if m.mods.ctrl => {
                // Ctrl+click: split at the click.
                let at = self.snap(ctx, self.beat_at(x), false) - clip.start;
                let sel = if self.sel.contains(&i) {
                    self.sel.clone()
                } else {
                    vec![i]
                };
                let mut c = clip;
                if let Some(t) = c.midi_mut() {
                    self.sel = midiedit::split_notes(t, &sel, at);
                }
                self.commit(c, ctx, out);
                out.push(Action::Redraw);
            }
            Some((i, zone)) => {
                let n = clip.midi().map(|t| t.notes[i]).expect("a note");
                let was_sel = self.sel.contains(&i);
                if m.mods.shift {
                    if !self.sel.contains(&i) {
                        self.sel.push(i);
                    }
                } else if !self.sel.contains(&i) {
                    self.sel = vec![i];
                }
                self.last_vel = n.3;
                if zone == Zone::Body && !double {
                    self.audition(n.2, true, ctx, out);
                    self.drag = Some(Drag::Move {
                        x0: x,
                        y0: y,
                        base: clip.clone(),
                        sel: self.sel.clone(),
                        anchor: clip.start + n.0,
                        copy: m.mods.alt,
                        moved: false,
                        hit: i,
                        shift: m.mods.shift,
                        was_sel,
                        heard: 0,
                    });
                } else if zone == Zone::Body {
                    // Double click on a note deletes it.
                    let mut c = clip;
                    if let Some(t) = c.midi_mut() {
                        t.notes.remove(i);
                    }
                    self.sel.clear();
                    self.commit(c, ctx, out);
                } else {
                    let right = zone == Zone::Right;
                    self.drag = Some(Drag::Resize {
                        x0: x,
                        base: clip.clone(),
                        sel: self.sel.clone(),
                        right,
                        anchor: clip.start + if right { n.end() } else { n.0 },
                        len: n.1,
                        created: false,
                    });
                }
                out.push(Action::Redraw);
            }
            None if m.mods.alt && !double && self.ghost_jump(x, y, ctx, out) => {}
            // 1.7.0 edit: Ctrl+drag selects in both modes (Ctrl+Shift
            // adds), and so does Shift+drag in DRAW; the band starts once
            // the pointer moves, so a click changes nothing.
            None if !double && (m.mods.ctrl || (self.draw_mode && m.mods.shift)) => {
                let prev = if m.mods.shift {
                    self.sel.clone()
                } else {
                    Vec::new()
                };
                self.drag = Some(Drag::Band {
                    x0: x,
                    y0: y,
                    x1: x,
                    y1: y,
                    prev,
                    live: false,
                });
            }
            None if double || self.draw_mode => {
                self.draw_new_note(x, y, clip, ctx, out);
            }
            None => {
                let prev = if m.mods.shift {
                    self.sel.clone()
                } else {
                    Vec::new()
                };
                self.sel = prev.clone();
                self.drag = Some(Drag::Band {
                    x0: x,
                    y0: y,
                    x1: x,
                    y1: y,
                    prev,
                    live: false,
                });
                out.push(Action::Redraw);
            }
        }
        true
    }

    fn lane_label_click(&mut self, i: usize, cc: u8, label: R, x: f32, y: f32, button: u8) {
        let close = R::new(label.right() - 18.0, label.y + 2.0, 16.0, 16.0);
        if button == 1 && close.contains(x, y) {
            self.lanes.remove(i);
            return;
        }
        // Click (right click: back) changes the lane's controller to the
        // next one not shown.
        let pos = LANE_ORDER.iter().position(|&c| c == cc).unwrap_or(0);
        let n = LANE_ORDER.len();
        for k in 1..n {
            let j = if button == 3 {
                (pos + n - k) % n
            } else {
                (pos + k) % n
            };
            let c = LANE_ORDER[j];
            if !self.lanes.contains(&c) {
                self.lanes[i] = c;
                return;
            }
        }
    }

    /// A new note at the click (length: the last used), then its end
    /// follows the drag.
    fn draw_new_note(&mut self, x: f32, y: f32, mut clip: Clip, ctx: &Ctx, out: &mut Vec<Action>) {
        let b = self.snap(ctx, self.beat_at(x), true);
        if b < clip.start {
            return;
        }
        let mut key = self.key_at(y);
        if ctx.ui.scale_lock {
            if let Some((root, s)) = self.scale(ctx) {
                key = scales::snap(s, root, key, 0);
            }
        }
        let rel = b - clip.start;
        let n = Note(rel, self.last_len, key, self.last_vel, 0);
        let Some(t) = clip.midi_mut() else {
            return;
        };
        t.notes.push(n);
        t.sort();
        let i = t
            .notes
            .iter()
            .position(|m| *m == n)
            .unwrap_or(t.notes.len() - 1);
        self.sel = vec![i];
        self.audition(key, true, ctx, out);
        self.drag = Some(Drag::Resize {
            x0: x,
            base: clip.clone(),
            sel: vec![i],
            right: true,
            anchor: b + self.last_len,
            len: self.last_len,
            created: true,
        });
        self.preview = Some(clip);
        out.push(Action::Redraw);
    }

    fn erase_at(&mut self, d: &mut Drag, x: f32, y: f32, ctx: &Ctx) {
        let Some((i, _)) = self.hit_note(ctx, x, y) else {
            return;
        };
        let Drag::Erase { base } = d else {
            return;
        };
        let mut c = self.preview.clone().unwrap_or_else(|| base.clone());
        if let Some(t) = c.midi_mut() {
            if i < t.notes.len() {
                t.notes.remove(i);
            }
        }
        self.sel.clear();
        self.preview = Some(c);
    }

    /// Write a lane: freehand, a line (Shift) or erase (right button).
    pub(super) fn lane_apply(&mut self, d: &mut Drag, b: f64, v: f32, ctx: &Ctx) {
        let Drag::Lane {
            cc,
            base,
            start,
            last,
            line,
            erase,
        } = d
        else {
            return;
        };
        let (cc, line, erase) = (*cc, *line, *erase);
        let from = if line || erase { *start } else { *last };
        let mut c = if line || erase {
            base.clone()
        } else {
            self.preview.clone().unwrap_or_else(|| base.clone())
        };
        let len = match &c.data {
            ClipData::Midi { len, .. } => *len,
            _ => return,
        };
        let b = b.clamp(0.0, len);
        let sel = self.sel.clone();
        let step = (self.grid(ctx) / 8.0).clamp(1.0 / 64.0, 1.0 / 16.0);
        let Some(t) = c.midi_mut() else {
            return;
        };
        let (lo, hi) = if from.0 <= b {
            (from, (b, v))
        } else {
            ((b, v), from)
        };
        if cc == LANE_VEL {
            if erase {
                return;
            }
            let vel = |v: f32| (1.0 + v.clamp(0.0, 1.0) * 126.0).round() as u8;
            if line {
                let s = if sel.is_empty() {
                    (0..t.notes.len()).collect()
                } else {
                    sel
                };
                midiedit::velocity_line(t, &s, (lo.0, vel(lo.1)), (hi.0, vel(hi.1)));
            } else {
                // Freehand: the notes the pointer passed (only selected
                // ones when there is a selection).
                let tol = (4.0 / self.ppb) as f64;
                for (i, n) in t.notes.iter_mut().enumerate() {
                    if !sel.is_empty() && !sel.contains(&i) {
                        continue;
                    }
                    if n.0 >= lo.0 - tol && n.0 <= hi.0 + tol {
                        let span = hi.0 - lo.0;
                        let f = if span > 1e-9 {
                            ((n.0 - lo.0) / span).clamp(0.0, 1.0) as f32
                        } else {
                            1.0
                        };
                        n.3 = vel(lo.1 + (hi.1 - lo.1) * f);
                    }
                }
            }
            self.last_vel = vel(v);
            // 1.7.0 edit: in HITS the next new hit takes it too.
            if self.geo.hits {
                self.hit_vel = self.last_vel;
                self.vel_human = false;
            }
        } else if cc == crate::model::CC_POLY {
            // Poly aftertouch: the lane of the chosen note's key.
            let Some(k) = poly_focus(t, &sel) else {
                return;
            };
            t.with_poly(k, |t| {
                lane_write(t, cc, (lo, hi), (b, v), step, (line, erase))
            });
        } else {
            lane_write(t, cc, (lo, hi), (b, v), step, (line, erase));
        }
        *last = (b, v);
        self.preview = Some(c);
    }

    fn midi_drag(&mut self, x: f32, y: f32, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(mut d) = self.drag.take() else {
            return;
        };
        match &mut d {
            Drag::Pan { x0, y0, b0, r0 } => {
                self.scroll_b = *b0 - ((x - *x0) / self.ppb) as f64;
                self.scroll_rows = *r0 - (y - *y0) / self.row_h;
                self.hand_scrolled(ctx);
                self.clamp_rows();
            }
            Drag::GenRange { b0 } => {
                let b = self.snap(ctx, self.beat_at(x), false).max(0.0);
                if let Some(c) = self.clip(ctx) {
                    let (lo, hi) = if b < *b0 { (b, *b0) } else { (*b0, b) };
                    self.gen_range = (hi - lo > 1e-6).then_some((c.id, lo, hi));
                    if !self.gstrip && self.gen_range.is_some() {
                        self.gstrip = true;
                    }
                }
                out.push(Action::Redraw);
            }
            Drag::Ruler => {
                let b = self.snap(ctx, self.beat_at(x), false).max(0.0);
                out.push(Action::Send(ToEngine::Transport {
                    cmd: TransportCmd::Locate { beat: b },
                }));
            }
            Drag::Piano { key } => {
                let k = self.key_at(y);
                if k != *key {
                    self.piano_key(*key, false, ctx, out);
                    self.piano_key(k, true, ctx, out);
                    *key = k;
                }
            }
            Drag::Band {
                x1,
                y1,
                prev,
                x0,
                y0,
                live,
            } => {
                if !*live && (x - *x0).abs() < BAND_START && (y - *y0).abs() < BAND_START {
                    self.drag = Some(d);
                    return;
                }
                *live = true;
                *x1 = x;
                *y1 = y;
                let (bx0, bx1) = (self.beat_at(x0.min(x)), self.beat_at(x0.max(x)));
                let (k0, k1) = (self.key_at(y0.max(y)), self.key_at(y0.min(y)));
                let mut s = prev.clone();
                if let Some(c) = self.clip(ctx) {
                    if let Some(t) = c.midi() {
                        for (i, n) in t.notes.iter().enumerate() {
                            let (a, e) = (c.start + n.0, c.start + n.end());
                            if e > bx0 && a < bx1 && n.2 >= k0 && n.2 <= k1 && !s.contains(&i) {
                                s.push(i);
                            }
                        }
                    }
                }
                s.sort_unstable();
                self.sel = s;
            }
            Drag::Erase { .. } => {
                if let Some((x0, y0)) = self.rclick {
                    if (x - x0).abs() + (y - y0).abs() < 4.0 {
                        self.drag = Some(d);
                        return;
                    }
                    // A drag after all: erase from where it started.
                    self.rclick = None;
                    self.erase_at(&mut d, x0, y0, ctx);
                }
                self.erase_at(&mut d, x, y, ctx)
            }
            Drag::Lane { cc, .. } => {
                let cc = *cc;
                if let Some((_, _, area)) = self.geo.lanes.iter().find(|l| l.0 == cc).copied() {
                    let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
                    let b = self.beat_at(x) - start;
                    let v = lane_value(cc, area, y);
                    self.lane_apply(&mut d, b, v, ctx);
                }
            }
            Drag::Move {
                x0,
                y0,
                base,
                sel,
                anchor,
                copy,
                moved,
                hit,
                heard,
                ..
            } => {
                if !*moved && (x - *x0).abs() < 3.0 && (y - *y0).abs() < 3.0 {
                    self.drag = Some(d);
                    return;
                }
                *moved = true;
                let raw = self.beat_at(x) - self.beat_at(*x0);
                let mut db = self.snap(ctx, *anchor + raw, false) - *anchor;
                let mut dk = self.key_at(y) as i32 - self.key_at(*y0) as i32;
                if m.mods.shift {
                    if (x - *x0).abs() > (y - *y0).abs() {
                        dk = 0;
                    } else {
                        db = 0.0;
                    }
                }
                let mut c = base.clone();
                let scale = if ctx.ui.scale_lock {
                    self.scale(ctx)
                } else {
                    None
                };
                if dk != *heard {
                    // A new pitch: hear it.
                    *heard = dk;
                    if let Some(n) = base.midi().and_then(|t| t.notes.get(*hit)) {
                        let k = (n.2 as i32 + dk).clamp(0, 127) as u8;
                        self.audition(k, true, ctx, out);
                    }
                }
                if let Some(t) = c.midi_mut() {
                    let mut idx = sel.clone();
                    if *copy {
                        let n0 = t.notes.len();
                        let copies: Vec<Note> = sel.iter().map(|&i| t.notes[i]).collect();
                        t.notes.extend(copies);
                        idx = (n0..t.notes.len()).collect();
                    }
                    idx = midiedit::nudge(t, &idx, db, 0);
                    if dk != 0 {
                        idx = midiedit::transpose(t, &idx, dk, scale);
                    }
                    self.sel = idx;
                }
                self.preview = Some(c);
            }
            Drag::Resize {
                x0,
                base,
                sel,
                right,
                anchor,
                len,
                created,
            } => {
                let raw = self.beat_at(x) - self.beat_at(*x0);
                if *created && (x - *x0).abs() < 4.0 {
                    self.drag = Some(d);
                    return;
                }
                let grid = self.grid(ctx);
                let min = if ctx.ui.snap { grid } else { 1.0 / 64.0 };
                let mut c = base.clone();
                if let Some(t) = c.midi_mut() {
                    if *right {
                        let d = if *created {
                            // A new note's end follows the pointer.
                            let start = *anchor - *len;
                            self.snap(ctx, self.beat_at(x), false).max(start + min) - *anchor
                        } else {
                            self.snap(ctx, *anchor + raw, false) - *anchor
                        };
                        self.sel = midiedit::resize(t, sel, d, min);
                        if let Some(&i) = self.sel.first() {
                            self.last_len = t.notes[i].1;
                        }
                    } else {
                        let d = (self.snap(ctx, *anchor + raw, false) - *anchor).min(*len - min);
                        let s = midiedit::nudge(t, sel, d, 0);
                        self.sel = midiedit::resize(t, &s, -d, min);
                    }
                }
                self.preview = Some(c);
            }
            Drag::ClipEnd { base } => {
                let mut c = base.clone();
                let b = self.snap(ctx, self.beat_at(x), false);
                if let ClipData::Midi { len, .. } = &mut c.data {
                    *len = (b - c.start).max(self.grid(ctx));
                }
                self.preview = Some(c);
            }
            Drag::Value { hw, y0, v0 } => {
                let v = (*v0 + (*y0 - y) / 150.0).clamp(0.0, 1.0);
                if *hw == Hw::QStrength {
                    out.push(Action::Ui(UiChange::Strength((v * 100.0).round() / 100.0)));
                } else if *hw == Hw::GDensity {
                    self.gen.density = (v * 100.0).round() / 100.0;
                } else if *hw == Hw::HitVel {
                    // 1.17: a drag sets a fixed velocity (HUMAN off).
                    if self.vel_moved || (*y0 - y).abs() >= 3.0 {
                        self.hit_vel = (1.0 + v * 126.0).round() as u8;
                        self.vel_human = false;
                        self.vel_moved = true;
                    }
                } else {
                    self.human = (v * 100.0).round() / 100.0;
                }
            }
            Drag::Inspect {
                hw,
                y0,
                base,
                sel,
                fine,
            } => {
                let steps = self.inspector_steps(*hw, *y0 - y, *fine);
                let mut c = base.clone();
                if let Some(t) = c.midi_mut() {
                    self.sel = self.inspector_apply(*hw, t, sel, steps, ctx);
                }
                self.preview = Some(c);
            }
            Drag::Stretch {
                x0,
                base,
                sel,
                right,
                span,
            } => {
                let (s0, s1) = *span;
                let len = (s1 - s0).max(1e-6);
                let start = base.start;
                let raw = self.beat_at(x) - self.beat_at(*x0);
                let mut c = base.clone();
                // The dragged end follows the pointer (on the grid); the
                // other end stays.
                let f = if *right {
                    let e = self.snap(ctx, start + s1 + raw, false) - start;
                    (e - s0) / len
                } else {
                    let b = self.snap(ctx, start + s0 + raw, false) - start;
                    (s1 - b.max(0.0)) / len
                };
                let f = f.max(1.0 / 32.0);
                let anchor = if *right { s0 } else { s1 };
                if let Some(t) = c.midi_mut() {
                    self.sel = crate::notetools::stretch(t, sel, anchor, f);
                }
                self.preview = Some(c);
            }
            Drag::VelRel { .. } | Drag::VelBand { .. } | Drag::KitVel { .. } => {
                self.vel_drag(&mut d, m, ctx);
            }
            Drag::LaneSplit { .. } => {
                self.drag = Some(d);
                self.split_drag(y, ctx);
                return;
            }
            Drag::Audio { .. }
            | Drag::Hits { .. }
            | Drag::HitBand { .. }
            | Drag::HitMove { .. } => {}
        }
        self.drag = Some(d);
    }

    fn midi_up(&mut self, ctx: &Ctx, out: &mut Vec<Action>) {
        let d = self.drag.take();
        let preview = self.preview.take();
        // 1.17 human velocities: a click on VEL swaps HUMAN and fixed.
        if matches!(d, Some(Drag::Value { hw: Hw::HitVel, .. })) && !self.vel_moved {
            self.vel_human = !self.vel_human;
            out.push(Action::Say(if self.vel_human {
                "New hits: HUMAN velocities (accents on the beat, softer off-beat hats)".into()
            } else {
                format!(
                    "New hits: velocity {} (drag or wheel to change)",
                    self.hit_vel
                )
            }));
        }
        match d {
            Some(Drag::Piano { key }) => self.piano_key(key, false, ctx, out),
            Some(Drag::Move {
                moved,
                hit,
                shift,
                was_sel,
                base,
                ..
            }) => {
                if let Some(n) = base.midi().and_then(|t| t.notes.get(hit)) {
                    self.audition(n.2, false, ctx, out);
                }
                if moved {
                    if let Some(c) = preview {
                        self.commit(c, ctx, out);
                    }
                } else if !shift {
                    self.sel = vec![hit];
                } else if was_sel {
                    self.sel.retain(|&i| i != hit);
                }
            }
            Some(Drag::Resize {
                created, sel, base, ..
            }) => {
                if created {
                    if let Some(n) = base
                        .midi()
                        .and_then(|t| sel.first().and_then(|&i| t.notes.get(i)))
                    {
                        self.audition(n.2, false, ctx, out);
                    }
                }
                if let Some(c) = preview {
                    self.commit(c, ctx, out);
                }
            }
            Some(d @ (Drag::VelRel { .. } | Drag::VelBand { .. } | Drag::KitVel { .. })) => {
                self.vel_up(d, preview, ctx, out)
            }
            Some(d @ Drag::LaneSplit { .. }) => self.split_up(d, ctx, out),
            Some(Drag::Erase { .. }) if self.rclick.is_some() => {
                if let Some((x, y)) = self.rclick.take() {
                    self.open_note_menu(x, y, ctx, out);
                }
            }
            Some(Drag::Erase { .. })
            | Some(Drag::Lane { .. })
            | Some(Drag::ClipEnd { .. })
            | Some(Drag::Inspect { .. })
            | Some(Drag::Stretch { .. }) => {
                if let Some(c) = preview {
                    self.commit(c, ctx, out);
                }
            }
            _ => {}
        }
        self.hover = None;
    }

    // ----- MIDI keys -----

    fn midi_key(&mut self, k: &KeyEvent, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        // Step input: Insert on and off, 0 a rest, the arrows move the
        // cursor when no note is selected, Escape ends it.
        let plain = !k.ctrl && !k.alt;
        if plain && k.key == Some(Key::Insert) {
            self.toggle_step(ctx, out);
            return true;
        }
        if self.step.is_some() && plain {
            let grid = self.grid(ctx);
            let base0 = char::from_u32(k.base).filter(|c| c.is_ascii_digit());
            match (k.key, base0.or(k.ch())) {
                (None, Some('0')) => {
                    if let Some(st) = self.step.as_mut() {
                        st.rest(grid);
                    }
                    self.reveal_cursor(ctx);
                    return true;
                }
                (Some(Key::Left), _) | (Some(Key::Right), _) if self.sel.is_empty() => {
                    let d = if k.key == Some(Key::Left) {
                        -grid
                    } else {
                        grid
                    };
                    if let Some(st) = self.step.as_mut() {
                        st.rest(d);
                    }
                    self.reveal_cursor(ctx);
                    return true;
                }
                (Some(Key::Escape), _) => {
                    self.step_off(out);
                    out.push(Action::Say("Step input off".into()));
                    return true;
                }
                _ => {}
            }
        }
        if plain && !k.shift && ch == Some('a') {
            self.toggle_hear(out);
            return true;
        }
        if plain && k.shift && ch == Some('z') {
            self.zoom_glide(|v| v.zoom_selection(ctx));
            return true;
        }
        let base = char::from_u32(k.base).filter(|c| c.is_ascii_graphic());
        let grid = self.grid(ctx);
        let bar = ctx.tm.bar_len(ctx.status.beat.max(0.0));
        let scale = if ctx.ui.scale_lock {
            self.scale(ctx)
        } else {
            None
        };
        let has_sel = !self.sel.is_empty();
        if let Some(key) = k.key {
            return match key {
                Key::Escape => {
                    if k.ctrl {
                        return false;
                    }
                    if self.istrip {
                        self.istrip = false;
                        true
                    } else if self.qstrip {
                        self.qstrip = false;
                        true
                    } else if has_sel {
                        self.sel.clear();
                        true
                    } else {
                        false
                    }
                }
                Key::Delete | Key::Backspace => {
                    if !has_sel {
                        return false;
                    }
                    let s = self.sel.clone();
                    self.edit_take(
                        ctx,
                        out,
                        |t, _| {
                            let mut i = 0;
                            t.notes.retain(|_| {
                                i += 1;
                                !s.contains(&(i - 1))
                            });
                            Some(Vec::new())
                        },
                        false,
                    )
                }
                Key::Left | Key::Right => {
                    // Ctrl+Left/Right: the instrument's presets (the frame).
                    if !has_sel || k.ctrl {
                        return false;
                    }
                    let d = if key == Key::Left { -1.0 } else { 1.0 };
                    if k.alt && self.geo.hits {
                        // 1.7.0 edit: hits are one-shots; Alt pushes or
                        // pulls them off the grid by a 128th (Shift 5 ms).
                        return self.nudge_hits(d, k.shift, ctx, out);
                    }
                    if k.alt {
                        let step = if k.shift { bar } else { grid };
                        let min = if ctx.ui.snap { grid } else { 1.0 / 64.0 };
                        let r = self.edit_take(
                            ctx,
                            out,
                            |t, s| Some(midiedit::resize(t, s, d * step, min)),
                            false,
                        );
                        if let Some(n) = self
                            .take(ctx)
                            .and_then(|t| self.sel.first().and_then(|&i| t.notes.get(i)))
                        {
                            self.last_len = n.1;
                        }
                        r
                    } else {
                        let step = if k.shift { bar } else { grid };
                        self.edit_take(
                            ctx,
                            out,
                            |t, s| Some(midiedit::nudge(t, s, d * step, 0)),
                            false,
                        )
                    }
                }
                // 1.16.1: Up/Down with no hits selected scroll the drum
                // rows a row at a time.
                Key::Up | Key::Down if self.geo.hits && !has_sel => {
                    let d = if key == Key::Up { -1.0 } else { 1.0 };
                    self.drum_scroll_by(d, ctx);
                    true
                }
                Key::Up | Key::Down => {
                    if !has_sel {
                        return false;
                    }
                    let d = if key == Key::Up { 1 } else { -1 };
                    if k.ctrl {
                        let by = if k.shift { 1 } else { 8 } * d;
                        return self.edit_take(
                            ctx,
                            out,
                            |t, s| {
                                for &i in s {
                                    let n = &mut t.notes[i];
                                    n.3 = (n.3 as i32 + by).clamp(1, 127) as u8;
                                }
                                None
                            },
                            false,
                        );
                    }
                    let semis = if k.shift { 12 * d } else { d };
                    // An octave stays an octave in a scale.
                    let sc = if k.shift { None } else { scale };
                    let r = self.edit_take(
                        ctx,
                        out,
                        |t, s| Some(midiedit::transpose(t, s, semis, sc)),
                        false,
                    );
                    if let Some(n) = self
                        .take(ctx)
                        .and_then(|t| self.sel.first().and_then(|&i| t.notes.get(i)))
                    {
                        self.audition_short(n.2, ctx, out);
                    }
                    r
                }
                Key::Tab => {
                    // Select the next (Shift: previous) note.
                    let n = self.take(ctx).map(|t| t.notes.len()).unwrap_or(0);
                    if n == 0 {
                        return true;
                    }
                    let cur = self.sel.last().copied();
                    let i = match (cur, k.shift) {
                        (None, false) => 0,
                        (None, true) => n - 1,
                        (Some(i), false) => (i + 1) % n,
                        (Some(i), true) => (i + n - 1) % n,
                    };
                    self.sel = vec![i];
                    self.reveal(i, ctx);
                    if let Some(nt) = self.take(ctx).map(|t| t.notes[i]) {
                        self.audition_short(nt.2, ctx, out);
                    }
                    true
                }
                Key::Enter => {
                    let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
                    let from = self
                        .take(ctx)
                        .and_then(|t| self.sel.iter().map(|&i| t.notes[i].0).reduce(f64::min))
                        .unwrap_or(0.0);
                    out.push(Action::Send(ToEngine::Transport {
                        cmd: TransportCmd::Locate { beat: start + from },
                    }));
                    out.push(Action::Send(ToEngine::Transport {
                        cmd: TransportCmd::Play,
                    }));
                    true
                }
                // 1.16.1: drum mode pages its rows.
                Key::PageUp | Key::PageDown if self.geo.hits => {
                    let d = if key == Key::PageUp { -1.0 } else { 1.0 };
                    self.drum_page(d, ctx);
                    true
                }
                Key::PageUp | Key::PageDown => {
                    let d = if key == Key::PageUp { -1.0 } else { 1.0 };
                    self.scroll_rows += d * self.geo.roll.h / self.row_h * 0.8;
                    self.clamp_rows();
                    true
                }
                _ => false,
            };
        }
        if k.ctrl {
            return match ch {
                Some('a') => {
                    self.sel = (0..self.take(ctx).map(|t| t.notes.len()).unwrap_or(0)).collect();
                    true
                }
                Some('d') if has_sel => self.duplicate(ctx, out),
                Some('c') | Some('x') if has_sel => {
                    let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
                    let t = self.take(ctx).cloned().unwrap_or_default();
                    let first = self
                        .sel
                        .iter()
                        .map(|&i| t.notes[i].0)
                        .fold(f64::MAX, f64::min);
                    let _ = start;
                    self.clipboard = self
                        .sel
                        .iter()
                        .map(|&i| {
                            let mut n = t.notes[i];
                            n.0 -= first;
                            n
                        })
                        .collect();
                    out.push(Action::Say(format!(
                        "{} notes copied",
                        self.clipboard.len()
                    )));
                    if ch == Some('x') {
                        let s = self.sel.clone();
                        self.edit_take(
                            ctx,
                            out,
                            |t, _| {
                                let mut i = 0;
                                t.notes.retain(|_| {
                                    i += 1;
                                    !s.contains(&(i - 1))
                                });
                                Some(Vec::new())
                            },
                            false,
                        );
                    }
                    true
                }
                Some('v') if !self.clipboard.is_empty() => {
                    let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
                    let at = self.snap(ctx, ctx.status.beat, false) - start;
                    if at < 0.0 {
                        out.push(Action::Say("The play position is before the clip".into()));
                        return true;
                    }
                    let notes: Vec<Note> = self
                        .clipboard
                        .iter()
                        .map(|n| Note(n.0 + at, n.1, n.2, n.3, n.4))
                        .collect();
                    self.edit_take(ctx, out, |t, _| Some(add_notes(t, &notes)), false)
                }
                Some('+') | Some('=') => {
                    self.zoom_y(1.2, self.geo.roll.cy());
                    true
                }
                Some('-') => {
                    self.zoom_y(1.0 / 1.2, self.geo.roll.cy());
                    true
                }
                _ => false,
            };
        }
        if k.alt {
            return false;
        }
        // Numbers choose the grid (the physical key, any layout).
        if let Some(d) = base.or(ch).and_then(|c| c.to_digit(10)) {
            if let Some(g) = super::snap::of_digit(d, grid) {
                self.ui(out, UiChange::Grid(g));
                out.push(Action::Say(format!("Grid {}", grid_name(g))));
                return true;
            }
        }
        // A single letter with Shift is another key (Shift+Q here; Shift+E,
        // Shift+R, Shift+C and Shift+F are the app's): never the plain one.
        if k.shift && ch.is_some_and(|c| c.is_ascii_alphabetic() && c != 'q') {
            return false;
        }
        match ch {
            Some('q') if k.shift => {
                self.qstrip = !self.qstrip;
                true
            }
            Some('q') => self.quantize(ctx, out),
            Some('h') => self.humanize(ctx, out),
            Some('g') => self.edit_take(ctx, out, |t, s| Some(midiedit::legato(t, s)), true),
            Some('s') => {
                let start = self.clip(ctx).map(|c| c.start).unwrap_or(0.0);
                let at = ctx.status.beat - start;
                self.edit_take(ctx, out, |t, s| Some(midiedit::split_notes(t, s, at)), true)
            }
            Some('j') if has_sel => {
                self.edit_take(ctx, out, |t, s| Some(midiedit::join_notes(t, s)), false)
            }
            Some('t') => {
                let v = if is_triplet(grid) {
                    grid * 1.5
                } else {
                    grid * 2.0 / 3.0
                };
                self.ui(out, UiChange::Grid(v));
                out.push(Action::Say(format!("Grid {}", grid_name(v))));
                true
            }
            Some('d') => {
                self.draw_mode = !self.draw_mode;
                out.push(Action::Say(
                    if self.draw_mode {
                        "Draw mode"
                    } else {
                        "Select mode"
                    }
                    .into(),
                ));
                true
            }
            Some('k') => {
                if ctx.ui.scale.is_none() {
                    out.push(Action::Say("Choose a scale first".into()));
                } else {
                    self.ui(out, UiChange::ScaleLock(!ctx.ui.scale_lock));
                }
                true
            }
            // Shift+F stays the FX panel (a key of every view).
            Some('f') if !k.shift => {
                self.toggle_follow();
                true
            }
            Some('z') => {
                if let Some(c) = self.clip(ctx).cloned() {
                    self.zoom_glide(|v| v.fit(&c, ctx));
                }
                true
            }
            Some('+') | Some('=') => {
                let x = self.geo.roll.cx();
                self.zoom_glide(|v| v.zoom_x(1.25, x));
                true
            }
            Some('-') => {
                let x = self.geo.roll.cx();
                self.zoom_glide(|v| v.zoom_x(1.0 / 1.25, x));
                true
            }
            Some('[') => {
                self.set_take(ctx, -1, out);
                true
            }
            Some(']') => {
                self.set_take(ctx, 1, out);
                true
            }
            _ => false,
        }
    }

    // 1.7.0 edit
    /// HITS: the selected hits a 128th note (`ms`: 5 ms) later (`d` 1)
    /// or earlier (-1), off the grid: a push or pull feel.
    fn nudge_hits(&mut self, d: f64, ms: bool, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let at = self.clip(ctx).map(|c| c.start).unwrap_or(0.0)
            + self
                .take(ctx)
                .and_then(|t| self.sel.iter().map(|&i| t.notes[i].0).reduce(f64::min))
                .unwrap_or(0.0);
        let step = hit_nudge(ctx.tm, at, ms);
        out.push(Action::Say(
            match (d > 0.0, ms) {
                (true, false) => "Hits 1/128 later",
                (false, false) => "Hits 1/128 earlier",
                (true, true) => "Hits 5 ms later",
                (false, true) => "Hits 5 ms earlier",
            }
            .into(),
        ));
        self.edit_take(
            ctx,
            out,
            |t, s| Some(midiedit::nudge(t, s, d * step, 0)),
            false,
        )
    }

    /// Copies of the selection right after it (by its span, rounded up to
    /// the grid).
    fn duplicate(&mut self, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let Some(t) = self.take(ctx) else {
            return false;
        };
        let a = self
            .sel
            .iter()
            .map(|&i| t.notes[i].0)
            .fold(f64::MAX, f64::min);
        let e = self
            .sel
            .iter()
            .map(|&i| t.notes[i].end())
            .fold(0.0f64, f64::max);
        let g = self.grid(ctx);
        let span = (((e - a) / g) - 1e-9).ceil().max(1.0) * g;
        let notes: Vec<Note> = self
            .sel
            .iter()
            .map(|&i| {
                let n = t.notes[i];
                Note(n.0 + span, n.1, n.2, n.3, n.4)
            })
            .collect();
        self.edit_take(ctx, out, |t, _| Some(add_notes(t, &notes)), false)
    }

    /// Scroll so note `i` shows.
    fn reveal(&mut self, i: usize, ctx: &Ctx) {
        let Some(c) = self.clip(ctx) else {
            return;
        };
        let Some(n) = c.midi().and_then(|t| t.notes.get(i)).copied() else {
            return;
        };
        let r = self.note_rect(c.start, &n);
        let roll = self.geo.roll;
        if r.x < roll.x || r.x > roll.right() - 20.0 {
            self.scroll_b = c.start + n.0 - (roll.w * 0.2 / self.ppb) as f64;
        }
        if r.y < roll.y || r.bottom() > roll.bottom() {
            self.scroll_rows = self.row_of(n.2) - roll.h / self.row_h / 2.0;
        }
        self.clamp_rows();
    }
}

// 1.7.0 edit
/// How far Alt+Left/Right moves hits at beat `at`: a 128th note (1/32
/// of a beat), or 5 ms in beats at the tempo there.
pub fn hit_nudge(tm: &TempoMap, at: f64, ms: bool) -> f64 {
    if ms {
        0.005 * tm.bpm_at(at.max(0.0)) / 60.0
    } else {
        1.0 / 32.0
    }
}

/// The lanes' height `h` for `n` lanes in `rest` pixels: at least
/// `LANE_MIN` a lane, the roll keeps a quarter.
pub(super) fn fit_lanes(h: f32, n: usize, rest: f32) -> f32 {
    h.max(LANE_MIN * n as f32).min(rest * 0.75).max(0.0)
}

/// Add notes to a take; returns their indices after sorting.
pub(super) fn add_notes(t: &mut MidiTake, notes: &[Note]) -> Vec<usize> {
    let n0 = t.notes.len();
    t.notes.extend_from_slice(notes);
    // `nudge` by nothing sorts and maps the new notes' indices.
    midiedit::nudge(t, &(n0..t.notes.len()).collect::<Vec<_>>(), 0.0, 0)
}

/// The value at height `y` in a lane (velocity and controllers 0..1,
/// pitch bend -1..1).
/// A lane drawn from `lo` to `hi` (or erased; one point `p` for a
/// click), in steps of `step` beats.
fn lane_write(
    t: &mut MidiTake,
    cc: u8,
    (lo, hi): ((f64, f32), (f64, f32)),
    (b, v): (f64, f32),
    step: f64,
    (line, erase): (bool, bool),
) {
    if erase {
        midiedit::cc_erase(t, cc, lo.0, hi.0);
    } else if line || (hi.0 - lo.0) > step {
        midiedit::cc_line(t, cc, lo, hi, step);
    } else {
        // One point (a click, or a slow drag).
        let l = t.lane_mut(cc);
        l.points.retain(|p| (p.0 - b).abs() > step * 0.5);
        l.points.push((b, v));
        l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
}

/// The key the POLY AT lane shows and draws (1.4.1): the first selected
/// note's, else the only key with poly aftertouch.
pub fn poly_focus(t: &MidiTake, sel: &[usize]) -> Option<u8> {
    if let Some(n) = sel.first().and_then(|i| t.notes.get(*i)) {
        return Some(n.2);
    }
    let mut keys =
        t.cc.iter()
            .filter(|l| l.cc == crate::model::CC_POLY)
            .filter_map(|l| l.key);
    match (keys.next(), keys.next()) {
        (Some(k), None) => Some(k),
        _ => None,
    }
}

pub fn lane_value(cc: u8, area: R, y: f32) -> f32 {
    let (top, h) = (area.y + 4.0, (area.h - 8.0).max(1.0));
    let t = (1.0 - (y - top) / h).clamp(0.0, 1.0);
    if cc == CC_PITCHBEND {
        let v = t * 2.0 - 1.0;
        // A little dead zone around the centre.
        if v.abs() < 0.03 {
            0.0
        } else {
            v
        }
    } else {
        t
    }
}

/// The height of value `v` in a lane.
pub fn lane_y(cc: u8, area: R, v: f32) -> f32 {
    let (top, h) = (area.y + 4.0, (area.h - 8.0).max(1.0));
    let t = if cc == CC_PITCHBEND {
        (v + 1.0) / 2.0
    } else {
        v
    };
    top + (1.0 - t.clamp(0.0, 1.0)) * h
}

// 1.11.0 tools
impl EditView {
    /// The zoom group's buttons (None: the ruler is too narrow).
    fn zoom_group(&self) -> Option<Vec<R>> {
        super::zoomgroup::layout(self.geo.ruler, &super::zoomgroup::EDIT)
    }

    /// A press on a zoom button: its action's key, as if typed; a move
    /// over the group draws the button under the pointer lit.
    fn zoom_group_mouse(&mut self, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let Some(b) = self.zoom_group() else {
            return false;
        };
        let at = super::zoomgroup::hit(&b, m.x, m.y);
        match m.ev {
            MouseEv::Down { button: 1, .. } if at.is_some() => {
                let k = at.and_then(|i| super::zoomgroup::press(&super::zoomgroup::EDIT[i]));
                if let Some(k) = k {
                    <Self as View>::key(self, &k, ctx, out);
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Move => {
                let was = self
                    .hover
                    .and_then(|(x, y)| super::zoomgroup::hit(&b, x, y));
                if was != at {
                    out.push(Action::Redraw);
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn draw_zoom_group(&self, c: &mut Canvas, ctx: &Ctx) {
        if let Some(b) = self.zoom_group() {
            let hover = self
                .hover
                .and_then(|(x, y)| super::zoomgroup::hit(&b, x, y));
            super::zoomgroup::draw(
                c,
                self.geo.ruler,
                &b,
                &super::zoomgroup::EDIT,
                ctx.pal,
                hover,
            );
        }
    }

    fn zoom_group_tip(&self, ctx: &Ctx) -> Option<String> {
        let b = self.zoom_group()?;
        let (x, y) = self.hover?;
        let i = super::zoomgroup::hit(&b, x, y)?;
        Some(super::zoomgroup::tip(
            &ctx.ui.keys,
            &super::zoomgroup::EDIT[i],
        ))
    }
}

// 1.11.0 tools
#[cfg(test)]
mod zoom_group_tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir, AUDIO, MELODY};

    fn press(x: f32, y: f32) -> Mouse {
        Mouse {
            ev: MouseEv::Down {
                button: 1,
                double: false,
            },
            x,
            y,
            mods: Default::default(),
        }
    }

    /// The buttons press the Edit view's zoom keys (MIDI and audio).
    #[test]
    fn the_zoom_buttons_zoom_the_clip() {
        let dir = tmpdir("tools-edit-zoom");
        let mut fx = demo(&dir);
        for id in [MELODY, AUDIO] {
            let mut v = crate::ui::edmix_tests::edit_on(&mut fx, id, 1366.0, 768.0);
            let ctx = fx.ctx();
            let b = v.zoom_group().expect("room for it");
            assert!(b.iter().all(|r| v.geo.ruler.contains(r.cx(), r.cy())));
            let ppb = v.ppb;
            let mut o = Vec::new();
            assert!(v.mouse(&press(b[1].cx(), b[1].cy()), v.geo.r, &ctx, &mut o));
            let target = v.glide.map(|(_, t)| t.1).unwrap_or(v.ppb);
            assert!(target > ppb * 1.2, "{id}: {target} {ppb}");
            v.glide = None;
            v.ppb = ppb;
            let mut o = Vec::new();
            v.mouse(&press(b[0].cx(), b[0].cy()), v.geo.r, &ctx, &mut o);
            let target = v.glide.map(|(_, t)| t.1).unwrap_or(v.ppb);
            assert!(target < ppb * 0.9, "{id}: {target} {ppb}");
            // Hovering a button says what it does in the status line.
            v.hover = Some((b[2].cx(), b[2].cy()));
            assert_eq!(v.hint(&ctx), "FIT: the whole clip (Z)");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! The PROCESS tools of an audio clip (1.4): the rows of its menu
//! (channels, polarity, crossfades, gain envelope) and the tool dialog
//! with a live preview (STRIP SILENCE, SLICE AT TRANSIENTS, LOWER
//! BREATHS, EVEN OUT VOCALS, STRETCH TO TEMPO, PITCH, BEST TAKE PER
//! PHRASE). MAKE AN INSTRUMENT goes straight to the engine.
//!
//! Any view opens a tool with `open(clip, tool, range)` (a range of the
//! clip's frames, or None for the whole clip); the frame (app.rs) takes
//! the request after the view's actions and shows the dialog over the
//! window. The analysis runs once on a worker thread
//! (`audiotools::analyze`); every change of a setting recomputes the
//! preview from the features at once. APPLY is one undo step.
use super::menu::Row;
use super::view::{Action, Ctx, Mouse, MouseEv};
use super::widgets as w;
use crate::audiotools as at;
use crate::clipfx::ClipFx;
use crate::ipc::ToEngine;
use crate::model::{Clip, ClipData, FADE_CURVES, STEREO_MODES};
use crate::ops::Op;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::Rgb;
use std::cell::RefCell;
use std::sync::mpsc;

// 1.5.2 drums
mod drums;
// 1.10.0 texture
pub mod texture;
// 1.11.0 quant2
mod quant2;
pub(in crate::ui) use quant2::grade_col;
// 1.11.0 tempo-from
mod tempotrack;
// 1.12.0 bass-follow
pub mod bassfollow;
// 1.13.0 trigger
pub mod trigger;
// 1.21 stems
mod stems;

/// A tool with a dialog (or, for MAKE AN INSTRUMENT, none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Strip,
    Slice,
    Breaths,
    Ride,
    Tempo,
    Pitch,
    Instrument,
    BestTake,
    // 1.5.0 groove
    /// QUANTIZE AUDIO: attacks moved to the grid (the edit group too).
    Quantize,
    /// TEMPO FROM PLAYING: a tempo map built from the performance.
    Beats,
    // 1.5.1 tune
    /// TUNING CHECK: marks where a take is out of tune.
    Tuning,
    // 1.5.1 align
    /// VOCAL ALIGN: a double or harmony locked in time to a guide.
    Align,
    /// TIGHTEN DOUBLES: two rhythm guitars brought together.
    Tighten,
    /// ALIGN PHASE: other mics of the same sound moved into phase.
    Phase,
    // 1.5.1 vocal
    /// TAME ESSES: each S's band turned down (NIRUVOC's de-esser).
    TameEss,
    /// TAME PLOSIVES: the lows of each P and B pop (NIRUREPAIR).
    TamePlosives,
    /// REMOVE CLICKS: mouth and lip clicks redrawn (NIRUREPAIR).
    RemoveClicks,
    /// CLEAN VOCAL: clicks, plosives, breaths, esses and the level.
    CleanVocal,
    // 1.5.2 lyrics
    /// SYNC LYRICS: the lyric lines and words laid onto the take.
    Lyrics,
    // 1.5.2 drums
    /// DRUMS TO MIDI: a kick, snare or tom track's hits as NIRUDRUMS notes.
    Drums,
    // 1.5.2 toms
    /// CLEAN TOMS: the bleed between a close mic's hits turned down with
    /// the gain envelope, every tail kept (`cleanmic`).
    Toms,
    // 1.10.0 texture (`texture`): clip effects with a dialog.
    /// REVERSE REVERB: a reverb swelling into every sound.
    RevVerb,
    /// TAPE STOP: speed and pitch ramp down to a stop at the end.
    TapeStop,
    /// TAPE START: up from a stop at the start.
    TapeStart,
    /// VARISPEED: pitch and length together, like tape.
    Varispeed,
    /// FREEZE: a moment held as an endless texture.
    Freeze,
    /// LOFI: bits, rate, tape and media.
    Lofi,
    // 1.10.0 denoise
    /// DENOISE: a steady noise learned and taken out (`denoise`).
    Denoise,
    /// REMOVE HUM: mains hum and buzz subtracted (`dehum`).
    Hum,
    // 1.11.0 quant2
    /// TIMING CHECK: QUANTIZE AUDIO's dialog with its report per song.
    Timing,
    // 1.11.0 tempo-from
    /// TEMPO MAP FROM TRACK: the project's tempo map from the playing.
    TempoTrack,
    // 1.12.0 bass-follow
    /// BASS FOLLOW: a bass line from the kick or the guitar (a track's
    /// tool, not a clip's: `bassfollow::request`).
    BassFollow,
    // 1.13.0 trigger
    /// TRIGGER: samples or synth layers on the hits of drum tracks (a
    /// track's tool, not a clip's: `trigger::request`).
    Trigger,
    // 1.21 stems
    /// STEM SPLIT: the recording split into vocals, drums, bass and the
    /// rest (`crate::stems`).
    Stems,
}

// 1.5.1 align
/// The align tool behind `t`, if it is one.
fn align_kind(t: Tool) -> Option<super::aligntools::Kind> {
    use super::aligntools::Kind;
    match t {
        Tool::Align => Some(Kind::Vocal),
        Tool::Tighten => Some(Kind::Tighten),
        Tool::Phase => Some(Kind::Phase),
        _ => None,
    }
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Strip => "STRIP SILENCE",
            Tool::Slice => "SLICE AT TRANSIENTS",
            Tool::Breaths => "LOWER BREATHS",
            Tool::Ride => "EVEN OUT VOCALS",
            Tool::Tempo => "STRETCH TO TEMPO",
            Tool::Pitch => "PITCH",
            Tool::Instrument => "MAKE AN INSTRUMENT",
            Tool::BestTake => "BEST TAKE PER PHRASE",
            Tool::Quantize => "QUANTIZE AUDIO",
            Tool::Beats => "TEMPO FROM PLAYING",
            Tool::Tuning => "TUNING CHECK",
            Tool::Align => "VOCAL ALIGN",
            Tool::Tighten => "TIGHTEN DOUBLES",
            Tool::Phase => "ALIGN PHASE",
            // 1.5.1 vocal
            Tool::TameEss => "TAME ESSES",
            Tool::TamePlosives => "TAME PLOSIVES",
            Tool::RemoveClicks => "REMOVE CLICKS",
            Tool::CleanVocal => "CLEAN VOCAL",
            // 1.5.2 lyrics
            Tool::Lyrics => "SYNC LYRICS",
            Tool::Drums => "DRUMS TO MIDI", // 1.5.2 drums
            Tool::Toms => "CLEAN TOMS",
            // 1.10.0 texture
            Tool::RevVerb => "REVERSE REVERB",
            Tool::TapeStop => "TAPE STOP",
            Tool::TapeStart => "TAPE START",
            Tool::Varispeed => "VARISPEED",
            Tool::Freeze => "FREEZE",
            Tool::Lofi => "LOFI",
            // 1.10.0 denoise
            Tool::Denoise => "DENOISE",
            Tool::Hum => "REMOVE HUM",
            // 1.11.0 quant2
            Tool::Timing => "TIMING CHECK",
            Tool::TempoTrack => "TEMPO MAP FROM TRACK",
            Tool::BassFollow => "BASS FOLLOW", // 1.12.0 bass-follow
            Tool::Trigger => "TRIGGER",        // 1.13.0 trigger
            Tool::Stems => "STEM SPLIT",       // 1.21 stems
        }
    }
}

/// What a PROCESS row does.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolAct {
    Open(Tool),
    Stereo(u8),
    Flip(bool),
    /// Automatic crossfades in the project on or off.
    XFades(bool),
    /// This clip's crossfade curve (where it starts over another clip).
    XCurve(u8),
    /// Its crossfade length (ms; None: the whole overlap).
    XLen(Option<u32>),
    ClearEnv,
}

/// A tool asked for: the clip, the tool, a range of its frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Req {
    pub clip: u32,
    pub tool: Tool,
    pub range: Option<(u64, u64)>,
}

thread_local! {
    static REQ: RefCell<Option<Req>> = const { RefCell::new(None) };
    // 1.10.0 texture
    static ALSO: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Open `tool` for clip `clip` (frames `range` of it, None: all). The
/// frame shows the dialog once the view's actions are done.
pub fn open(clip: u32, tool: Tool, range: Option<(u64, u64)>) {
    REQ.with(|r| *r.borrow_mut() = Some(Req { clip, tool, range }));
    // 1.20 free time: only `open_free_time` asks for KEEP and DISCARD.
    FREE.with(|f| f.set(false));
    ALSO.with(|a| a.borrow_mut().clear());
}

// 1.10.0 texture
/// Open `tool` for the whole clip `clip`; APPLY does it on the clips
/// `also` too (CLIP EFFECTS on a selection of clips).
pub fn open_for(clip: u32, tool: Tool, also: Vec<u32>) {
    open(clip, tool, None);
    ALSO.with(|a| *a.borrow_mut() = also);
}

fn take_also() -> Vec<u32> {
    ALSO.with(|a| std::mem::take(&mut *a.borrow_mut()))
}

// 1.10.0 quant
thread_local! {
    static ACROSS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Open `tool` for clip `clip` with clips `others` selected with it on
/// other tracks (QUANTIZE AUDIO moves them all the same).
pub fn open_across(clip: u32, tool: Tool, range: Option<(u64, u64)>, others: Vec<u32>) {
    ACROSS.with(|a| *a.borrow_mut() = others);
    open(clip, tool, range);
}

// 1.20 free time
thread_local! {
    static FREE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// FREE TIME: TEMPO FROM PLAYING for the guide's take `clip`, with KEEP
/// (the map, and FREE TIME off: later takes follow it) and DISCARD.
pub fn open_free_time(clip: u32) {
    open(clip, Tool::Beats, None);
    FREE.with(|f| f.set(true));
}

fn take_free() -> bool {
    FREE.with(|f| f.replace(false))
}

/// The tool asked for (once).
pub fn take_request() -> Option<Req> {
    REQ.with(|r| r.borrow_mut().take())
}

const XLENS: [(&str, Option<u32>); 4] = [
    ("ALL", None),
    ("10 MS", Some(10)),
    ("50 MS", Some(50)),
    ("200 MS", Some(200)),
];

/// The PROCESS rows for an audio clip (`wrap` turns them into the
/// caller's menu actions). Empty for MIDI.
pub fn rows<A>(clip: &Clip, ctx: &Ctx, wrap: impl Fn(ToolAct) -> A) -> Vec<Row<A>> {
    let ClipData::Audio { ext, .. } = &clip.data else {
        return Vec::new();
    };
    let o = |t: Tool| {
        (
            t,
            Row::item(format!("{}...", t.name()), wrap(ToolAct::Open(t))),
        )
    };
    // 1.6.3: in groups, each a submenu (the list was 30 rows high).
    let tools = vec![
        o(Tool::Strip),
        o(Tool::Slice),
        o(Tool::Quantize),
        // 1.11.0 quant2
        o(Tool::Timing),
        o(Tool::Tempo),
        o(Tool::Beats),
        o(Tool::TempoTrack),
        o(Tool::Pitch),
        // 1.5.1 align
        o(Tool::Align),
        o(Tool::Tighten),
        o(Tool::Phase),
        o(Tool::Breaths),
        o(Tool::Ride),
        // 1.5.1 vocal
        o(Tool::TameEss),
        o(Tool::TamePlosives),
        o(Tool::CleanVocal),
        // 1.5.2 lyrics
        o(Tool::Lyrics),
        // 1.5.1 tune
        o(Tool::Tuning),
        (
            Tool::BestTake,
            Row::when(
                format!("{}...", Tool::BestTake.name()),
                clip.takes() >= 2,
                wrap(ToolAct::Open(Tool::BestTake)),
            ),
        ),
        o(Tool::RemoveClicks),
        // 1.10.0 denoise
        o(Tool::Denoise),
        o(Tool::Hum),
        // 1.5.2 toms
        o(Tool::Toms),
        (
            Tool::Instrument,
            Row::item(
                Tool::Instrument.name(),
                wrap(ToolAct::Open(Tool::Instrument)),
            ),
        ),
        // 1.5.2 drums
        o(Tool::Drums),
        // 1.10.0 texture
        o(Tool::RevVerb),
        o(Tool::TapeStop),
        o(Tool::TapeStart),
        o(Tool::Varispeed),
        o(Tool::Freeze),
        o(Tool::Lofi),
        // 1.21 stems
        o(Tool::Stems),
    ];
    let extra = vec![(
        CLEAN_UP,
        Row::when(
            "CLEAR GAIN ENVELOPE",
            !ext.env.is_empty(),
            wrap(ToolAct::ClearEnv),
        ),
    )];
    let mut v = grouped(tools, extra);
    v.push(Row::sub(
        "CHANNELS",
        vec![
            Row::chips(
                "CHANNELS",
                ["AS REC", "MONO", "LEFT", "RIGHT", "SWAP"]
                    .iter()
                    .enumerate()
                    .map(|(k, n)| (n.to_string(), wrap(ToolAct::Stereo(k as u8))))
                    .collect(),
                Some(ext.stereo as usize),
            ),
            Row::item("POLARITY FLIPPED", wrap(ToolAct::Flip(!ext.flip))).ticked(ext.flip),
        ],
    ));
    // Crossfades: the project's switch and this clip's curve and length
    // (a clip inside another playing on top is in SETTINGS > TIME).
    let mut xf = vec![Row::item(
        "AUTO CROSSFADES",
        wrap(ToolAct::XFades(!ctx.project.xfades)),
    )
    .ticked(ctx.project.xfades)];
    if ctx.project.xfades {
        xf.push(Row::chips(
            "XFADE",
            FADE_CURVES
                .iter()
                .enumerate()
                .map(|(k, n)| (n.to_string(), wrap(ToolAct::XCurve(k as u8))))
                .collect(),
            Some(ext.xcurve() as usize),
        ));
        let rate = ctx.project.sample_rate.max(1) as u64;
        let on = XLENS.iter().position(|(_, l)| match (l, ext.xfade) {
            (None, None) => true,
            (Some(ms), Some(f)) => (*ms as u64 * rate / 1000) == f,
            _ => false,
        });
        xf.push(Row::chips(
            "LENGTH",
            XLENS
                .iter()
                .map(|(n, l)| (n.to_string(), wrap(ToolAct::XLen(*l))))
                .collect(),
            on,
        ));
    }
    v.push(Row::sub("CROSSFADES", xf));
    v
}

// 1.6.3 rec
/// PROCESS's groups, in their order.
pub const TIME_AND_PITCH: &str = "TIME AND PITCH";
pub const ALIGN: &str = "ALIGN";
pub const VOCAL: &str = "VOCAL";
pub const CLEAN_UP: &str = "CLEAN UP";
pub const MIDI_AND_INSTRUMENTS: &str = "MIDI AND INSTRUMENTS";
// 1.10.0 texture
pub const TEXTURE: &str = "TEXTURE";
// 1.21 stems
pub const STEMS: &str = "STEMS";
pub const GROUPS: [&str; 7] = [
    TIME_AND_PITCH,
    ALIGN,
    VOCAL,
    CLEAN_UP,
    MIDI_AND_INSTRUMENTS,
    TEXTURE,
    STEMS,
];

impl Tool {
    /// The PROCESS group the tool is listed in.
    pub fn group(self) -> &'static str {
        match self {
            Tool::Strip
            | Tool::Slice
            | Tool::Quantize
            | Tool::Tempo
            | Tool::Beats
            | Tool::Pitch
            | Tool::Timing
            | Tool::TempoTrack => TIME_AND_PITCH,
            Tool::Align | Tool::Tighten | Tool::Phase => ALIGN,
            Tool::Breaths
            | Tool::Ride
            | Tool::TameEss
            | Tool::TamePlosives
            | Tool::CleanVocal
            | Tool::Lyrics
            | Tool::Tuning
            | Tool::BestTake => VOCAL,
            Tool::RemoveClicks | Tool::Toms | Tool::Denoise | Tool::Hum => CLEAN_UP,
            Tool::Instrument | Tool::Drums | Tool::BassFollow | Tool::Trigger => {
                MIDI_AND_INSTRUMENTS
            }
            Tool::RevVerb
            | Tool::TapeStop
            | Tool::TapeStart
            | Tool::Varispeed
            | Tool::Freeze
            | Tool::Lofi => TEXTURE,
            Tool::Stems => STEMS, // 1.21 stems
        }
    }
}

/// Tool rows as one submenu per group, in the groups' order (a group
/// without rows is left out); `extra` rows go at the end of their group.
pub fn grouped<A>(tools: Vec<(Tool, Row<A>)>, extra: Vec<(&'static str, Row<A>)>) -> Vec<Row<A>> {
    let mut tools: Vec<Option<(Tool, Row<A>)>> = tools.into_iter().map(Some).collect();
    let mut extra: Vec<Option<(&'static str, Row<A>)>> = extra.into_iter().map(Some).collect();
    let mut v = Vec::new();
    for g in GROUPS {
        let mut rows: Vec<Row<A>> = Vec::new();
        for slot in tools.iter_mut() {
            if slot.as_ref().is_some_and(|(t, _)| t.group() == g) {
                if let Some((_, r)) = slot.take() {
                    rows.push(r);
                }
            }
        }
        for slot in extra.iter_mut() {
            if slot.as_ref().is_some_and(|(e, _)| *e == g) {
                if let Some((_, r)) = slot.take() {
                    rows.push(r);
                }
            }
        }
        if !rows.is_empty() {
            v.push(Row::sub(g, rows));
        }
    }
    v
}

/// Do a PROCESS row for clips `ids` (the one right-clicked is `clip`).
pub fn act(a: &ToolAct, ids: &[u32], clip: u32, ctx: &Ctx, out: &mut Vec<Action>) {
    let p = ctx.project;
    let mut each = |f: &dyn Fn(&mut crate::model::AudioExt)| {
        let mut ops = Vec::new();
        for id in ids {
            if let Some((_, c)) = p.find_clip(*id) {
                let mut n = (**c).clone();
                if let ClipData::Audio { ext, .. } = &mut n.data {
                    f(ext);
                    ops.push(Op::SetClip { clip: n });
                }
            }
        }
        match ops.len() {
            0 => {}
            1 => out.extend(ops.into_iter().map(Action::Op)),
            _ => out.push(Action::Op(Op::Batch { ops })),
        }
    };
    match a {
        // 1.10.0 quant: the clips selected with it go along.
        ToolAct::Open(t) => open_across(
            clip,
            *t,
            None,
            ids.iter().copied().filter(|i| *i != clip).collect(),
        ),
        ToolAct::Stereo(k) => {
            let k = *k;
            each(&move |e| e.stereo = k);
            out.push(Action::Say(format!(
                "Channels: {}",
                STEREO_MODES[k as usize % STEREO_MODES.len()].to_lowercase()
            )));
        }
        ToolAct::Flip(on) => {
            let on = *on;
            each(&move |e| e.flip = on);
        }
        ToolAct::XCurve(k) => {
            let k = *k;
            each(&move |e| e.xcurve = (k != 1).then_some(k));
        }
        ToolAct::XLen(ms) => {
            let rate = p.sample_rate.max(1) as u64;
            let f = ms.map(|m| m as u64 * rate / 1000);
            each(&move |e| e.xfade = f);
        }
        ToolAct::ClearEnv => each(&|e| e.env.clear()),
        ToolAct::XFades(on) => {
            out.push(Action::Op(Op::SetXFades { on: *on }));
            out.push(Action::Say(if *on {
                "Overlapping audio clips crossfade".into()
            } else {
                "Overlapping audio clips play together (no crossfades)".into()
            }));
        }
    }
    out.push(Action::Redraw);
}

// ------------------------------------------------------------------ dialog

/// A setting of a dialog.
#[derive(Clone, Debug)]
struct Param {
    label: &'static str,
    unit: &'static str,
    min: f32,
    max: f32,
    step: f32,
    fine: f32,
    value: f32,
    /// Decimals shown.
    dec: usize,
    /// A choice (the value is an index): the names shown.
    labels: Option<&'static [&'static str]>,
    // 1.5.1 align
    /// A choice among names made when the dialog opens (track names).
    names: Vec<String>,
}

impl Param {
    fn new(label: &'static str, unit: &'static str, min: f32, max: f32, value: f32) -> Param {
        let span = max - min;
        let step = if span > 200.0 { 10.0 } else { 1.0 };
        Param {
            label,
            unit,
            min,
            max,
            step,
            fine: step / 10.0,
            value,
            dec: 0,
            labels: None,
            names: Vec::new(),
        }
    }
    // 1.5.1 align
    /// A choice among `names` (set when the dialog opens).
    fn named(label: &'static str, names: Vec<String>) -> Param {
        let mut p = Param::new(label, "", 0.0, (names.len().max(2) - 1) as f32, 0.0);
        p.step = 1.0;
        p.fine = 1.0;
        p.names = names;
        p
    }
    /// A choice among `labels` (the value is the index).
    fn choice(label: &'static str, labels: &'static [&'static str], value: usize) -> Param {
        let mut p = Param::new(
            label,
            "",
            0.0,
            (labels.len().max(2) - 1) as f32,
            value as f32,
        );
        p.step = 1.0;
        p.fine = 1.0;
        p.labels = Some(labels);
        p
    }
    fn steps(mut self, step: f32, fine: f32, dec: usize) -> Param {
        self.step = step;
        self.fine = fine;
        self.dec = dec;
        self
    }
    fn text(&self) -> String {
        if !self.names.is_empty() {
            let i = self.value.round().max(0.0) as usize;
            return self.names.get(i).cloned().unwrap_or_default();
        }
        if let Some(l) = self.labels {
            return l
                .get(self.value.round().max(0.0) as usize)
                .copied()
                .unwrap_or("")
                .to_string();
        }
        format!("{:.*} {}", self.dec, self.value, self.unit)
            .trim()
            .to_string()
    }
    fn set(&mut self, v: f32) {
        let q = self.fine.max(1e-6);
        self.value = ((v / q).round() * q).clamp(self.min, self.max);
    }
    fn frac(&self) -> f32 {
        ((self.value - self.min) / (self.max - self.min).max(1e-9)).clamp(0.0, 1.0)
    }
}

/// What the worker measured.
struct Loaded {
    /// One per take for BEST TAKE, else one (the take that plays).
    feats: Vec<at::Feat>,
    /// The mono sound of the range (zero crossings for cuts).
    mono: Vec<f32>,
    /// STRETCH TO TEMPO: the tempo found (BPM, beats when a loop).
    tempo: Option<(f32, u32)>,
    /// TEMPO FROM PLAYING: the beats found first (frames of the range).
    beats: Option<crate::groove::Beats>,
    // 1.5.1 tune
    /// TUNING CHECK: the pitch of each take read (as `feats`).
    pitch: Vec<std::sync::Arc<crate::tuning::Pitch>>,
    // 1.5.1 align
    /// The align tools' measurements against every candidate track.
    align: Option<super::aligntools::Found>,
    // 1.5.1 vocal
    /// The vocal tools: the range's audio (one or two channels) and rate.
    vocal: Option<(Vec<Vec<f32>>, u32)>,
    // 1.5.2 lyrics
    /// SYNC LYRICS: what the speech model heard, phrase by phrase, and
    /// the model.
    heard: Option<(crate::lyricsync::Heard, String)>,
    // 1.5.2 drums
    /// DRUMS TO MIDI: the mic and the other close mics, measured.
    drums: Option<std::sync::Arc<crate::drumsmidi::Prep>>,
    // 1.5.2 toms
    /// CLEAN TOMS: the edit group's other mics, the same frames (bleed
    /// references).
    refs: Vec<Vec<f32>>,
    // 1.10.0 texture
    /// The texture tools: the audio their preview is made from.
    tex: Option<std::sync::Arc<texture::Audio>>,
}

/// The result of the settings, shown and applied.
#[derive(Clone, Debug, Default, PartialEq)]
enum Preview {
    #[default]
    None,
    /// Ranges kept (frames of the range).
    Keep(Vec<(u64, u64)>),
    /// Cut points (frames of the range).
    Cuts(Vec<u64>),
    /// A gain envelope over the range and the parts it found.
    Env(Vec<(u64, f32)>, Vec<(u64, u64)>),
    Phrases(Vec<at::Phrase>),
    // 1.5.0 groove
    /// QUANTIZE AUDIO: the attacks (frames of the clip) and how far
    /// each one goes (1.10.0: rendered by `warp`).
    Quant {
        attacks: Vec<u64>,
        moves: Vec<i64>,
    },
    /// TEMPO FROM PLAYING: the beats (frames of the range), the user's
    /// corrections included.
    Beats(Vec<u64>),
    // 1.5.1 tune
    /// TUNING CHECK: what each take read holds (frames of the range).
    Tune(Vec<crate::tuning::Found>),
    // 1.5.1 align
    /// VOCAL ALIGN, TIGHTEN DOUBLES, ALIGN PHASE: what moves where.
    Align(super::aligntools::Shown),
    // 1.5.2 lyrics
    /// SYNC LYRICS: the lines as they would land (frames of the range)
    /// and the lane's lines they replace (ids).
    Lyrics(Vec<crate::lyricsync::Line>, Vec<u32>),
    // 1.5.2 drums
    /// DRUMS TO MIDI: the hits (frames of the range), kept or not.
    Drums(Vec<crate::drumsmidi::Hit>),
    // 1.5.2 toms
    /// CLEAN TOMS: the envelope (frames of the range) and the hits.
    Toms(Vec<(u64, f32)>, crate::cleanmic::Found),
}

// 1.5.1 tune
/// TUNING CHECK's TAKES choice (a clip with takes).
const TUNE_TAKES: [&str; 2] = ["THE ONE THAT PLAYS", "EVERY TAKE"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Row(usize),
    Minus(usize),
    Plus(usize),
    Bar(usize),
    Apply,
    Cancel,
    Cell(usize, usize),
    /// A beat of TEMPO FROM PLAYING's preview.
    Beat(usize),
    // 1.5.1 vocal
    /// A vocal tool's mark (a hit): a click skips it.
    Mark(usize),
    /// A vocal tool's PLAY.
    Play,
    /// The preview's empty area.
    Preview,
    // 1.5.1 time
    /// QUANTIZE AUDIO: PREVIEW (play or stop) and A/B.
    Listen,
    Ab,
    // 1.11.0 quant2
    /// QUANTIZE AUDIO: REPORT (the report per song or the wave).
    Report,
    /// QUANTIZE AUDIO: SAVE PRESET...
    Save,
    // (1.5.2 drums and toms use Mark too: a hit's mark in their previews.)
}

pub struct Dialog {
    pub tool: Tool,
    clip: u32,
    name: String,
    /// The frames of the clip it works on.
    range: (u64, u64),
    rx: Option<mpsc::Receiver<Result<Loaded, String>>>,
    prog: std::sync::Arc<std::sync::atomic::AtomicU32>,
    data: Option<Loaded>,
    err: Option<String>,
    params: Vec<Param>,
    sel: usize,
    hover: Option<Hit>,
    drag: Option<usize>,
    preview: Preview,
    /// Whether the defaults were set from the analysis.
    tuned: bool,
    // 1.5.0 groove
    /// The part of the range the preview shows (frames of the range;
    /// the wheel zooms, Shift+wheel scrolls).
    view: (u64, u64),
    /// A beat being dragged (TEMPO FROM PLAYING).
    beat_drag: Option<usize>,
    /// The tempo the beats were tracked near (re-tracked when it moves).
    tracked_near: f32,
    /// Grouped partner files read with the clip (QUANTIZE AUDIO).
    partners: usize,
    // 1.10.0 quant
    /// QUANTIZE AUDIO: the clip and the clips moved with it (its edit
    /// group's, those selected with it) and their recordings.
    qclips: Vec<u32>,
    qfiles: Vec<(String, u64)>,
    /// The GUIDE the sum was read for (0: all).
    guide: usize,
    /// The hits found, for (SOURCE, SENSITIVITY in tenths of a percent).
    qhits: Option<((usize, u32), Vec<u64>)>,
    // 1.5.1 time
    /// QUANTIZE AUDIO's PREVIEW: None silent, Some(true) the quantized
    /// sound playing, Some(false) the original (A/B).
    listen: Option<bool>,
    /// Messages for the engine while the dialog stays open
    /// (`take_sends`).
    sends: Vec<Action>,
    // 1.5.1 tune
    /// TUNING CHECK: the SOURCE the tolerance and length were set for.
    source: usize,
    // 1.5.1 align
    /// The align tools' candidate tracks.
    al: Option<super::aligntools::Spec>,
    // 1.5.1 vocal
    voc: Option<Voc>,
    // 1.5.2 lyrics
    /// SYNC LYRICS: the project folder, the files read and the language
    /// they were heard in (a new LANGUAGE hears them again).
    relisten: Option<Relisten>,
    // 1.5.2 drums
    drum: Option<drums::State>,
    // 1.5.2 toms
    /// CLEAN TOMS: the clip read for a SOURCE (read again when it changes).
    toms: Option<crate::cleanmic::Levels>,
    /// CLEAN TOMS: the marks clicked (attack, open).
    toms_forced: Vec<(u64, bool)>,
    // 1.10.0 texture
    tex: Option<texture::Tex>,
    /// LOFI: the PRESET the rows were last set from.
    tex_preset: usize,
    /// Other clips APPLY does it on (CLIP EFFECTS on several clips).
    also: Vec<u32>,
    /// VARISPEED on a MIDI clip (no audio, no preview).
    midi: bool,
    // 1.10.0 denoise
    /// DENOISE: the project's learned noise (NOISE FROM: LEARNED).
    noise: Option<crate::denoise::Profile>,
    // 1.11.0 quant2
    q2: quant2::State,
    // 1.11.0 tempo-from
    tt: Option<tempotrack::State>,
    // 1.12.0 bass-follow
    bf: Option<bassfollow::State>,
    // 1.13.0 trigger
    tg: Option<trigger::State>,
    // 1.21 stems
    st: Option<stems::State>,
    // 1.20 free time
    /// Opened after a FREE TIME take: KEEP and DISCARD.
    free: bool,
}

/// The settings each tool has.
fn params_of(t: Tool, ctx: &Ctx) -> Vec<Param> {
    let d = at::Strip::default();
    match t {
        // 1.5.1 vocal
        Tool::TameEss
        | Tool::TamePlosives
        | Tool::RemoveClicks
        | Tool::CleanVocal
        | Tool::Denoise
        | Tool::Hum => {
            let mut v = vocal_params(t);
            // 1.10.0 denoise: the learned noise when the project has one.
            if t == Tool::Denoise && ctx.project.noise.is_some() {
                v[0].set(1.0);
            }
            v
        }
        Tool::Strip => vec![
            Param::new("THRESHOLD", "dB", -80.0, -6.0, d.threshold_db),
            Param::new("MIN SILENCE", "ms", 20.0, 3000.0, d.min_ms),
            Param::new("BEFORE", "ms", 0.0, 1000.0, d.pre_ms).steps(5.0, 1.0, 0),
            Param::new("AFTER", "ms", 0.0, 2000.0, d.post_ms),
        ],
        Tool::Slice => vec![
            Param::new("SENSITIVITY", "%", 0.0, 100.0, 50.0),
            Param::new("MIN GAP", "ms", 20.0, 1000.0, 60.0).steps(5.0, 1.0, 0),
        ],
        Tool::Breaths => vec![
            Param::new("LOWER BY", "dB", -40.0, -1.0, -10.0),
            Param::new("RAMP", "ms", 2.0, 100.0, 15.0),
            Param::new("SENSITIVITY", "%", 0.0, 100.0, 50.0),
        ],
        Tool::Ride => vec![
            Param::new("TARGET", "dB", -48.0, -3.0, -18.0).steps(0.5, 0.1, 1),
            Param::new("RANGE", "dB", 1.0, 18.0, 6.0).steps(0.5, 0.1, 1),
            Param::new("SPEED", "ms", 50.0, 2000.0, 300.0),
        ],
        Tool::Tempo => vec![
            Param::new("PLAYED AT", "BPM", 20.0, 400.0, ctx.tm.bpm_at(0.0) as f32)
                .steps(1.0, 0.1, 1),
        ],
        Tool::Pitch => vec![
            Param::new("SEMITONES", "", -24.0, 24.0, 0.0),
            Param::new("CENTS", "", -50.0, 50.0, 0.0),
        ],
        Tool::Instrument | Tool::BestTake => Vec::new(),
        // 1.5.2 lyrics
        Tool::Lyrics => {
            let lane = !ctx.project.lyrics.is_empty();
            let text: String = ctx
                .project
                .lyrics
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let lang = match crate::lyricsync::guess_language(&text) {
                Some("en") => 1,
                Some(_) => 0,
                None => usize::from(!crate::lyricsync::system_swedish()),
            };
            vec![
                Param::choice("LANGUAGE", &LYRIC_LANGS, lang),
                Param::choice("LINES", &LYRIC_LINES, usize::from(!lane)),
            ]
        }
        Tool::Drums => drums::params(), // 1.5.2 drums
        // 1.10.0 texture
        Tool::RevVerb
        | Tool::TapeStop
        | Tool::TapeStart
        | Tool::Varispeed
        | Tool::Freeze
        | Tool::Lofi => texture::params(t),
        // 1.5.2 toms
        Tool::Toms => {
            let d = crate::cleanmic::Settings::of(0);
            vec![
                Param::choice("SOURCE", &crate::cleanmic::SOURCES, 0),
                Param::new("SENSITIVITY", "%", 0.0, 100.0, d.sens),
                Param::new("FLOOR", "dB", -80.0, -6.0, d.floor_db),
                Param::new("FADE", "ms", 20.0, 600.0, d.fade_ms).steps(10.0, 1.0, 0),
                Param::new("LOOKAHEAD", "ms", 0.0, 10.0, d.look_ms).steps(0.5, 0.1, 1),
            ]
        }
        // 1.5.1 tune
        Tool::Tuning => {
            let d = crate::tuning::Source::Voice.check();
            vec![
                Param::choice("SOURCE", &crate::tuning::SOURCES, 0),
                Param::new("TOLERANCE", "cents", 5.0, 50.0, d.cents),
                Param::new("MIN LENGTH", "ms", 50.0, 1000.0, d.min_ms).steps(10.0, 1.0, 0),
                Param::new("A4", "Hz", 415.0, 466.0, d.a4).steps(1.0, 0.1, 1),
            ]
        }
        // 1.11.0 quant2: the 1.10 rows and the new ones (`quant2`).
        Tool::Quantize | Tool::Timing => quant2::params(ctx),
        Tool::TempoTrack => tempotrack::params(),
        Tool::BassFollow => bassfollow::params(), // 1.12.0 bass-follow
        Tool::Trigger => trigger::params(),       // 1.13.0 trigger
        Tool::Stems => stems::params(),           // 1.21 stems
        // 1.5.1 align
        Tool::Align => vec![
            Param::named("GUIDE", Vec::new()),
            Param::new("STRENGTH", "%", 0.0, 100.0, 80.0),
            Param::new("MAX MOVE", "ms", 10.0, 150.0, 100.0).steps(5.0, 1.0, 0),
        ],
        Tool::Tighten => vec![
            Param::named("WITH", Vec::new()),
            Param::choice("MOVE", &TIGHTEN_MOVES, 0),
            Param::new("STRENGTH", "%", 0.0, 100.0, 100.0),
            Param::new("MAX MOVE", "ms", 10.0, 150.0, 60.0).steps(5.0, 1.0, 0),
        ],
        Tool::Phase => vec![
            Param::named("ALIGN", Vec::new()),
            Param::choice("POLARITY", &PHASE_POLARITY, 0),
        ],
        Tool::Beats => {
            let (num, _) = ctx.tm.meter_at(0.0);
            vec![
                Param::new("TEMPO NEAR", "BPM", 30.0, 300.0, 120.0).steps(1.0, 0.1, 1),
                Param::choice(
                    "BAR LINE AT",
                    &DOWNBEATS[..(num as usize).clamp(1, DOWNBEATS.len())],
                    0,
                ),
                Param::new("SMOOTHING", "%", 0.0, 100.0, 0.0),
            ]
        }
    }
}

// 1.5.1 align
const TIGHTEN_MOVES: [&str; 2] = ["THIS ONE", "BOTH TO THE MIDDLE"];
const PHASE_POLARITY: [&str; 2] = ["FIX IT", "KEEP IT"];

/// The settings of `t`, the align tools' track choice filled from `al`.
fn params_for(t: Tool, ctx: &Ctx, al: Option<&super::aligntools::Spec>) -> Vec<Param> {
    let mut p = params_of(t, ctx);
    if let (Some(s), Some(first)) = (al, p.first_mut()) {
        *first = Param::named(first.label, s.names());
    }
    p
}
// 1.5.2 lyrics
/// SYNC LYRICS: the project folder, the files read and the language.
type Relisten = (std::path::PathBuf, Vec<(String, u64)>, usize);

// 1.5.2 lyrics
/// SYNC LYRICS: the languages (NIRUDICTATE's "sv" and "en").
const LYRIC_LANGS: [&str; 2] = ["SWEDISH", "ENGLISH"];
const LYRIC_CODES: [&str; 2] = ["sv", "en"];
/// SYNC LYRICS: the lane's own lines laid on the singing, or the lines
/// as heard.
const LYRIC_LINES: [&str; 2] = ["THE LANE'S, AS TYPED", "AS HEARD"];

/// QUANTIZE AUDIO's grid names (`groove::GRIDS`).
const GRID_NAMES: [&str; 6] = ["1/4", "1/8", "1/16", "1/32", "1/8 T", "1/16 T"];

/// Which beat of the bar the first beat found is.
const DOWNBEATS: [&str; 16] = [
    "FIRST BEAT",
    "2ND BEAT",
    "3RD BEAT",
    "4TH BEAT",
    "5TH BEAT",
    "6TH BEAT",
    "7TH BEAT",
    "8TH BEAT",
    "9TH BEAT",
    "10TH BEAT",
    "11TH BEAT",
    "12TH BEAT",
    "13TH BEAT",
    "14TH BEAT",
    "15TH BEAT",
    "16TH BEAT",
];

impl Dialog {
    /// The dialog for `r`, its analysis started (None: no such audio
    /// clip, or a tool without a dialog, done at once into `out`).
    pub fn new(r: Req, ctx: &Ctx, out: &mut Vec<Action>) -> Option<Dialog> {
        // 1.11.0 tempo-from: its own dialog (it reads tracks, not a clip).
        if r.tool == Tool::TempoTrack {
            return tempotrack::open(&r, ctx, out);
        }
        // 1.12.0 bass-follow: a track's tool (it reads tracks, writes one).
        if r.tool == Tool::BassFollow {
            return bassfollow::open(ctx, out);
        }
        // 1.13.0 trigger: a tool of the picked tracks.
        if r.tool == Tool::Trigger {
            return trigger::open(ctx, out);
        }
        // 1.21 stems
        if r.tool == Tool::Stems {
            return stems::open(&r, ctx, out);
        }
        // 1.11.0 quant2: TIMING CHECK is QUANTIZE AUDIO with its report.
        let report = r.tool == Tool::Timing;
        let r = if report {
            Req {
                tool: Tool::Quantize,
                ..r
            }
        } else {
            r
        };
        let (t, c) = ctx.project.find_clip(r.clip)?;
        // 1.10.0 texture: VARISPEED on a MIDI clip (its notes; nothing to
        // read or preview).
        if r.tool == Tool::Varispeed && matches!(c.data, ClipData::Midi { .. }) {
            return Some(Dialog::midi_varispeed(r.clip, &c.name, &t.name, ctx));
        }
        let ClipData::Audio { frames, takes, .. } = &c.data else {
            out.push(Action::Say(format!("{}: an audio clip", r.tool.name())));
            return None;
        };
        let range = r
            .range
            .map(|(a, b)| (a.min(*frames), b.min(*frames)))
            .filter(|(a, b)| b > a)
            .unwrap_or((0, *frames));
        if r.tool == Tool::Instrument {
            out.push(Action::Send(ToEngine::MakeInstrument {
                clip: r.clip,
                from: range.0,
                to: if range.1 >= *frames { 0 } else { range.1 },
            }));
            return None;
        }
        // 1.5.1 align
        let al = match align_kind(r.tool) {
            Some(k) => match super::aligntools::spec(k, t.id, c, range, ctx) {
                Ok(s) => Some(s),
                Err(e) => {
                    out.push(Action::Say(format!("{}: {e}", r.tool.name())));
                    return None;
                }
            },
            None => None,
        };
        let files: Vec<(String, u64)> =
            if r.tool == Tool::BestTake || (r.tool == Tool::Tuning && takes.len() >= 2) {
                takes.iter().map(|k| (k.file.clone(), k.src)).collect()
            } else {
                c.audio()
                    .map(|k| vec![(k.file.clone(), k.src)])
                    .unwrap_or_default()
            };
        if files.is_empty() {
            return None;
        }
        // 1.5.1 vocal: the vocal tools too (they render the piece); 1.5.2 toms.
        if r.tool == Tool::Quantize || r.tool.is_vocal() || r.tool == Tool::Toms {
            let comped = !c.comp.is_empty();
            let looped = matches!(
                &c.data,
                ClipData::Audio {
                    looped: Some(_),
                    ..
                }
            );
            if comped || looped {
                out.push(Action::Say(format!(
                    "{}: {} first (RENDER CLIP)",
                    r.tool.name(),
                    if comped {
                        "flatten the comp"
                    } else {
                        "unloop it"
                    }
                )));
                return None;
            }
        }
        // QUANTIZE AUDIO finds the attacks on the edit group's sum, so
        // every mic gets the same cuts (`groove`).
        let mut files = files;
        let mut partners = 0;
        // 1.10.0 quant: and on the clips selected with it (recorded
        // together: the same start and length), read from their
        // recordings (a warped take is quantized again from it).
        let across = ACROSS.with(|a| std::mem::take(&mut *a.borrow_mut()));
        let mut qclips = Vec::new();
        let mut qnames = Vec::new();
        // 1.12.1: TIMING CHECK reads the takes that play (a quantized
        // clip's warped take), QUANTIZE AUDIO the recordings.
        let read = |x: &Clip| {
            if report {
                crate::warp::played_of(x)
            } else {
                crate::warp::base_of(x)
            }
        };
        let mut played = false;
        if r.tool == Tool::Quantize {
            played |= report && crate::warp::warp_of(c).is_some();
            files = read(c).into_iter().collect();
            qclips.push(c.id);
            qnames.push(t.name.clone());
            let mut cands: Vec<u32> = Vec::new();
            if !ctx.status.groups_off {
                for m in crate::groups::mates(ctx.project, t.id) {
                    if let Some(x) = crate::groups::partner(ctx.project, c, m, false) {
                        cands.push(x.id);
                    }
                }
            }
            cands.extend(across);
            for id in cands {
                let Some((xt, x)) = ctx.project.find_clip(id) else {
                    continue;
                };
                let together = (x.start - c.start).abs() < 1e-9 && clip_frames(x) == *frames;
                if qclips.contains(&id) || !together || !x.comp.is_empty() {
                    continue;
                }
                if let Some(b) = read(x) {
                    played |= report && crate::warp::warp_of(x).is_some();
                    files.push(b);
                    qclips.push(id);
                    qnames.push(xt.name.clone());
                    partners += 1;
                }
            }
        }
        if r.tool == Tool::Toms && !ctx.status.groups_off {
            for m in crate::groups::mates(ctx.project, t.id) {
                if let Some(x) = crate::groups::partner(ctx.project, c, m, false) {
                    if let Some(k) = x.audio() {
                        files.push((k.file.clone(), k.src));
                        partners += 1;
                    }
                }
            }
        }
        let qfiles = if r.tool == Tool::Quantize {
            files.clone()
        } else {
            Vec::new()
        };
        // 1.5.2 drums: the other close mics are read with it.
        let mut drum = None;
        let mut drum_files = Vec::new();
        if r.tool == Tool::Drums {
            match drums::setup(ctx, t, c) {
                Ok((f, st)) => {
                    drum_files = f;
                    drum = Some(st);
                }
                Err(e) => {
                    out.push(Action::Say(e));
                    return None;
                }
            }
        }
        let dir = ctx.dir.to_path_buf();
        let tool = r.tool;
        let prog = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        // 1.5.2 lyrics: the language the words are heard in.
        let lyr_params = (tool == Tool::Lyrics).then(|| params_of(tool, ctx));
        let lang = lyr_params
            .as_ref()
            .map(|p| p[0].value.round().max(0.0) as usize)
            .unwrap_or(0);
        let relisten = (tool == Tool::Lyrics).then(|| (dir.clone(), files.clone(), lang));
        // 1.10.0 texture: FREEZE's moment at the play position.
        let play = texture::play_frame(c, ctx);
        let rx = spawn_load(
            dir,
            files,
            range,
            tool,
            prog.clone(),
            LYRIC_CODES[lang.min(1)],
            al.clone(),
            drum_files,
            play,
        )?;
        let name = if c.name.trim().is_empty() {
            t.name.clone()
        } else {
            c.name.clone()
        };
        let mut params = params_for(tool, ctx, al.as_ref());
        // 1.10.0 texture: a selection is FREEZE's moment (no FROM, GRAB).
        if tool == Tool::Freeze && range != (0, *frames) {
            params.truncate(5);
        }
        // 1.10.0 quant: the SOURCE the track's name suggests, and the
        // GUIDE when more tracks move.
        if tool == Tool::Quantize {
            // 1.11.0 quant2: SOURCE found by its label.
            if let Some(p) = params.iter_mut().find(|p| p.label == quant2::SOURCE) {
                p.set(crate::warp::Source::for_name(&t.name).index() as f32);
            }
            if partners > 0 {
                let mut names = vec!["ALL".to_string()];
                names.extend(qnames);
                params.push(Param::named("GUIDE", names));
            }
        }
        // 1.5.1 tune: the takes it marks.
        if tool == Tool::Tuning && takes.len() >= 2 {
            params.push(Param::choice("TAKES", &TUNE_TAKES, 0));
        }
        // 1.5.2 drums: the project's NIRUDRUMS track, or a new one.
        if let Some(st) = &drum {
            params[0].set(st.piece as f32);
            params[3].set(crate::drumsmidi::Piece::of(st.piece).gap_ms());
            if st.target.is_some() {
                params.push(Param::choice("TO", &drums::TARGETS, 1));
            }
        }
        // 1.5.2 toms: the SOURCE the track's name suggests.
        let mut source = 0;
        if tool == Tool::Toms {
            source = crate::cleanmic::source_for(&t.name);
            let d = crate::cleanmic::Settings::of(source);
            params[0].set(source as f32);
            params[3].set(d.fade_ms);
            params[4].set(d.look_ms);
        }
        let mut d = Dialog {
            tool,
            clip: r.clip,
            name,
            range,
            rx: Some(rx),
            prog,
            data: None,
            err: None,
            params,
            sel: 0,
            hover: None,
            drag: None,
            preview: Preview::None,
            tuned: false,
            view: (0, range.1 - range.0),
            beat_drag: None,
            tracked_near: 0.0,
            partners,
            qclips,
            qfiles,
            guide: 0,
            qhits: None,
            listen: None,
            sends: Vec::new(),
            source,
            al,
            voc: None,
            relisten,
            drum,
            toms: None,
            toms_forced: Vec::new(),
            tex: None,
            tex_preset: 1,
            also: take_also(),
            free: tool == Tool::Beats && take_free(),
            midi: false,
            noise: ctx.project.noise.as_deref().cloned(),
            q2: Default::default(),
            tt: None,
            bf: None,
            tg: None,
            st: None,
        };
        // 1.11.0 quant2
        if tool == Tool::Quantize {
            d.q2_open(ctx, report);
            d.q2.played = played;
        }
        Some(d)
    }

    // 1.10.0 texture
    /// VARISPEED's dialog for a MIDI clip.
    fn midi_varispeed(clip: u32, clip_name: &str, track: &str, ctx: &Ctx) -> Dialog {
        Dialog {
            tool: Tool::Varispeed,
            clip,
            name: if clip_name.trim().is_empty() {
                track.to_string()
            } else {
                clip_name.to_string()
            },
            range: (0, 0),
            rx: None,
            prog: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(1000)),
            data: Some(Loaded {
                feats: Vec::new(),
                mono: Vec::new(),
                tempo: None,
                beats: None,
                pitch: Vec::new(),
                align: None,
                vocal: None,
                heard: None,
                drums: None,
                refs: Vec::new(),
                tex: None,
            }),
            err: None,
            params: params_of(Tool::Varispeed, ctx),
            sel: 0,
            hover: None,
            drag: None,
            preview: Preview::None,
            tuned: true,
            view: (0, 1),
            beat_drag: None,
            tracked_near: 0.0,
            partners: 0,
            qclips: Vec::new(),
            qfiles: Vec::new(),
            guide: 0,
            qhits: None,
            listen: None,
            sends: Vec::new(),
            source: 0,
            al: None,
            voc: None,
            relisten: None,
            drum: None,
            toms: None,
            toms_forced: Vec::new(),
            tex: None,
            tex_preset: 1,
            also: take_also(),
            free: false,
            midi: true,
            noise: None,
            q2: Default::default(),
            tt: None,
            bf: None,
            tg: None,
            st: None,
        }
    }

    /// Still measuring (the frame polls it).
    pub fn busy(&self) -> bool {
        // 1.5.1 vocal; 1.10.0 texture
        // 1.11.0 quant2, tempo-from
        self.rx.is_some()
            || self.vocal_running()
            || self.tex_running()
            || self.q2_busy()
            || self.tt_busy()
            || self.bf_busy()
            || self.tg_busy()
            || self.st_busy()
    }

    /// Take the worker's result: true when the look changed.
    pub fn poll(&mut self, ctx: &Ctx) -> bool {
        let Some(rx) = &self.rx else {
            // 1.5.1 vocal; 1.10.0 texture; 1.11.0 quant2, tempo-from
            return self.vocal_poll()
                | self.tex_poll(ctx)
                | self.q2_poll(ctx)
                | self.tt_poll(ctx)
                | self.bf_poll(ctx)
                | self.tg_poll(ctx)
                | self.st_poll(ctx);
        };
        match rx.try_recv() {
            Ok(Ok(d)) => {
                self.rx = None;
                self.data = Some(d);
                self.tune();
                self.update(ctx);
                true
            }
            Ok(Err(e)) => {
                self.rx = None;
                self.err = Some(e);
                true
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.rx = None;
                self.err = Some("the analysis stopped".into());
                true
            }
        }
    }

    /// Defaults from what was measured (the noise floor, the singing).
    fn tune(&mut self) {
        if self.tuned {
            return;
        }
        self.tuned = true;
        let Some(d) = &self.data else { return };
        let Some(f) = d.feats.first() else { return };
        match self.tool {
            Tool::Strip => {
                let thr = (f.floor() + 12.0).max(f.top() - 45.0).clamp(-70.0, -20.0);
                self.params[0].set(thr.round());
            }
            Tool::Ride => {
                self.params[0].set(at::singing_level(f));
            }
            Tool::Tempo => {
                if let Some((bpm, _)) = d.tempo {
                    self.params[0].set(bpm);
                }
            }
            Tool::Drums => self.drums_tune(), // 1.5.2 drums
            Tool::Beats => {
                if let Some(b) = &d.beats {
                    self.params[0].set(b.bpm as f32);
                    self.tracked_near = self.params[0].value;
                    self.preview = Preview::Beats(b.at.clone());
                }
            }
            _ => {}
        }
    }

    // 1.5.2 toms
    /// CLEAN TOMS' settings.
    fn toms_settings(&self) -> crate::cleanmic::Settings {
        let v = |i: usize| self.params.get(i).map(|p| p.value).unwrap_or(0.0);
        crate::cleanmic::Settings {
            source: v(0).round().max(0.0) as usize,
            sens: v(1),
            floor_db: v(2),
            fade_ms: v(3),
            look_ms: v(4),
        }
    }

    /// CLEAN TOMS' preview: the clip read for the SOURCE (again only when
    /// it changes, which also brings that SOURCE's FADE and LOOKAHEAD),
    /// the hits and the envelope.
    fn update_toms(&mut self) {
        let src = self.params[0].value.round().max(0.0) as usize;
        if src != self.source {
            self.source = src;
            let d = crate::cleanmic::Settings::of(src);
            self.params[3].set(d.fade_ms);
            self.params[4].set(d.look_ms);
        }
        let Some(d) = &self.data else { return };
        let rate = d.feats.first().map(|f| f.rate).unwrap_or(48_000);
        if self.toms.as_ref().map(|l| l.source) != Some(src) {
            self.toms = Some(crate::cleanmic::levels(&d.mono, &d.refs, rate, src));
        }
        let Some(lv) = &self.toms else { return };
        let s = self.toms_settings();
        let found = crate::cleanmic::find(lv, &d.mono, &s, &self.toms_forced);
        let env = crate::cleanmic::envelope(&found, &s, rate, d.mono.len() as u64);
        self.preview = Preview::Toms(env, found);
    }

    /// CLEAN TOMS: candidate `i`'s mark clicked: an open hit closes, a
    /// closed one opens.
    fn toggle_mark(&mut self, i: usize) {
        let Preview::Toms(_, f) = &self.preview else {
            return;
        };
        let Some(c) = f.cands.get(i) else { return };
        let (at, open) = (c.attack, !c.open());
        self.toms_forced.retain(|x| x.0 != at);
        self.toms_forced.push((at, open));
        self.update_toms();
    }

    // 1.10.0 quant (its settings: `quant2::quant`, `quant2::source`)
    /// The markers APPLY renders: (frame of a hit, frame it plays at),
    /// frames of the clip, the hits that stay included (they hold the
    /// sound around the ones that move).
    fn quant_marks(&self) -> Vec<(u64, u64)> {
        match &self.preview {
            Preview::Quant { attacks, moves } => attacks
                .iter()
                .zip(moves)
                .map(|(a, m)| (*a, (*a as i64 + m).max(0) as u64))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn ms_frames(&self, ctx: &Ctx, ms: f32) -> u64 {
        (ms as f64 * ctx.project.sample_rate as f64 / 1000.0)
            .round()
            .max(0.0) as u64
    }

    /// The preview from the settings.
    fn update(&mut self, ctx: &Ctx) {
        // 1.11.0 tempo-from
        if self.tool == Tool::TempoTrack {
            self.tt_update(ctx);
            return;
        }
        // 1.12.0 bass-follow
        if self.tool == Tool::BassFollow {
            self.bf_update(ctx);
            return;
        }
        // 1.13.0 trigger
        if self.tool == Tool::Trigger {
            self.tg_update(ctx);
            return;
        }
        // 1.21 stems: nothing to preview.
        if self.tool == Tool::Stems {
            return;
        }
        // 1.5.1 tune: a new SOURCE brings its tolerance and length.
        if self.tool == Tool::Tuning {
            let src = self.params[0].value.round().max(0.0) as usize;
            if src != self.source {
                self.source = src;
                let def = crate::tuning::Source::of(src).check();
                self.params[1].set(def.cents);
                self.params[2].set(def.min_ms);
            }
        }
        // 1.5.1 vocal
        if self.tool.is_vocal() {
            self.vocal_update();
            return;
        }
        // 1.10.0 texture
        if self.tool.is_texture() {
            self.tex_update(ctx);
            return;
        }
        // 1.10.0 quant: another GUIDE reads its sum.
        // 1.11.0 quant2: rows found by their labels.
        if let (Tool::Quantize, Some(gi), None) = (self.tool, self.qi(quant2::GUIDE), &self.rx) {
            let g = self.params[gi].value.round().max(0.0) as usize;
            if g != self.guide && g <= self.qfiles.len() {
                self.guide = g;
                let files = if g == 0 {
                    self.qfiles.clone()
                } else {
                    vec![self.qfiles[g - 1].clone()]
                };
                self.prog.store(0, std::sync::atomic::Ordering::Relaxed);
                self.data = None;
                self.qhits = None;
                self.preview = Preview::None;
                self.rx = spawn_load(
                    ctx.dir.to_path_buf(),
                    files,
                    self.range,
                    Tool::Quantize,
                    self.prog.clone(),
                    LYRIC_CODES[0],
                    None,
                    Vec::new(),
                    None,
                );
                return;
            }
        }
        // 1.5.2 lyrics: another LANGUAGE hears the take again.
        if self.tool == Tool::Lyrics {
            let lang = self.params[0].value.round().max(0.0) as usize;
            if let Some((dir, files, was)) = &mut self.relisten {
                if *was != lang && self.rx.is_none() {
                    *was = lang;
                    let (dir, files) = (dir.clone(), files.clone());
                    self.prog.store(0, std::sync::atomic::Ordering::Relaxed);
                    self.data = None;
                    self.err = None;
                    self.preview = Preview::None;
                    self.rx = spawn_load(
                        dir,
                        files,
                        self.range,
                        self.tool,
                        self.prog.clone(),
                        LYRIC_CODES[lang.min(1)],
                        None,
                        Vec::new(),
                        None,
                    );
                    return;
                }
            }
        }
        // 1.5.2 drums
        if self.tool == Tool::Drums {
            self.preview = self.drums_preview();
            return;
        }
        // 1.5.2 toms
        if self.tool == Tool::Toms {
            self.update_toms();
            return;
        }
        // 1.11.0 quant2
        if self.tool == Tool::Quantize {
            if self.data.is_some() {
                self.preview = self.q2_preview(ctx);
                if self.listen.is_some() {
                    self.play(ctx);
                }
            }
            return;
        }
        let Some(d) = &self.data else {
            return;
        };
        let Some(f) = d.feats.first() else { return };
        let v = |i: usize| self.params.get(i).map(|p| p.value).unwrap_or(0.0);
        // 1.5.2 lyrics
        if self.tool == Tool::Lyrics {
            self.preview = self.lyric_preview(ctx);
            return;
        }
        self.preview = match self.tool {
            Tool::Strip => Preview::Keep(at::strip(
                f,
                &at::Strip {
                    threshold_db: v(0),
                    min_ms: v(1),
                    pre_ms: v(2),
                    post_ms: v(3),
                },
            )),
            Tool::Slice => {
                let mut cuts = at::transients(f, v(0) / 100.0, v(1));
                // On a zero crossing within a millisecond before.
                let reach = (f.rate as usize / 1000).max(1);
                for c in cuts.iter_mut() {
                    *c = zero_before(&d.mono, *c as usize, reach) as u64;
                }
                cuts.dedup();
                Preview::Cuts(cuts)
            }
            Tool::Breaths => {
                let b = at::breaths(f, v(2) / 100.0);
                let env = at::dips(&[], &b, v(0), self.ms_frames(ctx, v(1)));
                Preview::Env(env, b)
            }
            Tool::Ride => Preview::Env(
                at::ride(
                    f,
                    &at::Ride {
                        target_db: v(0),
                        range_db: v(1),
                        speed_ms: v(2),
                    },
                ),
                Vec::new(),
            ),
            Tool::Toms => Preview::None,
            Tool::BestTake => {
                let keep: Vec<usize> = match &self.preview {
                    Preview::Phrases(p) => p.iter().map(|x| x.pick).collect(),
                    _ => Vec::new(),
                };
                // Stars and the input clip marks of each take count too.
                let info: Vec<crate::model::TakeInfo> = ctx
                    .project
                    .find_clip(self.clip)
                    .map(|(_, c)| {
                        (0..c.takes())
                            .map(|k| crate::taketools::clip_info(c, k))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut ph = crate::taketools::suggest(&d.feats, &info, self.range);
                // Picks the user made stay.
                if keep.len() == ph.len() {
                    for (p, k) in ph.iter_mut().zip(keep) {
                        p.pick = k;
                    }
                }
                Preview::Phrases(ph)
            }
            // 1.10.0 quant (1.11.0: in `quant2::q2_preview`); 1.11.0 tempo-from.
            Tool::Quantize
            | Tool::Timing
            | Tool::TempoTrack
            | Tool::BassFollow
            | Tool::Trigger
            | Tool::Stems => Preview::None,
            Tool::Beats => {
                let near = v(0);
                if (near - self.tracked_near).abs() > 0.05 {
                    self.tracked_near = near;
                    let b = crate::groove::track_beats(f, &d.mono, Some(near as f64));
                    Preview::Beats(b.at)
                } else {
                    match &self.preview {
                        Preview::Beats(b) => Preview::Beats(b.clone()),
                        _ => Preview::Beats(d.beats.clone().map(|b| b.at).unwrap_or_default()),
                    }
                }
            }
            Tool::Tuning => {
                let def = crate::tuning::Source::of(v(0).round().max(0.0) as usize).check();
                let c = crate::tuning::Check {
                    cents: self.params[1].value,
                    min_ms: self.params[2].value,
                    smooth_ms: def.smooth_ms,
                    a4: self.params[3].value,
                };
                Preview::Tune(
                    d.pitch
                        .iter()
                        .map(|p| crate::tuning::check(p, &c))
                        .collect(),
                )
            }
            Tool::Tempo | Tool::Pitch | Tool::Instrument | Tool::Lyrics | Tool::Drums => {
                Preview::None
            }
            // 1.10.0 texture (its preview is in `tex`)
            Tool::RevVerb
            | Tool::TapeStop
            | Tool::TapeStart
            | Tool::Varispeed
            | Tool::Freeze
            | Tool::Lofi => Preview::None,
            // 1.5.1 align
            Tool::Align | Tool::Tighten | Tool::Phase => match (&self.al, &d.align) {
                (Some(s), Some(fd)) => {
                    let ch = v(0).round().max(0.0) as usize;
                    let (strength, max, mode) = match self.tool {
                        Tool::Align => (v(1) / 100.0, v(2), 0.0),
                        Tool::Tighten => (v(2) / 100.0, v(3), v(1)),
                        _ => (1.0, 0.0, v(1)),
                    };
                    Preview::Align(super::aligntools::plan(
                        s,
                        fd,
                        self.clip,
                        self.range,
                        ch,
                        strength as f64,
                        max as f64,
                        mode.round().max(0.0) as usize,
                        ctx,
                    ))
                }
                _ => Preview::None,
            },
            // 1.5.1 vocal (their marks are in `voc`)
            Tool::TameEss
            | Tool::TamePlosives
            | Tool::RemoveClicks
            | Tool::CleanVocal
            | Tool::Denoise
            | Tool::Hum => Preview::None,
        };
        if self.listen.is_some() {
            self.play(ctx);
        }
    }

    // ------------------------------------------------ 1.5.2 lyrics: SYNC

    /// The beats the analysed range spans on the timeline, and the beat
    /// of a frame of it.
    fn range_beats(&self, ctx: &Ctx) -> Option<((f64, f64), f64)> {
        let (_, c) = ctx.project.find_clip(self.clip)?;
        let s0 = ctx.tm.beat_to_sample(c.start) + self.range.0 as f64;
        let b0 = ctx.tm.sample_to_beat(s0);
        let b1 = ctx
            .tm
            .sample_to_beat(s0 + (self.range.1 - self.range.0) as f64);
        Some(((b0, b1), s0))
    }

    /// SYNC LYRICS's result for the settings: the lines and the lane's
    /// lines they take the place of.
    fn lyric_preview(&self, ctx: &Ctx) -> Preview {
        let Some(Some((heard, _))) = self.data.as_ref().map(|d| d.heard.as_ref()) else {
            return Preview::None;
        };
        let Some((beats, _)) = self.range_beats(ctx) else {
            return Preview::None;
        };
        let lane = self.params[1].value.round() < 0.5;
        let lyr = &ctx.project.lyrics;
        if lane {
            let own = crate::lyricsync::lane_lines(lyr, beats);
            if !own.is_empty() {
                let texts: Vec<String> = own.iter().map(|x| x.1.clone()).collect();
                let lines =
                    crate::lyricsync::lines_user(&texts, heard, (0, self.range.1 - self.range.0));
                return Preview::Lyrics(lines, own.iter().map(|x| x.0).collect());
            }
        }
        let inside: Vec<u32> = lyr
            .iter()
            .filter(|l| {
                l.kind == crate::model::LyricKind::Lyric
                    && l.beat >= beats.0 - 1e-9
                    && l.beat < beats.1 - 1e-9
            })
            .map(|l| l.id)
            .collect();
        Preview::Lyrics(crate::lyricsync::lines_heard(heard), inside)
    }

    /// SYNC LYRICS's APPLY: the lane with the lines laid on the take.
    fn lyric_apply(&self, ctx: &Ctx, lines: &[crate::lyricsync::Line], ids: &[u32]) -> Vec<Action> {
        let Some((_, s0)) = self.range_beats(ctx) else {
            return Vec::new();
        };
        if lines.is_empty() {
            return vec![Action::Say(
                "Sync lyrics: no words heard in the take".into(),
            )];
        }
        let tm = ctx.tm;
        let lyrics = crate::lyricsync::lane_after(&ctx.project.lyrics, ids, lines, |f| {
            tm.sample_to_beat(s0 + f as f64)
        });
        vec![
            Action::Op(Op::SetLyrics { lyrics }),
            Action::Say(format!(
                "Sync lyrics: {} {} on the take (drag a word in the LYRICS lane to move it; Ctrl+Z undoes)",
                lines.len(),
                if lines.len() == 1 { "line" } else { "lines" }
            )),
        ]
    }

    // ------------------------------------------- 1.5.1 time: PREVIEW, A/B

    /// What the engine should hear now while the dialog stays open.
    pub fn take_sends(&mut self) -> Vec<Action> {
        let mut out = std::mem::take(&mut self.sends);
        out.extend(self.vocal_sends());
        out.extend(self.tex_sends()); // 1.10.0 texture
        out
    }

    /// The dialog closes: the preview stops and its files go.
    pub fn stop(&mut self) -> Vec<Action> {
        self.st_stop(); // 1.21 stems
        let mut out = self.take_sends();
        let vocal = self.vocal_played() || self.tex_played();
        if let Some(v) = self.voc.as_mut() {
            v.played = false;
        }
        if let Some(v) = self.tex.as_mut() {
            v.played = false;
        }
        let _ = std::fs::remove_file(Self::tex_listen_path());
        if self.listen.take().is_some() || vocal {
            out.push(Action::Send(ToEngine::Audition { path: None }));
        }
        for q in [false, true] {
            let _ = std::fs::remove_file(self.listen_path(q));
            // 1.11.0 tempo-from
            let _ = std::fs::remove_file(self.tt_listen_path(q));
            // 1.12.0 bass-follow
            let _ = std::fs::remove_file(self.bf_listen_path(q));
            // 1.13.0 trigger
            let _ = std::fs::remove_file(self.tg_listen_path(q));
        }
        let _ = std::fs::remove_file(Self::vocal_listen_path());
        out
    }

    fn listen_path(&self, quant: bool) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "nirudaw-listen-{}-{}-{}.wav",
            std::process::id(),
            self.clip,
            if quant { "q" } else { "o" }
        ))
    }

    fn toggle_listen(&mut self, ctx: &Ctx) {
        if self.listen.is_some() {
            self.listen = None;
            self.sends
                .push(Action::Send(ToEngine::Audition { path: None }));
        } else {
            sweep_listen_files();
            self.listen = Some(true);
            self.play(ctx);
        }
    }

    fn flip_ab(&mut self, ctx: &Ctx) {
        self.listen = Some(!self.listen.unwrap_or(false));
        self.play(ctx);
    }

    /// Writes the sound PREVIEW plays (the clip's mono sum, with its
    /// grouped partners, quantized or as it is) and starts it from the
    /// clip's start. Both have the same level (a loud sum is turned down
    /// the same for both).
    fn play(&mut self, ctx: &Ctx) {
        // 1.11.0 tempo-from: the click on the old or the new map.
        if self.tool == Tool::TempoTrack {
            self.tt_play(ctx);
            return;
        }
        // 1.20 free time: the take with a click on the map found (A/B:
        // the map as it is).
        if self.tool == Tool::Beats {
            self.beats_play(ctx);
            return;
        }
        // 1.12.0 bass-follow: the sources with the line, or alone.
        if self.tool == Tool::BassFollow {
            self.bf_play(ctx);
            return;
        }
        // 1.13.0 trigger: the result, or the original.
        if self.tool == Tool::Trigger {
            self.tg_play(ctx);
            return;
        }
        let (Some(d), Some(quant)) = (&self.data, self.listen) else {
            return;
        };
        let mut x = if quant {
            // 1.10.0 quant: rendered as APPLY will (on the guide's sum).
            if !matches!(self.preview, Preview::Quant { .. }) {
                return;
            }
            let a0 = self.range.0;
            let n = d.mono.len() as u64;
            let mut w = crate::warp::Warp {
                file: String::new(),
                base: String::new(),
                off: 0,
                how: self.source().how(),
                span: (0, n),
                marks: self
                    .quant_marks()
                    .iter()
                    .map(|(f, t)| (f.saturating_sub(a0), t.saturating_sub(a0)))
                    .collect(),
                xf: self.quant(ctx).xf,
            };
            let rate = d.feats.first().map(|f| f.rate).unwrap_or(48_000);
            w.tidy((rate as u64 / 100).max(1));
            let plan = crate::warp::plan(&d.mono, rate, &w);
            crate::warp::render(&d.mono, &plan)
        } else {
            d.mono.clone()
        };
        let peak = d.mono.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if peak > 0.9 {
            let g = 0.9 / peak;
            x.iter_mut().for_each(|v| *v *= g);
        }
        let path = self.listen_path(quant);
        let rate = ctx.project.sample_rate.max(8000);
        if crate::engine::media::write_wav_f32(&path, rate, &[&x]).is_ok() {
            self.sends
                .push(Action::Send(ToEngine::Audition { path: Some(path) }));
        }
    }

    // 1.5.1 tune
    /// TUNING CHECK: the takes APPLY marks (indexes of the clip's takes)
    /// with the index of each in `Preview::Tune`.
    fn tune_takes(&self, c: &Clip) -> Vec<(usize, usize)> {
        let all = self.params.get(4).is_some_and(|p| p.value >= 0.5);
        let read = self.data.as_ref().map(|d| d.pitch.len()).unwrap_or(0);
        if read <= 1 {
            return vec![(c.take, 0)];
        }
        if all {
            (0..read).map(|k| (k, k)).collect()
        } else {
            vec![(c.take, c.take.min(read - 1))]
        }
    }

    /// TEMPO FROM PLAYING: the tempo at the first and the last beats.
    fn beats_bpm(&self, ctx: &Ctx, b: &[u64]) -> Option<(f64, f64)> {
        if b.len() < 3 {
            return None;
        }
        let rate = ctx.project.sample_rate.max(1) as f64;
        let q = ctx.tm.count_len(self.clip_start(ctx));
        let bpm = |w: &[u64]| {
            let n = (w.len() - 1) as f64;
            60.0 * q * n / ((w[w.len() - 1] - w[0]) as f64 / rate).max(1e-6)
        };
        let k = b.len().min(5);
        Some((bpm(&b[..k]), bpm(&b[b.len() - k..])))
    }

    fn clip_start(&self, ctx: &Ctx) -> f64 {
        ctx.project
            .find_clip(self.clip)
            .map(|x| x.1.start)
            .unwrap_or(0.0)
    }

    /// TEMPO FROM PLAYING: the ops (one undo step) for beats `b`, and
    /// the seconds everything moved later.
    fn beats_ops(&self, ctx: &Ctx, b: &[u64]) -> Result<(Vec<Op>, f64), String> {
        if b.len() < 2 {
            return Err("Tempo from playing: too few beats".into());
        }
        let rate = ctx.project.sample_rate.max(1) as f64;
        let start = ctx.tm.beat_to_secs(self.clip_start(ctx));
        let times: Vec<f64> = b
            .iter()
            .map(|f| start + (self.range.0 + f) as f64 / rate)
            .collect();
        let at = self.clip_start(ctx);
        let (num, _) = ctx.tm.meter_at(at);
        let q = ctx.tm.count_len(at);
        let down = self.params[1].value.round().max(0.0) as usize;
        let smooth = self.params[2].value as f64 / 100.0;
        // 1.5.1: only the take's span changes (groove/span.rs).
        let times = crate::groove::smoothed(&times, smooth);
        let m = crate::groove::span::span_map(ctx.project, &times, num, q, down, 0.002)?;
        let mut ops = crate::groove::span::span_ops(ctx.project, &m);
        // 1.20 free time: KEEP turns FREE TIME off in the same step, so
        // what is recorded next follows the map (with the click).
        if self.free {
            let mut click = ctx.project.click.clone();
            click.free_time = false;
            ops.push(Op::SetClick { click });
        }
        Ok((ops, m.shift))
    }

    // 1.20 free time
    /// PREVIEW of TEMPO FROM PLAYING: the take (at most two minutes) with
    /// a click on the map APPLY (KEEP) would set, or on the map as it is
    /// (A/B).
    fn beats_play(&mut self, ctx: &Ctx) {
        let (Some(d), Some(new), Preview::Beats(b)) = (&self.data, self.listen, &self.preview)
        else {
            return;
        };
        let rate = ctx.project.sample_rate.max(8000);
        let time = if new {
            let Ok((ops, _)) = self.beats_ops(ctx, b) else {
                return;
            };
            let mut p = ctx.project.clone();
            for op in &ops {
                let _ = crate::ops::apply(&mut p, op);
            }
            p.time
        } else {
            ctx.project.time.clone()
        };
        // After a KEEP that moves everything later (whole bars lead in),
        // the take sounds that much later on the new map.
        let s_old = ctx.tm.beat_to_sample(self.clip_start(ctx)) + self.range.0 as f64;
        let shift = if new {
            self.beats_ops(ctx, b).map(|x| x.1).unwrap_or(0.0)
        } else {
            0.0
        };
        let s0 = (s_old + shift * rate as f64).max(0.0) as u64;
        let n = d.mono.len().min(120 * rate as usize);
        let x = tempotrack::with_click(&d.mono[..n], s0, &time, rate);
        let path = self.listen_path(new);
        if crate::engine::media::write_wav_f32(&path, rate, &[&x]).is_ok() {
            self.sends
                .push(Action::Send(ToEngine::Audition { path: Some(path) }));
        }
    }

    #[cfg(test)]
    fn clone_discarded(&self) -> String {
        match self.discarded().first() {
            Some(Action::Say(s)) => s.clone(),
            _ => String::new(),
        }
    }

    /// CANCEL or Escape: after a FREE TIME take, DISCARD says what stays.
    fn discarded(&self) -> Vec<Action> {
        if self.free {
            vec![Action::Say(
                "FREE TIME: the tempo map was not changed; FREE TIME stays on (RECORD > FREE TIME RECORDING turns it off)"
                    .into(),
            )]
        } else {
            Vec::new()
        }
    }

    /// A line under the preview: what APPLY will do.
    fn summary(&self, ctx: &Ctx) -> String {
        // 1.5.1 vocal
        if self.tool.is_vocal() && self.err.is_none() && self.data.is_some() {
            return self.vocal_summary();
        }
        // 1.10.0 texture
        if self.tool.is_texture() && self.data.is_some() {
            return self.tex_summary(ctx);
        }
        // 1.11.0 tempo-from
        if self.tool == Tool::TempoTrack {
            return self.tt_summary(ctx);
        }
        // 1.12.0 bass-follow
        if self.tool == Tool::BassFollow {
            return self.bf_summary(ctx);
        }
        // 1.13.0 trigger
        if self.tool == Tool::Trigger {
            return self.tg_summary(ctx);
        }
        // 1.21 stems
        if self.tool == Tool::Stems {
            return self.st_summary(ctx);
        }
        let rate = ctx.project.sample_rate.max(1) as f64;
        let secs = |f: u64| f as f64 / rate;
        // 1.5.2 lyrics: its own messages (no NIRUDICTATE, no model).
        if self.tool == Tool::Lyrics {
            if let Some(e) = &self.err {
                return e.clone();
            }
            if self.data.is_none() {
                return "Hearing the words on this machine (NIRUDICTATE) ...".into();
            }
        }
        if let Some(e) = &self.err {
            return format!("Cannot read the audio: {e}");
        }
        if self.data.is_none() {
            return "Listening to the clip ...".into();
        }
        let len = self.range.1 - self.range.0;
        // 1.5.2 lyrics
        if let Preview::Lyrics(lines, ids) = &self.preview {
            let model = self
                .data
                .as_ref()
                .and_then(|d| d.heard.as_ref())
                .map(|h| h.1.clone())
                .unwrap_or_default();
            let words: usize = lines.iter().map(|l| l.words.len()).sum();
            return if lines.is_empty() {
                format!("No words heard ({model}): is it the right LANGUAGE?")
            } else if self.params[1].value.round() < 0.5 && !ids.is_empty() {
                format!(
                    "{} of the lane's lines ({words} words) laid on the singing, heard with {model}",
                    lines.len()
                )
            } else {
                format!(
                    "{} {} heard ({words} words, {model}){}",
                    lines.len(),
                    if lines.len() == 1 { "line" } else { "lines" },
                    if ids.is_empty() {
                        String::new()
                    } else {
                        format!(": they replace {} in the lane", ids.len())
                    }
                )
            };
        }
        match (&self.preview, self.tool) {
            (Preview::Drums(h), _) => self.drums_summary(h), // 1.5.2 drums
            (Preview::Keep(k), _) => {
                let kept: u64 = k.iter().map(|(a, b)| b - a).sum();
                if k.is_empty() {
                    "Everything is below the threshold: nothing would be left".into()
                } else {
                    format!(
                        "{} {} kept, {:.1} s of silence removed",
                        k.len(),
                        if k.len() == 1 { "part" } else { "parts" },
                        secs(len.saturating_sub(kept))
                    )
                }
            }
            (Preview::Cuts(c), _) => format!(
                "{} {} at the attacks: {} clips",
                c.len(),
                if c.len() == 1 { "cut" } else { "cuts" },
                c.len() + 1
            ),
            (Preview::Env(_, b), Tool::Breaths) => {
                if b.is_empty() {
                    "No breaths found (more SENSITIVITY finds more)".into()
                } else {
                    format!(
                        "{} {} lowered by {:.0} dB (gain envelope points you can edit)",
                        b.len(),
                        if b.len() == 1 { "breath" } else { "breaths" },
                        -self.params[0].value
                    )
                }
            }
            (Preview::Env(e, _), _) => {
                let (lo, hi) = e
                    .iter()
                    .fold((0.0f32, 0.0f32), |a, p| (a.0.min(p.1), a.1.max(p.1)));
                format!(
                    "Rides from {lo:+.1} to {hi:+.1} dB toward {:.1} dB ({} envelope points)",
                    self.params[0].value,
                    e.len()
                )
            }
            // 1.5.2 toms
            (Preview::Toms(_, f), _) => {
                let hits = f.hits();
                if hits == 0 {
                    "No hits found (more SENSITIVITY finds more, or click a mark to open it)".into()
                } else {
                    format!(
                        "{} {} kept with their tails, {} bleed {} closed; between hits {:.0} dB (bleed at {:.0} dB). Click a mark to open or close it",
                        hits,
                        if hits == 1 { "hit" } else { "hits" },
                        f.cands.len() - hits,
                        if f.cands.len() - hits == 1 { "hit" } else { "hits" },
                        self.params[2].value,
                        f.floor_db
                    )
                }
            }
            (Preview::Phrases(p), _) => {
                let names: Vec<String> = p
                    .iter()
                    .enumerate()
                    .map(|(i, x)| format!("{} T{}", i + 1, x.pick + 1))
                    .collect();
                if p.is_empty() {
                    "No phrases found".into()
                } else {
                    format!(
                        "A comp of {} {}: {} (click a phrase on another take to swap)",
                        p.len(),
                        if p.len() == 1 { "phrase" } else { "phrases" },
                        names.join(", ")
                    )
                }
            }
            (Preview::Quant { attacks, moves }, _) => {
                let moved: Vec<i64> = moves.iter().copied().filter(|m| *m != 0).collect();
                let most = moved.iter().map(|m| m.unsigned_abs()).max().unwrap_or(0);
                let on = match self.guide {
                    _ if self.partners == 0 => String::new(),
                    0 => format!(" (on the sum of {} tracks)", self.partners + 1),
                    g => format!(
                        " (on {})",
                        self.qi(quant2::GUIDE)
                            .and_then(|i| self.params[i].names.get(g))
                            .cloned()
                            .unwrap_or_default()
                    ),
                };
                let how = match self.source().how() {
                    crate::warp::How::Slice => "sliced before each hit",
                    crate::warp::How::Stretch => "stretched in the sustain",
                };
                if attacks.is_empty() {
                    format!("No hits found{on} (more SENSITIVITY finds more)")
                } else if self.q2.played {
                    // 1.12.1: TIMING CHECK of quantized takes.
                    format!(
                        "{} {}{on} in the quantized takes as they play",
                        attacks.len(),
                        if attacks.len() == 1 { "hit" } else { "hits" },
                    )
                } else {
                    format!(
                        "{} {}{on}: {} move (up to {:.1} ms), {how}{}",
                        attacks.len(),
                        if attacks.len() == 1 { "hit" } else { "hits" },
                        moved.len(),
                        most as f64 * 1000.0 / rate,
                        if self.partners > 0 {
                            ", every track the same"
                        } else {
                            ""
                        }
                    )
                }
            }
            (Preview::Tune(f), _) => {
                let Some((_, c)) = ctx.project.find_clip(self.clip) else {
                    return String::new();
                };
                let ks = self.tune_takes(c);
                let n: usize = ks.iter().filter_map(|(_, i)| f.get(*i)).map(|x| x.stretches.len()).sum();
                let off: f64 = ks
                    .iter()
                    .filter_map(|(_, i)| f.get(*i))
                    .flat_map(|x| &x.stretches)
                    .map(|s| secs(s.b - s.a))
                    .sum();
                let un: f64 = ks
                    .iter()
                    .filter_map(|(_, i)| f.get(*i))
                    .map(|x| x.unchecked)
                    .sum();
                let checked: f64 = ks
                    .iter()
                    .filter_map(|(_, i)| f.get(*i))
                    .map(|x| x.checked)
                    .sum();
                let whose = if ks.len() > 1 {
                    format!(" in {} takes", ks.len())
                } else {
                    String::new()
                };
                let skipped = if un >= 0.5 {
                    format!("; {un:.1} s not checked (chords or noise)")
                } else {
                    String::new()
                };
                if checked < 0.2 {
                    format!("No clear pitch to check{whose}{skipped}")
                } else if n == 0 {
                    format!("In tune{whose}: {checked:.1} s checked, nothing beyond the tolerance{skipped}")
                } else {
                    let first = ks
                        .iter()
                        .filter_map(|(_, i)| f.get(*i))
                        .flat_map(|x| &x.stretches)
                        .next()
                        .map(|s| crate::tuning::label(&s.mark(0.0), ctx.project.sample_rate))
                        .unwrap_or_default();
                    format!(
                        "{n} {} out of tune{whose} ({off:.1} s; first {first}){skipped}: APPLY marks {}",
                        if n == 1 { "stretch" } else { "stretches" },
                        if n == 1 { "it" } else { "them" }
                    )
                }
            }
            (Preview::Beats(b), _) => match self.beats_bpm(ctx, b) {
                None => "Too few beats found (set TEMPO NEAR, or double-click to add beats)".into(),
                Some((a, z)) => format!(
                    "{} beats, {a:.1} to {z:.1} BPM: drag a beat, double-click adds, right-click removes, D double, H half time",
                    b.len()
                ),
            },
            // 1.5.1 align
            (Preview::Align(s), _) => match (&self.al, self.data.as_ref().and_then(|d| d.align.as_ref())) {
                (Some(sp), Some(fd)) => {
                    let st = match self.tool {
                        Tool::Align => self.params[1].value,
                        Tool::Tighten => self.params[2].value,
                        _ => 100.0,
                    } as f64
                        / 100.0;
                    super::aligntools::summary(sp, fd, s, st)
                }
                _ => String::new(),
            },
            (_, Tool::Tempo) => {
                let from = self.params[0].value as f64;
                let beats = secs(len) * from / 60.0;
                let now = ctx.tm.bpm_at(0.0);
                let found = self
                    .data
                    .as_ref()
                    .and_then(|d| d.tempo)
                    .map(|(b, n)| {
                        if n > 0 {
                            format!("found {b:.1} BPM ({n} beats); ")
                        } else {
                            format!("found {b:.1} BPM; ")
                        }
                    })
                    .unwrap_or_default();
                format!(
                    "{found}{beats:.2} beats laid on the tempo map ({:.0} BPM here): a new take",
                    now
                )
            }
            (_, Tool::Pitch) => {
                let st = self.params[0].value + self.params[1].value / 100.0;
                format!(
                    "{} semitones, the length kept: a new take",
                    crate::clipfx::pitch_label(st)
                )
            }
            _ => String::new(),
        }
    }

    // -------------------------------------------------------------- layout

    fn layout(&self, area: R) -> Layout {
        // 1.11.0 quant2, tempo-from: the rows in two columns.
        let two = self.two_columns();
        let w = (area.w - 40.0).clamp(300.0, if two { 1100.0 } else { 820.0 });
        let rows = if two {
            self.params.len().div_ceil(2) as f32
        } else {
            self.params.len() as f32
        };
        let prev_h =
            if self.tool == Tool::BestTake || (self.tool == Tool::Tuning && self.takes() > 1) {
                (self.takes() as f32 * 46.0).clamp(120.0, 300.0)
            } else if matches!(self.tool, Tool::Tempo | Tool::Pitch) || self.midi {
                110.0
            } else if self.tool.is_texture() {
                150.0
            } else if self.tool == Tool::Trigger {
                // 1.13.0 trigger: the waveform and the pads.
                230.0
            } else {
                190.0
            };
        let h = (36.0 + prev_h + 26.0 + rows * 30.0 + 48.0).min(area.h - 20.0);
        let b = R::new(
            (area.x + (area.w - w) / 2.0).round(),
            (area.y + (area.h - h) / 2.0).round(),
            w,
            h,
        );
        let preview = R::new(
            b.x + 14.0,
            b.y + 34.0,
            b.w - 28.0,
            prev_h.min(h - 120.0).max(40.0),
        );
        let summary = R::new(b.x + 14.0, preview.bottom() + 4.0, b.w - 28.0, 20.0);
        let mut prow = Vec::new();
        let y0 = summary.bottom() + 6.0;
        let mut y = y0;
        if two {
            let half = self.params.len().div_ceil(2);
            let cw = (b.w - 28.0 - 24.0) / 2.0;
            for i in 0..self.params.len() {
                let (col, row) = (i / half, i % half);
                prow.push(R::new(
                    b.x + 14.0 + col as f32 * (cw + 24.0),
                    y0 + row as f32 * 30.0,
                    cw,
                    26.0,
                ));
            }
        } else {
            for _ in &self.params {
                prow.push(R::new(b.x + 14.0, y, b.w - 28.0, 26.0));
                y += 30.0;
            }
        }
        let by = b.bottom() - 38.0;
        Layout {
            b,
            preview,
            summary,
            rows: prow,
            apply: R::new(b.right() - 14.0 - 110.0, by, 110.0, 26.0),
            cancel: R::new(b.right() - 14.0 - 110.0 - 10.0 - 96.0, by, 96.0, 26.0),
            listen: R::new(b.x + 14.0, by, 96.0, 26.0),
            ab: R::new(b.x + 14.0 + 104.0, by, 150.0, 26.0),
            // 1.11.0 quant2
            report: R::new(b.x + 14.0 + 262.0, by, 96.0, 26.0),
            save: R::new(b.x + 14.0 + 366.0, by, 130.0, 26.0),
        }
    }

    // 1.11.0 quant2, tempo-from
    fn two_columns(&self) -> bool {
        matches!(
            self.tool,
            Tool::Quantize | Tool::TempoTrack | Tool::BassFollow | Tool::Trigger
        )
    }

    fn takes(&self) -> usize {
        self.data
            .as_ref()
            .map(|d| d.feats.len())
            .unwrap_or(2)
            .max(1)
    }

    /// Row parts: label, minus, bar, plus, value.
    fn row_parts(r: R) -> (R, R, R, R, R) {
        let lw = 120.0;
        let vw = 90.0;
        let label = R::new(r.x, r.y, lw, r.h);
        let minus = R::new(r.x + lw, r.y + 2.0, 24.0, r.h - 4.0);
        let plus = R::new(r.right() - vw - 28.0, r.y + 2.0, 24.0, r.h - 4.0);
        let bar = R::new(
            minus.right() + 8.0,
            r.y,
            (plus.x - 8.0) - (minus.right() + 8.0),
            r.h,
        );
        let value = R::new(r.right() - vw, r.y, vw, r.h);
        (label, minus, bar, plus, value)
    }

    fn hit(&self, area: R, x: f32, y: f32) -> Option<Hit> {
        let l = self.layout(area);
        if l.apply.contains(x, y) {
            return Some(Hit::Apply);
        }
        if l.cancel.contains(x, y) {
            return Some(Hit::Cancel);
        }
        if self.tool == Tool::Quantize && self.data.is_some() {
            if l.listen.contains(x, y) {
                return Some(Hit::Listen);
            }
            if l.ab.contains(x, y) {
                return Some(Hit::Ab);
            }
            // 1.11.0 quant2
            if l.report.contains(x, y) {
                return Some(Hit::Report);
            }
            if l.save.contains(x, y) {
                return Some(Hit::Save);
            }
        }
        // 1.20 free time: TEMPO FROM PLAYING's PREVIEW and A/B.
        if self.tool == Tool::Beats && matches!(self.preview, Preview::Beats(_)) {
            if l.listen.contains(x, y) {
                return Some(Hit::Listen);
            }
            if l.ab.contains(x, y) {
                return Some(Hit::Ab);
            }
        }
        // 1.11.0 tempo-from: its PREVIEW and A/B.
        if self.tool == Tool::TempoTrack && self.tt_found() {
            if l.listen.contains(x, y) {
                return Some(Hit::Listen);
            }
            if l.ab.contains(x, y) {
                return Some(Hit::Ab);
            }
        }
        // 1.12.0 bass-follow: its PREVIEW and A/B.
        if self.tool == Tool::BassFollow && self.bf_ready() {
            if l.listen.contains(x, y) {
                return Some(Hit::Listen);
            }
            if l.ab.contains(x, y) {
                return Some(Hit::Ab);
            }
        }
        // 1.13.0 trigger: PREVIEW, A/B, LEARN and AUTO SPLIT.
        if self.tool == Tool::Trigger {
            if self.tg_ready() && l.listen.contains(x, y) {
                return Some(Hit::Listen);
            }
            if self.tg_ready() && l.ab.contains(x, y) {
                return Some(Hit::Ab);
            }
            if l.report.contains(x, y) {
                return Some(Hit::Report);
            }
            if l.save.contains(x, y) {
                return Some(Hit::Save);
            }
        }
        // 1.10.0 texture: PLAY the preview.
        if self.tool.is_texture() && !self.midi && Self::vocal_play_rect(&l).contains(x, y) {
            return Some(Hit::Play);
        }
        // 1.5.1 vocal
        if self.tool.is_vocal() {
            if Self::vocal_play_rect(&l).contains(x, y) {
                return Some(Hit::Play);
            }
            if l.preview.contains(x, y) {
                return Some(match self.vocal_hit_at(l.preview, x) {
                    Some(i) => Hit::Mark(i),
                    None => Hit::Preview,
                });
            }
        }
        for (i, r) in l.rows.iter().enumerate() {
            if r.contains(x, y) {
                let (_, m, bar, p, _) = Self::row_parts(*r);
                return Some(if m.contains(x, y) {
                    Hit::Minus(i)
                } else if p.contains(x, y) {
                    Hit::Plus(i)
                } else if bar.contains(x, y) {
                    Hit::Bar(i)
                } else {
                    Hit::Row(i)
                });
            }
        }
        if let Preview::Phrases(ph) = &self.preview {
            if l.preview.contains(x, y) {
                let n = self.takes();
                let lane = l.preview.h / n as f32;
                let k = (((y - l.preview.y) / lane) as usize).min(n - 1);
                let f = self.frame_at(l.preview, x);
                if let Some(i) = ph.iter().position(|p| f >= p.start && f < p.end) {
                    return Some(Hit::Cell(i, k));
                }
            }
        }
        // 1.5.2 toms
        if let Preview::Toms(_, f) = &self.preview {
            if l.preview.contains(x, y) {
                let near = f
                    .cands
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (i, (self.x_of(l.preview, c.attack) - x).abs()))
                    .filter(|(_, d)| *d <= 5.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                return Some(match near {
                    Some((i, _)) => Hit::Mark(i),
                    None => Hit::Preview,
                });
            }
        }
        if let Preview::Beats(b) = &self.preview {
            if l.preview.contains(x, y) {
                let near = b
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (i, (self.x_of(l.preview, *f) - x).abs()))
                    .filter(|(_, d)| *d <= 4.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                return Some(match near {
                    Some((i, _)) => Hit::Beat(i),
                    None => Hit::Preview,
                });
            }
        }
        // 1.5.2 drums
        if self.tool == Tool::Drums && l.preview.contains(x, y) {
            if let Some(i) = self.drums_mark_at(l.preview, x) {
                return Some(Hit::Mark(i));
            }
        }
        if l.preview.contains(x, y) {
            return Some(Hit::Preview);
        }
        None
    }

    /// The preview's x of frame `f` of the range (the zoomed view).
    fn x_of(&self, pr: R, f: u64) -> f32 {
        let (a, b) = self.view;
        let w = (b.saturating_sub(a)).max(1) as f64;
        pr.x + ((f as f64 - a as f64) / w) as f32 * pr.w
    }

    /// The frame of the range at the preview's `x`.
    fn frame_at(&self, pr: R, x: f32) -> u64 {
        let (a, b) = self.view;
        let t = ((x - pr.x) / pr.w.max(1.0)).clamp(0.0, 1.0) as f64;
        (a as f64 + t * b.saturating_sub(a) as f64).round() as u64
    }

    /// Zoom the preview around `x` (in: closer) or scroll it.
    fn zoom(&mut self, pr: R, x: f32, closer: bool, scroll: bool) {
        let len = self.range.1 - self.range.0;
        let (a, b) = self.view;
        let w = b.saturating_sub(a).max(1) as f64;
        let (na, nb) = if scroll {
            let d = w * 0.15 * if closer { -1.0 } else { 1.0 };
            let na = (a as f64 + d).clamp(0.0, (len as f64 - w).max(0.0));
            (na, na + w)
        } else {
            let at = self.frame_at(pr, x) as f64;
            let nw = (w * if closer { 0.8 } else { 1.25 })
                .clamp((len as f64 / 400.0).max(480.0).min(len as f64), len as f64);
            let t = (at - a as f64) / w;
            let na = (at - t * nw).clamp(0.0, (len as f64 - nw).max(0.0));
            (na, na + nw)
        };
        self.view = (na.round() as u64, (nb.round() as u64).min(len));
    }

    /// TEMPO FROM PLAYING: a beat added at frame `f` (on the attack near
    /// it), in order.
    fn add_beat(&mut self, f: u64) {
        let rate = self
            .data
            .as_ref()
            .and_then(|d| d.feats.first())
            .map(|x| x.rate)
            .unwrap_or(48_000) as usize;
        let at = self
            .data
            .as_ref()
            .map(|d| {
                crate::groove::attack(&d.mono, f.saturating_sub(rate as u64 / 200), rate / 100)
            })
            .unwrap_or(f);
        if let Preview::Beats(b) = &mut self.preview {
            let i = b.partition_point(|x| *x < at);
            if b.get(i) != Some(&at) {
                b.insert(i, at);
            }
        }
    }

    // -------------------------------------------------------------- events

    /// A key. The dialog takes every key while open; Some(actions) when
    /// it closes (APPLY or Escape).
    pub fn key(&mut self, k: &KeyEvent, ctx: &Ctx) -> Option<Vec<Action>> {
        let n = self.params.len();
        // 1.11.0 quant2: SAVE PRESET...'s name takes every key.
        if self.q2_saving() {
            self.q2_save_key(k);
            return None;
        }
        match k.key {
            Some(Key::Escape) => return Some(self.discarded()),
            Some(Key::Enter) => return self.apply(ctx),
            // 1.5.1 vocal
            _ if self.tool.is_vocal()
                && !k.ctrl
                && !k.alt
                && k.key.is_none()
                && k.text.as_deref() == Some(" ") =>
            {
                self.vocal_play()
            }
            // 1.10.0 texture
            _ if self.tool.is_texture()
                && !k.ctrl
                && !k.alt
                && k.key.is_none()
                && k.text.as_deref() == Some(" ") =>
            {
                self.tex_play()
            }
            Some(Key::Up) if n > 0 => self.sel = (self.sel + n - 1) % n,
            Some(Key::Down) | Some(Key::Tab) if n > 0 => self.sel = (self.sel + 1) % n,
            Some(Key::Left) | Some(Key::Right) if n > 0 => {
                let up = k.key == Some(Key::Right);
                self.nudge(self.sel, up, k.shift, ctx);
            }
            // 1.11.0 quant2: R the report, S SAVE PRESET...
            _ if self.tool == Tool::Quantize
                && !k.ctrl
                && !k.alt
                && matches!(k.text.as_deref(), Some("r" | "R" | "s" | "S")) =>
            {
                if matches!(k.text.as_deref(), Some("r" | "R")) {
                    self.q2.report = !self.q2.report;
                } else {
                    self.q2_save_start();
                }
            }
            // 1.13.0 trigger: L LEARN, N AUTO SPLIT, 1 to 8 a slot.
            _ if self.tool == Tool::Trigger
                && !k.ctrl
                && !k.alt
                && matches!(
                    k.text.as_deref(),
                    Some("l" | "L" | "n" | "N" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8")
                ) =>
            {
                match k.text.as_deref() {
                    Some("l" | "L") => self.tg_learn(ctx),
                    Some("n" | "N") => self.tg_auto(ctx),
                    Some(d) => {
                        let i = d.parse::<usize>().unwrap_or(1) - 1;
                        self.tg_pad(i);
                    }
                    None => {}
                }
            }
            _ if matches!(
                self.tool,
                Tool::Quantize | Tool::TempoTrack | Tool::BassFollow | Tool::Trigger | Tool::Beats
            ) && !k.ctrl
                && !k.alt
                && matches!(k.text.as_deref(), Some(" " | "a" | "A")) =>
            {
                if k.text.as_deref() == Some(" ") {
                    self.toggle_listen(ctx);
                } else {
                    self.flip_ab(ctx);
                }
            }
            _ if self.tool == Tool::Beats
                && !k.ctrl
                && !k.alt
                && matches!(k.text.as_deref(), Some("d" | "D" | "h" | "H")) =>
            {
                if let Preview::Beats(b) = &mut self.preview {
                    *b = if matches!(k.text.as_deref(), Some("d" | "D")) {
                        crate::groove::double(b)
                    } else {
                        crate::groove::half(b, 0)
                    };
                }
            }
            Some(Key::PageUp) | Some(Key::PageDown) if n > 0 => {
                let p = &mut self.params[self.sel];
                let d = (p.max - p.min) / 10.0;
                let v = p.value + if k.key == Some(Key::PageUp) { d } else { -d };
                p.set(v);
                self.update(ctx);
            }
            _ => {}
        }
        None
    }

    fn nudge(&mut self, i: usize, up: bool, fine: bool, ctx: &Ctx) {
        if let Some(p) = self.params.get_mut(i) {
            let d = if fine { p.fine } else { p.step };
            let v = p.value + if up { d } else { -d };
            p.set(v);
            self.update(ctx);
        }
    }

    /// A mouse event over the window area `area`; Some(actions) when it
    /// closes.
    pub fn mouse(&mut self, m: &Mouse, area: R, ctx: &Ctx) -> Option<Vec<Action>> {
        let l = self.layout(area);
        // 1.13.0 trigger: its waveform, pads, LEARN and AUTO SPLIT.
        if self.tool == Tool::Trigger
            && (l.b.contains(m.x, m.y) || !matches!(m.ev, MouseEv::Down { .. }))
            && self.tg_mouse(m, &l, ctx).is_some()
        {
            return None;
        }
        match m.ev {
            // 1.11.0 nav: whole wheel clicks come instead (ui/smooth.rs).
            MouseEv::Smooth { .. } => return None,
            MouseEv::Down { button, double } => {
                if !l.b.contains(m.x, m.y) {
                    // 1.21 stems: not while a split runs (CANCEL stops it).
                    if self.st_busy() {
                        return None;
                    }
                    // A click outside closes it without a change.
                    return Some(Vec::new());
                }
                match self.hit(area, m.x, m.y) {
                    Some(Hit::Apply) => return self.apply(ctx),
                    Some(Hit::Cancel) => return Some(self.discarded()),
                    Some(Hit::Listen) => self.toggle_listen(ctx),
                    Some(Hit::Ab) => self.flip_ab(ctx),
                    // 1.11.0 quant2
                    Some(Hit::Report) => self.q2.report = !self.q2.report,
                    Some(Hit::Save) => self.q2_save_start(),
                    Some(Hit::Minus(i)) => {
                        self.sel = i;
                        self.nudge(i, false, m.mods.shift, ctx);
                    }
                    Some(Hit::Plus(i)) => {
                        self.sel = i;
                        self.nudge(i, true, m.mods.shift, ctx);
                    }
                    Some(Hit::Bar(i)) => {
                        self.sel = i;
                        if double {
                            let p = &mut self.params[i];
                            // (Rows added when the dialog opened keep theirs.)
                            let d = params_of(self.tool, ctx)
                                .get(i)
                                .map(|q| q.value)
                                .unwrap_or(p.value);
                            p.set(d);
                            self.update(ctx);
                        } else if button == 1 {
                            self.drag = Some(i);
                            self.bar_to(i, m.x, area, ctx);
                        }
                    }
                    Some(Hit::Row(i)) => self.sel = i,
                    // 1.5.1 vocal
                    Some(Hit::Mark(i)) if self.tool.is_vocal() => self.vocal_toggle(i),
                    Some(Hit::Play) if self.tool.is_texture() => self.tex_play(),
                    Some(Hit::Play) => self.vocal_play(),
                    Some(Hit::Cell(i, k)) => {
                        if let Preview::Phrases(ph) = &mut self.preview {
                            if let Some(p) = ph.get_mut(i) {
                                p.pick = k;
                            }
                        }
                    }
                    Some(Hit::Beat(i)) => {
                        if button == 3 {
                            if let Preview::Beats(b) = &mut self.preview {
                                if i < b.len() {
                                    b.remove(i);
                                }
                            }
                            self.hover = None;
                        } else if button == 1 {
                            self.beat_drag = Some(i);
                        }
                    }
                    // 1.5.2 drums: a mark skips or keeps, a click between adds.
                    Some(Hit::Mark(i)) if self.tool == Tool::Drums => {
                        if button == 1 || button == 3 {
                            self.drums_toggle(i, ctx);
                        }
                    }
                    Some(Hit::Preview) if button == 1 && self.tool == Tool::Drums => {
                        let f = self.frame_at(l.preview, m.x);
                        self.drums_add(f, ctx);
                    }
                    // 1.5.2 toms
                    Some(Hit::Mark(i)) if self.tool == Tool::Toms => {
                        if button == 1 {
                            self.toggle_mark(i);
                        }
                    }
                    Some(Hit::Mark(_)) => {}
                    Some(Hit::Preview) if double && button == 1 && self.tool == Tool::Beats => {
                        let f = self.frame_at(l.preview, m.x);
                        self.add_beat(f);
                    }
                    Some(Hit::Preview) | None => {}
                }
            }
            MouseEv::Drag => {
                if let Some(i) = self.drag {
                    self.bar_to(i, m.x, area, ctx);
                }
                if let Some(i) = self.beat_drag {
                    let f = self.frame_at(l.preview, m.x);
                    if let Preview::Beats(b) = &mut self.preview {
                        if i < b.len() {
                            // Between its neighbours.
                            let lo = if i > 0 { b[i - 1] + 1 } else { 0 };
                            let hi = b.get(i + 1).map(|x| x - 1).unwrap_or(u64::MAX);
                            b[i] = f.clamp(lo, hi.max(lo));
                        }
                    }
                }
            }
            MouseEv::Up { .. } => {
                self.drag = None;
                self.beat_drag = None;
            }
            MouseEv::Move => self.hover = self.hit(area, m.x, m.y),
            MouseEv::Wheel { dx, dy } => {
                if let Some(Hit::Row(i) | Hit::Bar(i) | Hit::Minus(i) | Hit::Plus(i)) =
                    self.hit(area, m.x, m.y)
                {
                    let d = if dy != 0.0 { dy } else { dx };
                    self.nudge(i, d > 0.0, m.mods.shift, ctx);
                } else if l.preview.contains(m.x, m.y) {
                    let d = if dy != 0.0 { dy } else { dx };
                    self.zoom(l.preview, m.x, d > 0.0, m.mods.shift || dx != 0.0);
                }
            }
            MouseEv::Leave => self.hover = None,
        }
        None
    }

    fn bar_to(&mut self, i: usize, x: f32, area: R, ctx: &Ctx) {
        let l = self.layout(area);
        let Some(r) = l.rows.get(i) else { return };
        let (_, _, bar, _, _) = Self::row_parts(*r);
        let t = ((x - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0);
        let p = &mut self.params[i];
        let v = p.min + t * (p.max - p.min);
        p.set(v);
        self.update(ctx);
    }

    /// What APPLY does (None: nothing to apply yet).
    fn apply(&mut self, ctx: &Ctx) -> Option<Vec<Action>> {
        // 1.5.1 vocal
        if self.tool.is_vocal() {
            return self.data.is_some().then(|| self.vocal_apply());
        }
        // 1.10.0 texture
        if self.tool.is_texture() {
            return self.data.is_some().then(|| self.tex_apply(ctx));
        }
        // 1.11.0 tempo-from
        if self.tool == Tool::TempoTrack {
            return self.tt_apply(ctx);
        }
        // 1.12.0 bass-follow
        if self.tool == Tool::BassFollow {
            return self.bf_apply(ctx);
        }
        // 1.13.0 trigger
        if self.tool == Tool::Trigger {
            return self.tg_apply(ctx);
        }
        // 1.21 stems
        if self.tool == Tool::Stems {
            return self.st_apply(ctx);
        }
        let mut out = Vec::new();
        let Some((t, c)) = ctx.project.find_clip(self.clip) else {
            return Some(out);
        };
        let c = (**c).clone();
        // 1.5.2 lyrics
        if let Preview::Lyrics(lines, ids) = &self.preview {
            let _ = (t, &c);
            return Some(self.lyric_apply(ctx, lines, ids));
        }
        let v = |i: usize| self.params.get(i).map(|p| p.value).unwrap_or(0.0);
        // A part of the clip (PROCESS SELECTION): the engine renders the
        // range only.
        let part = self.range != (0, clip_frames(&c));
        let range_fx = |fx: crate::audioedit::RangeFx| ToEngine::RangeFx {
            clip: self.clip,
            f0: self.range.0,
            f1: self.range.1,
            fx,
        };
        match self.tool {
            Tool::Tempo => {
                out.push(Action::Send(if part {
                    range_fx(crate::audioedit::RangeFx::Stretch { from_bpm: v(0) })
                } else {
                    ToEngine::ClipFx {
                        clip: self.clip,
                        fx: ClipFx::Tempo {
                            from_bpm: v(0),
                            ratio: 1.0,
                        },
                    }
                }));
                return Some(out);
            }
            Tool::Pitch => {
                let st = v(0) + v(1) / 100.0;
                if st.abs() < 0.005 {
                    out.push(Action::Say("Pitch: no change".into()));
                    return Some(out);
                }
                out.push(Action::Send(if part {
                    range_fx(crate::audioedit::RangeFx::Pitch { semitones: st })
                } else {
                    ToEngine::ClipFx {
                        clip: self.clip,
                        fx: ClipFx::Transpose { semitones: st },
                    }
                }));
                return Some(out);
            }
            _ => {}
        }
        // The rest needs the analysis.
        self.data.as_ref()?;
        let a = self.range.0;
        match &self.preview {
            Preview::Keep(k) => {
                let frames = clip_frames(&c);
                let mut keep: Vec<(u64, u64)> = Vec::new();
                if a > 0 {
                    keep.push((0, a));
                }
                keep.extend(k.iter().map(|(x, y)| (x + a, y + a)));
                if self.range.1 < frames {
                    keep.push((self.range.1, frames));
                }
                let mut merged: Vec<(u64, u64)> = Vec::new();
                for (x, y) in keep {
                    match merged.last_mut() {
                        Some(l) if x <= l.1 => l.1 = l.1.max(y),
                        _ => merged.push((x, y)),
                    }
                }
                if merged.len() == 1 && merged[0] == (0, frames) {
                    out.push(Action::Say("Strip silence: nothing to remove".into()));
                    return Some(out);
                }
                let fade = self.ms_frames(ctx, 4.0);
                out.push(replace(
                    t.id,
                    &c,
                    &pieces(&c, &merged, fade, ctx),
                    "Strip silence",
                ));
            }
            Preview::Cuts(cuts) => {
                if cuts.is_empty() {
                    out.push(Action::Say("Slice: no attacks found".into()));
                    return Some(out);
                }
                let frames = clip_frames(&c);
                let mut edges = vec![0u64];
                edges.extend(cuts.iter().map(|x| x + a).filter(|x| *x > 0 && *x < frames));
                edges.push(frames);
                edges.dedup();
                let spans: Vec<(u64, u64)> = edges.windows(2).map(|w| (w[0], w[1])).collect();
                let fade = self.ms_frames(ctx, 1.0);
                out.push(replace(t.id, &c, &pieces(&c, &spans, fade, ctx), "Slice"));
            }
            Preview::Env(env, marks) => {
                if self.tool == Tool::Breaths && marks.is_empty() {
                    out.push(Action::Say("No breaths found".into()));
                    return Some(out);
                }
                let mut n = c.clone();
                if let ClipData::Audio { ext, .. } = &mut n.data {
                    let shifted: Vec<(u64, f32)> = env.iter().map(|p| (p.0 + a, p.1)).collect();
                    ext.env = if self.tool == Tool::Breaths {
                        let b: Vec<(u64, u64)> = marks.iter().map(|m| (m.0 + a, m.1 + a)).collect();
                        at::dips(&ext.env, &b, v(0), self.ms_frames(ctx, v(1)))
                    } else {
                        merge_env(&ext.env, &shifted, self.range)
                    };
                }
                out.push(Action::Op(Op::SetClip { clip: n }));
                out.push(Action::Say(format!(
                    "{}: the gain envelope (Ctrl+Z undoes, edit it in F2)",
                    self.tool.name()
                )));
            }
            // 1.5.2 toms
            Preview::Toms(env, found) => {
                if found.hits() == 0 {
                    out.push(Action::Say("Clean toms: no hits found".into()));
                    return Some(out);
                }
                let old = match &c.data {
                    ClipData::Audio { ext, .. } => ext.env.clone(),
                    _ => Vec::new(),
                };
                let shifted: Vec<(u64, f32)> = env.iter().map(|p| (p.0 + a, p.1)).collect();
                // A selection keeps the rest of the clip as it was.
                let base = if old.is_empty() && part {
                    vec![(0, 0.0)]
                } else {
                    old
                };
                let merged = if part {
                    merge_env(&base, &shifted, self.range)
                } else {
                    shifted
                };
                out.push(Action::Op(Op::SetGainEnv {
                    clip: self.clip,
                    env: merged,
                }));
                out.push(Action::Say(format!(
                    "Clean toms: {} {} kept, the bleed between them down {:.0} dB (the gain envelope: edit it in F2, Ctrl+Z undoes)",
                    found.hits(),
                    if found.hits() == 1 { "hit" } else { "hits" },
                    -self.params[2].value
                )));
            }
            // 1.5.1 tune
            Preview::Tune(found) => {
                let mut n = c.clone();
                let ks = self.tune_takes(&c);
                let mut count = 0;
                for (take, i) in &ks {
                    let Some(f) = found.get(*i) else { continue };
                    let src = match &c.data {
                        ClipData::Audio { takes, .. } => {
                            takes.get(*take).map(|t| t.src).unwrap_or(0)
                        }
                        _ => 0,
                    } as f64;
                    // The range's old marks go; the rest of the take keeps its.
                    let (lo, hi) = (src + self.range.0 as f64, src + self.range.1 as f64);
                    let fresh: Vec<crate::model::TuneMark> =
                        f.stretches.iter().map(|s| s.mark(lo)).collect();
                    count += fresh.len();
                    crate::taketools::set_info(&mut n, *take, |info| {
                        info.tune.retain(|m| m.b <= lo || m.a >= hi);
                        info.tune.extend(fresh);
                        info.tune.sort_by(|x, y| x.a.total_cmp(&y.a));
                    });
                }
                if n == c {
                    out.push(Action::Say(if count == 0 {
                        "Tuning check: in tune, nothing to mark".into()
                    } else {
                        "Tuning check: the marks are already there".into()
                    }));
                    return Some(out);
                }
                out.push(Action::Op(Op::SetClip { clip: n }));
                out.push(Action::Say(if count == 0 {
                    "Tuning check: in tune, the old marks cleared (Ctrl+Z undoes)".into()
                } else {
                    format!(
                        "Tuning check: {count} {} (the clip menu's CLIP MARKS lists them; Ctrl+Z undoes)",
                        if count == 1 { "mark" } else { "marks" }
                    )
                }));
            }
            Preview::Phrases(ph) => {
                if ph.is_empty() {
                    out.push(Action::Say("No phrases found".into()));
                    return Some(out);
                }
                let n = crate::taketools::apply_comp(&c, ph, self.range);
                out.push(Action::Op(Op::SetClip { clip: n }));
                out.push(Action::Say(
                    "The suggested comp plays (Alt+T shows the comp lanes, Ctrl+Z undoes)".into(),
                ));
            }
            // 1.10.0 quant: the engine renders every track from its
            // recording with one plan; one undo step when all are done.
            // 1.11.0 quant2: the job `quantize::apply_found` made (as
            // `nirudaw quantize --apply` makes it).
            Preview::Quant { moves, .. } => {
                // 1.12.1: a TIMING CHECK of quantized takes measured what
                // plays; quantizing again starts from the recordings.
                if self.q2.played {
                    self.sends.push(Action::Say(quant2::PLAYED_APPLY.into()));
                    return None;
                }
                if let Err(why) = self.q2_ready() {
                    self.sends.push(Action::Say(why));
                    return None;
                }
                if moves.iter().all(|m| *m == 0) {
                    out.push(Action::Say("Quantize audio: nothing to move".into()));
                    return Some(out);
                }
                let job = self.q2.job.clone()?;
                out.push(Action::Send(job.message()));
            }
            Preview::Beats(b) => match self.beats_ops(ctx, b) {
                Ok((ops, shift)) => {
                    let (a, z) = self.beats_bpm(ctx, b).unwrap_or((0.0, 0.0));
                    out.push(Action::Op(Op::Batch { ops }));
                    out.push(Action::Say(if self.free {
                        format!(
                            "FREE TIME: the tempo map follows the playing ({a:.1} to {z:.1} BPM) and FREE TIME is off: the click and later takes follow the map (Ctrl+Z undoes)"
                        )
                    } else if shift > 0.0005 {
                        format!(
                            "The tempo map follows the playing ({a:.1} to {z:.1} BPM); everything moved {shift:.2} s later so whole bars lead in (Ctrl+Z undoes)"
                        )
                    } else {
                        format!(
                            "The tempo map follows the playing ({a:.1} to {z:.1} BPM); everything stays where it sounds (Ctrl+Z undoes)"
                        )
                    }));
                }
                Err(why) => {
                    out.push(Action::Say(why));
                    return Some(out);
                }
            },
            // 1.5.1 align
            Preview::Align(s) => {
                if let Some(k) = align_kind(self.tool) {
                    out.extend(super::aligntools::apply(s, k));
                }
            }
            // 1.5.2 lyrics: handled first.
            Preview::Lyrics(..) => {}
            // 1.5.2 drums
            Preview::Drums(h) => match self.drums_ops(ctx, t.id, &c, h) {
                Ok((op, say)) => {
                    out.push(Action::Op(op));
                    out.push(Action::Say(say));
                }
                Err(why) => {
                    out.push(Action::Say(why));
                    return Some(out);
                }
            },
            Preview::None => {}
        }
        out.push(Action::Redraw);
        Some(out)
    }

    // -------------------------------------------------------------- draw

    pub fn draw(&self, c: &mut Canvas, area: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let l = self.layout(area);
        let b = l.b;
        w::on_top(b.grow(4.0));
        c.rrect(b.grow(3.0), 7.0, Rgb::BLACK, 0.5);
        c.rrect(b, 6.0, pal.chassis_hi, 1.0);
        c.rrect_stroke(b, 6.0, pal.edge, 1.0, 1.0);
        // Title.
        w::text_in(
            c,
            R::new(b.x + 14.0, b.y + 8.0, b.w - 200.0, 18.0),
            Face::Sans,
            11.0,
            Align::Left,
            pal.text,
            1.0,
            &if self.free {
                format!("FREE TIME: {}  ·  {}", self.tool.name(), self.name)
            } else {
                format!("{}  ·  {}", self.tool.name(), self.name)
            },
        );
        w::text_in(
            c,
            R::new(b.right() - 194.0, b.y + 8.0, 180.0, 18.0),
            Face::Sans,
            8.5,
            Align::Right,
            pal.label,
            1.0,
            "ENTER APPLIES · ESC CLOSES",
        );
        // Preview.
        let pr = l.preview;
        c.rrect(pr, 3.0, pal.inset, 1.0);
        self.draw_preview(c, pr, ctx);
        c.rrect_stroke(pr, 3.0, pal.edge, 0.8, 1.0);
        let err = self.err.is_some();
        w::text_in(
            c,
            l.summary,
            Face::Sans,
            9.5,
            Align::Left,
            if err { pal.warn } else { pal.label },
            1.0,
            &self.summary(ctx),
        );
        // Settings.
        for (i, (r, p)) in l.rows.iter().zip(&self.params).enumerate() {
            let (lr, mr, br, plr, vr) = Self::row_parts(*r);
            if i == self.sel {
                c.rrect(r.grow(2.0), 3.0, pal.accent, 0.12);
            }
            w::text_in(c, lr, Face::Sans, 9.5, Align::Left, pal.text, 1.0, p.label);
            let hot = |h: Hit| self.hover == Some(h);
            w::button(c, mr, pal, "-", hot(Hit::Minus(i)), false);
            w::button(c, plr, pal, "+", hot(Hit::Plus(i)), false);
            let track = R::new(br.x, br.cy() - 3.0, br.w, 6.0);
            c.rrect(track, 3.0, pal.inset, 1.0);
            c.rrect_stroke(track, 3.0, pal.edge, 0.8, 1.0);
            let fx = br.x + p.frac() * br.w;
            c.rrect(R::new(br.x, track.y, fx - br.x, 6.0), 3.0, pal.accent, 0.75);
            c.circle(fx, br.cy(), 6.0, pal.knob_hi, 1.0);
            c.ring(fx, br.cy(), 6.0, Rgb::BLACK, 0.5, 1.0);
            w::text_in(
                c,
                vr,
                Face::Sans,
                10.0,
                Align::Right,
                pal.accent,
                1.0,
                &p.text(),
            );
        }
        let ready = (self.data.is_some()
            && !matches!(
                self.tool,
                Tool::TempoTrack | Tool::BassFollow | Tool::Trigger | Tool::Stems
            ))
            || matches!(self.tool, Tool::Tempo | Tool::Pitch)
            || self.st_ready()
            || self.tt_found()
            || self.bf_ready()
            || self.tg_ready();
        // 1.10.0 texture
        if self.tool.is_texture() && !self.midi {
            w::button(
                c,
                Self::vocal_play_rect(&l),
                pal,
                "PLAY",
                self.hover == Some(Hit::Play),
                false,
            );
        }
        // 1.5.1 vocal
        if self.tool.is_vocal() {
            let label = if self.vocal_listen_removed() {
                "LISTEN"
            } else {
                "PLAY"
            };
            w::button(
                c,
                Self::vocal_play_rect(&l),
                pal,
                label,
                self.hover == Some(Hit::Play),
                false,
            );
        }
        // 1.20 free time: KEEP and DISCARD after a FREE TIME take.
        w::button(
            c,
            l.cancel,
            pal,
            if self.free { "DISCARD" } else { "CANCEL" },
            self.hover == Some(Hit::Cancel),
            false,
        );
        w::button(
            c,
            l.apply,
            pal,
            if self.free {
                "KEEP"
            } else if self.tool == Tool::Stems {
                self.st_apply_label() // 1.21 stems
            } else {
                "APPLY"
            },
            self.hover == Some(Hit::Apply),
            ready,
        );
        if self.tool == Tool::Beats && matches!(self.preview, Preview::Beats(_)) {
            w::button(
                c,
                l.listen,
                pal,
                if self.listen.is_some() {
                    "STOP"
                } else {
                    "PREVIEW"
                },
                self.hover == Some(Hit::Listen),
                self.listen.is_some(),
            );
            w::button(
                c,
                l.ab,
                pal,
                match self.listen {
                    Some(false) => "A/B: MAP AS IT IS",
                    _ => "A/B: MAP FOUND",
                },
                self.hover == Some(Hit::Ab),
                self.listen == Some(false),
            );
        }
        if self.tool == Tool::Quantize && self.data.is_some() {
            w::button(
                c,
                l.listen,
                pal,
                if self.listen.is_some() {
                    "STOP"
                } else {
                    "PREVIEW"
                },
                self.hover == Some(Hit::Listen),
                self.listen.is_some(),
            );
            w::button(
                c,
                l.ab,
                pal,
                match self.listen {
                    Some(false) => "A/B: ORIGINAL",
                    _ => "A/B: QUANTIZED",
                },
                self.hover == Some(Hit::Ab),
                self.listen == Some(false),
            );
            // 1.11.0 quant2
            w::button(
                c,
                l.report,
                pal,
                "REPORT",
                self.hover == Some(Hit::Report),
                self.q2.report,
            );
            w::button(
                c,
                l.save,
                pal,
                "SAVE PRESET...",
                self.hover == Some(Hit::Save),
                self.q2_saving(),
            );
            self.q2_draw_save(c, l.summary, ctx);
        }
        // 1.11.0 tempo-from
        if self.tool == Tool::TempoTrack {
            self.tt_draw_buttons(c, &l, ctx);
        }
        // 1.12.0 bass-follow
        if self.tool == Tool::BassFollow {
            self.bf_draw_buttons(c, &l, ctx);
        }
        // 1.13.0 trigger
        if self.tool == Tool::Trigger {
            self.tg_draw_buttons(c, &l, ctx);
        }
    }

    fn draw_preview(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(d) = &self.data else {
            let p = self.prog.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
            let bar = R::new(pr.x + pr.w * 0.25, pr.cy() - 3.0, pr.w * 0.5, 6.0);
            if self.err.is_none() {
                c.rrect(bar, 3.0, pal.chassis_lo, 1.0);
                c.rrect(
                    R::new(bar.x, bar.y, bar.w * p.clamp(0.0, 1.0), 6.0),
                    3.0,
                    pal.accent,
                    0.9,
                );
            }
            return;
        };
        // 1.10.0 texture
        if self.tool.is_texture() {
            let _ = d;
            self.tex_draw(c, pr, ctx);
            return;
        }
        // 1.11.0 tempo-from
        if self.tool == Tool::TempoTrack {
            self.tt_draw(c, pr, ctx);
            return;
        }
        // 1.12.0 bass-follow
        if self.tool == Tool::BassFollow {
            self.bf_draw(c, pr, ctx);
            return;
        }
        // 1.13.0 trigger
        if self.tool == Tool::Trigger {
            self.tg_draw(c, pr, ctx);
            return;
        }
        // 1.21 stems
        if self.tool == Tool::Stems {
            self.st_draw(c, pr, ctx);
            return;
        }
        // 1.5.1 align
        if let (Preview::Align(s), Some(sp), Some(fd), Some(f)) =
            (&self.preview, &self.al, &d.align, d.feats.first())
        {
            super::aligntools::draw(c, pr, fd, f, s, sp, self.view, ctx);
            return;
        }
        let len = (self.range.1 - self.range.0).max(1) as f32;
        let _ = len;
        let xf = |f: u64| self.x_of(pr, f);
        let col = pal.accent;
        let lanes = if self.tool == Tool::BestTake || self.tool == Tool::Tuning {
            d.feats.len().max(1)
        } else {
            1
        };
        let lh = pr.h / lanes as f32;
        for (k, f) in d.feats.iter().enumerate().take(lanes) {
            let lr = R::new(pr.x, pr.y + k as f32 * lh, pr.w, lh);
            wave_in(c, lr.shrink(3.0), f, self.view, col, 0.55);
            if lanes > 1 {
                c.text(
                    Face::Sans,
                    8.5,
                    lr.x + 6.0,
                    lr.y + 4.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    &format!("T{}", k + 1),
                );
                if k > 0 {
                    c.rect(R::new(lr.x, lr.y, lr.w, 1.0), pal.edge, 0.8);
                }
            }
        }
        match &self.preview {
            Preview::Keep(k) => {
                // The parts that go are shaded.
                let mut x0 = pr.x;
                for (a, b) in k {
                    let xa = xf(*a);
                    if xa > x0 {
                        c.rect(R::new(x0, pr.y, xa - x0, pr.h), Rgb::BLACK, 0.55);
                    }
                    let xb = xf(*b);
                    c.rect(
                        R::new(xa, pr.bottom() - 4.0, (xb - xa).max(1.0), 3.0),
                        col,
                        0.9,
                    );
                    x0 = xb;
                }
                if x0 < pr.right() {
                    c.rect(R::new(x0, pr.y, pr.right() - x0, pr.h), Rgb::BLACK, 0.55);
                }
                // The threshold on the waveform's scale.
                let thr = self.params[0].value;
                let amp = 10f32.powf(thr / 20.0);
                let half = pr.h / 2.0 - 3.0;
                for y in [pr.cy() - amp * half, pr.cy() + amp * half] {
                    c.line(pr.x, y, pr.right(), y, pal.warn, 0.7, 1.0);
                }
            }
            Preview::Cuts(cuts) => {
                for f in cuts {
                    let x = xf(*f).round() + 0.5;
                    c.line(x, pr.y + 2.0, x, pr.bottom() - 2.0, pal.text, 0.9, 1.0);
                }
            }
            Preview::Env(env, marks) => {
                for (a, b) in marks {
                    c.rect(
                        R::new(xf(*a), pr.y, (xf(*b) - xf(*a)).max(1.0), pr.h),
                        pal.warn,
                        0.18,
                    );
                }
                // dB: +range at the top, -range at the bottom.
                let span = match self.tool {
                    Tool::Ride => self.params[1].value.max(3.0),
                    _ => (-self.params[0].value).max(6.0),
                };
                let y_of = |db: f32| pr.cy() - (db / span).clamp(-1.0, 1.0) * (pr.h / 2.0 - 6.0);
                c.line(pr.x, pr.cy(), pr.right(), pr.cy(), pal.edge, 0.9, 1.0);
                let n = (pr.w as usize).max(2);
                let pts: Vec<(f32, f32)> = (0..=n)
                    .map(|i| {
                        let x = pr.x + i as f32 * pr.w / n as f32;
                        let f = ((i as f32 / n as f32) * len) as u64;
                        (x, y_of(crate::model::env_at(env, f)))
                    })
                    .collect();
                c.polyline(&pts, pal.text, 0.95, 1.5);
            }
            // 1.5.2 toms
            Preview::Toms(env, f) => {
                // Closed (at the floor) is shaded; the envelope on a dB
                // scale (0 dB at the top, FLOOR at the bottom).
                let floor = self.params[2].value.min(-6.0);
                let n = (pr.w as usize).max(2);
                let at = |i: usize| {
                    self.view.0
                        + ((i as f64 / n as f64) * (self.view.1 - self.view.0) as f64) as u64
                };
                let mut run: Option<f32> = None;
                for i in 0..=n {
                    let x = pr.x + i as f32 * pr.w / n as f32;
                    let shut = crate::model::env_at(env, at(i)) <= floor + 0.5;
                    match (shut, run) {
                        (true, None) => run = Some(x),
                        (false, Some(x0)) => {
                            c.rect(R::new(x0, pr.y, x - x0, pr.h), Rgb::BLACK, 0.3);
                            run = None;
                        }
                        _ => {}
                    }
                }
                if let Some(x0) = run {
                    c.rect(R::new(x0, pr.y, pr.right() - x0, pr.h), Rgb::BLACK, 0.3);
                }
                let y_of = |db: f32| pr.y + 4.0 + (db / floor).clamp(0.0, 1.0) * (pr.h - 8.0);
                let pts: Vec<(f32, f32)> = (0..=n)
                    .map(|i| {
                        let x = pr.x + i as f32 * pr.w / n as f32;
                        (x, y_of(crate::model::env_at(env, at(i))))
                    })
                    .collect();
                c.polyline(&pts, pal.text, 0.95, 1.5);
                // The marks: hits bright, bleed dim; one clicked has a dot.
                for (i, m) in f.cands.iter().enumerate() {
                    let x = xf(m.attack).round() + 0.5;
                    if x < pr.x || x > pr.right() {
                        continue;
                    }
                    let hot = self.hover == Some(Hit::Mark(i));
                    let (colr, a) = if m.open() {
                        (col, 1.0)
                    } else {
                        (pal.text, 0.6)
                    };
                    c.line(
                        x,
                        pr.y + 2.0,
                        x,
                        pr.bottom() - 2.0,
                        colr,
                        if hot { 1.0 } else { a * 0.6 },
                        if hot { 2.0 } else { 1.0 },
                    );
                    let tri = [
                        (x - 4.0, pr.y + 1.0),
                        (x + 4.0, pr.y + 1.0),
                        (x, pr.y + 7.0),
                    ];
                    c.polygon(&tri, colr, a);
                    if m.forced.is_some() {
                        c.rrect(R::new(x - 2.5, pr.bottom() - 7.0, 5.0, 5.0), 2.5, colr, a);
                    }
                }
            }
            // 1.5.1 tune
            Preview::Tune(found) => {
                let plays = ctx
                    .project
                    .find_clip(self.clip)
                    .map(|x| x.1.take)
                    .unwrap_or(0);
                let marked: Vec<usize> = ctx
                    .project
                    .find_clip(self.clip)
                    .map(|x| self.tune_takes(x.1).iter().map(|t| t.1).collect())
                    .unwrap_or_default();
                let amber = Rgb(240, 160, 40);
                for (k, f) in found.iter().enumerate().take(lanes) {
                    let lr = R::new(pr.x, pr.y + k as f32 * lh, pr.w, lh);
                    let on = marked.contains(&k);
                    // The pitch around the nearest note: a thin trace,
                    // the tolerance as dotted lines (50 cents at the edges).
                    if let Some(p) = d.pitch.get(k) {
                        let tol = self.params[1].value;
                        let y_of =
                            |c: f32| lr.cy() - (c / 50.0).clamp(-1.0, 1.0) * (lr.h / 2.0 - 4.0);
                        for cy in [y_of(tol), y_of(-tol)] {
                            let mut x = lr.x;
                            while x < lr.right() {
                                c.line(x, cy, (x + 3.0).min(lr.right()), cy, pal.text, 0.45, 1.0);
                                x += 7.0;
                            }
                        }
                        let a4 = self.params[3].value;
                        let mut seg: Vec<(f32, f32)> = Vec::new();
                        let flush = |seg: &mut Vec<(f32, f32)>, c: &mut Canvas| {
                            if seg.len() > 1 {
                                c.polyline(seg, pal.text, if on { 0.8 } else { 0.4 }, 1.0);
                            }
                            seg.clear();
                        };
                        let mut last = 0u64;
                        for r in &p.fwd {
                            if r.at < self.view.0 || r.at > self.view.1 {
                                continue;
                            }
                            if r.hz <= 0.0 || r.at > last + 3 * p.hop {
                                flush(&mut seg, c);
                            }
                            if r.hz > 0.0 {
                                let m = nirutuner::tunings::midi_of(r.hz, a4);
                                seg.push((xf(r.at), y_of((m - m.round()) * 100.0)));
                                last = r.at;
                            }
                        }
                        flush(&mut seg, c);
                    }
                    for st in &f.stretches {
                        let (xa, xb) = (xf(st.a), xf(st.b));
                        if xb < lr.x || xa > lr.right() {
                            continue;
                        }
                        let band = R::new(xa, lr.y + 2.0, (xb - xa).max(2.0), lr.h - 4.0);
                        c.rect(band, amber, if on { 0.2 } else { 0.08 });
                        c.rect(
                            R::new(xa, lr.bottom() - 5.0, (xb - xa).max(2.0), 3.0),
                            amber,
                            if on { 0.95 } else { 0.4 },
                        );
                        let text = format!(
                            "{} {:+.0}",
                            nirutuner::tunings::note_name(st.note),
                            st.cents
                        );
                        if xb - xa > 34.0 {
                            c.text(
                                Face::Sans,
                                8.5,
                                xa + 3.0,
                                lr.y + 4.0,
                                Align::Left,
                                pal.text,
                                if on { 1.0 } else { 0.5 },
                                &text,
                            );
                        }
                    }
                    if lanes > 1 && k == plays {
                        c.text(
                            Face::Sans,
                            8.5,
                            lr.x + 26.0,
                            lr.y + 4.0,
                            Align::Left,
                            pal.accent,
                            1.0,
                            "PLAYS",
                        );
                    }
                }
            }
            // 1.5.2 lyrics: each line's start, its words under it.
            Preview::Lyrics(lines, _) => {
                if let Some(Some((h, _))) = self.data.as_ref().map(|d| d.heard.as_ref()) {
                    for (a, b) in &h.phrases {
                        let (xa, xb) = (xf(*a), xf(*b));
                        c.rect(
                            R::new(xa, pr.bottom() - 4.0, (xb - xa).max(1.0), 3.0),
                            pal.label,
                            0.5,
                        );
                    }
                }
                let mut last_text = f32::MIN;
                for l in lines {
                    let x = xf(l.at);
                    if x < pr.x - 1.0 || x > pr.right() + 1.0 {
                        continue;
                    }
                    c.line(x, pr.y, x, pr.bottom(), col, 0.9, 1.5);
                    if x > last_text + 4.0 {
                        let t: String = l.text.chars().take(40).collect();
                        c.text(
                            Face::Sans,
                            9.0,
                            x + 3.0,
                            pr.y + 3.0,
                            Align::Left,
                            pal.text,
                            1.0,
                            &t,
                        );
                        last_text = x + 6.0 * t.chars().count() as f32;
                    }
                    let words = crate::lyricsync::words_of(&l.text);
                    let mut last_w = f32::MIN;
                    for (k, w) in l.words.iter().enumerate() {
                        let wx = xf(*w);
                        if wx < pr.x || wx > pr.right() {
                            continue;
                        }
                        c.line(wx, pr.bottom() - 18.0, wx, pr.bottom() - 6.0, col, 0.8, 1.0);
                        if let Some(word) = words.get(k) {
                            if wx > last_w + 3.0 {
                                c.text(
                                    Face::Sans,
                                    8.0,
                                    wx + 2.0,
                                    pr.bottom() - 30.0,
                                    Align::Left,
                                    pal.label,
                                    1.0,
                                    word,
                                );
                                last_w = wx + 5.5 * word.chars().count() as f32;
                            }
                        }
                    }
                }
            }
            Preview::Phrases(ph) => {
                for (i, p) in ph.iter().enumerate() {
                    let (xa, xb) = (xf(p.start), xf(p.end));
                    for k in 0..lanes {
                        let r =
                            R::new(xa, pr.y + k as f32 * lh + 2.0, (xb - xa).max(2.0), lh - 4.0);
                        if k == p.pick {
                            c.rrect(r, 3.0, col, 0.22);
                            c.rrect_stroke(r, 3.0, col, 1.0, 1.5);
                        } else if self.hover == Some(Hit::Cell(i, k)) {
                            c.rrect_stroke(r, 3.0, pal.text, 0.6, 1.0);
                        }
                    }
                }
            }
            // 1.11.0 quant2: the report per song instead of the wave.
            Preview::Quant { .. } if self.q2.report => self.q2_draw_report(c, pr, ctx),
            Preview::Quant { attacks, moves } => {
                let a0 = self.range.0 as i64;
                let rel = |f: i64| xf((f - a0).max(0) as u64);
                // The grid lines (where they are far enough apart).
                if let Some((_, clip)) = ctx.project.find_clip(self.clip) {
                    let s0 = ctx.tm.beat_to_sample(clip.start) + a0 as f64;
                    let g = self.quant(ctx).grid;
                    let b0 = ctx.tm.sample_to_beat(s0 + self.view.0 as f64);
                    let b1 = ctx.tm.sample_to_beat(s0 + self.view.1 as f64);
                    let lines = (b1 - b0) / g;
                    if lines > 0.0 && lines < (pr.w / 5.0) as f64 {
                        let mut k = (b0 / g).ceil();
                        while k * g <= b1 {
                            let f = (ctx.tm.beat_to_sample(k * g) - s0).max(0.0) as u64;
                            let x = xf(f).round() + 0.5;
                            let strong = (k * g).fract().abs() < 1e-9;
                            c.line(
                                x,
                                pr.y + 1.0,
                                x,
                                pr.bottom() - 1.0,
                                pal.edge,
                                if strong { 0.9 } else { 0.5 },
                                1.0,
                            );
                            k += 1.0;
                        }
                    }
                }
                // Each hit: where it was (thin; 1.11.0: coloured by how far
                // it is off) and where it goes (bright, joined at the top).
                for (i, (a, m)) in attacks.iter().zip(moves).enumerate() {
                    let x = rel(*a as i64).round() + 0.5;
                    let to = rel(*a as i64 + m).round() + 0.5;
                    if to < pr.x - 20.0 || x > pr.right() + 20.0 {
                        continue;
                    }
                    let e = self.q2.errors.get(i).copied().flatten();
                    let hc = quant2::grade_col(e, pal);
                    c.line(x, pr.y + 18.0, x, pr.bottom() - 8.0, hc, 0.85, 1.0);
                    if *m != 0 {
                        c.line(to, pr.y + 18.0, to, pr.bottom() - 8.0, col, 1.0, 1.5);
                        c.line(x, pr.y + 20.0, to, pr.y + 20.0, col, 0.9, 1.0);
                        c.circle(to, pr.y + 20.0, 2.5, col, 1.0);
                    }
                }
                // 1.11.0 quant2
                self.q2_draw_stats(c, pr, ctx);
            }
            Preview::Beats(b) => {
                let (num, _) = ctx.tm.meter_at(self.clip_start(ctx));
                let num = num.max(1) as usize;
                let down = self.params[1].value.round().max(0.0) as usize;
                for (i, f) in b.iter().enumerate() {
                    let x = xf(*f).round() + 0.5;
                    if x < pr.x || x > pr.right() {
                        continue;
                    }
                    let bar = i >= down && (i - down) % num == 0;
                    let hot = self.hover == Some(Hit::Beat(i)) || self.beat_drag == Some(i);
                    let (a, wd) = match (hot, bar) {
                        (true, _) => (1.0, 2.0),
                        (false, true) => (0.95, 1.5),
                        _ => (0.55, 1.0),
                    };
                    c.line(
                        x,
                        pr.y + 2.0,
                        x,
                        pr.bottom() - 2.0,
                        if bar || hot { col } else { pal.text },
                        a,
                        wd,
                    );
                    if bar {
                        c.text(
                            Face::Sans,
                            8.5,
                            x + 3.0,
                            pr.y + 3.0,
                            Align::Left,
                            col,
                            1.0,
                            &format!("{}", (i - down) / num + 1),
                        );
                    }
                }
            }
            Preview::Drums(h) => self.drums_draw(c, pr, ctx, h), // 1.5.2 drums
            Preview::None | Preview::Align(_) => {
                if self.tool == Tool::Tempo || self.tool == Tool::Pitch {
                    // The waveform is all there is to show.
                }
            }
        }
        // 1.5.1 vocal
        if self.tool.is_vocal() {
            self.vocal_draw(c, pr, ctx);
        }
    }
}

struct Layout {
    b: R,
    preview: R,
    summary: R,
    rows: Vec<R>,
    apply: R,
    cancel: R,
    // 1.5.1 time
    listen: R,
    ab: R,
    // 1.11.0 quant2
    report: R,
    save: R,
}

/// Frames `view` of a clip's waveform from its features in `r`.
fn wave_in(c: &mut Canvas, r: R, f: &at::Feat, view: (u64, u64), col: Rgb, a: f32) {
    let all = f.len();
    if all == 0 || r.w < 2.0 {
        return;
    }
    let k0 = f.at(view.0);
    let k1 = (f.at(view.1.saturating_sub(1)) + 1).clamp(k0 + 1, all);
    let (n, off) = (k1 - k0, k0);
    let cols = (r.w as usize).max(2);
    let mid = r.cy();
    let half = r.h / 2.0;
    let pts: Vec<(f32, f32, f32)> = (0..cols)
        .map(|i| {
            let k0 = i * n / cols;
            let k1 = ((i + 1) * n / cols).max(k0 + 1).min(n);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for k in off + k0..off + k1 {
                lo = lo.min(f.lo[k]);
                hi = hi.max(f.hi[k]);
            }
            let x = r.x + i as f32 + 0.5;
            (
                x,
                mid - hi.clamp(0.0, 1.0) * half - 0.5,
                mid - lo.clamp(-1.0, 0.0) * half + 0.5,
            )
        })
        .collect();
    w::envelope(c, &pts, col, a, 0.8);
}

/// Read and measure frames `a..b` of each (file, src) at its rate.
fn load(
    dir: &std::path::Path,
    files: &[(String, u64)],
    a: u64,
    b: u64,
    tool: Tool,
    prog: &std::sync::atomic::AtomicU32,
    lang: &str,
) -> Result<Loaded, String> {
    use crate::engine::media::Media;
    // 1.5.2 lyrics
    if tool == Tool::Lyrics {
        return load_lyrics(dir, files, a, b, prog, lang);
    }
    let mut feats = Vec::new();
    let mut mono = Vec::new();
    let mut tempo = None;
    // 1.5.1 vocal
    let mut vocal = None;
    if tool == Tool::Quantize || tool == Tool::Beats {
        // One sum of the clip and its grouped partners (the same frames).
        let mut rate = 0;
        let mut sum: Vec<f32> = Vec::new();
        for (file, src) in files {
            let m = Media::open(&dir.join(file))?;
            if rate == 0 {
                rate = m.rate;
            }
            let s = (src + a).min(m.frames);
            let e = (src + b).min(m.frames);
            let k = m.channels.clamp(1, 2);
            if sum.len() < (e - s) as usize {
                sum.resize((e - s) as usize, 0.0);
            }
            for (j, f) in (s..e).enumerate() {
                let v: f32 = (0..k).map(|ch| m.sample(f, ch)).sum::<f32>() / k as f32;
                sum[j] += if v.is_finite() { v } else { 0.0 };
            }
        }
        let mut p = |f: f32| prog.store((f * 1000.0) as u32, std::sync::atomic::Ordering::Relaxed);
        let f = at::analyze(&[sum.clone()], rate.max(1), &mut p);
        let beats = (tool == Tool::Beats).then(|| crate::groove::track_beats(&f, &sum, None));
        return Ok(Loaded {
            feats: vec![f],
            mono: sum,
            tempo: None,
            beats,
            pitch: Vec::new(),
            align: None,
            vocal: None,
            heard: None,
            drums: None,
            refs: Vec::new(),
            tex: None,
        });
    }
    // 1.5.2 toms: the clip (the first file) and the group's other mics.
    if tool == Tool::Toms {
        let mut monos: Vec<Vec<f32>> = Vec::new();
        let mut rate = 0;
        let mut feats = Vec::new();
        for (i, (file, src)) in files.iter().enumerate() {
            let m = Media::open(&dir.join(file))?;
            if rate == 0 {
                rate = m.rate;
            }
            let s = (src + a).min(m.frames);
            let e = (src + b).min(m.frames);
            let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
                .map(|ch| (s..e).map(|f| m.sample(f, ch)).collect())
                .collect();
            if i == 0 {
                let mut p =
                    |f: f32| prog.store((f * 800.0) as u32, std::sync::atomic::Ordering::Relaxed);
                feats.push(at::analyze(&chans, m.rate, &mut p));
            }
            let k = chans.len().max(1) as f32;
            monos.push(
                (0..chans[0].len())
                    .map(|j| {
                        let v = chans.iter().map(|c| c[j]).sum::<f32>() / k;
                        if v.is_finite() {
                            v
                        } else {
                            0.0
                        }
                    })
                    .collect(),
            );
        }
        let mono = if monos.is_empty() {
            Vec::new()
        } else {
            monos.remove(0)
        };
        return Ok(Loaded {
            feats,
            mono,
            tempo: None,
            beats: None,
            pitch: Vec::new(),
            refs: monos,
            align: None,
            vocal: None,
            heard: None,
            drums: None,
            tex: None,
        });
    }
    let n = files.len().max(1) as f32;
    let mut pitch = Vec::new();
    for (i, (file, src)) in files.iter().enumerate() {
        let m = Media::open(&dir.join(file))?;
        let s = (src + a).min(m.frames);
        let e = (src + b).min(m.frames);
        let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
            .map(|ch| (s..e).map(|f| m.sample(f, ch)).collect())
            .collect();
        // 1.5.1 tune: the pitch read takes most of the time.
        let share = if tool == Tool::Tuning { 0.3 } else { 1.0 };
        let mut p = |f: f32| {
            prog.store(
                (((i as f32 + f * share) / n) * 1000.0) as u32,
                std::sync::atomic::Ordering::Relaxed,
            )
        };
        feats.push(at::analyze(&chans, m.rate, &mut p));
        if tool == Tool::Tuning {
            let mut p = |f: f32| {
                prog.store(
                    (((i as f32 + share + f * (1.0 - share)) / n) * 1000.0) as u32,
                    std::sync::atomic::Ordering::Relaxed,
                )
            };
            let k = chans.len().max(1) as f32;
            let rate = m.rate;
            pitch.push(crate::tuning::pitch_of(
                &dir.join(file),
                s,
                e,
                || {
                    Ok((
                        (0..chans[0].len())
                            .map(|j| chans.iter().map(|c| c[j]).sum::<f32>() / k)
                            .collect(),
                        rate,
                    ))
                },
                &mut p,
            )?);
        }
        // 1.5.1 vocal
        if i == 0 && tool.is_vocal() {
            vocal = Some((chans.clone(), m.rate));
        }
        if i == 0 {
            if tool == Tool::Slice {
                let k = chans.len().max(1) as f32;
                mono = (0..chans[0].len())
                    .map(|j| chans.iter().map(|c| c[j]).sum::<f32>() / k)
                    .collect();
            }
            if tool == Tool::Tempo {
                let au = nirusample::audio::Audio::new(m.rate as f32, chans);
                tempo = nirusample::analyze::detect_tempo(&au).map(|t| (t.bpm, t.beats));
            }
        }
    }
    Ok(Loaded {
        feats,
        mono,
        tempo,
        beats: None,
        pitch,
        align: None,
        vocal,
        heard: None,
        drums: None,
        refs: Vec::new(),
        tex: None,
    })
}

// 1.5.2 lyrics
/// The worker that reads (and for SYNC LYRICS hears) the clip; the
/// align tools and DRUMS TO MIDI read their other tracks too.
#[allow(clippy::too_many_arguments)]
fn spawn_load(
    dir: std::path::PathBuf,
    files: Vec<(String, u64)>,
    range: (u64, u64),
    tool: Tool,
    prog: std::sync::Arc<std::sync::atomic::AtomicU32>,
    lang: &'static str,
    al: Option<super::aligntools::Spec>,
    drum_files: Vec<(String, i64)>,
    play: Option<u64>,
) -> Option<mpsc::Receiver<Result<Loaded, String>>> {
    let (tx, rx) = mpsc::channel();
    let (a, b) = range;
    std::thread::Builder::new()
        .name("nirudaw-tools".into())
        .spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &al {
                Some(s) => load_align(&dir, s, &prog),
                // 1.5.2 drums
                None if tool == Tool::Drums => drums::load(&dir, &drum_files, a, b, &prog),
                // 1.10.0 texture
                None if tool.is_texture() => texture::load(&dir, &files, a, b, play, &prog),
                None => load(&dir, &files, a, b, tool, &prog, lang),
            }))
            .unwrap_or_else(|_| Err("the analysis failed".into()));
            let _ = tx.send(res);
        })
        .ok()?;
    Some(rx)
}

// 1.5.2 lyrics
/// SYNC LYRICS's worker: the take's phrases, each heard by NIRUDICTATE
/// on this machine, the words placed on the syllables.
fn load_lyrics(
    dir: &std::path::Path,
    files: &[(String, u64)],
    a: u64,
    b: u64,
    prog: &std::sync::atomic::AtomicU32,
    lang: &str,
) -> Result<Loaded, String> {
    use crate::engine::media::Media;
    use crate::lyricsync as ly;
    use std::sync::atomic::Ordering::Relaxed;
    let exe = ly::program().ok_or(
        "SYNC LYRICS hears the words with NIRUDICTATE, which is not installed \
         (nirux extras install nirudictate)",
    )?;
    let models = ly::models(&exe);
    let model = ly::model_for(&models, lang).cloned().ok_or_else(|| {
        format!(
            "no {} speech model: nirudictate models install {lang}-small",
            if lang == "sv" { "Swedish" } else { "English" }
        )
    })?;
    let (file, src) = files.first().ok_or("no audio")?;
    let m = Media::open(&dir.join(file))?;
    let s = (src + a).min(m.frames);
    let e = (src + b).min(m.frames);
    let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
        .map(|ch| (s..e).map(|f| m.sample(f, ch)).collect())
        .collect();
    let (feat, heard) = ly::hear(&chans, m.rate, &exe, &model.id, &mut |f| {
        prog.store((f * 1000.0) as u32, Relaxed)
    })?;
    Ok(Loaded {
        feats: vec![feat],
        mono: Vec::new(),
        tempo: None,
        beats: None,
        pitch: Vec::new(),
        heard: Some((heard, model.label)),
        align: None,
        vocal: None,
        drums: None,
        refs: Vec::new(),
        tex: None,
    })
}

/// PREVIEW files left by a NIRUDAW that ended with the dialog open
/// (its process is gone) are removed.
fn sweep_listen_files() {
    let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(rest) = name
            .to_str()
            .and_then(|n| n.strip_prefix("nirudaw-listen-"))
        else {
            continue;
        };
        let Some(pid) = rest.split('-').next().and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        if pid != std::process::id() && !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// 1.5.1 align
/// The align tools' worker: the clip and every candidate track.
fn load_align(
    dir: &std::path::Path,
    spec: &super::aligntools::Spec,
    prog: &std::sync::atomic::AtomicU32,
) -> Result<Loaded, String> {
    let (f, mono, found) = super::aligntools::load(dir, spec, prog)?;
    Ok(Loaded {
        feats: vec![f],
        mono,
        tempo: None,
        beats: None,
        align: Some(found),
        pitch: Vec::new(),
        vocal: None,
        heard: None,
        drums: None,
        refs: Vec::new(),
        tex: None,
    })
}

/// The waveform of `f` over `view` in `r` (for `aligntools`).
pub(super) fn wave_lane(c: &mut Canvas, r: R, f: &at::Feat, view: (u64, u64), col: Rgb, a: f32) {
    wave_in(c, r, f, view, col, a);
}

/// The nearest upward or downward zero crossing at or before `at`
/// within `reach` samples (else `at`).
fn zero_before(x: &[f32], at: usize, reach: usize) -> usize {
    if x.is_empty() {
        return at;
    }
    let at = at.min(x.len() - 1);
    for i in (at.saturating_sub(reach)..=at).rev() {
        if i == 0 {
            return 0;
        }
        if (x[i - 1] <= 0.0) != (x[i] <= 0.0) {
            return i;
        }
    }
    at
}

fn clip_frames(c: &Clip) -> u64 {
    match &c.data {
        ClipData::Audio { frames, .. } => *frames,
        _ => 0,
    }
}

/// Clip `c` cut into the frame spans `spans` (in order), each with short
/// fades where it was cut (`fade` frames) and the clip's own fades at its
/// ends.
pub fn pieces(c: &Clip, spans: &[(u64, u64)], fade: u64, ctx: &Ctx) -> Vec<Clip> {
    let tm = ctx.tm;
    let frames = clip_frames(c);
    let s0 = tm.beat_to_sample(c.start);
    let (fi0, fo0) = match &c.data {
        ClipData::Audio {
            fade_in, fade_out, ..
        } => (*fade_in, *fade_out),
        _ => (0, 0),
    };
    let mut out = Vec::new();
    for &(a, b) in spans {
        if b <= a {
            continue;
        }
        let mut n = c.clone();
        if a > 0 {
            let at = tm.sample_to_beat(s0 + a as f64);
            n = crate::ops::split_clip(&n, at, 0, tm).1;
        }
        if b < frames {
            let at = tm.sample_to_beat(s0 + b as f64);
            n = crate::ops::split_clip(&n, at, 0, tm).0;
        }
        n.id = 0;
        if let ClipData::Audio {
            frames: nf,
            fade_in,
            fade_out,
            ..
        } = &mut n.data
        {
            *fade_in = if a == 0 { fi0 } else { fade }.min(*nf / 2);
            *fade_out = if b >= frames { fo0 } else { fade }.min(*nf / 2);
        }
        out.push(n);
    }
    out
}

/// One undo step: clip `c` on track `track` replaced by `parts`.
fn replace(track: u32, c: &Clip, parts: &[Clip], what: &str) -> Action {
    let mut ops = vec![Op::RemoveClips { ids: vec![c.id] }];
    for p in parts {
        ops.push(Op::AddClip {
            track,
            clip: p.clone(),
        });
    }
    let _ = what;
    Action::Op(Op::Batch { ops })
}

/// The envelope `new` over frames `range` of the clip, the old one kept
/// outside it (a point at each edge so nothing jumps).
fn merge_env(old: &[(u64, f32)], new: &[(u64, f32)], range: (u64, u64)) -> Vec<(u64, f32)> {
    use crate::model::env_at;
    let (a, b) = range;
    let mut v: Vec<(u64, f32)> = old.iter().copied().filter(|p| p.0 < a).collect();
    if a > 0 && !old.is_empty() {
        v.push((a.saturating_sub(1), env_at(old, a)));
    }
    v.extend(new.iter().copied().filter(|p| p.0 >= a && p.0 <= b));
    if !old.is_empty() {
        v.push((b + 1, env_at(old, b)));
        v.extend(old.iter().copied().filter(|p| p.0 > b + 1));
    }
    v.sort_by_key(|p| p.0);
    v.dedup_by(|x, y| x.0 == y.0);
    v
}

// ------------------------------------------------------------------ Record
/// An overlap crossfade on a track (where audio clip `clip` starts over
/// an earlier one, as the engine plays it): its picture `r` (not cut to
/// the view), the longest it can be (frames: the whole overlap) and the
/// pixels per frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XSpan {
    pub clip: u32,
    pub r: R,
    pub max: u64,
    pub ppf: f32,
}

/// The overlap crossfades of track `t` (`rect` places a clip; `over`
/// shows one clip's crossfade at another length while it is dragged).
pub fn xfade_spans(
    t: &crate::model::Track,
    rect: impl Fn(&Clip) -> R,
    ctx: &Ctx,
    over: Option<(u32, Option<u64>)>,
) -> Vec<XSpan> {
    let mut v = Vec::new();
    if !ctx.project.xfades {
        return v;
    }
    let audio: Vec<&Clip> = t
        .clips
        .iter()
        .filter(|c| !c.mute && !c.is_midi())
        .map(|c| &**c)
        .collect();
    for (j, b) in audio.iter().enumerate() {
        let rb = rect(b);
        // The latest earlier clip it starts inside (as the engine does).
        let mut best: Option<(R, &Clip)> = None;
        for (i, a) in audio.iter().enumerate() {
            if i == j {
                continue;
            }
            let ra = rect(a);
            if a.start > b.start || (a.start == b.start && i > j) {
                continue;
            }
            if ra.right() <= rb.x + 0.5 || ra.right() >= rb.right() {
                continue;
            }
            if best.is_none_or(|x| x.0.x <= ra.x) {
                best = Some((ra, a));
            }
        }
        let Some((ra, a)) = best else { continue };
        let ClipData::Audio { ext, frames, .. } = &b.data else {
            continue;
        };
        let ppf = rb.w / (*frames).max(1) as f32;
        let tm = ctx.tm;
        let max = (tm.beat_to_sample(crate::model::clip_end(a, tm)) - tm.beat_to_sample(b.start))
            .round()
            .max(1.0) as u64;
        let len = match over {
            Some((id, l)) if id == b.id => l,
            _ => ext.xfade,
        };
        let x0 = rb.x;
        let mut x1 = ra.right();
        if let Some(f) = len {
            x1 = x1.min(rb.x + f as f32 * ppf);
        }
        v.push(XSpan {
            clip: b.id,
            r: R::new(x0, rb.y + 1.0, (x1 - x0).max(0.0), rb.h - 2.0),
            max,
            ppf,
        });
    }
    v
}

/// The crossfades where audio clips overlap on a track (an X over the
/// overlap, as long as the clip's crossfade length).
pub fn draw_xfades(
    c: &mut Canvas,
    t: &crate::model::Track,
    rect: impl Fn(&Clip) -> R,
    tl: R,
    ctx: &Ctx,
    over: Option<(u32, Option<u64>)>,
) {
    for x in xfade_spans(t, rect, ctx, over) {
        let (x0, x1) = (x.r.x.max(tl.x), x.r.right().min(tl.right()));
        if x1 - x0 < 2.0 {
            continue;
        }
        let (y0, y1) = (x.r.y, x.r.bottom());
        c.rect(R::new(x0, y0, x1 - x0, y1 - y0), Rgb::BLACK, 0.25);
        c.line(x0, y0, x1, y1, ctx.pal.text, 0.8, 1.2);
        c.line(x0, y1, x1, y0, ctx.pal.text, 0.8, 1.2);
        // Its end is the handle (drag for the length).
        if x.r.right() <= tl.right() {
            c.rect(
                R::new(x.r.right() - 1.0, y0, 2.0, y1 - y0),
                ctx.pal.text,
                if over.is_some_and(|o| o.0 == x.clip) {
                    0.95
                } else {
                    0.45
                },
            );
        }
    }
}

/// The Record envelope's area in clip rectangle `cr`: its top and height
/// (+12 dB at the top, -24 dB at the bottom, 0 dB a third down).
fn rec_env_area(cr: R) -> (f32, f32) {
    (cr.y + cr.h * 0.3, cr.h * 0.6)
}

/// The y of `db` on the Record envelope.
pub fn rec_env_y(cr: R, db: f32) -> f32 {
    let (top, h) = rec_env_area(cr);
    top + ((12.0 - db.clamp(-24.0, 12.0)) / 36.0) * h
}

/// The dB at y on the Record envelope (to a tenth).
pub fn rec_env_db(cr: R, y: f32) -> f32 {
    let (top, h) = rec_env_area(cr);
    let db = 12.0 - ((y - top) / h.max(1.0)) * 36.0;
    (db.clamp(-24.0, 12.0) * 10.0).round() / 10.0
}

/// The clip frame at x on a Record clip.
pub fn rec_env_frame(cr: R, frames: u64, x: f32) -> u64 {
    (((x - cr.x) / cr.w.max(1.0)).clamp(0.0, 1.0) as f64 * frames as f64).round() as u64
}

/// What is under (x, y) on a Record clip's gain envelope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EnvHit {
    /// A point (its index).
    Point(usize),
    /// The line, at this frame.
    Line(u64),
}

/// The envelope point or line under (x, y) of the clip at `cr` (None:
/// no envelope, or off it).
pub fn rec_env_hit(cr: R, clip: &Clip, x: f32, y: f32) -> Option<EnvHit> {
    let ClipData::Audio { ext, frames, .. } = &clip.data else {
        return None;
    };
    if ext.env.is_empty() || cr.h < 10.0 || !cr.contains(x, y) {
        return None;
    }
    let ppf = cr.w / (*frames).max(1) as f32;
    // The last drawn wins (points are drawn in order).
    for (i, p) in ext.env.iter().enumerate().rev() {
        let px = cr.x + p.0 as f32 * ppf;
        let py = rec_env_y(cr, p.1);
        if (x - px).abs() <= 5.0 && (y - py).abs() <= 5.0 {
            return Some(EnvHit::Point(i));
        }
    }
    let f = rec_env_frame(cr, *frames, x);
    ((y - rec_env_y(cr, ext.env_db(f))).abs() <= 4.0).then_some(EnvHit::Line(f))
}

/// Envelope point `i` of `c` moved to frame `f` (between its neighbours)
/// at `db`.
pub fn env_point_moved(c: &Clip, i: usize, f: u64, db: f32) -> Clip {
    let mut n = c.clone();
    if let ClipData::Audio { ext, frames, .. } = &mut n.data {
        let lo = if i == 0 { 0 } else { ext.env[i - 1].0 + 1 };
        let hi = ext
            .env
            .get(i + 1)
            .map(|p| p.0.saturating_sub(1))
            .unwrap_or(*frames);
        if let Some(p) = ext.env.get_mut(i) {
            *p = (f.clamp(lo, hi.max(lo)), db);
        }
    }
    n
}

/// A point added to `c`'s envelope at frame `f` on the line (its index).
pub fn env_point_added(c: &Clip, f: u64) -> (Clip, usize) {
    let mut n = c.clone();
    let mut at = 0;
    if let ClipData::Audio { ext, .. } = &mut n.data {
        let db = (ext.env_db(f) * 10.0).round() / 10.0;
        at = ext.env.partition_point(|p| p.0 < f);
        if ext.env.get(at).is_none_or(|p| p.0 != f) {
            ext.env.insert(at, (f, db));
        }
    }
    (n, at)
}

/// The gain envelope over a Record clip (a thin line round the middle
/// when the clip has one) with its points when there is room for them.
pub fn draw_env_on_clip(c: &mut Canvas, cr: R, clip: &Clip, tl: R, ctx: &Ctx) {
    let ClipData::Audio { ext, frames, .. } = &clip.data else {
        return;
    };
    if ext.env.is_empty() || cr.w < 4.0 || cr.h < 10.0 {
        return;
    }
    let (x0, x1) = (cr.x.max(tl.x), cr.right().min(tl.right()));
    if x1 - x0 < 2.0 {
        return;
    }
    let n = ((x1 - x0) / 2.0).ceil() as usize;
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let x = x0 + (x1 - x0) * i as f32 / n.max(1) as f32;
            let f = (((x - cr.x) / cr.w) * *frames as f32).max(0.0) as u64;
            (x, rec_env_y(cr, ext.env_db(f)))
        })
        .collect();
    c.polyline(&pts, ctx.pal.text, 0.75, 1.2);
    // The points (drag, Shift+click the line adds one, double-click
    // takes one away) when they do not crowd.
    let ppf = cr.w / (*frames).max(1) as f32;
    if cr.w / (ext.env.len() as f32) < 7.0 || cr.h < 24.0 {
        return;
    }
    for p in &ext.env {
        let px = cr.x + p.0 as f32 * ppf;
        if px < x0 - 3.0 || px > x1 + 3.0 {
            continue;
        }
        let py = rec_env_y(cr, p.1);
        let r = R::new((px - 2.5).round(), (py - 2.5).round(), 5.0, 5.0);
        c.rect(r, Rgb::BLACK, 0.6);
        c.rect(r.shrink(1.0), ctx.pal.text, 0.95);
    }
}

// 1.5.1 vocal
// ------------------------------------------------------------------ vocal tools

/// The vocal tools' state in the dialog: the audio of the range, the hits
/// the last run found and the hits skipped. A change of a setting runs
/// the tool again on a worker thread (one at a time; a change while it
/// runs starts the next run when it is done).
pub(crate) struct Voc {
    chans: std::sync::Arc<Vec<Vec<f32>>>,
    rate: u32,
    hits: Vec<crate::vocal::Hit>,
    skip: Vec<(crate::vocal::Kind, u64)>,
    /// The audio with the tool applied (the last run).
    out: Option<std::sync::Arc<Vec<Vec<f32>>>>,
    rx: Option<mpsc::Receiver<crate::vocal::Done>>,
    /// What the last run (or the one running) was asked.
    asked: Option<crate::vocal::VocalFx>,
    dirty: bool,
    /// PLAY pressed while a run was going: play when it is in.
    want_play: bool,
    played: bool,
    /// EVEN OUT VOCALS' target in CLEAN VOCAL (the singing level).
    target: f32,
    sends: Vec<Action>,
    // 1.10.0 denoise
    /// What DENOISE and REMOVE HUM measured (the last run).
    denoise: Option<crate::denoise::Report>,
    hum: Option<crate::dehum::Found>,
}

/// The vocal tools' OFF / ON switches.
const OFF_ON: [&str; 2] = ["OFF", "ON"];

// 1.10.0 denoise
/// DENOISE's NOISE FROM choice.
const NOISE_FROM: [&str; 2] = ["QUIETEST PART", "LEARNED"];
/// REMOVE HUM's MAINS choice.
const MAINS: [&str; 3] = ["50 HZ", "60 HZ", "AUTO"];

/// The longest stretch PLAY plays (seconds; the zoomed view from its start).
const PLAY_MAX_S: f64 = 30.0;

impl Tool {
    /// A vocal tool (1.5.1): renders a new take, marks every hit.
    pub fn is_vocal(self) -> bool {
        matches!(
            self,
            Tool::TameEss
                | Tool::TamePlosives
                | Tool::RemoveClicks
                | Tool::CleanVocal
                | Tool::Denoise
                | Tool::Hum
        )
    }
}

/// The settings of the vocal tools (the last one is LISTEN).
fn vocal_params(t: Tool) -> Vec<Param> {
    let e = crate::vocal::Esses::default();
    let listen = Param::choice("LISTEN", &["ALL", "REMOVED"], 0);
    match t {
        Tool::TameEss => vec![
            Param::new("FREQUENCY", "Hz", 2000.0, 12000.0, e.freq).steps(100.0, 10.0, 0),
            Param::new("THRESHOLD", "dB", -60.0, 0.0, e.thr).steps(1.0, 0.5, 1),
            Param::new("RANGE", "dB", 0.0, 20.0, e.range).steps(0.5, 0.1, 1),
            listen,
        ],
        Tool::TamePlosives => vec![Param::new("AMOUNT", "%", 0.0, 100.0, 60.0), listen],
        Tool::RemoveClicks => vec![Param::new("AMOUNT", "%", 1.0, 100.0, 50.0), listen],
        // 1.10.0 denoise
        Tool::Denoise => {
            use crate::denoise as dn;
            vec![
                Param::choice("NOISE FROM", &NOISE_FROM, 0),
                Param::new(
                    "AMOUNT",
                    "dB",
                    dn::AMOUNT_MIN,
                    dn::AMOUNT_MAX,
                    dn::AMOUNT_DEFAULT,
                )
                .steps(1.0, 0.5, 1),
                Param::new("SMOOTHING", "%", 0.0, 100.0, 50.0),
                listen,
            ]
        }
        Tool::Hum => {
            let d = crate::dehum::Settings::default();
            vec![
                Param::choice("MAINS", &MAINS, 0),
                Param::new(
                    "HARMONICS",
                    "",
                    1.0,
                    crate::dehum::MAX_HARMONICS as f32,
                    d.harmonics as f32,
                ),
                Param::choice("BUZZ", &OFF_ON, 0),
                Param::new("AMOUNT", "%", 0.0, 100.0, 100.0),
                listen,
            ]
        }
        _ => vec![
            Param::choice("CLICKS", &OFF_ON, 1),
            Param::choice("PLOSIVES", &OFF_ON, 1),
            Param::choice("BREATHS", &OFF_ON, 1),
            Param::choice("ESSES", &OFF_ON, 1),
            Param::choice("EVEN OUT", &OFF_ON, 1),
            listen,
        ],
    }
}

impl Dialog {
    /// The vocal tool the settings ask for (the skips included).
    fn vocal_fx(&self) -> crate::vocal::VocalFx {
        use crate::vocal::*;
        let v = |i: usize| self.params.get(i).map(|p| p.value).unwrap_or(0.0);
        let on = |i: usize| v(i) >= 0.5;
        let skip = self
            .voc
            .as_ref()
            .map(|s| s.skip.clone())
            .unwrap_or_default();
        match self.tool {
            Tool::TameEss => VocalFx {
                esses: Some(Esses {
                    freq: v(0),
                    thr: v(1),
                    range: v(2),
                }),
                skip,
                ..Default::default()
            },
            Tool::TamePlosives => VocalFx {
                plosives: Some(v(0)),
                skip,
                ..Default::default()
            },
            Tool::RemoveClicks => VocalFx {
                clicks: Some(v(0)),
                skip,
                ..Default::default()
            },
            // 1.10.0 denoise
            Tool::Denoise => VocalFx {
                denoise: Some(crate::denoise::Settings {
                    amount_db: v(1),
                    smooth: v(2) / 100.0,
                    profile: if on(0) { self.noise.clone() } else { None },
                }),
                ..Default::default()
            },
            Tool::Hum => VocalFx {
                hum: Some(crate::dehum::Settings {
                    mains: match v(0).round() as usize {
                        1 => crate::dehum::Mains::Sixty,
                        2 => crate::dehum::Mains::Auto,
                        _ => crate::dehum::Mains::Fifty,
                    },
                    harmonics: v(1).round().max(1.0) as usize,
                    buzz: on(2),
                    amount: v(3) / 100.0,
                }),
                ..Default::default()
            },
            _ => {
                let target = self.voc.as_ref().map(|s| s.target).unwrap_or(-18.0);
                VocalFx {
                    clicks: on(0).then_some(50.0),
                    plosives: on(1).then_some(60.0),
                    breaths: on(2).then_some(Breaths {
                        db: -10.0,
                        ramp_ms: 15.0,
                        sens: 0.5,
                    }),
                    esses: on(3).then(Esses::default),
                    level: on(4).then_some(Level {
                        target_db: target,
                        range_db: 6.0,
                        speed_ms: 300.0,
                    }),
                    skip,
                    ..Default::default()
                }
            }
        }
    }

    /// LISTEN set to what is removed.
    fn vocal_listen_removed(&self) -> bool {
        self.params.last().is_some_and(|p| p.value >= 0.5)
    }

    /// The settings changed (or the analysis is in): run the tool again
    /// unless it was just asked the same.
    fn vocal_update(&mut self) {
        if self.voc.is_none() {
            let Some(d) = self.data.as_mut() else { return };
            let Some((chans, rate)) = d.vocal.take() else {
                return;
            };
            let target = d.feats.first().map(at::singing_level).unwrap_or(-18.0);
            self.voc = Some(Voc {
                chans: std::sync::Arc::new(chans),
                rate,
                hits: Vec::new(),
                skip: Vec::new(),
                out: None,
                rx: None,
                asked: None,
                dirty: false,
                want_play: false,
                played: false,
                target,
                sends: Vec::new(),
                denoise: None,
                hum: None,
            });
        }
        let fx = self.vocal_fx();
        let Some(s) = self.voc.as_mut() else { return };
        if s.asked.as_ref() == Some(&fx) {
            return;
        }
        if s.rx.is_some() {
            s.dirty = true;
            return;
        }
        s.dirty = false;
        s.asked = Some(fx.clone());
        let (tx, rx) = mpsc::channel();
        let (chans, rate) = (s.chans.clone(), s.rate);
        let ok = std::thread::Builder::new()
            .name("nirudaw-vocal-preview".into())
            .spawn(move || {
                let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::vocal::run(&chans, rate, &fx, &mut |_| {})
                }))
                .unwrap_or_default();
                let _ = tx.send(done);
            })
            .is_ok();
        if ok {
            s.rx = Some(rx);
        }
    }

    /// The worker's run in: true when the look changed.
    fn vocal_poll(&mut self) -> bool {
        let Some(s) = self.voc.as_mut() else {
            return false;
        };
        let Some(rx) = &s.rx else { return false };
        match rx.try_recv() {
            Ok(d) => {
                s.rx = None;
                s.hits = d.hits;
                s.out = Some(std::sync::Arc::new(d.chans));
                s.denoise = d.denoise;
                s.hum = d.hum;
                let again = s.dirty;
                let play = std::mem::take(&mut s.want_play);
                if again {
                    self.vocal_update();
                }
                if play && !again {
                    self.vocal_play();
                } else if play {
                    if let Some(s) = self.voc.as_mut() {
                        s.want_play = true;
                    }
                }
                true
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => {
                s.rx = None;
                true
            }
        }
    }

    fn vocal_running(&self) -> bool {
        self.voc.as_ref().is_some_and(|s| s.rx.is_some())
    }

    /// Hit `i` skipped or taken again.
    fn vocal_toggle(&mut self, i: usize) {
        let Some(s) = self.voc.as_mut() else { return };
        let Some(h) = s.hits.get_mut(i) else { return };
        // 1.10.0 denoise: the noise stretch is shown, not skipped.
        if h.kind == crate::vocal::Kind::Noise {
            return;
        }
        h.skip = !h.skip;
        let key = (h.kind, h.start);
        if h.skip {
            s.skip.push(key);
        } else {
            s.skip.retain(|k| *k != key);
        }
        self.vocal_update();
    }

    /// PLAY: the zoomed view (at most 30 s from its start) as it will
    /// sound, or only what is removed (LISTEN), through the engine.
    fn vocal_play(&mut self) {
        let removed = self.vocal_listen_removed();
        let view = self.view;
        let Some(s) = self.voc.as_mut() else { return };
        if s.rx.is_some() || s.out.is_none() {
            s.want_play = true;
            return;
        }
        let Some(out) = s.out.clone() else { return };
        let n = s.chans.first().map(|c| c.len()).unwrap_or(0);
        let a = (view.0 as usize).min(n);
        let b = (view.1 as usize)
            .min(n)
            .min(a + (PLAY_MAX_S * s.rate as f64) as usize);
        if b <= a {
            return;
        }
        let part: Vec<Vec<f32>> = s
            .chans
            .iter()
            .zip(out.iter())
            .map(|(o, y)| {
                (a..b)
                    .map(|m| if removed { o[m] - y[m] } else { y[m] })
                    .collect()
            })
            .collect();
        let path = Self::vocal_listen_path();
        let refs: Vec<&[f32]> = part.iter().map(|c| c.as_slice()).collect();
        if crate::engine::media::write_wav_f32(&path, s.rate, &refs).is_ok() {
            s.played = true;
            s.sends
                .push(Action::Send(ToEngine::Audition { path: Some(path) }));
            s.sends.push(Action::Say(if removed {
                "Playing only what the tool removes".into()
            } else {
                "Playing the result".into()
            }));
        }
    }

    /// The vocal tools' actions to send now without closing (PLAY).
    fn vocal_sends(&mut self) -> Vec<Action> {
        self.voc
            .as_mut()
            .map(|s| std::mem::take(&mut s.sends))
            .unwrap_or_default()
    }

    /// Whether the vocal tools' PLAY was used (stopped on close).
    fn vocal_played(&self) -> bool {
        self.voc.as_ref().is_some_and(|s| s.played)
    }

    /// The vocal tools' preview file.
    fn vocal_listen_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("nirudaw-listen-{}-vocal.wav", std::process::id()))
    }

    /// The PLAY button (left of CANCEL).
    fn vocal_play_rect(l: &Layout) -> R {
        R::new(l.cancel.x - 10.0 - 96.0, l.cancel.y, 96.0, l.cancel.h)
    }

    /// The hit under x in the preview (within 4 px of its mark).
    fn vocal_hit_at(&self, pr: R, x: f32) -> Option<usize> {
        let s = self.voc.as_ref()?;
        s.hits
            .iter()
            .enumerate()
            .filter_map(|(i, h)| {
                let (xa, xb) = (self.x_of(pr, h.start), self.x_of(pr, h.end));
                let d = if x < xa {
                    xa - x
                } else if x > xb {
                    x - xb
                } else {
                    0.0
                };
                (d <= 4.0).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// APPLY: the engine renders the tool into a new take.
    fn vocal_apply(&self) -> Vec<Action> {
        let fx = self.vocal_fx();
        if fx.is_empty() {
            return vec![Action::Say(format!(
                "{}: every step is off",
                self.tool.name()
            ))];
        }
        let mut out = Vec::new();
        if self.vocal_played() {
            out.push(Action::Send(ToEngine::Audition { path: None }));
        }
        out.push(Action::Send(ToEngine::VocalFx {
            clip: self.clip,
            f0: self.range.0,
            f1: self.range.1,
            fx: Box::new(fx),
        }));
        out
    }

    /// The summary line of a vocal tool.
    fn vocal_summary(&self) -> String {
        let Some(s) = &self.voc else {
            return "Reading the audio ...".into();
        };
        // 1.10.0 denoise
        if self.tool == Tool::Denoise || self.tool == Tool::Hum {
            return self.clean_summary(s);
        }
        if s.out.is_none() {
            return "Finding the hits ...".into();
        }
        let mut by: Vec<(crate::vocal::Kind, usize, usize, f32)> = Vec::new();
        for h in &s.hits {
            match by.iter_mut().find(|b| b.0 == h.kind) {
                Some(b) => {
                    b.1 += 1;
                    b.2 += h.skip as usize;
                    if h.kind != crate::vocal::Kind::Click {
                        b.3 = b.3.max(h.db);
                    }
                }
                None => by.push((
                    h.kind,
                    1,
                    h.skip as usize,
                    if h.kind == crate::vocal::Kind::Click {
                        0.0
                    } else {
                        h.db
                    },
                )),
            }
        }
        let what = if by.is_empty() {
            "Nothing found with these settings".to_string()
        } else {
            by.iter()
                .map(|(k, n, sk, db)| {
                    let mut t = format!("{n} {}{}", k.name(), if *n == 1 { "" } else { "s" });
                    if *db > 0.05 {
                        t += &format!(" (up to {db:.1} dB)");
                    }
                    if *sk > 0 {
                        t += &format!(", {sk} skipped");
                    }
                    t
                })
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let busy = if self.vocal_running() {
            " · updating"
        } else {
            ""
        };
        format!("{what}{busy} · click a mark to skip it · SPACE plays · a new take")
    }

    // 1.10.0 denoise
    /// The summary line of DENOISE and REMOVE HUM: what was measured.
    fn clean_summary(&self, s: &Voc) -> String {
        let busy = if self.vocal_running() {
            " · updating"
        } else {
            ""
        };
        let tail = format!("{busy} · SPACE plays · a new take");
        if s.out.is_none() {
            return if self.tool == Tool::Hum {
                "Measuring the hum ...".into()
            } else {
                "Learning the noise ...".into()
            };
        }
        let at = |f: u64| {
            let t = f as f64 / s.rate.max(1) as f64;
            format!("{}:{:04.1}", (t / 60.0).floor() as u64, t % 60.0)
        };
        if self.tool == Tool::Denoise {
            let Some(r) = &s.denoise else {
                return format!("Nothing to learn the noise from (silent){tail}");
            };
            let want_learned = self.params.first().is_some_and(|p| p.value >= 0.5);
            let from = match (&self.noise, r.learned, r.stretch) {
                (Some(p), true, _) => format!(
                    "Noise learned from {} ({:.1} s, {:.0} dBFS)",
                    if p.from.is_empty() { "a clip" } else { &p.from },
                    p.secs,
                    p.level_db()
                ),
                (_, _, Some((a, b))) => format!(
                    "{}Noise from the quietest {:.1} s at {} ({:.0} dBFS), {:.1} dB lower there",
                    if want_learned {
                        "Nothing learned yet (LEARN NOISE FROM SELECTION). "
                    } else {
                        ""
                    },
                    (b - a) as f64 / s.rate.max(1) as f64,
                    at(a),
                    r.noise_db,
                    r.less_db
                ),
                _ => "No noise found".into(),
            };
            return format!("{from}{tail}");
        }
        match &s.hum {
            Some(f) if f.clear => {
                let drift = if f.hi - f.lo >= 0.005 {
                    format!(" ({:.2} to {:.2})", f.lo, f.hi)
                } else {
                    String::new()
                };
                format!(
                    "Hum {:.2} Hz{drift} · {} harmonics, {} stand out · {:.0} dBFS taken away{tail}",
                    f.hz, f.harmonics, f.strong, f.level_db
                )
            }
            Some(f) if f.harmonics > 0 => format!(
                "No clear hum at {:.0} Hz: {} harmonics taken at {:.2} Hz ({:.0} dBFS){tail}",
                f.base, f.harmonics, f.hz, f.level_db
            ),
            Some(_) => format!("No mains hum found (AUTO): nothing changes{tail}"),
            None => format!("Too short to measure a hum (a second at least){tail}"),
        }
    }

    /// The marks: one per hit, with its amount; a skipped one hollow.
    fn vocal_draw(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(s) = &self.voc else { return };
        let band = R::new(pr.x, pr.y + 3.0, pr.w, 12.0);
        let mut last_label = f32::MIN;
        for (i, h) in s.hits.iter().enumerate() {
            let xa = self.x_of(pr, h.start);
            let xb = self.x_of(pr, h.end).max(xa + 3.0);
            if xb < pr.x || xa > pr.right() {
                continue;
            }
            let col = match h.kind {
                crate::vocal::Kind::Ess => pal.accent,
                crate::vocal::Kind::Plosive => pal.warn,
                crate::vocal::Kind::Breath => pal.label,
                crate::vocal::Kind::Click => pal.text,
                crate::vocal::Kind::Noise => pal.led,
            };
            let hot = self.hover == Some(Hit::Mark(i));
            if !h.skip {
                c.rect(
                    R::new(
                        xa,
                        band.bottom(),
                        xb - xa,
                        pr.bottom() - band.bottom() - 2.0,
                    ),
                    col,
                    if hot { 0.28 } else { 0.14 },
                );
            }
            let m = R::new(xa.round(), band.y, (xb - xa).round().max(3.0), band.h);
            if h.skip {
                c.rrect_stroke(m, 1.0, col, 0.9, 1.0);
            } else {
                c.rect(m, col, if hot { 1.0 } else { 0.85 });
            }
            if xa > last_label + 34.0 && xa + 30.0 < pr.right() {
                let t = match h.kind {
                    crate::vocal::Kind::Click => "×".to_string(),
                    crate::vocal::Kind::Noise => "NOISE".to_string(),
                    _ if h.skip => "skip".to_string(),
                    _ => format!("-{:.1}", h.db),
                };
                c.text(
                    Face::Sans,
                    8.0,
                    m.x + 1.0,
                    band.bottom() + 2.0,
                    Align::Left,
                    if h.skip { pal.label } else { pal.text },
                    1.0,
                    &t,
                );
                last_label = xa;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir, Fx, AUDIO};

    /// The dialog for `tool` on the demo's voice clip, analysed.
    // 1.20 free time
    /// After a FREE TIME take: TEMPO FROM PLAYING with PREVIEW (a click on
    /// the map found), KEEP (the map and FREE TIME off, one step) and
    /// DISCARD (nothing changes, FREE TIME stays on).
    #[test]
    fn free_time_offers_tempo_from_playing_with_preview_keep_and_discard() {
        let dir = tmpdir("free-time-dialog");
        let mut fx = demo(&dir);
        let mut x = vec![0.0f32; 48_000 * 8];
        for k in 0..12 {
            burst(&mut x, 12_000 + k * 28_800, 0.6, 1500.0);
        }
        with_sound(&mut fx, &x);
        fx.p.click.free_time = true;
        open_free_time(AUDIO);
        let r = take_request().expect("asked");
        assert_eq!(r.tool, Tool::Beats);
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(r, &ctx, &mut out).expect("a dialog");
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(d.free);
        // The next dialog is a plain one again.
        assert!(!take_free());
        // PREVIEW: the take with the click on the map found.
        let space = KeyEvent {
            text: Some(" ".into()),
            ..Default::default()
        };
        assert!(d.key(&space, &ctx).is_none());
        let sent = std::mem::take(&mut d.sends);
        let path = sent.iter().find_map(|a| match a {
            Action::Send(ToEngine::Audition { path: Some(p) }) => Some(p.clone()),
            _ => None,
        });
        let path = path.expect("a preview");
        let m = crate::engine::media::Media::open(&path).expect("preview wav");
        assert!(m.frames > 48_000, "{}", m.frames);
        let _ = std::fs::remove_file(&path);
        // DISCARD says what stays.
        let said = d.clone_discarded();
        assert!(said.contains("FREE TIME stays on"), "{said}");
        // KEEP: the map and FREE TIME off in one undo step.
        let out = d.apply(&ctx).expect("kept");
        let batch = ops(&out);
        let Some(Op::Batch { ops: inner }) = batch.first() else {
            panic!("{out:?}")
        };
        assert!(inner
            .iter()
            .any(|o| matches!(o, Op::SetClick { click } if !click.free_time)));
        assert!(
            inner.iter().any(|o| !matches!(o, Op::SetClick { .. })),
            "the map changes"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn ready(fx: &Fx, tool: Tool) -> Dialog {
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(
            Req {
                clip: AUDIO,
                tool,
                range: None,
            },
            &ctx,
            &mut out,
        )
        .expect("a dialog");
        let t = std::time::Instant::now();
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 30, "the analysis hangs");
        }
        assert!(d.err.is_none(), "{:?}", d.err);
        d
    }

    fn ops(out: &[Action]) -> Vec<&Op> {
        out.iter()
            .filter_map(|a| match a {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect()
    }

    /// The demo's audio clip (72 BPM, at beat 4) made of the sound `x`.
    fn with_sound(fx: &mut Fx, x: &[f32]) {
        let rate = fx.p.sample_rate;
        crate::engine::media::write_wav_f32(&fx.dir.join("media/voice-001.wav"), rate, &[x, x])
            .expect("wav");
        let mut c = fx.clip(AUDIO);
        if let ClipData::Audio { frames, takes, .. } = &mut c.data {
            *frames = x.len() as u64;
            takes.truncate(1);
            takes[0].src = 0;
        }
        c.take = 0;
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c }).unwrap();
    }

    fn burst(x: &mut [f32], at: usize, amp: f32, hz: f32) {
        for k in 0..2400 {
            if at + k >= x.len() {
                break;
            }
            let t = k as f32 / 48_000.0;
            x[at + k] += amp * (-t * 120.0).exp() * (t * hz * std::f32::consts::TAU).sin();
        }
    }

    // 1.5.1 time
    /// PREVIEW plays the quantized sound through the engine's audition
    /// (no undo step, nothing in the project), A/B plays the original,
    /// STOP and closing stop it and remove its files.
    #[test]
    fn quantize_audio_preview_plays_quantized_and_original() {
        let dir = tmpdir("quantize-listen");
        let mut fx = demo(&dir);
        fx.ui.grid = 0.5;
        let offs = [700i64, -500, 350, -800, 450, -300, 600, -650];
        let mut x = vec![0.0f32; 200_000];
        for (k, o) in offs.iter().enumerate() {
            burst(&mut x, ((k as i64 + 1) * 20_000 + o) as usize, 0.6, 220.0);
        }
        with_sound(&mut fx, &x);
        let mut d = ready(&fx, Tool::Quantize);
        let ctx = fx.ctx();
        let auditions = |out: &[Action]| -> Vec<Option<std::path::PathBuf>> {
            out.iter()
                .filter_map(|a| match a {
                    Action::Send(ToEngine::Audition { path }) => Some(path.clone()),
                    _ => None,
                })
                .collect()
        };
        let space = KeyEvent::text(" ");
        assert!(d.key(&space, &ctx).is_none(), "the dialog stays open");
        let out = d.take_sends();
        assert!(ops(&out).is_empty(), "no undo step");
        let a = auditions(&out);
        let q = a[0].clone().expect("a file to hear");
        // The file is the quantized sound: the hits on the eighths.
        let m = crate::engine::media::Media::open(&q).unwrap();
        let hit = |f: u64| {
            (f..f + 200)
                .map(|i| m.sample(i, 0).abs())
                .fold(0.0f32, f32::max)
        };
        for k in 1..=8u64 {
            assert!(hit(k * 20_000) > 0.05, "hit {k} on its eighth");
        }
        // A/B: the original.
        assert!(d.key(&KeyEvent::text("a"), &ctx).is_none());
        let o = auditions(&d.take_sends())[0].clone().unwrap();
        assert_ne!(o, q);
        let m = crate::engine::media::Media::open(&o).unwrap();
        let first = (0..m.frames)
            .find(|i| m.sample(*i, 0).abs() > 0.05)
            .unwrap();
        assert!(
            (first as i64 - 20_700).abs() < 300,
            "the original is late: {first}"
        );
        // A setting changes what is heard at once.
        d.qset(quant2::STRENGTH, 50.0);
        d.update(&ctx);
        assert_eq!(auditions(&d.take_sends()).len(), 1);
        assert_eq!(fx.p.time.tempo.len(), 1, "nothing in the project changed");
        // Closing stops it and removes the files.
        let out = d.stop();
        assert_eq!(auditions(&out), vec![None]);
        assert!(!q.exists() && !o.exists());
        assert!(d.stop().is_empty(), "stopping twice sends nothing");
    }

    // 1.5.1 align
    /// A second audio track `name` playing `x` from where the demo's
    /// voice clip starts: its clip id.
    fn other_track(fx: &mut Fx, name: &str, file: &str, x: &[f32]) -> u32 {
        let rate = fx.p.sample_rate;
        crate::engine::media::write_wav_f32(&fx.dir.join(file), rate, &[x]).expect("wav");
        crate::ops::apply(
            &mut fx.p,
            &Op::AddTrack {
                kind: crate::model::TrackKind::Audio,
                name: name.into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
        let tid = fx.p.tracks.iter().find(|t| t.name == name).unwrap().id;
        let mut c = fx.clip(AUDIO);
        c.id = 0;
        c.name = name.into();
        c.comp.clear();
        if let ClipData::Audio {
            frames, takes, ext, ..
        } = &mut c.data
        {
            *frames = x.len() as u64;
            *takes = vec![crate::model::AudioTake {
                file: file.into(),
                src: 0,
            }];
            ext.env.clear();
        }
        c.take = 0;
        crate::ops::apply(
            &mut fx.p,
            &Op::AddClip {
                track: tid,
                clip: c,
            },
        )
        .unwrap();
        fx.p.tracks.iter().find(|t| t.id == tid).unwrap().clips[0].id
    }

    /// The demo with a double on the voice track and its guide on LEAD
    /// VOX: the lead's clip id.
    fn doubled(fx: &mut Fx) -> u32 {
        use crate::align::tests::{jitter, syllables, train};
        let (at, lens) = train();
        let total = at.last().unwrap() + 800.0;
        let g = syllables(&at, &lens, total, 7);
        let at2: Vec<f64> = at.iter().enumerate().map(|(k, a)| a + jitter(k)).collect();
        let x = syllables(&at2, &lens, total, 11);
        with_sound(fx, &x);
        other_track(fx, "LEAD VOX", "media/lead.wav", &g)
    }

    fn sent(out: &[Action]) -> Vec<(u32, crate::align::Plan)> {
        out.iter()
            .filter_map(|a| match a {
                Action::Send(ToEngine::AlignTakes { items, .. }) => Some(items.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[test]
    fn the_align_tools_preview_and_send_one_render() {
        use crate::align::Plan;
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let dir = tmpdir("align-dialog");
        let mut fx = demo(&dir);
        let lead = doubled(&mut fx);
        // VOCAL ALIGN: the lead is the guide, every syllable has a move.
        let mut d = ready(&fx, Tool::Align);
        assert_eq!(d.params[0].text(), "LEAD VOX");
        assert_eq!(d.params[1].value, 80.0, "80 % by default");
        d.update(&fx.ctx());
        let Preview::Align(s) = d.preview.clone() else {
            panic!("{:?}", d.preview)
        };
        let n = s.marks.iter().filter(|m| m.3).count();
        assert_eq!(n, 14, "{:?}", s.marks);
        // At 80 % each attack goes 80 % of the way.
        for m in s.marks.iter().filter(|m| m.3 && m.2) {
            assert!((m.1 - m.0 as f64).abs() > 0.8 * 0.019 * 48_000.0, "{m:?}");
        }
        let sum = d.summary(&fx.ctx());
        assert!(
            sum.contains("14 syllables") && sum.contains("80 %"),
            "{sum}"
        );
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        let items = sent(&out);
        assert_eq!(items.len(), 1, "one render: {items:?}");
        assert_eq!(items[0].0, AUDIO);
        assert!(matches!(items[0].1, Plan::Warp { .. }));
        assert!(ops(&out).is_empty(), "the engine makes the undo step");
        // TIGHTEN DOUBLES, BOTH TO THE MIDDLE: both clips get a new take.
        let mut d = ready(&fx, Tool::Tighten);
        assert_eq!(d.params[0].text(), "LEAD VOX");
        d.params[1].set(1.0);
        d.update(&fx.ctx());
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        let ids: Vec<u32> = sent(&out).iter().map(|i| i.0).collect();
        assert!(ids.contains(&AUDIO) && ids.contains(&lead), "{ids:?}");
        // ALIGN PHASE: a copy 12.7 samples later and upside down.
        let mut fx = demo(&dir);
        let x = crate::align::tests::noise_hits(48_000 * 3, 5);
        with_sound(&mut fx, &x);
        let y: Vec<f32> = crate::align::frac_delay(&x, 12.7)
            .into_iter()
            .map(|v| -0.7 * v)
            .collect();
        let oh = other_track(&mut fx, "OH", "media/oh.wav", &y);
        let mut d = ready(&fx, Tool::Phase);
        let names = d.al.as_ref().unwrap().names();
        let k = names.iter().position(|n| n == "OH").expect("OH offered");
        d.params[0].set(k as f32);
        d.update(&fx.ctx());
        let sum = d.summary(&fx.ctx());
        assert!(sum.contains("OH: was 0.26 ms (12.7"), "{sum}");
        assert!(
            sum.contains("polarity flipped") && sum.contains("low end"),
            "{sum}"
        );
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        let items = sent(&out);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].0, oh);
        let Plan::Shift { delay, flip } = items[0].1 else {
            panic!("{items:?}")
        };
        assert!((delay + 12.7).abs() < 0.05 && flip, "{delay} {flip}");
        // KEEP IT: moved, not flipped.
        d.params[1].set(1.0);
        d.update(&fx.ctx());
        let Preview::Align(s) = d.preview.clone() else {
            panic!()
        };
        assert!(matches!(s.items[0].1, Plan::Shift { flip: false, .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The size of the dialog pictures: `NIRUDAW_SHOTS_SIZE=1366x768`,
    /// else 1280x720 (1.5.1 integ).
    fn shot_size() -> (f32, f32) {
        std::env::var("NIRUDAW_SHOTS_SIZE")
            .ok()
            .and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            })
            .unwrap_or((1280.0, 720.0))
    }

    // 1.10.0 quant
    /// QUANTIZE AUDIO's pictures (`NIRUDAW_SHOTS=<dir>`): a drum clip
    /// with an overhead selected with it (SOURCE, GUIDE), at 1366x768
    /// and 1920x1080.
    #[test]
    fn quantize_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("quantize-shots");
        let offs = [700i64, -500, 350, -800, 450, -300, 600, -650];
        let mut x = vec![0.0f32; 200_000];
        for (k, o) in offs.iter().enumerate() {
            burst(&mut x, ((k as i64 + 1) * 20_000 + o) as usize, 0.6, 220.0);
        }
        let room: Vec<f32> = std::iter::repeat_n(0.0, 30)
            .chain(x.iter().map(|v| v * 0.4))
            .take(x.len())
            .collect();
        for theme in ["niru-noir", "niru-carl-larsson"] {
            for (w, h) in [(1366.0f32, 768.0f32), (1920.0, 1080.0)] {
                let mut fx = demo(&dir);
                fx.theme(theme);
                fx.ui.grid = 0.5;
                with_sound(&mut fx, &x);
                let oh = other_track(&mut fx, "OH", "media/oh.wav", &room);
                ACROSS.with(|a| *a.borrow_mut() = vec![oh]);
                let mut d = ready(&fx, Tool::Quantize);
                d.view = (0, 200_000);
                d.update(&fx.ctx());
                let short = if theme == "niru-noir" {
                    "noir"
                } else {
                    "light"
                };
                let shot = |d: &Dialog, fx: &Fx, name: &str| {
                    let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
                    let mut fonts = Fonts::new();
                    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                    c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
                    let r = R::new(0.0, 41.0, w, h - 65.0);
                    let mut rv = RecordView::new(
                        Default::default(),
                        std::rc::Rc::new(RefCell::new(PeakCache::new())),
                    );
                    let ctx = fx.ctx();
                    rv.draw(&mut c, r, &ctx);
                    d.draw(&mut c, r, &ctx);
                    pm.save_png(outd.join(format!("{name}-{short}-{}x{}.png", w as u32, h as u32)))
                        .unwrap();
                };
                shot(&d, &fx, "quantize-audio");
                // 1.11.0 quant2: a preset, the report, SAVE PRESET...
                let ctx = fx.ctx();
                let pi = d.qi(quant2::PRESET).unwrap();
                let fw = d.params[pi]
                    .names
                    .iter()
                    .position(|n| n == "FIX THE WORST")
                    .unwrap();
                d.params[pi].set(fw as f32);
                d.update(&ctx);
                shot(&d, &fx, "quantize-fix-the-worst");
                d.q2.report = true;
                shot(&d, &fx, "timing-check-report");
                d.q2.report = false;
                d.q2_save_start();
                for t in ["L", "I", "V", "E"] {
                    d.key(&KeyEvent::text(t), &ctx);
                }
                shot(&d, &fx, "quantize-save-preset");
                // 1.11.0 tempo-from: played 40 ms late, drifting around
                // the map's 72 BPM.
                let mut y = vec![0.0f32; 40_000 * 32 + 20_000];
                for k in 0..32usize {
                    let at = 2_000.0 + k as f64 * 40_000.0 + 1_500.0 * (k as f64 / 3.0).sin();
                    burst(&mut y, at as usize, 0.7, 180.0);
                }
                let mut fx2 = demo(&dir);
                fx2.theme(theme);
                with_sound(&mut fx2, &y);
                let ctx2 = fx2.ctx();
                let mut out = Vec::new();
                let mut t = Dialog::new(
                    Req {
                        clip: AUDIO,
                        tool: Tool::TempoTrack,
                        range: None,
                    },
                    &ctx2,
                    &mut out,
                )
                .unwrap();
                wait(&mut t, &ctx2);
                shot(&t, &fx2, "tempo-map-from-track");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The clips selected with it are read and moved with it (GUIDE
    /// chooses which are heard for the hits).
    #[test]
    fn quantize_audio_moves_the_clips_selected_with_it() {
        let dir = tmpdir("quantize-across");
        let mut fx = demo(&dir);
        fx.ui.grid = 0.5;
        let mut x = vec![0.0f32; 200_000];
        for k in 1..=8i64 {
            burst(&mut x, (k * 20_000 + 400) as usize, 0.6, 220.0);
        }
        with_sound(&mut fx, &x);
        let oh = other_track(&mut fx, "OH", "media/oh.wav", &x);
        ACROSS.with(|a| *a.borrow_mut() = vec![oh]);
        let mut d = ready(&fx, Tool::Quantize);
        assert_eq!(d.params.len(), 14, "PRESET .. CROSSFADE and GUIDE");
        let gi = d.qi(quant2::GUIDE).expect("GUIDE");
        assert_eq!(d.params[gi].text(), "ALL");
        assert!(d.summary(&fx.ctx()).contains("sum of 2 tracks"));
        // GUIDE: OH alone (read again).
        d.params[gi].set(2.0);
        d.update(&fx.ctx());
        let t = std::time::Instant::now();
        while d.busy() {
            d.poll(&fx.ctx());
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 30);
        }
        assert!(
            d.summary(&fx.ctx()).contains("on OH"),
            "{}",
            d.summary(&fx.ctx())
        );
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        let (clips, guide) = out
            .iter()
            .find_map(|a| match a {
                Action::Send(ToEngine::Warp { clips, guide, .. }) => {
                    Some((clips.clone(), guide.clone()))
                }
                _ => None,
            })
            .expect("a warp");
        assert_eq!(clips, vec![AUDIO, oh]);
        assert_eq!(guide, vec![oh]);
        let _ = std::fs::remove_dir_all(dir);
    }

    // 1.11.0 quant2
    fn wait(d: &mut Dialog, ctx: &Ctx) {
        let t = std::time::Instant::now();
        while d.busy() {
            d.poll(ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 60, "the analysis hangs");
        }
    }

    /// PRESET sets its values and shows CUSTOM once one is changed; each
    /// hit has its timing; TIMING CHECK opens the report; SAVE PRESET...
    /// takes the keys while its name is typed.
    #[test]
    fn quantize_audio_presets_and_the_timing_check() {
        let dir = tmpdir("quant2-presets");
        let mut fx = demo(&dir);
        fx.ui.grid = 0.5;
        fx.ui.strength = 1.0;
        // 72 BPM: an eighth is 20000 samples (48 kHz).
        let offs = [700i64, -500, 350, -1400, 450, -300, 1700, -650];
        let mut x = vec![0.0f32; 200_000];
        for (k, o) in offs.iter().enumerate() {
            burst(&mut x, ((k as i64 + 1) * 20_000 + o) as usize, 0.6, 220.0);
        }
        with_sound(&mut fx, &x);
        let mut d = ready(&fx, Tool::Quantize);
        let ctx = fx.ctx();
        let pi = d.qi(quant2::PRESET).unwrap();
        assert_eq!(d.params[pi].text(), "ON THE GRID", "the defaults");
        assert!(!d.q2.report);
        // Each hit's distance from its eighth (ms), as placed.
        let e: Vec<f64> = d.q2.errors.iter().map(|e| e.expect("a target")).collect();
        assert_eq!(e.len(), 8);
        for (got, o) in e.iter().zip(offs) {
            let want = o as f64 * 1000.0 / 48_000.0;
            assert!((got - want).abs() < 1.0, "{got} vs {want}");
        }
        let st = d.q2_stats();
        assert_eq!(st.hits, 8);
        assert!((st.over30 - 1.0 / 8.0).abs() < 1e-9, "{st:?}");
        // FIX THE WORST.
        let fw = d.params[pi]
            .names
            .iter()
            .position(|n| n == "FIX THE WORST")
            .unwrap();
        d.params[pi].set(fw as f32);
        d.update(&ctx);
        assert_eq!(d.qopts().reference, crate::quantize::Reference::Local);
        assert_eq!(
            (
                d.qv(quant2::DEAD),
                d.qv(quant2::STRENGTH),
                d.qv(quant2::WINDOW)
            ),
            (20.0, 75.0, 50.0)
        );
        assert_eq!(d.params[pi].text(), "FIX THE WORST");
        // A value changed by hand: CUSTOM.
        let si = d.qi(quant2::STRENGTH).unwrap();
        d.nudge(si, true, false, &ctx);
        assert_eq!(d.params[pi].text(), "CUSTOM");
        // ON THE GRID again: the 1.10 moves.
        let og = d.params[pi]
            .names
            .iter()
            .position(|n| n == "ON THE GRID")
            .unwrap();
        d.params[pi].set(og as f32);
        d.update(&ctx);
        let Preview::Quant { attacks, moves } = d.preview.clone() else {
            panic!()
        };
        let s0 = ctx.tm.beat_to_sample(fx.clip(AUDIO).start);
        assert_eq!(
            moves,
            crate::groove::moves(&attacks, s0, ctx.tm, &d.quant(&ctx))
        );
        // R: the report per song instead of the wave.
        assert!(d.key(&KeyEvent::text("r"), &ctx).is_none());
        assert!(d.q2.report);
        let rows = d.q2_rows(&ctx);
        assert_eq!(rows.len(), 1, "no songs or parts: ALL");
        assert_eq!(rows[0].1.hits, 8);
        // SAVE PRESET...: the name takes the keys; Escape leaves it.
        assert!(d.key(&KeyEvent::text("s"), &ctx).is_none());
        assert!(d.q2_saving());
        for t in ["m", "r", "a"] {
            assert!(d.key(&KeyEvent::text(t), &ctx).is_none());
        }
        assert!(d.q2.report, "R went to the name");
        assert_eq!(d.q2.save.as_ref().unwrap().text(), "mra");
        let esc = KeyEvent {
            key: Some(Key::Escape),
            ..Default::default()
        };
        assert!(
            d.key(&esc, &ctx).is_none(),
            "Escape leaves the name, not the dialog"
        );
        assert!(!d.q2_saving());
        // TIMING CHECK: the same dialog with the report.
        let mut out = Vec::new();
        let mut t = Dialog::new(
            Req {
                clip: AUDIO,
                tool: Tool::Timing,
                range: None,
            },
            &ctx,
            &mut out,
        )
        .unwrap();
        wait(&mut t, &ctx);
        assert_eq!(t.tool, Tool::Quantize);
        assert!(t.q2.report);
        assert_eq!(t.q2_stats().hits, 8);
        assert!(!t.q2.played, "a take as recorded");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 1.12.1: after QUANTIZE AUDIO, TIMING CHECK measures the warped take
    /// that plays, not the recording under it; APPLY there says to use
    /// QUANTIZE AUDIO..., which still reads the recording.
    #[test]
    fn timing_check_measures_the_take_that_plays() {
        let dir = tmpdir("quant2-played");
        let mut fx = demo(&dir);
        fx.ui.grid = 0.5;
        fx.ui.strength = 1.0;
        let offs = [700i64, -500, 350, -1400, 450, -300, 1700, -650];
        let mut x = vec![0.0f32; 200_000];
        let mut on = vec![0.0f32; 200_000];
        for (k, o) in offs.iter().enumerate() {
            burst(&mut x, ((k as i64 + 1) * 20_000 + o) as usize, 0.6, 220.0);
            burst(&mut on, (k + 1) * 20_000, 0.6, 220.0);
        }
        with_sound(&mut fx, &x);
        // The quantized take: every hit on its eighth, the recording
        // under TAKES (as the engine's render leaves it).
        let warp = "media/voice-001-warp.wav";
        crate::engine::media::write_wav_f32(&fx.dir.join(warp), 48_000, &[&on, &on]).unwrap();
        let mut c = fx.clip(AUDIO);
        if let ClipData::Audio { takes, ext, .. } = &mut c.data {
            let rec = takes[0].clone();
            takes.insert(
                0,
                crate::model::AudioTake {
                    file: warp.into(),
                    src: 0,
                },
            );
            ext.warps = vec![crate::warp::Warp {
                file: warp.into(),
                base: rec.file.clone(),
                off: 0,
                how: Default::default(),
                span: (0, x.len() as u64),
                marks: Vec::new(),
                xf: 192,
            }];
        }
        c.take = 0;
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c }).unwrap();
        let ctx = fx.ctx();
        let mut t = ready(&fx, Tool::Timing);
        assert!(t.q2.played);
        let st = t.q2_stats();
        assert_eq!(st.hits, 8);
        assert!(st.p90 < 2.0, "the take that plays is on the grid: {st:?}");
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        assert!(t.key(&enter, &ctx).is_none(), "nothing applied");
        assert!(
            t.sends
                .iter()
                .any(|a| matches!(a, Action::Say(m) if m == quant2::PLAYED_APPLY)),
            "{:?}",
            t.sends
        );
        // QUANTIZE AUDIO reads the recording under it, as before.
        let q = ready(&fx, Tool::Quantize);
        assert!(!q.q2.played);
        assert!(q.q2_stats().over30 > 0.1, "{:?}", q.q2_stats());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// APPLY sends exactly the job `nirudaw quantize --apply` renders
    /// (`quantize::run` with the same settings), with each REFERENCE.
    #[test]
    fn quantize_audio_apply_is_the_commands_job() {
        let dir = tmpdir("quant2-job");
        let mut fx = demo(&dir);
        fx.ui.grid = 0.5;
        let offs = [700i64, -500, 350, -1400, 450, -300, 1700, -650];
        let mut x = vec![0.0f32; 200_000];
        for (k, o) in offs.iter().enumerate() {
            burst(&mut x, ((k as i64 + 1) * 20_000 + o) as usize, 0.6, 220.0);
        }
        with_sound(&mut fx, &x);
        let room: Vec<f32> = std::iter::repeat_n(0.0, 30)
            .chain(x.iter().map(|v| v * 0.4))
            .take(x.len())
            .collect();
        let oh = other_track(&mut fx, "OH", "media/oh.wav", &room);
        // A reference: hits 5 ms after the eighths.
        let mut r = vec![0.0f32; 200_000];
        for k in 1..=8usize {
            burst(&mut r, k * 20_000 + 240, 0.6, 330.0);
        }
        let cg = other_track(&mut fx, "CONGAS", "media/congas.wav", &r);
        let cg_track = fx.p.find_clip(cg).unwrap().0.id;
        for (preset, reference) in [("ON THE GRID", 0usize), ("FIX THE WORST", 1), ("CUSTOM", 2)] {
            ACROSS.with(|a| *a.borrow_mut() = vec![oh]);
            let mut d = ready(&fx, Tool::Quantize);
            let ctx = fx.ctx();
            let pi = d.qi(quant2::PRESET).unwrap();
            if preset != "CUSTOM" {
                let i = d.params[pi].names.iter().position(|n| n == preset).unwrap();
                d.params[pi].set(i as f32);
            }
            d.qset(quant2::REFERENCE, reference as f32);
            d.qset(
                quant2::DEAD,
                if reference == 2 {
                    3.0
                } else {
                    d.qv(quant2::DEAD)
                },
            );
            let fi = d.q2.tracks.iter().position(|t| *t == cg_track).unwrap();
            d.qset(quant2::FOLLOW, fi as f32);
            d.update(&ctx);
            wait(&mut d, &ctx);
            assert!(d.q2_ready().is_ok(), "{:?}", d.q2_ready());
            let s = d.qsettings(&ctx);
            let clips = crate::quantize::partners(ctx.project, AUDIO, &[oh], ctx.status.groups_off);
            let cli = crate::quantize::run(ctx.dir, ctx.project, &clips, 0, None, &s).unwrap();
            let gui = d.q2.job.clone().expect("a job");
            assert_eq!(gui, cli.job, "{preset}");
            assert!(
                gui.marks.iter().any(|(a, b)| a != b),
                "{preset}: something moves"
            );
            let enter = KeyEvent {
                key: Some(Key::Enter),
                ..Default::default()
            };
            let out = d.key(&enter, &ctx).expect("applied");
            assert!(
                out.iter()
                    .any(|a| matches!(a, Action::Send(m) if *m == cli.job.clone().message())),
                "{preset}: {out:?}"
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    // 1.11.0 tempo-from
    /// TEMPO MAP FROM TRACK: the map follows a take played faster than
    /// the project's 72 BPM; PREVIEW plays it with a click, A/B the old;
    /// APPLY is one Retime.
    #[test]
    fn tempo_map_from_track_dialog() {
        let dir = tmpdir("tempo-track");
        let mut fx = demo(&dir);
        // A hit every 39000 samples: 73.8 BPM against the map's 72.
        let mut x = vec![0.0f32; 39_000 * 24 + 20_000];
        for k in 0..24usize {
            burst(&mut x, k * 39_000 + 50, 0.7, 180.0);
        }
        with_sound(&mut fx, &x);
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(
            Req {
                clip: AUDIO,
                tool: Tool::TempoTrack,
                range: None,
            },
            &ctx,
            &mut out,
        )
        .expect("a dialog");
        assert!(out.is_empty(), "{out:?}");
        wait(&mut d, &ctx);
        assert!(d.tt_found(), "{}", d.tt_summary(&ctx));
        let sum = d.tt_summary(&ctx);
        assert!(sum.contains("BPM"), "{sum}");
        // SMOOTHING changes the map without reading again.
        d.qset(tempotrack::SMOOTH, 2.0);
        d.update(&ctx);
        assert!(!d.busy());
        assert!(d.tt_found());
        // PREVIEW: the new map's click; A/B: the old one's.
        assert!(d.key(&KeyEvent::text(" "), &ctx).is_none());
        let a = d.take_sends();
        let new = a
            .iter()
            .find_map(|x| match x {
                Action::Send(ToEngine::Audition { path: Some(p) }) => Some(p.clone()),
                _ => None,
            })
            .expect("a file");
        assert!(d.key(&KeyEvent::text("a"), &ctx).is_none());
        let old = d
            .take_sends()
            .iter()
            .find_map(|x| match x {
                Action::Send(ToEngine::Audition { path: Some(p) }) => Some(p.clone()),
                _ => None,
            })
            .expect("a file");
        assert_ne!(new, old);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &ctx).expect("applied");
        let time = out
            .iter()
            .find_map(|a| match a {
                Action::Op(Op::Retime { time, step: false }) => Some(time.clone()),
                _ => None,
            })
            .expect("a retime");
        let nt = crate::tempo::TempoMap::new(&time, fx.p.sample_rate);
        let start = fx.clip(AUDIO).start;
        let bpm = nt.bpm_at(start + 12.0);
        assert!((bpm - 72.0 * 40_000.0 / 39_000.0).abs() < 0.6, "{bpm}");
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Say(s) if s.contains("Tempo map from track"))));
        let _ = d.stop();
        assert!(!new.exists() && !old.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn align_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("align-shots");
        for (t, tag) in [
            (Tool::Align, "vocal"),
            (Tool::Tighten, "tighten"),
            (Tool::Phase, "phase"),
        ] {
            let mut fx = demo(&dir);
            if t == Tool::Phase {
                let x = crate::align::tests::noise_hits(48_000 * 3, 5);
                with_sound(&mut fx, &x);
                let y: Vec<f32> = crate::align::frac_delay(&x, 65.76)
                    .into_iter()
                    .map(|v| -0.7 * v)
                    .collect();
                other_track(&mut fx, "OH", "media/oh.wav", &y);
                let z: Vec<f32> = crate::align::frac_delay(&x, 3.4)
                    .into_iter()
                    .map(|v| 0.8 * v)
                    .collect();
                other_track(&mut fx, "SNARE BOT", "media/bot.wav", &z);
            } else {
                doubled(&mut fx);
            }
            for theme in ["niru-noir", "niru-carl-larsson"] {
                fx.theme(theme);
                let (w, h) = shot_size();
                let mut d = ready(&fx, t);
                d.update(&fx.ctx());
                let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
                let mut fonts = Fonts::new();
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
                let r = R::new(0.0, 41.0, w, h - 65.0);
                let mut rv = RecordView::new(
                    Default::default(),
                    std::rc::Rc::new(RefCell::new(PeakCache::new())),
                );
                let ctx = fx.ctx();
                rv.draw(&mut c, r, &ctx);
                d.draw(&mut c, r, &ctx);
                let short = if theme == "niru-noir" {
                    "noir"
                } else {
                    "light"
                };
                pm.save_png(outd.join(format!("align-{tag}-{short}.png")))
                    .unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    // 1.5.0 groove
    #[test]
    fn quantize_audio_previews_moves_and_applies_one_step() {
        let dir = tmpdir("quantize-dialog");
        let mut fx = demo(&dir);
        fx.ui.grid = 0.5;
        // 72 BPM: an eighth is 20000 samples; the clip starts at beat 4
        // (160000 samples), so eighths fall on clip frames 20000 * k.
        let offs = [700i64, -500, 350, -800, 450, -300, 600, -650];
        let mut x = vec![0.0f32; 200_000];
        let at: Vec<usize> = offs
            .iter()
            .enumerate()
            .map(|(k, o)| ((k as i64 + 1) * 20_000 + o) as usize)
            .collect();
        for a in &at {
            burst(&mut x, *a, 0.6, 220.0);
        }
        with_sound(&mut fx, &x);
        let mut d = ready(&fx, Tool::Quantize);
        assert_eq!(d.params[d.qi(quant2::GRID).unwrap()].text(), "1/8");
        let Preview::Quant { attacks, moves } = d.preview.clone() else {
            panic!("{:?}", d.preview)
        };
        assert_eq!(attacks.len(), 8, "{attacks:?}");
        for ((a, m), o) in attacks.iter().zip(&moves).zip(offs) {
            // Each goes back by its offset (within the attack's ramp).
            assert!((*m + o).abs() <= 40, "{a}: {m} vs {o}");
        }
        assert!(
            d.summary(&fx.ctx()).contains("8 hits"),
            "{}",
            d.summary(&fx.ctx())
        );
        // Half strength halves the moves (the preview follows).
        d.qset(quant2::STRENGTH, 50.0);
        d.update(&fx.ctx());
        let Preview::Quant { moves: half, .. } = d.preview.clone() else {
            panic!()
        };
        for (h, m) in half.iter().zip(&moves) {
            assert!((h * 2 - m).abs() <= 2, "{h} {m}");
        }
        d.qset(quant2::STRENGTH, 100.0);
        d.update(&fx.ctx());
        // The wheel zooms the preview.
        let area = R::new(0.0, 0.0, 1200.0, 800.0);
        let l = d.layout(area);
        let wheel = Mouse {
            ev: MouseEv::Wheel { dx: 0.0, dy: 1.0 },
            x: l.preview.cx(),
            y: l.preview.cy(),
            mods: Default::default(),
        };
        assert!(d.mouse(&wheel, area, &fx.ctx()).is_none());
        assert!(d.view.1 - d.view.0 < 200_000);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        // 1.10.0 quant: the engine renders it (one undo step there).
        assert!(ops(&out).is_empty());
        let warp = out
            .iter()
            .find_map(|a| match a {
                Action::Send(ToEngine::Warp {
                    clips, marks, how, ..
                }) => Some((clips.clone(), marks.clone(), *how)),
                _ => None,
            })
            .expect("a warp");
        assert_eq!(warp.0, vec![AUDIO]);
        assert_eq!(warp.1.len(), 8);
        for ((f, t), o) in warp.1.iter().zip(offs) {
            assert!((*t as i64 - (*f as i64 - o)).abs() <= 40, "{f} to {t}");
            assert_eq!(*t % 20_000, 0, "on an eighth: {t}");
        }
        assert_eq!(warp.2, crate::warp::How::Slice);
    }

    #[test]
    fn tempo_from_playing_finds_beats_takes_corrections_and_keeps_the_audio() {
        let dir = tmpdir("beats-dialog");
        let mut fx = demo(&dir);
        // Played at 100 BPM without a click: a beat every 0.6 s.
        let mut x = vec![0.0f32; 48_000 * 10];
        let beats: Vec<usize> = (0..15).map(|k| 12_000 + k * 28_800).collect();
        for (i, b) in beats.iter().enumerate() {
            burst(&mut x, *b, if i % 4 == 0 { 0.8 } else { 0.5 }, 1500.0);
        }
        with_sound(&mut fx, &x);
        let start_s = fx.tm.beat_to_secs(fx.clip(AUDIO).start);
        let melody_s = fx
            .tm
            .beat_to_secs(fx.clip(crate::ui::edit_tests::MELODY).start);
        let mut d = ready(&fx, Tool::Beats);
        let Preview::Beats(b) = d.preview.clone() else {
            panic!("{:?}", d.preview)
        };
        assert_eq!(b.len(), beats.len(), "{b:?}");
        assert!(
            (d.params[0].value - 100.0).abs() < 1.0,
            "{}",
            d.params[0].value
        );
        // D doubles, H halves back.
        let key = |t: &str| KeyEvent {
            text: Some(t.into()),
            ..Default::default()
        };
        assert!(d.key(&key("d"), &fx.ctx()).is_none());
        let Preview::Beats(b2) = d.preview.clone() else {
            panic!()
        };
        assert_eq!(b2.len(), b.len() * 2 - 1);
        d.key(&key("h"), &fx.ctx());
        let Preview::Beats(b3) = d.preview.clone() else {
            panic!()
        };
        assert_eq!(b3, b);
        // Right-click removes a beat, a double-click puts it back.
        let area = R::new(0.0, 0.0, 1200.0, 800.0);
        let l = d.layout(area);
        let x3 = d.x_of(l.preview, b[3]);
        let m = |ev, x| Mouse {
            ev,
            x,
            y: l.preview.cy(),
            mods: Default::default(),
        };
        d.mouse(
            &m(
                MouseEv::Down {
                    button: 3,
                    double: false,
                },
                x3,
            ),
            area,
            &fx.ctx(),
        );
        let Preview::Beats(b4) = d.preview.clone() else {
            panic!()
        };
        assert_eq!(b4.len(), b.len() - 1);
        d.mouse(
            &m(
                MouseEv::Down {
                    button: 1,
                    double: true,
                },
                x3,
            ),
            area,
            &fx.ctx(),
        );
        let Preview::Beats(b5) = d.preview.clone() else {
            panic!()
        };
        assert_eq!(b5.len(), b.len());
        assert!(
            (b5[3] as i64 - b[3] as i64).abs() < 48,
            "{} vs {}",
            b5[3],
            b[3]
        );
        // Apply: one undo step, the map at 100 BPM, the clip where it
        // sounded and its beats on the map's beats.
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        assert_eq!(ops(&out).len(), 1);
        fx.apply(&out);
        let c = fx.clip(AUDIO);
        // Everything moved by the same time (whole bars lead in).
        let moved = fx.tm.beat_to_secs(c.start) - start_s;
        let m = fx.clip(crate::ui::edit_tests::MELODY);
        assert!((fx.tm.beat_to_secs(m.start) - melody_s - moved).abs() < 1e-6);
        assert!((0.0..2.5).contains(&moved), "{moved}");
        let b0 = fx.tm.secs_to_beat(start_s + moved + b[0] as f64 / 48_000.0);
        assert!((b0 - b0.round()).abs() < 0.01, "{b0}");
        let (_, count, _) = fx.tm.bar_of(b0.round() + 1e-6);
        assert_eq!(count, 0, "the first beat is on a bar line");
        assert!((fx.tm.bpm_at(b0 + 4.0) - 100.0).abs() < 0.5);
    }

    /// A sung-like A3 (220 Hz with falling partials) with a little
    /// vibrato, 35 cents sharp from 1.5 s to 2.6 s (1.5.1 tune).
    pub(crate) fn sour_note(rate: u32, secs: f64) -> Vec<f32> {
        let mut ph = 0.0f64;
        (0..(secs * rate as f64) as usize)
            .map(|i| {
                let t = i as f64 / rate as f64;
                let v = 8.0 * (std::f64::consts::TAU * 5.0 * t).sin();
                let cents = if (1.5..2.6).contains(&t) { 35.0 + v } else { v };
                ph += std::f64::consts::TAU * 220.0 * 2f64.powf(cents / 1200.0) / rate as f64;
                ((1..=6)
                    .map(|h| (ph * h as f64).sin() / (h * h) as f64)
                    .sum::<f64>()
                    * 0.3) as f32
            })
            .collect()
    }

    /// TUNING CHECK (1.5.1): the sour stretch is found, its marks land on
    /// the take in one step, a selection keeps the marks outside it, and
    /// a new SOURCE brings its own tolerance.
    #[test]
    fn tuning_check_marks_the_sour_stretch_in_one_step() {
        let dir = tmpdir("tuning-check");
        let mut fx = demo(&dir);
        let rate = fx.p.sample_rate;
        with_sound(&mut fx, &sour_note(rate, 4.0));
        let mut d = ready(&fx, Tool::Tuning);
        let Preview::Tune(f) = d.preview.clone() else {
            panic!("{:?}", d.preview)
        };
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].stretches.len(), 1, "{:?}", f[0].stretches);
        let sum = d.summary(&fx.ctx());
        assert!(sum.starts_with("1 stretch out of tune"), "{sum}");
        assert!(sum.contains("A3 +3"), "{sum}");
        // GUITAR: 12 cents, 120 ms.
        d.params[0].set(1.0);
        d.update(&fx.ctx());
        assert_eq!((d.params[1].value, d.params[2].value), (12.0, 120.0));
        d.params[0].set(0.0);
        d.update(&fx.ctx());
        assert_eq!(d.params[1].value, 25.0);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        assert_eq!(ops(&out).len(), 1);
        assert!(matches!(ops(&out)[0], Op::SetClip { .. }));
        fx.apply(&out);
        let c = fx.clip(AUDIO);
        let m = &c.x.info[0].tune;
        assert_eq!(m.len(), 1, "{m:?}");
        let (a, b) = (m[0].a / rate as f64, m[0].b / rate as f64);
        assert!((a - 1.5).abs() < 0.02 && (b - 2.6).abs() < 0.02, "{a} {b}");
        assert_eq!(m[0].note, 57);
        let tl =
            crate::tuning::timeline(&fx.p, &crate::tempo::TempoMap::new(&fx.p.time, rate), AUDIO);
        assert_eq!(tl.len(), 1);
        assert!(tl[0].1 > tl[0].0);
        // A selection in tune (the first second) leaves the mark alone.
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(
            Req {
                clip: AUDIO,
                tool: Tool::Tuning,
                range: Some((0, rate as u64)),
            },
            &ctx,
            &mut out,
        )
        .expect("a dialog");
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            d.summary(&ctx).starts_with("In tune"),
            "{}",
            d.summary(&ctx)
        );
        let out = d.key(&enter, &ctx).expect("closes");
        assert!(ops(&out).is_empty(), "nothing changes");
        // The second look at the same take is read from the cache.
        let t = std::time::Instant::now();
        let d = ready(&fx, Tool::Tuning);
        assert!(matches!(d.preview, Preview::Tune(_)));
        eprintln!("cached tuning check: {:?}", t.elapsed());
    }

    /// TUNING CHECK's pictures (1.5.1): NIRUDAW_SHOTS=DIR writes them.
    #[test]
    fn tuning_check_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("tuning-shots");
        let mut fx = demo(&dir);
        let rate = fx.p.sample_rate;
        with_sound(&mut fx, &sour_note(rate, 4.0));
        let shot = |fx: &Fx, d: Option<&Dialog>, w: f32, h: f32, name: &str| {
            let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            let r = R::new(0.0, 41.0, w, h - 65.0);
            let pc = std::rc::Rc::new(RefCell::new(PeakCache::new()));
            let mut rv = RecordView::new(Default::default(), pc.clone());
            let ctx = fx.ctx();
            // Draw once to ask for the overviews, wait for them, draw again.
            rv.draw(&mut c, r, &ctx);
            for _ in 0..200 {
                if pc.borrow_mut().collect() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            rv.draw(&mut c, r, &ctx);
            if let Some(d) = d {
                d.draw(&mut c, r, &ctx);
            }
            pm.save_png(outd.join(name)).unwrap();
        };
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            let d = ready(&fx, Tool::Tuning);
            shot(
                &fx,
                Some(&d),
                1920.0,
                1080.0,
                &format!("tuning-check-1920-{theme}.png"),
            );
            shot(
                &fx,
                Some(&d),
                1366.0,
                768.0,
                &format!("tuning-check-1366-{theme}.png"),
            );
        }
        fx.theme("niru-noir");
        let mut d = ready(&fx, Tool::Tuning);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).unwrap();
        fx.apply(&out);
        shot(&fx, None, 1920.0, 1080.0, "tuning-marks-record-1920.png");
    }

    #[test]
    fn every_tool_previews_and_applies_in_one_step() {
        let dir = tmpdir("cliptools");
        let mut fx = demo(&dir);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        // STRIP SILENCE: the voice's swells become clips, one undo step.
        let mut d = ready(&fx, Tool::Strip);
        // The demo's swells dip briefly: a high threshold and short gaps.
        d.params[0].set(-14.0);
        d.params[1].set(40.0);
        d.update(&fx.ctx());
        let Preview::Keep(k) = d.preview.clone() else {
            panic!("{:?}", d.preview)
        };
        assert!(k.len() >= 2, "{k:?}");
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        assert_eq!(ops(&out).len(), 1);
        let before = fx.p.tracks.iter().map(|t| t.clips.len()).sum::<usize>();
        fx.apply(&out);
        let after = fx.p.tracks.iter().map(|t| t.clips.len()).sum::<usize>();
        assert_eq!(after, before - 1 + k.len());
        // Slice, breaths, ride, best take on a fresh demo.
        let fx = demo(&dir);
        for t in [Tool::Slice, Tool::Breaths, Tool::Ride, Tool::BestTake] {
            let mut d = ready(&fx, t);
            assert!(!d.summary(&fx.ctx()).is_empty());
            // Settings move with the keys and the preview follows.
            let right = KeyEvent {
                key: Some(Key::Right),
                ..Default::default()
            };
            let v0 = d.params.first().map(|p| p.value);
            assert!(d.key(&right, &fx.ctx()).is_none());
            if let Some(v0) = v0 {
                assert_ne!(Some(v0), d.params.first().map(|p| p.value), "{t:?}");
            }
            let out = d.key(&enter, &fx.ctx()).expect("closes");
            assert!(ops(&out).len() <= 1, "{t:?}");
        }
        // Ride writes an envelope on the clip.
        let mut fx = demo(&dir);
        let mut d = ready(&fx, Tool::Ride);
        let out = d.key(&enter, &fx.ctx()).unwrap();
        fx.apply(&out);
        assert!(!crate::model::clip_env(&fx.clip(AUDIO)).is_empty());
        // Best take: a comp of the two takes.
        let mut d = ready(&fx, Tool::BestTake);
        let out = d.key(&enter, &fx.ctx()).unwrap();
        assert_eq!(ops(&out).len(), 1);
        // Pitch and stretch go to the engine.
        for t in [Tool::Pitch, Tool::Tempo] {
            let mut d = ready(&fx, t);
            d.params[0].set(2.0 + if t == Tool::Tempo { 100.0 } else { 0.0 });
            let out = d.key(&enter, &fx.ctx()).unwrap();
            assert!(out
                .iter()
                .any(|a| matches!(a, Action::Send(ToEngine::ClipFx { clip: AUDIO, .. }))));
        }
        // Make an instrument: straight to the engine, no dialog.
        let mut out = Vec::new();
        assert!(Dialog::new(
            Req {
                clip: AUDIO,
                tool: Tool::Instrument,
                range: Some((100, 48000)),
            },
            &fx.ctx(),
            &mut out
        )
        .is_none());
        assert!(matches!(
            out[0],
            Action::Send(ToEngine::MakeInstrument {
                clip: AUDIO,
                from: 100,
                to: 48000
            })
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_process_rows_change_channels_and_crossfades_in_one_step() {
        let dir = tmpdir("cliptools-rows");
        let mut fx = demo(&dir);
        let c = fx.clip(AUDIO);
        let rows = rows(&c, &fx.ctx(), |a| a);
        // 1.6.3 rec: in groups, every group a submenu.
        let leaves: usize = rows
            .iter()
            .map(|r| match r {
                Row::Sub { rows, .. } => rows.len(),
                _ => 1,
            })
            .sum();
        assert!(rows.len() >= 6 && leaves > 20, "{} {leaves}", rows.len());
        let mut out = Vec::new();
        act(&ToolAct::Stereo(4), &[AUDIO], AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out);
        let mut out = Vec::new();
        act(&ToolAct::Flip(true), &[AUDIO], AUDIO, &fx.ctx(), &mut out);
        assert_eq!(out.iter().filter(|a| matches!(a, Action::Op(_))).count(), 1);
        fx.apply(&out);
        let ClipData::Audio { ext, .. } = fx.clip(AUDIO).data else {
            panic!()
        };
        assert_eq!((ext.stereo, ext.flip), (4, true));
        let mut out = Vec::new();
        act(
            &ToolAct::XFades(false),
            &[AUDIO],
            AUDIO,
            &fx.ctx(),
            &mut out,
        );
        fx.apply(&out);
        assert!(!fx.p.xfades);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pictures of every dialog over Record (`NIRUDAW_SHOTS=<dir>`).
    #[test]
    fn tool_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("cliptools-shots");
        let mut fx = demo(&dir);
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            for (w, h) in [(1920.0f32, 1080.0f32), (1280.0, 720.0)] {
                for t in [
                    Tool::Strip,
                    Tool::Slice,
                    Tool::Breaths,
                    Tool::Ride,
                    Tool::Tempo,
                    Tool::Pitch,
                    Tool::BestTake,
                ] {
                    let d = ready(&fx, t);
                    let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
                    let mut fonts = Fonts::new();
                    let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                    c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
                    let r = R::new(0.0, 41.0, w, h - 65.0);
                    let mut rv = RecordView::new(
                        Default::default(),
                        std::rc::Rc::new(RefCell::new(PeakCache::new())),
                    );
                    let ctx = fx.ctx();
                    rv.draw(&mut c, r, &ctx);
                    d.draw(&mut c, r, &ctx);
                    let short = if theme == "niru-noir" {
                        "noir"
                    } else {
                        "light"
                    };
                    let name = t.name().to_lowercase().replace(' ', "-");
                    pm.save_png(outd.join(format!("tool-{name}-{w}-{short}.png")))
                        .unwrap();
                }
            }
        }
        // Record: an overlapping copy crossfades (the X) and a ridden
        // clip shows its envelope.
        let mut fx = demo(&dir);
        let mut d = ready(&fx, Tool::Ride);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).unwrap();
        fx.apply(&out);
        let (t, c) =
            fx.p.find_clip(AUDIO)
                .map(|(t, c)| (t.id, (**c).clone()))
                .unwrap();
        let mut copy = c.clone();
        copy.id = 0;
        copy.start = c.start + 9.0; // the demo voice is ~10.6 beats
        fx.apply(&[Action::Op(Op::AddClip {
            track: t,
            clip: copy,
        })]);
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            let (w, h) = shot_size();
            let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            let mut fonts = Fonts::new();
            let mut cv = Canvas::new(&mut pm, 1.0, &mut fonts);
            cv.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            let r = R::new(0.0, 41.0, w, h - 65.0);
            let mut rv = RecordView::new(
                Default::default(),
                std::rc::Rc::new(RefCell::new(PeakCache::new())),
            );
            rv.draw(&mut cv, r, &fx.ctx());
            let short = if theme == "niru-noir" {
                "noir"
            } else {
                "light"
            };
            pm.save_png(outd.join(format!("record-xfade-env-{short}.png")))
                .unwrap();
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    // 1.5.1 vocal
    /// A synthetic vocal: a 220 Hz vowel with S hiss, P pops and lip
    /// clicks, 4 seconds at 48 kHz.
    fn vocal_sound() -> Vec<f32> {
        let n = 4 * 48_000usize;
        let mut s = 9u32;
        let (mut p1, mut p2) = (0.0f32, 0.0f32);
        let mut x: Vec<f32> = (0..n)
            .map(|i| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let w = (s as f32 / u32::MAX as f32) * 2.0 - 1.0;
                // A second difference: hiss mostly above 8 kHz.
                let hiss = 0.25 * (w - 2.0 * p1 + p2);
                p2 = p1;
                p1 = w;
                let t = i as f32 / 48_000.0;
                let swell = 0.6 + 0.4 * (std::f32::consts::TAU * 0.5 * t).sin();
                let s_on = (i % 48_000) > 30_000 && (i % 48_000) < 34_800;
                0.2 * swell * (std::f32::consts::TAU * 220.0 * t).sin()
                    + if s_on { 0.5 * hiss } else { 0.0 }
            })
            .collect();
        for k in 0..4 {
            let a = 6_000 + k * 48_000;
            for j in 0..1_920 {
                let t = j as f32 / 48_000.0;
                let w = (std::f32::consts::PI * j as f32 / 1_920.0).sin();
                x[a + j] += 0.5 * w * (std::f32::consts::TAU * 60.0 * t).sin();
            }
            let c = 20_000 + k * 48_000;
            x[c] += 0.35;
            x[c + 1] -= 0.2;
        }
        x
    }

    #[test]
    fn vocal_tools_mark_hits_skip_play_and_apply_one_step() {
        let dir = tmpdir("vocal-dialog");
        let mut fx = demo(&dir);
        with_sound(&mut fx, &vocal_sound());
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let space = KeyEvent {
            text: Some(" ".into()),
            ..Default::default()
        };
        use crate::vocal::Kind;
        for (tool, kind) in [
            (Tool::TameEss, Kind::Ess),
            (Tool::TamePlosives, Kind::Plosive),
            (Tool::RemoveClicks, Kind::Click),
            (Tool::CleanVocal, Kind::Ess),
        ] {
            let mut d = ready(&fx, tool);
            let ctx = fx.ctx();
            let hits = d.voc.as_ref().unwrap().hits.clone();
            assert!(hits.iter().any(|h| h.kind == kind), "{tool:?}: {hits:?}");
            assert!(
                d.summary(&ctx).contains("click a mark"),
                "{}",
                d.summary(&ctx)
            );
            // A click on the first mark skips it (and runs it again).
            let i = hits.iter().position(|h| h.kind == kind).unwrap();
            d.vocal_toggle(i);
            while d.busy() {
                d.poll(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let h = d.voc.as_ref().unwrap().hits[i];
            assert!(h.skip, "{tool:?}: {h:?}");
            assert!(d.summary(&ctx).contains("1 skipped"), "{}", d.summary(&ctx));
            // SPACE plays the view through the engine, nothing closes.
            assert!(d.key(&space, &ctx).is_none());
            let sends = d.take_sends();
            let path = sends
                .iter()
                .find_map(|a| match a {
                    Action::Send(ToEngine::Audition { path: Some(p) }) => Some(p.clone()),
                    _ => None,
                })
                .expect("PLAY auditions");
            assert!(path.exists());
            let _ = std::fs::remove_file(&path);
            assert!(d.vocal_played());
            // APPLY: one message to the engine (one undo step there), the
            // skip in it, the audition stopped; nothing changed here.
            let out = d.key(&enter, &ctx).expect("applied");
            assert!(ops(&out).is_empty());
            let fxs: Vec<&crate::vocal::VocalFx> = out
                .iter()
                .filter_map(|a| match a {
                    Action::Send(ToEngine::VocalFx { fx, f0, .. }) => {
                        assert_eq!(*f0, 0);
                        Some(&**fx)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(fxs.len(), 1, "{tool:?}");
            assert_eq!(fxs[0].skip, vec![(h.kind, h.start)]);
            assert!(out
                .iter()
                .any(|a| matches!(a, Action::Send(ToEngine::Audition { path: None }))));
        }
        // CLEAN VOCAL: every step has a switch; all off applies nothing.
        let mut d = ready(&fx, Tool::CleanVocal);
        for p in d.params.iter_mut().take(5) {
            p.set(0.0);
        }
        d.update(&fx.ctx());
        let out = d.key(&enter, &fx.ctx()).expect("closes");
        assert!(!out
            .iter()
            .any(|a| matches!(a, Action::Send(ToEngine::VocalFx { .. }))));
        // PROCESS SELECTION: the range goes to the engine as it is.
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(
            Req {
                clip: AUDIO,
                tool: Tool::TameEss,
                range: Some((48_000, 96_000)),
            },
            &ctx,
            &mut out,
        )
        .unwrap();
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let hits = &d.voc.as_ref().unwrap().hits;
        assert!(
            hits.iter().all(|h| h.end <= 48_000),
            "range frames: {hits:?}"
        );
        let out = d.key(&enter, &ctx).unwrap();
        assert!(out.iter().any(|a| matches!(
            a,
            Action::Send(ToEngine::VocalFx {
                f0: 48_000,
                f1: 96_000,
                ..
            })
        )));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pictures of the vocal tools' dialogs with their marks, one hit
    /// skipped (`NIRUDAW_SHOTS=<dir>`).
    #[test]
    fn vocal_tool_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("vocal-shots");
        let mut fx = demo(&dir);
        with_sound(&mut fx, &vocal_sound());
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            for t in [
                Tool::TameEss,
                Tool::TamePlosives,
                Tool::RemoveClicks,
                Tool::CleanVocal,
            ] {
                let mut d = ready(&fx, t);
                d.vocal_toggle(1);
                let ctx = fx.ctx();
                while d.busy() {
                    d.poll(&ctx);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let (w, h) = shot_size();
                let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
                let mut fonts = Fonts::new();
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
                let r = R::new(0.0, 41.0, w, h - 65.0);
                let mut rv = RecordView::new(
                    Default::default(),
                    std::rc::Rc::new(RefCell::new(PeakCache::new())),
                );
                rv.draw(&mut c, r, &ctx);
                d.draw(&mut c, r, &ctx);
                let short = if theme == "niru-noir" {
                    "noir"
                } else {
                    "light"
                };
                let name = t.name().to_lowercase().replace(' ', "-");
                pm.save_png(outd.join(format!("vocal-{name}-{short}.png")))
                    .unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_merged_envelope_keeps_the_old_one_outside_the_range() {
        let old = vec![(0u64, -3.0f32), (1000, -3.0)];
        let new = vec![(200u64, 6.0f32), (400, 6.0)];
        let m = merge_env(&old, &new, (200, 400));
        use crate::model::env_at;
        assert_eq!(env_at(&m, 100), -3.0);
        assert_eq!(env_at(&m, 300), 6.0);
        assert_eq!(env_at(&m, 900), -3.0);
    }

    #[test]
    fn a_cut_lands_on_a_zero_crossing_before() {
        let x: Vec<f32> = (0..100).map(|i| ((i as f32) * 0.3).sin()).collect();
        let z = zero_before(&x, 50, 20);
        assert!((30..=50).contains(&z));
        assert!((x[z - 1] <= 0.0) != (x[z] <= 0.0));
    }

    // 1.5.2 lyrics
    /// A stand-in for NIRUDICTATE in `dir`: its models, and per call of
    /// `transcribe` the next line of `heard` (what a recognizer says).
    fn fake_recognizer(dir: &std::path::Path, heard: &[&str]) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(dir.join("heard.txt"), heard.join("\n") + "\n").unwrap();
        let _ = std::fs::remove_file(dir.join("n"));
        let exe = dir.join("nirudictate");
        let d = dir.display();
        std::fs::write(
            &exe,
            format!(
                "#!/bin/sh\ncase \"$1\" in\nmodels) echo '[{{\"id\":\"sv-small\",\"installed\":true,\"language\":\"sv\",\"label\":\"KB-Whisper Small\",\"bytes\":1}},{{\"id\":\"en-small\",\"installed\":true,\"language\":\"en\",\"label\":\"Whisper Small\",\"bytes\":1}}]' ;;\ntranscribe) test -s \"$2\" || exit 3; n=$(cat {d}/n 2>/dev/null || echo 0); n=$((n+1)); echo $n > {d}/n; sed -n \"${{n}}p\" {d}/heard.txt ;;\n*) exit 2 ;;\nesac\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }

    // 1.5.2 lyrics
    const SUNG: [&str; 3] = [
        "Jag gick ner till sjön i kväll",
        "Där vinden sover tyst",
        "Och månen speglar allt jag vill",
    ];

    // 1.5.2 lyrics
    /// The demo with a sung take (7, 6 and 8 syllables, one per word
    /// but "vinden", "sover", "månen", "speglar") and the lines typed in
    /// the lane a little off. The true phrase starts in frames.
    fn sung_demo(dir: &std::path::Path) -> (Fx, Vec<u64>) {
        let mut fx = demo(dir);
        let rate = fx.p.sample_rate;
        let (v, truth) = crate::lyricsync::tests::sung(&[7, 6, 8], rate);
        with_sound(&mut fx, &v);
        let c = fx.clip(AUDIO);
        fx.p.lyrics = SUNG
            .iter()
            .enumerate()
            .map(|(i, t)| crate::model::LyricItem {
                id: 900 + i as u32,
                beat: c.start + 3.0 * i as f64,
                kind: crate::model::LyricKind::Lyric,
                text: t.to_string(),
                words: Vec::new(),
            })
            .collect();
        fx.p.lyrics.push(crate::model::LyricItem {
            id: 950,
            beat: c.start,
            kind: crate::model::LyricKind::Chord,
            text: "Dm".into(),
            words: Vec::new(),
        });
        (fx, truth.iter().map(|t| t[0]).collect())
    }

    /// SYNC LYRICS (1.5.2): the lane's lines land on the phrases with the
    /// user's spelling, the words on the syllables, in one undo step; a
    /// missing recognizer is said plainly.
    #[test]
    fn sync_lyrics_lays_the_lanes_lines_on_the_take() {
        let _g = crate::lyricsync::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tmpdir("lyrics-sync");
        let (mut fx, truth) = sung_demo(&dir);
        let rate = fx.p.sample_rate as f64;
        let exe = fake_recognizer(
            &dir,
            &[
                "Jag gick ned till sjön i kväll.",
                "Där vinden sover.",
                "Och manen speglar allt jag vill ha.",
            ],
        );
        std::env::set_var("NIRUDAW_NIRUDICTATE", &exe);
        let mut d = ready(&fx, Tool::Lyrics);
        assert_eq!(d.params[0].value, 0.0, "Swedish from the lane's words");
        assert_eq!(d.params[1].value, 0.0, "the lane's own lines");
        let Preview::Lyrics(lines, ids) = d.preview.clone() else {
            panic!("{:?} {:?}", d.preview, d.err)
        };
        assert_eq!(ids, vec![900, 901, 902]);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, SUNG[0]);
        for (l, t) in lines.iter().zip(&truth) {
            let ms = (l.at as f64 - *t as f64).abs() / rate * 1000.0;
            assert!(ms < 30.0, "{} at {} vs {t}: {ms:.0} ms", l.text, l.at);
            assert_eq!(l.words.len(), crate::lyricsync::words_of(&l.text).len());
        }
        let sum = d.summary(&fx.ctx());
        assert!(sum.starts_with("3 of the lane's lines (17 words)"), "{sum}");
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let before = fx.p.clone();
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        assert_eq!(ops(&out).len(), 1);
        assert!(matches!(ops(&out)[0], Op::SetLyrics { .. }));
        let mut h = crate::ops::History::default();
        for o in ops(&out) {
            h.apply(&mut fx.p, o).unwrap();
        }
        let lyr: Vec<_> =
            fx.p.lyrics
                .iter()
                .filter(|l| l.kind == crate::model::LyricKind::Lyric)
                .collect();
        assert_eq!(lyr.len(), 3);
        assert_eq!(lyr[1].text, SUNG[1]);
        assert_eq!(lyr[1].words.len(), 4);
        assert!(fx.p.lyrics.iter().any(|l| l.text == "Dm"), "chords stay");
        h.undo(&mut fx.p);
        assert_eq!(fx.p, before);
        // AS HEARD: the recognizer's own lines.
        fake_recognizer(&dir, &["jag gick", "där vinden", "och månen"]);
        let mut d = ready(&fx, Tool::Lyrics);
        d.params[1].set(1.0);
        d.update(&fx.ctx());
        let Preview::Lyrics(lines, ids) = d.preview.clone() else {
            panic!()
        };
        assert_eq!(lines[2].text, "och månen");
        assert_eq!(ids.len(), 3, "replaces the lines in the take");
        // No recognizer: said plainly.
        std::env::set_var("NIRUDAW_NIRUDICTATE", "none");
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(
            Req {
                clip: AUDIO,
                tool: Tool::Lyrics,
                range: None,
            },
            &ctx,
            &mut out,
        )
        .unwrap();
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            d.summary(&ctx)
                .contains("NIRUDICTATE, which is not installed"),
            "{}",
            d.summary(&ctx)
        );
        std::env::remove_var("NIRUDAW_NIRUDICTATE");
    }

    /// SYNC LYRICS's pictures (1.5.2): NIRUDAW_SHOTS=DIR writes the
    /// dialog, the lane after the sync and the per-line comp menu.
    #[test]
    fn sync_lyrics_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::{Mods, Mouse, MouseEv, View};
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let _g = crate::lyricsync::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("lyrics-shots");
        let (mut fx, _) = sung_demo(&dir);
        let exe = fake_recognizer(
            &dir,
            &[
                "Jag gick ned till sjön i kväll.",
                "Där vinden sover.",
                "Och manen speglar allt jag vill ha.",
            ],
        );
        std::env::set_var("NIRUDAW_NIRUDICTATE", &exe);
        let shot = |fx: &Fx,
                    rv: &mut RecordView,
                    pc: &std::rc::Rc<RefCell<PeakCache>>,
                    d: Option<&Dialog>,
                    w: f32,
                    h: f32,
                    name: &str| {
            let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            let r = R::new(0.0, 41.0, w, h - 65.0);
            let ctx = fx.ctx();
            c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            rv.draw(&mut c, r, &ctx);
            for _ in 0..200 {
                if pc.borrow_mut().collect() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            rv.draw(&mut c, r, &ctx);
            if let Some(d) = d {
                d.draw(&mut c, r, &ctx);
            }
            pm.save_png(outd.join(name)).unwrap();
        };
        let new_rv = || {
            let pc = std::rc::Rc::new(RefCell::new(PeakCache::new()));
            (RecordView::new(Default::default(), pc.clone()), pc)
        };
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            fake_recognizer(
                &dir,
                &[
                    "Jag gick ned till sjön i kväll.",
                    "Där vinden sover.",
                    "Och manen speglar allt jag vill ha.",
                ],
            );
            let d = ready(&fx, Tool::Lyrics);
            let (mut rv, pc) = new_rv();
            shot(
                &fx,
                &mut rv,
                &pc,
                Some(&d),
                1920.0,
                1080.0,
                &format!("sync-lyrics-1920-{theme}.png"),
            );
            shot(
                &fx,
                &mut rv,
                &pc,
                Some(&d),
                1366.0,
                768.0,
                &format!("sync-lyrics-1366-{theme}.png"),
            );
        }
        fx.theme("niru-noir");
        fake_recognizer(
            &dir,
            &[
                "Jag gick ned till sjön i kväll.",
                "Där vinden sover.",
                "Och manen speglar allt jag vill ha.",
            ],
        );
        let mut d = ready(&fx, Tool::Lyrics);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).unwrap();
        fx.apply(&out);
        std::env::remove_var("NIRUDAW_NIRUDICTATE");
        // A second take (the same singing a little softer) for comping.
        let rate = fx.p.sample_rate;
        let (v, _) = crate::lyricsync::tests::sung(&[7, 6, 8], rate);
        let v2: Vec<f32> = v.iter().map(|x| x * 0.6).collect();
        crate::engine::media::write_wav_f32(&fx.dir.join("media/voice-002.wav"), rate, &[&v2, &v2])
            .unwrap();
        let mut c = fx.clip(AUDIO);
        if let ClipData::Audio { takes, .. } = &mut c.data {
            takes.push(crate::model::AudioTake {
                file: "media/voice-002.wav".into(),
                src: 0,
            });
        }
        let tid = fx.p.find_clip(AUDIO).unwrap().0.id;
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c }).unwrap();
        fx.version += 1;
        let (mut rv, pc) = new_rv();
        // Zoom in on the take.
        {
            let c = fx.clip(AUDIO);
            let end = crate::model::clip_end(&c, &fx.tm);
            rv.show_beats(c.start - 0.3, end + 0.3, 1500.0);
        }
        shot(
            &fx,
            &mut rv,
            &pc,
            None,
            1920.0,
            1080.0,
            "lyrics-lane-after-sync-1920.png",
        );
        shot(
            &fx,
            &mut rv,
            &pc,
            None,
            1366.0,
            768.0,
            "lyrics-lane-after-sync-1366.png",
        );
        rv.open_comp_lanes(tid);
        let r = R::new(0.0, 41.0, 1920.0, 1080.0 - 65.0);
        let l2 =
            fx.p.lyrics
                .iter()
                .filter(|l| l.kind == crate::model::LyricKind::Lyric)
                .nth(1)
                .unwrap()
                .beat;
        let ctx = fx.ctx();
        // Draw once so the view knows its layout.
        shot(
            &fx,
            &mut rv,
            &pc,
            None,
            1920.0,
            1080.0,
            "comp-lanes-lines-1920.png",
        );
        shot(
            &fx,
            &mut rv,
            &pc,
            None,
            1366.0,
            768.0,
            "comp-lanes-lines-1366.png",
        );
        let (x, y) = rv.comp_lane_point(r, &ctx, AUDIO, l2 + 0.5, 1);
        let mut out = Vec::new();
        rv.mouse(
            &Mouse {
                ev: MouseEv::Down {
                    button: 3,
                    double: false,
                },
                x,
                y,
                mods: Mods::default(),
            },
            r,
            &ctx,
            &mut out,
        );
        assert_eq!(rv.clip_menu_open(), Some(AUDIO), "the line's menu opens");
        shot(
            &fx,
            &mut rv,
            &pc,
            None,
            1920.0,
            1080.0,
            "comp-line-menu-1920.png",
        );
    }

    // 1.5.2 toms
    /// The demo with a FLOOR TOM (clip 501) and a SNARE mic (clip 511) in
    /// edit group 1: the synthetic kit of `cleanmic`'s tests.
    fn toms_fx(dir: &std::path::Path) -> Fx {
        let mut fx = demo(dir);
        let k = crate::cleanmic::tests::kit();
        let rate = fx.p.sample_rate;
        crate::engine::media::write_wav_f32(&dir.join("media/tom-001.wav"), rate, &[&k.mic])
            .unwrap();
        crate::engine::media::write_wav_f32(
            &dir.join("media/snare-001.wav"),
            rate,
            &[&k.snare_mic],
        )
        .unwrap();
        let voice = fx.clip(AUDIO);
        let make = |id: u32, file: &str| {
            let mut c = voice.clone();
            c.id = id;
            c.name = if id == 501 { "floor tom" } else { "snare" }.into();
            c.start = 0.0;
            c.comp.clear();
            if let ClipData::Audio {
                frames, takes, ext, ..
            } = &mut c.data
            {
                *frames = k.mic.len() as u64;
                takes.truncate(1);
                takes[0].file = file.into();
                takes[0].src = 0;
                ext.env.clear();
            }
            c
        };
        for (tid, name, cid, file) in [
            (50, "FLOOR TOM", 501, "media/tom-001.wav"),
            (51, "SNARE", 511, "media/snare-001.wav"),
        ] {
            let mut t = crate::model::Track::new(tid, name, crate::model::TrackKind::Audio);
            t.x.group = Some(1);
            t.clips.push(std::sync::Arc::new(make(cid, file)));
            fx.p.tracks.push(std::sync::Arc::new(t));
        }
        fx.version += 1;
        fx
    }

    /// CLEAN TOMS on clip 501 (`toms_fx`), its analysis done.
    fn toms_dialog(fx: &Fx, range: Option<(u64, u64)>) -> Dialog {
        let ctx = fx.ctx();
        let mut out = Vec::new();
        let mut d = Dialog::new(
            Req {
                clip: 501,
                tool: Tool::Toms,
                range,
            },
            &ctx,
            &mut out,
        )
        .expect("a dialog");
        let t = std::time::Instant::now();
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(t.elapsed().as_secs() < 30, "the analysis hangs");
        }
        assert!(d.err.is_none(), "{:?}", d.err);
        d
    }

    /// CLEAN TOMS' pictures (1.5.2): NIRUDAW_SHOTS=DIR writes them.
    #[test]
    fn clean_toms_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("toms-shots");
        let mut fx = toms_fx(&dir);
        let shot = |fx: &Fx, d: Option<&Dialog>, w: f32, h: f32, name: &str| {
            let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            let r = R::new(0.0, 41.0, w, h - 65.0);
            let pc = std::rc::Rc::new(RefCell::new(PeakCache::new()));
            let mut rv = RecordView::new(Default::default(), pc.clone());
            let ctx = fx.ctx();
            rv.draw(&mut c, r, &ctx);
            for _ in 0..200 {
                if pc.borrow_mut().collect() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
            rv.draw(&mut c, r, &ctx);
            if let Some(d) = d {
                d.draw(&mut c, r, &ctx);
            }
            pm.save_png(outd.join(name)).unwrap();
        };
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            let d = toms_dialog(&fx, None);
            shot(
                &fx,
                Some(&d),
                1920.0,
                1080.0,
                &format!("clean-toms-1920-{theme}.png"),
            );
            shot(
                &fx,
                Some(&d),
                1366.0,
                768.0,
                &format!("clean-toms-1366-{theme}.png"),
            );
        }
        fx.theme("niru-noir");
        // A bleed mark opened by hand (a dot under it).
        let mut d = toms_dialog(&fx, None);
        let i = match &d.preview {
            Preview::Toms(_, f) => {
                // The last bleed mark before the second hit.
                let second = f.cands.iter().filter(|c| c.open()).nth(1).unwrap().attack;
                f.cands
                    .iter()
                    .rposition(|c| !c.open() && c.attack < second)
                    .unwrap()
            }
            _ => panic!(),
        };
        d.toggle_mark(i);
        d.hover = Some(Hit::Mark(i));
        shot(
            &fx,
            Some(&d),
            1920.0,
            1080.0,
            "clean-toms-mark-clicked-1920.png",
        );
        let mut d = toms_dialog(&fx, None);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).unwrap();
        fx.apply(&out);
        shot(
            &fx,
            None,
            1920.0,
            1080.0,
            "clean-toms-envelope-record-1920.png",
        );
    }

    // 1.5.2 toms
    /// CLEAN TOMS on a tom mic grouped with a snare mic: the hits are
    /// found, a mark click closes one, APPLY is one SetGainEnv on the tom
    /// clip only (the group's snare keeps its envelope), undo brings the
    /// clip back, and a selection leaves the rest of the clip at 0 dB.
    #[test]
    fn clean_toms_writes_one_envelope_on_the_tom_clip_only() {
        use crate::model::{clip_env, env_at};
        let dir = tmpdir("cliptools-toms");
        let voice_before = demo(&dir).clip(AUDIO);
        let mut fx = toms_fx(&dir);
        let rate = fx.p.sample_rate;
        assert_eq!(rate, 48_000);
        let open = toms_dialog;
        let mut d = open(&fx, None);
        // The SOURCE from the track's name, the snare mic as a reference.
        assert_eq!(d.params[0].value, 0.0);
        assert_eq!(d.data.as_ref().unwrap().refs.len(), 1);
        let Preview::Toms(env, f) = d.preview.clone() else {
            panic!("{:?}", d.preview)
        };
        assert_eq!(f.hits(), 3, "{:?}", f.cands);
        assert!(env.len() <= 12);
        assert!(d.summary(&fx.ctx()).starts_with("3 hits kept"));
        // A mark click closes the second hit, another opens it again.
        let i = f
            .cands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.open())
            .nth(1)
            .unwrap()
            .0;
        d.toggle_mark(i);
        let Preview::Toms(_, f2) = d.preview.clone() else {
            panic!()
        };
        assert_eq!(f2.hits(), 2);
        d.toggle_mark(i);
        let Preview::Toms(env, _) = d.preview.clone() else {
            panic!()
        };
        // APPLY: one op, the tom clip's envelope, not mirrored.
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        let o = ops(&out);
        assert_eq!(o.len(), 1);
        assert!(
            matches!(o[0], Op::SetGainEnv { clip: 501, .. }),
            "{:?}",
            o[0]
        );
        assert_eq!(crate::groups::expand(&fx.p, o[0].clone()).len(), 1);
        let mut h = crate::ops::History::default();
        let before = fx.p.clone();
        h.apply(&mut fx.p, o[0]).unwrap();
        assert_eq!(clip_env(&fx.clip(501)), env);
        assert!(
            clip_env(&fx.clip(511)).is_empty(),
            "the snare keeps its own"
        );
        assert_eq!(fx.clip(AUDIO), voice_before, "other clips unchanged");
        // Serialized and back.
        let js = serde_json::to_string(o[0]).unwrap();
        let back: Op = serde_json::from_str(&js).unwrap();
        assert_eq!(&back, o[0]);
        h.undo(&mut fx.p).expect("undo");
        assert_eq!(fx.p.tracks, before.tracks);
        // PROCESS SELECTION: the second hit only; the rest stays at 0 dB.
        let (a, b) = (rate as u64 * 2, rate as u64 * 5);
        let mut d = open(&fx, Some((a, b)));
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        fx.apply(&out);
        let e = clip_env(&fx.clip(501)).to_vec();
        assert_eq!(env_at(&e, rate as u64), 0.0, "{e:?}");
        assert_eq!(env_at(&e, rate as u64 * 6), 0.0);
        assert!(
            env_at(&e, a + rate as u64 * 2 + rate as u64 / 2) < -30.0,
            "{e:?}"
        );
    }

    // 1.5.2 integ
    /// CLEAN TOMS inside a linked part, through the engine: the tom
    /// clip's copy in the linked part gets the same envelope, the
    /// grouped snare mics (here and in the copy) keep theirs, the parts
    /// stay linked and one undo step takes it all back.
    #[test]
    fn clean_toms_in_a_linked_part_comes_in_its_copy() {
        use crate::model::clip_env;
        let dir = tmpdir("toms-integ-link");
        let mut fx = toms_fx(&dir);
        let end = crate::model::clip_end(&fx.clip(501), &fx.tm);
        let b = fx.tm.next_bar_line(end + 1e-6);
        let to = fx.link_copy(0.0, b, b);
        let copy_of = |fx: &Fx, track: u32| -> Clip {
            fx.p.track(track)
                .unwrap()
                .clips
                .iter()
                .find(|c| (c.start - to).abs() < 1e-6)
                .map(|c| (**c).clone())
                .expect("the copy")
        };
        let mut d = toms_dialog(&fx, None);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        let before = fx.p.clone();
        let mut h = crate::ops::History::default();
        let said = fx.apply_engine(&out, &mut h).expect("applied");
        let env = clip_env(&fx.clip(501)).to_vec();
        assert!(!env.is_empty());
        assert_eq!(clip_env(&copy_of(&fx, 50)).to_vec(), env, "{said:?}");
        assert!(clip_env(&fx.clip(511)).is_empty());
        assert!(clip_env(&copy_of(&fx, 51)).is_empty());
        assert_eq!(fx.linked(), 2);
        h.undo(&mut fx.p).unwrap();
        assert_eq!(fx.p.tracks, before.tracks);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 1.5.2 integ
    /// `sung_demo` synced (the lane's lines laid on the take, applied),
    /// with a second, softer take of the same singing for comping.
    fn synced_demo(dir: &std::path::Path) -> Fx {
        let (mut fx, _) = sung_demo(dir);
        let exe = fake_recognizer(
            dir,
            &[
                "Jag gick ned till sjön i kväll.",
                "Där vinden sover.",
                "Och manen speglar allt jag vill ha.",
            ],
        );
        std::env::set_var("NIRUDAW_NIRUDICTATE", &exe);
        let mut d = ready(&fx, Tool::Lyrics);
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let out = d.key(&enter, &fx.ctx()).expect("applied");
        fx.apply(&out);
        std::env::remove_var("NIRUDAW_NIRUDICTATE");
        let rate = fx.p.sample_rate;
        let (v, _) = crate::lyricsync::tests::sung(&[7, 6, 8], rate);
        let v2: Vec<f32> = v.iter().map(|x| x * 0.6).collect();
        crate::engine::media::write_wav_f32(&fx.dir.join("media/voice-002.wav"), rate, &[&v2, &v2])
            .unwrap();
        let mut c = fx.clip(AUDIO);
        if let ClipData::Audio { takes, .. } = &mut c.data {
            takes.truncate(1);
            takes.push(crate::model::AudioTake {
                file: "media/voice-002.wav".into(),
                src: 0,
            });
        }
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c }).unwrap();
        fx.version += 1;
        fx
    }

    /// The synced lines: (beat, the words' samples).
    fn word_samples(
        p: &crate::model::Project,
        tm: &crate::tempo::TempoMap,
    ) -> Vec<(f64, Vec<f64>)> {
        p.lyrics
            .iter()
            .filter(|l| !l.words.is_empty())
            .map(|l| {
                (
                    l.beat,
                    l.words
                        .iter()
                        .map(|w| tm.beat_to_sample(l.beat + w))
                        .collect(),
                )
            })
            .collect()
    }

    // 1.5.2 integ
    /// Synced words stay on the singing when the tempo changes: a tempo
    /// edit (`Op::Retime`, audio kept in time) and TEMPO FROM PLAYING's
    /// keep-time ops leave every word on its sample; lines that are not
    /// synced (the chord) follow the bars as before.
    #[test]
    fn synced_words_stay_on_the_singing_when_the_tempo_changes() {
        let _g = crate::lyricsync::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tmpdir("lyrics-integ-tempo");
        let mut fx = synced_demo(&dir);
        let was = word_samples(&fx.p, &fx.tm);
        assert_eq!(was.len(), 3);
        let chord =
            |p: &crate::model::Project| p.lyrics.iter().find(|l| l.text == "Dm").unwrap().beat;
        let chord0 = chord(&fx.p);
        let mut time = fx.p.time.clone();
        for t in time.tempo.iter_mut() {
            t.bpm *= 1.25;
        }
        for (name, ops) in [
            (
                "retime",
                vec![Op::Retime {
                    time: time.clone(),
                    step: false,
                }],
            ),
            ("keep time", crate::groove::keep_time_ops(&fx.p, &time, 0.0)),
        ] {
            let mut p = fx.p.clone();
            for o in &ops {
                crate::ops::apply(&mut p, o).unwrap();
            }
            let tm = crate::tempo::TempoMap::new(&p.time, p.sample_rate);
            let now = word_samples(&p, &tm);
            assert_eq!(now.len(), was.len(), "{name}");
            for ((_, a), (_, b)) in was.iter().zip(&now) {
                for (x, y) in a.iter().zip(b) {
                    assert!((x - y).abs() < 1.0, "{name}: a word moved {x} -> {y}");
                }
            }
            if name == "retime" {
                assert_eq!(chord(&p), chord0, "the chord stays on its beat");
            }
        }
        // No tempo change: the lane is bit for bit the same.
        let mut p = fx.p.clone();
        crate::ops::apply(
            &mut p,
            &Op::Retime {
                time: fx.p.time.clone(),
                step: false,
            },
        )
        .unwrap();
        assert_eq!(p.lyrics, fx.p.lyrics);
        fx.p.lyrics.clear();
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 1.5.2 integ
    /// Comping per lyric line after a TIME-row and GO TO session: with
    /// the TIME row on and off, after GO TO jumped away and back, a right
    /// click on take 2's comp lane under line 2 opens line 2's menu, and
    /// its FROM TAKE 2 comps that line only.
    #[test]
    fn comp_per_line_after_the_time_row_and_go_to() {
        use crate::ui::clipmenu::ClipAct;
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::{Mods, Mouse, MouseEv, View};
        use niruaudio::gui::canvas::Fonts;
        let _g = crate::lyricsync::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tmpdir("lyrics-integ-comp");
        let mut fx = synced_demo(&dir);
        let tid = fx.p.find_clip(AUDIO).unwrap().0.id;
        let pc = std::rc::Rc::new(RefCell::new(PeakCache::new()));
        let mut rv = RecordView::new(Default::default(), pc);
        let (w, hh) = (1366.0, 768.0);
        let r = R::new(0.0, 41.0, w, hh - 65.0);
        let draw = |fx: &Fx, rv: &mut RecordView| {
            let mut pm = tiny_skia::Pixmap::new(w as u32, hh as u32).unwrap();
            let mut fonts = Fonts::new();
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            rv.draw(&mut c, r, &fx.ctx());
        };
        let lines: Vec<f64> =
            fx.p.lyrics
                .iter()
                .filter(|l| l.kind == crate::model::LyricKind::Lyric)
                .map(|l| l.beat)
                .collect();
        let c = fx.clip(AUDIO);
        let end = crate::model::clip_end(&c, &fx.tm);
        rv.show_beats(c.start - 0.3, end + 0.3, 1000.0);
        rv.open_comp_lanes(tid);
        let mut h = crate::ops::History::default();
        for (round, (time_row, goto)) in [(true, 1), (false, 3), (true, 5)].into_iter().enumerate()
        {
            fx.ui.time_row = time_row;
            // GO TO far away, then back to the take.
            fx.ui.goto = (goto, end + 400.0);
            draw(&fx, &mut rv);
            fx.ui.goto = (goto + 1, lines[1]);
            draw(&fx, &mut rv);
            let ctx = fx.ctx();
            let (x, y) = rv.comp_lane_point(r, &ctx, AUDIO, lines[1] + 0.5, 1);
            let mut out = Vec::new();
            rv.mouse(
                &Mouse {
                    ev: MouseEv::Down {
                        button: 3,
                        double: false,
                    },
                    x,
                    y,
                    mods: Mods::default(),
                },
                r,
                &ctx,
                &mut out,
            );
            let (title, acts) = rv.clip_menu_acts().expect("a menu");
            assert!(title.starts_with("LINE 2 "), "round {round}: {title}");
            let act = acts
                .iter()
                .find(|a| matches!(a, ClipAct::LyricLine { take: 1, .. }))
                .expect("FROM TAKE 2")
                .clone();
            let mut out = Vec::new();
            crate::ui::clipmenu::act(&act, AUDIO, &ctx, &mut out);
            if round == 0 {
                fx.apply_engine(&out, &mut h).expect("applied");
            }
            let spans = crate::lyricsync::line_spans(&fx.p.lyrics, &fx.clip(AUDIO), &fx.tm);
            assert_eq!(spans.len(), 3);
            let now: Vec<Option<usize>> = spans
                .iter()
                .map(|l| crate::lyricsync::take_of_span(&fx.clip(AUDIO), l.a, l.b))
                .collect();
            assert_eq!(now, vec![Some(0), Some(1), Some(0)], "round {round}");
            rv.close_clip_menu();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 1.5.2 integ
    /// Lyrics and linked parts: syncing the take in a linked part keeps
    /// the link and leaves the copy's lines alone; a line comped there
    /// comes in the copy too (it is the same music); the copy's take can
    /// be synced on its own.
    #[test]
    fn sync_lyrics_and_comp_per_line_in_a_linked_part() {
        let _g = crate::lyricsync::tests::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tmpdir("lyrics-integ-link");
        let (mut fx, _) = sung_demo(&dir);
        let c = fx.clip(AUDIO);
        let tid = fx.p.find_clip(AUDIO).unwrap().0.id;
        let rate = fx.p.sample_rate;
        let (v, _) = crate::lyricsync::tests::sung(&[7, 6, 8], rate);
        let v2: Vec<f32> = v.iter().map(|x| x * 0.6).collect();
        crate::engine::media::write_wav_f32(&fx.dir.join("media/voice-002.wav"), rate, &[&v2, &v2])
            .unwrap();
        let mut c2 = c.clone();
        if let ClipData::Audio { takes, .. } = &mut c2.data {
            takes.truncate(1);
            takes.push(crate::model::AudioTake {
                file: "media/voice-002.wav".into(),
                src: 0,
            });
        }
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c2 }).unwrap();
        fx.version += 1;
        let end = crate::model::clip_end(&c, &fx.tm);
        let a = fx.tm.bar_start(fx.tm.bar_of(c.start).0);
        let b = fx.tm.next_bar_line(end + 1e-6);
        let to = fx.link_copy(a, b, b);
        let copy_id =
            fx.p.track(tid)
                .unwrap()
                .clips
                .iter()
                .find(|x| (x.start - (c.start - a + to)).abs() < 1e-6)
                .expect("the copy")
                .id;
        let lyric_lines = |fx: &Fx, from: f64, until: f64| -> Vec<crate::model::LyricItem> {
            fx.p.lyrics
                .iter()
                .filter(|l| {
                    l.kind == crate::model::LyricKind::Lyric && l.beat >= from && l.beat < until
                })
                .cloned()
                .collect()
        };
        assert_eq!(
            lyric_lines(&fx, to, to + b - a).len(),
            3,
            "the lines copied"
        );
        let copy_before = lyric_lines(&fx, to, to + b - a);
        let heard = [
            "Jag gick ned till sjön i kväll.",
            "Där vinden sover.",
            "Och manen speglar allt jag vill ha.",
        ];
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        let sync = |fx: &mut Fx, clip: u32, h: &mut crate::ops::History| {
            let exe = fake_recognizer(&fx.dir.clone(), &heard);
            std::env::set_var("NIRUDAW_NIRUDICTATE", &exe);
            let ctx = fx.ctx();
            let mut out = Vec::new();
            let mut d = Dialog::new(
                Req {
                    clip,
                    tool: Tool::Lyrics,
                    range: None,
                },
                &ctx,
                &mut out,
            )
            .expect("a dialog");
            while d.busy() {
                d.poll(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(d.err.is_none(), "{:?}", d.err);
            let out = d.key(&enter, &ctx).expect("applied");
            std::env::remove_var("NIRUDAW_NIRUDICTATE");
            fx.apply_engine(&out, h).expect("applied")
        };
        let mut h = crate::ops::History::default();
        let said = sync(&mut fx, AUDIO, &mut h);
        assert_eq!(fx.linked(), 2, "{said:?}");
        let here = lyric_lines(&fx, a, b);
        assert!(here.iter().all(|l| !l.words.is_empty()));
        assert_eq!(
            lyric_lines(&fx, to, to + b - a),
            copy_before,
            "the copy's lines alone"
        );
        // Line 2 from take 2 here: the copy plays it the same.
        let spans = crate::lyricsync::line_spans(&fx.p.lyrics, &fx.clip(AUDIO), &fx.tm);
        let l = &spans[1];
        let n = crate::lyricsync::comp_line(&fx.clip(AUDIO), l.a, l.b, 1).expect("a comp");
        let said = fx
            .apply_engine(&[Action::Op(Op::SetClip { clip: n })], &mut h)
            .expect("applied");
        assert!(said.iter().any(|s| s.contains("CHORUS")), "{said:?}");
        assert_eq!(fx.linked(), 2);
        assert_eq!(fx.clip(copy_id).comp, fx.clip(AUDIO).comp, "mirrored");
        // The copy's take synced on its own: its lines get words, the
        // first part's stay as they were.
        let said = sync(&mut fx, copy_id, &mut h);
        assert_eq!(fx.linked(), 2, "{said:?}");
        assert!(lyric_lines(&fx, to, to + b - a)
            .iter()
            .all(|l| !l.words.is_empty()));
        assert_eq!(lyric_lines(&fx, a, b), here);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 1.10.0 denoise
    /// A guitar through a humming, hissing amp (4 s at 48 kHz): 50 Hz hum
    /// with its harmonics, hiss, notes from 1 s on.
    fn amp_sound() -> Vec<f32> {
        let rate = 48_000u32;
        let n = 4 * rate as usize;
        let mut x = vec![0.0f32; n];
        for (k, f) in [196.0f32, 247.0, 294.0].iter().enumerate() {
            crate::denoise::tests::pluck(&mut x, rate, rate as usize + k * 30_000, *f, 0.3, 0.6);
        }
        let z = crate::denoise::tests::noise(n, 4);
        for (i, v) in x.iter_mut().enumerate() {
            let th = std::f64::consts::TAU * 50.03 * i as f64 / rate as f64;
            let hum: f64 = (1..=6)
                .map(|h| 0.01 / h as f64 * (h as f64 * th).cos())
                .sum();
            *v += hum as f32 + 0.006 * z[i];
        }
        x
    }

    /// The item labelled `label` anywhere in `rows`.
    fn item<A: Clone>(rows: &[Row<A>], label: &str) -> Option<A> {
        rows.iter().find_map(|r| match r {
            Row::Item { label: l, act, .. } if l == label => act.clone(),
            Row::Sub { rows, .. } => item(rows, label),
            _ => None,
        })
    }

    #[test]
    fn denoise_and_hum_open_measure_and_apply_one_step() {
        let dir = tmpdir("denoise-dialog");
        let mut fx = demo(&dir);
        with_sound(&mut fx, &amp_sound());
        let enter = KeyEvent {
            key: Some(Key::Enter),
            ..Default::default()
        };
        // In PROCESS > CLEAN UP, and in PROCESS SELECTION with LEARN NOISE.
        let c = fx.clip(AUDIO);
        let ctx = fx.ctx();
        let rows = rows(&c, &ctx, |a| a);
        assert_eq!(
            item(&rows, "DENOISE..."),
            Some(ToolAct::Open(Tool::Denoise))
        );
        assert_eq!(item(&rows, "REMOVE HUM..."), Some(ToolAct::Open(Tool::Hum)));
        assert_eq!(Tool::Denoise.group(), CLEAN_UP);
        let sel = super::super::clipmenu::Sel::new(AUDIO, 0, 48_000);
        let r = super::super::clipmenu::rows_at(&c, &ctx, None, Some(sel));
        use super::super::clipmenu::ClipAct;
        assert!(matches!(
            item(&r, "LEARN NOISE FROM SELECTION"),
            Some(ClipAct::RangeFx(_, crate::audioedit::RangeFx::LearnNoise))
        ));
        assert!(matches!(
            item(&r, "DENOISE..."),
            Some(ClipAct::ToolRange(_, Tool::Denoise))
        ));
        // DENOISE: the quietest part found and shown, then applied.
        let mut d = ready(&fx, Tool::Denoise);
        let ctx = fx.ctx();
        let s = d.summary(&ctx);
        assert!(s.starts_with("Noise from the quietest 0.5 s at 0:0"), "{s}");
        let hits = d.voc.as_ref().unwrap().hits.clone();
        let noise = hits
            .iter()
            .position(|h| h.kind == crate::vocal::Kind::Noise)
            .expect("the noise stretch is marked");
        assert!(hits[noise].end <= 48_000, "{:?}", hits[noise]);
        // Its mark is not skipped by a click.
        d.vocal_toggle(noise);
        assert!(!d.voc.as_ref().unwrap().hits[noise].skip);
        let out = d.key(&enter, &ctx).expect("applied");
        assert!(ops(&out).is_empty());
        let sent: Vec<&crate::vocal::VocalFx> = out
            .iter()
            .filter_map(|a| match a {
                Action::Send(ToEngine::VocalFx { fx, .. }) => Some(&**fx),
                _ => None,
            })
            .collect();
        assert_eq!(sent.len(), 1);
        let dn = sent[0].denoise.clone().expect("denoise");
        assert_eq!(dn.amount_db, crate::denoise::AMOUNT_DEFAULT);
        assert!(dn.profile.is_none());
        // A learned noise in the project: the window starts on LEARNED
        // and sends it along.
        let prof = crate::denoise::profile(&[amp_sound()], 48_000, 0, 48_000, "AMP").unwrap();
        crate::ops::apply(
            &mut fx.p,
            &Op::SetNoise {
                profile: Some(Box::new(prof.clone())),
            },
        )
        .unwrap();
        let mut d = ready(&fx, Tool::Denoise);
        let ctx = fx.ctx();
        assert_eq!(d.params[0].text(), "LEARNED");
        assert!(
            d.summary(&ctx).starts_with("Noise learned from AMP (1.0 s"),
            "{}",
            d.summary(&ctx)
        );
        let out = d.key(&enter, &ctx).unwrap();
        assert!(out.iter().any(|a| matches!(a,
            Action::Send(ToEngine::VocalFx { fx, .. })
                if fx.denoise.as_ref().and_then(|s| s.profile.as_ref()) == Some(&prof))));
        // The project keeps it (saved and loaded).
        let json = serde_json::to_string(&fx.p).unwrap();
        let back: crate::model::Project = serde_json::from_str(&json).unwrap();
        assert_eq!(back.noise.as_deref(), Some(&prof));
        // REMOVE HUM: the hum measured and named, then applied.
        let mut d = ready(&fx, Tool::Hum);
        let ctx = fx.ctx();
        let s = d.summary(&ctx);
        assert!(s.starts_with("Hum 50.0"), "{s}");
        assert!(s.contains("8 harmonics"), "{s}");
        d.params[0].set(2.0);
        assert_eq!(d.params[0].text(), "AUTO");
        d.update(&ctx);
        while d.busy() {
            d.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let out = d.key(&enter, &ctx).unwrap();
        assert!(out.iter().any(|a| matches!(a,
            Action::Send(ToEngine::VocalFx { fx, .. })
                if fx.hum.is_some_and(|h| h.mains == crate::dehum::Mains::Auto))));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// DENOISE's and REMOVE HUM's windows (`NIRUDAW_SHOTS=<dir>`).
    #[test]
    fn denoise_pictures() {
        use crate::ui::peaks::PeakCache;
        use crate::ui::record::RecordView;
        use crate::ui::view::View;
        use niruaudio::gui::canvas::Fonts;
        let Some(dir_out) = std::env::var_os("NIRUDAW_SHOTS") else {
            return;
        };
        let outd = std::path::PathBuf::from(dir_out);
        std::fs::create_dir_all(&outd).unwrap();
        let dir = tmpdir("denoise-shots");
        let mut fx = demo(&dir);
        with_sound(&mut fx, &amp_sound());
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            for t in [Tool::Denoise, Tool::Hum] {
                let d = ready(&fx, t);
                let ctx = fx.ctx();
                let (w, h) = shot_size();
                let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
                let mut fonts = Fonts::new();
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
                let r = R::new(0.0, 41.0, w, h - 65.0);
                let mut rv = RecordView::new(
                    Default::default(),
                    std::rc::Rc::new(RefCell::new(PeakCache::new())),
                );
                rv.draw(&mut c, r, &ctx);
                d.draw(&mut c, r, &ctx);
                let short = if theme == "niru-noir" {
                    "noir"
                } else {
                    "light"
                };
                let name = t.name().to_lowercase().replace(' ', "-");
                pm.save_png(outd.join(format!("clean-{name}-{short}.png")))
                    .unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

//! The clip menu in Record (a right click on a clip): editing, sound,
//! takes, render and export, loop and part, name and colour. Built as
//! `menu::Row`s; a pick becomes Actions here (or something the view
//! does itself, `Local`).
use super::menu::{swatches, Row};
use super::view::{Action, Ctx};
use crate::audioedit::{RangeEdit, RangeFx};
use crate::clipfx::ClipFx;
use crate::ipc::ToEngine;
use crate::model::{clip_end, Change, Clip, ClipData, Part, Range, FADE_CURVES};
use crate::ops::Op;
use std::cell::RefCell;

thread_local! {
    /// Copied clips (and copied pieces of audio): (track, clip). Record
    /// and Edit share it.
    static CLIPBOARD: RefCell<Vec<(u32, Clip)>> = const { RefCell::new(Vec::new()) };
}

/// What Ctrl+V pastes.
pub fn clipboard() -> Vec<(u32, Clip)> {
    CLIPBOARD.with(|c| c.borrow().clone())
}

pub fn set_clipboard(v: Vec<(u32, Clip)>) {
    CLIPBOARD.with(|c| *c.borrow_mut() = v);
}

/// The clipboard pasted at `at` (the first clip there; one source track
/// pastes onto `to` when given): one undo step.
pub fn paste_ops(at: f64, to: Option<u32>) -> Vec<Op> {
    let clips = clipboard();
    let first = clips.iter().map(|(_, c)| c.start).fold(f64::MAX, f64::min);
    let one = clips.windows(2).all(|w| w[0].0 == w[1].0);
    clips
        .iter()
        .map(|(t, c)| {
            let mut c = c.clone();
            c.id = 0;
            c.start = c.start - first + at;
            let track = match to {
                Some(sel_t) if one => sel_t,
                _ => *t,
            };
            Op::AddClip { track, clip: c }
        })
        .collect()
}

/// A selection inside one audio clip: frames from the clip start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sel {
    pub clip: u32,
    pub f0: u64,
    pub f1: u64,
}

impl Sel {
    pub fn new(clip: u32, a: u64, b: u64) -> Sel {
        Sel {
            clip,
            f0: a.min(b),
            f1: a.max(b),
        }
    }
    pub fn len(&self) -> u64 {
        self.f1 - self.f0
    }
    pub fn is_empty(&self) -> bool {
        self.f1 <= self.f0
    }
}

/// A fade length in the menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fade {
    Off,
    Ms(u32),
    Beats(f64),
}

const FADES: [(&str, Fade); 6] = [
    ("OFF", Fade::Off),
    ("10 MS", Fade::Ms(10)),
    ("50 MS", Fade::Ms(50)),
    ("1/4", Fade::Beats(0.25)),
    ("BEAT", Fade::Beats(1.0)),
    ("BAR", Fade::Beats(-1.0)),
];

const GAINS: [f32; 5] = [-6.0, -3.0, 0.0, 3.0, 6.0];

// 1.5.2 lyrics
/// LYRIC LINES: per lyric line over the clip, the take it comes from.
pub fn lyric_line_rows(clip: &Clip, ctx: &Ctx) -> Option<Row<ClipAct>> {
    if clip.is_midi() || clip.takes() < 2 {
        return None;
    }
    let spans = crate::lyricsync::line_spans(&ctx.project.lyrics, clip, ctx.tm);
    if spans.is_empty() {
        return None;
    }
    let v = spans
        .iter()
        .map(|l| Row::sub(line_label(l), line_take_rows(clip, l)))
        .collect();
    Some(Row::sub(format!("LYRIC LINES ({})", spans.len()), v))
}

// 1.5.2 lyrics
/// "LINE 3  WORDS OF IT..." (a line's row and menu title).
pub fn line_label(l: &crate::lyricsync::LineSpan) -> String {
    let t: String = l.text.chars().take(28).collect();
    let more = if l.text.chars().count() > 28 {
        "..."
    } else {
        ""
    };
    format!("LINE {}  {}{more}", l.number, t.to_uppercase())
}

// 1.5.2 lyrics
/// The FROM TAKE rows of a lyric line (the take playing it ticked).
pub fn line_take_rows(clip: &Clip, l: &crate::lyricsync::LineSpan) -> Vec<Row<ClipAct>> {
    let now = crate::lyricsync::take_of_span(clip, l.a, l.b);
    (0..clip.takes())
        .map(|k| {
            Row::item(
                format!("FROM {}", crate::taketools::label(clip, k)),
                ClipAct::LyricLine {
                    number: l.number,
                    a: l.a,
                    b: l.b,
                    take: k,
                },
            )
            .ticked(now == Some(k))
        })
        .collect()
}

/// What a row of the clip menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum ClipAct {
    Split,
    /// Split where the menu was opened (beat).
    SplitAt(f64),
    /// An edit of the selection.
    Range(Sel, RangeEdit),
    /// An edit of the selection the engine renders or measures.
    RangeFx(Sel, RangeFx),
    /// Copy (false) or cut (true) the selection.
    RangeCopy(Sel, bool),
    /// The transport loop over the selection.
    RangeLoop(Sel),
    /// Paste the clipboard at the play position.
    Paste,
    /// Snap splits and trims to zero crossings.
    Zero(bool),
    Duplicate,
    Join,
    /// 1.6.2 snap: one clip from the selected ones (audio rendered).
    Glue,
    Delete,
    Mute(bool),
    /// 1.19 editx: LOCK (true) or UNLOCK the clips.
    Lock(bool),
    // 1.16 feel
    /// BAKE FEEL (0), RESTORE PRE-FEEL (1), DISCARD PRE-FEEL (2), FEEL
    /// OFF FOR CLIP (3), FEEL ON FOR CLIP (4).
    Feel(u8),
    FadeIn(Fade),
    FadeOut(Fade),
    Curve(u8),
    Gain(f32),
    Normalize,
    // 1.19 export
    /// NORMALIZE to this many LUFS (integrated).
    NormLufs(i8),
    /// NORMALIZE: MATCH SELECTED (every clip as loud as the first).
    NormMatch,
    /// ANALYSE LOUDNESS of the clips.
    AnalyseLoud,
    Fx(ClipFx),
    Take(usize),
    CompLanes,
    // 1.11.0 proj
    /// A COMPS row (`comps_ui`).
    Comp(super::comps_ui::CompAct),
    // 1.5.2 lyrics
    /// Lyric line `number` (1..) from `take`: the comp swiped over its
    /// span `a..b` (frames of the clip).
    LyricLine {
        number: usize,
        a: f64,
        b: f64,
        take: usize,
    },
    DropTakes,
    /// DELETE UNUSED TAKES IN ALL CLIPS.
    DropTakesAll,
    /// Stars (0..=5) for a take.
    TakeStars(usize, u8),
    /// A take's colour (255: none).
    TakeColor(usize, u8),
    /// Every take on a track of its own.
    TakesToTracks,
    /// Delete the files of deleted takes (the confirm menu's choice).
    DeleteMedia {
        files: Vec<String>,
        undo: bool,
        versions: bool,
    },
    /// Keep them.
    KeepMedia,
    Render,
    Export,
    ExportMidi,
    SetLoop,
    MakePart,
    Repeat(u32),
    Rename,
    Color(u8),
    TrackColor,
    Edit,
    ShowFile,
    /// 1.6.3: SETTINGS > TIME, where zero crossings and ON TOP are.
    Settings,
    /// A PROCESS row (`cliptools`).
    Tool(super::cliptools::ToolAct),
    /// A PROCESS tool on the selection only.
    ToolRange(Sel, super::cliptools::Tool),
    /// A comp boundary's crossfade (at its offset): length (ms), shape.
    Xf {
        at: f64,
        ms: f32,
        curve: u8,
    },
    // 1.5.0 left
    /// The CLIP MARKS row: where a recording clipped.
    Mark(MarkAct),
}

/// The CLIP MARKS submenu's choices (1.5.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MarkAct {
    /// The clip's next (true) or previous mark from the play position.
    Step(bool),
    /// Mark `k` (0-based) at a beat.
    Go(usize, f64),
    /// The marks of every take of the clip forgotten.
    Clear,
    // 1.5.1 tune
    /// The clip's next (true) or previous tuning mark.
    TuneStep(bool),
    /// Tuning mark `k` (0-based) at a beat.
    TuneGo(usize, f64),
    /// The tuning marks of every take of the clip forgotten.
    TuneClear,
}

/// The most marks the CLIP MARKS submenu lists one by one.
const MARK_ROWS: usize = 12;

/// The CLIP MARKS row of an audio clip whose playing take clipped while
/// it was recorded (none without marks).
fn mark_rows(clip: &Clip, ctx: &Ctx) -> Option<Row<ClipAct>> {
    let marks = crate::recsafety::clip_marks(ctx.project, ctx.tm, clip.id);
    // 1.5.1 tune: TUNING CHECK's marks have their part of the row.
    let tunes = crate::tuning::timeline(ctx.project, ctx.tm, clip.id);
    if marks.is_empty() && tunes.is_empty() {
        return None;
    }
    if marks.is_empty() {
        let v = tune_rows(&tunes, ctx);
        return Some(Row::sub(format!("CLIP MARKS ({} TUNING)", tunes.len()), v));
    }
    let mut v = vec![
        Row::item("NEXT CLIP MARK", ClipAct::Mark(MarkAct::Step(true)))
            .key(key(ctx, "next_clip_mark")),
        Row::item("PREVIOUS CLIP MARK", ClipAct::Mark(MarkAct::Step(false)))
            .key(key(ctx, "prev_clip_mark")),
        Row::Sep,
    ];
    for (k, b) in marks.iter().enumerate().take(MARK_ROWS) {
        let (bar, count, _) = ctx.tm.bar_of(*b);
        v.push(Row::item(
            format!("MARK {}  AT {}.{}", k + 1, bar + 1, count + 1),
            ClipAct::Mark(MarkAct::Go(k, *b)),
        ));
    }
    if marks.len() > MARK_ROWS {
        v.push(Row::off(format!("{} MORE", marks.len() - MARK_ROWS)));
    }
    v.push(Row::Sep);
    v.push(Row::item(
        "CLEAR THE CLIP MARKS",
        ClipAct::Mark(MarkAct::Clear),
    ));
    if tunes.is_empty() {
        return Some(Row::sub(format!("CLIP MARKS ({})", marks.len()), v));
    }
    v.push(Row::Sep);
    v.extend(tune_rows(&tunes, ctx));
    Some(Row::sub(
        format!("CLIP MARKS ({} + {} TUNING)", marks.len(), tunes.len()),
        v,
    ))
}

// 1.5.1 tune
/// The tuning part of the CLIP MARKS row: next, previous, each mark with
/// its note and cents, clear.
fn tune_rows(tunes: &[(f64, f64, crate::model::TuneMark)], ctx: &Ctx) -> Vec<Row<ClipAct>> {
    let mut v = vec![
        Row::item("NEXT TUNING MARK", ClipAct::Mark(MarkAct::TuneStep(true))),
        Row::item(
            "PREVIOUS TUNING MARK",
            ClipAct::Mark(MarkAct::TuneStep(false)),
        ),
        Row::Sep,
    ];
    for (k, (b, _, m)) in tunes.iter().enumerate().take(MARK_ROWS) {
        let (bar, count, _) = ctx.tm.bar_of(*b);
        v.push(Row::item(
            format!(
                "{} {:+.0} CENTS  AT {}.{}",
                nirutuner::tunings::note_name(m.note),
                m.cents,
                bar + 1,
                count + 1
            ),
            ClipAct::Mark(MarkAct::TuneGo(k, *b)),
        ));
    }
    if tunes.len() > MARK_ROWS {
        v.push(Row::off(format!("{} MORE", tunes.len() - MARK_ROWS)));
    }
    v.push(Row::Sep);
    v.push(Row::item(
        "CLEAR THE TUNING MARKS",
        ClipAct::Mark(MarkAct::TuneClear),
    ));
    v
}

/// A CLIP MARKS choice for clip `clip`.
fn mark_act(m: MarkAct, clip: u32, ctx: &Ctx, out: &mut Vec<Action>) {
    let marks = crate::recsafety::clip_marks(ctx.project, ctx.tm, clip);
    let go = |k: usize, b: f64, out: &mut Vec<Action>| {
        out.push(Action::Send(ToEngine::Transport {
            cmd: crate::ipc::TransportCmd::Locate { beat: b },
        }));
        out.push(Action::Say(format!(
            "clip mark {} of {} in this clip",
            k + 1,
            marks.len()
        )));
    };
    // 1.5.1 tune
    let tunes: Vec<f64> = crate::tuning::timeline(ctx.project, ctx.tm, clip)
        .iter()
        .map(|t| t.0)
        .collect();
    let tune_go = |k: usize, b: f64, out: &mut Vec<Action>| {
        out.push(Action::Send(ToEngine::Transport {
            cmd: crate::ipc::TransportCmd::Locate { beat: b },
        }));
        out.push(Action::Say(format!(
            "tuning mark {} of {} in this clip",
            k + 1,
            tunes.len()
        )));
    };
    match m {
        MarkAct::TuneStep(fwd) => match crate::recsafety::step_mark(&tunes, ctx.status.beat, fwd) {
            Some((k, b)) => tune_go(k, b, out),
            None => out.push(Action::Say("no tuning marks in this clip".into())),
        },
        MarkAct::TuneGo(k, b) => tune_go(k, b, out),
        MarkAct::TuneClear => {
            let Some((_, c)) = ctx.project.find_clip(clip) else {
                return;
            };
            let mut n = (**c).clone();
            for i in n.x.info.iter_mut() {
                i.tune.clear();
            }
            while n.x.info.last().is_some_and(|i| *i == Default::default()) {
                n.x.info.pop();
            }
            if n != **c {
                out.push(Action::Op(Op::SetClip { clip: n }));
                out.push(Action::Say(
                    "tuning marks cleared (Ctrl+Z brings them back)".into(),
                ));
            }
        }
        MarkAct::Step(fwd) => match crate::recsafety::step_mark(&marks, ctx.status.beat, fwd) {
            Some((k, b)) => go(k, b, out),
            None => out.push(Action::Say("no clip marks in this clip".into())),
        },
        MarkAct::Go(k, b) => go(k, b, out),
        MarkAct::Clear => {
            let Some((_, c)) = ctx.project.find_clip(clip) else {
                return;
            };
            let mut n = (**c).clone();
            for i in n.x.info.iter_mut() {
                i.clips.clear();
            }
            if n != **c {
                out.push(Action::Op(Op::SetClip { clip: n }));
                out.push(Action::Say(
                    "clip marks cleared (Ctrl+Z brings them back)".into(),
                ));
            }
        }
    }
}

/// The menu of a comp boundary's crossfade at offset `at`: its length,
/// its shape, back to the default.
pub fn xf_rows(at: f64, ms: f32, curve: u8) -> Vec<Row<ClipAct>> {
    let lens = [5.0f32, 10.0, 20.0, 40.0, 80.0, 200.0];
    let on = lens.iter().position(|l| (l - ms).abs() < 0.5);
    let mut v = vec![Row::chips(
        "LENGTH MS",
        lens.iter()
            .map(|l| (format!("{l:.0}"), ClipAct::Xf { at, ms: *l, curve }))
            .collect(),
        on,
    )];
    v.push(Row::Sep);
    for (k, name) in crate::model::FADE_CURVES.iter().enumerate() {
        let label = if k == 1 {
            "SMOOTH (EQUAL POWER)".to_string()
        } else {
            name.to_string()
        };
        v.push(
            Row::item(
                label,
                ClipAct::Xf {
                    at,
                    ms,
                    curve: k as u8,
                },
            )
            .ticked(curve as usize == k),
        );
    }
    v.push(Row::Sep);
    v.push(Row::item(
        "DEFAULT (20 MS SMOOTH)",
        ClipAct::Xf {
            at,
            ms: crate::comp::XF_DEFAULT_MS,
            curve: crate::comp::XF_DEFAULT_CURVE,
        },
    ));
    v
}

/// What the view does itself after a pick.
#[derive(Clone, Debug, PartialEq)]
pub enum Local {
    None,
    Rename(u32),
    CompLanes(u32),
    // 1.11.0 proj
    /// A field for the name of comp `i` of clip `id`.
    RenameComp(u32, usize),
    /// The export menu for these clips of a track.
    Export(u32, Vec<u32>),
    /// Colour these clips (255: the track's colour).
    Color(Vec<u32>, u8),
    /// The selection was cut or deleted: it is gone.
    ClearSel,
}

/// The key shown beside a row: the keymap's (changed keys too), or none.
fn key(ctx: &Ctx, id: &str) -> String {
    let l = ctx.ui.keys.label(id);
    if l == "no key" {
        String::new()
    } else {
        l
    }
}

/// The clips a pick works on: the selection when `clip` is in it, else
/// `clip` alone.
pub fn targets(clip: u32, ctx: &Ctx) -> Vec<u32> {
    if ctx.ui.clips.contains(&clip) {
        ctx.ui.clips.clone()
    } else {
        vec![clip]
    }
}

fn audio_fades(c: &Clip) -> Option<(u64, u64, u64, f32, u8)> {
    match &c.data {
        ClipData::Audio {
            frames,
            fade_in,
            fade_out,
            gain_db,
            fade_curve,
            ..
        } => Some((*frames, *fade_in, *fade_out, *gain_db, *fade_curve)),
        _ => None,
    }
}

fn fade_frames(f: Fade, c: &Clip, ctx: &Ctx) -> u64 {
    let rate = ctx.project.sample_rate as f64;
    match f {
        Fade::Off => 0,
        Fade::Ms(ms) => (ms as f64 * rate / 1000.0).round() as u64,
        Fade::Beats(b) => {
            let b = if b < 0.0 { ctx.tm.bar_len(c.start) } else { b };
            (ctx.tm.beat_to_sample(c.start + b) - ctx.tm.beat_to_sample(c.start))
                .round()
                .max(0.0) as u64
        }
    }
}

/// Which fade chip is the clip's (when one matches).
fn fade_on(frames: u64, c: &Clip, ctx: &Ctx) -> Option<usize> {
    FADES
        .iter()
        .position(|(_, f)| (fade_frames(*f, c, ctx) as i64 - frames as i64).abs() <= 1)
}

/// The rows of the menu for a right click on `clip`.
// 1.6.3 rec
/// JOIN merges MIDI clips as they are (nothing rendered, gaps stay
/// empty); GLUE makes one new clip over them and renders audio.
pub const JOIN_LABEL: &str = "JOIN MIDI CLIPS (NO RENDER)";
pub const GLUE_LABEL: &str = "GLUE INTO ONE CLIP (RENDER)";

pub fn rows(clip: &Clip, ctx: &Ctx) -> Vec<Row<ClipAct>> {
    rows_at(clip, ctx, None, None)
}

/// The rows for a right click at beat `here` (None: no mouse place) with
/// a selection inside the clip (`sel`): the selection's rows first, the
/// clip's under CLIP.
pub fn rows_at(clip: &Clip, ctx: &Ctx, here: Option<f64>, sel: Option<Sel>) -> Vec<Row<ClipAct>> {
    rows_across(clip, ctx, here, sel, 0)
}

/// `rows_at` for a selection that reaches `others` more clips (1.4.1):
/// its edits work on all of them.
pub fn rows_across(
    clip: &Clip,
    ctx: &Ctx,
    here: Option<f64>,
    sel: Option<Sel>,
    others: usize,
) -> Vec<Row<ClipAct>> {
    let mut v = clip_rows(clip, ctx, here);
    if clip.is_midi() {
        return v;
    }
    // 1.6.3: zero crossings and ON TOP are settings (SETTINGS > TIME).
    v.push(Row::item("AUDIO EDITING SETTINGS...", ClipAct::Settings));
    let Some(s) = sel.filter(|s| s.clip == clip.id && !s.is_empty()) else {
        if !clipboard().is_empty() {
            v.insert(
                4,
                Row::item("PASTE AT THE PLAY POSITION", ClipAct::Paste).key("Ctrl+V"),
            );
        }
        return v;
    };
    let secs = s.len() as f64 / ctx.project.sample_rate.max(1) as f64;
    let mut r = vec![
        Row::off(if others > 0 {
            format!("SELECTION {secs:.2} S ON {} CLIPS", others + 1)
        } else {
            format!("SELECTION {secs:.2} S")
        }),
        Row::item("SPLIT AT ITS EDGES", ClipAct::Range(s, RangeEdit::Split)).key("S"),
        Row::item(
            "DELETE (CLOSE THE GAP)",
            ClipAct::Range(s, RangeEdit::Delete),
        )
        .key("Delete"),
        Row::item("SILENCE", ClipAct::Range(s, RangeEdit::Silence)).key("Shift+Delete"),
        Row::item("CUT", ClipAct::RangeCopy(s, true)).key("Ctrl+X"),
        Row::item("COPY", ClipAct::RangeCopy(s, false)).key("Ctrl+C"),
        Row::when(
            "PASTE AT THE PLAY POSITION",
            !clipboard().is_empty(),
            ClipAct::Paste,
        )
        .key("Ctrl+V"),
        Row::item("CROP TO SELECTION", ClipAct::Range(s, RangeEdit::Crop)),
        Row::chips(
            "GAIN DB",
            [-6.0f32, -3.0, 3.0, 6.0]
                .iter()
                .map(|g| (format!("{g:+.0}"), ClipAct::Range(s, RangeEdit::Gain(*g))))
                .collect(),
            None,
        ),
        Row::item("NORMALIZE", ClipAct::RangeFx(s, RangeFx::Normalize)),
        Row::chips(
            "FADE",
            vec![
                ("IN".to_string(), ClipAct::Range(s, RangeEdit::FadeIn)),
                ("OUT".to_string(), ClipAct::Range(s, RangeEdit::FadeOut)),
            ],
            None,
        ),
        Row::item("REVERSE", ClipAct::RangeFx(s, RangeFx::Reverse)),
        Row::item("LOOP SELECTION", ClipAct::RangeLoop(s)),
    ];
    // The PROCESS tools that work on a part of a clip.
    use super::cliptools::Tool;
    let tools: Vec<(Tool, Row<ClipAct>)> = [
        Tool::Strip,
        Tool::Slice,
        Tool::Quantize,
        // 1.11.0 quant2, tempo-from
        Tool::Timing,
        Tool::TempoTrack,
        Tool::Beats,
        Tool::Breaths,
        Tool::Ride,
        // 1.5.2 toms
        Tool::Toms,
        Tool::Tempo,
        Tool::Pitch,
        // 1.5.1 align
        Tool::Align,
        Tool::Tighten,
        Tool::Phase,
        Tool::BestTake,
        Tool::Instrument,
        // 1.5.1 vocal
        Tool::TameEss,
        Tool::TamePlosives,
        Tool::RemoveClicks,
        Tool::CleanVocal,
        Tool::Drums, // 1.5.2 drums
        // 1.10.0 texture
        Tool::RevVerb,
        Tool::TapeStop,
        Tool::TapeStart,
        Tool::Varispeed,
        Tool::Freeze,
        Tool::Lofi,
        // 1.10.0 denoise
        Tool::Denoise,
        Tool::Hum,
        Tool::Stems, // 1.21 stems
    ]
    .into_iter()
    .filter(|t| *t != Tool::BestTake || clip.takes() > 1)
    .map(|t| {
        (
            t,
            Row::item(format!("{}...", t.name()), ClipAct::ToolRange(s, t)),
        )
    })
    .collect();
    // 1.6.3: in the same groups as the clip's PROCESS.
    // 1.10.0 denoise: the noise of the selection kept for DENOISE.
    let learn = vec![(
        super::cliptools::CLEAN_UP,
        Row::item(
            "LEARN NOISE FROM SELECTION",
            ClipAct::RangeFx(s, RangeFx::LearnNoise),
        ),
    )];
    let tools = super::cliptools::grouped(tools, learn);
    r.push(Row::sub(
        if others > 0 {
            "PROCESS SELECTION (THIS CLIP)"
        } else {
            "PROCESS SELECTION"
        },
        tools,
    ));
    r.push(Row::Sep);
    r.push(Row::sub("CLIP", v));
    r
}

fn clip_rows(clip: &Clip, ctx: &Ctx, here: Option<f64>) -> Vec<Row<ClipAct>> {
    let ids = targets(clip.id, ctx);
    let at = ctx.status.beat;
    let clips: Vec<&Clip> = ids
        .iter()
        .filter_map(|id| ctx.project.find_clip(*id).map(|(_, c)| &**c))
        .collect();
    let can_split = clips
        .iter()
        .any(|c| c.start < at && clip_end(c, ctx.tm) > at);
    let one_track = ids
        .iter()
        .filter_map(|id| ctx.project.find_clip(*id).map(|(t, _)| t.id))
        .collect::<std::collections::HashSet<_>>()
        .len()
        == 1;
    let here = here.filter(|b| *b > clip.start && *b < clip_end(clip, ctx.tm));
    let midi = clips.iter().filter(|c| c.is_midi()).count();
    let mut v = vec![
        match here {
            Some(b) => Row::item("SPLIT HERE", ClipAct::SplitAt(b)).key("S"),
            None => Row::when("SPLIT AT CURSOR", can_split, ClipAct::Split).key("S"),
        },
        Row::item("DUPLICATE", ClipAct::Duplicate).key("Ctrl+D"),
        // 1.6.3: what each one does, in its name.
        Row::when(JOIN_LABEL, midi >= 2 && one_track, ClipAct::Join).key("J"),
        Row::when(GLUE_LABEL, ids.len() >= 2 && one_track, ClipAct::Glue).key("Ctrl+J"),
        Row::item("DELETE", ClipAct::Delete).key(key(ctx, "delete")),
        Row::Sep,
        Row::item(
            if clip.mute {
                "UNMUTE CLIP"
            } else {
                "MUTE CLIP"
            },
            ClipAct::Mute(!clip.mute),
        ),
        // 1.19 editx
        Row::item(
            if clip.x.lock { "UNLOCK" } else { "LOCK" },
            ClipAct::Lock(!clip.x.lock),
        )
        .key(key(ctx, "lock")),
    ];
    // 1.16 feel: a MIDI clip of a track in the FEEL band.
    let in_band = ctx
        .project
        .find_clip(clip.id)
        .is_some_and(|(t, _)| t.x.feel.is_some());
    if clip.is_midi() && (in_band || clip.x.pre_feel.is_some()) {
        let on = ctx.project.feel.as_ref().is_some_and(|f| f.on);
        if !clip.x.feel_off {
            v.push(Row::when("BAKE FEEL INTO CLIP", on, ClipAct::Feel(0)));
            v.push(Row::item("FEEL OFF FOR CLIP", ClipAct::Feel(3)));
        } else if clip.x.pre_feel.is_none() {
            v.push(Row::item("FEEL ON FOR CLIP", ClipAct::Feel(4)));
        }
        if clip.x.pre_feel.is_some() {
            v.push(Row::item("RESTORE PRE-FEEL", ClipAct::Feel(1)));
            v.push(Row::item("DISCARD PRE-FEEL", ClipAct::Feel(2)));
        }
    }
    if let Some((_, fi, fo, gain, curve)) = audio_fades(clip) {
        v.push(Row::sub(
            "FADES",
            vec![
                Row::chips(
                    "FADE IN",
                    FADES
                        .iter()
                        .map(|(n, f)| (n.to_string(), ClipAct::FadeIn(*f)))
                        .collect(),
                    fade_on(fi, clip, ctx),
                ),
                Row::chips(
                    "FADE OUT",
                    FADES
                        .iter()
                        .map(|(n, f)| (n.to_string(), ClipAct::FadeOut(*f)))
                        .collect(),
                    fade_on(fo, clip, ctx),
                ),
                Row::chips(
                    "CURVE",
                    FADE_CURVES
                        .iter()
                        .enumerate()
                        .map(|(k, n)| (n.to_string(), ClipAct::Curve(k as u8)))
                        .collect(),
                    Some(curve as usize),
                ),
            ],
        ));
        v.push(Row::chips(
            "GAIN DB",
            GAINS
                .iter()
                .map(|g| {
                    (
                        if *g == 0.0 {
                            "0".to_string()
                        } else {
                            format!("{g:+.0}")
                        },
                        ClipAct::Gain(*g),
                    )
                })
                .collect(),
            GAINS.iter().position(|g| (g - gain).abs() < 0.05),
        ));
    }
    v.push(Row::item("NORMALIZE", ClipAct::Normalize));
    // 1.19 export: LOUDNESS: NORMALIZE to a loudness or to the first
    // clip, and ANALYSE LOUDNESS (one row, so the menu fits 720 lines).
    let audio = clips.iter().filter(|c| !c.is_midi()).count();
    if audio > 0 {
        let mut norm: Vec<Row<ClipAct>> = [-14i8, -18, -23]
            .iter()
            .map(|l| Row::item(format!("NORMALIZE TO {l} LUFS"), ClipAct::NormLufs(*l)))
            .collect();
        norm.push(if audio > 1 {
            Row::item(
                "MATCH SELECTED (NORMALIZE TO THE FIRST)",
                ClipAct::NormMatch,
            )
        } else {
            Row::off("MATCH SELECTED (NORMALIZE TO THE FIRST)")
        });
        norm.push(Row::item("ANALYSE LOUDNESS", ClipAct::AnalyseLoud));
        v.push(Row::sub("LOUDNESS", norm));
    }
    v.push(Row::item("REVERSE", ClipAct::Fx(ClipFx::Reverse)));
    v.push(Row::sub(
        "CLIP FX",
        ClipFx::menu()
            .into_iter()
            .map(|fx| Row::item(fx.name().to_uppercase(), ClipAct::Fx(fx)))
            .collect(),
    ));
    let tools = super::cliptools::rows(clip, ctx, ClipAct::Tool);
    if !tools.is_empty() {
        v.push(Row::sub("PROCESS", tools));
    }
    if clip.takes() > 1 {
        let t = super::taketools::rows(clip, &key(ctx, "comp_lanes"));
        v.push(Row::sub(format!("TAKES ({})", clip.takes()), t));
        // 1.11.0 proj
        v.push(super::comps_ui::sub_row(
            clip,
            None,
            &key(ctx, "cycle_comp"),
        ));
        // 1.5.2 lyrics
        if let Some(r) = lyric_line_rows(clip, ctx) {
            v.push(r);
        }
    } else {
        v.push(Row::off("TAKES"));
    }
    if let Some(r) = mark_rows(clip, ctx) {
        v.push(r);
    }
    v.push(Row::Sep);
    v.push(Row::item("RENDER CLIP", ClipAct::Render));
    v.push(Row::item("EXPORT CLIP...", ClipAct::Export));
    if clips.iter().any(|c| c.is_midi()) {
        v.push(Row::item("EXPORT AS MIDI FILE", ClipAct::ExportMidi));
    }
    v.push(Row::item("SET LOOP TO CLIP", ClipAct::SetLoop));
    v.push(Row::item("MAKE PART FROM CLIP", ClipAct::MakePart));
    let looped = matches!(
        clip.data,
        ClipData::Midi {
            looped: Some(_),
            ..
        }
    ) || crate::audioedit::repeats(clip);
    let mut reps: Vec<(String, ClipAct)> = [2u32, 4, 8]
        .iter()
        .map(|n| (format!("X{n}"), ClipAct::Repeat(*n)))
        .collect();
    if looped {
        reps.push(("OFF".into(), ClipAct::Repeat(1)));
    }
    v.push(Row::chips("LOOP/REPEAT", reps, None));
    v.push(Row::Sep);
    v.push(Row::item("RENAME", ClipAct::Rename).key(key(ctx, "rename_clip")));
    v.push(Row::sub(
        "COLOUR",
        vec![
            swatches(clip.color, ClipAct::Color),
            Row::item("THE TRACK'S COLOUR", ClipAct::TrackColor).ticked(clip.color.is_none()),
        ],
    ));
    v.push(Row::item("OPEN IN EDIT", ClipAct::Edit).key("Enter"));
    if !clip.is_midi() {
        v.push(Row::item("SHOW FILE", ClipAct::ShowFile));
    }
    v
}

fn set_clips(ops: Vec<Op>, out: &mut Vec<Action>) {
    match ops.len() {
        0 => {}
        1 => out.extend(ops.into_iter().map(Action::Op)),
        _ => out.push(Action::Op(Op::Batch { ops })),
    }
}

/// Every target clip changed by `f` (None: left alone), one undo step.
fn each(ids: &[u32], ctx: &Ctx, out: &mut Vec<Action>, mut f: impl FnMut(&mut Clip) -> bool) {
    let mut ops = Vec::new();
    for id in ids {
        if let Some((_, c)) = ctx.project.find_clip(*id) {
            let mut n = (**c).clone();
            if f(&mut n) {
                ops.push(Op::SetClip { clip: n });
            }
        }
    }
    set_clips(ops, out);
}

/// The span (start, end) of these clips in beats.
fn span(ids: &[u32], ctx: &Ctx) -> Option<(f64, f64)> {
    let mut s = f64::MAX;
    let mut e = f64::MIN;
    for id in ids {
        if let Some((_, c)) = ctx.project.find_clip(*id) {
            s = s.min(c.start);
            e = e.max(clip_end(c, ctx.tm));
        }
    }
    (e > s).then_some((s, e))
}

/// The clip with only the takes it uses (indices renumbered; the take
/// info follows its take).
pub fn drop_unused_takes(c: &Clip) -> Clip {
    crate::taketools::drop_unused(c).0
}

/// MIDI velocities scaled so the loudest note is 127.
pub fn normalize_midi(c: &mut Clip) -> bool {
    let Some(t) = c.midi_mut() else {
        return false;
    };
    let top = t.notes.iter().map(|n| n.3).max().unwrap_or(0);
    if top == 0 || top >= 127 {
        return false;
    }
    let f = 127.0 / top as f32;
    for n in t.notes.iter_mut() {
        n.3 = ((n.3 as f32 * f).round() as u8).clamp(1, 127);
    }
    true
}

/// A new part over (start, end): in the room the other parts leave.
pub fn part_over(start: f64, end: f64, name: &str, ctx: &Ctx) -> Option<Vec<Part>> {
    let mut parts = ctx.project.parts.clone();
    let mut s = start;
    let mut e = end;
    for p in &parts {
        if p.start <= s && p.end > s {
            s = p.end;
        }
        if p.start > s && p.start < e {
            e = p.start;
        }
    }
    if e - s < 1e-6 {
        return None;
    }
    let id = parts
        .iter()
        .map(|p| p.id)
        .max()
        .unwrap_or(0)
        .max(ctx.project.next_id + 2000)
        + 1;
    let name = if name.trim().is_empty() {
        format!("PART {}", parts.len() + 1)
    } else {
        name.trim().to_uppercase()
    };
    parts.push(Part {
        id,
        name,
        start: s,
        end: e,
        hold: false,
        change: Change::Bar,
        fade_ms: 0,
        color: parts.len() as u8,
    });
    parts.sort_by(|a, b| a.start.total_cmp(&b.start));
    Some(parts)
}

/// Open a text file in NIRUNOTE (or the desktop's editor), detached
/// from NIRUDAW (ASSIST's recipes).
pub fn open_file(path: &std::path::Path) {
    if cfg!(test) {
        return;
    }
    let ed = if on_path("nirunote") {
        "nirunote"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new("sh")
        .arg("-c")
        .arg("\"$0\" \"$1\" >/dev/null 2>&1 &")
        .arg(ed)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Show `path`'s folder in NIRUFM (or the desktop's file manager),
/// detached from NIRUDAW.
pub fn show_file(path: &std::path::Path) {
    if cfg!(test) {
        return;
    }
    let dir = path.parent().unwrap_or(path).to_path_buf();
    let fm = if on_path("nirufm") {
        "nirufm"
    } else {
        "xdg-open"
    };
    // Through sh with &: sh ends at once and the file manager is no
    // child of ours (nothing to reap).
    let _ = std::process::Command::new("sh")
        .arg("-c")
        .arg("\"$0\" \"$1\" >/dev/null 2>&1 &")
        .arg(fm)
        .arg(&dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

pub fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| {
            let f = d.join(bin);
            f.is_file()
        })
    })
}

/// Do what was picked for `ids` (the clip right-clicked is `clip`).
pub fn act(a: &ClipAct, clip: u32, ctx: &Ctx, out: &mut Vec<Action>) -> Local {
    let ids = targets(clip, ctx);
    let p = ctx.project;
    match a {
        ClipAct::Split => {
            let at = ctx.status.beat;
            let ids: Vec<u32> = ids
                .iter()
                .copied()
                .filter(|id| {
                    p.find_clip(*id)
                        .is_some_and(|(_, c)| c.start < at && clip_end(c, ctx.tm) > at)
                })
                .collect();
            if ids.is_empty() {
                out.push(Action::Say(
                    "the play position is not inside the clip".into(),
                ));
            } else {
                out.push(Action::Op(Op::SplitClips { ids, at }));
            }
        }
        ClipAct::SplitAt(b) => {
            let at = zero_beat(clip, *b, ctx);
            let ids: Vec<u32> = ids
                .iter()
                .copied()
                .filter(|id| {
                    p.find_clip(*id)
                        .is_some_and(|(_, c)| c.start < at && clip_end(c, ctx.tm) > at)
                })
                .collect();
            if !ids.is_empty() {
                out.push(Action::Op(Op::SplitClips { ids, at }));
            }
        }
        ClipAct::Range(s, e) => {
            if let Some((t, c)) = p.find_clip(s.clip) {
                let s = zero_sel(c, *s, ctx);
                let ops = crate::audioedit::range_ops(t.id, c, s.f0, s.f1, *e, ctx.tm);
                set_clips(ops, out);
                if matches!(e, RangeEdit::Delete | RangeEdit::Silence | RangeEdit::Crop) {
                    out.push(Action::Redraw);
                    return Local::ClearSel;
                }
            }
        }
        ClipAct::RangeFx(s, fx) => {
            if let Some((_, c)) = p.find_clip(s.clip) {
                let s = zero_sel(c, *s, ctx);
                out.push(Action::Send(ToEngine::RangeFx {
                    clip: s.clip,
                    f0: s.f0,
                    f1: s.f1,
                    fx: *fx,
                }));
            }
        }
        ClipAct::RangeCopy(s, cut) => {
            if let Some((t, c)) = p.find_clip(s.clip) {
                let s = zero_sel(c, *s, ctx);
                if let Some(piece) = crate::audioedit::range_clip(c, s.f0, s.f1, ctx.tm) {
                    set_clipboard(vec![(t.id, piece)]);
                    out.push(Action::Say(format!(
                        "{:.2} s {}",
                        s.len() as f64 / ctx.project.sample_rate.max(1) as f64,
                        if *cut { "cut" } else { "copied" }
                    )));
                }
                if *cut {
                    let ops =
                        crate::audioedit::range_ops(t.id, c, s.f0, s.f1, RangeEdit::Delete, ctx.tm);
                    set_clips(ops, out);
                    out.push(Action::Redraw);
                    return Local::ClearSel;
                }
            }
        }
        ClipAct::RangeLoop(s) => {
            if let Some((_, c)) = p.find_clip(s.clip) {
                out.push(Action::Op(Op::SetLoop {
                    range: Range {
                        on: true,
                        start: crate::audioedit::beat_at(c, s.f0, ctx.tm),
                        end: crate::audioedit::beat_at(c, s.f1, ctx.tm),
                    },
                }));
            }
        }
        ClipAct::Paste => {
            let to = p.find_clip(clip).map(|(t, _)| t.id);
            let ops = paste_ops(ctx.status.beat, to);
            if ops.is_empty() {
                out.push(Action::Say("nothing copied yet".into()));
            } else {
                out.push(Action::Op(Op::Batch { ops }));
            }
        }
        ClipAct::Zero(on) => {
            out.push(Action::Ui(super::view::UiChange::Zero(*on)));
            out.push(Action::Say(
                if *on {
                    "splits and trims snap to zero crossings"
                } else {
                    "splits and trims land exactly where you put them"
                }
                .into(),
            ));
        }
        ClipAct::Duplicate => out.push(Action::Op(Op::DuplicateClips { ids })),
        ClipAct::Join => out.push(Action::Op(Op::JoinClips { ids })),
        ClipAct::Glue => out.push(Action::Send(ToEngine::Glue { ids, range: None })),
        ClipAct::Delete => {
            out.push(Action::Op(Op::RemoveClips { ids }));
            out.push(Action::SelectClips(Vec::new()));
        }
        // 1.16 feel
        ClipAct::Feel(k) => {
            let ids: Vec<u32> = ids
                .iter()
                .copied()
                .filter(|id| p.find_clip(*id).is_some_and(|(_, c)| c.is_midi()))
                .collect();
            out.push(Action::Op(match k {
                0 => Op::BakeFeel { clips: ids },
                1 => Op::RestoreFeel { clips: ids },
                2 => Op::DiscardPreFeel { clips: ids },
                3 => Op::ClipFeel {
                    clips: ids,
                    off: true,
                },
                _ => Op::ClipFeel {
                    clips: ids,
                    off: false,
                },
            }));
            out.push(Action::Say(
                match k {
                    0 => "FEEL baked into the clip (Ctrl+Z undoes it)",
                    1 => "the clip as it was before FEEL",
                    2 => "the notes from before FEEL are gone",
                    3 => "FEEL off for the clip",
                    _ => "FEEL on for the clip",
                }
                .into(),
            ));
        }
        ClipAct::Mute(m) => each(&ids, ctx, out, |c| {
            let ch = c.mute != *m;
            c.mute = *m;
            ch
        }),
        // 1.19 editx
        ClipAct::Lock(on) => {
            each(&ids, ctx, out, |c| {
                let ch = c.x.lock != *on;
                c.x.lock = *on;
                ch
            });
            out.push(Action::Say(
                if *on {
                    "Locked: not moved, trimmed, split or deleted (Ctrl+L unlocks)"
                } else {
                    "Unlocked"
                }
                .into(),
            ));
        }
        ClipAct::FadeIn(f) | ClipAct::FadeOut(f) => {
            let inn = matches!(a, ClipAct::FadeIn(_));
            let lens: Vec<(u32, u64)> = ids
                .iter()
                .filter_map(|id| {
                    p.find_clip(*id)
                        .map(|(_, c)| (*id, fade_frames(*f, c, ctx)))
                })
                .collect();
            each(&ids, ctx, out, |c| {
                let len = lens.iter().find(|x| x.0 == c.id).map(|x| x.1).unwrap_or(0);
                let ClipData::Audio {
                    frames,
                    fade_in,
                    fade_out,
                    ..
                } = &mut c.data
                else {
                    return false;
                };
                if inn {
                    *fade_in = len.min(frames.saturating_sub(*fade_out));
                } else {
                    *fade_out = len.min(frames.saturating_sub(*fade_in));
                }
                true
            })
        }
        ClipAct::Curve(k) => each(&ids, ctx, out, |c| match &mut c.data {
            ClipData::Audio { fade_curve, .. } => {
                *fade_curve = *k;
                true
            }
            _ => false,
        }),
        ClipAct::Gain(g) => each(&ids, ctx, out, |c| match &mut c.data {
            ClipData::Audio { gain_db, .. } => {
                *gain_db = *g;
                true
            }
            _ => false,
        }),
        ClipAct::Normalize => {
            let audio: Vec<u32> = ids
                .iter()
                .copied()
                .filter(|id| p.find_clip(*id).is_some_and(|(_, c)| !c.is_midi()))
                .collect();
            each(&ids, ctx, out, normalize_midi);
            if !audio.is_empty() {
                out.push(Action::Send(ToEngine::Normalize { clips: audio }));
            }
        }
        // 1.19 export
        ClipAct::NormLufs(_) | ClipAct::NormMatch | ClipAct::AnalyseLoud => {
            // The clip clicked first (MATCH matches the others to it).
            let mut audio: Vec<u32> = vec![clip];
            audio.extend(ids.iter().copied().filter(|id| *id != clip));
            audio.retain(|id| p.find_clip(*id).is_some_and(|(_, c)| !c.is_midi()));
            if !audio.is_empty() {
                out.push(Action::Send(match a {
                    ClipAct::NormLufs(l) => ToEngine::NormalizeLoud {
                        clips: audio,
                        lufs: Some(*l as f32),
                    },
                    ClipAct::NormMatch => ToEngine::NormalizeLoud {
                        clips: audio,
                        lufs: None,
                    },
                    _ => ToEngine::AnalyseLoudness {
                        what: crate::release::LoudWhat::Clips(audio),
                    },
                }));
            }
        }
        ClipAct::Fx(fx) => {
            for id in &ids {
                out.push(Action::Send(ToEngine::ClipFx { clip: *id, fx: *fx }));
            }
        }
        ClipAct::Take(k) => {
            if let Some((_, c)) = p.find_clip(clip) {
                let mut n = (**c).clone();
                n.take = *k;
                n.comp.clear();
                out.push(Action::Op(Op::SetClip { clip: n }));
                out.push(Action::Say(format!("take {} of {}", k + 1, c.takes())));
            }
        }
        ClipAct::CompLanes => {
            if let Some((t, _)) = p.find_clip(clip) {
                return Local::CompLanes(t.id);
            }
        }
        // 1.11.0 proj
        ClipAct::Comp(a) => return super::comps_ui::act(*a, clip, ctx, out),
        // 1.5.2 lyrics
        ClipAct::LyricLine { number, a, b, take } => {
            if let Some((_, c)) = p.find_clip(clip) {
                match crate::lyricsync::comp_line(c, *a, *b, *take) {
                    Some(n) => {
                        out.push(Action::Op(Op::SetClip { clip: n }));
                        out.push(Action::Say(format!("line {number} from take {}", take + 1)));
                    }
                    None => out.push(Action::Say(format!(
                        "line {number} already plays take {}",
                        take + 1
                    ))),
                }
            }
        }
        ClipAct::Xf { at, ms, curve } => {
            if let Some((_, c)) = p.find_clip(clip) {
                let mut n = (**c).clone();
                crate::comp::set_xf(&mut n, *at, *ms, *curve);
                if n != **c {
                    out.push(Action::Say(format!(
                        "crossfade {ms:.0} ms {}",
                        crate::model::FADE_CURVES[(*curve as usize).min(3)].to_lowercase()
                    )));
                    out.push(Action::Op(Op::SetClip { clip: n }));
                }
            }
        }
        ClipAct::Mark(m) => mark_act(*m, clip, ctx, out),
        ClipAct::DropTakes => super::taketools::drop_takes(&ids, ctx, out),
        ClipAct::DropTakesAll => {
            super::taketools::drop_takes(&super::taketools::all_with_unused(ctx), ctx, out)
        }
        ClipAct::TakeStars(k, s) => super::taketools::rate(clip, *k, *s, ctx, out),
        ClipAct::TakeColor(k, ci) => super::taketools::set_info(clip, *k, ctx, out, |i| {
            i.color = (*ci != 255).then_some(*ci)
        }),
        ClipAct::TakesToTracks => super::taketools::takes_to_tracks(clip, ctx, out),
        ClipAct::DeleteMedia {
            files,
            undo,
            versions,
        } => out.push(Action::Send(ToEngine::DeleteMedia {
            files: files.clone(),
            undo: *undo,
            versions: *versions,
        })),
        ClipAct::KeepMedia => out.push(Action::Say("the files stay".into())),
        ClipAct::Render => {
            // One render per track, of the target clips on it.
            let mut by: Vec<(u32, Vec<u32>)> = Vec::new();
            for id in &ids {
                if let Some((t, _)) = p.find_clip(*id) {
                    match by.iter_mut().find(|x| x.0 == t.id) {
                        Some(x) => x.1.push(*id),
                        None => by.push((t.id, vec![*id])),
                    }
                }
            }
            for (track, clips) in by {
                out.push(Action::Send(ToEngine::RenderInPlace {
                    track,
                    fx: true,
                    clips,
                }));
            }
        }
        // 1.19 export: every selected clip goes to EACH CLIP.
        ClipAct::Export => {
            if let Some((t, _)) = p.find_clip(clip) {
                let on: Vec<u32> = ids
                    .iter()
                    .copied()
                    .filter(|id| p.find_clip(*id).is_some())
                    .collect();
                return Local::Export(t.id, on);
            }
        }
        ClipAct::ExportMidi => {
            let clips: Vec<u32> = ids
                .iter()
                .copied()
                .filter(|id| p.find_clip(*id).is_some_and(|(_, c)| c.is_midi()))
                .collect();
            out.push(Action::Send(ToEngine::ExportMidi { clips }));
        }
        ClipAct::SetLoop => {
            if let Some((s, e)) = span(&ids, ctx) {
                out.push(Action::Op(Op::SetLoop {
                    range: Range {
                        on: true,
                        start: s,
                        end: e,
                    },
                }));
            }
        }
        ClipAct::MakePart => {
            let name = p
                .find_clip(clip)
                .map(|(_, c)| c.name.clone())
                .unwrap_or_default();
            match span(&ids, ctx).and_then(|(s, e)| part_over(s, e, &name, ctx)) {
                Some(parts) => {
                    out.push(Action::Op(Op::SetParts { parts }));
                    out.push(Action::Say(
                        "a part over the clip (Ctrl+Z takes it away)".into(),
                    ));
                }
                None => out.push(Action::Say("a part is there already".into())),
            }
        }
        ClipAct::Repeat(n) => {
            let mut ops = Vec::new();
            for id in &ids {
                let Some((t, c)) = p.find_clip(*id) else {
                    continue;
                };
                match &c.data {
                    ClipData::Midi { len, looped, .. } => {
                        let src = looped.unwrap_or(*len);
                        if let Some(nc) = super::record::repeat_clip(c, c.start + src * *n as f64) {
                            ops.push(Op::SetClip { clip: nc });
                        }
                    }
                    ClipData::Audio { frames, .. } => {
                        // A true loop: the clip plays its source n times.
                        let src = crate::audioedit::audio_loop(c)
                            .map(|l| l.0)
                            .unwrap_or(*frames);
                        match crate::audioedit::repeat_audio(c, src * *n as u64) {
                            Some(nc) => ops.push(Op::SetClip { clip: nc }),
                            None => out.push(Action::Say(format!(
                                "{}: a comp cannot loop (render it first)",
                                t.name
                            ))),
                        }
                    }
                }
            }
            set_clips(ops, out);
        }
        ClipAct::Rename => return Local::Rename(clip),
        ClipAct::Color(ci) => return Local::Color(ids, *ci),
        ClipAct::TrackColor => return Local::Color(ids, 255),
        ClipAct::Edit => {
            out.push(Action::SelectClips(vec![clip]));
            out.push(Action::EditClip(Some(clip)));
        }
        ClipAct::Tool(t) => super::cliptools::act(t, &ids, clip, ctx, out),
        ClipAct::ToolRange(s, t) => {
            super::cliptools::open(s.clip, *t, Some((s.f0, s.f1)));
            out.push(Action::Redraw);
        }
        ClipAct::ShowFile => {
            if let Some(take) = p.find_clip(clip).and_then(|(_, c)| c.audio().cloned()) {
                let path = ctx.dir.join(&take.file);
                show_file(&path);
                out.push(Action::Say(format!("{} in the file manager", take.file)));
            }
        }
        ClipAct::Settings => {
            super::panels::settings_tab(super::panels::TIME_TAB);
            super::trackmenu::open_panel(super::app::PanelKind::Settings);
        }
    }
    out.push(Action::Redraw);
    Local::None
}

/// A selection edit on every clip a selection reaches (1.4.1; `sels[0]`
/// is the clip clicked): one undo step. DELETE closes the gap inside the
/// clips, every piece after the range moving by the same amount, so
/// tracks recorded together stay together. Other picks work as `act` on
/// the first clip.
pub fn act_across(a: &ClipAct, sels: &[Sel], ctx: &Ctx, out: &mut Vec<Action>) -> Local {
    let Some(first) = sels.first() else {
        return Local::None;
    };
    if sels.len() == 1 {
        return act(a, first.clip, ctx, out);
    }
    let p = ctx.project;
    let tm = ctx.tm;
    // One beat range for every clip, so tracks recorded together stay
    // sample-aligned: the union of the selections, its edges at zero
    // crossings of the clip clicked only (where they are inside it).
    let raw: Vec<(u32, &Clip, Sel)> = sels
        .iter()
        .filter_map(|s| {
            let (t, c) = p.find_clip(s.clip)?;
            Some((t.id, &**c, *s))
        })
        .collect();
    let Some(&(_, c0, s0)) = raw.first() else {
        return Local::None;
    };
    let mut b0 = raw
        .iter()
        .map(|(_, c, s)| crate::audioedit::beat_at(c, s.f0, tm))
        .fold(f64::MAX, f64::min);
    let mut b1 = raw
        .iter()
        .map(|(_, c, s)| crate::audioedit::beat_at(c, s.f1, tm))
        .fold(f64::MIN, f64::max);
    let z = zero_sel(c0, s0, ctx);
    if s0.f0 > 0 && (crate::audioedit::beat_at(c0, s0.f0, tm) - b0).abs() < 1e-9 {
        b0 = crate::audioedit::beat_at(c0, z.f0, tm);
    }
    if s0.f1 < frames_of(c0) && (crate::audioedit::beat_at(c0, s0.f1, tm) - b1).abs() < 1e-9 {
        b1 = crate::audioedit::beat_at(c0, z.f1, tm);
    }
    let all: Vec<(u32, &Clip, Sel)> = raw
        .iter()
        .filter_map(|&(t, c, s)| {
            let n = frames_of(c) as i64;
            let fa = crate::audioedit::frame_at(c, b0, tm).clamp(0, n) as u64;
            let fb = crate::audioedit::frame_at(c, b1, tm).clamp(0, n) as u64;
            (fb > fa).then_some((t, c, Sel::new(s.clip, fa, fb)))
        })
        .collect();
    let ops_of = |e: RangeEdit| -> Vec<Op> {
        let mut ops = Vec::new();
        for (t, c, s) in &all {
            if e == RangeEdit::Delete {
                // Silence first (the pieces where they were), then the
                // piece after the range moves left by the whole range.
                let end = crate::audioedit::beat_at(c, s.f1, tm);
                let mut v = crate::audioedit::range_ops(*t, c, s.f0, s.f1, RangeEdit::Silence, tm);
                for o in v.iter_mut() {
                    if let Op::AddClip { clip, .. } | Op::SetClip { clip } = o {
                        if (clip.start - end).abs() < 1e-9 && s.f1 < frames_of(c) {
                            clip.start = (end - (b1 - b0)).max(0.0);
                        }
                    }
                }
                ops.extend(v);
            } else {
                ops.extend(crate::audioedit::range_ops(*t, c, s.f0, s.f1, e, tm));
            }
        }
        ops
    };
    match a {
        ClipAct::Range(_, e) => {
            set_clips(ops_of(*e), out);
            out.push(Action::Say(format!("{} clips edited", all.len())));
            out.push(Action::Redraw);
            if matches!(e, RangeEdit::Delete | RangeEdit::Silence | RangeEdit::Crop) {
                return Local::ClearSel;
            }
            Local::None
        }
        ClipAct::RangeCopy(_, cut) => {
            let pieces: Vec<(u32, Clip)> = all
                .iter()
                .filter_map(|(t, c, s)| {
                    crate::audioedit::range_clip(c, s.f0, s.f1, tm).map(|x| (*t, x))
                })
                .collect();
            if !pieces.is_empty() {
                set_clipboard(pieces);
            }
            out.push(Action::Say(format!(
                "{:.2} s of {} clips {}",
                tm.beat_to_secs(b1) - tm.beat_to_secs(b0),
                all.len(),
                if *cut { "cut" } else { "copied" }
            )));
            if *cut {
                set_clips(ops_of(RangeEdit::Delete), out);
                out.push(Action::Redraw);
                return Local::ClearSel;
            }
            Local::None
        }
        ClipAct::RangeFx(_, fx) => {
            out.push(Action::Send(ToEngine::RangeFxs {
                sels: all.iter().map(|(_, _, s)| (s.clip, s.f0, s.f1)).collect(),
                fx: *fx,
            }));
            Local::None
        }
        // 1.10.0 quant: the tracks selected together move as one, by
        // the same hits.
        // 1.11.0 quant2, tempo-from: TIMING CHECK and TEMPO MAP FROM TRACK too.
        ClipAct::ToolRange(
            s,
            t @ (super::cliptools::Tool::Quantize
            | super::cliptools::Tool::Timing
            | super::cliptools::Tool::TempoTrack),
        ) => {
            let me = all
                .iter()
                .find(|x| x.2.clip == s.clip)
                .map(|x| x.2)
                .unwrap_or(*s);
            super::cliptools::open_across(
                s.clip,
                *t,
                Some((me.f0, me.f1)),
                all.iter()
                    .map(|x| x.2.clip)
                    .filter(|c| *c != s.clip)
                    .collect(),
            );
            out.push(Action::Redraw);
            Local::None
        }
        ClipAct::RangeLoop(_) => {
            out.push(Action::Op(Op::SetLoop {
                range: Range {
                    on: true,
                    start: b0,
                    end: b1,
                },
            }));
            Local::None
        }
        _ => act(a, first.clip, ctx, out),
    }
}

fn frames_of(c: &Clip) -> u64 {
    match &c.data {
        ClipData::Audio { frames, .. } => *frames,
        _ => 0,
    }
}

/// `b` moved to the nearest zero crossing of audio clip `clip` (when
/// that is on).
pub fn zero_beat(clip: u32, b: f64, ctx: &Ctx) -> f64 {
    let Some((_, c)) = ctx.project.find_clip(clip) else {
        return b;
    };
    if !ctx.ui.zero || c.is_midi() {
        return b;
    }
    let f = crate::audioedit::frame_at(c, b, ctx.tm);
    if f <= 0 {
        return b;
    }
    let z = crate::audioedit::snap_zero(ctx.dir, c, f as u64);
    crate::audioedit::beat_at(c, z, ctx.tm)
}

/// The selection's edges at zero crossings (when that is on).
pub fn zero_sel(c: &Clip, s: Sel, ctx: &Ctx) -> Sel {
    if !ctx.ui.zero || c.is_midi() {
        return s;
    }
    let z = |f: u64| crate::audioedit::snap_zero(ctx.dir, c, f);
    let n = match &c.data {
        ClipData::Audio { frames, .. } => *frames,
        _ => 0,
    };
    let f0 = if s.f0 == 0 { 0 } else { z(s.f0) };
    let f1 = if s.f1 >= n { n } else { z(s.f1) };
    Sel::new(s.clip, f0, f1.max(f0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir, AUDIO, MELODY};
    use crate::ui::view::ViewId;
    use niruaudio::gui::canvas::R;

    /// 1.5.1 tune: TUNING CHECK's marks are listed in the CLIP MARKS row,
    /// stepped through and cleared in one step.
    #[test]
    fn tuning_marks_are_listed_stepped_and_cleared() {
        let dir = tmpdir("tune-marks");
        let mut fx = demo(&dir);
        let mut c = fx.clip(AUDIO);
        let src = c.audio().map(|t| t.src).unwrap_or(0) as f64;
        let take = c.take;
        crate::taketools::set_info(&mut c, take, |i| {
            i.tune = vec![
                crate::model::TuneMark {
                    a: src + 1000.0,
                    b: src + 20000.0,
                    note: 57,
                    cents: 35.0,
                },
                crate::model::TuneMark {
                    a: src + 40000.0,
                    b: src + 60000.0,
                    note: 59,
                    cents: -28.0,
                },
            ]
        });
        crate::ops::apply(&mut fx.p, &Op::SetClip { clip: c.clone() }).unwrap();
        let ctx = fx.ctx();
        let row = mark_rows(&c, &ctx).expect("a CLIP MARKS row");
        let Row::Sub { label, rows } = row else {
            panic!("a submenu")
        };
        assert_eq!(label, "CLIP MARKS (2 TUNING)");
        let names: Vec<String> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Item { label, .. } => Some(label.clone()),
                _ => None,
            })
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("A3 +35 CENTS  AT")),
            "{names:?}"
        );
        assert!(
            names.iter().any(|n| n.starts_with("B3 -28 CENTS  AT")),
            "{names:?}"
        );
        let mut out = Vec::new();
        mark_act(MarkAct::TuneStep(true), AUDIO, &ctx, &mut out);
        assert!(out
            .iter()
            .any(|a| matches!(a, Action::Send(ToEngine::Transport { .. }))));
        let mut out = Vec::new();
        mark_act(MarkAct::TuneClear, AUDIO, &ctx, &mut out);
        assert_eq!(ops(&out).len(), 1);
        fx.apply(&out);
        assert!(fx.clip(AUDIO).x.info.iter().all(|i| i.tune.is_empty()));
    }

    fn ops(out: &[Action]) -> Vec<&Op> {
        out.iter()
            .filter_map(|a| match a {
                Action::Op(o) => Some(o),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_clip_menu_rows_fit_audio_and_midi() {
        let d = tmpdir("clipmenu-rows");
        let fx = demo(&d);
        let ctx = fx.ctx();
        let a = fx.clip(AUDIO);
        let all = rows(&a, &ctx);
        let has = |rows: &[Row<ClipAct>], l: &str| {
            rows.iter().any(|r| match r {
                Row::Item { label, .. } | Row::Sub { label, .. } | Row::Chips { label, .. } => {
                    label.starts_with(l)
                }
                _ => false,
            })
        };
        for l in [
            "SPLIT AT CURSOR",
            "DUPLICATE",
            "JOIN",
            "GLUE",
            "DELETE",
            "MUTE CLIP",
            "FADES",
            "GAIN DB",
            "NORMALIZE",
            "REVERSE",
            "CLIP FX",
            "TAKES (2)",
            "RENDER CLIP",
            "EXPORT CLIP...",
            "SET LOOP TO CLIP",
            "MAKE PART FROM CLIP",
            "LOOP/REPEAT",
            "RENAME",
            "COLOUR",
            "OPEN IN EDIT",
            "SHOW FILE",
        ] {
            assert!(has(&all, l), "{l}");
        }
        // MIDI: no fades, gain or file.
        let m = fx.clip(MELODY);
        let midi = rows(&m, &ctx);
        assert!(!has(&midi, "FADES") && !has(&midi, "GAIN") && !has(&midi, "SHOW FILE"));
        assert!(has(&midi, "EXPORT AS MIDI FILE") && !has(&all, "EXPORT AS MIDI FILE"));
        // The menu fits a 1280x720 window.
        let menu = super::super::menu::Menu::open(
            all,
            600.0,
            300.0,
            niruaudio::gui::canvas::R::new(0.0, 60.0, 1280.0, 620.0),
        );
        let last = menu.row_rect(menu.rows.len() - 1);
        assert!(last.bottom() <= menu.at.bottom() + 0.5, "all rows shown");
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.6.3 rec
    /// Every row of `m` and of every submenu inside `b`, shown without
    /// scrolling; the submenus opened one by one (`path` for messages).
    fn fits_all<A: Clone>(m: &mut super::super::menu::Menu<A>, b: R, path: &str) {
        use super::super::menu::Row as MR;
        assert!(
            m.at.x >= b.x - 0.01
                && m.at.y >= b.y - 0.01
                && m.at.right() <= b.right() + 0.01
                && m.at.bottom() <= b.bottom() + 0.01,
            "{path}: {:?} outside {b:?}",
            m.at
        );
        assert!(!m.scrolls(), "{path}: {} px high in {b:?}", m.at.h);
        for i in 0..m.rows.len() {
            assert!(m.row_shown(i), "{path}: row {i}");
            let MR::Sub { label, .. } = &m.rows[i] else {
                continue;
            };
            let label = label.clone();
            let r = m.row_rect(i);
            m.hover_at(r.cx(), r.cy());
            let (_, s) = m.sub.as_mut().expect("a submenu");
            fits_all(s, b, &format!("{path} > {label}"));
        }
    }

    #[test]
    fn every_clip_menu_fits_small_windows_without_scrolling() {
        use super::super::menu::Menu;
        let d = tmpdir("clipmenu-fit");
        let mut fx = demo(&d);
        fx.ui.view = ViewId::Record;
        let ctx = fx.ctx();
        let a = fx.clip(AUDIO);
        let m = fx.clip(MELODY);
        let frames = frames_of(&a);
        let sel = Sel::new(a.id, frames / 4, frames / 2);
        let menus: Vec<(&str, Vec<Row<ClipAct>>)> = vec![
            ("audio", rows(&a, &ctx)),
            ("audio here", rows_at(&a, &ctx, Some(a.start + 1.0), None)),
            ("selection", rows_at(&a, &ctx, None, Some(sel))),
            (
                "selection across",
                rows_across(&a, &ctx, None, Some(sel), 2),
            ),
            ("midi", rows(&m, &ctx)),
        ];
        // The window at scale 1.0, less the top bar and the status line
        // (where Record is).
        for (w, h) in [(1366.0f32, 768.0f32), (1280.0, 720.0)] {
            let b = R::new(0.0, 41.0, w, h - 65.0);
            for (name, rows) in &menus {
                // Opened at the corners and the middle.
                for (x, y) in [(2.0, 45.0), (w * 0.5, h * 0.5), (w - 5.0, h - 30.0)] {
                    let mut menu = Menu::open(rows.clone(), x, y, b);
                    fits_all(&mut menu, b, &format!("{name} {w}x{h} at {x},{y}"));
                }
            }
        }
        // PROCESS is in groups, none of them long.
        let process = rows(&a, &ctx)
            .into_iter()
            .find_map(|r| match r {
                Row::Sub { label, rows } if label == "PROCESS" => Some(rows),
                _ => None,
            })
            .expect("PROCESS");
        let names: Vec<String> = process
            .iter()
            .filter_map(|r| match r {
                Row::Sub { label, rows } => {
                    assert!(rows.len() <= 9, "{label}: {}", rows.len());
                    Some(label.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            names,
            [
                "TIME AND PITCH",
                "ALIGN",
                "VOCAL",
                "CLEAN UP",
                "MIDI AND INSTRUMENTS",
                "TEXTURE", // 1.10.0 texture
                "STEMS",   // 1.21 stems
                "CHANNELS",
                "CROSSFADES"
            ]
        );
        // The settings moved out; a row leads to them.
        let all = rows(&a, &ctx);
        let labels = |rows: &[Row<ClipAct>]| -> Vec<String> {
            rows.iter()
                .filter_map(|r| match r {
                    Row::Item { label, .. } | Row::Sub { label, .. } => Some(label.clone()),
                    _ => None,
                })
                .collect()
        };
        let top = labels(&all);
        assert!(!top.iter().any(|l| l.contains("ZERO CROSSINGS")));
        assert!(top.iter().any(|l| l == "AUDIO EDITING SETTINGS..."));
        assert!(top.iter().any(|l| l == JOIN_LABEL) && top.iter().any(|l| l == GLUE_LABEL));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn join_is_for_midi_and_glue_for_any_clips() {
        let d = tmpdir("clipmenu-join");
        let mut fx = demo(&d);
        let enabled = |rows: &[Row<ClipAct>], l: &str| {
            rows.iter()
                .any(|r| matches!(r, Row::Item { label, act: Some(_), .. } if label == l))
        };
        // Two audio clips on one track: GLUE, not JOIN.
        let a = fx.clip(AUDIO);
        let mut b = a.clone();
        b.start = a.start + 20.0;
        let track = fx.p.find_clip(AUDIO).unwrap().0.id;
        let before: Vec<u32> =
            fx.p.track(track)
                .unwrap()
                .clips
                .iter()
                .map(|c| c.id)
                .collect();
        crate::ops::apply(&mut fx.p, &Op::AddClip { track, clip: b }).unwrap();
        let new =
            fx.p.track(track)
                .unwrap()
                .clips
                .iter()
                .map(|c| c.id)
                .find(|i| !before.contains(i))
                .unwrap();
        fx.ui.clips = vec![AUDIO, new];
        let ctx = fx.ctx();
        let r = rows(&fx.clip(AUDIO), &ctx);
        assert!(!enabled(&r, JOIN_LABEL) && enabled(&r, GLUE_LABEL));
        // Two MIDI clips on one track: both.
        let mut fx = demo(&d);
        let m = fx.clip(MELODY);
        let mut m2 = m.clone();
        m2.start = 40.0;
        let track = fx.p.find_clip(MELODY).unwrap().0.id;
        let before: Vec<u32> =
            fx.p.track(track)
                .unwrap()
                .clips
                .iter()
                .map(|c| c.id)
                .collect();
        crate::ops::apply(&mut fx.p, &Op::AddClip { track, clip: m2 }).unwrap();
        let new =
            fx.p.track(track)
                .unwrap()
                .clips
                .iter()
                .map(|c| c.id)
                .find(|i| !before.contains(i))
                .unwrap();
        fx.ui.clips = vec![MELODY, new];
        let ctx = fx.ctx();
        let r = rows(&fx.clip(MELODY), &ctx);
        assert!(enabled(&r, JOIN_LABEL) && enabled(&r, GLUE_LABEL));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn fades_gain_takes_and_part_from_the_menu() {
        let d = tmpdir("clipmenu-acts");
        let mut fx = demo(&d);
        let rate = fx.p.sample_rate as u64;
        for a in [
            ClipAct::FadeIn(Fade::Ms(10)),
            ClipAct::Curve(1),
            ClipAct::Gain(3.0),
        ] {
            let mut out = Vec::new();
            act(&a, AUDIO, &fx.ctx(), &mut out);
            assert_eq!(ops(&out).len(), 1, "{a:?}: one step");
            fx.apply(&out);
        }
        let ClipData::Audio {
            fade_in,
            fade_curve,
            gain_db,
            ..
        } = fx.clip(AUDIO).data
        else {
            panic!()
        };
        assert_eq!((fade_in, fade_curve, gain_db), (rate / 100, 1, 3.0));
        // A bar fade out: a bar of the project's tempo.
        let c = fx.clip(AUDIO);
        let bar = (fx.tm.beat_to_sample(c.start + fx.tm.bar_len(c.start))
            - fx.tm.beat_to_sample(c.start))
        .round() as u64;
        let mut out = Vec::new();
        act(
            &ClipAct::FadeOut(Fade::Beats(-1.0)),
            AUDIO,
            &fx.ctx(),
            &mut out,
        );
        fx.apply(&out);
        let ClipData::Audio { fade_out, .. } = fx.clip(AUDIO).data else {
            panic!()
        };
        assert_eq!(fade_out, bar);
        // Unused takes go; the one that plays stays and still plays.
        let mut out = Vec::new();
        act(&ClipAct::DropTakes, AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out);
        let c = fx.clip(AUDIO);
        assert_eq!((c.takes(), c.take), (1, 0));
        assert_eq!(c.audio().unwrap().src, rate);
        // A part over the clip, in the room the parts leave.
        let mut out = Vec::new();
        let parts = fx.p.parts.len();
        act(&ClipAct::MakePart, MELODY, &fx.ctx(), &mut out);
        fx.apply(&out);
        assert!(fx.p.parts.len() <= parts + 1);
        // SET LOOP TO CLIP.
        let mut out = Vec::new();
        act(&ClipAct::SetLoop, AUDIO, &fx.ctx(), &mut out);
        fx.apply(&out);
        let c = fx.clip(AUDIO);
        assert!(fx.p.looping.on && fx.p.looping.start == c.start);
        assert!((fx.p.looping.end - clip_end(&c, &fx.tm)).abs() < 1e-9);
        // REPEAT x4 on MIDI: a looped clip four times as long.
        let m = fx.clip(MELODY);
        let mut out = Vec::new();
        act(&ClipAct::Repeat(4), MELODY, &fx.ctx(), &mut out);
        fx.apply(&out);
        let n = fx.clip(MELODY);
        assert!(
            matches!(n.data, ClipData::Midi { looped: Some(s), len, .. }
            if (s - 32.0).abs() < 1e-9 && (len - 128.0).abs() < 1e-9),
            "{:?}",
            m.start
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn normalize_lifts_midi_to_127_and_a_part_fills_the_gap() {
        let d = tmpdir("clipmenu-norm");
        let fx = demo(&d);
        let mut c = fx.clip(MELODY);
        if let Some(t) = c.midi_mut() {
            for n in t.notes.iter_mut() {
                n.3 = n.3.min(100) / 2 + 1;
            }
        }
        assert!(normalize_midi(&mut c));
        assert_eq!(c.midi().unwrap().notes.iter().map(|n| n.3).max(), Some(127));
        assert!(!normalize_midi(&mut c), "already at the top");
        // part_over: clamped to the gaps between parts.
        let ctx = fx.ctx();
        let first = fx.p.parts[0].clone();
        assert!(part_over(first.start, first.end, "x", &ctx).is_none());
        let end = fx.p.parts.iter().map(|p| p.end).fold(0.0, f64::max);
        let v = part_over(end - 1.0, end + 8.0, "outro", &ctx).unwrap();
        let p = v.iter().find(|p| p.name == "OUTRO").unwrap();
        assert_eq!((p.start, p.end), (end, end + 8.0));
        let _ = std::fs::remove_dir_all(d);
    }
}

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
    /// A clip inside another plays on top of it (1.4.1).
    OnTop(bool),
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
}

/// Open `tool` for clip `clip` (frames `range` of it, None: all). The
/// frame shows the dialog once the view's actions are done.
pub fn open(clip: u32, tool: Tool, range: Option<(u64, u64)>) {
    REQ.with(|r| *r.borrow_mut() = Some(Req { clip, tool, range }));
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
    let o = |t: Tool| Row::item(format!("{}...", t.name()), wrap(ToolAct::Open(t)));
    let mut v = vec![
        o(Tool::Strip),
        o(Tool::Slice),
        o(Tool::Tempo),
        o(Tool::Pitch),
        Row::Sep,
        o(Tool::Breaths),
        o(Tool::Ride),
        Row::when(
            "CLEAR GAIN ENVELOPE",
            !ext.env.is_empty(),
            wrap(ToolAct::ClearEnv),
        ),
        Row::Sep,
        Row::item(
            Tool::Instrument.name(),
            wrap(ToolAct::Open(Tool::Instrument)),
        ),
        Row::when(
            format!("{}...", Tool::BestTake.name()),
            clip.takes() >= 2,
            wrap(ToolAct::Open(Tool::BestTake)),
        ),
        Row::Sep,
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
        Row::Sep,
        Row::item(
            "AUTO CROSSFADES",
            wrap(ToolAct::XFades(!ctx.project.xfades)),
        )
        .ticked(ctx.project.xfades),
        Row::item(
            "A CLIP INSIDE ANOTHER PLAYS ON TOP",
            wrap(ToolAct::OnTop(!ctx.project.on_top)),
        )
        .ticked(ctx.project.on_top),
    ];
    if ctx.project.xfades {
        v.push(Row::chips(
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
        v.push(Row::chips(
            "LENGTH",
            XLENS
                .iter()
                .map(|(n, l)| (n.to_string(), wrap(ToolAct::XLen(*l))))
                .collect(),
            on,
        ));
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
        ToolAct::Open(t) => open(clip, *t, None),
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
        ToolAct::OnTop(on) => {
            out.push(Action::Op(Op::SetOnTop { on: *on }));
            out.push(Action::Say(if *on {
                "A clip inside another plays on top of it, crossfaded".into()
            } else {
                "A clip inside another plays together with it".into()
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
        }
    }
    fn steps(mut self, step: f32, fine: f32, dec: usize) -> Param {
        self.step = step;
        self.fine = fine;
        self.dec = dec;
        self
    }
    fn text(&self) -> String {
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Row(usize),
    Minus(usize),
    Plus(usize),
    Bar(usize),
    Apply,
    Cancel,
    Cell(usize, usize),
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
}

/// The settings each tool has.
fn params_of(t: Tool, ctx: &Ctx) -> Vec<Param> {
    let d = at::Strip::default();
    match t {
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
    }
}

impl Dialog {
    /// The dialog for `r`, its analysis started (None: no such audio
    /// clip, or a tool without a dialog, done at once into `out`).
    pub fn new(r: Req, ctx: &Ctx, out: &mut Vec<Action>) -> Option<Dialog> {
        let (t, c) = ctx.project.find_clip(r.clip)?;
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
        let files: Vec<(String, u64)> = if r.tool == Tool::BestTake {
            takes.iter().map(|k| (k.file.clone(), k.src)).collect()
        } else {
            c.audio()
                .map(|k| vec![(k.file.clone(), k.src)])
                .unwrap_or_default()
        };
        if files.is_empty() {
            return None;
        }
        let dir = ctx.dir.to_path_buf();
        let tool = r.tool;
        let (tx, rx) = mpsc::channel();
        let prog = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let p2 = prog.clone();
        let (a, b) = range;
        std::thread::Builder::new()
            .name("nirudaw-tools".into())
            .spawn(move || {
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    load(&dir, &files, a, b, tool, &p2)
                }))
                .unwrap_or_else(|_| Err("the analysis failed".into()));
                let _ = tx.send(res);
            })
            .ok()?;
        let name = if c.name.trim().is_empty() {
            t.name.clone()
        } else {
            c.name.clone()
        };
        Some(Dialog {
            tool,
            clip: r.clip,
            name,
            range,
            rx: Some(rx),
            prog,
            data: None,
            err: None,
            params: params_of(tool, ctx),
            sel: 0,
            hover: None,
            drag: None,
            preview: Preview::None,
            tuned: false,
        })
    }

    /// Still measuring (the frame polls it).
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }

    /// Take the worker's result: true when the look changed.
    pub fn poll(&mut self, ctx: &Ctx) -> bool {
        let Some(rx) = &self.rx else {
            return false;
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
            _ => {}
        }
    }

    fn ms_frames(&self, ctx: &Ctx, ms: f32) -> u64 {
        (ms as f64 * ctx.project.sample_rate as f64 / 1000.0)
            .round()
            .max(0.0) as u64
    }

    /// The preview from the settings.
    fn update(&mut self, ctx: &Ctx) {
        let Some(d) = &self.data else {
            return;
        };
        let Some(f) = d.feats.first() else { return };
        let v = |i: usize| self.params.get(i).map(|p| p.value).unwrap_or(0.0);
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
            Tool::Tempo | Tool::Pitch | Tool::Instrument => Preview::None,
        };
    }

    /// A line under the preview: what APPLY will do.
    fn summary(&self, ctx: &Ctx) -> String {
        let rate = ctx.project.sample_rate.max(1) as f64;
        let secs = |f: u64| f as f64 / rate;
        if let Some(e) = &self.err {
            return format!("Cannot read the audio: {e}");
        }
        if self.data.is_none() {
            return "Listening to the clip ...".into();
        }
        let len = self.range.1 - self.range.0;
        match (&self.preview, self.tool) {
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
        let w = (area.w - 40.0).clamp(300.0, 820.0);
        let rows = self.params.len() as f32;
        let prev_h = if self.tool == Tool::BestTake {
            (self.takes() as f32 * 46.0).clamp(120.0, 300.0)
        } else if matches!(self.tool, Tool::Tempo | Tool::Pitch) {
            110.0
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
        let mut y = summary.bottom() + 6.0;
        for _ in &self.params {
            prow.push(R::new(b.x + 14.0, y, b.w - 28.0, 26.0));
            y += 30.0;
        }
        let by = b.bottom() - 38.0;
        Layout {
            b,
            preview,
            summary,
            rows: prow,
            apply: R::new(b.right() - 14.0 - 110.0, by, 110.0, 26.0),
            cancel: R::new(b.right() - 14.0 - 110.0 - 10.0 - 96.0, by, 96.0, 26.0),
        }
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
                let len = (self.range.1 - self.range.0).max(1) as f32;
                let f = ((x - l.preview.x) / l.preview.w * len) as u64;
                if let Some(i) = ph.iter().position(|p| f >= p.start && f < p.end) {
                    return Some(Hit::Cell(i, k));
                }
            }
        }
        None
    }

    // -------------------------------------------------------------- events

    /// A key. The dialog takes every key while open; Some(actions) when
    /// it closes (APPLY or Escape).
    pub fn key(&mut self, k: &KeyEvent, ctx: &Ctx) -> Option<Vec<Action>> {
        let n = self.params.len();
        match k.key {
            Some(Key::Escape) => return Some(Vec::new()),
            Some(Key::Enter) => return self.apply(ctx),
            Some(Key::Up) if n > 0 => self.sel = (self.sel + n - 1) % n,
            Some(Key::Down) | Some(Key::Tab) if n > 0 => self.sel = (self.sel + 1) % n,
            Some(Key::Left) | Some(Key::Right) if n > 0 => {
                let up = k.key == Some(Key::Right);
                self.nudge(self.sel, up, k.shift, ctx);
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
        match m.ev {
            MouseEv::Down { button, double } => {
                if !l.b.contains(m.x, m.y) {
                    // A click outside closes it without a change.
                    return Some(Vec::new());
                }
                match self.hit(area, m.x, m.y) {
                    Some(Hit::Apply) => return self.apply(ctx),
                    Some(Hit::Cancel) => return Some(Vec::new()),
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
                            let d = params_of(self.tool, ctx)[i].value;
                            p.set(d);
                            self.update(ctx);
                        } else if button == 1 {
                            self.drag = Some(i);
                            self.bar_to(i, m.x, area, ctx);
                        }
                    }
                    Some(Hit::Row(i)) => self.sel = i,
                    Some(Hit::Cell(i, k)) => {
                        if let Preview::Phrases(ph) = &mut self.preview {
                            if let Some(p) = ph.get_mut(i) {
                                p.pick = k;
                            }
                        }
                    }
                    None => {}
                }
            }
            MouseEv::Drag => {
                if let Some(i) = self.drag {
                    self.bar_to(i, m.x, area, ctx);
                }
            }
            MouseEv::Up { .. } => self.drag = None,
            MouseEv::Move => self.hover = self.hit(area, m.x, m.y),
            MouseEv::Wheel { dx, dy } => {
                if let Some(Hit::Row(i) | Hit::Bar(i) | Hit::Minus(i) | Hit::Plus(i)) =
                    self.hit(area, m.x, m.y)
                {
                    let d = if dy != 0.0 { dy } else { dx };
                    self.nudge(i, d > 0.0, m.mods.shift, ctx);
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
        let mut out = Vec::new();
        let Some((t, c)) = ctx.project.find_clip(self.clip) else {
            return Some(out);
        };
        let c = (**c).clone();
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
            &format!("{}  ·  {}", self.tool.name(), self.name),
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
        let ready = self.data.is_some() || matches!(self.tool, Tool::Tempo | Tool::Pitch);
        w::button(
            c,
            l.cancel,
            pal,
            "CANCEL",
            self.hover == Some(Hit::Cancel),
            false,
        );
        w::button(
            c,
            l.apply,
            pal,
            "APPLY",
            self.hover == Some(Hit::Apply),
            ready,
        );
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
        let len = (self.range.1 - self.range.0).max(1) as f32;
        let xf = |f: u64| pr.x + (f as f32 / len) * pr.w;
        let col = pal.accent;
        let lanes = if self.tool == Tool::BestTake {
            d.feats.len().max(1)
        } else {
            1
        };
        let lh = pr.h / lanes as f32;
        for (k, f) in d.feats.iter().enumerate().take(lanes) {
            let lr = R::new(pr.x, pr.y + k as f32 * lh, pr.w, lh);
            wave(c, lr.shrink(3.0), f, col, 0.55);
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
            Preview::None => {
                if self.tool == Tool::Tempo || self.tool == Tool::Pitch {
                    // The waveform is all there is to show.
                }
            }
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
}

/// A clip's waveform from its features in `r`.
fn wave(c: &mut Canvas, r: R, f: &at::Feat, col: Rgb, a: f32) {
    let n = f.len();
    if n == 0 || r.w < 2.0 {
        return;
    }
    let cols = (r.w as usize).max(2);
    let mid = r.cy();
    let half = r.h / 2.0;
    let pts: Vec<(f32, f32, f32)> = (0..cols)
        .map(|i| {
            let k0 = i * n / cols;
            let k1 = ((i + 1) * n / cols).max(k0 + 1).min(n);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for k in k0..k1 {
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
) -> Result<Loaded, String> {
    use crate::engine::media::Media;
    let mut feats = Vec::new();
    let mut mono = Vec::new();
    let mut tempo = None;
    let n = files.len().max(1) as f32;
    for (i, (file, src)) in files.iter().enumerate() {
        let m = Media::open(&dir.join(file))?;
        let s = (src + a).min(m.frames);
        let e = (src + b).min(m.frames);
        let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
            .map(|ch| (s..e).map(|f| m.sample(f, ch)).collect())
            .collect();
        let mut p = |f: f32| {
            prog.store(
                (((i as f32 + f) / n) * 1000.0) as u32,
                std::sync::atomic::Ordering::Relaxed,
            )
        };
        feats.push(at::analyze(&chans, m.rate, &mut p));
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
    Ok(Loaded { feats, mono, tempo })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir, Fx, AUDIO};

    /// The dialog for `tool` on the demo's voice clip, analysed.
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
        assert!(rows.len() > 10);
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
            let (w, h) = (1280.0f32, 720.0f32);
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
}

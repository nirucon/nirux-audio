//! The EDIT, EFFECTS, RECORD and LIBRARY pages: each is one display the
//! plugin draws itself. A page is a list of items (buttons, knobs, text,
//! the waveform, lists) laid out from the studio's state; drawing, the
//! mouse and the hover help all walk the same list, so they always agree.
//! The buttons and knobs are the kit's own (`niruaudio::gui::editor`), so
//! the pages look like the rest of NIRUX AUDIO and follow the theme.
use crate::analyze;
use crate::edit;
use crate::library;
use crate::params::*;
use crate::print;
use crate::repair;
use crate::studio::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::{self as kit, MouseEvent};
use niruaudio::gui::theme::{Palette, Rgb};
use niruaudio::shared::{Gesture, Shared};
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The display ids of the pages (0 is PLAY's waveform).
pub const ID_EDIT: u32 = 1;
pub const ID_FX: u32 = 2;
pub const ID_RECORD: u32 = 3;
pub const ID_LIBRARY: u32 = 4;
/// PLAY/STOP and LOOP next to the page tabs, on every page (0.10).
pub const ID_TRANSPORT: u32 = 5;
/// The PACKS page (drawn by `multi::page`).
pub const ID_PACKS: u32 = 6;
/// The INSTRUMENT page (SAMPLE MY INSTRUMENT, drawn by `ownsample::page`).
pub const ID_OWN: u32 = 7;
pub const TRANSPORT_R: R = R::new(772.0, 58.0, 192.0, 28.0);

/// What a mouse drag is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Knob {
        tool: Tool,
        y0: f32,
        n0: f32,
    },
    /// Selecting in a waveform from `anchor` (frames).
    Select {
        anchor: usize,
        rect: R,
        moved: bool,
    },
    Overview {
        rect: R,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// The always-visible PLAY/STOP: the whole sample, or the selection
    /// on the EDIT page.
    Transport,
    /// LOOP for `Transport`.
    TransportLoop,
    Undo,
    Redo,
    Play,
    PlayLoop,
    Stop,
    ZoomIn,
    ZoomOut,
    ZoomSel,
    ZoomAll,
    Snap,
    Cut,
    Copy,
    Paste,
    Delete,
    Crop,
    Silence,
    SelAll,
    AutoTrim,
    NormPeak,
    NormLufs,
    FadeIn,
    FadeOut,
    Gain,
    Dc,
    Reverse,
    Mono,
    Stereo,
    DetectRoot,
    SetRoot,
    DetectTempo,
    FindLoop,
    LoopFromSel,
    XfadeLoop,
    UseLoop,
    LearnNoise,
    Rep(usize),
    RepPreview,
    RepApply,
    Cancel,
    FxPick(usize),
    FxUp,
    FxDown,
    FxPreview,
    FxPrint,
    FxReset,
    IrNext,
    Src(usize),
    App(usize),
    Refresh,
    Rec,
    RecStop,
    Thresh,
    Monitor,
    Search,
    Cat(Option<usize>),
    TagNext,
    LibPick(usize),
    LibUp,
    LibDown,
    LibPreview,
    LibLoad,
    LibRename,
    LibCat,
    LibTags,
    LibDelete,
    LibFolder,
    Rescan,
    SaveName,
    SaveTags,
    SaveCat(usize),
    Save,
}

#[derive(Clone, Debug)]
enum Item {
    Panel(R, &'static str),
    Button {
        r: R,
        label: String,
        act: Act,
        lit: bool,
        lamp: bool,
        help: &'static str,
    },
    Knob {
        x: f32,
        y: f32,
        size: f32,
        tool: Tool,
        label: &'static str,
        help: &'static str,
    },
    Text {
        x: f32,
        y: f32,
        align: Align,
        size: f32,
        text: String,
        strong: bool,
    },
    /// The waveform with selection (`overview`: also the scroll strip).
    Wave {
        r: R,
        overview: Option<R>,
    },
    /// A list row: what a click does, the text columns.
    Row {
        r: R,
        act: Act,
        lit: bool,
        cols: Vec<(f32, String)>,
        help: &'static str,
    },
    Screen(R),
    Meter(R),
    TakeWave(R),
    Progress(R),
}

// ---------------------------------------------------------------- knobs

pub struct KnobSpec {
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    pub log: bool,
    pub choices: &'static [&'static str],
}

const HUM: [&str; 3] = ["Auto", "50 Hz", "60 Hz"];

pub fn knob_spec(st: &State, t: Tool) -> KnobSpec {
    let k = |min, max, default, unit| KnobSpec {
        min,
        max,
        default,
        unit,
        log: false,
        choices: &[],
    };
    match t {
        Tool::FadeCurve => KnobSpec {
            choices: &edit::CURVES,
            ..k(0.0, 3.0, 3.0, "")
        },
        Tool::Gain => k(-24.0, 24.0, -3.0, "dB"),
        Tool::PeakDb => k(-24.0, 0.0, -1.0, "dB"),
        Tool::Lufs => k(-36.0, -6.0, -16.0, "LUFS"),
        Tool::TrimDb => k(-90.0, -20.0, -50.0, "dB"),
        Tool::XFade => KnobSpec {
            log: true,
            ..k(1.0, 1000.0, 50.0, "ms")
        },
        Tool::NrDb => k(0.0, 40.0, 18.0, "dB"),
        Tool::NrSens => k(0.0, 100.0, 50.0, "%"),
        Tool::HumBase => KnobSpec {
            choices: &HUM,
            ..k(0.0, 2.0, 0.0, "")
        },
        Tool::HumHarm => k(1.0, 16.0, 8.0, ""),
        Tool::HumWidth => k(0.0, 100.0, 30.0, "%"),
        Tool::ClickSens => k(0.0, 100.0, 50.0, "%"),
        Tool::Thresh => k(-60.0, 0.0, -30.0, "dB"),
        Tool::FxMix => k(0.0, 100.0, 100.0, "%"),
        Tool::Fx(i) => match print::get(st.fx).and_then(|e| e.knobs.get(i)) {
            Some(kn) => KnobSpec {
                min: kn.min,
                max: kn.max,
                default: kn.default,
                unit: kn.unit,
                log: kn.log,
                choices: kn.choices,
            },
            None => k(0.0, 1.0, 0.0, ""),
        },
    }
}

impl KnobSpec {
    pub fn norm(&self, v: f32) -> f32 {
        if self.max <= self.min {
            return 0.0;
        }
        if self.log && self.min > 0.0 {
            ((v.max(self.min) / self.min).ln() / (self.max / self.min).ln()).clamp(0.0, 1.0)
        } else {
            ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        }
    }

    pub fn value(&self, n: f32) -> f32 {
        let n = n.clamp(0.0, 1.0);
        let v = if self.log && self.min > 0.0 {
            self.min * (self.max / self.min).powf(n)
        } else {
            self.min + n * (self.max - self.min)
        };
        if !self.choices.is_empty() || (self.unit.is_empty() && self.max - self.min >= 4.0) {
            v.round()
        } else {
            v
        }
    }

    pub fn text(&self, v: f32) -> String {
        if !self.choices.is_empty() {
            return self
                .choices
                .get(v.round().max(0.0) as usize)
                .copied()
                .unwrap_or("")
                .to_string();
        }
        fmt_unit(v, self.unit)
    }
}

/// A value with its unit, short.
pub fn fmt_unit(v: f32, unit: &str) -> String {
    match unit {
        "dB" => format!("{v:+.1} dB"),
        "Hz" => {
            if v >= 1000.0 {
                format!("{:.2} kHz", v / 1000.0)
            } else if v >= 100.0 {
                format!("{v:.0} Hz")
            } else {
                format!("{v:.1} Hz")
            }
        }
        "ms" => {
            if v >= 1000.0 {
                format!("{:.2} s", v / 1000.0)
            } else if v >= 100.0 {
                format!("{v:.0} ms")
            } else {
                format!("{v:.1} ms")
            }
        }
        "s" => format!("{v:.2} s"),
        "%" => format!("{v:.0} %"),
        "st" => format!("{v:+.1} st"),
        "ct" => format!("{v:+.0} ct"),
        "x" => format!("{v:.2}x"),
        "bpm" => format!("{v:.0} bpm"),
        "LUFS" => format!("{v:.0} LUFS"),
        _ => {
            if (v - v.round()).abs() < 1e-4 {
                format!("{v:.0}")
            } else {
                format!("{v:.2}")
            }
        }
    }
}

fn secs(frames: usize, sr: f32) -> String {
    let s = frames as f32 / sr.max(1.0);
    if s >= 60.0 {
        format!("{}:{:05.2}", (s / 60.0) as u32, s % 60.0)
    } else {
        format!("{s:.2} s")
    }
}

// ---------------------------------------------------------------- layout

fn button(r: R, label: &str, act: Act, lit: bool, help: &'static str) -> Item {
    Item::Button {
        r,
        label: label.to_string(),
        act,
        lit,
        lamp: false,
        help,
    }
}

fn toggle(r: R, label: &str, act: Act, on: bool, help: &'static str) -> Item {
    Item::Button {
        r,
        label: label.to_string(),
        act,
        lit: on,
        lamp: true,
        help,
    }
}

fn text(x: f32, y: f32, align: Align, size: f32, t: impl Into<String>) -> Item {
    Item::Text {
        x,
        y,
        align,
        size,
        text: t.into(),
        strong: false,
    }
}

fn strong(x: f32, y: f32, align: Align, size: f32, t: impl Into<String>) -> Item {
    Item::Text {
        x,
        y,
        align,
        size,
        text: t.into(),
        strong: true,
    }
}

fn knob(x: f32, y: f32, size: f32, tool: Tool, label: &'static str, help: &'static str) -> Item {
    Item::Knob {
        x,
        y,
        size,
        tool,
        label,
        help,
    }
}

/// A grid of buttons: `cols` per row inside `r` from its top.
fn grid(
    out: &mut Vec<Item>,
    r: R,
    cols: usize,
    h: f32,
    items: Vec<(&str, Act, bool, &'static str)>,
) {
    let gap = 4.0;
    let w = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
    for (k, (label, act, lit, help)) in items.into_iter().enumerate() {
        let x = r.x + (k % cols) as f32 * (w + gap);
        let y = r.y + (k / cols) as f32 * (h + gap);
        out.push(button(R::new(x, y, w, h), label, act, lit, help));
    }
}

/// The bottom line: the last note, the job and its progress.
fn status(out: &mut Vec<Item>, s: &Studio, st: &State, r: R) {
    let busy = s.busy_label();
    if !busy.is_empty() {
        out.push(Item::Progress(R::new(r.x, r.y + 6.0, 300.0, 14.0)));
        out.push(text(
            r.x + 310.0,
            r.y + 6.0,
            Align::Left,
            9.5,
            format!("{busy}..."),
        ));
        out.push(button(
            R::new(r.right() - 80.0, r.y + 2.0, 80.0, 22.0),
            "CANCEL",
            Act::Cancel,
            false,
            "Stop the running job",
        ));
    } else {
        out.push(text(r.x, r.y + 6.0, Align::Left, 9.5, st.note.clone()));
    }
}

/// PLAY/STOP and LOOP, reachable on every page without a keyboard.
fn transport(s: &Studio, st: &State, rr: R) -> Vec<Item> {
    let playing = s.player.is_playing();
    vec![
        Item::Button {
            r: R::new(rr.x, rr.y, 118.0, rr.h),
            label: if playing {
                "STOP".into()
            } else {
                "PLAY".into()
            },
            act: Act::Transport,
            lit: playing,
            lamp: true,
            help: "Play the sample (EDIT: the selection) or stop",
        },
        Item::Button {
            r: R::new(rr.x + 126.0, rr.y, rr.w - 126.0, rr.h),
            label: "LOOP".into(),
            act: Act::TransportLoop,
            lit: st.loop_all,
            lamp: true,
            help: "PLAY loops until STOP",
        },
    ]
}

fn edit_page(s: &Studio, st: &State, rr: R) -> Vec<Item> {
    let mut out = Vec::new();
    let (x0, y0) = (rr.x, rr.y);
    let playing = s.player.is_playing();
    // Toolbar.
    let tb = [
        ("UNDO", Act::Undo, 54.0, false, "Undo the last edit"),
        ("REDO", Act::Redo, 54.0, false, "Redo"),
        (
            "PLAY",
            Act::Play,
            54.0,
            playing,
            "Play the selection (or from the cursor)",
        ),
        (
            "LOOP",
            Act::PlayLoop,
            54.0,
            false,
            "Play the selection looped",
        ),
        ("STOP", Act::Stop, 54.0, false, "Stop playing"),
        (
            "ZOOM +",
            Act::ZoomIn,
            58.0,
            false,
            "Zoom in (or the mouse wheel)",
        ),
        ("ZOOM -", Act::ZoomOut, 58.0, false, "Zoom out"),
        ("SEL", Act::ZoomSel, 44.0, false, "Zoom to the selection"),
        ("ALL", Act::ZoomAll, 44.0, false, "Show the whole sample"),
    ];
    let mut x = x0;
    for (label, act, w, lit, help) in tb {
        out.push(button(R::new(x, y0, w, 22.0), label, act, lit, help));
        x += w + 4.0;
        if matches!(act, Act::Redo | Act::Stop) {
            x += 8.0;
        }
    }
    x += 8.0;
    out.push(toggle(
        R::new(x, y0, 92.0, 22.0),
        "SNAP ZERO",
        Act::Snap,
        st.snap,
        "Selection edges snap to zero crossings",
    ));
    let n = st.audio.len();
    let info = if n == 0 {
        "NO AUDIO".to_string()
    } else {
        let ch = if st.audio.stereo() { "STEREO" } else { "MONO" };
        let mark = if st.edited { " *" } else { "" };
        format!(
            "{}{}   {}   {ch}",
            st.name.to_uppercase(),
            mark,
            secs(n, s.sr)
        )
    };
    out.push(strong(rr.right(), y0 + 1.0, Align::Right, 9.5, info));
    let sel = if st.has_selection() {
        format!(
            "SELECTION {} AT {}",
            secs(st.sel.1 - st.sel.0, s.sr),
            secs(st.sel.0, s.sr)
        )
    } else {
        format!(
            "CURSOR {}   NO SELECTION: TOOLS ACT ON ALL",
            secs(st.sel.0, s.sr)
        )
    };
    out.push(text(rr.right(), y0 + 13.0, Align::Right, 8.0, sel));
    // The waveform and the overview.
    let wave = R::new(x0, y0 + 28.0, rr.w, 196.0);
    let ov = R::new(x0, y0 + 228.0, rr.w, 16.0);
    out.push(Item::Wave {
        r: wave,
        overview: Some(ov),
    });
    // Panels.
    let py = y0 + 252.0;
    let ph = 188.0;
    let widths = [150.0, 330.0, 222.0, 234.0];
    let titles = ["EDIT", "CLEAN UP", "PITCH AND LOOP", "REPAIR"];
    let mut px = x0;
    let mut panels = Vec::new();
    for (w, t) in widths.iter().zip(titles) {
        let r = R::new(px, py, *w, ph);
        out.push(Item::Panel(r, t));
        panels.push(r.shrink(8.0));
        px += w + 4.0;
    }
    let inner = |r: R| R::new(r.x, r.y + 14.0, r.w, r.h - 14.0);
    let p = inner(panels[0]);
    grid(
        &mut out,
        p,
        2,
        24.0,
        vec![
            ("CUT", Act::Cut, false, "Cut the selection to the clipboard"),
            ("COPY", Act::Copy, false, "Copy the selection"),
            (
                "PASTE",
                Act::Paste,
                false,
                "Paste at the cursor (over a selection)",
            ),
            ("DELETE", Act::Delete, false, "Delete the selection"),
            ("CROP", Act::Crop, false, "Keep only the selection"),
            ("SILENCE", Act::Silence, false, "Make the selection silent"),
            (
                "SELECT ALL",
                Act::SelAll,
                false,
                "Select everything (or double click)",
            ),
        ],
    );
    let p = inner(panels[1]);
    grid(
        &mut out,
        R::new(p.x, p.y, 160.0, p.h),
        2,
        24.0,
        vec![
            (
                "AUTO TRIM",
                Act::AutoTrim,
                false,
                "Cut silence at both ends (Trim level)",
            ),
            (
                "NORMALIZE",
                Act::NormPeak,
                false,
                "Bring the peak to the Peak level",
            ),
            (
                "LOUDNESS",
                Act::NormLufs,
                false,
                "Bring the loudness to the LUFS level",
            ),
            ("GAIN", Act::Gain, false, "Change the level by Gain"),
            (
                "FADE IN",
                Act::FadeIn,
                false,
                "Fade the selection in (Curve)",
            ),
            (
                "FADE OUT",
                Act::FadeOut,
                false,
                "Fade the selection out (Curve)",
            ),
            ("DC", Act::Dc, false, "Remove a DC offset"),
            ("REVERSE", Act::Reverse, false, "Play backwards"),
            ("MONO", Act::Mono, false, "Make the sample mono"),
            ("STEREO", Act::Stereo, false, "Make the sample stereo"),
        ],
    );
    let kx = p.x + 182.0;
    let ks = 30.0;
    for (k, (t, l, h)) in [
        (Tool::FadeCurve, "CURVE", "Fade shape"),
        (Tool::Gain, "GAIN", "Level change for GAIN"),
        (Tool::PeakDb, "PEAK", "Peak level for NORMALIZE"),
        (Tool::Lufs, "LUFS", "Loudness for LOUDNESS"),
        (Tool::TrimDb, "TRIM", "Silence level for AUTO TRIM"),
    ]
    .into_iter()
    .enumerate()
    {
        let col = (k % 3) as f32;
        let row = (k / 3) as f32;
        out.push(knob(
            kx + 22.0 + col * 48.0,
            p.y + 40.0 + row * 78.0,
            ks,
            t,
            l,
            h,
        ));
    }
    let p = inner(panels[2]);
    grid(
        &mut out,
        R::new(p.x, p.y, 130.0, p.h),
        1,
        20.0,
        vec![
            ("DETECT ROOT", Act::DetectRoot, false, "Find the root note"),
            (
                "SET ROOT",
                Act::SetRoot,
                false,
                "Use it: Root and Fine on PLAY",
            ),
            (
                "DETECT TEMPO",
                Act::DetectTempo,
                false,
                "Find the tempo of a loop",
            ),
            (
                "FIND LOOP",
                Act::FindLoop,
                false,
                "Best loop points in the selection",
            ),
            (
                "LOOP = SEL",
                Act::LoopFromSel,
                false,
                "The selection becomes the loop",
            ),
            (
                "CROSSFADE",
                Act::XfadeLoop,
                false,
                "Bake a seamless loop (X-Fade)",
            ),
            (
                "USE LOOP",
                Act::UseLoop,
                false,
                "Loop In and Out on PLAY, Loop on",
            ),
        ],
    );
    out.push(knob(
        p.right() - 34.0,
        p.y + 40.0,
        30.0,
        Tool::XFade,
        "X-FADE",
        "Loop crossfade length",
    ));
    let root = match &st.pitch {
        Some(pi) => format!("{} {:+.0} CT", NOTES[pi.midi.min(127) as usize], pi.cents),
        None => "ROOT ?".into(),
    };
    let tempo = match &st.tempo {
        Some(t) if t.beats > 0 => format!("{:.1} BPM {}B", t.bpm, t.beats),
        Some(t) => format!("{:.1} BPM", t.bpm),
        None => "TEMPO ?".into(),
    };
    let lp = match st.loop_pts {
        Some((a, b)) => format!("LOOP {}", secs(b - a, s.sr)),
        None => "NO LOOP".into(),
    };
    for (k, t) in [root, tempo, lp].into_iter().enumerate() {
        out.push(strong(
            p.right() - 34.0,
            p.y + 96.0 + k as f32 * 16.0,
            Align::Center,
            8.5,
            t,
        ));
    }
    let p = inner(panels[3]);
    let names = ["NOISE", "HUM", "CLICKS"];
    let helps = [
        "Spectral noise reduction from a learned profile",
        "Remove 50 or 60 Hz hum and its harmonics",
        "Remove vinyl clicks and crackle",
    ];
    for k in 0..3 {
        out.push(toggle(
            R::new(p.x + k as f32 * 74.0, p.y, 70.0, 22.0),
            names[k],
            Act::Rep(k),
            st.rep[k],
            helps[k],
        ));
    }
    let learned = if st.noise.is_some() {
        "LEARN (SET)"
    } else {
        "LEARN NOISE"
    };
    grid(
        &mut out,
        R::new(p.x, p.y + 26.0, p.w, 22.0),
        3,
        22.0,
        vec![
            (
                learned,
                Act::LearnNoise,
                st.noise.is_some(),
                "Select noise only, then learn it",
            ),
            (
                "PREVIEW",
                Act::RepPreview,
                false,
                "Hear the repair (not applied)",
            ),
            ("APPLY", Act::RepApply, false, "Repair the selection or all"),
        ],
    );
    for (k, (t, l, h)) in [
        (Tool::NrDb, "REDUCE", "How far the noise goes down"),
        (Tool::NrSens, "SENSE", "Noise threshold over the profile"),
        (Tool::HumBase, "HUM", "Mains frequency (Auto finds it)"),
        (Tool::HumHarm, "HARM", "Hum harmonics removed"),
        (Tool::ClickSens, "CLICKS", "Click sensitivity"),
    ]
    .into_iter()
    .enumerate()
    {
        out.push(knob(
            p.x + 22.0 + k as f32 * 45.0,
            p.y + 96.0,
            28.0,
            t,
            l,
            h,
        ));
    }
    status(&mut out, s, st, R::new(x0, rr.bottom() - 30.0, rr.w, 28.0));
    out
}

fn fx_page(s: &Studio, st: &State, rr: R) -> Vec<Item> {
    let mut out = Vec::new();
    let (x0, y0) = (rr.x, rr.y);
    // The effect list.
    let lr = R::new(x0, y0, 236.0, rr.h - 34.0);
    out.push(Item::Panel(lr, "EFFECTS"));
    out.push(Item::Screen(R::new(
        lr.x + 4.0,
        lr.y + 18.0,
        lr.w - 8.0,
        lr.h - 52.0,
    )));
    let rows = ((lr.h - 52.0) / 17.0) as usize;
    let n = print::count();
    let first = st.fx_scroll.min(n.saturating_sub(rows));
    let mut last_group = "";
    for (k, e) in print::effects().enumerate().skip(first).take(rows) {
        let y = lr.y + 22.0 + (k - first) as f32 * 17.0;
        let g = if e.group != last_group { e.group } else { "" };
        last_group = e.group;
        out.push(Item::Row {
            r: R::new(lr.x + 6.0, y, lr.w - 12.0, 16.0),
            act: Act::FxPick(k),
            lit: k == st.fx,
            cols: vec![(6.0, e.name.to_uppercase()), (140.0, g.to_uppercase())],
            help: e.help,
        });
    }
    let by = lr.bottom() - 28.0;
    out.push(button(
        R::new(lr.x + 8.0, by, 106.0, 20.0),
        "UP",
        Act::FxUp,
        false,
        "Scroll the list (or the wheel)",
    ));
    out.push(button(
        R::new(lr.x + 122.0, by, 106.0, 20.0),
        "DOWN",
        Act::FxDown,
        false,
        "Scroll the list",
    ));
    // The sample with its selection.
    let rx = x0 + 244.0;
    let rw = rr.right() - rx;
    out.push(Item::Wave {
        r: R::new(rx, y0, rw, 112.0),
        overview: None,
    });
    let (a, b, whole) = st.target();
    let target = if whole {
        format!("APPLIES TO THE WHOLE SAMPLE ({})", secs(b - a, s.sr))
    } else {
        format!(
            "APPLIES TO THE SELECTION ({} AT {})",
            secs(b - a, s.sr),
            secs(a, s.sr)
        )
    };
    out.push(text(rx, y0 + 116.0, Align::Left, 8.5, target));
    out.push(text(
        rr.right(),
        y0 + 116.0,
        Align::Right,
        8.5,
        "DRAG TO SELECT, DOUBLE CLICK FOR ALL",
    ));
    // The effect.
    let pr = R::new(rx, y0 + 132.0, rw, 230.0);
    out.push(Item::Panel(pr, "PRINT"));
    if let Some(e) = print::get(st.fx) {
        out.push(strong(
            pr.x + 12.0,
            pr.y + 22.0,
            Align::Left,
            16.0,
            e.name.to_uppercase(),
        ));
        let mut kind = e.group.to_uppercase();
        if e.tail {
            kind.push_str("   RINGS ON PAST THE SELECTION");
        }
        out.push(text(pr.x + 12.0, pr.y + 44.0, Align::Left, 8.5, kind));
        out.push(text(pr.x + 12.0, pr.y + 58.0, Align::Left, 9.5, e.help));
        let nk = e.knobs.len();
        let slot = (pr.w - 24.0) / 7.0;
        for (k, kn) in e.knobs.iter().enumerate() {
            out.push(knob(
                pr.x + 12.0 + (k as f32 + 0.5) * slot,
                pr.y + 128.0,
                40.0,
                Tool::Fx(k),
                kn.name,
                "Effect setting (double click: default)",
            ));
        }
        let _ = nk;
        if !has_mix(e) {
            out.push(knob(
                pr.x + 12.0 + 6.5 * slot,
                pr.y + 128.0,
                40.0,
                Tool::FxMix,
                "MIX",
                "Original and printed sound",
            ));
        }
        if e.name == "Convolution" {
            let name = st
                .ir
                .and_then(|i| st.irs.get(i))
                .and_then(|p| p.file_stem())
                .map(|x| x.to_string_lossy().to_uppercase())
                .unwrap_or_else(|| "BUILT-IN DARK HALL".into());
            out.push(button(
                R::new(pr.x + 12.0, pr.bottom() - 34.0, 300.0, 22.0),
                &format!("IR: {name}"),
                Act::IrNext,
                false,
                "Next impulse response (NIRUSPACE's library)",
            ));
        }
    }
    let by = pr.bottom() + 10.0;
    let playing = s.player.is_playing();
    grid(
        &mut out,
        R::new(rx, by, rw, 30.0),
        5,
        30.0,
        vec![
            (
                "PREVIEW",
                Act::FxPreview,
                playing,
                "Hear it first (up to 20 s, not printed)",
            ),
            ("STOP", Act::Stop, false, "Stop the preview"),
            (
                "PRINT",
                Act::FxPrint,
                false,
                "Burn it into the sample (undoable)",
            ),
            ("UNDO", Act::Undo, false, "Undo the last print or edit"),
            (
                "RESET",
                Act::FxReset,
                false,
                "This effect's settings back to default",
            ),
        ],
    );
    status(&mut out, s, st, R::new(x0, rr.bottom() - 30.0, rr.w, 28.0));
    out
}

fn record_page(s: &Studio, st: &State, rr: R) -> Vec<Item> {
    let mut out = Vec::new();
    let (x0, y0) = (rr.x, rr.y);
    let rec = s.rec.load(Ordering::Acquire);
    let idle = rec == REC_IDLE;
    // Sources.
    let sr = R::new(x0, y0, 330.0, rr.h - 34.0);
    out.push(Item::Panel(sr, "RECORD FROM"));
    let names = ["TRACK INPUT", "DESKTOP AUDIO", "ONE APPLICATION"];
    let helps = [
        "The track's input: a microphone or turntable",
        "Everything that goes to the speakers",
        "Only one program, e.g. the browser",
    ];
    for k in 0..3 {
        out.push(toggle(
            R::new(
                sr.x + 10.0,
                sr.y + 22.0 + k as f32 * 28.0,
                sr.w - 20.0,
                24.0,
            ),
            names[k],
            Act::Src(k),
            st.src == k,
            helps[k],
        ));
    }
    let ly = sr.y + 112.0;
    match st.src {
        SRC_TRACK => {
            for (k, line) in [
                "The plugin records its own audio input.",
                "In REAPER: arm the track, pick the input",
                "(the microphone or turntable channel) and",
                "turn on record monitoring, so the input",
                "reaches NIRUSAMPLE. MONITOR lets you hear",
                "it through the plugin while recording.",
            ]
            .iter()
            .enumerate()
            {
                out.push(text(
                    sr.x + 12.0,
                    ly + k as f32 * 15.0,
                    Align::Left,
                    9.0,
                    *line,
                ));
            }
            out.push(toggle(
                R::new(sr.x + 10.0, ly + 100.0, 140.0, 24.0),
                "MONITOR",
                Act::Monitor,
                st.monitor,
                "Hear the input through the plugin",
            ));
        }
        SRC_DESKTOP => {
            for (k, line) in [
                "Records what goes to the speakers (the",
                "default output's monitor) through",
                "PipeWire. REAPER's own sound is in it too",
                "when REAPER plays to the same output.",
            ]
            .iter()
            .enumerate()
            {
                out.push(text(
                    sr.x + 12.0,
                    ly + k as f32 * 15.0,
                    Align::Left,
                    9.0,
                    *line,
                ));
            }
        }
        _ => {
            let apps: Vec<(String, bool)> = st
                .graph
                .as_ref()
                .map(|g| {
                    g.apps
                        .iter()
                        .map(|a| (a.label.clone(), a.running))
                        .collect()
                })
                .unwrap_or_default();
            out.push(Item::Screen(R::new(
                sr.x + 10.0,
                ly - 4.0,
                sr.w - 20.0,
                196.0,
            )));
            if apps.is_empty() {
                out.push(text(
                    sr.x + 18.0,
                    ly + 4.0,
                    Align::Left,
                    9.0,
                    if st.graph.is_some() {
                        "NO APPLICATION PLAYS SOUND: START IT, REFRESH"
                    } else {
                        "PRESS REFRESH TO LIST THE APPLICATIONS"
                    },
                ));
            }
            for (k, (label, running)) in apps.iter().enumerate().take(11) {
                out.push(Item::Row {
                    r: R::new(sr.x + 14.0, ly + k as f32 * 17.0, sr.w - 28.0, 16.0),
                    act: Act::App(k),
                    lit: st.app == Some(k),
                    cols: vec![
                        (6.0, label.to_uppercase()),
                        (sr.w - 76.0, if *running { "PLAYING" } else { "" }.into()),
                    ],
                    help: "Record only this application",
                });
            }
            out.push(button(
                R::new(sr.x + 10.0, ly + 198.0, 120.0, 22.0),
                "REFRESH",
                Act::Refresh,
                false,
                "List the applications that play sound",
            ));
        }
    }
    if let Some(e) = &st.pw_error {
        out.push(strong(
            sr.x + 12.0,
            sr.bottom() - 18.0,
            Align::Left,
            8.5,
            crate::capture::short_error(e).to_uppercase(),
        ));
    }
    // Transport and level.
    let tx = x0 + 338.0;
    let tw = rr.right() - tx;
    let tr = R::new(tx, y0, tw, 150.0);
    out.push(Item::Panel(tr, "LEVEL"));
    out.push(Item::Meter(R::new(
        tr.x + 12.0,
        tr.y + 24.0,
        tw - 24.0,
        40.0,
    )));
    let (rl, rlit) = match rec {
        REC_ARMED => ("ARMED", true),
        REC_ON => ("RECORDING", true),
        _ => ("RECORD", false),
    };
    out.push(button(
        R::new(tr.x + 12.0, tr.y + 84.0, 150.0, 34.0),
        rl,
        Act::Rec,
        rlit,
        "Start recording (or arm at the threshold)",
    ));
    out.push(button(
        R::new(tr.x + 170.0, tr.y + 84.0, 100.0, 34.0),
        "STOP",
        Act::RecStop,
        false,
        "Stop: the take opens on EDIT",
    ));
    out.push(toggle(
        R::new(tr.x + 290.0, tr.y + 88.0, 130.0, 26.0),
        "THRESHOLD",
        Act::Thresh,
        st.thresh_on,
        "Start when the input passes the threshold",
    ));
    out.push(knob(
        tr.x + 450.0,
        tr.y + 101.0,
        34.0,
        Tool::Thresh,
        "LEVEL",
        "The threshold",
    ));
    let elapsed = st.take.data.len() / 2;
    out.push(Item::Text {
        x: tr.right() - 12.0,
        y: tr.y + 86.0,
        align: Align::Right,
        size: 22.0,
        text: secs(elapsed, s.sr),
        strong: true,
    });
    let max = format!(
        "AT MOST {:.0} MIN, 32-BIT FLOAT AT {:.1} KHZ",
        crate::sample::MAX_FRAMES as f32 / s.sr / 60.0,
        s.sr / 1000.0
    );
    out.push(text(tr.x + 12.0, tr.y + 68.0, Align::Left, 8.0, max));
    if st.take.clipped {
        out.push(strong(
            tr.x + 12.0,
            tr.y + 124.0,
            Align::Left,
            9.0,
            "CLIPPED: RECORD AGAIN LOWER",
        ));
    }
    let wr = R::new(tx, y0 + 158.0, tw, rr.h - 34.0 - 158.0);
    out.push(Item::Panel(wr, "TAKE"));
    out.push(Item::TakeWave(R::new(
        wr.x + 10.0,
        wr.y + 22.0,
        wr.w - 20.0,
        wr.h - 32.0,
    )));
    let _ = idle;
    status(&mut out, s, st, R::new(x0, rr.bottom() - 30.0, rr.w, 28.0));
    out
}

fn library_page(s: &Studio, st: &State, rr: R) -> Vec<Item> {
    let mut out = Vec::new();
    let (x0, y0) = (rr.x, rr.y);
    let q = s.shared.string(SLOT_SEARCH);
    let search = if q.is_empty() {
        "SEARCH".to_string()
    } else {
        format!("SEARCH: {}", q.to_uppercase())
    };
    out.push(button(
        R::new(x0, y0, 200.0, 22.0),
        &search,
        Act::Search,
        !q.is_empty(),
        "Find by name, tag or category",
    ));
    let cx = x0 + 208.0;
    let cw = 50.0;
    out.push(button(
        R::new(cx, y0, 36.0, 22.0),
        "ALL",
        Act::Cat(None),
        st.lib_cat.is_none(),
        "Every category",
    ));
    for (k, c) in library::CATEGORIES.iter().enumerate() {
        out.push(button(
            R::new(cx + 40.0 + k as f32 * (cw + 2.0), y0, cw, 22.0),
            &c.to_uppercase(),
            Act::Cat(Some(k)),
            st.lib_cat == Some(k),
            "Only this category",
        ));
    }
    let tag = match &st.lib_tag {
        Some(t) => format!("TAG: {}", t.to_uppercase()),
        None => "TAG: ANY".into(),
    };
    out.push(button(
        R::new(rr.right() - 120.0, y0, 120.0, 22.0),
        &tag,
        Act::TagNext,
        st.lib_tag.is_some(),
        "Step through the tags",
    ));
    // The list.
    let lr = R::new(x0, y0 + 28.0, rr.w, 262.0);
    out.push(Item::Screen(lr));
    let rows = ((lr.h - 22.0) / 16.0) as usize;
    let hits = &st.lib_hits;
    let first = st.lib_scroll.min(hits.len().saturating_sub(rows));
    out.push(text(lr.x + 10.0, lr.y + 4.0, Align::Left, 8.0, "NAME"));
    for (x, h) in [
        (330.0, "CATEGORY"),
        (420.0, "TAGS"),
        (720.0, "LENGTH"),
        (800.0, "ROOT"),
        (860.0, "TEMPO"),
    ] {
        out.push(text(lr.x + x, lr.y + 4.0, Align::Left, 8.0, h));
    }
    if hits.is_empty() {
        out.push(text(
            lr.x + 10.0,
            lr.y + 26.0,
            Align::Left,
            9.5,
            if st.lib.is_empty() {
                "THE LIBRARY IS EMPTY: SAVE A SAMPLE BELOW, OR IMPORT ON PLAY"
            } else {
                "NOTHING MATCHES"
            },
        ));
    }
    for (k, &i) in hits.iter().enumerate().skip(first).take(rows) {
        let Some(e) = st.lib.get(i) else { continue };
        let y = lr.y + 20.0 + (k - first) as f32 * 16.0;
        let root = e
            .root
            .map(|r| NOTES[r.min(127) as usize].to_string())
            .unwrap_or_default();
        let bpm = e.bpm.map(|b| format!("{b:.0}")).unwrap_or_default();
        let len = if e.seconds > 0.0 {
            format!("{:.2} S", e.seconds)
        } else {
            String::new()
        };
        let mut tags = e.tags.join(", ");
        if tags.chars().count() > 44 {
            tags = tags.chars().take(43).collect::<String>() + ".";
        }
        let mut name = e.name.clone();
        if name.chars().count() > 46 {
            name = name.chars().take(45).collect::<String>() + ".";
        }
        out.push(Item::Row {
            r: R::new(lr.x + 4.0, y, lr.w - 8.0, 15.0),
            act: Act::LibPick(i),
            lit: st.lib_pick == Some(i),
            cols: vec![
                (6.0, name.to_uppercase()),
                (326.0, e.category.to_uppercase()),
                (416.0, tags.to_uppercase()),
                (716.0, len),
                (796.0, root),
                (856.0, bpm),
            ],
            help: "Click to pick, double click to load",
        });
    }
    let info = format!("{} OF {} SAMPLES", hits.len(), st.lib.len());
    out.push(text(
        lr.right() - 8.0,
        lr.bottom() - 14.0,
        Align::Right,
        8.0,
        info,
    ));
    // Actions on the picked entry.
    let ay = lr.bottom() + 6.0;
    let del = if st.confirm_delete {
        "SURE? DELETE"
    } else {
        "DELETE"
    };
    grid(
        &mut out,
        R::new(x0, ay, rr.w, 24.0),
        11,
        24.0,
        vec![
            ("UP", Act::LibUp, false, "Scroll (or the wheel)"),
            ("DOWN", Act::LibDown, false, "Scroll"),
            ("PREVIEW", Act::LibPreview, false, "Hear the picked sample"),
            ("STOP", Act::Stop, false, "Stop the preview"),
            (
                "LOAD",
                Act::LibLoad,
                false,
                "Play it on the keys and edit it",
            ),
            ("RENAME", Act::LibRename, false, "Rename the picked sample"),
            (
                "CATEGORY",
                Act::LibCat,
                false,
                "Move it to the next category",
            ),
            (
                "TAGS",
                Act::LibTags,
                false,
                "Change its tags (a dash clears)",
            ),
            (
                del,
                Act::LibDelete,
                st.confirm_delete,
                "Delete the file (click twice)",
            ),
            ("FOLDER", Act::LibFolder, false, "Open the library folder"),
            ("RESCAN", Act::Rescan, false, "Read the folder again"),
        ],
    );
    // Saving the edited sample.
    let sv = R::new(x0, ay + 32.0, rr.w, rr.bottom() - 34.0 - (ay + 32.0));
    out.push(Item::Panel(sv, "SAVE THE EDITED SAMPLE (24-BIT WAV)"));
    let typed = s.shared.string(SLOT_NAME);
    let name = if typed.trim().is_empty() {
        st.name.clone()
    } else {
        typed
    };
    out.push(button(
        R::new(sv.x + 10.0, sv.y + 22.0, 260.0, 22.0),
        &format!("NAME: {}", name.to_uppercase()),
        Act::SaveName,
        false,
        "Type the name",
    ));
    let tags = s.shared.string(SLOT_TAGS);
    out.push(button(
        R::new(sv.x + 276.0, sv.y + 22.0, 260.0, 22.0),
        &format!(
            "TAGS: {}",
            if tags.is_empty() {
                "NONE".into()
            } else {
                tags.to_uppercase()
            }
        ),
        Act::SaveTags,
        false,
        "Free tags, separated by commas",
    ));
    out.push(button(
        R::new(sv.right() - 150.0, sv.y + 22.0, 140.0, 50.0),
        "SAVE",
        Act::Save,
        false,
        "Save as a new file in the library",
    ));
    for (k, c) in library::CATEGORIES.iter().enumerate() {
        out.push(toggle(
            R::new(sv.x + 10.0 + k as f32 * 86.0, sv.y + 50.0, 82.0, 22.0),
            &c.to_uppercase(),
            Act::SaveCat(k),
            st.save_cat == k,
            "The category (its folder in the library)",
        ));
    }
    let dir = library::library_dir()
        .map(|d| d.to_string_lossy().to_string())
        .unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    let shown = if !home.is_empty() && dir.starts_with(&home) {
        format!("~{}", &dir[home.len()..])
    } else {
        dir
    };
    out.push(text(
        sv.x + 10.0,
        sv.y + 80.0,
        Align::Left,
        8.5,
        format!(
            "LIBRARY: {shown}   ALSO ~/MUSIC/NIRUX SAMPLES FOR REAPER'S MEDIA EXPLORER   ROOT, LOOP AND TEMPO GO INTO THE WAV"
        ),
    ));
    status(&mut out, s, st, R::new(x0, rr.bottom() - 30.0, rr.w, 28.0));
    out
}

fn items(id: u32, s: &Studio, st: &State, rect: R) -> Vec<Item> {
    match id {
        ID_EDIT => edit_page(s, st, rect),
        ID_FX => fx_page(s, st, rect),
        ID_RECORD => record_page(s, st, rect),
        ID_LIBRARY => library_page(s, st, rect),
        ID_TRANSPORT => transport(s, st, rect),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------- drawing

thread_local! {
    /// Peak meter levels shown (decaying) and the clip lamp's hold.
    static METER: RefCell<([f32; 2], u32)> = const { RefCell::new(([0.0; 2], 0)) };
}

fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100_0000_01b3)
}

/// What the page shows changed: the studio's generation, the playhead,
/// the meter and the progress.
pub fn look(id: u32, shared: &Shared) -> u64 {
    let Some(s) = find(shared) else { return 0 };
    s.drawn();
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ id as u64;
    h = mix(h, s.gen.load(Ordering::Acquire));
    h = mix(h, shared.strings_gen.load(Ordering::Acquire));
    let pos = s.player.pos.get();
    h = mix(h, (pos / 256.0) as i64 as u64);
    h = mix(h, (s.job.progress() * 200.0) as u64);
    if id == ID_RECORD {
        s.metering.store(true, Ordering::Relaxed);
        let p = [
            niruaudio::shared::Meters::take_peak(&s.in_peak[0]),
            niruaudio::shared::Meters::take_peak(&s.in_peak[1]),
        ];
        METER.with(|m| {
            let mut m = m.borrow_mut();
            for (v, pk) in m.0.iter_mut().zip(p) {
                *v = (*v * 0.85).max(pk);
            }
            if p[0].max(p[1]) >= 0.999 {
                m.1 = 40;
            } else {
                m.1 = m.1.saturating_sub(1);
            }
            for v in m.0 {
                h = mix(h, (to_db(v) * 2.0) as i64 as u64);
            }
            h = mix(h, (m.1 > 0) as u64);
        });
    } else {
        s.metering.store(false, Ordering::Relaxed);
    }
    h
}

fn to_db(v: f32) -> f32 {
    20.0 * v.max(1e-6).log10()
}

pub fn draw(id: u32, c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let Some(s) = find(shared) else {
        c.text(
            Face::Sans,
            10.0,
            rect.cx(),
            rect.cy(),
            Align::Center,
            pal.label,
            1.0,
            "NOT RUNNING",
        );
        return;
    };
    s.drawn();
    if id == ID_LIBRARY {
        let need = !s.state().lib_scanned;
        if need && !s.is_busy() {
            s.state().lib_scanned = true;
            s.scan_library();
        }
    }
    if id == ID_FX {
        let need = s.state().irs.is_empty();
        if need {
            let irs = niruaudio::files::library_dir("ir")
                .map(|d| niruaudio::files::list(&d, &["wav", "flac", "aif", "aiff"]))
                .unwrap_or_default();
            if !irs.is_empty() {
                s.state().irs = irs;
            }
        }
    }
    let st = s.state();
    let list = items(id, &s, &st, rect);
    for it in &list {
        draw_item(c, it, &s, &st, pal, shared);
    }
}

fn draw_item(c: &mut Canvas, it: &Item, s: &Studio, st: &State, pal: &Palette, shared: &Shared) {
    match it {
        Item::Panel(r, title) => {
            c.rrect(*r, 6.0, pal.panel, 0.55);
            c.rrect_stroke(
                *r,
                6.0,
                Rgb::BLACK,
                if pal.light { 0.12 } else { 0.35 },
                1.0,
            );
            c.rrect_stroke(
                r.shrink(1.0),
                5.0,
                Rgb::WHITE,
                if pal.light { 0.5 } else { 0.05 },
                1.0,
            );
            kit::label(c, r.x + 10.0, r.y + 6.0, Align::Left, pal, title, 8.0);
        }
        Item::Button {
            r,
            label,
            lit,
            lamp,
            act,
            ..
        } => {
            let hover = st.hover == Some(act_key(*act));
            kit::button(c, *r, pal, hover, *lit);
            let mut lx = r.cx();
            let mut room = r.w - 8.0;
            if *lamp {
                kit::lamp(c, r.x + 10.0, r.cy(), 2.8, pal, *lit);
                lx += 6.0;
                room -= 14.0;
            }
            let mut size = 9.0;
            let mut sp = 0.5;
            while size > 6.5 && c.text_width(Face::Sans, size, label, sp) > room {
                size -= 0.5;
                sp = 0.2;
            }
            c.text_spaced(
                Face::Sans,
                size,
                lx,
                r.cy() - size * 0.63,
                Align::Center,
                if *lit { pal.text } else { pal.label },
                1.0,
                label,
                sp,
            );
        }
        Item::Knob {
            x,
            y,
            size,
            tool,
            label,
            ..
        } => {
            let ks = knob_spec(st, *tool);
            let v = st.tool(*tool);
            let hot = matches!(st.drag, Some(Drag::Knob { tool: t, .. }) if t == *tool);
            kit::knob(
                c,
                *x,
                *y,
                *size,
                label,
                ks.norm(v),
                ks.min < 0.0 && ks.max > 0.0,
                &ks.text(v),
                pal,
                hot,
            );
        }
        Item::Text {
            x,
            y,
            align,
            size,
            text,
            strong,
        } => {
            c.text(
                Face::Sans,
                *size,
                *x,
                *y,
                *align,
                if *strong { pal.text } else { pal.label },
                1.0,
                text,
            );
        }
        Item::Screen(r) => {
            c.rrect(*r, 5.0, pal.lcd_bg, 1.0);
            c.rrect_stroke(r.shrink(0.5), 5.0, pal.lcd_on, 0.12, 1.0);
        }
        Item::Row {
            r, lit, cols, act, ..
        } => {
            let hover = st.hover == Some(act_key(*act));
            if *lit {
                c.rect(*r, pal.lcd_on, 0.22);
            } else if hover {
                c.rect(*r, pal.lcd_on, 0.08);
            }
            for (x, t) in cols {
                c.text(
                    Face::Sans,
                    8.5,
                    r.x + x,
                    r.y + 2.0,
                    Align::Left,
                    pal.lcd_on,
                    if *lit { 1.0 } else { 0.8 },
                    t,
                );
            }
        }
        Item::Wave { r, overview } => draw_wave(c, *r, *overview, s, st, pal),
        Item::Meter(r) => draw_meter(c, *r, pal),
        Item::TakeWave(r) => draw_take(c, *r, st, pal),
        Item::Progress(r) => {
            c.rrect(*r, 3.0, pal.lcd_bg, 1.0);
            let f = s.job.progress();
            c.rrect(
                R::new(r.x + 1.0, r.y + 1.0, (r.w - 2.0) * f, r.h - 2.0),
                2.0,
                pal.accent,
                0.9,
            );
        }
    }
    let _ = shared;
}

/// The frame at x inside a wave rect (the view of the EDIT page, or the
/// whole sample on the EFFECTS page).
fn view_of(st: &State, overview: bool) -> (usize, usize) {
    if overview {
        (st.view.0, st.view.1.max(1))
    } else {
        (0, st.audio.len().max(1))
    }
}

fn draw_wave(c: &mut Canvas, r: R, ov: Option<R>, s: &Studio, st: &State, pal: &Palette) {
    c.rrect(r, 6.0, pal.lcd_bg, 1.0);
    c.rrect_stroke(r.shrink(0.5), 6.0, pal.lcd_on, 0.12, 1.0);
    let n = st.audio.len();
    let on = pal.lcd_on;
    if n == 0 {
        c.text(
            Face::Sans,
            10.0,
            r.cx(),
            r.cy() - 6.0,
            Align::Center,
            on,
            0.8,
            "NO AUDIO: LOAD A SAMPLE ON PLAY OR LIBRARY, OR RECORD ONE",
        );
        return;
    }
    let (v0, vl) = view_of(st, ov.is_some());
    let inner = r.shrink(4.0);
    let fx = |f: usize| inner.x + (f as f32 - v0 as f32) / vl as f32 * inner.w;
    // Selection.
    if st.has_selection() {
        let a = fx(st.sel.0).clamp(inner.x, inner.right());
        let b = fx(st.sel.1).clamp(inner.x, inner.right());
        c.rect(
            R::new(a, inner.y, (b - a).max(1.0), inner.h),
            pal.accent,
            0.22,
        );
    }
    // Lanes.
    let chs = st.audio.channels();
    let lane = inner.h / chs as f32;
    let cols = inner.w.max(1.0) as usize;
    for ch in 0..chs {
        let cy = inner.y + lane * (ch as f32 + 0.5);
        let half = lane * 0.5 - 2.0;
        c.line(inner.x, cy, inner.right(), cy, on, 0.12, 1.0);
        let mut top = Vec::with_capacity(cols + 2);
        let mut bot = Vec::with_capacity(cols + 2);
        for k in 0..cols {
            let f0 = v0 + (k as f64 * vl as f64 / cols as f64) as usize;
            let f1 = v0 + ((k + 1) as f64 * vl as f64 / cols as f64) as usize;
            if f0 >= n {
                break;
            }
            let (lo, hi) = st.peaks.range(&st.audio, ch, f0, f1.max(f0 + 1));
            let x = inner.x + k as f32 + 0.5;
            top.push((x, cy - hi.clamp(-1.0, 1.0) * half - 0.5));
            bot.push((x, cy - lo.clamp(-1.0, 1.0) * half + 0.5));
        }
        if top.len() > 1 {
            bot.reverse();
            top.extend(bot);
            c.polygon(&top, on, 0.7);
        }
    }
    // Loop points, cursor.
    if let Some((a, b)) = st.loop_pts {
        for (f, l) in [(a, "L"), (b, "L")] {
            let x = fx(f);
            if x >= inner.x && x <= inner.right() {
                c.line(x, inner.y, x, inner.bottom(), pal.warn, 0.9, 1.2);
                c.text(
                    Face::Mono,
                    8.0,
                    x + 2.0,
                    inner.y + 1.0,
                    Align::Left,
                    pal.warn,
                    1.0,
                    l,
                );
            }
        }
    }
    if !st.has_selection() {
        let x = fx(st.sel.0);
        if x >= inner.x && x <= inner.right() {
            c.line(x, inner.y, x, inner.bottom(), pal.accent, 0.9, 1.0);
        }
    }
    let pos = s.player.pos.get();
    if pos >= 0.0 {
        let x = fx(pos as usize);
        if x >= inner.x && x <= inner.right() {
            let col = on.mix(Rgb::WHITE, 0.65);
            c.line(x, inner.y, x, inner.bottom(), col, 0.95, 1.5);
        }
    }
    // The overview: the whole sample and the visible part.
    if let Some(o) = ov {
        c.rrect(o, 3.0, pal.lcd_bg, 1.0);
        let cols = o.w.max(1.0) as usize;
        let cy = o.cy();
        for k in 0..cols {
            let f0 = k * n / cols;
            let f1 = ((k + 1) * n / cols).max(f0 + 1);
            let mut m = 0.0f32;
            for ch in 0..chs {
                let (lo, hi) = st.peaks.range(&st.audio, ch, f0, f1);
                m = m.max(hi.abs()).max(lo.abs());
            }
            let x = o.x + k as f32;
            let hh = m.min(1.0) * (o.h * 0.5 - 1.0);
            c.line(x, cy - hh, x, cy + hh, on, 0.5, 1.0);
        }
        let a = o.x + v0 as f32 / n as f32 * o.w;
        let w = (vl as f32 / n as f32 * o.w).max(3.0);
        c.rrect_stroke(
            R::new(a, o.y, w.min(o.right() - a), o.h),
            2.0,
            pal.accent,
            0.9,
            1.5,
        );
    }
}

fn draw_meter(c: &mut Canvas, r: R, pal: &Palette) {
    let (lv, clip) = METER.with(|m| *m.borrow());
    c.rrect(r, 4.0, pal.lcd_bg, 1.0);
    let bar_w = r.w - 70.0;
    for (ch, level) in lv.iter().enumerate() {
        let y = r.y + 5.0 + ch as f32 * 14.0;
        let db = to_db(*level).max(-60.0);
        let f = (db + 60.0) / 60.0;
        let br = R::new(r.x + 6.0, y, bar_w, 10.0);
        c.rect(br, pal.lcd_on, 0.1);
        let w = bar_w * f;
        let green = (bar_w * 48.0 / 60.0).min(w);
        c.rect(R::new(br.x, y, green, 10.0), pal.lcd_on, 0.8);
        if w > green {
            c.rect(R::new(br.x + green, y, w - green, 10.0), pal.warn, 0.9);
        }
    }
    for db in [-48.0f32, -36.0, -24.0, -12.0, -6.0, 0.0] {
        let x = r.x + 6.0 + bar_w * (db + 60.0) / 60.0;
        c.text(
            Face::Mono,
            7.0,
            x,
            r.y + 31.0,
            Align::Center,
            pal.lcd_on,
            0.6,
            &format!("{db:.0}"),
        );
    }
    let lx = r.right() - 52.0;
    kit::lamp(c, lx, r.cy(), 5.0, pal, clip > 0);
    c.text(
        Face::Sans,
        9.0,
        lx + 10.0,
        r.cy() - 6.0,
        Align::Left,
        pal.lcd_on,
        0.9,
        "CLIP",
    );
}

fn draw_take(c: &mut Canvas, r: R, st: &State, pal: &Palette) {
    c.rrect(r, 5.0, pal.lcd_bg, 1.0);
    let env = &st.take.env;
    let on = pal.lcd_on;
    if env.is_empty() {
        c.text(
            Face::Sans,
            9.5,
            r.cx(),
            r.cy() - 6.0,
            Align::Center,
            on,
            0.7,
            "THE TAKE APPEARS HERE WHILE RECORDING",
        );
        return;
    }
    // At least 20 s across, then it squeezes.
    let span = env.len().max(940);
    let cy = r.cy();
    let half = r.h * 0.5 - 4.0;
    let cols = r.w as usize;
    for k in 0..cols {
        let b0 = k * span / cols;
        let b1 = ((k + 1) * span / cols).max(b0 + 1);
        if b0 >= env.len() {
            break;
        }
        let (mut lo, mut hi) = (0.0f32, 0.0f32);
        for e in &env[b0..b1.min(env.len())] {
            lo = lo.min(e.0);
            hi = hi.max(e.1);
        }
        let x = r.x + k as f32;
        c.line(x, cy - hi * half, x, cy - lo * half, on, 0.7, 1.0);
    }
}

// ---------------------------------------------------------------- input

/// A stable key per action for hover highlighting.
fn act_key(a: Act) -> usize {
    let mut h = 0u64;
    for b in format!("{a:?}").bytes() {
        h = h.wrapping_mul(31).wrapping_add(b as u64);
    }
    h as usize
}

fn hit(list: &[Item], x: f32, y: f32) -> Option<&Item> {
    list.iter().rev().find(|it| match it {
        Item::Button { r, .. } | Item::Row { r, .. } => r.contains(x, y),
        Item::Knob {
            x: kx, y: ky, size, ..
        } => {
            let rr = size * 0.5 + 6.0;
            (x - kx).powi(2) + (y - ky).powi(2) <= rr * rr
        }
        Item::Wave { r, overview } => {
            r.contains(x, y) || overview.is_some_and(|o| o.contains(x, y))
        }
        _ => false,
    })
}

pub fn help(id: u32, x: f32, y: f32, rect: R, shared: &Shared) -> Option<String> {
    let s = find(shared)?;
    let st = s.state();
    let list = items(id, &s, &st, rect);
    let (ax, ay) = (rect.x + x, rect.y + y);
    match hit(&list, ax, ay)? {
        Item::Button { help, .. } | Item::Row { help, .. } | Item::Knob { help, .. } => {
            Some(help.to_string())
        }
        Item::Wave { overview, .. } => Some(if overview.is_some_and(|o| o.contains(ax, ay)) {
            "Drag to scroll".into()
        } else {
            "Drag to select, shift extends, wheel zooms, double click: all".into()
        }),
        _ => None,
    }
}

fn frame_at(st: &State, r: R, overview: bool, x: f32) -> usize {
    let (v0, vl) = view_of(st, overview);
    let inner = r.shrink(4.0);
    let t = ((x - inner.x) / inner.w).clamp(0.0, 1.0) as f64;
    (v0 as f64 + t * vl as f64).round() as usize
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, rect: R, shared: &Shared) -> bool {
    let Some(s) = find(shared) else { return false };
    let (ax, ay) = (rect.x + x, rect.y + y);
    let list = {
        let st = s.state();
        items(id, &s, &st, rect)
    };
    match ev {
        MouseEvent::Move => {
            let key = match hit(&list, ax, ay) {
                Some(Item::Button { act, .. }) | Some(Item::Row { act, .. }) => Some(act_key(*act)),
                _ => None,
            };
            let mut st = s.state();
            if st.hover != key {
                st.hover = key;
                drop(st);
                s.bump();
            }
            false
        }
        MouseEvent::Down {
            button,
            shift,
            double,
        } => {
            let Some(it) = hit(&list, ax, ay).cloned() else {
                return false;
            };
            match it {
                Item::Button { act, .. } => {
                    if button == 1 {
                        act_on(&s, act, shared);
                    }
                    true
                }
                Item::Row { act, .. } => {
                    act_on(&s, act, shared);
                    if double {
                        match act {
                            Act::LibPick(_) => act_on(&s, Act::LibLoad, shared),
                            Act::FxPick(_) => act_on(&s, Act::FxPreview, shared),
                            _ => {}
                        }
                    }
                    true
                }
                Item::Knob { tool, .. } => {
                    let mut st = s.state();
                    let ks = knob_spec(&st, tool);
                    if double || button == 3 {
                        st.set_tool(tool, ks.default);
                        st.drag = None;
                    } else {
                        let n0 = ks.norm(st.tool(tool));
                        st.drag = Some(Drag::Knob { tool, y0: ay, n0 });
                    }
                    drop(st);
                    s.bump();
                    true
                }
                Item::Wave { r, overview } => {
                    let mut st = s.state();
                    if let Some(o) = overview.filter(|o| o.contains(ax, ay)) {
                        scroll_to(&mut st, o, ax);
                        st.drag = Some(Drag::Overview { rect: o });
                    } else if double {
                        let n = st.audio.len();
                        st.sel = (0, n);
                        st.drag = None;
                    } else {
                        let f = frame_at(&st, r, overview.is_some(), ax);
                        let anchor = if shift && st.has_selection() {
                            // Extend from the far edge.
                            if f < (st.sel.0 + st.sel.1) / 2 {
                                st.sel.1
                            } else {
                                st.sel.0
                            }
                        } else {
                            f
                        };
                        st.sel = (anchor.min(f), anchor.max(f));
                        st.drag = Some(Drag::Select {
                            anchor,
                            rect: r,
                            moved: shift,
                        });
                    }
                    drop(st);
                    s.bump();
                    true
                }
                _ => false,
            }
        }
        MouseEvent::Drag => {
            let mut st = s.state();
            match st.drag {
                Some(Drag::Knob { tool, y0, n0 }) => {
                    let ks = knob_spec(&st, tool);
                    let n = (n0 + (y0 - ay) / 200.0).clamp(0.0, 1.0);
                    st.set_tool(tool, ks.value(n));
                }
                Some(Drag::Select {
                    anchor, rect: r, ..
                }) => {
                    let ov = id == ID_EDIT;
                    let f = frame_at(&st, r, ov, ax);
                    st.sel = (anchor.min(f), anchor.max(f));
                    st.drag = Some(Drag::Select {
                        anchor,
                        rect: r,
                        moved: true,
                    });
                }
                Some(Drag::Overview { rect: o }) => scroll_to(&mut st, o, ax),
                None => return false,
            }
            drop(st);
            s.bump();
            true
        }
        MouseEvent::Up => {
            let mut st = s.state();
            let d = st.drag.take();
            if let Some(Drag::Select { moved, .. }) = d {
                if !moved {
                    st.sel = (st.sel.0, st.sel.0);
                } else if st.snap && st.has_selection() {
                    let radius = (0.01 * s.sr) as usize;
                    let a = edit::zero_crossing(&st.audio, st.sel.0, radius);
                    let b = edit::zero_crossing(&st.audio, st.sel.1, radius);
                    if b > a {
                        st.sel = (a, b);
                    }
                }
            }
            drop(st);
            s.bump();
            d.is_some()
        }
        MouseEvent::Wheel { dy, shift } => {
            let it = hit(&list, ax, ay).cloned();
            let mut st = s.state();
            match it {
                Some(Item::Wave {
                    r,
                    overview: Some(_),
                }) => {
                    if shift {
                        let step = (st.view.1 / 8).max(1) as f32 * -dy.signum();
                        let start = (st.view.0 as f32 + step).max(0.0) as usize;
                        st.view.0 = start;
                    } else {
                        let f = frame_at(&st, r, true, ax);
                        zoom(&mut st, if dy > 0.0 { 0.7 } else { 1.0 / 0.7 }, f);
                    }
                    st.clamp();
                }
                Some(Item::Knob { tool, .. }) => {
                    let ks = knob_spec(&st, tool);
                    let step = if ks.choices.is_empty() {
                        0.02
                    } else {
                        1.0 / (ks.max - ks.min).max(1.0)
                    };
                    let n = ks.norm(st.tool(tool)) + step * dy.signum();
                    st.set_tool(tool, ks.value(n));
                }
                _ => {
                    let d = if dy > 0.0 { -3i64 } else { 3 };
                    match id {
                        ID_FX => st.fx_scroll = (st.fx_scroll as i64 + d).max(0) as usize,
                        ID_LIBRARY => st.lib_scroll = (st.lib_scroll as i64 + d).max(0) as usize,
                        _ => return false,
                    }
                    st.fx_scroll = st.fx_scroll.min(print::count().saturating_sub(1));
                    st.lib_scroll = st.lib_scroll.min(st.lib_hits.len().saturating_sub(1));
                }
            }
            drop(st);
            s.bump();
            true
        }
    }
}

fn scroll_to(st: &mut State, o: R, x: f32) {
    let n = st.audio.len();
    let t = ((x - o.x) / o.w).clamp(0.0, 1.0);
    let centre = (t * n as f32) as usize;
    st.view.0 = centre.saturating_sub(st.view.1 / 2);
    st.clamp();
}

fn zoom(st: &mut State, factor: f32, around: usize) {
    let n = st.audio.len().max(1);
    let len = ((st.view.1 as f32 * factor) as usize).clamp(64.min(n), n);
    let rel = (around.saturating_sub(st.view.0)) as f32 / st.view.1.max(1) as f32;
    st.view = ((around as f32 - rel * len as f32).max(0.0) as usize, len);
    st.clamp();
}

fn act_on(s: &Arc<Studio>, act: Act, shared: &Shared) {
    match act {
        Act::Transport => {
            if s.player.is_playing() {
                s.stop();
            } else {
                let on_edit =
                    shared.scope[crate::sample::S_PAGE].get() as usize == crate::studio::PAGE_EDIT;
                let (a, b, looped) = {
                    let st = s.state();
                    let (a, b) = if on_edit && st.has_selection() {
                        st.sel
                    } else {
                        (0, st.audio.len())
                    };
                    (a, b, st.loop_all)
                };
                s.play_range(a, b, looped);
            }
        }
        Act::TransportLoop => {
            {
                let mut st = s.state();
                st.loop_all = !st.loop_all;
            }
            s.bump();
        }
        Act::Undo => s.run("Undo", |s| s.undo(false)),
        Act::Redo => s.run("Redo", |s| s.undo(true)),
        Act::Play | Act::PlayLoop => {
            let (a, b) = {
                let st = s.state();
                if st.has_selection() {
                    st.sel
                } else {
                    (st.sel.0, st.audio.len())
                }
            };
            s.play_range(a, b, act == Act::PlayLoop);
        }
        Act::Stop => s.stop(),
        Act::ZoomIn | Act::ZoomOut => {
            let mut st = s.state();
            let c = if st.has_selection() {
                (st.sel.0 + st.sel.1) / 2
            } else {
                st.view.0 + st.view.1 / 2
            };
            zoom(&mut st, if act == Act::ZoomIn { 0.5 } else { 2.0 }, c);
        }
        Act::ZoomSel => {
            let mut st = s.state();
            if st.has_selection() {
                let pad = (st.sel.1 - st.sel.0) / 20;
                st.view = (st.sel.0.saturating_sub(pad), st.sel.1 - st.sel.0 + 2 * pad);
                st.clamp();
            }
        }
        Act::ZoomAll => s.state().view_all(),
        Act::Snap => {
            let mut st = s.state();
            st.snap = !st.snap;
        }
        Act::SelAll => {
            let mut st = s.state();
            st.sel = (0, st.audio.len());
        }
        Act::Cut => s.edit("Cut", true, |a, x, y, s| {
            s.state().clipboard = Some(Arc::new(a.slice(x, y)));
            Ok((edit::delete(a, x, y), Some((x, x))))
        }),
        Act::Copy => {
            let st = s.state();
            if st.has_selection() {
                let (a, b) = st.sel;
                let audio = st.audio.clone();
                drop(st);
                s.run("Copy", move |s| {
                    let clip = Arc::new(audio.slice(a, b));
                    let mut st = s.state();
                    st.clipboard = Some(clip);
                    st.note = format!("Copied {}", secs(b - a, s.sr));
                });
            } else {
                drop(st);
                s.note("Copy: select a range first");
            }
        }
        Act::Paste => {
            let clip = s.state().clipboard.clone();
            match clip {
                None => s.note("Paste: the clipboard is empty"),
                Some(clip) => {
                    let (a, b) = s.state().sel;
                    s.run("Paste", move |s| {
                        let audio = s.state().audio.clone();
                        let new = edit::replace(&audio, a, b, &clip);
                        s.commit(new, "Paste", Some((a, a + clip.len())));
                    });
                }
            }
        }
        Act::Delete => s.edit("Delete", true, |a, x, y, _| {
            Ok((edit::delete(a, x, y), Some((x, x))))
        }),
        Act::Crop => s.edit("Crop", true, |a, x, y, _| {
            Ok((edit::crop(a, x, y), Some((0, y - x))))
        }),
        Act::Silence => s.edit("Silence", true, |a, x, y, _| {
            Ok((edit::silence(a, x, y), None))
        }),
        Act::AutoTrim => {
            let db = s.state().trim_db;
            s.edit("Auto trim", false, move |a, _, _, _| {
                let (x, y) = analyze::trim_bounds(a, db);
                if y <= x {
                    return Err("Auto trim: everything is below the level".into());
                }
                Ok((edit::crop(a, x, y), Some((0, 0))))
            })
        }
        Act::NormPeak => {
            let db = s.state().peak_db;
            s.edit("Normalize", false, move |a, x, y, _| {
                Ok((edit::normalize_peak(a, x, y, db), None))
            })
        }
        Act::NormLufs => {
            let target = s.state().lufs;
            s.edit("Loudness", false, move |a, x, y, s| {
                let part = a.slice(x, y);
                let l = analyze::loudness_lufs(&part);
                let (g, held) = edit::loudness_gain(l, target, part.peak());
                if !l.is_finite() {
                    return Err("Loudness: it is silent".into());
                }
                let out = edit::gain(a, x, y, g);
                s.note(if held {
                    format!("Loudness: {l:.1} LUFS, raised {g:+.1} dB (held at the peak)")
                } else {
                    format!("Loudness: {l:.1} to {target:.0} LUFS")
                });
                Ok((out, None))
            })
        }
        Act::Gain => {
            let db = s.state().gain_db;
            s.edit("Gain", false, move |a, x, y, _| {
                Ok((edit::gain(a, x, y, db), None))
            })
        }
        Act::FadeIn | Act::FadeOut => {
            let c = s.state().fade_curve;
            let inn = act == Act::FadeIn;
            s.edit(
                if inn { "Fade in" } else { "Fade out" },
                true,
                move |a, x, y, _| {
                    Ok((
                        if inn {
                            edit::fade_in(a, x, y, c)
                        } else {
                            edit::fade_out(a, x, y, c)
                        },
                        None,
                    ))
                },
            )
        }
        Act::Dc => s.edit("DC removal", false, |a, x, y, _| {
            Ok((edit::remove_dc(a, x, y), None))
        }),
        Act::Reverse => s.edit("Reverse", false, |a, x, y, _| {
            Ok((edit::reverse(a, x, y), None))
        }),
        Act::Mono => s.edit("Mono", false, |a, _, _, _| {
            if !a.stereo() {
                return Err("It is mono already".into());
            }
            Ok((edit::to_mono(a), None))
        }),
        Act::Stereo => s.edit("Stereo", false, |a, _, _, _| {
            if a.stereo() {
                return Err("It is stereo already".into());
            }
            Ok((edit::to_stereo(a), None))
        }),
        Act::DetectRoot => s.run("Root", |s| {
            let part = {
                let st = s.state();
                let (a, b, _) = st.target();
                st.audio.slice(a, b)
            };
            let p = analyze::detect_pitch(&part);
            let mut st = s.state();
            st.note = match &p {
                Some(p) => format!(
                    "Root {} {:+.0} cents ({:.1} Hz): SET ROOT uses it",
                    NOTES[p.midi.min(127) as usize],
                    p.cents,
                    p.hz
                ),
                None => "No clear pitch (noise or drums?)".into(),
            };
            st.pitch = p;
            drop(st);
            s.bump();
        }),
        Act::SetRoot => {
            let p = s.state().pitch;
            match p {
                Some(p) => {
                    shared.edit(ROOT, p.midi as f32, Gesture::Single);
                    shared.edit(FINE, (-p.cents).round(), Gesture::Single);
                    s.note(format!(
                        "Root {} and Fine {:+.0} set on PLAY",
                        NOTES[p.midi.min(127) as usize],
                        -p.cents.round()
                    ));
                }
                None => s.note("DETECT ROOT first"),
            }
        }
        Act::DetectTempo => s.run("Tempo", |s| {
            let part = {
                let st = s.state();
                let (a, b, _) = st.target();
                st.audio.slice(a, b)
            };
            let t = analyze::detect_tempo(&part);
            let mut st = s.state();
            st.note = match &t {
                Some(t) if t.beats > 0 => format!(
                    "{:.1} BPM, {} beats (saved with the sample)",
                    t.bpm, t.beats
                ),
                Some(t) => format!("{:.1} BPM (saved with the sample)", t.bpm),
                None => "No clear tempo".into(),
            };
            st.tempo = t;
            drop(st);
            s.bump();
        }),
        Act::FindLoop => s.run("Find loop", |s| {
            let (audio, a, b) = {
                let st = s.state();
                let (a, b, _) = st.target();
                (st.audio.clone(), a, b)
            };
            let min = (0.1 * s.sr) as usize;
            let r = analyze::find_loop(&audio, a, b, min);
            let mut st = s.state();
            match r {
                Some((x, y, score)) => {
                    st.loop_pts = Some((x, y));
                    st.sel = (x, y);
                    st.note = format!(
                        "Loop {} long, match {:.0} %: USE LOOP",
                        secs(y - x, s.sr),
                        score * 100.0
                    );
                }
                None => st.note = "No loop found (select a longer steady part)".into(),
            }
            drop(st);
            s.bump();
        }),
        Act::LoopFromSel => {
            let mut st = s.state();
            if st.has_selection() {
                st.loop_pts = Some(st.sel);
                st.note = "The selection is the loop: USE LOOP".into();
            } else {
                st.note = "Select the loop first".into();
            }
        }
        Act::XfadeLoop => {
            let (lp, ms) = {
                let st = s.state();
                (st.loop_pts, st.xfade_ms)
            };
            match lp {
                None => s.note("Set a loop first (FIND LOOP or LOOP = SEL)"),
                Some((ls, le)) => s.edit("Loop crossfade", false, move |a, _, _, s| {
                    let x = ((ms * 0.001 * s.sr) as usize)
                        .min(ls)
                        .min((le - ls) / 2)
                        .max(1);
                    Ok((analyze::crossfade_loop(a, ls, le, x), None))
                }),
            }
        }
        Act::UseLoop => {
            let (lp, n) = {
                let st = s.state();
                (st.loop_pts, st.audio.len().max(1) as f32)
            };
            match lp {
                Some((a, b)) => {
                    shared.edit(START, 0.0f32.min(a as f32 / n * 100.0), Gesture::Single);
                    shared.edit(LOOP_START, a as f32 / n * 100.0, Gesture::Single);
                    shared.edit(LOOP_END, b as f32 / n * 100.0, Gesture::Single);
                    shared.edit(LOOP, 1.0, Gesture::Single);
                    s.note("Loop In and Out set on PLAY, Loop on");
                }
                None => s.note("Set a loop first"),
            }
        }
        Act::LearnNoise => {
            let st = s.state();
            if !st.has_selection() {
                drop(st);
                s.note("Select a part with only the noise, then LEARN");
                return;
            }
            let part = st.audio.slice(st.sel.0, st.sel.1);
            drop(st);
            s.run("Learn noise", move |s| {
                let p = repair::learn_noise(&part);
                let mut st = s.state();
                st.note = if p.is_some() {
                    st.rep[0] = true;
                    "Noise learned: select what to clean (or nothing), APPLY".into()
                } else {
                    "Too short: select at least 0.1 s of noise".into()
                };
                st.noise = p;
                drop(st);
                s.bump();
            });
        }
        Act::Rep(k) => {
            let mut st = s.state();
            st.rep[k] = !st.rep[k];
        }
        Act::RepPreview => s.repair(true),
        Act::RepApply => s.repair(false),
        Act::Cancel => s.job.cancel(),
        Act::FxPick(i) => {
            let mut st = s.state();
            st.fx = i;
        }
        Act::FxUp => {
            let mut st = s.state();
            st.fx_scroll = st.fx_scroll.saturating_sub(8);
        }
        Act::FxDown => {
            let mut st = s.state();
            st.fx_scroll = (st.fx_scroll + 8).min(print::count().saturating_sub(1));
        }
        Act::FxPreview => s.preview_fx(),
        Act::FxPrint => s.print_fx(),
        Act::FxReset => {
            let mut st = s.state();
            let fx = st.fx;
            if let (Some(e), Some(v)) = (print::get(fx), st.fx_vals.get_mut(fx)) {
                *v = print::defaults(e);
            }
            st.fx_mix = 100.0;
        }
        Act::IrNext => {
            let mut st = s.state();
            let n = st.irs.len();
            st.ir = match st.ir {
                None if n > 0 => Some(0),
                Some(i) if i + 1 < n => Some(i + 1),
                _ => None,
            };
            if n == 0 {
                st.note = "No impulse responses: NIRUSPACE's library is empty".into();
            }
        }
        Act::Src(k) => {
            if s.rec.load(Ordering::Acquire) != REC_IDLE {
                s.note("Stop the recording first");
                return;
            }
            let mut st = s.state();
            st.src = k;
            s.src_track.store(k == SRC_TRACK, Ordering::Release);
            let need = k != SRC_TRACK && st.graph.is_none();
            s.monitor
                .store(st.monitor && k == SRC_TRACK, Ordering::Release);
            drop(st);
            if need {
                s.refresh_apps();
            }
        }
        Act::App(i) => {
            let mut st = s.state();
            st.app = Some(i);
        }
        Act::Refresh => s.refresh_apps(),
        Act::Rec => {
            let s2 = s.clone();
            s.run("Record", move |_| s2.rec_start());
        }
        Act::RecStop => {
            let s2 = s.clone();
            s.run("Stop", move |_| s2.rec_stop());
        }
        Act::Thresh => {
            let mut st = s.state();
            st.thresh_on = !st.thresh_on;
        }
        Act::Monitor => {
            let mut st = s.state();
            st.monitor = !st.monitor;
            s.monitor
                .store(st.monitor && st.src == SRC_TRACK, Ordering::Release);
        }
        Act::Search => shared.request_text("Search", SLOT_SEARCH),
        Act::Cat(c) => {
            let q = shared.string(SLOT_SEARCH);
            let mut st = s.state();
            st.lib_cat = c;
            st.refilter(&q);
        }
        Act::TagNext => {
            let q = shared.string(SLOT_SEARCH);
            let mut st = s.state();
            let tags = library::tags(&st.lib);
            st.lib_tag = match &st.lib_tag {
                None => tags.first().map(|t| t.0.clone()),
                Some(t) => {
                    let i = tags.iter().position(|x| &x.0 == t);
                    i.and_then(|i| tags.get(i + 1)).map(|x| x.0.clone())
                }
            };
            st.refilter(&q);
        }
        Act::LibPick(i) => {
            let mut st = s.state();
            st.lib_pick = Some(i);
            st.confirm_delete = false;
        }
        Act::LibUp => {
            let mut st = s.state();
            st.lib_scroll = st.lib_scroll.saturating_sub(10);
        }
        Act::LibDown => {
            let mut st = s.state();
            st.lib_scroll = (st.lib_scroll + 10).min(st.lib_hits.len().saturating_sub(1));
        }
        Act::LibPreview => {
            let p = picked(s);
            match p {
                None => s.note("Pick a sample first"),
                Some(p) => s.run("Preview", move |s| {
                    match load_audio(&p, s.sr, 30 * 48_000 * 4) {
                        Ok(a) => {
                            let a = if a.seconds() > 30.0 {
                                a.slice(0, (30.0 * s.sr) as usize)
                            } else {
                                a
                            };
                            s.play_audio(&a, usize::MAX / 2, false);
                        }
                        Err(e) => s.note(e),
                    }
                }),
            }
        }
        Act::LibLoad => match picked(s) {
            None => s.note("Pick a sample first"),
            Some(p) => s.load_entry(&p),
        },
        Act::LibRename => {
            if picked(s).is_some() {
                shared.request_text("New name", SLOT_RENAME);
            } else {
                s.note("Pick a sample first");
            }
        }
        Act::LibTags => {
            let cur = {
                let st = s.state();
                st.lib_pick
                    .and_then(|i| st.lib.get(i))
                    .map(|e| e.tags.join(", "))
            };
            match cur {
                Some(t) => {
                    shared.set_string(SLOT_ENTRY_TAGS, "");
                    let _ = t;
                    shared.request_text("Tags (a dash clears)", SLOT_ENTRY_TAGS);
                }
                None => s.note("Pick a sample first"),
            }
        }
        Act::LibCat => {
            let e = {
                let st = s.state();
                st.lib_pick
                    .and_then(|i| st.lib.get(i))
                    .map(|e| (e.path.clone(), e.category.clone(), e.tags.clone()))
            };
            match e {
                None => s.note("Pick a sample first"),
                Some((p, cat, tags)) => s.run("Category", move |s| {
                    let i = library::CATEGORIES
                        .iter()
                        .position(|c| *c == cat)
                        .unwrap_or(8);
                    let next = library::CATEGORIES[(i + 1) % 9];
                    let Some(dir) = library::library_dir() else {
                        return;
                    };
                    match library::set_meta(&dir, &p, next, &tags) {
                        Ok(np) => {
                            s.relink(&p, &np);
                            s.note(format!("Moved to {next}"));
                            s.rescan_keep(Some(np));
                        }
                        Err(e) => s.note(format!("Could not move it: {e}")),
                    }
                }),
            }
        }
        Act::LibDelete => {
            let p = picked(s);
            let confirm = s.state().confirm_delete;
            match p {
                None => s.note("Pick a sample first"),
                Some(_) if !confirm => {
                    let mut st = s.state();
                    st.confirm_delete = true;
                    st.note = "Click DELETE again to delete the file for good".into();
                }
                Some(p) => {
                    s.state().confirm_delete = false;
                    s.run("Delete", move |s| {
                        let Some(dir) = library::library_dir() else {
                            return;
                        };
                        match library::delete(&dir, &p) {
                            Ok(()) => {
                                s.note(format!("Deleted {}", stem(&p.to_string_lossy())));
                                s.state().lib_pick = None;
                                s.rescan_keep(None);
                            }
                            Err(e) => s.note(format!("Could not delete: {e}")),
                        }
                    });
                }
            }
        }
        Act::LibFolder => {
            if let Some(d) = library::library_dir() {
                let _ = std::fs::create_dir_all(&d);
                library::ensure_music_link(&d);
                let _ = std::process::Command::new("xdg-open")
                    .arg(&d)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
        }
        Act::Rescan => s.scan_library(),
        Act::SaveName => shared.request_text("Name", SLOT_NAME),
        Act::SaveTags => shared.request_text("Tags", SLOT_TAGS),
        Act::SaveCat(k) => s.state().save_cat = k,
        Act::Save => s.save_to_library(),
    }
    s.bump();
}

/// Whether an effect has its own Mix knob (then the page's MIX is hidden).
pub fn has_mix(e: &print::Effect) -> bool {
    e.knobs
        .iter()
        .any(|k| k.name.eq_ignore_ascii_case("mix") || k.name.eq_ignore_ascii_case("dry"))
}

fn picked(s: &Studio) -> Option<std::path::PathBuf> {
    let st = s.state();
    st.lib_pick
        .and_then(|i| st.lib.get(i))
        .map(|e| e.path.clone())
}

/// The centres of the buttons, rows and knobs of a page with their
/// labels (tests).
pub fn click_spots(id: u32, rect: R, shared: &Shared) -> Vec<(f32, f32, String)> {
    let Some(s) = find(shared) else {
        return Vec::new();
    };
    let st = s.state();
    items(id, &s, &st, rect)
        .into_iter()
        .filter_map(|it| match it {
            Item::Button { r, label, .. } => Some((r.cx(), r.cy(), label)),
            Item::Row { r, cols, .. } => Some((
                r.cx(),
                r.cy(),
                cols.first().map(|c| c.1.clone()).unwrap_or_default(),
            )),
            Item::Knob { x, y, label, .. } => Some((x, y, label.to_string())),
            _ => None,
        })
        .collect()
}

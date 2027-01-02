//! The studio behind the EDIT, EFFECTS, RECORD and LIBRARY pages: the
//! audio being edited (with undo), the recorder, the preview player link
//! and the worker thread that does everything slow. The editor (which
//! only gets `&Shared`) finds the studio of its instance in a registry,
//! as NIRUTUNE finds its session.
//!
//! Threads:
//! * The audio thread touches only atomics, the track-input ring and the
//!   two mailboxes (sample and preview clip), never `State`.
//! * The editor locks `State` for short moments (drawing, clicks) and
//!   queues jobs.
//! * The worker runs the jobs one at a time (edits, effects, analysis,
//!   files), drains recordings, writes the work file and frees what the
//!   audio thread hands back. A job locks `State` only to take its input
//!   and to put its result.
use crate::analyze;
use crate::audio::{Audio, Job};
use crate::capture;
use crate::edit;
use crate::library::{self, Entry};
use crate::meta::Meta;
use crate::params::*;
use crate::peaks::Peaks;
use crate::player::{Clip, Link};
use crate::print;
use crate::repair::{self, NoiseProfile};
use crate::sample::{self, Mailbox, Sample, MAX_FRAMES};
use niruaudio::shared::{AtomicF32, Gesture, Shared};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

// Pages (the kit's tabs; the page lives in scope slot `sample::S_PAGE`).
pub const PAGES: &[&str] = &[
    "Play",
    "Edit",
    "Effects",
    "Record",
    "Library",
    "Packs",
    "Instrument",
];
pub const PAGE_PLAY: usize = 0;
pub const PAGE_EDIT: usize = 1;
pub const PAGE_FX: usize = 2;
pub const PAGE_RECORD: usize = 3;
pub const PAGE_LIBRARY: usize = 4;
pub const PAGE_PACKS: usize = 5;
// 1.19 own instrument
/// SAMPLE MY INSTRUMENT (`ownsample::page`).
pub const PAGE_OWN: usize = 6;

// Text slots (`lib::STRINGS`).
pub const SLOT_SAMPLE: usize = 0;
pub const SLOT_ORIGINAL: usize = 1;
pub const SLOT_NAME: usize = 2;
pub const SLOT_TAGS: usize = 3;
pub const SLOT_SEARCH: usize = 4;
pub const SLOT_RENAME: usize = 5;
pub const SLOT_ENTRY_TAGS: usize = 6;

// Recorder states (`Studio::rec`, read by the audio thread).
pub const REC_IDLE: u32 = 0;
/// Waiting for the threshold: the track input already goes to the ring.
pub const REC_ARMED: u32 = 1;
pub const REC_ON: u32 = 2;

// Sources.
pub const SRC_TRACK: usize = 0;
pub const SRC_DESKTOP: usize = 1;
pub const SRC_APP: usize = 2;
// 1.19 own instrument
/// An audio input through PipeWire (chosen on the INSTRUMENT page).
pub const SRC_INPUT: usize = 3;

/// Undo memory budget (bytes of audio kept for undo and redo).
const UNDO_BYTES: usize = 1 << 30;
const UNDO_STEPS: usize = 40;

/// The track-input ring: interleaved stereo, about 5 s at 48 kHz.
pub const RING: usize = 1 << 19;

/// Lock-free ring of f32 for the track input (audio thread writes, the
/// worker reads), after NIRUTUNE's capture ring.
pub struct Ring {
    data: Box<[AtomicU32]>,
    w: AtomicU64,
    r: AtomicU64,
}

impl Default for Ring {
    fn default() -> Self {
        Ring {
            data: (0..RING).map(|_| AtomicU32::new(0)).collect(),
            w: AtomicU64::new(0),
            r: AtomicU64::new(0),
        }
    }
}

impl Ring {
    /// Audio thread: append; false (nothing written) when full.
    pub fn push(&self, x: &[f32]) -> bool {
        let w = self.w.load(Ordering::Relaxed);
        let r = self.r.load(Ordering::Acquire);
        if (w - r) as usize + x.len() > RING {
            return false;
        }
        for (k, s) in x.iter().enumerate() {
            self.data[(w as usize + k) & (RING - 1)].store(s.to_bits(), Ordering::Relaxed);
        }
        self.w.store(w + x.len() as u64, Ordering::Release);
        true
    }

    /// Worker: everything written since the last read.
    pub fn drain(&self, out: &mut Vec<f32>) {
        let w = self.w.load(Ordering::Acquire);
        let mut r = self.r.load(Ordering::Relaxed);
        while r < w {
            out.push(f32::from_bits(
                self.data[r as usize & (RING - 1)].load(Ordering::Relaxed),
            ));
            r += 1;
        }
        self.r.store(r, Ordering::Release);
    }
}

/// An undo or redo step.
pub struct Step {
    pub audio: Arc<Audio>,
    pub label: String,
}

/// A knob of the editor's own tools (not host parameters).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    FadeCurve,
    Gain,
    PeakDb,
    Lufs,
    TrimDb,
    XFade,
    NrDb,
    NrSens,
    HumBase,
    HumHarm,
    HumWidth,
    ClickSens,
    Thresh,
    FxMix,
    Fx(usize),
}

/// The live take while recording.
#[derive(Default)]
pub struct Take {
    /// Interleaved stereo.
    pub data: Vec<f32>,
    /// Min and max per 1024 frames (both channels), for the live picture.
    pub env: Vec<(f32, f32)>,
    pub clipped: bool,
    /// Frames before the threshold (pre-roll), interleaved.
    pre: Vec<f32>,
    pub started: Option<Instant>,
}

pub struct State {
    /// The always-visible PLAY loops (LOOP next to the tabs).
    pub loop_all: bool,
    // The work.
    pub audio: Arc<Audio>,
    pub peaks: Arc<Peaks>,
    pub name: String,
    /// The file the work came from ("" for a recording or the demo).
    pub source: String,
    /// Changed since it was loaded or saved to the library.
    pub edited: bool,
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
    pub clipboard: Option<Arc<Audio>>,
    /// The selection (a == b: a cursor, the tools act on everything).
    pub sel: (usize, usize),
    /// The visible frames: start and length.
    pub view: (usize, usize),
    pub snap: bool,
    pub pitch: Option<analyze::Pitch>,
    pub tempo: Option<analyze::Tempo>,
    pub loop_pts: Option<(usize, usize)>,
    pub noise: Option<NoiseProfile>,
    // Tool settings.
    pub fade_curve: usize,
    pub gain_db: f32,
    pub peak_db: f32,
    pub lufs: f32,
    pub trim_db: f32,
    pub xfade_ms: f32,
    pub rep: [bool; 3],
    pub nr_db: f32,
    pub nr_sens: f32,
    pub hum_base: usize,
    pub hum_harm: f32,
    pub hum_width: f32,
    pub click_sens: f32,
    // Effects page.
    pub fx: usize,
    pub fx_vals: Vec<Vec<f32>>,
    pub fx_mix: f32,
    pub fx_scroll: usize,
    pub irs: Vec<PathBuf>,
    pub ir: Option<usize>,
    /// The last preview: (effect, settings, mix, range, result).
    preview: Option<Preview>,
    // Record page.
    pub src: usize,
    pub graph: Option<capture::Graph>,
    pub app: Option<usize>,
    // 1.19 own instrument
    /// The audio input (index into `graph.inputs`) for SRC_INPUT.
    pub input: Option<usize>,
    pub pw_error: Option<String>,
    pub thresh_on: bool,
    pub thresh_db: f32,
    pub monitor: bool,
    pub take: Take,
    pub(crate) capture: Option<capture::Capture>,
    // Library page.
    pub lib: Vec<Entry>,
    pub lib_hits: Vec<usize>,
    pub lib_cat: Option<usize>,
    pub lib_tag: Option<String>,
    pub lib_pick: Option<usize>,
    pub lib_scroll: usize,
    pub lib_scanned: bool,
    pub confirm_delete: bool,
    pub save_cat: usize,
    pub last_saved: Option<PathBuf>,
    // Interaction (editor thread).
    pub drag: Option<crate::ui::Drag>,
    pub hover: Option<usize>,
    /// The result of the last action, shown under the tools.
    pub note: String,
}

impl State {
    fn new(sr: f32) -> State {
        let audio = Arc::new(Audio::silence(sr, 1, 0));
        State {
            loop_all: false,
            peaks: Arc::new(Peaks::new(&audio)),
            audio,
            name: String::new(),
            source: String::new(),
            edited: false,
            undo: Vec::new(),
            redo: Vec::new(),
            clipboard: None,
            sel: (0, 0),
            view: (0, 0),
            snap: true,
            pitch: None,
            tempo: None,
            loop_pts: None,
            noise: None,
            fade_curve: 3,
            gain_db: -3.0,
            peak_db: -1.0,
            lufs: -16.0,
            trim_db: -50.0,
            xfade_ms: 50.0,
            rep: [true, false, false],
            nr_db: 18.0,
            nr_sens: 50.0,
            hum_base: 0,
            hum_harm: 8.0,
            hum_width: 30.0,
            click_sens: 50.0,
            fx: 0,
            fx_vals: print::effects().map(print::defaults).collect(),
            fx_mix: 100.0,
            fx_scroll: 0,
            irs: Vec::new(),
            ir: None,
            preview: None,
            src: SRC_TRACK,
            graph: None,
            app: None,
            input: None,
            pw_error: None,
            thresh_on: false,
            thresh_db: -30.0,
            monitor: false,
            take: Take::default(),
            capture: None,
            lib: Vec::new(),
            lib_hits: Vec::new(),
            lib_cat: None,
            lib_tag: None,
            lib_pick: None,
            lib_scroll: 0,
            lib_scanned: false,
            confirm_delete: false,
            save_cat: 8,
            last_saved: None,
            drag: None,
            hover: None,
            note: String::new(),
        }
    }

    /// The range the tools act on: the selection, or everything.
    pub fn target(&self) -> (usize, usize, bool) {
        let n = self.audio.len();
        let (a, b) = (self.sel.0.min(n), self.sel.1.min(n));
        if b > a {
            (a, b, false)
        } else {
            (0, n, true)
        }
    }

    pub fn has_selection(&self) -> bool {
        self.sel.1 > self.sel.0
    }

    /// The value of a tool knob.
    pub fn tool(&self, t: Tool) -> f32 {
        match t {
            Tool::FadeCurve => self.fade_curve as f32,
            Tool::Gain => self.gain_db,
            Tool::PeakDb => self.peak_db,
            Tool::Lufs => self.lufs,
            Tool::TrimDb => self.trim_db,
            Tool::XFade => self.xfade_ms,
            Tool::NrDb => self.nr_db,
            Tool::NrSens => self.nr_sens,
            Tool::HumBase => self.hum_base as f32,
            Tool::HumHarm => self.hum_harm,
            Tool::HumWidth => self.hum_width,
            Tool::ClickSens => self.click_sens,
            Tool::Thresh => self.thresh_db,
            Tool::FxMix => self.fx_mix,
            Tool::Fx(k) => self
                .fx_vals
                .get(self.fx)
                .and_then(|v| v.get(k))
                .copied()
                .unwrap_or(0.0),
        }
    }

    pub fn set_tool(&mut self, t: Tool, v: f32) {
        match t {
            Tool::FadeCurve => self.fade_curve = v as usize,
            Tool::Gain => self.gain_db = v,
            Tool::PeakDb => self.peak_db = v,
            Tool::Lufs => self.lufs = v,
            Tool::TrimDb => self.trim_db = v,
            Tool::XFade => self.xfade_ms = v,
            Tool::NrDb => self.nr_db = v,
            Tool::NrSens => self.nr_sens = v,
            Tool::HumBase => self.hum_base = v as usize,
            Tool::HumHarm => self.hum_harm = v,
            Tool::HumWidth => self.hum_width = v,
            Tool::ClickSens => self.click_sens = v,
            Tool::Thresh => self.thresh_db = v,
            Tool::FxMix => self.fx_mix = v,
            Tool::Fx(k) => {
                let fx = self.fx;
                if let Some(x) = self.fx_vals.get_mut(fx).and_then(|v| v.get_mut(k)) {
                    *x = v;
                }
            }
        }
    }

    /// Show the whole sample.
    pub fn view_all(&mut self) {
        self.view = (0, self.audio.len().max(1));
    }

    /// Keep the view and the selection inside the audio.
    pub fn clamp(&mut self) {
        let n = self.audio.len();
        self.sel = (self.sel.0.min(n), self.sel.1.min(n));
        if self.sel.1 < self.sel.0 {
            self.sel = (self.sel.1, self.sel.0);
        }
        let len = self.view.1.clamp(16.min(n.max(1)), n.max(1));
        let start = self.view.0.min(n.saturating_sub(len));
        self.view = (start, len);
        if let Some((a, b)) = self.loop_pts {
            if b > n || a >= b {
                self.loop_pts = None;
            }
        }
    }

    fn undo_bytes(&self) -> usize {
        self.undo
            .iter()
            .chain(self.redo.iter())
            .map(|s| s.audio.bytes())
            .sum()
    }

    /// The library entries the filter shows.
    pub fn refilter(&mut self, query: &str) {
        let cat = self.lib_cat.map(|c| library::CATEGORIES[c]);
        self.lib_hits = library::filter(&self.lib, query, cat, self.lib_tag.as_deref());
        if let Some(p) = self.lib_pick {
            if !self.lib_hits.contains(&p) {
                self.lib_pick = None;
            }
        }
        self.lib_scroll = self.lib_scroll.min(self.lib_hits.len().saturating_sub(1));
    }
}

type Work = Box<dyn FnOnce(&Studio) + Send>;

/// A rendered effect: the result, its range, whether it has a tail, the
/// effect, its settings and the mix.
type Rendered = (Arc<Audio>, usize, usize, bool, usize, Vec<f32>, f32);
/// The last preview: effect, settings, mix, range and result.
type Preview = (usize, Vec<f32>, f32, (usize, usize), Arc<Audio>);

pub struct Studio {
    pub shared: Arc<Shared>,
    pub sr: f32,
    /// To the engine (the same mailbox the loader posts in).
    pub mail: Arc<Mailbox<Sample>>,
    pub player: Link,
    pub ring: Ring,
    pub rec: AtomicU32,
    /// The track input goes to the output while recording (monitoring).
    pub monitor: AtomicBool,
    /// Input peaks for the meter (audio thread or capture), linear.
    pub in_peak: [AtomicF32; 2],
    /// The RECORD page is open: the audio thread measures the input.
    pub metering: AtomicBool,
    /// The source is the track input (the audio thread records it).
    pub src_track: AtomicBool,
    pub st: Mutex<State>,
    /// Bumped whenever something the pages show changed.
    pub gen: AtomicU64,
    pub job: Job,
    /// What the worker is doing ("" when idle).
    pub busy: Mutex<String>,
    queue: Mutex<Vec<(String, Work)>>,
    pub quit: AtomicBool,
    /// A path the studio itself set in slot 0 (the loader leaves it).
    pub posted_path: Mutex<String>,
    /// When the work changed and is not yet in the work file.
    write_due: Mutex<Option<Instant>>,
    /// The work file of this instance (one per instance life).
    work_file: Mutex<Option<PathBuf>>,
    /// Editor drawn recently (ms since the studio started).
    pub drawn_ms: AtomicU64,
    born: Instant,
    strings_seen: AtomicU64,
    /// Root note metadata waiting for a load of this path.
    pub meta_for: Mutex<Option<(String, Meta)>>,
    /// The folder pw-dump and pw-record are run from (None: found on
    /// PATH). The tests point it at fakes instead of changing PATH, which
    /// every other test that starts a program would see.
    pub tools: Mutex<Option<PathBuf>>,
    // 1.19 own instrument
    /// SAMPLE MY INSTRUMENT (the INSTRUMENT page): its plan and session.
    pub own: Mutex<crate::ownsample::page::Wizard>,
}

impl Studio {
    pub fn new(shared: Arc<Shared>, sr: f32, mail: Arc<Mailbox<Sample>>) -> Studio {
        Studio {
            shared,
            sr,
            mail,
            player: Link::default(),
            ring: Ring::default(),
            rec: AtomicU32::new(REC_IDLE),
            monitor: AtomicBool::new(false),
            in_peak: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            metering: AtomicBool::new(false),
            src_track: AtomicBool::new(true),
            st: Mutex::new(State::new(sr)),
            gen: AtomicU64::new(1),
            job: Job::new(),
            busy: Mutex::new(String::new()),
            queue: Mutex::new(Vec::new()),
            quit: AtomicBool::new(false),
            posted_path: Mutex::new(String::new()),
            write_due: Mutex::new(None),
            work_file: Mutex::new(None),
            drawn_ms: AtomicU64::new(0),
            born: Instant::now(),
            strings_seen: AtomicU64::new(u64::MAX),
            meta_for: Mutex::new(None),
            tools: Mutex::new(None),
            own: Mutex::new(Default::default()),
        }
    }

    /// The program `name` (pw-dump, pw-record): from `tools` when set.
    pub fn tool(&self, name: &str) -> PathBuf {
        match &*self.tools.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(d) => d.join(name),
            None => PathBuf::from(name),
        }
    }

    /// Audio thread: whether the recorder takes the track input.
    #[inline]
    pub fn state_src_track(&self) -> bool {
        self.src_track.load(Ordering::Relaxed)
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn bump(&self) {
        self.gen.fetch_add(1, Ordering::Release);
    }

    pub fn note(&self, text: impl Into<String>) {
        self.state().note = text.into();
        self.bump();
    }

    pub fn now_ms(&self) -> u64 {
        self.born.elapsed().as_millis() as u64
    }

    /// The editor drew a page just now.
    pub fn drawn(&self) {
        self.drawn_ms.store(self.now_ms().max(1), Ordering::Relaxed);
    }

    pub fn editor_open(&self) -> bool {
        let d = self.drawn_ms.load(Ordering::Relaxed);
        d > 0 && self.now_ms().saturating_sub(d) < 1500
    }

    pub fn is_busy(&self) -> bool {
        // The queue first: work() sets busy before it lets go of the
        // queue, so an empty queue read here means busy is already set.
        !self.queue.lock().map(|q| q.is_empty()).unwrap_or(true)
            || !self.busy.lock().map(|b| b.is_empty()).unwrap_or(true)
    }

    pub fn busy_label(&self) -> String {
        self.busy.lock().map(|b| b.clone()).unwrap_or_default()
    }

    /// Queue a job for the worker.
    pub fn run(&self, label: &str, f: impl FnOnce(&Studio) + Send + 'static) {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((label.to_string(), Box::new(f)));
        self.bump();
    }

    /// The worker: one step (jobs, recording, the work file). Returns
    /// whether it did something.
    /// Something will need the worker soon: a recording, queued work or
    /// a work file waiting to be written (it keeps its quick period).
    pub fn wants_attention(&self) -> bool {
        self.rec.load(Ordering::Acquire) != REC_IDLE
            || !self
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
            || self
                .write_due
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
    }

    pub fn work(&self) -> bool {
        let next = {
            let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            if q.is_empty() {
                None
            } else {
                // Busy is set before the queue lock is let go, so
                // is_busy() never sees an empty queue and no job between
                // the two.
                let (label, f) = q.remove(0);
                *self.busy.lock().unwrap_or_else(|e| e.into_inner()) = label;
                Some(f)
            }
        };
        let mut did = false;
        if let Some(f) = next {
            self.job.reset();
            self.bump();
            f(self);
            self.busy.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.bump();
            did = true;
        }
        self.record_step();
        self.player.collect();
        self.watch_strings();
        let due = *self.write_due.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = due {
            if t.elapsed() > Duration::from_millis(1200)
                && self.rec.load(Ordering::Acquire) == REC_IDLE
            {
                self.write_work();
            }
        }
        did
    }

    // ------------------------------------------------------------ the work

    /// Make `audio` the work: post it to the engine (the keys play it at
    /// once) and update the PLAY page's picture.
    pub fn publish(&self, audio: &Audio) {
        if audio.is_empty() {
            return;
        }
        let s = Sample::new(&audio.ch, self.sr);
        sample::publish(&self.shared, s, self.sr, self.sr, &self.mail);
    }

    /// Replace the work with an edit result (undoable).
    pub fn commit(&self, new: Audio, label: &str, sel: Option<(usize, usize)>) {
        let peaks = Arc::new(Peaks::new(&new));
        let new = Arc::new(new);
        {
            let mut st = self.state();
            let old = std::mem::replace(&mut st.audio, new.clone());
            st.peaks = peaks;
            st.undo.push(Step {
                audio: old,
                label: label.to_string(),
            });
            st.redo.clear();
            while st.undo.len() > UNDO_STEPS || (st.undo.len() > 1 && st.undo_bytes() > UNDO_BYTES)
            {
                st.undo.remove(0);
            }
            st.edited = true;
            st.preview = None;
            if let Some(s) = sel {
                st.sel = s;
            }
            let n = new.len();
            if st.view.0 + st.view.1 > n || st.view.1 == 0 {
                st.view_all();
            }
            st.clamp();
            st.note = format!("{label}: done");
        }
        self.bump();
        self.publish(&new);
        *self.write_due.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    pub fn undo(&self, redo: bool) {
        let audio = {
            let mut st = self.state();
            let step = if redo { st.redo.pop() } else { st.undo.pop() };
            let Some(step) = step else {
                st.note = if redo {
                    "Nothing to redo".into()
                } else {
                    "Nothing to undo".into()
                };
                drop(st);
                self.bump();
                return;
            };
            let cur = std::mem::replace(&mut st.audio, step.audio.clone());
            st.peaks = Arc::new(Peaks::new(&step.audio));
            let back = Step {
                audio: cur,
                label: step.label.clone(),
            };
            if redo {
                st.undo.push(back);
            } else {
                st.redo.push(back);
            }
            st.note = format!("{} {}", if redo { "Redo" } else { "Undo" }, step.label);
            st.edited = true;
            st.preview = None;
            st.clamp();
            if st.view.1 == 0 {
                st.view_all();
            }
            step.audio
        };
        self.bump();
        self.publish(&audio);
        *self.write_due.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    /// A file (or the built-in sound) was loaded for playing: it becomes
    /// the work too (loader thread). Undo starts over.
    pub fn adopt(&self, audio: Audio, path: &str) {
        let work_dir = edits_dir();
        let in_edits = work_dir
            .as_ref()
            .is_some_and(|d| !path.is_empty() && Path::new(path).starts_with(d));
        let (name, source, edited) = if in_edits {
            let orig = self.shared.string(SLOT_ORIGINAL);
            (stem(if orig.is_empty() { path } else { &orig }), orig, true)
        } else if path.is_empty() {
            ("Built-in demo".to_string(), String::new(), false)
        } else {
            (stem(path), path.to_string(), false)
        };
        if !in_edits && !path.is_empty() {
            self.shared.set_string(SLOT_ORIGINAL, "");
        }
        let peaks = Arc::new(Peaks::new(&audio));
        {
            let mut st = self.state();
            st.audio = Arc::new(audio);
            st.peaks = peaks;
            st.name = name;
            st.source = source;
            st.edited = edited;
            st.undo.clear();
            st.redo.clear();
            st.sel = (0, 0);
            st.view_all();
            st.pitch = None;
            st.tempo = None;
            st.loop_pts = None;
            st.preview = None;
        }
        // A fresh work file for the next edit.
        *self.work_file.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.bump();
    }

    /// A recording (or a decoded file) as the new work, undoable.
    pub fn replace_work(&self, audio: Audio, name: &str, label: &str) {
        let n = audio.len();
        self.commit(audio, label, Some((0, 0)));
        let mut st = self.state();
        st.name = name.to_string();
        st.source = String::new();
        st.view = (0, n.max(1));
        st.pitch = None;
        st.tempo = None;
        st.loop_pts = None;
    }

    /// Write the work to this instance's work file and point the project
    /// at it, so a saved project reopens with the edits.
    pub fn write_work(&self) {
        *self.write_due.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let (audio, name, source) = {
            let st = self.state();
            (st.audio.clone(), st.name.clone(), st.source.clone())
        };
        if audio.is_empty() {
            return;
        }
        let Some(dir) = edits_dir() else { return };
        let path = {
            let mut wf = self.work_file.lock().unwrap_or_else(|e| e.into_inner());
            if wf.is_none() {
                *wf = Some(dir.join(format!("{} {}.wav", clean_name(&name), stamp())));
            }
            wf.clone().unwrap_or_default()
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let bytes = crate::wav::write(self.sr.round() as u32, 32, true, &audio.ch);
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, bytes).is_err() || std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            self.note("Could not write the work file");
            return;
        }
        let p = path.to_string_lossy().to_string();
        let orig = self.shared.string(SLOT_ORIGINAL);
        if orig.is_empty() && !source.is_empty() && !Path::new(&source).starts_with(&dir) {
            self.shared.set_string(SLOT_ORIGINAL, &source);
        }
        *self.posted_path.lock().unwrap_or_else(|e| e.into_inner()) = p.clone();
        self.shared.set_string(SLOT_SAMPLE, &p);
    }

    /// Flush a pending work file now (the instance is closing).
    pub fn flush(&self) {
        let due = self.write_due.lock().map(|d| d.is_some()).unwrap_or(false);
        if due {
            self.write_work();
        }
    }

    // ------------------------------------------------------------ edits

    /// Queue an edit of the target range: `f(audio, start, end)`.
    pub fn edit(
        &self,
        label: &'static str,
        need_sel: bool,
        f: impl FnOnce(&Audio, usize, usize, &Studio) -> Result<(Audio, Option<(usize, usize)>), String>
            + Send
            + 'static,
    ) {
        {
            let st = self.state();
            if st.audio.is_empty() {
                drop(st);
                self.note("Nothing to edit: load or record a sample");
                return;
            }
            if need_sel && !st.has_selection() {
                drop(st);
                self.note(format!("{label}: select a range first"));
                return;
            }
        }
        self.run(label, move |s| {
            let (audio, a, b) = {
                let st = s.state();
                let (a, b, _) = st.target();
                (st.audio.clone(), a, b)
            };
            match f(&audio, a, b, s) {
                Ok((new, sel)) => {
                    if !s.job.cancelled() {
                        s.commit(new, label, sel);
                    }
                }
                Err(e) => s.note(e),
            }
        });
    }

    // ------------------------------------------------------------ preview

    /// Play frames `a..b` of the work (looped or once).
    pub fn play_range(&self, a: usize, b: usize, looped: bool) {
        let audio = self.state().audio.clone();
        let (a, b) = (a.min(audio.len()), b.min(audio.len()));
        if b <= a {
            return;
        }
        self.shared.wake();
        let ch: Vec<Vec<f32>> = audio.ch.iter().map(|c| c[a..b].to_vec()).collect();
        self.player.play(Clip::new(&ch, a, looped, 1.0));
        self.bump();
    }

    pub fn play_audio(&self, audio: &Audio, offset: usize, looped: bool) {
        self.shared.wake();
        self.player.play(Clip::new(&audio.ch, offset, looped, 1.0));
        self.bump();
    }

    pub fn stop(&self) {
        self.player.stop();
        self.bump();
    }

    // ------------------------------------------------------------ effects

    /// Render the chosen effect on the target (worker). `full` false: at
    /// most 20 s of it (a preview). Returns the mixed result and the range.
    fn render_fx(&self, full: bool) -> Option<Rendered> {
        let (audio, a, b, fx, vals, mix, ir) = {
            let st = self.state();
            let (a, b, _) = st.target();
            let ir = st.ir.and_then(|i| st.irs.get(i).cloned());
            (
                st.audio.clone(),
                a,
                b,
                st.fx,
                st.fx_vals.get(st.fx).cloned().unwrap_or_default(),
                st.fx_mix,
                ir,
            )
        };
        let e = print::get(fx)?;
        if b <= a {
            self.note("Nothing to process");
            return None;
        }
        let b2 = if full {
            b
        } else {
            b.min(a + (20.0 * self.sr) as usize)
        };
        if e.name == "Convolution" {
            let imp = ir.and_then(|p| load_audio(&p, self.sr, 4_000_000).ok());
            print::space::set_impulse(imp);
        }
        let input = audio.slice(a, b2);
        let wet = (e.render)(&vals, &input, &self.job);
        if self.job.cancelled() {
            return None;
        }
        let m = if crate::ui::has_mix(e) {
            1.0
        } else {
            (mix * 0.01).clamp(0.0, 1.0)
        };
        let mut out = mix_dry(&input, wet, m);
        // Inside the sample: blend the edges over 3 ms so the printed part
        // joins the untouched audio without a step.
        if out.len() == input.len() || e.tail {
            let x = (0.003 * self.sr) as usize;
            edge_blend(&input, &mut out, x, a > 0, !e.tail && b2 < audio.len());
        }
        Some((Arc::new(out), a, b2, e.tail, fx, vals, mix))
    }

    pub fn preview_fx(&self) {
        self.run("Preview", |s| {
            if let Some((out, a, b, _, fx, vals, mix)) = s.render_fx(false) {
                s.play_audio(&out, a, false);
                let full = b == s.state().target().1;
                let mut st = s.state();
                st.preview = if full {
                    Some((fx, vals, mix, (a, b), out))
                } else {
                    None
                };
                st.note = "Previewing (not printed yet)".into();
                drop(st);
                s.bump();
            }
        });
    }

    pub fn print_fx(&self) {
        let name = {
            let st = self.state();
            if st.audio.is_empty() {
                drop(st);
                self.note("Nothing to print on: load or record a sample");
                return;
            }
            print::get(st.fx).map_or("Effect", |e| e.name)
        };
        self.run(name, |s| {
            // Reuse the preview when it covered the whole target with the
            // same settings.
            let reuse = {
                let st = s.state();
                let (a, b, _) = st.target();
                match &st.preview {
                    Some((fx, vals, mix, r, out))
                        if *fx == st.fx
                            && Some(vals) == st.fx_vals.get(st.fx)
                            && *mix == st.fx_mix
                            && *r == (a, b) =>
                    {
                        Some((out.clone(), a, b, print::get(*fx).is_some_and(|e| e.tail)))
                    }
                    _ => None,
                }
            };
            let got = reuse.or_else(|| {
                s.render_fx(true)
                    .map(|(out, a, b, tail, ..)| (out, a, b, tail))
            });
            let Some((out, a, b, tail)) = got else { return };
            let audio = s.state().audio.clone();
            let name = print::get(s.state().fx).map_or("Effect", |e| e.name);
            let new = if tail {
                edit::splice_tail(&audio, a, b, &out)
            } else {
                edit::replace(&audio, a, b, &out)
            };
            let sel = if tail { (a, b) } else { (a, a + out.len()) };
            s.commit(new, name, Some(sel));
        });
    }

    // ------------------------------------------------------------ repair

    pub fn repair(&self, preview: bool) {
        let (rep, noise) = {
            let st = self.state();
            (st.rep, st.noise.is_some())
        };
        if !rep.iter().any(|r| *r) {
            self.note("Repair: switch on Noise, Hum or Clicks");
            return;
        }
        if rep[0] && !noise {
            self.note("Noise: select noise only, then LEARN");
            return;
        }
        let label = if preview { "Repair preview" } else { "Repair" };
        self.run(label, move |s| {
            let (audio, a, b, st_vals) = {
                let st = s.state();
                let (a, b, _) = st.target();
                (
                    st.audio.clone(),
                    a,
                    b,
                    (
                        st.rep,
                        st.noise.clone(),
                        st.nr_db,
                        st.nr_sens,
                        st.hum_base,
                        st.hum_harm,
                        st.hum_width,
                        st.click_sens,
                    ),
                )
            };
            let (rep, noise, nr_db, nr_sens, hum_base, hum_harm, hum_width, click_sens) = st_vals;
            let b2 = if preview {
                b.min(a + (20.0 * s.sr) as usize)
            } else {
                b
            };
            let mut x = audio.slice(a, b2);
            let mut notes = Vec::new();
            if rep[2] {
                let (y, n) = repair::declick(&x, click_sens, &s.job);
                x = y;
                notes.push(format!("{n} clicks"));
            }
            if s.job.cancelled() {
                return;
            }
            if rep[1] {
                let base = match hum_base {
                    1 => Some(50.0),
                    2 => Some(60.0),
                    _ => repair::detect_hum(&x),
                };
                match base {
                    Some(f) => {
                        x = repair::dehum(&x, f, hum_harm.round() as usize, hum_width, &s.job);
                        notes.push(format!("hum {f:.0} Hz"));
                    }
                    None => notes.push("no hum found".into()),
                }
            }
            if s.job.cancelled() {
                return;
            }
            if rep[0] {
                if let Some(p) = noise {
                    x = repair::denoise(&x, &p, nr_db, nr_sens, &s.job);
                    notes.push("noise".into());
                }
            }
            if s.job.cancelled() {
                return;
            }
            if preview {
                s.play_audio(&x, a, false);
                s.note(format!("Repair preview: {}", notes.join(", ")));
            } else {
                let new = edit::replace(&audio, a, b2, &x);
                s.commit(new, "Repair", Some((a, b2)));
                s.note(format!("Repaired: {}", notes.join(", ")));
            }
        });
    }

    // ------------------------------------------------------------ recorder

    /// The input meter: peaks since the last read (editor), linear.
    pub fn take_meter(&self) -> [f32; 2] {
        [
            f32::from_bits(self.in_peak[0].get().to_bits()),
            f32::from_bits(self.in_peak[1].get().to_bits()),
        ]
        .map(|v| v.max(0.0))
    }

    pub fn reset_meter(&self) {
        self.in_peak[0].set(0.0);
        self.in_peak[1].set(0.0);
    }

    /// Start recording (armed when the threshold start is on).
    pub fn rec_start(&self) {
        let (src, thresh, app) = {
            let mut st = self.state();
            if self.rec.load(Ordering::Acquire) != REC_IDLE {
                return;
            }
            st.take = Take::default();
            st.pw_error = None;
            (st.src, st.thresh_on, st.app)
        };
        self.shared.wake();
        if src != SRC_TRACK {
            let target = {
                let st = self.state();
                match (src, app, &st.graph) {
                    (SRC_DESKTOP, _, _) => Some(capture::Target::Desktop),
                    // 1.19 own instrument
                    (SRC_INPUT, _, Some(g)) => {
                        st.input
                            .and_then(|i| g.inputs.get(i))
                            .map(|n| capture::Target::Source {
                                name: n.name.clone(),
                                label: n.label.clone(),
                            })
                    }
                    (SRC_INPUT, _, None) => None,
                    (_, Some(i), Some(g)) => g.apps.get(i).map(|n| capture::Target::App {
                        serial: n.serial,
                        label: n.label.clone(),
                    }),
                    _ => None,
                }
            };
            let Some(target) = target else {
                self.note(if src == SRC_INPUT {
                    "Pick an audio input first (INSTRUMENT page)"
                } else {
                    "Pick an application first (REFRESH)"
                });
                return;
            };
            let graph = match capture::query_with(&self.tool("pw-dump")) {
                Ok(g) => g,
                Err(e) => {
                    let mut st = self.state();
                    st.pw_error = Some(e.clone());
                    st.note = e;
                    drop(st);
                    self.bump();
                    return;
                }
            };
            match capture::Capture::start_with(
                &self.tool("pw-record"),
                capture::args(&target, &graph, self.sr.round() as u32),
            ) {
                Ok(c) => {
                    let mut st = self.state();
                    st.capture = Some(c);
                    st.graph = Some(graph);
                }
                Err(e) => {
                    let mut st = self.state();
                    st.pw_error = Some(e.clone());
                    st.note = e;
                    drop(st);
                    self.bump();
                    return;
                }
            }
        } else {
            // Whatever is left in the ring is old.
            self.ring.drain(&mut Vec::new());
        }
        self.state().take.started = if thresh { None } else { Some(Instant::now()) };
        self.rec
            .store(if thresh { REC_ARMED } else { REC_ON }, Ordering::Release);
        self.note(if thresh {
            "Armed: recording starts at the threshold"
        } else {
            "Recording"
        });
    }

    /// Stop and make the take the work.
    pub fn rec_stop(&self) {
        // 1.19 own instrument: the wizard keeps its own recording.
        if crate::ownsample::page::owns_recording(self) {
            crate::ownsample::page::stop(self);
            return;
        }
        let was = self.rec.swap(REC_IDLE, Ordering::AcqRel);
        if was == REC_IDLE {
            return;
        }
        self.record_step();
        let (take, capture) = {
            let mut st = self.state();
            (std::mem::take(&mut st.take), st.capture.take())
        };
        if let Some(c) = capture {
            c.stop();
        }
        self.finish_take(take, was == REC_ON);
    }

    fn finish_take(&self, take: Take, started: bool) {
        let frames = take.data.len() / 2;
        if !started || frames < (0.05 * self.sr) as usize {
            self.note("Nothing recorded");
            return;
        }
        let mut l = Vec::with_capacity(frames);
        let mut r = Vec::with_capacity(frames);
        for f in take.data.chunks_exact(2) {
            l.push(f[0]);
            r.push(f[1]);
        }
        // The same on both sides (a mono input): keep it mono.
        let same = l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-7);
        let ch = if same { vec![l] } else { vec![l, r] };
        let audio = Audio::new(self.sr, ch);
        let name = format!("Recording {}", stamp());
        let clipped = take.clipped;
        self.replace_work(audio, &name, "Record");
        self.note(if clipped {
            "Recorded: it clipped, record again lower"
        } else {
            "Recorded: edit it, then save it to the library"
        });
        self.shared.scope[sample::S_PAGE].set(PAGE_EDIT as f32);
    }

    /// Worker: move recorded frames into the take.
    pub(crate) fn record_step(&self) {
        let state = self.rec.load(Ordering::Acquire);
        let mut buf = Vec::new();
        let mut cap_err = None;
        {
            let st = self.state();
            if let Some(c) = &st.capture {
                c.drain(&mut buf);
                let p = c.take_peak();
                niruaudio::shared::Meters::raise_peak(&self.in_peak[0], p);
                niruaudio::shared::Meters::raise_peak(&self.in_peak[1], p);
                cap_err = c.error();
            }
        }
        if st_src_is_track(self) {
            self.ring.drain(&mut buf);
        }
        // 1.19 own instrument: the wizard's recording goes to its session.
        if crate::ownsample::page::owns_recording(self) {
            crate::ownsample::page::feed(self, &buf, cap_err);
            return;
        }
        if let Some(e) = cap_err {
            self.rec.store(REC_IDLE, Ordering::Release);
            let (take, capture) = {
                let mut st = self.state();
                st.pw_error = Some(e.clone());
                (std::mem::take(&mut st.take), st.capture.take())
            };
            if let Some(c) = capture {
                c.stop();
            }
            let started = take.started.is_some();
            self.finish_take(take, started);
            self.note(e);
            return;
        }
        if buf.is_empty() || state == REC_IDLE {
            return;
        }
        let thresh = {
            let st = self.state();
            10f32.powf(st.thresh_db / 20.0)
        };
        let mut st = self.state();
        let take = &mut st.take;
        if state == REC_ARMED {
            let hit = buf.iter().position(|v| v.abs() >= thresh);
            match hit {
                None => {
                    // Keep 100 ms of pre-roll.
                    take.pre.extend_from_slice(&buf);
                    let keep = ((0.1 * self.sr) as usize) * 2;
                    if take.pre.len() > keep {
                        let cut = take.pre.len() - keep;
                        take.pre.drain(..cut);
                    }
                    return;
                }
                Some(i) => {
                    let i = i & !1;
                    let mut data = std::mem::take(&mut take.pre);
                    data.extend_from_slice(&buf[..i]);
                    let keep = ((0.1 * self.sr) as usize) * 2;
                    if data.len() > keep {
                        data.drain(..data.len() - keep);
                    }
                    data.extend_from_slice(&buf[i..]);
                    buf = data;
                    take.started = Some(Instant::now());
                    self.rec.store(REC_ON, Ordering::Release);
                }
            }
        }
        let room = (MAX_FRAMES * 2).saturating_sub(take.data.len());
        let n = buf.len().min(room) & !1;
        for f in buf[..n].chunks_exact(2) {
            if f[0].abs() >= 0.999 || f[1].abs() >= 0.999 {
                take.clipped = true;
            }
        }
        let start = take.data.len() / 2;
        take.data.extend_from_slice(&buf[..n]);
        // The picture: min and max per 1024 frames.
        let frames = take.data.len() / 2;
        let first = start / 1024;
        for b in first..frames.div_ceil(1024) {
            let a0 = b * 1024;
            let a1 = ((b + 1) * 1024).min(frames);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for i in a0..a1 {
                let v = 0.5 * (take.data[2 * i] + take.data[2 * i + 1]);
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if b < take.env.len() {
                take.env[b] = (lo, hi);
            } else {
                take.env.push((lo, hi));
            }
        }
        let full = take.data.len() >= MAX_FRAMES * 2;
        drop(st);
        self.bump();
        if full {
            self.rec_stop();
            self.note("Stopped at the longest sample (8 min at 48 kHz)");
        }
    }

    /// Refresh the application list (RECORD page).
    pub fn refresh_apps(&self) {
        self.run("Refresh", |s| {
            let r = capture::query_with(&s.tool("pw-dump"));
            let mut st = s.state();
            match r {
                Ok(g) => {
                    let n = g.apps.len();
                    st.graph = Some(g);
                    st.pw_error = None;
                    st.app = st.app.filter(|a| *a < n);
                    st.note = format!("{n} applications playing or paused");
                }
                Err(e) => {
                    st.pw_error = Some(e.clone());
                    st.note = e;
                }
            }
            drop(st);
            s.bump();
        });
    }

    // ------------------------------------------------------------ library

    pub fn scan_library(&self) {
        self.run("Library", |s| {
            let Some(dir) = library::library_dir() else {
                return;
            };
            let lib = library::scan(&dir);
            let q = s.shared.string(SLOT_SEARCH);
            let mut st = s.state();
            st.lib = lib;
            st.lib_scanned = true;
            st.refilter(&q);
            drop(st);
            s.bump();
        });
    }

    /// Save the work as a 24-bit WAV in the library.
    pub fn save_to_library(&self) {
        let (audio, name, cat, tempo, loop_pts) = {
            let st = self.state();
            (
                st.audio.clone(),
                st.name.clone(),
                st.save_cat,
                st.tempo,
                st.loop_pts,
            )
        };
        if audio.is_empty() {
            self.note("Nothing to save");
            return;
        }
        let typed = self.shared.string(SLOT_NAME);
        let name = if typed.trim().is_empty() {
            name
        } else {
            typed.trim().to_string()
        };
        let tags = library::parse_tags(&self.shared.string(SLOT_TAGS));
        let sh = &self.shared;
        let root = sh.get(ROOT) as u8;
        let cents = -sh.get(FINE).clamp(-50.0, 50.0);
        // The loop: PLAY's loop points when Loop is on, else a found loop.
        let n = audio.len() as f32;
        let loop_pts = if sh.get(LOOP) >= 0.5 {
            let a = (sh.get(LOOP_START) * 0.01 * n) as u32;
            let b = (sh.get(LOOP_END) * 0.01 * n) as u32;
            (b > a).then_some((a.min(b), a.max(b)))
        } else {
            loop_pts.map(|(a, b)| (a as u32, b as u32))
        };
        let meta = Meta {
            name: if name.is_empty() {
                "Sample".into()
            } else {
                name
            },
            category: library::CATEGORIES[cat.min(8)].to_string(),
            tags,
            root: Some(root),
            cents,
            bpm: tempo.filter(|t| t.bpm > 0.0).map(|t| t.bpm),
            beats: tempo.filter(|t| t.beats > 0).map(|t| t.beats),
            loop_points: loop_pts,
        };
        self.run("Save", move |s| {
            let Some(dir) = library::library_dir() else {
                s.note("No home folder for the library");
                return;
            };
            match library::save(&dir, &audio, &meta) {
                Ok(p) => {
                    library::ensure_music_link(&dir);
                    let shown = p
                        .strip_prefix(&dir)
                        .map(|x| x.to_string_lossy().to_string())
                        .unwrap_or_default();
                    {
                        let mut st = s.state();
                        st.edited = false;
                        st.name = meta.name.clone();
                        st.last_saved = Some(p.clone());
                        st.note = format!("Saved {shown} (24-bit WAV)");
                    }
                    s.bump();
                    // From now on the project plays the saved file.
                    let ps = p.to_string_lossy().to_string();
                    *s.posted_path.lock().unwrap_or_else(|e| e.into_inner()) = ps.clone();
                    *s.write_due.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    s.shared.set_string(SLOT_ORIGINAL, "");
                    s.shared.set_string(SLOT_SAMPLE, &ps);
                    {
                        let mut st = s.state();
                        st.source = ps;
                    }
                    let lib = library::scan(&dir);
                    let q = s.shared.string(SLOT_SEARCH);
                    let mut st = s.state();
                    st.lib = lib;
                    st.lib_scanned = true;
                    st.refilter(&q);
                }
                Err(e) => s.note(format!("Could not save: {e}")),
            }
            s.bump();
        });
    }

    /// Load a library entry into the sampler and the editor, and use its
    /// root note and loop.
    pub fn load_entry(&self, path: &Path) {
        let p = path.to_string_lossy().to_string();
        if let Ok((meta, _)) = crate::meta::read_meta_file(path) {
            *self.meta_for.lock().unwrap_or_else(|e| e.into_inner()) = Some((p.clone(), meta));
        }
        self.shared.set_string(SLOT_SAMPLE, &p);
        self.note(format!("Loading {}", stem(&p)));
    }

    /// The loader loaded `path`: apply its metadata when it was asked for
    /// (library LOAD), or when the editor is open (a file picked by hand).
    pub fn apply_meta(&self, path: &str, frames: usize) {
        let pending = {
            let mut m = self.meta_for.lock().unwrap_or_else(|e| e.into_inner());
            match m.as_ref() {
                Some((p, _)) if p == path => m.take().map(|x| x.1),
                _ => None,
            }
        };
        let meta = match pending {
            Some(m) => Some(m),
            None if self.editor_open() && path.to_ascii_lowercase().ends_with(".wav") => {
                std::fs::read(path).ok().map(|b| crate::meta::read_meta(&b))
            }
            None => None,
        };
        let Some(meta) = meta else { return };
        let sh = &self.shared;
        if let Some(root) = meta.root {
            sh.edit(ROOT, root as f32, Gesture::Single);
            sh.edit(FINE, (-meta.cents).round(), Gesture::Single);
        }
        if let (Some((a, b)), true) = (meta.loop_points, frames > 0) {
            let n = frames as f32;
            sh.edit(LOOP_START, a as f32 / n * 100.0, Gesture::Single);
            sh.edit(LOOP_END, b as f32 / n * 100.0, Gesture::Single);
            sh.edit(LOOP, 1.0, Gesture::Single);
        }
        let mut st = self.state();
        if let Some(bpm) = meta.bpm {
            st.tempo = Some(analyze::Tempo {
                bpm,
                beats: meta.beats.unwrap_or(0),
                confidence: 1.0,
            });
        }
        st.save_cat = library::CATEGORIES
            .iter()
            .position(|c| *c == meta.category)
            .unwrap_or(st.save_cat);
        drop(st);
        sh.set_string(SLOT_TAGS, &meta.tags.join(", "));
        if !meta.name.is_empty() {
            sh.set_string(SLOT_NAME, &meta.name);
        }
        self.bump();
    }

    /// Typed text arrives in the text slots: search, rename, tags.
    fn watch_strings(&self) {
        let g = self.shared.strings_gen.load(Ordering::Acquire);
        let seen = self.strings_seen.swap(g, Ordering::AcqRel);
        if seen == g {
            return;
        }
        if seen == u64::MAX {
            // The first look: remember, act on nothing.
            return;
        }
        let q = self.shared.string(SLOT_SEARCH);
        {
            let mut st = self.state();
            st.refilter(&q);
        }
        let rename = self.shared.string(SLOT_RENAME);
        if !rename.is_empty() {
            self.shared.set_string(SLOT_RENAME, "");
            self.strings_seen.store(
                self.shared.strings_gen.load(Ordering::Acquire),
                Ordering::Release,
            );
            let pick = {
                let st = self.state();
                st.lib_pick
                    .and_then(|i| st.lib.get(i))
                    .map(|e| e.path.clone())
            };
            if let (Some(p), Some(dir)) = (pick, library::library_dir()) {
                match library::rename(&dir, &p, &rename) {
                    Ok(np) => {
                        self.relink(&p, &np);
                        self.note(format!("Renamed to {}", stem(&np.to_string_lossy())));
                    }
                    Err(e) => self.note(format!("Could not rename: {e}")),
                }
                self.rescan_keep(None);
            }
        }
        let tags = self.shared.string(SLOT_ENTRY_TAGS);
        if !tags.is_empty() {
            self.shared.set_string(SLOT_ENTRY_TAGS, "");
            self.strings_seen.store(
                self.shared.strings_gen.load(Ordering::Acquire),
                Ordering::Release,
            );
            let pick = {
                let st = self.state();
                st.lib_pick
                    .and_then(|i| st.lib.get(i))
                    .map(|e| (e.path.clone(), e.category.clone()))
            };
            if let (Some((p, cat)), Some(dir)) = (pick, library::library_dir()) {
                let t = if tags.trim() == "-" {
                    Vec::new()
                } else {
                    library::parse_tags(&tags)
                };
                match library::set_meta(&dir, &p, &cat, &t) {
                    Ok(np) => {
                        self.relink(&p, &np);
                        self.note("Tags changed");
                        self.rescan_keep(Some(np));
                    }
                    Err(e) => self.note(format!("Could not change the tags: {e}")),
                }
            }
        }
        self.bump();
    }

    /// A library file moved: keep the project pointing at it.
    pub fn relink(&self, old: &Path, new: &Path) {
        if self.shared.string(SLOT_SAMPLE) == old.to_string_lossy() {
            let n = new.to_string_lossy().to_string();
            *self.posted_path.lock().unwrap_or_else(|e| e.into_inner()) = n.clone();
            self.shared.set_string(SLOT_SAMPLE, &n);
            self.state().source = n;
        }
    }

    /// Scan again, keeping the picked entry (or picking `pick`).
    pub fn rescan_keep(&self, pick: Option<PathBuf>) {
        let Some(dir) = library::library_dir() else {
            return;
        };
        let keep = pick.or_else(|| {
            let st = self.state();
            st.lib_pick
                .and_then(|i| st.lib.get(i))
                .map(|e| e.path.clone())
        });
        let lib = library::scan(&dir);
        let q = self.shared.string(SLOT_SEARCH);
        let mut st = self.state();
        st.lib = lib;
        st.lib_scanned = true;
        st.lib_pick = keep.and_then(|k| st.lib.iter().position(|e| e.path == k));
        st.refilter(&q);
        drop(st);
        self.bump();
    }
}

fn st_src_is_track(s: &Studio) -> bool {
    s.src_track.load(Ordering::Relaxed)
}

/// Dry and wet mixed over the input's length; what the wet has beyond it
/// (a tail) at the wet level. Different lengths (time stretch): the wet.
pub fn mix_dry(dry: &Audio, wet: Audio, m: f32) -> Audio {
    if m >= 0.999 {
        return wet;
    }
    let tail_ok = wet.len() >= dry.len();
    let stretched = wet.len() != dry.len() && !tail_ok;
    if stretched {
        return wet;
    }
    let stereo = dry.stereo() || wet.stereo();
    let d = if stereo { dry.to_stereo() } else { dry.clone() };
    let mut w = if stereo { wet.to_stereo() } else { wet };
    for (wc, dc) in w.ch.iter_mut().zip(&d.ch) {
        for (i, v) in wc.iter_mut().enumerate() {
            let dv = dc.get(i).copied().unwrap_or(0.0);
            *v = dv * (1.0 - m) + *v * m;
        }
    }
    w
}

/// Crossfade the first (`head`) and last (`tail`) `x` frames of `out`
/// from the dry input, so a print inside the sample has no step.
pub fn edge_blend(dry: &Audio, out: &mut Audio, x: usize, head: bool, tail: bool) {
    let n = dry.len().min(out.len());
    let x = x.min(n / 2);
    if x == 0 {
        return;
    }
    let stereo = out.stereo();
    let d = if stereo { dry.to_stereo() } else { dry.clone() };
    for (oc, dc) in out.ch.iter_mut().zip(&d.ch) {
        for i in 0..x {
            let t = (i as f32 + 0.5) / x as f32;
            if head {
                oc[i] = dc[i] * (1.0 - t) + oc[i] * t;
            }
            if tail {
                let j = n - 1 - i;
                oc[j] = dc[j] * (1.0 - t) + oc[j] * t;
            }
        }
    }
}

/// Decode a file and convert it to `rate` (planar).
pub fn load_audio(path: &Path, rate: f32, max_frames: usize) -> Result<Audio, String> {
    let d = crate::decode::decode_file(path, max_frames)?;
    let r = rate.round() as u32;
    let ch: Vec<Vec<f32>> = d
        .channels
        .iter()
        .map(|c| {
            if d.rate == r {
                c.clone()
            } else {
                crate::resample::offline(c, d.rate, r)
            }
        })
        .collect();
    Ok(Audio::new(rate, ch))
}

/// Where the work files of edited samples go.
pub fn edits_dir() -> Option<PathBuf> {
    niruaudio::files::library_dir("nirusample").map(|d| d.join("edits"))
}

pub fn stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn clean_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let t = t.trim().to_string();
    if t.is_empty() {
        "sample".into()
    } else {
        t
    }
}

/// Local date and time for names: "2026-11-29 14.32.05".
pub fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // The local offset from libc (the kit already links it).
    let off = unsafe {
        let t: libc_time_t = secs as libc_time_t;
        let mut tm: LibcTm = std::mem::zeroed();
        if localtime_r(&t, &mut tm).is_null() {
            0
        } else {
            tm.tm_gmtoff
        }
    };
    let s = secs + off;
    let days = s.div_euclid(86400);
    let rem = s.rem_euclid(86400);
    let (y, m, d) = civil(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}.{:02}.{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[allow(non_camel_case_types)]
type libc_time_t = i64;

#[repr(C)]
struct LibcTm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: i64,
    tm_zone: *const u8,
}

extern "C" {
    fn localtime_r(t: *const libc_time_t, out: *mut LibcTm) -> *mut LibcTm;
}

/// Days since 1970-01-01 to (year, month, day) (Howard Hinnant's method).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// ------------------------------------------------------------ registry

type Registry = Mutex<Vec<(usize, Weak<Studio>)>>;
static REGISTRY: Registry = Mutex::new(Vec::new());

fn key(shared: &Shared) -> usize {
    shared as *const Shared as usize
}

pub fn register(s: &Arc<Studio>) {
    let mut r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.retain(|(_, w)| w.strong_count() > 0);
    let k = key(&s.shared);
    r.retain(|(kk, _)| *kk != k);
    r.push((k, Arc::downgrade(s)));
}

/// The studio of the instance that owns `shared` (editor side).
pub fn find(shared: &Shared) -> Option<Arc<Studio>> {
    let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let k = key(shared);
    r.iter()
        .find(|(kk, _)| *kk == k)
        .and_then(|(_, w)| w.upgrade())
}

/// Keeps the worker running; dropping it stops the worker (which flushes
/// the work file first).
pub struct Worker {
    studio: Arc<Studio>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.studio.quit.store(true, Ordering::Release);
        self.studio.job.cancel();
        // Wait for the last work file to be written (a running job sees
        // the cancel and returns at once).
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Start the worker thread of a studio.
pub fn spawn(studio: Arc<Studio>) -> Worker {
    register(&studio);
    let s = studio.clone();
    let run = move || {
        let mut rest = niruaudio::idle::Backoff::new(Duration::from_millis(15));
        while !s.quit.load(Ordering::Acquire) {
            if !s.work() {
                rest.pause(s.wants_attention());
            }
        }
        if s.rec.load(Ordering::Acquire) != REC_IDLE {
            s.rec_stop();
        }
        s.flush();
        let cap = s.state().capture.take();
        if let Some(c) = cap {
            c.stop();
        }
    };
    let thread = std::thread::Builder::new()
        .name("nirusample-studio".into())
        .spawn(run)
        .ok();
    if thread.is_none() {
        studio.quit.store(true, Ordering::Release);
    }
    Worker { studio, thread }
}

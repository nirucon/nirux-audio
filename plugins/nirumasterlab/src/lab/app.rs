//! The app's state and its worker: the project, what is known about each
//! track (probe, measurements, automatic levels, waveform, loudness lane,
//! error scan), the timeline's program for the player, the undo history,
//! snapshots, the DDP reader, the render, and everything slow (decoding,
//! analysis, level solving, rendering, file I/O) on one worker thread so
//! the window never waits.
//!
//! What is known about a track is kept by its content (its clips, edits,
//! gains and repair: `track_key`), not its position, so reordering, undo
//! and redo never measure again what was measured already.
//!
//! The editor thread locks `State` for short moments (drawing, clicks)
//! and queues jobs; the worker locks it only to take its input and to
//! put a result.
use crate::lab::player::{Clip, Control, Program, Seg};
use niruaudio::shared::{BrowseRequest, Shared};
use nirumasterlab_core::analysis::Analysis;
use nirumasterlab_core::chain::Profile;
use nirumasterlab_core::ddp::DdpImage;
use nirumasterlab_core::decode;
use nirumasterlab_core::offline::{self, Level};
use nirumasterlab_core::params::*;
use nirumasterlab_core::project::{Project, Snapshot, Track};
use nirumasterlab_core::render::{Outcome, Progress};
use nirumasterlab_core::timeline::{self, History, Lengths};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Text slots (`LabUi::strings`).
pub const SLOT_FILE: usize = 0;
pub const SLOT_TEXT: usize = 1;

/// Frames per waveform peak (at the mix's rate).
pub const PEAK_BLOCK: usize = 512;
/// The true-peak lane's step (seconds).
pub const TP_STEP: f64 = 0.5;

/// What a file or text result is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    None,
    AddTrack,
    AddFolder,
    AddReference,
    OpenProject,
    SaveFolder,
    SaveName(PathBuf),
    Cover,
    TrackCover,
    OutFolder,
    OpenDdp,
    ExportDdp(&'static str),
    ReplaceMix(usize, usize),
    ImportMastering,
    WatchFolder,
    CollectTo,
    NewFromTemplate,
    /// A reference to match: a file, a folder of masters or a project.
    MatchSource,
    /// 0.60: a client's filled-in feedback sheet.
    Feedback,
}

/// Numbers of the selected track (adjusted with the wheel or typed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Num {
    Trim,
    Offset,
    Tilt,
    Low,
    Air,
    Gap,
    Crossfade,
    FadeIn,
    FadeOut,
    Start,
    End,
    Marker,
}

impl Num {
    pub const ALL: [Num; 12] = [
        Num::Trim,
        Num::Offset,
        Num::Tilt,
        Num::Low,
        Num::Air,
        Num::Gap,
        Num::Crossfade,
        Num::FadeIn,
        Num::FadeOut,
        Num::Start,
        Num::End,
        Num::Marker,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Num::Trim => "TRIM",
            Num::Offset => "LEVEL OFFSET",
            Num::Tilt => "TILT",
            Num::Low => "LOW",
            Num::Air => "AIR",
            Num::Gap => "GAP BEFORE",
            Num::Crossfade => "CROSSFADE",
            Num::FadeIn => "FADE IN",
            Num::FadeOut => "FADE OUT",
            Num::Start => "START AT",
            Num::End => "END AT",
            Num::Marker => "CD START",
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            Num::Trim | Num::Tilt | Num::Low | Num::Air => "dB",
            Num::Offset => "LU",
            _ => "s",
        }
    }
    /// Wheel step and range.
    pub fn step(self) -> (f64, f64, f64) {
        match self {
            Num::Trim => (0.5, -24.0, 24.0),
            Num::Offset => (0.5, -20.0, 6.0),
            Num::Tilt | Num::Low | Num::Air => (0.25, -6.0, 6.0),
            Num::Gap => (0.5, 0.0, 60.0),
            Num::Crossfade => (0.5, 0.0, 30.0),
            Num::FadeIn | Num::FadeOut => (0.5, 0.0, 60.0),
            Num::Start | Num::End => (0.5, 0.0, 36_000.0),
            Num::Marker => (1.0 / 75.0, -60.0, 600.0),
        }
    }
    pub fn help(self) -> &'static str {
        match self {
            Num::Trim => "Gain into this track's chain",
            Num::Offset => "This track's loudness against the target",
            Num::Tilt => "Track tone: tilt around 1 kHz",
            Num::Low => "Track tone: low shelf",
            Num::Air => "Track tone: high shelf",
            Num::Gap => "Silence before the track (CD pregap)",
            Num::Crossfade => "Overlap with the track before",
            Num::FadeIn => "Fade at the start",
            Num::FadeOut => "Fade at the end",
            Num::Start => "Start this far into the mix file",
            Num::End => "End here in the mix file (0: the end)",
            Num::Marker => "CD track start against the audio (s)",
        }
    }
    pub fn get(self, t: &Track) -> f64 {
        match self {
            Num::Trim => t.trim as f64,
            Num::Offset => t.offset as f64,
            Num::Tilt => t.tilt as f64,
            Num::Low => t.low as f64,
            Num::Air => t.air as f64,
            Num::Gap => t.gap,
            Num::Crossfade => t.crossfade,
            Num::FadeIn => t.fade_in,
            Num::FadeOut => t.fade_out,
            Num::Start => t.start,
            Num::End => t.end,
            Num::Marker => t.marker,
        }
    }
    pub fn set(self, t: &mut Track, v: f64) {
        let (_, lo, hi) = self.step();
        let v = v.clamp(lo, hi);
        match self {
            Num::Trim => t.trim = v as f32,
            Num::Offset => t.offset = v as f32,
            Num::Tilt => t.tilt = v as f32,
            Num::Low => t.low = v as f32,
            Num::Air => t.air = v as f32,
            Num::Gap => t.gap = v,
            Num::Crossfade => t.crossfade = v,
            Num::FadeIn => t.fade_in = v,
            Num::FadeOut => t.fade_out = v,
            Num::Start => t.start = v,
            Num::End => t.end = v,
            Num::Marker => t.marker = (v * 75.0).round() / 75.0,
        }
    }
    /// Whether changing it changes the track's audio (not just its chain).
    pub fn edits_audio(self) -> bool {
        matches!(self, Num::Start | Num::End)
    }
}

/// What is known about a track (by its content).
#[derive(Clone, Debug, Default)]
pub struct Info {
    /// The first clip's file, and every clip's file length (seconds).
    pub probe: Option<decode::Probe>,
    pub files: Vec<f64>,
    pub error: String,
    /// The mix's loudness and the master's measurements.
    pub mix: Option<Analysis>,
    pub master: Option<Analysis>,
    pub auto_in: f32,
    pub auto_drive: f32,
    /// What the master was measured with (`master_key`), and the
    /// loudness target then (a changed target is heard at once by moving
    /// the measured drive until the master is measured again).
    pub measured: String,
    pub measured_target: Option<f32>,
    /// The composed mix's waveform: (min, max) per `PEAK_BLOCK` frames at
    /// `rate`, both channels together.
    pub rate: u32,
    pub peaks: Arc<Vec<(f32, f32)>>,
    /// The master's true peak per `TP_STEP` (dBTP).
    pub tp: Arc<Vec<f32>>,
    /// The master's long-term spectrum (`tonal::long_term_spectrum`).
    pub tonal: Vec<(f32, f32)>,
    /// The error scan of the mix (seconds from the track's start).
    pub findings: Vec<nirumasterlab_core::errorscan::Finding>,
    /// 0.60: the problem spots of this composed mix (under a track's
    /// key: with its spot fixes; under `raw_key`: without them).
    pub spots: Option<Vec<nirumasterlab_core::spots::Spot>>,
    pub scanned: bool,
    /// Whether a probe or measure job is queued.
    pub queued: bool,
}

/// A track's chain and repair, to copy to other tracks.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub chain: [f32; 5],
    pub repair: nirumasterlab_core::project::Repair,
    pub inserts: Vec<nirumasterlab_core::project::Insert>,
}

/// A deliverable job waiting in the render queue.
#[derive(Clone, Debug)]
pub struct Queued {
    pub label: String,
    pub project: Project,
    pub selection: Option<nirumasterlab_core::render::Selection>,
}

pub struct State {
    pub project: Project,
    pub dirty: bool,
    pub selected: usize,
    /// The selected clip (track, clip) on the timeline.
    pub clip: Option<(usize, usize)>,
    /// What is known per track content, and each track's key.
    pub store: HashMap<String, Info>,
    pub keys: Vec<String>,
    pub history: History,
    /// The track under the playhead.
    pub loaded: Option<usize>,
    pub loaded_ref: Option<usize>,
    pub pending: Pending,
    pub ddp: Option<DdpImage>,
    pub ddp_sel: usize,
    pub outcome: Option<Outcome>,
    pub report_sel: usize,
    pub report_scroll: usize,
    pub album_scroll: usize,
    pub busy: String,
    pub codec_lines: Vec<String>,
    pub device: String,
    pub out_rate: u32,
    /// The loaded reference's loudness and long-term spectrum.
    pub ref_loudness: Option<f32>,
    pub ref_spectrum: Vec<(f32, f32)>,
    /// Composed tracks at the output's rate, by key.
    pub audio: HashMap<String, Arc<Clip>>,
    /// Copied track settings.
    pub clipboard: Option<Settings>,
    /// The snapshot last chosen, and each snapshot's loudness on the
    /// track under the playhead (for level matched A/B).
    pub snapshot: Option<usize>,
    pub snap_lufs: HashMap<String, f32>,
    pub snap_match: bool,
    /// New mix versions the watch folder found: (track, file).
    pub offers: Vec<(usize, PathBuf)>,
    pub queue: Vec<Queued>,
    pub recent: Vec<PathBuf>,
    /// A crash recovery file was found at start.
    pub recovery: Option<PathBuf>,
    /// The time selection on the timeline (seconds), for playing and
    /// rendering a range.
    pub range: Option<(f64, f64)>,
    /// Plugins found by the scan, files that failed it, and the one picked.
    pub plugins: Vec<niruhost::PluginDesc>,
    pub blocked: Vec<(PathBuf, String)>,
    pub scanning: bool,
    pub plugin_sel: Option<usize>,
    /// Running plugin instances: the album's (for playback; their editors
    /// are live) and the tracks' (for their editors; printed into the
    /// track when applied). Key: "album:K:A", "album:K:B", "track:T:K".
    pub hosts: Vec<(String, niruhost::Remote)>,
    /// The album inserts the running instances were made for.
    pub hosts_for: String,
    /// 0.14: the suggestion from the mixes (by what it was made from).
    pub suggestion: Option<(String, nirumasterlab_core::suggest::Suggestion)>,
    /// A reference made for matching (a previous album, or a file).
    pub match_ref: Option<MatchRef>,
    /// What the last render was made from (`render_key`), so the summary
    /// knows whether its reports still hold.
    pub rendered_key: u64,
    /// The deliverable shown on the Ready page.
    pub ready_kind: usize,
    /// The quick start's choices before MASTER ALBUM.
    pub qs_style: Option<usize>,
    pub qs_target: Option<nirumasterlab_core::easy::Target>,
    pub qs_bundle: Option<nirumasterlab_core::easy::Bundle>,
    /// Between songs as chosen on the Start page, for a style:
    /// (style, keep the album's dynamics). None: the style's default.
    pub qs_between: Option<(usize, bool)>,
    /// The track the measuring thread works on.
    pub measuring: Option<usize>,
    /// 0.60: the selected track marker on the timeline (track, marker).
    pub marker: Option<(usize, usize)>,
}

/// A reference for matching: its normalised long-term spectrum and
/// integrated loudness, and a name to show.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchRef {
    pub label: String,
    pub source: String,
    pub spectrum: Vec<(f32, f32)>,
    pub lufs: f32,
}

/// Labels of history steps that changed the sound (the master's values):
/// undoing them puts the values back too.
pub const SOUND: &str = "Sound: ";

impl State {
    pub fn info(&self, i: usize) -> Option<&Info> {
        self.keys.get(i).and_then(|k| self.store.get(k))
    }

    pub fn info_mut(&mut self, i: usize) -> Option<&mut Info> {
        let k = self.keys.get(i)?.clone();
        Some(self.store.entry(k).or_default())
    }

    /// Track keys after the project changed.
    pub fn sync(&mut self) {
        self.keys = self
            .project
            .tracks
            .iter()
            .map(|t| track_key(&self.project, t))
            .collect();
        self.selected = self
            .selected
            .min(self.project.tracks.len().saturating_sub(1));
        if let Some((t, c)) = self.clip {
            let ok = self
                .project
                .tracks
                .get(t)
                .is_some_and(|tr| c <= tr.clips.len());
            if !ok {
                self.clip = None;
            }
        }
    }

    /// Clip and file lengths from what the probes found.
    pub fn lengths(&self) -> Lengths {
        let files = (0..self.project.tracks.len())
            .map(|i| {
                let n = 1 + self.project.tracks[i].clips.len();
                let mut v = self.info(i).map(|x| x.files.clone()).unwrap_or_default();
                v.resize(n, 0.0);
                v
            })
            .collect();
        Lengths::from_files(&self.project, files)
    }

    pub fn layout(&self) -> timeline::Layout {
        timeline::layout(&self.project, &self.lengths())
    }

    pub fn ref_lufs(&self) -> Option<f32> {
        self.ref_loudness
    }
}

/// A track's content: what its composed audio depends on.
pub fn track_key(p: &Project, t: &Track) -> String {
    let mut k = String::new();
    for c in t.all_clips() {
        k.push_str(&format!(
            "{}|{}|{}|{}|{:?};",
            p.resolve(&c.file).display(),
            c.start,
            c.end,
            c.gain,
            c.repair
        ));
        k.push_str(&format!("{}|{}|{:?}#", c.pre, c.fade, c.curve));
    }
    for i in &t.inserts {
        k.push_str(&format!(
            "I{}|{}|{}|{}|{};",
            i.path,
            i.id,
            i.bypass,
            i.state.len(),
            i.state
        ));
    }
    for f in &t.spot_fixes {
        k.push_str(&format!("S{};", f.to_text()));
    }
    k
}

/// A track's content without its spot fixes (0.60): where its problem
/// spots are found, so a fix does not make its own row go away.
pub fn raw_key(p: &Project, t: &Track) -> String {
    if t.spot_fixes.is_empty() {
        return track_key(p, t);
    }
    let mut x = t.clone();
    x.spot_fixes.clear();
    track_key(p, &x)
}

/// The master's values as a measurement sees them: the listening
/// settings (preview, platform, before/after) left out, so pressing B or
/// choosing a preview never measures anything again.
pub fn sound_key(values: &[f32]) -> String {
    let mut k = String::with_capacity(values.len() * 9);
    for (i, v) in values.iter().enumerate().take(COUNT) {
        if !is_listening(i) {
            k.push_str(&format!("{:x},", v.to_bits()));
        }
    }
    k
}

/// What a master measurement depends on besides the audio: the master's
/// values (`sound_key`), the track's chain and content, the album level
/// and the reference match.
pub fn master_key(p: &Project, t: &Track, sound: &str) -> String {
    format!(
        "{sound}|{:?}|{}|{:?}|{:?}",
        t.chain(),
        track_key(p, t),
        p.level_lock,
        p.matched.db()
    )
}

pub enum Job {
    Probe(usize),
    Compose(usize),
    LoadRef(usize),
    Render,
    RenderQueue,
    OpenDdp(PathBuf),
    PlayDdp(usize),
    ExportDdp(PathBuf, &'static str),
    Codec(usize),
    Scan(usize),
    SnapLoudness,
    ImportMastering(PathBuf),
    Collect(PathBuf),
    ScanPlugins(bool),
    /// Start the album inserts for playback again (after a change).
    LiveInserts,
    /// Open the editor of an insert: (track or None for the album, index).
    ShowEditor(Option<usize>, usize),
    Drives,
    Burn,
    Verify,
    PlantDocs,
    /// Measure a reference for matching (a file, a folder or a project).
    MatchSource(PathBuf),
}

impl Job {
    fn name(&self) -> &'static str {
        match self {
            Job::Probe(_) => "probe",
            Job::Compose(_) => "compose",
            Job::LoadRef(_) => "load reference",
            Job::Render => "render",
            Job::RenderQueue => "render queue",
            Job::OpenDdp(_) => "open DDP",
            Job::PlayDdp(_) => "play DDP",
            Job::ExportDdp(..) => "export DDP",
            Job::Codec(_) => "codec check",
            Job::Scan(_) => "error scan",
            Job::SnapLoudness => "snapshot loudness",
            Job::ImportMastering(_) => "import mastering",
            Job::Collect(_) => "collect",
            Job::ScanPlugins(_) => "scan plugins",
            Job::LiveInserts => "live inserts",
            Job::ShowEditor(..) => "show editor",
            Job::Drives => "drives",
            Job::Burn => "burn",
            Job::Verify => "verify",
            Job::PlantDocs => "plant docs",
            Job::MatchSource(_) => "match source",
        }
    }
}

pub struct App {
    pub shared: Arc<Shared>,
    state: Mutex<State>,
    pub ctl: Arc<Control>,
    pub progress: Arc<Progress>,
    pub rendering: AtomicBool,
    jobs: Mutex<Sender<Job>>,
    /// Bumped on every change the displays show.
    pub version: AtomicU64,
    /// The strings generation already handled.
    seen_strings: AtomicU64,
    pub quit: AtomicBool,
    /// The program needs building again.
    program_dirty: AtomicBool,
    /// 0.15: listening (auditions, the log, the level match); see `listen`.
    pub listen: Mutex<crate::lab::listen::Listen>,
}

/// The app the window shows: the one installed last (the app installs
/// one; tests install one each, one at a time, see `lab::TEST_APP`).
///
/// Exported on purpose: with LTO, LLVM 19 (Rust 1.85, as Debian 13 ships
/// it) shrinks a private pointer that is only ever null or one value into
/// a boolean and then fails to select the atomic byte load ("Cannot
/// select: AtomicLoad ... APP.0.init"). An exported symbol keeps it a
/// pointer. CI builds the release app with 1.85 to catch this.
#[no_mangle]
pub static NIRUMASTERLAB_APP: std::sync::atomic::AtomicPtr<Arc<App>> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
use NIRUMASTERLAB_APP as APP;

pub fn app() -> Option<&'static Arc<App>> {
    let p = APP.load(Ordering::Acquire);
    // A leaked box (one per install), never freed: 'static.
    (!p.is_null()).then(|| unsafe { &*p })
}

/// The app's own data folder.
pub fn data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("nirux-audio/nirumasterlab"))
}

fn recent_file() -> Option<PathBuf> {
    data_dir().map(|d| d.join("recent.txt"))
}

pub fn load_recent() -> Vec<PathBuf> {
    recent_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| {
            t.lines()
                .map(PathBuf::from)
                .filter(|p| p.exists())
                .take(12)
                .collect()
        })
        .unwrap_or_default()
}

impl App {
    pub fn install(
        shared: Arc<Shared>,
        project: Project,
        out_rate: u32,
        device: String,
    ) -> (Arc<App>, Receiver<Job>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut st = State {
            project,
            dirty: false,
            selected: 0,
            clip: None,
            store: HashMap::new(),
            keys: Vec::new(),
            history: History::default(),
            loaded: None,
            loaded_ref: None,
            pending: Pending::None,
            ddp: None,
            ddp_sel: 0,
            outcome: None,
            report_sel: 0,
            report_scroll: 0,
            album_scroll: 0,
            busy: String::new(),
            codec_lines: Vec::new(),
            device,
            out_rate,
            ref_loudness: None,
            ref_spectrum: Vec::new(),
            audio: HashMap::new(),
            clipboard: None,
            snapshot: None,
            snap_lufs: HashMap::new(),
            snap_match: true,
            offers: Vec::new(),
            queue: Vec::new(),
            recent: load_recent(),
            recovery: None,
            range: None,
            plugins: Vec::new(),
            blocked: Vec::new(),
            scanning: false,
            plugin_sel: None,
            hosts: Vec::new(),
            hosts_for: String::new(),
            suggestion: None,
            match_ref: None,
            rendered_key: 0,
            ready_kind: 0,
            qs_style: None,
            qs_target: None,
            qs_bundle: None,
            qs_between: None,
            measuring: None,
            marker: None,
        };
        st.sync();
        let app = Arc::new(App {
            shared,
            state: Mutex::new(st),
            ctl: Arc::new(Control::new()),
            progress: Arc::new(Progress::default()),
            rendering: AtomicBool::new(false),
            jobs: Mutex::new(tx),
            version: AtomicU64::new(1),
            seen_strings: AtomicU64::new(0),
            quit: AtomicBool::new(false),
            program_dirty: AtomicBool::new(true),
            listen: Mutex::new(Default::default()),
        });
        APP.store(Box::into_raw(Box::new(app.clone())), Ordering::Release);
        (app, rx)
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn changed(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }

    pub fn job(&self, j: Job) {
        if let Ok(tx) = self.jobs.lock() {
            let _ = tx.send(j);
        }
    }

    pub fn status(&self, text: &str) {
        self.shared.set_status(text);
    }

    /// Ask for a file (or a folder) in the kit's browser.
    pub fn browse(&self, pending: Pending, title: &str, exts: &[&str], folders: bool, key: &str) {
        self.state().pending = pending;
        self.shared.set_string(SLOT_FILE, "");
        self.seen_strings.store(
            self.shared.strings_gen.load(Ordering::Acquire),
            Ordering::Release,
        );
        let start = self
            .state()
            .project
            .path
            .as_ref()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Music")))
            .unwrap_or_default();
        self.shared.request_browse(BrowseRequest {
            slot: SLOT_FILE,
            start,
            exts: exts.iter().map(|s| s.to_string()).collect(),
            folders,
            title: title.into(),
            key: format!("nirumasterlab-{key}"),
        });
    }

    /// Ask for text in the LCD, starting from `current`.
    pub fn ask(&self, pending: Pending, prompt: &str, current: &str) {
        self.state().pending = pending;
        self.shared.set_string(SLOT_TEXT, current);
        self.seen_strings.store(
            self.shared.strings_gen.load(Ordering::Acquire),
            Ordering::Release,
        );
        self.shared.request_text(prompt, SLOT_TEXT);
    }

    /// Pick up a file or text the user gave (worker loop).
    pub fn poll_strings(&self) {
        let g = self.shared.strings_gen.load(Ordering::Acquire);
        if g == self.seen_strings.load(Ordering::Acquire) {
            return;
        }
        self.seen_strings.store(g, Ordering::Release);
        let file = self.shared.string(SLOT_FILE);
        let text = self.shared.string(SLOT_TEXT);
        let pending = std::mem::replace(&mut self.state().pending, Pending::None);
        match pending {
            Pending::None => {}
            Pending::SaveName(dir) => {
                if !text.trim().is_empty() {
                    let mut name = nirumasterlab_core::render::file_name(text.trim());
                    if !name.ends_with(".nmlab") {
                        name.push_str(".nmlab");
                    }
                    self.save_to(&dir.join(name));
                }
            }
            p if file.is_empty() => {
                // Not answered yet (the slot was cleared): keep waiting.
                self.state().pending = p;
            }
            p => {
                self.shared.set_string(SLOT_FILE, "");
                self.seen_strings.store(
                    self.shared.strings_gen.load(Ordering::Acquire),
                    Ordering::Release,
                );
                self.file_chosen(p, PathBuf::from(file));
            }
        }
        self.changed();
    }

    fn file_chosen(&self, p: Pending, path: PathBuf) {
        match p {
            Pending::AddTrack => self.add_tracks(vec![path]),
            Pending::AddFolder => {
                let mut files: Vec<PathBuf> = std::fs::read_dir(&path)
                    .map(|d| {
                        d.filter_map(|e| e.ok().map(|e| e.path()))
                            .filter(|p| is_audio(p))
                            .collect()
                    })
                    .unwrap_or_default();
                files.sort_by_key(|p| natural_key(&p.to_string_lossy()));
                if files.is_empty() {
                    self.status("No audio files in that folder");
                }
                self.add_tracks(files);
            }
            Pending::AddReference => {
                let i = {
                    let mut st = self.state();
                    st.project
                        .references
                        .push(path.to_string_lossy().to_string());
                    st.dirty = true;
                    st.project.references.len() - 1
                };
                self.job(Job::LoadRef(i));
            }
            Pending::OpenProject => self.open_project(&path),
            Pending::SaveFolder => {
                let title = self.state().project.album.title.clone();
                let name = if title.trim().is_empty() {
                    "Album".to_string()
                } else {
                    title
                };
                self.ask(Pending::SaveName(path), "PROJECT NAME:", &name);
            }
            Pending::Cover => self.edit("Cover", |p, _| {
                p.album.cover = path.to_string_lossy().to_string();
            }),
            Pending::TrackCover => {
                let sel = self.state().selected;
                self.edit("Track cover", |p, _| {
                    if let Some(t) = p.tracks.get_mut(sel) {
                        t.cover = path.to_string_lossy().to_string();
                    }
                });
            }
            Pending::OutFolder => self.edit("Output folder", |p, _| {
                p.deliver.folder = path.to_string_lossy().to_string();
            }),
            Pending::OpenDdp => {
                let dir = if path.is_dir() {
                    path
                } else {
                    path.parent().map(Path::to_path_buf).unwrap_or_default()
                };
                self.job(Job::OpenDdp(dir));
            }
            Pending::ExportDdp(fmt) => {
                let dir = if path.is_dir() {
                    path
                } else {
                    path.parent().map(Path::to_path_buf).unwrap_or_default()
                };
                self.job(Job::ExportDdp(dir, fmt));
            }
            Pending::ReplaceMix(t, c) => self.replace_mix(t, c, &path),
            Pending::ImportMastering => self.job(Job::ImportMastering(path)),
            Pending::WatchFolder => {
                let dir = if path.is_dir() {
                    path
                } else {
                    path.parent().map(Path::to_path_buf).unwrap_or_default()
                };
                self.edit("Watch folder", |p, _| {
                    p.watch = dir.to_string_lossy().to_string();
                });
            }
            Pending::CollectTo => {
                let dir = if path.is_dir() {
                    path
                } else {
                    path.parent().map(Path::to_path_buf).unwrap_or_default()
                };
                self.job(Job::Collect(dir));
            }
            Pending::MatchSource => self.job(Job::MatchSource(path)),
            Pending::Feedback => self.import_feedback(&path),
            Pending::NewFromTemplate => match Project::from_template(&path) {
                Ok(p) => {
                    self.set_project(p);
                    self.status("New project from the template");
                }
                Err(e) => self.status(&e),
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------ editing

    /// Change the project as one undoable step called `label`.
    pub fn edit(&self, label: &str, f: impl FnOnce(&mut Project, &Lengths)) {
        let mut st = self.state();
        let before = st.project.clone();
        let lens = st.lengths();
        f(&mut st.project, &lens);
        if st.project == before {
            return;
        }
        st.history.push(label, &before);
        st.dirty = true;
        drop(st);
        self.after_edit();
    }

    /// Change the project inside a gesture whose step was recorded with
    /// `begin_gesture` (a drag): no new history step.
    pub fn edit_more(&self, f: impl FnOnce(&mut Project, &Lengths)) {
        let mut st = self.state();
        let lens = st.lengths();
        let before = st.project.tracks.len();
        f(&mut st.project, &lens);
        st.dirty = true;
        let _ = before;
        drop(st);
        self.after_edit();
    }

    /// Record the state before a gesture (a drag) as one step.
    pub fn begin_gesture(&self, label: &str) {
        let mut st = self.state();
        let p = st.project.clone();
        st.history.push(label, &p);
    }

    /// After any change of the tracks: keys, jobs, the program.
    pub fn after_edit(&self) {
        let todo: Vec<usize> = {
            let mut st = self.state();
            st.sync();
            let n = st.project.tracks.len();
            let mut v = Vec::new();
            for i in 0..n {
                let k = st.keys[i].clone();
                let inf = st.store.entry(k).or_default();
                if inf.probe.is_none() && inf.error.is_empty() && !inf.queued {
                    inf.queued = true;
                    v.push(i);
                }
            }
            v
        };
        for i in todo {
            self.job(Job::Probe(i));
        }
        self.push_tone();
        self.program_dirty.store(true, Ordering::Release);
        self.changed();
    }

    pub fn undo(&self) {
        let _sound = crate::lab::sound_undo::Applying::new(self);
        let mut st = self.state();
        let sound = st
            .history
            .undo_label()
            .is_some_and(|l| l.starts_with(SOUND));
        let mut cur = st.project.clone();
        cur.master = self.shared.snapshot();
        cur.preset = self.shared.preset_name();
        if let Some(p) = st.history.undo(&cur) {
            let (m, name) = (p.master.clone(), p.preset.clone());
            st.project = p;
            st.dirty = true;
            drop(st);
            if sound {
                self.restore_master(&m, &name);
            }
            self.after_edit();
            self.status("Undo");
        } else {
            drop(st);
            self.status("Nothing to undo");
        }
    }

    pub fn redo(&self) {
        let _sound = crate::lab::sound_undo::Applying::new(self);
        let mut st = self.state();
        let sound = st
            .history
            .redo_label()
            .is_some_and(|l| l.starts_with(SOUND));
        let mut cur = st.project.clone();
        cur.master = self.shared.snapshot();
        cur.preset = self.shared.preset_name();
        if let Some(p) = st.history.redo(&cur) {
            let (m, name) = (p.master.clone(), p.preset.clone());
            st.project = p;
            st.dirty = true;
            drop(st);
            if sound {
                self.restore_master(&m, &name);
            }
            self.after_edit();
            self.status("Redo");
        } else {
            drop(st);
            self.status("Nothing to redo");
        }
    }

    /// Go to step `n` of the history list.
    pub fn history_jump(&self, n: usize) {
        let _sound = crate::lab::sound_undo::Applying::new(self);
        let mut st = self.state();
        let list = st.history.list();
        let done = list.iter().filter(|x| x.1).count();
        let (a, b) = (n.min(done), n.max(done));
        let sound = list
            .get(a..b.min(list.len()))
            .is_some_and(|v| v.iter().any(|x| x.0.starts_with(SOUND)));
        let mut cur = st.project.clone();
        cur.master = self.shared.snapshot();
        cur.preset = self.shared.preset_name();
        if let Some(p) = st.history.jump(&cur, n) {
            let (m, name) = (p.master.clone(), p.preset.clone());
            st.project = p;
            st.dirty = true;
            drop(st);
            if sound {
                self.restore_master(&m, &name);
            }
            self.after_edit();
        }
    }

    /// Put the master's values back as they were (an undone sound step):
    /// the preset they came from, then what differs from it, so the
    /// preset shows "modified" as it did.
    pub fn restore_master(&self, values: &[f32], preset: &str) {
        let base = nirumasterlab_core::presets::factory()
            .into_iter()
            .find(|p| p.name == preset)
            .map(|p| p.values);
        match base {
            Some(b) => self.shared.apply(&b, preset, true),
            None => {
                if let Ok(mut m) = self.shared.preset.lock() {
                    m.name = preset.to_string();
                }
            }
        }
        self.set_values(values);
    }

    /// Set master values that differ (heard at once, shown as edits).
    pub fn set_values(&self, values: &[f32]) {
        for (i, v) in values.iter().enumerate().take(COUNT) {
            // Listening settings are not the sound; Level match (between
            // songs) is, and its undo step puts it back.
            if PARAMS[i].keep && i != LEVEL_MATCH {
                continue;
            }
            if self.shared.get(i) != PARAMS[i].sanitize(*v) {
                self.shared.edit(i, *v, niruaudio::shared::Gesture::Single);
            }
        }
    }

    /// Change the sound (the master's values) and maybe the project as
    /// one undoable step. `preset`: load this factory preset first (a
    /// style), so the result reads "Doom Weight (modified)".
    pub fn edit_sound(
        &self,
        label: &str,
        preset: Option<&str>,
        f: impl FnOnce(&mut Project, &mut Vec<f32>),
    ) {
        let _sound = crate::lab::sound_undo::Applying::new(self);
        let mut st = self.state();
        let mut before = st.project.clone();
        before.master = self.shared.snapshot();
        before.preset = self.shared.preset_name();
        let mut p = before.clone();
        let mut m = before.master.clone();
        if let Some(name) = preset {
            if let Some(pr) = nirumasterlab_core::presets::factory()
                .into_iter()
                .find(|x| x.name == name)
            {
                for (i, v) in pr.values.iter().enumerate().take(COUNT) {
                    if !PARAMS[i].keep {
                        m[i] = *v;
                    }
                }
                p.preset = name.to_string();
            }
        }
        f(&mut p, &mut m);
        if p == before && m == before.master {
            return;
        }
        st.history.push(&format!("{SOUND}{label}"), &before);
        p.master = m.clone();
        let name = p.preset.clone();
        st.project = p;
        st.dirty = true;
        drop(st);
        if preset.is_some() {
            self.restore_master(&m, &name);
        } else {
            self.set_values(&m);
        }
        self.after_edit();
    }

    pub fn add_tracks(&self, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        let first_new = self.state().project.tracks.len();
        self.edit("Add tracks", |p, _| {
            for f in files {
                let title = f
                    .file_stem()
                    .map(|s| clean_title(&s.to_string_lossy()))
                    .unwrap_or_default();
                let gap = if p.tracks.is_empty() { 0.0 } else { 2.0 };
                p.tracks.push(Track {
                    file: f.to_string_lossy().to_string(),
                    title,
                    gap,
                    ..Default::default()
                });
            }
        });
        if self.state().loaded.is_none() {
            self.select(first_new);
        }
    }

    pub fn open_project(&self, path: &Path) {
        match Project::load(path) {
            Ok(p) => {
                self.set_project(p);
                self.remember(path);
            }
            Err(e) => self.status(&e),
        }
    }

    /// Put a project file first in the recent list.
    pub fn remember(&self, path: &Path) {
        let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let mut st = self.state();
        st.recent.retain(|p| p != &abs);
        st.recent.insert(0, abs);
        st.recent.truncate(12);
        let text: String = st
            .recent
            .iter()
            .map(|p| format!("{}\n", p.display()))
            .collect();
        drop(st);
        if let Some(f) = recent_file() {
            let _ = std::fs::create_dir_all(f.parent().unwrap_or(Path::new(".")));
            let _ = std::fs::write(f, text);
        }
    }

    pub fn set_project(&self, mut p: Project) {
        let _sound = crate::lab::sound_undo::Applying::new(self);
        self.ctl.playing.store(false, Ordering::Relaxed);
        self.ctl.seek.store(0, Ordering::Relaxed);
        // The album chain goes to the parameters; what a file says about
        // listening (an old file's preview or before/after) is not taken.
        neutral_listening(&mut p.master);
        let name = p.preset.clone();
        self.shared.apply(&p.master, &name, false);
        {
            let mut st = self.state();
            st.project = p;
            st.dirty = false;
            st.selected = 0;
            st.clip = None;
            st.loaded = None;
            st.loaded_ref = None;
            st.outcome = None;
            st.history.clear();
            st.snapshot = None;
            st.snap_lufs.clear();
            st.offers.clear();
            st.range = None;
        }
        // 0.60: the five steps open where this project stands.
        crate::lab::flow_ops::reset();
        crate::lab::start::reset_focus();
        self.ctl.set_reference(None);
        self.ctl.set_ports(None);
        self.state().hosts.clear();
        self.after_edit();
        if !self.state().project.inserts.is_empty() {
            self.job(Job::LiveInserts);
        }
        if !self.state().project.tracks.is_empty() {
            self.select(0);
        }
        let (refs, sel) = {
            let st = self.state();
            (st.project.references.len(), st.project.reference_sel)
        };
        if refs > 0 {
            self.job(Job::LoadRef(sel.min(refs - 1)));
        }
        self.changed();
    }

    pub fn select(&self, i: usize) {
        {
            let mut st = self.state();
            if i >= st.project.tracks.len() {
                return;
            }
            st.selected = i;
        }
        self.push_tone();
        self.job(Job::Compose(i));
        self.changed();
    }

    /// Jump the playhead to track `i`'s start.
    pub fn seek_track(&self, i: usize) {
        let x = {
            let st = self.state();
            st.layout().tracks.get(i).map(|s| s.start).unwrap_or(0.0) * st.out_rate as f64
        };
        self.ctl.seek.store(x.max(0.0) as u64, Ordering::Relaxed);
        self.ctl.pos.store(x.max(0.0) as u64, Ordering::Relaxed);
    }

    /// Jump the playhead to timeline second `x`.
    pub fn seek_time(&self, x: f64) {
        let rate = self.state().out_rate as f64;
        let f = (x.max(0.0) * rate) as u64;
        self.ctl.seek.store(f, Ordering::Relaxed);
        self.ctl.pos.store(f, Ordering::Relaxed);
        self.changed();
    }

    /// The playhead in timeline seconds.
    pub fn playhead(&self) -> f64 {
        let rate = self.state().out_rate.max(1) as f64;
        self.ctl.pos.load(Ordering::Relaxed) as f64 / rate
    }

    /// The track chains changed: the program carries them.
    pub fn push_tone(&self) {
        self.program_dirty.store(true, Ordering::Release);
    }

    /// The project with the current master settings.
    pub fn project_now(&self) -> Project {
        let _ = self.pull_states();
        let mut p = self.state().project.clone();
        p.master = self.shared.snapshot();
        neutral_listening(&mut p.master);
        if let Ok(m) = self.shared.preset.lock() {
            p.preset = m.name.clone();
        }
        p
    }

    pub fn save(&self) {
        let path = self.state().project.path.clone();
        match path {
            Some(p) => self.save_to(&p),
            None => self.browse(
                Pending::SaveFolder,
                "Save the project in",
                &[],
                true,
                "projects",
            ),
        }
    }

    pub fn save_to(&self, path: &Path) {
        let mut p = self.project_now();
        match p.save(path) {
            Ok(()) => {
                let mut st = self.state();
                st.project = p;
                st.dirty = false;
                st.sync();
                drop(st);
                self.status("Project saved");
                self.remember(path);
                if let Some(r) = recovery_path() {
                    let _ = std::fs::remove_file(r);
                }
            }
            Err(e) => self.status(&e),
        }
        self.changed();
    }

    /// Where the app keeps a project that was never saved.
    pub fn autosave_path() -> Option<PathBuf> {
        data_dir().map(|d| d.join("autosave.nmlab"))
    }

    pub fn move_track(&self, from: usize, to: usize) {
        let moved = {
            let st = self.state();
            let n = st.project.tracks.len();
            from < n && to < n && from != to
        };
        if !moved {
            return;
        }
        self.edit("Move track", |p, _| {
            timeline::reorder_track(p, from, to);
        });
        self.state().selected = to;
        self.changed();
    }

    pub fn remove_track(&self, i: usize) {
        if i >= self.state().project.tracks.len() {
            return;
        }
        self.edit("Remove track", |p, _| {
            p.tracks.remove(i);
        });
        let has = !self.state().project.tracks.is_empty();
        if has {
            let sel = self.state().selected;
            self.select(sel);
        }
    }

    // ------------------------------------------------------------ inserts

    /// The plugin states of the running instances into the project (no
    /// undo step: the plugin's own editor made the change).
    pub fn pull_states(&self) -> bool {
        let mut st = self.state();
        let mut changes: Vec<(String, String)> = Vec::new();
        for (key, r) in st.hosts.iter_mut() {
            if key.ends_with(":B") || !r.alive() {
                continue;
            }
            if let Ok(b) = r.state() {
                changes.push((key.clone(), niruhost::state_to_text(&b)));
            }
        }
        let mut changed = false;
        let mut twins: Vec<(String, String)> = Vec::new();
        for (key, text) in changes {
            let parts: Vec<&str> = key.split(':').collect();
            let slot = match parts.as_slice() {
                ["album", k, _] => k
                    .parse::<usize>()
                    .ok()
                    .and_then(|k| st.project.inserts.get_mut(k)),
                ["track", t, k] => match (t.parse::<usize>(), k.parse::<usize>()) {
                    (Ok(t), Ok(k)) => st
                        .project
                        .tracks
                        .get_mut(t)
                        .and_then(|tr| tr.inserts.get_mut(k)),
                    _ => None,
                },
                _ => None,
            };
            if let Some(ins) = slot {
                if ins.state != text {
                    ins.state = text.clone();
                    changed = true;
                    // The second instance of a pre-chain insert follows.
                    if let ["album", k, "A"] = parts.as_slice() {
                        twins.push((format!("album:{k}:B"), text.clone()));
                    }
                }
            }
        }
        for (twin, text) in twins {
            if let Some(b) = niruhost::state_from_text(&text) {
                if let Some((_, r)) = st.hosts.iter_mut().find(|(h, _)| *h == twin) {
                    let _ = r.set_state(&b);
                }
            }
        }
        if changed {
            st.dirty = true;
            st.sync();
        }
        changed
    }

    /// What the album inserts are (for knowing when to restart them).
    fn album_inserts_key(p: &Project) -> String {
        p.inserts
            .iter()
            .map(|i| format!("{}|{}|{}|{};", i.path, i.id, i.post, i.bypass))
            .collect()
    }

    /// A change of the inserts (add, remove, move): an undo step, and the
    /// album's instances start again.
    pub fn edit_inserts(&self, label: &str, f: impl FnOnce(&mut Project)) {
        let _ = self.pull_states();
        self.edit(label, |p, _| f(p));
        self.job(Job::LiveInserts);
    }

    // ------------------------------------------------------------ settings

    pub fn copy_settings(&self) {
        let mut st = self.state();
        let sel = st.selected;
        let Some(t) = st.project.tracks.get(sel) else {
            return;
        };
        let s = Settings {
            chain: t.chain(),
            repair: t.repair.clone(),
            inserts: t.inserts.clone(),
        };
        st.clipboard = Some(s);
        drop(st);
        self.status("Track settings copied");
    }

    /// Paste the copied chain, repair and inserts onto track `i` (None:
    /// every track).
    pub fn paste_settings(&self, to: Option<usize>) {
        let Some(s) = self.state().clipboard.clone() else {
            self.status("Copy a track's settings first");
            return;
        };
        let label = if to.is_some() {
            "Paste settings"
        } else {
            "Settings to all tracks"
        };
        self.edit(label, |p, _| {
            for (i, t) in p.tracks.iter_mut().enumerate() {
                if to.is_none_or(|k| k == i) {
                    t.set_chain(s.chain);
                    t.repair = s.repair.clone();
                    t.inserts = s.inserts.clone();
                }
            }
        });
    }

    /// The selected track's chain on every track.
    pub fn apply_to_all(&self) {
        self.copy_settings();
        self.paste_settings(None);
    }

    /// Swap a clip's mix for a new render, keeping every setting and edit.
    pub fn replace_mix(&self, track: usize, clip: usize, file: &Path) {
        let old_len = self
            .state()
            .info(track)
            .and_then(|i| i.files.get(clip).copied())
            .unwrap_or(0.0);
        let new_len = decode::probe(file)
            .map(|p| p.frames as f64 / p.rate.max(1) as f64)
            .unwrap_or(0.0);
        let f = file.to_string_lossy().to_string();
        self.edit("Replace mix", |p, _| {
            if let Some(t) = p.tracks.get_mut(track) {
                let mut all = t.all_clips();
                if let Some(c) = all.get_mut(clip) {
                    c.file = f.clone();
                }
                // Every clip of the same old file follows (a split mix).
                t.set_all_clips(all);
            }
        });
        if old_len > 0.0 && (new_len - old_len).abs() > 0.05 {
            self.status(&format!(
                "New mix is {:+.2} s longer: check the edits and fades",
                new_len - old_len
            ));
        } else {
            self.status("Mix replaced; every setting kept");
        }
        self.state().offers.retain(|(t, _)| *t != track);
    }

    // ------------------------------------------------------------ songs (0.60)

    /// The selected song: the selected track marker's song, else the song
    /// of the selected track under the playhead (its first when the
    /// playhead is elsewhere). (track, song)
    pub fn selected_song(&self) -> Option<(usize, usize)> {
        let ph = self.playhead();
        let st = self.state();
        if st.project.tracks.is_empty() {
            return None;
        }
        if let Some((t, k)) = st.marker {
            if st
                .project
                .tracks
                .get(t)
                .is_some_and(|x| k < x.markers.len())
            {
                return Some((t, k + 1));
            }
        }
        let t = st.selected.min(st.project.tracks.len() - 1);
        let lay = st.layout();
        let song = timeline::song_spans(&st.project, &lay)
            .into_iter()
            .filter(|s| s.track == t)
            .rfind(|s| ph >= s.start)
            .map(|s| s.song)
            .unwrap_or(0);
        Some((t, song))
    }

    /// Play across the join after the selected song (or at the selected
    /// marker): see [`App::listen_join_at`].
    pub fn listen_join(&self) {
        let Some((t, k)) = self.selected_song() else {
            return self.status("Add mixes first");
        };
        // A selected marker: the join at it (the song before it ends there).
        let song = if self.state().marker.is_some() {
            k - 1
        } else {
            k
        };
        self.listen_join_at(t, song);
    }

    /// Play across the join after song `song` of track `t`: its last 5 s
    /// and the next song's first 5 s (and the gap between), through the
    /// master, then stop.
    pub fn listen_join_at(&self, t: usize, song: usize) {
        let range = {
            let st = self.state();
            let lay = st.layout();
            timeline::join_range(&st.project, &lay, t, song, JOIN_SECONDS)
        };
        match range {
            Some((a, b)) => {
                let rate = self.state().out_rate as f64;
                self.seek_time(a);
                self.ctl.stop_at.store((b * rate) as u64, Ordering::Relaxed);
                self.ctl.playing.store(true, Ordering::Relaxed);
                let n = self.state().project.song_number(t, song);
                self.status(&format!(
                    "Listening across the join of songs {n} and {}",
                    n + 1
                ));
            }
            None => self.status("The last song has no join after it"),
        }
    }

    /// A track marker at the playhead (Shift+M): a new song starts there.
    pub fn add_track_marker(&self) {
        let ph = self.playhead();
        let mut made = None;
        self.edit("Track marker", |p, lens| {
            made = timeline::add_track_marker(p, lens, ph)
        });
        match made {
            Some((t, k)) => {
                let mut st = self.state();
                st.marker = Some((t, k));
                st.selected = t;
                st.clip = None;
                let n = st.project.song_number(t, k + 1);
                drop(st);
                self.status(&format!(
                    "Song {n} starts here: type its title in the sidebar"
                ));
            }
            None => self.status(
                "Put the playhead inside a track, half a second or more from its ends and from other markers",
            ),
        }
    }

    /// Delete the selected track marker (the songs around it join).
    pub fn delete_track_marker(&self) -> bool {
        let Some((t, k)) = self.state().marker else {
            return false;
        };
        self.edit("Delete track marker", |p, _| {
            if let Some(x) = p.tracks.get_mut(t) {
                if k < x.markers.len() {
                    x.markers.remove(k);
                }
            }
        });
        self.state().marker = None;
        true
    }

    /// Move the selected marker to the attack (the first clear hit within
    /// a second, 10 ms before it) or the quietest point (within 0.25 s).
    pub fn snap_marker(&self, attack: bool) {
        let Some((t, k)) = self.state().marker else {
            return self.status("Select a track marker first");
        };
        let p = self.state().project.clone();
        let Some(at) = p.tracks.get(t).and_then(|x| x.markers.get(k)).map(|m| m.at) else {
            return;
        };
        let (l, r, rate) = match timeline::compose_track(&p, t) {
            Ok(x) => x,
            Err(e) => return self.status(&format!("Cannot read the mix: {e}")),
        };
        let to = if attack {
            timeline::snap_to_attack(&l, &r, rate, at, 1.0)
        } else {
            timeline::snap_to_quiet(&l, &r, rate, at, 0.25)
        };
        match to {
            Some(x) => {
                self.edit(
                    if attack {
                        "Marker to the attack"
                    } else {
                        "Marker to the quietest point"
                    },
                    |p, lens| {
                        let start = timeline::layout(p, lens)
                            .tracks
                            .get(t)
                            .map(|s| s.start)
                            .unwrap_or(0.0);
                        timeline::move_track_marker(p, lens, t, k, start + x);
                    },
                );
                self.status(&format!("Marker moved {:+.0} ms", (x - at) * 1000.0));
            }
            None => self.status(if attack {
                "No clear attack within a second of the marker"
            } else {
                "Nothing to snap to here"
            }),
        }
    }

    /// "OPEN MIX IN NIRUDAW": the track's NIRUDAW project (made the first
    /// time next to the album project, with the mix on a track) opens in
    /// NIRUDAW. A mix exported from it is offered for the track.
    pub fn open_in_nirudaw(&self, track: usize) {
        let (title, file, have, base) = {
            let st = self.state();
            let Some(t) = st.project.tracks.get(track) else {
                return;
            };
            (
                t.name(),
                st.project.track_path(track),
                t.nirudaw.clone(),
                st.project
                    .path
                    .as_ref()
                    .and_then(|p| p.parent().map(Path::to_path_buf))
                    .unwrap_or_else(|| {
                        st.project
                            .track_path(track)
                            .parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_default()
                    }),
            )
        };
        let exe = nirudaw_exe();
        let dir = if !have.is_empty() && Path::new(&have).join("project.json").exists() {
            PathBuf::from(have)
        } else {
            let p = nirumasterlab_core::render::safe_name(&self.state().project, &title);
            let mut dir = base.join("NIRUDAW").join(&p);
            let mut k = 2;
            while dir.exists() {
                dir = base.join("NIRUDAW").join(format!("{p} {k}"));
                k += 1;
            }
            let out = std::process::Command::new(&exe)
                .arg("new")
                .arg(&title)
                .arg("--audio")
                .arg(&file)
                .arg("--dir")
                .arg(&dir)
                .stdin(std::process::Stdio::null())
                .output();
            match out {
                Ok(o) if o.status.success() => {}
                Ok(o) => {
                    return self.status(&format!(
                        "NIRUDAW could not make the project: {}",
                        String::from_utf8_lossy(&o.stderr).trim()
                    ))
                }
                Err(e) => return self.status(&format!("NIRUDAW is not installed here ({e})")),
            }
            let d = dir.to_string_lossy().to_string();
            self.edit("Open in NIRUDAW", |p, _| {
                if let Some(t) = p.tracks.get_mut(track) {
                    t.nirudaw = d.clone();
                }
            });
            dir
        };
        let _ = std::fs::create_dir_all(dir.join("export"));
        match spawn_detached(&exe, &["open".as_ref(), dir.as_os_str()]) {
            Ok(()) => self.status(&format!(
                "Opened in NIRUDAW. Export the mix there (EXPORT, mix): it is offered here for track {}",
                track + 1
            )),
            Err(e) => self.status(&format!("NIRUDAW did not start: {e}")),
        }
    }

    // ------------------------------------------------------------ snapshots

    pub fn take_snapshot(&self, name: &str) {
        let master = self.shared.snapshot();
        let preset = self.shared.preset_name();
        let name = name.trim().to_string();
        self.edit("Snapshot", |p, _| {
            let snap = Snapshot {
                name: name.clone(),
                preset,
                master,
                tracks: p.tracks.iter().map(|t| t.chain()).collect(),
            };
            match p.snapshots.iter_mut().find(|s| s.name == name) {
                Some(s) => *s = snap,
                None => p.snapshots.push(snap),
            }
        });
        let k = self
            .state()
            .project
            .snapshots
            .iter()
            .position(|s| s.name == name);
        self.state().snapshot = k;
        self.job(Job::SnapLoudness);
    }

    /// Switch to snapshot `k` (the sound only; level matched to the first
    /// snapshot when matching is on), one undoable sound step.
    pub fn recall_snapshot(&self, k: usize) {
        let Some(s) = self.state().project.snapshots.get(k).cloned() else {
            return;
        };
        let _sound = crate::lab::sound_undo::Applying::new(self);
        {
            let mut st = self.state();
            let mut before = st.project.clone();
            before.master = self.shared.snapshot();
            before.preset = self.shared.preset_name();
            st.history
                .push(&format!("{SOUND}snapshot {}", s.name), &before);
        }
        self.shared.apply(&s.master, &s.preset, true);
        {
            let mut st = self.state();
            st.project.master = self.shared.snapshot();
            st.project.preset = s.preset.clone();
            for (t, c) in st.project.tracks.iter_mut().zip(&s.tracks) {
                t.set_chain(*c);
            }
            st.snapshot = Some(k);
            st.dirty = true;
            st.sync();
        }
        self.update_match_gain();
        self.push_tone();
        self.changed();
        self.status(&format!("Snapshot {}", s.name));
    }

    pub fn delete_snapshot(&self, k: usize) {
        self.edit("Delete snapshot", |p, _| {
            if k < p.snapshots.len() {
                p.snapshots.remove(k);
            }
        });
        self.state().snapshot = None;
    }

    /// The match gain is the auditioner's now (`listen`): every
    /// candidate heard (styles, targets, variants, snapshots) plays at the
    /// level of the quietest one on the loop. Kept for the callers.
    pub fn update_match_gain(&self) {
        self.changed();
    }

    // ------------------------------------------------------------ program

    /// Build the player's program from the layout, the levels and the
    /// composed audio (any thread; cheap).
    pub fn refresh_program(&self) {
        let values = self.shared.snapshot();
        let sound = sound_key(&values);
        let st = self.state();
        let rate = st.out_rate as f64;
        let lay = st.layout();
        let lock = st.project.level_lock.clone();
        let manual = values[LEVEL_MODE] >= 0.5;
        let mut segs = Vec::with_capacity(lay.tracks.len());
        let n = st.project.tracks.len();
        // The measured masters for the streaming preview, and the album's.
        let levels: Vec<(f32, f32, f64)> = (0..n)
            .map(|i| {
                st.info(i)
                    .and_then(|x| x.master.as_ref())
                    .map(|a| (a.integrated, a.true_peak, a.seconds))
                    .unwrap_or((f32::NEG_INFINITY, f32::NEG_INFINITY, 0.0))
            })
            .collect();
        let album_level = crate::lab::codec_view::album_level(&levels);
        for (i, span) in lay.tracks.iter().enumerate() {
            let t = &st.project.tracks[i];
            let start = (span.start * rate).round() as u64;
            let len = ((span.end - span.start) * rate).round() as u64;
            let next_x = st
                .project
                .tracks
                .get(i + 1)
                .map(|n| n.crossfade)
                .unwrap_or(0.0);
            let inf = st.info(i);
            // Measured with another target (the settings moved, the
            // measuring thread has not caught up): the drive moves by the
            // target's change, so a new target is heard at once.
            let moved = inf
                .filter(|x| !manual && x.measured != master_key(&st.project, t, &sound))
                .and_then(|x| x.measured_target)
                .map(|m| values[LOUDNESS] - m)
                .unwrap_or(0.0);
            let (auto_in, auto_drive) = match (&lock, manual) {
                (_, true) => (0.0, 0.0),
                (Some(l), false) => (l.auto_in, l.drive + t.offset),
                (None, false) => inf
                    .map(|x| (x.auto_in, x.auto_drive + moved))
                    .unwrap_or((0.0, 0.0)),
            };
            let mix_lufs = inf
                .and_then(|x| x.mix.as_ref())
                .map(|m| m.integrated)
                .unwrap_or(-100.0);
            let master_lufs = inf
                .and_then(|x| x.master.as_ref())
                .map(|m| m.integrated + if lock.is_none() { moved } else { 0.0 })
                .unwrap_or(-100.0);
            let audio = st.keys.get(i).and_then(|k| st.audio.get(k)).cloned();
            let len = audio.as_ref().map(|a| a.l.len() as u64).unwrap_or(len);
            segs.push(Seg {
                track: i,
                start,
                len,
                fade_in: (t.fade_in * rate) as u32,
                curve_in: t.curve_in,
                fade_out: (t.fade_out * rate) as u32,
                curve_out: t.curve_out,
                xin: if i > 0 {
                    (t.crossfade * rate) as u32
                } else {
                    0
                },
                xout: if i + 1 < n { (next_x * rate) as u32 } else { 0 },
                tone: st.project.tone_of(i),
                auto_in,
                auto_drive,
                level: (levels[i].0, levels[i].1),
                album_level,
                mix_lufs,
                master_lufs,
                audio,
            });
        }
        let total = (lay.total * rate) as u64;
        let lp = crate::lab::listen::loop_frames(&st, &lay);
        drop(st);
        crate::lab::listen::set_loop(&self.ctl, lp);
        self.ctl
            .set_program(Some(Arc::new(Program { segs, total })));
    }

    /// The tracks the player needs soon: under the playhead, the next
    /// two, the previous one and the selected one.
    fn wanted_audio(&self) -> Vec<usize> {
        let st = self.state();
        let n = st.project.tracks.len();
        if n == 0 {
            return Vec::new();
        }
        let x = self.ctl.pos.load(Ordering::Relaxed) as f64 / st.out_rate.max(1) as f64;
        let lay = st.layout();
        let cur = lay.tracks.iter().rposition(|s| x >= s.pregap).unwrap_or(0);
        let mut v = vec![cur, st.selected];
        if cur + 1 < n {
            v.push(cur + 1);
        }
        if cur + 2 < n {
            v.push(cur + 2);
        }
        if cur > 0 {
            v.push(cur - 1);
        }
        if let Some((a, b)) = st.range {
            for (i, s) in lay.tracks.iter().enumerate() {
                if s.end > a && s.start < b && v.len() < 8 {
                    v.push(i);
                }
            }
        }
        v.dedup();
        v
    }
}

pub fn is_audio(p: &Path) -> bool {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| decode::EXTS.contains(&e.as_str()))
}

/// "03 - Ash Field_master v2" -> "Ash Field master v2".
pub fn clean_title(stem: &str) -> String {
    let s = stem.replace('_', " ");
    let t = s.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '-' || c == '.');
    let t = t.trim();
    if t.is_empty() {
        stem.to_string()
    } else {
        t.to_string()
    }
}

/// File names in natural order ("2 x" before "10 x").
pub fn sort_key(s: &str) -> Vec<(u64, String)> {
    natural_key(s)
}

fn natural_key(s: &str) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut num = String::new();
    let mut text = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            if !text.is_empty() {
                out.push((u64::MAX, std::mem::take(&mut text)));
            }
            num.push(ch);
        } else {
            if !num.is_empty() {
                out.push((num.parse().unwrap_or(0), String::new()));
                num.clear();
            }
            text.push(ch.to_ascii_lowercase());
        }
    }
    if !num.is_empty() {
        out.push((num.parse().unwrap_or(0), String::new()));
    }
    if !text.is_empty() {
        out.push((u64::MAX, text));
    }
    out
}

/// "2.5", "-3 dB", "1:30" (minutes and seconds), "1:02:03.5".
pub fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim().to_lowercase().replace(',', ".");
    let t = t
        .trim_end_matches("db")
        .trim_end_matches("lu")
        .trim_end_matches('s')
        .trim();
    if t.contains(':') {
        let mut v = 0.0;
        for part in t.split(':') {
            let x: f64 = part.trim().parse().ok()?;
            if !x.is_finite() || x < 0.0 {
                return None;
            }
            v = v * 60.0 + x;
        }
        let neg = s.trim().starts_with('-');
        return Some(if neg { -v } else { v });
    }
    t.parse().ok().filter(|v: &f64| v.is_finite())
}

/// The seconds heard on each side of a join (0.60).
pub const JOIN_SECONDS: f64 = 5.0;

/// The `nirudaw` program (`NIRUDAW_BIN` for tests, else next to this one,
/// else on the PATH).
pub fn nirudaw_exe() -> PathBuf {
    if let Some(b) = std::env::var_os("NIRUDAW_BIN") {
        return PathBuf::from(b);
    }
    if let Some(d) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        let x = d.join("nirudaw");
        if x.is_file() {
            return x;
        }
    }
    PathBuf::from("nirudaw")
}

/// Start a program in its own session (it outlives this one), its
/// output discarded.
fn spawn_detached(exe: &Path, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // SAFETY: setsid is async-signal-safe; it only detaches the child.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The recovery copy of an open project (written every minute while it
/// has unsaved changes, removed on save and on a clean exit).
pub fn recovery_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("recovery.nmlab"))
}

// ---------------------------------------------------------------- worker

/// A track composed (clips, gains, repair, joins) at its own rate.
fn compose(p: &Project, i: usize) -> Result<(Vec<f32>, Vec<f32>, u32), String> {
    timeline::compose_track(p, i)
}

fn to_rate(l: Vec<f32>, r: Vec<f32>, from: u32, to: u32) -> (Vec<f32>, Vec<f32>) {
    if from == to {
        (l, r)
    } else {
        nirumasterlab_core::src::convert_stereo(&l, &r, from, to)
    }
}

/// (min, max) per block of both channels.
pub fn peaks_of(l: &[f32], r: &[f32]) -> Vec<(f32, f32)> {
    l.chunks(PEAK_BLOCK)
        .zip(r.chunks(PEAK_BLOCK))
        .map(|(a, b)| {
            let mut lo = 0.0f32;
            let mut hi = 0.0f32;
            for v in a.iter().chain(b) {
                lo = lo.min(*v);
                hi = hi.max(*v);
            }
            (lo, hi)
        })
        .collect()
}

/// True peak per `TP_STEP` seconds (dBTP).
fn tp_lane(l: &[f32], r: &[f32], rate: u32) -> Vec<f32> {
    let step = ((TP_STEP * rate as f64) as usize).max(1);
    l.chunks(step)
        .zip(r.chunks(step))
        .map(|(a, b)| nirumasterlab_core::truepeak::true_peak_db(a, b))
        .collect()
}

/// Measure track `i` through the master as it is set now: the automatic
/// levels (for playback), the master's analysis and its true-peak lane.
fn measure(app: &App, i: usize, l: &[f32], r: &[f32], rate: u32) {
    let (values, tone, offset, mkey, key) = {
        let st = app.state();
        let Some(t) = st.project.tracks.get(i) else {
            return;
        };
        let mut v = app.shared.snapshot();
        v[PREVIEW] = 0.0;
        let mk = master_key(&st.project, t, &sound_key(&v));
        (
            v,
            st.project.tone_of(i),
            t.offset,
            mk,
            st.keys.get(i).cloned().unwrap_or_default(),
        )
    };
    let lock = app.state().project.level_lock.clone();
    let target = values[LOUDNESS] + offset;
    let level = if values[LEVEL_MODE] >= 0.5 {
        Level::Manual
    } else if let Some(lk) = &lock {
        Level::Fixed {
            auto_in: lk.auto_in,
            drive: lk.drive + offset,
        }
    } else {
        Level::Auto { target }
    };
    let (a, b, info) = offline::render_track(&values, Profile::Master, &tone, l, r, rate, level);
    let an = nirumasterlab_core::analysis::analyze(&a, &b, rate);
    let tp = tp_lane(&a, &b, rate);
    let tonal = nirumasterlab_core::tonal::long_term_spectrum(&a, &b, rate);
    let mut st = app.state();
    let inf = st.store.entry(key).or_default();
    inf.auto_in = info.auto_in;
    inf.auto_drive = info.drive - values[DRIVE];
    inf.master = Some(an);
    inf.tp = Arc::new(tp);
    inf.tonal = tonal;
    inf.measured = mkey;
    inf.measured_target = Some(values[LOUDNESS]);
    drop(st);
    app.program_dirty.store(true, Ordering::Release);
    app.update_ref_gain();
    app.changed();
}

impl App {
    /// The reference plays at the loudness of the master under the playhead.
    pub fn update_ref_gain(&self) {
        let st = self.state();
        let cur = st.loaded.unwrap_or(st.selected);
        let master = st
            .info(cur)
            .and_then(|i| i.master.as_ref())
            .map(|a| a.integrated);
        let r = st.loaded_ref.and_then(|_| st.ref_lufs());
        if let (Some(m), Some(r)) = (master, r) {
            self.ctl.ref_gain.set((m - r).clamp(-30.0, 30.0));
        }
    }

    /// A track whose master was measured with other settings.
    fn stale_master(&self) -> Option<usize> {
        let sound = sound_key(&self.shared.snapshot());
        let st = self.state();
        let order: Vec<usize> = {
            let mut v = vec![st.loaded.unwrap_or(st.selected), st.selected];
            v.extend(0..st.project.tracks.len());
            v
        };
        order.into_iter().find(|&i| {
            let Some(t) = st.project.tracks.get(i) else {
                return false;
            };
            st.info(i).is_some_and(|inf| {
                inf.probe.is_some()
                    && inf.mix.is_some()
                    && inf.measured != master_key(&st.project, t, &sound)
            })
        })
    }
}

/// The worker loop: runs until the app quits.
pub fn worker(app: Arc<App>, rx: Receiver<Job>) {
    let mut last_gen = app.shared.generation();
    // Measuring runs beside the worker, at a low priority, so composing
    // what plays next never waits for a measurement.
    let measuring = {
        let a = app.clone();
        std::thread::Builder::new()
            .name("nirumasterlab-measure".into())
            .spawn(move || measurer(a))
            .ok()
    };
    let auditioning = {
        let a = app.clone();
        std::thread::Builder::new()
            .name("nirumasterlab-audition".into())
            .spawn(move || crate::lab::listen::auditioner(a))
            .ok()
    };
    let mut last_save = Instant::now();
    let mut last_pull = Instant::now();
    // The tonal target of the preset's style, ready before the Tonal page.
    {
        let style = nirumasterlab_core::tonal::style_of_preset(&app.shared.preset_name())
            .unwrap_or_else(|| "Doom".into());
        let _ = std::thread::Builder::new()
            .name("nirumasterlab-tonal".into())
            .spawn(move || {
                let _ = nirumasterlab_core::tonal::target_for(&style);
            });
    }
    let mut watcher: Option<(String, nirumasterlab_core::watch::Watcher)> = None;
    // 0.60: the export folders of the tracks' NIRUDAW projects.
    let mut daw_watcher: Option<(Vec<PathBuf>, nirumasterlab_core::watch::Watcher)> = None;
    loop {
        if app.quit.load(Ordering::Relaxed) {
            break;
        }
        // What the audio thread let go of is freed here.
        app.ctl.empty_trash();
        app.poll_strings();
        // Knob turns, preset arrows and A/B slots as undo steps.
        app.poll_sound();
        // Files dropped on the window.
        app.take_drops();
        // Preview "Codec": the real encoder when there is one.
        crate::lab::codec_view::poll(&app);
        // The track under the playhead.
        let cur = app.ctl.current.load(Ordering::Relaxed);
        {
            let mut st = app.state();
            let c = (cur != u64::MAX).then_some(cur as usize);
            if c.is_some() && st.loaded != c {
                st.loaded = c;
                drop(st);
                app.update_match_gain();
                app.changed();
            }
        }
        // Compose what the player needs soon; drop what it does not.
        for i in app.wanted_audio() {
            let missing = {
                let st = app.state();
                st.keys.get(i).is_some_and(|k| {
                    !st.audio.contains_key(k) && st.info(i).is_some_and(|x| x.probe.is_some())
                })
            };
            if missing {
                if std::env::var_os("NIRUMASTERLAB_DEBUG").is_some() {
                    eprintln!("compose track {}", i + 1);
                }
                run_job(&app, Job::Compose(i));
            }
        }
        {
            let wanted = app.wanted_audio();
            let keep: Vec<String> = {
                let st = app.state();
                wanted
                    .into_iter()
                    .filter_map(|i| st.keys.get(i).cloned())
                    .collect()
            };
            let mut st = app.state();
            let before = st.audio.len();
            st.audio.retain(|k, _| keep.contains(k));
            if st.audio.len() != before {
                app.program_dirty.store(true, Ordering::Release);
            }
        }
        if app.program_dirty.swap(false, Ordering::AcqRel) {
            app.refresh_program();
        }
        // Settings changed: the program carries the new levels (the
        // masters are measured again by the measuring thread).
        let g = app.shared.generation();
        if g != last_gen {
            last_gen = g;
            app.program_dirty.store(true, Ordering::Release);
        }
        // The watch folder.
        let want_watch = {
            let st = app.state();
            if st.project.watch.is_empty() {
                String::new()
            } else {
                st.project
                    .resolve(&st.project.watch)
                    .to_string_lossy()
                    .to_string()
            }
        };
        if watcher.as_ref().map(|w| w.0.as_str()).unwrap_or("") != want_watch {
            watcher = None;
            if !want_watch.is_empty() {
                if let Ok(mut w) = nirumasterlab_core::watch::Watcher::new() {
                    if w.add(Path::new(&want_watch)).is_ok() {
                        watcher = Some((want_watch.clone(), w));
                    }
                }
            }
        }
        if let Some((_, w)) = watcher.as_mut() {
            for ch in w.poll() {
                if !is_audio(&ch.path) {
                    continue;
                }
                let (titles, files) = {
                    let st = app.state();
                    (
                        st.project
                            .tracks
                            .iter()
                            .map(|t| t.name())
                            .collect::<Vec<_>>(),
                        (0..st.project.tracks.len())
                            .map(|i| st.project.track_path(i))
                            .collect::<Vec<_>>(),
                    )
                };
                if let Some(t) = nirumasterlab_core::watch::matches_track(&ch.path, &titles, &files)
                {
                    let mut st = app.state();
                    st.offers.retain(|(k, _)| *k != t);
                    st.offers.push((t, ch.path.clone()));
                    drop(st);
                    app.status(&format!(
                        "New mix for track {}: {}",
                        t + 1,
                        ch.path.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    app.changed();
                }
            }
        }
        // NIRUDAW round trips: a mix exported from a track's NIRUDAW
        // project is offered for that track.
        let daw: Vec<(usize, PathBuf)> = {
            let st = app.state();
            st.project
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.nirudaw.is_empty())
                .map(|(i, t)| (i, PathBuf::from(&t.nirudaw).join("export")))
                .collect()
        };
        let dirs: Vec<PathBuf> = daw.iter().map(|x| x.1.clone()).collect();
        if daw_watcher.as_ref().map(|w| &w.0) != Some(&dirs) {
            daw_watcher = None;
            if !dirs.is_empty() {
                if let Ok(mut w) = nirumasterlab_core::watch::Watcher::new() {
                    for d in &dirs {
                        let _ = std::fs::create_dir_all(d);
                        let _ = w.add(d);
                    }
                    daw_watcher = Some((dirs, w));
                }
            }
        }
        if let Some((_, w)) = daw_watcher.as_mut() {
            for ch in w.poll() {
                if !is_audio(&ch.path) {
                    continue;
                }
                let Some(&(t, _)) = daw.iter().find(|x| ch.path.parent() == Some(x.1.as_path()))
                else {
                    continue;
                };
                let mut st = app.state();
                st.offers.retain(|(k, _)| *k != t);
                st.offers.push((t, ch.path.clone()));
                drop(st);
                app.status(&format!(
                    "New mix for track {} from NIRUDAW: {}",
                    t + 1,
                    ch.path.file_name().unwrap_or_default().to_string_lossy()
                ));
                app.changed();
            }
        }
        // Plugin editors open: take their settings now and then.
        if last_pull.elapsed() > Duration::from_secs(3) {
            last_pull = Instant::now();
            let open = app.state().hosts.iter().any(|(_, r)| r.editor_open());
            if open && app.pull_states() {
                app.after_edit();
            }
        }
        // Crash recovery: keep a copy of unsaved work.
        if last_save.elapsed() > Duration::from_secs(60) {
            last_save = Instant::now();
            let dirty = app.state().dirty;
            if dirty {
                if let Some(rp) = recovery_path() {
                    let mut p = app.project_now();
                    let orig = p.path.clone();
                    let _ = std::fs::create_dir_all(rp.parent().unwrap_or(Path::new(".")));
                    // The copy keeps the original location for relative paths.
                    let text = {
                        let mut q = p.clone();
                        q.path = orig.clone();
                        q.to_toml()
                    };
                    let _ = std::fs::write(&rp, text);
                    let _ = std::fs::write(
                        rp.with_extension("from"),
                        orig.map(|o| o.to_string_lossy().to_string())
                            .unwrap_or_default(),
                    );
                    p.path = None;
                }
            }
        }
        let job = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(j) => j,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        run_job(&app, job);
        app.changed();
    }
    app.quit.store(true, Ordering::Release);
    for h in [measuring, auditioning].into_iter().flatten() {
        let _ = h.join();
    }
}

/// Run this thread (and what it starts) below the audio, the window and
/// the worker: measuring may take whatever is left.
pub fn lower_priority() {
    // Linux: a thread's own nice value (inherited by threads it starts).
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
        libc::setpriority(libc::PRIO_PROCESS, tid, 10);
    }
}

impl App {
    /// A track whose mix is probed but not measured yet (the one playing
    /// or selected first).
    fn unmeasured_mix(&self) -> Option<usize> {
        let st = self.state();
        let n = st.project.tracks.len();
        let mut order = vec![st.loaded.unwrap_or(st.selected), st.selected];
        order.extend(0..n);
        order.into_iter().find(|&i| {
            i < n
                && st
                    .info(i)
                    .is_some_and(|x| x.probe.is_some() && x.mix.is_none() && x.error.is_empty())
        })
    }

    /// How far the masters' measurements are: (measured with the
    /// settings as they are now, tracks with a mix). Both equal when
    /// nothing waits.
    pub fn measuring(&self) -> (usize, usize) {
        let sound = sound_key(&self.shared.snapshot());
        let st = self.state();
        let mut done = 0;
        let mut total = 0;
        for (i, t) in st.project.tracks.iter().enumerate() {
            let Some(inf) = st.info(i) else { continue };
            if inf.probe.is_none() || !inf.error.is_empty() {
                continue;
            }
            total += 1;
            if inf.mix.is_some()
                && inf.master.is_some()
                && inf.measured == master_key(&st.project, t, &sound)
            {
                done += 1;
            }
        }
        (done, total)
    }
}

/// The measuring thread: the mixes as they come in, then every master
/// measured with other settings once the settings rest (700 ms). It never
/// holds the state while it works, and it pauses while a render runs.
fn measurer(app: Arc<App>) {
    lower_priority();
    let mut last = String::new();
    let mut since = Instant::now();
    let debug = std::env::var_os("NIRUMASTERLAB_DEBUG").is_some();
    while !app.quit.load(Ordering::Acquire) {
        if let Some(i) = app.unmeasured_mix() {
            measure_mix(&app, i);
            continue;
        }
        let sound = sound_key(&app.shared.snapshot());
        // Listening through the styles (P) changes the sound every few
        // seconds: the album is measured again once it stops, not for
        // every style heard (the loop's own measurement levels them).
        let cycling = app.listen().cycle.is_some();
        if sound != last || cycling {
            last = sound;
            since = Instant::now();
        } else if since.elapsed() > Duration::from_millis(700)
            && !app.rendering.load(Ordering::Relaxed)
        {
            if let Some(i) = app.stale_master() {
                if debug {
                    eprintln!("measure the master of track {}", i + 1);
                }
                app.state().measuring = Some(i);
                app.changed();
                let proj = app.state().project.clone();
                if let Ok((l, r, rate)) = compose(&proj, i) {
                    measure(&app, i, &l, &r, rate);
                }
                app.state().measuring = None;
                app.changed();
                continue;
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

/// Measure a mix (its loudness, waveform) and its master.
fn measure_mix(app: &Arc<App>, i: usize) {
    let (p, key) = {
        let st = app.state();
        let Some(k) = st.keys.get(i).cloned() else {
            return;
        };
        (st.project.clone(), k)
    };
    app.state().measuring = Some(i);
    app.changed();
    match compose(&p, i) {
        Ok((l, r, rate)) => {
            let an = nirumasterlab_core::analysis::analyze(&l, &r, rate);
            let peaks = peaks_of(&l, &r);
            let spots = nirumasterlab_core::spots::find(&l, &r, rate);
            {
                let mut st = app.state();
                let inf = st.store.entry(key).or_default();
                inf.mix = Some(an);
                inf.rate = rate;
                inf.peaks = Arc::new(peaks);
                inf.spots = Some(spots);
            }
            measure_raw_spots(app, &p, i);
            app.program_dirty.store(true, Ordering::Release);
            // The master too, from the same audio, unless the settings
            // are still moving (then the loop measures it once they rest).
            let fresh = {
                let sound = sound_key(&app.shared.snapshot());
                let st = app.state();
                st.project.tracks.get(i).is_some_and(|t| {
                    st.info(i)
                        .is_some_and(|x| x.measured == master_key(&st.project, t, &sound))
                })
            };
            if !fresh {
                measure(app, i, &l, &r, rate);
            }
        }
        Err(e) => {
            let mut st = app.state();
            let inf = st.store.entry(key).or_default();
            inf.error = e;
        }
    }
    app.state().measuring = None;
    app.changed();
}

/// The problem spots of track `i` without its spot fixes, when not known
/// yet (a project opened with fixes).
fn measure_raw_spots(app: &Arc<App>, p: &Project, i: usize) {
    let Some(t) = p.tracks.get(i) else { return };
    if t.spot_fixes.is_empty() {
        return;
    }
    let raw = raw_key(p, t);
    if app
        .state()
        .store
        .get(&raw)
        .is_some_and(|x| x.spots.is_some())
    {
        return;
    }
    let mut q = p.clone();
    q.tracks[i].spot_fixes.clear();
    if let Ok((l, r, rate)) = compose(&q, i) {
        let spots = nirumasterlab_core::spots::find(&l, &r, rate);
        app.state().store.entry(raw).or_default().spots = Some(spots);
        app.changed();
    }
}

fn run_job(app: &Arc<App>, job: Job) {
    if std::env::var_os("NIRUMASTERLAB_DEBUG").is_some() {
        eprintln!("job {}", job.name());
    }
    match job {
        Job::Probe(i) => {
            let (p, key) = {
                let st = app.state();
                let Some(k) = st.keys.get(i).cloned() else {
                    return;
                };
                (st.project.clone(), k)
            };
            let Some(t) = p.tracks.get(i) else { return };
            let mut first = None;
            let mut files = Vec::new();
            let mut err = String::new();
            for c in t.all_clips() {
                match decode::probe(&p.resolve(&c.file)) {
                    Ok(pr) => {
                        files.push(pr.frames as f64 / pr.rate.max(1) as f64);
                        if first.is_none() {
                            first = Some(pr);
                        }
                    }
                    Err(e) => {
                        files.push(0.0);
                        if err.is_empty() {
                            err = e;
                        }
                    }
                }
            }
            {
                let mut st = app.state();
                let inf = st.store.entry(key).or_default();
                inf.probe = first;
                inf.files = files;
                inf.error = err;
                inf.queued = false;
            }
            app.program_dirty.store(true, Ordering::Release);
        }
        Job::Compose(i) => {
            let (p, key, out_rate) = {
                let st = app.state();
                let Some(k) = st.keys.get(i).cloned() else {
                    return;
                };
                if st.audio.contains_key(&k) {
                    return;
                }
                (st.project.clone(), k, st.out_rate)
            };
            app.state().busy = format!("Loading track {}", i + 1);
            app.changed();
            match compose(&p, i) {
                Ok((l, r, rate)) => {
                    let (pl, pr) = to_rate(l, r, rate, out_rate);
                    app.state()
                        .audio
                        .insert(key, Arc::new(Clip { l: pl, r: pr }));
                    app.program_dirty.store(true, Ordering::Release);
                }
                Err(e) => {
                    if let Some(inf) = app.state().store.get_mut(&key) {
                        inf.error = e.clone();
                    }
                    app.status(&e);
                }
            }
            app.state().busy.clear();
        }
        Job::LoadRef(i) => crate::lab::refs::load_now(app, i),
        Job::Render => {
            let p = app.project_now();
            crate::lab::easy_ops::mark_render(app, &p);
            app.rendering.store(true, Ordering::Relaxed);
            app.progress.cancel.store(false, Ordering::Relaxed);
            app.progress.set(0.0, "Starting");
            let res = nirumasterlab_core::render::render(&p, &app.progress);
            app.rendering.store(false, Ordering::Relaxed);
            finish_render(app, res);
        }
        Job::RenderQueue => {
            app.rendering.store(true, Ordering::Relaxed);
            loop {
                let next = {
                    let mut st = app.state();
                    if st.queue.is_empty() {
                        None
                    } else {
                        Some(st.queue.remove(0))
                    }
                };
                let Some(q) = next else { break };
                app.progress.cancel.store(false, Ordering::Relaxed);
                app.progress.set(0.0, &format!("Queue: {}", q.label));
                let res = match &q.selection {
                    Some(sel) => {
                        nirumasterlab_core::render::render_selection(&q.project, sel, &app.progress)
                    }
                    None => nirumasterlab_core::render::render(&q.project, &app.progress),
                };
                let cancelled = app.progress.cancel.load(Ordering::Relaxed);
                finish_render(app, res);
                app.changed();
                if cancelled {
                    app.state().queue.clear();
                    break;
                }
            }
            app.rendering.store(false, Ordering::Relaxed);
        }
        Job::OpenDdp(dir) => match nirumasterlab_core::ddp::read(&dir) {
            Ok(img) => {
                let mut st = app.state();
                st.ddp = Some(img);
                st.ddp_sel = 0;
            }
            Err(e) => app.status(&format!("Not a DDP image: {e}")),
        },
        Job::PlayDdp(i) => {
            let (img, out_rate) = {
                let st = app.state();
                (st.ddp.clone(), st.out_rate)
            };
            if let Some(img) = img {
                match nirumasterlab_core::ddp::read_track_pcm(&img, i) {
                    Ok(pcm) => {
                        let (l, r): (Vec<f32>, Vec<f32>) = pcm
                            .chunks_exact(2)
                            .map(|c| (c[0] as f32 / 32768.0, c[1] as f32 / 32768.0))
                            .unzip();
                        let (pl, pr) = to_rate(l, r, 44_100, out_rate);
                        // A DDP plays as it is: through the reference path.
                        app.ctl.ref_gain.set(0.0);
                        app.ctl.set_reference(Some(Arc::new(Clip { l: pl, r: pr })));
                        app.ctl.reference.store(true, Ordering::Relaxed);
                        app.ctl.ref_seek.store(0, Ordering::Relaxed);
                        app.ctl.playing.store(true, Ordering::Relaxed);
                        app.state().loaded_ref = None;
                    }
                    Err(e) => app.status(&e),
                }
            }
        }
        Job::ExportDdp(dir, fmt) => export_ddp(app, &dir, fmt),
        Job::Codec(i) => codec_check(app, i),
        Job::Scan(i) => {
            let (p, key) = {
                let st = app.state();
                let Some(k) = st.keys.get(i).cloned() else {
                    return;
                };
                (st.project.clone(), k)
            };
            app.state().busy = format!("Scanning track {}", i + 1);
            app.changed();
            if let Ok((l, r, rate)) = compose(&p, i) {
                let f = nirumasterlab_core::errorscan::scan(&l, &r, rate, &Default::default());
                let mut st = app.state();
                let inf = st.store.entry(key).or_default();
                inf.findings = f;
                inf.scanned = true;
            }
            app.state().busy.clear();
        }
        Job::SnapLoudness => {
            let (p, cur, snaps) = {
                let st = app.state();
                (
                    st.project.clone(),
                    st.loaded.unwrap_or(st.selected),
                    st.project.snapshots.clone(),
                )
            };
            if p.tracks.is_empty() {
                return;
            }
            app.state().busy = "Measuring the snapshots".into();
            app.changed();
            if let Ok((l, r, rate)) = compose(&p, cur) {
                for s in &snaps {
                    let mut v = s.master.clone();
                    v[PREVIEW] = 0.0;
                    let t = p.tracks[cur].clone();
                    let mut tt = t.clone();
                    if let Some(c) = s.tracks.get(cur) {
                        tt.set_chain(*c);
                    }
                    let level = if v[LEVEL_MODE] >= 0.5 {
                        Level::Manual
                    } else {
                        Level::Auto {
                            target: v[LOUDNESS] + tt.offset,
                        }
                    };
                    let mut tone = tt.tone();
                    tone.match_db = p.matched.db();
                    let (a, b, _) =
                        offline::render_track(&v, Profile::Master, &tone, &l, &r, rate, level);
                    let lufs = offline::integrated(&a, &b, rate);
                    app.state().snap_lufs.insert(s.name.clone(), lufs);
                }
            }
            app.state().busy.clear();
            app.update_match_gain();
        }
        Job::ImportMastering(path) => {
            match Project::load(&path) {
                Ok(other) => {
                    let from = path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    app.state().busy = "Finding the album level of that project".into();
                    app.changed();
                    let res =
                        nirumasterlab_core::render::level_lock_of(&other, &from, &app.progress);
                    app.state().busy.clear();
                    // The master settings come over at once; the level lock
                    // when it could be found.
                    app.shared.apply(&other.master, &other.preset, true);
                    let lock = res.as_ref().ok().cloned();
                    let refs = other.references.clone();
                    let style = other.style.clone();
                    app.edit("Import mastering", |p, _| {
                        p.master = other.master.clone();
                        p.preset = other.preset.clone();
                        p.style = style;
                        if let Some(l) = lock {
                            p.level_lock = Some(l);
                        }
                        for r in refs {
                            let abs = other.resolve(&r).to_string_lossy().to_string();
                            if !p.references.contains(&abs) {
                                p.references.push(abs);
                            }
                        }
                    });
                    match res {
                        Ok(l) => app.status(&format!(
                            "Mastering of {from} imported, level locked (input {:+.1} dB)",
                            l.auto_in
                        )),
                        Err(e) => app.status(&format!("Settings imported; no level: {e}")),
                    }
                }
                Err(e) => app.status(&e),
            }
        }
        Job::ScanPlugins(force) => {
            app.state().scanning = true;
            app.changed();
            let cache = niruhost::default_cache_path();
            let a2 = app.clone();
            let res = niruhost::scan(&cache, force, &|k, n, path| {
                a2.state().busy = format!(
                    "Scanning plugins {}/{}: {}",
                    k + 1,
                    n,
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                a2.changed();
            });
            let mut st = app.state();
            st.plugins = res.plugins;
            st.plugins.sort_by_key(|d| d.name.to_lowercase());
            st.blocked = res.blocked;
            st.scanning = false;
            st.busy.clear();
        }
        Job::LiveInserts => live_inserts(app),
        Job::Drives => crate::lab::burn_view::drives_job(app),
        Job::Burn => crate::lab::burn_view::burn_job(app, false),
        Job::Verify => crate::lab::burn_view::burn_job(app, true),
        Job::PlantDocs => crate::lab::burn_view::docs_job(app),
        Job::MatchSource(path) => crate::lab::easy_ops::match_source(app, &path),
        Job::ShowEditor(track, k) => show_editor(app, track, k),
        Job::Collect(dir) => {
            let p = app.project_now();
            app.state().busy = "Collecting the files".into();
            app.changed();
            match crate::lab::collect::collect(&p, &dir, &app.progress) {
                Ok((q, copied)) => {
                    let path = q.path.clone();
                    app.set_project(q);
                    if let Some(pp) = path {
                        app.remember(&pp);
                    }
                    app.status(&format!("{copied} files collected into the project folder"));
                }
                Err(e) => app.status(&e),
            }
            app.state().busy.clear();
        }
    }
}

fn finish_render(app: &Arc<App>, res: Result<Outcome, String>) {
    match res {
        Ok(o) => {
            let speed = o.audio_seconds / o.wall_seconds.max(1e-3);
            app.status(&format!(
                "Rendered in {:.0} s ({speed:.1}x realtime)",
                o.wall_seconds
            ));
            {
                let mut st = app.state();
                st.outcome = Some(o);
                st.report_sel = 0;
                st.report_scroll = 0;
            }
            // 0.60: kept as a version; the folder opens after DELIVER's RENDER.
            crate::lab::flow_ops::after_render(app);
        }
        Err(e) => app.status(&format!("Render failed: {e}")),
    }
}

fn export_ddp(app: &Arc<App>, dir: &Path, fmt: &str) {
    let img = app.state().ddp.clone();
    let Some(img) = img else { return };
    let n = img.disc.tracks.len();
    for i in 0..n {
        let Ok(pcm) = nirumasterlab_core::ddp::read_track_pcm(&img, i) else {
            continue;
        };
        let (l, r): (Vec<f32>, Vec<f32>) = pcm
            .chunks_exact(2)
            .map(|c| (c[0] as f32 / 32768.0, c[1] as f32 / 32768.0))
            .unzip();
        let t = &img.disc.tracks[i];
        let title = if t.title.is_empty() {
            format!("Track {}", i + 1)
        } else {
            t.title.clone()
        };
        let name = format!(
            "{:02} {}",
            i + 1,
            nirumasterlab_core::render::file_name(&title)
        );
        let res = if fmt == "flac" {
            let to_i = |x: &[f32]| {
                x.iter()
                    .map(|v| (v * 32768.0).round() as i32)
                    .collect::<Vec<i32>>()
            };
            let mut tags = vec![
                ("TITLE".to_string(), title.clone()),
                ("TRACKNUMBER".to_string(), format!("{}", i + 1)),
            ];
            if !t.performer.is_empty() {
                tags.push(("ARTIST".into(), t.performer.clone()));
            }
            if !img.disc.title.is_empty() {
                tags.push(("ALBUM".into(), img.disc.title.clone()));
            }
            if !t.isrc.is_empty() {
                tags.push(("ISRC".into(), t.isrc.clone()));
            }
            let meta = nirumasterlab_core::flac::FlacMeta {
                vendor: format!("NIRUMASTERLAB {}", env!("CARGO_PKG_VERSION")),
                tags,
                picture: None,
            };
            nirumasterlab_core::flac::encode(&[to_i(&l), to_i(&r)], 44_100, 16, &meta).and_then(
                |b| std::fs::write(dir.join(format!("{name}.flac")), b).map_err(|e| e.to_string()),
            )
        } else {
            let meta = nirumasterlab_core::wav::WavMeta {
                title: title.clone(),
                artist: t.performer.clone(),
                album: img.disc.title.clone(),
                isrc: t.isrc.clone(),
                originator: "NIRUMASTERLAB".into(),
                ..Default::default()
            };
            nirumasterlab_core::wav::write_file(
                &dir.join(format!("{name}.wav")),
                44_100,
                &[&l, &r],
                nirumasterlab_core::wav::SampleFormat::Int16,
                &meta,
            )
            .map_err(|e| e.to_string())
        };
        if let Err(e) = res {
            app.status(&e);
            return;
        }
    }
    app.status(&format!("{n} tracks exported as {}", fmt.to_uppercase()));
}

fn codec_check(app: &Arc<App>, i: usize) {
    let p = app.state().project.clone();
    let Ok((l, r, rate)) = compose(&p, i) else {
        app.status("Could not read that track");
        return;
    };
    app.state().busy = "Codec check".into();
    app.changed();
    let (values, tone, offset) = {
        let st = app.state();
        let Some(t) = st.project.tracks.get(i) else {
            return;
        };
        (app.shared.snapshot(), st.project.tone_of(i), t.offset)
    };
    let mut lines = Vec::new();
    let target = values[LOUDNESS] + offset;
    let ceiling =
        nirumasterlab_core::deliver::digital_ceiling(p.deliver.digital_ceiling, values[LOUDNESS]);
    let mut v = values.clone();
    v[CEILING] = ceiling;
    let level = if v[LEVEL_MODE] >= 0.5 {
        Level::Manual
    } else {
        Level::Auto { target }
    };
    let (a, b, _) = offline::render_track(&v, Profile::Master, &tone, &l, &r, rate, level);
    let tp = nirumasterlab_core::truepeak::true_peak_db(&a, &b);
    lines.push(format!("Master: {tp:+.2} dBTP (ceiling {ceiling:.1})"));
    for (codec, name) in [
        (nirumasterlab_core::codec::Codec::Mp3Cbr320, "MP3 320"),
        (nirumasterlab_core::codec::Codec::Mp3V0, "MP3 V0"),
        (nirumasterlab_core::codec::Codec::Aac256, "AAC 256"),
    ] {
        match nirumasterlab_core::codec::roundtrip(&a, &b, rate, codec) {
            Ok((x, y)) => {
                let t = nirumasterlab_core::truepeak::true_peak_db(&x, &y);
                let verdict = if t > 0.0 {
                    "CLIPS"
                } else if t > -0.3 {
                    "close"
                } else {
                    "fine"
                };
                lines.push(format!("{name}: {t:+.2} dBTP after decoding, {verdict}"));
            }
            Err(e) => lines.push(format!("{name}: {e}")),
        }
    }
    let mut st = app.state();
    st.codec_lines = lines;
    st.busy.clear();
}

/// Start the album inserts for playback: pre-chain inserts twice (one per
/// engine), post-chain once; ports to the player, controls kept for the
/// editors. Track instances for editing are kept.
fn live_inserts(app: &Arc<App>) {
    let _ = app.pull_states();
    let (p, rate) = {
        let st = app.state();
        (st.project.clone(), st.out_rate)
    };
    let key = App::album_inserts_key(&p);
    // Stop the old album instances (their ports first, off the audio thread).
    app.ctl.set_ports(None);
    {
        let mut st = app.state();
        st.hosts.retain(|(k, _)| !k.starts_with("album:"));
        st.hosts_for = key;
    }
    let mut ports = crate::lab::player::Ports::default();
    let mut hosts = Vec::new();
    let mut errors = Vec::new();
    for (k, ins) in p.inserts.iter().enumerate() {
        let Some(d) = nirumasterlab_core::inserts::desc(&p, ins) else {
            continue;
        };
        let copies: &[&str] = if ins.post { &["A"] } else { &["A", "B"] };
        for (c, tag) in copies.iter().enumerate() {
            match niruhost::Remote::spawn(&d, rate as f64, nirumasterlab_core::output::MAX_BLOCK) {
                Ok(mut r) => {
                    if let Some(b) = niruhost::state_from_text(&ins.state) {
                        let _ = r.set_state(&b);
                    }
                    r.set_bypass(ins.bypass);
                    if let Some(port) = r.take_port() {
                        if ins.post {
                            ports.post.push(port);
                        } else {
                            if c == 0 {
                                ports.pre_latency += r.latency();
                            }
                            ports.pre[c].push(port);
                        }
                    }
                    hosts.push((format!("album:{k}:{tag}"), r));
                }
                Err(e) => errors.push(format!("{}: {e}", ins.name)),
            }
        }
    }
    let any = !hosts.is_empty();
    app.state().hosts.extend(hosts);
    app.ctl.insert_dead.store(false, Ordering::Relaxed);
    if any {
        app.ctl.set_ports(Some(Box::new(ports)));
    }
    if !errors.is_empty() {
        app.status(&errors.join("; "));
    }
    app.changed();
}

fn show_editor(app: &Arc<App>, track: Option<usize>, k: usize) {
    let key = match track {
        None => format!("album:{k}:A"),
        Some(t) => format!("track:{t}:{k}"),
    };
    let exists = app
        .state()
        .hosts
        .iter()
        .any(|(h, r)| *h == key && r.alive());
    if !exists {
        if track.is_none() {
            live_inserts(app);
        } else if let Some(t) = track {
            let (p, rate) = {
                let st = app.state();
                (st.project.clone(), st.out_rate)
            };
            let Some(ins) = p.tracks.get(t).and_then(|tr| tr.inserts.get(k)).cloned() else {
                return;
            };
            let Some(d) = nirumasterlab_core::inserts::desc(&p, &ins) else {
                return;
            };
            match niruhost::Remote::spawn(&d, rate as f64, 1024) {
                Ok(mut r) => {
                    if let Some(b) = niruhost::state_from_text(&ins.state) {
                        let _ = r.set_state(&b);
                    }
                    let mut st = app.state();
                    st.hosts.retain(|(h, _)| *h != key);
                    st.hosts.push((key.clone(), r));
                }
                Err(e) => {
                    app.status(&format!("{}: {e}", ins.name));
                    return;
                }
            }
        }
    }
    let mut st = app.state();
    if let Some((_, r)) = st.hosts.iter_mut().find(|(h, _)| *h == key) {
        if !r.has_gui() {
            drop(st);
            app.status("This plugin has no editor of its own");
            return;
        }
        if let Err(e) = r.show_editor() {
            drop(st);
            app.status(&e);
        }
    }
}

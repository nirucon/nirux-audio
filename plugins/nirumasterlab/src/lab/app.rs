//! The app's state and its worker: the project, what is known about each
//! track (probe, measurements, automatic levels), the DDP reader, the
//! render, and everything slow (decoding, analysis, level solving,
//! rendering, file I/O) on one worker thread so the window never waits.
//!
//! The editor thread locks `State` for short moments (drawing, clicks)
//! and queues jobs; the worker locks it only to take its input and to
//! put a result.
use crate::lab::player::{Clip, Control};
use niruaudio::shared::{BrowseRequest, Shared};
use nirumasterlab_core::analysis::Analysis;
use nirumasterlab_core::chain::Profile;
use nirumasterlab_core::ddp::DdpImage;
use nirumasterlab_core::decode;
use nirumasterlab_core::offline::{self, Level};
use nirumasterlab_core::params::*;
use nirumasterlab_core::project::{Project, Track};
use nirumasterlab_core::render::{Outcome, Progress};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Text slots (`LabUi::strings`).
pub const SLOT_FILE: usize = 0;
pub const SLOT_TEXT: usize = 1;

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
    OutFolder,
    OpenDdp,
    ExportDdp(&'static str),
    Field(Field),
}

/// An editable text or number field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    AlbumTitle,
    AlbumArtist,
    AlbumGenre,
    AlbumYear,
    AlbumUpc,
    AlbumCopyright,
    AlbumComment,
    TrackTitle,
    TrackArtist,
    TrackComposer,
    TrackIsrc,
    TrackSide,
    TrackIndexes,
    Num(Num),
}

/// Numbers of the selected track (adjusted with the wheel or typed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

impl Num {
    pub const ALL: [Num; 11] = [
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
        }
    }
}

/// What is known about a track.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub probe: Option<decode::Probe>,
    pub error: String,
    /// The mix's loudness and the master's measurements.
    pub mix: Option<Analysis>,
    pub master: Option<Analysis>,
    pub auto_in: f32,
    pub auto_drive: f32,
    /// The parameter generation the master was measured with.
    pub measured_gen: u64,
}

pub struct State {
    pub project: Project,
    pub dirty: bool,
    pub selected: usize,
    pub infos: Vec<Info>,
    /// The track in the player and the reference in the player.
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
    /// The loaded reference's loudness.
    pub ref_loudness: Option<f32>,
}

pub enum Job {
    Probe(usize),
    Load(usize),
    LoadRef(usize),
    Measure(usize),
    Render,
    OpenDdp(PathBuf),
    PlayDdp(usize),
    ExportDdp(PathBuf, &'static str),
    Codec(usize),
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
}

static APP: OnceLock<Arc<App>> = OnceLock::new();

pub fn app() -> Option<&'static Arc<App>> {
    APP.get()
}

impl App {
    pub fn install(
        shared: Arc<Shared>,
        project: Project,
        out_rate: u32,
        device: String,
    ) -> (Arc<App>, Receiver<Job>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let n = project.tracks.len();
        let app = Arc::new(App {
            shared,
            state: Mutex::new(State {
                project,
                dirty: false,
                selected: 0,
                infos: vec![Info::default(); n],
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
            }),
            ctl: Arc::new(Control::new()),
            progress: Arc::new(Progress::default()),
            rendering: AtomicBool::new(false),
            jobs: Mutex::new(tx),
            version: AtomicU64::new(1),
            seen_strings: AtomicU64::new(0),
            quit: AtomicBool::new(false),
        });
        let _ = APP.set(app.clone());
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
            Pending::Field(f) => self.apply_field(f, &text),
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
            Pending::OpenProject => match Project::load(&path) {
                Ok(p) => self.set_project(p),
                Err(e) => self.status(&e),
            },
            Pending::SaveFolder => {
                let title = self.state().project.album.title.clone();
                let name = if title.trim().is_empty() {
                    "Album".to_string()
                } else {
                    title
                };
                self.ask(Pending::SaveName(path), "PROJECT NAME:", &name);
            }
            Pending::Cover => {
                let mut st = self.state();
                st.project.album.cover = path.to_string_lossy().to_string();
                st.dirty = true;
            }
            Pending::OutFolder => {
                let mut st = self.state();
                st.project.deliver.folder = path.to_string_lossy().to_string();
                st.dirty = true;
            }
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
            _ => {}
        }
    }

    fn apply_field(&self, f: Field, text: &str) {
        let v = if text.trim() == "-" { "" } else { text.trim() };
        let mut st = self.state();
        let sel = st.selected;
        let a = &mut st.project.album;
        match f {
            Field::AlbumTitle => a.title = v.into(),
            Field::AlbumArtist => a.artist = v.into(),
            Field::AlbumGenre => a.genre = v.into(),
            Field::AlbumYear => a.year = v.into(),
            Field::AlbumUpc => a.upc = nirumasterlab_core::cd::normalize_upc(v),
            Field::AlbumCopyright => a.copyright = v.into(),
            Field::AlbumComment => a.comment = v.into(),
            _ => {
                let Some(t) = st.project.tracks.get_mut(sel) else {
                    return;
                };
                match f {
                    Field::TrackTitle => t.title = v.into(),
                    Field::TrackArtist => t.artist = v.into(),
                    Field::TrackComposer => t.composer = v.into(),
                    Field::TrackIsrc => t.isrc = nirumasterlab_core::cd::normalize_isrc(v),
                    Field::TrackSide => t.side = v.to_uppercase(),
                    Field::TrackIndexes => {
                        t.indexes = v
                            .split([',', ' '])
                            .filter_map(|x| x.trim().parse::<f64>().ok())
                            .filter(|x| *x > 0.0)
                            .collect();
                    }
                    Field::Num(n) => {
                        if let Some(x) = parse_number(v) {
                            n.set(t, x);
                        }
                    }
                    _ => {}
                }
            }
        }
        st.dirty = true;
        drop(st);
        self.push_tone();
    }

    pub fn add_tracks(&self, files: Vec<PathBuf>) {
        let first_new = {
            let mut st = self.state();
            let first = st.project.tracks.len();
            for f in files {
                let title = f
                    .file_stem()
                    .map(|s| clean_title(&s.to_string_lossy()))
                    .unwrap_or_default();
                let gap = if first == 0 && st.project.tracks.is_empty() {
                    0.0
                } else {
                    2.0
                };
                st.project.tracks.push(Track {
                    file: f.to_string_lossy().to_string(),
                    title,
                    gap,
                    ..Default::default()
                });
                st.infos.push(Info::default());
            }
            st.dirty = true;
            first
        };
        let n = self.state().project.tracks.len();
        for i in first_new..n {
            self.job(Job::Probe(i));
        }
        if self.state().loaded.is_none() && n > first_new {
            self.select(first_new);
        }
        self.changed();
    }

    pub fn set_project(&self, p: Project) {
        self.ctl.playing.store(false, Ordering::Relaxed);
        let n = p.tracks.len();
        // The album chain goes to the parameters.
        let name = p.preset.clone();
        self.shared.apply(&p.master, &name, false);
        {
            let mut st = self.state();
            st.project = p;
            st.dirty = false;
            st.infos = vec![Info::default(); n];
            st.selected = 0;
            st.loaded = None;
            st.loaded_ref = None;
            st.outcome = None;
        }
        self.ctl.set_track(None);
        self.ctl.set_reference(None);
        for i in 0..n {
            self.job(Job::Probe(i));
        }
        if n > 0 {
            self.select(0);
        }
        let refs = self.state().project.references.len();
        if refs > 0 {
            self.job(Job::LoadRef(0));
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
        self.job(Job::Load(i));
        self.changed();
    }

    /// The selected track's chain to the player.
    pub fn push_tone(&self) {
        let st = self.state();
        if let Some(t) = st.project.tracks.get(st.selected) {
            self.ctl.tone[0].set(t.trim);
            self.ctl.tone[1].set(t.tilt);
            self.ctl.tone[2].set(t.low);
            self.ctl.tone[3].set(t.air);
        }
    }

    /// The project with the current master settings.
    pub fn project_now(&self) -> Project {
        let mut p = self.state().project.clone();
        p.master = self.shared.snapshot();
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
                drop(st);
                self.status("Project saved");
            }
            Err(e) => self.status(&e),
        }
        self.changed();
    }

    /// Where the app keeps a project that was never saved.
    pub fn autosave_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
        Some(base.join("nirux-audio/nirumasterlab/autosave.nmlab"))
    }

    pub fn move_track(&self, from: usize, to: usize) {
        let mut st = self.state();
        let n = st.project.tracks.len();
        if from >= n || to >= n || from == to {
            return;
        }
        let t = st.project.tracks.remove(from);
        st.project.tracks.insert(to, t);
        let info = st.infos.remove(from);
        st.infos.insert(to, info);
        if st.loaded == Some(from) {
            st.loaded = Some(to);
        } else if let Some(l) = st.loaded {
            if from < l && to >= l {
                st.loaded = Some(l - 1);
            } else if from > l && to <= l {
                st.loaded = Some(l + 1);
            }
        }
        st.selected = to;
        st.dirty = true;
        drop(st);
        self.changed();
    }

    pub fn remove_track(&self, i: usize) {
        let mut st = self.state();
        if i >= st.project.tracks.len() {
            return;
        }
        st.project.tracks.remove(i);
        st.infos.remove(i);
        if st.loaded == Some(i) {
            st.loaded = None;
            self.ctl.playing.store(false, Ordering::Relaxed);
            self.ctl.set_track(None);
        } else if let Some(l) = st.loaded {
            if l > i {
                st.loaded = Some(l - 1);
            }
        }
        st.selected = st.selected.min(st.project.tracks.len().saturating_sub(1));
        st.dirty = true;
        let sel = st.selected;
        let has = !st.project.tracks.is_empty();
        drop(st);
        if has {
            self.select(sel);
        }
        self.changed();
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

/// "2.5", "-3 dB", "1:30" (minutes and seconds).
pub fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim().to_lowercase();
    let t = t
        .trim_end_matches("db")
        .trim_end_matches("lu")
        .trim_end_matches('s')
        .trim();
    if let Some((m, sec)) = t.split_once(':') {
        let m: f64 = m.trim().parse().ok()?;
        let s: f64 = sec.trim().parse().ok()?;
        return Some(m * 60.0 + s);
    }
    t.parse().ok()
}

// ---------------------------------------------------------------- worker

fn load_audio(path: &Path, start: f64, end: f64) -> Result<(Vec<f32>, Vec<f32>, u32), String> {
    let d = decode::decode_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let rate = d.rate;
    let mut ch = d.channels;
    if ch.len() == 1 {
        let c = ch[0].clone();
        ch.push(c);
    }
    let r = ch.pop().unwrap_or_default();
    let l = ch.pop().unwrap_or_default();
    let n = l.len();
    let a = ((start * rate as f64) as usize).min(n);
    let b = if end > 0.0 {
        ((end * rate as f64) as usize).clamp(a, n)
    } else {
        n
    };
    Ok((l[a..b].to_vec(), r[a..b].to_vec(), rate))
}

fn to_rate(l: Vec<f32>, r: Vec<f32>, from: u32, to: u32) -> (Vec<f32>, Vec<f32>) {
    if from == to {
        (l, r)
    } else {
        nirumasterlab_core::src::convert_stereo(&l, &r, from, to)
    }
}

/// Measure track `i` through the master as it is set now: the automatic
/// levels (for playback) and the master's analysis.
fn measure(app: &App, i: usize, l: &[f32], r: &[f32], rate: u32) {
    let (values, tone, offset, gen) = {
        let st = app.state();
        let Some(t) = st.project.tracks.get(i) else {
            return;
        };
        let mut v = app.shared.snapshot();
        v[PREVIEW] = 0.0;
        (v, t.tone(), t.offset, app.shared.generation())
    };
    let target = values[LOUDNESS] + offset;
    let level = if values[LEVEL_MODE] >= 0.5 {
        Level::Manual
    } else {
        Level::Auto { target }
    };
    let (a, b, info) = offline::render_track(&values, Profile::Master, &tone, l, r, rate, level);
    let an = nirumasterlab_core::analysis::analyze(&a, &b, rate);
    let mut st = app.state();
    if let Some(inf) = st.infos.get_mut(i) {
        inf.auto_in = info.auto_in;
        inf.auto_drive = info.drive - values[DRIVE];
        inf.master = Some(an);
        inf.measured_gen = gen;
    }
    if st.loaded == Some(i) {
        app.ctl.auto_in.set(info.auto_in);
        app.ctl.auto_drive.set(info.drive - values[DRIVE]);
        app.ctl.auto_target.set(values[LOUDNESS]);
        app.ctl.auto_gen.fetch_add(1, Ordering::Release);
    }
    drop(st);
    app.update_ref_gain();
    app.changed();
}

impl App {
    /// The reference plays at the loaded master's loudness.
    pub fn update_ref_gain(&self) {
        let st = self.state();
        let master = st
            .loaded
            .and_then(|i| st.infos.get(i))
            .and_then(|i| i.master.as_ref())
            .map(|a| a.integrated);
        let r = st.loaded_ref.and_then(|_| st.ref_lufs());
        if let (Some(m), Some(r)) = (master, r) {
            self.ctl.ref_gain.set((m - r).clamp(-30.0, 30.0));
        }
    }
}

impl State {
    pub fn ref_lufs(&self) -> Option<f32> {
        self.ref_loudness
    }
}

/// The worker loop: runs until the app quits.
pub fn worker(app: Arc<App>, rx: Receiver<Job>) {
    let mut cache: Option<(usize, Vec<f32>, Vec<f32>, u32)> = None;
    let mut last_gen = app.shared.generation();
    let mut gen_since = Instant::now();
    loop {
        if app.quit.load(Ordering::Relaxed) {
            break;
        }
        // Clips the audio thread let go of are freed here.
        if let Ok(mut t) = app.ctl.trash.lock() {
            t.clear();
        }
        app.poll_strings();
        // Settings changed: measure the loaded track again once they rest.
        let g = app.shared.generation();
        if g != last_gen {
            last_gen = g;
            gen_since = Instant::now();
        } else if gen_since.elapsed() > Duration::from_millis(700) {
            let todo = {
                let st = app.state();
                st.loaded.filter(|&i| {
                    st.infos
                        .get(i)
                        .is_some_and(|inf| inf.master.is_some() && inf.measured_gen != g)
                })
            };
            if let (Some(i), Some((ci, l, r, rate))) = (todo, &cache) {
                if *ci == i && !app.rendering.load(Ordering::Relaxed) {
                    app.state().busy = "Measuring the master".into();
                    app.changed();
                    measure(&app, i, l, r, *rate);
                    app.state().busy.clear();
                }
            }
            gen_since = Instant::now();
        }
        let job = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(j) => j,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        run_job(&app, job, &mut cache);
        app.changed();
    }
}

fn run_job(app: &Arc<App>, job: Job, cache: &mut Option<(usize, Vec<f32>, Vec<f32>, u32)>) {
    match job {
        Job::Probe(i) => {
            let path = app.state().project.track_path(i);
            let res = decode::probe(&path);
            let mut st = app.state();
            if let Some(inf) = st.infos.get_mut(i) {
                match res {
                    Ok(p) => {
                        inf.probe = Some(p);
                        inf.error.clear();
                    }
                    Err(e) => inf.error = e,
                }
            }
            drop(st);
            app.job(Job::Measure(i));
        }
        Job::Measure(i) => {
            // The mix's own measurements (the album overview).
            let (path, start, end) = {
                let st = app.state();
                let Some(t) = st.project.tracks.get(i) else {
                    return;
                };
                if st.infos.get(i).is_some_and(|x| x.mix.is_some()) {
                    return;
                }
                (st.project.track_path(i), t.start, t.end)
            };
            app.state().busy = format!("Measuring track {}", i + 1);
            app.changed();
            if let Ok((l, r, rate)) = load_audio(&path, start, end) {
                let an = nirumasterlab_core::analysis::analyze(&l, &r, rate);
                if let Some(inf) = app.state().infos.get_mut(i) {
                    inf.mix = Some(an);
                }
                measure(app, i, &l, &r, rate);
            }
            app.state().busy.clear();
        }
        Job::Load(i) => {
            let (path, start, end, out_rate) = {
                let st = app.state();
                let Some(t) = st.project.tracks.get(i) else {
                    return;
                };
                (st.project.track_path(i), t.start, t.end, st.out_rate)
            };
            app.state().busy = format!("Loading track {}", i + 1);
            app.changed();
            match load_audio(&path, start, end) {
                Ok((l, r, rate)) => {
                    let (pl, pr) = to_rate(l.clone(), r.clone(), rate, out_rate);
                    {
                        let mut st = app.state();
                        st.loaded = Some(i);
                    }
                    app.ctl.set_track(Some(Arc::new(Clip { l: pl, r: pr })));
                    // Known levels at once, then measure again.
                    let known = app.state().infos.get(i).map(|x| (x.auto_in, x.auto_drive));
                    if let Some((ai, ad)) = known {
                        app.ctl.auto_in.set(ai);
                        app.ctl.auto_drive.set(ad);
                        app.ctl.auto_target.set(app.shared.get(LOUDNESS));
                        app.ctl.auto_gen.fetch_add(1, Ordering::Release);
                    }
                    if app.state().infos.get(i).is_some_and(|x| x.mix.is_none()) {
                        let an = nirumasterlab_core::analysis::analyze(&l, &r, rate);
                        if let Some(inf) = app.state().infos.get_mut(i) {
                            inf.mix = Some(an);
                        }
                    }
                    measure(app, i, &l, &r, rate);
                    *cache = Some((i, l, r, rate));
                }
                Err(e) => {
                    if let Some(inf) = app.state().infos.get_mut(i) {
                        inf.error = e.clone();
                    }
                    app.status(&e);
                }
            }
            app.state().busy.clear();
        }
        Job::LoadRef(i) => {
            let (path, out_rate) = {
                let st = app.state();
                let Some(p) = st.project.references.get(i) else {
                    return;
                };
                (st.project.resolve(p), st.out_rate)
            };
            match load_audio(&path, 0.0, 0.0) {
                Ok((l, r, rate)) => {
                    let lufs = offline::integrated(&l, &r, rate);
                    let (pl, pr) = to_rate(l, r, rate, out_rate);
                    app.ctl.set_reference(Some(Arc::new(Clip { l: pl, r: pr })));
                    let mut st = app.state();
                    st.loaded_ref = Some(i);
                    st.ref_loudness = Some(lufs);
                    drop(st);
                    app.update_ref_gain();
                }
                Err(e) => app.status(&e),
            }
        }
        Job::Render => {
            let p = app.project_now();
            app.rendering.store(true, Ordering::Relaxed);
            app.progress.cancel.store(false, Ordering::Relaxed);
            app.progress.set(0.0, "Starting");
            let res = nirumasterlab_core::render::render(&p, &app.progress);
            app.rendering.store(false, Ordering::Relaxed);
            match res {
                Ok(o) => {
                    let speed = o.audio_seconds / o.wall_seconds.max(1e-3);
                    app.status(&format!(
                        "Rendered in {:.0} s ({speed:.1}x realtime)",
                        o.wall_seconds
                    ));
                    let mut st = app.state();
                    st.outcome = Some(o);
                    st.report_sel = 0;
                    st.report_scroll = 0;
                }
                Err(e) => app.status(&format!("Render failed: {e}")),
            }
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
                        app.ctl.seek.store(0, Ordering::Relaxed);
                        app.ctl.playing.store(true, Ordering::Relaxed);
                        app.state().loaded_ref = None;
                    }
                    Err(e) => app.status(&e),
                }
            }
        }
        Job::ExportDdp(dir, fmt) => {
            let img = app.state().ddp.clone();
            if let Some(img) = img {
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
                        nirumasterlab_core::flac::encode(&[to_i(&l), to_i(&r)], 44_100, 16, &meta)
                            .and_then(|b| {
                                std::fs::write(dir.join(format!("{name}.flac")), b)
                                    .map_err(|e| e.to_string())
                            })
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
        }
        Job::Codec(i) => {
            let Some((ci, l, r, rate)) = cache.as_ref().filter(|c| c.0 == i) else {
                app.status("Select the track first");
                return;
            };
            let _ = ci;
            app.state().busy = "Codec check".into();
            app.changed();
            let (values, tone, offset) = {
                let st = app.state();
                let Some(t) = st.project.tracks.get(i) else {
                    return;
                };
                (app.shared.snapshot(), t.tone(), t.offset)
            };
            let mut lines = Vec::new();
            let target = values[LOUDNESS] + offset;
            let ceiling = nirumasterlab_core::deliver::digital_ceiling(
                app.state().project.deliver.digital_ceiling,
                values[LOUDNESS],
            );
            let mut v = values.clone();
            v[CEILING] = ceiling;
            let level = if v[LEVEL_MODE] >= 0.5 {
                Level::Manual
            } else {
                Level::Auto { target }
            };
            let (a, b, _) = offline::render_track(&v, Profile::Master, &tone, l, r, *rate, level);
            let tp = nirumasterlab_core::truepeak::true_peak_db(&a, &b);
            lines.push(format!("Master: {tp:+.2} dBTP (ceiling {ceiling:.1})"));
            for (codec, name) in [
                (nirumasterlab_core::codec::Codec::Mp3Cbr320, "MP3 320"),
                (nirumasterlab_core::codec::Codec::Mp3V0, "MP3 V0"),
                (nirumasterlab_core::codec::Codec::Aac256, "AAC 256"),
            ] {
                match nirumasterlab_core::codec::roundtrip(&a, &b, *rate, codec) {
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
    }
}

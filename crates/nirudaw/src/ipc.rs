//! The engine <-> UI protocol: a 4-byte little-endian length and a JSON
//! object per message, over the Unix socket
//! `$XDG_RUNTIME_DIR/nirudaw/engine.sock`. See docs/NIRUDAW-DESIGN.md, 2.
use crate::model::Project;
use crate::ops::Op;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::PathBuf;

/// Messages larger than this are refused (a project with its notes is
/// far smaller).
pub const MAX_MESSAGE: usize = 256 << 20;
/// 1.19 cpu: the heaviest plugins the CPU popover names.
pub const HEAVY_FX: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportCmd {
    Play,
    Stop,
    /// Play when stopped, stop when playing.
    Toggle,
    /// Start recording at the play position (count-in first).
    Record,
    /// Stop recording, keep playing.
    StopRecord,
    /// Stop recording and throw the take away, then record again from
    /// where it started (REAPER's E while recording).
    Retake,
    /// Keep the take and record again from where it started, a new take
    /// on top (REAPER's Shift+E).
    KeepAndRecord,
    /// REAPER's E: record when nothing records, else `Retake`.
    RecordOrRetake,
    Locate {
        beat: f64,
    },
    Start,
    End,
    /// Move the play position by bars (or seconds in free time).
    Nudge {
        by: f64,
    },
    // 1.5.0 recmode
    /// REHEARSE: play the punch pass (pre-roll to post-roll) with the
    /// tape monitoring switching at the punch, recording nothing.
    Rehearse,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveCmd {
    /// The Live view is showing (parts hold and change by their rules).
    Mode {
        on: bool,
    },
    /// Go to part `index`.
    Go {
        index: usize,
    },
    Next,
    Prev,
    /// Turn the current part's hold on or off.
    Hold,
    /// Live recording (every track and the master) on or off.
    Record {
        on: bool,
    },
}

// 1.9.0 hw
/// What a hardware insert is asked to do (`ToEngine::Hw`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "c", rename_all = "snake_case")]
pub enum HwCmd {
    /// Send `FromEngine::Hw` now.
    Get,
    /// Measure the insert's round trip.
    Ping { slot: u32 },
    /// The safety muted it: play again.
    Rearm { slot: u32 },
    /// Render the track through the insert in real time to a new audio
    /// track, then bypass the insert (the hardware is free).
    Print { slot: u32 },
    /// Stop the real-time render that runs (export, print, freeze).
    Cancel,
    /// CAPTURE: play the NAM training signal through the insert, record
    /// the return lined up, write `~/Music/NIRUDAW/captures/<name>/`.
    Capture { slot: u32, name: String },
}

/// A hardware insert as the engine runs it (`FromEngine::Hw`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HwInfo {
    pub slot: u32,
    /// The track (0: the master).
    pub track: u32,
    /// It plays (the device has its channels, not bypassed).
    pub on: bool,
    /// Why it is off (the device lacks a channel ...), empty when on or
    /// bypassed.
    #[serde(default)]
    pub why: String,
    /// The latency it reports to the delay compensation (frames).
    pub latency: u32,
    /// Its PING is for this device, rate and buffer.
    pub pinged: bool,
    /// It was pinged, on another device, rate or buffer.
    pub stale: bool,
    pub pinging: bool,
    /// The safety muted it: why.
    #[serde(default)]
    pub muted: String,
    /// The send's and the return's peaks lately (dBFS).
    pub send_db: f32,
    pub ret_db: f32,
}

/// The hardware inserts and what runs in real time (`FromEngine::Hw`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HwState {
    pub inserts: Vec<HwInfo>,
    /// The device's rate (the latencies' frames).
    pub rate: u32,
    /// A real-time render runs: what ("Export", "Print"), done 0..1.
    #[serde(default)]
    pub live: Option<(String, f32)>,
    /// CAPTURE runs: its step and how far (0..1); its last result line.
    #[serde(default)]
    pub capture: Option<(String, f32)>,
    #[serde(default)]
    pub capture_done: String,
}

/// The setlist (Live): songs in order, the next one made ready while
/// the current one plays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "c", rename_all = "snake_case")]
pub enum SetlistCmd {
    /// Send `FromEngine::Setlist` (and nothing else).
    Get,
    /// Add a project folder at the end.
    Add {
        dir: PathBuf,
    },
    Remove {
        index: usize,
    },
    /// Move song `from` to place `to`.
    Move {
        from: usize,
        to: usize,
    },
    /// Open song `index` (instant when it was made ready).
    Go {
        index: usize,
    },
    Next,
    Prev,
    /// Add every song of the project in `dir` (`model::Song`), one entry
    /// each.
    AddSongs {
        dir: PathBuf,
    },
    /// Jump to song `index` of the open project (instant).
    Song {
        index: usize,
    },
}

/// One song of the setlist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SongInfo {
    pub name: String,
    pub dir: PathBuf,
    /// The folder or its project is gone.
    #[serde(default)]
    pub missing: bool,
}

/// The setlist as the views show it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SetlistInfo {
    pub songs: Vec<SongInfo>,
    /// The song open now (the open project is in the list).
    pub current: Option<usize>,
    /// The song made ready (a change to it is instant).
    pub ready: Option<usize>,
    /// The song being made ready.
    pub loading: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportWhat {
    Mix,
    /// The loop range (or the selected part, given as `range`).
    Region,
    Stems,
    /// One file per song of the project (`model::Song`), numbered and
    /// tagged as an album (docs/NIRUDAW.md, "Songs").
    Album,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Wav24,
    Wav32f,
    Flac24,
    /// MP3 320 kbps CBR (system libmp3lame, `crate::mp3`).
    Mp3Cbr320,
    /// MP3 VBR V0.
    Mp3V0,
    // 1.11.0 export
    /// WAV 16-bit, TPDF dithered (noise shaped with `ExportSpec::shaped`).
    Wav16,
    /// FLAC 16-bit, dithered as WAV 16.
    Flac16,
}

impl ExportFormat {
    pub fn is_mp3(self) -> bool {
        matches!(self, ExportFormat::Mp3Cbr320 | ExportFormat::Mp3V0)
    }

    /// 1.11.0 export: the file name extension.
    pub fn ext(self) -> &'static str {
        match self {
            ExportFormat::Flac24 | ExportFormat::Flac16 => "flac",
            ExportFormat::Mp3Cbr320 | ExportFormat::Mp3V0 => "mp3",
            _ => "wav",
        }
    }

    /// 1.11.0 export: 16-bit (dithered to 16 bits).
    pub fn is_16(self) -> bool {
        matches!(self, ExportFormat::Wav16 | ExportFormat::Flac16)
    }
}

// 1.11.0 export
/// QUICK MASTER bundles: several files for one purpose in one folder,
/// in one click (docs/NIRUDAW.md, Export).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bundle {
    /// WAV 24 (or FLAC 24 when FLAC is chosen) at the project rate, and
    /// MP3 320, in folders of their own.
    Bandcamp,
    /// WAV 16-bit 44.1 kHz dithered, -14 LUFS, -1 dBTP, songs leveled.
    Streaming,
    /// WAV 16-bit 44.1 kHz with the album's gaps (2 s when none is set).
    Cd,
    /// MP3 320 (1.19: shown as MP3 320, at the genre level when one is
    /// chosen; "demo" still parses).
    Demo,
    // 1.19 export
    /// VINYL pre-master: WAV 24, about 1.75 LU under the digital level,
    /// the bass in mono below about 150 Hz, the highs and sibilance
    /// tamed; songs on sides (one file per side) with length warnings.
    Vinyl,
    /// TAPE master: WAV 24, about 2.5 LU under the digital level, a
    /// gentle top, songs on sides A and B, a mono check.
    Tape,
    /// ALL: every deliverable above in one folder (`Bundle::EVERY`).
    All,
}

impl Bundle {
    pub const ALL: [Bundle; 7] = [
        Bundle::Bandcamp,
        Bundle::Streaming,
        Bundle::Demo,
        Bundle::Cd,
        Bundle::Vinyl,
        Bundle::Tape,
        Bundle::All,
    ];

    /// 1.19 export: what ALL writes, in order.
    pub const EVERY: [Bundle; 6] = [
        Bundle::Bandcamp,
        Bundle::Streaming,
        Bundle::Demo,
        Bundle::Cd,
        Bundle::Vinyl,
        Bundle::Tape,
    ];

    /// The button and folder name.
    pub fn name(self) -> &'static str {
        match self {
            Bundle::Bandcamp => "BANDCAMP",
            Bundle::Streaming => "STREAMING",
            Bundle::Cd => "CD",
            Bundle::Demo => "MP3 320",
            Bundle::Vinyl => "VINYL",
            Bundle::Tape => "TAPE",
            Bundle::All => "ALL",
        }
    }

    /// The folder name (no spaces).
    pub fn folder(self) -> &'static str {
        match self {
            Bundle::Demo => "mp3-320",
            b => match b.name() {
                "BANDCAMP" => "bandcamp",
                "STREAMING" => "streaming",
                "CD" => "cd",
                "VINYL" => "vinyl",
                "TAPE" => "tape",
                _ => "all",
            },
        }
    }

    /// Whether it writes an MP3 (needs libmp3lame).
    pub fn needs_mp3(self) -> bool {
        matches!(self, Bundle::Bandcamp | Bundle::Demo | Bundle::All)
    }

    pub fn parse(s: &str) -> Option<Bundle> {
        let t = s.trim().to_ascii_lowercase().replace(['-', '_'], " ");
        match t.as_str() {
            "demo" | "mp3" | "mp3 320" | "mp3320" => return Some(Bundle::Demo),
            "all" | "everything" => return Some(Bundle::All),
            _ => {}
        }
        Bundle::ALL
            .into_iter()
            .find(|b| b.name().eq_ignore_ascii_case(&t))
    }
}

// 1.19 export
/// SIDES: the record or tape the songs are put on (`release::side_limits`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Medium {
    /// 12 inch at 33 1/3 rpm (about 18 to 22 minutes a side).
    #[default]
    Lp12,
    /// 12 inch at 45 rpm (about 12 to 15 minutes).
    Lp12At45,
    /// 10 inch at 33 1/3 rpm (about 12 to 15 minutes).
    Lp10,
    /// 7 inch at 45 rpm (about 5 to 6 minutes).
    Single7,
    /// Cassette C46 (23 minutes a side).
    C46,
    /// Cassette C60 (30 minutes a side).
    C60,
    /// Cassette C90 (45 minutes a side).
    C90,
}

impl Medium {
    pub const ALL: [Medium; 7] = [
        Medium::Lp12,
        Medium::Lp12At45,
        Medium::Lp10,
        Medium::Single7,
        Medium::C46,
        Medium::C60,
        Medium::C90,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Medium::Lp12 => "12\" 33",
            Medium::Lp12At45 => "12\" 45",
            Medium::Lp10 => "10\" 33",
            Medium::Single7 => "7\" 45",
            Medium::C46 => "C46",
            Medium::C60 => "C60",
            Medium::C90 => "C90",
        }
    }

    pub fn is_tape(self) -> bool {
        matches!(self, Medium::C46 | Medium::C60 | Medium::C90)
    }

    /// `12-33`, `12-45`, `10-33`, `7-45`, `c46`, `c60`, `c90`.
    pub fn parse(s: &str) -> Option<Medium> {
        match s
            .trim()
            .to_ascii_lowercase()
            .replace(['"', ' ', '_', '/'], "-")
            .as_str()
        {
            "12-33" | "12" | "lp" | "12in" => Some(Medium::Lp12),
            "12-45" => Some(Medium::Lp12At45),
            "10-33" | "10" => Some(Medium::Lp10),
            "7-45" | "7" | "single" => Some(Medium::Single7),
            "c46" => Some(Medium::C46),
            "c60" | "tape" => Some(Medium::C60),
            "c90" => Some(Medium::C90),
            _ => None,
        }
    }
}

/// 1.11.0 export: RELEASE CHECK, one file's numbers (before export: what
/// the file will be; after: what was written, before encoding).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileCheck {
    /// The file name (without the folder).
    pub name: String,
    pub seconds: f64,
    /// Integrated loudness (LUFS, BS.1770).
    pub lufs: f32,
    /// The highest true peak (dBTP).
    pub true_peak: f32,
    /// Loudness range (LU, EBU Tech 3342).
    pub lra: f32,
    /// Peak to loudness ratio (true peak minus integrated loudness, dB).
    pub plr: f32,
    /// Samples at or over full scale (0 dBFS).
    pub clipped: u64,
    /// The most the final limiter took off (dB; LEVEL SONGS), 0: none.
    #[serde(default)]
    pub limited_db: f32,
    /// Plain warnings for this file.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// 1.11.0 export: RELEASE CHECK of an export (or of what it would write).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReleaseCheck {
    pub files: Vec<FileCheck>,
    /// Warnings about the files together ("the songs differ by 5 LU").
    #[serde(default)]
    pub warnings: Vec<String>,
    /// The files were written (else a check before export).
    #[serde(default)]
    pub written: bool,
    /// Every file written (all formats of a bundle), for NIRUMASTERLAB.
    #[serde(default)]
    pub paths: Vec<PathBuf>,
    // 1.19 export
    /// How the streaming services play it ("Spotify turns this down by
    /// 4.2 dB."), for the album (or the one file).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
    /// The dynamics left, in a line ("Dynamics left: PLR 9.1 dB, LRA 6.2
    /// LU"); empty: nothing measured.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dynamics: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportSpec {
    pub what: ExportWhat,
    pub format: ExportFormat,
    /// Beats (start, end); None: the whole project.
    #[serde(default)]
    pub range: Option<(f64, f64)>,
    /// Integrated loudness target (LUFS); None: as it is.
    #[serde(default)]
    pub normalize: Option<f32>,
    /// Let reverbs and delays ring out after the end.
    #[serde(default = "yes")]
    pub tail: bool,
    /// Where to write (default: the project's export/ folder).
    #[serde(default)]
    pub dir: Option<PathBuf>,
    /// The artist in an MP3's tag (None: the one remembered in
    /// settings.json; given, it is remembered).
    #[serde(default)]
    pub artist: Option<String>,
    /// EXPORT ALBUM: seconds of silence after each song but the last.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gap: f32,
    // 1.11.0 export
    /// SONGS: these songs (indices into `Project::songs`), one file each
    /// in an album folder; empty with `what` Album: every song.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub songs: Vec<usize>,
    /// PARTS: these parts (indices into `Project::parts`), one file each
    /// ("01 Verse.wav") in a parts folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<usize>,
    /// TAIL fixed: this many seconds after the end (with `tail`); None:
    /// AUTO (until the mix is silent, at most 30 s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail_secs: Option<f32>,
    /// The files' sample rate (44100, 48000); None: the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<u32>,
    /// 16-bit formats: noise shaped dither (else plain TPDF).
    #[serde(default, skip_serializing_if = "is_false")]
    pub shaped: bool,
    /// LEVEL SONGS: every file reaches the loudness target (or, AS
    /// MIXED, the songs' average) through a final true-peak limiter at
    /// the ceiling, instead of a gain that stops at the ceiling.
    #[serde(default, skip_serializing_if = "is_false")]
    pub level: bool,
    /// The true peak ceiling (dBTP); None: -1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<f32>,
    /// A QUICK MASTER bundle (several formats in one folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<Bundle>,
    // 1.17 mix
    /// MIX VERSIONS: these stored versions (slots, 0 is A), each rendered
    /// as its own file named after it; empty: the mix as it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<u8>,
    // 1.19 export
    /// PICKED TRACKS: one submix of these tracks (soloed in place, as
    /// `sound` says: through the master unless told otherwise).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picked: Vec<u32>,
    /// EACH CLIP: each of these clips as its own file (through its track
    /// as `sound` says: with its effects unless told otherwise).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub each_clip: Vec<u32>,
    /// How PICKED TRACKS and EACH CLIP sound (None: MASTER for picked
    /// tracks, WITH FX for clips).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<TrackSound>,
    /// STEMS: only these tracks (empty: every one).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<u32>,
    /// BUS STEMS: the stems of the busses and returns only.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bus_stems: bool,
    /// STEMS through the master chain (its effects and fader) instead of
    /// before it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stems_master: bool,
    /// MARKERS: one file per span between markers (`release::marker_spans`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub markers: bool,
    /// SIDES: the songs on the sides of this record or tape, one file per
    /// side (and the VINYL and TAPE bundles' sides).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sides: Option<Medium>,
    /// SONGS: also the album as one continuous file with a CUE sheet.
    #[serde(default, skip_serializing_if = "is_false")]
    pub album_file: bool,
}

impl Default for ExportSpec {
    /// The mix of the whole project as WAV 24 with its tail, as it is.
    fn default() -> Self {
        ExportSpec {
            what: ExportWhat::Mix,
            format: ExportFormat::Wav24,
            range: None,
            normalize: None,
            tail: true,
            dir: None,
            artist: None,
            gap: 0.0,
            songs: Vec::new(),
            parts: Vec::new(),
            tail_secs: None,
            rate: None,
            shaped: false,
            level: false,
            ceiling: None,
            bundle: None,
            versions: Vec::new(),
            picked: Vec::new(),
            each_clip: Vec::new(),
            sound: None,
            only: Vec::new(),
            bus_stems: false,
            stems_master: false,
            markers: false,
            sides: None,
            album_file: false,
        }
    }
}

fn is_zero(x: &f32) -> bool {
    *x == 0.0
}

/// How a track export sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSound {
    /// The track's plugins, fader and pan (no sends, no master).
    #[default]
    Fx,
    /// The clips through the instrument only: no effects, unity fader.
    Dry,
    /// Soloed in place: its sends and busses and the master chain.
    Master,
}

/// The time a track export covers (the engine resolves it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackRange {
    /// From the start to the end of the project.
    #[default]
    Song,
    /// The loop range.
    Loop,
    /// The part at the play position (else the first part).
    Part,
    /// The span of `TrackJob::clips`.
    Clips,
}

/// What `ToEngine::ExportTracks` writes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackJob {
    pub tracks: Vec<u32>,
    #[serde(default)]
    pub sound: TrackSound,
    #[serde(default)]
    pub range: TrackRange,
    /// Only these clips of the track play (EXPORT CLIP); empty: all.
    #[serde(default)]
    pub clips: Vec<u32>,
}

fn yes() -> bool {
    true
}

// 1.5.0 loop
/// What the loopback test page asks (`ToEngine::Loopback`). Channels are
/// device channels, 0-based.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopbackCmd {
    /// Only the state (the stored round trip, the last report).
    Info,
    /// Run the whole test: the device is handed to the test for about
    /// half a minute and opened again after it.
    Run {
        out: u32,
        input: u32,
        /// A second cable for the group check (output, input).
        #[serde(default)]
        second: Option<(u32, u32)>,
    },
    /// Store this round trip as the device's (recordings move by it).
    UseLatency { frames: u32 },
}

/// An audio device the engine can open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// The profile key: a JACK client name of physical ports, an ALSA PCM
    /// name, or "null".
    pub id: String,
    pub name: String,
    /// "jack", "alsa" or "null".
    pub backend: String,
    pub inputs: u32,
    pub outputs: u32,
    #[serde(default)]
    pub bluetooth: bool,
    // 1.6.4 devices
    /// The device in use only: where its inputs come from (another
    /// device's id; None: its own). `inputs` then counts those.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_device: Option<String>,
}

/// How to open a device (the profile fills in what is not given).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceChoice {
    pub id: String,
    #[serde(default)]
    pub rate: Option<u32>,
    #[serde(default)]
    pub buffer: Option<u32>,
    // 1.6.4 devices
    /// The INPUT DEVICE: None keeps the profile's, Some("") takes the
    /// inputs of the device itself, Some(id) another device's (JACK).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub name: String,
    pub dir: PathBuf,
    /// Seconds since the epoch of the last save.
    pub modified: u64,
    /// An autosave newer than the saved project is there.
    pub autosave: bool,
}

/// How a hand moves a parameter (`ToEngine::SetParam`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamGesture {
    Begin,
    Drag,
    End,
    /// A click or a typed value: begin, set and end at once.
    Single,
}

impl ParamGesture {
    pub fn kit(self) -> niruaudio::shared::Gesture {
        use niruaudio::shared::Gesture;
        match self {
            ParamGesture::Begin => Gesture::Begin,
            ParamGesture::Drag => Gesture::Drag,
            ParamGesture::End => Gesture::End,
            ParamGesture::Single => Gesture::Single,
        }
    }
}

/// A version of the open project (`versions/`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VersionInfo {
    /// The file name in versions/.
    pub file: String,
    /// Seconds since the epoch.
    pub modified: u64,
    pub bytes: u64,
    /// Tracks in it (None: unreadable).
    pub tracks: Option<u32>,
    /// Written by a save (else by the autosave).
    pub saved: bool,
    /// 1.6.0: "AI mix N" for an ASSIST version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A track template (`ToEngine::Templates`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TemplateInfo {
    pub name: String,
    /// What it holds ("NIRUSAMPLE, NIRUSTRIP").
    pub desc: String,
    /// Shipped with NIRUDAW (it cannot be deleted).
    pub builtin: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    Empty,
    SynthAndAudio,
    Ensamverk,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorCmd {
    /// Announce this engine on the network (leader).
    Lead { on: bool },
    /// Follow the leader at this address ("host:port"), None: stop.
    Follow { addr: Option<String> },
    /// The follower becomes independent at once (keeps playing).
    TakeOver,
    /// Look for leaders on the network for about a second and a half:
    /// the answer is `FromEngine::Peers`.
    Discover,
}

/// A leader found on the network (`MirrorCmd::Discover`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MirrorPeer {
    pub name: String,
    pub host: String,
    /// "address:port", what `MirrorCmd::Follow` takes.
    pub addr: String,
    pub version: String,
}

/// Automation writing while the transport rolls (`autowrite`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoMode {
    /// Automation plays; nothing is written.
    #[default]
    Off,
    /// A control writes while a hand holds it (a still hardware knob
    /// lets go after half a second); the old automation comes back after.
    Touch,
    /// A control writes from its first move until the transport stops.
    Latch,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToEngine {
    Hello {
        version: String,
        pid: u32,
    },
    Op {
        op: Op,
    },
    Undo,
    Redo,
    Transport {
        cmd: TransportCmd,
    },
    Live {
        cmd: LiveCmd,
    },
    /// The selected track (it gets the MIDI input when nothing is armed).
    Select {
        track: Option<u32>,
    },
    // 1.5.0 recmode
    /// The clips selected in the window (PUNCH CLIP punches their span,
    /// also when a controller starts the recording).
    ClipSelection {
        clips: Vec<u32>,
    },
    Panic,
    /// Open (or raise) a plugin's own editor window; with `toggle` an
    /// open one closes.
    OpenEditor {
        slot: u32,
        #[serde(default)]
        toggle: bool,
    },
    /// The UI's main window (plugin windows stay above it) and the
    /// screen setup (`ui::win::setup_key`; plugin windows open where they
    /// were in this setup).
    UiWindow {
        xid: u32,
        setup: String,
    },
    /// Choose preset `name` for plugin slot `slot` (an undo step,
    /// `Op::SetPreset`).
    Preset {
        slot: u32,
        name: String,
    },
    /// A short note on the selected track's instrument (hearing a note
    /// drawn in the editor): on now, off after `ms`.
    Note {
        key: u8,
        vel: u8,
        ms: u32,
        /// The track whose instrument plays it (the clip's own track in
        /// Edit, armed or not); none: the MIDI input track.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<u32>,
    },
    /// Set plugin parameter `param` (its key) of slot `slot` to `value`
    /// (plain units), as a hand on the plugin's own control would: the
    /// change becomes an undo step when it settles and automation writing
    /// sees the gesture (Begin, Drag, End or Single).
    SetParam {
        slot: u32,
        param: String,
        value: f32,
        gesture: ParamGesture,
    },
    /// A CONSOLE control of track `track`: a parameter of the track's
    /// NIRUSTRIP channel strip, added at the end of its effects on the
    /// first touch (an undo step of its own).
    StripParam {
        track: u32,
        param: String,
        value: f32,
        gesture: ParamGesture,
    },
    /// Many values of track `track`'s NIRUSTRIP at once (a paste, a
    /// reset, a channel preset): one undo step; the strip comes first
    /// when the track has none.
    StripValues {
        track: u32,
        values: Vec<(String, f32)>,
    },
    /// Hear a file from the sample panel (None: stop hearing it).
    Audition {
        path: Option<PathBuf>,
    },
    // 1.19 browse
    /// Hear a file from the media explorer: at `gain` (1: as before),
    /// through track `track`'s effects (None: after the master), and with
    /// `bpm` (a loop's tempo) stretched to the project's tempo, looped
    /// and started on the next bar while the transport rolls.
    AuditionWith {
        path: PathBuf,
        gain: f32,
        track: Option<u32>,
        bpm: Option<f32>,
    },
    /// The preview's level, live (the media explorer's volume).
    PreviewLevel {
        gain: f32,
    },
    /// A new NIRUSAMPLE track (preset Init) playing `path`, at `index`
    /// in the track list (None: after the last track before the busses);
    /// a short hit plays as a drum (one undo step).
    SampleTrack {
        path: PathBuf,
        index: Option<usize>,
    },
    // 1.7.0 kit
    /// MAKE KIT FROM TRACKS: the NIRUSAMPLE tracks among `tracks` become
    /// one NIRUDRUMS track (a kit folder in the project, the clips merged
    /// on GM keys, the old tracks muted in a folder): one undo step
    /// (`drumkit`).
    MakeKit {
        tracks: Vec<u32>,
    },
    // 1.16 drumlayers
    /// KIT TO TRACKS: NIRUDRUMS track `track` becomes one NIRUSAMPLE
    /// track per drum piece (`drumkit::totracks`): playing its MIDI
    /// (`split` false) or with the notes split into their own clips;
    /// `map`: a layered pack's kit map (CSV or SFZ) to take the pieces
    /// from. One undo step.
    KitToTracks {
        track: u32,
        #[serde(default)]
        split: bool,
        #[serde(default)]
        map: Option<PathBuf>,
    },
    // 1.16 drums2
    /// KIT OUTPUTS: an audio track per output of track `track`'s
    /// instrument that its kit uses (`drumkit::outputs`). One undo step.
    KitOutputs {
        track: u32,
        /// 1.17: SHOW ALL OUTPUTS: every output, not only the ones the
        /// kit map or the notes use.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
    },
    // 1.17 drums
    /// BAKE ALL DRUMS: every drum track and kit output that bakes, in one
    /// go (`drumkit::bake::drum_targets`); one undo step.
    BakeDrums {
        #[serde(default)]
        fx: bool,
    },
    /// UNBAKE ALL: every baked track plays its instrument again.
    UnbakeAll,
    /// FIT TO KIT on track `track`'s whole part, from the kit `from`
    /// (roles) it was written for (the notice after a kit change).
    FitToKit {
        track: u32,
        #[serde(default)]
        from: std::collections::BTreeMap<u8, String>,
    },
    // 1.17 mix
    /// STORE the mix as version `slot` (0 is A), with a name and a note
    /// (None: the ones it had).
    StoreMix {
        slot: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// RECALL mix version `slot`: one undo step.
    RecallMix {
        slot: u8,
    },
    /// BAKE TO AUDIO: `tracks` (kit outputs, piece tracks) rendered with
    /// FEEL, after their effects when `fx`, on a worker thread; then one
    /// undo step for all (`drumkit::bake`).
    Bake {
        tracks: Vec<u32>,
        #[serde(default)]
        fx: bool,
    },
    /// UNBAKE: baked `tracks` play their instrument again. One undo step.
    Unbake {
        tracks: Vec<u32>,
    },
    /// NEW KIT FROM FOLDER: a NIRUDRUMS track playing the drum samples in
    /// `path` (copied into the project when small), at `index` (None:
    /// after the last track before the busses): one undo step.
    KitFromFolder {
        path: PathBuf,
        index: Option<usize>,
    },
    /// Render a clip effect into a new take of clip `clip` (audio on a
    /// worker thread, MIDI at once): one undo step.
    ClipFx {
        clip: u32,
        fx: crate::clipfx::ClipFx,
    },
    // 1.6.2 snap
    /// GLUE (`range` None: the selected clips `ids`, two or more on a
    /// track) or GLUE TO RANGE (`range`: beats and the tracks it covers):
    /// one clip per track, audio rendered on a worker thread; one undo
    /// step for all.
    Glue {
        ids: Vec<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        range: Option<(f64, f64, Vec<u32>)>,
    },
    /// EXTEND TO RANGE: clip `clip` grows to cover beats `b0..b1` (a
    /// render when its audio has to move or fade).
    Extend {
        clip: u32,
        b0: f64,
        b1: f64,
    },
    // 1.5.1 align
    /// VOCAL ALIGN, TIGHTEN DOUBLES, ALIGN PHASE: render each clip's plan
    /// into a new take of it (worker thread); every clip is applied in
    /// one undo step once all are done.
    AlignTakes {
        what: String,
        items: Vec<(u32, crate::align::Plan)>,
    },
    // 1.10.0 quant
    /// QUANTIZE AUDIO and the warp markers: audio clips `clips` (tracks
    /// recorded together: the same start and length) rendered again from
    /// their recordings with `marks` ((frame of a hit as recorded, frame
    /// it plays at), frames of the clips), changing only clip frames
    /// `span`, moved `how` with `xf` frames at each cut. One plan for all
    /// of them, made on the sum of `guide` (clip ids; empty: all). Each
    /// clip gets a new take, or (`replace`) its warped take that plays is
    /// replaced. One undo step once all are rendered.
    Warp {
        what: String,
        clips: Vec<u32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        guide: Vec<u32>,
        marks: Vec<(u64, u64)>,
        span: (u64, u64),
        how: crate::warp::How,
        xf: u64,
        #[serde(default)]
        replace: bool,
    },
    /// MAKE AN INSTRUMENT: frames `from..to` of clip `clip` (to 0: the
    /// whole clip) become a NIRUSAMPLE track with its root key found and
    /// a click-free loop (worker thread; one undo step).
    MakeInstrument {
        clip: u32,
        from: u64,
        to: u64,
    },
    // 1.19 own instrument
    /// SAMPLE MY INSTRUMENT made a pack: a NIRUSAMPLE track playing the
    /// NIRU-INST pack in `dir` in MULTI mode, named `name` (one undo step).
    PackTrack {
        dir: PathBuf,
        name: String,
    },
    /// Nudge the parameters of plugin slot `slot` a little (`amount`
    /// 0..1, `seed` picks the direction): one undo step.
    VaryPreset {
        slot: u32,
        amount: f32,
        seed: u32,
    },
    /// Load a reference song for Mix A/B (None: unload it).
    Reference {
        path: Option<PathBuf>,
    },
    /// Hear the reference instead of the mix (loudness-matched).
    RefListen {
        on: bool,
    },
    // 1.20 refs
    /// The reference slots, their loop regions, the library and COMPARE.
    RefCmd {
        cmd: RefCmd,
    },
    /// HEAT compare: on, every HEAT stage is heard clean at the same
    /// loudness (the stages keep running to match it); export is never
    /// affected.
    HeatCompare {
        on: bool,
    },
    /// Count xruns from zero again (and forget the last one).
    ResetXruns,
    /// 1.6.4 click: play one count of the click in `sound` now (the
    /// CLICK menu's preview; heard only while the transport is stopped
    /// or the click is off).
    ClickPreview {
        sound: crate::model::ClickSound,
        accent: bool,
    },
    // 1.16 feel
    /// A/B (key F): hear the band without FEEL (b) or with it. Never
    /// saved, never in a render.
    FeelAb {
        b: bool,
    },
    /// The CPU popover or the Mix view shows: send the CPU details
    /// twice a second, and (1.19 cpu) time every plugin (four times a
    /// second).
    PerfDetail {
        on: bool,
    },
    /// End a hearing note held with the mouse (`Note` with a long `ms`):
    /// now, but never before `min_ms` after it started.
    NoteRelease {
        key: u8,
        min_ms: u32,
    },
    /// Step input: the notes played on MIDI inputs go to the UI too
    /// (`FromEngine::NotesIn`).
    StepInput {
        on: bool,
    },
    /// Render a track to a new audio track: in place (the source is
    /// muted) or frozen (its plugins sleep until `Unfreeze`).
    Render {
        track: u32,
        freeze: bool,
    },
    /// Thaw a frozen track (its render track goes away).
    Unfreeze {
        track: u32,
    },
    /// The hardware test page: on, it sends `FromEngine::Test` (input
    /// meters, MIDI ports and their activity) about 15 times a second.
    Test {
        on: bool,
    },
    /// A test tone on one device output (None: off), at `level_db`.
    TestTone {
        out: Option<u32>,
        level_db: f32,
    },
    /// Make a clip of the last MIDI phrase played (always capture).
    CaptureMidi,
    /// Part morphing: keep the mixer and the plugins' continuous
    /// parameters as they are now as part `part`'s snapshot (an undo
    /// step; its glide length stays).
    PartSnap {
        part: u32,
    },
    /// Audio retro capture: the last seconds of the armed and monitored
    /// inputs become clips where they were played.
    CaptureAudio,
    /// How many seconds retro capture keeps (0: off; settings.json).
    SetRetro {
        secs: u32,
    },
    // 1.20 recover
    /// RECOVER n TAKES answered: the takes `picks` (journal entry, file)
    /// go where they were recorded (one undo step); `forget`: the other
    /// offered takes are discarded. No picks and no forget: LATER.
    RecoverTakes {
        #[serde(default)]
        picks: Vec<(String, String)>,
        #[serde(default)]
        forget: bool,
    },
    /// The folder a second copy of every recording goes to (None: off;
    /// settings.json `second_copy`).
    SetSecondCopy {
        #[serde(default)]
        dir: Option<String>,
    },
    /// A MIDI message from the UI's keyboard: to `track`'s instrument
    /// only (the Edit view's piano keys), or none: as a MIDI input does.
    Midi {
        data: [u8; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<u32>,
    },
    /// Latch automation: a parameter is held by a hand (on) or let go.
    Touch {
        slot: u32,
        param: String,
        on: bool,
    },
    /// Automation recording (latch) on or off.
    AutoWrite {
        on: bool,
    },
    /// Automation writing: off, touch or latch (`AutoWrite{on}` is
    /// latch or off).
    AutoMode {
        mode: AutoMode,
    },
    // 1.12.0 auto
    /// ADD LANE FOR LAST TOUCHED: an automation lane for the plugin
    /// parameter a hand moved last (in its window or on Mix), shown in
    /// Record.
    LaneLastTouched,
    Save,
    /// The versions of the open project (`FromEngine::Versions`).
    Versions,
    /// Bring back a version (an undo step; the project as it is now is
    /// kept as a version first).
    RestoreVersion {
        file: String,
    },
    /// The undo history (`FromEngine::History`).
    History,
    /// Undo (negative) or redo (positive) this many steps at once.
    UndoSteps {
        steps: i32,
    },
    /// The track templates (`FromEngine::Templates`).
    Templates,
    /// Keep track `track` as template `name` (its instrument, effects,
    /// colour, height, volume and pan).
    SaveTemplate {
        track: u32,
        name: String,
    },
    // 1.8.0 strips
    /// Keep track `track`'s channel as user strip `name` (its effects
    /// but the amp, sends by return name, fader, pan; the colour with
    /// `color`): `strips::save`.
    SaveStrip {
        track: u32,
        name: String,
        #[serde(default)]
        color: bool,
    },
    // 1.20 kits
    /// Keep tracks `tracks` as user kit `name` (`kits::Kit::of`,
    /// `kits::save`).
    SaveKit {
        tracks: Vec<u32>,
        name: String,
    },
    /// The level match of a strip or master preset A/B: the master heard
    /// `db` louder or quieter (not saved, not an undo step; 0: off).
    AbTrim {
        db: f32,
    },
    /// A new track from template `name` (one undo step).
    AddFromTemplate {
        name: String,
        #[serde(default)]
        track_name: String,
    },
    /// Delete the user's template `name`.
    DeleteTemplate {
        name: String,
    },
    // 1.11.0 proj
    /// Keep this project as project template `name` (`projtemplates`):
    /// its setup without its music; `parts`: with the parts, songs and
    /// markers.
    SaveProjectTemplate {
        name: String,
        #[serde(default)]
        parts: bool,
    },
    /// A new project `name` from the user's project template `template`.
    NewFromTemplate {
        name: String,
        template: String,
    },
    /// The device in use opens again with `buffer` frames, kept for that
    /// device (the CPU popover's RAISE BUFFER).
    RaiseBuffer {
        buffer: u32,
    },
    /// 1.17 rate: FIX RATE, the sound card to the project's sample rate
    /// (studio mode, or PipeWire's forced rate until NIRUDAW quits), then
    /// the device opens again.
    FixRate,
    /// 1.16.1 buffer: the device's RECORD buffer (0: AUTO).
    SetRecBuffer {
        buffer: u32,
    },
    /// Several audio files at once (dropped): decoded on a worker
    /// thread, then one undo step (`dropimport::plan`): new tracks below
    /// `track` (None: below the tracks), or one after another.
    ImportFiles {
        paths: Vec<PathBuf>,
        #[serde(default)]
        track: Option<u32>,
        beat: f64,
        #[serde(default)]
        mode: crate::dropimport::ImportMode,
    },
    SaveAs {
        name: String,
    },
    Open {
        dir: PathBuf,
        /// Open the autosave instead of the saved project.
        #[serde(default)]
        autosave: bool,
    },
    New {
        name: String,
        template: Template,
    },
    ListProjects,
    /// Import an audio file onto a track at a beat.
    Import {
        path: PathBuf,
        track: u32,
        beat: f64,
    },
    Export {
        spec: ExportSpec,
    },
    /// Import a standard MIDI file: onto an instrument track (its first
    /// playing file track; the others become new tracks after it), or
    /// as new instrument tracks (`track` None or an audio track: after
    /// it). Its tempo map is taken when the project has no clips yet.
    ImportMidi {
        path: PathBuf,
        #[serde(default)]
        track: Option<u32>,
        beat: f64,
    },
    /// Write a .mid file to the project's export folder: these MIDI
    /// clips (from the first one's start), or the whole project's MIDI
    /// (`clips` empty: format 1, the tempo map, a file track per
    /// instrument track).
    ExportMidi {
        #[serde(default)]
        clips: Vec<u32>,
    },
    ExportRpp,
    /// Tracks to files: EXPORT TRACK (one track, with its effects, dry
    /// or through the master), EXPORT CLIP (some of its clips) or the
    /// stems of some tracks (`spec.what` Stems).
    ExportTracks {
        spec: ExportSpec,
        job: TrackJob,
    },
    // 1.11.0 export
    /// RELEASE CHECK before export: render what `spec` would write and
    /// answer with `FromEngine::ExportCheck` (nothing is written).
    ExportCheck {
        spec: ExportSpec,
    },
    /// Render track `track` (or only its `clips`) to a new audio track
    /// under it, with its effects (`fx`) or the instrument alone; the
    /// source (or those clips) is muted and kept. One undo step.
    RenderInPlace {
        track: u32,
        fx: bool,
        #[serde(default)]
        clips: Vec<u32>,
    },
    /// Audio clips' gain so each one's peak is at -1 dBFS (one undo
    /// step).
    Normalize {
        clips: Vec<u32>,
    },
    // 1.19 export
    /// NORMALIZE to a loudness: each audio clip to `lufs` (integrated),
    /// or (`lufs` None) every clip to the loudness of the first one
    /// (MATCH SELECTED). One undo step.
    NormalizeLoud {
        clips: Vec<u32>,
        #[serde(default)]
        lufs: Option<f32>,
    },
    /// ANALYSE LOUDNESS of clips, a track or a range (beats): the answer
    /// is a status line (LUFS-I, S-max, M-max, LRA, true peak).
    AnalyseLoudness {
        what: crate::release::LoudWhat,
    },
    /// RUN ALL of the export queue (`release::Release::queue`), or only
    /// item `only`.
    ExportQueue {
        #[serde(default)]
        only: Option<usize>,
    },
    /// May these media files (of takes just deleted) go? The engine
    /// answers `FromEngine::MediaUnused` with what still keeps each.
    MediaUnused {
        files: Vec<String>,
    },
    /// Delete media files nothing uses (`taketools::classify`, checked
    /// again here; only inside the project's media folder). `undo`: also
    /// those only undo steps keep (those steps are forgotten and the
    /// project is saved first); `versions`: also those versions keep
    /// (those version files are deleted). Cannot be undone.
    DeleteMedia {
        files: Vec<String>,
        #[serde(default)]
        undo: bool,
        #[serde(default)]
        versions: bool,
    },
    // 1.5.0 left: the media tools (`mediatools`).
    /// What takes the project folder's space: `FromEngine::Disk`.
    Disk,
    /// COLLECT: the files plugins name from outside the project folder
    /// copied into media/collected and the plugins pointed there (one
    /// undo step; originals untouched).
    Collect,
    /// ARCHIVE: the project packed (FLAC where lossless, only what it
    /// uses, no versions or undo history) into a new project folder.
    Archive,
    // 1.5.1 vocal
    /// A vocal tool (TAME ESSES, TAME PLOSIVES, REMOVE CLICKS, CLEAN
    /// VOCAL) on frames `f0..f1` of audio clip `clip` (the whole clip or
    /// a selection), rendered into a new take: one undo step when done.
    VocalFx {
        clip: u32,
        f0: u64,
        f1: u64,
        fx: Box<crate::vocal::VocalFx>,
    },
    // 1.13.0 trigger
    /// TRIGGER's audio result (NEW AUDIO TRACK, ONE TRACK PER SLOT,
    /// REPLACE IN PLACE): the hits found again from the job, rendered on a
    /// worker thread; one undo step when the files are written.
    Trigger {
        job: Box<crate::trigger::Job>,
    },
    /// An edit of frames `f0..f1` of audio clip `clip` that reads the
    /// audio (normalize, reverse): one undo step when it is done.
    RangeFx {
        clip: u32,
        f0: u64,
        f1: u64,
        fx: crate::audioedit::RangeFx,
    },
    /// A part copied in another project (folder `from`) put in at beat
    /// `to` (1.4.1): its media files are copied here first.
    PasteSection {
        from: std::path::PathBuf,
        section: Box<crate::arrange::Section>,
        to: f64,
    },
    /// The same edit on a selection across clips (1.4.1): (clip, f0, f1)
    /// each; one undo step for all of them when they are done.
    RangeFxs {
        sels: Vec<(u32, u64, u64)>,
        fx: crate::audioedit::RangeFx,
    },
    Devices,
    OpenDevice {
        choice: DeviceChoice,
    },
    /// Loopback round trip: a click on output channel `out`, captured on
    /// input `input`.
    MeasureLatency {
        out: u32,
        input: u32,
    },
    // 1.5.0 loop
    /// The loopback self-test (`LoopbackCmd`); answered with
    /// `FromEngine::Loopback`.
    Loopback {
        cmd: LoopbackCmd,
    },
    // 1.9.0 hw
    /// Hardware inserts: PING, re-arm after the safety, PRINT, cancel a
    /// real-time render; answered with `FromEngine::Hw`.
    Hw {
        cmd: HwCmd,
    },
    /// A reamp track for DI track `di`: a new audio track below it,
    /// recording device input `input`, in an edit group with the DI, its
    /// DI going out on device output `out` while it records; armed.
    Reamp {
        di: u32,
        out: u16,
        input: u16,
    },
    // 1.5.1 di
    /// SOUNDCHECK these tracks' inputs for about 10 s (an empty list: the
    /// armed audio tracks; None: stop); answered with
    /// `FromEngine::Soundcheck` while it runs and at the end.
    Soundcheck {
        tracks: Option<Vec<u32>>,
    },
    // 1.6.1 outs
    /// The monitor controls (MONO, DIM, MUTE, PHONE, the speaker set).
    SetMonitor {
        state: crate::outs::MonitorState,
    },
    /// Where a cue mix or a speaker set plays on this device.
    SetOutputs {
        change: crate::outs::OutputsChange,
    },
    /// Ask for `FromEngine::Outputs`.
    Outputs,
    // 1.6.5 io
    /// Name, link or hide a channel of the device in use (the inputs on
    /// the INPUT DEVICE when one is chosen); answered with
    /// `FromEngine::Io`.
    SetIo {
        change: crate::iomap::IoChange,
    },
    // 1.6.1 mod
    /// LEARN a target for modulator `id`: the next fader, pan, send or
    /// plugin knob touched joins it (None: stop learning).
    ModLearn {
        id: Option<u32>,
    },
    /// The cue (headphone) outputs: a pair of device output channels.
    SetCue {
        channels: Option<(u32, u32)>,
    },
    /// MIDI learn: the next controller moved is bound to `action`
    /// (None: cancel).
    Learn {
        action: Option<String>,
    },
    /// Forget what was learned for `action` (its defaults come back).
    Forget {
        action: String,
    },
    /// The MPK mini's pads in the Live view: parts (true) or notes.
    SetPadsLive {
        on: bool,
    },
    /// Track `track`'s edit group (the track menu's GROUP rows).
    Group {
        track: u32,
        cmd: crate::groups::GroupCmd,
    },
    /// Edits on grouped tracks touch the whole group (true) or one track
    /// (false, for a while: Ctrl+Alt+G).
    GroupEdit {
        on: bool,
    },
    Mirror {
        cmd: MirrorCmd,
    },
    /// MIDI clock out (to an MPC One): "off", "leader" or "always"
    /// (saved in settings.json).
    SetClock {
        mode: String,
    },
    /// Send a Status now (to this client), changed or not (`ctl status`).
    GetStatus,
    /// Send MIDI clock only to hardware outputs whose name contains
    /// `port` ("" = every hardware output).
    SetClockPort {
        port: String,
    },
    /// The hardware MIDI outputs clock can go to: `FromEngine::ClockPorts`.
    ClockPorts,
    /// The setlist (see `SetlistCmd`).
    Setlist {
        cmd: SetlistCmd,
    },
    /// Show mode: destructive edits are locked (deleting tracks or clips,
    /// new tracks, opening another project, undo) until it is turned off.
    ShowMode {
        on: bool,
    },
    /// A good-moment marker at the play position ("GOOD 3"), also noted
    /// in a running Live recording's `markers.txt`.
    GoodMarker,
    /// MIDI clock in: "off" or "follow" (saved in settings.json).
    SetClockIn {
        mode: String,
    },
    /// Follow clock only from MIDI inputs whose name contains `port` (""
    /// = any hardware input).
    SetClockInPort {
        port: String,
    },
    /// Low-latency recording (1.4.1): the armed tracks' effects with
    /// look-ahead or latency are bypassed while it is on (never saved,
    /// rendered or exported; restored when it is off or the track is
    /// disarmed).
    LowLatency {
        on: bool,
    },
    /// The UI leaves; `quit`: the engine saves its autosave and stops.
    Bye {
        quit: bool,
    },
    /// 1.12.1 quit: the UI leaves and the engine stops: with `save` it
    /// saves the project (as SAVE does, NIRUVAULT's saved hook too), else
    /// it writes the autosave when there are unsaved changes. A recording
    /// in progress is stopped and kept first.
    Quit {
        save: bool,
    },
    // 1.6.0 assist-tools
    /// ASSIST: tool calls, action cards, the AI version
    /// (`crate::assist::wire`). Refused while ASSIST is off or MANUAL.
    Assist {
        cmd: crate::assist::wire::AssistCmd,
    },
}

/// The header tuner of an armed track (1.4.1): what its input plays.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TunerRead {
    pub track: u32,
    /// "E2", "A#3".
    pub note: String,
    /// How far from the note, -50..50 cents.
    pub cents: f32,
}

/// Meters of one track (linear peaks since the last status).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackMeter {
    pub id: u32,
    pub l: f32,
    pub r: f32,
    /// The input (armed and monitored tracks).
    pub input: f32,
    /// The gain reduction (dB) of the track's NIRUSTRIP (the CONSOLE's
    /// GR needle); 0 without one.
    #[serde(default)]
    pub gr: f32,
    /// The harmonics its NIRUSTRIP's colour stages add (dB relative to
    /// the signal; -120 clean): the CONSOLE's colour LED.
    #[serde(default = "no_harm")]
    pub harm: f32,
}

fn no_harm() -> f32 {
    -120.0
}

/// 1.20 refs: what the REF chip's menu and the COMPARE page ask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefCmd {
    /// Hear slot n (when it is heard; else the one REF plays next).
    Slot { slot: u8 },
    /// The next loaded slot (the cycle key).
    Next,
    /// Take slot n out of the project.
    Remove { slot: u8 },
    /// Slot n's loop region (seconds into the song; None: the whole song
    /// at the song position).
    Region { slot: u8, region: Option<[f64; 2]> },
    /// Copy slot n's song into the personal library (the project then
    /// names it there, so it is found on every computer).
    AddToLibrary { slot: u8 },
    /// A library song into slot n (n past the last: a new slot).
    FromLibrary { slot: u8, name: String },
    /// COMPARE open or closed (the tap of the mix runs only while open).
    Compare { on: bool },
    /// Measure the mix from now on again.
    CompareReset,
}

/// 1.20 refs: one reference slot in the status.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RefSlotStatus {
    pub name: String,
    /// Decoded and ready.
    #[serde(default)]
    pub ready: bool,
    /// Why it could not be read (a missing file, for example).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub library: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<[f64; 2]>,
}

/// 1.20 refs: what the COMPARE page shows (while it is open).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CompareData {
    /// The slot compared (the one REF plays) and its song.
    pub slot: u8,
    pub name: String,
    pub secs: f64,
    pub region: Option<[f64; 2]>,
    /// The song's overview (`refs::OVERVIEW` columns, 0..255).
    pub overview: Vec<u8>,
    /// Where in the song it plays while heard (seconds).
    pub at: Option<f64>,
    /// The mix since play started (or RESET), and the reference's loop
    /// region (the whole song without one).
    pub mix: Option<crate::refs::Side>,
    pub reference: Option<crate::refs::Side>,
    /// The reference's region is being measured.
    pub measuring: bool,
}

/// The reference song (Mix A/B).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RefStatus {
    /// The file name.
    pub name: String,
    /// Heard instead of the mix.
    pub on: bool,
    /// Its integrated loudness (LUFS) and the gain that matches it to the
    /// mix (dB).
    pub lufs: f32,
    pub gain_db: f32,
    /// Matched to the mix as measured since play started (else to
    /// -14 LUFS until the mix has been measured).
    pub matched: bool,
    // 1.20 refs
    /// The slot heard (`slots[slot]` is the one above) and every slot.
    #[serde(default)]
    pub slot: u8,
    #[serde(default)]
    pub slots: Vec<RefSlotStatus>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub beat: f64,
    pub sample: i64,
    pub playing: bool,
    pub recording: bool,
    pub counting_in: bool,
    /// Live: the part playing (index, -1 none), the next one, and the
    /// beat the change happens at.
    pub part: i64,
    pub next_part: i64,
    pub change_at: Option<f64>,
    pub live: bool,
    pub live_recording: bool,
    pub auto_write: bool,
    /// How automation is written (`auto_write` is `auto_mode != Off`).
    #[serde(default)]
    pub auto_mode: AutoMode,
    /// DSP load 0..1 and xruns since the device opened.
    pub cpu: f32,
    pub xruns: u64,
    pub meters: Vec<TrackMeter>,
    pub master: [f32; 2],
    pub true_peak: f32,
    pub lufs_m: f32,
    pub lufs_s: f32,
    pub lufs_i: f32,
    pub reduction: f32,
    /// MIDI input activity counter.
    pub midi_in: u64,
    /// "UMC1820 48 kHz 256", or why there is no sound.
    pub device: String,
    pub rate: u32,
    pub buffer: u32,
    /// Bluetooth output: recording will not line up.
    pub bluetooth: bool,
    /// "", "LEADING 1", "FOLLOWING othala +0.3 ms", "LEADER LOST", ...
    pub mirror: String,
    /// What MIDI learn waits for ("" when off).
    pub learning: String,
    /// Seconds recorded so far in the current take.
    pub rec_seconds: f32,
    /// The heaviest block's DSP load since the last status (0..1): the
    /// early CPU headroom warning.
    #[serde(default)]
    pub cpu_peak: f32,
    /// Show mode is on (destructive edits locked).
    #[serde(default)]
    pub show: bool,
    /// Group editing is off: edits touch one track of a group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub groups_off: bool,
    /// The reference song for Mix A/B, when one is loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<RefStatus>,
    /// MIDI clock in: "" (off), "NO CLOCK", "CLOCK 98.0" (the leader
    /// stopped) or "FOLLOWING 98.0".
    #[serde(default)]
    pub clock_in: String,
    /// Worker threads that processed the last block (0: one thread).
    #[serde(default)]
    pub dsp_workers: u32,
    /// The tracks' processing time on one thread, share of the block
    /// time (smoothed): what turns the worker threads on (0..1+).
    #[serde(default)]
    pub tracks_load: f32,
    /// The engine process's CPU (% of one core, over about a second).
    #[serde(default)]
    pub engine_cpu: f32,
    /// The heaviest tracks: (track id, % of one core), heaviest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heavy: Vec<(u32, f32)>,
    /// 1.6.5 ui: the heaviest plugins: (slot id, % of one core),
    /// heaviest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heavy_fx: Vec<(u32, f32)>,
    // 1.19 cpu
    /// Every plugin's share of the block time while the Mix view or the
    /// CPU popover shows (the engine times them only then): (slot id, %
    /// of the block, its latency in frames), by slot id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx_load: Vec<(u32, f32, u32)>,
    /// Anticipative rendering is on (Settings > Audio).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ahead_on: bool,
    /// The tracks rendered ahead of the playhead now (ids, sorted); the
    /// others run live.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ahead_ids: Vec<u32>,
    /// 1.6.5 ui: the worker threads ready for the tracks (0: one thread
    /// only, by setting or a machine with one core to spare).
    #[serde(default)]
    pub dsp_ready: u32,
    // 1.15 perf
    /// The audio thread's real-time priority (0: the normal class; None:
    /// not known yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_prio: Option<i32>,
    /// The lowest real-time priority of the worker threads (0: the
    /// normal class or none).
    #[serde(default)]
    pub worker_prio: i32,
    /// The slowest 1 % of the device blocks over the last second: their
    /// DSP time as a share of the block's time (0..1+).
    #[serde(default)]
    pub cpu_p99: f32,
    /// The CPU wake limit held while sound runs (us; 0: none; -1: the
    /// system does not allow it).
    #[serde(default)]
    pub cpu_wake: i32,
    /// When the last xrun was seen (Unix seconds; 0: none since reset).
    #[serde(default)]
    pub xrun_at: f64,
    /// The likely cause of the last xrun, in words ("" when none).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub xrun_cause: String,
    // 1.11.0 proj
    /// The last xrun came from the device or the system, not the DSP:
    /// the buffer to raise to (0: no advice).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub raise_buffer: u32,
    // 1.17 rate
    /// The device's sample rate when it differs from the project's (0:
    /// the same): PLAY refuses while the project has audio, and FIX RATE
    /// helps.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub rate_off: u32,
    // 1.16.1 buffer
    /// What runs and the device's two sizes ("Buffer 256 (5.3 ms), play
    /// size  ·  PLAY 256  ·  RECORD AUTO (128, studio mode)").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub buffer_line: String,
    /// Why it is not what was chosen, or when it changes ("" when it is).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub buffer_note: String,
    /// The device's PLAY buffer and RECORD buffer (0: AUTO).
    #[serde(default)]
    pub play_buffer: u32,
    #[serde(default)]
    pub rec_buffer: u32,
    /// Low-latency recording is on, and what it bypasses now ((track id,
    /// slot id)).
    #[serde(default, skip_serializing_if = "is_false")]
    pub low_latency: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ll_bypassed: Vec<(u32, u32)>,
    /// With an audio track armed: the recording time the project's disk
    /// has left for the armed inputs (seconds; None: nothing armed or not
    /// known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rec_free_secs: Option<f32>,
    /// While recording: the tracks whose input clipped in this take and
    /// how often ((track id, marks)).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rec_clips: Vec<(u32, u32)>,
    /// Header tuners (stopped, armed audio tracks with a pitched input).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tuner: Vec<TunerRead>,
    // 1.5.0 recmode
    /// REHEARSE is playing a punch pass (nothing records).
    #[serde(default, skip_serializing_if = "is_false")]
    pub rehearsing: bool,
    /// AUTO REVIEW is playing the punch just recorded.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reviewing: bool,
    // 1.6.1 outs
    /// The monitor controls as the engine has them.
    #[serde(default, skip_serializing_if = "crate::outs::MonitorState::neutral")]
    pub monitor: crate::outs::MonitorState,
    /// The master's stereo correlation (None: too quiet to tell).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation: Option<f32>,
    // 1.6.1 mod
    /// The modulators' values now: (modulator id, -1..1 or 0..1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<(u32, f32)>,
    /// The modulator that waits to LEARN a target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_learn: Option<u32>,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromEngine {
    /// The whole project (on connect, after undo, redo, open, new).
    Project {
        project: Project,
        dir: PathBuf,
        version: u64,
        can_undo: bool,
        can_redo: bool,
        dirty: bool,
    },
    /// An Op the engine applied (apply it to the copy).
    Applied {
        op: Op,
        version: u64,
        can_undo: bool,
        can_redo: bool,
    },
    Status {
        status: Status,
    },
    /// The setlist changed (or was asked for).
    Setlist {
        list: SetlistInfo,
    },
    // 1.6.1 outs
    /// The device's places for the cue mixes and speaker sets.
    Outputs {
        info: crate::outs::OutputsInfo,
    },
    // 1.6.5 io
    /// The device in use: where the inputs come from and the outputs go,
    /// and their channels (None: no device).
    Io {
        view: Option<crate::iomap::IoView>,
    },
    Devices {
        list: Vec<DeviceInfo>,
        current: Option<DeviceInfo>,
        /// No device was ever chosen: show the first-start chooser.
        first_start: bool,
    },
    Projects {
        list: Vec<ProjectInfo>,
    },
    /// The answer to `ToEngine::MediaUnused`.
    MediaUnused {
        report: crate::taketools::MediaReport,
    },
    // 1.5.0 left
    /// The answer to `ToEngine::Disk` (also after COLLECT and deleting
    /// files).
    Disk {
        report: crate::mediatools::DiskReport,
    },
    Versions {
        list: Vec<VersionInfo>,
        /// The engine's clock (seconds since the epoch) for "20 min ago".
        now: u64,
    },
    /// The undo steps (oldest first, the last 50) and the redo steps (the
    /// next one first).
    History {
        undo: Vec<String>,
        redo: Vec<String>,
    },
    Templates {
        list: Vec<TemplateInfo>,
    },
    Progress {
        what: String,
        /// 0..1, 1 = done.
        done: f32,
    },
    // 1.11.0 export
    /// RELEASE CHECK of an export, or of a check before it.
    ExportCheck {
        check: ReleaseCheck,
    },
    /// A line for the status bar ("error" lines are shown in red).
    Message {
        text: String,
        #[serde(default)]
        error: bool,
    },
    /// A media file changed (recorded, imported): its overview is new.
    Media {
        file: String,
    },
    /// The hardware MIDI outputs (`ToEngine::ClockPorts`) and the
    /// clock settings in use.
    ClockPorts {
        list: Vec<String>,
        /// "" = every hardware output.
        current: String,
        /// "off", "leader" or "always".
        mode: String,
        /// MIDI inputs clock can come from (clock in).
        #[serde(default)]
        inputs: Vec<String>,
        /// The followed input filter ("" = any hardware input).
        #[serde(default)]
        in_current: String,
        /// Clock in: "off" or "follow".
        #[serde(default)]
        in_mode: String,
    },
    /// The mirror leaders found (`MirrorCmd::Discover`).
    Peers {
        list: Vec<MirrorPeer>,
    },
    /// A recording in progress, for the clips that grow on screen while
    /// it records: only what is new since the last one (about 30 a
    /// second). A new `serial` starts over; `done` ends it.
    RecLive {
        live: RecLive,
    },
    /// A controller learned for a key of the window (`ui::keymap` id):
    /// do what the key does.
    Key {
        id: String,
    },
    /// The plugin windows open now (slot ids), when it changes.
    Editors {
        open: Vec<u32>,
    },
    /// Notes played on a MIDI input (step input is on): (key, velocity),
    /// velocity 0 is a release.
    NotesIn {
        notes: Vec<(u8, u8)>,
    },
    /// The test page's live values (`ToEngine::Test`).
    Test {
        test: TestInfo,
    },
    // 1.5.0 loop
    /// The loopback self-test: running, its step, its last report.
    Loopback {
        state: crate::loopback::LoopbackState,
    },
    // 1.9.0 hw
    /// The hardware inserts on the device, and a real-time render.
    Hw {
        state: HwState,
    },
    // 1.5.1 di
    /// SOUNDCHECK's readings and advice (running while it listens).
    Soundcheck {
        state: crate::soundcheck::State,
    },
    // 1.20 refs
    /// COMPARE's measurements (a few times a second while it is open).
    Compare {
        data: CompareData,
    },

    /// The controls learned (action name, "port: CC 41" ...), on hello
    /// and after a learn or a forget.
    Bindings {
        list: Vec<(String, String)>,
        /// The MPK mini's pads choose the Live parts.
        #[serde(default)]
        pads_live: bool,
        /// The artist of MP3 exports (settings.json).
        #[serde(default)]
        artist: String,
        /// Seconds retro capture keeps (0: off).
        #[serde(default)]
        retro_secs: u32,
        // 1.20 recover
        /// The second copy's folder (settings.json), if any.
        #[serde(default)]
        second_copy: Option<String>,
    },
    // 1.20 free time
    /// A FREE TIME take on the guide track: the window opens TEMPO FROM
    /// PLAYING on the clip (PREVIEW, KEEP, DISCARD).
    FreeTimeTake {
        clip: u32,
    },
    // 1.20 recover
    /// Takes of the record journal the open project does not have (a
    /// crash in or just after a take): RECOVER n TAKES. Empty: answered.
    Recover {
        #[serde(default)]
        offers: Vec<crate::recjournal::Offer>,
    },
    // 1.6.0 assist-tools
    /// ASSIST: a tool's answer, or the action cards.
    Assist {
        ev: crate::assist::wire::AssistEvent,
    },
    // 1.17 drums
    /// A kit change left notes of track `track` without a sound: the
    /// status line offers FIT TO KIT (from the kit `from`, its roles).
    /// `silent` 0: the notice is gone.
    KitNotice {
        track: u32,
        silent: usize,
        #[serde(default)]
        from: std::collections::BTreeMap<u8, String>,
    },
    // 1.17 load
    /// A project's load (the LOADING overlay): progress, then READY.
    Loading {
        p: crate::loading::Progress,
    },
}

/// The hardware test page's values.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TestInfo {
    /// The peak of every device input since the last one (linear).
    pub inputs: Vec<f32>,
    /// The device's outputs.
    pub outputs: u32,
    /// The output the test tone plays on (None: no tone).
    pub tone: Option<u32>,
    /// MIDI inputs: (port name, messages seen since the engine started).
    pub midi: Vec<(String, u64)>,
}

/// What a recording added since the last `RecLive` (see there).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecLive {
    pub serial: u64,
    /// The armed instrument tracks (their notes grow too).
    #[serde(default)]
    pub midi_tracks: Vec<u32>,
    #[serde(default)]
    pub audio: Vec<LiveAudio>,
    /// New MIDI: (timeline sample, latency moved as the clip will be,
    /// message, loop pass).
    #[serde(default)]
    pub events: Vec<(i64, [u8; 3], usize)>,
    /// The loop pass recording now (0 the first) and the loop's start
    /// sample (None: no loop).
    #[serde(default)]
    pub pass: usize,
    #[serde(default)]
    pub loop_start: Option<i64>,
    /// For audio: the file frame where the current pass starts.
    #[serde(default)]
    pub pass_frame: u64,
    #[serde(default)]
    pub done: bool,
    /// 1.5.1: the timeline sample the clip will start at (the cursor):
    /// what was recorded before it (the count-in, the round trip) is a
    /// hidden handle, not drawn. None: from the file's first frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_from: Option<i64>,
}

/// New peaks of one armed audio track.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveAudio {
    pub track: u32,
    /// The timeline sample of the file's first frame (latency moved as
    /// the clip will be).
    pub start: i64,
    /// Frames per peak.
    pub step: u32,
    /// The index of the first peak here.
    pub from: usize,
    /// Min and max per step, all channels.
    pub peaks: Vec<[f32; 2]>,
}

/// Write one message.
pub fn send<T: Serialize>(w: &mut impl Write, msg: &T) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg).map_err(std::io::Error::other)?;
    let mut frame = Vec::with_capacity(body.len() + 4);
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    w.write_all(&frame)?;
    w.flush()
}

/// Read one message (blocking).
pub fn recv<T: DeserializeOwned>(r: &mut impl Read) -> std::io::Result<T> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_MESSAGE {
        return Err(std::io::Error::other("message too large"));
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(std::io::Error::other)
}

/// Collects bytes from a non-blocking socket into whole messages.
#[derive(Default)]
pub struct Framer {
    buf: Vec<u8>,
}

impl Framer {
    /// Read what is there (non-blocking); Err when the peer is gone.
    pub fn fill(&mut self, r: &mut impl Read) -> std::io::Result<()> {
        let mut tmp = [0u8; 65536];
        loop {
            match r.read(&mut tmp) {
                Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    /// The next whole message, if one has arrived.
    #[allow(clippy::should_implement_trait)]
    pub fn next<T: DeserializeOwned>(&mut self) -> Option<std::io::Result<T>> {
        if self.buf.len() < 4 {
            return None;
        }
        let n = u32::from_le_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
        if n > MAX_MESSAGE {
            return Some(Err(std::io::Error::other("message too large")));
        }
        if self.buf.len() < 4 + n {
            return None;
        }
        let msg = serde_json::from_slice(&self.buf[4..4 + n]).map_err(std::io::Error::other);
        self.buf.drain(..4 + n);
        Some(msg)
    }
}

/// The engine's socket path (its folder is made 0700).
pub fn socket_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("nirudaw-{}", unsafe { libc::getuid() }))
        });
    let dir = base.join("nirudaw");
    let _ = std::fs::create_dir_all(&dir);
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    match std::env::var_os("NIRUDAW_SOCKET") {
        Some(p) => PathBuf::from(p),
        None => dir.join("engine.sock"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 1.7.0 kit
    /// Drum row names (a map by key) go through the tagged messages both
    /// ways (they did not parse before 1.7.0).
    #[test]
    fn drum_row_names_cross_the_socket() {
        let mut d = crate::model::DrumView::default();
        d.names.insert(36, "KICK".into());
        d.names.insert(42, "HAT".into());
        let op = crate::ops::Op::SetTrack {
            id: 3,
            field: crate::ops::TrackField::Drum(d),
        };
        let m = ToEngine::Op { op: op.clone() };
        let back: ToEngine = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        let f = FromEngine::Applied {
            op,
            version: 1,
            can_undo: true,
            can_redo: false,
        };
        let text = serde_json::to_string(&f).unwrap();
        let back: FromEngine = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
    }

    #[test]
    fn messages_frame_and_unframe() {
        let mut wire = Vec::new();
        send(&mut wire, &ToEngine::Undo).unwrap();
        send(
            &mut wire,
            &ToEngine::Transport {
                cmd: TransportCmd::Locate { beat: 4.5 },
            },
        )
        .unwrap();
        let mut f = Framer::default();
        // Arrives in two pieces.
        let (a, b) = wire.split_at(wire.len() - 5);
        f.fill(&mut std::io::Cursor::new(a.to_vec())).ok();
        let first: ToEngine = f.next().unwrap().unwrap();
        assert_eq!(first, ToEngine::Undo);
        assert!(f.next::<ToEngine>().is_none());
        f.fill(&mut std::io::Cursor::new(b.to_vec())).ok();
        let second: ToEngine = f.next().unwrap().unwrap();
        assert_eq!(
            second,
            ToEngine::Transport {
                cmd: TransportCmd::Locate { beat: 4.5 }
            }
        );
        let st = FromEngine::Status {
            status: Status::default(),
        };
        let mut w = Vec::new();
        send(&mut w, &st).unwrap();
        let back: FromEngine = recv(&mut std::io::Cursor::new(w)).unwrap();
        assert_eq!(back, st);
    }
}

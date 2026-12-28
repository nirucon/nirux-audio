//! Projects: an album (or a single), its tracks, the master settings and
//! the deliverables, saved as human-readable TOML (`.nmlab`) with paths
//! relative to the project file where possible, so a project folder can
//! be moved or copied to another machine.
pub use crate::client::Note;
use crate::params::{self, PARAMS};
use crate::toml::{self, num, quote};
use std::path::{Component, Path, PathBuf};

pub const EXT: &str = "nmlab";
/// 2 (0.13): clips, CD markers, fade curves, repair, extended metadata,
/// snapshots, inserts, a level lock and export settings; format 1 files
/// open unchanged (every new key has a default).
pub const FORMAT: u32 = 2;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Album {
    pub title: String,
    pub artist: String,
    pub genre: String,
    pub year: String,
    /// UPC or EAN (13 digits) for the CD and the digital release.
    pub upc: String,
    pub copyright: String,
    pub comment: String,
    /// A front cover (JPEG or PNG) for FLAC and MP3 files.
    pub cover: String,
    /// Extended metadata (0.13): the label, its catalogue number, the
    /// release date (YYYY-MM-DD), the publisher and the sound recording
    /// line (the P line, without the symbol).
    pub label: String,
    pub catalog: String,
    pub release_date: String,
    pub publisher: String,
    pub p_line: String,
    /// 0.60: "single", "ep" or "album" (empty: from the songs' lengths,
    /// `flow::kind_for`).
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// The mix file as written in the project (relative or absolute).
    pub file: String,
    pub title: String,
    pub artist: String,
    pub composer: String,
    pub isrc: String,
    /// Track chain: gain into the chain, level relative to the album
    /// target (LU, Track mode), tilt, low and air (dB).
    pub trim: f32,
    pub offset: f32,
    pub tilt: f32,
    pub low: f32,
    pub air: f32,
    /// Silence before the track (seconds; the pregap on a CD).
    pub gap: f64,
    /// Overlap with the previous track (seconds, equal power).
    pub crossfade: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Edit points in the mix file (seconds; end 0 = to the end).
    pub start: f64,
    pub end: f64,
    /// CD index marks inside the track (seconds after its start).
    pub indexes: Vec<f64>,
    /// Vinyl or tape side ("A", "B", ...); empty: placed automatically.
    pub side: String,
    /// The shape of the outer fades (after the master).
    pub curve_in: Curve,
    pub curve_out: Curve,
    /// The first clip's gain (dB, into the chain) and repair.
    pub gain: f32,
    pub repair: Repair,
    /// More clips after the first (a split, an edit).
    pub clips: Vec<Clip>,
    /// The CD track start (index 1) relative to the start of the first
    /// clip (seconds): below 0 it starts in the gap or the previous
    /// track's tail, above 0 the audio before it is in the pregap (on
    /// track 1: a hidden track before track 1).
    pub marker: f64,
    /// Extended metadata (0.13).
    pub lyricist: String,
    pub iswc: String,
    pub publisher: String,
    pub explicit: bool,
    /// A cover for this track (empty: the album's).
    pub cover: String,
    /// Plugin inserts before this track's chain.
    pub inserts: Vec<Insert>,
    /// 0.15: the range the app loops while listening (seconds from the
    /// track's start); None: the loudest 15 seconds.
    pub listen_loop: Option<(f64, f64)>,
    /// 0.60: fixes for problem spots, each only in its range (seconds
    /// from the track's start), applied when the track is composed
    /// (`crate::spots`).
    pub spot_fixes: Vec<crate::spots::SpotFix>,
    /// 0.60: track markers. Each starts a new album track inside this
    /// track's continuous audio (one mix file holding two songs): the
    /// track is mastered as one piece and cut into album tracks only when
    /// the files are written. Sorted by time.
    pub markers: Vec<TrackMarker>,
    /// 0.60: the NIRUDAW project made from this mix ("OPEN MIX IN
    /// NIRUDAW"; an absolute folder, empty: none). Its exports are
    /// offered as a new mix for this track.
    pub nirudaw: String,
}

/// A track marker (0.60): where a new album track (a song) starts inside
/// a track's audio, and that song's own title, artist, composer and
/// ISRC. The audio before the first marker is the track's own song (its
/// title and ISRC).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackMarker {
    /// Seconds after the track's start (its first clip's start).
    pub at: f64,
    pub title: String,
    pub artist: String,
    pub composer: String,
    pub isrc: String,
}

/// A fade shape. `S` (a raised cosine) is what 0.12 used for every fade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    Linear,
    /// A quarter sine: equal power when two meet.
    Smooth,
    #[default]
    S,
    /// Exponential (dB-linear over 60 dB): slow start, natural fade-outs.
    Log,
}

impl Curve {
    pub const ALL: [Curve; 4] = [Curve::Linear, Curve::Smooth, Curve::S, Curve::Log];
    pub fn key(self) -> &'static str {
        match self {
            Curve::Linear => "linear",
            Curve::Smooth => "smooth",
            Curve::S => "s",
            Curve::Log => "log",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Curve::Linear => "Linear",
            Curve::Smooth => "Smooth",
            Curve::S => "S",
            Curve::Log => "Log",
        }
    }
    pub fn parse(s: &str) -> Curve {
        match s.trim().to_ascii_lowercase().as_str() {
            "linear" => Curve::Linear,
            "smooth" => Curve::Smooth,
            "log" => Curve::Log,
            _ => Curve::S,
        }
    }
    /// The gain of a fade in at `t` (0 to 1).
    pub fn gain(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Curve::Linear => t,
            Curve::Smooth => (t * std::f32::consts::FRAC_PI_2).sin(),
            Curve::S => {
                let g = (t * std::f32::consts::FRAC_PI_2).sin();
                g * g
            }
            Curve::Log => {
                if t <= 0.0 {
                    0.0
                } else {
                    // -60 dB at the start, then lifted to reach 0 exactly.
                    let g = 10f32.powf(-3.0 * (1.0 - t));
                    ((g - 0.001) / 0.999).max(0.0)
                }
            }
        }
    }
}

/// Non-destructive repair of a clip's source (NIRUSAMPLE's tools), done
/// when the clip is read; the file is never changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repair {
    /// Noise reduction (dB, 0 = off) and its sensitivity (0 to 100).
    pub denoise: f32,
    pub denoise_sens: f32,
    /// Where the noise is learned (seconds in the file; both 0: the
    /// quietest half second of the clip).
    pub noise_from: f64,
    pub noise_to: f64,
    /// Hum (Hz: 50 or 60, 0 = off, -1 = detect) and harmonics.
    pub dehum: f32,
    pub hum_harmonics: u32,
    /// De-click sensitivity (0 = off, 1 to 100).
    pub declick: f32,
    /// Restore an over-limited mix (0.15; 0 = off, 1 to 100):
    /// `crate::restore`.
    pub restore: f32,
}

impl Repair {
    pub fn active(&self) -> bool {
        self.denoise > 0.0 || self.dehum != 0.0 || self.declick > 0.0 || self.restore > 0.0
    }
}

/// A clip after the first one of a track.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub file: String,
    /// Edit points in the file (seconds; end 0 = to the end).
    pub start: f64,
    pub end: f64,
    /// Gain into the chain (dB).
    pub gain: f32,
    /// Where it starts after the previous clip ends (seconds): a gap
    /// above 0, a crossfade (overlap) below 0.
    pub pre: f64,
    /// The join with the previous clip: the fade length (seconds; an
    /// overlap is always faded over its whole length) and shape.
    pub fade: f64,
    pub curve: Curve,
    pub repair: Repair,
}

impl Default for Clip {
    fn default() -> Self {
        Clip {
            file: String::new(),
            start: 0.0,
            end: 0.0,
            gain: 0.0,
            pre: 0.0,
            fade: 0.01,
            curve: Curve::Smooth,
            repair: Repair::default(),
        }
    }
}

/// A plugin in an insert slot (hosted out of process by niruhost).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Insert {
    /// "clap" or "vst3".
    pub format: String,
    pub path: String,
    pub id: String,
    pub name: String,
    /// The plugin's state (base64).
    pub state: String,
    pub bypass: bool,
    /// Album inserts: after the NIRUMASTERLAB chain (else before it).
    pub post: bool,
}

/// A named version of the sound: the album chain and every track chain.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub name: String,
    pub preset: String,
    pub master: Vec<f32>,
    /// Per track (in order): trim, offset, tilt, low, air.
    pub tracks: Vec<[f32; 5]>,
}

/// A fixed album level (input and drive), taken from another project so
/// a second side or an EP is driven exactly like the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelLock {
    pub auto_in: f32,
    /// The drive into the limiter per deliverable (each has its own
    /// ceiling and chain profile): digital, CD, vinyl, tape.
    pub drive: f32,
    pub cd_drive: f32,
    pub vinyl_drive: f32,
    pub tape_drive: f32,
    /// Where it came from (a project file name), for the display.
    pub from: String,
}

impl Default for Track {
    fn default() -> Self {
        Track {
            file: String::new(),
            title: String::new(),
            artist: String::new(),
            composer: String::new(),
            isrc: String::new(),
            trim: 0.0,
            offset: 0.0,
            tilt: 0.0,
            low: 0.0,
            air: 0.0,
            gap: 2.0,
            crossfade: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            start: 0.0,
            end: 0.0,
            indexes: Vec::new(),
            side: String::new(),
            curve_in: Curve::S,
            curve_out: Curve::S,
            gain: 0.0,
            repair: Repair::default(),
            clips: Vec::new(),
            marker: 0.0,
            lyricist: String::new(),
            iswc: String::new(),
            publisher: String::new(),
            explicit: false,
            cover: String::new(),
            inserts: Vec::new(),
            listen_loop: None,
            markers: Vec::new(),
            nirudaw: String::new(),
            spot_fixes: Vec::new(),
        }
    }
}

impl Track {
    pub fn tone(&self) -> crate::chain::TrackTone {
        crate::chain::TrackTone {
            trim_db: self.trim,
            tilt_db: self.tilt,
            low_db: self.low,
            air_db: self.air,
            ..Default::default()
        }
    }

    /// Every clip, the first one included (the first clip's join fields
    /// are unused).
    pub fn all_clips(&self) -> Vec<Clip> {
        let mut v = Vec::with_capacity(1 + self.clips.len());
        v.push(Clip {
            file: self.file.clone(),
            start: self.start,
            end: self.end,
            gain: self.gain,
            pre: 0.0,
            fade: 0.0,
            curve: Curve::Smooth,
            repair: self.repair.clone(),
        });
        v.extend(self.clips.iter().cloned());
        v
    }

    /// Set every clip (at least one).
    pub fn set_all_clips(&mut self, mut v: Vec<Clip>) {
        if v.is_empty() {
            return;
        }
        let first = v.remove(0);
        self.file = first.file;
        self.start = first.start;
        self.end = first.end;
        self.gain = first.gain;
        self.repair = first.repair;
        self.clips = v;
    }

    /// The track chain values a snapshot keeps.
    pub fn chain(&self) -> [f32; 5] {
        [self.trim, self.offset, self.tilt, self.low, self.air]
    }

    pub fn set_chain(&mut self, c: [f32; 5]) {
        self.trim = c[0];
        self.offset = c[1];
        self.tilt = c[2];
        self.low = c[3];
        self.air = c[4];
    }

    /// How many album tracks (songs) this track holds: 1 plus its
    /// markers.
    pub fn songs(&self) -> usize {
        1 + self.markers.len()
    }

    /// Song `k`'s title (0: the track's own name, else its marker's
    /// title, or "<name> (part k+1)" when it has none).
    pub fn song_title(&self, k: usize) -> String {
        if k == 0 {
            return self.name();
        }
        match self.markers.get(k - 1) {
            Some(m) if !m.title.trim().is_empty() => m.title.clone(),
            _ => format!("{} (part {})", self.name(), k + 1),
        }
    }

    /// Keep the markers sorted, inside the track (`len` seconds; 0:
    /// unknown) and at least 0.5 s apart.
    pub fn tidy_markers(&mut self, len: f64) {
        self.markers.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut out: Vec<TrackMarker> = Vec::new();
        for m in self.markers.drain(..) {
            if m.at < 0.5 || (len > 0.0 && m.at > len - 0.5) {
                continue;
            }
            if out.last().is_some_and(|l| m.at - l.at < 0.5) {
                continue;
            }
            out.push(m);
        }
        self.markers = out;
    }

    /// The name to show: the title, else the file name without extension.
    pub fn name(&self) -> String {
        if !self.title.trim().is_empty() {
            return self.title.clone();
        }
        Path::new(&self.file)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Deliver {
    /// The output folder (relative to the project file).
    pub folder: String,
    pub digital: bool,
    pub digital_rate: u32,
    pub digital_bits: u32,
    pub wav: bool,
    pub flac: bool,
    pub mp3: bool,
    /// "V0" or "320".
    pub mp3_mode: String,
    /// True-peak ceiling for digital (dBTP); 0: automatic (-1, or -2 for
    /// masters louder than -10 LUFS).
    pub digital_ceiling: f32,
    pub cd: bool,
    pub ddp: bool,
    pub cue: bool,
    pub cd_text: bool,
    /// CD ceiling (dBTP).
    pub cd_ceiling: f32,
    pub vinyl: bool,
    /// 7, 10 or 12 inch.
    pub vinyl_size: u32,
    /// 33 or 45.
    pub vinyl_rpm: u32,
    pub tape: bool,
    /// "C46", "C60", "C90", "Reel 15 ips", "Reel 7.5 ips".
    pub tape_kind: String,
    /// The level of 0 VU in dBFS for the reference tones.
    pub tape_zero_vu: f32,
    pub tape_tones: bool,
    /// 0.13: AAC (M4A) and Opus (Ogg) through ffmpeg, their bit rates
    /// (kbit/s), the file name template ("{n} {title}": see
    /// `render::name_from_template`), the whole album as one file with
    /// track markers (WAV cue chunk and a CUE sheet), an "Apple Digital
    /// Masters"-style check report (an approximation) and the plant
    /// documents (PQ sheet, ISRC list, label copy) with the CD.
    pub aac: bool,
    pub aac_kbps: u32,
    pub opus: bool,
    pub opus_kbps: u32,
    pub name_template: String,
    pub album_file: bool,
    pub adm_report: bool,
    pub plant_docs: bool,
    /// 0.60: plain ASCII file and folder names ("Čachtice" written as
    /// "Cachtice"; the tags keep every character). On by default.
    pub ascii_names: bool,
}

/// File names as 0.12 wrote them: "01 Title".
pub const DEFAULT_NAME_TEMPLATE: &str = "{n} {title}";

impl Default for Deliver {
    fn default() -> Self {
        Deliver {
            folder: "Deliverables".into(),
            digital: true,
            digital_rate: 48000,
            digital_bits: 24,
            wav: true,
            flac: true,
            mp3: true,
            mp3_mode: "V0".into(),
            digital_ceiling: 0.0,
            cd: true,
            ddp: true,
            cue: true,
            cd_text: true,
            cd_ceiling: -0.5,
            vinyl: false,
            vinyl_size: 12,
            vinyl_rpm: 33,
            tape: false,
            tape_kind: "C60".into(),
            tape_zero_vu: -18.0,
            tape_tones: true,
            aac: false,
            aac_kbps: 256,
            opus: false,
            opus_kbps: 160,
            name_template: DEFAULT_NAME_TEMPLATE.into(),
            album_file: false,
            adm_report: false,
            plant_docs: true,
            ascii_names: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// Where the project lives (None until saved).
    pub path: Option<PathBuf>,
    pub album: Album,
    /// The album chain: one value per parameter.
    pub master: Vec<f32>,
    /// The preset the master settings came from.
    pub preset: String,
    pub tracks: Vec<Track>,
    /// Reference tracks for A/B (files).
    pub references: Vec<String>,
    /// 0.15: the reference chosen in the list (written as `selected =
    /// true` on its entry when it is not the first).
    pub reference_sel: usize,
    pub deliver: Deliver,
    /// 0.13: named versions of the sound.
    pub snapshots: Vec<Snapshot>,
    /// Album inserts (`Insert::post`: after the NIRUMASTERLAB chain).
    pub inserts: Vec<Insert>,
    /// A fixed album level from another project.
    pub level_lock: Option<LevelLock>,
    /// A folder watched for new mix versions (empty: none).
    pub watch: String,
    /// The tonal balance target (a preset category; empty: the preset's).
    pub style: String,
    /// 0.14: the reference match (tonal balance and loudness).
    pub matched: Match,
    /// 0.60: the five-step flow's choices (`[flow]`) and the versions
    /// (`[[version]]`).
    pub flow: crate::flow::Flow,
    pub versions: Vec<crate::versions::Version>,
    /// 0.60: notes for the job, in order (`[[note]]`): the client's
    /// feedback read on Start's DELIVER step, special requests from a
    /// brief and things to check from AI ASSIST, at a time in a song or
    /// about a whole song or the release.
    pub notes: Vec<Note>,
}

/// A reference match (`refmatch`): the curve's gains at full amount, the
/// amount, and what was matched.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Match {
    /// One gain per `blocks::MATCH_BANDS` (dB); empty: no match.
    pub gains: Vec<f32>,
    /// 0 to 1.
    pub amount: f32,
    /// The reference: a file, a folder or a project.
    pub source: String,
    /// The reference's integrated loudness (LUFS; -inf when unknown).
    pub lufs: f32,
    /// The loudness target before the match (the amount moves from it).
    pub base_lufs: f32,
}

impl Match {
    pub fn active(&self) -> bool {
        self.amount > 0.0 && self.gains.iter().any(|g| *g != 0.0)
    }

    /// The gains as the chain applies them.
    pub fn db(&self) -> [f32; crate::blocks::MATCH_BANDS] {
        if self.active() {
            crate::refmatch::scaled(&self.gains, self.amount)
        } else {
            [0.0; crate::blocks::MATCH_BANDS]
        }
    }
}

impl Default for Project {
    fn default() -> Self {
        Project {
            path: None,
            album: Album::default(),
            master: params::defaults(),
            preset: String::new(),
            tracks: Vec::new(),
            references: Vec::new(),
            reference_sel: 0,
            deliver: Deliver::default(),
            snapshots: Vec::new(),
            inserts: Vec::new(),
            level_lock: None,
            watch: String::new(),
            style: String::new(),
            matched: Match::default(),
            flow: Default::default(),
            versions: Vec::new(),
            notes: Vec::new(),
        }
    }
}

/// `path` relative to `base` when they share a root ("../Mixes/a.wav"),
/// else absolute.
pub fn relative(path: &Path, base: &Path) -> String {
    let p: Vec<Component> = path.components().collect();
    let b: Vec<Component> = base.components().collect();
    if p.first() != b.first() || !path.is_absolute() {
        return path.to_string_lossy().to_string();
    }
    let common = p.iter().zip(b.iter()).take_while(|(a, b)| a == b).count();
    // Only climb a little: far away files keep their absolute path.
    if b.len() - common > 3 {
        return path.to_string_lossy().to_string();
    }
    let mut out = PathBuf::new();
    for _ in common..b.len() {
        out.push("..");
    }
    for c in &p[common..] {
        out.push(c.as_os_str());
    }
    out.to_string_lossy().to_string()
}

impl Project {
    /// The folder relative paths start from.
    pub fn base(&self) -> PathBuf {
        self.path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
    }

    /// A path from the project as an absolute path (`~/` works too).
    pub fn resolve(&self, p: &str) -> PathBuf {
        if p.is_empty() {
            return PathBuf::new();
        }
        if let Some(rest) = p.strip_prefix("~/") {
            if let Some(h) = std::env::var_os("HOME") {
                return PathBuf::from(h).join(rest);
            }
        }
        let path = Path::new(p);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.base().join(path)
        }
    }

    /// Track `i`'s chain settings with the album's reference match.
    pub fn tone_of(&self, i: usize) -> crate::chain::TrackTone {
        let mut t = self.tracks.get(i).map(|t| t.tone()).unwrap_or_default();
        t.match_db = self.matched.db();
        t
    }

    pub fn track_path(&self, i: usize) -> PathBuf {
        self.tracks
            .get(i)
            .map(|t| self.resolve(&t.file))
            .unwrap_or_default()
    }

    /// The deliverables folder.
    pub fn out_dir(&self) -> PathBuf {
        self.resolve(&self.deliver.folder)
    }

    /// The text of the project file.
    pub fn to_toml(&self) -> String {
        let base = self.base();
        let rel = |p: &str| -> String {
            if p.is_empty() {
                return String::new();
            }
            let abs = self.resolve(p);
            relative(&abs, &base)
        };
        let mut o = String::new();
        o.push_str("# NIRUMASTERLAB project. Plain TOML: safe to edit by hand.\n");
        o.push_str(&format!("format = {FORMAT}\n"));
        let a = &self.album;
        o.push_str("\n[album]\n");
        for (k, v) in [
            ("title", &a.title),
            ("artist", &a.artist),
            ("genre", &a.genre),
            ("year", &a.year),
            ("upc", &a.upc),
            ("copyright", &a.copyright),
            ("comment", &a.comment),
        ] {
            o.push_str(&format!("{k} = {}\n", quote(v)));
        }
        o.push_str(&format!("cover = {}\n", quote(&rel(&a.cover))));
        for (k, v) in [
            ("label", &a.label),
            ("catalog", &a.catalog),
            ("release_date", &a.release_date),
            ("publisher", &a.publisher),
            ("p_line", &a.p_line),
            ("kind", &a.kind),
        ] {
            if !v.is_empty() {
                o.push_str(&format!("{k} = {}\n", quote(v)));
            }
        }
        if !self.watch.is_empty() || !self.style.is_empty() {
            o.push_str("\n[project]\n");
            if !self.watch.is_empty() {
                o.push_str(&format!("watch = {}\n", quote(&rel(&self.watch))));
            }
            if !self.style.is_empty() {
                o.push_str(&format!("style = {}\n", quote(&self.style)));
            }
        }
        o.push_str("\n# The album chain: the same keys as a NIRUMASTERLAB preset.\n[master]\n");
        o.push_str(&format!("preset = {}\n", quote(&self.preset)));
        for (i, p) in PARAMS.iter().enumerate() {
            let v = self.master.get(i).copied().unwrap_or(p.default);
            o.push_str(&format!("{} = {}\n", p.key, num(p.sanitize(v) as f64)));
        }
        let d = &self.deliver;
        o.push_str("\n[deliver]\n");
        // "~/Music/Masters" stays as written (it follows the user's home).
        let folder = if d.folder.starts_with("~/") {
            d.folder.clone()
        } else {
            rel(&d.folder)
        };
        o.push_str(&format!("folder = {}\n", quote(&folder)));
        let b = |x: bool| if x { "true" } else { "false" };
        o.push_str(&format!(
            "digital = {}\ndigital_rate = {}\ndigital_bits = {}\nwav = {}\nflac = {}\nmp3 = {}\nmp3_mode = {}\ndigital_ceiling = {}\n",
            b(d.digital),
            d.digital_rate,
            d.digital_bits,
            b(d.wav),
            b(d.flac),
            b(d.mp3),
            quote(&d.mp3_mode),
            num(d.digital_ceiling as f64)
        ));
        o.push_str(&format!(
            "cd = {}\nddp = {}\ncue = {}\ncd_text = {}\ncd_ceiling = {}\n",
            b(d.cd),
            b(d.ddp),
            b(d.cue),
            b(d.cd_text),
            num(d.cd_ceiling as f64)
        ));
        o.push_str(&format!(
            "vinyl = {}\nvinyl_size = {}\nvinyl_rpm = {}\n",
            b(d.vinyl),
            d.vinyl_size,
            d.vinyl_rpm
        ));
        o.push_str(&format!(
            "tape = {}\ntape_kind = {}\ntape_zero_vu = {}\ntape_tones = {}\n",
            b(d.tape),
            quote(&d.tape_kind),
            num(d.tape_zero_vu as f64),
            b(d.tape_tones)
        ));
        o.push_str(&format!(
            "aac = {}\naac_kbps = {}\nopus = {}\nopus_kbps = {}\nname_template = {}\nalbum_file = {}\nadm_report = {}\nplant_docs = {}\n",
            b(d.aac),
            d.aac_kbps,
            b(d.opus),
            d.opus_kbps,
            quote(&d.name_template),
            b(d.album_file),
            b(d.adm_report),
            b(d.plant_docs)
        ));
        if !d.ascii_names {
            o.push_str("ascii_names = false\n");
        }
        if let Some(l) = &self.level_lock {
            o.push_str("\n# The album level taken from another project.\n[level_lock]\n");
            o.push_str(&format!(
                "auto_in = {}\ndrive = {}\ncd_drive = {}\nvinyl_drive = {}\ntape_drive = {}\nfrom = {}\n",
                num(l.auto_in as f64),
                num(l.drive as f64),
                num(l.cd_drive as f64),
                num(l.vinyl_drive as f64),
                num(l.tape_drive as f64),
                quote(&l.from)
            ));
        }
        if !self.matched.gains.is_empty() {
            let m = &self.matched;
            o.push_str("\n# The reference match: EQ gains (dB) at full amount.\n[match]\n");
            let g: Vec<f64> = m.gains.iter().map(|v| *v as f64).collect();
            o.push_str(&format!("gains = {}\n", toml::nums(&g)));
            o.push_str(&format!("amount = {}\n", num(m.amount as f64)));
            o.push_str(&format!("source = {}\n", quote(&rel(&m.source))));
            if m.lufs.is_finite() {
                o.push_str(&format!("lufs = {}\n", num(m.lufs as f64)));
            }
            o.push_str(&format!("base_lufs = {}\n", num(m.base_lufs as f64)));
        }
        for t in &self.tracks {
            o.push_str("\n[[track]]\n");
            o.push_str(&format!("file = {}\n", quote(&rel(&t.file))));
            for (k, v) in [
                ("title", &t.title),
                ("artist", &t.artist),
                ("composer", &t.composer),
                ("isrc", &t.isrc),
                ("side", &t.side),
            ] {
                if !v.is_empty() {
                    o.push_str(&format!("{k} = {}\n", quote(v)));
                }
            }
            for (k, v, def) in [
                ("trim", t.trim as f64, 0.0),
                ("offset", t.offset as f64, 0.0),
                ("tilt", t.tilt as f64, 0.0),
                ("low", t.low as f64, 0.0),
                ("air", t.air as f64, 0.0),
                ("gap", t.gap, f64::NAN),
                ("crossfade", t.crossfade, 0.0),
                ("fade_in", t.fade_in, 0.0),
                ("fade_out", t.fade_out, 0.0),
                ("start", t.start, 0.0),
                ("end", t.end, 0.0),
            ] {
                if v != def {
                    o.push_str(&format!("{k} = {}\n", num(v)));
                }
            }
            if !t.indexes.is_empty() {
                o.push_str(&format!("indexes = {}\n", toml::nums(&t.indexes)));
            }
            for (k, v) in [
                ("lyricist", &t.lyricist),
                ("iswc", &t.iswc),
                ("publisher", &t.publisher),
            ] {
                if !v.is_empty() {
                    o.push_str(&format!("{k} = {}\n", quote(v)));
                }
            }
            if !t.cover.is_empty() {
                o.push_str(&format!("cover = {}\n", quote(&rel(&t.cover))));
            }
            if t.explicit {
                o.push_str("explicit = true\n");
            }
            if t.marker != 0.0 {
                o.push_str(&format!("marker = {}\n", num(t.marker)));
            }
            if let Some((a, b)) = t.listen_loop {
                o.push_str(&format!("loop = {}\n", toml::nums(&[a, b])));
            }
            if !t.nirudaw.is_empty() {
                o.push_str(&format!("nirudaw = {}\n", quote(&t.nirudaw)));
            }
            if !t.spot_fixes.is_empty() {
                let v: Vec<String> = t.spot_fixes.iter().map(|f| quote(&f.to_text())).collect();
                o.push_str(&format!("spot_fixes = [{}]\n", v.join(", ")));
            }
            if t.gain != 0.0 {
                o.push_str(&format!("gain = {}\n", num(t.gain as f64)));
            }
            if t.curve_in != Curve::S {
                o.push_str(&format!("curve_in = {}\n", quote(t.curve_in.key())));
            }
            if t.curve_out != Curve::S {
                o.push_str(&format!("curve_out = {}\n", quote(t.curve_out.key())));
            }
            write_repair(&mut o, &t.repair);
            for c in &t.clips {
                o.push_str("\n[[track.clip]]\n");
                o.push_str(&format!("file = {}\n", quote(&rel(&c.file))));
                for (k, v) in [
                    ("start", c.start),
                    ("end", c.end),
                    ("gain", c.gain as f64),
                    ("pre", c.pre),
                    ("fade", c.fade),
                ] {
                    o.push_str(&format!("{k} = {}\n", num(v)));
                }
                o.push_str(&format!("curve = {}\n", quote(c.curve.key())));
                write_repair(&mut o, &c.repair);
            }
            for ins in &t.inserts {
                o.push_str("\n[[track.insert]]\n");
                write_insert(&mut o, ins, &rel);
            }
            for m in &t.markers {
                o.push_str("\n[[track.marker]]\n");
                o.push_str(&format!("at = {}\n", num(m.at)));
                for (k, v) in [
                    ("title", &m.title),
                    ("artist", &m.artist),
                    ("composer", &m.composer),
                    ("isrc", &m.isrc),
                ] {
                    if !v.is_empty() {
                        o.push_str(&format!("{k} = {}\n", quote(v)));
                    }
                }
            }
        }
        for ins in &self.inserts {
            o.push_str("\n[[insert]]\n");
            write_insert(&mut o, ins, &rel);
        }
        for snap in &self.snapshots {
            o.push_str("\n[[snapshot]]\n");
            o.push_str(&format!("name = {}\n", quote(&snap.name)));
            o.push_str(&format!("preset = {}\n", quote(&snap.preset)));
            for (i, p) in PARAMS.iter().enumerate() {
                let v = snap.master.get(i).copied().unwrap_or(p.default);
                o.push_str(&format!("{} = {}\n", p.key, num(p.sanitize(v) as f64)));
            }
            let flat: Vec<f64> = snap
                .tracks
                .iter()
                .flat_map(|c| c.iter().map(|v| *v as f64))
                .collect();
            o.push_str(&format!("track_chains = {}\n", toml::nums(&flat)));
        }
        for (k, r) in self.references.iter().enumerate() {
            o.push_str("\n[[reference]]\n");
            o.push_str(&format!("file = {}\n", quote(&rel(r))));
            if k == self.reference_sel && k > 0 {
                o.push_str("selected = true\n");
            }
        }
        o.push_str(&self.flow.to_toml());
        for n in &self.notes {
            o.push_str(&n.to_toml());
        }
        for v in &self.versions {
            o.push_str(&v.to_toml());
        }
        o
    }

    /// Read a project; `path` is where it was read from (for relative paths).
    pub fn from_toml(text: &str, path: Option<&Path>) -> Result<Project, String> {
        let doc = toml::parse(text)?;
        let top = doc.table("").cloned().unwrap_or_default();
        let format = top.num("format", 1.0) as u32;
        if format > FORMAT {
            return Err(format!(
                "this project was saved by a newer NIRUMASTERLAB (format {format})"
            ));
        }
        let mut p = Project {
            path: path.map(Path::to_path_buf),
            ..Default::default()
        };
        if let Some(a) = doc.table("album") {
            p.album = Album {
                title: a.str("title"),
                artist: a.str("artist"),
                genre: a.str("genre"),
                year: match a.get("year") {
                    Some(toml::Value::Num(n)) => format!("{}", *n as i64),
                    _ => a.str("year"),
                },
                upc: a.str("upc"),
                copyright: a.str("copyright"),
                comment: a.str("comment"),
                cover: a.str("cover"),
                label: a.str("label"),
                catalog: a.str("catalog"),
                release_date: a.str("release_date"),
                publisher: a.str("publisher"),
                p_line: a.str("p_line"),
                kind: a.str("kind"),
            };
        }
        if let Some(t) = doc.table("project") {
            p.watch = t.str("watch");
            p.style = t.str("style");
        }
        if let Some(m) = doc.table("master") {
            p.preset = m.str("preset");
            read_params(m, &mut p.master);
        }
        if let Some(d) = doc.table("deliver") {
            let def = Deliver::default();
            p.deliver = Deliver {
                folder: if d.str("folder").is_empty() {
                    def.folder.clone()
                } else {
                    d.str("folder")
                },
                digital: d.bool("digital", def.digital),
                digital_rate: d.num("digital_rate", def.digital_rate as f64) as u32,
                digital_bits: d.num("digital_bits", def.digital_bits as f64) as u32,
                wav: d.bool("wav", def.wav),
                flac: d.bool("flac", def.flac),
                mp3: d.bool("mp3", def.mp3),
                mp3_mode: if d.str("mp3_mode").is_empty() {
                    def.mp3_mode.clone()
                } else {
                    d.str("mp3_mode")
                },
                digital_ceiling: d.num("digital_ceiling", def.digital_ceiling as f64) as f32,
                cd: d.bool("cd", def.cd),
                ddp: d.bool("ddp", def.ddp),
                cue: d.bool("cue", def.cue),
                cd_text: d.bool("cd_text", def.cd_text),
                cd_ceiling: d.num("cd_ceiling", def.cd_ceiling as f64) as f32,
                vinyl: d.bool("vinyl", def.vinyl),
                vinyl_size: d.num("vinyl_size", def.vinyl_size as f64) as u32,
                vinyl_rpm: d.num("vinyl_rpm", def.vinyl_rpm as f64) as u32,
                tape: d.bool("tape", def.tape),
                tape_kind: if d.str("tape_kind").is_empty() {
                    def.tape_kind.clone()
                } else {
                    d.str("tape_kind")
                },
                tape_zero_vu: d.num("tape_zero_vu", def.tape_zero_vu as f64) as f32,
                tape_tones: d.bool("tape_tones", def.tape_tones),
                aac: d.bool("aac", def.aac),
                aac_kbps: (d.num("aac_kbps", def.aac_kbps as f64) as u32).clamp(64, 512),
                opus: d.bool("opus", def.opus),
                opus_kbps: (d.num("opus_kbps", def.opus_kbps as f64) as u32).clamp(32, 512),
                name_template: if d.str("name_template").trim().is_empty() {
                    def.name_template.clone()
                } else {
                    d.str("name_template")
                },
                album_file: d.bool("album_file", def.album_file),
                adm_report: d.bool("adm_report", def.adm_report),
                plant_docs: d.bool("plant_docs", def.plant_docs),
                ascii_names: d.bool("ascii_names", def.ascii_names),
            };
        }
        if let Some(l) = doc.table("level_lock") {
            p.level_lock = Some(LevelLock {
                auto_in: l.num("auto_in", 0.0) as f32,
                drive: l.num("drive", 0.0) as f32,
                cd_drive: l.num("cd_drive", l.num("drive", 0.0)) as f32,
                vinyl_drive: l.num("vinyl_drive", l.num("drive", 0.0)) as f32,
                tape_drive: l.num("tape_drive", l.num("drive", 0.0)) as f32,
                from: l.str("from"),
            });
        }
        if let Some(m) = doc.table("match") {
            let gains: Vec<f32> = m
                .nums("gains")
                .iter()
                .take(crate::blocks::MATCH_BANDS)
                .map(|v| (*v as f32).clamp(-12.0, 12.0))
                .collect();
            p.matched = Match {
                gains,
                amount: (m.num("amount", 1.0) as f32).clamp(0.0, 1.0),
                source: m.str("source"),
                lufs: m.num("lufs", f64::NEG_INFINITY) as f32,
                base_lufs: m.num("base_lufs", -14.0) as f32,
            };
        }
        // Tables in order: a [[track.clip]] or [[track.insert]] belongs to
        // the [[track]] before it.
        for t in doc.tables.iter() {
            match (t.name.as_str(), t.array) {
                ("track", true) => p.tracks.push(read_track(t)),
                ("track.clip", true) => {
                    if let Some(tr) = p.tracks.last_mut() {
                        tr.clips.push(Clip {
                            file: t.str("file"),
                            start: t.num("start", 0.0).max(0.0),
                            end: t.num("end", 0.0).max(0.0),
                            gain: t.num("gain", 0.0) as f32,
                            pre: t.num("pre", 0.0),
                            fade: t.num("fade", 0.01).max(0.0),
                            curve: Curve::parse(&t.str("curve")),
                            repair: read_repair(t),
                        });
                    }
                }
                ("track.insert", true) => {
                    if let Some(tr) = p.tracks.last_mut() {
                        tr.inserts.push(read_insert(t));
                    }
                }
                ("track.marker", true) => {
                    if let Some(tr) = p.tracks.last_mut() {
                        tr.markers.push(TrackMarker {
                            at: t.num("at", 0.0),
                            title: t.str("title"),
                            artist: t.str("artist"),
                            composer: t.str("composer"),
                            isrc: t.str("isrc"),
                        });
                        tr.tidy_markers(0.0);
                    }
                }
                ("insert", true) => p.inserts.push(read_insert(t)),
                ("flow", false) => p.flow = crate::flow::Flow::from_table(t),
                ("version", true) => p.versions.push(crate::versions::Version::from_table(t)),
                ("note", true) => p.notes.push(Note::from_table(t)),
                ("snapshot", true) => {
                    let mut master = params::defaults();
                    read_params(t, &mut master);
                    let flat = t.nums("track_chains");
                    let tracks = flat
                        .chunks_exact(5)
                        .map(|c| {
                            [
                                c[0] as f32,
                                c[1] as f32,
                                c[2] as f32,
                                c[3] as f32,
                                c[4] as f32,
                            ]
                        })
                        .collect();
                    p.snapshots.push(Snapshot {
                        name: t.str("name"),
                        preset: t.str("preset"),
                        master,
                        tracks,
                    });
                }
                _ => {}
            }
        }
        for r in doc.array("reference") {
            let f = r.str("file");
            if !f.is_empty() {
                if r.bool("selected", false) {
                    p.reference_sel = p.references.len();
                }
                p.references.push(f);
            }
        }
        Ok(p)
    }

    pub fn load(path: &Path) -> Result<Project, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        };
        Project::from_toml(&text, Some(&abs))
    }

    /// Save to `path` (atomically), making stored paths relative to it.
    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        // Resolve every path against the old location first.
        let abs_tracks: Vec<PathBuf> = (0..self.tracks.len()).map(|i| self.track_path(i)).collect();
        let abs_refs: Vec<PathBuf> = self.references.iter().map(|r| self.resolve(r)).collect();
        // Clips, covers, inserts and the watch folder too.
        let abs = |s: &str| -> String {
            if s.is_empty() {
                String::new()
            } else {
                self.resolve(s).to_string_lossy().to_string()
            }
        };
        let extra: Vec<(Vec<String>, String, Vec<String>)> = self
            .tracks
            .iter()
            .map(|t| {
                (
                    t.clips.iter().map(|c| abs(&c.file)).collect(),
                    abs(&t.cover),
                    t.inserts.iter().map(|i| abs(&i.path)).collect(),
                )
            })
            .collect();
        let album_inserts: Vec<String> = self.inserts.iter().map(|i| abs(&i.path)).collect();
        let watch = abs(&self.watch);
        let match_src = abs(&self.matched.source);
        let cover = if self.album.cover.is_empty() {
            None
        } else {
            Some(self.resolve(&self.album.cover))
        };
        // A relative output folder of a project never saved stays relative
        // to wherever the project is saved.
        let home_folder = self.deliver.folder.starts_with("~/");
        let folder = if home_folder
            || (self.path.is_none() && Path::new(&self.deliver.folder).is_relative())
        {
            PathBuf::from(&self.deliver.folder)
        } else {
            self.out_dir()
        };
        self.path = Some(path.to_path_buf());
        for (t, a) in self.tracks.iter_mut().zip(abs_tracks) {
            t.file = a.to_string_lossy().to_string();
        }
        for (t, (clips, cover, ins)) in self.tracks.iter_mut().zip(extra) {
            for (c, f) in t.clips.iter_mut().zip(clips) {
                c.file = f;
            }
            t.cover = cover;
            for (i, f) in t.inserts.iter_mut().zip(ins) {
                i.path = f;
            }
        }
        for (i, f) in self.inserts.iter_mut().zip(album_inserts) {
            i.path = f;
        }
        self.watch = watch;
        self.matched.source = match_src;
        self.references = abs_refs
            .iter()
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        if let Some(c) = cover {
            self.album.cover = c.to_string_lossy().to_string();
        }
        self.deliver.folder = if home_folder || folder.is_absolute() {
            folder.to_string_lossy().to_string()
        } else {
            path.parent()
                .unwrap_or(Path::new("."))
                .join(&folder)
                .to_string_lossy()
                .to_string()
        };
        let text = self.to_toml();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("nmlab.part");
        std::fs::write(&tmp, &text).map_err(|e| format!("cannot write: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("cannot write: {e}"))?;
        // Keep the in-memory paths as written (relative).
        if let Ok(p) = Project::from_toml(&text, Some(path)) {
            self.tracks = p.tracks;
            self.references = p.references;
            self.inserts = p.inserts;
            self.watch = p.watch;
            self.matched.source = p.matched.source;
            self.album.cover = p.album.cover;
            self.deliver.folder = p.deliver.folder;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- templates

/// Templates: everything but the audio (the album chain, loudness
/// targets, deliverables and side lengths, dither, export settings,
/// album inserts and metadata defaults such as the artist, label and
/// copyright lines). Plain project files without tracks, `.nmlabt`.
impl Project {
    /// The album tracks (songs) in order (0.60): (track, song of it).
    /// A track with markers holds more than one.
    pub fn songs(&self) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        for (i, t) in self.tracks.iter().enumerate() {
            for k in 0..t.songs() {
                v.push((i, k));
            }
        }
        v
    }

    /// The album track number (1 based) of song `k` of track `i`.
    pub fn song_number(&self, i: usize, k: usize) -> usize {
        self.tracks.iter().take(i).map(Track::songs).sum::<usize>() + k + 1
    }

    /// The project as its album tracks (0.60): every track with markers
    /// becomes one track per song, carrying that song's title, artist,
    /// composer and ISRC and the CD index marks that fall in it (now
    /// after the song's start). The first song keeps the track's gap,
    /// crossfade and CD start; the others start right where the one
    /// before ends. Used to number, name and tag the files; the audio is
    /// mastered from the tracks as they are.
    pub fn by_song(&self) -> Project {
        let mut q = self.clone();
        q.tracks.clear();
        for t in &self.tracks {
            if t.markers.is_empty() {
                q.tracks.push(t.clone());
                continue;
            }
            // The songs' starts against index 1 (where the indexes count).
            let starts: Vec<f64> = std::iter::once(t.marker)
                .chain(t.markers.iter().map(|m| m.at))
                .collect();
            for k in 0..starts.len() {
                let from = starts[k] - t.marker;
                let to = starts.get(k + 1).map(|s| s - t.marker);
                let indexes: Vec<f64> = t
                    .indexes
                    .iter()
                    .filter(|x| **x > from && to.is_none_or(|e| **x < e))
                    .map(|x| {
                        let v = if k == 0 { *x } else { x - from };
                        (v * 75.0).round() / 75.0
                    })
                    .filter(|v| *v > 0.0)
                    .collect();
                let mut s = Track {
                    markers: Vec::new(),
                    indexes,
                    ..t.clone()
                };
                if k > 0 {
                    let m = &t.markers[k - 1];
                    s.title = t.song_title(k);
                    if !m.artist.trim().is_empty() {
                        s.artist = m.artist.clone();
                    }
                    s.composer = m.composer.clone();
                    s.isrc = m.isrc.clone();
                    s.lyricist.clear();
                    s.iswc.clear();
                    s.gap = 0.0;
                    s.crossfade = 0.0;
                    s.marker = 0.0;
                    s.fade_in = 0.0;
                }
                if k + 1 < starts.len() {
                    s.fade_out = 0.0;
                }
                q.tracks.push(s);
            }
        }
        q
    }
}

pub const TEMPLATE_EXT: &str = "nmlabt";

pub fn templates_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("nirux-audio/nirumasterlab/templates"))
}

/// Template names (file stems), sorted.
pub fn list_templates(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == TEMPLATE_EXT))
                .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|a| a.to_lowercase());
    v
}

impl Project {
    /// This project as a template (no audio, no per-release metadata).
    pub fn as_template(&self) -> Project {
        let mut t = self.clone();
        t.path = None;
        t.tracks.clear();
        t.references.clear();
        t.reference_sel = 0;
        t.snapshots.clear();
        t.level_lock = None;
        t.watch.clear();
        t.versions.clear();
        t.notes.clear();
        t.flow = Default::default();
        let a = &mut t.album;
        a.title.clear();
        a.upc.clear();
        a.catalog.clear();
        a.release_date.clear();
        a.cover.clear();
        a.year.clear();
        // A relative output folder stays relative to the next project.
        if Path::new(&t.deliver.folder).is_absolute() {
            t.deliver.folder = Deliver::default().folder;
        }
        t
    }

    /// Save as template `name` in `dir`.
    pub fn save_template(&self, dir: &Path, name: &str) -> Result<PathBuf, String> {
        let stem = crate::render::file_name(name.trim());
        if stem.is_empty() {
            return Err("a template needs a name".into());
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{stem}.{TEMPLATE_EXT}"));
        let text = self.as_template().to_toml();
        std::fs::write(&path, text).map_err(|e| format!("cannot write: {e}"))?;
        Ok(path)
    }

    /// A new, unsaved project from a template file.
    pub fn from_template(path: &Path) -> Result<Project, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut p = Project::from_toml(&text, None)?.as_template();
        p.path = None;
        Ok(p)
    }
}

fn read_params(m: &toml::Table, out: &mut [f32]) {
    for (i, info) in PARAMS.iter().enumerate() {
        match m.get(info.key) {
            Some(toml::Value::Num(v)) => out[i] = info.sanitize(*v as f32),
            Some(toml::Value::Str(s)) => {
                if let Some(v) = info.parse(s) {
                    out[i] = v;
                }
            }
            Some(toml::Value::Bool(b)) => out[i] = *b as u8 as f32,
            _ => {}
        }
    }
}

fn read_repair(t: &toml::Table) -> Repair {
    Repair {
        denoise: t.num("denoise", 0.0).clamp(0.0, 40.0) as f32,
        denoise_sens: t.num("denoise_sens", 50.0).clamp(0.0, 100.0) as f32,
        noise_from: t.num("noise_from", 0.0).max(0.0),
        noise_to: t.num("noise_to", 0.0).max(0.0),
        dehum: t.num("dehum", 0.0) as f32,
        hum_harmonics: t.num("hum_harmonics", 4.0).clamp(1.0, 16.0) as u32,
        declick: t.num("declick", 0.0).clamp(0.0, 100.0) as f32,
        restore: t.num("restore", 0.0).clamp(0.0, 100.0) as f32,
    }
}

fn write_repair(o: &mut String, r: &Repair) {
    if !r.active() {
        return;
    }
    o.push_str(&format!(
        "denoise = {}\ndenoise_sens = {}\nnoise_from = {}\nnoise_to = {}\ndehum = {}\nhum_harmonics = {}\ndeclick = {}\n",
        num(r.denoise as f64),
        num(r.denoise_sens as f64),
        num(r.noise_from),
        num(r.noise_to),
        num(r.dehum as f64),
        r.hum_harmonics,
        num(r.declick as f64)
    ));
    // Only when used: older versions read the file as before.
    if r.restore > 0.0 {
        o.push_str(&format!("restore = {}\n", num(r.restore as f64)));
    }
}

fn read_insert(t: &toml::Table) -> Insert {
    Insert {
        format: t.str("format"),
        path: t.str("path"),
        id: t.str("id"),
        name: t.str("name"),
        state: t.str("state"),
        bypass: t.bool("bypass", false),
        post: t.bool("post", false),
    }
}

fn write_insert(o: &mut String, i: &Insert, rel: &dyn Fn(&str) -> String) {
    o.push_str(&format!("format = {}\n", quote(&i.format)));
    o.push_str(&format!("path = {}\n", quote(&rel(&i.path))));
    o.push_str(&format!("id = {}\n", quote(&i.id)));
    o.push_str(&format!("name = {}\n", quote(&i.name)));
    o.push_str(&format!("bypass = {}\npost = {}\n", i.bypass, i.post));
    o.push_str(&format!("state = {}\n", quote(&i.state)));
}

fn read_track(t: &toml::Table) -> Track {
    let def = Track::default();
    Track {
        file: t.str("file"),
        title: t.str("title"),
        artist: t.str("artist"),
        composer: t.str("composer"),
        isrc: t.str("isrc"),
        trim: t.num("trim", 0.0) as f32,
        offset: t.num("offset", 0.0) as f32,
        tilt: t.num("tilt", 0.0) as f32,
        low: t.num("low", 0.0) as f32,
        air: t.num("air", 0.0) as f32,
        gap: t.num("gap", def.gap).max(0.0),
        crossfade: t.num("crossfade", 0.0).max(0.0),
        fade_in: t.num("fade_in", 0.0).max(0.0),
        fade_out: t.num("fade_out", 0.0).max(0.0),
        start: t.num("start", 0.0).max(0.0),
        end: t.num("end", 0.0).max(0.0),
        indexes: t.nums("indexes"),
        side: t.str("side"),
        curve_in: Curve::parse(&t.str("curve_in")),
        curve_out: Curve::parse(&t.str("curve_out")),
        gain: t.num("gain", 0.0) as f32,
        repair: read_repair(t),
        clips: Vec::new(),
        marker: t.num("marker", 0.0),
        lyricist: t.str("lyricist"),
        iswc: t.str("iswc"),
        publisher: t.str("publisher"),
        explicit: t.bool("explicit", false),
        cover: t.str("cover"),
        inserts: Vec::new(),
        listen_loop: match t.nums("loop").as_slice() {
            [a, b] if b > a && *a >= 0.0 => Some((*a, *b)),
            _ => None,
        },
        markers: Vec::new(),
        nirudaw: t.str("nirudaw"),
        spot_fixes: t
            .strs("spot_fixes")
            .iter()
            .filter_map(|s| crate::spots::SpotFix::parse(s))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load_round_trip_with_relative_paths() {
        let dir = std::env::temp_dir().join(format!("nmlab-proj-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Mixes")).unwrap();
        let mut p = Project::default();
        p.album.title = "Ashes \"of\" the Moor".into();
        p.album.year = "2026".into();
        p.album.upc = "0123456789012".into();
        p.master[params::LOUDNESS] = -16.0;
        p.master[params::TAPE] = 35.0;
        p.preset = "Funeral Doom Slow".into();
        p.tracks.push(Track {
            file: dir.join("Mixes/01 Intro.wav").to_string_lossy().to_string(),
            title: "Intro".into(),
            isrc: "SEABC2600001".into(),
            offset: -3.0,
            gap: 0.0,
            indexes: vec![12.5],
            ..Default::default()
        });
        p.tracks.push(Track {
            file: "/elsewhere/far/away/deep/b.flac".into(),
            crossfade: 1.5,
            side: "B".into(),
            spot_fixes: vec![
                crate::spots::SpotFix {
                    kind: crate::spots::FixKind::Lows,
                    start: 72.25,
                    end: 91.65,
                    amount: 4.0,
                },
                crate::spots::SpotFix {
                    kind: crate::spots::FixKind::Mono,
                    start: 61.2,
                    end: 64.8,
                    amount: 200.0,
                },
            ],
            ..Default::default()
        });
        p.references
            .push(dir.join("ref.wav").to_string_lossy().to_string());
        let file = dir.join("Album").join("album.nmlab");
        p.save(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("file = \"../Mixes/01 Intro.wav\""), "{text}");
        assert!(text.contains("/elsewhere/far/away/deep/b.flac"));
        assert!(
            text.contains("spot_fixes = [\"lows 72.25 91.65 4\", \"mono 61.2 64.8 200\"]"),
            "{text}"
        );
        let q = Project::load(&file).unwrap();
        assert_eq!(q.album, p.album);
        assert_eq!(q.master, p.master);
        assert_eq!(q.tracks, p.tracks);
        assert_eq!(q.deliver, p.deliver);
        assert_eq!(q.track_path(0), dir.join("Album/../Mixes/01 Intro.wav"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reference_list_and_choice_round_trip() {
        let mut p = Project::default();
        // No references, or the first chosen: the file is as before 0.15.
        let plain = p.to_toml();
        assert!(!plain.contains("selected"));
        p.references = vec!["/r/a.wav".into(), "/r/b.flac".into(), "/r/c.wav".into()];
        let first = p.to_toml();
        assert!(!first.contains("selected"));
        let back = Project::from_toml(&first, None).unwrap();
        assert_eq!(back.references, p.references);
        assert_eq!(back.reference_sel, 0);
        p.reference_sel = 2;
        let text = p.to_toml();
        assert_eq!(text.matches("selected = true").count(), 1);
        let back = Project::from_toml(&text, None).unwrap();
        assert_eq!(back.references, p.references);
        assert_eq!(back.reference_sel, 2);
        // A 0.14 project (no "selected") opens with the first chosen.
        let old = "format = 1\n\n[[reference]]\nfile = \"/r/a.wav\"\n\n[[reference]]\nfile = \"/r/b.wav\"\n";
        let o = Project::from_toml(old, None).unwrap();
        assert_eq!(o.references.len(), 2);
        assert_eq!(o.reference_sel, 0);
        assert_eq!(p.as_template().reference_sel, 0);
    }

    #[test]
    fn new_fields_round_trip() {
        let dir = std::env::temp_dir().join(format!("nmlab-proj2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = Project::default();
        p.album.title = "Åska över Mossen".into();
        p.album.label = "Nattlig".into();
        p.album.catalog = "NAT-013".into();
        p.album.release_date = "2026-12-24".into();
        p.album.p_line = "2026 Nattlig".into();
        p.watch = dir.join("Renders").to_string_lossy().to_string();
        p.style = "Doom".into();
        p.level_lock = Some(LevelLock {
            auto_in: 3.5,
            drive: 2.25,
            cd_drive: 2.5,
            vinyl_drive: 1.0,
            tape_drive: 0.5,
            from: "Side A.nmlab".into(),
        });
        p.deliver.aac = true;
        p.deliver.opus = true;
        p.deliver.name_template = "{n} {artist} - {title}".into();
        let mut t = Track {
            file: dir.join("a.wav").to_string_lossy().to_string(),
            title: "Ash".into(),
            marker: 1.5,
            gain: -1.5,
            curve_out: Curve::Log,
            lyricist: "L".into(),
            iswc: "T-345246800-1".into(),
            explicit: true,
            ..Default::default()
        };
        t.repair.declick = 40.0;
        t.clips.push(Clip {
            file: dir.join("b.wav").to_string_lossy().to_string(),
            start: 10.0,
            end: 20.5,
            gain: 2.0,
            pre: -1.25,
            fade: 1.25,
            curve: Curve::Linear,
            repair: Repair {
                dehum: 50.0,
                hum_harmonics: 6,
                ..Default::default()
            },
        });
        t.inserts.push(Insert {
            format: "clap".into(),
            path: "/usr/lib/clap/x.clap".into(),
            id: "com.x".into(),
            name: "X".into(),
            state: "AAEC".into(),
            bypass: true,
            post: false,
        });
        p.tracks.push(t);
        p.tracks.push(Track::default());
        p.inserts.push(Insert {
            format: "vst3".into(),
            path: "/usr/lib/vst3/y.vst3".into(),
            post: true,
            ..Default::default()
        });
        p.snapshots.push(Snapshot {
            name: "Warmer".into(),
            preset: "Doom Weight".into(),
            master: params::defaults(),
            tracks: vec![[1.0, -1.0, 0.5, 0.0, 0.25], [0.0; 5]],
        });
        let file = dir.join("p.nmlab");
        p.save(&file).unwrap();
        let q = Project::load(&file).unwrap();
        assert_eq!(q.album, p.album);
        assert_eq!(q.tracks, p.tracks);
        assert_eq!(q.inserts, p.inserts);
        assert_eq!(q.snapshots, p.snapshots);
        assert_eq!(q.level_lock, p.level_lock);
        assert_eq!(q.deliver, p.deliver);
        assert_eq!(q.style, "Doom");
        assert_eq!(q.resolve(&q.watch), dir.join("Renders"));
        // A template keeps the sound and the deliverables, not the audio.
        let tdir = dir.join("templates");
        let tp = q.save_template(&tdir, "Doom LP").unwrap();
        assert_eq!(list_templates(&tdir), vec!["Doom LP".to_string()]);
        let n = Project::from_template(&tp).unwrap();
        assert!(n.tracks.is_empty() && n.snapshots.is_empty() && n.level_lock.is_none());
        assert_eq!(n.album.label, "Nattlig");
        assert!(n.album.title.is_empty());
        assert_eq!(n.deliver.name_template, p.deliver.name_template);
        assert_eq!(n.master, p.master);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project written by 0.12.0 opens with every new field at its default.
    #[test]
    fn format_1_projects_open_unchanged() {
        let text = r#"# NIRUMASTERLAB project. Plain TOML: safe to edit by hand.
format = 1

[album]
title = "Old"
artist = "A"
genre = ""
year = "2025"
upc = ""
copyright = ""
comment = ""
cover = ""

[master]
preset = "Doom Weight"
loudness = -11

[deliver]
folder = "Deliverables"
digital = true
digital_rate = 48000
digital_bits = 24
wav = true
flac = true
mp3 = true
mp3_mode = "V0"
digital_ceiling = 0
cd = true
ddp = true
cue = true
cd_text = true
cd_ceiling = -0.5
vinyl = false
vinyl_size = 12
vinyl_rpm = 33
tape = false
tape_kind = "C60"
tape_zero_vu = -18
tape_tones = true

[[track]]
file = "Mixes/01 A.wav"
title = "A"
gap = 0
fade_out = 1

[[track]]
file = "Mixes/02 B.wav"
crossfade = 2.5
"#;
        let p = Project::from_toml(text, None).unwrap();
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(p.tracks[0].fade_out, 1.0);
        assert!(p.tracks[0].clips.is_empty());
        assert_eq!(p.tracks[0].curve_out, Curve::S);
        assert_eq!(p.tracks[1].crossfade, 2.5);
        assert_eq!(p.tracks[1].marker, 0.0);
        assert_eq!(p.deliver.name_template, DEFAULT_NAME_TEMPLATE);
        assert!(!p.deliver.aac && p.snapshots.is_empty() && p.inserts.is_empty());
        assert_eq!(p.tracks[0].all_clips().len(), 1);
    }

    #[test]
    fn curves() {
        for c in Curve::ALL {
            assert_eq!(c.gain(0.0), 0.0, "{c:?}");
            assert!((c.gain(1.0) - 1.0).abs() < 1e-6, "{c:?}");
            let mut last = 0.0;
            for k in 1..=100 {
                let g = c.gain(k as f32 / 100.0);
                assert!(g >= last, "{c:?} falls");
                last = g;
            }
            assert_eq!(Curve::parse(c.key()), c);
        }
        // Equal power: smooth in and out meet at -3 dB.
        let g = Curve::Smooth.gain(0.5);
        assert!((g * g * 2.0 - 1.0).abs() < 1e-5);
        assert!(Curve::Log.gain(0.5) < 0.05);
    }

    #[test]
    fn hand_written_projects_load() {
        let text = r#"
[album]
title = "Hand"
year = 1994
[master]
loudness = -12
warmth_kind = "Transformer"
dc_block = false
[[track]]
file = "/x/a.wav"
"#;
        let p = Project::from_toml(text, None).unwrap();
        assert_eq!(p.album.year, "1994");
        assert_eq!(p.master[params::LOUDNESS], -12.0);
        assert_eq!(p.master[params::WARMTH_KIND], 2.0);
        assert_eq!(p.master[params::DC_BLOCK], 0.0);
        assert_eq!(p.tracks[0].gap, 2.0);
        assert!(Project::from_toml("format = 9\n", None).is_err());
    }

    #[test]
    fn the_match_and_a_home_folder_survive_save_and_load() {
        let dir = std::env::temp_dir().join(format!("nmlab-match-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = Project::default();
        p.tracks.push(Track {
            file: dir.join("Mixes/a.wav").to_string_lossy().to_string(),
            ..Default::default()
        });
        p.deliver.folder = "~/Music/Masters".into();
        p.matched = Match {
            gains: vec![1.5, 0.5, 0.0, -0.5, 0.0, 0.25, 1.0, 0.0, -1.0],
            amount: 0.6,
            source: dir.join("ref.wav").to_string_lossy().to_string(),
            lufs: -9.5,
            base_lufs: -12.0,
        };
        let file = dir.join("A.nmlab");
        p.save(&file).unwrap();
        assert_eq!(p.deliver.folder, "~/Music/Masters");
        let q = Project::load(&file).unwrap();
        assert_eq!(q.deliver.folder, "~/Music/Masters");
        assert_eq!(q.matched.gains, p.matched.gains);
        assert_eq!(q.matched.amount, 0.6);
        assert_eq!(q.matched.lufs, -9.5);
        assert_eq!(q.matched.base_lufs, -12.0);
        assert_eq!(q.resolve(&q.matched.source), dir.join("ref.wav"));
        let d = q.matched.db();
        assert!((d[0] - 0.9).abs() < 1e-6);
        assert_eq!(q.tone_of(0).match_db, d);
        // A project without a match (0.12, 0.13) has none, and none is written.
        let old = Project::from_toml("format = 2\n[[track]]\nfile = \"/x.wav\"\n", None).unwrap();
        assert!(!old.matched.active());
        assert_eq!(old.tone_of(0).match_db, [0.0; crate::blocks::MATCH_BANDS]);
        assert!(!old.to_toml().contains("[match]"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn track_markers_round_trip_and_by_song() {
        let mut p = Project::default();
        p.tracks.push(Track {
            file: "/m/Side A.wav".into(),
            title: "The Hill of Čachtice".into(),
            isrc: "SEABC2600001".into(),
            indexes: vec![10.0, 110.0],
            fade_out: 3.0,
            gap: 1.0,
            markers: vec![
                TrackMarker {
                    at: 102.477,
                    title: "Blood for the Countess".into(),
                    isrc: "SEABC2600002".into(),
                    ..Default::default()
                },
                TrackMarker {
                    at: 30.0,
                    ..Default::default()
                },
            ],
            nirudaw: "/home/x/Music/NIRUDAW/Side A".into(),
            ..Default::default()
        });
        p.tracks[0].tidy_markers(0.0);
        p.tracks.push(Track {
            file: "/m/Side B.wav".into(),
            ..Default::default()
        });
        p.deliver.ascii_names = false;
        let text = p.to_toml();
        let q = Project::from_toml(&text, None).unwrap();
        assert_eq!(q.tracks[0].markers, p.tracks[0].markers);
        assert_eq!(q.tracks[0].markers[0].at, 30.0, "sorted");
        assert_eq!(q.tracks[0].nirudaw, p.tracks[0].nirudaw);
        assert!(!q.deliver.ascii_names);
        assert!(Project::default().deliver.ascii_names);
        assert_eq!(q.songs(), vec![(0, 0), (0, 1), (0, 2), (1, 0)]);
        // By song: titles, ISRCs, gaps, fades and indexes per song.
        let s = q.by_song();
        assert_eq!(s.tracks.len(), 4);
        let names: Vec<String> = s.tracks.iter().map(|t| t.name()).collect();
        assert_eq!(
            names,
            [
                "The Hill of Čachtice",
                "The Hill of Čachtice (part 2)",
                "Blood for the Countess",
                "Side B"
            ]
        );
        assert_eq!(s.tracks[0].gap, 1.0);
        assert_eq!(s.tracks[2].gap, 0.0);
        assert_eq!(s.tracks[0].fade_out, 0.0);
        assert_eq!(s.tracks[2].fade_out, 3.0);
        assert_eq!(s.tracks[0].isrc, "SEABC2600001");
        assert_eq!(s.tracks[1].isrc, "");
        assert_eq!(s.tracks[2].isrc, "SEABC2600002");
        assert_eq!(s.tracks[0].indexes, vec![10.0]);
        assert!((s.tracks[2].indexes[0] - 7.52).abs() < 0.01);
        assert!(s.tracks.iter().all(|t| t.markers.is_empty()));
    }
}

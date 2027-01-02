//! 1.19 export: what a release needs beyond the audio (docs/NIRUDAW.md,
//! Export).
//!
//! * **Release info** (`Release`, kept in the project): the album's artist,
//!   title, year, genre, UPC/EAN and cover, and per song its title, ISRC
//!   and pregap. Written into every file as tags (ID3 with the cover for
//!   MP3, Vorbis comments and a PICTURE for FLAC, BWF bext and LIST/INFO
//!   for WAV) and into the CUE sheet and the DDP's CD-Text.
//! * **Genre levels** (`GENRES`): the loudness each of the owner's genres is
//!   mastered to for the digital release, all at -1 dBTP. The deliverables
//!   take them from there: VINYL about 1.75 LU quieter, TAPE about 2.5 LU
//!   quieter, CD at the same level with the ceiling at -0.3 dBTP.
//! * **Sides** (`plan_sides`, `side_limits`): songs grouped into sides A, B
//!   (C, D ...) for a record or a tape, with length warnings.
//! * **Markers** (`marker_spans`): the spans between markers, one file each.
//! * **The queue** (`Release::queue`): export recipes kept with the project
//!   and run one after the other (RUN ALL, `nirudaw export DIR --queue`).
//! * **Loudness readings** (`Reading`): LUFS-I, the highest short-term and
//!   momentary loudness, LRA and true peak, for ANALYSE LOUDNESS.
//! * **The summary** (`summary`): one plain sentence that says what EXPORT
//!   is about to write.
//!
//! The numbers are common practice, not standards: platforms and plants
//! change theirs, and the ear decides.
use crate::ipc::{Bundle, ExportFormat, ExportSpec, ExportWhat, Medium, TrackSound};
use crate::model::Project;
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};

/// The release info and the export queue of a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Release {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub artist: String,
    /// The album title (empty: the project's name).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub album: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub year: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub genre: String,
    /// UPC (12 digits) or EAN (13).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub upc: String,
    /// The cover image (JPEG or PNG): a path, relative to the project
    /// folder or absolute.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cover: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub songs: Vec<SongMeta>,
    /// The export queue: named recipes, run in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<Recipe>,
}

/// One song's release info (by the song's id).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SongMeta {
    pub song: u32,
    /// The title on the release (empty: the song's name).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub isrc: String,
    /// Seconds of silence before the song on the CD and in the album file
    /// (None: the export's GAP).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pregap: Option<f32>,
}

/// An export recipe: a name and what it exports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub name: String,
    pub spec: ExportSpec,
}

impl Release {
    pub fn is_empty(&self) -> bool {
        *self == Release::default()
    }

    /// The info of song `id` (a default one when none is kept).
    pub fn song(&self, id: u32) -> SongMeta {
        self.songs
            .iter()
            .find(|s| s.song == id)
            .cloned()
            .unwrap_or(SongMeta {
                song: id,
                ..Default::default()
            })
    }

    /// Song `id`'s info to change (made when missing).
    pub fn song_mut(&mut self, id: u32) -> &mut SongMeta {
        if let Some(i) = self.songs.iter().position(|s| s.song == id) {
            return &mut self.songs[i];
        }
        self.songs.push(SongMeta {
            song: id,
            ..Default::default()
        });
        self.songs.last_mut().expect("just pushed")
    }

    /// Forget songs that are gone and empty entries.
    pub fn prune(&mut self, p: &Project) {
        self.songs.retain(|m| {
            p.songs.iter().any(|s| s.id == m.song)
                && (!m.title.is_empty() || !m.isrc.is_empty() || m.pregap.is_some())
        });
    }

    /// Problems with what was typed (an ISRC or UPC of the wrong shape).
    pub fn problems(&self, p: &Project) -> Vec<String> {
        let mut out = Vec::new();
        if !self.upc.trim().is_empty() {
            let u = nirumasterlab_core::cd::normalize_upc(&self.upc);
            if !nirumasterlab_core::cd::valid_ean13(&u) {
                out.push(format!(
                    "UPC/EAN {} is not valid (12 or 13 digits, the last a check digit)",
                    self.upc.trim()
                ));
            }
        }
        for m in &self.songs {
            if m.isrc.trim().is_empty() {
                continue;
            }
            let i = nirumasterlab_core::cd::normalize_isrc(&m.isrc);
            if !nirumasterlab_core::cd::valid_isrc(&i) {
                let name = p
                    .songs
                    .iter()
                    .find(|s| s.id == m.song)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                out.push(format!(
                    "ISRC {} of {name} should look like CC-XXX-YY-NNNNN",
                    m.isrc.trim()
                ));
            }
        }
        out
    }
}

/// The release info of `p` (empty when there is none).
pub fn of(p: &Project) -> Release {
    p.release.as_deref().cloned().unwrap_or_default()
}

/// The album title: the release's, else the project's name.
pub fn album_title(p: &Project) -> String {
    let r = of(p);
    if r.album.trim().is_empty() {
        p.name.clone()
    } else {
        r.album.trim().to_string()
    }
}

/// The title of song `i` on the release.
pub fn song_title(p: &Project, i: usize) -> String {
    let Some(s) = p.songs.get(i) else {
        return String::new();
    };
    let m = of(p).song(s.id);
    if m.title.trim().is_empty() {
        s.name.clone()
    } else {
        m.title.trim().to_string()
    }
}

/// The cover's bytes (None: none set, or it cannot be read as JPEG or
/// PNG).
pub fn cover_bytes(r: &Release, dir: &std::path::Path) -> Option<std::sync::Arc<Vec<u8>>> {
    let c = r.cover.trim();
    if c.is_empty() {
        // A cover in the project folder.
        return ["cover.jpg", "cover.jpeg", "cover.png", "folder.jpg"]
            .iter()
            .filter_map(|n| std::fs::read(dir.join(n)).ok())
            .find(|b| crate::mp3::image_mime(b).is_some())
            .map(std::sync::Arc::new);
    }
    let path = if std::path::Path::new(c).is_absolute() {
        std::path::PathBuf::from(c)
    } else {
        dir.join(c)
    };
    let b = std::fs::read(path).ok()?;
    crate::mp3::image_mime(&b).map(|_| std::sync::Arc::new(b))
}

/// The tags of a file: the album's info, with song `song` (an index into
/// `p.songs`) when the file is one song.
pub fn tags(
    p: &Project,
    dir: &std::path::Path,
    title: &str,
    artist: &str,
    track: &str,
    song: Option<usize>,
    album: bool,
) -> crate::mp3::Tags {
    let r = of(p);
    let meta = song.and_then(|i| p.songs.get(i)).map(|s| r.song(s.id));
    let artist = if r.artist.trim().is_empty() {
        artist.trim().to_string()
    } else {
        r.artist.trim().to_string()
    };
    crate::mp3::Tags {
        title: title.to_string(),
        artist,
        album: if album || !r.album.trim().is_empty() {
            album_title(p)
        } else {
            String::new()
        },
        track: track.to_string(),
        year: r.year.trim().to_string(),
        genre: r.genre.trim().to_string(),
        // An ISRC of the wrong shape is left out (`problems` says so).
        isrc: meta
            .map(|m| nirumasterlab_core::cd::normalize_isrc(&m.isrc))
            .filter(|i| nirumasterlab_core::cd::valid_isrc(i))
            .unwrap_or_default(),
        upc: r.upc.trim().to_string(),
        comment: r.comment.trim().to_string(),
        cover: cover_bytes(&r, dir),
    }
}

// ------------------------------------------------------------ genres

/// A genre's digital level (the master presets of item 4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Genre {
    /// The button ("DOOM").
    pub short: &'static str,
    /// The master preset on the master channel (`masters::TARGETS`).
    pub target: &'static str,
    /// Integrated loudness of the digital release (LUFS).
    pub lufs: f32,
    pub note: &'static str,
}

/// The owner's genres, quiet to loud. Every one is at -1 dBTP for the
/// digital release; the numbers keep the music loud enough next to other
/// releases of its kind and still leave room: dark ambient and pagan keep
/// their dynamics, the metal masters are dense but not flat.
pub const GENRES: [Genre; 5] = [
    Genre {
        short: "AMBIENT",
        target: "DARK AMBIENT -14",
        lufs: -14.0,
        note: "dark ambient and ambient: the dynamics kept, streaming plays it as it is",
    },
    Genre {
        short: "PAGAN",
        target: "PAGAN ACOUSTIC -13",
        lufs: -13.0,
        note: "pagan, folk and acoustic with shaman drums: the hits kept open",
    },
    Genre {
        short: "INDUSTRIAL",
        target: "DEATH INDUSTRIAL -11",
        lufs: -11.0,
        note: "death industrial: dense and heavy, the noise held in",
    },
    Genre {
        short: "DOOM",
        target: "DOOM DEATH-DOOM -10.5",
        lufs: -10.5,
        note: "doom and death/doom: loud with the low end held still",
    },
    Genre {
        short: "BLACK",
        target: "BLACK METAL -10",
        lufs: -10.0,
        note: "black metal and post-black: loud and bright without fizz",
    },
];

/// The genre of a master preset name, or of a loudness.
pub fn genre_of_target(name: &str) -> Option<&'static Genre> {
    GENRES.iter().find(|g| g.target.eq_ignore_ascii_case(name))
}

pub fn genre_of_lufs(lufs: f32) -> Option<&'static Genre> {
    GENRES.iter().find(|g| (g.lufs - lufs).abs() < 0.05)
}

/// `dark-ambient`, `ambient`, `pagan`, `acoustic`, `industrial`,
/// `death-industrial`, `doom`, `death-doom`, `black`, `black-metal`,
/// `post-black`.
pub fn parse_genre(s: &str) -> Option<&'static Genre> {
    let t = s.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    let k = match t.as_str() {
        "ambient" | "dark-ambient" => 0,
        "pagan" | "acoustic" | "folk" => 1,
        "industrial" | "death-industrial" => 2,
        "doom" | "death-doom" | "doom-metal" => 3,
        "black" | "black-metal" | "post-black" => 4,
        _ => return None,
    };
    Some(&GENRES[k])
}

/// The true peak ceiling of the digital release (dBTP).
pub const DIGITAL_CEILING: f32 = -1.0;
/// The CD's ceiling (dBTP): at most this.
pub const CD_CEILING: f32 = -0.3;
/// VINYL is cut this much quieter than the digital level (LU).
pub const VINYL_UNDER_LU: f32 = 1.75;
/// TAPE is this much quieter than the digital level (LU).
pub const TAPE_UNDER_LU: f32 = 2.5;
/// VINYL: the bass is mono below this (Hz).
pub const VINYL_MONO_HZ: f32 = 150.0;

/// The loudness (target, ceiling) a deliverable is brought to from the
/// digital level `digital` (None: as mixed) and the ceiling chosen (None:
/// the deliverable's own).
pub fn deliverable_level(
    b: Bundle,
    digital: Option<f32>,
    ceiling: Option<f32>,
) -> (Option<f32>, f32) {
    let own = |c: f32| ceiling.unwrap_or(c).min(c);
    match b {
        Bundle::Streaming => (digital.or(Some(-14.0)), own(DIGITAL_CEILING)),
        Bundle::Cd => (digital, own(CD_CEILING)),
        Bundle::Vinyl => (digital.map(|d| d - VINYL_UNDER_LU), own(DIGITAL_CEILING)),
        Bundle::Tape => (digital.map(|d| d - TAPE_UNDER_LU), own(DIGITAL_CEILING)),
        _ => (digital, own(DIGITAL_CEILING)),
    }
}

// ------------------------------------------------------------ sides

/// Comfortable and most side lengths (seconds) of a medium. Records are
/// cut quieter and with less bass when a side runs long; a tape side is
/// simply full.
pub fn side_limits(m: Medium) -> (f64, f64) {
    let min = |x: f64| x * 60.0;
    match m {
        Medium::Lp12 => (min(18.0), min(22.0)),
        Medium::Lp12At45 => (min(12.0), min(15.0)),
        Medium::Lp10 => (min(12.0), min(15.0)),
        Medium::Single7 => (min(5.0), min(6.0)),
        Medium::C46 => (min(23.0), min(23.0)),
        Medium::C60 => (min(30.0), min(30.0)),
        Medium::C90 => (min(45.0), min(45.0)),
    }
}

/// One side: its name and its songs (indices of `lengths`).
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub name: String,
    pub songs: Vec<usize>,
    pub seconds: f64,
}

/// The songs (their lengths in seconds, with the gaps) in order on the
/// fewest sides of `m` (at least two) whose longest side is as short as
/// possible; a side over the most a medium takes gets a warning
/// (`side_warnings`).
pub fn plan_sides(lengths: &[f64], m: Medium) -> Vec<Side> {
    let (comfy, _) = side_limits(m);
    let names = nirumasterlab_core::deliver::split_sides(lengths, &[], 2, comfy);
    let mut out: Vec<Side> = Vec::new();
    for (i, n) in names.iter().enumerate() {
        match out.last_mut() {
            Some(s) if &s.name == n => {
                s.songs.push(i);
                s.seconds += lengths[i];
            }
            _ => out.push(Side {
                name: n.clone(),
                songs: vec![i],
                seconds: lengths[i],
            }),
        }
    }
    out
}

/// "m:ss".
pub fn mmss(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Warnings for sides on medium `m`.
pub fn side_warnings(sides: &[Side], m: Medium) -> Vec<String> {
    let (comfy, most) = side_limits(m);
    let mut w = Vec::new();
    for s in sides {
        if s.seconds > most + 0.5 {
            w.push(if m.is_tape() {
                format!(
                    "side {} is {}: a {} side holds {}",
                    s.name,
                    mmss(s.seconds),
                    m.name(),
                    mmss(most)
                )
            } else {
                format!(
                    "side {} is {}: too long for {} (at most about {}); cut quieter with less bass, or use more sides",
                    s.name,
                    mmss(s.seconds),
                    m.name(),
                    mmss(most)
                )
            });
        } else if !m.is_tape() && s.seconds > comfy + 0.5 {
            w.push(format!(
                "side {} is {}: longer than the comfortable {} for {}; it is cut a little quieter",
                s.name,
                mmss(s.seconds),
                mmss(comfy),
                m.name()
            ));
        }
    }
    let total: f64 = sides.iter().map(|s| s.seconds).sum();
    if sides.len() % 2 == 1 && !m.is_tape() {
        w.push(format!(
            "{} sides: a record has an even number (one side stays empty or gets an etching)",
            sides.len()
        ));
    }
    if m.is_tape() && sides.len() > 2 {
        w.push(format!(
            "{} in all needs {} sides: more than one tape (or a longer one)",
            mmss(total),
            sides.len()
        ));
    }
    w
}

// ------------------------------------------------------------ markers

/// MARKERS: one span per marker, from it to the next marker (the last to
/// the end of the project), named after the marker ("02 Riff"); spans
/// shorter than a beat are left out.
///
/// 1.19 note: Track B adds the marker-span API (`markers::spans` on
/// rel119-b); this small function uses the marker model as it is and is
/// the one to replace with it when both are merged.
pub fn marker_spans(p: &Project, tm: &TempoMap) -> Vec<(String, f64, f64)> {
    let mut m: Vec<&crate::model::Marker> = p.markers.iter().collect();
    m.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let end = p.end_beat(tm);
    let mut out = Vec::new();
    for (i, k) in m.iter().enumerate() {
        let b = m.get(i + 1).map_or(end, |n| n.beat);
        if b - k.beat < 1.0 - 1e-9 {
            continue;
        }
        let name = if k.name.trim().is_empty() {
            format!("MARKER {}", i + 1)
        } else {
            k.name.trim().to_string()
        };
        out.push((name, k.beat.max(0.0), b));
    }
    out
}

// ------------------------------------------------------------ streaming

/// How the streaming services play a master of `lufs` and true peak
/// `tp` (the album's loudness for an album): a short line each.
pub fn platform_lines(lufs: f32, tp: f32, album: bool) -> Vec<String> {
    use nirumasterlab_core::deliver::STREAMING;
    if !lufs.is_finite() || lufs <= -70.0 {
        return Vec::new();
    }
    STREAMING
        .iter()
        .filter(|p| p.name != "Spotify Loud")
        .map(|p| p.sentence(lufs, tp, album))
        .collect()
}

/// The dynamics left in the files (the quietest PLR and LRA) and whether
/// that is flat for the genre of `target` (LUFS; None: as mixed).
pub fn dynamics(files: &[crate::ipc::FileCheck], target: Option<f32>) -> (String, Vec<String>) {
    let loud: Vec<_> = files.iter().filter(|f| f.lufs > -70.0).collect();
    if loud.is_empty() {
        return (String::new(), Vec::new());
    }
    let plr = loud.iter().map(|f| f.plr).fold(f32::MAX, f32::min);
    let long: Vec<_> = loud.iter().filter(|f| f.seconds >= 30.0).collect();
    let lra = long.iter().map(|f| f.lra).fold(f32::MAX, f32::min);
    let lra = if long.is_empty() { None } else { Some(lra) };
    let word = |plr: f32| {
        if plr >= 12.0 {
            "open"
        } else if plr >= 9.0 {
            "good"
        } else if plr >= 7.0 {
            "dense"
        } else {
            "flat"
        }
    };
    let line = match lra {
        Some(lra) => format!(
            "Dynamics left: PLR {plr:.1} dB, LRA {lra:.1} LU ({})",
            word(plr)
        ),
        None => format!("Dynamics left: PLR {plr:.1} dB ({})", word(plr)),
    };
    let mut w = Vec::new();
    // Quiet genres want more room than metal masters.
    let quiet = target.is_none_or(|t| t <= -13.0);
    let (min_plr, min_lra) = if quiet { (10.0, 4.0) } else { (7.0, 2.5) };
    if plr < min_plr {
        w.push(format!(
            "too flat: PLR {plr:.1} dB is under {min_plr:.0} dB{}; take the level or the limiter back",
            if quiet { " for this quiet music" } else { "" }
        ));
    }
    if let Some(l) = lra.filter(|l| *l < min_lra) {
        w.push(format!(
            "little movement: LRA {l:.1} LU (under {min_lra:.1}); loud and quiet parts sound the same"
        ));
    }
    (line, w)
}

// ------------------------------------------------------------ vinyl/tape

/// A second-order section run forwards and then backwards (zero phase,
/// the magnitude squared), in place.
fn zero_phase(x: &mut [f32], c: nirumasterlab_core::filters::Coefs) {
    use nirumasterlab_core::filters::Section;
    let mut s = Section::new(c);
    for v in x.iter_mut() {
        *v = s.tick(*v as f64) as f32;
    }
    let mut s = Section::new(c);
    for v in x.iter_mut().rev() {
        *v = s.tick(*v as f64) as f32;
    }
}

/// VINYL pre-master: the side (L-R) below `VINYL_MONO_HZ` removed (zero
/// phase, 24 dB per octave), so the bass is mono and the stylus never
/// moves up and down on it; and the sibilance tamed: the band above 5 kHz
/// turned down (at most 6 dB, 2 ms attack, 60 ms release) where it is
/// louder than 6 dB under the whole signal.
pub fn vinyl_prep(l: &mut [f32], r: &mut [f32], rate: u32) {
    use nirumasterlab_core::filters::Coefs;
    let n = l.len().min(r.len());
    let sr = rate as f32;
    let mut side: Vec<f32> = (0..n).map(|i| 0.5 * (l[i] - r[i])).collect();
    zero_phase(
        &mut side,
        Coefs::high_pass(sr, VINYL_MONO_HZ, std::f64::consts::FRAC_1_SQRT_2),
    );
    for i in 0..n {
        let mid = 0.5 * (l[i] + r[i]);
        l[i] = mid + side[i];
        r[i] = mid - side[i];
    }
    deess(l, r, rate, 5000.0, -6.0, 6.0);
}

/// TAPE master: a gentle top (2 dB less from about 10 kHz, zero phase).
pub fn tape_prep(l: &mut [f32], r: &mut [f32], rate: u32) {
    use nirumasterlab_core::filters::Coefs;
    let c = Coefs::high_shelf(rate as f32, 10_000.0f32.min(rate as f32 * 0.4), 0.7, -1.0);
    zero_phase(l, c);
    zero_phase(r, c);
}

/// The band above `hz` turned down where it is more than `rel` dB under
/// the whole signal's level is passed (at most `most` dB).
fn deess(l: &mut [f32], r: &mut [f32], rate: u32, hz: f32, rel: f32, most: f32) {
    use nirumasterlab_core::filters::Coefs;
    let n = l.len().min(r.len());
    let sr = rate as f32;
    let lp = Coefs::low_pass(sr, hz.min(sr * 0.45), std::f64::consts::FRAC_1_SQRT_2);
    let mut ll = l[..n].to_vec();
    let mut rl = r[..n].to_vec();
    zero_phase(&mut ll, lp);
    zero_phase(&mut rl, lp);
    let att = (-1.0 / (0.002 * sr)).exp();
    let rel_c = (-1.0 / (0.060 * sr)).exp();
    let (mut eh, mut ea) = (0.0f32, 0.0f32);
    let mut g = 1.0f32;
    let floor = 10f32.powf(-most / 20.0);
    let over = 10f32.powf(rel / 20.0);
    for i in 0..n {
        let (hl, hr) = (l[i] - ll[i], r[i] - rl[i]);
        let h = hl.abs().max(hr.abs());
        let a = l[i].abs().max(r[i].abs());
        eh = if h > eh { h } else { h + rel_c * (eh - h) };
        ea = if a > ea { a } else { a + rel_c * (ea - a) };
        let want = if eh > over * ea && eh > 1e-4 {
            (over * ea / eh).max(floor)
        } else {
            1.0
        };
        g = if want < g {
            want + att * (g - want)
        } else {
            want + rel_c * (g - want)
        };
        l[i] = ll[i] + hl * g;
        r[i] = rl[i] + hr * g;
    }
}

/// The mono check of TAPE and VINYL: a warning when the mono fold loses
/// more than 3 LU or the channels are out of phase.
pub fn mono_check(name: &str, l: &[f32], r: &[f32], rate: u32) -> Option<String> {
    let n = l.len().min(r.len());
    if n < rate as usize {
        return None;
    }
    let st = crate::export::loudness(l, r, rate);
    if st <= -70.0 {
        return None;
    }
    let m: Vec<f32> = (0..n).map(|i| 0.5 * (l[i] + r[i])).collect();
    let mono = crate::export::loudness(&m, &m, rate);
    let (mut xy, mut xx, mut yy) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..n {
        xy += l[i] as f64 * r[i] as f64;
        xx += l[i] as f64 * l[i] as f64;
        yy += r[i] as f64 * r[i] as f64;
    }
    let corr = if xx > 0.0 && yy > 0.0 {
        xy / (xx * yy).sqrt()
    } else {
        1.0
    };
    if corr < 0.0 {
        Some(format!(
            "{name}: the channels are out of phase (correlation {corr:.2}): it cancels in mono and on a tape head"
        ))
    } else if st - mono > 3.0 {
        Some(format!(
            "{name}: in mono it loses {:.1} LU; check for phase problems",
            st - mono
        ))
    } else {
        None
    }
}

// ------------------------------------------------------------ CUE

/// A track of a CUE sheet: where its pregap and its audio start (frames of
/// the file at `rate`).
#[derive(Clone, Debug, PartialEq)]
pub struct CueTrack {
    pub title: String,
    pub performer: String,
    pub isrc: String,
    /// The pregap's start (== `start` when there is none).
    pub pregap: u64,
    pub start: u64,
}

/// A CUE sheet for one WAVE (or FLAC) file of the whole album (CDRWIN
/// syntax, CD-TEXT as TITLE and PERFORMER, the ISRC per track, CATALOG for
/// the UPC/EAN). Times are m:s:f, 75 frames a second.
#[allow(clippy::too_many_arguments)]
pub fn cue_sheet(
    file: &str,
    rate: u32,
    album: &str,
    performer: &str,
    genre: &str,
    year: &str,
    upc: &str,
    tracks: &[CueTrack],
) -> String {
    use nirumasterlab_core::cd;
    let q = |s: &str| s.replace('"', "'");
    let msf = |f: u64| {
        let sectors = (f as f64 * 75.0 / rate.max(1) as f64).round() as u32;
        cd::format_msf(sectors)
    };
    let mut s = String::new();
    if !genre.trim().is_empty() {
        s.push_str(&format!("REM GENRE \"{}\"\n", q(genre.trim())));
    }
    if !year.trim().is_empty() {
        s.push_str(&format!("REM DATE {}\n", year.trim()));
    }
    s.push_str(&format!(
        "REM COMMENT \"NIRUDAW {}\"\n",
        env!("CARGO_PKG_VERSION")
    ));
    let u = cd::normalize_upc(upc);
    if !u.is_empty() && cd::valid_ean13(&u) {
        s.push_str(&format!("CATALOG {u}\n"));
    }
    if !performer.trim().is_empty() {
        s.push_str(&format!("PERFORMER \"{}\"\n", q(performer.trim())));
    }
    s.push_str(&format!("TITLE \"{}\"\n", q(album.trim())));
    // FLAC album files are named WAVE too (what players and burners read).
    s.push_str(&format!("FILE \"{}\" WAVE\n", q(file)));
    for (i, t) in tracks.iter().enumerate() {
        s.push_str(&format!("  TRACK {:02} AUDIO\n", i + 1));
        s.push_str(&format!("    TITLE \"{}\"\n", q(t.title.trim())));
        if !t.performer.trim().is_empty() {
            s.push_str(&format!("    PERFORMER \"{}\"\n", q(t.performer.trim())));
        }
        let isrc = cd::normalize_isrc(&t.isrc);
        if !isrc.is_empty() && cd::valid_isrc(&isrc) {
            s.push_str(&format!("    ISRC {isrc}\n"));
        }
        if t.pregap < t.start {
            s.push_str(&format!("    INDEX 00 {}\n", msf(t.pregap)));
        }
        s.push_str(&format!("    INDEX 01 {}\n", msf(t.start)));
    }
    s
}

// ------------------------------------------------------------ loudness

/// What ANALYSE LOUDNESS measures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoudWhat {
    /// These audio clips (each as it plays: its take, gain and fades).
    Clips(Vec<u32>),
    /// A track with its effects, over the whole project.
    Track(u32),
    /// The mix over a range (beats).
    Range(f64, f64),
}

/// A loudness reading (EBU R 128 / BS.1770).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub lufs: f32,
    pub s_max: f32,
    pub m_max: f32,
    pub lra: f32,
    pub tp: f32,
    pub seconds: f64,
}

/// Measure `l`/`r` at `rate`.
pub fn measure(l: &[f32], r: &[f32], rate: u32) -> Reading {
    let mut m = nirumasterlab_core::loudness::Meter::new(rate as f32, 2);
    m.set_true_peak(false);
    m.process(l, r);
    let fin = |v: f32| if v.is_finite() { v.max(-120.0) } else { -120.0 };
    Reading {
        lufs: fin(m.integrated()),
        s_max: fin(m.max_short_term()),
        m_max: fin(m.max_momentary()),
        lra: if m.lra().is_finite() { m.lra() } else { 0.0 },
        tp: fin(nirumasterlab_core::truepeak::true_peak_db(l, r)),
        seconds: l.len() as f64 / rate.max(1) as f64,
    }
}

impl Reading {
    /// "KICK: -18.2 LUFS-I, S-max -14.1, M-max -11.0, LRA 4.2 LU, -3.1
    /// dBTP (0:42)".
    pub fn line(&self, name: &str) -> String {
        if self.lufs <= -70.0 {
            return format!("{name}: almost silent");
        }
        format!(
            "{name}: {:.1} LUFS-I, S-max {:.1}, M-max {:.1}, LRA {:.1} LU, {:.1} dBTP ({})",
            self.lufs,
            self.s_max,
            self.m_max,
            self.lra,
            self.tp,
            mmss(self.seconds)
        )
    }
}

// ------------------------------------------------------------ summary

/// The format in words ("WAV 24").
pub fn format_name(f: ExportFormat) -> &'static str {
    match f {
        ExportFormat::Wav16 => "WAV 16",
        ExportFormat::Wav24 => "WAV 24",
        ExportFormat::Wav32f => "WAV 32F",
        ExportFormat::Flac16 => "FLAC 16",
        ExportFormat::Flac24 => "FLAC 24",
        ExportFormat::Mp3Cbr320 => "MP3 320",
        ExportFormat::Mp3V0 => "MP3 V0",
    }
}

/// One plain sentence about what `spec` writes: the files, the range,
/// the source, the format, the tail and the length in all ("4 files: songs
/// 1 to 4 of the mix through the master, WAV 24 at 48 kHz, tail auto,
/// 18:32 in all."). An error says why nothing can be written.
pub fn summary(p: &Project, spec: &ExportSpec) -> String {
    let plan = match crate::export::plan(p, spec) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let files = match plan.files {
        1 => "1 file".to_string(),
        n => format!("{n} files"),
    };
    let source = if !spec.each_clip.is_empty() {
        let how = match spec.sound.unwrap_or(TrackSound::Fx) {
            TrackSound::Fx => "with its track's effects",
            TrackSound::Dry => "dry",
            TrackSound::Master => "through the master",
        };
        format!("each clip {how}")
    } else if !spec.picked.is_empty() {
        let names: Vec<String> = spec
            .picked
            .iter()
            .filter_map(|id| p.track(*id).map(|t| t.name.clone()))
            .collect();
        let how = match spec.sound.unwrap_or(TrackSound::Master) {
            TrackSound::Fx => "with their effects, no master",
            TrackSound::Dry => "dry",
            TrackSound::Master => "through the master",
        };
        format!("{} as one submix {how}", names.join(" + "))
    } else if spec.what == ExportWhat::Stems {
        let kind = if spec.bus_stems {
            "bus and return stems"
        } else {
            "stems"
        };
        format!(
            "{} {kind} {}",
            plan.stems,
            if spec.stems_master {
                "through the master"
            } else {
                "before the master"
            }
        )
    } else {
        "the mix through the master".to_string()
    };
    let range = plan.range.clone();
    let format = match spec.bundle {
        Some(Bundle::All) => {
            "every deliverable (BANDCAMP, STREAMING, MP3 320, CD, VINYL, TAPE)".into()
        }
        Some(b) => format!("{} deliverable", b.name()),
        None => {
            let rate = spec.rate.unwrap_or(p.sample_rate);
            let khz = format!("{:.1} kHz", rate as f32 / 1000.0).replace(".0 kHz", " kHz");
            format!("{} at {khz}", format_name(spec.format))
        }
    };
    let level = match (spec.normalize, spec.bundle) {
        (Some(t), _) => match genre_of_lufs(t) {
            Some(g) => format!(", {} level {t} LUFS", g.short),
            None => format!(", {t} LUFS"),
        },
        (None, _) => String::new(),
    };
    let tail = if !spec.tail {
        "no tail".to_string()
    } else {
        match spec.tail_secs {
            Some(s) => format!("tail {s:.0} s"),
            None => "tail auto".to_string(),
        }
    };
    let album = if spec.album_file {
        ", and the album as one file with a CUE sheet"
    } else {
        ""
    };
    format!(
        "{files}: {range}, {source}, {format}{level}, {tail}, {} in all{album}.",
        mmss(plan.seconds)
    )
}

#[cfg(test)]
#[path = "release_tests.rs"]
mod tests;

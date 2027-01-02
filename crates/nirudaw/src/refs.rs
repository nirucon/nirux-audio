//! 1.20 refs: the reference songs of Mix A/B beyond one file.
//!
//! - Up to [`SLOTS`] references per project (`Project::references`), each
//!   with its own loop region (seconds into the song), so a chorus is
//!   compared with a chorus wherever the song position is.
//! - The personal reference library: `<config>/references/` holds the
//!   songs (copied there by ADD TO LIBRARY) and `library.json` the loop
//!   region of each. A project names a library song `library:<file>`, so
//!   it finds it on every computer the library follows the owner to
//!   (NIRUVAULT syncs the folder).
//! - COMPARE: the mix as it plays (from a tap of the master, read off the
//!   audio thread) and the reference's loop region, measured by the same
//!   analyser as NIRUREF (1/6-octave spectrum, width, crest), plus the
//!   loudness range of the short-term loudness.
//!
//! The references are only ever heard on the speakers: they are mixed
//! after the master, never offline, so no export, render or recording
//! has them.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Reference slots per project.
pub const SLOTS: usize = 4;
/// A project's name for a song in the personal library.
pub const LIB: &str = "library:";
/// Columns of a reference's overview (COMPARE).
pub const OVERVIEW: usize = 480;
/// 1/6-octave bands of the spectrum (NIRUREF's, from 20 Hz).
pub const BANDS: usize = niruref::meter::BANDS;

/// One reference of a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RefSlot {
    /// The file (absolute), or `library:<file>` in the library.
    pub path: String,
    /// The loop region (start, end in seconds into the song).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<[f64; 2]>,
}

impl RefSlot {
    /// The song's file on this computer.
    pub fn file(&self) -> PathBuf {
        resolve(&self.path)
    }

    /// The name shown (the file name).
    pub fn name(&self) -> String {
        name_of(&self.path)
    }

    pub fn in_library(&self) -> bool {
        self.path.starts_with(LIB)
    }
}

/// A region that makes sense (at least 0.5 s, not negative), or None.
pub fn clean_region(r: Option<[f64; 2]>) -> Option<[f64; 2]> {
    let [a, b] = r?;
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let (a, b) = (a.min(b).max(0.0), a.max(b));
    (b - a >= 0.5).then_some([a, b])
}

/// The references as a project keeps them: at most [`SLOTS`], none
/// empty, regions cleaned.
pub fn clean(refs: &[RefSlot]) -> Vec<RefSlot> {
    refs.iter()
        .filter(|r| !r.path.trim().is_empty())
        .take(SLOTS)
        .map(|r| RefSlot {
            path: r.path.clone(),
            region: clean_region(r.region),
        })
        .collect()
}

/// A region in frames at `rate` inside a song of `len` frames (None: the
/// whole song, at the song position).
pub fn region_frames(r: Option<[f64; 2]>, rate: u32, len: usize) -> Option<(usize, usize)> {
    let [a, b] = clean_region(r)?;
    let a = ((a * rate as f64) as usize).min(len);
    let b = ((b * rate as f64) as usize).min(len);
    (b > a + rate as usize / 4).then_some((a, b))
}

// ------------------------------------------------------------ library

/// The personal reference library (synced by NIRUVAULT).
pub fn library_dir() -> PathBuf {
    crate::devices::config_dir().join("references")
}

fn index_path(dir: &Path) -> PathBuf {
    dir.join("library.json")
}

/// What the library keeps about its songs (`library.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub songs: BTreeMap<String, LibSong>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LibSong {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<[f64; 2]>,
}

/// The file a reference path names on this computer.
pub fn resolve(spec: &str) -> PathBuf {
    resolve_in(&library_dir(), spec)
}

pub fn resolve_in(dir: &Path, spec: &str) -> PathBuf {
    match spec.strip_prefix(LIB) {
        Some(name) => dir.join(safe_name(name)),
        None => PathBuf::from(spec),
    }
}

/// The file name shown for a reference path.
pub fn name_of(spec: &str) -> String {
    let s = spec.strip_prefix(LIB).unwrap_or(spec);
    Path::new(s)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| s.to_string())
}

/// A library name without folders (so `library:../x` stays inside).
fn safe_name(name: &str) -> String {
    Path::new(name)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub fn is_audio(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|e| matches!(e.as_str(), "wav" | "flac" | "mp3" | "ogg" | "aif" | "aiff"))
}

/// The songs in the library (file names, sorted).
pub fn library_songs() -> Vec<String> {
    songs_in(&library_dir())
}

pub fn songs_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_audio(p))
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

pub fn load_library(dir: &Path) -> Library {
    std::fs::read_to_string(index_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_library(dir: &Path, lib: &Library) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let s = serde_json::to_string_pretty(lib).map_err(|e| e.to_string())?;
    let tmp = dir.join(".library.json.tmp");
    std::fs::write(&tmp, s).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, index_path(dir)).map_err(|e| e.to_string())
}

/// The loop region the library keeps for song `name`.
pub fn library_region(dir: &Path, name: &str) -> Option<[f64; 2]> {
    load_library(dir)
        .songs
        .get(&safe_name(name))
        .and_then(|s| clean_region(s.region))
}

/// Keep `region` for library song `name` (None forgets it).
pub fn set_library_region(dir: &Path, name: &str, region: Option<[f64; 2]>) -> Result<(), String> {
    let mut lib = load_library(dir);
    let name = safe_name(name);
    let region = clean_region(region);
    if lib.songs.get(&name).map(|s| s.region) == Some(region) {
        return Ok(());
    }
    lib.songs.entry(name).or_default().region = region;
    save_library(dir, &lib)
}

/// Put the song at `path` in the library (copied, unless it is there
/// already) with `region`: its library path (`library:<file>`).
pub fn add_to_library(dir: &Path, path: &Path, region: Option<[f64; 2]>) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!("{} is not there", path.display()));
    }
    let name = safe_name(
        &path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
    );
    if name.is_empty() {
        return Err("no file name".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let inside = path
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .zip(dir.canonicalize().ok())
        .is_some_and(|(a, b)| a == b);
    let mut to = name.clone();
    if !inside {
        // Another song of the same name stays: this one gets a number.
        let same = |a: &Path, b: &Path| {
            std::fs::metadata(a)
                .ok()
                .zip(std::fs::metadata(b).ok())
                .is_some_and(|(x, y)| x.len() == y.len())
        };
        let stem = Path::new(&name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let ext = Path::new(&name)
            .extension()
            .map(|s| format!(".{}", s.to_string_lossy()))
            .unwrap_or_default();
        let mut k = 2;
        while dir.join(&to).exists() && !same(&dir.join(&to), path) {
            to = format!("{stem} {k}{ext}");
            k += 1;
        }
        if !dir.join(&to).exists() {
            let tmp = dir.join(format!(".{to}.part"));
            std::fs::copy(path, &tmp).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, dir.join(&to)).map_err(|e| e.to_string())?;
        }
    }
    if region.is_some() {
        set_library_region(dir, &to, region)?;
    }
    Ok(format!("{LIB}{to}"))
}

// ------------------------------------------------------------ measuring

/// What COMPARE shows of one side (the mix or the reference).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Side {
    /// The 1/6-octave spectrum, dB (NIRUREF's floor where nothing).
    pub bands: Vec<f32>,
    /// Integrated loudness (LUFS).
    pub lufs: f32,
    /// Side share of the whole, % (0 mono, 50 unrelated sides), and the
    /// same under 150 Hz.
    pub width: f32,
    pub low_width: f32,
    pub correlation: f32,
    /// Peak minus RMS over 3 s windows (dB).
    pub crest: f32,
    /// Loudness range of the short-term loudness (LU, EBU Tech 3342).
    pub lra: f32,
    /// Seconds of sound measured.
    pub secs: f32,
}

/// The loudness range of short-term loudness values (LUFS, one per
/// 100 ms): gated at -70 LUFS and 20 LU under their mean, then the
/// 10th to the 95th percentile.
pub fn lra(shorts: &[f32]) -> f32 {
    let mut v: Vec<f32> = shorts.iter().copied().filter(|s| *s > -70.0).collect();
    if v.len() < 10 {
        return 0.0;
    }
    let mean = 10.0
        * (v.iter().map(|s| 10f64.powf(*s as f64 / 10.0)).sum::<f64>() / v.len() as f64).log10();
    let gate = mean as f32 - 20.0;
    v.retain(|s| *s >= gate);
    if v.len() < 10 {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let at = |p: f32| v[(((v.len() - 1) as f32) * p).round() as usize];
    (at(0.95) - at(0.10)).max(0.0)
}

/// A running measurement (the same analyser as NIRUREF, averaged over
/// everything it was given), fed in 100 ms pieces so the short-term
/// loudness of each is kept for the loudness range.
pub struct Measure {
    an: niruref::meter::Analyzer,
    piece: usize,
    l: Vec<f32>,
    r: Vec<f32>,
    shorts: Vec<f32>,
    /// Pieces since the start (the short-term loudness counts once it
    /// has its whole 3 s window).
    pieces: usize,
}

impl Measure {
    pub fn new(rate: u32) -> Measure {
        let mut an = niruref::meter::Analyzer::new(rate as f32);
        an.set_mode(niruref::params::AVG_SONG);
        let piece = ((rate as f32 * 0.1).round() as usize).max(1);
        Measure {
            an,
            piece,
            l: Vec::with_capacity(piece),
            r: Vec::with_capacity(piece),
            shorts: Vec::new(),
            pieces: 0,
        }
    }

    pub fn push(&mut self, l: &[f32], r: &[f32]) {
        for (a, b) in l.iter().zip(r) {
            self.l.push(*a);
            self.r.push(*b);
            if self.l.len() == self.piece {
                self.an.process(&self.l, &self.r);
                self.l.clear();
                self.r.clear();
                let s = self.an.stats.short;
                self.pieces += 1;
                if s > -70.0 && self.pieces >= 30 {
                    self.shorts.push(s);
                }
            }
        }
    }

    pub fn reset(&mut self) {
        self.an.restart();
        self.l.clear();
        self.r.clear();
        self.shorts.clear();
        self.pieces = 0;
    }

    /// Something was measured.
    pub fn any(&self) -> bool {
        self.an.stats.seconds > 0.0 && self.an.has_spectrum()
    }

    pub fn side(&self) -> Side {
        let st = self.an.stats;
        let mut b = [niruref::meter::FLOOR; BANDS];
        self.an.spectrum_db(&mut b);
        Side {
            bands: b.to_vec(),
            lufs: st.integrated,
            width: st.width,
            low_width: st.low_width,
            correlation: st.correlation,
            crest: st.crest,
            lra: lra(&self.shorts),
            secs: st.seconds,
        }
    }
}

/// Measure a whole stretch of audio at once (a reference's region).
pub fn measure(l: &[f32], r: &[f32], rate: u32) -> Side {
    let mut m = Measure::new(rate);
    m.push(l, r);
    m.side()
}

/// The centre of band `k` (Hz).
pub fn band_hz(k: usize) -> f32 {
    niruref::meter::band_hz(k)
}

/// The spectrum as COMPARE draws it: each band the power average of it
/// and its neighbours (about half an octave), floored.
pub fn smooth(bands: &[f32]) -> Vec<f32> {
    let n = bands.len();
    (0..n)
        .map(|k| {
            let (a, b) = (k.saturating_sub(1), (k + 1).min(n.saturating_sub(1)));
            let e: f64 = bands[a..=b]
                .iter()
                .map(|d| 10f64.powf(*d as f64 / 10.0))
                .sum::<f64>()
                / (b - a + 1) as f64;
            (10.0 * e.max(1e-12).log10()) as f32
        })
        .collect()
}

/// Both spectra as COMPARE draws them: the reference moved to the mix's
/// level over 100 Hz to 8 kHz, so the curves compare tone, not volume
/// (the two are heard loudness-matched too). (mix, reference).
pub fn aligned(mix: &[f32], reference: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (m, r) = (smooth(mix), smooth(reference));
    let mid: Vec<usize> = (0..m.len().min(r.len()))
        .filter(|&k| (100.0..=8000.0).contains(&band_hz(k)))
        .collect();
    let pow = |v: &[f32]| -> f64 {
        mid.iter()
            .map(|&k| 10f64.powf(v[k] as f64 / 10.0))
            .sum::<f64>()
            / mid.len().max(1) as f64
    };
    let off = if mid.is_empty() {
        0.0
    } else {
        (10.0 * (pow(&m) / pow(&r).max(1e-12)).log10()) as f32
    };
    let r = r.iter().map(|x| x + off).collect();
    (m, r)
}

/// The overview of a song: the highest level of each column, 0..255.
pub fn overview(l: &[f32], r: &[f32]) -> Vec<u8> {
    let n = l.len().min(r.len());
    if n == 0 {
        return Vec::new();
    }
    (0..OVERVIEW)
        .map(|c| {
            let (a, b) = (
                c * n / OVERVIEW,
                ((c + 1) * n / OVERVIEW).max(c * n / OVERVIEW + 1).min(n),
            );
            let pk = l[a..b]
                .iter()
                .chain(&r[a..b])
                .fold(0.0f32, |m, x| m.max(x.abs()));
            (pk.min(1.0) * 255.0).round() as u8
        })
        .collect()
}

// ------------------------------------------------------------ the tap

/// Frames per channel of the COMPARE tap (about 1.4 s at 48 kHz).
pub const TAP: usize = 1 << 16;

/// The master as heard without the reference, copied by the audio thread
/// into rings of atomics while COMPARE is open and the song plays (no
/// allocation, no lock); the control thread measures what came in.
pub struct CompareTap {
    l: Box<[AtomicU32]>,
    r: Box<[AtomicU32]>,
    written: AtomicU64,
}

impl Default for CompareTap {
    fn default() -> Self {
        let ring = || (0..TAP).map(|_| AtomicU32::new(0)).collect();
        CompareTap {
            l: ring(),
            r: ring(),
            written: AtomicU64::new(0),
        }
    }
}

impl CompareTap {
    /// The audio thread.
    #[inline]
    pub fn push(&self, l: &[f32], r: &[f32]) {
        let w = self.written.load(Ordering::Relaxed);
        for (i, (a, b)) in l.iter().zip(r).enumerate() {
            let k = (w as usize + i) & (TAP - 1);
            self.l[k].store(a.to_bits(), Ordering::Relaxed);
            self.r[k].store(b.to_bits(), Ordering::Relaxed);
        }
        self.written
            .store(w + l.len().min(r.len()) as u64, Ordering::Release);
    }

    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    /// Frames `from..to` (at most a ring behind) into `l` and `r`.
    pub fn read(&self, from: u64, to: u64, l: &mut Vec<f32>, r: &mut Vec<f32>) {
        let from = from.max(to.saturating_sub(TAP as u64 - 4096));
        for f in from..to {
            let k = f as usize & (TAP - 1);
            l.push(f32::from_bits(self.l[k].load(Ordering::Relaxed)));
            r.push(f32::from_bits(self.r[k].load(Ordering::Relaxed)));
        }
    }
}

/// The control thread's side of the tap: the mix measured since play
/// started (or since RESET).
pub struct MixMeasure {
    pub tap: std::sync::Arc<CompareTap>,
    pub m: Measure,
    read: u64,
    bl: Vec<f32>,
    br: Vec<f32>,
}

impl MixMeasure {
    pub fn new(tap: std::sync::Arc<CompareTap>, rate: u32) -> MixMeasure {
        let read = tap.written();
        MixMeasure {
            tap,
            m: Measure::new(rate),
            read,
            bl: Vec::new(),
            br: Vec::new(),
        }
    }

    /// Measure what came in.
    pub fn tick(&mut self) {
        let w = self.tap.written();
        if w <= self.read {
            return;
        }
        self.bl.clear();
        self.br.clear();
        self.tap.read(self.read, w, &mut self.bl, &mut self.br);
        self.read = w;
        self.m.push(&self.bl, &self.br);
    }

    pub fn reset(&mut self) {
        self.read = self.tap.written();
        self.m.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nirudaw-refs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn projects_keep_four_clean_references_and_old_ones_load() {
        let v = vec![
            RefSlot {
                path: "/a.flac".into(),
                region: Some([30.0, 10.0]),
            },
            RefSlot::default(),
            RefSlot {
                path: "library:b.wav".into(),
                region: Some([5.0, 5.2]),
            },
            RefSlot {
                path: "/c.wav".into(),
                region: None,
            },
            RefSlot {
                path: "/d.wav".into(),
                region: None,
            },
            RefSlot {
                path: "/e.wav".into(),
                region: None,
            },
        ];
        let c = clean(&v);
        assert_eq!(c.len(), 4);
        assert_eq!(c[0].region, Some([10.0, 30.0]));
        assert_eq!(c[1].region, None);
        assert!(c[1].in_library());
        assert_eq!(c[1].name(), "b.wav");
        let s: RefSlot = serde_json::from_str(r#"{"path":"/x.wav"}"#).unwrap();
        assert_eq!(s.region, None);
        assert_eq!(region_frames(Some([1.0, 3.0]), 100, 250), Some((100, 250)));
        assert_eq!(region_frames(Some([1.0, 3.0]), 100, 110), None);
        assert_eq!(region_frames(None, 100, 250), None);
    }

    #[test]
    fn the_library_copies_songs_keeps_regions_and_stays_inside() {
        let d = tmp("lib");
        let lib = d.join("references");
        let song = d.join("song.wav");
        std::fs::write(&song, b"RIFF....").unwrap();
        let spec = add_to_library(&lib, &song, Some([12.0, 40.0])).unwrap();
        assert_eq!(spec, "library:song.wav");
        assert!(lib.join("song.wav").is_file());
        assert_eq!(library_region(&lib, "song.wav"), Some([12.0, 40.0]));
        // The same file again: no copy; another of the same name: a number.
        assert_eq!(add_to_library(&lib, &song, None).unwrap(), spec);
        let other = d.join("x");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("song.wav"), b"RIFF........").unwrap();
        assert_eq!(
            add_to_library(&lib, &other.join("song.wav"), None).unwrap(),
            "library:song 2.wav"
        );
        // A song already in the library is not copied again.
        assert_eq!(
            add_to_library(&lib, &lib.join("song.wav"), None).unwrap(),
            spec
        );
        assert_eq!(songs_in(&lib), vec!["song 2.wav", "song.wav"]);
        assert_eq!(
            resolve_in(&lib, "library:../../etc/passwd"),
            lib.join("passwd")
        );
        assert_eq!(
            resolve_in(&lib, "/abs/x.flac"),
            PathBuf::from("/abs/x.flac")
        );
        set_library_region(&lib, "song.wav", None).unwrap();
        assert_eq!(library_region(&lib, "song.wav"), None);
        let _ = std::fs::remove_dir_all(d);
    }

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 - 0.5) * 0.5
            })
            .collect()
    }

    #[test]
    fn mono_is_narrow_unrelated_sides_are_wide() {
        let rate = 48_000;
        let a = noise(rate as usize * 4, 1);
        let b = noise(rate as usize * 4, 7);
        let mono = measure(&a, &a, rate);
        let wide = measure(&a, &b, rate);
        assert!(mono.width < 1.0, "{}", mono.width);
        assert!((wide.width - 50.0).abs() < 5.0, "{}", wide.width);
        assert_eq!(mono.bands.len(), BANDS);
        assert!(mono.lufs > -30.0 && mono.lufs < 0.0, "{}", mono.lufs);
    }

    #[test]
    fn a_sine_shows_in_its_band_and_a_steady_sound_has_no_range() {
        let rate = 48_000;
        let s: Vec<f32> = (0..rate as usize * 5)
            .map(|k| (std::f32::consts::TAU * 1000.0 * k as f32 / rate as f32).sin() * 0.3)
            .collect();
        let m = measure(&s, &s, rate);
        let top = (0..BANDS)
            .max_by(|&a, &b| m.bands[a].total_cmp(&m.bands[b]))
            .unwrap();
        assert!(
            (band_hz(top) / 1000.0 - 1.0).abs() < 0.15,
            "{}",
            band_hz(top)
        );
        assert!(m.lra < 0.5, "{}", m.lra);
        // A sine's crest is about 3 dB.
        assert!((m.crest - 3.0).abs() < 0.5, "{}", m.crest);
    }

    #[test]
    fn loudness_range_reads_a_quiet_and_a_loud_part() {
        // 10 s at -30 LUFS then 10 s at -20: about 10 LU.
        let mut v = vec![-30.0f32; 100];
        v.extend(vec![-20.0f32; 100]);
        assert!((lra(&v) - 10.0).abs() < 0.01, "{}", lra(&v));
        assert_eq!(lra(&[-20.0; 5]), 0.0);
        assert_eq!(lra(&[-80.0; 50]), 0.0);
    }

    #[test]
    fn aligned_spectra_compare_tone_not_level() {
        let m = vec![-20.0f32; BANDS];
        let r = vec![-8.0f32; BANDS];
        let (a, b) = aligned(&m, &r);
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-3));
    }

    #[test]
    fn the_tap_hands_over_what_played() {
        let tap = std::sync::Arc::new(CompareTap::default());
        let mut mm = MixMeasure::new(tap.clone(), 48_000);
        let a = noise(48_000 * 3, 3);
        for c in a.chunks(256) {
            tap.push(c, c);
            if tap.written() % 8192 < 256 {
                mm.tick();
            }
        }
        mm.tick();
        let s = mm.m.side();
        assert!(mm.m.any());
        assert!(s.width < 1.0 && s.secs > 2.0, "{s:?}");
        mm.reset();
        assert!(!mm.m.any());
    }

    #[test]
    fn the_overview_has_its_columns() {
        let mut l = vec![0.0f32; 48_000];
        l[47_999] = 1.0;
        let o = overview(&l, &l);
        assert_eq!(o.len(), OVERVIEW);
        assert_eq!(o[OVERVIEW - 1], 255);
        assert_eq!(o[0], 0);
        assert!(overview(&[], &[]).is_empty());
    }
}

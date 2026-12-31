//! Where instrument packs live, and how a project names its pack so it
//! opens on every machine.
//!
//! The instrument home is `~/Music/Instruments/NIRU Instruments` unless
//! `~/.config/nirux-audio/instruments.toml` says otherwise:
//!
//! ```toml
//! home = "~/Music/Instruments/NIRU Instruments"
//!
//! [[folder]]
//! path = "/media/usb/Instruments"
//! ```
//!
//! Each `[[folder]]` is listed in the pack browser too (a folder of packs,
//! or a pack itself). A project keeps its pack in two text slots: `pack`,
//! relative to the instrument home when the pack is inside it (else
//! absolute), and `pack_abs`, the absolute path, used when the relative
//! one is not there.
use super::pack;
use std::path::{Path, PathBuf};

/// The home folder below the user's.
pub const DEFAULT_HOME: &str = "~/Music/Instruments/NIRU Instruments";

/// `instruments.toml` in the NIRUX AUDIO config folder.
pub fn config_path() -> Option<PathBuf> {
    niruaudio::packs::config_root().map(|d| d.join("instruments.toml"))
}

fn home_dir() -> Option<PathBuf> {
    niruaudio::preset::home()
}

fn expand(v: &str) -> PathBuf {
    PathBuf::from(niruaudio::preset::resolve_path(v, None))
}

/// The settings of `instruments.toml`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub home: Option<PathBuf>,
    pub folders: Vec<PathBuf>,
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    v.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(v)
        .replace("\\\\", "\\")
        .replace("\\\"", "\"")
}

pub fn parse_config(text: &str) -> Config {
    let mut c = Config::default();
    let mut in_folder = false;
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if l.starts_with('[') {
            in_folder = l == "[[folder]]";
            continue;
        }
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let v = unquote(v);
        if v.trim().is_empty() {
            continue;
        }
        match (k.trim(), in_folder) {
            ("home", false) => c.home = Some(expand(&v)),
            ("path", true) => c.folders.push(expand(&v)),
            _ => {}
        }
    }
    c
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn config_text(c: &Config) -> String {
    let mut out = String::from(
        "# Where NIRUSAMPLE's MULTI mode looks for instrument packs.\n\
         # home: the instrument home (projects name their pack relative to it).\n\
         # [[folder]]: more folders shown in the pack browser.\n",
    );
    if let Some(h) = &c.home {
        let p = niruaudio::preset::portable_path(&h.to_string_lossy());
        out.push_str(&format!("home = {}\n", quote(&p)));
    }
    for f in &c.folders {
        let p = niruaudio::preset::portable_path(&f.to_string_lossy());
        out.push_str(&format!("\n[[folder]]\npath = {}\n", quote(&p)));
    }
    out
}

pub fn load_config() -> Config {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| parse_config(&t))
        .unwrap_or_default()
}

pub fn save_config(c: &Config) -> std::io::Result<()> {
    let p = config_path().ok_or_else(|| std::io::Error::other("no config folder"))?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, config_text(c))
}

/// The instrument home.
pub fn home() -> PathBuf {
    if let Some(h) = load_config().home {
        return h;
    }
    match home_dir() {
        Some(h) => h.join("Music/Instruments/NIRU Instruments"),
        None => expand(DEFAULT_HOME),
    }
}

/// Add a folder to the browser's list (kept in instruments.toml).
pub fn add_folder(dir: &Path) -> std::io::Result<()> {
    let mut c = load_config();
    if dir == home() || c.folders.iter().any(|f| f == dir) {
        return Ok(());
    }
    c.folders.push(dir.to_path_buf());
    save_config(&c)
}

/// The text slots for a chosen pack folder: (pack, pack_abs).
pub fn slots_for(dir: &Path, home: &Path) -> (String, String) {
    let abs = dir.to_string_lossy().into_owned();
    match dir.strip_prefix(home) {
        Ok(rel) if !rel.as_os_str().is_empty() => (rel.to_string_lossy().into_owned(), abs),
        _ => (abs.clone(), abs),
    }
}

/// The folder a project's pack slots name, if it is there: the relative
/// one inside the instrument home first, then the absolute one.
pub fn resolve(pack: &str, pack_abs: &str, home: &Path) -> Option<PathBuf> {
    let mut tries: Vec<PathBuf> = Vec::new();
    if !pack.trim().is_empty() {
        let p = Path::new(pack);
        if p.is_absolute() || pack.starts_with('~') {
            tries.push(expand(pack));
        } else {
            tries.push(home.join(p));
        }
    }
    if !pack_abs.trim().is_empty() {
        tries.push(expand(pack_abs));
    }
    tries.into_iter().find(|p| p.is_dir())
}

/// A pack in the browser's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub dir: PathBuf,
    pub name: String,
    pub source: String,
    pub description: String,
    pub arts: Vec<String>,
    /// "SFZ", "NIRU pack" or "Folder" (a guess from what is in it).
    pub format: &'static str,
    pub files: usize,
    pub bytes: u64,
    /// The root it was found under (the home or a folder).
    pub root: PathBuf,
    /// A layered drum pack (`drumpack`): its pieces are listed under it.
    pub drum: bool,
}

fn audio_files(dir: &Path, depth: usize, files: &mut usize, bytes: &mut u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 2 {
                audio_files(&p, depth + 1, files, bytes);
            }
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| pack::AUDIO_EXTS.iter().any(|a| x.eq_ignore_ascii_case(a)))
        {
            *files += 1;
            *bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
}

/// What the browser shows of a pack folder (quick: names and sizes only).
pub fn entry(dir: &Path, root: &Path) -> Entry {
    let mut w = Vec::new();
    let toml = std::fs::read_to_string(dir.join("pack.toml"))
        .map(|t| pack::parse_toml(&t, &mut w))
        .unwrap_or_default();
    let folder = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sfz = pack::sfz_in(dir);
    let arts: Vec<String> = if !sfz.is_empty() {
        sfz.iter()
            .map(|p| {
                p.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            })
            .collect()
    } else {
        pack::art_dirs(dir)
            .iter()
            .map(|p| {
                pack::art_name(
                    &p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
            })
            .collect()
    };
    let (mut files, mut bytes) = (0, 0);
    audio_files(dir, 0, &mut files, &mut bytes);
    Entry {
        dir: dir.to_path_buf(),
        name: toml
            .name
            .clone()
            .unwrap_or_else(|| pack::pack_name(&folder)),
        source: toml.source,
        description: toml.description,
        arts,
        format: if !sfz.is_empty() {
            "SFZ"
        } else if dir.join("pack.toml").is_file() {
            "NIRU pack"
        } else {
            "Folder"
        },
        files,
        bytes,
        root: root.to_path_buf(),
        drum: super::drumpack::is_drum_pack(dir),
    }
}

/// Where layered drum packs are looked for besides the instrument
/// folders: `~/Music/Drum-machines/NIRU Drum Samples` and
/// `~/Music/Drum-machines` (old one-sample packs there are not listed).
pub fn drum_roots() -> Vec<PathBuf> {
    match home_dir() {
        Some(h) => vec![
            h.join("Music/Drum-machines/NIRU Drum Samples"),
            h.join("Music/Drum-machines"),
        ],
        None => Vec::new(),
    }
}

/// The layered drum packs in `roots` (a root that is one, or its
/// subfolders).
pub fn scan_drums(roots: &[PathBuf]) -> Vec<Entry> {
    let mut out = Vec::new();
    for root in roots {
        if super::drumpack::is_drum_pack(root) {
            out.push(entry(root, root));
            continue;
        }
        let Ok(rd) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && !p
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
            })
            .collect();
        dirs.sort();
        for d in dirs.into_iter().take(400) {
            if super::drumpack::is_drum_pack(&d) {
                out.push(entry(&d, root));
            }
        }
    }
    out
}

/// Whether a root the browser looks in is a pack itself rather than a
/// folder of packs: it has a pack.toml, an SFZ or audio files of its own,
/// or is named NIRU-INST-..., or its subfolders are numbered
/// articulations ("01 Dark").
pub fn root_is_pack(root: &Path) -> bool {
    if !pack::is_pack(root) {
        return false;
    }
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    root.join("pack.toml").is_file()
        || !pack::sfz_in(root).is_empty()
        || pack::has_audio(root)
        || pack::pack_name(&name) != name
        || pack::art_dirs(root).iter().all(|d| {
            let n = d
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            pack::art_name(&n) != n
        })
}

/// Every pack under the instrument home and the added folders (a folder
/// that is a pack itself is listed as one), sorted by name.
pub fn scan(roots: &[PathBuf]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for root in roots {
        if root_is_pack(root) {
            out.push(entry(root, root));
            continue;
        }
        let Ok(rd) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && !p
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with('.'))
            })
            .collect();
        dirs.sort();
        for d in dirs.into_iter().take(1000) {
            if pack::is_pack(&d) {
                out.push(entry(&d, root));
            }
        }
    }
    out.sort_by(|a, b| niruaudio::filebrowse::natural_cmp(&a.name, &b.name));
    out.dedup_by(|a, b| a.dir == b.dir);
    out
}

/// The roots the browser looks in: the home, then the added folders.
pub fn roots() -> Vec<PathBuf> {
    let mut v = vec![home()];
    for f in load_config().folders {
        if !v.contains(&f) {
            v.push(f);
        }
    }
    v
}

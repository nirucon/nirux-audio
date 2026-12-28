//! Preset packs: a folder in `~/.local/share/nirux-audio/packs/<pack>/`
//! with a `pack.toml`, and any of `presets/`, `amps/`, `cabs/` and `irs/`.
//!
//! ```toml
//! name = "Northern Doom"
//! version = "1.0.0"
//! requires = "nirurig >= 1.0"
//! author = "..."
//! ```
//!
//! Captures (1.2): `nam/*.nam` (NAM captures of amps and pedals) and
//! `irs/*.wav` (impulse responses), listed in `captures.toml`:
//!
//! ```toml
//! [[capture]]
//! file = "hm2.nam"
//! kind = "nam"        # or "ir"
//! title = "..."
//! ```
//!
//! The files are fetched to each machine and are not part of the pack's
//! release; a preset names one as "pack/stem" (`pack_nam`, `pack_ir`,
//! `p1_nam`, `p1_ir`, `rev_ir` and so on). A capture that is not there is counted on POST
//! and the rig plays without it (`engine.rs`).
//!
//! A pack whose `requires` this NIRURIG does not meet is listed with the
//! reason and left out: its presets are not offered, its amps and cabs do
//! not load. A compatible pack's presets appear in the preset browser as a
//! category of their own (a link in the user preset folder).
use crate::voicing::{amp_from_text, cab_from_text, AmpVoicing, CabVoicing};
use std::path::{Path, PathBuf};

/// This plugin's version, which packs require.
pub const RIG_VERSION: &str = "1.4.1";

/// A pack on disk.
#[derive(Clone, Debug)]
pub struct Pack {
    /// The folder name, used in references ("folder/amp id").
    pub id: String,
    pub name: String,
    pub version: String,
    pub requires: String,
    pub dir: PathBuf,
    /// None when usable, else why not.
    pub problem: Option<String>,
}

/// Parse "1.2.3" (missing parts are zero).
pub fn parse_version(s: &str) -> Option<[u32; 3]> {
    let mut out = [0u32; 3];
    let mut n = 0;
    for (i, p) in s.trim().split('.').enumerate() {
        if i >= 3 {
            return None;
        }
        out[i] = p.trim().parse().ok()?;
        n += 1;
    }
    (n > 0).then_some(out)
}

/// Whether `requires` ("nirurig >= 1.0", "nirurig 1.2", ">=1.1") allows
/// `version`. Err gives the reason to show.
pub fn check_requires(requires: &str, version: &str) -> Result<(), String> {
    let r = requires.trim();
    if r.is_empty() {
        return Ok(());
    }
    let r = r
        .strip_prefix("nirurig")
        .or_else(|| r.strip_prefix("NIRURIG"))
        .unwrap_or(r)
        .trim();
    let (op, ver) = if let Some(v) = r.strip_prefix(">=") {
        (">=", v)
    } else if let Some(v) = r.strip_prefix('=') {
        ("=", v)
    } else {
        (">=", r)
    };
    let want = parse_version(ver).ok_or_else(|| format!("unreadable requires \"{requires}\""))?;
    let have = parse_version(version).unwrap_or([0; 3]);
    let ok = match op {
        "=" => want == have,
        _ => have >= want,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "needs NIRURIG {}.{}{} or newer (this is {version})",
            want[0],
            want[1],
            if want[2] > 0 {
                format!(".{}", want[2])
            } else {
                String::new()
            }
        ))
    }
}

/// `$XDG_DATA_HOME/nirux-audio` (or `~/.local/share/nirux-audio`).
pub fn data_root() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d).join("nirux-audio"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/nirux-audio"))
}

#[cfg(test)]
thread_local! {
    /// Tests: the packs folder for this thread (other tests run beside).
    pub static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// A packs folder for the whole process that wins over the usual one
/// (nirux-audio 0.62.0: NIRUDAW's tests of the NIRUBASS sounds, with or
/// without the real packs). None: `$XDG_DATA_HOME/nirux-audio/packs`.
static ROOT: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Set (or with None clear) the process-wide packs folder.
pub fn set_packs_root(r: Option<PathBuf>) {
    *ROOT.write().unwrap_or_else(|e| e.into_inner()) = r;
}

pub fn packs_root() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(r) = TEST_ROOT.with(|t| t.borrow().clone()) {
        return Some(r);
    }
    if let Some(r) = ROOT.read().unwrap_or_else(|e| e.into_inner()).clone() {
        return Some(r);
    }
    data_root().map(|d| d.join("packs"))
}

/// Read one pack folder.
pub fn read_pack(dir: &Path, version: &str) -> Option<Pack> {
    let text = std::fs::read_to_string(dir.join("pack.toml")).ok()?;
    let id = dir.file_name()?.to_string_lossy().to_string();
    let (name, ver, requires, problem) = match crate::voicing::parse(&text) {
        Ok(doc) => {
            let k = crate::voicing::Keys(&doc.top);
            let requires = k.str("requires", "");
            let problem = check_requires(&requires, version).err();
            (k.str("name", &id), k.str("version", "0"), requires, problem)
        }
        Err(e) => (
            id.clone(),
            String::new(),
            String::new(),
            Some(format!("pack.toml: {e}")),
        ),
    };
    Some(Pack {
        id,
        name,
        version: ver,
        requires,
        dir: dir.to_path_buf(),
        problem,
    })
}

/// Every pack under `root`, sorted by name.
pub fn list_in(root: &Path, version: &str) -> Vec<Pack> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(pack) = read_pack(&p, version) {
                    out.push(pack);
                }
            }
        }
    }
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

pub fn list() -> Vec<Pack> {
    packs_root()
        .map(|r| list_in(&r, RIG_VERSION))
        .unwrap_or_default()
}

fn split_ref(r: &str) -> Option<(&str, &str)> {
    // A preset menu that joins text slots to the preset's folder makes
    // "pack/id" an absolute path ending in it: the last two parts count.
    if r.starts_with('/') {
        let mut it = r.rsplitn(3, '/');
        let id = it.next()?;
        let p = it.next()?;
        return (!p.is_empty() && !id.is_empty() && p != ".." && id != "..").then_some((p, id));
    }
    let (p, id) = r.split_once('/')?;
    (!p.is_empty()
        && !id.is_empty()
        && !p.contains("..")
        && !id.contains("..")
        && !id.contains('/'))
    .then_some((p, id))
}

fn find_file(pack: &Pack, sub: &str, id: &str) -> Result<String, String> {
    let dir = pack.dir.join(sub);
    let rd = std::fs::read_dir(&dir).map_err(|_| format!("{} has no {sub}", pack.name))?;
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    for f in files {
        if let Ok(t) = std::fs::read_to_string(&f) {
            if let Ok(doc) = crate::voicing::parse(&t) {
                if crate::voicing::Keys(&doc.top).str("id", "") == id {
                    return Ok(t);
                }
            }
        }
    }
    Err(format!("{} has no {id}", pack.name))
}

fn usable(root: &Path, pack_id: &str, version: &str) -> Result<Pack, String> {
    let pack =
        read_pack(&root.join(pack_id), version).ok_or_else(|| format!("no pack {pack_id}"))?;
    if let Some(p) = &pack.problem {
        return Err(format!("{}: {p}", pack.name));
    }
    Ok(pack)
}

/// An amp from a pack by "pack/id".
pub fn find_amp_in(root: &Path, r: &str, version: &str) -> Result<AmpVoicing, String> {
    let (p, id) = split_ref(r).ok_or("choose a pack amp")?;
    let pack = usable(root, p, version)?;
    amp_from_text(&find_file(&pack, "amps", id)?)
}

/// A cab from a pack by "pack/id"; its `ir` key, when present, names a
/// WAV in the pack's `irs/` used instead of the model.
pub fn find_cab_in(
    root: &Path,
    r: &str,
    version: &str,
) -> Result<(CabVoicing, Option<PathBuf>), String> {
    let (p, id) = split_ref(r).ok_or("choose a pack cab")?;
    let pack = usable(root, p, version)?;
    let text = find_file(&pack, "cabs", id)?;
    let doc = crate::voicing::parse(&text)?;
    let ir = crate::voicing::Keys(&doc.top).str("ir", "");
    let ir = (!ir.is_empty() && !ir.contains("..")).then(|| pack.dir.join("irs").join(&ir));
    Ok((cab_from_text(&text)?, ir))
}

pub fn find_amp(r: &str) -> Result<AmpVoicing, String> {
    let root = packs_root().ok_or("no data folder")?;
    find_amp_in(&root, r, RIG_VERSION)
}

pub fn find_cab(r: &str) -> Result<(CabVoicing, Option<PathBuf>), String> {
    let root = packs_root().ok_or("no data folder")?;
    find_cab_in(&root, r, RIG_VERSION)
}

/// ("pack/id", name) pairs.
pub type Refs = Vec<(String, String)>;

/// Every amp and cab of the usable packs (menus).
pub fn catalog_in(root: &Path, version: &str) -> (Refs, Refs) {
    let mut amps = Vec::new();
    let mut cabs = Vec::new();
    for pack in list_in(root, version) {
        if pack.problem.is_some() {
            continue;
        }
        for (sub, out) in [("amps", &mut amps), ("cabs", &mut cabs)] {
            let Ok(rd) = std::fs::read_dir(pack.dir.join(sub)) else {
                continue;
            };
            let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            files.sort();
            for f in files {
                let Ok(t) = std::fs::read_to_string(&f) else {
                    continue;
                };
                let Ok(doc) = crate::voicing::parse(&t) else {
                    continue;
                };
                let k = crate::voicing::Keys(&doc.top);
                let id = k.str("id", "");
                if !id.is_empty() {
                    out.push((format!("{}/{id}", pack.id), k.str("name", &id)));
                }
            }
        }
    }
    (amps, cabs)
}

/// Offer each usable pack's presets in the browser: a link
/// `presets/nirurig/<pack name>` to the pack's `presets/`. Links of packs
/// that are gone or became unusable are removed; nothing else is touched.
/// Returns the problems to show (one per unusable pack).
pub fn link_presets_in(data: &Path, version: &str) -> Vec<String> {
    let root = data.join("packs");
    let user = data.join("presets").join("nirurig");
    let packs = list_in(&root, version);
    let mut problems = Vec::new();
    // Remove our stale links (only links that point into packs/).
    if let Ok(rd) = std::fs::read_dir(&user) {
        for e in rd.flatten() {
            let p = e.path();
            let Ok(target) = std::fs::read_link(&p) else {
                continue;
            };
            if !target.starts_with(&root) {
                continue;
            }
            let keep = packs
                .iter()
                .any(|k| k.problem.is_none() && target == k.dir.join("presets"));
            if !keep {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    for pack in &packs {
        if let Some(pr) = &pack.problem {
            problems.push(format!("Pack {}: {pr}", pack.name));
            continue;
        }
        let src = pack.dir.join("presets");
        if !src.is_dir() {
            continue;
        }
        let link = user.join(link_name(&pack.name));
        if std::fs::read_link(&link).is_ok_and(|t| t == src) {
            continue;
        }
        if link.exists() {
            continue; // a real folder of the user's: never replaced
        }
        let _ = std::fs::create_dir_all(&user);
        #[cfg(unix)]
        let _ = std::os::unix::fs::symlink(&src, &link);
    }
    problems
}

/// The folder name of a pack's presets in the user preset folder.
pub fn link_name(pack_name: &str) -> String {
    pack_name
        .chars()
        .map(|c| if c == '/' || c == '\\' { '-' } else { c })
        .collect()
}

pub fn link_presets() -> Vec<String> {
    data_root()
        .map(|d| link_presets_in(&d, RIG_VERSION))
        .unwrap_or_default()
}

// ---- Captures (1.2) ----------------------------------------------------------------

/// What a capture is: a NAM model in `nam/` or an impulse response in `irs/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    Nam,
    Ir,
}

impl CaptureKind {
    pub fn folder(self) -> &'static str {
        match self {
            CaptureKind::Nam => "nam",
            CaptureKind::Ir => "irs",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            CaptureKind::Nam => "nam",
            CaptureKind::Ir => "wav",
        }
    }
}

/// Why a capture reference does not play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureError {
    /// Nothing chosen.
    Empty,
    /// A pack capture whose file is not on this machine (yet).
    Missing(String),
    /// Anything else (no such pack, an unusable pack, a bad reference).
    Bad(String),
}

impl CaptureError {
    pub fn text(&self) -> String {
        match self {
            CaptureError::Empty => String::new(),
            CaptureError::Missing(m) | CaptureError::Bad(m) => m.clone(),
        }
    }
}

/// Whether text slot value `r` names a file rather than a pack capture
/// (it ends in the kind's extension).
pub fn is_file_ref(r: &str, kind: CaptureKind) -> bool {
    std::path::Path::new(r)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(kind.ext()))
}

/// The file a capture reference plays, under the packs in `root`: a
/// `.nam` (or `.wav`) path as it is, or "pack/stem" in the pack's `nam/`
/// (or `irs/`), the extension added.
pub fn capture_path_in(
    root: &Path,
    r: &str,
    kind: CaptureKind,
    version: &str,
) -> Result<PathBuf, CaptureError> {
    if r.trim().is_empty() {
        return Err(CaptureError::Empty);
    }
    if is_file_ref(r, kind) {
        return Ok(PathBuf::from(r));
    }
    if kind == CaptureKind::Nam && niruaudio::outboard::is_ref(r) {
        return rack_capture(r);
    }
    let (p, stem) =
        split_ref(r).ok_or_else(|| CaptureError::Bad(format!("not a pack capture: {r}")))?;
    let pack = usable(root, p, version).map_err(CaptureError::Bad)?;
    let f = pack
        .dir
        .join(kind.folder())
        .join(format!("{stem}.{}", kind.ext()));
    if f.is_file() {
        Ok(f)
    } else {
        Err(CaptureError::Missing(format!(
            "{}: capture {stem} missing, run tools/t3k fetch",
            pack.name
        )))
    }
}

/// 1.4.1: the capture a NIRURACK unit reference (`rack:<unit>/<setting>`)
/// plays, from the rack packs and the rack's user folder (the catalog
/// NIRURACK reads): the left capture of a stereo pair. A unit that is not
/// installed is missing (the loader looks again), not broken.
pub fn rack_capture(r: &str) -> Result<PathBuf, CaptureError> {
    let (cat, _) = niruaudio::outboard::catalog();
    let f = niruaudio::outboard::ref_file(&cat, r).map_err(CaptureError::Missing)?;
    if f.is_file() {
        Ok(f)
    } else {
        Err(CaptureError::Missing(format!(
            "{}: capture missing",
            niruaudio::outboard::ref_label(&cat, r)
        )))
    }
}

/// The name a NAM reference shows: a rack unit's name and setting
/// ("NEVE 1073LB Line +10"), else the file's stem.
pub fn nam_label(r: &str) -> String {
    if niruaudio::outboard::is_ref(r) {
        let (cat, _) = niruaudio::outboard::catalog();
        return niruaudio::outboard::ref_label(&cat, r);
    }
    std::path::Path::new(r)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// 1.4.1: the NIRURACK units a NAM slot can play, after the pack
/// captures: ("rack:<unit>/<setting>", "UNIT setting").
pub fn rack_catalog() -> Refs {
    let (cat, _) = niruaudio::outboard::catalog();
    niruaudio::outboard::refs(&cat)
        .into_iter()
        .map(|(r, unit, setting, _)| (r, format!("{unit} {setting}")))
        .collect()
}

pub fn capture_path(r: &str, kind: CaptureKind) -> Result<PathBuf, CaptureError> {
    let root = packs_root().ok_or(CaptureError::Bad("no data folder".into()))?;
    capture_path_in(&root, r, kind, RIG_VERSION)
}

/// A pack's `captures.toml` entries: (file, kind).
pub fn listed_captures(pack: &Pack) -> Vec<(String, CaptureKind)> {
    let Ok(text) = std::fs::read_to_string(pack.dir.join("captures.toml")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur: Option<(String, CaptureKind)> = None;
    let unq = |v: &str| v.trim().trim_matches('"').to_string();
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("[[") {
            if let Some(c) = cur.take().filter(|c| !c.0.is_empty()) {
                out.push(c);
            }
            if l.trim_start_matches('[').trim_end_matches(']').trim() == "capture" {
                cur = Some((String::new(), CaptureKind::Nam));
            }
            continue;
        }
        let Some(c) = cur.as_mut() else {
            continue;
        };
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        // Values are plain strings or numbers; a `#` after one is a comment.
        let v = match v.trim().strip_prefix('"') {
            Some(rest) => rest.split('"').next().unwrap_or("").to_string(),
            None => unq(v.split('#').next().unwrap_or("")),
        };
        match k.trim() {
            "file" => c.0 = v,
            "kind" if v.eq_ignore_ascii_case("ir") => c.1 = CaptureKind::Ir,
            "kind" => c.1 = CaptureKind::Nam,
            _ => {}
        }
    }
    if let Some(c) = cur.filter(|c| !c.0.is_empty()) {
        out.push(c);
    }
    out
}

/// The files a pack's `captures.toml` lists that are not in its `nam/`
/// or `irs/`.
pub fn missing_captures(pack: &Pack) -> Vec<String> {
    listed_captures(pack)
        .into_iter()
        .filter(|(f, k)| f.contains("..") || !pack.dir.join(k.folder()).join(f).is_file())
        .map(|(f, _)| f)
        .collect()
}

/// The POST page's note for a pack with captures missing.
pub fn missing_note(pack: &Pack) -> Option<String> {
    let n = missing_captures(pack).len();
    (n > 0).then(|| {
        format!(
            "{n} capture{} missing, run tools/t3k fetch",
            if n == 1 { "" } else { "s" }
        )
    })
}

/// Every capture of kind `kind` in the usable packs: ("pack/stem", stem),
/// sorted by pack and file (the pedal's and the amp's capture menus).
pub fn capture_catalog_in(root: &Path, kind: CaptureKind, version: &str) -> Refs {
    let mut out = Vec::new();
    for pack in list_in(root, version) {
        if pack.problem.is_some() {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(pack.dir.join(kind.folder())) else {
            continue;
        };
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && is_file_ref(&p.to_string_lossy(), kind))
            .collect();
        files.sort();
        for f in files {
            if let Some(stem) = f.file_stem().map(|s| s.to_string_lossy().to_string()) {
                out.push((format!("{}/{stem}", pack.id), stem));
            }
        }
    }
    out
}

/// Every capture of kind `kind` a slot can step through: the packs'
/// captures, then (NAM, 1.4.1) the NIRURACK units.
pub fn capture_catalog(kind: CaptureKind) -> Refs {
    let mut v = packs_root()
        .map(|r| capture_catalog_in(&r, kind, RIG_VERSION))
        .unwrap_or_default();
    if kind == CaptureKind::Nam {
        v.extend(rack_catalog());
    }
    v
}

/// The capture references in a preset's text slots that do not play
/// here (missing or unusable), for the browser's mark.
pub fn preset_missing(p: &niruaudio::preset::Preset) -> usize {
    use crate::params::{string_is_ir, STRINGS, STR_SLOT_NAM0};
    let Some(root) = packs_root() else {
        return 0;
    };
    let mut n = 0;
    for (slot, key) in STRINGS.iter().enumerate().skip(STR_SLOT_NAM0) {
        let kind = if string_is_ir(slot) {
            CaptureKind::Ir
        } else {
            CaptureKind::Nam
        };
        if let Some(r) = p.string(key) {
            if is_file_ref(r, kind) {
                continue; // the user's own file: not a pack capture
            }
            if capture_path_in(&root, r, kind, RIG_VERSION).is_err() {
                n += 1;
            }
        }
    }
    n
}

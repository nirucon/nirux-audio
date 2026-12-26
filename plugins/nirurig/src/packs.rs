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
//! A pack whose `requires` this NIRURIG does not meet is listed with the
//! reason and left out: its presets are not offered, its amps and cabs do
//! not load. A compatible pack's presets appear in the preset browser as a
//! category of their own (a link in the user preset folder).
use crate::voicing::{amp_from_text, cab_from_text, AmpVoicing, CabVoicing};
use std::path::{Path, PathBuf};

/// This plugin's version, which packs require.
pub const RIG_VERSION: &str = "1.1.0";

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

pub fn packs_root() -> Option<PathBuf> {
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
    let (p, id) = r.split_once('/')?;
    (!p.is_empty() && !id.is_empty() && !p.contains("..") && !id.contains("..")).then_some((p, id))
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

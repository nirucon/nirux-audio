//! The shared sample library: `~/.local/share/nirux-audio/samples/` (or
//! under `$XDG_DATA_HOME`), one folder per category (`samples/Drums/kick.wav`)
//! so it is easy to browse in REAPER's Media Explorer too.
//!
//! Saved samples are 24-bit WAV with their metadata (`meta`). Any other
//! audio file found in the folders is listed by its file name; its length
//! is not read here (seconds 0). Nothing outside the library folder is
//! ever renamed, moved or deleted.
use crate::audio::Audio;
use crate::meta::{self, Meta};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

/// The library folder under `~/.local/share/nirux-audio/`.
pub const LIBRARY: &str = "samples";
pub const CATEGORIES: [&str; 9] = [
    "Drums", "Vocal", "Texture", "Metal", "Field", "Vinyl", "Synth", "Loop", "Other",
];
/// Audio files listed.
pub const EXTS: [&str; 9] = [
    "wav", "wave", "flac", "ogg", "oga", "mp3", "aif", "aiff", "aifc",
];
/// The link made in the music folder.
pub const LINK_NAME: &str = "NIRUX Samples";
/// Tags kept per sample.
pub const MAX_TAGS: usize = 12;

/// The library folder.
pub fn library_dir() -> Option<PathBuf> {
    niruaudio::files::library_dir(LIBRARY)
}

/// One file of the library.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub category: String,
    pub tags: Vec<String>,
    pub root: Option<u8>,
    pub bpm: Option<f32>,
    /// 0 when not known (files other than WAV).
    pub seconds: f32,
    pub rate: u32,
    pub channels: u16,
    pub modified: SystemTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Newest,
    Name,
}

/// The category spelled as in `CATEGORIES`, when `name` is one.
pub fn category(name: &str) -> Option<&'static str> {
    let name = name.trim();
    CATEGORIES
        .iter()
        .find(|c| c.eq_ignore_ascii_case(name))
        .copied()
}

fn is_wav(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("wave"))
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn entry(path: PathBuf) -> Option<Entry> {
    let md = fs::metadata(&path).ok()?;
    if !md.is_file() {
        return None;
    }
    let (m, info) = if is_wav(&path) {
        match meta::read_meta_file(&path) {
            Ok((m, i)) => (m, Some(i)),
            Err(_) => (Meta::default(), None),
        }
    } else {
        (Meta::default(), None)
    };
    let folder = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cat = category(&m.category)
        .or_else(|| category(&folder))
        .unwrap_or("Other");
    let name = if m.name.trim().is_empty() {
        stem(&path)
    } else {
        m.name.trim().to_string()
    };
    let mut tags = Vec::new();
    for t in &m.tags {
        let t = t.trim().to_lowercase();
        if !t.is_empty() && !tags.contains(&t) {
            tags.push(t);
        }
    }
    let (seconds, rate, channels) = match info {
        Some(i) if i.rate > 0 => (i.frames as f32 / i.rate as f32, i.rate, i.channels),
        _ => (0.0, 0, 0),
    };
    Some(Entry {
        path,
        name,
        category: cat.to_string(),
        tags,
        root: m.root,
        bpm: m.bpm,
        seconds,
        rate,
        channels,
        modified: md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
    })
}

/// Every audio file under `dir` (three levels deep), newest first.
pub fn scan(dir: &Path) -> Vec<Entry> {
    scan_sorted(dir, Sort::Newest)
}

pub fn scan_sorted(dir: &Path, by: Sort) -> Vec<Entry> {
    let mut out: Vec<Entry> = niruaudio::files::list(dir, &EXTS)
        .into_iter()
        .filter_map(entry)
        .collect();
    sort(&mut out, by);
    out
}

pub fn sort(entries: &mut [Entry], by: Sort) {
    let key = |e: &Entry| (e.name.to_lowercase(), e.path.clone());
    match by {
        Sort::Name => entries.sort_by_cached_key(key),
        Sort::Newest => entries.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| key(a).cmp(&key(b)))
        }),
    }
}

/// Indices of the entries matching every word of `query` (in the name, a
/// tag or the category, ignoring case), the category and the tag (None:
/// any).
pub fn filter(
    entries: &[Entry],
    query: &str,
    category: Option<&str>,
    tag: Option<&str>,
) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            if category.is_some_and(|c| !e.category.eq_ignore_ascii_case(c)) {
                return false;
            }
            if let Some(t) = tag {
                let t = t.to_lowercase();
                if !e.tags.iter().any(|x| x.to_lowercase() == t) {
                    return false;
                }
            }
            let name = e.name.to_lowercase();
            let cat = e.category.to_lowercase();
            words.iter().all(|w| {
                name.contains(w.as_str())
                    || cat.contains(w.as_str())
                    || e.tags.iter().any(|t| t.to_lowercase().contains(w.as_str()))
            })
        })
        .map(|(i, _)| i)
        .collect()
}

/// Every tag with the number of entries carrying it, most used first.
pub fn tags(entries: &[Entry]) -> Vec<(String, usize)> {
    let mut count: HashMap<String, usize> = HashMap::new();
    for e in entries {
        for t in &e.tags {
            *count.entry(t.to_lowercase()).or_default() += 1;
        }
    }
    let mut out: Vec<(String, usize)> = count.into_iter().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// Free tags typed by the user, split at commas, semicolons and spaces:
/// lower case, without a leading '#', deduplicated, at most `MAX_TAGS`.
pub fn parse_tags(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let t: String = t
            .trim_start_matches('#')
            .to_lowercase()
            .chars()
            .take(40)
            .collect();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
            if out.len() == MAX_TAGS {
                break;
            }
        }
    }
    out
}

fn clean_tags(tags: &[String]) -> Vec<String> {
    parse_tags(&tags.join(","))
}

/// A name safe as a file name (without the extension).
fn clean_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if s.len() > 4
        && s.get(s.len() - 4..)
            .is_some_and(|e| e.eq_ignore_ascii_case(".wav"))
    {
        s.truncate(s.len() - 4);
    }
    let s: String = s
        .trim()
        .trim_start_matches('.')
        .trim()
        .chars()
        .take(100)
        .collect();
    if s.is_empty() {
        "sample".into()
    } else {
        s
    }
}

/// `folder/stem.ext`, or "stem 2.ext", "stem 3.ext"... when taken. `own`
/// is the file being renamed (its own name counts as free).
fn unique(folder: &Path, stem: &str, ext: &str, own: Option<&Path>) -> PathBuf {
    let file = |n: usize| {
        let s = if n < 2 {
            stem.to_string()
        } else {
            format!("{stem} {n}")
        };
        if ext.is_empty() {
            folder.join(s)
        } else {
            folder.join(format!("{s}.{ext}"))
        }
    };
    for n in 1..10_000 {
        let p = file(n);
        if own == Some(p.as_path()) || fs::symlink_metadata(&p).is_err() {
            return p;
        }
    }
    file(10_000)
}

/// `path` resolved inside the library: (the library folder resolved, the
/// file resolved). Anything outside is refused.
fn inside(dir: &Path, path: &Path) -> io::Result<(PathBuf, PathBuf)> {
    let root = fs::canonicalize(dir)?;
    let p = fs::canonicalize(path)?;
    if p == root || !p.starts_with(&root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is not in the sample library",
        ));
    }
    Ok((root, p))
}

/// A resolved path inside the library given back under `dir` as passed.
fn under(dir: &Path, root: &Path, p: &Path) -> PathBuf {
    match p.strip_prefix(root) {
        Ok(rel) => dir.join(rel),
        Err(_) => p.to_path_buf(),
    }
}

/// Save `a` as 24-bit WAV into `dir/<category>/<name>.wav` (a free name),
/// creating the folders. INAM is the file name chosen. Returns the path.
pub fn save(dir: &Path, a: &Audio, meta: &Meta) -> io::Result<PathBuf> {
    let cat = category(&meta.category).unwrap_or("Other");
    let folder = dir.join(cat);
    fs::create_dir_all(&folder)?;
    let name = clean_name(&meta.name);
    let mut m = meta.clone();
    m.category = cat.to_string();
    m.tags = clean_tags(&meta.tags);
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let tmp = folder.join(format!(
        ".nirusample-save-{}-{}.tmp",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    for _ in 0..100 {
        let path = unique(&folder, &name, "wav", None);
        m.name = stem(&path);
        fs::write(&tmp, meta::write_wav24(a, &m))?;
        // A hard link never replaces a file another save made meanwhile.
        let linked = fs::hard_link(&tmp, &path);
        let _ = fs::remove_file(&tmp);
        match linked {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free file name",
    ))
}

/// Write a WAV's metadata; a WAV this cannot parse is left as it is.
fn update_wav(path: &Path, f: impl FnOnce(&mut Meta)) -> io::Result<()> {
    let mut m = match meta::read_meta_file(path) {
        Ok((m, _)) => m,
        Err(e) if e.kind() == io::ErrorKind::InvalidData => return Ok(()),
        Err(e) => return Err(e),
    };
    f(&mut m);
    match meta::update_meta_file(path, &m) {
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Ok(()),
        r => r,
    }
}

fn ext_of(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Rename a file of the library (and its INAM for WAV) within its folder,
/// to a free name. Returns the new path.
pub fn rename(dir: &Path, path: &Path, new_name: &str) -> io::Result<PathBuf> {
    let (root, p) = inside(dir, path)?;
    let folder = p.parent().unwrap_or(&root).to_path_buf();
    let target = unique(&folder, &clean_name(new_name), &ext_of(&p), Some(&p));
    if is_wav(&p) {
        let name = stem(&target);
        update_wav(&p, |m| m.name = name)?;
    }
    if target != p {
        fs::rename(&p, &target)?;
    }
    Ok(under(dir, &root, &target))
}

/// Change the category and tags of a file. A WAV gets them written into
/// its metadata; any file moves to the category's folder unless it is
/// already somewhere under it (other formats keep no tags). Returns the
/// new path.
pub fn set_meta(
    dir: &Path,
    path: &Path,
    category_name: &str,
    tags: &[String],
) -> io::Result<PathBuf> {
    let (root, p) = inside(dir, path)?;
    let cat = category(category_name).unwrap_or("Other");
    if is_wav(&p) {
        let own = stem(&p);
        let tags = clean_tags(tags);
        update_wav(&p, |m| {
            if m.name.trim().is_empty() {
                m.name = own;
            }
            m.category = cat.to_string();
            m.tags = tags;
        })?;
    }
    let folder = root.join(cat);
    if p.starts_with(&folder) {
        return Ok(under(dir, &root, &p));
    }
    fs::create_dir_all(&folder)?;
    let target = unique(&folder, &stem(&p), &ext_of(&p), None);
    fs::rename(&p, &target)?;
    Ok(under(dir, &root, &target))
}

/// Delete a file of the library (nothing outside it, no folders).
pub fn delete(dir: &Path, path: &Path) -> io::Result<()> {
    let (_, p) = inside(dir, path)?;
    if !p.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
    }
    fs::remove_file(p)
}

/// The music folder: XDG_MUSIC_DIR from `user-dirs.dirs` text, else
/// `home/Music`. None when the entry is set to the home folder itself
/// (the XDG way of turning a folder off).
pub fn music_dir_from(user_dirs: Option<&str>, home: &Path) -> Option<PathBuf> {
    let value = user_dirs.and_then(|t| {
        t.lines()
            .map(str::trim)
            .filter(|l| !l.starts_with('#'))
            .find_map(|l| l.strip_prefix("XDG_MUSIC_DIR="))
            .map(|v| v.trim().trim_matches('"').to_string())
    });
    let path = match value {
        Some(v) => {
            let p = if let Some(rest) = v.strip_prefix("$HOME") {
                home.join(rest.trim_start_matches('/'))
            } else {
                PathBuf::from(v)
            };
            if !p.is_absolute() {
                return None;
            }
            p
        }
        None => home.join("Music"),
    };
    let norm = |p: &Path| p.components().collect::<PathBuf>();
    if norm(&path) == norm(home) {
        return None;
    }
    Some(path)
}

/// The music folder of this user (from the environment).
pub fn music_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let text = fs::read_to_string(config.join("user-dirs.dirs")).ok();
    music_dir_from(text.as_deref(), &home)
}

/// Create `<music>/NIRUX Samples` as a link to the library when the music
/// folder exists and nothing has that name yet. Returns the link when it
/// exists afterwards and leads to the library. Never replaces anything.
pub fn ensure_music_link(dir: &Path) -> Option<PathBuf> {
    ensure_music_link_in(dir, &music_dir()?)
}

pub fn ensure_music_link_in(dir: &Path, music: &Path) -> Option<PathBuf> {
    if !music.is_dir() {
        return None;
    }
    let link = music.join(LINK_NAME);
    let leads_here = |l: &Path| match (fs::canonicalize(l), fs::canonicalize(dir)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if fs::symlink_metadata(&link).is_ok() {
        return leads_here(&link).then_some(link);
    }
    fs::create_dir_all(dir).ok()?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir, &link).ok()?;
        leads_here(&link).then_some(link)
    }
    #[cfg(not(unix))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nirusample-test-{}-library-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn tone() -> Audio {
        Audio::new(44100.0, vec![vec![0.25; 4410], vec![-0.25; 4410]])
    }

    fn m(name: &str, cat: &str, tags: &[&str]) -> Meta {
        Meta {
            name: name.into(),
            category: cat.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Meta::default()
        }
    }

    #[test]
    fn save_scan_filter_and_tags() {
        let dir = tmp("scan");
        let lib = dir.join("samples");
        let a = tone();
        let p1 = save(&lib, &a, &m("Kick", "drums", &["Dark", "low"])).unwrap();
        let p2 = save(&lib, &a, &m("Kick", "Drums", &["dark"])).unwrap();
        let p3 = save(
            &lib,
            &a,
            &m("../Chain/rattle.wav", "Metal", &["dark", "rattle"]),
        )
        .unwrap();
        let p4 = save(&lib, &a, &m("", "nonsense", &[])).unwrap();
        assert_eq!(p1, lib.join("Drums/Kick.wav"));
        assert_eq!(p2, lib.join("Drums/Kick 2.wav"));
        assert_eq!(p3, lib.join("Metal/_Chain_rattle.wav"));
        assert_eq!(p4, lib.join("Other/sample.wav"));
        // Other files: named by their stem, category from the folder.
        fs::create_dir_all(lib.join("Vinyl")).unwrap();
        fs::write(lib.join("Vinyl/crackle.flac"), b"fLaC").unwrap();
        fs::write(lib.join("notes.txt"), b"x").unwrap();
        fs::write(lib.join("Drums/broken.wav"), b"RIFF").unwrap();
        let all = scan_sorted(&lib, Sort::Name);
        let names: Vec<&str> = all.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "_Chain_rattle",
                "broken",
                "crackle",
                "Kick",
                "Kick 2",
                "sample"
            ]
        );
        let kick = &all[3];
        assert_eq!(kick.category, "Drums");
        assert_eq!(kick.tags, ["dark", "low"]);
        assert_eq!(kick.rate, 44100);
        assert_eq!(kick.channels, 2);
        assert!((kick.seconds - 0.1).abs() < 1e-4);
        assert_eq!(all[2].category, "Vinyl");
        assert_eq!(all[2].seconds, 0.0);
        assert_eq!(all[1].category, "Drums");
        assert_eq!(scan(&lib).len(), 6);

        let pick = |q: &str, c: Option<&str>, t: Option<&str>| -> Vec<&str> {
            filter(&all, q, c, t)
                .into_iter()
                .map(|i| all[i].name.as_str())
                .collect()
        };
        assert_eq!(pick("kick", None, None), ["Kick", "Kick 2"]);
        assert_eq!(pick("KICK low", None, None), ["Kick"]);
        assert_eq!(pick("dark", Some("metal"), None), ["_Chain_rattle"]);
        assert_eq!(pick("", Some("Drums"), Some("DARK")), ["Kick", "Kick 2"]);
        assert_eq!(pick("vinyl", None, None), ["crackle"]);
        assert_eq!(pick("", None, None).len(), 6);
        assert!(pick("nothing", None, None).is_empty());
        let t = tags(&all);
        assert_eq!(t[0], ("dark".to_string(), 3));
        assert_eq!(t[1..], [("low".to_string(), 1), ("rattle".to_string(), 1)]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rename_set_meta_and_delete() {
        let dir = tmp("edit");
        let lib = dir.join("samples");
        let a = tone();
        let p = save(&lib, &a, &m("Hit", "Metal", &["iron"])).unwrap();
        let q = save(&lib, &a, &m("Gong", "Metal", &[])).unwrap();
        let r = rename(&lib, &p, "Gong").unwrap();
        assert_eq!(r, lib.join("Metal/Gong 2.wav"));
        assert!(!p.exists() && q.exists());
        assert_eq!(meta::read_meta_file(&r).unwrap().0.name, "Gong 2");
        // Renaming to its own name keeps the file.
        assert_eq!(rename(&lib, &r, "Gong 2").unwrap(), r);
        let s = set_meta(
            &lib,
            &r,
            "texture",
            &["Wide".into(), "wide".into(), "soft".into()],
        )
        .unwrap();
        assert_eq!(s, lib.join("Texture/Gong 2.wav"));
        let (mm, _) = meta::read_meta_file(&s).unwrap();
        assert_eq!(mm.category, "Texture");
        assert_eq!(mm.tags, ["wide", "soft"]);
        assert_eq!(mm.name, "Gong 2");
        // Same category: stays put, a clash in the target folder gets a number.
        assert_eq!(set_meta(&lib, &s, "Texture", &[]).unwrap(), s);
        let t = set_meta(&lib, &q, "Texture", &[]).unwrap();
        assert_eq!(t, lib.join("Texture/Gong.wav"));
        let u = save(&lib, &a, &m("Gong", "Metal", &[])).unwrap();
        assert_eq!(
            set_meta(&lib, &u, "Texture", &[]).unwrap(),
            lib.join("Texture/Gong 3.wav")
        );
        // Outside the library: refused, and the file stays.
        let outside = dir.join("keep.wav");
        fs::write(&outside, b"mine").unwrap();
        assert!(delete(&lib, &outside).is_err());
        assert!(delete(&lib, &lib.join("Texture/../../keep.wav")).is_err());
        assert!(rename(&lib, &outside, "x").is_err());
        assert!(set_meta(&lib, &outside, "Drums", &[]).is_err());
        assert!(delete(&lib, &lib).is_err());
        assert!(delete(&lib, &lib.join("Texture")).is_err());
        assert!(outside.exists());
        delete(&lib, &t).unwrap();
        assert!(!t.exists());
        assert!(delete(&lib, &t).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parses_tags() {
        assert_eq!(parse_tags("dark, metal  hit"), ["dark", "metal", "hit"]);
        assert_eq!(parse_tags(" Dark;DARK,#dark\t#Låg "), ["dark", "låg"]);
        assert!(parse_tags(" ,, ; ").is_empty());
        let many: String = (0..20).map(|i| format!("t{i} ")).collect();
        assert_eq!(parse_tags(&many).len(), MAX_TAGS);
    }

    #[test]
    fn finds_the_music_folder() {
        let home = Path::new("/home/someone");
        assert_eq!(music_dir_from(None, home), Some(home.join("Music")));
        let t = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_MUSIC_DIR=\"$HOME/Musik\"\n";
        assert_eq!(music_dir_from(Some(t), home), Some(home.join("Musik")));
        let t = "XDG_MUSIC_DIR=\"/data/music\"";
        assert_eq!(
            music_dir_from(Some(t), home),
            Some(PathBuf::from("/data/music"))
        );
        assert_eq!(music_dir_from(Some("XDG_MUSIC_DIR=\"$HOME/\""), home), None);
        assert_eq!(
            music_dir_from(Some("XDG_MUSIC_DIR=\"relative\""), home),
            None
        );
        assert_eq!(
            music_dir_from(Some("XDG_VIDEOS_DIR=\"$HOME/V\""), home),
            Some(home.join("Music"))
        );
    }

    #[test]
    fn music_link() {
        let dir = tmp("link");
        let lib = dir.join("data/nirux-audio/samples");
        let music = dir.join("Music");
        // No music folder: nothing made.
        assert_eq!(ensure_music_link_in(&lib, &music), None);
        assert!(!lib.exists());
        fs::create_dir_all(&music).unwrap();
        let link = ensure_music_link_in(&lib, &music).unwrap();
        assert_eq!(link, music.join(LINK_NAME));
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            fs::canonicalize(&link).unwrap(),
            fs::canonicalize(&lib).unwrap()
        );
        // A second call keeps the link.
        assert_eq!(ensure_music_link_in(&lib, &music), Some(link.clone()));
        // Something else with that name is never replaced.
        let music2 = dir.join("Music2");
        fs::create_dir_all(music2.join(LINK_NAME)).unwrap();
        fs::write(music2.join(LINK_NAME).join("mine.wav"), b"x").unwrap();
        assert_eq!(ensure_music_link_in(&lib, &music2), None);
        assert!(music2.join(LINK_NAME).join("mine.wav").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}

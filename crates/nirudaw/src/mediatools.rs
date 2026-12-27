//! The project's media tools (1.5.0): what takes disk space (DISK),
//! bringing the files a project uses from outside its folder in
//! (COLLECT), and packing a finished project small (ARCHIVE).
//!
//! - DISK: the project folder by what uses it: each track's takes (the
//!   ones that play and the others), media nothing uses (with what still
//!   keeps them: undo steps, autosaves, saved versions), the versions,
//!   recordings of Live and retro capture, exports, waveform overviews,
//!   and files outside the folder that plugins name.
//! - COLLECT: every file a plugin names from outside the project folder
//!   (a sample, an impulse response) is copied into `media/collected/`
//!   and the plugin is pointed at the copy; a name that no longer exists
//!   but has its copy there is pointed at it again (after the folder
//!   moved). One undo step; originals are never touched.
//! - ARCHIVE: a new project folder beside the others with only what the
//!   project uses, the audio as FLAC where that is lossless (`flac.rs`;
//!   32-bit float audio that is not on a 16 or 24-bit grid stays WAV),
//!   no versions, no autosave, no undo history. It opens like any
//!   project: the first open turns the FLAC files back into the exact
//!   WAV files (`restore`) and it renders bit for bit as the original.
use crate::engine::media::{float_header, Media};
use crate::model::{ClipData, Project};
use crate::ops::Op;
use crate::taketools::{self as tt, MediaReport};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The marker file of an archived project (and what it holds).
pub const ARCHIVE_FILE: &str = "ARCHIVE.json";
/// Where COLLECT puts the copies.
pub const COLLECTED: &str = "media/collected";

/// One track's share of the media: the files its clips' takes use.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackDisk {
    pub id: u32,
    pub name: String,
    /// Bytes of the files of takes that play (the take shown or in the
    /// comp).
    pub playing: u64,
    /// Bytes of the files only other takes use.
    pub idle: u64,
    /// Takes of all its clips, and how many do not play.
    pub takes: u32,
    pub idle_takes: u32,
    /// Its distinct media files.
    pub files: u32,
}

/// A file outside the project folder that a plugin's state names.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Outside {
    /// The path as the plugin has it.
    pub path: String,
    pub bytes: u64,
    /// The track ("MASTER" for the master's effects) and the plugin.
    pub track: String,
    pub plugin: String,
    /// The file is gone (a copy in `media/collected` may stand in).
    pub missing: bool,
}

/// What takes the project folder's space (`ToEngine::Disk`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskReport {
    /// The whole project folder.
    pub total: u64,
    /// The audio files in media/ (overviews not counted).
    pub media: u64,
    pub tracks: Vec<TrackDisk>,
    /// Media files the project does not use, by what still keeps them.
    pub unused: MediaReport,
    /// Saved versions (Ctrl+S) and autosave versions: count and bytes of
    /// the version files themselves.
    pub saved_versions: (u32, u64),
    pub auto_versions: (u32, u64),
    /// Other folders and files: "live", "export", "overviews", ...
    pub other: Vec<(String, u64)>,
    /// Files outside the folder that plugins use (COLLECT copies them).
    pub outside: Vec<Outside>,
    /// The project is an unopened archive.
    #[serde(default)]
    pub archive: bool,
}

impl DiskReport {
    /// Bytes of outside files COLLECT would copy.
    pub fn outside_bytes(&self) -> u64 {
        self.outside
            .iter()
            .filter(|o| !o.missing)
            .map(|o| o.bytes)
            .sum()
    }
}

fn size_of(p: &Path) -> u64 {
    std::fs::symlink_metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// Bytes of everything under `p` (links are not followed).
pub fn tree_size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else {
        return 0;
    };
    if !m.is_dir() {
        return m.len();
    }
    std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| tree_size(&e.path()))
        .sum()
}

/// Is `rel` an audio file of the media folder (not an overview or a part)?
fn is_media_audio(name: &str) -> bool {
    name.ends_with(".wav")
}

/// Every audio file under media/ (relative to the project, sorted).
pub fn media_files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                walk(root, &p, out);
            } else if ft.is_file() {
                if let Ok(rel) = p.strip_prefix(root) {
                    let rel = rel.to_string_lossy().into_owned();
                    if is_media_audio(&rel) {
                        out.push(rel);
                    }
                }
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, &dir.join("media"), &mut v);
    v.sort();
    v
}

// --------------------------------------------------------- plugin paths

/// The text slots (`string.KEY = "VALUE"`) of a plugin state: (line
/// index, key, value).
fn string_slots(state: &str) -> Vec<(usize, String, String)> {
    let mut v = Vec::new();
    for (i, line) in state.lines().enumerate() {
        let t = line.trim();
        if !t.starts_with(niruaudio::preset::STRING_PREFIX) {
            continue;
        }
        let Some((k, val)) = t.split_once('=') else {
            continue;
        };
        v.push((i, k.trim().to_string(), unquote(val.trim())));
    }
    v
}

fn unquote(v: &str) -> String {
    let Some(inner) = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')) else {
        return v.to_string();
    };
    let mut out = String::new();
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Quoted as `niruaudio::preset` writes text values.
fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `state` with text slot line `line` set to `value`.
fn set_slot(state: &str, line: usize, key: &str, value: &str) -> String {
    let mut out: Vec<String> = state.lines().map(str::to_string).collect();
    if let Some(l) = out.get_mut(line) {
        *l = format!("{key} = {}", quote(value));
    }
    let mut s = out.join("\n");
    if state.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// A text slot value as a path to a file, if it looks like one: absolute
/// or `~/`. Relative values are names, not files.
fn as_path(v: &str) -> Option<PathBuf> {
    if v.trim().is_empty() {
        return None;
    }
    let p = PathBuf::from(niruaudio::preset::resolve_path(v, None));
    p.is_absolute().then_some(p)
}

/// Every plugin slot of the project: (slot id, track name, plugin, state).
fn slots(p: &Project) -> Vec<(u32, String, String, String)> {
    let mut v = Vec::new();
    for t in &p.tracks {
        for s in t.slots() {
            v.push((s.id, t.name.clone(), s.plugin.clone(), s.state.clone()));
        }
    }
    for s in &p.master.fx {
        v.push((s.id, "MASTER".into(), s.plugin.clone(), s.state.clone()));
    }
    v
}

/// Is `p` inside the project folder `dir`?
fn inside(dir: &Path, p: &Path) -> bool {
    let d = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let q = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    q.starts_with(&d)
}

/// The copy COLLECT made of `name` (a file name) in this project, if any.
fn collected_copy(dir: &Path, name: &str) -> Option<PathBuf> {
    let c = dir.join(COLLECTED).join(name);
    c.is_file().then_some(c)
}

// 1.7.0 kit
/// A kit (`.../media/kits/NAME/...`, a file or a folder) that is not
/// there, whose copy is in this project's `media/kits`.
fn kit_copy(dir: &Path, path: &Path) -> Option<PathBuf> {
    if path.exists() {
        return None;
    }
    let s = path.to_string_lossy();
    let at = s.rfind(&format!("/{}/", crate::drumkit::KITS))?;
    let c = dir.join(&s[at + 1..]);
    c.exists().then_some(c)
}

/// The files outside the project folder its plugins name.
pub fn outside_files(dir: &Path, p: &Project) -> Vec<Outside> {
    let mut v: Vec<Outside> = Vec::new();
    for (_, track, plugin, state) in slots(p) {
        for (_, _, val) in string_slots(&state) {
            let Some(path) = as_path(&val) else { continue };
            let file = path.is_file();
            if file && inside(dir, &path) {
                continue;
            }
            if !file {
                // A name of a file that is gone: only what COLLECT can do
                // something about (a copy here) is listed.
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                if !name.is_some_and(|n| collected_copy(dir, &n).is_some())
                    && kit_copy(dir, &path).is_none()
                {
                    continue;
                }
            }
            if v.iter().any(|o| o.path == val) {
                continue;
            }
            v.push(Outside {
                path: val.clone(),
                bytes: if file { size_of(&path) } else { 0 },
                track: track.clone(),
                plugin: plugin.clone(),
                missing: !file,
            });
        }
    }
    v
}

// ---------------------------------------------------------------- DISK

/// The DISK report of project `p` in `dir`; `history` counts the undo
/// steps that use a file (as for DELETE UNUSED TAKES).
pub fn disk_report(
    dir: &Path,
    p: &Project,
    history: impl Fn(&dyn Fn(&Project) -> bool) -> u32,
) -> DiskReport {
    let mut r = DiskReport {
        total: tree_size(dir),
        archive: dir.join(ARCHIVE_FILE).is_file(),
        ..Default::default()
    };
    let files = media_files(dir);
    let sizes: BTreeMap<String, u64> = files
        .iter()
        .map(|f| (f.clone(), size_of(&dir.join(f))))
        .collect();
    r.media = sizes.values().sum();
    let size = |f: &str| sizes.get(f).copied().unwrap_or(0);
    let mut used: HashSet<String> = HashSet::new();
    for t in &p.tracks {
        let mut play: HashSet<String> = HashSet::new();
        let mut all: HashSet<String> = HashSet::new();
        let mut d = TrackDisk {
            id: t.id,
            name: if t.name.is_empty() {
                format!("TRACK {}", t.id)
            } else {
                t.name.clone()
            },
            ..Default::default()
        };
        for c in &t.clips {
            let ClipData::Audio { takes, .. } = &c.data else {
                continue;
            };
            let plays = tt::used_takes(c);
            for (k, take) in takes.iter().enumerate() {
                d.takes += 1;
                all.insert(take.file.clone());
                if plays.contains(&k) {
                    play.insert(take.file.clone());
                } else {
                    d.idle_takes += 1;
                }
            }
        }
        d.playing = play.iter().map(|f| size(f)).sum();
        d.idle = all
            .iter()
            .filter(|f| !play.contains(*f))
            .map(|f| size(f))
            .sum();
        d.files = all.len() as u32;
        used.extend(all);
        r.tracks.push(d);
    }
    let unused: Vec<String> = files
        .iter()
        .filter(|f| !used.contains(*f) && !tt::project_uses(p, f))
        .cloned()
        .collect();
    r.unused = tt::classify(dir, p, history, &unused);
    for v in crate::project::versions(dir) {
        let e = if v.saved {
            &mut r.saved_versions
        } else {
            &mut r.auto_versions
        };
        e.0 += 1;
        e.1 += v.bytes;
    }
    let peaks: u64 = walk_sum(&dir.join("media"), |n| {
        // 1.5.2 perf-ui: .peaks/NAME.npk (and 1.5.1's NAME.peaks).
        n.ends_with(".peaks") || n.ends_with(".npk")
    });
    if peaks > 0 {
        r.other.push(("waveform overviews".into(), peaks));
    }
    for (name, what) in [
        ("live", "Live recordings"),
        ("retro", "retro capture"),
        ("export", "exports"),
    ] {
        let b = tree_size(&dir.join(name));
        if b > 0 {
            r.other.push((what.into(), b));
        }
    }
    r.outside = outside_files(dir, p);
    r
}

fn walk_sum(at: &Path, f: impl Fn(&str) -> bool + Copy) -> u64 {
    let mut n = 0;
    for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            n += walk_sum(&p, f);
        } else if f(&e.file_name().to_string_lossy()) {
            n += size_of(&p);
        }
    }
    n
}

// ------------------------------------------------------------- COLLECT

/// What COLLECT did: the plugin state edits (one undo step), files
/// copied and their bytes, names pointed again at their copies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collected {
    pub ops: Vec<Op>,
    pub copied: u32,
    pub bytes: u64,
    pub relinked: u32,
}

/// A free name for `name` in `to` (`name`, `stem-2.ext`, ...), or the
/// name of an identical file already there.
fn copy_name(to: &Path, src: &Path, name: &str) -> (PathBuf, bool) {
    let same = |a: &Path, b: &Path| {
        size_of(a) == size_of(b)
            && std::fs::read(a)
                .ok()
                .is_some_and(|x| std::fs::read(b).ok() == Some(x))
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    let mut k = 1;
    loop {
        let n = if k == 1 {
            name.to_string()
        } else {
            format!("{stem}-{k}{ext}")
        };
        let p = to.join(&n);
        if !p.exists() {
            return (p, false);
        }
        if same(&p, src) {
            return (p, true);
        }
        k += 1;
    }
}

/// COLLECT: copy the files the plugins of `p` name from outside `dir`
/// into `media/collected/` and point the plugins at the copies (names of
/// files that are gone point at their earlier copies). Nothing outside
/// is changed or deleted.
pub fn collect(dir: &Path, p: &Project) -> Result<Collected, String> {
    let to = dir.join(COLLECTED);
    let mut done = Collected::default();
    // One copy per outside file, shared by every slot that names it.
    let mut copies: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    for (id, _, _, state) in slots(p) {
        let mut new = state.clone();
        for (line, key, val) in string_slots(&state) {
            let Some(path) = as_path(&val) else { continue };
            let target = if path.is_file() {
                if inside(dir, &path) {
                    continue;
                }
                if let Some(c) = copies.get(&path) {
                    c.clone()
                } else {
                    std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "file".into());
                    let (dst, have) = copy_name(&to, &path, &name);
                    if !have {
                        let part = dst.with_extension("collect-part");
                        std::fs::copy(&path, &part)
                            .and_then(|_| std::fs::rename(&part, &dst))
                            .map_err(|e| format!("{}: {e}", path.display()))?;
                        done.copied += 1;
                        done.bytes += size_of(&dst);
                    }
                    copies.insert(path.clone(), dst.clone());
                    dst
                }
            } else if let Some(k) = kit_copy(dir, &path) {
                // 1.7.0 kit: a kit of this project's media/kits named
                // where the project was before it moved.
                done.relinked += 1;
                k
            } else {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                match name.and_then(|n| collected_copy(dir, &n)) {
                    Some(c) => {
                        done.relinked += 1;
                        c
                    }
                    None => continue,
                }
            };
            new = set_slot(&new, line, &key, &target.to_string_lossy());
        }
        if new != state {
            done.ops.push(Op::SetSlotState { id, state: new });
        }
    }
    Ok(done)
}

// ------------------------------------------------------------- ARCHIVE

/// One media file in an archive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArchivedFile {
    /// The WAV file the project names ("media/rec-001.wav").
    pub file: String,
    /// Where it is in the archive: "media/rec-001.wav.flac", or the WAV
    /// itself when it stays.
    pub stored: String,
    /// 16 or 24 for FLAC, 0 for a WAV kept as it was.
    pub bits: u32,
    pub frames: u64,
    pub channels: u32,
    pub rate: u32,
}

/// The ARCHIVE.json of an archive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArchiveInfo {
    /// The project folder it was made from.
    pub from: String,
    pub made: String,
    pub files: Vec<ArchivedFile>,
    /// Bytes of the media before and as stored.
    pub wav_bytes: u64,
    pub stored_bytes: u64,
}

/// The media files the project needs (every take of every clip, frozen
/// audio, files plugins name inside the folder), sorted.
pub fn needed_files(dir: &Path, p: &Project) -> Vec<String> {
    let mut v: Vec<String> = media_files(dir)
        .into_iter()
        .filter(|f| tt::project_uses(p, f))
        .collect();
    // Also plugin-named files of the folder that are not .wav media.
    for (_, _, _, state) in slots(p) {
        for (_, _, val) in string_slots(&state) {
            if let Some(path) = as_path(&val) {
                if path.is_file() && inside(dir, &path) {
                    let d = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
                    if let Ok(rel) = path.canonicalize().unwrap_or(path.clone()).strip_prefix(&d) {
                        let rel = rel.to_string_lossy().into_owned();
                        if !v.contains(&rel) {
                            v.push(rel);
                        }
                    }
                }
            }
        }
    }
    v.sort();
    v
}

/// The channels of a media file as floats.
fn read_media(path: &Path) -> Result<(Vec<Vec<f32>>, u32), String> {
    let m = Media::open(path)?;
    let mut ch: Vec<Vec<f32>> = (0..m.channels)
        .map(|_| Vec::with_capacity(m.frames as usize))
        .collect();
    for f in 0..m.frames {
        for (c, v) in ch.iter_mut().enumerate() {
            v.push(m.sample(f, c));
        }
    }
    Ok((ch, m.rate))
}

/// Write float channels as a 32-bit float WAV, streamed in chunks.
fn write_float_wav(path: &Path, rate: u32, chans: &[Vec<f32>]) -> Result<(), String> {
    let n = chans.iter().map(|c| c.len()).min().unwrap_or(0);
    let ch = chans.len().max(1);
    let tmp = path.with_extension("wav.part");
    let mut f = std::io::BufWriter::new(
        std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?,
    );
    let err = |e: std::io::Error| format!("{}: {e}", tmp.display());
    f.write_all(&float_header(ch as u16, rate, (n * ch * 4) as u64))
        .map_err(err)?;
    let mut buf = Vec::with_capacity(65536);
    for i in 0..n {
        for c in chans {
            buf.extend_from_slice(&c[i].to_le_bytes());
        }
        if buf.len() >= 60000 {
            f.write_all(&buf).map_err(err)?;
            buf.clear();
        }
    }
    f.write_all(&buf).map_err(err)?;
    let f = f.into_inner().map_err(|e| e.to_string())?;
    f.sync_data().map_err(err)?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The archive's folder for project `p` (beside the projects, a new
/// name: "NAME archive DATE").
pub fn archive_dir(p: &Project) -> PathBuf {
    let date = crate::project::stamp();
    crate::project::unique_dir(&format!("{} archive {}", p.name, &date[..8]))
}

/// ARCHIVE project `p` (from `dir`) into `to` (a folder that does not
/// exist yet). `progress` gets 0..1. Returns what it wrote.
pub fn archive(
    dir: &Path,
    p: &Project,
    to: &Path,
    progress: &mut dyn FnMut(f32),
) -> Result<ArchiveInfo, String> {
    if to.exists() {
        return Err(format!("{} exists already", to.display()));
    }
    let part = to.with_file_name(format!(
        ".{}.part",
        to.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default()
    ));
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(part.join("media")).map_err(|e| format!("{}: {e}", part.display()))?;
    let result = archive_into(dir, p, &part, progress);
    match result {
        Ok(info) => {
            std::fs::rename(&part, to).map_err(|e| format!("{}: {e}", to.display()))?;
            Ok(info)
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&part);
            Err(e)
        }
    }
}

fn archive_into(
    dir: &Path,
    p: &Project,
    to: &Path,
    progress: &mut dyn FnMut(f32),
) -> Result<ArchiveInfo, String> {
    let files = needed_files(dir, p);
    let total: u64 = files
        .iter()
        .map(|f| size_of(&dir.join(f)))
        .sum::<u64>()
        .max(1);
    let mut done = 0u64;
    let mut info = ArchiveInfo {
        from: dir.display().to_string(),
        made: crate::project::stamp(),
        ..Default::default()
    };
    for f in &files {
        let src = dir.join(f);
        let bytes = size_of(&src);
        let dst = to.join(f);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let mut entry = ArchivedFile {
            file: f.clone(),
            stored: f.clone(),
            ..Default::default()
        };
        let flac = if f.ends_with(".wav") {
            match read_media(&src) {
                Ok((ch, rate)) => {
                    entry.frames = ch.first().map(|c| c.len() as u64).unwrap_or(0);
                    entry.channels = ch.len() as u32;
                    entry.rate = rate;
                    match crate::flac::int_grid(&ch) {
                        Some(bits) if entry.frames > 0 && ch.len() <= 8 => {
                            let ints = crate::flac::to_ints(&ch, bits);
                            let stored = format!("{f}.flac");
                            let path = to.join(&stored);
                            crate::flac::write(&path, rate, bits, &ints)?;
                            // Read it back: only a file that decodes to the
                            // same samples stays FLAC.
                            let ok = crate::flac::decode_ints(&path)
                                .is_ok_and(|(back, r, b)| r == rate && b == bits && back == ints);
                            if ok {
                                entry.stored = stored;
                                entry.bits = bits;
                                true
                            } else {
                                let _ = std::fs::remove_file(&path);
                                false
                            }
                        }
                        _ => false,
                    }
                }
                Err(_) => false,
            }
        } else {
            false
        };
        if !flac {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
        info.wav_bytes += bytes;
        info.stored_bytes += size_of(&to.join(&entry.stored));
        info.files.push(entry);
        done += bytes;
        progress(done as f32 / total as f32);
    }
    // The project as it is now, without versions, autosave or history.
    crate::project::save_plain(to, p)?;
    let text = serde_json::to_vec_pretty(&info).map_err(|e| e.to_string())?;
    crate::devices::write_atomic(&to.join(ARCHIVE_FILE), &text)?;
    Ok(info)
}

/// Is `dir` an archive whose media are still packed?
pub fn is_archive(dir: &Path) -> bool {
    dir.join(ARCHIVE_FILE).is_file()
}

/// Turn an archive back into a working project: every FLAC file becomes
/// the exact WAV file it was made from, then the FLAC files and the
/// marker go. Nothing happens to a folder that is not an archive.
/// Returns how many files were restored.
pub fn restore(dir: &Path) -> Result<u32, String> {
    let mark = dir.join(ARCHIVE_FILE);
    let Ok(text) = std::fs::read_to_string(&mark) else {
        return Ok(0);
    };
    let info: ArchiveInfo =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", mark.display()))?;
    let mut n = 0;
    for f in &info.files {
        if f.bits == 0 || f.stored == f.file {
            continue;
        }
        let wav = dir.join(&f.file);
        let flac = dir.join(&f.stored);
        if !flac.is_file() {
            if wav.is_file() {
                continue;
            }
            return Err(format!("{}: missing from the archive", f.stored));
        }
        let (ints, rate, bits) = crate::flac::decode_ints(&flac)?;
        if bits != f.bits || ints.first().map(|c| c.len() as u64) != Some(f.frames) {
            return Err(format!("{}: does not match the archive", f.stored));
        }
        let ch = crate::flac::to_floats(&ints, bits);
        write_float_wav(&wav, rate, &ch)?;
        n += 1;
    }
    for f in &info.files {
        if f.bits != 0 && f.stored != f.file && dir.join(&f.file).is_file() {
            let _ = std::fs::remove_file(dir.join(&f.stored));
        }
    }
    std::fs::remove_file(&mark).map_err(|e| format!("{}: {e}", mark.display()))?;
    Ok(n)
}

#[cfg(test)]
mod tests;

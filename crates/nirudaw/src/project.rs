//! Project folders: ~/Music/NIRUDAW/<name>/ with project.json, autosave,
//! versions/, media/, live/, export/ (docs/NIRUDAW-DESIGN.md, 3), and the
//! templates. (Owner: the engine-server work.)
use crate::devices::write_atomic;
use crate::ipc::{ProjectInfo, Template};
use crate::model::*;
use crate::ops::{apply, Op};
use niruaudio::plugin::Plugin;
use std::path::{Path, PathBuf};

/// Saved versions kept in versions/.
pub const KEEP_VERSIONS: usize = 50;

/// `~/Music/NIRUDAW` (or `$NIRUDAW_HOME` for tests).
pub fn music_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("NIRUDAW_HOME") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join("Music").join("NIRUDAW")
}

/// A folder name from a project name: letters, digits, space, '-', '_'
/// and '.' stay, anything else becomes '-'.
pub fn folder_name(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('.').trim().to_string();
    if s.is_empty() {
        "Untitled".into()
    } else {
        s
    }
}

/// A folder under `music_dir` for `name` that does not exist yet
/// ("Song", "Song 2", "Song 3", ...).
pub fn unique_dir(name: &str) -> PathBuf {
    let base = folder_name(name);
    let root = music_dir();
    let mut dir = root.join(&base);
    let mut k = 2;
    while dir.exists() {
        dir = root.join(format!("{base} {k}"));
        k += 1;
    }
    dir
}

/// A new project folder from a template; the name is made unique.
pub fn create(name: &str, template: Template) -> Result<(PathBuf, Project), String> {
    let dir = unique_dir(name);
    std::fs::create_dir_all(dir.join("media")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let p = self::template(template, name);
    save(&dir, &p)?;
    Ok((dir, p))
}

// 1.11.0 proj
/// A new project folder from the user's project template `t`
/// (`projtemplates`); the name is made unique.
pub fn create_from_template(
    name: &str,
    t: &crate::projtemplates::ProjectTemplate,
) -> Result<(PathBuf, Project), String> {
    let dir = unique_dir(name);
    let p = create_in(&dir, t.project(name))?;
    Ok((dir, p))
}

// 1.11.0 proj
/// Project `p` saved in the new folder `dir` (with an empty media/).
pub fn create_in(dir: &Path, p: Project) -> Result<Project, String> {
    if dir.join("project.json").exists() {
        return Err(format!("{} holds a project already", dir.display()));
    }
    std::fs::create_dir_all(dir.join("media")).map_err(|e| format!("{}: {e}", dir.display()))?;
    save(dir, &p)?;
    Ok(p)
}

/// A project holding one audio file on an audio track at beat 0, at the
/// file's own rate (44.1 to 192 kHz, else 48 kHz): NIRUMASTERLAB's "OPEN
/// MIX IN NIRUDAW" (a mix to add to). In `dir` when given (it must not
/// hold a project yet), else a new folder under `music_dir`. The file is
/// copied into media/ as every import is.
pub fn create_with_audio(
    name: &str,
    dir: Option<&Path>,
    audio: &Path,
) -> Result<(PathBuf, Project), String> {
    let dir = match dir {
        Some(d) => {
            if d.join("project.json").exists() {
                return Err(format!("{} holds a project already", d.display()));
            }
            d.to_path_buf()
        }
        None => unique_dir(name),
    };
    let (_, rate) = niruaudio::audiofile::decode(audio)?;
    std::fs::create_dir_all(dir.join("media")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut p = template(Template::Empty, name);
    if matches!(rate, 44_100 | 48_000 | 88_200 | 96_000 | 176_400 | 192_000) {
        p.sample_rate = rate;
    }
    let rel = crate::engine::media::import(&dir, audio, p.sample_rate)?;
    let frames = crate::engine::media::Media::open(&dir.join(&rel))?.frames;
    let stem = audio
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "MIX".into());
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "MIX".into(),
            plugin: None,
            index: None,
        },
    );
    let track = last_track(&p, "MIX");
    let clip = Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start: 0.0,
        name: stem,
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: vec![AudioTake { file: rel, src: 0 }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    };
    apply(&mut p, &Op::AddClip { track, clip })?;
    save(&dir, &p)?;
    Ok((dir, p))
}

/// The project in `dir` (its autosave when `autosave`). An ARCHIVE
/// (1.5.0) gets its WAV files back first (`mediatools::restore`).
pub fn load(dir: &Path, autosave: bool) -> Result<Project, String> {
    if crate::mediatools::is_archive(dir) {
        crate::mediatools::restore(dir)?;
    }
    let file = dir.join(if autosave {
        "autosave.json"
    } else {
        "project.json"
    });
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut p: Project =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    if p.format != FORMAT {
        return Err(format!(
            "{}: not a NIRUDAW project of this version (format {:?})",
            file.display(),
            p.format
        ));
    }
    p.repair_ids();
    Ok(p)
}

/// "YYYYMMDD-HHMMSS" in local time.
pub fn stamp() -> String {
    // SAFETY: time and localtime_r with valid pointers.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

/// A file name in `vdir` for a new version: `PREFIX-STAMP.json`, or
/// `PREFIX-STAMP-2.json` (and up) when a version was already written in the
/// same second, so two saves in one second never overwrite each other.
fn free_version_path(vdir: &Path, prefix: &str) -> std::path::PathBuf {
    let s = stamp();
    let first = vdir.join(format!("{prefix}-{s}.json"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| vdir.join(format!("{prefix}-{s}-{n}.json")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Write project.json (atomically) and a copy in versions/ (the last 50
/// are kept). A saved project has no autosave left over.
pub fn save(dir: &Path, p: &Project) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
    write_atomic(&dir.join("project.json"), &text)?;
    let vdir = dir.join("versions");
    write_atomic(&free_version_path(&vdir, "project"), &text)?;
    prune_versions(&vdir, KEEP_VERSIONS);
    prune_policy(&vdir, now_secs(), VERSIONS_MAX_BYTES);
    let _ = std::fs::remove_file(dir.join("autosave.json"));
    Ok(())
}

// 1.5.0 left
/// Write project.json only: no version copy, no autosave touched (an
/// ARCHIVE's project, `mediatools::archive`).
pub fn save_plain(dir: &Path, p: &Project) -> Result<(), String> {
    let text = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
    write_atomic(&dir.join("project.json"), &text)
}

// ---------------------------------------------------------------- versions

/// Autosave versions: at most one per this many seconds while the project
/// changes (`NIRUDAW_VERSION_SECS` for tests).
pub const VERSION_EVERY_S: u64 = 120;
/// The versions of a project use at most this much disk (the newest
/// `VERSIONS_MIN` always stay).
pub const VERSIONS_MAX_BYTES: u64 = 200 * 1024 * 1024;
pub const VERSIONS_MIN: usize = 5;

/// A version file's kind from its name: a save ("project-STAMP.json") or
/// an autosave ("auto-STAMP.json").
fn version_name(n: &str) -> Option<bool> {
    if !n.ends_with(".json") {
        return None;
    }
    if n.starts_with("project-") {
        Some(true)
    } else if n.starts_with("auto-") {
        Some(false)
    } else if n.starts_with(crate::assist::cards::PREFIX) {
        // 1.6.0: an ASSIST version ("AI mix N"), kept like a save.
        Some(true)
    } else {
        None
    }
}

/// FNV-1a of a text (identical versions are not written twice).
pub fn text_hash(t: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in t {
        h = (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The version files of a project folder, newest first: (file name, its
/// modification time in seconds, bytes).
fn version_files(vdir: &Path) -> Vec<(String, u64, u64)> {
    let Ok(rd) = std::fs::read_dir(vdir) else {
        return Vec::new();
    };
    let mut v: Vec<(String, u64, u64)> = rd
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            version_name(&n)?;
            let m = e.metadata().ok()?;
            let t = m
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs();
            Some((n, t, m.len()))
        })
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    v
}

/// Write an autosave version of `text` in `dir/versions` unless the
/// newest version has the same content (`last_hash` is that content's
/// hash when known). Returns the new file's name, None when nothing was
/// written. Old versions are thinned out after.
pub fn write_version(dir: &Path, text: &[u8], now: u64) -> Result<Option<String>, String> {
    let vdir = dir.join("versions");
    if let Some((n, _, _)) = version_files(&vdir).first() {
        if std::fs::read(vdir.join(n)).is_ok_and(|old| text_hash(&old) == text_hash(text)) {
            return Ok(None);
        }
    }
    let mut name = format!("auto-{}.json", stamp());
    let mut k = 2;
    while vdir.join(&name).exists() {
        name = format!("auto-{}-{k}.json", stamp());
        k += 1;
    }
    write_atomic(&vdir.join(&name), text)?;
    prune_policy(&vdir, now, VERSIONS_MAX_BYTES);
    Ok(Some(name))
}

/// Thin out versions: every one of the last hour stays, then the newest
/// of each hour for a day, the newest of each day for two weeks, nothing
/// older; then the oldest go until they fit in `max_bytes`. The newest
/// `VERSIONS_MIN` always stay.
pub fn prune_policy(vdir: &Path, now: u64, max_bytes: u64) {
    // 1.6.0: AI versions are never thinned out (the user deletes them).
    let files: Vec<(String, u64, u64)> = version_files(vdir)
        .into_iter()
        .filter(|f| !f.0.starts_with(crate::assist::cards::PREFIX))
        .collect();
    let mut keep = vec![false; files.len()];
    let mut seen_bucket: Vec<(u8, u64)> = Vec::new();
    for (i, (_, t, _)) in files.iter().enumerate() {
        let age = now.saturating_sub(*t);
        let bucket = if i < VERSIONS_MIN || age < 3600 {
            keep[i] = true;
            continue;
        } else if age < 86_400 {
            (1u8, age / 3600)
        } else if age < 14 * 86_400 {
            (2u8, age / 86_400)
        } else {
            continue;
        };
        // Newest first: the first file of a bucket is kept.
        if !seen_bucket.contains(&bucket) {
            seen_bucket.push(bucket);
            keep[i] = true;
        }
    }
    let mut total: u64 = files
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(f, _)| f.2)
        .sum();
    for i in (VERSIONS_MIN..files.len()).rev() {
        if total <= max_bytes {
            break;
        }
        if keep[i] {
            keep[i] = false;
            total -= files[i].2;
        }
    }
    for (f, k) in files.iter().zip(&keep) {
        if !k {
            let _ = std::fs::remove_file(vdir.join(&f.0));
        }
    }
}

/// The versions of the project in `dir`, newest first (for the panel).
pub fn versions(dir: &Path) -> Vec<crate::ipc::VersionInfo> {
    #[derive(serde::Deserialize)]
    struct Head {
        #[serde(default)]
        tracks: Vec<serde::de::IgnoredAny>,
    }
    let vdir = dir.join("versions");
    version_files(&vdir)
        .into_iter()
        .map(|(file, modified, bytes)| {
            let tracks = std::fs::read(vdir.join(&file))
                .ok()
                .and_then(|t| serde_json::from_slice::<Head>(&t).ok())
                .map(|h| h.tracks.len() as u32);
            crate::ipc::VersionInfo {
                label: crate::assist::cards::ai_label(&file),
                saved: version_name(&file) == Some(true),
                file,
                modified,
                bytes,
                tracks,
            }
        })
        .collect()
}

/// A version of the project in `dir` (a file name from `versions`).
pub fn load_version(dir: &Path, file: &str) -> Result<Project, String> {
    if file.contains('/') || version_name(file).is_none() {
        return Err(format!("{file}: not a version"));
    }
    let path = dir.join("versions").join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut p: Project =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if p.format != FORMAT {
        return Err(format!("{file}: not a NIRUDAW project of this version"));
    }
    p.repair_ids();
    Ok(p)
}

/// "just now", "20 min ago", "3 h ago", "2 days ago".
pub fn ago(secs: u64) -> String {
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        86_400..=172_799 => "1 day ago".into(),
        _ => format!("{} days ago", secs / 86_400),
    }
}

/// Seconds since the epoch.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Delete the oldest `project-*.json` in `vdir` beyond `keep`.
pub fn prune_versions(vdir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(vdir) else {
        return;
    };
    let mut names: Vec<String> = rd
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("project-") && n.ends_with(".json"))
        .collect();
    names.sort();
    if names.len() > keep {
        for n in &names[..names.len() - keep] {
            let _ = std::fs::remove_file(vdir.join(n));
        }
    }
}

/// Write autosave.json (atomically).
pub fn autosave(dir: &Path, p: &Project) -> Result<(), String> {
    let text = serde_json::to_vec(p).map_err(|e| e.to_string())?;
    write_atomic(&dir.join("autosave.json"), &text)
}

/// Save `p` under a new name: a new folder with copies of the media
/// files (the old project stays as it was). Returns the new folder and
/// the renamed project.
pub fn save_as(old: &Path, p: &Project, name: &str) -> Result<(PathBuf, Project), String> {
    let dir = unique_dir(name);
    let media = dir.join("media");
    std::fs::create_dir_all(&media).map_err(|e| format!("{}: {e}", dir.display()))?;
    if let Ok(rd) = std::fs::read_dir(old.join("media")) {
        for e in rd.flatten() {
            if e.path().is_file() {
                std::fs::copy(e.path(), media.join(e.file_name()))
                    .map_err(|err| format!("{}: {err}", e.path().display()))?;
            }
        }
    }
    let mut q = p.clone();
    q.name = name.to_string();
    save(&dir, &q)?;
    Ok((dir, q))
}

fn mtime(p: &Path) -> Option<u64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    m.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Every project in `music_dir`, newest first.
pub fn list() -> Vec<ProjectInfo> {
    #[derive(serde::Deserialize)]
    struct Head {
        name: String,
    }
    let Ok(rd) = std::fs::read_dir(music_dir()) else {
        return Vec::new();
    };
    let mut v: Vec<ProjectInfo> = Vec::new();
    for e in rd.flatten() {
        let dir = e.path();
        let (pj, aj) = (dir.join("project.json"), dir.join("autosave.json"));
        let (saved, auto) = (mtime(&pj), mtime(&aj));
        if saved.is_none() && auto.is_none() {
            continue;
        }
        let from = if saved.is_some() { &pj } else { &aj };
        let name = std::fs::read_to_string(from)
            .ok()
            .and_then(|t| serde_json::from_str::<Head>(&t).ok())
            .map(|h| h.name)
            .unwrap_or_else(|| e.file_name().to_string_lossy().into_owned());
        // 1.5.0 left: an archive says so until it is opened.
        let name = if crate::mediatools::is_archive(&dir) {
            format!("{name} (ARCHIVE)")
        } else {
            name
        };
        v.push(ProjectInfo {
            name,
            dir,
            modified: saved.or(auto).unwrap_or(0),
            autosave: match (saved, auto) {
                (Some(s), Some(a)) => a >= s,
                (None, Some(_)) => true,
                _ => false,
            },
        });
    }
    v.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.name.cmp(&b.name)));
    v
}

// ---------------------------------------------------------------- templates

/// The state text of plugin `P` with its factory preset `preset` (by
/// name, any case; the defaults when there is none of that name) and
/// `mix` turned fully wet when `wet` (an effect on a send bus).
pub fn preset_state<P: Plugin>(preset: &str, wet: bool) -> String {
    use niruaudio::plugin::{new_shared, save_state};
    use niruaudio::preset::parse_preset;
    let shared = new_shared::<P>();
    let found = P::factory_presets()
        .iter()
        .map(|t| parse_preset(P::params(), t, true))
        .find(|p| p.name.eq_ignore_ascii_case(preset));
    if let Some(p) = found {
        shared.apply(&p.values, &p.name, false);
        for &slot in P::preset_strings() {
            if let Some(key) = P::strings().get(slot) {
                shared.set_string(slot, &p.string_path(key));
            }
        }
        if let Some(d) = p.data.as_ref().filter(|_| P::presets_load_data()) {
            shared.set_data_hex(d);
        }
    }
    if wet {
        if let Some(i) = niruaudio::param::find(P::params(), "mix") {
            shared.set_normalized(i, 1.0);
        }
    }
    save_state::<P>(&shared)
}

fn op(p: &mut Project, o: Op) {
    if let Err(e) = apply(p, &o) {
        // Templates are built from known plugins and tracks.
        panic!("template: {e}");
    }
}

/// The id of the last track added.
fn last_track(p: &Project, name: &str) -> u32 {
    p.tracks
        .iter()
        .find(|t| t.name == name)
        .map(|t| t.id)
        .unwrap_or(0)
}

fn add_instrument(p: &mut Project, name: &str, plugin: &str, state: String) -> u32 {
    op(
        p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: name.into(),
            plugin: Some(plugin.into()),
            index: None,
        },
    );
    let id = last_track(p, name);
    let slot = p
        .track(id)
        .and_then(|t| t.instrument.as_ref())
        .map(|s| s.id);
    if let Some(slot) = slot {
        op(p, Op::SetSlotState { id: slot, state });
    }
    id
}

fn add_bus(p: &mut Project, name: &str, plugin: &str, state: String) -> u32 {
    op(
        p,
        Op::AddTrack {
            kind: TrackKind::Bus,
            name: name.into(),
            plugin: None,
            index: None,
        },
    );
    let id = last_track(p, name);
    op(
        p,
        Op::AddSlot {
            track: id,
            plugin: plugin.into(),
            instrument: false,
            index: None,
            state,
        },
    );
    id
}

fn send(p: &mut Project, from: u32, to: u32, db: f32) {
    op(
        p,
        Op::AddSend {
            track: from,
            to,
            level_db: db,
            pre: false,
        },
    );
}

/// A template's project.
pub fn template(t: Template, name: &str) -> Project {
    let mut p = Project::new(name);
    match t {
        Template::Empty => {}
        Template::SynthAndAudio => {
            op(
                &mut p,
                Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: "SYNTH".into(),
                    plugin: Some("nirusynth".into()),
                    index: None,
                },
            );
            op(
                &mut p,
                Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: "AUDIO".into(),
                    plugin: None,
                    index: None,
                },
            );
            let id = last_track(&p, "AUDIO");
            if let Some(tr) = p.track_mut(id) {
                tr.input = Input::of(vec![0]);
            }
        }
        Template::Ensamverk => ensamverk(&mut p),
    }
    p
}

/// ENSAMVERK: a slow dark set of four instruments and four send busses,
/// in four held parts.
fn ensamverk(p: &mut Project) {
    p.time.tempo[0].bpm = 70.0;
    let drone = add_instrument(
        p,
        "DRONE",
        "nirudrone",
        preset_state::<nirudrone::NiruDrone>("Sunless Deep", false),
    );
    let melody = add_instrument(
        p,
        "MELODY",
        "nirusvartsynth",
        preset_state::<nirusvartsynth::NiruSvartSynth>("Hollow Cantor", false),
    );
    let pulse = add_instrument(
        p,
        "PULSE",
        "nirupulse",
        preset_state::<nirupulse::NiruPulse>("Burial Procession", false),
    );
    let texture = add_instrument(
        p,
        "TEXTURE",
        "nirusoundscapes",
        preset_state::<nirusoundscapes::NiruSoundscapes>("Black Horizon", false),
    );
    let room = add_bus(
        p,
        "ROOM",
        "niruspace",
        preset_state::<niruspace::NiruSpace>("Cathedral Tail", true),
    );
    let tape = add_bus(
        p,
        "TAPE",
        "nirudelay",
        preset_state::<nirudelay::NiruDelay>("Tape Loop Decay", true),
    );
    let grid = add_bus(
        p,
        "GRID",
        "nirudelay",
        preset_state::<nirudelay::NiruDelay>("Clean Digital", true),
    );
    let dirt = add_bus(
        p,
        "DIRT",
        "nirudist",
        preset_state::<nirudist::NiruDist>("Rectified Drone", true),
    );
    for t in [drone, melody, pulse, texture] {
        send(p, t, room, -12.0);
        if let Some(tr) = p.track_mut(t) {
            tr.height = 84;
        }
    }
    send(p, melody, tape, -14.0);
    send(p, pulse, grid, -18.0);
    send(p, drone, dirt, -20.0);
    // A sketch to start from (and to hear at once): one long low D on the
    // drone, a slow chord texture from bar 5, a procession on the pulse
    // through BUILD and CORE, a melody in CORE, and two lanes that shape
    // the arc (the drone swells in and dies away, the texture fades up).
    let midi = |name: &str, start: f64, len: f64, notes: Vec<Note>, cc: Vec<CcLane>| Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: name.into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len,
            takes: vec![MidiTake { notes, cc }],
        },
    };
    // The drone breathes: the mod wheel opens and closes it slowly.
    let wheel = CcLane {
        cc: 1,
        key: None,
        points: (0..=512)
            .map(|i| {
                let b = i as f64 * 0.25;
                let v = 0.35 + 0.3 * (b / 128.0 * std::f64::consts::TAU * 2.0).sin() as f32;
                (b, v)
            })
            .collect(),
    };
    op(
        p,
        Op::AddClip {
            track: drone,
            clip: midi(
                "drone",
                0.0,
                128.0,
                vec![Note(0.0, 128.0, 38, 90, 0)],
                vec![wheel],
            ),
        },
    );
    // Texture: D minor, B flat, G minor, A minor, D minor, B flat, F.
    let chords: [[u8; 3]; 7] = [
        [50, 53, 57],
        [46, 50, 53],
        [43, 46, 50],
        [45, 48, 52],
        [50, 53, 57],
        [46, 50, 53],
        [41, 45, 48],
    ];
    let mut tex = Vec::new();
    for (i, ch) in chords.iter().enumerate() {
        for (k, key) in ch.iter().enumerate() {
            tex.push(Note(i as f64 * 16.0, 16.0, *key, 64 + k as u8 * 6, 0));
        }
    }
    op(
        p,
        Op::AddClip {
            track: texture,
            clip: midi("texture", 16.0, 112.0, tex, Vec::new()),
        },
    );
    // Pulse: a slow procession on the first pads (C1 to G1).
    let mut hits = Vec::new();
    for bar in 0..16 {
        let b = bar as f64 * 4.0;
        hits.push(Note(b, 0.5, 36, if bar % 4 == 0 { 118 } else { 100 }, 0));
        hits.push(Note(b + 2.5, 0.5, 36, 72, 0));
        if bar % 2 == 1 {
            hits.push(Note(b + 3.0, 0.5, 38, 92, 0));
        }
        if bar >= 8 {
            hits.push(Note(b + 1.5, 0.25, 40, 48, 0));
        }
    }
    op(
        p,
        Op::AddClip {
            track: pulse,
            clip: midi("procession", 32.0, 64.0, hits, Vec::new()),
        },
    );
    // Melody: a slow phrase in D minor through CORE.
    let phrase: [(f64, u8); 14] = [
        (4.0, 69),
        (2.0, 65),
        (2.0, 67),
        (4.0, 64),
        (6.0, 62),
        (2.0, 0),
        (3.0, 72),
        (1.0, 70),
        (4.0, 69),
        (2.0, 67),
        (2.0, 65),
        (4.0, 64),
        (2.0, 62),
        (6.0, 62),
    ];
    let mut mel = Vec::new();
    let mut at = 0.0;
    for (len, key) in phrase {
        if key > 0 {
            mel.push(Note(at, len * 0.94, key, 84, 0));
        }
        at += len;
    }
    op(
        p,
        Op::AddClip {
            track: melody,
            clip: midi("lament", 64.0, 48.0, mel, Vec::new()),
        },
    );
    let lane = |target: Target, points: Vec<(f64, f32)>| Lane {
        target,
        points,
        on: true,
    };
    op(
        p,
        Op::SetLane {
            track: drone,
            lane: lane(
                Target::Volume,
                vec![(0.0, -18.0), (24.0, -4.0), (100.0, -4.0), (128.0, -22.0)],
            ),
        },
    );
    op(
        p,
        Op::SetLane {
            track: texture,
            lane: lane(
                Target::Volume,
                vec![(16.0, -30.0), (40.0, -8.0), (96.0, -6.0), (128.0, -36.0)],
            ),
        },
    );
    let names = ["INTRO", "BUILD", "CORE", "DECAY"];
    let mut parts = Vec::new();
    for (i, n) in names.iter().enumerate() {
        let id = p.new_id();
        parts.push(Part {
            id,
            name: (*n).into(),
            start: i as f64 * 32.0,
            end: (i + 1) as f64 * 32.0,
            hold: true,
            change: Change::Bar,
            fade_ms: 0,
            color: i as u8 + 1,
        });
    }
    op(p, Op::SetParts { parts });
    p.looping = Range {
        on: false,
        start: 0.0,
        end: 32.0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Tests that set NIRUDAW_HOME run one at a time.
    static ENV: Mutex<()> = Mutex::new(());

    fn home(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nirudaw-proj-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::env::set_var("NIRUDAW_HOME", &d);
        d
    }

    #[test]
    fn save_and_load_are_equal() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let h = home("rt");
        let (dir, p) = create("Song/1", Template::Ensamverk).unwrap();
        assert_eq!(dir, h.join("Song-1"));
        let q = load(&dir, false).unwrap();
        assert_eq!(p, q);
        // A second project of the same name gets its own folder.
        let (dir2, _) = create("Song/1", Template::Empty).unwrap();
        assert_eq!(dir2, h.join("Song-1 2"));
        // Autosave: newer than the project, listed with the flag.
        let mut a = q.clone();
        a.notes = "changed".into();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        autosave(&dir, &a).unwrap();
        assert_eq!(load(&dir, true).unwrap(), a);
        let l = list();
        assert_eq!(l.len(), 2);
        let e = l.iter().find(|i| i.dir == dir).unwrap();
        assert!(e.autosave);
        assert_eq!(e.name, "Song/1");
        // Saving clears the autosave.
        save(&dir, &a).unwrap();
        assert!(!dir.join("autosave.json").exists());
        assert!(!list().iter().any(|i| i.autosave));
        assert_eq!(list()[0].dir, dir, "newest first");
        // A foreign format is refused.
        let mut bad = a.clone();
        bad.format = "nirudaw-project 9".into();
        std::fs::write(dir.join("project.json"), serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(load(&dir, false).is_err());
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn two_saves_in_one_second_keep_two_versions() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let h = home("vsec");
        let mut p = Project::new("x");
        save(&h, &p).unwrap();
        p.name = "y".into();
        save(&h, &p).unwrap();
        p.name = "z".into();
        save(&h, &p).unwrap();
        // The saves land within a second or two; none overwrites another.
        assert_eq!(versions(&h).len(), 3);
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn versions_keep_the_last_fifty() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let h = home("ver");
        let v = h.join("versions");
        std::fs::create_dir_all(&v).unwrap();
        for k in 0..55 {
            std::fs::write(v.join(format!("project-20260101-0000{k:02}.json")), "{}").unwrap();
        }
        let p = Project::new("x");
        save(&h, &p).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&v)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), KEEP_VERSIONS);
        // The new save is kept; the oldest went.
        assert!(names
            .last()
            .unwrap()
            .starts_with(&format!("project-{}", &stamp()[..4])));
        assert!(!names.contains(&"project-20260101-000000.json".to_string()));
        let _ = std::fs::remove_dir_all(h);
    }

    /// A version file `age` seconds old.
    fn aged(v: &Path, name: &str, age: u64, now: u64, bytes: usize) {
        let f = v.join(name);
        std::fs::write(&f, vec![b' '; bytes]).unwrap();
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(now - age);
        std::fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    fn names(v: &Path) -> Vec<String> {
        version_files(v).into_iter().map(|f| f.0).collect()
    }

    #[test]
    fn versions_thin_out_by_age_and_size() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let h = home("thin");
        let v = h.join("versions");
        std::fs::create_dir_all(&v).unwrap();
        let now = now_secs();
        // Every 10 minutes for three weeks.
        let mut k = 0;
        let mut age = 30;
        while age < 21 * 86_400 {
            aged(&v, &format!("auto-{k:05}.json"), age, now, 10);
            k += 1;
            age += 600;
        }
        prune_policy(&v, now, u64::MAX);
        let left = version_files(&v);
        let ages: Vec<u64> = left.iter().map(|f| now - f.1).collect();
        // All of the last hour (6), one per hour for the day (23 more),
        // one per day for two weeks (13 more), nothing older.
        assert_eq!(ages.iter().filter(|a| **a < 3600).count(), 6);
        assert_eq!(
            ages.iter().filter(|a| (3600..86_400).contains(*a)).count(),
            23
        );
        assert_eq!(
            ages.iter()
                .filter(|a| (86_400..14 * 86_400).contains(*a))
                .count(),
            13
        );
        assert!(ages.iter().all(|a| *a < 14 * 86_400), "{ages:?}");
        // A byte cap drops the oldest first but keeps the newest few.
        prune_policy(&v, now, 10 * (VERSIONS_MIN as u64 + 2));
        let n = names(&v);
        assert_eq!(n.len(), VERSIONS_MIN + 2);
        assert_eq!(n[0], "auto-00000.json");
        prune_policy(&v, now, 0);
        assert_eq!(names(&v).len(), VERSIONS_MIN, "the newest always stay");
        // Old ones beyond two weeks go unless they are the newest few.
        let _ = std::fs::remove_dir_all(&v);
        std::fs::create_dir_all(&v).unwrap();
        for k in 0..8 {
            aged(
                &v,
                &format!("project-{k}.json"),
                30 * 86_400 + k * 60,
                now,
                10,
            );
        }
        prune_policy(&v, now, u64::MAX);
        assert_eq!(names(&v).len(), VERSIONS_MIN);
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn identical_versions_are_written_once_and_restore() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let h = home("same");
        let mut p = Project::new("x");
        let t = serde_json::to_vec(&p).unwrap();
        let first = write_version(&h, &t, now_secs()).unwrap();
        assert!(first.as_deref().is_some_and(|n| n.starts_with("auto-")));
        assert_eq!(write_version(&h, &t, now_secs()).unwrap(), None);
        p.name = "y".into();
        let t2 = serde_json::to_vec(&p).unwrap();
        let second = write_version(&h, &t2, now_secs()).unwrap().unwrap();
        assert_ne!(Some(second.clone()), first, "two in a second get -2");
        let list = versions(&h);
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|v| v.tracks == Some(0) && !v.saved));
        let back = load_version(&h, first.as_ref().unwrap()).unwrap();
        assert_eq!(back.name, "x");
        assert!(load_version(&h, "../project.json").is_err());
        assert_eq!(ago(1500), "25 min ago");
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn templates_render_finite_audio() {
        let dir = std::env::temp_dir();
        for t in [
            Template::Empty,
            Template::SynthAndAudio,
            Template::Ensamverk,
        ] {
            let p = template(t, "t");
            let (l, r) = crate::engine::host::render(&p, &dir, 48_000.0, 0, 48_000, 512);
            assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()), "{t:?}");
            if t == Template::Ensamverk {
                assert_eq!(p.tracks.len(), 8);
                assert_eq!(p.parts.len(), 4);
                assert!(p.parts.iter().all(|q| q.hold));
                assert_eq!(p.time.tempo[0].bpm, 70.0);
                let drone = &p.tracks[0];
                assert_eq!(drone.instrument.as_ref().unwrap().plugin, "nirudrone");
                // The preset is in the state, not the defaults.
                let e = crate::plugins::find("nirudrone").unwrap();
                assert_ne!(drone.instrument.as_ref().unwrap().state, e.default_state());
                assert!(drone
                    .instrument
                    .as_ref()
                    .unwrap()
                    .state
                    .contains("Sunless Deep"));
                for name in ["DRONE", "MELODY", "PULSE", "TEXTURE"] {
                    let tr = p.tracks.iter().find(|t| t.name == name).unwrap();
                    let room = p.tracks.iter().find(|t| t.name == "ROOM").unwrap();
                    assert!(tr.sends.iter().any(|s| s.to == room.id));
                }
                let peak = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(peak > 1e-4, "ENSAMVERK is silent ({peak})");
            }
        }
    }

    /// NIRUMASTERLAB's round trip: a mix on a track at its own rate, and
    /// a mix exported from it lands in the project's export folder.
    #[test]
    fn a_project_from_a_mix_and_its_export() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let h = home("mix");
        let rate = 44_100;
        let n = rate as usize * 2;
        let l: Vec<f32> = (0..n).map(|i| (i as f32 * 0.03).sin() * 0.3).collect();
        let src = h.join("Side A.wav");
        crate::engine::media::write_wav_f32(&src, rate, &[&l, &l]).unwrap();
        let dir = h.join("Album/NIRUDAW/Side A");
        let (d, p) = create_with_audio("Side A", Some(&dir), &src).unwrap();
        assert_eq!(d, dir);
        assert_eq!(p.sample_rate, rate);
        let t = p.tracks.iter().find(|t| t.name == "MIX").unwrap();
        assert_eq!(t.clips.len(), 1);
        let ClipData::Audio { frames, takes, .. } = &t.clips[0].data else {
            panic!("not audio");
        };
        assert_eq!(*frames as usize, n);
        assert!(dir.join(&takes[0].file).exists());
        let back = load(&dir, false).unwrap();
        assert_eq!(back.tracks.len(), p.tracks.len());
        // Not twice into the same folder; a new name elsewhere.
        assert!(create_with_audio("Side A", Some(&dir), &src).is_err());
        let (d2, _) = create_with_audio("Side A", None, &src).unwrap();
        assert!(d2.starts_with(&h) && d2 != dir);
        let spec = crate::ipc::ExportSpec {
            what: crate::ipc::ExportWhat::Mix,
            format: crate::ipc::ExportFormat::Wav24,
            range: None,
            normalize: None,
            tail: false,
            ..Default::default()
        };
        let r = crate::export::export_report(&back, &dir, &spec, &mut |_| {}).unwrap();
        assert!(r.files[0].starts_with(dir.join("export")), "{:?}", r.files);
        let _ = std::fs::remove_dir_all(&h);
    }
}

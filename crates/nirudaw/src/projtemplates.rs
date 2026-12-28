//! 1.11.0 proj: project templates of the user's own. SAVE PROJECT AS
//! TEMPLATE keeps a project's setup without its music: the tracks,
//! folders, busses, sends, routing, inputs and outputs, instruments and
//! plugins with their states, the master chain, tempo and meter, colours
//! and track heights (and, when asked, the parts, songs and markers).
//! Never audio, MIDI notes, takes, automation or media files. Kept as
//! `NAME.json` in `config_dir()/project-templates/` (`$NIRUDAW_CONFIG`
//! in tests), beside the track templates; `nirudaw new NAME --template
//! NAME` and the PROJECT panel's YOUR TEMPLATES make projects from them.
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file format's version.
pub const VERSION: u32 = 1;

/// A project template: a project with its music taken out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectTemplate {
    /// The template's name (also its file name).
    pub name: String,
    #[serde(default = "version")]
    pub version: u32,
    /// The parts, songs and markers came along.
    #[serde(default)]
    pub parts: bool,
    pub project: Project,
}

fn version() -> u32 {
    VERSION
}

/// What the list shows of a template.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub name: String,
    /// "6 tracks, 2 busses, 1 folder, master chain, parts".
    pub desc: String,
    /// When it was kept (Unix seconds; 0: not known).
    pub modified: u64,
}

/// `p` without its music: no clips (audio, MIDI notes, takes), no
/// automation, no frozen renders, no lyrics or learned noise, nothing
/// armed; the parts, songs, markers and their scenes and links only with
/// `parts`. What is left refers to no file in the project's media.
pub fn strip(p: &Project, parts: bool) -> Project {
    let mut q = p.clone();
    for t in q.tracks.iter_mut() {
        let t = std::sync::Arc::make_mut(t);
        t.clips.clear();
        t.automation.clear();
        t.frozen = None;
        t.arm = false;
        t.solo = false;
    }
    q.master.automation.clear();
    q.lyrics.clear();
    q.noise = None;
    q.looping.on = false;
    q.punch = Range::default();
    if !parts {
        q.parts.clear();
        q.songs.clear();
        q.scenes.clear();
        q.markers.clear();
        q.links.clear();
    }
    q
}

impl ProjectTemplate {
    /// A template named `name` of project `p`.
    pub fn of(p: &Project, name: &str, parts: bool) -> ProjectTemplate {
        ProjectTemplate {
            name: name.trim().to_string(),
            version: VERSION,
            parts,
            project: strip(p, parts),
        }
    }

    /// A new project named `name` from this template.
    pub fn project(&self, name: &str) -> Project {
        let mut p = self.project.clone();
        p.format = FORMAT.to_string();
        p.name = name.to_string();
        p.repair_ids();
        p
    }

    /// What it holds, for the list.
    pub fn desc(&self) -> String {
        let p = &self.project;
        let count = |k: TrackKind| {
            p.tracks
                .iter()
                .filter(|t| t.kind == k && !t.x.folder)
                .count()
        };
        let plural =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let mut v = Vec::new();
        let tracks = count(TrackKind::Audio) + count(TrackKind::Instrument);
        v.push(plural(tracks, "track", "tracks"));
        let busses = count(TrackKind::Bus);
        if busses > 0 {
            v.push(plural(busses, "bus", "busses"));
        }
        let folders = p.tracks.iter().filter(|t| t.x.folder).count();
        if folders > 0 {
            v.push(plural(folders, "folder", "folders"));
        }
        if !p.master.fx.is_empty() {
            v.push("master chain".into());
        }
        if let Some(t) = p.time.tempo.first() {
            v.push(format!("{:.0} BPM", t.bpm));
        }
        if self.parts && !p.parts.is_empty() {
            v.push(plural(p.parts.len(), "part", "parts"));
        }
        v.join(", ")
    }
}

/// `config_dir()/project-templates`.
pub fn dir() -> PathBuf {
    crate::devices::config_dir().join("project-templates")
}

fn file_in(d: &Path, name: &str) -> PathBuf {
    d.join(format!("{}.json", crate::project::folder_name(name)))
}

fn read_all(d: &Path) -> Vec<(ProjectTemplate, u64)> {
    let Ok(rd) = std::fs::read_dir(d) else {
        return Vec::new();
    };
    let mut v: Vec<(ProjectTemplate, u64)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| {
            let m = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let t = std::fs::read_to_string(e.path()).ok()?;
            let t: ProjectTemplate = serde_json::from_str(&t).ok()?;
            Some((t, m))
        })
        .collect();
    v.sort_by_key(|a| a.0.name.to_lowercase());
    v
}

/// The user's project templates, by name.
pub fn all() -> Vec<ProjectTemplate> {
    all_in(&dir())
}

pub fn all_in(d: &Path) -> Vec<ProjectTemplate> {
    read_all(d).into_iter().map(|x| x.0).collect()
}

/// The list the PROJECT panel shows.
pub fn list() -> Vec<Info> {
    list_in(&dir())
}

pub fn list_in(d: &Path) -> Vec<Info> {
    read_all(d)
        .into_iter()
        .map(|(t, modified)| Info {
            desc: t.desc(),
            name: t.name,
            modified,
        })
        .collect()
}

/// Template `name` (any case).
pub fn find(name: &str) -> Option<ProjectTemplate> {
    find_in(&dir(), name)
}

pub fn find_in(d: &Path, name: &str) -> Option<ProjectTemplate> {
    all_in(d)
        .into_iter()
        .find(|t| t.name.eq_ignore_ascii_case(name.trim()))
}

/// Keep `t` (written atomically; one of the same name is replaced).
pub fn save(t: &ProjectTemplate) -> Result<PathBuf, String> {
    save_in(&dir(), t)
}

pub fn save_in(d: &Path, t: &ProjectTemplate) -> Result<PathBuf, String> {
    if t.name.trim().is_empty() {
        return Err("a template needs a name".into());
    }
    let text = serde_json::to_vec_pretty(t).map_err(|e| e.to_string())?;
    let f = file_in(d, &t.name);
    crate::devices::write_atomic(&f, &text)?;
    Ok(f)
}

/// Template `from` is called `to` from now on (refused when another
/// template has that name).
pub fn rename(from: &str, to: &str) -> Result<(), String> {
    rename_in(&dir(), from, to)
}

pub fn rename_in(d: &Path, from: &str, to: &str) -> Result<(), String> {
    let to = to.trim();
    if to.is_empty() {
        return Err("a template needs a name".into());
    }
    let mut t = find_in(d, from).ok_or_else(|| format!("no project template {from}"))?;
    let old = file_in(d, &t.name);
    let same_file = old == file_in(d, to);
    let other = find_in(d, to).is_some_and(|o| !o.name.eq_ignore_ascii_case(&t.name));
    let taken = other || (file_in(d, to).exists() && !to.eq_ignore_ascii_case(&t.name));
    if !same_file && taken {
        return Err(format!("there is a project template {to} already"));
    }
    t.name = to.to_string();
    save_in(d, &t)?;
    if !same_file {
        std::fs::remove_file(old).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Delete template `name`.
pub fn delete(name: &str) -> Result<(), String> {
    delete_in(&dir(), name)
}

pub fn delete_in(d: &Path, name: &str) -> Result<(), String> {
    let t = find_in(d, name).ok_or_else(|| format!("no project template {name}"))?;
    std::fs::remove_file(file_in(d, &t.name)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Template;

    /// A project with everything a session has: music on every track,
    /// takes, automation, a frozen track, parts, songs, markers, lyrics.
    fn session() -> Project {
        let mut p = crate::project::template(Template::Ensamverk, "Night");
        p.time.tempo[0].bpm = 84.0;
        p.master.fx.push(Slot {
            id: p.next_id + 1,
            plugin: "nirucomp".into(),
            state: String::new(),
            bypass: false,
        });
        p.next_id += 1;
        let audio = crate::ops::Op::AddTrack {
            kind: TrackKind::Audio,
            name: "VOX".into(),
            plugin: None,
            index: None,
        };
        crate::ops::apply(&mut p, &audio).unwrap();
        let vox = p.tracks.last().unwrap().id;
        let id = p.new_id();
        let clip = Clip {
            id,
            start: 0.0,
            name: "take".into(),
            mute: false,
            take: 1,
            data: ClipData::Audio {
                takes: vec![
                    AudioTake {
                        file: "media/vox-1.wav".into(),
                        src: 0,
                    },
                    AudioTake {
                        file: "media/vox-2.wav".into(),
                        src: 0,
                    },
                ],
                frames: 48_000,
                gain_db: 0.0,
                fade_in: 0,
                fade_out: 0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
            color: None,
            comp: vec![(0.0, 0), (24_000.0, 1)],
            x: Default::default(),
        };
        {
            let t = std::sync::Arc::make_mut(p.tracks.iter_mut().find(|t| t.id == vox).unwrap());
            t.clips.push(std::sync::Arc::new(clip));
            t.arm = true;
            t.automation.push(Lane {
                target: Target::Volume,
                points: vec![(0.0, 0.5), (8.0, 0.7)],
                on: true,
            });
            t.color = 9;
            t.height = 120;
        }
        p.lyrics.push(LyricItem {
            id: 901,
            beat: 0.0,
            kind: Default::default(),
            text: "under the hill".into(),
            words: Vec::new(),
        });
        p.markers.push(Marker {
            id: 900,
            beat: 4.0,
            name: "VERSE".into(),
            color: None,
        });
        p
    }

    #[test]
    fn a_template_has_no_music_and_keeps_the_setup() {
        let p = session();
        let t = ProjectTemplate::of(&p, "Dark set", false);
        let q = &t.project;
        assert_eq!(q.tracks.len(), p.tracks.len());
        for (a, b) in q.tracks.iter().zip(p.tracks.iter()) {
            assert!(a.clips.is_empty() && a.automation.is_empty(), "{}", a.name);
            assert!(!a.arm);
            assert_eq!(a.name, b.name);
            assert_eq!(a.color, b.color);
            assert_eq!(a.height, b.height);
            assert_eq!(a.sends, b.sends, "sends");
            assert_eq!(a.output, b.output, "routing");
            assert_eq!(a.input, b.input, "inputs");
            assert_eq!(a.instrument, b.instrument, "instrument and state");
            assert_eq!(a.fx, b.fx, "plugins and states");
            assert_eq!(a.volume_db, b.volume_db);
        }
        assert_eq!(q.master.fx, p.master.fx, "the master chain");
        assert_eq!(q.time, p.time, "tempo and meter");
        assert!(q.parts.is_empty() && q.markers.is_empty() && q.songs.is_empty());
        assert!(q.lyrics.is_empty());
        // Nothing in it names a media file.
        let text = serde_json::to_string(&t).unwrap();
        assert!(!text.contains("media/"), "a media file in the template");
        assert!(!text.contains("vox-1"), "a take in the template");
        // With the parts: the arrangement's names come along, still no
        // music.
        let t2 = ProjectTemplate::of(&p, "Dark set", true);
        assert_eq!(t2.project.parts, p.parts);
        assert_eq!(t2.project.markers, p.markers);
        assert!(t2.project.tracks.iter().all(|t| t.clips.is_empty()));
        assert!(t2.desc().contains("4 parts"), "{}", t2.desc());
        assert!(t.desc().starts_with("5 tracks, 4 busses"), "{}", t.desc());
        assert!(t.desc().contains("master chain") && t.desc().contains("84 BPM"));
    }

    #[test]
    fn a_template_opens_into_a_working_project() {
        let base = std::env::temp_dir().join(format!("nirudaw-ptpl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let d = base.join("config/project-templates");
        let p = session();
        let path = save_in(&d, &ProjectTemplate::of(&p, "Dark set", true)).unwrap();
        assert_eq!(path, d.join("Dark set.json"));
        assert_eq!(list_in(&d).len(), 1);
        assert_eq!(list_in(&d)[0].name, "Dark set");
        let t = find_in(&d, "dark SET").unwrap();
        let dir = base.join("music/Song 4");
        let q = crate::project::create_in(&dir, t.project("Song 4")).unwrap();
        assert_eq!(q.name, "Song 4");
        // A real project folder: it loads, has an empty media folder and
        // renders.
        let back = crate::project::load(&dir, false).unwrap();
        assert_eq!(back, q);
        assert_eq!(std::fs::read_dir(dir.join("media")).unwrap().count(), 0);
        assert_eq!(back.tracks.len(), p.tracks.len());
        let (l, r) = crate::engine::host::render(&back, &dir, 48_000.0, 0, 48_000, 512);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        // No notes: silence, but every instrument with its sound.
        for (a, b) in back.tracks.iter().zip(p.tracks.iter()) {
            assert_eq!(a.instrument, b.instrument);
        }
        // New ids go on from the template's: a new track does not clash.
        let mut b2 = back.clone();
        let add = crate::ops::Op::AddTrack {
            kind: TrackKind::Audio,
            name: "NEW".into(),
            plugin: None,
            index: None,
        };
        crate::ops::apply(&mut b2, &add).unwrap();
        let mut ids: Vec<u32> = b2.tracks.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), b2.tracks.len());
        // Rename and delete.
        rename_in(&d, "Dark set", "Dark set 2").unwrap();
        assert!(find_in(&d, "Dark set").is_none());
        assert!(find_in(&d, "dark set 2").is_some());
        save_in(&d, &ProjectTemplate::of(&p, "Other", false)).unwrap();
        assert!(rename_in(&d, "Other", "DARK SET 2").is_err(), "taken");
        rename_in(&d, "Other", "OTHER").unwrap();
        assert_eq!(list_in(&d).len(), 2);
        assert!(find_in(&d, "OTHER").is_some_and(|t| t.name == "OTHER"));
        delete_in(&d, "dark set 2").unwrap();
        delete_in(&d, "other").unwrap();
        assert!(list_in(&d).is_empty());
        assert!(delete_in(&d, "nothing").is_err());
        let _ = std::fs::remove_dir_all(base);
    }
}

//! Versions of a job (0.60): v1, v2, ... Each keeps every setting that
//! decides a render (the project file's own text without the versions,
//! the feedback notes, the flow, the variants, the references and the
//! listening settings), a short note of what changed, when it was made,
//! the album's loudness and where its render went. A version is kept in
//! the project file (`[[version]]`, its settings as one escaped string),
//! so reopening a job months later can go back to any of them exactly.
//!
//! Going back (`restore`) reads the settings as a project and keeps what
//! is not a setting: the file's place, the versions, the notes, the flow,
//! the variants, the references and the listening loops. Comparing two
//! versions plays each one's sound (`sound`: the master, its preset and
//! the track chains) level matched in the app.
use crate::project::{Project, Snapshot};
use crate::toml::{num, quote, Table};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Version {
    /// 1, 2, ... (never reused, so "v3" stays v3 in notes and mails).
    pub number: u32,
    /// What changed, in the user's words.
    pub note: String,
    /// "2026-12-28 14:05".
    pub created: String,
    /// The album's loudness when it was kept (LUFS), if measured.
    pub lufs: Option<f32>,
    /// The render's folder, when it was kept from a render.
    pub folder: String,
    /// Every setting: the project file's text (`settings_text`).
    pub settings: String,
}

impl Version {
    pub fn label(&self) -> String {
        format!("v{}", self.number)
    }

    pub fn to_toml(&self) -> String {
        let mut o = String::from("\n[[version]]\n");
        o.push_str(&format!("number = {}\n", self.number));
        o.push_str(&format!("note = {}\n", quote(&self.note)));
        o.push_str(&format!("created = {}\n", quote(&self.created)));
        if let Some(l) = self.lufs.filter(|l| l.is_finite()) {
            o.push_str(&format!("lufs = {}\n", num(l as f64)));
        }
        if !self.folder.is_empty() {
            o.push_str(&format!("folder = {}\n", quote(&self.folder)));
        }
        o.push_str(&format!("settings = {}\n", quote(&self.settings)));
        o
    }

    pub fn from_table(t: &Table) -> Version {
        Version {
            number: t.num("number", 0.0).max(0.0) as u32,
            note: t.str("note"),
            created: t.str("created"),
            lufs: t.get("lufs").and_then(|v| v.as_f64()).map(|v| v as f32),
            folder: t.str("folder"),
            settings: t.str("settings"),
        }
    }
}

/// What a project's settings are, as text: the project file without what
/// is not a setting. Two projects that render the same give the same text.
pub fn settings_text(p: &Project) -> String {
    let mut q = p.clone();
    q.versions.clear();
    q.feedback.clear();
    q.flow = Default::default();
    q.snapshots.clear();
    q.references.clear();
    q.reference_sel = 0;
    crate::params::neutral_listening(&mut q.master);
    for t in q.tracks.iter_mut() {
        t.listen_loop = None;
    }
    q.to_toml()
}

/// The next version's number.
pub fn next_number(p: &Project) -> u32 {
    p.versions.iter().map(|v| v.number).max().unwrap_or(0) + 1
}

/// Keep the project's settings now as a new version; when they are the
/// same as the newest version's, that one is kept (its note updated when
/// a note is given). Gives the version's number.
pub fn keep(p: &mut Project, note: &str, created: &str, lufs: Option<f32>, folder: &str) -> u32 {
    let settings = settings_text(p);
    if let Some(last) = p.versions.last_mut() {
        if last.settings == settings {
            if !note.trim().is_empty() {
                last.note = note.trim().to_string();
            }
            if !folder.is_empty() {
                last.folder = folder.to_string();
            }
            if lufs.is_some() {
                last.lufs = lufs;
            }
            return last.number;
        }
    }
    let number = next_number(p);
    p.versions.push(Version {
        number,
        note: note.trim().to_string(),
        created: created.to_string(),
        lufs,
        folder: folder.to_string(),
        settings,
    });
    number
}

/// The version with this number.
pub fn find(p: &Project, number: u32) -> Option<&Version> {
    p.versions.iter().find(|v| v.number == number)
}

/// The project with a version's settings, keeping what is not a setting
/// (the place, versions, notes, flow, variants, references and loops).
pub fn restore(cur: &Project, v: &Version) -> Result<Project, String> {
    let mut q = Project::from_toml(&v.settings, cur.path.as_deref())?;
    q.path = cur.path.clone();
    q.versions = cur.versions.clone();
    q.feedback = cur.feedback.clone();
    q.snapshots = cur.snapshots.clone();
    q.references = cur.references.clone();
    q.reference_sel = cur.reference_sel;
    q.flow = cur.flow.clone();
    // The ticked destinations follow the deliverables when they differ.
    if q.flow.release_on_set {
        let mut d = q.deliver.clone();
        crate::flow::apply_destinations(&mut d, &q.flow.release_on);
        if d != q.deliver {
            q.flow.release_on_set = false;
            q.flow.release_on.clear();
        }
    }
    for (t, c) in q.tracks.iter_mut().zip(&cur.tracks) {
        if t.file == c.file {
            t.listen_loop = c.listen_loop;
        }
    }
    Ok(q)
}

/// A version's sound for listening: its preset, master and track chains
/// (as a variant is kept).
pub fn sound(v: &Version, path: Option<&std::path::Path>) -> Option<Snapshot> {
    let q = Project::from_toml(&v.settings, path).ok()?;
    Some(Snapshot {
        name: v.label(),
        preset: q.preset.clone(),
        master: q.master.clone(),
        tracks: q.tracks.iter().map(|t| t.chain()).collect(),
    })
}

/// What differs between two versions' settings, in a line ("Weight +12 %,
/// target -11.0 -> -10.0 LUFS, track 2 gap"); "the same" when nothing.
pub fn differences(a: &Version, b: &Version) -> String {
    if a.settings == b.settings {
        return "the same settings".into();
    }
    let (Ok(pa), Ok(pb)) = (
        Project::from_toml(&a.settings, None),
        Project::from_toml(&b.settings, None),
    ) else {
        return "settings differ".into();
    };
    let mut out = Vec::new();
    let sound = crate::audition::describe_change(&pa.master, &pb.master);
    if sound != "no change" {
        out.push(sound);
    }
    if pa.preset != pb.preset {
        out.push(format!("preset {}", pb.preset));
    }
    if pa.tracks.len() != pb.tracks.len() {
        out.push(format!("{} -> {} tracks", pa.tracks.len(), pb.tracks.len()));
    } else {
        let changed: Vec<String> = pa
            .tracks
            .iter()
            .zip(&pb.tracks)
            .enumerate()
            .filter(|(_, (x, y))| x != y)
            .map(|(i, _)| format!("{}", i + 1))
            .collect();
        if !changed.is_empty() {
            out.push(format!("track {}", changed.join(", ")));
        }
    }
    if pa.deliver != pb.deliver {
        out.push("deliverables".into());
    }
    if pa.album != pb.album {
        out.push("album details".into());
    }
    if out.is_empty() {
        "other settings".into()
    } else {
        out.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::{self, *};
    use crate::project::Track;

    fn job() -> Project {
        let mut p = Project::default();
        p.album.title = "Nacht".into();
        p.album.artist = "Funeral Curse".into();
        p.path = Some(std::path::PathBuf::from("/music/fc/Nacht.nmlab"));
        for (i, t) in ["The Hill of Čachtice", "Blood for the Countess"]
            .iter()
            .enumerate()
        {
            p.tracks.push(Track {
                file: "/music/fc/Mixes/side.wav".into(),
                title: t.to_string(),
                start: if i == 0 { 0.0 } else { 102.477 },
                end: if i == 0 { 102.477 } else { 0.0 },
                ..Default::default()
            });
        }
        p.master = params::defaults();
        p.master[WEIGHT] = 20.0;
        p.master[LOUDNESS] = -11.0;
        p.preset = "Second Wave Frost".into();
        p
    }

    #[test]
    fn settings_round_trip_exactly() {
        let mut p = job();
        // Saved and opened once, as a real project is.
        p = Project::from_toml(&p.to_toml(), p.path.as_deref()).unwrap();
        let n = keep(&mut p, "first master", "2026-12-28 10:00", Some(-11.1), "");
        assert_eq!(n, 1);
        let v1 = p.versions[0].clone();
        // Change the sound, a join and the deliverables; keep v2.
        p.master[WEIGHT] = 35.0;
        p.master[AIR] = 10.0;
        p.tracks[1].gap = 0.0;
        p.deliver.vinyl = !p.deliver.vinyl;
        p.tracks[0].listen_loop = Some((10.0, 25.0));
        assert_eq!(keep(&mut p, "more weight", "2026-12-28 11:00", None, ""), 2);
        let v2 = p.versions[1].clone();
        assert_ne!(v1.settings, v2.settings);
        // Back to v1: every setting as it was, the rest kept.
        let q = restore(&p, &v1).unwrap();
        assert_eq!(settings_text(&q), v1.settings);
        assert_eq!(
            q.master,
            Project::from_toml(&v1.settings, None).unwrap().master
        );
        assert_eq!(q.master[WEIGHT], 20.0);
        assert_eq!(q.deliver.vinyl, !p.deliver.vinyl);
        assert_eq!(q.versions.len(), 2);
        assert_eq!(q.path, p.path);
        // The listening loop is not a setting: kept.
        assert_eq!(q.tracks[0].listen_loop, Some((10.0, 25.0)));
        // And forward to v2 again.
        let r = restore(&q, &v2).unwrap();
        assert_eq!(settings_text(&r), v2.settings);
        assert_eq!(r.master[WEIGHT], 35.0);
        // The versions survive saving and opening.
        let back = Project::from_toml(&p.to_toml(), p.path.as_deref()).unwrap();
        assert_eq!(back.versions, p.versions);
        assert_eq!(back.versions[0].lufs, Some(-11.1));
        assert!(back.versions[0].settings.contains("Čachtice"));
    }

    #[test]
    fn the_same_settings_keep_one_version() {
        let mut p = job();
        assert_eq!(keep(&mut p, "", "t1", None, ""), 1);
        // Listening and versions themselves are not settings.
        p.master[COMPARE] = 1.0;
        p.references.push("ref.wav".into());
        assert_eq!(keep(&mut p, "named later", "t2", None, "/out"), 1);
        assert_eq!(p.versions.len(), 1);
        assert_eq!(p.versions[0].note, "named later");
        assert_eq!(p.versions[0].folder, "/out");
        p.master[GLUE] = 30.0;
        assert_eq!(keep(&mut p, "glue", "t3", None, ""), 2);
        // Numbers are never reused.
        p.versions.remove(0);
        p.master[GLUE] = 40.0;
        assert_eq!(keep(&mut p, "", "t4", None, ""), 3);
        assert_eq!(find(&p, 3).map(|v| v.label()), Some("v3".into()));
    }

    #[test]
    fn a_versions_sound_and_its_differences() {
        let mut p = job();
        p.tracks[0].trim = -1.5;
        keep(&mut p, "", "t1", None, "");
        p.master[WEIGHT] = 40.0;
        p.master[LOUDNESS] = -10.0;
        p.tracks[1].gap = 4.0;
        keep(&mut p, "", "t2", None, "");
        let s = sound(&p.versions[0], None).unwrap();
        assert_eq!(s.name, "v1");
        assert_eq!(s.master[WEIGHT], 20.0);
        assert_eq!(s.preset, "Second Wave Frost");
        assert_eq!(s.tracks[0][0], -1.5);
        let d = differences(&p.versions[0], &p.versions[1]);
        assert!(d.contains("Weight +20"), "{d}");
        assert!(d.contains("-11.0 -> -10.0"), "{d}");
        assert!(d.contains("track 2"), "{d}");
        assert_eq!(
            differences(&p.versions[0], &p.versions[0]),
            "the same settings"
        );
    }
}

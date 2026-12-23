//! Setlists for the stage (docs/NIRUDAW.md, "Setlist"): an ordered list
//! of project folders in `<config>/setlist.json`, and the next song read
//! and made ready on a worker thread while the current one plays, so a
//! song change is instant: its plugins are made (and their samples read)
//! off the audio and control threads, its audio files are mapped, and the
//! control thread only hands the finished instances over
//! ([`crate::engine::host::Host::stage`]).
use crate::engine::media::Media;
use crate::engine::program::BLOCK;
use crate::model::Project;
use crate::plugins::Slot;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;

/// The songs in order (project folders).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Setlist {
    #[serde(default)]
    pub songs: Vec<PathBuf>,
    /// The song inside each entry's project (`model::Song` name, by the
    /// entry's index; empty or missing: the whole project). The same
    /// project can be in the list once per song; going to a song of the
    /// project that is open is instant (a jump, no load).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<String>,
}

impl Setlist {
    fn path() -> PathBuf {
        crate::controllers::config_dir().join("setlist.json")
    }

    /// The saved setlist (none, or a broken file: empty).
    pub fn load() -> Setlist {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let p = Self::path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
    }

    /// Where `dir` is in the list.
    pub fn index_of(&self, dir: &Path) -> Option<usize> {
        self.songs.iter().position(|s| s == dir)
    }

    /// Move song `from` to `to` (both clamped).
    pub fn move_song(&mut self, from: usize, to: usize) {
        if from >= self.songs.len() {
            return;
        }
        self.picks.resize(self.songs.len(), String::new());
        let s = self.songs.remove(from);
        let k = self.picks.remove(from);
        let to = to.min(self.songs.len());
        self.songs.insert(to, s);
        self.picks.insert(to, k);
        self.tidy();
    }

    /// The song inside entry `i`'s project (None: the whole project).
    pub fn pick(&self, i: usize) -> Option<&str> {
        self.picks
            .get(i)
            .map(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
    }

    /// Add a project, or one song of it, at the end.
    pub fn add(&mut self, dir: PathBuf, song: Option<String>) {
        self.picks.resize(self.songs.len(), String::new());
        self.songs.push(dir);
        self.picks.push(song.unwrap_or_default());
        self.tidy();
    }

    /// Take entry `i` out.
    pub fn remove(&mut self, i: usize) {
        if i < self.songs.len() {
            self.songs.remove(i);
            if i < self.picks.len() {
                self.picks.remove(i);
            }
        }
        self.tidy();
    }

    /// The entry of `dir` playing song `song` (by name): the entry for
    /// that song, else the project's whole-project entry, else its first.
    pub fn entry_of(&self, dir: &Path, song: Option<&str>) -> Option<usize> {
        let mine = |i: &usize| self.songs[*i] == dir;
        let all: Vec<usize> = (0..self.songs.len()).filter(mine).collect();
        let by_song = song.and_then(|n| {
            all.iter()
                .copied()
                .find(|&i| self.pick(i).is_some_and(|p| p.eq_ignore_ascii_case(n)))
        });
        by_song
            .or_else(|| all.iter().copied().find(|&i| self.pick(i).is_none()))
            .or_else(|| all.first().copied())
    }

    /// Picks line up with the entries; none at all when no entry has one
    /// (so an old setlist file stays as it was).
    fn tidy(&mut self) {
        self.picks.resize(self.songs.len(), String::new());
        if self.picks.iter().all(|p| p.trim().is_empty()) {
            self.picks.clear();
        }
    }
}

/// A song's name (the project's own, else the folder's).
pub fn song_name(dir: &Path) -> String {
    #[derive(Deserialize)]
    struct Head {
        name: String,
    }
    for f in ["project.json", "autosave.json"] {
        if let Some(h) = std::fs::read_to_string(dir.join(f))
            .ok()
            .and_then(|t| serde_json::from_str::<Head>(&t).ok())
        {
            return h.name;
        }
    }
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The project in `dir` as it was left: its autosave when that is newer
/// than the saved project (what the project list offers first).
pub fn load_newest(dir: &Path) -> Result<Project, String> {
    let m = |f: &str| {
        std::fs::metadata(dir.join(f))
            .and_then(|m| m.modified())
            .ok()
    };
    let auto = match (m("project.json"), m("autosave.json")) {
        (Some(s), Some(a)) => a >= s,
        (None, Some(_)) => true,
        _ => false,
    };
    crate::project::load(dir, auto)
}

/// A plugin made ready for the next song.
pub struct Staged {
    pub plugin: String,
    pub state: String,
    pub slot: Box<dyn Slot>,
}

/// The next song, read and made ready.
pub struct Preloaded {
    pub dir: PathBuf,
    pub project: Project,
    pub rate: f32,
    /// By slot id.
    pub slots: HashMap<u32, Staged>,
    /// By file name in the project folder.
    pub media: HashMap<String, Arc<Media>>,
    /// When the project was read.
    pub read_at: std::time::SystemTime,
}

impl Preloaded {
    /// Nothing saved to the song's folder since it was read.
    pub fn fresh(&self) -> bool {
        ["project.json", "autosave.json"].iter().all(|f| {
            std::fs::metadata(self.dir.join(f))
                .and_then(|m| m.modified())
                .map(|t| t <= self.read_at)
                .unwrap_or(true)
        })
    }
}

/// Read the project in `dir` and make its plugins at `rate` (on a worker
/// thread: plugins make their own threads and read their files here).
pub fn preload(dir: &Path, rate: f32) -> Result<Preloaded, String> {
    let read_at = std::time::SystemTime::now();
    let project = load_newest(dir)?;
    let mut slots = HashMap::new();
    let mut want: Vec<&crate::model::Slot> = Vec::new();
    for t in &project.tracks {
        want.extend(t.slots());
    }
    want.extend(project.master.fx.iter());
    for s in want {
        let Some(entry) = crate::plugins::find(&s.plugin) else {
            continue;
        };
        let slot = entry.instantiate(&s.state, rate, BLOCK);
        slots.insert(
            s.id,
            Staged {
                plugin: s.plugin.clone(),
                state: s.state.clone(),
                slot,
            },
        );
    }
    let mut media = HashMap::new();
    for c in project.tracks.iter().flat_map(|t| t.clips.iter()) {
        if let Some(a) = c.audio() {
            if !media.contains_key(&a.file) {
                if let Ok(m) = Media::open(&dir.join(&a.file)) {
                    media.insert(a.file.clone(), Arc::new(m));
                }
            }
        }
    }
    Ok(Preloaded {
        dir: dir.to_path_buf(),
        project,
        rate,
        slots,
        media,
        read_at,
    })
}

/// A preload running on its worker thread.
pub struct Loading {
    pub index: usize,
    pub dir: PathBuf,
    rx: mpsc::Receiver<Result<Preloaded, String>>,
}

impl Loading {
    pub fn start(index: usize, dir: PathBuf, rate: f32) -> Loading {
        let (tx, rx) = mpsc::channel();
        let d = dir.clone();
        let _ = std::thread::Builder::new()
            .name("nirudaw-preload".into())
            .spawn(move || {
                let _ = tx.send(preload(&d, rate));
            });
        Loading { index, dir, rx }
    }

    /// The result once it is there (`Some(Err)` also when the thread
    /// went away).
    pub fn poll(&self) -> Option<Result<Preloaded, String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("preload stopped".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_move_and_are_found() {
        let mut s = Setlist {
            songs: vec!["/a".into(), "/b".into(), "/c".into()],
            ..Default::default()
        };
        s.move_song(0, 2);
        assert_eq!(s.songs, vec![PathBuf::from("/b"), "/c".into(), "/a".into()]);
        s.move_song(2, 0);
        assert_eq!(s.index_of(Path::new("/a")), Some(0));
        s.move_song(9, 0);
        assert_eq!(s.songs.len(), 3);
    }

    #[test]
    fn a_setlist_file_round_trips() {
        let s = Setlist {
            songs: vec!["/x/NIGHT DRIVE".into()],
            ..Default::default()
        };
        let t = serde_json::to_string(&s).unwrap();
        assert!(!t.contains("picks"), "an old file stays as it was: {t}");
        assert_eq!(serde_json::from_str::<Setlist>(&t).unwrap(), s);
        assert_eq!(
            serde_json::from_str::<Setlist>("{}").unwrap(),
            Setlist::default()
        );
    }

    #[test]
    fn songs_inside_a_project_are_entries_of_their_own() {
        let mut s = Setlist::default();
        s.add("/tape".into(), Some("NIGHT DRIVE".into()));
        s.add("/other".into(), None);
        s.add("/tape".into(), Some("Ember".into()));
        assert_eq!(s.pick(0), Some("NIGHT DRIVE"));
        assert_eq!(s.pick(1), None);
        assert_eq!(s.entry_of(Path::new("/tape"), Some("ember")), Some(2));
        assert_eq!(s.entry_of(Path::new("/tape"), None), Some(0));
        assert_eq!(s.entry_of(Path::new("/other"), Some("x")), Some(1));
        s.move_song(2, 0);
        assert_eq!(s.pick(0), Some("Ember"));
        assert_eq!(s.pick(1), Some("NIGHT DRIVE"));
        let t = serde_json::to_string(&s).unwrap();
        let back: Setlist = serde_json::from_str(&t).unwrap();
        assert_eq!(back, s);
        // An old file (no picks) reads as whole projects.
        let old: Setlist = serde_json::from_str(r#"{"songs":["/a","/b"]}"#).unwrap();
        assert_eq!(old.pick(1), None);
        s.remove(0);
        s.remove(0);
        assert!(s.picks.is_empty(), "no picks left: none written");
    }
}

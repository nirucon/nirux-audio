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
        let s = self.songs.remove(from);
        let to = to.min(self.songs.len());
        self.songs.insert(to, s);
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
        };
        let t = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Setlist>(&t).unwrap(), s);
        assert_eq!(
            serde_json::from_str::<Setlist>("{}").unwrap(),
            Setlist::default()
        );
    }
}

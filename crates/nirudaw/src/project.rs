//! Project folders: ~/Music/NIRUDAW/<name>/ with project.json, autosave,
//! versions/, media/, live/, export/ (docs/NIRUDAW-DESIGN.md, 3), and the
//! templates. (Owner: the engine-server work.)
use crate::ipc::{ProjectInfo, Template};
use crate::model::Project;
use std::path::{Path, PathBuf};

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

/// A new project folder from a template; the name is made unique.
pub fn create(_name: &str, _template: Template) -> Result<(PathBuf, Project), String> {
    unimplemented!("project::create")
}

/// The project in `dir` (its autosave when `autosave`).
pub fn load(_dir: &Path, _autosave: bool) -> Result<Project, String> {
    unimplemented!("project::load")
}

/// Write project.json (atomically) and a copy in versions/.
pub fn save(_dir: &Path, _p: &Project) -> Result<(), String> {
    unimplemented!("project::save")
}

/// Write autosave.json (atomically).
pub fn autosave(_dir: &Path, _p: &Project) -> Result<(), String> {
    unimplemented!("project::autosave")
}

/// Every project in `music_dir`, newest first.
pub fn list() -> Vec<ProjectInfo> {
    unimplemented!("project::list")
}

/// A template's project.
pub fn template(_t: Template, _name: &str) -> Project {
    unimplemented!("project::template")
}

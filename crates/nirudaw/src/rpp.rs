//! REAPER project export (.RPP), the escape hatch (docs/NIRUDAW-DESIGN.md,
//! 10). (Owner: the offline work.)
use crate::model::Project;
use std::path::{Path, PathBuf};

/// Write `<dir>/export/<name>.RPP`; returns its path.
pub fn write(_p: &Project, _dir: &Path) -> Result<PathBuf, String> {
    unimplemented!("rpp::write")
}

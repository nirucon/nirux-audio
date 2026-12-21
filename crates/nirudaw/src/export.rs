//! Export: the full mix, a region or stems (with tails), WAV 24-bit or
//! 32-bit float, FLAC 24-bit, optional loudness normalize
//! (docs/NIRUDAW-DESIGN.md, 10). (Owner: the offline work.)
use crate::ipc::ExportSpec;
use crate::model::Project;
use std::path::{Path, PathBuf};

/// Render and write what `spec` asks for; `progress` gets 0..1. Returns
/// the files written. Runs on a worker thread with its own plugin
/// instances (`engine::host::pair`).
pub fn export(
    _p: &Project,
    _dir: &Path,
    _spec: &ExportSpec,
    _progress: &mut dyn FnMut(f32),
) -> Result<Vec<PathBuf>, String> {
    unimplemented!("export::export")
}

//! Kits as folders, collecting, and finding moved samples.
//!
//! A kit folder holds `kit.nirupulse` (the preset format: the kit's
//! values and its samples written relative to the folder) and a `sounds`
//! folder with a copy of every sample, so the folder moves to another
//! computer whole. Save kit and Collect are the same act: Collect copies
//! the samples into the folder and from then on the pads play the copies.
//! Find again looks for missing samples by name, size and hash
//! (`niruaudio::samplekit`).
use crate::params::*;
use niruaudio::preset::{self, Preset};
use niruaudio::samplekit::{self, Copier, Missing};
use niruaudio::shared::Shared;
use std::path::{Path, PathBuf};

/// The kit file in a kit folder.
pub const KIT_FILE: &str = "kit.nirupulse";
pub const KIT_EXT: &str = "nirupulse";

/// Where kits are saved by default.
pub fn kits_dir() -> Option<PathBuf> {
    niruaudio::files::library_dir("nirupulse").map(|d| d.join("kits"))
}

/// Load a preset as the editor does: values and samples (a preset
/// without samples clears them).
pub fn apply(shared: &Shared, p: &Preset, notify_host: bool) {
    shared.apply(&p.values, &p.name, notify_host);
    for (slot, key) in STRING_KEYS.iter().enumerate().take(STR_COUNT) {
        shared.set_string(slot, &p.string_path(key));
    }
    if let Some(d) = &p.data {
        shared.set_data_hex(d);
    }
}

/// The kit file a chosen path means: the file itself, or `kit.nirupulse`
/// (or the only `.nirupulse` file) in a chosen folder.
pub fn kit_file(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let f = path.join(KIT_FILE);
    if f.is_file() {
        return Some(f);
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == KIT_EXT))
        .collect();
    found.sort();
    (found.len() == 1).then(|| found.remove(0))
}

/// Read a kit (its samples resolved against its folder).
pub fn read_kit(path: &Path) -> Result<Preset, String> {
    let file = kit_file(path).ok_or_else(|| "no kit file there".to_string())?;
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let mut p = preset::parse_preset(&PARAMS, &text, false);
    p.path = Some(file);
    Ok(p)
}

/// What Save kit / Collect did.
#[derive(Debug, Default)]
pub struct Saved {
    pub file: PathBuf,
    pub copied: usize,
    pub failed: Vec<String>,
    /// The pads' slots and their new files (the pads play these now).
    pub slots: Vec<(usize, String)>,
}

/// Save the kit into `dir`: its samples copied into `dir/sounds` and the
/// kit file written next to them with relative paths.
pub fn save_kit(
    dir: &Path,
    name: &str,
    values: &[f32],
    files: &[(usize, String)],
) -> Result<Saved, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut cp = Copier::new(&dir.join("sounds"));
    let mut slots = Vec::new();
    for (slot, src) in files {
        if src.is_empty() {
            continue;
        }
        if let Some(to) = cp.copy(src) {
            slots.push((*slot, to.to_string_lossy().into_owned()));
        }
    }
    let rel: Vec<(&str, String)> = slots
        .iter()
        .map(|(s, p)| (STRING_KEYS[*s], samplekit::relative_to(p, dir)))
        .collect();
    let strings: Vec<(&str, &str)> = rel.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let text = preset::write_full(
        &PARAMS,
        &[("name", name), ("category", "Kit")],
        &strings,
        values,
    );
    let file = dir.join(KIT_FILE);
    std::fs::write(&file, text).map_err(|e| e.to_string())?;
    Ok(Saved {
        file,
        copied: cp.done.len(),
        failed: cp.failed,
        slots,
    })
}

/// The pads' sample files now: (slot, path), resolved.
pub fn pad_files(shared: &Shared) -> Vec<(usize, String)> {
    (0..STR_COUNT)
        .map(|s| (s, preset::resolve_path(&shared.string(s), None)))
        .filter(|(_, p)| !p.is_empty())
        .collect()
}

/// The samples that are not where they were (with their size and hash
/// when known, to find them again by content).
pub fn missing(shared: &Shared) -> Vec<Missing> {
    pad_files(shared)
        .into_iter()
        .filter(|(_, p)| !Path::new(p).is_file())
        .map(|(slot, path)| {
            let (pad, layer) = (slot / LAYERS, slot % LAYERS);
            Missing {
                slot,
                path,
                size: shared.data_get(sig_word(pad, layer)),
                hash: shared.data_get(sig_word(pad, layer) + 1),
            }
        })
        .collect()
}

/// Where Find again looks (`extra` first, then the usual places and the
/// kits folder).
pub fn find_roots(miss: &[Missing], extra: Option<&Path>) -> Vec<PathBuf> {
    let own: Vec<PathBuf> = kits_dir().into_iter().collect();
    samplekit::find_roots(miss, extra, &own)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nirupulse-kit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn wav(path: &Path, n: usize) {
        let x: Vec<f32> = (0..n)
            .map(|i| 0.5 * (i as f32 * 0.07).sin() * (-(i as f32) / 2000.0).exp())
            .collect();
        let bytes = niruaudio::audiofile::write_aiff(48000, &[x]);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn a_kit_folder_round_trips_and_moves_whole() {
        let src = tmp("src");
        let a = src.join("low hit.aiff");
        wav(&a, 9000);
        let dir = tmp("kit");
        let mut v = defaults();
        v[pp(2, P_SOURCE)] = SRC_SAMPLE as f32;
        v[pp(2, P_PITCH)] = -5.0;
        let saved = save_kit(
            &dir,
            "Test Kit",
            &v,
            &[(str_slot(2, 0), a.to_string_lossy().into_owned())],
        )
        .unwrap();
        assert_eq!(saved.copied, 1);
        assert!(saved.failed.is_empty());
        let text = std::fs::read_to_string(dir.join(KIT_FILE)).unwrap();
        assert!(text.contains("sounds/"), "{text}");
        // Move the folder: it still opens with its sounds.
        let moved =
            std::env::temp_dir().join(format!("nirupulse-kit-{}-moved", std::process::id()));
        let _ = std::fs::remove_dir_all(&moved);
        std::fs::rename(&dir, &moved).unwrap();
        let k = read_kit(&moved).unwrap();
        assert_eq!(k.name, "Test Kit");
        assert_eq!(k.values[pp(2, P_PITCH)], -5.0);
        let p = k.string_path(STRING_KEYS[str_slot(2, 0)]);
        assert!(Path::new(&p).is_file(), "{p}");
        assert!(p.starts_with(&*moved.to_string_lossy()));
        let _ = std::fs::remove_dir_all(&moved);
        let _ = std::fs::remove_dir_all(&src);
    }

    #[test]
    fn missing_samples_are_listed_and_found_again() {
        let mut shared = Shared::with_extras(&PARAMS, STRING_KEYS.len(), 0);
        shared.init_data(DATA_LEN);
        let root = tmp("find");
        let there = root.join("deep").join("thud.aiff");
        std::fs::create_dir_all(there.parent().unwrap()).unwrap();
        wav(&there, 4000);
        let gone = root.join("old").join("thud.aiff");
        shared.set_string(str_slot(5, 0), &gone.to_string_lossy());
        let miss = missing(&shared);
        assert_eq!(miss.len(), 1);
        assert_eq!(miss[0].slot, str_slot(5, 0));
        let found = samplekit::find_again(&miss, std::slice::from_ref(&root));
        assert_eq!(
            found,
            vec![(str_slot(5, 0), there.to_string_lossy().into_owned())]
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

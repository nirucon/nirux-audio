//! MAKE KIT FROM FOLDER: the folder the editor's folder menu put into
//! `samples::KIT_SLOT` becomes a kit (`kitmap`), loaded like a preset:
//! every voice with a sample gets it and a matched level, the others are
//! muted. Patterns are left alone. SAVE keeps it as a user kit, with its
//! samples. Runs on the loader thread (it reads every WAV in the folder).
use crate::kitmap;
use crate::params::VOICES;
use crate::samples::{file_name, open_path, KIT_SLOT};
use niruaudio::shared::Shared;
use std::path::{Path, PathBuf};

/// Where the folder menu starts: the drum machine collection when there
/// is one, else ~/Music, else the home folder.
pub fn start_dir() -> PathBuf {
    let home = niruaudio::preset::home().unwrap_or_else(|| PathBuf::from("/"));
    [
        home.join("Music/Drum-machines"),
        home.join("Music"),
        home.clone(),
    ]
    .into_iter()
    .find(|d| d.is_dir())
    .unwrap_or(home)
}

/// Ask the editor for a folder (the button in the voice panel).
pub fn request(shared: &Shared) {
    shared.request_folder(KIT_SLOT, &start_dir());
}

/// Make and load the kit of `folder`; the status line says how it went.
pub fn make(shared: &Shared, folder: &str) {
    let dir = PathBuf::from(open_path(folder));
    let name = file_name(&dir.to_string_lossy());
    shared.set_status(&format!("Reading {name}"));
    let files = kitmap::wav_files(&dir, 3);
    if files.is_empty() {
        shared.set_status(&format!("No WAV files in {name}"));
        return;
    }
    let kit = kitmap::kit_from_files(&files);
    if kit.mapped() == 0 {
        shared.set_status(&format!("No drum sounds found in {name}"));
        return;
    }
    apply(shared, &kit, &name);
    let guessed = kit.guessed();
    shared.set_status(&format!(
        "Kit {name}: {} of 12 voices{}. SAVE keeps it",
        kit.mapped(),
        if guessed > 0 {
            format!(", {guessed} by sound")
        } else {
            String::new()
        }
    ));
}

/// Load a kit's values and samples (the host hears every change).
pub fn apply(shared: &Shared, kit: &kitmap::Kit, name: &str) {
    shared.apply(&kit.values(), name, true);
    for (v, pick) in kit.picks.iter().enumerate() {
        let path = pick
            .as_ref()
            .map(|p| p.path.to_string_lossy().into_owned())
            .unwrap_or_default();
        shared.set_string(v, &path);
    }
}

/// The LCD's note: how many voices play samples, how many are missing.
pub fn lcd_note(shared: &Shared) -> String {
    let mut ok = 0;
    let mut missing = 0;
    let mut broken = 0;
    for v in 0..VOICES {
        match shared.scope[crate::samples::S_SAMPLE + v].get() {
            s if (0.5..1.5).contains(&s) => ok += 1,
            s if s >= 1.5 => {
                if Path::new(&open_path(&shared.string(v))).is_file() {
                    broken += 1;
                } else {
                    missing += 1;
                }
            }
            _ => {}
        }
    }
    let mut parts = Vec::new();
    if ok > 0 {
        parts.push(format!("{ok} sample{}", if ok == 1 { "" } else { "s" }));
    }
    if missing > 0 {
        parts.push(format!("{missing} missing"));
    }
    if broken > 0 {
        parts.push(format!("{broken} unreadable"));
    }
    parts.join(", ")
}

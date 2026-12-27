//! The units NIRURACK can play: the shared catalog of the rack packs
//! (`niruaudio::outboard`, also read by NIRURIG), and the rack's starred
//! units.
pub use niruaudio::outboard::*;
use std::path::PathBuf;
use std::sync::Mutex;

// ---- Favourites -----------------------------------------------------------------------

fn favourites_file() -> Option<PathBuf> {
    niruaudio::packs::config_root().map(|c| c.join("nirurack").join("favourites.txt"))
}

static FAVS: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// The starred unit ids.
pub fn favourites() -> Vec<String> {
    let mut f = FAVS.lock().unwrap_or_else(|e| e.into_inner());
    if f.is_none() {
        let list = favourites_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| {
                t.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        *f = Some(list);
    }
    f.clone().unwrap_or_default()
}

pub fn toggle_favourite(id: &str) {
    let mut list = favourites();
    if let Some(i) = list.iter().position(|x| x == id) {
        list.remove(i);
    } else {
        list.push(id.to_string());
    }
    if let Some(p) = favourites_file() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&p, list.join("\n") + "\n");
    }
    *FAVS.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
}

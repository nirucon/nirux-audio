//! Stepping through a voice's sample variants: the < > control next to
//! the voice sample steps the selected voice through the other files in
//! its sample's folder that the mapping rule names the same kind (every
//! kick for a kick; files named only by a number step through the other
//! numbered files). Only names are read (no audio), on the editor
//! thread; the new file is loaded by the loader thread as usual.
use crate::kitmap::{self, Role};
use crate::samples::open_path;
use niruaudio::shared::Shared;
use std::path::Path;
use std::sync::Mutex;

/// The last list: (folder, kind) and its files, so drawing every frame
/// reads the folder once.
type Key = (String, Option<Role>);
static CACHE: Mutex<Option<(Key, Vec<String>)>> = Mutex::new(None);

fn kind(path: &str) -> Option<Role> {
    let stem = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    kitmap::role_of(&stem).map(|n| n.role)
}

/// The files of the same kind as `path` in its folder, in natural order.
pub fn siblings(path: &str) -> Vec<String> {
    let path = open_path(path);
    let Some(dir) = Path::new(&path).parent() else {
        return Vec::new();
    };
    let key: Key = (dir.to_string_lossy().into_owned(), kind(&path));
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, list)) = c.as_ref() {
        if *k == key {
            return list.clone();
        }
    }
    let list: Vec<String> = kitmap::wav_files(dir, 0)
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| {
            let k = kind(p);
            k == key.1 && k != Some(Role::Skip)
        })
        .collect();
    *c = Some((key, list.clone()));
    list
}

/// Forget the cached list (a file was added or the folder changed).
pub fn forget() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Where voice `v`'s sample is among its kind: (1-based position, count).
pub fn position(shared: &Shared, v: usize) -> Option<(usize, usize)> {
    let cur = shared.string(v);
    if cur.is_empty() {
        return None;
    }
    let list = siblings(&cur);
    let now = open_path(&cur);
    let i = list.iter().position(|p| *p == now)?;
    Some((i + 1, list.len()))
}

/// Give voice `v` the next (`d` > 0) or previous file of its kind.
pub fn step(shared: &Shared, v: usize, d: i32) -> bool {
    let cur = shared.string(v);
    if cur.is_empty() {
        return false;
    }
    let list = siblings(&cur);
    if list.len() < 2 {
        return false;
    }
    let now = open_path(&cur);
    let i = list.iter().position(|p| *p == now).unwrap_or(0) as i32;
    let n = list.len() as i32;
    let j = (i + d).rem_euclid(n) as usize;
    shared.set_string(v, &list[j]);
    // Hear it at once, the way the file menus' AUTO PREVIEW does.
    shared.request_preview(&list[j]);
    true
}

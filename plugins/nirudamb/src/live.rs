//! Patches, set lists and the loader thread.
//!
//! A *patch* is a preset file (the kit's format, with the scenes and MIDI
//! learn in its data words and one sample file per channel in its
//! strings). A *set list* is a text file naming patches in order, one per
//! line:
//!
//! ```text
//! # NIRUDAMB set list
//! name = "Friday at the crypt"
//! patch = "Cathedral of Ash"            a factory or user patch by name
//! patch = "~/Music/sets/opening.toml"    or a patch file
//! ```
//!
//! Set lists live in `~/.local/share/nirux-audio/nirudamb/sets/` (any path
//! works) and are the same files for the plugin and the standalone app.
//!
//! The loader thread reads and decodes everything: when a set list is
//! chosen it parses every patch and decodes every sample of the set before
//! the show, then hands the finished `Bank` to the audio thread, which
//! switches patches by index without I/O, locks or allocation. The audio
//! thread gives back what it no longer uses through the same hand-off, so
//! nothing is freed on it.
use crate::params::*;
use crate::sampler::{self, SampleData};
use niruaudio::preset::{self, Preset};
use niruaudio::shared::Shared;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub struct PatchData {
    pub name: String,
    pub values: Vec<f32>,
    /// Scenes and MIDI learn, when the patch has them.
    pub data: Option<Vec<u32>>,
    pub samples: [Option<Arc<SampleData>>; CHANNELS],
    pub paths: [String; CHANNELS],
}

pub struct Bank {
    pub name: String,
    pub patches: Vec<PatchData>,
}

/// What the loader hands the audio thread (taken with `try_lock`).
#[derive(Default)]
pub struct Inbox {
    pub bank: Option<Arc<Bank>>,
    /// A new sample per channel for the current patch (`Some(None)`:
    /// no sample).
    pub samples: [Option<Option<Arc<SampleData>>>; CHANNELS],
    /// Banks the audio thread let go of, dropped by the loader.
    pub trash: Vec<Arc<Bank>>,
}

pub struct Handoff {
    pub inbox: Mutex<Inbox>,
    pub pending: AtomicBool,
    /// The patch the audio thread switched to (index + 1, 0 = none yet),
    /// bumped `patch_gen` each time; the loader updates the text slots.
    pub patch_now: AtomicU32,
    pub patch_gen: AtomicU64,
    pub stop: AtomicBool,
    /// The bank's patch names for the editor (set by the loader).
    pub names: Mutex<Vec<String>>,
    pub names_gen: AtomicU64,
    /// The editor changed the set list file: read it again.
    pub reload: AtomicBool,
    /// The set's name for the editor.
    pub set_name: Mutex<String>,
}

impl Handoff {
    pub fn new() -> Self {
        Handoff {
            inbox: Mutex::new(Inbox {
                trash: Vec::with_capacity(16),
                ..Default::default()
            }),
            pending: AtomicBool::new(false),
            patch_now: AtomicU32::new(0),
            patch_gen: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            names: Mutex::new(Vec::new()),
            names_gen: AtomicU64::new(0),
            reload: AtomicBool::new(false),
            set_name: Mutex::new(String::new()),
        }
    }
}

impl Default for Handoff {
    fn default() -> Self {
        Self::new()
    }
}

/// The folder of set lists.
pub fn sets_dir() -> Option<PathBuf> {
    niruaudio::files::library_dir("nirudamb").map(|d| d.join("sets"))
}

/// Parse a set list: its name and the patch references in order.
pub fn parse_set(text: &str) -> (String, Vec<String>) {
    let mut name = String::new();
    let mut refs = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim().trim_matches('"').to_string();
        match k.trim() {
            "name" => name = v,
            "patch" if !v.is_empty() => refs.push(v),
            _ => {}
        }
    }
    (name, refs)
}

/// Write a set list.
pub fn write_set(name: &str, refs: &[String]) -> String {
    let mut s = String::from("# NIRUDAMB set list: patches in playing order\n");
    s += &format!("name = \"{}\"\n", name.replace('"', "'"));
    for r in refs {
        s += &format!("patch = \"{}\"\n", r.replace('"', "'"));
    }
    s
}

/// Text slot keys (`Plugin::strings`).
pub const STRING_KEYS: [&str; STR_COUNT] = [
    "sample1", "sample2", "sample3", "sample4", "sample5", "sample6", "set_list", "entry",
];

fn hex_words(text: &str) -> Vec<u32> {
    text.trim()
        .as_bytes()
        .chunks(8)
        .filter_map(|c| {
            std::str::from_utf8(c)
                .ok()
                .and_then(|c| u32::from_str_radix(c, 16).ok())
        })
        .collect()
}

/// A parsed preset as a patch, its samples from `cache` (loaded when
/// missing).
fn to_patch(p: &Preset, cache: &mut SampleCache) -> PatchData {
    let mut paths: [String; CHANNELS] = Default::default();
    for (k, v) in p.strings.iter() {
        if let Some(i) = STRING_KEYS[..CHANNELS].iter().position(|s| s == k) {
            paths[i] = preset::resolve_path(v, p.path.as_deref().and_then(Path::parent));
        }
    }
    let samples = std::array::from_fn(|i| cache.get(&paths[i]));
    PatchData {
        name: p.name.clone(),
        values: p.values.clone(),
        data: p.data.as_deref().map(hex_words),
        samples,
        paths,
    }
}

/// Decoded samples by path, kept while anything may use them.
#[derive(Default)]
pub struct SampleCache {
    map: HashMap<String, Arc<SampleData>>,
}

impl SampleCache {
    pub fn get(&mut self, path: &str) -> Option<Arc<SampleData>> {
        if path.is_empty() {
            return None;
        }
        if let Some(s) = self.map.get(path) {
            return Some(s.clone());
        }
        match sampler::load(path) {
            Ok(s) => {
                let s = Arc::new(s);
                self.map.insert(path.to_string(), s.clone());
                Some(s)
            }
            Err(e) => {
                eprintln!("NIRUDAMB: {e}");
                None
            }
        }
    }

    /// Forget samples nothing else holds.
    pub fn prune(&mut self) {
        self.map.retain(|_, s| Arc::strong_count(s) > 1);
    }
}

/// Every patch the plugin knows by name: factory, then user patches.
pub fn known_patches(factory: &[&str]) -> Vec<Preset> {
    let mut v: Vec<Preset> = factory
        .iter()
        .map(|t| preset::parse_preset(&PARAMS, t, true))
        .collect();
    if let Some(dir) = preset::user_dir("nirudamb") {
        v.extend(preset::list_user(&PARAMS, &dir));
    }
    v
}

/// Build a bank from a set list's references.
pub fn bank_from_set(
    name: &str,
    refs: &[String],
    known: &[Preset],
    cache: &mut SampleCache,
) -> (Bank, Vec<String>) {
    let mut patches = Vec::new();
    let mut missing = Vec::new();
    for r in refs {
        let found = known
            .iter()
            .rev()
            .find(|p| p.name.eq_ignore_ascii_case(r))
            .cloned()
            .or_else(|| {
                let path = PathBuf::from(preset::resolve_path(r, None));
                std::fs::read_to_string(&path).ok().map(|t| {
                    let mut p = preset::parse_preset(&PARAMS, &t, false);
                    p.path = Some(path);
                    p
                })
            });
        match found {
            Some(p) => patches.push(to_patch(&p, cache)),
            None => missing.push(r.clone()),
        }
    }
    (
        Bank {
            name: name.to_string(),
            patches,
        },
        missing,
    )
}

/// The factory bank (no samples): what Patch picks without a set list.
pub fn factory_bank(factory: &[&str]) -> Bank {
    let mut cache = SampleCache::default();
    Bank {
        name: "Factory".into(),
        patches: factory
            .iter()
            .map(|t| to_patch(&preset::parse_preset(&PARAMS, t, true), &mut cache))
            .collect(),
    }
}

/// The loader thread: watches the text slots (samples, set list) and the
/// audio thread's patch changes.
pub fn run_loader(shared: Arc<Shared>, hand: Arc<Handoff>, factory: &'static [&'static str]) {
    let mut cache = SampleCache::default();
    let mut seen_strings = u64::MAX;
    let mut last: Vec<String> = vec![String::new(); STR_COUNT];
    let mut seen_patch = 0u64;
    let mut held_banks: Vec<Arc<Bank>> = Vec::new();
    while !hand.stop.load(Ordering::Acquire) {
        // Drop what the audio thread gave back.
        if let Ok(mut inbox) = hand.inbox.lock() {
            // A fresh list with room, so the audio thread can always give back.
            let trash = std::mem::replace(&mut inbox.trash, Vec::with_capacity(16));
            drop(inbox);
            for b in trash {
                held_banks.retain(|h| !Arc::ptr_eq(h, &b));
            }
            // Samples: the cache holds every sample the audio thread may
            // still use, so the audio thread never drops the last one.
            cache.prune();
        }
        // The audio thread switched patches: show its samples' paths.
        let pg = hand.patch_gen.load(Ordering::Acquire);
        if pg != seen_patch {
            seen_patch = pg;
            let idx = hand.patch_now.load(Ordering::Acquire) as usize;
            if let (Some(bank), true) = (held_banks.last(), idx > 0) {
                if let Some(p) = bank.patches.get(idx - 1) {
                    for (i, path) in p.paths.iter().enumerate() {
                        shared.set_string(STR_SAMPLE + i, path);
                        last[STR_SAMPLE + i] = path.clone();
                    }
                    let mut mark = shared.preset.lock().unwrap_or_else(|e| e.into_inner());
                    mark.name = p.name.clone();
                    mark.values = shared.snapshot();
                    drop(mark);
                    seen_strings = shared.strings_gen.load(Ordering::Acquire);
                }
            }
        }
        let g = shared.strings_gen.load(Ordering::Acquire);
        if g != seen_strings || hand.reload.load(Ordering::Acquire) {
            seen_strings = g;
            let now = shared.strings();
            for i in 0..CHANNELS {
                let p = now.get(STR_SAMPLE + i).cloned().unwrap_or_default();
                if p != last[STR_SAMPLE + i] {
                    let s = cache.get(&p);
                    if let Ok(mut inbox) = hand.inbox.lock() {
                        inbox.samples[i] = Some(s);
                    }
                    hand.pending.store(true, Ordering::Release);
                    last[STR_SAMPLE + i] = p;
                }
            }
            let set = now.get(STR_SET).cloned().unwrap_or_default();
            if set != last[STR_SET]
                || held_banks.is_empty()
                || hand.reload.swap(false, Ordering::AcqRel)
            {
                last[STR_SET] = set.clone();
                let bank = if set.is_empty() {
                    factory_bank(factory)
                } else {
                    let path = preset::resolve_path(&set, None);
                    match std::fs::read_to_string(&path) {
                        Ok(t) => {
                            let (name, refs) = parse_set(&t);
                            let known = known_patches(factory);
                            let (b, missing) = bank_from_set(&name, &refs, &known, &mut cache);
                            if !missing.is_empty() {
                                shared.set_status(&format!("NOT FOUND: {}", missing.join(", ")));
                            }
                            b
                        }
                        Err(_) => {
                            shared.set_status("SET LIST NOT FOUND");
                            factory_bank(factory)
                        }
                    }
                };
                let bank = Arc::new(bank);
                if let Ok(mut n) = hand.set_name.lock() {
                    *n = bank.name.clone();
                }
                if let Ok(mut n) = hand.names.lock() {
                    *n = bank.patches.iter().map(|p| p.name.clone()).collect();
                }
                hand.names_gen.fetch_add(1, Ordering::AcqRel);
                held_banks.push(bank.clone());
                if let Ok(mut inbox) = hand.inbox.lock() {
                    inbox.bank = Some(bank);
                }
                hand.pending.store(true, Ordering::Release);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

/// The hand-off of each instance by its `Shared`, for the editor (which
/// only gets the `Shared`).
static REGISTRY: Mutex<Vec<(usize, std::sync::Weak<Handoff>)>> = Mutex::new(Vec::new());

pub fn register(shared: &Arc<Shared>, hand: &Arc<Handoff>) {
    let key = Arc::as_ptr(shared) as usize;
    let mut r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.retain(|(_, w)| w.strong_count() > 0);
    r.push((key, Arc::downgrade(hand)));
}

pub fn forget(shared: &Arc<Shared>) {
    let key = Arc::as_ptr(shared) as usize;
    let mut r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.retain(|(k, w)| *k != key && w.strong_count() > 0);
}

/// The hand-off of the instance that owns `shared`.
pub fn handoff_for(shared: &Shared) -> Option<Arc<Handoff>> {
    let key = shared as *const Shared as usize;
    let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.iter()
        .find(|(k, _)| *k == key)
        .and_then(|(_, w)| w.upgrade())
}

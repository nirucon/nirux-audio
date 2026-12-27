//! The live layer (1.4): banks and set lists, MIDI control, glitch-free
//! preset switching and what the stage view shows.
//!
//! **Banks** are presets in footswitch order, 4, 5 or 10 to a bank (to
//! match the board): the user's own (`banks.toml`) or, without them, the
//! whole library (factory, packs, user presets) in order. A **set list**
//! (`setlists/<name>.toml`) is songs in playing order, each one preset or
//! several scene presets; the footswitches pick a song's scenes and next
//! and previous song step through it. Both, and where the rig is
//! (`live.toml`), live under `~/.config/nirurig/`.
//!
//! **Switching** never leaves a gap. A preset picked here is made ready on
//! a second rig (the spare engine, on the live thread): its captures, IRs
//! and cabs loaded (from the preload cache, which holds every capture and
//! IR of the bank or set list in memory), its switches settled. Only then
//! does the audio thread take it, under a short crossfade (20 ms by
//! default): with SPILLOVER on (the default) the old rig's input fades
//! out while its delays and reverbs ring on with its own settings until
//! they are quiet, and the new rig plays at once. The old rig then goes
//! back to the live thread as the next spare. A preset chosen in the
//! browser or by automation plays on the running rig as before.
use crate::conf::{self, Doc, Table};
use crate::engine::{Engine, Mail, SC_LIVE0};
use crate::midi::{self, Cmd, Rt, Settings, Src, Target};
use crate::params::*;
use niruaudio::plugin::{Context, Transport};
use niruaudio::preset::{parse_preset, Preset};
use niruaudio::shared::Shared;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime};

// ---- Scope slots (after the engine's, `engine::SC_LIVE0`) ---------------------------
pub const SC_LIVE_LEN: usize = 32;
/// The bank (or song) shown and the switch lit (-1: none).
pub const L_BANK: usize = 0;
pub const L_SLOT: usize = 1;
/// A bank chosen with bank up or down, waiting for a switch (-1 none).
pub const L_PENDING: usize = 2;
/// 0 banks, 1 a set list.
pub const L_MODE: usize = 3;
/// The tapped tempo (0: the host's).
pub const L_TAP: usize = 4;
/// The live volume, 0..1.
pub const L_VOL: usize = 5;
/// 1 while the stage view is shown.
pub const L_STAGE: usize = 6;
/// The last switch: from the request to the new rig playing (ms).
pub const L_SWITCH_MS: usize = 7;
/// 1 while a switch crossfades.
pub const L_XF: usize = 8;
/// Preloaded presets (of how many) and the memory they take (MB).
pub const L_PRE_N: usize = 9;
pub const L_PRE_WANT: usize = 10;
pub const L_PRE_MB: usize = 11;
/// 1 while a learn waits for a controller.
pub const L_LEARN: usize = 12;
/// MIDI events seen (a counter) and the last controller (number + 1).
pub const L_MIDI: usize = 13;
pub const L_LAST_CC: usize = 14;
pub const L_LAST_VAL: usize = 15;
/// Bumped when what the live pages show changed.
pub const L_GEN: usize = 16;
/// 1 while the B variant plays.
pub const L_VARIANT: usize = 17;
/// 1 while the old rig's tails spill over.
pub const L_SPILL: usize = 18;
/// Taps so far (the stage view flashes on each).
pub const L_TAPS: usize = 19;
/// The tempo playing (tapped or the host's).
pub const L_BPM: usize = 20;
/// The CPU of the last block with two rigs running, % of the block.
pub const L_CPU2: usize = 21;
/// Which of CC 70 to 77 (the eight knobs) a mapping holds: a bit mask.
pub const L_HW: usize = 22;
/// A tempo tapped in the editor (the TAP button), for the audio thread to
/// take (0: none).
pub const L_EDITOR_TAP: usize = 23;

/// Whether the live layer holds controller `cc` (a mapping, or a learn
/// waiting): then the eight knobs standard leaves it alone. Lock-free.
pub fn hw_taken(shared: &Shared, cc: u8) -> bool {
    if shared.scope[sc(L_LEARN)].get() > 0.5 {
        return true;
    }
    let mask = shared.scope[sc(L_HW)].get() as u32;
    niruaudio::hw::knob_of_cc(cc).is_some_and(|k| mask >> k & 1 == 1)
}

pub fn sc(i: usize) -> usize {
    SC_LIVE0 + i
}

pub fn bump(shared: &Shared) {
    let g = &shared.scope[sc(L_GEN)];
    g.set(g.get() + 1.0);
    let g = &shared.scope[crate::engine::SC_GEN];
    g.set(g.get() + 1.0);
}

/// "PEDAL 1" .. "PEDAL 4", "LOOP 1", "LOOP 2".
pub fn slot_label(s: usize) -> String {
    if s < PRE_SLOTS {
        format!("PEDAL {}", s + 1)
    } else {
        format!("LOOP {}", s - PRE_SLOTS + 1)
    }
}

// ---- The preload cache -----------------------------------------------------------------
//
// Parsed NAM files and IRs read at the host rate, by file (and its time,
// so a file replaced on disk is read again). The loaders read through it;
// the live thread fills it with every capture of the bank or set list and
// keeps only those (and whatever the rigs play now).

/// A cached file: its time on disk and what was read.
type Cached<T> = (Option<SystemTime>, Arc<T>);

struct Cache {
    nam: HashMap<String, Cached<niruaudio::engines::nam::model::NamFile>>,
    ir: HashMap<(String, u32), Cached<crate::irverb::IrData>>,
    wav: HashMap<(String, u32), Cached<Vec<f32>>>,
    /// What was used since the last trim (kept by it).
    used: std::collections::HashSet<String>,
}

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| {
        Mutex::new(Cache {
            nam: HashMap::new(),
            ir: HashMap::new(),
            wav: HashMap::new(),
            used: Default::default(),
        })
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
}

fn mtime(path: &str) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// A NAM file, parsed (once).
pub fn nam_file(path: &str) -> Result<Arc<niruaudio::engines::nam::model::NamFile>, String> {
    let t = mtime(path);
    {
        let mut c = cache();
        c.used.insert(path.to_string());
        if let Some((at, f)) = c.nam.get(path) {
            if *at == t {
                return Ok(f.clone());
            }
        }
    }
    let text = std::fs::read_to_string(path).map_err(|_| "cannot read model".to_string())?;
    let f = Arc::new(niruaudio::engines::nam::model::parse_file(&text)?);
    cache().nam.insert(path.to_string(), (t, f.clone()));
    Ok(f)
}

/// An IR read at `sr` (once).
pub fn ir_data(path: &str, sr: f32) -> Result<Arc<crate::irverb::IrData>, String> {
    let t = mtime(path);
    let key = (path.to_string(), sr.round() as u32);
    {
        let mut c = cache();
        c.used.insert(path.to_string());
        if let Some((at, d)) = c.ir.get(&key) {
            if *at == t {
                return Ok(d.clone());
            }
        }
    }
    let d = Arc::new(crate::irverb::IrData::read(path, sr)?);
    cache().ir.insert(key, (t, d.clone()));
    Ok(d)
}

/// A cab IR's first channel at `sr` (once).
pub fn wav_mono(path: &str, sr: f32) -> Result<Arc<Vec<f32>>, String> {
    let t = mtime(path);
    let key = (path.to_string(), sr.round() as u32);
    {
        let mut c = cache();
        c.used.insert(path.to_string());
        if let Some((at, d)) = c.wav.get(&key) {
            if *at == t {
                return Ok(d.clone());
            }
        }
    }
    use niruaudio::engines::nam::{resample, wav};
    let bytes = std::fs::read(path).map_err(|_| "cannot read IR".to_string())?;
    let w = wav::parse(&bytes)?;
    let c = w.channels.first().ok_or("empty IR")?;
    let d = Arc::new(resample::offline(c, w.sample_rate, sr.round() as u32));
    cache().wav.insert(key, (t, d.clone()));
    Ok(d)
}

/// The cache's size in bytes and how many files it holds.
pub fn cache_size() -> (usize, usize) {
    let c = cache();
    let nam: usize = c.nam.values().map(|(_, f)| f.weights.len() * 4).sum();
    let ir: usize =
        c.ir.values()
            .map(|(_, d)| d.chans.iter().map(|ch| ch.len() * 4).sum::<usize>())
            .sum();
    let wav: usize = c.wav.values().map(|(_, d)| d.len() * 4).sum();
    (nam + ir + wav, c.nam.len() + c.ir.len() + c.wav.len())
}

/// Keep only the files in `keep` and those used since the last trim.
fn trim_cache(keep: &std::collections::HashSet<String>) {
    let mut c = cache();
    let used = std::mem::take(&mut c.used);
    let ok = |p: &String| keep.contains(p) || used.contains(p);
    c.nam.retain(|p, _| ok(p));
    c.ir.retain(|(p, _), _| ok(p));
    c.wav.retain(|(p, _), _| ok(p));
}

/// Every capture and IR file a preset plays (resolved paths), and how
/// many it names that are missing.
pub fn preset_files(p: &Preset) -> (Vec<(String, crate::packs::CaptureKind)>, usize) {
    use crate::packs::{capture_path, CaptureKind};
    let get = |k: &str| p.string(k).unwrap_or("").to_string();
    let v = &p.values;
    let mut refs: Vec<(String, CaptureKind)> = Vec::new();
    let amp = |i: usize| v.get(i).copied().unwrap_or(0.0) as usize;
    let dual = v.get(DUAL).is_some_and(|d| *d > 0.5);
    if amp(AMP) == AMP_NAM || (dual && amp(AMP_B) == AMP_NAM) {
        refs.push((get(STRINGS[STR_PACK_NAM]), CaptureKind::Nam));
    }
    if amp(CAB) == CAB_USER || (dual && amp(CAB_B) == CAB_USER) {
        refs.push((get(STRINGS[STR_PACK_IR]), CaptureKind::Ir));
    }
    if v.len() == COUNT {
        for s in 0..SLOTS {
            match slot_kind(v, s) {
                Kind::NamPedal => refs.push((get(STRINGS[slot_nam(s)]), CaptureKind::Nam)),
                Kind::IrVerb => refs.push((get(STRINGS[slot_ir(s)]), CaptureKind::Ir)),
                _ => {}
            }
        }
        if v[REV_SPACE].max(0.0) as usize == REV_IR {
            refs.push((get(STRINGS[STR_REV_IR]), CaptureKind::Ir));
        }
    }
    let mut out = Vec::new();
    let mut missing = 0;
    for (r, k) in refs {
        if r.trim().is_empty() {
            continue;
        }
        match capture_path(&r, k) {
            Ok(path) => out.push((path.to_string_lossy().into_owned(), k)),
            Err(_) => missing += 1,
        }
    }
    (out, missing)
}

// ---- Banks, set lists and where the rig is ------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bank {
    pub name: String,
    /// Preset names in switch order ("" an empty switch).
    pub presets: Vec<String>,
    /// The B variant of each switch ("" none).
    pub b: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub name: String,
    /// One preset or several scenes, in order.
    pub scenes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setlist {
    pub name: String,
    /// The file name (without `.toml`) in `setlists/`.
    pub file: String,
    pub songs: Vec<Song>,
}

pub const BANKS_FILE: &str = "banks.toml";
pub const STATE_FILE: &str = "live.toml";
pub const SETLIST_DIR: &str = "setlists";

/// The user's banks.
pub fn parse_banks(text: &str) -> Vec<Bank> {
    let (doc, _) = conf::parse(text);
    doc.all("bank")
        .map(|t| Bank {
            name: t.text("name").unwrap_or_default(),
            presets: t.texts("presets"),
            b: t.texts("b"),
        })
        .collect()
}

pub fn write_banks(banks: &[Bank]) -> String {
    let mut doc = Doc::default();
    for b in banks {
        let mut t = Table::new("bank", true);
        t.set_text("name", &b.name);
        t.set_texts("presets", &b.presets);
        if b.b.iter().any(|s| !s.is_empty()) {
            t.set_texts("b", &b.b);
        }
        doc.push(t);
    }
    conf::write(
        &doc,
        "NIRURIG banks: presets by name in footswitch order (\"\" an empty\n\
         switch), b = the B variants. Without banks the whole library plays\n\
         in order.",
    )
}

pub fn parse_setlist(text: &str, file: &str) -> Setlist {
    let (doc, _) = conf::parse(text);
    Setlist {
        name: doc.top().text("name").unwrap_or_else(|| file.to_string()),
        file: file.to_string(),
        songs: doc
            .all("song")
            .map(|t| Song {
                name: t.text("name").unwrap_or_default(),
                scenes: t.texts("presets"),
            })
            .collect(),
    }
}

pub fn write_setlist(s: &Setlist) -> String {
    let mut doc = Doc::default();
    doc.top_mut().set_text("name", &s.name);
    for song in &s.songs {
        let mut t = Table::new("song", true);
        t.set_text("name", &song.name);
        t.set_texts("presets", &song.scenes);
        doc.push(t);
    }
    conf::write(
        &doc,
        "NIRURIG set list: songs in playing order, each one preset or\n\
         several scene presets (by name).",
    )
}

/// The set lists in `setlists/`, by name.
pub fn load_setlists() -> Vec<Setlist> {
    let Some(d) = conf::dir().map(|d| d.join(SETLIST_DIR)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = std::fs::read_dir(&d)
        .map(|r| {
            r.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "toml"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
        .iter()
        .filter_map(|p| {
            let stem = p.file_stem()?.to_string_lossy().into_owned();
            let text = std::fs::read_to_string(p).ok()?;
            Some(parse_setlist(&text, &stem))
        })
        .collect()
}

/// A file name for a set list called `name`.
pub fn setlist_file(name: &str) -> String {
    let s: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "setlist".into()
    } else {
        s
    }
}

/// Where the rig is and how it switches (`live.toml`).
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// "" banks, else the set list's file name.
    pub setlist: String,
    /// Presets per bank: 4, 5 or 10.
    pub size: usize,
    pub spill: bool,
    /// The switch crossfade, ms (10 to 30).
    pub xfade_ms: f32,
    /// Bank (or song) and switch (or scene).
    pub bank: usize,
    pub slot: usize,
    pub variant_b: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            setlist: String::new(),
            size: 5,
            spill: true,
            xfade_ms: 20.0,
            bank: 0,
            slot: 0,
            variant_b: false,
        }
    }
}

pub const SIZES: [usize; 3] = [4, 5, 10];

impl State {
    pub fn parse(text: &str) -> State {
        let (doc, _) = conf::parse(text);
        let t = doc.top();
        let d = State::default();
        let size = t.num("bank_size").map(|v| v as usize).unwrap_or(d.size);
        State {
            setlist: t.text("setlist").unwrap_or_default(),
            size: if SIZES.contains(&size) { size } else { d.size },
            spill: t.flag("spillover").unwrap_or(d.spill),
            xfade_ms: t
                .num("crossfade_ms")
                .map(|v| (v as f32).clamp(10.0, 30.0))
                .unwrap_or(d.xfade_ms),
            bank: t.num("bank").map(|v| v.max(0.0) as usize).unwrap_or(0),
            slot: t.num("switch").map(|v| v.max(0.0) as usize).unwrap_or(0),
            variant_b: t.flag("variant_b").unwrap_or(false),
        }
    }

    pub fn write(&self) -> String {
        let mut doc = Doc::default();
        let t = doc.top_mut();
        t.set_text("setlist", &self.setlist);
        t.set_num("bank_size", self.size as f64);
        t.set("spillover", conf::Val::Bool(self.spill));
        t.set_num("crossfade_ms", self.xfade_ms as f64);
        t.set_num("bank", self.bank as f64);
        t.set_num("switch", self.slot as f64);
        t.set("variant_b", conf::Val::Bool(self.variant_b));
        conf::write(
            &doc,
            "NIRURIG live state: the set list (\"\" for banks), bank size (4, 5 or\n\
             10), spillover, the switch crossfade (10 to 30 ms) and where the rig is.",
        )
    }
}

// ---- The preset library ----------------------------------------------------------------------

pub fn factory() -> &'static [Preset] {
    static P: OnceLock<Vec<Preset>> = OnceLock::new();
    P.get_or_init(|| {
        crate::FACTORY
            .iter()
            .map(|t| parse_preset(&PARAMS, t, true))
            .collect()
    })
}

/// Every preset by name: the factory ones, then the user folder (packs
/// included), in the browser's order.
#[derive(Default)]
pub struct Library {
    pub list: Vec<Preset>,
    at: Option<Instant>,
}

impl Library {
    pub fn load() -> Library {
        let mut list: Vec<Preset> = factory().to_vec();
        if let Some(d) = niruaudio::preset::user_dir("nirurig") {
            list.extend(niruaudio::preset::list_user(&PARAMS, &d));
        }
        Library {
            list,
            at: Some(Instant::now()),
        }
    }

    pub fn find(&self, name: &str) -> Option<&Preset> {
        self.list.iter().find(|p| p.name == name)
    }

    pub fn names(&self) -> Vec<String> {
        self.list.iter().map(|p| p.name.clone()).collect()
    }

    fn stale(&self, secs: u64) -> bool {
        self.at.is_none_or(|t| t.elapsed().as_secs() >= secs)
    }
}

// ---- Navigation --------------------------------------------------------------------------

/// The banks and set lists, where the rig is, and how to move.
#[derive(Clone, Debug, Default)]
pub struct Nav {
    pub state: State,
    /// The user's banks (empty: the library in order).
    pub banks: Vec<Bank>,
    pub setlists: Vec<Setlist>,
    /// The library's names (for the default banks).
    pub names: Vec<String>,
    /// A bank chosen with bank up or down, not yet played.
    pub pending: Option<usize>,
}

/// What a command makes the rig play.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub bank: usize,
    pub slot: usize,
    pub preset: String,
}

impl Nav {
    pub fn setlist(&self) -> Option<&Setlist> {
        if self.state.setlist.is_empty() {
            return None;
        }
        self.setlists.iter().find(|s| s.file == self.state.setlist)
    }

    /// The banks as played: the user's, or the library in chunks.
    pub fn bank_list(&self) -> Vec<Bank> {
        if !self.banks.is_empty() {
            return self.banks.clone();
        }
        let size = self.state.size.max(1);
        self.names
            .chunks(size)
            .enumerate()
            .map(|(i, c)| Bank {
                name: format!("BANK {}", i + 1),
                presets: c.to_vec(),
                b: Vec::new(),
            })
            .collect()
    }

    /// How many banks (or songs).
    pub fn pages(&self) -> usize {
        match self.setlist() {
            Some(s) => s.songs.len(),
            None => self.bank_list().len(),
        }
    }

    /// The presets on page `b` (a bank's switches or a song's scenes) and
    /// its name.
    pub fn page(&self, b: usize) -> (String, Vec<String>, Vec<String>) {
        match self.setlist() {
            Some(s) => s
                .songs
                .get(b)
                .map(|song| (song.name.clone(), song.scenes.clone(), Vec::new()))
                .unwrap_or_default(),
            None => {
                let banks = self.bank_list();
                let size = self.state.size;
                banks
                    .get(b)
                    .map(|bk| {
                        let mut p = bk.presets.clone();
                        p.resize(size.max(p.len().min(size)), String::new());
                        p.truncate(size);
                        let mut v = bk.b.clone();
                        v.resize(size, String::new());
                        (bk.name.clone(), p, v)
                    })
                    .unwrap_or_default()
            }
        }
    }

    /// The preset at page `b`, switch `s` (the B variant when asked and
    /// there is one).
    pub fn at(&self, b: usize, s: usize, variant_b: bool) -> Option<String> {
        let (_, p, v) = self.page(b);
        if variant_b {
            if let Some(n) = v.get(s).filter(|n| !n.is_empty()) {
                return Some(n.clone());
            }
        }
        p.get(s).filter(|n| !n.is_empty()).cloned()
    }

    fn go(&mut self, b: usize, s: usize, variant_b: bool) -> Option<Pick> {
        let preset = self.at(b, s, variant_b)?;
        self.state.bank = b;
        self.state.slot = s;
        self.state.variant_b = variant_b && self.at(b, s, true) != self.at(b, s, false);
        self.pending = None;
        Some(Pick {
            bank: b,
            slot: s,
            preset,
        })
    }

    /// The bank the switches pick from now (a pending one, or the one
    /// playing).
    fn shown(&self) -> usize {
        self.pending.unwrap_or(self.state.bank)
    }

    /// Move for a command: the preset to play, if any.
    pub fn apply(&mut self, cmd: Cmd, pc_mode: midi::PcMode) -> Option<Pick> {
        let pages = self.pages();
        if pages == 0 {
            return None;
        }
        let set = self.setlist().is_some();
        let size = self.state.size.max(1);
        let (b, s) = (self.state.bank.min(pages - 1), self.state.slot);
        let len = |nav: &Nav, b: usize| nav.page(b).1.len();
        match cmd {
            Cmd::Program(n) => {
                let n = n as usize;
                match (pc_mode, set) {
                    (midi::PcMode::Absolute, false) => {
                        let (bb, ss) = (n / size, n % size);
                        (bb < pages).then_some(())?;
                        self.go(bb, ss, false)
                    }
                    (midi::PcMode::Absolute, true) => {
                        (n < pages).then_some(())?;
                        self.go(n, 0, false)
                    }
                    (midi::PcMode::Bank, _) => {
                        let b = self.shown().min(pages - 1);
                        self.go(b, n % size, false)
                    }
                }
            }
            Cmd::Pick(k) => {
                let b = self.shown().min(pages - 1);
                self.go(b, k as usize, false)
            }
            Cmd::Goto(bb, ss) => self.go(bb as usize, ss as usize, false),
            Cmd::Next | Cmd::Prev => {
                // Through every switch (or scene) of every page, skipping
                // empty ones.
                let fwd = cmd == Cmd::Next;
                let (mut bb, mut ss) = (b, s as i64);
                for _ in 0..pages * size.max(16) + 1 {
                    ss += if fwd { 1 } else { -1 };
                    if ss >= len(self, bb) as i64 {
                        bb = (bb + 1) % pages;
                        ss = 0;
                    } else if ss < 0 {
                        bb = (bb + pages - 1) % pages;
                        ss = len(self, bb) as i64 - 1;
                    }
                    if ss >= 0 && self.at(bb, ss as usize, false).is_some() {
                        return self.go(bb, ss as usize, false);
                    }
                }
                None
            }
            Cmd::SongNext | Cmd::SongPrev if set => {
                let bb = if cmd == Cmd::SongNext {
                    (b + 1).min(pages - 1)
                } else {
                    b.saturating_sub(1)
                };
                self.go(bb, 0, false)
            }
            Cmd::SongNext | Cmd::SongPrev => None,
            Cmd::BankUp | Cmd::BankDown => {
                if set {
                    // In a set list the bank keys step songs.
                    return self.apply(
                        if cmd == Cmd::BankUp {
                            Cmd::SongNext
                        } else {
                            Cmd::SongPrev
                        },
                        pc_mode,
                    );
                }
                let cur = self.shown();
                let nb = if cmd == Cmd::BankUp {
                    (cur + 1) % pages
                } else {
                    (cur + pages - 1) % pages
                };
                self.pending = (nb != self.state.bank).then_some(nb);
                None
            }
            Cmd::VarA => self.go(b, s, false),
            Cmd::VarB => self.go(b, s, true),
            Cmd::VarToggle => {
                let want = !self.state.variant_b;
                self.go(b, s, want)
            }
        }
    }

    /// The next song's name in a set list.
    pub fn next_song(&self) -> Option<String> {
        let s = self.setlist()?;
        s.songs.get(self.state.bank + 1).map(|x| x.name.clone())
    }

    /// Every preset the banks (or the set list) can play now: the shown
    /// page first, then its neighbours, then the rest (the preload order).
    pub fn wanted(&self) -> Vec<String> {
        let pages = self.pages();
        let mut out: Vec<String> = Vec::new();
        let mut add = |v: Vec<String>| {
            for n in v {
                if !n.is_empty() && !out.contains(&n) {
                    out.push(n);
                }
            }
        };
        if pages == 0 {
            return out;
        }
        let b = self.shown().min(pages - 1);
        let order: Vec<usize> = if self.setlist().is_some() {
            (0..pages).collect()
        } else {
            // The library can be long: the shown bank and its neighbours.
            let mut v = vec![b, (b + 1) % pages, (b + pages - 1) % pages];
            v.dedup();
            v
        };
        let first = b;
        let (_, p, v) = self.page(first);
        add(p);
        add(v);
        for bb in order {
            let (_, p, v) = self.page(bb);
            add(p);
            add(v);
        }
        out
    }
}

// ---- The control shared by the audio thread, the live thread and the editor ---------------

/// A lock-free ring of commands from the audio thread.
pub struct Ring {
    buf: [AtomicU32; 128],
    head: AtomicU32,
    tail: AtomicU32,
}

impl Default for Ring {
    fn default() -> Ring {
        Ring {
            buf: std::array::from_fn(|_| AtomicU32::new(0)),
            head: AtomicU32::new(0),
            tail: AtomicU32::new(0),
        }
    }
}

impl Ring {
    /// Audio thread (one producer): false when full.
    pub fn push(&self, v: u32) -> bool {
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        if h.wrapping_sub(t) >= 128 {
            return false;
        }
        self.buf[(h % 128) as usize].store(v, Ordering::Relaxed);
        self.head.store(h.wrapping_add(1), Ordering::Release);
        true
    }

    /// Live thread (one consumer).
    pub fn pop(&self) -> Option<u32> {
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        if t == h {
            return None;
        }
        let v = self.buf[(t % 128) as usize].load(Ordering::Relaxed);
        self.tail.store(t.wrapping_add(1), Ordering::Release);
        Some(v)
    }
}

/// What the stage view and the LIVE page show (made by the live thread).
#[derive(Clone, Debug, Default)]
pub struct View {
    pub mode: String,
    pub page_name: String,
    pub page: usize,
    pub pages: usize,
    pub slots: Vec<String>,
    pub b: Vec<String>,
    pub next_song: Option<String>,
    pub preset: String,
    pub size: usize,
    pub spill: bool,
    pub xfade_ms: f32,
}

/// A learn waiting for its controller: the target and the preset it is
/// for ("" every preset).
#[derive(Clone, Debug, PartialEq)]
pub struct Learn {
    pub target: Target,
    pub preset: String,
}

pub struct Ctl {
    pub host: Arc<Shared>,
    /// Where the spare rig is made ready (its loader reads this).
    pub stage: Arc<Shared>,
    pub sr: f32,
    pub ring: Ring,
    ui_cmds: Mutex<VecDeque<Cmd>>,
    /// The mappings in force for the audio thread, and their generation.
    pub rt: Mutex<Rt>,
    pub rt_gen: AtomicU64,
    pub learning: AtomicBool,
    pub learn: Mutex<Option<Learn>>,
    /// A learned controller from the audio thread: kind << 16 | number
    /// << 8 | channel, with bit 31 set.
    pub learned: AtomicU32,
    /// The spare rig, made ready, for the audio thread to take.
    pub incoming: Mutex<Option<Box<Engine>>>,
    pub incoming_ready: AtomicBool,
    /// The old rig back from the audio thread once its tails are done.
    pub returned: Mutex<Option<Box<Engine>>>,
    pub returned_ready: AtomicBool,
    /// The active rig plays the values it had (a preset is being put in
    /// place for the next rig).
    pub hold: AtomicBool,
    /// Bumped by the audio thread when it took the new rig.
    pub swaps: AtomicU64,
    /// End the spill now (a new switch needs the old rig).
    pub cut_spill: AtomicBool,
    pub spill: AtomicBool,
    pub xfade: AtomicU32,
    /// The live thread works (false: an instance without threads, the
    /// commands run at once on the running rig).
    pub threaded: bool,
    /// Something live happened (a command, the stage view, the app): the
    /// spare rig and the preload are made.
    pub armed: AtomicBool,
    /// The second rig was made (once, on the live thread).
    spare_made: AtomicBool,
    pub settings: Mutex<Settings>,
    pub nav: Mutex<Nav>,
    pub view: Mutex<View>,
    quit: AtomicBool,
}

static REG: Mutex<Vec<(usize, Weak<Ctl>)>> = Mutex::new(Vec::new());

/// The live control of the instance whose shared state is `shared`.
pub fn ctl(shared: &Shared) -> Option<Arc<Ctl>> {
    let key = shared as *const Shared as usize;
    let mut r = REG.lock().unwrap_or_else(|e| e.into_inner());
    r.retain(|(_, w)| w.strong_count() > 0);
    r.iter()
        .find(|(k, _)| *k == key)
        .and_then(|(_, w)| w.upgrade())
}

impl Ctl {
    pub fn new(host: Arc<Shared>, sr: f32, threaded: bool) -> Arc<Ctl> {
        let stage = niruaudio::plugin::new_shared::<crate::NiruRig>();
        let settings = Settings::load();
        let mut nav = Nav {
            state: conf::read(STATE_FILE)
                .map(|t| State::parse(&t))
                .unwrap_or_default(),
            banks: conf::read(BANKS_FILE)
                .map(|t| parse_banks(&t))
                .unwrap_or_default(),
            setlists: load_setlists(),
            names: Vec::new(),
            pending: None,
        };
        nav.names = factory().iter().map(|p| p.name.clone()).collect();
        let rt = Rt::build(&settings, &host.preset_name());
        let st = nav.state.clone();
        let c = Arc::new(Ctl {
            host: host.clone(),
            stage,
            sr,
            ring: Ring::default(),
            ui_cmds: Mutex::new(VecDeque::new()),
            rt: Mutex::new(rt),
            rt_gen: AtomicU64::new(1),
            learning: AtomicBool::new(false),
            learn: Mutex::new(None),
            learned: AtomicU32::new(0),
            incoming: Mutex::new(None),
            incoming_ready: AtomicBool::new(false),
            returned: Mutex::new(None),
            returned_ready: AtomicBool::new(false),
            hold: AtomicBool::new(false),
            swaps: AtomicU64::new(0),
            cut_spill: AtomicBool::new(false),
            spill: AtomicBool::new(st.spill),
            xfade: AtomicU32::new(((st.xfade_ms * 0.001 * sr) as u32).max(1)),
            threaded,
            armed: AtomicBool::new(false),
            spare_made: AtomicBool::new(false),
            settings: Mutex::new(settings),
            nav: Mutex::new(nav),
            view: Mutex::new(View::default()),
            quit: AtomicBool::new(false),
        });
        host.scope[sc(L_VOL)].set(1.0);
        host.scope[sc(L_SLOT)].set(-1.0);
        host.scope[sc(L_PENDING)].set(-1.0);
        c.refresh_view();
        let mut r = REG.lock().unwrap_or_else(|e| e.into_inner());
        r.retain(|(_, w)| w.strong_count() > 0);
        r.push((Arc::as_ptr(&host) as usize, Arc::downgrade(&c)));
        c
    }

    pub fn settings(&self) -> std::sync::MutexGuard<'_, Settings> {
        self.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn nav(&self) -> std::sync::MutexGuard<'_, Nav> {
        self.nav.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn view(&self) -> View {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// A command from the editor (the stage view, the LIVE page, the
    /// browser's banks).
    pub fn request(self: &Arc<Self>, cmd: Cmd) {
        self.armed.store(true, Ordering::Release);
        if self.threaded {
            self.ui_cmds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(cmd);
        } else {
            // No live thread: play it on the running rig at once.
            let pick = {
                let mode = self.settings().pc_mode;
                self.nav().apply(cmd, mode)
            };
            if let Some(p) = pick {
                let lib = Library::load();
                if let Some(pr) = lib.find(&p.preset) {
                    apply_preset(&self.host, pr, true);
                }
            }
            self.after_move();
        }
    }

    /// The mappings changed (or the preset): a new copy for the audio
    /// thread.
    pub fn publish(&self) {
        let rt = Rt::build(&self.settings(), &self.host.preset_name());
        let mask = (0..8u8)
            .filter(|k| rt.uses_cc(70 + k))
            .fold(0u32, |m, k| m | 1 << k);
        self.host.scope[sc(L_HW)].set(mask as f32);
        *self.rt.lock().unwrap_or_else(|e| e.into_inner()) = rt;
        self.rt_gen.fetch_add(1, Ordering::Release);
        bump(&self.host);
    }

    /// Wait for a controller for `target` (in the scope of `preset`).
    pub fn start_learn(&self, target: Target, preset: &str) {
        *self.learn.lock().unwrap_or_else(|e| e.into_inner()) = Some(Learn {
            target,
            preset: preset.into(),
        });
        self.learned.store(0, Ordering::Release);
        self.learning.store(true, Ordering::Release);
        self.host.scope[sc(L_LEARN)].set(1.0);
        bump(&self.host);
    }

    pub fn cancel_learn(&self) {
        self.learning.store(false, Ordering::Release);
        *self.learn.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.host.scope[sc(L_LEARN)].set(0.0);
        bump(&self.host);
    }

    pub fn learning_target(&self) -> Option<Learn> {
        self.learn.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Finish a learn the audio thread reported (editor or live thread).
    pub fn take_learned(&self) -> bool {
        let w = self.learned.swap(0, Ordering::AcqRel);
        if w & 1 << 31 == 0 {
            return false;
        }
        let num = (w >> 8 & 0x7f) as u8;
        let ch = (w & 0xff) as u8;
        let src = if w >> 16 & 0x7f == 1 {
            Src::Note(num)
        } else {
            Src::Cc(num)
        };
        let Some(l) = self.learn.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return false;
        };
        {
            let mut s = self.settings();
            s.learn(src, ch, l.target, &l.preset);
            if let Err(e) = s.save() {
                if conf::dir().is_some() {
                    self.host.set_status(&format!("MIDI: cannot save ({e})"));
                }
            }
        }
        self.host.scope[sc(L_LEARN)].set(0.0);
        self.host
            .set_status(&format!("MIDI: {} moves {}", src.label(), l.target.label()));
        self.publish();
        true
    }

    /// Change the settings (and save them).
    pub fn edit_settings(&self, f: impl FnOnce(&mut Settings)) {
        {
            let mut s = self.settings();
            f(&mut s);
            let _ = s.save();
        }
        self.publish();
    }

    /// Change where the rig is or how it switches (and save it).
    pub fn edit_nav(&self, f: impl FnOnce(&mut Nav)) {
        {
            let mut n = self.nav();
            f(&mut n);
            let _ = conf::save(STATE_FILE, &n.state.write());
            self.spill.store(n.state.spill, Ordering::Release);
            self.xfade.store(
                ((n.state.xfade_ms * 0.001 * self.sr) as u32).max(1),
                Ordering::Release,
            );
        }
        self.after_move();
    }

    /// Save the banks (after the editor changed them).
    pub fn save_banks(&self) {
        let text = write_banks(&self.nav().banks);
        let _ = conf::save(BANKS_FILE, &text);
        self.after_move();
    }

    pub fn save_setlist(&self, s: &Setlist) {
        let _ = conf::save(&format!("{SETLIST_DIR}/{}.toml", s.file), &write_setlist(s));
        let mut n = self.nav();
        match n.setlists.iter_mut().find(|x| x.file == s.file) {
            Some(x) => *x = s.clone(),
            None => n.setlists.push(s.clone()),
        }
        drop(n);
        self.after_move();
    }

    pub fn delete_setlist(&self, file: &str) {
        if let Some(d) = conf::dir() {
            let _ = std::fs::remove_file(d.join(SETLIST_DIR).join(format!("{file}.toml")));
        }
        self.edit_nav(|n| {
            n.setlists.retain(|s| s.file != file);
            if n.state.setlist == file {
                n.state.setlist.clear();
            }
        });
    }

    /// The position, the shown page and the preload list moved.
    fn after_move(&self) {
        let n = self.nav();
        let h = &self.host;
        h.scope[sc(L_BANK)].set(n.state.bank as f32);
        h.scope[sc(L_PENDING)].set(n.pending.map(|p| p as f32).unwrap_or(-1.0));
        h.scope[sc(L_MODE)].set(if n.setlist().is_some() { 1.0 } else { 0.0 });
        h.scope[sc(L_VARIANT)].set(if n.state.variant_b { 1.0 } else { 0.0 });
        drop(n);
        self.refresh_view();
        let _ = conf::save(STATE_FILE, &self.nav().state.write());
    }

    pub fn refresh_view(&self) {
        let n = self.nav();
        let page = n.pending.unwrap_or(n.state.bank);
        let (page_name, slots, b) = n.page(page);
        let cur = self.host.preset_name();
        let lit = if n.pending.is_none()
            && n.at(n.state.bank, n.state.slot, n.state.variant_b)
                .as_deref()
                == Some(cur.as_str())
        {
            n.state.slot as f32
        } else {
            -1.0
        };
        self.host.scope[sc(L_SLOT)].set(lit);
        let v = View {
            mode: n
                .setlist()
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "BANKS".into()),
            page_name,
            page,
            pages: n.pages(),
            slots,
            b,
            next_song: n.next_song(),
            preset: cur,
            size: n.state.size,
            spill: n.state.spill,
            xfade_ms: n.state.xfade_ms,
        };
        drop(n);
        *self.view.lock().unwrap_or_else(|e| e.into_inner()) = v;
        bump(&self.host);
    }

    fn take_ui(&self) -> Option<Cmd> {
        self.ui_cmds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
    }
}

impl Drop for Ctl {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

/// Put preset `p` in place on `shared` (values and its text slots).
pub fn apply_preset(shared: &Shared, p: &Preset, notify_host: bool) {
    shared.apply(&p.values, &p.name, notify_host);
    for &slot in PRESET_STRINGS {
        shared.set_string(slot, p.string(STRINGS[slot]).unwrap_or(""));
    }
}

// ---- The live thread ------------------------------------------------------------------------

/// The audio thread's view of a learned controller (see `Ctl::learned`).
pub fn learned_word(src: Src, ch: u8) -> u32 {
    let (k, n) = match src {
        Src::Cc(n) => (0u32, n),
        Src::Note(n) => (1, n),
    };
    1 << 31 | k << 16 | (n as u32) << 8 | ch as u32
}

/// The rigs as the live thread sees them: the spare (if it holds it) and
/// the mailboxes of the one playing.
struct Rigs {
    spare: Option<Box<Engine>>,
    active_mail: Arc<Mail>,
    /// A rig handed over, not yet taken: its mailboxes, the swap count
    /// before, and when the switch was asked for.
    pending: Option<(Arc<Mail>, u64, Instant)>,
}

/// The audio thread took the rig handed over: the new one's loader reads
/// the host from now on, the old one's the stage (it is frozen while it
/// rings out). Returns how long the switch took.
fn finish_pending(ctl: &Ctl, rigs: &mut Rigs) -> Option<Duration> {
    let (_, swaps, _) = rigs.pending.as_ref()?;
    if ctl.swaps.load(Ordering::Acquire) == *swaps {
        return None;
    }
    let (mail, _, t0) = rigs.pending.take()?;
    mail.set_source(ctl.host.clone());
    rigs.active_mail.set_source(ctl.stage.clone());
    rigs.active_mail = mail;
    let d = t0.elapsed();
    ctl.host.scope[sc(L_SWITCH_MS)].set(d.as_secs_f32() * 1000.0);
    bump(&ctl.host);
    Some(d)
}

/// Make the spare rig play `p` and hand it to the audio thread. Returns
/// how long it took.
fn switch_to(ctl: &Arc<Ctl>, rigs: &mut Rigs, p: &Preset) -> Option<Duration> {
    let t0 = Instant::now();
    finish_pending(ctl, rigs);
    // The spare: back from the audio thread (cutting a spill short), or
    // still waiting unused in the incoming slot (the audio thread did not
    // run: it is made ready again for this preset).
    if rigs.spare.is_none() && ctl.incoming_ready.load(Ordering::Acquire) {
        if let Some(e) = ctl
            .incoming
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            ctl.incoming_ready.store(false, Ordering::Release);
            rigs.spare = Some(e);
            rigs.pending = None;
        }
    }
    if rigs.spare.is_none() {
        ctl.cut_spill.store(true, Ordering::Release);
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until && rigs.spare.is_none() {
            take_returned(ctl, rigs);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let mut e = rigs.spare.take()?;
    ctl.cut_spill.store(false, Ordering::Release);
    let mail = e.mailboxes();
    e.reset();
    e.set_shared(ctl.stage.clone());
    mail.set_source(ctl.stage.clone());
    apply_preset(&ctl.stage, p, false);
    mail.frozen.store(false, Ordering::Release);
    // Settle: silence through it until the loader has caught up and every
    // delivery and fade is done.
    let p0 = mail.passes.load(Ordering::Acquire);
    let until = Instant::now() + Duration::from_secs(3);
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let values = ctl.stage.snapshot();
    let ctx = Context {
        transport: Transport::default(),
        shared: &ctl.stage,
        sample_rate: ctl.sr,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    loop {
        l.fill(0.0);
        r.fill(0.0);
        e.process(&values, &ctx, &mut l, &mut r);
        let caught_up = mail.passes.load(Ordering::Acquire) >= p0 + 2;
        if caught_up && e.settled() || Instant::now() > until {
            break;
        }
        std::thread::sleep(Duration::from_micros(500));
    }
    // A few blocks more so the last fades (an IR's 80 ms) are through.
    for _ in 0..((0.1 * ctl.sr) as usize / 256 + 1) {
        l.fill(0.0);
        r.fill(0.0);
        e.process(&values, &ctx, &mut l, &mut r);
    }
    // The playing rig keeps what it has while the host gets the preset.
    rigs.active_mail.frozen.store(true, Ordering::Release);
    ctl.hold.store(true, Ordering::Release);
    apply_preset(&ctl.host, p, true);
    let swaps = ctl.swaps.load(Ordering::Acquire);
    *ctl.incoming.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
    ctl.incoming_ready.store(true, Ordering::Release);
    rigs.pending = Some((mail, swaps, t0));
    // The audio thread takes it at its next block (or, if it is not
    // running now, whenever it runs again).
    let until = Instant::now() + Duration::from_millis(500);
    let mut took = None;
    while took.is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_micros(200));
        took = finish_pending(ctl, rigs);
    }
    // Messages from the loader while making it ready ("capture missing").
    let st = ctl
        .stage
        .status
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if !st.is_empty() {
        ctl.host.set_status(&st);
        ctl.stage.set_status("");
    }
    took
}

fn take_returned(ctl: &Ctl, rigs: &mut Rigs) {
    if rigs.spare.is_none() && ctl.returned_ready.load(Ordering::Acquire) {
        if let Some(e) = ctl
            .returned
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            ctl.returned_ready.store(false, Ordering::Release);
            rigs.spare = Some(e);
        }
    }
}

/// Start the live thread of an instance (`active_mail`: the mailboxes of
/// the rig the audio thread plays now).
pub fn spawn(ctl: Arc<Ctl>, active_mail: Arc<Mail>) {
    let weak = Arc::downgrade(&ctl);
    drop(ctl);
    let run = move || {
        let mut rigs = Rigs {
            spare: None,
            active_mail,
            pending: None,
        };
        let mut lib = Library::default();
        let mut last_preset = String::new();
        let mut preloaded: Vec<String> = Vec::new();
        let mut stamps: (Option<SystemTime>, Option<SystemTime>) = (None, None);
        let mut tick = 0u32;
        loop {
            let Some(ctl) = weak.upgrade() else { break };
            if ctl.quit.load(Ordering::Acquire) {
                break;
            }
            tick = tick.wrapping_add(1);
            take_returned(&ctl, &mut rigs);
            finish_pending(&ctl, &mut rigs);
            ctl.take_learned();
            let armed = ctl.armed.load(Ordering::Acquire);
            // Commands: the audio thread's (MIDI), then the editor's.
            let mut cmds: Vec<Cmd> = Vec::new();
            while let Some(v) = ctl.ring.pop() {
                if let Some(c) = Cmd::decode(v) {
                    cmds.push(c);
                }
            }
            while let Some(c) = ctl.take_ui() {
                cmds.push(c);
            }
            if !cmds.is_empty() && !armed {
                ctl.armed.store(true, Ordering::Release);
            }
            if armed || !cmds.is_empty() {
                if lib.list.is_empty() || lib.stale(10) {
                    lib = Library::load();
                    let names = lib.names();
                    ctl.nav().names = names;
                    ctl.refresh_view();
                }
                if !ctl.spare_made.swap(true, Ordering::AcqRel) {
                    rigs.spare = Some(Box::new(Engine::new(ctl.sr, ctl.stage.clone(), true)));
                }
            }
            // Only the last of a burst of picks plays (a foot that
            // skipped through the bank).
            let mode = ctl.settings().pc_mode;
            let mut pick = None;
            for c in cmds {
                if let Some(p) = ctl.nav().apply(c, mode) {
                    pick = Some(p);
                }
                ctl.after_move();
            }
            if let Some(p) = pick {
                let pr = lib.find(&p.preset).cloned().or_else(|| {
                    lib = Library::load();
                    lib.find(&p.preset).cloned()
                });
                match pr {
                    Some(pr) => {
                        switch_to(&ctl, &mut rigs, &pr);
                    }
                    None => ctl
                        .host
                        .set_status(&format!("LIVE: no preset called {}", p.preset)),
                }
                ctl.refresh_view();
            }
            // The preset changed (here, in the browser or by automation):
            // its own mappings.
            let name = ctl.host.preset_name();
            if name != last_preset {
                last_preset = name;
                ctl.publish();
                ctl.refresh_view();
            }
            // The files changed on disk (another instance, a hand edit).
            if tick % 50 == 0 {
                let now = (conf::stamp(midi::FILE), conf::stamp(BANKS_FILE));
                if now != stamps {
                    if stamps != (None, None) || now != (None, None) {
                        *ctl.settings() = Settings::load();
                        ctl.nav().banks = conf::read(BANKS_FILE)
                            .map(|t| parse_banks(&t))
                            .unwrap_or_default();
                        ctl.publish();
                        ctl.refresh_view();
                    }
                    stamps = now;
                }
            }
            // Preload what the banks or the set list can play.
            if armed && tick % 10 == 0 {
                let want = ctl.nav().wanted();
                if want != preloaded {
                    preload(&ctl, &lib, &want);
                    preloaded = want;
                }
            }
            drop(ctl);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let _ = std::thread::Builder::new()
        .name("nirurig-live".into())
        .spawn(run);
}

/// Read every capture and IR of `want` into the cache, drop the rest.
fn preload(ctl: &Ctl, lib: &Library, want: &[String]) {
    let mut keep = std::collections::HashSet::new();
    let mut n = 0;
    let mut have = 0;
    for name in want {
        let Some(p) = lib.find(name) else { continue };
        n += 1;
        let (files, missing) = preset_files(p);
        let mut ok = missing == 0;
        for (path, kind) in files {
            keep.insert(path.clone());
            let r = match kind {
                crate::packs::CaptureKind::Nam => nam_file(&path).map(|_| ()),
                crate::packs::CaptureKind::Ir => ir_data(&path, ctl.sr)
                    .map(|_| ())
                    .and_then(|_| wav_mono(&path, ctl.sr).map(|_| ())),
            };
            ok &= r.is_ok();
        }
        have += ok as usize;
    }
    // What the rigs play now stays too.
    if let Some(p) = lib.find(&ctl.host.preset_name()) {
        for (path, _) in preset_files(p).0 {
            keep.insert(path);
        }
    }
    trim_cache(&keep);
    let (bytes, _) = cache_size();
    let h = &ctl.host;
    h.scope[sc(L_PRE_N)].set(have as f32);
    h.scope[sc(L_PRE_WANT)].set(n as f32);
    h.scope[sc(L_PRE_MB)].set(bytes as f32 / 1_048_576.0);
    bump(h);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nav(size: usize, n: usize) -> Nav {
        Nav {
            state: State {
                size,
                ..State::default()
            },
            names: (0..n).map(|i| format!("P{i}")).collect(),
            ..Nav::default()
        }
    }

    #[test]
    fn program_change_picks_across_banks_or_in_the_bank() {
        let mut n = nav(10, 100);
        let p = n.apply(Cmd::Program(23), midi::PcMode::Absolute).unwrap();
        assert_eq!((p.bank, p.slot, p.preset.as_str()), (2, 3, "P23"));
        // Bank mode: the switch in the bank shown.
        let p = n.apply(Cmd::Program(7), midi::PcMode::Bank).unwrap();
        assert_eq!((p.bank, p.slot, p.preset.as_str()), (2, 7, "P27"));
        let p = n.apply(Cmd::Program(13), midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "P23");
        // Past the last bank: nothing.
        assert!(n.apply(Cmd::Program(140), midi::PcMode::Absolute).is_none());
    }

    #[test]
    fn bank_up_waits_for_a_switch_and_next_steps_over_banks() {
        let mut n = nav(5, 12);
        n.apply(Cmd::Pick(4), midi::PcMode::Bank).unwrap();
        assert!(n.apply(Cmd::BankUp, midi::PcMode::Bank).is_none());
        assert_eq!(n.pending, Some(1));
        let p = n.apply(Cmd::Pick(1), midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "P6");
        assert_eq!(n.pending, None);
        // Bank 3 has only P10, P11: next from P11 wraps to P0.
        n.apply(Cmd::Goto(2, 1), midi::PcMode::Bank).unwrap();
        let p = n.apply(Cmd::Next, midi::PcMode::Bank).unwrap();
        assert_eq!((p.bank, p.preset.as_str()), (0, "P0"));
        let p = n.apply(Cmd::Prev, midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "P11");
        // Bank down from the first wraps to the last.
        n.apply(Cmd::Goto(0, 0), midi::PcMode::Bank).unwrap();
        n.apply(Cmd::BankDown, midi::PcMode::Bank);
        assert_eq!(n.pending, Some(2));
    }

    #[test]
    fn user_banks_and_variants() {
        let mut n = nav(5, 10);
        n.banks = parse_banks(&write_banks(&[Bank {
            name: "GIG".into(),
            presets: vec!["Metal Z".into(), "".into(), "Void".into()],
            b: vec!["Metal Mess".into()],
        }]));
        assert_eq!(n.pages(), 1);
        let p = n.apply(Cmd::Pick(0), midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "Metal Z");
        assert!(
            n.apply(Cmd::Pick(1), midi::PcMode::Bank).is_none(),
            "empty switch"
        );
        let p = n.apply(Cmd::VarToggle, midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "Metal Mess");
        assert!(n.state.variant_b);
        let p = n.apply(Cmd::VarToggle, midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "Metal Z");
        // No B on switch 3: B plays A.
        n.apply(Cmd::Pick(2), midi::PcMode::Bank).unwrap();
        assert_eq!(
            n.apply(Cmd::VarB, midi::PcMode::Bank).unwrap().preset,
            "Void"
        );
        assert!(!n.state.variant_b);
    }

    #[test]
    fn setlists_step_songs_and_scenes() {
        let s = parse_setlist(
            &write_setlist(&Setlist {
                name: "Spring tour".into(),
                file: "spring-tour".into(),
                songs: vec![
                    Song {
                        name: "Opener".into(),
                        scenes: vec!["Metal Z".into(), "Fields Clean".into()],
                    },
                    Song {
                        name: "Ballad".into(),
                        scenes: vec!["Fields Ambient".into()],
                    },
                ],
            }),
            "spring-tour",
        );
        assert_eq!(s.name, "Spring tour");
        let mut n = nav(5, 3);
        n.setlists = vec![s];
        n.state.setlist = "spring-tour".into();
        let p = n.apply(Cmd::Program(1), midi::PcMode::Absolute).unwrap();
        assert_eq!(p.preset, "Fields Ambient", "program n is song n");
        let p = n.apply(Cmd::SongPrev, midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "Metal Z");
        assert_eq!(n.next_song().as_deref(), Some("Ballad"));
        let p = n.apply(Cmd::Pick(1), midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "Fields Clean", "a switch picks a scene");
        let p = n.apply(Cmd::Next, midi::PcMode::Bank).unwrap();
        assert_eq!(
            p.preset, "Fields Ambient",
            "next crosses into the next song"
        );
        let p = n.apply(Cmd::BankDown, midi::PcMode::Bank).unwrap();
        assert_eq!(p.preset, "Metal Z", "bank keys step songs");
        assert_eq!(
            n.wanted(),
            vec!["Metal Z", "Fields Clean", "Fields Ambient"]
        );
    }

    #[test]
    fn state_round_trip_and_limits() {
        let s = State {
            setlist: "x".into(),
            size: 10,
            spill: false,
            xfade_ms: 25.0,
            bank: 3,
            slot: 4,
            variant_b: true,
        };
        assert_eq!(State::parse(&s.write()), s);
        let bad = State::parse("bank_size = 7\ncrossfade_ms = 100\n");
        assert_eq!(bad.size, 5);
        assert_eq!(bad.xfade_ms, 30.0);
    }

    #[test]
    fn the_ring_keeps_order_and_refuses_when_full() {
        let r = Ring::default();
        for i in 0..128 {
            assert!(r.push(i));
        }
        assert!(!r.push(999));
        for i in 0..128 {
            assert_eq!(r.pop(), Some(i));
        }
        assert_eq!(r.pop(), None);
    }
}

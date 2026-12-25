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
use niruaudio::engines::space::Convolver;
use niruaudio::preset::{self, Preset};
use niruaudio::shared::Shared;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct PatchData {
    pub name: String,
    pub values: Vec<f32>,
    /// Scenes and MIDI learn, when the patch has them.
    pub data: Option<Vec<u32>>,
    pub samples: [Option<Arc<SampleData>>; CHANNELS],
    pub paths: [String; CHANNELS],
    /// The patch's own impulse response for Space (User IR), or "".
    pub ir: String,
    /// PULSE's voice samples (mono) and their files.
    pub pulse_samples: [Option<Arc<SampleData>>; PULSE_VOICES],
    pub pulse_paths: [String; PULSE_VOICES],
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
    /// A new sample per PULSE voice (`Some(None)`: the synthesized sound).
    pub pulse_samples: [Option<Option<Arc<SampleData>>>; PULSE_VOICES],
    /// Banks the audio thread let go of, dropped by the loader.
    pub trash: Vec<Arc<Bank>>,
    /// Channels whose new sample is a fresh Resample loop: the audio
    /// thread makes them play it (Sample, Fixed, latched) at the next bar.
    pub resampled: [bool; CHANNELS],
    /// A new Space convolver (`Some(None)`: Space off).
    pub space: Option<Option<Box<Convolver>>>,
    /// A built-in Space room made for this instance (kind 1 to 4).
    pub room: Option<(usize, Box<Convolver>)>,
    /// Convolvers the audio thread let go of.
    pub space_trash: Vec<Box<Convolver>>,
    /// A recording buffer for Resample (loader to audio thread)...
    pub rec: Option<Box<RecBuf>>,
    /// ...and back, filled (or cancelled: `used == 0`).
    pub rec_done: Option<Box<RecBuf>>,
    /// A looper's buffer (0.22), made when it first records; the engine
    /// keeps it.
    pub loops: [Option<Box<crate::looper::LoopBuf>>; CHANNELS],
    /// 0.23: a buffer the engine copies looper `c`'s loop into, a few
    /// thousand frames a block (loader to engine)...
    pub snap: [Option<Box<SnapBuf>>; CHANNELS],
    /// ...and back, filled (`len == 0`: the looper had no loop).
    pub snap_done: [Option<Box<SnapBuf>>; CHANNELS],
    /// A loop from a plugin's state (filled at the engine's rate, its
    /// length): the looper takes it, stopped...
    pub restore: [Option<(Box<crate::looper::LoopBuf>, usize)>; CHANNELS],
    /// ...and gives its old buffer back here.
    pub restore_trash: [Option<Box<crate::looper::LoopBuf>>; CHANNELS],
}

/// A copy of a looper's loop on its way out of the engine (0.23): made by
/// the loader as large as any loop, filled by the engine in pieces.
pub struct SnapBuf {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// Frames to copy (the loop's length when the copy started) and
    /// copied so far.
    pub len: usize,
    pub filled: usize,
    pub started: bool,
    /// The loop's generation when the copy started.
    pub gen: u32,
    pub rate: f32,
}

impl SnapBuf {
    pub fn new(rate: f32) -> Box<Self> {
        let n = crate::looper::LoopBuf::frames_for(rate);
        Box::new(Self {
            l: vec![0.0; n],
            r: vec![0.0; n],
            len: 0,
            filled: 0,
            started: false,
            gen: 0,
            rate,
        })
    }
}

/// A Resample recording: allocated by the loader, filled on the audio
/// thread, written to a WAV and loaded into a channel by the loader.
pub struct RecBuf {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// Frames recorded.
    pub used: usize,
    /// Frames wanted (N bars and the loop crossfade).
    pub want: usize,
    pub rate: f32,
    pub dest: usize,
    /// 0.23: what to record instead of Resample's source (`RS_SOURCES`
    /// index), and whether to start at once instead of at the bar line
    /// (a field recording for CHOP TO PULSE).
    pub src: Option<usize>,
    pub now: bool,
}

/// Resample's state in the scope slot `scope::RS_STATE`.
pub const RS_IDLE: f32 = 0.0;
/// Asked for by the editor: the loader allocates.
pub const RS_ASK: f32 = 1.0;
/// The buffer is with the audio thread, waiting for the next bar.
pub const RS_ARMED: f32 = 2.0;
pub const RS_RECORDING: f32 = 3.0;
/// The loader writes the WAV and loads it.
pub const RS_SAVING: f32 = 4.0;
/// The editor cancels.
pub const RS_CANCEL: f32 = 5.0;

/// Notes from the editor (the on-screen and the computer keyboard) to the
/// audio thread: a lock-free ring with one writer (the window thread) and
/// one reader. A word is on << 31 | key << 8 | velocity (0..127).
/// Note-ons leave `OFF_ROOM` slots free, so a note-off (or a panic) always
/// has room: a key is never left hanging because the queue was full.
pub struct NoteQueue {
    slots: [AtomicU32; 256],
    head: AtomicUsize,
    tail: AtomicUsize,
}

/// Slots only note-offs and panics may take.
pub const OFF_ROOM: usize = 128;

impl NoteQueue {
    pub fn new() -> Self {
        NoteQueue {
            slots: std::array::from_fn(|_| AtomicU32::new(0)),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Queue a note (false when full).
    pub fn push(&self, on: bool, key: u8, vel: u8) -> bool {
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        let room = if on {
            self.slots.len() - OFF_ROOM
        } else {
            self.slots.len()
        };
        if h.wrapping_sub(t) >= room {
            return false;
        }
        let w = (on as u32) << 31 | (key as u32 & 0x7f) << 8 | (vel as u32 & 0x7f);
        self.slots[h % self.slots.len()].store(w, Ordering::Relaxed);
        self.head.store(h.wrapping_add(1), Ordering::Release);
        true
    }

    /// Queue a panic (all sound off): it pops as key 0xff.
    pub fn push_panic(&self) -> bool {
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        if h.wrapping_sub(t) >= self.slots.len() {
            return false;
        }
        self.slots[h % self.slots.len()].store(1 << 30, Ordering::Relaxed);
        self.head.store(h.wrapping_add(1), Ordering::Release);
        true
    }

    /// The oldest queued note: (on, key, velocity 0..1). Real-time safe.
    pub fn pop(&self) -> Option<(bool, u8, f32)> {
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        if t == h {
            return None;
        }
        let w = self.slots[t % self.slots.len()].load(Ordering::Relaxed);
        self.tail.store(t.wrapping_add(1), Ordering::Release);
        if w & 1 << 30 != 0 {
            return Some((false, 0xff, 0.0));
        }
        Some((
            w >> 31 == 1,
            ((w >> 8) & 0x7f) as u8,
            (w & 0x7f) as f32 / 127.0,
        ))
    }
}

impl Default for NoteQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl Handoff {
    /// The inbox for a thread other than the audio thread, without ever
    /// waiting in the kernel: it tries again after 100 us while the audio
    /// thread has it. Were this thread to block in `lock()`, the audio
    /// thread's unlock would have to wake it (a futex call on the audio
    /// thread, which the audio gate caught once the loader also polled the
    /// inbox for the background rooms). None if a thread panicked with it.
    pub fn lock_inbox(&self) -> Option<std::sync::MutexGuard<'_, Inbox>> {
        loop {
            match self.inbox.try_lock() {
                Ok(g) => return Some(g),
                Err(std::sync::TryLockError::Poisoned(_)) => return None,
                Err(std::sync::TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_micros(100))
                }
            }
        }
    }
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
    /// Notes played in the editor.
    pub notes: NoteQueue,
    /// PULSE voices played in the editor (key = voice, on): every click
    /// is heard, however many come in one block.
    pub pulse_play: NoteQueue,
    /// The editor's undo history.
    pub undo: Mutex<crate::undo::History>,
    /// Built-in Space rooms the instance has or has been sent (bit k-1).
    pub rooms: AtomicU32,
    /// 0.23: keep the loopers' loops in the plugin's state (text slots
    /// `STR_LOOP`). The app keeps them as WAV files instead.
    pub keep_loops: AtomicBool,
    /// The loopers' loops as last copied out (for CHOP TO PULSE).
    pub loop_audio: [Mutex<Option<Arc<crate::looper::LoopAudio>>>; CHANNELS],
    /// 0.23 kits: waveforms, field recordings (`kit::KitJobs`).
    pub kit: crate::kit::KitJobs,
    /// The `settle_print` of the settings whose deliveries are all in
    /// the inbox (an offline render waits for it, 1.6.3).
    pub settled: niruaudio::settle::Settled,
    /// A loader thread serves this hand-off: only then does an offline
    /// render wait for it.
    pub served: AtomicBool,
}

impl Handoff {
    pub fn new() -> Self {
        Handoff {
            inbox: Mutex::new(Inbox {
                trash: Vec::with_capacity(16),
                space_trash: Vec::with_capacity(8),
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
            notes: NoteQueue::new(),
            pulse_play: NoteQueue::new(),
            undo: Mutex::new(crate::undo::History::default()),
            rooms: AtomicU32::new(0),
            keep_loops: AtomicBool::new(true),
            loop_audio: std::array::from_fn(|_| Mutex::new(None)),
            kit: Default::default(),
            settled: niruaudio::settle::Settled::new(),
            served: AtomicBool::new(false),
        }
    }
}

/// What the loader's deliveries are made from: the text slots, the Space
/// choice, the pads' edits and what the engine asked for (looper buffers,
/// a Resample buffer). The loader and the audio thread both compute it
/// (cheap and allocation free).
pub fn settle_print(shared: &Shared) -> u64 {
    use crate::damb::scope;
    let mut p = niruaudio::settle::Print::new()
        .u64(shared.strings_gen.load(Ordering::Acquire))
        .f32(shared.get(SPACE));
    for v in 0..PULSE_VOICES {
        let [a, b] = crate::kit::edit_words(shared, v);
        p = p.u64(a as u64).u64(b as u64);
    }
    if shared.scope.len() >= scope::END {
        p = p
            .f32(shared.scope[scope::LOOP_WANT].get())
            .f32(shared.scope[scope::RS_STATE].get());
    }
    p.done()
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
    "sample1",
    "sample2",
    "sample3",
    "sample4",
    "sample5",
    "sample6",
    "set_list",
    "entry",
    "space_ir",
    "pulse_sample1",
    "pulse_sample2",
    "pulse_sample3",
    "pulse_sample4",
    "pulse_sample5",
    "pulse_sample6",
    "pulse_sample7",
    "pulse_sample8",
    "pulse_kit_import",
    "loop1",
    "loop2",
    "loop3",
    "loop4",
    "loop5",
    "loop6",
    "kit_folder",
    "kit_file",
    "kit_name",
    "collect_to",
    "chop_file",
    "find_in",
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
    let mut pulse_paths: [String; PULSE_VOICES] = Default::default();
    let mut ir = String::new();
    for (k, v) in p.strings.iter() {
        if let Some(i) = STRING_KEYS[..CHANNELS].iter().position(|s| s == k) {
            paths[i] = preset::resolve_path(v, p.path.as_deref().and_then(Path::parent));
        }
        if let Some(i) = STRING_KEYS[STR_PULSE..STR_PULSE + PULSE_VOICES]
            .iter()
            .position(|s| s == k)
        {
            pulse_paths[i] = preset::resolve_path(v, p.path.as_deref().and_then(Path::parent));
        }
        if k == STRING_KEYS[STR_IR] {
            ir = preset::resolve_path(v, p.path.as_deref().and_then(Path::parent));
        }
    }
    let samples = std::array::from_fn(|i| cache.get(&paths[i]));
    let data = p.data.as_deref().map(hex_words);
    // 0.23: each pad with its edit and round robin.
    let pulse_samples = std::array::from_fn(|i| {
        crate::kit::pad_sample(
            cache,
            &pulse_paths[i],
            &crate::kit::edit_of(data.as_deref(), i),
        )
    });
    PatchData {
        pulse_samples,
        pulse_paths,
        name: p.name.clone(),
        values: p.values.clone(),
        data,
        samples,
        paths,
        ir,
    }
}

/// Decoded samples by path, kept while anything may use them.
#[derive(Default)]
pub struct SampleCache {
    pub map: HashMap<String, Arc<SampleData>>,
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

    /// A sample mixed to mono (PULSE's voices), kept under its own key.
    pub fn get_mono(&mut self, path: &str) -> Option<Arc<SampleData>> {
        if path.is_empty() {
            return None;
        }
        let key = format!("{path}\u{0}mono");
        if let Some(s) = self.map.get(&key) {
            return Some(s.clone());
        }
        let st = self.get(path)?;
        let l: Vec<f32> = if st.r.len() == st.l.len() {
            st.l.iter().zip(&st.r).map(|(a, b)| 0.5 * (a + b)).collect()
        } else {
            st.l.clone()
        };
        let m = Arc::new(SampleData {
            l,
            r: Vec::new(),
            rate: st.rate,
            path: st.path.clone(),
            ..Default::default()
        });
        self.map.insert(key, m.clone());
        Some(m)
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
    let mut loops_given = 0u32;
    let mut keep = LoopKeep::default();
    let mut seen_patch = 0u64;
    let mut held_banks: Vec<Arc<Bank>> = Vec::new();
    let mut pads = crate::kit::PadLoader::default();
    let mut reg_watch = crate::register::DefaultsWatch::default();
    let mut space = SpaceState {
        built: (0, String::new(), 0),
        polls: 0,
    };
    while !hand.stop.load(Ordering::Acquire) {
        // Read first, so a change made meanwhile is never marked as done.
        let print = settle_print(&shared);
        // Drop what the audio thread gave back.
        if let Some(mut inbox) = hand.lock_inbox() {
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
                    for (i, path) in p.pulse_paths.iter().enumerate() {
                        shared.set_string(STR_PULSE + i, path);
                        last[STR_PULSE + i] = path.clone();
                    }
                    shared.set_string(STR_IR, &p.ir);
                    pads.synced(&shared);
                    shared.mark_preset(&p.name);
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
                    if let Some(mut inbox) = hand.lock_inbox() {
                        inbox.samples[i] = Some(s);
                    }
                    hand.pending.store(true, Ordering::Release);
                    last[STR_SAMPLE + i] = p;
                }
            }
            // PULSE's pads: `kit::loader_poll` (0.23).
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
                            let refs = crate::kit::set_refs(refs, Path::new(&path).parent());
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
                if let Some(mut inbox) = hand.lock_inbox() {
                    inbox.bank = Some(bank);
                }
                hand.pending.store(true, Ordering::Release);
            }
        }
        crate::kit::loader_poll(&shared, &hand, &mut cache, &mut pads);
        crate::kit::field_poll(&shared, &hand);
        crate::register::poll_defaults(&shared, &mut reg_watch);
        let room_in = space.poll(&shared, &hand);
        resample_poll(&shared, &hand, &mut cache, &mut last);
        loops_poll(&shared, &hand, &mut loops_given);
        keep.poll(&shared, &hand);
        if room_in && settle_print(&shared) == print {
            hand.settled.mark(print);
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

/// A looper asks for its buffer (`scope::LOOP_WANT`): made here, once per
/// looper, at the engine's rate.
fn loops_poll(shared: &Shared, hand: &Handoff, given: &mut u32) {
    use crate::damb::scope;
    let Some(want) = shared.scope.get(scope::LOOP_WANT) else {
        return;
    };
    let want = want.get() as u32 & !*given & ((1 << CHANNELS) - 1);
    if want == 0 {
        return;
    }
    let sr = shared.sample_rate.get().max(8000.0);
    let Some(mut inbox) = hand.lock_inbox() else {
        return;
    };
    for (c, slot) in inbox.loops.iter_mut().enumerate() {
        if want >> c & 1 == 1 && slot.is_none() {
            *slot = Some(crate::looper::LoopBuf::new(sr));
            *given |= 1 << c;
        }
    }
    drop(inbox);
    hand.pending.store(true, Ordering::Release);
}

/// What the Space convolver was built for.
#[derive(Default)]
struct SpaceState {
    built: (usize, String, u32),
    /// Polls since the loader started (the background rooms wait a while,
    /// so an instance made and dropped at once, as validators do, never
    /// builds them).
    polls: u32,
}

/// Polls (40 ms each) before the loader makes the rooms nobody chose yet.
const PREBUILD_AFTER_POLLS: u32 = 50;
/// Above this rate the rooms are made only when chosen (all four would
/// hold about 170 MB at 192 kHz, 42 MB at 48 kHz). A room chosen before it
/// is made does not leave Space silent: the room playing goes on until it
/// arrives.
const PREBUILD_MAX_RATE: f32 = 96000.0;

impl SpaceState {
    /// Whether the room Space plays is made (or none is chosen).
    fn poll(&mut self, shared: &Shared, hand: &Handoff) -> bool {
        if let Ok(mut inbox) = hand.inbox.try_lock() {
            inbox.space_trash.clear();
        }
        // A built-in room is made at once when it is chosen first; the
        // others in the background after a while, one at a time (the audio
        // thread takes each before the next is made). All are then kept.
        self.polls = self.polls.saturating_add(1);
        let have = hand.rooms.load(Ordering::Acquire);
        let chosen = shared.get(SPACE) as usize;
        let missing = |k: usize| (1..=4).contains(&k) && have & (1 << (k - 1)) == 0;
        let room = if missing(chosen) {
            chosen
        } else if self.polls >= PREBUILD_AFTER_POLLS
            && shared.sample_rate.get() <= PREBUILD_MAX_RATE
            && !shared.offline.load(Ordering::Relaxed)
        {
            // Not while rendering offline: a room made at a moment the
            // clock gives could hold up the one a render chooses.
            (1..=4).find(|k| missing(*k)).unwrap_or(0)
        } else {
            0
        };
        let bit = 1u32 << room.saturating_sub(1);
        let mut failed = false;
        if room > 0 {
            let free = hand.lock_inbox().map(|i| i.room.is_none()).unwrap_or(false);
            if free {
                let rate = shared.sample_rate.get().max(8000.0);
                let c =
                    crate::masterfx::room_ir(room, rate).map(|ir| Box::new(Convolver::new(&ir)));
                if let Some(c) = c {
                    if let Some(mut inbox) = hand.lock_inbox() {
                        inbox.room = Some((room, c));
                    }
                    hand.rooms.fetch_or(bit, Ordering::AcqRel);
                    hand.pending.store(true, Ordering::Release);
                } else {
                    failed = room == chosen;
                }
            }
        }
        // The built-in rooms live in the instance; only a user impulse
        // response is read here (kept while Space is on another choice).
        let kind = SPACES.len() - 1;
        let path = shared.string(STR_IR);
        let rate = shared.sample_rate.get().max(8000.0) as u32;
        // The chosen room is in (or cannot be made: nothing to wait for).
        let made = !(1..=4).contains(&chosen)
            || hand.rooms.load(Ordering::Acquire) & (1 << (chosen - 1)) != 0
            || failed;
        let want = (kind, path.clone(), rate);
        if want == self.built {
            return made;
        }
        self.built = want;
        let conv = if path.is_empty() {
            None
        } else {
            space_ir(kind, &path, rate as f32).map(|ir| Box::new(Convolver::new(&ir)))
        };
        if kind == SPACES.len() - 1 && conv.is_none() && !path.is_empty() {
            shared.set_status("COULD NOT READ THE IMPULSE RESPONSE");
        }
        if let Some(mut inbox) = hand.lock_inbox() {
            inbox.space = Some(conv);
        }
        hand.pending.store(true, Ordering::Release);
        made
    }
}

/// The impulse response of Space choice `kind` at `rate` (stereo), or
/// None for Off (or a user file that cannot be read).
pub fn space_ir(kind: usize, path: &str, rate: f32) -> Option<Vec<Vec<f32>>> {
    use niruaudio::engines::space::{dark_space, DarkSpace};
    let k = match kind {
        1 => DarkSpace::Cistern,
        2 => DarkSpace::Crypt,
        3 => DarkSpace::IronTank,
        4 => DarkSpace::Cathedral,
        5 => {
            let s = sampler::load(path).ok()?;
            // At most 12 seconds, resampled to the host rate, normalised
            // to the loudness of the built-in spaces.
            let ratio = s.rate as f64 / rate as f64;
            let n = ((s.len() as f64 / ratio) as usize).min((12.0 * rate) as usize);
            let rs = |b: &[f32]| -> Vec<f32> {
                (0..n)
                    .map(|i| {
                        let p = i as f64 * ratio;
                        let k = p as usize;
                        let f = (p - k as f64) as f32;
                        let a = b.get(k).copied().unwrap_or(0.0);
                        let c = b.get(k + 1).copied().unwrap_or(0.0);
                        a + (c - a) * f
                    })
                    .collect()
            };
            let mut ir = niruaudio::engines::space::Ir {
                ch: vec![rs(&s.l), rs(&s.r)],
            };
            ir.normalise(rate);
            return Some(ir.ch);
        }
        _ => return None,
    };
    Some(dark_space(k, rate).ch)
}

/// Resample on the loader's side: allocate the buffer when the editor
/// asks, and turn a finished recording into a WAV and a channel's sample.
fn resample_poll(shared: &Shared, hand: &Handoff, cache: &mut SampleCache, last: &mut [String]) {
    use crate::damb::scope;
    let st = shared.scope[scope::RS_STATE].get();
    if st == RS_ASK {
        let bpm = shared.scope[scope::BPM].get().clamp(20.0, 400.0);
        let sr = shared.sample_rate.get().max(8000.0);
        let bars = RS_BAR_COUNT[(shared.get(RS_BARS) as usize).min(RS_BAR_COUNT.len() - 1)];
        // A bar in the time signature the engine plays (4/4 before it says).
        let bar = match shared.scope[scope::METER_DEN].get() as u32 {
            0 => 4.0,
            den => {
                niruaudio::plugin::meter_beats((shared.scope[scope::METER_NUM].get() as u32, den))
                    as f32
            }
        };
        let want =
            (bars as f32 * bar * 60.0 / bpm * sr) as usize + (sampler::XFADE_S * sr) as usize;
        // Room for the tempo slowing down to two thirds while it records.
        let cap = want + want / 2;
        let buf = Box::new(RecBuf {
            l: vec![0.0; cap],
            r: vec![0.0; cap],
            used: 0,
            want,
            rate: sr,
            dest: (shared.get(RS_DEST) as usize).min(CHANNELS - 1),
            src: None,
            now: false,
        });
        if let Some(mut inbox) = hand.lock_inbox() {
            inbox.rec = Some(buf);
        }
        shared.scope[scope::RS_STATE].set(RS_ARMED);
        hand.pending.store(true, Ordering::Release);
    }
    let done = hand.lock_inbox().and_then(|mut i| i.rec_done.take());
    let Some(mut rec) = done else {
        return;
    };
    if rec.used < 64 {
        // Cancelled.
        return;
    }
    if rec.dest == crate::kit::FIELD_DEST {
        crate::kit::field_done(shared, hand, &rec);
        return;
    }
    rec.l.truncate(rec.used);
    rec.r.truncate(rec.used);
    let dest = rec.dest;
    let name = format!(
        "{} ch{} {}.wav",
        preset::file_stem(&shared.preset_name()),
        dest + 1,
        stamp()
    );
    let dir = niruaudio::files::library_dir("nirudamb").map(|d| d.join("resampled"));
    let path = match dir {
        Some(d) => {
            let _ = std::fs::create_dir_all(&d);
            let p = d.join(name);
            let bytes =
                niruaudio::wav::write(rec.rate as u32, 32, true, &[rec.l.clone(), rec.r.clone()]);
            if std::fs::write(&p, bytes).is_err() {
                shared.set_status("COULD NOT SAVE THE RESAMPLED LOOP");
            }
            p.to_string_lossy().to_string()
        }
        None => String::new(),
    };
    let data = Arc::new(SampleData {
        l: std::mem::take(&mut rec.l),
        r: std::mem::take(&mut rec.r),
        rate: rec.rate,
        path: path.clone(),
        ..Default::default()
    });
    cache.map.insert(path.clone(), data.clone());
    last[STR_SAMPLE + dest] = path.clone();
    shared.set_string(STR_SAMPLE + dest, &path);
    if let Some(mut inbox) = hand.lock_inbox() {
        inbox.samples[dest] = Some(Some(data));
        inbox.resampled[dest] = true;
    }
    hand.pending.store(true, Ordering::Release);
    shared.scope[scope::RS_STATE].set(RS_IDLE);
    shared.set_status(&format!("RESAMPLED INTO CHANNEL {}", dest + 1));
}

/// "20261211-213005" in UTC (a file name, not shown).
fn stamp() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = s / 86400;
    let (h, m, sec) = ((s / 3600) % 24, (s / 60) % 60, s % 60);
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if mo <= 2 { 1 } else { 0 };
    format!("{y:04}{mo:02}{d:02}-{h:02}{m:02}{sec:02}")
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

/// The editor plays PULSE voice `v` (velocity 0..1): queued for the audio
/// thread (the scope slot when the instance has no hand-off).
pub fn play_pulse(shared: &Shared, v: usize, vel: f32) {
    use crate::damb::scope;
    let q = (vel.clamp(0.0, 1.0) * 127.0).round() as u8;
    match handoff_for(shared) {
        Some(h) => {
            h.pulse_play.push(true, v as u8, q);
        }
        None if shared.scope.len() >= scope::END => {
            shared.scope[scope::PULSE_PLAY_VEL].set(vel);
            shared.scope[scope::PULSE_PLAY].set((v + 1) as f32);
        }
        None => {}
    }
}

/// The hand-off of the instance that owns `shared`.
pub fn handoff_for(shared: &Shared) -> Option<Arc<Handoff>> {
    let key = shared as *const Shared as usize;
    let r = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    r.iter()
        .find(|(k, _)| *k == key)
        .and_then(|(_, w)| w.upgrade())
}

/// Looper `c`'s loop as it last was copied out of the engine (0.23), for
/// CHOP TO PULSE; None when it has none (or no copy was made yet). When
/// the loop changed since, a fresh copy is asked for (it follows within
/// a second or so; call again).
pub fn loop_audio(shared: &Shared, c: usize) -> Option<Arc<crate::looper::LoopAudio>> {
    use crate::damb::scope;
    if c >= CHANNELS {
        return None;
    }
    if let Some(w) = shared.scope.get(scope::LOOP_SNAP_WANT) {
        w.set((w.get() as u32 | 1 << c) as f32);
    }
    let h = handoff_for(shared)?;
    let a = h.loop_audio[c].lock().unwrap_or_else(|e| e.into_inner());
    a.clone()
}

/// Seconds between two copies of a loop that keeps changing (a decaying
/// or overdubbed loop) for the plugin's state.
pub const KEEP_EVERY_S: f32 = 20.0;

/// The loader's side of keeping the loops in a plugin's state (0.23).
#[derive(Default)]
struct LoopKeep {
    /// The generation of the last copy taken, per looper.
    got: [Option<u32>; CHANNELS],
    /// A copy is on its way.
    asked: [bool; CHANNELS],
    /// When the last copy was asked for.
    at: [Option<std::time::Instant>; CHANNELS],
    /// The text this loader last wrote or restored, per looper.
    mine: [String; CHANNELS],
    seen_strings: u64,
}

impl LoopKeep {
    fn poll(&mut self, shared: &Shared, hand: &Handoff) {
        use crate::damb::scope;
        use crate::looper::{self, LoopAudio, LoopBuf};
        let sc = &shared.scope;
        if sc.len() < scope::END {
            return;
        }
        let keep = hand.keep_loops.load(Ordering::Acquire);
        let sr = shared.sample_rate.get();
        if sr < 8000.0 {
            return;
        }
        // Copies back from the engine, and old buffers to free.
        let mut done: [Option<Box<SnapBuf>>; CHANNELS] = Default::default();
        let mut trash: [Option<Box<LoopBuf>>; CHANNELS] = Default::default();
        if let Some(mut inbox) = hand.lock_inbox() {
            for c in 0..CHANNELS {
                done[c] = inbox.snap_done[c].take();
                trash[c] = inbox.restore_trash[c].take();
            }
        }
        drop(trash);
        for (c, d) in done.into_iter().enumerate() {
            let Some(b) = d else {
                continue;
            };
            self.asked[c] = false;
            self.got[c] = Some(b.gen);
            let want = sc[scope::LOOP_SNAP_WANT].get() as u32;
            sc[scope::LOOP_SNAP_WANT].set((want & !(1 << c)) as f32);
            let audio = (b.len >= 64).then(|| LoopAudio {
                l: b.l[..b.len].to_vec(),
                r: b.r[..b.len].to_vec(),
                rate: b.rate,
            });
            let text = match (&audio, keep) {
                (Some(a), true) => {
                    let t = looper::encode(a);
                    if t.len() > looper::KEEP_MAX_CHARS {
                        shared.set_status(&format!(
                            "LOOP {} IS TOO LONG TO KEEP IN THE PROJECT",
                            c + 1
                        ));
                        String::new()
                    } else {
                        t
                    }
                }
                _ => String::new(),
            };
            *hand.loop_audio[c].lock().unwrap_or_else(|e| e.into_inner()) = audio.map(Arc::new);
            if keep && text != self.mine[c] {
                shared.set_string(STR_LOOP + c, &text);
                self.mine[c] = text;
            }
        }
        // A loop from a state (a project opened, an undo of the whole
        // state): back into its looper, stopped.
        let g = shared.strings_gen.load(Ordering::Acquire);
        if g != self.seen_strings {
            self.seen_strings = g;
            for c in 0..CHANNELS {
                let t = shared.string(STR_LOOP + c);
                if t == self.mine[c] {
                    continue;
                }
                self.mine[c] = t;
                let Some(a) = looper::decode(&self.mine[c]) else {
                    continue;
                };
                let (l, r) = if (a.rate - sr).abs() > 0.5 {
                    (
                        resample_lin(&a.l, a.rate, sr),
                        resample_lin(&a.r, a.rate, sr),
                    )
                } else {
                    (a.l.clone(), a.r.clone())
                };
                let mut buf = LoopBuf::new(sr);
                let n = l.len().min(r.len()).min(buf.l.len().saturating_sub(64));
                buf.l[..n].copy_from_slice(&l[..n]);
                buf.r[..n].copy_from_slice(&r[..n]);
                *hand.loop_audio[c].lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(a));
                if let Some(mut inbox) = hand.lock_inbox() {
                    inbox.restore[c] = Some((buf, n));
                }
                // The copy this makes in the engine is the loop itself.
                self.got[c] = None;
                hand.pending.store(true, Ordering::Release);
            }
        }
        // Ask for copies: a loop that changed (at most every
        // `KEEP_EVERY_S`, at once after it was recorded), or one CHOP
        // wants now; an emptied looper drops its text.
        let want = sc[scope::LOOP_SNAP_WANT].get() as u32;
        let now = std::time::Instant::now();
        for c in 0..CHANNELS {
            let phase = sc[scope::LOOP_PHASE + c].get() as u32;
            let gen = sc[scope::LOOP_GEN + c].get() as u32;
            if phase == 0 {
                if keep && !self.mine[c].is_empty() {
                    shared.set_string(STR_LOOP + c, "");
                    self.mine[c].clear();
                }
                *hand.loop_audio[c].lock().unwrap_or_else(|e| e.into_inner()) = None;
                self.got[c] = None;
                if want >> c & 1 == 1 {
                    sc[scope::LOOP_SNAP_WANT].set((want & !(1 << c)) as f32);
                }
                continue;
            }
            // Playing, cued or stopped: the loop is whole.
            if !(3..=5).contains(&phase) || self.asked[c] || self.got[c] == Some(gen) {
                continue;
            }
            let asked_now = want >> c & 1 == 1;
            let due = match (self.got[c], self.at[c]) {
                (None, _) | (_, None) => true,
                (Some(_), Some(t)) => now.duration_since(t).as_secs_f32() >= KEEP_EVERY_S,
            };
            if !(asked_now || (keep && due)) {
                continue;
            }
            let b = SnapBuf::new(sr);
            if let Some(mut inbox) = hand.lock_inbox() {
                if inbox.snap[c].is_none() {
                    inbox.snap[c] = Some(b);
                    self.asked[c] = true;
                    self.at[c] = Some(now);
                }
            }
            hand.pending.store(true, Ordering::Release);
        }
    }
}

/// Linear resampling of a loop made at another rate (a project opened at
/// another rate).
fn resample_lin(x: &[f32], from: f32, to: f32) -> Vec<f32> {
    if x.is_empty() {
        return Vec::new();
    }
    let n = ((x.len() as f64) * to as f64 / from as f64)
        .round()
        .max(1.0) as usize;
    let step = from as f64 / to as f64;
    (0..n)
        .map(|i| {
            let p = i as f64 * step;
            let k = p.floor() as usize;
            let f = (p - k as f64) as f32;
            let a = x[k.min(x.len() - 1)];
            let b = x[(k + 1).min(x.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

//! What the audio thread, the editor and the host wrapper share.
//!
//! The audio thread never blocks: parameter values and meters are atomics,
//! and the only lock it touches (`edits`) is taken with `try_lock`.
use crate::param::ParamInfo;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        AtomicF32(AtomicU32::new(v.to_bits()))
    }
    #[inline]
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    #[inline]
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
}

/// A change the editor made that the host must hear about, so that it can
/// record automation and mark the project as changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Begin(u32),
    /// A plain value.
    Set(u32, f32),
    End(u32),
}

/// Levels for the meters, written by the audio thread once per block.
#[derive(Default)]
pub struct Meters {
    /// Peak levels (linear) since the editor last read them.
    pub in_peak: [AtomicF32; 2],
    pub out_peak: [AtomicF32; 2],
    /// Smoothed RMS (linear) for the VU needles.
    pub in_rms: [AtomicF32; 2],
    pub out_rms: [AtomicF32; 2],
    /// Gain reduction of the compressor, in dB (positive).
    pub reduction: AtomicF32,
    /// Counts processed blocks with sound; the editor animates while it moves.
    pub activity: AtomicU32,
}

impl Meters {
    /// Take the peak (and reset it) so short peaks between frames are seen.
    pub fn take_peak(slot: &AtomicF32) -> f32 {
        f32::from_bits(slot.0.swap(0, Ordering::Relaxed))
    }

    /// Raise a peak slot (audio thread).
    pub fn raise_peak(slot: &AtomicF32, v: f32) {
        let mut cur = slot.0.load(Ordering::Relaxed);
        while v > f32::from_bits(cur) {
            match slot.0.compare_exchange_weak(
                cur,
                v.to_bits(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(c) => cur = c,
            }
        }
    }
}

/// A background load (`Shared::set_loading`): what and how far (0..1,
/// below 0 not known) while it runs, and the last load's error.
pub type LoadState = (Option<(String, f32)>, Option<String>);

pub struct Shared {
    pub params: &'static [ParamInfo],
    values: Box<[AtomicF32]>,
    /// Parameters the audio thread changed itself (`set_from_audio`), one
    /// bit each, for the wrapper to report to the host.
    performed: Box<[AtomicU64]>,
    performed_any: AtomicBool,
    /// Bumped on every value change from any side; the editor redraws and
    /// the host side resyncs when it moves.
    generation: AtomicU64,
    pub meters: Meters,
    /// Editor changes waiting for the host (drained on the host's thread).
    pub edits: Mutex<Vec<Edit>>,
    /// Set when `edits` has something, so the audio thread can skip the lock.
    pub edits_pending: AtomicBool,
    /// The loaded preset and whether it was changed since.
    pub preset: Mutex<PresetMark>,
    /// The host is rendering offline (CLAP render, VST3 kOffline).
    pub offline: AtomicBool,
    /// The plugin asked the host to restart it (its latency changes).
    pub restart: AtomicBool,
    /// A standalone app asks its window to go full screen (2), back to a
    /// window (1) or to come up on top (3, a second start of the app); the
    /// window takes the request (0).
    pub fullscreen_request: std::sync::atomic::AtomicU8,
    pub sample_rate: AtomicF32,
    /// Text slots (`Plugin::strings`), e.g. the path of a loaded model.
    strings: Mutex<Vec<String>>,
    /// Bumped when a text slot changes; loader threads watch it.
    pub strings_gen: AtomicU64,
    /// Data the plugin shows in its displays (`Plugin::scope_len` slots).
    pub scope: Box<[AtomicF32]>,
    /// The file browser's last folder per field in this instance (kept
    /// while the plugin lives, whether its window is open or not): the
    /// browser opens there again.
    pub browse_dirs: Mutex<Vec<(String, std::path::PathBuf)>>,
    /// A plugin's request to type text into a slot: (prompt, slot).
    text_request: Mutex<Option<(String, usize)>>,
    /// Hearing a file before loading it (`crate::preview`).
    pub preview: crate::preview::Preview,
    /// A plugin's request to pick a folder into a slot: (slot, start).
    folder_request: Mutex<Option<(usize, std::path::PathBuf)>>,
    /// A plugin's request to open the file browser (`request_browse`).
    browse_request: Mutex<Option<BrowseRequest>>,
    /// The host's name for the track this instance is on ("" if unknown).
    pub track_name: Mutex<String>,
    /// Words saved with the project (`Plugin::data_len`), lock-free.
    pub data: Box<[AtomicU32]>,
    /// Bumped when `data` changes from the editor or a loaded state.
    pub data_gen: AtomicU64,
    /// The hardware knobs' states for the editor (`crate::hw`).
    pub hw: crate::hw::HwStates,
    /// A short status line from the plugin (e.g. "model loaded"), and its generation.
    pub status: Mutex<String>,
    pub status_gen: AtomicU64,
    /// A background load in progress (`set_loading`): what, and how far
    /// (0..1, below 0 not known); and the last load's error. Hosts show
    /// it while a project opens (NIRUDAW's LOADING).
    pub loading: Mutex<LoadState>,
    /// The plugin's loader tells its loads (`watch_loading`): a text slot
    /// changed (a state loaded) counts as loading until the loader has
    /// read it (`settle_loading`).
    pub loading_watched: AtomicBool,
    /// Called after the editor queued an edit (CLAP asks the host to flush).
    pub on_edit: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// Asks the host to call `process` again after the plugin let it
    /// sleep (CLAP request_process); see `wake`.
    pub on_wake: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// A display edits a text field (set and cleared by the plugin): the
    /// editor draws about 30 frames a second so the caret blinks, and the
    /// window takes the keyboard focus.
    pub text_focus: AtomicBool,
    /// Text for the X selections, waiting for the window: (primary, text).
    clipboard: Mutex<Vec<(bool, String)>>,
    /// A paste asked for: Some(primary).
    paste_request: Mutex<Option<bool>>,
    /// Files dropped on a top-level window (XDND), for the plugin to take.
    drops: Mutex<Vec<FileDrop>>,
    /// A drag with files is over the window (the drop target can light up).
    pub drag_over: AtomicBool,
    /// The parameter of the control under the mouse (a knob, switch or
    /// toggle), `usize::MAX` for none: a plugin's help key can explain it.
    pub hover_param: std::sync::atomic::AtomicUsize,
    /// Editor edits as (parameter, old value, new value, gesture), kept
    /// while `user_log_on` is set: a plugin's undo history reads them
    /// (`take_user_log`). At most `USER_LOG_MAX` wait.
    user_log: Mutex<Vec<(usize, f32, f32, Gesture)>>,
    pub user_log_on: AtomicBool,
    /// Data words the editor changed (`data_edit`), kept like `user_log`.
    data_log: Mutex<Vec<DataEdit>>,
    /// The editor changed something the host does not see as a parameter
    /// (a data word): the project should be marked as changed. The wrapper
    /// takes it on the host's main thread (`take_dirty`).
    dirty: AtomicBool,
    /// Called after `dirty` was set, on the editor's thread (CLAP asks the
    /// host for a main-thread callback). Never called from the audio thread.
    pub on_dirty: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// The audio thread changed saved data itself (a MIDI learn completed):
    /// set lock-free by `mark_dirty_rt`, taken with `dirty` by
    /// `take_dirty` on the main thread.
    dirty_rt: AtomicBool,
    /// The wrapper already asked the host for a main-thread call for
    /// `dirty_rt` (`take_rt_request`).
    rt_asked: AtomicBool,
    /// Data words changed since the preset was loaded or saved
    /// (`mark_preset` clears it): `modified` shows it.
    data_modified: AtomicBool,
}

/// A data word the editor changed (`Shared::data_edit`), or the start or
/// end of a gesture that groups several (a paint drag) into one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataEdit {
    Set { index: usize, old: u32, new: u32 },
    Begin,
    End,
}

/// The most editor edits `Shared::user_log` keeps between reads.
pub const USER_LOG_MAX: usize = 8192;

/// Files dropped on the window: absolute paths and where (logical pixels).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileDrop {
    pub paths: Vec<std::path::PathBuf>,
    pub x: f32,
    pub y: f32,
}

/// The most text `Shared::set_clipboard` offers (bytes).
pub const CLIPBOARD_MAX: usize = 1 << 20;

/// What a plugin asks the file browser for (`Shared::request_browse`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrowseRequest {
    pub slot: usize,
    /// Where to start when there is no last folder for `key`.
    pub start: std::path::PathBuf,
    /// The file types to show and pick, without the dot.
    pub exts: Vec<String>,
    /// "Use this folder" is offered (a kit that is a folder).
    pub folders: bool,
    /// A short title ("Choose a kit").
    pub title: String,
    /// The name its last folder is remembered under ("kits").
    pub key: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PresetMark {
    pub name: String,
    /// The values the preset set, to show "modified".
    pub values: Vec<f32>,
}

impl Shared {
    /// The file browser's last folder for field `key` in this instance.
    pub fn browse_dir(&self, key: &str) -> Option<std::path::PathBuf> {
        self.browse_dirs
            .lock()
            .ok()?
            .iter()
            .find(|(k, _)| k == key)
            .map(|x| x.1.clone())
    }

    /// Remember the browser's folder for field `key` in this instance.
    pub fn set_browse_dir(&self, key: &str, dir: &std::path::Path) {
        if let Ok(mut v) = self.browse_dirs.lock() {
            v.retain(|(k, _)| k != key);
            v.push((key.to_string(), dir.to_path_buf()));
        }
    }

    pub fn new(params: &'static [ParamInfo]) -> Self {
        Self::with_extras(params, 0, 0)
    }

    /// With `strings` text slots and `scope` display slots.
    pub fn with_extras(params: &'static [ParamInfo], strings: usize, scope: usize) -> Self {
        Shared {
            strings: Mutex::new(vec![String::new(); strings]),
            strings_gen: AtomicU64::new(0),
            scope: (0..scope).map(|_| AtomicF32::new(0.0)).collect(),
            browse_dirs: Mutex::new(Vec::new()),
            status: Mutex::new(String::new()),
            status_gen: AtomicU64::new(0),
            loading: Mutex::new((None, None)),
            loading_watched: AtomicBool::new(false),
            hw: Default::default(),
            data: Box::new([]),
            track_name: Mutex::new(String::new()),
            text_request: Mutex::new(None),
            folder_request: Mutex::new(None),
            browse_request: Mutex::new(None),
            preview: Default::default(),
            data_gen: AtomicU64::new(0),
            params,
            values: params.iter().map(|p| AtomicF32::new(p.default)).collect(),
            performed: (0..params.len().div_ceil(64))
                .map(|_| AtomicU64::new(0))
                .collect(),
            performed_any: AtomicBool::new(false),
            generation: AtomicU64::new(1),
            meters: Meters::default(),
            edits: Mutex::new(Vec::new()),
            edits_pending: AtomicBool::new(false),
            preset: Mutex::new(PresetMark {
                name: "Init".into(),
                values: params.iter().map(|p| p.default).collect(),
            }),
            offline: AtomicBool::new(false),
            restart: AtomicBool::new(false),
            fullscreen_request: std::sync::atomic::AtomicU8::new(0),
            sample_rate: AtomicF32::new(48000.0),
            on_edit: Mutex::new(None),
            on_wake: Mutex::new(None),
            text_focus: AtomicBool::new(false),
            clipboard: Mutex::new(Vec::new()),
            paste_request: Mutex::new(None),
            drops: Mutex::new(Vec::new()),
            drag_over: AtomicBool::new(false),
            hover_param: std::sync::atomic::AtomicUsize::new(usize::MAX),
            user_log: Mutex::new(Vec::new()),
            user_log_on: AtomicBool::new(false),
            data_log: Mutex::new(Vec::new()),
            dirty: AtomicBool::new(false),
            on_dirty: Mutex::new(None),
            dirty_rt: AtomicBool::new(false),
            rt_asked: AtomicBool::new(false),
            data_modified: AtomicBool::new(false),
        }
    }

    #[inline]
    pub fn get(&self, i: usize) -> f32 {
        self.values[i].get()
    }

    /// Set a plain value (sanitised). Returns whether it changed.
    pub fn set(&self, i: usize, v: f32) -> bool {
        let Some(p) = self.params.get(i) else {
            return false;
        };
        let v = p.sanitize(v);
        if self.values[i].get() == v {
            return false;
        }
        self.values[i].set(v);
        self.generation.fetch_add(1, Ordering::Relaxed);
        true
    }

    pub fn set_normalized(&self, i: usize, n: f32) -> bool {
        match self.params.get(i) {
            Some(p) => self.set(i, p.from_normalized(n)),
            None => false,
        }
    }

    pub fn normalized(&self, i: usize) -> f32 {
        self.params[i].to_normalized(self.get(i))
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> Vec<f32> {
        self.values.iter().map(AtomicF32::get).collect()
    }

    /// The audio thread changes a parameter itself (a scene morph, a patch
    /// change from a program change): store it and mark it for the host.
    /// Lock-free and allocation-free; the CLAP wrapper reports the marked
    /// values as parameter events after the block, other formats see the
    /// value the next time the host reads it.
    pub fn set_from_audio(&self, i: usize, v: f32) {
        if self.set(i, v) {
            if let Some(w) = self.performed.get(i / 64) {
                w.fetch_or(1 << (i % 64), Ordering::Relaxed);
                self.performed_any.store(true, Ordering::Release);
            }
        }
    }

    /// Take the parameters `set_from_audio` changed (lock-free): calls `f`
    /// with each id and its current value.
    pub fn take_performed(&self, mut f: impl FnMut(usize, f32)) {
        if !self.performed_any.swap(false, Ordering::AcqRel) {
            return;
        }
        for (k, w) in self.performed.iter().enumerate() {
            let mut bits = w.swap(0, Ordering::AcqRel);
            while bits != 0 {
                let b = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let i = k * 64 + b;
                if i < self.values.len() {
                    f(i, self.get(i));
                }
            }
        }
    }

    /// The editor changes a value: store it and queue the host notification.
    pub fn edit(&self, i: usize, v: f32, gesture: Gesture) {
        let old = self.values.get(i).map(AtomicF32::get).unwrap_or(0.0);
        let changed = self.set(i, v);
        if self.user_log_on.load(Ordering::Relaxed) && i < self.values.len() {
            let mut log = self.user_log.lock().unwrap_or_else(|e| e.into_inner());
            if log.len() < USER_LOG_MAX {
                log.push((i, old, self.get(i), gesture));
            }
        }
        let id = i as u32;
        let mut q = self.edits.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(gesture, Gesture::Begin | Gesture::Single) {
            q.push(Edit::Begin(id));
        }
        if changed || matches!(gesture, Gesture::Begin | Gesture::Single) {
            // Coalesce a drag: replace the last Set of the same parameter.
            if let Some(Edit::Set(last, val)) = q.last_mut() {
                if *last == id {
                    *val = self.get(i);
                } else {
                    q.push(Edit::Set(id, self.get(i)));
                }
            } else {
                q.push(Edit::Set(id, self.get(i)));
            }
        }
        if matches!(gesture, Gesture::End | Gesture::Single) {
            q.push(Edit::End(id));
        }
        self.edits_pending.store(true, Ordering::Release);
        drop(q);
        if let Ok(f) = self.on_edit.lock() {
            if let Some(f) = f.as_ref() {
                f();
            }
        }
    }

    /// Take the editor edits logged since the last call (`user_log_on`).
    pub fn take_user_log(&self, out: &mut Vec<(usize, f32, f32, Gesture)>) {
        let mut log = self.user_log.lock().unwrap_or_else(|e| e.into_inner());
        out.append(&mut log);
    }

    /// Take the queued editor changes (host thread or audio thread).
    pub fn take_edits(&self, out: &mut Vec<Edit>, blocking: bool) {
        if !self.edits_pending.load(Ordering::Acquire) {
            return;
        }
        let guard = if blocking {
            Some(self.edits.lock().unwrap_or_else(|e| e.into_inner()))
        } else {
            self.edits.try_lock().ok()
        };
        if let Some(mut q) = guard {
            out.append(&mut q);
            self.edits_pending.store(false, Ordering::Release);
        }
    }

    /// Load a preset or saved state: values by key, missing keys get their
    /// default. Every change is queued for the host as a single edit.
    pub fn apply(&self, values: &[f32], name: &str, notify_host: bool) {
        for (i, v) in values.iter().enumerate().take(self.params.len()) {
            // A preset chosen in the editor leaves project settings alone.
            if notify_host && self.params[i].keep {
                continue;
            }
            if notify_host {
                if self.get(i) != self.params[i].sanitize(*v) {
                    self.edit(i, *v, Gesture::Single);
                }
            } else {
                self.set(i, *v);
            }
        }
        self.mark_preset(name);
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// The sound now is the preset `name` (loaded or just saved): the
    /// "modified" mark starts again from here.
    pub fn mark_preset(&self, name: &str) {
        let mut p = self.preset.lock().unwrap_or_else(|e| e.into_inner());
        p.name = name.to_string();
        p.values = self.snapshot();
        self.data_modified.store(false, Ordering::Release);
    }

    /// Whether the sound differs from the loaded preset: a value, or a
    /// data word changed by the editor or a learn since (`mark_dirty`).
    pub fn modified(&self) -> bool {
        if self.data_modified.load(Ordering::Acquire) {
            return true;
        }
        let p = self.preset.lock().unwrap_or_else(|e| e.into_inner());
        // Kept params (`ParamInfo::keep`) belong to the session, not the
        // preset: a plugin may set them itself without marking it modified.
        p.values
            .iter()
            .zip(self.values.iter())
            .zip(self.params.iter())
            .any(|((a, b), info)| !info.keep && (a - b.get()).abs() > 1e-4)
    }

    pub fn strings(&self) -> Vec<String> {
        self.strings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn string(&self, i: usize) -> String {
        self.strings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(i)
            .cloned()
            .unwrap_or_default()
    }

    /// Set a text slot; the plugin's loader sees the generation move.
    pub fn set_string(&self, i: usize, v: &str) {
        let mut s = self.strings.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = s.get_mut(i) {
            if slot != v {
                *slot = v.to_string();
                self.strings_gen.fetch_add(1, Ordering::Release);
                self.mark_loading();
                self.generation.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Set several text slots at once: the loader sees them change
    /// together (one generation step).
    pub fn set_strings(&self, vs: &[(usize, &str)]) {
        let mut s = self.strings.lock().unwrap_or_else(|e| e.into_inner());
        let mut changed = false;
        for &(i, v) in vs {
            if let Some(slot) = s.get_mut(i) {
                if slot != v {
                    *slot = v.to_string();
                    changed = true;
                }
            }
        }
        if changed {
            self.strings_gen.fetch_add(1, Ordering::Release);
            self.generation.fetch_add(1, Ordering::Relaxed);
            self.mark_loading();
        }
    }

    /// Give the instance `n` saved data words (at creation).
    pub fn init_data(&mut self, n: usize) {
        self.data = (0..n).map(|_| AtomicU32::new(0)).collect();
    }

    #[inline]
    pub fn data_get(&self, i: usize) -> u32 {
        self.data
            .get(i)
            .map(|d| d.load(Ordering::Relaxed))
            .unwrap_or(0)
    }

    /// Set a data word from the plugin itself or a loaded state (any
    /// thread, lock-free): the editor and the engine see it; it is not an
    /// undo step and does not mark the project changed. The editor uses
    /// `data_edit`.
    pub fn data_set(&self, i: usize, v: u32) {
        self.data_swap(i, v);
    }

    /// Store a word; the old value when it changed.
    fn data_swap(&self, i: usize, v: u32) -> Option<u32> {
        let old = self.data.get(i)?.swap(v, Ordering::Relaxed);
        if old == v {
            return None;
        }
        self.data_gen.fetch_add(1, Ordering::Release);
        self.generation.fetch_add(1, Ordering::Relaxed);
        Some(old)
    }

    /// The editor changes a data word: store it, log it for undo (while
    /// `user_log_on`) and mark the project changed (`mark_dirty`). Not
    /// for the audio thread (it locks and may call into the host).
    pub fn data_edit(&self, i: usize, v: u32) {
        let Some(old) = self.data_swap(i, v) else {
            return;
        };
        if self.user_log_on.load(Ordering::Relaxed) {
            let mut log = self.data_log.lock().unwrap_or_else(|e| e.into_inner());
            if log.len() < USER_LOG_MAX {
                log.push(DataEdit::Set {
                    index: i,
                    old,
                    new: v,
                });
            }
        }
        self.mark_dirty();
    }

    /// The editor starts (true) or ends (false) a gesture over data words
    /// (a paint drag): its `data_edit`s become one undo step.
    pub fn data_gesture(&self, begin: bool) {
        if self.user_log_on.load(Ordering::Relaxed) {
            let mut log = self.data_log.lock().unwrap_or_else(|e| e.into_inner());
            if log.len() < USER_LOG_MAX {
                log.push(if begin {
                    DataEdit::Begin
                } else {
                    DataEdit::End
                });
            }
        }
    }

    /// Take the data words the editor changed since the last call.
    pub fn take_data_log(&self, out: &mut Vec<DataEdit>) {
        let mut log = self.data_log.lock().unwrap_or_else(|e| e.into_inner());
        out.append(&mut log);
    }

    /// Ask the host to mark the project as changed (the editor changed
    /// saved data it cannot see). Not for the audio thread.
    pub fn mark_dirty(&self) {
        self.data_modified.store(true, Ordering::Release);
        self.dirty.store(true, Ordering::Release);
        if let Ok(f) = self.on_dirty.lock() {
            if let Some(f) = f.as_ref() {
                f();
            }
        }
    }

    /// The audio thread changed saved data itself (a MIDI learn
    /// completed): lock-free, no host call. The wrapper passes it on from
    /// the main thread (`take_dirty`; CLAP asks for that call with
    /// `take_rt_request` after the block).
    pub fn mark_dirty_rt(&self) {
        self.data_modified.store(true, Ordering::Release);
        self.dirty_rt.store(true, Ordering::Release);
    }

    /// True once after `mark_dirty_rt` (until `take_dirty`): the wrapper
    /// should ask the host for a main-thread call. Lock-free.
    pub fn take_rt_request(&self) -> bool {
        self.dirty_rt.load(Ordering::Acquire) && !self.rt_asked.swap(true, Ordering::AcqRel)
    }

    /// Take the request `mark_dirty` or `mark_dirty_rt` left (the wrapper,
    /// main thread).
    pub fn take_dirty(&self) -> bool {
        let a = self.dirty.swap(false, Ordering::AcqRel);
        let b = self.dirty_rt.swap(false, Ordering::AcqRel);
        if b {
            self.rt_asked.store(false, Ordering::Release);
        }
        a || b
    }

    /// The data as hex (8 digits per word), for the saved state.
    pub fn data_hex(&self) -> String {
        self.data
            .iter()
            .map(|d| format!("{:08x}", d.load(Ordering::Relaxed)))
            .collect()
    }

    pub fn set_data_hex(&self, text: &str) {
        for (i, chunk) in text.trim().as_bytes().chunks(8).enumerate() {
            if let Some(v) = std::str::from_utf8(chunk)
                .ok()
                .and_then(|c| u32::from_str_radix(c, 16).ok())
            {
                self.data_set(i, v);
            }
        }
    }

    /// Ask the editor to let the user type into text slot `slot` (Enter
    /// stores it, Escape cancels). Call from `display_mouse`.
    pub fn request_text(&self, prompt: &str, slot: usize) {
        *self.text_request.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((prompt.to_string(), slot));
    }

    pub fn take_text_request(&self) -> Option<(String, usize)> {
        self.text_request
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Ask the editor to let the user pick a folder, starting in `start`;
    /// the chosen folder's path goes into text slot `slot`. Call from
    /// `display_mouse`.
    pub fn request_folder(&self, slot: usize, start: &std::path::Path) {
        *self
            .folder_request
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some((slot, start.to_path_buf()));
    }

    pub fn take_folder_request(&self) -> Option<(usize, std::path::PathBuf)> {
        self.folder_request
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Ask the editor to open its file browser for text slot `slot`: the
    /// chosen file (one of `exts`), or with `folders` the chosen folder
    /// too ("Use this folder"), goes into the slot. Call from
    /// `display_mouse`.
    pub fn request_browse(&self, req: BrowseRequest) {
        *self
            .browse_request
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(req);
    }

    pub fn take_browse_request(&self) -> Option<BrowseRequest> {
        self.browse_request
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Play `path` through the plugin's output (a file menu, a sample
    /// browser); it replaces a preview that plays. Not the audio thread.
    pub fn request_preview(&self, path: &str) {
        self.preview.request(path);
        self.wake();
    }

    /// Stop a preview.
    pub fn stop_preview(&self) {
        self.preview.stop();
    }

    /// A background load runs: `what` (e.g. "MORBID 812/5913 samples"),
    /// `frac` 0..1 (below 0: not known).
    pub fn set_loading(&self, what: &str, frac: f32) {
        let mut l = self.loading.lock().unwrap_or_else(|e| e.into_inner());
        match &mut l.0 {
            Some((w, f)) => {
                if w != what {
                    *w = what.to_string();
                }
                *f = frac;
            }
            None => l.0 = Some((what.to_string(), frac)),
        }
        l.1 = None;
    }

    /// The plugin's loader tells its loads: from now a text slot that
    /// changes counts as loading until the loader read it.
    pub fn watch_loading(&self) {
        self.loading_watched.store(true, Ordering::Release);
        self.mark_loading();
    }

    fn mark_loading(&self) {
        if self.loading_watched.load(Ordering::Acquire) {
            let mut l = self.loading.lock().unwrap_or_else(|e| e.into_inner());
            if l.0.is_none() {
                l.0 = Some((String::new(), -1.0));
            }
        }
    }

    /// The loader read the text slots as of `gen` (`strings_gen` at the
    /// start of its pass): no longer loading, unless they changed since.
    /// The last load's error stays.
    pub fn settle_loading(&self, gen: u64) {
        let mut l = self.loading.lock().unwrap_or_else(|e| e.into_inner());
        if self.strings_gen.load(Ordering::Acquire) == gen {
            l.0 = None;
        }
    }

    /// The background load ended (`error`: it failed, and why).
    pub fn end_loading(&self, error: Option<&str>) {
        let mut l = self.loading.lock().unwrap_or_else(|e| e.into_inner());
        l.0 = None;
        l.1 = error.map(str::to_string);
    }

    /// The load in progress, and the last one's error.
    pub fn loading(&self) -> LoadState {
        self.loading
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_status(&self, text: &str) {
        let mut s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        if *s != text {
            *s = text.to_string();
            self.status_gen.fetch_add(1, Ordering::Release);
        }
    }

    /// The plugin is about to make sound on its own (a preview, a
    /// recording): ask a host that let it sleep to process again. Not for
    /// the audio thread.
    pub fn wake(&self) {
        if let Ok(f) = self.on_wake.lock() {
            if let Some(f) = f.as_ref() {
                f();
            }
        }
    }

    /// Offer `text` to other X apps: as the clipboard (Ctrl+C), or with
    /// `primary` as the primary selection (selected text, pasted with the
    /// middle button). The editor window owns the selection until another
    /// app takes it. Text over 1 MB is cut.
    pub fn set_clipboard(&self, text: &str, primary: bool) {
        let mut t = text;
        if t.len() > CLIPBOARD_MAX {
            let mut end = CLIPBOARD_MAX;
            while !t.is_char_boundary(end) {
                end -= 1;
            }
            t = &t[..end];
        }
        let mut q = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
        q.retain(|(p, _)| *p != primary);
        q.push((primary, t.to_string()));
    }

    /// The selections to take (the window thread).
    pub fn take_clipboard(&self) -> Vec<(bool, String)> {
        std::mem::take(&mut *self.clipboard.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Ask for the clipboard (Ctrl+V) or, with `primary`, the primary
    /// selection (the middle button). The text arrives at
    /// `Plugin::display_key` as a `KeyEvent` with `paste: Some(text)`.
    pub fn request_paste(&self, primary: bool) {
        *self.paste_request.lock().unwrap_or_else(|e| e.into_inner()) = Some(primary);
    }

    /// The window got files dropped on it (not for the audio thread).
    pub fn push_drop(&self, d: FileDrop) {
        self.drops.lock().unwrap_or_else(|e| e.into_inner()).push(d);
    }

    /// Files dropped since the last call.
    pub fn take_drops(&self) -> Vec<FileDrop> {
        std::mem::take(&mut *self.drops.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn take_paste_request(&self) -> Option<bool> {
        self.paste_request
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Whether a display edits a text field (`text_focus`).
    pub fn text_focused(&self) -> bool {
        self.text_focus.load(Ordering::Relaxed)
    }

    /// Set or clear `text_focus`.
    pub fn set_text_focus(&self, on: bool) {
        self.text_focus.store(on, Ordering::Relaxed);
    }

    pub fn preset_name(&self) -> String {
        self.preset
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .name
            .clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Begin,
    Drag,
    End,
    /// A click or a typed value: begin, set and end at once.
    Single,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::{ParamInfo, Unit};
    static P: [ParamInfo; 2] = [
        ParamInfo::float("a", "A", "A", 0.0, 10.0, 1.0, Unit::None),
        ParamInfo::float("b", "B", "B", 0.0, 10.0, 2.0, Unit::None),
    ];

    #[test]
    fn edits_coalesce_a_drag() {
        let s = Shared::new(&P);
        s.edit(0, 2.0, Gesture::Begin);
        s.edit(0, 3.0, Gesture::Drag);
        s.edit(0, 4.0, Gesture::Drag);
        s.edit(0, 4.0, Gesture::End);
        let mut out = Vec::new();
        s.take_edits(&mut out, false);
        assert_eq!(out, vec![Edit::Begin(0), Edit::Set(0, 4.0), Edit::End(0)]);
        assert!(s.modified());
        s.apply(&[1.0, 2.0], "Init", false);
        assert!(!s.modified());
        assert_eq!(s.preset_name(), "Init");
    }

    #[test]
    fn data_edits_log_and_dirty_but_data_set_does_not() {
        let mut s = Shared::new(&P);
        s.init_data(4);
        let calls = std::sync::Arc::new(AtomicU64::new(0));
        let c = calls.clone();
        *s.on_dirty.lock().unwrap() = Some(Box::new(move || {
            c.fetch_add(1, Ordering::Relaxed);
        }));
        s.user_log_on.store(true, Ordering::Relaxed);
        // The plugin itself or a loaded state: no undo, no dirty.
        s.data_set(0, 5);
        s.set_data_hex("0000000700000000");
        assert!(!s.take_dirty());
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        // The editor.
        s.data_gesture(true);
        s.data_edit(1, 9);
        s.data_edit(1, 9);
        s.data_gesture(false);
        assert_eq!(s.data_get(1), 9);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "unchanged words do not dirty"
        );
        assert!(s.take_dirty());
        assert!(!s.take_dirty(), "taken once");
        let mut log = Vec::new();
        s.take_data_log(&mut log);
        assert_eq!(
            log,
            vec![
                DataEdit::Begin,
                DataEdit::Set {
                    index: 1,
                    old: 0,
                    new: 9
                },
                DataEdit::End
            ]
        );
    }

    #[test]
    fn data_edits_show_modified_until_a_preset_is_loaded_or_saved() {
        let mut s = Shared::new(&P);
        s.init_data(4);
        s.apply(&[1.0, 2.0], "Init", false);
        assert!(!s.modified());
        // The plugin itself or a loaded state: not modified.
        s.data_set(0, 5);
        assert!(!s.modified());
        // The editor changed a word: modified until saved or loaded.
        s.data_edit(1, 9);
        assert!(s.modified());
        s.mark_preset("Mine");
        assert!(!s.modified());
        assert_eq!(s.preset_name(), "Mine");
        // A learn on the audio thread: modified, dirty, lock-free.
        s.mark_dirty_rt();
        assert!(s.modified());
        assert!(s.take_rt_request());
        assert!(!s.take_rt_request());
        assert!(s.take_dirty());
        assert!(!s.take_dirty());
        s.apply(&[1.0, 2.0], "Init", false);
        assert!(!s.modified());
    }

    #[test]
    fn peaks_are_taken_once() {
        let m = Meters::default();
        Meters::raise_peak(&m.in_peak[0], 0.5);
        Meters::raise_peak(&m.in_peak[0], 0.25);
        assert_eq!(Meters::take_peak(&m.in_peak[0]), 0.5);
        assert_eq!(Meters::take_peak(&m.in_peak[0]), 0.0);
    }
}

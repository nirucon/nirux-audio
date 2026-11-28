//! User samples: one text slot per voice plus the slot the editor's File
//! widget shows (the selected voice's sample). A loader thread reads and
//! resamples WAV files and hands them to the audio thread through
//! mailboxes it opens with `try_lock`; old buffers go back to the loader,
//! which drops them. The mailbox is copied from NIRUNAM
//! (plugins/nirunam/src/engine.rs).
use crate::params::{VOICES, VOICE_NAMES};
use crate::seq;
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Text slots: a sample per voice, then the editor's slot.
pub const STRINGS: &[&str] = &[
    "sample_kick",
    "sample_war",
    "sample_snare",
    "sample_clap",
    "sample_tom_low",
    "sample_tom_high",
    "sample_frame",
    "sample_hat_closed",
    "sample_hat_open",
    "sample_metal",
    "sample_chain",
    "sample_gong",
    "sample_edit",
    "pattern_name",
];
pub const EDIT_SLOT: usize = VOICES;
/// The name typed for SAVE in the PATTERNS view (appended in 0.7; it is
/// emptied again once the file is written).
pub const NAME_SLOT: usize = VOICES + 1;

/// Scope slots the loader writes: 0 none, 1 loaded, 2 failed, per voice.
pub const S_SAMPLE: usize = 0;

/// The longest sample kept (seconds at the host rate).
pub const MAX_SECONDS: f32 = 30.0;

/// A sample at the host rate, mono.
pub struct Sample {
    pub data: Vec<f32>,
}

struct Swap<T> {
    new: Option<Option<Box<T>>>,
    old: Option<Box<T>>,
}

/// One-way delivery to the audio thread (from NIRUNAM).
pub struct Mailbox<T> {
    slot: Mutex<Swap<T>>,
    pending: AtomicBool,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Mailbox {
            slot: Mutex::new(Swap {
                new: None,
                old: None,
            }),
            pending: AtomicBool::new(false),
        }
    }
}

impl<T> Mailbox<T> {
    /// Loader: deliver `v` (None: remove), replacing anything undelivered.
    pub fn post(&self, v: Option<Box<T>>) {
        let (stale, trash) = {
            let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            let stale = s.new.replace(v);
            (stale, s.old.take())
        };
        self.pending.store(true, Ordering::Release);
        drop(stale);
        drop(trash);
    }

    /// Loader: drop what the audio thread handed back.
    pub fn collect(&self) {
        let trash = self
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .old
            .take();
        drop(trash);
    }

    pub fn pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// Audio thread: swap in a delivery, never blocking or freeing.
    pub fn take(&self, cur: &mut Option<Box<T>>) -> bool {
        if !self.pending() {
            return false;
        }
        let Ok(mut s) = self.slot.try_lock() else {
            return false;
        };
        if s.old.is_some() {
            return false;
        }
        match s.new.take() {
            Some(v) => {
                s.old = std::mem::replace(cur, v);
                self.pending.store(false, Ordering::Release);
                true
            }
            None => {
                self.pending.store(false, Ordering::Release);
                false
            }
        }
    }
}

pub type Boxes = Arc<Vec<Mailbox<Sample>>>;

pub fn boxes() -> Boxes {
    Arc::new((0..VOICES).map(|_| Mailbox::default()).collect())
}

/// Read a WAV file and bring it to the host rate (loader thread).
pub fn load(path: &str, host: f32) -> Result<Sample, String> {
    let bytes = std::fs::read(path).map_err(|_| "cannot read the sample".to_string())?;
    let wav = crate::wav::parse(&bytes)?;
    let n = wav.channels[0].len();
    let mono: Vec<f32> = (0..n)
        .map(|i| {
            let s: f32 = wav.channels.iter().map(|c| c[i]).sum();
            s / wav.channels.len() as f32
        })
        .collect();
    let mut data = crate::resample::offline(&mono, wav.sample_rate, host.round() as u32);
    data.truncate((MAX_SECONDS * host) as usize);
    // A short fade at the end so a cut file does not click.
    let fade = (0.002 * host) as usize;
    let len = data.len();
    for k in 0..fade.min(len) {
        data[len - 1 - k] *= k as f32 / fade as f32;
    }
    if data.len() < 4 {
        return Err("the sample is too short".into());
    }
    Ok(Sample { data })
}

pub struct Loader {
    quit: Arc<AtomicBool>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

/// Start the loader for an instance at `host` Hz.
pub fn spawn(shared: Arc<Shared>, host: f32, boxes: Boxes) -> Loader {
    let quit = Arc::new(AtomicBool::new(false));
    let q = quit.clone();
    let run = move || {
        let mut seen = u64::MAX;
        let mut seen_data = u64::MAX;
        let mut seen_sel = usize::MAX;
        let mut seen_edit = String::new();
        let mut loaded: Vec<Option<String>> = vec![None; VOICES];
        while !q.load(Ordering::Acquire) {
            let g = shared.strings_gen.load(Ordering::Acquire);
            let dg = shared.data_gen.load(Ordering::Acquire);
            if g != seen || dg != seen_data {
                seen_data = dg;
                // The editor's slot follows the selected voice; a file
                // picked there goes to that voice.
                let sel = seq::selected_voice(&shared);
                let edit = shared.string(EDIT_SLOT);
                if sel != seen_sel {
                    seen_sel = sel;
                    let want = shared.string(sel);
                    if edit != want {
                        shared.set_string(EDIT_SLOT, &want);
                    }
                    seen_edit = want;
                } else if edit != seen_edit {
                    seen_edit = edit.clone();
                    shared.set_string(sel, &edit);
                }
                seen = shared.strings_gen.load(Ordering::Acquire);
                for v in 0..VOICES {
                    let path = shared.string(v);
                    if loaded[v].as_deref() == Some(path.as_str()) {
                        continue;
                    }
                    loaded[v] = Some(path.clone());
                    if path.is_empty() {
                        boxes[v].post(None);
                        shared.scope[S_SAMPLE + v].set(0.0);
                        continue;
                    }
                    match load(&path, host) {
                        Ok(s) => {
                            let secs = s.data.len() as f32 / host;
                            boxes[v].post(Some(Box::new(s)));
                            shared.scope[S_SAMPLE + v].set(1.0);
                            shared.set_status(&format!("{} sample, {secs:.2} s", VOICE_NAMES[v]));
                        }
                        Err(e) => {
                            boxes[v].post(None);
                            shared.scope[S_SAMPLE + v].set(2.0);
                            shared.set_status(&e);
                        }
                    }
                }
            }
            for b in boxes.iter() {
                b.collect();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    if std::thread::Builder::new()
        .name("nirubeat-loader".into())
        .spawn(run)
        .is_err()
    {
        quit.store(true, Ordering::Release);
    }
    Loader { quit }
}

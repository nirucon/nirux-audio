//! The reference player and its loader thread.
//!
//! The loader decodes the chosen reference (WAV, FLAC, Ogg Vorbis, MP3,
//! AIFF; other formats through ffmpeg when it is installed), brings it to
//! the host rate, measures the whole file with the same analyser as the
//! mix and hands it to the audio thread through a `Slot`. The audio thread
//! only ever uses `try_lock` and never frees audio: a replaced reference
//! goes back to the loader to be dropped there.
use crate::decode;
use crate::meter::{Analyzer, BANDS};
use crate::params::*;
use crate::resample;
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Slots of `Shared::scope`.
pub mod scope {
    use crate::meter::{stat, BANDS};
    pub const MIX_SPEC: usize = 0;
    pub const LIVE_SPEC: usize = MIX_SPEC + BANDS;
    pub const FILE_SPEC: usize = LIVE_SPEC + BANDS;
    pub const MIX_STATS: usize = FILE_SPEC + BANDS;
    pub const LIVE_STATS: usize = MIX_STATS + stat::LEN;
    pub const FILE_STATS: usize = LIVE_STATS + stat::LEN;
    /// The gain on the reference and on the mix (dB) from the matching.
    pub const REF_GAIN: usize = FILE_STATS + stat::LEN;
    pub const MIX_GAIN: usize = REF_GAIN + 1;
    /// 0 (mix) .. 1 (reference): where the crossfade is.
    pub const LISTEN_POS: usize = MIX_GAIN + 1;
    /// The reference's playhead and length (s).
    pub const PLAY_POS: usize = LISTEN_POS + 1;
    pub const REF_LEN: usize = PLAY_POS + 1;
    /// The reference file's own rate (Hz) and channels.
    pub const REF_RATE: usize = REF_LEN + 1;
    pub const REF_CHANNELS: usize = REF_RATE + 1;
    /// The audio thread's bits (`FLAG_LOADED`, `FLAG_PLAYING`, `FLAG_OFFLINE`).
    pub const FLAGS: usize = REF_CHANNELS + 1;
    /// Bumped by the audio thread when it publishes (the display redraws).
    pub const GEN: usize = FLAGS + 1;
    /// Bumped by the loader when the file analysis changes.
    pub const FILE_GEN: usize = GEN + 1;
    /// Bumped by the editor to reset the measurements.
    pub const RESET: usize = FILE_GEN + 1;
    /// The slot whose file is loaded (-1: none).
    pub const LOADED_SLOT: usize = RESET + 1;
    /// The loader's bits (`FLAG_LOADING`, `FLAG_ERROR`).
    pub const LOAD_FLAGS: usize = LOADED_SLOT + 1;
    pub const LEN: usize = LOAD_FLAGS + 1;
}

/// A reference is loaded and playing material.
pub const FLAG_LOADED: u32 = 1;
/// The loader is decoding.
pub const FLAG_LOADING: u32 = 2;
/// The last file could not be read.
pub const FLAG_ERROR: u32 = 4;
/// The reference sounds now (the transport plays and it has material).
pub const FLAG_PLAYING: u32 = 8;
/// The host renders offline: the plugin passes the mix untouched.
pub const FLAG_OFFLINE: u32 = 16;

/// The longest reference kept (seconds); longer files are cut.
pub const MAX_SECONDS: f64 = 20.0 * 60.0;

/// A box handed between threads; the audio thread only ever uses
/// `try_lock` and never frees what it holds. (As in NIRUSPACE.)
pub struct Slot<T> {
    v: Mutex<Option<Box<T>>>,
    full: AtomicBool,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Slot {
            v: Mutex::new(None),
            full: AtomicBool::new(false),
        }
    }
}

impl<T> Slot<T> {
    /// Loader: put `v` in, returning what was there (to drop here).
    pub fn put(&self, v: Box<T>) -> Option<Box<T>> {
        let old = self.v.lock().unwrap_or_else(|e| e.into_inner()).replace(v);
        self.full.store(true, Ordering::Release);
        old
    }

    /// Audio thread: move `v` in if the slot is free. False: try later.
    pub fn give(&self, v: &mut Option<Box<T>>) -> bool {
        if v.is_none() {
            return true;
        }
        if self.full.load(Ordering::Acquire) {
            return false;
        }
        let Ok(mut s) = self.v.try_lock() else {
            return false;
        };
        if s.is_some() {
            return false;
        }
        *s = v.take();
        self.full.store(true, Ordering::Release);
        true
    }

    pub fn is_full(&self) -> bool {
        self.full.load(Ordering::Acquire)
    }

    /// Either side: take what is there (the audio thread never blocks).
    pub fn take(&self, blocking: bool) -> Option<Box<T>> {
        if !self.is_full() {
            return None;
        }
        let mut s = if blocking {
            self.v.lock().unwrap_or_else(|e| e.into_inner())
        } else {
            self.v.try_lock().ok()?
        };
        let v = s.take();
        self.full.store(false, Ordering::Release);
        v
    }
}

/// A reference at the host rate (an empty one means "no reference").
pub struct RefAudio {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// Integrated loudness of the whole file (LUFS), None when silent.
    pub integrated: Option<f32>,
    pub slot: usize,
}

impl RefAudio {
    pub fn empty(slot: usize) -> RefAudio {
        RefAudio {
            l: Vec::new(),
            r: Vec::new(),
            integrated: None,
            slot,
        }
    }

    pub fn len(&self) -> usize {
        self.l.len()
    }

    pub fn is_empty(&self) -> bool {
        self.l.is_empty()
    }
}

/// What the plugin and its loader share.
#[derive(Default)]
pub struct Link {
    pub fresh: Slot<RefAudio>,
    pub spent: Slot<RefAudio>,
    pub quit: AtomicBool,
}

/// Stops the loader when the plugin goes.
pub struct Loader {
    link: Arc<Link>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.link.quit.store(true, Ordering::Release);
    }
}

fn set_flag(shared: &Shared, bit: u32, on: bool) {
    // Only the loader writes these bits.
    let a = &shared.scope[scope::LOAD_FLAGS];
    let f = a.get() as u32;
    let f = if on { f | bit } else { f & !bit };
    a.set(f as f32);
}

fn bump(shared: &Shared, slot: usize) {
    let g = &shared.scope[slot];
    g.set((g.get() + 1.0) % 1e6);
}

fn say(shared: &Shared, text: &str) {
    *shared.status.lock().unwrap_or_else(|e| e.into_inner()) = text.to_string();
    shared.status_gen.fetch_add(1, Ordering::Release);
}

/// The file's name without folders and extension, for the display.
pub fn file_title(path: &str) -> String {
    let p = std::path::Path::new(path);
    p.file_stem()
        .or_else(|| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A loaded reference: left, right, the analyser that measured it whole,
/// the file's own rate and channel count.
pub type Loaded = (Vec<f32>, Vec<f32>, Analyzer, u32, usize);

/// Decode a file, bring it to `host` Hz in stereo, measure it.
/// Gives the audio and the analyser that measured it whole.
pub fn load(path: &str, host: f32) -> Result<Loaded, String> {
    let d = decode::decode_file(std::path::Path::new(path), 0)?;
    let max = (MAX_SECONDS * d.rate as f64) as usize;
    let mut ch: Vec<Vec<f32>> = d.channels;
    for c in ch.iter_mut() {
        c.truncate(max);
    }
    if ch.is_empty() || ch[0].is_empty() {
        return Err("the file has no audio".into());
    }
    let host_rate = host.round() as u32;
    let ch: Vec<Vec<f32>> = ch
        .iter()
        .map(|c| resample::offline(c, d.rate, host_rate))
        .collect();
    let (l, r) = if ch.len() >= 2 {
        (ch[0].clone(), ch[1].clone())
    } else {
        (ch[0].clone(), ch[0].clone())
    };
    let mut a = Analyzer::new(host);
    a.set_mode(AVG_SONG);
    for (cl, cr) in l.chunks(4096).zip(r.chunks(4096)) {
        a.process(cl, cr);
    }
    Ok((l, r, a, d.rate, d.file_channels))
}

/// Start the loader thread for an instance at `host` Hz.
pub fn spawn(shared: Arc<Shared>, host: f32, link: Arc<Link>) -> Loader {
    let l2 = link.clone();
    let run = move || worker(shared, host, l2);
    if std::thread::Builder::new()
        .name("niruref-loader".into())
        .spawn(run)
        .is_err()
    {
        link.quit.store(true, Ordering::Release);
    }
    Loader { link }
}

fn clear_file_stats(shared: &Shared) {
    let empty = crate::meter::Stats::default();
    empty.write(&shared.scope[scope::FILE_STATS..scope::FILE_STATS + crate::meter::stat::LEN]);
    for a in &shared.scope[scope::FILE_SPEC..scope::FILE_SPEC + BANDS] {
        a.set(crate::meter::FLOOR);
    }
    shared.scope[scope::REF_LEN].set(0.0);
    shared.scope[scope::REF_RATE].set(0.0);
    shared.scope[scope::REF_CHANNELS].set(0.0);
}

fn worker(shared: Arc<Shared>, host: f32, link: Arc<Link>) {
    let mut loaded: Option<(usize, String)> = None;
    loop {
        if link.quit.load(Ordering::Acquire) {
            break;
        }
        // Drop what the audio thread sent back (here, not there).
        drop(link.spent.take(true));
        let slot = (shared.get(SLOT).max(0.0) as usize).min(SLOTS.len() - 1);
        let path = shared.string(slot);
        let want = (slot, path.clone());
        if loaded.as_ref() != Some(&want) && !link.fresh.is_full() {
            loaded = Some(want);
            set_flag(&shared, FLAG_ERROR, false);
            if path.trim().is_empty() {
                clear_file_stats(&shared);
                shared.scope[scope::LOADED_SLOT].set(-1.0);
                drop(link.fresh.put(Box::new(RefAudio::empty(slot))));
            } else {
                set_flag(&shared, FLAG_LOADING, true);
                match load(&path, host) {
                    Ok((l, r, a, rate, channels)) => {
                        a.publish(
                            &shared.scope
                                [scope::FILE_STATS..scope::FILE_STATS + crate::meter::stat::LEN],
                            &shared.scope[scope::FILE_SPEC..scope::FILE_SPEC + BANDS],
                        );
                        shared.scope[scope::REF_LEN].set(l.len() as f32 / host);
                        shared.scope[scope::REF_RATE].set(rate as f32);
                        shared.scope[scope::REF_CHANNELS].set(channels as f32);
                        shared.scope[scope::LOADED_SLOT].set(slot as f32);
                        let integrated = a.stats.loudness();
                        say(&shared, &format!("{} loaded", file_title(&path)));
                        drop(link.fresh.put(Box::new(RefAudio {
                            l,
                            r,
                            integrated,
                            slot,
                        })));
                    }
                    Err(e) => {
                        clear_file_stats(&shared);
                        shared.scope[scope::LOADED_SLOT].set(-1.0);
                        set_flag(&shared, FLAG_ERROR, true);
                        say(&shared, &e);
                        drop(link.fresh.put(Box::new(RefAudio::empty(slot))));
                    }
                }
                set_flag(&shared, FLAG_LOADING, false);
            }
            bump(&shared, scope::FILE_GEN);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

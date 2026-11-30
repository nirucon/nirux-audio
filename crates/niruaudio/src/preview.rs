//! Hearing a file before loading it: the file menus of the editor (a
//! single click or the arrow keys with AUTO PREVIEW on) and a plugin's own
//! controls (NIRUBEAT's sample variants) ask for a preview with
//! `Shared::request_preview`. A worker thread per instance decodes the
//! file (`Plugin::decode_preview`, WAV by default), keeps its first 10 s,
//! brings it to the host rate, keeps the last few in a small cache and
//! posts it in a mailbox; the audio thread takes it with `try_lock` and
//! mixes it into the plugin's main output, so it is heard in the DAW
//! without routing. A new preview replaces the one playing; nothing is
//! read, decoded or freed on the audio thread.
use crate::shared::Shared;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

/// Decode a file: channels (one or two) and their rate, or None.
pub type Decoder = fn(&Path) -> Option<(Vec<Vec<f32>>, u32)>;

/// The longest preview, seconds.
pub const MAX_SECONDS: f32 = 10.0;
/// The level of a preview (a little under the file's own).
pub const GAIN: f32 = 0.7;
/// Decoded files kept for a quick second listen.
pub const CACHE: usize = 8;

/// A preview at the host rate, stereo.
pub struct Clip {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

struct Swap {
    new: Option<Option<Box<Clip>>>,
    old: Option<Box<Clip>>,
}

/// The kit's WAV decoder (the default `Plugin::decode_preview`).
pub fn decode_wav(path: &Path) -> Option<(Vec<Vec<f32>>, u32)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "wav" && ext != "wave" {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let w = crate::wav::parse(&bytes).ok()?;
    Some((w.channels, w.sample_rate))
}

pub struct Preview {
    request: Mutex<Option<String>>,
    wake: Condvar,
    slot: Mutex<Swap>,
    pending: AtomicBool,
    /// The audio thread is playing a preview.
    pub playing: AtomicBool,
    /// Requests so far (tests and the editor's redraws).
    pub requests: AtomicU64,
    decoder: Mutex<Decoder>,
}

impl Default for Preview {
    fn default() -> Self {
        Preview {
            request: Mutex::new(None),
            wake: Condvar::new(),
            slot: Mutex::new(Swap {
                new: None,
                old: None,
            }),
            pending: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            requests: AtomicU64::new(0),
            decoder: Mutex::new(decode_wav),
        }
    }
}

impl Preview {
    pub fn set_decoder(&self, d: Decoder) {
        *self.decoder.lock().unwrap_or_else(|e| e.into_inner()) = d;
    }

    /// Ask for `path` to be played (editor or plugin thread).
    pub fn request(&self, path: &str) {
        *self.request.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_string());
        self.requests.fetch_add(1, Ordering::Relaxed);
        self.wake.notify_all();
    }

    /// Stop what plays (and forget a request not yet decoded).
    pub fn stop(&self) {
        self.request
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        self.post(None);
    }

    fn post(&self, v: Option<Box<Clip>>) {
        let (stale, trash) = {
            let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            (s.new.replace(v), s.old.take())
        };
        self.pending.store(true, Ordering::Release);
        drop(stale);
        drop(trash);
    }

    fn collect(&self) {
        let t = self
            .slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .old
            .take();
        drop(t);
    }

    /// Audio thread: swap in a new clip (or none), never blocking or
    /// freeing. True when `cur` changed.
    pub fn take(&self, cur: &mut Option<Box<Clip>>) -> bool {
        if !self.pending.load(Ordering::Acquire) {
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
                self.playing.store(cur.is_some(), Ordering::Release);
                true
            }
            None => {
                self.pending.store(false, Ordering::Release);
                false
            }
        }
    }

    /// Worker: the next request, waiting up to `wait`.
    fn next(&self, wait: Duration) -> Option<String> {
        let mut r = self.request.lock().unwrap_or_else(|e| e.into_inner());
        if r.is_none() {
            r = self
                .wake
                .wait_timeout(r, wait)
                .map(|(g, _)| g)
                .unwrap_or_else(|e| e.into_inner().0);
        }
        r.take()
    }
}

/// Decode `path` and bring it to `rate`: stereo, at most `MAX_SECONDS`,
/// a short fade at the end when it was cut.
pub fn render(decoder: Decoder, path: &Path, rate: f32) -> Option<Clip> {
    let (ch, src) = decoder(path)?;
    let first = ch.first()?;
    if first.is_empty() || src == 0 {
        return None;
    }
    let second = ch.get(1).unwrap_or(first);
    let ratio = src as f64 / rate.max(1.0) as f64;
    let n = ((first.len() as f64 / ratio).round() as usize).min((MAX_SECONDS * rate) as usize);
    let at = |x: &[f32], t: f64| {
        let i = t as usize;
        let f = (t - i as f64) as f32;
        let a = x.get(i).copied().unwrap_or(0.0);
        let b = x.get(i + 1).copied().unwrap_or(a);
        a + (b - a) * f
    };
    let mut l: Vec<f32> = (0..n).map(|k| at(first, k as f64 * ratio) * GAIN).collect();
    let mut r: Vec<f32> = (0..n)
        .map(|k| at(second, k as f64 * ratio) * GAIN)
        .collect();
    let fade = ((0.005 * rate) as usize).min(n);
    for k in 0..fade {
        let g = k as f32 / fade.max(1) as f32;
        l[n - 1 - k] *= g;
        r[n - 1 - k] *= g;
    }
    Some(Clip { l, r })
}

/// A decoded file in the worker's cache: (path, host rate, left, right).
type Cached = (String, u32, Arc<(Vec<f32>, Vec<f32>)>);

/// Start the worker of an instance; it ends when `quit` is set or the
/// instance's shared state is gone.
pub fn spawn(shared: &Arc<Shared>, quit: Arc<AtomicBool>) {
    let weak: Weak<Shared> = Arc::downgrade(shared);
    let run = move || {
        let mut cache: Vec<Cached> = Vec::new();
        while !quit.load(Ordering::Acquire) {
            let Some(s) = weak.upgrade() else { return };
            let next = s.preview.next(Duration::from_millis(250));
            s.preview.collect();
            let Some(path) = next else { continue };
            let rate = s.sample_rate.get().max(8000.0);
            let key = rate as u32;
            let hit = cache
                .iter()
                .position(|(p, r, _)| *p == path && *r == key)
                .map(|i| cache.remove(i));
            let clip = match hit {
                Some(e) => {
                    let c = e.2.clone();
                    cache.push(e);
                    Some(Clip {
                        l: c.0.clone(),
                        r: c.1.clone(),
                    })
                }
                None => {
                    let d = *s.preview.decoder.lock().unwrap_or_else(|e| e.into_inner());
                    let c = render(d, Path::new(&path), rate);
                    if let Some(c) = &c {
                        cache.push((path.clone(), key, Arc::new((c.l.clone(), c.r.clone()))));
                        if cache.len() > CACHE {
                            cache.remove(0);
                        }
                    }
                    c
                }
            };
            // A newer request already waits: skip this one.
            if s.preview
                .request
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
            {
                continue;
            }
            // A file that does not decode (not audio) plays nothing.
            if let Some(c) = clip {
                s.preview.post(Some(Box::new(c)));
                s.wake();
            }
        }
    };
    let _ = std::thread::Builder::new()
        .name("niruaudio-preview".into())
        .spawn(run);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::{ParamInfo, Unit};
    static P: [ParamInfo; 1] = [ParamInfo::float("a", "A", "A", 0.0, 1.0, 0.0, Unit::None)];

    fn tone(secs: f32, rate: u32) -> Vec<f32> {
        (0..(secs * rate as f32) as usize)
            .map(|i| 0.5 * (i as f32 * 0.05).sin())
            .collect()
    }

    #[test]
    fn a_file_is_cut_to_ten_seconds_at_the_host_rate() {
        let dir = std::env::temp_dir().join(format!("niruaudio-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let long = dir.join("long.wav");
        std::fs::write(
            &long,
            crate::wav::write(24000, 16, false, &[tone(12.0, 24000)]),
        )
        .unwrap();
        let c = render(decode_wav, &long, 48000.0).unwrap();
        assert_eq!(c.l.len(), (MAX_SECONDS * 48000.0) as usize);
        assert_eq!(c.l, c.r, "mono plays on both sides");
        let peak = c.l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.5 * GAIN).abs() < 0.01, "{peak}");
        let short = dir.join("short.wav");
        std::fs::write(
            &short,
            crate::wav::write(48000, 24, false, &[tone(0.5, 48000), tone(0.5, 48000)]),
        )
        .unwrap();
        assert_eq!(render(decode_wav, &short, 44100.0).unwrap().l.len(), 22050);
        // Not audio: nothing.
        let nam = dir.join("model.nam");
        std::fs::write(&nam, b"{}").unwrap();
        assert!(render(decode_wav, &nam, 48000.0).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_worker_delivers_a_preview_and_a_new_one_replaces_it() {
        let dir = std::env::temp_dir().join(format!("niruaudio-preview-w-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.wav");
        let b = dir.join("b.wav");
        std::fs::write(&a, crate::wav::write(48000, 16, false, &[tone(0.2, 48000)])).unwrap();
        std::fs::write(&b, crate::wav::write(48000, 16, false, &[tone(0.4, 48000)])).unwrap();
        let shared = Arc::new(Shared::new(&P));
        shared.sample_rate.set(48000.0);
        let quit = Arc::new(AtomicBool::new(false));
        spawn(&shared, quit.clone());
        let mut cur: Option<Box<Clip>> = None;
        let wait = |cur: &mut Option<Box<Clip>>, len: usize| {
            let t = std::time::Instant::now();
            while cur.as_ref().map(|c| c.l.len()) != Some(len) {
                shared.preview.take(cur);
                assert!(t.elapsed() < Duration::from_secs(5), "no preview");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        shared.request_preview(&a.to_string_lossy());
        wait(&mut cur, 9600);
        assert!(shared.preview.playing.load(Ordering::Acquire));
        shared.request_preview(&b.to_string_lossy());
        wait(&mut cur, 19200);
        // Again from the cache, then stop.
        shared.request_preview(&a.to_string_lossy());
        wait(&mut cur, 9600);
        shared.stop_preview();
        let t = std::time::Instant::now();
        while cur.is_some() {
            shared.preview.take(&mut cur);
            assert!(t.elapsed() < Duration::from_secs(5));
        }
        assert!(!shared.preview.playing.load(Ordering::Acquire));
        quit.store(true, Ordering::Release);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

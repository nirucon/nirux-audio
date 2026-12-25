//! The loader thread and its hand-off to the audio thread.
//!
//! It watches the text slots (a sample file per track, a bounce per
//! track), decodes what changed and hands the audio over with `try_lock`;
//! the audio thread hands the old audio back so it is freed here, never
//! on the audio thread. It also prepares bounces (the buffer) and saves
//! them when they are done (`bounce`).
use crate::bounce::{self, Capture};
use crate::engine::{sget, sset};
use crate::params::*;
use niruaudio::engines::sampler::SampleData;
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Audio a track plays as its Tape Loop: a user's file or a bounce.
#[derive(Default)]
pub struct Audio {
    /// The samples (NIRUDAMB's sample data, so the shared sampler and
    /// stretcher play it).
    pub data: SampleData,
    /// A bounce: its length in quarter notes and where in the song it
    /// started (quarter notes), so it plays in step. 0 for a file.
    pub loop_beats: f64,
    pub start_beat: f64,
    /// Shown in the track's LCD.
    pub name: String,
}

impl Audio {
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn rate(&self) -> f32 {
        self.data.rate
    }
}

pub type SampleRef = Option<Arc<Audio>>;

/// Old audio waiting to be freed off the audio thread.
pub const TRASH: usize = 16;

pub struct Hand {
    /// New audio per track (`Some(None)`: the track's audio is cleared).
    inbox: Mutex<[Option<SampleRef>; TRACKS]>,
    trash: Mutex<[Option<Arc<Audio>>; TRASH]>,
    /// A bounce buffer ready to record, and one coming back (done or
    /// cancelled).
    pub bounce_in: Mutex<Option<Box<Capture>>>,
    pub bounce_out: Mutex<Option<Box<Capture>>>,
    /// The editor cancelled a bounce the audio thread holds.
    pub cancel: AtomicBool,
    pub stop: AtomicBool,
    /// The strings generation whose samples and bounces are all in the
    /// inbox (an offline render waits for it, 1.6.3).
    pub settled: niruaudio::settle::Settled,
    /// A loader thread serves this hand (`spawn`): only then does an
    /// offline render wait for it.
    pub served: AtomicBool,
}

impl Default for Hand {
    fn default() -> Self {
        Self::new()
    }
}

impl Hand {
    pub fn new() -> Self {
        Hand {
            inbox: Mutex::new([None, None, None, None]),
            trash: Mutex::new(Default::default()),
            bounce_in: Mutex::new(None),
            bounce_out: Mutex::new(None),
            cancel: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            settled: niruaudio::settle::Settled::new(),
            served: AtomicBool::new(false),
        }
    }

    /// The loader puts new audio for track `t`.
    pub fn put(&self, t: usize, s: SampleRef) {
        if let Some(mut ib) = lock_soft(&self.inbox) {
            ib[t] = Some(s);
        }
    }

    /// Audio thread: swap in new audio with `swap(track, new) -> old`;
    /// the old goes to the trash (kept in `keep` when the trash is busy).
    pub fn poll(
        &self,
        keep: &mut [Option<Arc<Audio>>; TRASH],
        mut swap: impl FnMut(usize, SampleRef) -> SampleRef,
    ) {
        if let Ok(mut ib) = self.inbox.try_lock() {
            for (t, slot) in ib.iter_mut().enumerate() {
                if let Some(new) = slot.take() {
                    if let Some(old) = swap(t, new) {
                        if let Some(k) = keep.iter_mut().find(|k| k.is_none()) {
                            *k = Some(old);
                        } else {
                            // Never free on the audio thread: leak the
                            // rare one that finds no room (16 waiting).
                            std::mem::forget(old);
                        }
                    }
                }
            }
        }
        if keep.iter().any(|k| k.is_some()) {
            if let Ok(mut tr) = self.trash.try_lock() {
                for k in keep.iter_mut() {
                    if k.is_some() {
                        if let Some(free) = tr.iter_mut().find(|x| x.is_none()) {
                            *free = k.take();
                        }
                    }
                }
            }
        }
    }

    /// The loader frees what the audio thread gave back.
    fn empty_trash(&self) {
        if let Some(mut tr) = lock_soft(&self.trash) {
            for x in tr.iter_mut() {
                *x = None;
            }
        }
    }
}

/// Lock a mutex the audio thread shares, for a thread other than the
/// audio thread, without ever waiting in the kernel: it tries again after
/// 100 us while the audio thread has it. Were this thread to block in
/// `lock()`, the audio thread's unlock would have to wake it (a futex call
/// on the audio thread, which the audio gate caught). None if a thread
/// panicked with it.
pub fn lock_soft<T>(m: &Mutex<T>) -> Option<std::sync::MutexGuard<'_, T>> {
    loop {
        match m.try_lock() {
            Ok(g) => return Some(g),
            Err(std::sync::TryLockError::Poisoned(_)) => return None,
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_micros(100))
            }
        }
    }
}

/// What a track's text slots held when the loader last looked.
#[derive(Default, Clone, PartialEq)]
struct Seen {
    sample: String,
    bounce_hash: u64,
}

fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h ^ s.len() as u64
}

/// Decode a track's audio: the bounce when there is one, else the file.
pub fn load_track(shared: &Shared, t: usize) -> Result<SampleRef, String> {
    let b = shared.string(STR_BOUNCE + t);
    if !b.is_empty() {
        return bounce::decode(&b).map(|a| Some(Arc::new(a)));
    }
    let path = shared.string(STR_SAMPLE + t);
    if path.is_empty() {
        return Ok(None);
    }
    crate::audiofile::load(&path).map(|a| Some(Arc::new(a)))
}

/// Start the loader thread for `hand` (None if no thread could be made).
pub fn spawn(shared: Arc<Shared>, hand: Arc<Hand>) -> Option<std::thread::JoinHandle<()>> {
    hand.served.store(true, Ordering::Release);
    let h2 = hand.clone();
    let t = std::thread::Builder::new()
        .name("niru4t-loader".into())
        .spawn(move || run(shared, h2))
        .ok();
    if t.is_none() {
        hand.served.store(false, Ordering::Release);
    }
    t
}

/// The loader thread: runs until `hand.stop`.
pub fn run(shared: Arc<Shared>, hand: Arc<Hand>) {
    let mut seen: [Option<Seen>; TRACKS] = Default::default();
    let mut gen = u64::MAX;
    while !hand.stop.load(Ordering::Acquire) {
        let g = shared.strings_gen.load(Ordering::Acquire);
        if g != gen {
            gen = g;
            for (t, s) in seen.iter_mut().enumerate() {
                let now = Seen {
                    sample: shared.string(STR_SAMPLE + t),
                    bounce_hash: hash(&shared.string(STR_BOUNCE + t)),
                };
                if s.as_ref() == Some(&now) {
                    continue;
                }
                *s = Some(now);
                sset(&shared, crate::engine::scope::SAMPLE_STATE + t, 1.0);
                match load_track(&shared, t) {
                    Ok(a) => {
                        let st = if a.is_some() { 2.0 } else { 0.0 };
                        hand.put(t, a);
                        sset(&shared, crate::engine::scope::SAMPLE_STATE + t, st);
                    }
                    Err(e) => {
                        shared.set_status(&format!("Track {}: {e}", t + 1));
                        sset(&shared, crate::engine::scope::SAMPLE_STATE + t, 3.0);
                    }
                }
            }
            hand.settled.mark(g);
        }
        bounce::service(&shared, &hand);
        hand.empty_trash();
        let _ = sget;
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

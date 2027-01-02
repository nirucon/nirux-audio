//! The loader thread: it makes the ROM voices the parts need (from the
//! disk cache, or rendered the first time), loads the parts' own samples,
//! and hands them to the audio thread with `try_lock`. The audio thread
//! gives replaced ones back so they are freed here, never on the audio
//! thread. Voices no part has used for a while are let go.
use crate::params::*;
use crate::rom::{self, Rom};
use crate::voices::{COUNT, USER_SAMPLE, VOICE_NAMES};
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// ROM slots: the factory voices, then one per part for its own sample.
pub const SLOTS: usize = COUNT + PARTS;
pub const WORDS: usize = SLOTS.div_ceil(64);
/// Replaced ROMs waiting to be freed off the audio thread.
pub const TRASH: usize = 32;
/// A voice no part plays is let go after this.
const EVICT_AFTER: Duration = Duration::from_secs(30);

pub type RomRef = Option<Arc<Rom>>;

#[derive(Default)]
pub struct Bits([AtomicU64; WORDS]);

impl Bits {
    pub fn set(&self, i: usize) {
        if i < SLOTS {
            self.0[i / 64].fetch_or(1 << (i % 64), Ordering::AcqRel);
        }
    }
    pub fn clear(&self, i: usize) {
        if i < SLOTS {
            self.0[i / 64].fetch_and(!(1 << (i % 64)), Ordering::AcqRel);
        }
    }
    pub fn has(&self, i: usize) -> bool {
        i < SLOTS && self.0[i / 64].load(Ordering::Acquire) & (1 << (i % 64)) != 0
    }
    pub fn store(&self, w: &[u64; WORDS]) {
        for (a, v) in self.0.iter().zip(w) {
            a.store(*v, Ordering::Release);
        }
    }
    pub fn load(&self) -> [u64; WORDS] {
        let mut w = [0u64; WORDS];
        for (v, a) in w.iter_mut().zip(self.0.iter()) {
            *v = a.load(Ordering::Acquire);
        }
        w
    }
}

/// The set of slots: a bit per slot.
pub fn bit(w: &mut [u64; WORDS], i: usize) {
    if i < SLOTS {
        w[i / 64] |= 1 << (i % 64);
    }
}
pub fn has(w: &[u64; WORDS], i: usize) -> bool {
    i < SLOTS && w[i / 64] & (1 << (i % 64)) != 0
}

/// The parts that can sound in `values` (their MIDI reaches them and
/// their level is up).
pub fn playable(values: &[f32]) -> Vec<usize> {
    let mode = values[MIDI_MODE] as usize;
    (0..PARTS)
        .filter(|&p| {
            let plays = match mode {
                MIDI_KEYBOARD => values[pp(p, P_KBD)] >= 0.5,
                MIDI_SELECTED => p == (values[SELECTED] as usize).min(PARTS - 1),
                _ => values[pp(p, P_CHANNEL)] >= 0.5,
            };
            plays && values[pp(p, P_LEVEL)] > -59.9
        })
        .collect()
}

/// The slots the parts of `values` play.
pub fn wanted(values: &[f32]) -> [u64; WORDS] {
    let mut w = [0u64; WORDS];
    let mode = values[MIDI_MODE] as usize;
    for p in 0..PARTS {
        // Only the parts that can sound now (no allocation: the audio
        // thread asks too).
        let plays = match mode {
            MIDI_KEYBOARD => values[pp(p, P_KBD)] >= 0.5,
            MIDI_SELECTED => p == (values[SELECTED] as usize).min(PARTS - 1),
            _ => values[pp(p, P_CHANNEL)] >= 0.5,
        };
        if !plays || values[pp(p, P_LEVEL)] <= -59.9 {
            continue;
        }
        let v = (values[pp(p, P_VOICE)].round() as usize).min(USER_SAMPLE);
        bit(&mut w, crate::part::slot_of(v, p));
        let l = values[pp(p, P_LAYER)].round() as usize;
        if l > 0 {
            bit(&mut w, crate::part::slot_of((l - 1).min(USER_SAMPLE), p));
        }
    }
    w
}

pub struct Hand {
    inbox: Mutex<Box<[Option<RomRef>]>>,
    trash: Mutex<[RomRef; TRASH]>,
    /// The slots the audio thread plays (set every block).
    pub want: Bits,
    /// The slots the loader could not make (a missing file): nobody waits
    /// for them.
    pub failed: Bits,
    /// The slots in the inbox or already handed over.
    pub handed: Bits,
    pub stop: AtomicBool,
    /// A loader thread serves this hand: only then does an offline
    /// render wait for it.
    pub served: AtomicBool,
    /// The strings generation whose samples are all loaded.
    pub settled: niruaudio::settle::Settled,
}

impl Default for Hand {
    fn default() -> Self {
        Self::new()
    }
}

impl Hand {
    pub fn new() -> Self {
        Hand {
            inbox: Mutex::new(vec![None; SLOTS].into_boxed_slice()),
            trash: Mutex::new(Default::default()),
            want: Bits::default(),
            failed: Bits::default(),
            handed: Bits::default(),
            stop: AtomicBool::new(false),
            served: AtomicBool::new(false),
            settled: niruaudio::settle::Settled::new(),
        }
    }

    pub fn put(&self, slot: usize, r: RomRef) {
        if slot >= SLOTS {
            return;
        }
        if let Some(mut ib) = lock_soft(&self.inbox) {
            if r.is_some() {
                self.handed.set(slot);
            } else {
                self.handed.clear(slot);
            }
            ib[slot] = Some(r);
        }
    }

    /// Audio thread: take what the loader put, `swap(slot, new) -> old`;
    /// the old goes to the trash (kept in `keep` while the trash is busy).
    pub fn poll(&self, keep: &mut [RomRef; TRASH], mut swap: impl FnMut(usize, RomRef) -> RomRef) {
        if let Ok(mut ib) = self.inbox.try_lock() {
            for (s, slot) in ib.iter_mut().enumerate() {
                if let Some(new) = slot.take() {
                    if let Some(old) = swap(s, new) {
                        if let Some(k) = keep.iter_mut().find(|k| k.is_none()) {
                            *k = Some(old);
                        } else {
                            // Never free on the audio thread.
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

    fn empty_trash(&self) {
        if let Some(mut tr) = lock_soft(&self.trash) {
            for x in tr.iter_mut() {
                *x = None;
            }
        }
    }
}

/// Lock a mutex the audio thread shares, from another thread, without
/// waiting in the kernel (the audio thread's unlock would have to wake
/// it): try again after 100 us. None when a thread panicked with it.
pub fn lock_soft<T>(m: &Mutex<T>) -> Option<std::sync::MutexGuard<'_, T>> {
    loop {
        match m.try_lock() {
            Ok(g) => return Some(g),
            Err(std::sync::TryLockError::Poisoned(_)) => return None,
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_micros(100))
            }
        }
    }
}

pub fn spawn(shared: Arc<Shared>, hand: Arc<Hand>) -> Option<std::thread::JoinHandle<()>> {
    hand.served.store(true, Ordering::Release);
    let h2 = hand.clone();
    let t = std::thread::Builder::new()
        .name("nirudds-loader".into())
        .spawn(move || {
            crate::user::link_packs_once();
            run(shared, h2)
        })
        .ok();
    if t.is_none() {
        hand.served.store(false, Ordering::Release);
    }
    t
}

/// Make factory voice `v` (the process-wide cache, the disk cache, or
/// rendered now), telling the host it is loading when it takes a while.
pub fn make_voice(shared: &Shared, v: usize) -> RomRef {
    if rom::cached(v) {
        return rom::factory(v);
    }
    shared.set_loading(&format!("NIRUDDS ROM {}", VOICE_NAMES[v.min(COUNT)]), -1.0);
    let r = rom::factory(v);
    shared.end_loading(None);
    r
}

pub fn run(shared: Arc<Shared>, hand: Arc<Hand>) {
    let mut last_used = vec![None::<Instant>; SLOTS];
    let mut seen: [Option<String>; PARTS] = Default::default();
    let mut gen = u64::MAX;
    let mut last_used_text = String::from("-");
    while !hand.stop.load(Ordering::Acquire) {
        // The parts' own samples, when the text slots changed.
        let g = shared.strings_gen.load(Ordering::Acquire);
        if g != gen {
            gen = g;
            for (p, s) in seen.iter_mut().enumerate() {
                let now = shared.string(p);
                if s.as_deref() == Some(now.as_str()) {
                    continue;
                }
                *s = Some(now.clone());
                let slot = USER_SAMPLE + p;
                if now.trim().is_empty() {
                    hand.failed.clear(slot);
                    if hand.handed.has(slot) {
                        hand.put(slot, None);
                    }
                    continue;
                }
                shared.set_loading(&format!("NIRUDDS part {} sample", p + 1), -1.0);
                match crate::user::load(&now) {
                    Ok(r) => {
                        hand.failed.clear(slot);
                        hand.put(slot, Some(Arc::new(r)));
                        shared.end_loading(None);
                    }
                    Err(e) => {
                        hand.failed.set(slot);
                        hand.put(slot, None);
                        let msg = format!("Part {}: {e}", p + 1);
                        shared.set_status(&msg);
                        shared.end_loading(Some(&msg));
                    }
                }
            }
            hand.settled.mark(g);
        }
        // The factory voices the parts play (what the audio thread plays,
        // and what the values name: a preset just chosen loads before it
        // is heard).
        let mut want = hand.want.load();
        let now_w = wanted(&shared.snapshot());
        for (a, b) in want.iter_mut().zip(now_w) {
            *a |= b;
        }
        let now = Instant::now();
        for (v, used) in last_used.iter_mut().enumerate().take(COUNT) {
            if hand.stop.load(Ordering::Acquire) {
                break;
            }
            if has(&want, v) {
                *used = Some(now);
                if !hand.handed.has(v) && !hand.failed.has(v) {
                    match make_voice(&shared, v) {
                        Some(r) => hand.put(v, Some(r)),
                        None => hand.failed.set(v),
                    }
                }
            } else if hand.handed.has(v)
                && used.is_some_and(|t| now.duration_since(t) > EVICT_AFTER)
            {
                hand.put(v, None);
                *used = None;
            }
        }
        // The parts a track per part would take (NIRUDAW's PART OUTPUTS):
        // the parts that played, else the parts that can play.
        let vals = shared.snapshot();
        let played: Vec<usize> = (0..PARTS)
            .filter(|&p| {
                crate::engine::sget(
                    &shared,
                    crate::engine::scope::part(p, crate::engine::scope::P_NOTES),
                ) > 0.0
            })
            .collect();
        let used = if played.is_empty() {
            playable(&vals)
        } else {
            played
        };
        let text = used
            .iter()
            .map(|p| p.to_string())
            .collect::<Vec<_>>()
            .join(",");
        if text != last_used_text {
            if shared.string(S_OUTPUTS_USED) != text {
                shared.set_string(S_OUTPUTS_USED, &text);
            }
            last_used_text = text;
        }
        hand.empty_trash();
        std::thread::sleep(Duration::from_millis(30));
    }
}

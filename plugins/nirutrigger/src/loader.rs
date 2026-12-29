//! The loader thread and its hand-off to the audio thread.
//!
//! It watches the slots' sample texts. What changed it loads (a file, a
//! folder, an SFZ or a kit piece, at the playing rate) and hands over with
//! `try_lock`; the audio thread hands the old set back so it is freed
//! here, never on the audio thread. It also keeps what the editor shows of
//! each slot: the set's name, its sample count, and why it is missing.
use crate::samples::SampleSet;
use crate::slot::SLOTS;
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

pub type SetRef = Option<Arc<SampleSet>>;

/// Old sets waiting to be freed off the audio thread.
pub const TRASH: usize = 16;

pub struct Hand {
    inbox: Mutex<[Option<SetRef>; SLOTS]>,
    trash: Mutex<[Option<Arc<SampleSet>>; TRASH]>,
    pub stop: AtomicBool,
    /// The strings generation whose sets are all in the inbox (an offline
    /// render waits for it).
    pub settled: niruaudio::settle::Settled,
    /// A loader thread serves this hand.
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
            inbox: Mutex::new(Default::default()),
            trash: Mutex::new(Default::default()),
            stop: AtomicBool::new(false),
            settled: niruaudio::settle::Settled::new(),
            served: AtomicBool::new(false),
        }
    }

    /// The loader puts a new set (None: no samples) for slot `s`.
    pub fn put(&self, s: usize, set: SetRef) {
        if let Some(mut ib) = lock_soft(&self.inbox) {
            ib[s] = Some(set);
        }
    }

    /// Audio thread: take new sets with `swap(slot, new) -> old`; old ones
    /// go to the trash (kept in `keep` while the trash is busy).
    pub fn poll(
        &self,
        keep: &mut [Option<Arc<SampleSet>>; TRASH],
        mut swap: impl FnMut(usize, SetRef) -> SetRef,
    ) {
        if let Ok(mut ib) = self.inbox.try_lock() {
            for (s, slot) in ib.iter_mut().enumerate() {
                if let Some(new) = slot.take() {
                    if let Some(old) = swap(s, new) {
                        self.keep_one(keep, old);
                    }
                }
            }
        }
        self.flush(keep);
    }

    /// Audio thread: a set no longer needed goes to the trash.
    pub fn keep_one(&self, keep: &mut [Option<Arc<SampleSet>>; TRASH], old: Arc<SampleSet>) {
        if let Some(k) = keep.iter_mut().find(|k| k.is_none()) {
            *k = Some(old);
        } else {
            // Never free on the audio thread.
            std::mem::forget(old);
        }
    }

    /// Audio thread: move what `keep` holds into the trash when it is free.
    pub fn flush(&self, keep: &mut [Option<Arc<SampleSet>>; TRASH]) {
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
/// waiting in the kernel.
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

/// What the editor shows of one slot's samples.
#[derive(Clone, Debug, Default)]
pub struct SlotInfo {
    /// The text loaded ("" none).
    pub spec: String,
    pub name: String,
    pub count: usize,
    pub layers: usize,
    /// Why it could not be loaded.
    pub missing: Option<String>,
    pub loading: bool,
}

type Registry = Vec<(Weak<Shared>, Arc<Mutex<[SlotInfo; SLOTS]>>)>;
static REGISTRY: Mutex<Registry> = Mutex::new(Vec::new());

fn info_for(shared: &Shared) -> Option<Arc<Mutex<[SlotInfo; SLOTS]>>> {
    let mut reg = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    reg.retain(|(w, _)| w.strong_count() > 0);
    reg.iter()
        .find(|(w, _)| std::ptr::eq(w.as_ptr(), shared))
        .map(|(_, i)| i.clone())
}

/// One slot's information (a copy), for the editor.
pub fn slot_info(shared: &Shared, s: usize) -> SlotInfo {
    info_for(shared)
        .and_then(|i| i.lock().ok().map(|g| g[s.min(SLOTS - 1)].clone()))
        .unwrap_or_default()
}

fn register(shared: &Arc<Shared>) -> Arc<Mutex<[SlotInfo; SLOTS]>> {
    let info = Arc::new(Mutex::new(Default::default()));
    let mut reg = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    reg.retain(|(w, _)| w.strong_count() > 0);
    reg.push((Arc::downgrade(shared), info.clone()));
    info
}

/// Start the loader for an instance at `sr`.
pub fn spawn(shared: Arc<Shared>, hand: Arc<Hand>, sr: f32) -> Option<std::thread::JoinHandle<()>> {
    let info = register(&shared);
    hand.served.store(true, Ordering::Release);
    let weak = Arc::downgrade(&shared);
    drop(shared);
    std::thread::Builder::new()
        .name("nirutrigger-loader".into())
        .spawn(move || run(weak, hand, info, sr))
        .ok()
}

fn run(weak: Weak<Shared>, hand: Arc<Hand>, info: Arc<Mutex<[SlotInfo; SLOTS]>>, sr: f32) {
    let mut loaded: [Option<String>; SLOTS] = Default::default();
    let mut seen_gen = u64::MAX;
    loop {
        if hand.stop.load(Ordering::Acquire) {
            break;
        }
        let Some(shared) = weak.upgrade() else { break };
        let gen = shared.strings_gen.load(Ordering::Acquire);
        if gen != seen_gen {
            let texts = shared.strings();
            drop(shared);
            for s in 0..SLOTS {
                let t = texts
                    .get(s)
                    .map(|x| x.trim().to_string())
                    .unwrap_or_default();
                if loaded[s].as_deref() == Some(t.as_str()) {
                    continue;
                }
                if let Ok(mut g) = info.lock() {
                    g[s].loading = !t.is_empty();
                }
                let (set, slot_info) = if t.is_empty() {
                    (None, SlotInfo::default())
                } else {
                    match SampleSet::load(&t, sr) {
                        Ok(set) => {
                            let i = SlotInfo {
                                spec: t.clone(),
                                name: set.name.clone(),
                                count: set.count(),
                                layers: set.layers.len(),
                                missing: None,
                                loading: false,
                            };
                            (Some(Arc::new(set)), i)
                        }
                        Err(why) => (
                            None,
                            SlotInfo {
                                spec: t.clone(),
                                missing: Some(why),
                                ..Default::default()
                            },
                        ),
                    }
                };
                hand.put(s, set);
                if let Ok(mut g) = info.lock() {
                    g[s] = slot_info;
                }
                loaded[s] = Some(t);
            }
            seen_gen = gen;
            hand.settled.mark(gen);
            if let Some(sh) = weak.upgrade() {
                sh.wake();
            }
        } else {
            drop(shared);
        }
        hand.empty_trash();
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    hand.empty_trash();
}

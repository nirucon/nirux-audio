//! 1.18 antic: anticipative rendering (docs/NIRUDAW-DESIGN.md, section
//! 37). Tracks nothing live reaches (`PTrack::ahead_ok`: not armed or
//! monitored, not a bus, no key, no follower) are rendered ahead of the
//! playhead by a producer thread, up to their fader: clips, notes,
//! plugins and delay compensation. The audio thread then only copies each
//! such track's slice out of its ring and runs the fader, pan, meters,
//! sends and the mix (`rt::post_fader`, `rt::mix_track`), so a fader,
//! mute, solo or send change is heard at once, and the live tracks (armed,
//! monitored, the busses and the master) run at the device block as
//! before: their latency does not change.
//!
//! The ring is lockstep: one chunk (`Desc`) holds one slice of every
//! track rendered ahead, at one timeline position, cut where the audio
//! thread cuts its slices (the device block, the loop end), so a track
//! rendered ahead sounds exactly as it does live (`antic_tests`, the null
//! tests).
//!
//! Ownership: a track's plugins and the state before its fader belong to
//! the producer while it is ahead, and to the audio thread while it is
//! live, never both. Whoever renders a chunk holds `Shared::lock` (the
//! producer thread, or the audio thread for an inline fallback); every
//! change of ownership and every change the producer reads (a program,
//! a slot, a track) happens while the audio thread holds it. The audio
//! thread never waits for it: it tries, and does the change at a later
//! block when the producer is inside a chunk.
//!
//! - A track joins only when the transport starts rolling or jumps
//!   (`Rt::ahead_prepare`): the audio thread holds the transport a few
//!   milliseconds (at most `PRIME_TIMEOUT_NS`) until the ring is primed.
//! - A track leaves (armed, monitored, a key added) at a chunk: the
//!   producer stops rendering it, the audio thread plays the chunks that
//!   still hold it and runs it live from the first one without it. The
//!   plugins go on from exactly where the producer left them: no click
//!   and nothing twice, only up to `render_ahead` late.
//! - An edit of a plugin parameter is heard when the producer renders
//!   it: up to the ring's depth late. While edits come the producer lets
//!   the ring run down to `edit_ms` (for `EDIT_HOLD_NS`), so a turned knob
//!   follows within that.
//! - The ring runs empty (the producer was late): the audio thread
//!   renders the chunk itself (an inline fallback, counted); if the
//!   producer is inside exactly that chunk it waits for it a short while
//!   (`FALLBACK_WAIT`), else the tracks are silent for that slice
//!   (counted as an underrun, never expected).
use super::program::{Program, BLOCK};
use super::queue::{queue, Rx, Tx};
use super::rt::{Status, MAX_TRACKS};
use niruaudio::plugin::Note;
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

/// Words of a track bit set.
pub const WORDS: usize = MAX_TRACKS / 64;
/// Chunks in the ring at most.
pub const MAX_DESC: usize = 4096;
/// The default depth (ms), REAPER's default render-ahead.
pub const DEFAULT_MS: u32 = 200;
/// The depth while plugin parameters are being edited (ms).
pub const DEFAULT_EDIT_MS: u32 = 30;
/// How long after the last edit the ring stays shallow.
pub const EDIT_HOLD_NS: u64 = 1_500_000_000;
/// The transport waits at most this long for the ring to prime.
pub const PRIME_TIMEOUT_NS: u64 = 250_000_000;
/// The share of a block the audio thread waits for a chunk the producer
/// is rendering when the ring ran empty.
pub const FALLBACK_WAIT: f64 = 0.3;
/// The producer thread's SCHED_FIFO priority by default: above every
/// desktop program, under the kernel's interrupt threads (50) and the
/// audio thread's workers.
pub const DEFAULT_PRIO: i32 = 20;

/// Per track: live (the audio thread processes it) or ahead.
pub const LIVE: u8 = 0;
pub const AHEAD: u8 = 1;
/// A slice's mode for a track (`Ctx::amode`): run it, copy it from the
/// ring, or silence (ahead, but the transport does not roll).
pub const MODE_LIVE: u8 = 0;
pub const MODE_RING: u8 = 1;
pub const MODE_SILENT: u8 = 2;

/// The settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// How far ahead (ms).
    pub ms: u32,
    /// How far ahead while plugin parameters are being edited (ms).
    pub edit_ms: u32,
    /// Producer threads (1: the producer alone; more: it shares a chunk's
    /// tracks with a pool of that many less one).
    pub threads: usize,
    /// Their SCHED_FIFO priority (0: the normal class).
    pub prio: i32,
    /// The share of a block the audio thread waits for the chunk the
    /// producer is inside when the ring ran empty (`FALLBACK_WAIT`).
    pub wait: f64,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            ms: DEFAULT_MS,
            edit_ms: DEFAULT_EDIT_MS,
            threads: 2,
            prio: DEFAULT_PRIO,
            wait: FALLBACK_WAIT,
        }
    }
}

impl Config {
    /// From the settings and the environment: `NIRUDAW_ANTICIPATIVE`
    /// (`1`/`on` or `0`/`off`) wins over `on`; `NIRUDAW_AHEAD_MS`,
    /// `NIRUDAW_AHEAD_THREADS` and `NIRUDAW_AHEAD_PRIO` over the rest.
    /// None: off.
    pub fn from(on: bool, ms: Option<u32>, threads: Option<u32>) -> Option<Config> {
        let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string());
        let on = match env("NIRUDAW_ANTICIPATIVE").as_deref() {
            Some("1" | "on" | "true" | "yes") => true,
            Some("0" | "off" | "false" | "no") => false,
            _ => on,
        };
        if !on {
            return None;
        }
        let num = |k: &str| env(k).and_then(|v| v.parse::<u32>().ok());
        let d = Config::default();
        Some(Config {
            ms: num("NIRUDAW_AHEAD_MS")
                .or(ms)
                .unwrap_or(d.ms)
                .clamp(10, 1000),
            edit_ms: d.edit_ms,
            threads: num("NIRUDAW_AHEAD_THREADS")
                .or(threads)
                .map(|n| n as usize)
                .unwrap_or(d.threads)
                .clamp(1, super::pool::MAX_WORKERS),
            prio: num("NIRUDAW_AHEAD_PRIO")
                .map(|p| p as i32)
                .unwrap_or(d.prio)
                .clamp(0, 99),
            wait: d.wait,
        })
    }
}

/// One chunk: a slice of every track rendered ahead.
#[derive(Clone, Copy, Debug, Default)]
pub struct Desc {
    /// The timeline position and length of the slice, and the loop pass.
    pub pos: i64,
    pub len: u32,
    pub pass: u32,
    /// Where its frames are in each track's buffer.
    pub at: u32,
    /// Frames of buffer it takes (its length and a skipped end).
    pub cost: u32,
    /// The tracks (by `PTrack::rt`) it holds.
    pub set: [u64; WORDS],
    /// The producer's epoch (`Producer::serial`).
    pub serial: u32,
}

impl Desc {
    pub fn has(&self, r: usize) -> bool {
        r < MAX_TRACKS && self.set[r / 64] >> (r % 64) & 1 == 1
    }
}

/// What the audio thread tells the producer between chunks.
#[derive(Clone, Copy, Debug)]
pub enum Msg {
    /// Latch automation (`Cmd::Touch`).
    Touch(usize, usize, bool),
    /// A note for one track's instrument (`Cmd::MidiTo`).
    Note(u32, Note),
    Panic,
}

/// The producer's state: only whoever holds `Shared::lock` reads or
/// writes it.
pub struct Producer {
    pub owned: [u64; WORDS],
    pub nowned: usize,
    /// Where the next chunk starts, its loop pass, the epoch.
    pub pos: i64,
    pub pass: u32,
    pub serial: u32,
    /// Chunks rendered (`Slot::aux`'s slice number for kit outputs).
    pub slice: u64,
    /// The next chunk's place in the buffers.
    pub w: usize,
    /// The program, the audio thread's track states and slots (set by
    /// the audio thread under the lock).
    pub prog: *const Program,
    pub trts: *mut Option<Box<super::rt::TrackRt>>,
    pub ntrts: usize,
    pub slots: *mut Option<Box<dyn crate::plugins::Slot>>,
    pub nslots: usize,
    pub touched: Vec<(usize, usize)>,
    pub notes: Vec<(u32, Note)>,
    pub panic: bool,
    pub msgs: Rx<Msg>,
    pub mrows: Box<super::modrt::ModRows>,
    /// Per track: its plugins' parameter generations after its last chunk.
    pub gens: Vec<u64>,
    /// Shallow ring until then (`mono_ns`).
    pub edit_until: u64,
    /// Scratch: the chunk's tracks (places in the program).
    pub tasks: Vec<usize>,
    /// Can allocate (the producer thread; never the audio thread).
    pub may_alloc: bool,
}

impl Producer {
    pub fn owns(&self, r: usize) -> bool {
        r < MAX_TRACKS && self.owned[r / 64] >> (r % 64) & 1 == 1
    }
    pub fn own(&mut self, r: usize, on: bool) {
        if r >= MAX_TRACKS || self.owns(r) == on {
            return;
        }
        if on {
            self.owned[r / 64] |= 1 << (r % 64);
            self.nowned += 1;
        } else {
            self.owned[r / 64] &= !(1 << (r % 64));
            self.nowned -= 1;
        }
    }
}

/// What the audio thread and the producer share.
pub struct Shared {
    lock: AtomicBool,
    /// The audio thread wants the lock: the producer lets it be.
    rt_wants: AtomicBool,
    stop: AtomicBool,
    /// The producer thread is parked (the audio thread wakes it).
    pub parked: AtomicBool,
    /// Something to render (the audio thread's view): ahead tracks and
    /// the transport rolling or priming.
    pub active: AtomicBool,
    descs: Box<[UnsafeCell<Desc>]>,
    /// Chunks: the next to play (audio thread), the next to write.
    pub head: AtomicUsize,
    pub tail: AtomicUsize,
    /// Buffer frames written (with skipped ends) and given back.
    pub produced: AtomicU64,
    pub consumed: AtomicU64,
    /// Timeline frames rendered and played: their difference is the depth.
    pub rendered: AtomicU64,
    pub played: AtomicU64,
    /// Frames per track buffer (each buffer holds L then R).
    pub frames: usize,
    bufs: Box<[AtomicPtr<f32>]>,
    /// The tracks the audio thread wants ahead now (by `rt`).
    pub want: [AtomicU64; WORDS],
    /// The device block (frames).
    pub blk: AtomicUsize,
    /// The depth aimed at, normal and while editing (frames).
    pub target: usize,
    pub edit_target: usize,
    prod: UnsafeCell<Producer>,
    pub status: Arc<Status>,
}

// SAFETY: `prod` is only used under `lock`; a descriptor is written
// before `tail` passes it (Release) and read after (Acquire); a track's
// buffer frames are written only outside the chunks between `head` and
// `tail` (the space check) and read only inside them.
unsafe impl Sync for Shared {}
unsafe impl Send for Shared {}

impl Drop for Shared {
    fn drop(&mut self) {
        for b in self.bufs.iter() {
            let p = b.swap(std::ptr::null_mut(), Ordering::AcqRel);
            if !p.is_null() {
                // SAFETY: made by `Box::into_raw` of a `2 * frames` slice.
                unsafe {
                    drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                        p,
                        2 * self.frames,
                    )))
                };
            }
        }
    }
}

impl Shared {
    /// Try to take the lock (never waits).
    pub fn try_lock(&self) -> bool {
        self.lock
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }
    pub fn unlock(&self) {
        self.lock.store(false, Ordering::Release);
    }
    pub fn want_lock(&self, on: bool) {
        self.rt_wants.store(on, Ordering::SeqCst);
    }

    /// The producer's state.
    ///
    /// # Safety
    /// Only while holding the lock.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn prod(&self) -> &mut Producer {
        &mut *self.prod.get()
    }

    /// Frames rendered and not yet played.
    pub fn depth(&self) -> u64 {
        self.rendered
            .load(Ordering::Acquire)
            .saturating_sub(self.played.load(Ordering::Acquire))
    }

    /// The chunk at ring index `i` (between `head` and `tail`).
    pub fn desc(&self, i: usize) -> Desc {
        // SAFETY: the caller reads only published chunks.
        unsafe { *self.descs[i % MAX_DESC].get() }
    }

    /// Track `r`'s buffer (null: not made yet).
    pub fn buf(&self, r: usize) -> *mut f32 {
        self.bufs
            .get(r)
            .map(|b| b.load(Ordering::Acquire))
            .unwrap_or(std::ptr::null_mut())
    }

    /// Make track `r`'s buffer (the producer thread only).
    fn make_buf(&self, r: usize) -> *mut f32 {
        let p = self.buf(r);
        if !p.is_null() || r >= self.bufs.len() {
            return p;
        }
        let b = vec![0.0f32; 2 * self.frames].into_boxed_slice();
        let p = Box::into_raw(b) as *mut f32;
        self.bufs[r].store(p, Ordering::Release);
        p
    }

    /// Empty the ring (under the lock, the audio thread not reading it).
    pub fn clear(&self) {
        let t = self.tail.load(Ordering::Acquire);
        self.head.store(t, Ordering::Release);
        let p = self.produced.load(Ordering::Acquire);
        self.consumed.store(p, Ordering::Release);
        let r = self.rendered.load(Ordering::Acquire);
        self.played.store(r, Ordering::Release);
    }

    /// Whether the want set holds `r`.
    pub fn wants(&self, r: usize) -> bool {
        r < MAX_TRACKS && self.want[r / 64].load(Ordering::Relaxed) >> (r % 64) & 1 == 1
    }

    /// The depth the producer aims at now.
    fn aim(&self, edit: bool) -> u64 {
        (if edit { self.edit_target } else { self.target }) as u64
    }

    /// Publish a chunk (the lock holder).
    fn push(&self, d: Desc, skip: usize) {
        let t = self.tail.load(Ordering::Relaxed);
        // SAFETY: the slot at `t` is free (the space check).
        unsafe { *self.descs[t % MAX_DESC].get() = d };
        self.produced
            .fetch_add((skip + d.len as usize) as u64, Ordering::AcqRel);
        self.rendered.fetch_add(d.len as u64, Ordering::AcqRel);
        self.tail.store(t.wrapping_add(1), Ordering::Release);
    }
}

/// The audio thread's handle: the shared state, the producer thread and
/// the audio thread's own view.
pub struct Ahead {
    pub shared: Arc<Shared>,
    pub tx: Tx<Msg>,
    thread: Option<std::thread::JoinHandle<()>>,
    handle: Option<std::thread::Thread>,
    /// Per track (`rt`): `LIVE` or `AHEAD` (the audio thread's view).
    pub state: Vec<u8>,
    pub nahead: usize,
    /// Per slot: belongs to a track ahead (the audio thread leaves it).
    pub slot_owned: Vec<bool>,
    /// The ring holds the segment the transport plays (else it primes at
    /// the next rolling block).
    pub seg_ok: bool,
    /// Priming since (`mono_ns`; 0: not priming).
    pub priming: u64,
    /// Give every track back (the transport stopped).
    pub take_back: bool,
    /// Into the head chunk (frames played of it).
    pub off: usize,
    /// The slice's per-track modes (`MODE_*`, by `rt`).
    pub mode: Vec<u8>,
    pub cfg: Config,
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.as_ref() {
            h.unpark();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Ask for SCHED_FIFO at `prio` for this thread.
fn set_fifo(prio: i32) -> bool {
    if prio <= 0 {
        return false;
    }
    // SAFETY: plain pthread call on the current thread.
    unsafe {
        let param = libc::sched_param {
            sched_priority: prio,
        };
        libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &param) == 0
    }
}

impl Ahead {
    /// Made off the audio thread. `thread`: start the producer thread
    /// (tests without it call [`Ahead::pump`]).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cfg: Config,
        rate: f32,
        status: Arc<Status>,
        trts: *mut Option<Box<super::rt::TrackRt>>,
        ntrts: usize,
        slots: *mut Option<Box<dyn crate::plugins::Slot>>,
        nslots: usize,
        thread: bool,
    ) -> Box<Ahead> {
        let target = ((cfg.ms as f32 / 1000.0 * rate) as usize).max(2 * 64);
        let edit_target = ((cfg.edit_ms as f32 / 1000.0 * rate) as usize).clamp(64, target);
        // Room for the depth, a chunk in the making and skipped ends.
        let frames = (target + 4 * BLOCK).next_power_of_two() * 2;
        let (tx, rx) = queue::<Msg>(1024);
        let prod = Producer {
            owned: [0; WORDS],
            nowned: 0,
            pos: 0,
            pass: 0,
            serial: 0,
            slice: 0,
            w: 0,
            prog: std::ptr::null(),
            trts,
            ntrts,
            slots,
            nslots,
            touched: Vec::with_capacity(256),
            notes: Vec::with_capacity(256),
            panic: false,
            msgs: rx,
            mrows: super::modrt::ModRows::new(),
            gens: vec![0; MAX_TRACKS],
            edit_until: 0,
            tasks: Vec::with_capacity(MAX_TRACKS),
            may_alloc: true,
        };
        let shared = Arc::new(Shared {
            lock: AtomicBool::new(false),
            rt_wants: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            parked: AtomicBool::new(false),
            active: AtomicBool::new(false),
            descs: (0..MAX_DESC)
                .map(|_| UnsafeCell::new(Desc::default()))
                .collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            produced: AtomicU64::new(0),
            consumed: AtomicU64::new(0),
            rendered: AtomicU64::new(0),
            played: AtomicU64::new(0),
            frames,
            bufs: (0..MAX_TRACKS)
                .map(|_| AtomicPtr::new(std::ptr::null_mut()))
                .collect(),
            want: std::array::from_fn(|_| AtomicU64::new(0)),
            blk: AtomicUsize::new(128),
            target,
            edit_target,
            prod: UnsafeCell::new(prod),
            status,
        });
        let (thread, handle) = if thread {
            let s = shared.clone();
            let c = cfg.clone();
            match std::thread::Builder::new()
                .name("nirudaw-ahead".into())
                .spawn(move || producer(s, c))
            {
                Ok(h) => {
                    let t = h.thread().clone();
                    (Some(h), Some(t))
                }
                Err(_) => (None, None),
            }
        } else {
            (None, None)
        };
        Box::new(Ahead {
            shared,
            tx,
            thread,
            handle,
            state: vec![LIVE; MAX_TRACKS],
            nahead: 0,
            slot_owned: vec![false; nslots],
            seg_ok: false,
            priming: 0,
            take_back: false,
            off: 0,
            mode: vec![MODE_LIVE; MAX_TRACKS],
            cfg,
        })
    }

    /// Wake the producer thread when it sleeps and there is room to fill.
    pub fn wake(&self) {
        let s = &*self.shared;
        if s.parked.load(Ordering::Relaxed) && s.depth() < s.target as u64 {
            if let Some(h) = self.handle.as_ref() {
                h.unpark();
            }
        }
    }

    /// Tests without a producer thread: render chunks on this thread
    /// until the ring is as deep as aimed at (or nothing is to be done).
    /// Returns the chunks rendered.
    pub fn pump(&self) -> usize {
        let _guard = niruaudio::dsp::DenormalGuard::new();
        let s = &*self.shared;
        let mut n = 0;
        while s.try_lock() {
            // SAFETY: the lock is held.
            let done = unsafe { render_next(s, None, true) };
            s.unlock();
            if !done {
                break;
            }
            n += 1;
        }
        n
    }

    /// Whether the producer thread runs.
    pub fn threaded(&self) -> bool {
        self.thread.is_some()
    }
}

/// Render the next chunk when the ring wants one (the lock held).
/// `pool`: share the chunk's tracks with these workers; `alloc`: may
/// make buffers (not on the audio thread). Whether a chunk was made.
///
/// # Safety
/// The caller holds `s.lock`.
pub unsafe fn render_next(s: &Shared, pool: Option<&super::pool::Pool>, alloc: bool) -> bool {
    let p = s.prod();
    p.may_alloc = alloc;
    if p.nowned == 0 || p.prog.is_null() || !s.active.load(Ordering::Acquire) {
        return false;
    }
    let edit = super::rt::mono_ns() < p.edit_until;
    if s.depth() >= s.aim(edit) {
        return false;
    }
    super::rt::ahead_render(s, p, pool)
}

/// Render one chunk now, whatever the depth (the audio thread's inline
/// fallback; the lock held). Whether one was made.
///
/// # Safety
/// The caller holds `s.lock`.
pub unsafe fn render_now(s: &Shared, pool: Option<&super::pool::Pool>) -> bool {
    let p = s.prod();
    p.may_alloc = false;
    if p.nowned == 0 || p.prog.is_null() {
        return false;
    }
    super::rt::ahead_render(s, p, pool)
}

/// Where a chunk of `len` frames goes, when there is room: (place,
/// skipped frames at the buffer's end).
pub fn place(s: &Shared, w: usize, len: usize) -> Option<(usize, usize)> {
    let (at, skip) = if w + len > s.frames {
        (0, s.frames - w)
    } else {
        (w, 0)
    };
    let used = s
        .produced
        .load(Ordering::Acquire)
        .saturating_sub(s.consumed.load(Ordering::Acquire));
    let chunks = s
        .tail
        .load(Ordering::Relaxed)
        .wrapping_sub(s.head.load(Ordering::Acquire));
    (used as usize + skip + len <= s.frames && chunks < MAX_DESC).then_some((at, skip))
}

/// Publish a rendered chunk and move the producer on.
pub fn publish(s: &Shared, d: Desc, skip: usize) {
    s.push(d, skip);
}

/// Make (or find) track `r`'s buffer for the producer: None when it has
/// none and may not allocate here.
pub fn buf_for(s: &Shared, r: usize, alloc: bool) -> Option<*mut f32> {
    let b = if alloc { s.make_buf(r) } else { s.buf(r) };
    (!b.is_null()).then_some(b)
}

/// The producer thread: renders while the ring is shallower than aimed
/// at, sleeps when it is full (the audio thread wakes it each block it
/// plays from it).
fn producer(s: Arc<Shared>, cfg: Config) {
    let _guard = niruaudio::dsp::DenormalGuard::new();
    let rt = set_fifo(cfg.prio);
    s.status
        .ahead_prio
        .store(if rt { cfg.prio } else { 0 }, Ordering::Relaxed);
    // Helpers for one chunk's tracks, at the same priority (they never
    // follow the audio thread's).
    let pool = (cfg.threads > 1)
        .then(|| {
            super::pool::Pool::named(
                cfg.threads - 1,
                if rt { cfg.prio } else { 0 },
                "nirudaw-ahd",
            )
        })
        .flatten();
    let mut idle = 0u32;
    while !s.stop.load(Ordering::SeqCst) {
        let mut did = false;
        if s.active.load(Ordering::Acquire) && !s.rt_wants.load(Ordering::SeqCst) && s.try_lock() {
            // SAFETY: the lock is held.
            did = unsafe { render_next(&s, pool.as_ref(), true) };
            s.unlock();
        }
        if did {
            idle = 0;
            continue;
        }
        idle += 1;
        if s.rt_wants.load(Ordering::SeqCst) || (idle < 4 && s.active.load(Ordering::Acquire)) {
            std::thread::yield_now();
            continue;
        }
        s.parked.store(true, Ordering::SeqCst);
        // Full or nothing to do: the audio thread wakes it (a block
        // later at most), else a short nap.
        std::thread::park_timeout(std::time::Duration::from_millis(
            if s.active.load(Ordering::Acquire) {
                2
            } else {
                20
            },
        ));
        s.parked.store(false, Ordering::SeqCst);
    }
}

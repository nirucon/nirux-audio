//! The mix as NIRUMIX sees it: every NIRUMIX instance in this process (the
//! loaded library is shared, so this `static` is too) owns a slot here.
//!
//! The slots are a fixed array of atomics: the audio threads write their
//! own slot (heartbeat, role, priority, fast band levels, the fixes in use)
//! and read the others' fast bands for Unmask, without locks. The analysis
//! thread reads each instance's sample ring and writes the measurements.
//! Editors read everything into a `TrackView` list. Names are the only text
//! and sit behind a mutex that the audio thread never touches.
//!
//! Rendering offline (1.9.0) Unmask keys by the render's own clock, not
//! the wall clock: each instance stamps the band levels it publishes with
//! the samples it has rendered, and a key is the other track's levels at
//! the start of this block (`Stamped`). So a bounce is the same bit for
//! bit whatever order the tracks run in, however fast the machine is, and
//! whatever else plays in the process (live instances and offline ones
//! never key each other).
use crate::analysis::{Analyser, Stats, BANDS, FLOOR_DB};
use crate::params::*;
use niruaudio::shared::Shared;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

pub const MAX_TRACKS: usize = 64;
/// Octave bands the audio threads publish for Unmask: 31 Hz .. 16 kHz.
pub const FAST: usize = 10;
/// A track that has not processed audio for this long is shown as paused.
pub const IDLE_MS: u64 = 1500;
/// An Unmask key must have processed audio this recently.
pub const KEY_MS: u64 = 500;
/// A slot whose instance has not processed audio for this long is gone
/// (an instance that was never dropped). Paused tracks keep their last
/// picture until then.
pub const TIMEOUT_MS: u64 = 15 * 60 * 1000;
const RING: usize = 1 << 15;

pub fn fast_freq(k: usize) -> f32 {
    31.25 * (1u32 << k) as f32
}

/// Milliseconds since the library was loaded (monotonic).
pub fn now_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// An f32 in an atomic, const-constructible.
#[derive(Debug)]
pub struct Af(AtomicU32);

impl Af {
    pub const fn new(v: f32) -> Af {
        Af(AtomicU32::new(v.to_bits()))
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

/// Band levels as an offline render published them (1.9.0): taken when
/// the instance had rendered `end` samples (0: none yet), with the
/// track's priority and role then.
#[derive(Debug)]
pub struct Stamped {
    pub end: AtomicU64,
    pub priority: AtomicU32,
    pub role: AtomicU32,
    pub fast: [Af; FAST],
}

impl Stamped {
    const fn new() -> Stamped {
        Stamped {
            end: AtomicU64::new(0),
            priority: AtomicU32::new(3),
            role: AtomicU32::new(role::OTHER as u32),
            fast: [const { Af::new(FLOOR_DB) }; FAST],
        }
    }
}

pub struct Slot {
    /// The owning registration's id, 0 when free.
    pub owner: AtomicU64,
    pub shared_addr: AtomicUsize,
    pub heartbeat: AtomicU64,
    /// Test and example tracks that never time out.
    pub pinned: AtomicBool,
    pub role: AtomicU32,
    /// 1..5.
    pub priority: AtomicU32,
    pub genre: AtomicU32,
    pub sample_rate: Af,
    /// Fast octave band levels in dB (post-fix, pre-Unmask).
    pub fast: [Af; FAST],
    /// Unmask's current dip in dB (positive) and the slot it ducks for.
    pub duck_db: Af,
    pub duck_key: AtomicU32,
    /// The fixes in use (for the description sent to an AI).
    pub fix: [Af; 8],
    pub lufs_m: Af,
    pub lufs_s: Af,
    pub lufs_long: Af,
    pub peak: Af,
    pub crest: Af,
    pub width: Af,
    pub corr: Af,
    pub low_corr: Af,
    pub low_side: Af,
    pub sound: AtomicBool,
    pub spec: [Af; BANDS],
    pub spec_long: [Af; BANDS],
    /// Analyses published.
    pub analyses: AtomicU64,
    pub name: Mutex<String>,
    // 1.9.0 determinism
    /// The instance renders offline now.
    pub offline: AtomicBool,
    /// The last two stamped band levels of an offline render, written in
    /// turn (`stamps` counts them).
    pub stamped: [Stamped; 2],
    pub stamps: AtomicU64,
}

/// `Slot::fix` entries.
pub mod fix {
    pub const TRIM: usize = 0;
    pub const HPF: usize = 1;
    pub const WIDTH: usize = 2;
    pub const MONO: usize = 3;
    pub const UNMASK: usize = 4;
    pub const UNMASK_FREQ: usize = 5;
    pub const EQ_SUM: usize = 6;
    pub const FIXES_ON: usize = 7;
}

impl Slot {
    const fn new() -> Slot {
        Slot {
            owner: AtomicU64::new(0),
            shared_addr: AtomicUsize::new(0),
            heartbeat: AtomicU64::new(0),
            pinned: AtomicBool::new(false),
            role: AtomicU32::new(role::OTHER as u32),
            priority: AtomicU32::new(3),
            genre: AtomicU32::new(0),
            sample_rate: Af::new(48000.0),
            fast: [const { Af::new(FLOOR_DB) }; FAST],
            duck_db: Af::new(0.0),
            duck_key: AtomicU32::new(u32::MAX),
            fix: [const { Af::new(0.0) }; 8],
            lufs_m: Af::new(-200.0),
            lufs_s: Af::new(-200.0),
            lufs_long: Af::new(-200.0),
            peak: Af::new(FLOOR_DB),
            crest: Af::new(0.0),
            width: Af::new(0.0),
            corr: Af::new(1.0),
            low_corr: Af::new(1.0),
            low_side: Af::new(FLOOR_DB),
            sound: AtomicBool::new(false),
            spec: [const { Af::new(FLOOR_DB) }; BANDS],
            spec_long: [const { Af::new(FLOOR_DB) }; BANDS],
            analyses: AtomicU64::new(0),
            name: Mutex::new(String::new()),
            offline: AtomicBool::new(false),
            stamped: [const { Stamped::new() }; 2],
            stamps: AtomicU64::new(0),
        }
    }

    /// Clear the measurements (a new owner).
    fn clear(&self) {
        for f in &self.fast {
            f.set(FLOOR_DB);
        }
        self.duck_db.set(0.0);
        self.duck_key.store(u32::MAX, Ordering::Relaxed);
        self.publish(&Stats::default());
        self.analyses.store(0, Ordering::Relaxed);
        self.pinned.store(false, Ordering::Relaxed);
        self.role.store(role::OTHER as u32, Ordering::Relaxed);
        self.priority.store(3, Ordering::Relaxed);
        self.offline.store(false, Ordering::Relaxed);
        for b in &self.stamped {
            b.end.store(0, Ordering::Release);
        }
        self.stamps.store(0, Ordering::Relaxed);
        if let Ok(mut n) = self.name.lock() {
            n.clear();
        }
    }

    /// Offline: publish the band levels taken after `end` rendered
    /// samples, with the priority and role then (the owner's audio
    /// thread only). The older of the two entries is rewritten, its `end`
    /// cleared meanwhile, so a reader never takes half of one.
    pub fn stamp(&self, end: u64, priority: u32, role: u32, fast: &[f32; FAST]) {
        let n = self.stamps.load(Ordering::Relaxed);
        let b = &self.stamped[(n & 1) as usize];
        b.end.store(0, Ordering::Release);
        b.priority.store(priority, Ordering::Relaxed);
        b.role.store(role, Ordering::Relaxed);
        for (a, v) in b.fast.iter().zip(fast) {
            a.set(*v);
        }
        b.end.store(end.max(1), Ordering::Release);
        self.stamps.store(n + 1, Ordering::Release);
    }

    /// Offline: the newest stamped levels taken at or before `at`
    /// rendered samples: (priority, role, level at `f`), if any.
    pub fn stamped_at(&self, at: u64, f: f32) -> Option<(u32, u32, f32)> {
        let mut best: Option<(u64, (u32, u32, f32))> = None;
        for b in &self.stamped {
            let e = b.end.load(Ordering::Acquire);
            if e == 0 || e > at || best.is_some_and(|x| x.0 >= e) {
                continue;
            }
            let v = (
                b.priority.load(Ordering::Relaxed),
                b.role.load(Ordering::Relaxed),
                fast_interp(|k| b.fast[k].get(), f),
            );
            // Rewritten while read: not this one.
            if b.end.load(Ordering::Acquire) == e {
                best = Some((e, v));
            }
        }
        best.map(|b| b.1)
    }

    pub fn publish(&self, s: &Stats) {
        self.lufs_m.set(s.lufs_m);
        self.lufs_s.set(s.lufs_s);
        self.lufs_long.set(s.lufs_long);
        self.peak.set(s.peak);
        self.crest.set(s.crest);
        self.width.set(s.width);
        self.corr.set(s.corr);
        self.low_corr.set(s.low_corr);
        self.low_side.set(s.low_side);
        self.sound.store(s.sound, Ordering::Relaxed);
        for i in 0..BANDS {
            self.spec[i].set(s.spec[i]);
            self.spec_long[i].set(s.spec_long[i]);
        }
        self.analyses.fetch_add(1, Ordering::Release);
    }

    /// The fast band level at `f` (interpolated in log frequency), dB.
    #[inline]
    pub fn fast_at(&self, f: f32) -> f32 {
        fast_interp(|k| self.fast[k].get(), f)
    }
}

/// Interpolate octave band levels at `f`.
#[inline]
pub fn fast_interp(level: impl Fn(usize) -> f32, f: f32) -> f32 {
    let p = (f.max(1.0) / 31.25).log2().clamp(0.0, (FAST - 1) as f32);
    let k = (p.floor() as usize).min(FAST - 2);
    let t = p - k as f32;
    let (a, b) = (level(k), level(k + 1));
    a + (b - a) * t
}

pub static SLOTS: [Slot; MAX_TRACKS] = [const { Slot::new() }; MAX_TRACKS];
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The sample ring of one instance: written by its audio thread only,
/// read by the analysis thread only.
pub struct Ring {
    l: Box<[AtomicU32]>,
    r: Box<[AtomicU32]>,
    write: AtomicUsize,
}

impl Ring {
    fn new() -> Ring {
        Ring {
            l: (0..RING).map(|_| AtomicU32::new(0)).collect(),
            r: (0..RING).map(|_| AtomicU32::new(0)).collect(),
            write: AtomicUsize::new(0),
        }
    }

    /// Audio thread.
    #[inline]
    pub fn push(&self, l: &[f32], r: &[f32]) {
        let mut w = self.write.load(Ordering::Relaxed);
        for (a, b) in l.iter().zip(r.iter()) {
            let i = w & (RING - 1);
            self.l[i].store(a.to_bits(), Ordering::Relaxed);
            self.r[i].store(b.to_bits(), Ordering::Relaxed);
            w = w.wrapping_add(1);
        }
        self.write.store(w, Ordering::Release);
    }

    /// Copy what arrived since `pos` into `l`, `r`; returns the new
    /// position. If the reader fell behind, the oldest samples are lost.
    fn read(&self, pos: usize, l: &mut Vec<f32>, r: &mut Vec<f32>) -> usize {
        let w = self.write.load(Ordering::Acquire);
        let mut p = pos;
        if w.wrapping_sub(p) > RING - 1024 {
            p = w.wrapping_sub(RING - 1024);
        }
        l.clear();
        r.clear();
        while p != w {
            let i = p & (RING - 1);
            l.push(f32::from_bits(self.l[i].load(Ordering::Relaxed)));
            r.push(f32::from_bits(self.r[i].load(Ordering::Relaxed)));
            p = p.wrapping_add(1);
        }
        p
    }
}

/// What the analysis thread knows about a live instance.
pub struct Live {
    pub slot: usize,
    pub id: u64,
    pub ring: Ring,
    pub shared: Weak<Shared>,
}

static LIVE: Mutex<Vec<Arc<Live>>> = Mutex::new(Vec::new());
static RUNNING: AtomicBool = AtomicBool::new(false);

/// A slot owned by an instance; released on drop.
pub struct Registration {
    pub slot: usize,
    pub id: u64,
    pub live: Arc<Live>,
}

impl Registration {
    #[inline]
    pub fn slot(&self) -> &'static Slot {
        &SLOTS[self.slot]
    }

    /// Whether this registration still owns its slot.
    pub fn owns(&self) -> bool {
        SLOTS[self.slot].owner.load(Ordering::Relaxed) == self.id
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let s = &SLOTS[self.slot];
        if s.owner.load(Ordering::Acquire) == self.id {
            s.clear();
            s.shared_addr.store(0, Ordering::Relaxed);
            s.owner.store(0, Ordering::Release);
        }
        let mut l = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        l.retain(|x| x.id != self.id);
    }
}

/// Take a free slot (or the slot of an instance that timed out).
pub(crate) fn claim(id: u64, now: u64) -> Option<usize> {
    for (i, s) in SLOTS.iter().enumerate() {
        if s.owner
            .compare_exchange(0, id, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            return Some(i);
        }
    }
    for (i, s) in SLOTS.iter().enumerate() {
        let old = s.owner.load(Ordering::Relaxed);
        let hb = s.heartbeat.load(Ordering::Relaxed);
        if old != 0
            && !s.pinned.load(Ordering::Relaxed)
            && now.saturating_sub(hb) > TIMEOUT_MS
            && s.owner
                .compare_exchange(old, id, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
        {
            return Some(i);
        }
    }
    None
}

/// Register an instance (not on the audio thread). `analyse` starts the
/// analysis thread for its samples.
pub fn register(shared: &Arc<Shared>, sample_rate: f32, analyse: bool) -> Option<Registration> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let now = now_ms();
    let slot = claim(id, now)?;
    let s = &SLOTS[slot];
    s.clear();
    s.shared_addr
        .store(Arc::as_ptr(shared) as usize, Ordering::Relaxed);
    s.sample_rate.set(sample_rate);
    s.heartbeat.store(now, Ordering::Relaxed);
    let live = Arc::new(Live {
        slot,
        id,
        ring: Ring::new(),
        shared: Arc::downgrade(shared),
    });
    if analyse {
        let mut l = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        l.push(live.clone());
        if !RUNNING.swap(true, Ordering::AcqRel) {
            let ok = std::thread::Builder::new()
                .name("nirumix-analysis".into())
                .spawn(analysis_thread)
                .is_ok();
            if !ok {
                RUNNING.store(false, Ordering::Release);
            }
        }
    }
    Some(Registration { slot, id, live })
}

/// A track's name from its instance: the typed name, else the host's.
pub fn name_of(shared: &Shared) -> String {
    let own = shared.string(crate::STR_NAME);
    if !own.trim().is_empty() {
        return own.trim().to_string();
    }
    shared
        .track_name
        .lock()
        .map(|n| n.trim().to_string())
        .unwrap_or_default()
}

fn analysis_thread() {
    struct Job {
        id: u64,
        pos: usize,
        an: Analyser,
    }
    let mut jobs: Vec<Job> = Vec::new();
    let (mut l, mut r) = (Vec::with_capacity(RING), Vec::with_capacity(RING));
    let mut empty_since: Option<Instant> = None;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(40));
        let live: Vec<Arc<Live>> = {
            let g = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            if g.is_empty() {
                let t = *empty_since.get_or_insert_with(Instant::now);
                if t.elapsed().as_secs_f32() > 2.0 {
                    RUNNING.store(false, Ordering::Release);
                    return;
                }
            } else {
                empty_since = None;
            }
            g.clone()
        };
        jobs.retain(|j| live.iter().any(|x| x.id == j.id));
        for t in &live {
            let s = &SLOTS[t.slot];
            if s.owner.load(Ordering::Acquire) != t.id {
                continue;
            }
            let sr = s.sample_rate.get();
            let k = match jobs.iter().position(|j| j.id == t.id) {
                Some(k) if (jobs[k].an.sample_rate() - sr).abs() < 1.0 => k,
                Some(k) => {
                    jobs[k].an = Analyser::new(sr);
                    k
                }
                None => {
                    // Start with what is already in the ring.
                    let w = t.ring.write.load(Ordering::Acquire);
                    jobs.push(Job {
                        id: t.id,
                        pos: w.wrapping_sub(w.min(RING - 1024)),
                        an: Analyser::new(sr),
                    });
                    jobs.len() - 1
                }
            };
            let job = &mut jobs[k];
            job.pos = t.ring.read(job.pos, &mut l, &mut r);
            if !l.is_empty() {
                let before = job.an.count;
                job.an.feed(&l, &r);
                if job.an.count != before {
                    s.publish(&job.an.stats);
                }
            }
            if let Some(sh) = t.shared.upgrade() {
                let name = name_of(&sh);
                if let Ok(mut n) = s.name.lock() {
                    if *n != name {
                        *n = name;
                    }
                }
            }
        }
    }
}

/// The loudest fast band level at `f` among the tracks with a higher
/// priority than `priority` that are processing audio now (not the
/// master, not `me`), and the slot it comes from. Audio thread safe.
///
/// `at`: None in real time (the others' latest levels, live instances
/// only); offline the samples this instance has rendered before this
/// block, and only offline instances' levels stamped at or before it
/// count (1.9.0: a bounce never depends on the wall clock, the order the
/// tracks run in or what plays live meanwhile).
pub fn key_level(me: usize, priority: u32, f: f32, now: u64, at: Option<u64>) -> (f32, u32) {
    let mut best = (FLOOR_DB, u32::MAX);
    for (i, s) in SLOTS.iter().enumerate() {
        if i == me || s.owner.load(Ordering::Relaxed) == 0 {
            continue;
        }
        let offline = s.offline.load(Ordering::Relaxed);
        let (prio, role, v) = match at {
            Some(at) => {
                if !offline {
                    continue;
                }
                match s.stamped_at(at, f) {
                    Some(x) => x,
                    None => continue,
                }
            }
            None => {
                if offline {
                    continue;
                }
                let hb = s.heartbeat.load(Ordering::Relaxed);
                if now.saturating_sub(hb) > KEY_MS && !s.pinned.load(Ordering::Relaxed) {
                    continue;
                }
                (
                    s.priority.load(Ordering::Relaxed),
                    s.role.load(Ordering::Relaxed),
                    s.fast_at(f),
                )
            }
        };
        if prio <= priority || role as usize == role::MASTER {
            continue;
        }
        if v > best.0 {
            best = (v, i as u32);
        }
    }
    best
}

/// One track as an editor sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackView {
    pub slot: usize,
    pub id: u64,
    pub name: String,
    pub role: usize,
    /// 1..5.
    pub priority: u32,
    pub mine: bool,
    /// Processing audio now (not paused or asleep).
    pub running: bool,
    /// Measured at least once with sound.
    pub has_data: bool,
    pub stats: Stats,
    pub fix: [f32; 8],
    pub duck_db: f32,
    /// The slot Unmask ducks for (u32::MAX for none).
    pub duck_key: u32,
}

impl TrackView {
    /// A track for tests and the advice logic.
    pub fn synthetic(name: &str, role: usize, priority: u32, stats: Stats) -> TrackView {
        TrackView {
            slot: 0,
            id: 0,
            name: name.into(),
            role,
            priority,
            mine: false,
            running: true,
            has_data: stats.lufs_long > -70.0,
            stats,
            fix: [0.0; 8],
            duck_db: 0.0,
            duck_key: u32::MAX,
        }
    }
}

/// Every live track, ordered by slot. `me` is the viewing instance's
/// `Shared` address (0 for none). Tracks without a name get their role's
/// name, numbered when it repeats.
pub fn snapshot(me: usize, now: u64) -> Vec<TrackView> {
    let mut out = Vec::new();
    for (i, s) in SLOTS.iter().enumerate() {
        let id = s.owner.load(Ordering::Acquire);
        if id == 0 {
            continue;
        }
        let pinned = s.pinned.load(Ordering::Relaxed);
        let hb = s.heartbeat.load(Ordering::Relaxed);
        if !pinned && now.saturating_sub(hb) > TIMEOUT_MS {
            continue;
        }
        let mut st = Stats {
            lufs_m: s.lufs_m.get(),
            lufs_s: s.lufs_s.get(),
            lufs_long: s.lufs_long.get(),
            peak: s.peak.get(),
            crest: s.crest.get(),
            width: s.width.get(),
            corr: s.corr.get(),
            low_corr: s.low_corr.get(),
            low_side: s.low_side.get(),
            sound: s.sound.load(Ordering::Relaxed),
            ..Stats::default()
        };
        for k in 0..BANDS {
            st.spec[k] = s.spec[k].get();
            st.spec_long[k] = s.spec_long[k].get();
        }
        let mut fixv = [0.0; 8];
        for (k, f) in fixv.iter_mut().enumerate() {
            *f = s.fix[k].get();
        }
        let running = pinned || now.saturating_sub(hb) <= IDLE_MS;
        out.push(TrackView {
            slot: i,
            id,
            name: s.name.lock().map(|n| n.clone()).unwrap_or_default(),
            role: (s.role.load(Ordering::Relaxed) as usize).min(ROLES.len() - 1),
            priority: s.priority.load(Ordering::Relaxed).clamp(1, 5),
            mine: me != 0 && s.shared_addr.load(Ordering::Relaxed) == me,
            running,
            has_data: st.lufs_long > -70.0,
            stats: st,
            fix: fixv,
            duck_db: s.duck_db.get(),
            duck_key: s.duck_key.load(Ordering::Relaxed),
        });
    }
    name_unnamed(&mut out);
    out
}

/// Give tracks without a name their role's name ("Guitar", "Guitar 2").
pub fn name_unnamed(tracks: &mut [TrackView]) {
    for i in 0..tracks.len() {
        if !tracks[i].name.is_empty() {
            continue;
        }
        let base = ROLES[tracks[i].role];
        let same = tracks
            .iter()
            .filter(|t| t.name.is_empty() && t.role == tracks[i].role)
            .count();
        let before = tracks[..i]
            .iter()
            .filter(|t| t.role == tracks[i].role && t.name.starts_with(base))
            .count();
        tracks[i].name = if same <= 1 && before == 0 {
            base.to_string()
        } else {
            format!("{base} {}", before + 1)
        };
    }
}

/// Register a track that only exists for tests and the editor pictures:
/// pinned (never times out), with the given measurements.
pub fn pin_track(name: &str, role: usize, priority: u32, stats: &Stats) -> Option<usize> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let slot = claim(id, now_ms())?;
    let s = &SLOTS[slot];
    s.clear();
    s.pinned.store(true, Ordering::Relaxed);
    s.role.store(role as u32, Ordering::Relaxed);
    s.priority.store(priority, Ordering::Relaxed);
    s.heartbeat.store(now_ms(), Ordering::Relaxed);
    s.fix[fix::FIXES_ON].set(1.0);
    s.fix[fix::WIDTH].set(100.0);
    s.publish(stats);
    if let Ok(mut n) = s.name.lock() {
        *n = name.to_string();
    }
    Some(slot)
}

/// Remove a pinned track.
pub fn unpin(slot: usize) {
    let s = &SLOTS[slot];
    if s.pinned.load(Ordering::Relaxed) {
        s.clear();
        s.owner.store(0, Ordering::Release);
    }
}

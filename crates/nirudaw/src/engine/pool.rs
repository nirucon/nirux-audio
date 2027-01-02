//! Worker threads for the audio thread: independent tracks of one slice
//! are processed in parallel (docs/NIRUDAW-DESIGN.md, "Worker threads").
//!
//! The pool is made off the audio thread (when a device opens) and only
//! handed tasks on it. Nothing here allocates, locks or does I/O on the
//! audio thread: a dispatch is a few atomic stores and, for a worker that
//! went to sleep, one `unpark` (a futex wake). Workers spin a little after
//! each job (the next slice usually comes within a few milliseconds) and
//! then park.
//!
//! Priority (1.15): the workers start real time at a low priority and
//! then follow the audio thread: at its first block the audio thread
//! reads its own priority and [`Pool::follow`] moves every worker to one
//! under it (clamped to `RLIMIT_RTPRIO`). Under PipeWire the callback
//! thread runs around 80 to 88, the kernel's interrupt threads at 50:
//! workers at a fixed low priority were preempted by every interrupt
//! thread while the audio thread waited on them.
//!
//! A job is a list of tasks (the program's tracks). Task `i` may start
//! once `Job::ready(i)`; the audio thread itself walks the tasks in order
//! (it mixes them, so the sums happen in exactly the single-thread order
//! and the result is bit-identical), claiming any it reaches first and
//! waiting for the ones a worker has.
//!
//! 1.16.2 quit fix: that wait is bounded. A worker runs one priority
//! under the audio thread; if both ever share a core, the audio thread
//! spinning on the worker's task keeps the worker from running at all
//! (it cannot be moved: it is pinned to its core), and neither returns.
//! On studio (6 cores, 5 pinned workers, the audio thread allowed on all
//! 6) NIRUDAW 1.16.1 hung like that at quit: PipeWire's data loop spun
//! in the callback, one worker stood runnable inside a track, and
//! `jack_deactivate` waited for the data loop for ever. Now the audio
//! thread keeps to the cores no worker is pinned to
//! ([`Pool::audio_cpus`]), and a wait longer than [`STALL_SPIN_NS`]
//! naps between looks ([`NAP_NS`]), which gives the core to a held-up
//! worker. When that worker barely ran meanwhile (its CPU time), the
//! wait counts as a stall ([`Pool::stalls`]) and the audio thread then
//! leaves the workers alone for a while; a worker that is only busy with
//! a heavy track never counts.
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{JoinHandle, Thread};

/// The most tasks in one job (the engine's track limit).
pub const MAX_TASKS: usize = super::rt::MAX_TRACKS;
/// The most worker threads.
pub const MAX_WORKERS: usize = 15;
/// How long a worker spins for the next job before it parks.
const SPIN_NS: u64 = 20_000;
/// How long the audio thread spins on a task a worker has (or on a
/// worker leaving the job) before it starts to nap between looks. A
/// track seldom takes a millisecond; past this the block is late anyway.
pub const STALL_SPIN_NS: u64 = 1_000_000;
/// One nap of a stalled wait (a sleep gives the core to a worker held
/// up on it).
pub const NAP_NS: i64 = 20_000;
/// While it naps, the audio thread looks this often whether the worker
/// it waits for runs at all (its CPU time); under `HELD_SHARE` of the
/// time it counts as held up (a stall). A worker that is only busy (a
/// heavy track) runs all the time and never counts.
const HELD_LOOK_NS: u64 = 2_000_000;
const HELD_SHARE: f64 = 0.1;
/// `Shared::owner` of a task the audio thread runs.
const AUDIO: usize = usize::MAX;
/// No CPU-time clock (thread clocks are negative numbers on Linux).
const NO_CLOCK: i32 = i32::MAX;

/// What a job tells the workers.
pub trait Job: Sync {
    /// The number of tasks.
    fn tasks(&self) -> usize;
    /// Whether task `i` may run now.
    fn ready(&self, i: usize) -> bool;
    /// Run task `i` (exactly once per job).
    fn run(&self, i: usize);
}

/// A job's address, as the workers see it.
struct JobRef(*const (dyn Job + 'static));

struct Shared {
    epoch: AtomicU64,
    stop: AtomicBool,
    /// The current job (null: none).
    job: AtomicPtr<JobRef>,
    /// Workers inside the current job.
    busy: AtomicUsize,
    claimed: [AtomicBool; MAX_TASKS],
    done: [AtomicBool; MAX_TASKS],
    parked: [AtomicBool; MAX_WORKERS],
    /// Waits of the audio thread in which the worker it waited for did
    /// not run (held up), a counter.
    stalls: AtomicU64,
    /// Waits of the audio thread long enough to nap, a counter (tests).
    naps: AtomicU64,
    /// Which worker took each task (`AUDIO`: the audio thread).
    owner: [AtomicUsize; MAX_TASKS],
    /// Each worker's CPU-time clock (`pthread_getcpuclockid`; `NO_CLOCK`:
    /// none).
    clocks: [AtomicI32; MAX_WORKERS],
    /// The SCHED_FIFO priority the workers should have (0: the normal
    /// class); each worker applies a change itself when it wakes.
    want: AtomicI32,
    /// Each worker's priority now (0: the normal class).
    prio: [AtomicI32; MAX_WORKERS],
    /// The last `want` each worker tried (it asks once per value).
    tried: [AtomicI32; MAX_WORKERS],
    /// Allocations the workers made inside jobs (tests).
    #[cfg(test)]
    allocs: AtomicU64,
}

pub struct Pool {
    shared: Arc<Shared>,
    threads: Vec<(Thread, JoinHandle<()>)>,
    /// Follow the audio thread's priority (off with `NIRUDAW_DSP_PRIO`).
    follows: bool,
    /// `RLIMIT_RTPRIO` when the pool was made (None: unlimited).
    limit: Option<i32>,
    /// The CPUs for the audio thread: the group's, less the cores the
    /// workers are pinned to (empty: not pinned).
    audio: Vec<usize>,
    /// 1.17: `audio` shares no CPU with a worker's own core.
    disjoint: bool,
}

/// The real-time priority for the workers from `NIRUDAW_DSP_PRIO` (a
/// number 1 to 99: fixed, they do not follow the audio thread; 0: the
/// normal class). None: follow the audio thread.
pub fn fixed_priority() -> Option<i32> {
    std::env::var("NIRUDAW_DSP_PRIO")
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok())
        .map(|p| p.clamp(0, 99))
}

/// The workers' priority for an audio thread at `audio` (SCHED_FIFO
/// priority): one under it, so the audio thread and the sound server's
/// own threads come first on a shared core, and at most the
/// `RLIMIT_RTPRIO` the session allows (`limit`; None: no limit, as for
/// root). At least 1.
pub fn worker_priority(audio: i32, limit: Option<i32>) -> i32 {
    let p = (audio - 1).max(1);
    match limit {
        Some(l) if l >= 1 => p.min(l),
        _ => p,
    }
}

/// 1.21 perf: `RLIMIT_RTPRIO` of this process, (soft, hard); None when
/// unlimited. A failed call reads as (0, 0).
pub fn rtprio_limits() -> (Option<i32>, Option<i32>) {
    let mut r = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes the local struct.
    if unsafe { libc::getrlimit(libc::RLIMIT_RTPRIO, &mut r) } != 0 {
        return (Some(0), Some(0));
    }
    let v = |x: libc::rlim_t| (x != libc::RLIM_INFINITY).then(|| x.min(99) as i32);
    (v(r.rlim_cur), v(r.rlim_max))
}

/// `RLIMIT_RTPRIO` (soft) of this process; None when unlimited.
pub fn rtprio_limit() -> Option<i32> {
    let mut r = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes the local struct.
    if unsafe { libc::getrlimit(libc::RLIMIT_RTPRIO, &mut r) } != 0 {
        return Some(0);
    }
    if r.rlim_cur == libc::RLIM_INFINITY {
        None
    } else {
        Some(r.rlim_cur.min(99) as i32)
    }
}

impl Pool {
    /// `n` workers (at most `MAX_WORKERS`), real time at `priority` when
    /// the system allows it. None for 0 or when no thread starts. They
    /// follow the audio thread's priority from its first block
    /// ([`Pool::follow`]) unless `NIRUDAW_DSP_PRIO` fixes it.
    pub fn new(n: usize, priority: i32) -> Option<Pool> {
        Pool::named(n, priority, "nirudaw-dsp")
    }

    /// `new` with the threads named `name` and a number (1.18 antic: the
    /// anticipative renderer's helpers, `nirudaw-ahd`).
    pub fn named(n: usize, priority: i32, name: &str) -> Option<Pool> {
        let fixed = fixed_priority();
        let priority = fixed.unwrap_or(priority);
        let n = n.min(MAX_WORKERS);
        if n == 0 {
            return None;
        }
        let shared = Arc::new(Shared {
            epoch: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            job: AtomicPtr::new(std::ptr::null_mut()),
            busy: AtomicUsize::new(0),
            claimed: std::array::from_fn(|_| AtomicBool::new(true)),
            done: std::array::from_fn(|_| AtomicBool::new(true)),
            parked: std::array::from_fn(|_| AtomicBool::new(false)),
            stalls: AtomicU64::new(0),
            naps: AtomicU64::new(0),
            owner: std::array::from_fn(|_| AtomicUsize::new(AUDIO)),
            clocks: std::array::from_fn(|_| AtomicI32::new(NO_CLOCK)),
            want: AtomicI32::new(priority.max(0)),
            prio: std::array::from_fn(|_| AtomicI32::new(0)),
            tried: std::array::from_fn(|_| AtomicI32::new(priority.max(0))),
            #[cfg(test)]
            allocs: AtomicU64::new(0),
        });
        let tried = Arc::new(AtomicUsize::new(0));
        let mut threads = Vec::new();
        // 1.5.2 perf-dsp: one worker per physical core of the fast cache
        // group (engine/topo.rs). A real-time worker keeps to its own
        // core; one in the normal class may move within the group, so a
        // busy core never holds it up.
        let plan = super::topo::pinning().then(|| super::topo::machine().plan(Some(n)));
        for k in 0..n {
            let s = shared.clone();
            let tr = tried.clone();
            let own = plan
                .as_ref()
                .and_then(|p| p.workers.get(k))
                .and_then(|w| super::topo::Mask::new(w));
            let group = plan.as_ref().and_then(|p| super::topo::Mask::new(&p.audio));
            let h = std::thread::Builder::new()
                .name(format!("{name}{}", k + 1))
                .spawn(move || {
                    let rt = realtime(priority);
                    s.prio[k].store(if rt { priority } else { 0 }, Ordering::SeqCst);
                    if let Some(m) = if rt { own.or(group) } else { group } {
                        m.apply();
                    }
                    s.clocks[k].store(own_cpu_clock(), Ordering::SeqCst);
                    tr.fetch_add(1, Ordering::Release);
                    worker(&s, k)
                });
            match h {
                Ok(h) => threads.push((h.thread().clone(), h)),
                Err(_) => break,
            }
        }
        if threads.is_empty() {
            return None;
        }
        // Wait (briefly) until every worker has asked for its class.
        let t = std::time::Instant::now();
        while tried.load(Ordering::Acquire) < threads.len()
            && t.elapsed() < std::time::Duration::from_millis(100)
        {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let audio = plan
            .as_ref()
            .map(|p| super::topo::audio_cpus(p, threads.len()))
            .unwrap_or_default();
        let disjoint = plan
            .as_ref()
            .is_some_and(|p| super::topo::kept_apart(p, threads.len()));
        Some(Pool {
            shared,
            threads,
            follows: fixed.is_none(),
            limit: rtprio_limit(),
            audio,
            disjoint,
        })
    }

    pub fn workers(&self) -> usize {
        self.threads.len()
    }

    /// The CPUs the audio thread should keep to: none a worker is pinned
    /// to (empty: no pinning).
    pub fn audio_cpus(&self) -> &[usize] {
        &self.audio
    }

    /// 1.17: whether an audio thread kept to [`Pool::audio_cpus`] can never
    /// share a core with a worker: the workers are real time (each on its
    /// own core) and none of their cores is the audio thread's. Then a
    /// worker the audio thread waits for cannot be waiting for the audio
    /// thread's core (1.16.1's quit hang), and a wait that looks held up
    /// is the machine (another real-time thread on the worker's core, or
    /// a late reading of its CPU time), not an inversion.
    pub fn apart(&self) -> bool {
        self.disjoint && self.realtime()
    }

    /// The audio thread's CPU set (None: not pinned).
    pub fn audio_mask(&self) -> Option<super::topo::Mask> {
        super::topo::Mask::new(&self.audio)
    }

    /// Waits so far in which the worker the audio thread waited for did
    /// not run (held up).
    pub fn stalls(&self) -> u64 {
        self.shared.stalls.load(Ordering::Relaxed)
    }

    /// Every worker runs in the real-time class (SCHED_FIFO).
    pub fn realtime(&self) -> bool {
        self.min_priority() > 0
    }

    /// The lowest priority of the workers (0: one is in the normal
    /// class).
    pub fn min_priority(&self) -> i32 {
        (0..self.threads.len())
            .map(|k| self.shared.prio[k].load(Ordering::Relaxed))
            .min()
            .unwrap_or(0)
    }

    /// The audio thread runs real time at `audio`: move the workers to
    /// [`worker_priority`] (each worker applies it itself, at once if it
    /// sleeps). Called on the audio thread: atomic stores and, for a
    /// parked worker, one futex wake. A worker the system refuses keeps
    /// the priority it has. No change with `NIRUDAW_DSP_PRIO`.
    pub fn follow(&self, audio: i32) {
        if !self.follows || audio <= 0 {
            return;
        }
        let p = worker_priority(audio, self.limit);
        if self.shared.want.swap(p, Ordering::SeqCst) != p {
            for (t, _) in &self.threads {
                t.unpark();
            }
        }
    }

    /// Run `job` with the workers: `main` runs on this (the audio) thread
    /// and gets a [`Lane`] to claim and wait on tasks; every task must be
    /// claimed (run) by the time `main` returns. Returns when no worker
    /// is inside the job any more.
    pub fn run<R>(&self, job: &(dyn Job + '_), main: impl FnOnce(&Lane) -> R) -> R {
        let s = &*self.shared;
        let n = job.tasks().min(MAX_TASKS);
        for i in 0..n {
            s.claimed[i].store(false, Ordering::Relaxed);
            s.done[i].store(false, Ordering::Relaxed);
        }
        // SAFETY: the pointer is only used while this call runs: it is
        // taken back below and this waits until no worker holds it.
        let jr = JobRef(unsafe {
            std::mem::transmute::<*const (dyn Job + '_), *const (dyn Job + 'static)>(job)
        });
        s.job
            .store(&jr as *const JobRef as *mut JobRef, Ordering::SeqCst);
        s.epoch.fetch_add(1, Ordering::SeqCst);
        for (k, (t, _)) in self.threads.iter().enumerate() {
            if s.parked[k].load(Ordering::SeqCst) {
                t.unpark();
            }
        }
        let lane = Lane { s, job, n };
        let r = main(&lane);
        s.job.store(std::ptr::null_mut(), Ordering::SeqCst);
        wait_until(s, || s.busy.load(Ordering::SeqCst) == 0, || false, NO_CLOCK);
        r
    }

    /// Allocations the workers made inside jobs so far (tests).
    #[cfg(test)]
    pub fn worker_allocs(&self) -> u64 {
        self.shared.allocs.load(Ordering::Relaxed)
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for (t, _) in &self.threads {
            t.unpark();
        }
        for (_, h) in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

/// The audio thread's handle on a running job.
pub struct Lane<'a> {
    s: &'a Shared,
    job: &'a (dyn Job + 'a),
    n: usize,
}

impl Lane<'_> {
    /// Task `i` is done when this returns: run here if no worker took it
    /// yet, else wait for it (running other ready tasks meanwhile when
    /// `help`).
    pub fn finish(&self, i: usize, help: bool) {
        let s = self.s;
        if !s.claimed[i].swap(true, Ordering::AcqRel) {
            s.owner[i].store(AUDIO, Ordering::Release);
            self.job.run(i);
            s.done[i].store(true, Ordering::Release);
            return;
        }
        let owner = s.owner[i].load(Ordering::Acquire);
        let clock = if owner < MAX_WORKERS {
            s.clocks[owner].load(Ordering::Relaxed)
        } else {
            NO_CLOCK
        };
        wait_until(
            s,
            || s.done[i].load(Ordering::Acquire),
            || help && self.steal(i + 1),
            clock,
        );
    }

    /// Run one ready task from `from` on; whether one ran.
    fn steal(&self, from: usize) -> bool {
        let s = self.s;
        for k in from..self.n {
            if !s.claimed[k].load(Ordering::Relaxed)
                && self.job.ready(k)
                && !s.claimed[k].swap(true, Ordering::AcqRel)
            {
                s.owner[k].store(AUDIO, Ordering::Release);
                self.job.run(k);
                s.done[k].store(true, Ordering::Release);
                return true;
            }
        }
        false
    }
}

fn worker(s: &Shared, k: usize) {
    let _guard = niruaudio::dsp::DenormalGuard::new();
    let mut seen = s.epoch.load(Ordering::SeqCst);
    loop {
        // Wait for the next job: spin a little, then sleep.
        let t0 = now_ns();
        loop {
            if s.stop.load(Ordering::SeqCst) {
                return;
            }
            retune(s, k);
            let e = s.epoch.load(Ordering::SeqCst);
            if e != seen {
                seen = e;
                break;
            }
            if now_ns().saturating_sub(t0) < SPIN_NS {
                std::hint::spin_loop();
                continue;
            }
            s.parked[k].store(true, Ordering::SeqCst);
            if s.epoch.load(Ordering::SeqCst) == seen
                && !s.stop.load(Ordering::SeqCst)
                && s.want.load(Ordering::SeqCst) == s.tried[k].load(Ordering::SeqCst)
            {
                std::thread::park();
            }
            s.parked[k].store(false, Ordering::SeqCst);
        }
        s.busy.fetch_add(1, Ordering::SeqCst);
        let p = s.job.load(Ordering::SeqCst);
        if !p.is_null() {
            #[cfg(test)]
            let before = crate::alloc_count::this_thread();
            // SAFETY: `Pool::run` keeps the job alive until `busy` is 0.
            let job = unsafe { &*(*p).0 };
            work(s, job, k);
            #[cfg(test)]
            s.allocs.fetch_add(
                crate::alloc_count::this_thread() - before,
                Ordering::Relaxed,
            );
        }
        s.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Take ready tasks while there are any. A task that is not ready yet
/// (a bus waiting for its tracks to be mixed) is left to the audio
/// thread, which reaches it in order: a worker never spins on it.
fn work(s: &Shared, job: &dyn Job, w: usize) {
    let n = job.tasks().min(MAX_TASKS);
    let mut first = 0;
    loop {
        let mut ran = false;
        let mut k = first;
        while k < n {
            if s.claimed[k].load(Ordering::Relaxed) {
                if k == first {
                    first = k + 1;
                }
                k += 1;
                continue;
            }
            if job.ready(k) && !s.claimed[k].swap(true, Ordering::AcqRel) {
                // Before the task runs: the audio thread reads it only
                // after it found the task claimed.
                s.owner[k].store(w, Ordering::Release);
                job.run(k);
                s.done[k].store(true, Ordering::Release);
                ran = true;
                break;
            }
            k += 1;
        }
        if !ran {
            return;
        }
    }
}

/// Wait (on the audio thread) until `done`, running `help` meanwhile
/// (true: it did some work). Spins for [`STALL_SPIN_NS`], then naps
/// [`NAP_NS`] between looks: never an endless spin on a thread that may
/// be waiting for this core. `clock` is the CPU-time clock of the worker
/// waited for (`NO_CLOCK`: none): when it barely runs while this naps, the wait
/// counts as one stall.
fn wait_until(
    s: &Shared,
    mut done: impl FnMut() -> bool,
    mut help: impl FnMut() -> bool,
    clock: i32,
) {
    if done() {
        return;
    }
    let t0 = now_ns();
    let mut napping = false;
    let mut stalled = false;
    let mut k: u32 = 0;
    let (mut look_at, mut cpu_at) = (0u64, 0u64);
    loop {
        if done() {
            return;
        }
        if help() {
            continue;
        }
        if !napping {
            k = k.wrapping_add(1);
            if k % 32 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let now = now_ns();
            if look_at == 0 && clock != NO_CLOCK {
                // A wait past a few spins: note the worker's CPU time.
                look_at = now;
                cpu_at = cpu_ns(clock);
            }
            if now.saturating_sub(t0) < STALL_SPIN_NS {
                std::hint::spin_loop();
                continue;
            }
            napping = true;
            s.naps.fetch_add(1, Ordering::Relaxed);
            if clock != NO_CLOCK {
                // Did the worker run while this spun?
                let wall = now.saturating_sub(look_at);
                let ran = cpu_ns(clock).saturating_sub(cpu_at);
                if wall >= STALL_SPIN_NS / 2 && (ran as f64) < wall as f64 * HELD_SHARE {
                    stalled = true;
                    s.stalls.fetch_add(1, Ordering::Relaxed);
                }
            }
            look_at = now_ns();
            cpu_at = cpu_ns(clock);
        }
        nap(NAP_NS);
        if clock != NO_CLOCK && !stalled {
            let now = now_ns();
            let wall = now.saturating_sub(look_at);
            if wall >= HELD_LOOK_NS {
                let ran = cpu_ns(clock).saturating_sub(cpu_at);
                if (ran as f64) < wall as f64 * HELD_SHARE {
                    stalled = true;
                    s.stalls.fetch_add(1, Ordering::Relaxed);
                }
                look_at = now;
                cpu_at = cpu_ns(clock);
            }
        }
    }
}

/// The calling thread's CPU-time clock (`NO_CLOCK`: none).
fn own_cpu_clock() -> i32 {
    let mut id: libc::clockid_t = 0;
    // SAFETY: a query of the calling thread into a local.
    if unsafe { libc::pthread_getcpuclockid(libc::pthread_self(), &mut id) } == 0 && id != NO_CLOCK
    {
        id
    } else {
        NO_CLOCK
    }
}

/// A thread's CPU time (ns) on clock `id` (0 when unknown).
fn cpu_ns(id: i32) -> u64 {
    if id == NO_CLOCK {
        return 0;
    }
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: plain clock read into a local.
    if unsafe { libc::clock_gettime(id, &mut ts) } != 0 {
        return 0;
    }
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// Sleep `ns` nanoseconds (a system call; no allocation).
fn nap(ns: i64) {
    let ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: ns as libc::c_long,
    };
    // SAFETY: a valid timespec; the remainder is not wanted.
    unsafe { libc::nanosleep(&ts, std::ptr::null_mut()) };
}

fn now_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: plain clock read into a local.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

/// Apply a new wanted priority on worker `k` (its own thread, between
/// jobs), once per value. Refused (a lower limit than asked for): the
/// worker keeps the class it has.
fn retune(s: &Shared, k: usize) {
    let want = s.want.load(Ordering::SeqCst);
    if s.tried[k].swap(want, Ordering::SeqCst) == want || want <= 0 {
        return;
    }
    if realtime(want) {
        s.prio[k].store(want, Ordering::SeqCst);
    }
}

/// Ask for SCHED_FIFO at `priority` for this thread (whether it worked).
fn realtime(priority: i32) -> bool {
    if priority <= 0 {
        return false;
    }
    // SAFETY: plain pthread calls on the current thread.
    unsafe {
        let param = libc::sched_param {
            sched_priority: priority,
        };
        libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &param) == 0
    }
}

/// Whether the calling thread runs in a real-time class.
pub fn this_thread_realtime() -> bool {
    this_thread_priority() > 0
}

/// The calling thread's real-time priority (SCHED_FIFO or SCHED_RR;
/// 0: the normal class). Two system calls.
///
/// 1.15.1: asks the kernel (`sched_getscheduler(0)`, `sched_getparam(0)`:
/// pid 0 is the calling thread). `pthread_getschedparam` answers from
/// glibc's copy in the thread descriptor, filled at its first call and
/// never again: a thread raised from outside afterwards (rtkit, which
/// PipeWire asks for its data loop) still read as the normal class, so
/// NIRUDAW 1.15 said "not real time" on a FIFO 83 thread and the workers
/// never followed it.
///
/// The kernel also reports `SCHED_RESET_ON_FORK` in the policy, and
/// PipeWire's module-rt and rtkit both set it: compared as it came, a
/// FIFO thread never matched `SCHED_FIFO`. [`rt_priority`] drops it.
pub fn this_thread_priority() -> i32 {
    let policy = this_thread_policy();
    if !is_rt_policy(policy) {
        return 0;
    }
    let mut param = libc::sched_param { sched_priority: 0 };
    // SAFETY: a plain query of the calling thread into a local.
    if unsafe { libc::sched_getparam(0, &mut param) } != 0 {
        return 0;
    }
    rt_priority(policy, param.sched_priority)
}

/// The calling thread's scheduling policy as the kernel has it, without
/// the `SCHED_RESET_ON_FORK` flag (-1: the query failed).
pub fn this_thread_policy() -> i32 {
    // SAFETY: a plain query of the calling thread.
    let p = unsafe { libc::sched_getscheduler(0) };
    if p < 0 {
        p
    } else {
        p & !libc::SCHED_RESET_ON_FORK
    }
}

fn is_rt_policy(policy: i32) -> bool {
    let p = policy & !libc::SCHED_RESET_ON_FORK;
    p == libc::SCHED_FIFO || p == libc::SCHED_RR
}

/// The real-time priority for a policy (the kernel's value, with or
/// without `SCHED_RESET_ON_FORK`) and its priority: 0 for a class that
/// is not real time, else at least 1.
pub fn rt_priority(policy: i32, priority: i32) -> i32 {
    if policy >= 0 && is_rt_policy(policy) {
        priority.max(1)
    } else {
        0
    }
}

/// Worker threads by default: one per physical fast core of one cache
/// group, less one for the audio thread, at most 7 (engine/topo.rs;
/// 1.5.2 perf-dsp, was one less than the logical CPUs).
pub fn auto_workers() -> usize {
    super::topo::machine().plan(None).workers.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    struct Count {
        hits: Vec<AtomicU32>,
        order: AtomicUsize,
        /// Task i waits for `mixed >= wait[i]`.
        wait: Vec<usize>,
        mixed: AtomicUsize,
    }

    impl Job for Count {
        fn tasks(&self) -> usize {
            self.hits.len()
        }
        fn ready(&self, i: usize) -> bool {
            self.mixed.load(Ordering::Acquire) >= self.wait[i]
        }
        fn run(&self, i: usize) {
            assert!(self.ready(i));
            self.hits[i].fetch_add(1, Ordering::Relaxed);
            self.order.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn the_reset_on_fork_flag_still_reads_as_real_time() {
        // PipeWire's data loop: `chrt -p` says SCHED_FIFO|SCHED_RESET_ON_FORK.
        let fifo = libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK;
        assert_eq!(rt_priority(fifo, 88), 88);
        assert_eq!(
            rt_priority(libc::SCHED_RR | libc::SCHED_RESET_ON_FORK, 20),
            20
        );
        assert_eq!(rt_priority(libc::SCHED_FIFO, 0), 1);
        assert_eq!(
            rt_priority(libc::SCHED_OTHER | libc::SCHED_RESET_ON_FORK, 0),
            0
        );
        assert_eq!(rt_priority(libc::SCHED_BATCH, 0), 0);
        assert_eq!(rt_priority(-1, 50), 0);
    }

    #[test]
    fn a_class_set_from_outside_is_seen_after_an_earlier_read() {
        // rtkit changes a thread from another process; glibc's
        // pthread_getschedparam kept its first answer. The kernel's
        // answer follows. (SCHED_BATCH needs no privilege; real time
        // would.)
        let (tx, rx) = std::sync::mpsc::channel::<libc::pid_t>();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let h = std::thread::spawn(move || {
            let mut pol = 0;
            let mut prm = libc::sched_param { sched_priority: 0 };
            // SAFETY: a plain query of this thread (fills glibc's copy).
            unsafe { libc::pthread_getschedparam(libc::pthread_self(), &mut pol, &mut prm) };
            assert_eq!(this_thread_policy(), libc::SCHED_OTHER);
            // SAFETY: gettid has no arguments.
            tx.send(unsafe { libc::gettid() }).unwrap();
            go_rx.recv().unwrap();
            // SAFETY: as above.
            unsafe { libc::pthread_getschedparam(libc::pthread_self(), &mut pol, &mut prm) };
            (pol, this_thread_policy(), this_thread_priority())
        });
        let tid = rx.recv().unwrap();
        let prm = libc::sched_param { sched_priority: 0 };
        // SAFETY: moves the test's own thread to the batch class.
        let r = unsafe {
            libc::sched_setscheduler(tid, libc::SCHED_BATCH | libc::SCHED_RESET_ON_FORK, &prm)
        };
        assert_eq!(r, 0);
        go_tx.send(()).unwrap();
        let (glibc, kernel, prio) = h.join().unwrap();
        assert_eq!(
            kernel,
            libc::SCHED_BATCH,
            "the kernel's class, flag dropped"
        );
        assert_eq!(prio, 0);
        // What 1.15 relied on: glibc still answers the first class.
        assert_eq!(glibc, libc::SCHED_OTHER);
    }

    #[test]
    fn worker_priority_is_one_under_the_audio_thread_within_the_limit() {
        assert_eq!(worker_priority(83, None), 82);
        assert_eq!(worker_priority(83, Some(95)), 82);
        assert_eq!(worker_priority(83, Some(70)), 70);
        assert_eq!(worker_priority(20, Some(95)), 19);
        assert_eq!(worker_priority(1, None), 1);
        // A limit of 0 says nothing (root, CAP_SYS_NICE): ask anyway.
        assert_eq!(worker_priority(50, Some(0)), 49);
    }

    #[test]
    fn following_the_audio_thread_keeps_the_pool_working() {
        // Made in the normal class; asking for real time may be refused
        // (a test runner has no RLIMIT_RTPRIO): the workers keep their
        // class, still run every task and still go to sleep.
        let pool = Pool::new(3, 0).unwrap();
        assert_eq!(pool.min_priority(), 0);
        pool.follow(60);
        let job = Count {
            hits: (0..40).map(|_| AtomicU32::new(0)).collect(),
            order: AtomicUsize::new(0),
            wait: vec![0; 40],
            mixed: AtomicUsize::new(0),
        };
        for _ in 0..200 {
            for h in &job.hits {
                h.store(0, Ordering::Relaxed);
            }
            pool.run(&job, |lane| {
                for i in 0..40 {
                    lane.finish(i, true);
                }
            });
            assert!(job.hits.iter().all(|h| h.load(Ordering::Relaxed) == 1));
        }
        let p = pool.min_priority();
        assert!(p == 0 || p == worker_priority(60, rtprio_limit()), "{p}");
        // Every worker parks again (none spins on a refused change).
        let t = std::time::Instant::now();
        while (0..pool.workers()).any(|k| !pool.shared.parked[k].load(Ordering::SeqCst)) {
            assert!(t.elapsed() < std::time::Duration::from_secs(2));
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// A task a worker has taken and only finishes once the audio
    /// thread gives way (the inversion of studio's quit hang, simulated:
    /// the worker stands until the waiting thread naps).
    struct HeldUp<'a> {
        naps: &'a AtomicU64,
        started: AtomicBool,
        timed_out: AtomicBool,
        ran: [AtomicU32; 2],
        /// The longest the spinning worker was away from its loop (ns):
        /// the machine gave its core to another thread.
        gap: AtomicU64,
        /// When the task ended (`now_ns`).
        ended: AtomicU64,
    }

    /// A worker that spins counts as running (never held up) only while
    /// the machine lets it run: on a loaded test machine (the runner's
    /// other tests, a build) a thread in the normal class can be off its
    /// core for milliseconds, also between the end of its task and the
    /// store that marks it done, and the audio thread then rightly counts
    /// a stall. The timing tests check their claim on rounds in which the
    /// worker was never away from its loop longer than this and the audio
    /// thread saw the task done within this of its end, and try again
    /// otherwise.
    const AWAY_NS: u64 = 200_000;
    /// Rounds a timing test tries for one in which the machine let the
    /// worker run.
    const ROUNDS: usize = 40;

    /// `f` returns None for a round the machine disturbed (the worker was
    /// away, see `AWAY_NS`), else the round's result. The first clean
    /// round's result; None (reported) when no round was clean.
    fn clean_round<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> Option<T> {
        for _ in 0..ROUNDS {
            if let Some(r) = f() {
                return Some(r);
            }
        }
        eprintln!("{what}: the machine never let the worker run undisturbed in {ROUNDS} rounds (too loaded); not checked");
        None
    }

    /// Spin from `t` (`now_ns`, taken before the task said it started)
    /// until `until()` or `limit`, noting the longest time away from the
    /// loop in `gap`.
    fn spin_noting_gaps(
        gap: &AtomicU64,
        t: u64,
        limit: u64,
        mut until: impl FnMut() -> bool,
    ) -> bool {
        let mut last = t;
        let cpu0 = own_cpu_ns();
        let done = loop {
            let now = now_ns();
            gap.fetch_max(now - last, Ordering::Relaxed);
            last = now;
            if until() {
                break true;
            }
            if now - t > limit {
                break false;
            }
            std::hint::spin_loop();
        };
        // Its own CPU time against the wall time: time off the core the
        // loop did not see counts as a gap too.
        let wall = now_ns() - t;
        let away = wall.saturating_sub(own_cpu_ns() - cpu0);
        gap.fetch_max(away, Ordering::Relaxed);
        done
    }

    /// The calling thread's CPU time (ns).
    fn own_cpu_ns() -> u64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: plain clock read into a local.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
    }

    impl Job for HeldUp<'_> {
        fn tasks(&self) -> usize {
            2
        }
        fn ready(&self, _: usize) -> bool {
            true
        }
        fn run(&self, i: usize) {
            self.ran[i].fetch_add(1, Ordering::Relaxed);
            if i != 0 {
                return;
            }
            let t = now_ns();
            self.started.store(true, Ordering::SeqCst);
            let naps = self.naps;
            if !spin_noting_gaps(&self.gap, t, 5_000_000_000, || {
                naps.load(Ordering::Relaxed) != 0
            }) {
                self.timed_out.store(true, Ordering::SeqCst);
            }
            self.ended.store(now_ns(), Ordering::SeqCst);
        }
    }

    #[test]
    fn a_held_up_worker_makes_the_audio_thread_nap_not_spin_for_ever() {
        clean_round("held-up worker", || {
            let pool = Pool::new(1, 0).unwrap();
            let job = HeldUp {
                naps: &pool.shared.naps,
                started: AtomicBool::new(false),
                timed_out: AtomicBool::new(false),
                ran: [AtomicU32::new(0), AtomicU32::new(0)],
                gap: AtomicU64::new(0),
                ended: AtomicU64::new(0),
            };
            let t = std::time::Instant::now();
            let mut stalls = 0;
            let mut late = 0;
            pool.run(&job, |lane| {
                // Let the worker take task 0 first.
                while !job.started.load(Ordering::SeqCst)
                    && t.elapsed() < std::time::Duration::from_secs(2)
                {
                    std::hint::spin_loop();
                }
                lane.finish(0, false);
                late = now_ns().saturating_sub(job.ended.load(Ordering::SeqCst));
                stalls = pool.stalls();
                lane.finish(1, false);
            });
            // Whatever the load: the audio thread gave way (the worker only
            // finishes once it naps) and every task ran once.
            assert!(job.started.load(Ordering::SeqCst), "the worker took task 0");
            assert!(
                !job.timed_out.load(Ordering::SeqCst),
                "the audio thread never gave way"
            );
            assert!(pool.shared.naps.load(Ordering::Relaxed) >= 1);
            assert!(t.elapsed() < std::time::Duration::from_secs(2));
            assert!(job.ran.iter().all(|r| r.load(Ordering::Relaxed) == 1));
            // It ran (spinning) all the while: busy, not held up. Only
            // when the machine let it run.
            if job.gap.load(Ordering::Relaxed) > AWAY_NS || late > AWAY_NS {
                return None;
            }
            assert_eq!(stalls, 0);
            Some(())
        });
    }

    /// Task 0 on a worker, `stop` long: sleeping (the worker does not
    /// run, as when it is held up) or spinning (a heavy track).
    struct Long {
        sleep: bool,
        ms: u64,
        started: AtomicBool,
        /// The longest the spinning worker was away from its loop (ns).
        gap: AtomicU64,
        /// When the task ended (`now_ns`).
        ended: AtomicU64,
    }

    impl Job for Long {
        fn tasks(&self) -> usize {
            2
        }
        fn ready(&self, _: usize) -> bool {
            true
        }
        fn run(&self, i: usize) {
            if i != 0 {
                return;
            }
            let t = now_ns();
            self.started.store(true, Ordering::SeqCst);
            if self.sleep {
                std::thread::sleep(std::time::Duration::from_millis(self.ms));
            } else {
                spin_noting_gaps(&self.gap, t, self.ms * 1_000_000, || false);
            }
            self.ended.store(now_ns(), Ordering::SeqCst);
        }
    }

    /// Task 0 of a `Long` on the one worker: (stalls, naps) of the audio
    /// thread's wait for it (the wait for the pool to empty afterwards
    /// left out), and whether the machine disturbed the round: the
    /// spinning worker was away from its core, or its task was seen done
    /// late (`AWAY_NS`), or the wait for a task of no length took long
    /// enough to nap.
    fn run_long(sleep: bool, ms: u64) -> ((u64, u64), bool) {
        let pool = Pool::new(1, 0).unwrap();
        let job = Long {
            sleep,
            ms,
            started: AtomicBool::new(false),
            gap: AtomicU64::new(0),
            ended: AtomicU64::new(0),
        };
        let t = std::time::Instant::now();
        let mut seen = (0, 0);
        let (mut waited, mut late) = (0, 0);
        pool.run(&job, |lane| {
            while !job.started.load(Ordering::SeqCst)
                && t.elapsed() < std::time::Duration::from_secs(2)
            {
                std::hint::spin_loop();
            }
            let w0 = now_ns();
            lane.finish(0, false);
            let now = now_ns();
            waited = now - w0;
            late = now.saturating_sub(job.ended.load(Ordering::SeqCst));
            seen = (pool.stalls(), pool.shared.naps.load(Ordering::Relaxed));
            lane.finish(1, false);
        });
        assert!(job.started.load(Ordering::SeqCst), "the worker took task 0");
        let disturbed = if sleep {
            false
        } else if ms == 0 {
            waited >= STALL_SPIN_NS / 2
        } else {
            job.gap.load(Ordering::Relaxed) > AWAY_NS || late > AWAY_NS
        };
        (seen, disturbed)
    }

    #[test]
    fn a_worker_that_does_not_run_counts_as_a_stall_a_busy_one_does_not() {
        // Held up (not running) for 30 ms: one stall, one nap (however
        // busy the machine is: a sleeping worker never runs).
        let (seen, _) = run_long(true, 30);
        assert_eq!(seen, (1, 1));
        // Busy with a long track for 30 ms: naps, no stall (the workers
        // stay on).
        let r = clean_round("busy worker", || {
            let (seen, disturbed) = run_long(false, 30);
            (!disturbed).then_some(seen)
        });
        if let Some(seen) = r {
            assert_eq!(seen, (0, 1));
        }
        // A short task: no nap at all.
        let r = clean_round("short task", || {
            let (seen, disturbed) = run_long(false, 0);
            (!disturbed).then_some(seen)
        });
        if let Some(seen) = r {
            assert_eq!(seen, (0, 0));
        }
    }

    /// The real thing, with real-time threads on one CPU (needs root or
    /// RLIMIT_RTPRIO; `sudo TESTBIN --ignored --exact
    /// engine::pool::tests::a_worker_preempted_by_the_audio_thread_on_its_core_finishes`).
    /// NIRUDAW 1.16.1 spun here for ever (a watchdog ends the process
    /// with code 3 then).
    #[test]
    #[ignore]
    fn a_worker_preempted_by_the_audio_thread_on_its_core_finishes() {
        struct Preempted {
            started: AtomicBool,
            cpu: usize,
        }
        impl Job for Preempted {
            fn tasks(&self) -> usize {
                2
            }
            fn ready(&self, _: usize) -> bool {
                true
            }
            fn run(&self, i: usize) {
                if i != 0 {
                    return;
                }
                self.started.store(true, Ordering::SeqCst);
                // Move onto the audio thread's CPU: it spins there at a
                // higher priority, so this worker stops right here.
                super::super::topo::Mask::new(&[self.cpu]).unwrap().apply();
                let t = now_ns();
                while now_ns() - t < 200_000 {
                    std::hint::spin_loop();
                }
            }
        }
        let cpu = 1;
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(5));
            eprintln!("LIVELOCK: the audio thread spun on a preempted worker for 5 s");
            // SAFETY: ends the test process.
            unsafe { libc::_exit(3) };
        });
        let pool = Pool::new(1, 10).unwrap();
        assert!(pool.realtime(), "needs real-time rights (run as root)");
        super::super::topo::Mask::new(&[cpu]).unwrap().apply();
        assert!(realtime(20));
        let job = Preempted {
            started: AtomicBool::new(false),
            cpu,
        };
        pool.run(&job, |lane| {
            while !job.started.load(Ordering::SeqCst) {
                std::hint::spin_loop();
            }
            // Give the worker time to land on this CPU.
            let t = now_ns();
            while now_ns() - t < 2_000_000 {
                std::hint::spin_loop();
            }
            lane.finish(0, false);
            lane.finish(1, false);
        });
        assert!(pool.shared.naps.load(Ordering::Relaxed) >= 1);
        assert!(pool.stalls() >= 1, "held up, not busy");
        eprintln!("the worker finished; stalls {}", pool.stalls());
    }

    #[test]
    fn every_task_runs_once_and_dependent_ones_wait() {
        let pool = Pool::new(4, 0).unwrap();
        for round in 0..2000 {
            let n = 1 + round % 60;
            let job = Count {
                hits: (0..n).map(|_| AtomicU32::new(0)).collect(),
                order: AtomicUsize::new(0),
                wait: (0..n).map(|i| if i % 7 == 6 { i } else { 0 }).collect(),
                mixed: AtomicUsize::new(0),
            };
            pool.run(&job, |lane| {
                for i in 0..n {
                    lane.finish(i, i % 2 == 0);
                    job.mixed.store(i + 1, Ordering::Release);
                }
            });
            for h in &job.hits {
                assert_eq!(h.load(Ordering::Relaxed), 1);
            }
            if round % 500 == 0 {
                // Let the workers park, then wake them.
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }
}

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
//! A job is a list of tasks (the program's tracks). Task `i` may start
//! once `Job::ready(i)`; the audio thread itself walks the tasks in order
//! (it mixes them, so the sums happen in exactly the single-thread order
//! and the result is bit-identical), claiming any it reaches first and
//! waiting for the ones a worker has.
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{JoinHandle, Thread};

/// The most tasks in one job (the engine's track limit).
pub const MAX_TASKS: usize = super::rt::MAX_TRACKS;
/// The most worker threads.
pub const MAX_WORKERS: usize = 15;
/// How long a worker spins for the next job before it parks.
const SPIN_NS: u64 = 20_000;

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
    /// Allocations the workers made inside jobs (tests).
    #[cfg(test)]
    allocs: AtomicU64,
}

pub struct Pool {
    shared: Arc<Shared>,
    threads: Vec<(Thread, JoinHandle<()>)>,
    /// Every worker got the real-time class (SCHED_FIFO) it asked for.
    pub realtime: bool,
}

impl Pool {
    /// `n` workers (at most `MAX_WORKERS`), real time at `priority` when
    /// the system allows it. None for 0 or when no thread starts.
    pub fn new(n: usize, priority: i32) -> Option<Pool> {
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
            #[cfg(test)]
            allocs: AtomicU64::new(0),
        });
        let rt_ok = Arc::new(AtomicUsize::new(0));
        let tried = Arc::new(AtomicUsize::new(0));
        let mut threads = Vec::new();
        // 1.5.2 perf-dsp: one worker per physical core of the fast cache
        // group (engine/topo.rs). A real-time worker keeps to its own
        // core; one in the normal class may move within the group, so a
        // busy core never holds it up.
        let plan = super::topo::pinning().then(|| super::topo::machine().plan(Some(n)));
        for k in 0..n {
            let s = shared.clone();
            let ok = rt_ok.clone();
            let tr = tried.clone();
            let own = plan
                .as_ref()
                .and_then(|p| p.workers.get(k))
                .and_then(|w| super::topo::Mask::new(w));
            let group = plan.as_ref().and_then(|p| super::topo::Mask::new(&p.audio));
            let h = std::thread::Builder::new()
                .name(format!("nirudaw-dsp{}", k + 1))
                .spawn(move || {
                    let rt = realtime(priority);
                    if rt {
                        ok.fetch_add(1, Ordering::Relaxed);
                    }
                    if let Some(m) = if rt { own.or(group) } else { group } {
                        m.apply();
                    }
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
        let realtime = rt_ok.load(Ordering::Relaxed) == threads.len();
        Some(Pool {
            shared,
            threads,
            realtime,
        })
    }

    pub fn workers(&self) -> usize {
        self.threads.len()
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
        while s.busy.load(Ordering::SeqCst) != 0 {
            std::hint::spin_loop();
        }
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
            self.job.run(i);
            s.done[i].store(true, Ordering::Release);
            return;
        }
        while !s.done[i].load(Ordering::Acquire) {
            if !(help && self.steal(i + 1)) {
                std::hint::spin_loop();
            }
        }
    }

    /// Run one ready task from `from` on; whether one ran.
    fn steal(&self, from: usize) -> bool {
        let s = self.s;
        for k in from..self.n {
            if !s.claimed[k].load(Ordering::Relaxed)
                && self.job.ready(k)
                && !s.claimed[k].swap(true, Ordering::AcqRel)
            {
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
            if s.epoch.load(Ordering::SeqCst) == seen && !s.stop.load(Ordering::SeqCst) {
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
            work(s, job);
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
fn work(s: &Shared, job: &dyn Job) {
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

fn now_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: plain clock read into a local.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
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
    // SAFETY: a plain query of the current thread.
    let p = unsafe { libc::sched_getscheduler(0) };
    p == libc::SCHED_FIFO || p == libc::SCHED_RR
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

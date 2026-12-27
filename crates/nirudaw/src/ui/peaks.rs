//! Waveform overviews for the views, loaded on a worker thread
//! (`engine::media::Peaks::for_file_until`) and kept per media file. The
//! worker writes a byte to a pipe when one is ready, so the UI's poll
//! wakes. 1.7.0 perf: every request has a generation, so an overview of a
//! file that changed (or was forgotten) while it loaded is dropped; a
//! request only Edit waits for is cancelled when Edit moves to another
//! clip, also in the middle of building it; and a file is never asked
//! for twice while it loads.
use crate::engine::media::Peaks;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

/// Who waits for an overview: a request is cancelled only when no one
/// does any more.
pub type Who = u8;
/// Record, the clip tools and everything else: never cancelled.
pub const SHARED: Who = 1;
/// The Edit view's clip: cancelled when Edit shows another one.
pub const EDIT: Who = 2;

/// A request on its way: its generation, who waits, and its stop flag.
struct Pending {
    gen: u64,
    who: Who,
    stop: Arc<AtomicBool>,
}

struct Job {
    key: String,
    path: PathBuf,
    gen: u64,
    stop: Arc<AtomicBool>,
}

/// What the worker did (for tests and the probe).
#[derive(Default)]
pub struct Counts {
    /// Requests the worker started on.
    pub started: AtomicUsize,
    /// Requests it dropped, before or while building.
    pub cancelled: AtomicUsize,
    /// Requests it is done with (built, missing or dropped).
    pub taken: AtomicUsize,
}

pub struct PeakCache {
    map: HashMap<String, Arc<Peaks>>,
    missing: HashSet<String>,
    pending: HashMap<String, Pending>,
    gen: u64,
    /// Requests sent to the worker.
    sent: usize,
    tx: Option<mpsc::Sender<Job>>,
    rx: mpsc::Receiver<(String, u64, Option<Peaks>)>,
    pub counts: Arc<Counts>,
    /// The read end of the wake pipe (poll it).
    pub fd: i32,
}

impl Default for PeakCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PeakCache {
    pub fn new() -> PeakCache {
        let mut fds = [-1i32; 2];
        // SAFETY: pipe2 fills two descriptors.
        unsafe {
            libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC);
        }
        let (tx, jobs) = mpsc::channel::<Job>();
        let (done, rx) = mpsc::channel();
        let wfd = fds[1];
        let counts = Arc::new(Counts::default());
        let c = counts.clone();
        let spawned = std::thread::Builder::new()
            .name("nirudaw-peaks".into())
            .spawn(move || {
                while let Ok(j) = jobs.recv() {
                    let stopped = || j.stop.load(Ordering::Relaxed);
                    let p = if stopped() {
                        None
                    } else {
                        c.started.fetch_add(1, Ordering::Relaxed);
                        Peaks::for_file_until(&j.path, &stopped)
                    };
                    let Some(p) = p else {
                        c.cancelled.fetch_add(1, Ordering::Relaxed);
                        c.taken.fetch_add(1, Ordering::Release);
                        continue;
                    };
                    let sent = done.send((j.key, j.gen, p));
                    c.taken.fetch_add(1, Ordering::Release);
                    if sent.is_err() {
                        break;
                    }
                    // SAFETY: a one-byte write to our own pipe.
                    unsafe {
                        libc::write(wfd, b"p".as_ptr() as *const libc::c_void, 1);
                    }
                }
                // The worker owns the write end: closed when it is done,
                // never while it may still write.
                // SAFETY: our own descriptor, closed once.
                unsafe {
                    libc::close(wfd);
                }
            });
        if spawned.is_err() {
            // SAFETY: no worker took it.
            unsafe {
                libc::close(wfd);
            }
        }
        PeakCache {
            map: HashMap::new(),
            missing: HashSet::new(),
            pending: HashMap::new(),
            gen: 0,
            sent: 0,
            tx: Some(tx),
            rx,
            counts,
            fd: fds[0],
        }
    }

    /// The overview of `file` (relative to `dir`); asks the worker for it
    /// when it is not there yet.
    pub fn get(&mut self, dir: &Path, file: &str) -> Option<Arc<Peaks>> {
        self.get_for(dir, file, SHARED)
    }

    /// `get` for `who` (see `cancel_for`).
    pub fn get_for(&mut self, dir: &Path, file: &str, who: Who) -> Option<Arc<Peaks>> {
        if let Some(p) = self.map.get(file) {
            return Some(p.clone());
        }
        if self.missing.contains(file) {
            return None;
        }
        if let Some(p) = self.pending.get_mut(file) {
            p.who |= who;
            return None;
        }
        self.gen += 1;
        let stop = Arc::new(AtomicBool::new(false));
        self.pending.insert(
            file.to_string(),
            Pending {
                gen: self.gen,
                who,
                stop: stop.clone(),
            },
        );
        self.sent += 1;
        if let Some(tx) = &self.tx {
            let _ = tx.send(Job {
                key: file.to_string(),
                path: dir.join(file),
                gen: self.gen,
                stop,
            });
        }
        None
    }

    /// `who` no longer waits for `file`: when no one else does, the
    /// worker drops it (also in the middle of building it). A later `get`
    /// asks again.
    pub fn cancel_for(&mut self, file: &str, who: Who) {
        let Some(p) = self.pending.get_mut(file) else {
            return;
        };
        p.who &= !who;
        if p.who == 0 {
            self.forget_pending(file);
        }
    }

    fn forget_pending(&mut self, file: &str) {
        if let Some(p) = self.pending.remove(file) {
            p.stop.store(true, Ordering::Relaxed);
        }
    }

    // 1.6.3 edmix
    /// The overview of `file` if it is loaded (asks for nothing).
    pub fn cached(&self, file: &str) -> Option<Arc<Peaks>> {
        self.map.get(file).cloned()
    }

    /// True while the worker loads `file`.
    pub fn loading(&self, file: &str) -> bool {
        self.pending.contains_key(file)
    }

    /// True when `file` could not be read.
    pub fn is_missing(&self, file: &str) -> bool {
        self.missing.contains(file)
    }

    /// Forget a file (it changed): it is loaded again when drawn. A load
    /// on its way is dropped (it read the old file).
    pub fn invalidate(&mut self, file: &str) {
        self.map.remove(file);
        self.missing.remove(file);
        self.forget_pending(file);
    }

    /// Forget everything (another project).
    pub fn clear(&mut self) {
        self.map.clear();
        self.missing.clear();
        for (_, p) in self.pending.drain() {
            p.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Take finished overviews; true when any arrived.
    pub fn collect(&mut self) -> bool {
        let mut b = [0u8; 64];
        // SAFETY: draining our own non-blocking pipe.
        unsafe { while libc::read(self.fd, b.as_mut_ptr() as *mut libc::c_void, b.len()) > 0 {} }
        let mut any = false;
        while let Ok((k, gen, p)) = self.rx.try_recv() {
            // Only the answer to the request still on its way (not one
            // for a file that changed, was cancelled or was forgotten).
            if self.pending.get(&k).is_none_or(|q| q.gen != gen) {
                continue;
            }
            self.pending.remove(&k);
            match p {
                Some(p) => {
                    self.map.insert(k, Arc::new(p));
                }
                None => {
                    self.missing.insert(k);
                }
            }
            any = true;
        }
        any
    }

    /// True when the worker is done with every request sent (built or
    /// dropped; what it built may still wait in `collect`).
    pub fn idle(&self) -> bool {
        self.counts.taken.load(Ordering::Acquire) >= self.sent
    }

    /// Tests and offscreen pictures: wait (at most `limit`) until nothing
    /// is on its way; true when everything arrived.
    pub fn wait(&mut self, limit: std::time::Duration) -> bool {
        let t = std::time::Instant::now();
        loop {
            self.collect();
            if self.pending.is_empty() {
                return true;
            }
            if t.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

impl Drop for PeakCache {
    fn drop(&mut self) {
        // Nothing on its way is wanted any more: the worker stops building
        // it and ends when the queue closes.
        self.clear();
        self.tx = None;
        // SAFETY: closing our own read end once (the worker closes the
        // write end).
        unsafe {
            libc::close(self.fd);
        }
    }
}

/// (min, max) of channel 0 and 1 (mixed) over frames `a..b`, -1..1.
pub fn span(p: &Peaks, a: u64, b: u64) -> (f32, f32) {
    let step = p.step.max(1);
    let i0 = (a / step) as usize;
    let i1 = (b.div_ceil(step) as usize).max(i0 + 1);
    // 1.5.2 perf-ui: from the coarsest levels that fit (the same values).
    let (lo, hi) = p.range(i0, i1);
    (lo as f32 / 127.0, hi as f32 / 127.0)
}

/// (min, max) at frame `f` of channel `ch` (None: all channels mixed),
/// interpolated between overview points: for views zoomed in closer than
/// one point per pixel, so the outline is a smooth line and not steps.
pub fn at(p: &Peaks, ch: Option<usize>, f: f64) -> (f32, f32) {
    let step = p.step.max(1) as f64;
    let pos = (f / step - 0.5).max(0.0);
    let i = pos.floor() as usize;
    let t = (pos - i as f64) as f32;
    let (mut lo, mut hi) = (0.0f32, 0.0f32);
    for (k, data) in p.data.iter().enumerate() {
        if ch.is_some_and(|c| c != k) || data.is_empty() {
            continue;
        }
        let a = data[i.min(data.len() - 1)];
        let b = data[(i + 1).min(data.len() - 1)];
        let l = a.0 as f32 + (b.0 as f32 - a.0 as f32) * t;
        let h = a.1 as f32 + (b.1 as f32 - a.1 as f32) * t;
        lo = lo.min(l);
        hi = hi.max(h);
    }
    (lo / 127.0, hi / 127.0)
}

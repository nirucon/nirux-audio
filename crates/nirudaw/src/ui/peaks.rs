//! Waveform overviews for the views, loaded on a worker thread
//! (`engine::media::Peaks::for_file`) and kept per media file. The worker
//! writes a byte to a pipe when one is ready, so the UI's poll wakes.
use crate::engine::media::Peaks;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;

pub struct PeakCache {
    map: HashMap<String, Arc<Peaks>>,
    missing: HashSet<String>,
    pending: HashSet<String>,
    tx: Option<mpsc::Sender<(String, PathBuf)>>,
    rx: mpsc::Receiver<(String, Option<Peaks>)>,
    /// The read end of the wake pipe (poll it).
    pub fd: i32,
    wfd: i32,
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
        let (tx, jobs) = mpsc::channel::<(String, PathBuf)>();
        let (done, rx) = mpsc::channel();
        let wfd = fds[1];
        let _ = std::thread::Builder::new()
            .name("nirudaw-peaks".into())
            .spawn(move || {
                while let Ok((key, path)) = jobs.recv() {
                    let p = Peaks::for_file(&path);
                    if done.send((key, p)).is_err() {
                        break;
                    }
                    // SAFETY: a one-byte write to our own pipe.
                    unsafe {
                        libc::write(wfd, b"p".as_ptr() as *const libc::c_void, 1);
                    }
                }
            });
        PeakCache {
            map: HashMap::new(),
            missing: HashSet::new(),
            pending: HashSet::new(),
            tx: Some(tx),
            rx,
            fd: fds[0],
            wfd,
        }
    }

    /// The overview of `file` (relative to `dir`); asks the worker for it
    /// when it is not there yet.
    pub fn get(&mut self, dir: &Path, file: &str) -> Option<Arc<Peaks>> {
        if let Some(p) = self.map.get(file) {
            return Some(p.clone());
        }
        if !self.pending.contains(file) && !self.missing.contains(file) {
            self.pending.insert(file.to_string());
            if let Some(tx) = &self.tx {
                let _ = tx.send((file.to_string(), dir.join(file)));
            }
        }
        None
    }

    // 1.6.3 edmix
    /// The overview of `file` if it is loaded (asks for nothing).
    pub fn cached(&self, file: &str) -> Option<Arc<Peaks>> {
        self.map.get(file).cloned()
    }

    /// True while the worker loads `file`.
    pub fn loading(&self, file: &str) -> bool {
        self.pending.contains(file)
    }

    /// Forget a file (it changed): it is loaded again when drawn.
    pub fn invalidate(&mut self, file: &str) {
        self.map.remove(file);
        self.missing.remove(file);
    }

    /// Forget everything (another project).
    pub fn clear(&mut self) {
        self.map.clear();
        self.missing.clear();
    }

    /// Take finished overviews; true when any arrived.
    pub fn collect(&mut self) -> bool {
        let mut b = [0u8; 64];
        // SAFETY: draining our own non-blocking pipe.
        unsafe { while libc::read(self.fd, b.as_mut_ptr() as *mut libc::c_void, b.len()) > 0 {} }
        let mut any = false;
        while let Ok((k, p)) = self.rx.try_recv() {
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
}

impl Drop for PeakCache {
    fn drop(&mut self) {
        self.tx = None;
        // SAFETY: closing our own descriptors once.
        unsafe {
            libc::close(self.fd);
            libc::close(self.wfd);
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

//! 1.19 spectrum: the Edit view's SPECTRUM, a spectrogram of the audio
//! clip. A worker thread reads the file and makes it at three levels of
//! detail (a column every 256, 1024 or 4096 frames, rows on a log scale
//! from 30 Hz up), keeps them in memory (a budget, the oldest go) and in
//! the cache folder (checked against the file's size and time). The
//! view asks for the level its zoom needs and draws what it has (a
//! coarser level while the finer one is made); a byte on the wake pipe
//! redraws it.
use niruaudio::dsp::fft::{Complex, Fft};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

/// Rows of a spectrogram (log frequency, row 0 the lowest).
pub const ROWS: usize = 160;
/// The lowest frequency shown.
pub const F_LO: f32 = 30.0;
/// The levels of detail: frames per column.
pub const HOPS: [usize; 3] = [256, 1024, 4096];
/// The range of the shading (dB below full scale at 0).
pub const DB_RANGE: f32 = 96.0;
/// Memory for spectrograms.
const BUDGET: usize = 96 << 20;
/// The finest level only for files up to this long (frames at 48 kHz:
/// ten minutes); longer ones start at the next.
const FINE_MAX: usize = 48_000 * 600;

/// A spectrogram: `cols` columns of `ROWS` levels (0..255 over
/// `DB_RANGE`), column-major.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub hop: usize,
    pub rate: u32,
    pub cols: usize,
    /// The highest frequency shown (the file's Nyquist, at most 20 kHz).
    pub f_hi: f32,
    pub data: Vec<u8>,
}

impl Spec {
    /// The level at column `col`, row `row`.
    pub fn at(&self, col: usize, row: usize) -> u8 {
        self.data
            .get(col.min(self.cols.saturating_sub(1)) * ROWS + row.min(ROWS - 1))
            .copied()
            .unwrap_or(0)
    }

    /// The frequency at the middle of row `row`.
    pub fn freq(&self, row: f32) -> f32 {
        row_freq(row, self.f_hi)
    }
}

fn row_freq(row: f32, f_hi: f32) -> f32 {
    F_LO * (f_hi / F_LO).powf(row / (ROWS - 1) as f32)
}

/// The row of frequency `f` (fractional).
pub fn freq_row(f: f32, f_hi: f32) -> f32 {
    ((f.max(F_LO) / F_LO).ln() / (f_hi / F_LO).ln()) * (ROWS - 1) as f32
}

/// The level of detail for `fpp` frames per device pixel: the coarsest
/// whose columns are still no wider than a pixel (the finest when zoomed
/// in further).
pub fn lod_for(fpp: f64) -> usize {
    let mut pick = HOPS[0];
    for h in HOPS {
        if (h as f64) <= fpp.max(1.0) {
            pick = h;
        }
    }
    pick
}

/// A spectrogram of `ch` (mixed to mono) at `rate`, a column every `hop`
/// frames.
pub fn compute(ch: &[Vec<f32>], rate: u32, hop: usize) -> Spec {
    let n = ch.iter().map(|c| c.len()).min().unwrap_or(0);
    let win = (hop * 2).clamp(1024, 8192);
    let fft = Fft::new(win);
    let half = win / 2;
    let hann: Vec<f32> = (0..win)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / win as f32).cos())
        .collect();
    let wsum: f32 = hann.iter().sum::<f32>().max(1e-9);
    let f_hi = (rate as f32 * 0.5).clamp(F_LO * 2.0, 20_000.0);
    // Each row's bins: from the lower edge to the upper one (at least
    // the nearest bin).
    let bin_hz = rate as f32 / win as f32;
    // A row narrower than a bin reads between the bins at its centre
    // (no blocks of equal rows at the bottom).
    let spans: Vec<(usize, usize, f32)> = (0..ROWS)
        .map(|r| {
            let lo = row_freq(r as f32 - 0.5, f_hi) / bin_hz;
            let hi = row_freq(r as f32 + 0.5, f_hi) / bin_hz;
            let c = row_freq(r as f32, f_hi) / bin_hz;
            let a = (lo.ceil() as usize).clamp(1, half);
            let b = (hi.floor() as usize + 1).clamp(a, half + 1);
            (a, b, c)
        })
        .collect();
    let cols = n.div_ceil(hop.max(1));
    let mut data = vec![0u8; cols * ROWS];
    let mut buf = vec![Complex::ZERO; win];
    let nch = ch.len().max(1) as f32;
    let mut mag = vec![0.0f32; half + 1];
    for k in 0..cols {
        let start = (k * hop) as isize + hop as isize / 2 - half as isize;
        for (i, b) in buf.iter_mut().enumerate() {
            let t = start + i as isize;
            let x = if t >= 0 && (t as usize) < n {
                ch.iter().map(|c| c[t as usize]).sum::<f32>() / nch
            } else {
                0.0
            };
            *b = Complex::new(x * hann[i], 0.0);
        }
        fft.forward(&mut buf);
        for (i, m) in mag.iter_mut().enumerate() {
            *m = buf[i].norm_sqr();
        }
        for (r, &(a, b, c)) in spans.iter().enumerate() {
            let amp = if b > a + 1 {
                mag[a..b].iter().copied().fold(0.0f32, f32::max).sqrt()
            } else {
                let i = (c.floor() as usize).clamp(1, half.saturating_sub(1));
                let f = (c - i as f32).clamp(0.0, 1.0);
                mag[i].sqrt() * (1.0 - f) + mag[i + 1].sqrt() * f
            };
            let amp = 2.0 * amp / wsum;
            let db = 20.0 * amp.max(1e-12).log10();
            let v = ((db + DB_RANGE) / DB_RANGE).clamp(0.0, 1.0);
            data[k * ROWS + r] = (v * 255.0).round() as u8;
        }
    }
    Spec {
        hop,
        rate,
        cols,
        f_hi,
        data,
    }
}

/// A stable hash (FNV-1a) for the cache file's name.
fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

const MAGIC: &[u8; 8] = b"NIRUSPC1";

fn disk_name(dir: &Path, path: &Path, hop: usize) -> PathBuf {
    dir.join(format!("{:016x}-{hop}.spec", fnv(&path.to_string_lossy())))
}

/// Write a spectrogram of the file with this size and time.
fn save(dir: &Path, path: &Path, stamp: (u64, u64), s: &Spec) {
    let mut b = Vec::with_capacity(48 + s.data.len());
    b.extend_from_slice(MAGIC);
    for v in [
        stamp.0,
        stamp.1,
        s.hop as u64,
        s.rate as u64,
        s.cols as u64,
        s.f_hi.to_bits() as u64,
    ] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&s.data);
    let _ = std::fs::create_dir_all(dir);
    let f = disk_name(dir, path, s.hop);
    let tmp = f.with_extension("tmp");
    if std::fs::write(&tmp, b).is_ok() {
        let _ = std::fs::rename(&tmp, f);
    }
}

/// A kept spectrogram, if it is of the file as it is now.
fn load(dir: &Path, path: &Path, stamp: (u64, u64), hop: usize) -> Option<Spec> {
    let b = std::fs::read(disk_name(dir, path, hop)).ok()?;
    if b.len() < 56 || &b[..8] != MAGIC {
        return None;
    }
    let v = |i: usize| u64::from_le_bytes(b[8 + i * 8..16 + i * 8].try_into().unwrap_or([0; 8]));
    if (v(0), v(1)) != stamp || v(2) as usize != hop {
        return None;
    }
    let cols = v(4) as usize;
    let data = b[56..].to_vec();
    (data.len() == cols * ROWS).then(|| Spec {
        hop,
        rate: v(3) as u32,
        cols,
        f_hi: f32::from_bits(v(5) as u32),
        data,
    })
}

type Key = (PathBuf, usize);
/// A decoded file: its channels and rate.
type Decoded = (Vec<Vec<f32>>, u32);

#[derive(Default)]
struct Mem {
    map: HashMap<Key, Arc<Spec>>,
    order: VecDeque<Key>,
    bytes: usize,
    pending: HashSet<Key>,
    /// Files that could not be read.
    bad: HashSet<PathBuf>,
}

impl Mem {
    fn put(&mut self, k: Key, s: Arc<Spec>) {
        self.bytes += s.data.len();
        if let Some(old) = self.map.insert(k.clone(), s) {
            self.bytes -= old.data.len();
        } else {
            self.order.push_back(k);
        }
        while self.bytes > BUDGET && self.order.len() > 1 {
            if let Some(o) = self.order.pop_front() {
                if let Some(s) = self.map.remove(&o) {
                    self.bytes -= s.data.len();
                }
            }
        }
    }
}

pub struct SpecCache {
    mem: Arc<Mutex<Mem>>,
    tx: mpsc::Sender<Key>,
    /// Spectrograms made or read so far (tests).
    pub made: Arc<AtomicU64>,
    /// The read end of the wake pipe.
    pub fd: i32,
}

impl SpecCache {
    /// The cache, kept on disk in `disk` (None: in memory only).
    pub fn new(disk: Option<PathBuf>) -> SpecCache {
        let mut fds = [-1i32; 2];
        // SAFETY: pipe2 fills two descriptors.
        unsafe {
            libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC);
        }
        let (tx, rx) = mpsc::channel::<Key>();
        let mem: Arc<Mutex<Mem>> = Arc::default();
        let made = Arc::new(AtomicU64::new(0));
        let (m, md, wfd) = (mem.clone(), made.clone(), fds[1]);
        let _ = std::thread::Builder::new()
            .name("nirudaw-spectrum".into())
            .spawn(move || {
                // One file decoded for its levels in a row.
                let mut last: Option<(PathBuf, Arc<Decoded>)> = None;
                while let Ok((path, hop)) = rx.recv() {
                    let stamp = super::mediaindex::stamp(&path);
                    let mut got =
                        stamp.and_then(|st| disk.as_deref().and_then(|d| load(d, &path, st, hop)));
                    if got.is_none() {
                        let audio = match &last {
                            Some((p, a)) if *p == path => Some(a.clone()),
                            _ => niruaudio::audiofile::decode(&path).ok().map(Arc::new),
                        };
                        if let Some(a) = audio {
                            let s = compute(&a.0, a.1, hop);
                            if let (Some(d), Some(st)) = (disk.as_deref(), stamp) {
                                save(d, &path, st, &s);
                            }
                            last = Some((path.clone(), a));
                            got = Some(s);
                        }
                    }
                    {
                        let mut mm = m.lock().unwrap_or_else(|e| e.into_inner());
                        mm.pending.remove(&(path.clone(), hop));
                        match got {
                            Some(s) => mm.put((path, hop), Arc::new(s)),
                            None => {
                                mm.bad.insert(path);
                            }
                        }
                    }
                    md.fetch_add(1, Ordering::AcqRel);
                    let b = 1u8;
                    // SAFETY: a byte into our own non-blocking pipe.
                    unsafe {
                        libc::write(wfd, &b as *const u8 as *const _, 1);
                    }
                }
            });
        SpecCache {
            mem,
            tx,
            made,
            fd: fds[0],
        }
    }

    /// Empty the wake pipe: true when something landed.
    pub fn collect(&self) -> bool {
        let mut buf = [0u8; 64];
        let mut any = false;
        // SAFETY: reading our own non-blocking pipe into a local buffer.
        while unsafe { libc::read(self.fd, buf.as_mut_ptr() as *mut _, buf.len()) } > 0 {
            any = true;
        }
        any
    }

    /// The spectrogram of `path` at level `hop`, or the nearest level
    /// there is while that one is made (asked for when missing). The
    /// file is long `frames` (the finest level is left out for long ones).
    pub fn get(&self, path: &Path, hop: usize, frames: usize) -> Option<Arc<Spec>> {
        let hop = if frames > FINE_MAX {
            hop.max(HOPS[1])
        } else {
            hop
        };
        let mut m = self.mem.lock().unwrap_or_else(|e| e.into_inner());
        if m.bad.contains(path) {
            return None;
        }
        let k = (path.to_path_buf(), hop);
        if let Some(s) = m.map.get(&k) {
            return Some(s.clone());
        }
        // The coarsest first (quick), then the one asked for.
        for h in [HOPS[2], hop] {
            let kk = (path.to_path_buf(), h);
            if !m.map.contains_key(&kk) && m.pending.insert(kk.clone()) {
                let _ = self.tx.send(kk);
            }
        }
        HOPS.iter()
            .filter_map(|h| m.map.get(&(path.to_path_buf(), *h)))
            .min_by_key(|s| s.hop.abs_diff(hop))
            .cloned()
    }

    /// Whether `path` could not be read.
    pub fn failed(&self, path: &Path) -> bool {
        let m = self.mem.lock().unwrap_or_else(|e| e.into_inner());
        m.bad.contains(path)
    }
}

thread_local! {
    /// The UI's cache (made when SPECTRUM is first shown).
    static CACHE: std::cell::RefCell<Option<Arc<SpecCache>>> = const { std::cell::RefCell::new(None) };
}

/// The UI's cache, made on first use.
pub fn cache() -> Arc<SpecCache> {
    CACHE.with(|c| {
        c.borrow_mut()
            .get_or_insert_with(|| {
                let disk = if cfg!(test) {
                    None
                } else {
                    niruaudio::packs::cache_root().map(|d| d.join("nirudaw-spectra"))
                };
                Arc::new(SpecCache::new(disk))
            })
            .clone()
    })
}

/// The wake pipe of the UI's cache, once there is one.
pub fn fd() -> Option<i32> {
    CACHE.with(|c| c.borrow().as_ref().map(|s| s.fd))
}

/// Empty its wake pipe: true when a spectrogram landed.
pub fn collect() -> bool {
    CACHE.with(|c| c.borrow().as_ref().is_some_and(|s| s.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn sine(f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * f * i as f32 / 48_000.0).sin())
            .collect()
    }

    fn top_row(s: &Spec, col: usize) -> usize {
        (0..ROWS).max_by_key(|r| s.at(col, *r)).unwrap()
    }

    #[test]
    fn a_tone_lights_its_row_and_silence_stays_dark() {
        for hop in HOPS {
            let mut x = sine(1000.0, 48_000);
            x.extend(vec![0.0; 48_000]);
            let s = compute(&[x], 48_000, hop);
            assert_eq!(s.cols, 96_000usize.div_ceil(hop));
            let want = freq_row(1000.0, s.f_hi).round() as usize;
            let mid = 24_000 / hop;
            let got = top_row(&s, mid);
            assert!(got.abs_diff(want) <= 1, "hop {hop}: row {got}, want {want}");
            // About -6 dBFS (a 0.5 sine), far from the other rows.
            let v = s.at(mid, got) as f32 / 255.0 * DB_RANGE - DB_RANGE;
            assert!((v + 6.0).abs() < 2.0, "hop {hop}: {v} dB");
            assert!(s.at(mid, freq_row(100.0, s.f_hi) as usize) < s.at(mid, got) / 2);
            let quiet = s.cols - 2;
            assert!((0..ROWS).all(|r| s.at(quiet, r) == 0), "hop {hop}");
        }
        // Two tones in time: the rows follow (at the finest level a bin
        // is 47 Hz, a few rows at 200 Hz).
        let mut x = sine(200.0, 24_000);
        x.extend(sine(5000.0, 24_000));
        let s = compute(&[x], 48_000, 256);
        let (lo, hi) = (
            freq_row(200.0, s.f_hi).round() as usize,
            freq_row(5000.0, s.f_hi).round() as usize,
        );
        assert!(
            top_row(&s, 20).abs_diff(lo) <= 3,
            "{} {lo}",
            top_row(&s, 20)
        );
        assert!(top_row(&s, 160).abs_diff(hi) <= 1);
        assert!(s.at(20, hi) < 60 && s.at(160, lo) < 60, "apart in time");
    }

    #[test]
    fn the_level_follows_the_zoom() {
        assert_eq!(lod_for(10.0), 256);
        assert_eq!(lod_for(300.0), 256);
        assert_eq!(lod_for(1024.0), 1024);
        assert_eq!(lod_for(3000.0), 1024);
        assert_eq!(lod_for(50_000.0), 4096);
    }

    #[test]
    fn the_cache_makes_levels_in_the_background_and_keeps_them_on_disk() {
        let d = std::env::temp_dir().join(format!("nirudaw-spec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("tone.wav");
        std::fs::write(
            &f,
            niruaudio::wav::write(48_000, 24, false, &[sine(440.0, 96_000)]),
        )
        .unwrap();
        let disk = d.join("cache");
        let wait = |c: &SpecCache, n: u64| {
            let t = Instant::now();
            while c.made.load(Ordering::Acquire) < n && t.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let c = SpecCache::new(Some(disk.clone()));
        assert!(c.get(&f, 256, 96_000).is_none(), "never at once");
        wait(&c, 2);
        assert!(c.collect());
        let s = c.get(&f, 256, 96_000).unwrap();
        assert_eq!(s.hop, 256);
        // The coarse one came too, and a level not made yet shows the
        // nearest one while it is made.
        let s2 = c.get(&f, 1024, 96_000).unwrap();
        assert_ne!(s2.hop, 1024);
        assert_eq!(std::fs::read_dir(&disk).unwrap().count(), 2);
        // A new cache reads them from disk (the same).
        let c2 = SpecCache::new(Some(disk.clone()));
        c2.get(&f, 256, 96_000);
        wait(&c2, 2);
        assert_eq!(*c2.get(&f, 256, 96_000).unwrap(), *s);
        // A changed file is made again, not read.
        std::fs::write(
            &f,
            niruaudio::wav::write(48_000, 24, false, &[sine(3000.0, 48_000)]),
        )
        .unwrap();
        let c3 = SpecCache::new(Some(disk));
        c3.get(&f, 256, 48_000);
        wait(&c3, 2);
        let s3 = c3.get(&f, 256, 48_000).unwrap();
        assert_eq!(s3.cols, 48_000 / 256 + 1);
        assert!(top_row(&s3, 50).abs_diff(freq_row(3000.0, s3.f_hi).round() as usize) <= 1);
        // A file that is not there fails once, quietly.
        let gone = d.join("gone.wav");
        c3.get(&gone, 256, 0);
        wait(&c3, 3);
        assert!(c3.get(&gone, 256, 0).is_none());
        assert!(c3.failed(&gone));
        let _ = std::fs::remove_dir_all(&d);
    }
}

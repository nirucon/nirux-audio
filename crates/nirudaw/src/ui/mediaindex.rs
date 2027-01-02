//! 1.19 browse: the media explorer's index. A worker thread reads the
//! length, the tempo of loops and the root note of the sounds the sample
//! panel shows, keeps them in a small file in the cache folder (checked
//! against each file's size and time), and walks a tab's folders for the
//! search field. The UI only looks things up (a short lock, never a file
//! read): what is not known yet is asked for and drawn when it lands (a
//! byte on the wake pipe).
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// What the index knows of a sound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    /// Its length in seconds (0: not read; negative: not readable).
    pub secs: f32,
    /// A loop's tempo (0: not a loop, or no clear pulse).
    pub bpm: f32,
    /// The root note, 0..11 from C (-1: none), and whether it is minor
    /// (only a key from the name says so).
    pub key: i8,
    pub minor: bool,
    /// The file's size and time (seconds) when it was read.
    pub size: u64,
    pub mtime: u64,
}

impl Info {
    /// "A", "F#m" or "".
    pub fn key_name(&self) -> String {
        const N: [&str; 12] = [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ];
        if self.key < 0 {
            return String::new();
        }
        format!(
            "{}{}",
            N[(self.key as usize) % 12],
            if self.minor { "m" } else { "" }
        )
    }
}

/// A search hit: a file or a folder below a tab's root.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    /// The path below the root, lower case (what the search matches).
    pub rel: String,
    pub dir: bool,
}

/// The longest sound whose tempo and root are read (seconds); longer
/// ones get their length only.
const ANALYSE_S: f32 = 60.0;
/// Files and folders a walk takes at most, and how deep.
const WALK_MAX: usize = 100_000;
const WALK_DEPTH: usize = 10;
/// A walk older than this is walked again (the old one serves meanwhile).
const WALK_AGE: Duration = Duration::from_secs(120);
/// Hits a search gives at most.
pub const SEARCH_MAX: usize = 500;

#[derive(Default)]
struct St {
    info: HashMap<PathBuf, Info>,
    queue: VecDeque<PathBuf>,
    queued: HashSet<PathBuf>,
    trees: HashMap<PathBuf, (Instant, Arc<Vec<Found>>)>,
    walks: VecDeque<PathBuf>,
    walking: HashSet<PathBuf>,
    loaded: bool,
    dirty: usize,
}

struct Sh {
    st: Mutex<St>,
    cv: Condvar,
    quit: AtomicBool,
    /// Results so far (tests).
    done: AtomicU64,
    /// The cache file (None: in memory only).
    file: Option<PathBuf>,
    wake: i32,
}

pub struct MediaIndex {
    sh: Arc<Sh>,
    /// The read end of the wake pipe (poll it, then `collect`).
    pub fd: i32,
}

impl Drop for MediaIndex {
    fn drop(&mut self) {
        self.sh.quit.store(true, Ordering::Release);
        self.sh.cv.notify_all();
    }
}

fn now_of(md: &std::fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The size and time of `path` (what an `Info` is checked against).
pub fn stamp(path: &Path) -> Option<(u64, u64)> {
    let md = std::fs::metadata(path).ok()?;
    Some((md.len(), now_of(&md)))
}

impl MediaIndex {
    /// The index, its cache in the cache folder (in memory in tests).
    pub fn new() -> MediaIndex {
        let file = if cfg!(test) {
            None
        } else {
            niruaudio::packs::cache_root().map(|d| d.join("nirudaw-media-index.tsv"))
        };
        MediaIndex::with_file(file)
    }

    pub fn with_file(file: Option<PathBuf>) -> MediaIndex {
        let mut fds = [-1i32; 2];
        // SAFETY: pipe2 fills two descriptors.
        unsafe {
            libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC);
        }
        let sh = Arc::new(Sh {
            st: Mutex::new(St::default()),
            cv: Condvar::new(),
            quit: AtomicBool::new(false),
            done: AtomicU64::new(0),
            file,
            wake: fds[1],
        });
        let w = sh.clone();
        let _ = std::thread::Builder::new()
            .name("nirudaw-mediaindex".into())
            .spawn(move || worker(&w));
        MediaIndex { sh, fd: fds[0] }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.sh.st.lock().unwrap_or_else(|e| e.into_inner())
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

    /// What is known of `path` with this size and time (None: whatever
    /// is known); asked for when not known (or changed since).
    pub fn info(&self, path: &Path, stamp: Option<(u64, u64)>) -> Option<Info> {
        let mut st = self.st();
        if let Some(i) = st.info.get(path) {
            if stamp.is_none_or(|s| (i.size, i.mtime) == s) {
                return Some(*i);
            }
        }
        if st.queued.insert(path.to_path_buf()) {
            st.queue.push_back(path.to_path_buf());
            drop(st);
            self.sh.cv.notify_one();
        }
        None
    }

    /// Whether the worker has something to do.
    pub fn busy(&self) -> bool {
        let st = self.st();
        !st.queue.is_empty() || !st.walking.is_empty()
    }

    /// Results so far (tests).
    pub fn done(&self) -> u64 {
        self.sh.done.load(Ordering::Acquire)
    }

    /// The hits of `query` below `root` (every word in the path below
    /// it, folders first, then by path); None while it is walked.
    pub fn search(&self, root: &Path, query: &str) -> Option<Vec<Found>> {
        let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
        let tree = {
            let mut st = self.st();
            let t = st.trees.get(root).cloned();
            let stale = t.as_ref().is_none_or(|(at, _)| at.elapsed() > WALK_AGE);
            if stale && st.walking.insert(root.to_path_buf()) {
                st.walks.push_back(root.to_path_buf());
                drop(st);
                self.sh.cv.notify_one();
            }
            t.map(|(_, t)| t)?
        };
        let mut v: Vec<Found> = tree
            .iter()
            .filter(|f| words.iter().all(|w| f.rel.contains(w.as_str())))
            .take(SEARCH_MAX)
            .cloned()
            .collect();
        v.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.rel.cmp(&b.rel)));
        Some(v)
    }
}

impl Default for MediaIndex {
    fn default() -> Self {
        Self::new()
    }
}

fn wake(sh: &Sh) {
    let b = 1u8;
    // SAFETY: a byte into our own non-blocking pipe (full is fine).
    unsafe {
        libc::write(sh.wake, &b as *const u8 as *const _, 1);
    }
}

fn worker(sh: &Arc<Sh>) {
    loop {
        enum Job {
            Walk(PathBuf),
            File(PathBuf),
            Save,
        }
        let job = {
            let mut st = sh.st.lock().unwrap_or_else(|e| e.into_inner());
            if !st.loaded {
                st.loaded = true;
                if let Some(f) = &sh.file {
                    st.info = load(f);
                }
            }
            loop {
                if sh.quit.load(Ordering::Acquire) {
                    if st.dirty > 0 {
                        if let Some(f) = &sh.file {
                            save(f, &st.info);
                        }
                    }
                    return;
                }
                if let Some(r) = st.walks.pop_front() {
                    break Job::Walk(r);
                }
                if let Some(p) = st.queue.pop_front() {
                    break Job::File(p);
                }
                if st.dirty > 0 {
                    break Job::Save;
                }
                st = sh
                    .cv
                    .wait_timeout(st, Duration::from_millis(500))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        };
        match job {
            Job::Walk(root) => {
                let t = walk(&root);
                let mut st = sh.st.lock().unwrap_or_else(|e| e.into_inner());
                st.walking.remove(&root);
                st.trees.insert(root, (Instant::now(), Arc::new(t)));
            }
            Job::File(p) => {
                let i = analyse(&p);
                let mut st = sh.st.lock().unwrap_or_else(|e| e.into_inner());
                st.queued.remove(&p);
                st.info.insert(p, i);
                st.dirty += 1;
                let save_now = st.dirty >= 25;
                if save_now {
                    st.dirty = 0;
                    if let Some(f) = &sh.file {
                        save(f, &st.info);
                    }
                }
            }
            Job::Save => {
                let mut st = sh.st.lock().unwrap_or_else(|e| e.into_inner());
                st.dirty = 0;
                if let Some(f) = &sh.file {
                    save(f, &st.info);
                }
                continue;
            }
        }
        sh.done.fetch_add(1, Ordering::AcqRel);
        wake(sh);
    }
}

/// Every folder and sound below `root` (hidden ones left out).
pub fn walk(root: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    let mut todo = vec![(root.to_path_buf(), 0usize)];
    while let Some((d, depth)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            if out.len() >= WALK_MAX {
                return out;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            let dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if !dir && !niruaudio::audiofile::is_audio(&path) {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .map(|r| r.to_string_lossy().to_lowercase())
                .unwrap_or_else(|_| name.to_lowercase());
            if dir && depth + 1 < WALK_DEPTH {
                todo.push((path.clone(), depth + 1));
            }
            out.push(Found { path, rel, dir });
        }
    }
    out
}

/// The tempo and the key a file's name says ("Dark Pad 90bpm Am.wav",
/// "loop_120_F#m.flac").
pub fn from_name(name: &str) -> (f32, Option<(i8, bool)>) {
    let stem = name.rsplit_once('.').map(|(a, _)| a).unwrap_or(name);
    let toks: Vec<&str> = stem
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
        .filter(|t| !t.is_empty())
        .collect();
    let mut bpm = 0.0f32;
    for (i, t) in toks.iter().enumerate() {
        let lt = t.to_ascii_lowercase();
        let num = if let Some(n) = lt.strip_suffix("bpm") {
            n.parse::<f32>().ok()
        } else if toks
            .get(i + 1)
            .is_some_and(|n| n.eq_ignore_ascii_case("bpm"))
        {
            lt.parse::<f32>().ok()
        } else {
            None
        };
        if let Some(n) = num.filter(|n| (40.0..=240.0).contains(n)) {
            bpm = n;
            break;
        }
    }
    let mut key = None;
    for t in toks.iter().rev() {
        if let Some(k) = key_token(t) {
            key = Some(k);
            break;
        }
    }
    (bpm, key)
}

/// "Am", "C#", "Bbmin", "Fmaj", "Ebminor" (a single letter is too often
/// something else).
fn key_token(t: &str) -> Option<(i8, bool)> {
    let b = t.as_bytes();
    if b.len() < 2 {
        return None;
    }
    let base: i8 = match b[0] {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let (shift, rest) = match b[1] {
        b'#' => (1, &t[2..]),
        b'b' => (-1, &t[2..]),
        _ => (0, &t[1..]),
    };
    let minor = match rest {
        "m" | "min" | "minor" => true,
        "" | "maj" | "major" => false,
        _ => return None,
    };
    if shift == 0 && rest.is_empty() {
        return None;
    }
    Some(((base + shift).rem_euclid(12), minor))
}

/// Read a sound: its length, and (short ones) a loop's tempo and the
/// root note; the name's tempo and key come first.
pub fn analyse(path: &Path) -> Info {
    let (size, mtime) = stamp(path).unwrap_or((0, 0));
    let mut i = Info {
        secs: -1.0,
        bpm: 0.0,
        key: -1,
        minor: false,
        size,
        mtime,
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let (nbpm, nkey) = from_name(&name);
    let cap = (ANALYSE_S * 192_000.0) as usize;
    let Ok((ch, rate)) = niruaudio::audiofile::decode_limit(path, cap) else {
        return i;
    };
    if ch.is_empty() || rate == 0 {
        return i;
    }
    let frames = ch[0].len();
    i.secs = frames as f32 / rate as f32;
    if frames >= cap {
        // Longer than it reads: the header's length.
        if let Ok(full) = niruaudio::audiofile::decode(path) {
            i.secs = full.0.first().map_or(0, |c| c.len()) as f32 / full.1.max(1) as f32;
        }
    }
    i.bpm = nbpm;
    if let Some((k, m)) = nkey {
        i.key = k;
        i.minor = m;
    }
    if i.secs > ANALYSE_S {
        return i;
    }
    let a = nirusample::audio::Audio::new(rate as f32, ch);
    if i.bpm == 0.0 && i.secs >= 1.0 {
        if let Some(t) = nirusample::analyze::detect_tempo(&a) {
            if t.beats > 0 {
                i.bpm = t.bpm;
            }
        }
    }
    if i.key < 0 {
        if let Some(p) = nirusample::analyze::detect_pitch(&a) {
            if p.confidence >= 0.6 {
                i.key = (p.midi % 12) as i8;
            }
        }
    }
    i
}

/// The cache file: path, size, time, seconds, bpm, key, minor.
fn load(f: &Path) -> HashMap<PathBuf, Info> {
    let mut m = HashMap::new();
    let Ok(text) = std::fs::read_to_string(f) else {
        return m;
    };
    for line in text.lines() {
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() != 7 {
            continue;
        }
        let (Ok(size), Ok(mtime), Ok(secs), Ok(bpm), Ok(key)) = (
            p[1].parse(),
            p[2].parse(),
            p[3].parse(),
            p[4].parse(),
            p[5].parse(),
        ) else {
            continue;
        };
        m.insert(
            PathBuf::from(p[0]),
            Info {
                secs,
                bpm,
                key,
                minor: p[6] == "1",
                size,
                mtime,
            },
        );
    }
    m
}

fn save(f: &Path, m: &HashMap<PathBuf, Info>) {
    let mut s = String::new();
    for (p, i) in m {
        let ps = p.to_string_lossy();
        if ps.contains('\t') || ps.contains('\n') {
            continue;
        }
        s.push_str(&format!(
            "{ps}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            i.size,
            i.mtime,
            i.secs,
            i.bpm,
            i.key,
            u8::from(i.minor)
        ));
    }
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = f.with_extension("tsv.tmp");
    if std::fs::write(&tmp, s).is_ok() {
        let _ = std::fs::rename(&tmp, f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nirudaw-mi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Clicks at `bpm` for `beats` beats (a loop), at 48 kHz.
    fn click_loop(bpm: f32, beats: usize) -> Vec<f32> {
        let rate = 48_000.0;
        let beat = (60.0 / bpm * rate) as usize;
        let mut v = vec![0.0f32; beat * beats];
        for b in 0..beats {
            for i in 0..2000 {
                let env = (-(i as f32) / 300.0).exp();
                v[b * beat + i] = env * (i as f32 * 0.3).sin() * if b % 4 == 0 { 0.9 } else { 0.5 };
            }
        }
        v
    }

    fn wav(path: &Path, ch: &[Vec<f32>]) {
        let bytes = niruaudio::wav::write(48_000, 24, false, ch);
        std::fs::write(path, bytes).unwrap();
    }

    fn wait_for(ix: &MediaIndex, n: u64) {
        let t = Instant::now();
        while ix.done() < n && t.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn names_give_the_tempo_and_the_key() {
        assert_eq!(from_name("Dark Pad 90bpm Am.wav"), (90.0, Some((9, true))));
        assert_eq!(from_name("loop_120_bpm_F#m.flac"), (120.0, Some((6, true))));
        assert_eq!(from_name("Bbmaj drone.wav"), (0.0, Some((10, false))));
        // A lone letter or a word is not a key; 999 is not a tempo.
        assert_eq!(from_name("A kick 999bpm.wav"), (0.0, None));
        assert_eq!(from_name("Bass hit.wav"), (0.0, None));
    }

    #[test]
    fn the_index_reads_in_the_background_and_keeps_it_on_disk() {
        let d = tmp("index");
        let loop_p = d.join("groove.wav");
        wav(&loop_p, &[click_loop(120.0, 8)]);
        let tone_p = d.join("tone.wav");
        let tone: Vec<f32> = (0..48_000)
            .map(|i| 0.5 * (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 48_000.0).sin())
            .collect();
        wav(&tone_p, &[tone]);
        let file = d.join("cache/index.tsv");
        let ix = MediaIndex::with_file(Some(file.clone()));
        let (s1, s2) = (stamp(&loop_p).unwrap(), stamp(&tone_p).unwrap());
        // Never known at once: the UI does not wait.
        assert!(ix.info(&loop_p, Some(s1)).is_none());
        assert!(ix.info(&tone_p, Some(s2)).is_none());
        wait_for(&ix, 2);
        assert!(ix.collect(), "the wake pipe has a byte");
        let a = ix.info(&loop_p, Some(s1)).expect("the loop is read");
        assert!((a.secs - 4.0).abs() < 0.01, "{a:?}");
        assert!((a.bpm - 120.0).abs() < 1.0, "{a:?}");
        let b = ix.info(&tone_p, Some(s2)).expect("the tone is read");
        assert_eq!(b.key_name(), "A");
        assert_eq!(b.bpm, 0.0);
        drop(ix);
        // The file is written on the way out; a new index knows both.
        let t = Instant::now();
        while !file.exists() && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let ix = MediaIndex::with_file(Some(file));
        let t = Instant::now();
        let mut got = None;
        while got.is_none() && t.elapsed() < Duration::from_secs(10) {
            got = ix.info(&loop_p, Some(s1)).filter(|_| ix.done() == 0);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got.map(|i| i.bpm.round()), Some(120.0));
        // A changed file is read again.
        assert!(ix.info(&loop_p, Some((s1.0 + 1, s1.1))).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn search_finds_words_in_the_path_below_the_root() {
        let d = tmp("search");
        std::fs::create_dir_all(d.join("Drums/Kicks")).unwrap();
        std::fs::create_dir_all(d.join("Pads")).unwrap();
        std::fs::create_dir_all(d.join(".hidden")).unwrap();
        for p in [
            "Drums/Kicks/deep kick.wav",
            "Drums/Kicks/notes.txt",
            "Pads/Dark Pad 90bpm Am.wav",
            ".hidden/kick.wav",
        ] {
            std::fs::write(d.join(p), b"x").unwrap();
        }
        let ix = MediaIndex::with_file(None);
        let t = Instant::now();
        let mut hits = None;
        while hits.is_none() && t.elapsed() < Duration::from_secs(10) {
            hits = ix.search(&d, "kick");
            std::thread::sleep(Duration::from_millis(5));
        }
        let hits = hits.expect("walked");
        let rels: Vec<&str> = hits.iter().map(|h| h.rel.as_str()).collect();
        assert_eq!(rels, vec!["drums/kicks", "drums/kicks/deep kick.wav"]);
        let h = ix.search(&d, "DARK am").unwrap();
        assert_eq!(h.len(), 1);
        assert!(!h[0].dir);
        assert!(ix.search(&d, "txt").unwrap().is_empty(), "only sounds");
        let _ = std::fs::remove_dir_all(&d);
    }
}

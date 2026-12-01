//! Watch folders for new versions of mixes (Linux inotify through libc),
//! and guess which track a new render belongs to.
//!
//! A file is reported only once it is complete: when it was closed after
//! writing (IN_CLOSE_WRITE) or moved into the folder (IN_MOVED_TO, how
//! REAPER and most tools finish a render: they write a temporary file
//! and rename it). Reports are debounced: a file written again and again
//! (a render in several passes, a copy in chunks that reopens the file)
//! is reported once, `debounce` (1.5 s) after its last event. Hidden
//! files, temporary files (`.part`, `.tmp`, `.temp`, `.partial`,
//! `.crdownload`, `.swp`, names ending in `~`) and files the filter
//! refuses (by default: not an audio extension) are ignored.
//!
//! The watcher never blocks: `poll` reads what inotify has queued and
//! returns the changes that have settled. Its file descriptor
//! (`AsRawFd`) can be put in the app's poll loop; a timer every few
//! hundred milliseconds works as well.
use std::collections::{HashMap, HashSet};
use std::ffi::{CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The extensions the default filter lets through (lower case).
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "wave", "bwf", "rf64", "w64", "flac", "aif", "aiff", "aifc", "mp3", "ogg", "oga",
    "opus", "m4a", "caf",
];

/// The default debounce time.
pub const DEBOUNCE: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    /// A new file, written and closed.
    Created,
    /// An existing file written again (or replaced).
    Written,
    /// Renamed or moved into the folder.
    MovedIn,
    /// Deleted or moved away.
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    pub kind: ChangeKind,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    kind: ChangeKind,
    last: Instant,
}

type Filter = Box<dyn Fn(&Path) -> bool + Send>;

/// A set of watched folders (not recursive).
pub struct Watcher {
    fd: RawFd,
    dirs: HashMap<i32, PathBuf>,
    /// Files created and not closed yet.
    created: HashSet<PathBuf>,
    pending: HashMap<PathBuf, Pending>,
    debounce: Duration,
    filter: Filter,
    buf: Vec<u8>,
}

/// True for a file name the watcher always ignores: hidden or temporary.
pub fn is_temporary(name: &OsStr) -> bool {
    let s = name.to_string_lossy().to_lowercase();
    s.starts_with('.')
        || s.ends_with('~')
        || [".part", ".tmp", ".temp", ".partial", ".crdownload", ".swp"]
            .iter()
            .any(|e| s.ends_with(e))
}

/// True when the path has one of the extensions (case-insensitive).
pub fn has_extension(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .map(|e| {
            let e = e.to_string_lossy().to_lowercase();
            exts.iter().any(|x| x.eq_ignore_ascii_case(&e))
        })
        .unwrap_or(false)
}

impl Watcher {
    /// A watcher with no folders, audio files only, a 1.5 s debounce.
    pub fn new() -> io::Result<Watcher> {
        // SAFETY: plain syscall without pointers.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Watcher {
            fd,
            dirs: HashMap::new(),
            created: HashSet::new(),
            pending: HashMap::new(),
            debounce: DEBOUNCE,
            filter: Box::new(|p: &Path| has_extension(p, AUDIO_EXTENSIONS)),
            buf: vec![0u8; 64 * 1024],
        })
    }

    /// Report only files with these extensions.
    pub fn set_extensions(&mut self, exts: &[&str]) {
        let exts: Vec<String> = exts.iter().map(|e| e.to_lowercase()).collect();
        self.filter = Box::new(move |p: &Path| {
            let v: Vec<&str> = exts.iter().map(|s| s.as_str()).collect();
            has_extension(p, &v)
        });
    }

    /// Report only files the filter accepts (hidden and temporary files
    /// are ignored before it is asked).
    pub fn set_filter(&mut self, f: impl Fn(&Path) -> bool + Send + 'static) {
        self.filter = Box::new(f);
    }

    pub fn set_debounce(&mut self, d: Duration) {
        self.debounce = d;
    }

    /// Start watching a folder (not its subfolders). Watching a folder
    /// twice is harmless.
    pub fn add(&mut self, dir: &Path) -> io::Result<()> {
        let c = CString::new(dir.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))?;
        let mask = libc::IN_CLOSE_WRITE
            | libc::IN_MOVED_TO
            | libc::IN_CREATE
            | libc::IN_DELETE
            | libc::IN_MOVED_FROM
            | libc::IN_DELETE_SELF
            | libc::IN_ONLYDIR;
        // SAFETY: fd is ours and c is a valid NUL terminated string.
        let wd = unsafe { libc::inotify_add_watch(self.fd, c.as_ptr(), mask) };
        if wd < 0 {
            return Err(io::Error::last_os_error());
        }
        self.dirs.insert(wd, dir.to_path_buf());
        Ok(())
    }

    /// Stop watching a folder; false when it was not watched. Its
    /// pending changes are dropped.
    pub fn remove(&mut self, dir: &Path) -> bool {
        let Some(wd) = self
            .dirs
            .iter()
            .find(|(_, d)| d.as_path() == dir)
            .map(|(w, _)| *w)
        else {
            return false;
        };
        // SAFETY: fd and wd are ours.
        unsafe { libc::inotify_rm_watch(self.fd, wd) };
        self.dirs.remove(&wd);
        self.pending.retain(|p, _| p.parent() != Some(dir));
        self.created.retain(|p| p.parent() != Some(dir));
        true
    }

    /// The watched folders.
    pub fn folders(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.dirs.values().cloned().collect();
        v.sort();
        v
    }

    fn wanted(&self, path: &Path) -> bool {
        match path.file_name() {
            Some(n) => !is_temporary(n) && (self.filter)(path),
            None => false,
        }
    }

    fn touch(&mut self, path: PathBuf, kind: ChangeKind, now: Instant) {
        let kind = match self.pending.get(&path).map(|p| p.kind) {
            // Removed and back again within the debounce: replaced.
            Some(ChangeKind::Removed) => ChangeKind::Written,
            Some(k) => k,
            None => kind,
        };
        self.pending.insert(path, Pending { kind, last: now });
    }

    fn event(&mut self, wd: i32, mask: u32, name: &[u8], now: Instant) {
        if mask & (libc::IN_IGNORED | libc::IN_DELETE_SELF) != 0 {
            if let Some(d) = self.dirs.remove(&wd) {
                self.pending.retain(|p, _| p.parent() != Some(d.as_path()));
            }
            return;
        }
        if mask & libc::IN_ISDIR != 0 || name.is_empty() {
            return;
        }
        let Some(dir) = self.dirs.get(&wd) else {
            return;
        };
        let path = dir.join(OsStr::from_bytes(name));
        if !self.wanted(&path) {
            return;
        }
        if mask & libc::IN_CREATE != 0 {
            self.created.insert(path.clone());
        }
        if mask & libc::IN_CLOSE_WRITE != 0 {
            let kind = if self.created.remove(&path) {
                ChangeKind::Created
            } else {
                ChangeKind::Written
            };
            self.touch(path.clone(), kind, now);
        }
        if mask & libc::IN_MOVED_TO != 0 {
            self.created.remove(&path);
            self.touch(path.clone(), ChangeKind::MovedIn, now);
        }
        if mask & (libc::IN_DELETE | libc::IN_MOVED_FROM) != 0 {
            self.created.remove(&path);
            match self.pending.get(&path).map(|p| p.kind) {
                // Never reported: as if it had not been there.
                Some(ChangeKind::Created) | Some(ChangeKind::MovedIn) => {
                    self.pending.remove(&path);
                }
                _ => {
                    self.pending.insert(
                        path,
                        Pending {
                            kind: ChangeKind::Removed,
                            last: now,
                        },
                    );
                }
            }
        }
    }

    /// Read the queued events (never blocks) and return the changes that
    /// have settled, sorted by path.
    pub fn poll(&mut self) -> Vec<Change> {
        let now = Instant::now();
        loop {
            // SAFETY: buf is valid for its length; fd is ours.
            let n = unsafe {
                libc::read(
                    self.fd,
                    self.buf.as_mut_ptr() as *mut libc::c_void,
                    self.buf.len(),
                )
            };
            if n <= 0 {
                break;
            }
            let n = n as usize;
            let head = std::mem::size_of::<libc::inotify_event>();
            let mut off = 0;
            let mut events = Vec::new();
            while off + head <= n {
                // SAFETY: the kernel wrote a whole event at off; read it
                // unaligned from the byte buffer.
                let ev: libc::inotify_event = unsafe {
                    std::ptr::read_unaligned(
                        self.buf.as_ptr().add(off) as *const libc::inotify_event
                    )
                };
                let len = ev.len as usize;
                let end = (off + head + len).min(n);
                let raw = &self.buf[off + head..end];
                let name_len = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
                events.push((ev.wd, ev.mask, raw[..name_len].to_vec()));
                off += head + len;
            }
            for (wd, mask, name) in events {
                self.event(wd, mask, &name, now);
            }
        }
        let due: Vec<PathBuf> = self
            .pending
            .iter()
            .filter(|(_, p)| now.duration_since(p.last) >= self.debounce)
            .map(|(k, _)| k.clone())
            .collect();
        let mut out: Vec<Change> = due
            .into_iter()
            .filter_map(|path| {
                self.pending
                    .remove(&path)
                    .map(|p| Change { path, kind: p.kind })
            })
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// True while changes wait for their debounce.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

impl AsRawFd for Watcher {
    fn as_raw_fd(&self) -> RawFd {
        self.fd
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: fd is ours and closed once.
        unsafe { libc::close(self.fd) };
    }
}

// ---- which track a render belongs to -----------------------------------

/// Words that mark a version or a stage, dropped from the end of a name.
const VERSION_WORDS: &[&str] = &[
    "final",
    "finished",
    "master",
    "mastered",
    "premaster",
    "mix",
    "mixdown",
    "render",
    "bounce",
    "new",
    "copy",
    "latest",
];

/// Words that a number after them makes a version ("take 3", "rev 2").
const VERSION_PREFIXES: &[&str] = &["v", "ver", "version", "take", "rev", "revision", "mix"];

/// The words of a name: lower case (Unicode), letters and digits, with a
/// flag for the words that were inside brackets.
fn words(s: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut in_br = false;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            if cur.is_empty() {
                in_br = depth > 0;
            }
            cur.extend(ch.to_lowercase());
            continue;
        }
        if !cur.is_empty() {
            out.push((std::mem::take(&mut cur), in_br));
        }
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            _ => {}
        }
    }
    if !cur.is_empty() {
        out.push((cur, in_br));
    }
    out
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// A version word like "v2", "v12", "r3", "rev4", "take2".
fn is_version_token(s: &str) -> bool {
    for p in ["v", "r", "rev", "take", "ver"] {
        if let Some(rest) = s.strip_prefix(p) {
            if is_digits(rest) {
                return true;
            }
        }
    }
    false
}

/// Drop version and stage marks from the end of a name.
fn strip_versions(mut w: Vec<(String, bool)>) -> Vec<(String, bool)> {
    loop {
        let n = w.len();
        if n <= 1 {
            return w;
        }
        let (last, br) = (&w[n - 1].0, w[n - 1].1);
        if (br && is_digits(last))
            || is_version_token(last)
            || VERSION_WORDS.contains(&last.as_str())
        {
            w.pop();
            continue;
        }
        if is_digits(last) && VERSION_PREFIXES.contains(&w[n - 2].0.as_str()) && n > 2 {
            w.truncate(n - 2);
            continue;
        }
        return w;
    }
}

/// The forms a name can be compared in: its words with version marks
/// dropped, and the same without a leading track number ("03 Ash
/// Field").
fn name_forms(s: &str) -> Vec<Vec<String>> {
    let w = strip_versions(words(s));
    let plain: Vec<String> = w.iter().map(|x| x.0.clone()).collect();
    let mut forms = vec![plain.clone()];
    if plain.len() > 1 && is_digits(&plain[0]) && plain[0].len() <= 3 {
        forms.push(plain[1..].to_vec());
    }
    forms
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Which track a new render probably belongs to, in this order:
///
/// 1. the same path as a track's current file (the render overwrote it);
/// 2. the same name as a track's current file once version marks are
///    dropped ("Ash_Field_v3.wav" for "Ash Field v2.wav");
/// 3. the name equals a track title, or starts with one at a word
///    boundary ("Ash_Field_master_final.wav" for "Ash Field"); the
///    longest title wins, so "Ash Field" beats "Ash".
///
/// Names are compared as words: case-insensitive (Unicode), `_`, `-`,
/// `.` and spaces alike, a leading track number optional, and version
/// marks dropped from the end: "v2", "v 3", "version 4", "take 2",
/// "(2)", "[3]", "final", "master", "mix", "mixdown", "render", "bounce",
/// "copy", "new". None when nothing matches or two tracks match equally.
pub fn matches_track(
    new_file: &Path,
    track_titles: &[String],
    current_files: &[PathBuf],
) -> Option<usize> {
    if let Some(i) = current_files.iter().position(|p| p == new_file) {
        return Some(i);
    }
    let new_forms = name_forms(&stem(new_file));
    // Rule 2: the current files' names.
    let mut hits: Vec<usize> = Vec::new();
    for (i, p) in current_files.iter().enumerate() {
        let forms = name_forms(&stem(p));
        if forms
            .iter()
            .any(|f| !f.is_empty() && new_forms.iter().any(|g| g == f))
        {
            hits.push(i);
        }
    }
    if hits.len() == 1 {
        return Some(hits[0]);
    }
    if hits.len() > 1 {
        // The same name in two tracks: prefer one in the same folder.
        let same_dir: Vec<usize> = hits
            .iter()
            .copied()
            .filter(|&i| current_files[i].parent() == new_file.parent())
            .collect();
        return if same_dir.len() == 1 {
            Some(same_dir[0])
        } else {
            None
        };
    }
    // Rule 3: titles, the longest match first.
    let mut best: Option<(usize, usize, bool)> = None; // (words, index, tie)
    for (i, t) in track_titles.iter().enumerate() {
        let tw: Vec<String> = words(t).into_iter().map(|x| x.0).collect();
        if tw.is_empty() {
            continue;
        }
        let m = new_forms
            .iter()
            .any(|g| g.len() >= tw.len() && g[..tw.len()] == tw[..]);
        if !m {
            continue;
        }
        best = match best {
            Some((n, _, _)) if n > tw.len() => best,
            Some((n, j, _)) if n == tw.len() => Some((n, j, true)),
            _ => Some((tw.len(), i, false)),
        };
    }
    match best {
        Some((_, i, false)) => Some(i),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let p = std::env::temp_dir().join(format!(
                "nirumasterlab-watch-{tag}-{}-{:?}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn watcher(dir: &Path) -> Watcher {
        let mut w = Watcher::new().unwrap();
        w.set_debounce(Duration::from_millis(150));
        w.add(dir).unwrap();
        w
    }

    /// Poll until `want` changes arrived or a second passed.
    fn collect(w: &mut Watcher, want: usize) -> Vec<Change> {
        let t = Instant::now();
        let mut out = Vec::new();
        while t.elapsed() < Duration::from_millis(1000) {
            out.extend(w.poll());
            if out.len() >= want && !w.has_pending() {
                // A little longer, to catch anything extra.
                std::thread::sleep(Duration::from_millis(250));
                out.extend(w.poll());
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        out
    }

    #[test]
    fn watch_reports_a_new_file_once_after_it_settles() {
        let d = TempDir::new("create");
        let mut w = watcher(&d.0);
        let p = d.0.join("Ash Field v2.wav");
        let mut f = std::fs::File::create(&p).unwrap();
        for _ in 0..5 {
            f.write_all(&[0u8; 4096]).unwrap();
            f.flush().unwrap();
        }
        // Still open: nothing yet.
        std::thread::sleep(Duration::from_millis(200));
        assert!(w.poll().is_empty());
        drop(f);
        // Closed, but within the debounce.
        assert!(w.poll().is_empty());
        let got = collect(&mut w, 1);
        assert_eq!(
            got,
            vec![Change {
                path: p.clone(),
                kind: ChangeKind::Created
            }]
        );
        // Written again later: Written.
        std::fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"x")
            .unwrap();
        let got = collect(&mut w, 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, ChangeKind::Written);
    }

    #[test]
    fn watch_debounces_repeated_writes() {
        let d = TempDir::new("debounce");
        let mut w = watcher(&d.0);
        let p = d.0.join("doom.flac");
        std::fs::write(&p, b"1").unwrap();
        for k in 0..6 {
            std::thread::sleep(Duration::from_millis(40));
            assert!(w.poll().is_empty(), "reported early at {k}");
            let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
            f.write_all(&[k as u8; 1000]).unwrap();
        }
        let got = collect(&mut w, 1);
        assert_eq!(
            got,
            vec![Change {
                path: p,
                kind: ChangeKind::Created
            }]
        );
    }

    #[test]
    fn watch_reports_renames_in_and_removals() {
        let d = TempDir::new("rename");
        let other = TempDir::new("rename-src");
        let mut w = watcher(&d.0);
        // A render: written as a temporary file, renamed when done.
        let tmp = d.0.join("Black Gate.wav.part");
        std::fs::write(&tmp, vec![1u8; 10000]).unwrap();
        let fin = d.0.join("Black Gate.wav");
        std::fs::rename(&tmp, &fin).unwrap();
        // Moved in from elsewhere.
        let src = other.0.join("Hollow.aiff");
        std::fs::write(&src, b"abc").unwrap();
        let moved = d.0.join("Hollow.aiff");
        std::fs::rename(&src, &moved).unwrap();
        let got = collect(&mut w, 2);
        assert_eq!(
            got,
            vec![
                Change {
                    path: fin.clone(),
                    kind: ChangeKind::MovedIn
                },
                Change {
                    path: moved.clone(),
                    kind: ChangeKind::MovedIn
                },
            ]
        );
        std::fs::remove_file(&fin).unwrap();
        let got = collect(&mut w, 1);
        assert_eq!(
            got,
            vec![Change {
                path: fin,
                kind: ChangeKind::Removed
            }]
        );
        // A file created and deleted within the debounce: nothing.
        let brief = d.0.join("brief.wav");
        std::fs::write(&brief, b"x").unwrap();
        std::fs::remove_file(&brief).unwrap();
        assert!(collect(&mut w, 1).is_empty());
    }

    #[test]
    fn watch_ignores_non_audio_hidden_and_temporary_files() {
        let d = TempDir::new("ignore");
        let mut w = watcher(&d.0);
        for name in [
            "notes.txt",
            ".hidden.wav",
            "take.wav~",
            "render.tmp",
            "render.wav.part",
            "mix.reapeaks",
        ] {
            std::fs::write(d.0.join(name), b"x").unwrap();
        }
        std::fs::create_dir(d.0.join("sub.wav")).unwrap();
        std::fs::write(d.0.join("sub.wav").join("inner.wav"), b"x").unwrap();
        std::fs::write(d.0.join("Real Song.WAV"), b"x").unwrap();
        let got = collect(&mut w, 1);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].path.ends_with("Real Song.WAV"));
        // An extension list and a filter.
        w.set_extensions(&["txt"]);
        std::fs::write(d.0.join("b.txt"), b"x").unwrap();
        std::fs::write(d.0.join("b.wav"), b"x").unwrap();
        let got = collect(&mut w, 1);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].path.ends_with("b.txt"));
        w.set_filter(|p| p.to_string_lossy().contains("keep"));
        std::fs::write(d.0.join("keep me.bin"), b"x").unwrap();
        std::fs::write(d.0.join("drop me.bin"), b"x").unwrap();
        let got = collect(&mut w, 1);
        assert_eq!(got.len(), 1, "{got:?}");
        // Removing the folder's watch stops the reports.
        assert!(w.remove(&d.0));
        assert!(!w.remove(&d.0));
        assert!(w.folders().is_empty());
        std::fs::write(d.0.join("keep again.bin"), b"x").unwrap();
        assert!(collect(&mut w, 1).is_empty());
        // A folder that does not exist.
        assert!(w.add(&d.0.join("missing")).is_err());
    }

    #[test]
    fn watch_matches_renders_to_tracks() {
        let titles: Vec<String> = ["Ash", "Ash Field", "Black Gate", "Örnens Död", "7 Gates"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let dir = PathBuf::from("/music/album/mixes");
        let current: Vec<PathBuf> = [
            "01 Ash v1.wav",
            "02 Ash Field v2.wav",
            "black_gate-final.wav",
            "Örnens Död.flac",
            "07 7 Gates (2).wav",
        ]
        .iter()
        .map(|n| dir.join(n))
        .collect();
        let m = |name: &str| matches_track(&dir.join(name), &titles, &current);
        // The same path rewritten.
        assert_eq!(m("02 Ash Field v2.wav"), Some(1));
        // Version marks and separators.
        assert_eq!(m("03 Ash Field v2.wav"), Some(1));
        assert_eq!(m("02 Ash Field v3.wav"), Some(1));
        assert_eq!(m("Ash_Field_master_final.wav"), Some(1));
        assert_eq!(m("ash field (2).flac"), Some(1));
        assert_eq!(m("ASH-FIELD [3].wav"), Some(1));
        assert_eq!(m("Ash Field version 4.wav"), Some(1));
        assert_eq!(m("01 Ash take 2.wav"), Some(0));
        assert_eq!(m("Black Gate v5 mixdown.wav"), Some(2));
        // Unicode case.
        assert_eq!(m("ÖRNENS DÖD v2.wav"), Some(3));
        assert_eq!(m("örnens_död_final.wav"), Some(3));
        // A title that starts with a number.
        assert_eq!(m("7 Gates.wav"), Some(4));
        assert_eq!(m("07 7 Gates (3).wav"), Some(4));
        // Starts with a title at a word boundary; the longest wins.
        assert_eq!(m("Ash Field alt bus print.wav"), Some(1));
        assert_eq!(m("Ashes.wav"), None);
        assert_eq!(m("Something Else.wav"), None);
        // No current files: titles only.
        assert_eq!(
            matches_track(Path::new("/x/ash field v9.wav"), &titles, &[]),
            Some(1)
        );
        assert_eq!(
            matches_track(Path::new("/x/Black Gate (2).wav"), &titles, &[]),
            Some(2)
        );
    }
}

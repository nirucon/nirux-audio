//! The file browser's logic, apart from the drawing (`gui::filebrowser`):
//! places (one shared file for every plugin), folder listings and
//! recursive searches on worker threads, filtering, sorting, type-ahead,
//! the back and forward history, audio file headers read lazily with a
//! cache, and the recent files, favourites and last folders kept on disk.
//!
//! Everything here runs on the editor's thread or on threads it starts;
//! nothing is used by the audio thread.
use std::cmp::Ordering as CmpOrdering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::SystemTime;

/// How many recent files are kept (all plugins share the list).
pub const RECENT_FILES: usize = 40;
/// A recursive search stops after this many hits.
pub const SEARCH_CAP: usize = 2000;
/// ... or after looking in this many folders.
pub const SEARCH_DIRS: usize = 60_000;
/// ... and never goes deeper than this.
pub const SEARCH_DEPTH: usize = 16;
/// A folder listing shows at most this many entries.
pub const LIST_CAP: usize = 50_000;

// ------------------------------------------------------------ paths

/// The home folder (or `/`).
pub fn home() -> PathBuf {
    crate::preset::home().unwrap_or_else(|| PathBuf::from("/"))
}

/// `~/x` and `~` become the home folder; other paths stay.
pub fn expand(text: &str, home: &Path) -> PathBuf {
    if text == "~" {
        return home.to_path_buf();
    }
    match text.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(text),
    }
}

/// A path under the home folder written as `~/...` (the places file
/// stays right when the home folder moves).
pub fn contract(path: &Path, home: &Path) -> String {
    if home != Path::new("/") {
        if path == home {
            return "~".into();
        }
        if let Ok(rest) = path.strip_prefix(home) {
            return format!("~/{}", rest.to_string_lossy());
        }
    }
    path.to_string_lossy().into_owned()
}

/// The last part of a path, for names ("/" for the root).
pub fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Write `text` to `path` atomically (a temporary file renamed over it).
fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::other("no folder"))?;
    fs::create_dir_all(dir)?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let tmp = dir.join(format!(
        ".{}.{}.{}.tmp",
        path.file_name().and_then(|f| f.to_str()).unwrap_or("file"),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

// ----------------------------------------------------------- places

/// A folder in the side list.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
}

/// The places every user starts with (those that exist): the drum
/// machine collection, Music, Downloads (or the Swedish Hämtningar) and
/// the home folder. The plugin's own library is always shown above them
/// and is not part of the list.
pub fn default_places(home: &Path) -> Vec<Place> {
    let mut v = Vec::new();
    let mut add = |name: &str, p: PathBuf| {
        if p.is_dir() && !v.iter().any(|x: &Place| x.path == p) {
            v.push(Place {
                name: name.into(),
                path: p,
            });
        }
    };
    add("Drum machines", home.join("Music/Drum-machines"));
    add("Music", home.join("Music"));
    add("Downloads", home.join("Downloads"));
    add("Hämtningar", home.join("Hämtningar"));
    add("Home", home.to_path_buf());
    v
}

/// A TOML basic string.
fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if c.is_control() => o.push_str(&format!("\\u{:04X}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The value of a `key = value` line: a basic or literal TOML string.
fn unquote(v: &str) -> Option<String> {
    let v = v.trim();
    if let Some(lit) = v.strip_prefix('\'') {
        return lit.find('\'').map(|e| lit[..e].to_string());
    }
    let body = v.strip_prefix('"')?;
    let mut out = String::new();
    let mut it = body.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(out),
            '\\' => match it.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'u' => {
                    let h: String = it.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&h, 16).ok()?)?);
                }
                'U' => {
                    let h: String = it.by_ref().take(8).collect();
                    out.push(char::from_u32(u32::from_str_radix(&h, 16).ok()?)?);
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
    None
}

/// Parse a places file: `[[place]]` tables with `name` and `path`.
/// Unknown keys and tables are ignored; a place without a path is skipped,
/// one without a name is named after its folder.
pub fn parse_places(text: &str, home: &Path) -> Vec<Place> {
    let mut out = Vec::new();
    let mut cur: Option<(Option<String>, Option<String>)> = None;
    let flush = |cur: &mut Option<(Option<String>, Option<String>)>, out: &mut Vec<Place>| {
        if let Some((name, Some(path))) = cur.take() {
            if !path.trim().is_empty() {
                let p = expand(path.trim(), home);
                let name = name
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| base_name(&p));
                out.push(Place { name, path: p });
            }
        }
    };
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if l.starts_with('[') {
            flush(&mut cur, &mut out);
            if l.replace(' ', "") == "[[place]]" {
                cur = Some((None, None));
            }
            continue;
        }
        let Some(c) = cur.as_mut() else { continue };
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        match k.trim() {
            "name" => c.0 = unquote(v),
            "path" => c.1 = unquote(v),
            _ => {}
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// The text of a places file.
pub fn places_text(list: &[Place], home: &Path) -> String {
    let mut t = String::from(
        "# NIRUX AUDIO places: the folders on the left of every plugin's file\n\
         # browser, in this order. Shared by all plugins; edit it here or in the\n\
         # browser (right click a place). `~/` is your home folder.\n",
    );
    for p in list {
        t.push_str("\n[[place]]\n");
        t.push_str(&format!("name = {}\n", quote(&p.name)));
        t.push_str(&format!("path = {}\n", quote(&contract(&p.path, home))));
    }
    t
}

/// `$XDG_CONFIG_HOME/nirux-audio/places.toml`.
pub fn places_path() -> PathBuf {
    crate::gui::theme::config_home().join("nirux-audio/places.toml")
}

/// The user's places. Without a places file the defaults are shown; the
/// first change writes the file with the whole list.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// None: kept in memory only (pictures, tests).
    pub path: Option<PathBuf>,
    pub home: PathBuf,
    pub list: Vec<Place>,
    stamp: Option<(SystemTime, u64)>,
}

impl Places {
    pub fn load(path: Option<PathBuf>, home: &Path) -> Places {
        let mut p = Places {
            path,
            home: home.to_path_buf(),
            list: Vec::new(),
            stamp: None,
        };
        p.reload();
        p
    }

    /// Places kept in memory only (pictures, tests).
    pub fn memory(list: Vec<Place>, home: &Path) -> Places {
        Places {
            path: None,
            home: home.to_path_buf(),
            list,
            stamp: None,
        }
    }

    fn file_stamp(&self) -> Option<(SystemTime, u64)> {
        let p = self.path.as_ref()?;
        let m = fs::metadata(p).ok()?;
        Some((m.modified().ok()?, m.len()))
    }

    /// Read the file again when it changed (another plugin, a hand edit).
    pub fn reload_if_changed(&mut self) -> bool {
        if self.path.is_none() || self.file_stamp() == self.stamp {
            return false;
        }
        self.reload();
        true
    }

    pub fn reload(&mut self) {
        let Some(p) = self.path.clone() else {
            if self.list.is_empty() {
                self.list = default_places(&self.home);
            }
            return;
        };
        self.stamp = self.file_stamp();
        self.list = match fs::read_to_string(&p) {
            Ok(t) => parse_places(&t, &self.home),
            Err(_) => default_places(&self.home),
        };
    }

    pub fn save(&mut self) -> io::Result<()> {
        let Some(p) = self.path.clone() else {
            return Ok(());
        };
        write_atomic(&p, &places_text(&self.list, &self.home))?;
        self.stamp = self.file_stamp();
        Ok(())
    }

    /// Add a folder (named after it) at the end; false when it is
    /// already a place.
    pub fn add(&mut self, path: &Path) -> io::Result<bool> {
        self.reload_if_changed();
        if self.list.iter().any(|p| p.path == path) {
            return Ok(false);
        }
        self.list.push(Place {
            name: base_name(path),
            path: path.to_path_buf(),
        });
        self.save()?;
        Ok(true)
    }

    pub fn rename(&mut self, i: usize, name: &str) -> io::Result<()> {
        let name = name.trim();
        if let Some(p) = self.list.get_mut(i) {
            if !name.is_empty() {
                p.name = name.to_string();
            }
        }
        self.save()
    }

    pub fn remove(&mut self, i: usize) -> io::Result<()> {
        if i < self.list.len() {
            self.list.remove(i);
        }
        self.save()
    }

    /// Move place `i` up (`d` < 0) or down; returns its new index.
    pub fn shift(&mut self, i: usize, d: i32) -> io::Result<usize> {
        let n = self.list.len();
        if i >= n {
            return Ok(i);
        }
        let j = (i as i64 + d as i64).clamp(0, n as i64 - 1) as usize;
        if j != i {
            let p = self.list.remove(i);
            self.list.insert(j, p);
            self.save()?;
        }
        Ok(j)
    }
}

// -------------------------------------------------------- path lists

/// Paths kept in a text file, one per line (nothing trimmed: a file name
/// may start with a space).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathList {
    pub path: Option<PathBuf>,
    pub items: Vec<String>,
}

impl PathList {
    pub fn load(path: Option<PathBuf>) -> PathList {
        let mut l = PathList {
            path,
            items: Vec::new(),
        };
        l.reload();
        l
    }

    pub fn reload(&mut self) {
        let Some(p) = &self.path else { return };
        self.items.clear();
        if let Ok(text) = fs::read_to_string(p) {
            for line in text.split('\n') {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if !line.is_empty() && !self.items.iter().any(|x| x == line) {
                    self.items.push(line.to_string());
                }
            }
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(p) = &self.path else { return Ok(()) };
        let mut t = String::new();
        for i in &self.items {
            t.push_str(i);
            t.push('\n');
        }
        write_atomic(p, &t)
    }

    pub fn contains(&self, item: &str) -> bool {
        self.items.iter().any(|x| x == item)
    }

    /// Add or remove; returns whether it is in the list now.
    pub fn toggle(&mut self, item: &str) -> io::Result<bool> {
        self.reload();
        let now = if let Some(i) = self.items.iter().position(|x| x == item) {
            self.items.remove(i);
            false
        } else {
            self.items.push(item.to_string());
            true
        };
        self.save()?;
        Ok(now)
    }

    /// Put `item` first, keep at most `cap`, save.
    pub fn push_front(&mut self, item: &str, cap: usize) -> io::Result<()> {
        self.reload();
        if self.items.first().is_some_and(|x| x == item) {
            return Ok(());
        }
        self.items.retain(|x| x != item);
        self.items.insert(0, item.to_string());
        self.items.truncate(cap);
        self.save()
    }
}

/// The browser's lists on disk: recent files and favourites (shared by
/// every plugin) and the last folder of each plugin's file fields.
#[derive(Clone, Debug, Default)]
pub struct Store {
    pub recent: PathList,
    pub favourites: PathList,
    /// `key<TAB>folder` lines (key: plugin slug and field).
    last: PathList,
}

impl Store {
    /// In `<config>/nirux-audio/browser/`; None keeps everything in memory.
    pub fn load(config: Option<&Path>) -> Store {
        let at = |f: &str| config.map(|c| c.join("nirux-audio/browser").join(f));
        Store {
            recent: PathList::load(at("recent.txt")),
            favourites: PathList::load(at("favourites.txt")),
            last: PathList::load(at("last-folders.txt")),
        }
    }

    pub fn last_folder(&mut self, key: &str) -> Option<PathBuf> {
        self.last.reload();
        let pre = format!("{key}\t");
        self.last
            .items
            .iter()
            .find_map(|l| l.strip_prefix(&pre).map(PathBuf::from))
    }

    pub fn set_last_folder(&mut self, key: &str, dir: &Path) {
        let line = format!("{key}\t{}", dir.to_string_lossy());
        if self.last.items.first() == Some(&line) {
            return;
        }
        self.last.reload();
        let pre = format!("{key}\t");
        self.last.items.retain(|l| !l.starts_with(&pre));
        self.last.items.insert(0, line);
        self.last.items.truncate(200);
        let _ = self.last.save();
    }
}

// ---------------------------------------------------------- entries

/// A row of a listing.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// A zip archive (imported into the library when loaded).
    pub zip: bool,
}

impl Entry {
    pub fn hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    pub fn of(path: &Path) -> Option<Entry> {
        let md = fs::metadata(path).ok()?;
        Some(Entry {
            name: base_name(path),
            path: path.to_path_buf(),
            dir: md.is_dir(),
            size: if md.is_dir() { 0 } else { md.len() },
            modified: md.modified().ok(),
            zip: has_ext(path, &["zip"]),
        })
    }
}

/// What a listing shows: folders, files with one of `exts`, and zip
/// archives when `zips`.
#[derive(Clone, Debug, PartialEq)]
pub struct Kinds {
    pub exts: Vec<String>,
    pub zips: bool,
}

impl Kinds {
    pub fn new(exts: &[&str], zips: bool) -> Kinds {
        Kinds {
            exts: exts.iter().map(|e| e.to_ascii_lowercase()).collect(),
            zips,
        }
    }

    pub fn accepts(&self, p: &Path) -> bool {
        let Some(e) = p.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        let e = e.to_ascii_lowercase();
        self.exts.contains(&e) || (self.zips && e == "zip")
    }
}

/// Folders and matching files directly in `dir` (hidden ones too; the
/// view hides them). Symbolic links are followed.
pub fn read_dir(dir: &Path, kinds: &Kinds) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir)?.flatten() {
        if out.len() >= LIST_CAP {
            break;
        }
        let path = e.path();
        let ft = e.file_type().ok();
        let link = ft.is_some_and(|t| t.is_symlink());
        let md = if link {
            fs::metadata(&path).ok()
        } else {
            e.metadata().ok()
        };
        let Some(md) = md else { continue };
        let dir = md.is_dir();
        if !dir && !kinds.accepts(&path) {
            continue;
        }
        out.push(Entry {
            name: e.file_name().to_string_lossy().into_owned(),
            zip: !dir && has_ext(&path, &["zip"]),
            path,
            dir,
            size: if dir { 0 } else { md.len() },
            modified: md.modified().ok(),
        });
    }
    Ok(out)
}

/// How many files with one of `exts` are directly in `dir`.
pub fn count_files(dir: &Path, exts: &[&str]) -> usize {
    fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .take(LIST_CAP)
                .filter(|e| has_ext(&e.path(), exts) && e.path().is_file())
                .count()
        })
        .unwrap_or(0)
}

// ------------------------------------------------- filter and sorting

/// Every word of `query` is in `name` (case does not matter).
pub fn matches(name: &str, query: &str) -> bool {
    let n = name.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|w| n.contains(w))
}

/// Names compared the way people read them: case does not matter and
/// numbers count by value ("Kick 2" before "Kick 10").
pub fn natural_cmp(a: &str, b: &str) -> CmpOrdering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return CmpOrdering::Less,
            (Some(_), None) => return CmpOrdering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut nx = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    nx.push(c);
                    x.next();
                }
                let mut ny = String::new();
                while let Some(d) = y.peek().copied().filter(char::is_ascii_digit) {
                    ny.push(d);
                    y.next();
                }
                let tx = nx.trim_start_matches('0');
                let ty = ny.trim_start_matches('0');
                let o = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if o != CmpOrdering::Equal {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o != CmpOrdering::Equal {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Date,
    Length,
    Size,
}

impl Sort {
    pub fn key(self) -> &'static str {
        match self {
            Sort::Name => "name",
            Sort::Date => "date",
            Sort::Length => "length",
            Sort::Size => "size",
        }
    }

    pub fn from_key(k: &str) -> Sort {
        match k {
            "date" => Sort::Date,
            "length" => Sort::Length,
            "size" => Sort::Size,
            _ => Sort::Name,
        }
    }
}

/// The order of `entries` to show: folders first, then files, by `sort`
/// (`length` gives a file's seconds when its header has been read; files
/// not read yet come last). `desc` reverses within folders and files.
pub fn sort_view(
    entries: &[Entry],
    idx: &mut [usize],
    sort: Sort,
    desc: bool,
    length: &dyn Fn(&Entry) -> Option<f64>,
) {
    idx.sort_by(|&a, &b| {
        let (ea, eb) = (&entries[a], &entries[b]);
        if ea.dir != eb.dir {
            return eb.dir.cmp(&ea.dir);
        }
        let by_name = || natural_cmp(&ea.name, &eb.name);
        let o = match sort {
            Sort::Name => by_name(),
            Sort::Date => ea.modified.cmp(&eb.modified).then_with(by_name),
            Sort::Size => ea.size.cmp(&eb.size).then_with(by_name),
            Sort::Length => match (length(ea), length(eb)) {
                (Some(x), Some(y)) => x.total_cmp(&y).then_with(by_name),
                (Some(_), None) => return CmpOrdering::Less,
                (None, Some(_)) => return CmpOrdering::Greater,
                (None, None) => by_name(),
            },
        };
        if desc {
            o.reverse()
        } else {
            o
        }
    });
}

/// Type-ahead: the first name after `from` (wrapping) that starts with
/// `prefix`, else the first that holds it.
pub fn type_ahead(names: &[&str], from: usize, prefix: &str) -> Option<usize> {
    let p = prefix.to_lowercase();
    if p.is_empty() || names.is_empty() {
        return None;
    }
    let n = names.len();
    let order = (0..n).map(|k| (from + k) % n);
    let lower: Vec<String> = names.iter().map(|s| s.to_lowercase()).collect();
    order
        .clone()
        .find(|&i| lower[i].starts_with(&p))
        .or_else(|| order.clone().find(|&i| lower[i].contains(&p)))
}

// ---------------------------------------------------------- history

/// Where the browser is.
#[derive(Clone, Debug, PartialEq)]
pub enum Loc {
    Dir(PathBuf),
    /// Files found under `root` whose names hold `query`.
    Search {
        root: PathBuf,
        query: String,
    },
    Recent,
    Favourites,
}

/// Back and forward through the places visited.
#[derive(Clone, Debug)]
pub struct History {
    pub loc: Loc,
    back: Vec<Loc>,
    fwd: Vec<Loc>,
}

impl History {
    pub fn new(loc: Loc) -> History {
        History {
            loc,
            back: Vec::new(),
            fwd: Vec::new(),
        }
    }

    pub fn go(&mut self, loc: Loc) {
        if loc == self.loc {
            return;
        }
        let old = std::mem::replace(&mut self.loc, loc);
        self.back.push(old);
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.fwd.clear();
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.fwd.is_empty()
    }

    pub fn back(&mut self) -> bool {
        match self.back.pop() {
            Some(l) => {
                let old = std::mem::replace(&mut self.loc, l);
                self.fwd.push(old);
                true
            }
            None => false,
        }
    }

    pub fn forward(&mut self) -> bool {
        match self.fwd.pop() {
            Some(l) => {
                let old = std::mem::replace(&mut self.loc, l);
                self.back.push(old);
                true
            }
            None => false,
        }
    }

    /// The folder above the current one (a search goes to its root).
    pub fn parent(&self) -> Option<PathBuf> {
        match &self.loc {
            Loc::Dir(d) => d.parent().map(Path::to_path_buf),
            Loc::Search { root, .. } => Some(root.clone()),
            _ => None,
        }
    }

    /// The folder shown, or the folder a search looks in.
    pub fn dir(&self) -> Option<&Path> {
        match &self.loc {
            Loc::Dir(d) => Some(d),
            Loc::Search { root, .. } => Some(root),
            _ => None,
        }
    }
}

// --------------------------------------------------------- workers

/// A job on its own thread; `poll` gives its result once.
pub struct Job<T> {
    rx: Receiver<T>,
    pub cancel: Arc<AtomicBool>,
}

impl<T: Send + 'static> Job<T> {
    pub fn spawn(f: impl FnOnce(&AtomicBool) -> T + Send + 'static) -> Job<T> {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let _ = std::thread::Builder::new()
            .name("niruaudio-files".into())
            .spawn(move || {
                let _ = tx.send(f(&c));
            });
        Job { rx, cancel }
    }

    /// The result, once it is there (None while it runs).
    pub fn poll(&self) -> Option<T> {
        self.rx.try_recv().ok()
    }

    /// Whether the thread is gone without a result.
    pub fn failed(&self) -> bool {
        matches!(self.rx.try_recv(), Err(TryRecvError::Disconnected))
    }

    /// Wait for the result (tests).
    pub fn wait(&self) -> Option<T> {
        self.rx.recv().ok()
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// What a search found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub entries: Vec<Entry>,
    pub folders_seen: usize,
    /// It stopped at `SEARCH_CAP` hits or `SEARCH_DIRS` folders.
    pub capped: bool,
    pub cancelled: bool,
}

/// Files (and folders) under `root` whose names hold every word of
/// `query`, breadth first, at most `cap` hits; hidden folders and files
/// are skipped unless `hidden`. Stops soon after `cancel` is set.
pub fn search(
    root: &Path,
    query: &str,
    kinds: &Kinds,
    hidden: bool,
    cap: usize,
    cancel: &AtomicBool,
) -> Found {
    let mut f = Found::default();
    let mut queue = std::collections::VecDeque::new();
    queue.push_back((root.to_path_buf(), 0usize));
    let mut seen = HashSet::new();
    while let Some((dir, depth)) = queue.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            f.cancelled = true;
            break;
        }
        if f.folders_seen >= SEARCH_DIRS {
            f.capped = true;
            break;
        }
        // A folder linked twice (or a loop of links) is read once.
        if let Ok(real) = fs::canonicalize(&dir) {
            if !seen.insert(real) {
                continue;
            }
        }
        f.folders_seen += 1;
        let Ok(mut list) = read_dir(&dir, kinds) else {
            continue;
        };
        list.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        for e in list {
            if !hidden && e.hidden() {
                continue;
            }
            if matches(&e.name, query) {
                f.entries.push(e.clone());
                if f.entries.len() >= cap {
                    f.capped = true;
                    return f;
                }
            }
            if e.dir && depth + 1 < SEARCH_DEPTH {
                queue.push_back((e.path, depth + 1));
            }
        }
    }
    f
}

// ---------------------------------------------------- audio headers

/// What an audio file's header says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub seconds: f64,
    pub rate: u32,
    pub channels: u16,
    /// Bits per sample (0: not given, such as Ogg Vorbis).
    pub bits: u16,
}

fn le16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn le32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn be16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// An IEEE 754 80-bit extended float (AIFF's sample rate).
fn extended(b: &[u8]) -> Option<f64> {
    let b = b.get(..10)?;
    let exp = (((b[0] & 0x7f) as i32) << 8) | b[1] as i32;
    let mant = u64::from_be_bytes(b[2..10].try_into().ok()?);
    if exp == 0 && mant == 0 {
        return Some(0.0);
    }
    let v = mant as f64 * 2f64.powi(exp - 16383 - 63);
    Some(if b[0] & 0x80 != 0 { -v } else { v })
}

/// Read a WAV (RIFF, RF64), AIFF, FLAC or Ogg Vorbis header; other files
/// (and broken ones) give None. Reads at most a few kilobytes, plus the
/// end of an Ogg file for its length.
pub fn read_info(path: &Path) -> Option<Info> {
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = vec![0u8; 12];
    f.read_exact(&mut head).ok()?;
    match &head[0..4] {
        b"RIFF" | b"RF64" if &head[8..12] == b"WAVE" => {
            wav_info(&mut f, len, &head[0..4] == b"RF64")
        }
        b"FORM" if &head[8..12] == b"AIFF" || &head[8..12] == b"AIFC" => aiff_info(&mut f),
        b"fLaC" => {
            let mut b = vec![0u8; 34];
            f.seek(SeekFrom::Start(8)).ok()?;
            f.read_exact(&mut b).ok()?;
            // STREAMINFO: 20 bits rate, 3 bits channels-1, 5 bits bps-1, 36 bits samples.
            let rate = (be32(&b, 10)? >> 12) & 0xfffff;
            let channels = ((b[12] >> 1) & 7) as u16 + 1;
            let bits = ((((b[12] & 1) << 4) | (b[13] >> 4)) + 1) as u16;
            let total = (((b[13] & 0x0f) as u64) << 32) | be32(&b, 14)? as u64;
            (rate > 0).then_some(Info {
                seconds: total as f64 / rate as f64,
                rate,
                channels,
                bits,
            })
        }
        b"OggS" => ogg_info(&mut f, len),
        _ => None,
    }
}

fn wav_info(f: &mut fs::File, len: u64, rf64: bool) -> Option<Info> {
    let mut pos = 12u64;
    let mut fmt: Option<(u16, u32, u16, u16)> = None;
    let mut big_data: Option<u64> = None;
    for _ in 0..64 {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let size = le32(&h, 4)? as u64;
        match &h[0..4] {
            b"ds64" => {
                let mut b = [0u8; 24];
                f.read_exact(&mut b).ok()?;
                big_data = Some(u64::from_le_bytes(b[8..16].try_into().ok()?));
            }
            b"fmt " => {
                let mut b = [0u8; 16];
                f.read_exact(&mut b).ok()?;
                fmt = Some((le16(&b, 0)?, le32(&b, 4)?, le16(&b, 2)?, le16(&b, 14)?));
            }
            b"data" => {
                let (_, rate, ch, bits) = fmt?;
                let data = if rf64 && size == 0xffff_ffff {
                    big_data?
                } else {
                    size.min(len.saturating_sub(pos + 8))
                };
                let frame = (ch as u64 * bits.div_ceil(8) as u64).max(1);
                if rate == 0 || ch == 0 {
                    return None;
                }
                return Some(Info {
                    seconds: (data / frame) as f64 / rate as f64,
                    rate,
                    channels: ch,
                    bits,
                });
            }
            _ => {}
        }
        pos += 8 + size + (size & 1);
        if pos >= len {
            break;
        }
    }
    None
}

fn aiff_info(f: &mut fs::File) -> Option<Info> {
    let mut pos = 12u64;
    for _ in 0..64 {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let size = be32(&h, 4)? as u64;
        if &h[0..4] == b"COMM" {
            let mut b = [0u8; 18];
            f.read_exact(&mut b).ok()?;
            let channels = be16(&b, 0)?;
            let frames = be32(&b, 2)?;
            let bits = be16(&b, 6)?;
            let rate = extended(&b[8..18])?;
            if rate <= 0.0 || channels == 0 {
                return None;
            }
            return Some(Info {
                seconds: frames as f64 / rate,
                rate: rate.round() as u32,
                channels,
                bits,
            });
        }
        pos += 8 + size + (size & 1);
    }
    None
}

fn ogg_info(f: &mut fs::File, len: u64) -> Option<Info> {
    let mut b = vec![0u8; 4096.min(len as usize)];
    f.seek(SeekFrom::Start(0)).ok()?;
    f.read_exact(&mut b).ok()?;
    // The first page holds the Vorbis identification header.
    let segs = *b.get(26)? as usize;
    let body = 27 + segs;
    if b.get(body..body + 7)? != b"\x01vorbis" {
        return None;
    }
    let channels = *b.get(body + 11)? as u16;
    let rate = le32(&b, body + 12)?;
    // The last page's granule position is the length in samples.
    let tail = 65536.min(len);
    let mut t = vec![0u8; tail as usize];
    f.seek(SeekFrom::Start(len - tail)).ok()?;
    f.read_exact(&mut t).ok()?;
    let at = (0..t.len().saturating_sub(14))
        .rev()
        .find(|&i| &t[i..i + 4] == b"OggS")?;
    let granule = u64::from_le_bytes(t.get(at + 6..at + 14)?.try_into().ok()?);
    if rate == 0 || channels == 0 || granule == u64::MAX {
        return None;
    }
    Some(Info {
        seconds: granule as f64 / rate as f64,
        rate,
        channels,
        bits: 0,
    })
}

/// File types whose headers `read_info` reads.
pub fn has_info(p: &Path) -> bool {
    has_ext(
        p,
        &["wav", "wave", "aif", "aiff", "aifc", "flac", "ogg", "oga"],
    )
}

/// A header the worker read: the file, its time, what it says.
type HeaderResult = (PathBuf, Option<SystemTime>, Option<Info>);

/// Headers read on a worker thread, kept for the editor's life.
#[derive(Default)]
pub struct InfoCache {
    map: HashMap<PathBuf, (Option<SystemTime>, Option<Info>)>,
    pending: HashSet<PathBuf>,
    tx: Option<Sender<(PathBuf, Option<SystemTime>)>>,
    rx: Option<Receiver<HeaderResult>>,
}

impl InfoCache {
    /// The header of `e`, if it has been read (None also for a file
    /// without one).
    pub fn get(&self, e: &Entry) -> Option<Info> {
        self.map
            .get(&e.path)
            .filter(|(m, _)| *m == e.modified)
            .and_then(|(_, i)| *i)
    }

    /// Whether `e`'s header has been read (or it has none to read).
    pub fn known(&self, e: &Entry) -> bool {
        e.dir || !has_info(&e.path) || self.map.get(&e.path).is_some_and(|(m, _)| *m == e.modified)
    }

    /// Ask for the headers of `entries` not read yet.
    pub fn request<'a>(&mut self, entries: impl Iterator<Item = &'a Entry>) {
        for e in entries {
            if self.known(e) || self.pending.contains(&e.path) {
                continue;
            }
            if self.tx.is_none() {
                let (tx, jobs) = mpsc::channel::<(PathBuf, Option<SystemTime>)>();
                let (done, rx) = mpsc::channel();
                let _ = std::thread::Builder::new()
                    .name("niruaudio-headers".into())
                    .spawn(move || {
                        while let Ok((p, m)) = jobs.recv() {
                            let info = read_info(&p);
                            if done.send((p, m, info)).is_err() {
                                break;
                            }
                        }
                    });
                self.tx = Some(tx);
                self.rx = Some(rx);
            }
            if let Some(tx) = &self.tx {
                if tx.send((e.path.clone(), e.modified)).is_ok() {
                    self.pending.insert(e.path.clone());
                }
            }
        }
    }

    /// Take what the worker read; true when anything came.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let mut any = false;
        while let Ok((p, m, info)) = rx.try_recv() {
            self.pending.remove(&p);
            if self.map.len() > 50_000 {
                self.map.clear();
            }
            self.map.insert(p, (m, info));
            any = true;
        }
        any
    }

    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }
}

// -------------------------------------------------------- formatting

/// "1.24 s", "2:05", "1:02:03".
pub fn format_seconds(s: f64) -> String {
    if s < 10.0 {
        format!("{s:.2} s")
    } else if s < 60.0 {
        format!("{s:.1} s")
    } else {
        let t = s.round() as u64;
        if t >= 3600 {
            format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
        } else {
            format!("{}:{:02}", t / 60, t % 60)
        }
    }
}

/// "812 B", "14 KB", "3.2 MB", "1.1 GB".
pub fn format_size(b: u64) -> String {
    let k = 1024.0;
    let f = b as f64;
    if f < k {
        format!("{b} B")
    } else if f < k * k {
        format!("{:.0} KB", f / k)
    } else if f < k * k * k {
        format!("{:.1} MB", f / (k * k))
    } else {
        format!("{:.1} GB", f / (k * k * k))
    }
}

/// "44.1 kHz", "48 kHz".
pub fn format_rate(r: u32) -> String {
    if r % 1000 == 0 {
        format!("{} kHz", r / 1000)
    } else {
        format!("{:.1} kHz", r as f64 / 1000.0)
    }
}

/// A file time as "2026-11-30" (UTC, today: "14:05").
pub fn format_date(t: SystemTime, now: SystemTime) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let now = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    if days == now.div_euclid(86400) {
        let r = secs.rem_euclid(86400);
        return format!("{:02}:{:02}", r / 3600, r / 60 % 60);
    }
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("niruaudio-fb-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn wav(path: &Path, rate: u32, ch: usize, frames: usize) {
        let chans = vec![vec![0.1f32; frames]; ch];
        fs::write(path, crate::wav::write(rate, 16, false, &chans)).unwrap();
    }

    #[test]
    fn places_load_save_edit_and_missing_folders() {
        let d = tmp("places");
        let home = d.join("home");
        fs::create_dir_all(home.join("Music/Drum-machines")).unwrap();
        fs::create_dir_all(home.join("Hämtningar")).unwrap();
        let file = d.join("cfg/nirux-audio/places.toml");
        // No file: the defaults that exist, nothing written.
        let mut p = Places::load(Some(file.clone()), &home);
        let names: Vec<&str> = p.list.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Drum machines", "Music", "Hämtningar", "Home"]);
        assert!(!file.exists());
        // Add, rename, move, remove: written each time, home as ~/.
        let extra = d.join("elsewhere/Field \"Rec\"");
        fs::create_dir_all(&extra).unwrap();
        assert!(p.add(&extra).unwrap());
        assert!(!p.add(&extra).unwrap(), "no duplicates");
        p.rename(4, "Field recordings").unwrap();
        assert_eq!(p.shift(4, -1).unwrap(), 3);
        assert_eq!(p.shift(0, -1).unwrap(), 0);
        p.remove(1).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("path = \"~/Music/Drum-machines\""), "{text}");
        assert!(text.contains("name = \"Field recordings\""));
        let again = Places::load(Some(file.clone()), &home);
        let names: Vec<&str> = again.list.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(
            names,
            ["Drum machines", "Hämtningar", "Field recordings", "Home"]
        );
        assert_eq!(again.list[2].path, extra);
        // A hand-edited file: comments, literal strings, a missing folder
        // (kept: an unplugged drive), a place without a name.
        fs::write(
            &file,
            "# mine\n[[place]]\nname = 'Gone'\npath = \"/no/such/folder\"\n\n[[ place ]]\npath = \"~/Music\"\n[other]\nname = \"x\"\n",
        )
        .unwrap();
        let mut p = again;
        assert!(p.reload_if_changed(), "a changed file is read again");
        assert_eq!(p.list.len(), 2);
        assert_eq!(p.list[0].name, "Gone");
        assert!(!p.list[0].path.is_dir());
        assert_eq!(p.list[1].name, "Music");
        assert_eq!(p.list[1].path, home.join("Music"));
        // Strings round trip with escapes.
        let odd = "a\"b\\c\td ü";
        assert_eq!(unquote(&quote(odd)).as_deref(), Some(odd));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn listing_filter_sort_and_type_ahead() {
        let d = tmp("list");
        fs::create_dir_all(d.join("Kit B")).unwrap();
        fs::create_dir_all(d.join(".hidden")).unwrap();
        wav(&d.join("Kick 10.wav"), 44100, 1, 44100);
        wav(&d.join("kick 2.WAV"), 48000, 2, 4800);
        wav(&d.join("Snare.wav"), 44100, 1, 22050);
        fs::write(d.join("notes.txt"), "x").unwrap();
        fs::write(d.join("pack.zip"), "x").unwrap();
        let e = read_dir(&d, &Kinds::new(&["wav"], false)).unwrap();
        assert_eq!(e.len(), 5, "{e:?}");
        let e = read_dir(&d, &Kinds::new(&["wav"], true)).unwrap();
        assert_eq!(e.len(), 6);
        assert!(e.iter().any(|x| x.zip));
        let mut idx: Vec<usize> = (0..e.len()).filter(|&i| !e[i].hidden()).collect();
        let names = |idx: &[usize]| idx.iter().map(|&i| e[i].name.clone()).collect::<Vec<_>>();
        sort_view(&e, &mut idx, Sort::Name, false, &|_| None);
        assert_eq!(
            names(&idx),
            [
                "Kit B",
                "kick 2.WAV",
                "Kick 10.wav",
                "pack.zip",
                "Snare.wav"
            ]
        );
        let cache: HashMap<String, f64> = e
            .iter()
            .filter_map(|x| read_info(&x.path).map(|i| (x.name.clone(), i.seconds)))
            .collect();
        sort_view(&e, &mut idx, Sort::Length, false, &|x| {
            cache.get(&x.name).copied()
        });
        assert_eq!(
            names(&idx),
            [
                "Kit B",
                "kick 2.WAV",
                "Snare.wav",
                "Kick 10.wav",
                "pack.zip"
            ]
        );
        sort_view(&e, &mut idx, Sort::Length, true, &|x| {
            cache.get(&x.name).copied()
        });
        assert_eq!(names(&idx)[1], "Kick 10.wav");
        sort_view(&e, &mut idx, Sort::Size, false, &|_| None);
        assert_eq!(names(&idx)[1], "pack.zip");
        // Filter: every word, any case.
        assert!(matches("Kick 10.wav", "KICK 1"));
        assert!(!matches("Kick 10.wav", "kick snare"));
        // Type-ahead from the selection, wrapping; then "contains".
        let n = ["Kit B", "kick 2.WAV", "Kick 10.wav", "Snare.wav"];
        assert_eq!(type_ahead(&n, 0, "ki"), Some(0));
        assert_eq!(type_ahead(&n, 1, "ki"), Some(1));
        assert_eq!(type_ahead(&n, 3, "kick"), Some(1));
        assert_eq!(type_ahead(&n, 0, "nare"), Some(3));
        assert_eq!(type_ahead(&n, 0, "zz"), None);
        assert_eq!(count_files(&d, &["wav"]), 3);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn history_back_forward_and_up() {
        let mut h = History::new(Loc::Dir("/a".into()));
        assert!(!h.can_back());
        h.go(Loc::Dir("/a/b".into()));
        h.go(Loc::Dir("/a/b/c".into()));
        h.go(Loc::Dir("/a/b/c".into()));
        assert!(h.back());
        assert_eq!(h.loc, Loc::Dir("/a/b".into()));
        assert!(h.back());
        assert!(!h.back());
        assert!(h.forward());
        assert_eq!(h.loc, Loc::Dir("/a/b".into()));
        // A new place clears forward.
        h.go(Loc::Recent);
        assert!(!h.can_forward());
        assert_eq!(h.parent(), None);
        h.go(Loc::Search {
            root: "/a/b".into(),
            query: "kick".into(),
        });
        assert_eq!(h.parent(), Some("/a/b".into()));
        assert_eq!(h.dir(), Some(Path::new("/a/b")));
        h.back();
        assert_eq!(h.loc, Loc::Recent);
        h.back();
        assert_eq!(
            History::new(Loc::Dir("/a/b".into())).parent(),
            Some("/a".into())
        );
    }

    #[test]
    fn recursive_search_finds_caps_and_cancels() {
        let d = tmp("search");
        for g in 0..3 {
            for m in 0..4 {
                let dir = d.join(format!("Group {g}/Machine {m}/Set"));
                fs::create_dir_all(&dir).unwrap();
                for k in 0..5 {
                    fs::write(dir.join(format!("Kick {k}.wav")), b"x").unwrap();
                    fs::write(dir.join(format!("Hat {k}.wav")), b"x").unwrap();
                }
            }
        }
        fs::create_dir_all(d.join(".secret")).unwrap();
        fs::write(d.join(".secret/Kick hidden.wav"), b"x").unwrap();
        let kinds = Kinds::new(&["wav"], false);
        let no = AtomicBool::new(false);
        let f = search(&d, "kick", &kinds, false, 10_000, &no);
        assert_eq!(f.entries.len(), 60);
        assert!(!f.capped && !f.cancelled);
        assert!(f.entries.iter().all(|e| e.name.starts_with("Kick")));
        let f = search(&d, "kick", &kinds, true, 10_000, &no);
        assert_eq!(f.entries.len(), 61);
        // Folders match by name too.
        let f = search(&d, "machine 3", &kinds, false, 10_000, &no);
        assert_eq!(f.entries.len(), 3);
        assert!(f.entries.iter().all(|e| e.dir));
        // The cap.
        let f = search(&d, "kick", &kinds, false, 7, &no);
        assert_eq!(f.entries.len(), 7);
        assert!(f.capped);
        // Cancelled before it starts: nothing.
        let yes = AtomicBool::new(true);
        let f = search(&d, "kick", &kinds, false, 10_000, &yes);
        assert!(f.cancelled && f.entries.is_empty());
        // On a worker thread.
        let root = d.clone();
        let job = Job::spawn(move |c| {
            search(&root, "hat 4", &Kinds::new(&["wav"], false), false, 100, c)
        });
        let f = job.wait().unwrap();
        assert_eq!(f.entries.len(), 12);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn headers_are_read_and_cached() {
        let d = tmp("info");
        wav(&d.join("a.wav"), 48000, 2, 24000);
        let i = read_info(&d.join("a.wav")).unwrap();
        assert_eq!((i.rate, i.channels, i.bits), (48000, 2, 16));
        assert!((i.seconds - 0.5).abs() < 1e-9);
        // AIFF: COMM with an 80-bit 44100.
        let mut aiff = b"FORM\0\0\0\x2eAIFFCOMM\0\0\0\x12".to_vec();
        aiff.extend_from_slice(&1u16.to_be_bytes());
        aiff.extend_from_slice(&88200u32.to_be_bytes());
        aiff.extend_from_slice(&16u16.to_be_bytes());
        aiff.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
        fs::write(d.join("b.aif"), &aiff).unwrap();
        let i = read_info(&d.join("b.aif")).unwrap();
        assert_eq!((i.rate, i.channels, i.bits), (44100, 1, 16));
        assert!((i.seconds - 2.0).abs() < 1e-9);
        // FLAC STREAMINFO: 44100 Hz, 2 channels, 24 bit, 441000 samples.
        let mut fl = b"fLaC\x80\0\0\x22".to_vec();
        let mut si = [0u8; 34];
        let rate: u64 = 44100;
        let packed: u64 = (rate << 44) | (1u64 << 41) | (23u64 << 36) | 441000;
        si[10..18].copy_from_slice(&packed.to_be_bytes());
        fl.extend_from_slice(&si);
        fs::write(d.join("c.flac"), &fl).unwrap();
        let i = read_info(&d.join("c.flac")).unwrap();
        assert_eq!((i.rate, i.channels, i.bits), (44100, 2, 24));
        assert!((i.seconds - 10.0).abs() < 1e-9);
        // Not audio.
        fs::write(d.join("x.wav"), b"hello there, not a wave").unwrap();
        assert!(read_info(&d.join("x.wav")).is_none());
        // The cache reads on its worker, once.
        let mut c = InfoCache::default();
        let e = [
            Entry::of(&d.join("a.wav")).unwrap(),
            Entry::of(&d.join("x.wav")).unwrap(),
        ];
        assert!(!c.known(&e[0]));
        c.request(e.iter());
        assert!(c.busy());
        let t = std::time::Instant::now();
        while c.busy() && t.elapsed().as_secs() < 5 {
            c.poll();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(c.get(&e[0]).unwrap().rate, 48000);
        assert!(c.known(&e[1]) && c.get(&e[1]).is_none());
        c.request(e.iter());
        assert!(!c.busy(), "nothing asked twice");
        assert_eq!(format_seconds(0.5), "0.50 s");
        assert_eq!(format_seconds(125.0), "2:05");
        assert_eq!(format_size(3 * 1024 * 1024 + 300_000), "3.3 MB");
        assert_eq!(format_rate(44100), "44.1 kHz");
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_796_000_000);
        assert_eq!(format_date(t, SystemTime::UNIX_EPOCH), "2026-11-30");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn recent_favourites_and_last_folders() {
        let d = tmp("store");
        let mut s = Store::load(Some(&d));
        for i in 0..50 {
            s.recent
                .push_front(&format!("/x/{i}.wav"), RECENT_FILES)
                .unwrap();
        }
        s.recent.push_front("/x/7.wav", RECENT_FILES).unwrap();
        // A name that starts with a space stays as it is.
        assert!(s.favourites.toggle("/x/ Syndrum.wav").unwrap());
        assert!(s.favourites.toggle("/x/Kits").unwrap());
        assert!(!s.favourites.toggle("/x/Kits").unwrap());
        s.set_last_folder("nirusample.0", Path::new("/x/Machines"));
        s.set_last_folder("nirunam.1", Path::new("/y"));
        s.set_last_folder("nirusample.0", Path::new("/x/Other"));
        let mut b = Store::load(Some(&d));
        assert_eq!(b.recent.items.len(), RECENT_FILES);
        assert_eq!(b.recent.items[0], "/x/7.wav");
        assert_eq!(b.recent.items[1], "/x/49.wav");
        assert_eq!(b.favourites.items, ["/x/ Syndrum.wav"]);
        assert_eq!(b.last_folder("nirusample.0"), Some("/x/Other".into()));
        assert_eq!(b.last_folder("nirunam.1"), Some("/y".into()));
        assert_eq!(b.last_folder("nirubeat.0"), None);
        // In memory: nothing written.
        let mut m = Store::load(None);
        m.favourites.toggle("/a").unwrap();
        assert!(m.favourites.contains("/a"));
        fs::remove_dir_all(&d).unwrap();
    }
}

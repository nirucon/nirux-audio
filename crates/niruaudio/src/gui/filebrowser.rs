//! The file browser: a panel over the editor for every `Widget::File`
//! and for plugins that ask for a folder or a file
//! (`Shared::request_folder`, `Shared::request_browse`).
//!
//! Places on the left (the plugin's library, the user's places from the
//! shared places file, Favourites and Recent), a path bar with back,
//! forward and up, a filter and a recursive search, and a list of folders
//! and files with their length, rate, channels, size and date, read
//! lazily on worker threads. One click (or an arrow key) plays a file with
//! Auto preview, a second click or Enter loads it where it is.
//!
//! The browser keeps its state and says what the editor should do
//! (`Out`); the editor does it (loading, previews, menus, the LCD).
use super::canvas::{Align, Canvas, Face, R};
use super::editor::{button, lamp, Nav};
use super::theme::{Palette, Rgb};
use crate::filebrowse::{
    self as fb, Entry, Found, History, InfoCache, Job, Kinds, Loc, Places, Sort, Store,
};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// A list row.
pub const ROW: f32 = 20.0;
const BAR: f32 = 24.0;
const SIDE_W: f32 = 172.0;
const SCROLL_W: f32 = 10.0;
/// A second click within this time loads (Auto preview).
const AGAIN: Duration = Duration::from_millis(1500);
const DOUBLE: Duration = Duration::from_millis(400);

/// File types the preview can play.
const AUDIO: &[&str] = &[
    "wav", "wave", "aif", "aiff", "aifc", "flac", "ogg", "oga", "mp3", "opus", "m4a", "wv",
];

pub fn audible(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO.iter().any(|a| a.eq_ignore_ascii_case(e)))
}

/// What the browser and the editor share: places, the lists on disk and
/// the headers read so far (kept while the editor is open).
pub struct Files {
    pub places: Places,
    pub store: Store,
    pub infos: InfoCache,
}

impl Files {
    /// The user's files in their config folder.
    pub fn load() -> Files {
        let home = fb::home();
        Files {
            places: Places::load(Some(fb::places_path()), &home),
            store: Store::load(Some(&super::theme::config_home())),
            infos: InfoCache::default(),
        }
    }

    /// Kept in memory only, with these places (tests, pictures).
    pub fn memory(places: Vec<fb::Place>) -> Files {
        Files {
            places: Places::memory(places, &fb::home()),
            store: Store::load(None),
            infos: InfoCache::default(),
        }
    }
}

/// What the browser was opened for.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The text slot that gets the file or folder.
    pub slot: usize,
    /// The editor widget (a `Widget::File`), if any.
    pub widget: Option<usize>,
    /// The title ("Sample").
    pub title: String,
    pub exts: Vec<String>,
    /// Files can be loaded (otherwise they are shown to hear them).
    pub files: bool,
    /// "Use this folder" is offered.
    pub folders: bool,
    /// The plugin's library (a place of its own; Copy to library).
    pub library: Option<PathBuf>,
    /// A web page to get files from: (label, URL).
    pub link: Option<(String, String)>,
    /// The last folder is remembered under this name (for every
    /// instance, on disk; new instances start there).
    pub key: String,
    /// The last folder this instance browsed for the field (wins over the
    /// shared one, so two instances each continue where they were).
    pub own_last: Option<PathBuf>,
    /// The slot's file or folder now.
    pub current: String,
    /// Where to start without a last folder.
    pub start: Option<PathBuf>,
}

/// A spot in the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BHit {
    Back,
    Forward,
    Up,
    Crumb(usize),
    Star,
    Hidden,
    Close,
    Filter,
    Search,
    Side(usize),
    Column(Col),
    Row(usize),
    RowStar(usize),
    Scrollbar,
    Load,
    Preview,
    Copy,
    NoFile,
    OpenFm,
    Auto,
    UseFolder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Star,
    Name,
    Folder,
    Length,
    Rate,
    Channels,
    Size,
    Date,
}

/// An entry of the side list.
#[derive(Clone, Debug, PartialEq)]
pub enum Side {
    Head(&'static str),
    Library,
    Place(usize),
    Add,
    Favourites,
    Recent,
    Link,
}

/// A command from a context menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Open(PathBuf),
    Load(PathBuf),
    Preview(PathBuf),
    Favourite(PathBuf),
    AddPlace(PathBuf),
    Reveal(PathBuf),
    Copy(PathBuf),
    UseFolder(PathBuf),
    OpenFm(PathBuf),
    PlaceUp(usize),
    PlaceDown(usize),
    PlaceRemove(usize),
}

/// What the editor should do.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    None,
    /// Put this file into the slot (a zip: import it into the library).
    Load(PathBuf),
    UseFolder(PathBuf),
    Preview(PathBuf),
    StopPreview,
    /// Copy into the library and load the copy.
    Copy(PathBuf),
    /// Clear the slot.
    NoFile,
    /// Open in the file manager, or a web page.
    Open(String),
    Close,
    Flash(String),
    ToggleAuto,
    /// Right click on a place: its menu (side index), at this point.
    PlaceMenu(usize, R),
    /// Right click on a row (view index), at this point.
    RowMenu(usize, R),
}

pub struct Browser {
    pub target: Target,
    kinds: Kinds,
    pub hist: History,
    entries: Vec<Entry>,
    /// The rows shown: indices into `entries`, filtered and sorted.
    view: Vec<usize>,
    /// The selected row (an index into `view`).
    pub sel: Option<usize>,
    pub scroll: usize,
    side_scroll: usize,
    pub filter: String,
    pub filter_focus: bool,
    typed: String,
    typed_at: Instant,
    listing: Option<Job<io::Result<Vec<Entry>>>>,
    searching: Option<(Job<Found>, Instant)>,
    /// A line about the listing ("Folder not found", "57 found").
    note: String,
    pub sort: Sort,
    pub desc: bool,
    pub hidden: bool,
    pub auto: bool,
    pub playing: bool,
    pub hover: Option<BHit>,
    pub hover_since: Instant,
    pub dirty: bool,
    pub rect: R,
    click: Option<(BHit, Instant)>,
    drag_scroll: Option<(f32, usize)>,
    /// Select this path when the listing comes.
    select_after: Option<PathBuf>,
    /// What was drawn, for clicks: the path bar's parts.
    crumbs: Vec<(R, PathBuf)>,
    /// The side list as drawn.
    side: Vec<Side>,
    headers_for: (usize, usize, usize),
}

/// The geometry of the panel.
struct Lay {
    panel: R,
    back: R,
    fwd: R,
    up: R,
    path: R,
    star: R,
    hidden: R,
    close: R,
    title: R,
    filter: R,
    search: R,
    status: R,
    side: R,
    head: R,
    rows: R,
    bar: R,
    bottom: R,
}

impl Browser {
    /// A browser for `target` inside `rect` (the editor below its header).
    pub fn new(
        target: Target,
        rect: R,
        files: &mut Files,
        settings: (bool, &str, bool, bool),
    ) -> Browser {
        let (hidden, sort, desc, auto) = settings;
        let mut exts: Vec<&str> = target.exts.iter().map(String::as_str).collect();
        if exts.is_empty() {
            exts.push("wav");
        }
        let kinds = Kinds::new(&exts, target.files && target.library.is_some());
        let current = PathBuf::from(&target.current);
        let cur_dir = if target.current.is_empty() {
            None
        } else if target.folders && current.is_dir() {
            Some(current.clone())
        } else {
            current
                .parent()
                .filter(|d| d.is_dir())
                .map(Path::to_path_buf)
        };
        let last = files.store.last_folder(&target.key).filter(|d| d.is_dir());
        // This instance's own folder first, then (for a new one) the
        // folder of what it has loaded, then the last folder of any.
        let own = target.own_last.clone().filter(|d| d.is_dir());
        let start = own
            .or_else(|| cur_dir.clone().filter(|_| last.is_none()))
            .or(last)
            .or_else(|| target.start.clone().filter(|d| d.is_dir()))
            .or_else(|| target.library.clone())
            .unwrap_or_else(fb::home);
        let mut b = Browser {
            kinds,
            hist: History::new(Loc::Dir(start)),
            entries: Vec::new(),
            view: Vec::new(),
            sel: None,
            scroll: 0,
            side_scroll: 0,
            filter: String::new(),
            filter_focus: false,
            typed: String::new(),
            typed_at: Instant::now(),
            listing: None,
            searching: None,
            note: String::new(),
            sort: Sort::from_key(sort),
            desc,
            hidden,
            auto,
            playing: false,
            hover: None,
            hover_since: Instant::now(),
            dirty: true,
            rect,
            click: None,
            drag_scroll: None,
            select_after: (!target.current.is_empty()).then(|| current.clone()),
            crumbs: Vec::new(),
            side: Vec::new(),
            headers_for: (usize::MAX, 0, 0),
            target,
        };
        b.side = b.side_items(&files.places);
        b.load(files);
        b
    }

    // -------------------------------------------------------- state

    pub fn busy(&self, files: &Files) -> bool {
        self.listing.is_some() || self.searching.is_some() || files.infos.busy()
    }

    pub fn searching(&self) -> bool {
        self.searching.is_some()
    }

    /// The folder shown (or searched).
    pub fn dir(&self) -> Option<PathBuf> {
        self.hist.dir().map(Path::to_path_buf)
    }

    /// The rows shown (tests): names.
    pub fn names(&self) -> Vec<String> {
        self.view
            .iter()
            .map(|&i| self.entries[i].name.clone())
            .collect()
    }

    pub fn entry(&self, row: usize) -> Option<&Entry> {
        self.view.get(row).map(|&i| &self.entries[i])
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.sel.and_then(|s| self.entry(s))
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn side(&self) -> &[Side] {
        &self.side
    }

    fn side_items(&self, places: &Places) -> Vec<Side> {
        let mut v = vec![Side::Head("PLACES")];
        if self.target.library.is_some() {
            v.push(Side::Library);
        }
        v.extend((0..places.list.len()).map(Side::Place));
        v.push(Side::Add);
        v.push(Side::Head("COLLECTIONS"));
        v.push(Side::Favourites);
        v.push(Side::Recent);
        if self.target.link.is_some() {
            v.push(Side::Link);
        }
        v
    }

    /// Places changed (another plugin, a hand edit, a menu).
    pub fn places_changed(&mut self, places: &Places) {
        self.side = self.side_items(places);
        self.dirty = true;
    }

    fn lay(&self) -> Lay {
        let panel = self.rect.shrink(6.0);
        let x0 = panel.x + 10.0;
        let x1 = panel.right() - 10.0;
        let y = panel.y + 10.0;
        let back = R::new(x0, y, 26.0, BAR);
        let fwd = R::new(back.right() + 4.0, y, 26.0, BAR);
        let up = R::new(fwd.right() + 4.0, y, 26.0, BAR);
        let close = R::new(x1 - 26.0, y, 26.0, BAR);
        let hidden = R::new(close.x - 8.0 - 78.0, y, 78.0, BAR);
        let path = R::new(
            up.right() + 10.0,
            y,
            hidden.x - 10.0 - (up.right() + 10.0),
            BAR,
        );
        let star = R::new(path.right() - 24.0, y, 24.0, BAR);
        let y2 = y + BAR + 8.0;
        let list_x = x0 + SIDE_W + 10.0;
        let list_w = x1 - list_x;
        let title = R::new(x0, y2, SIDE_W, BAR);
        let fw = (list_w * 0.42).clamp(180.0, 320.0);
        let filter = R::new(list_x, y2, fw, BAR);
        let search = R::new(filter.right() + 6.0, y2, 142.0, BAR);
        let status = R::new(search.right() + 8.0, y2, x1 - search.right() - 8.0, BAR);
        let bottom_y = panel.bottom() - 10.0 - BAR;
        let bottom = R::new(x0, bottom_y, x1 - x0, BAR);
        let body_y = y2 + BAR + 8.0;
        let body_h = bottom_y - 8.0 - body_y;
        let side = R::new(x0, body_y, SIDE_W, body_h);
        let head = R::new(list_x, body_y, list_w, 18.0);
        let rows_h = ((body_h - 18.0) / ROW).floor().max(1.0) * ROW;
        let rows = R::new(list_x, body_y + 18.0, list_w - SCROLL_W - 2.0, rows_h);
        let bar = R::new(rows.right() + 2.0, rows.y, SCROLL_W, rows_h);
        Lay {
            panel,
            back,
            fwd,
            up,
            path,
            star,
            hidden,
            close,
            title,
            filter,
            search,
            status,
            side,
            head,
            rows,
            bar,
            bottom,
        }
    }

    /// How many rows the list shows.
    pub fn page(&self) -> usize {
        (self.lay().rows.h / ROW).round().max(1.0) as usize
    }

    fn side_rows(&self) -> usize {
        (self.lay().side.h / ROW).floor().max(1.0) as usize
    }

    /// Whether the list shows a folder column (search results, Recent,
    /// Favourites).
    fn mixed(&self) -> bool {
        !matches!(self.hist.loc, Loc::Dir(_))
    }

    fn columns(&self, w: f32) -> Vec<(Col, f32, f32)> {
        let mut fixed: Vec<(Col, f32)> = vec![(Col::Length, 62.0), (Col::Rate, 62.0)];
        if w > 560.0 {
            fixed.push((Col::Channels, 30.0));
        }
        fixed.push((Col::Size, 60.0));
        if w > 520.0 {
            fixed.push((Col::Date, 78.0));
        }
        let star = 20.0;
        let rest = w - star - fixed.iter().map(|c| c.1).sum::<f32>();
        let mut out = vec![(Col::Star, 0.0, star)];
        let mut x = star;
        if self.mixed() {
            let nw = (rest * 0.58).floor();
            out.push((Col::Name, x, nw));
            x += nw;
            out.push((Col::Folder, x, rest - nw));
            x += rest - nw;
        } else {
            out.push((Col::Name, x, rest));
            x += rest;
        }
        for (c, cw) in fixed {
            out.push((c, x, cw));
            x += cw;
        }
        out
    }

    fn bottom_buttons(&self) -> Vec<(BHit, R, String)> {
        let l = self.lay();
        let mut v = Vec::new();
        let mut x = l.bottom.x;
        let mut push = |h: BHit, w: f32, label: String| {
            v.push((h, R::new(x, l.bottom.y, w, BAR), label));
            x += w + 6.0;
        };
        if self.target.files {
            push(BHit::Load, 70.0, "LOAD".into());
        }
        if self.target.folders {
            push(BHit::UseFolder, 132.0, "USE THIS FOLDER".into());
        }
        push(
            BHit::Preview,
            84.0,
            if self.playing { "STOP" } else { "PREVIEW" }.into(),
        );
        if self.target.files && self.target.library.is_some() {
            push(BHit::Copy, 128.0, "COPY TO LIBRARY".into());
        }
        if self.target.files {
            push(BHit::NoFile, 74.0, "NO FILE".into());
        }
        push(BHit::OpenFm, 112.0, "FILE MANAGER".into());
        push(BHit::Auto, 120.0, "AUTO PREVIEW".into());
        v
    }

    // ------------------------------------------------------ loading

    /// Show the current place.
    fn load(&mut self, files: &mut Files) {
        self.listing = None;
        if let Some((job, _)) = self.searching.take() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.entries.clear();
        self.view.clear();
        self.sel = None;
        self.scroll = 0;
        self.note.clear();
        self.dirty = true;
        self.headers_for = (usize::MAX, 0, 0);
        match self.hist.loc.clone() {
            Loc::Dir(d) => {
                if Some(&d) == self.target.library.as_ref() {
                    let _ = std::fs::create_dir_all(&d);
                }
                let kinds = self.kinds.clone();
                self.listing = Some(Job::spawn(move |_| fb::read_dir(&d, &kinds)));
                // A local folder is read at once; wait a moment so the
                // first frame shows it rather than an empty list.
                self.poll_wait(Duration::from_millis(30), files);
            }
            Loc::Search { root, query } => {
                let kinds = self.kinds.clone();
                let hidden = self.hidden;
                let job = Job::spawn(move |c| {
                    fb::search(&root, &query, &kinds, hidden, fb::SEARCH_CAP, c)
                });
                self.searching = Some((job, Instant::now()));
            }
            Loc::Recent => {
                files.store.recent.reload();
                self.entries = files
                    .store
                    .recent
                    .items
                    .iter()
                    .map(PathBuf::from)
                    .filter(|p| self.kinds.accepts(p))
                    .filter_map(|p| Entry::of(&p))
                    .filter(|e| !e.dir)
                    .collect();
                self.note = "Files you loaded last".into();
                self.rebuild(files, false);
            }
            Loc::Favourites => {
                files.store.favourites.reload();
                self.entries = files
                    .store
                    .favourites
                    .items
                    .iter()
                    .map(PathBuf::from)
                    .filter_map(|p| Entry::of(&p))
                    .filter(|e| e.dir || self.kinds.accepts(&e.path))
                    .collect();
                self.note = "Starred files and folders".into();
                self.rebuild(files, false);
            }
        }
    }

    fn poll_wait(&mut self, t: Duration, files: &mut Files) {
        let until = Instant::now() + t;
        while self.listing.is_some() && Instant::now() < until {
            if self.poll(files) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Wait for a listing or a search (tests, pictures).
    pub fn settle(&mut self, files: &mut Files) {
        let until = Instant::now() + Duration::from_secs(10);
        while (self.listing.is_some() || self.searching.is_some() || files.infos.busy())
            && Instant::now() < until
        {
            self.poll(files);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.poll(files);
    }

    /// Take what the workers did; true when the picture changed.
    pub fn poll(&mut self, files: &mut Files) -> bool {
        let mut changed = false;
        if let Some(job) = &self.listing {
            if let Some(res) = job.poll() {
                self.listing = None;
                match res {
                    Ok(e) => {
                        self.entries = e;
                        if self.entries.len() >= fb::LIST_CAP {
                            self.note = format!("Showing the first {}", fb::LIST_CAP);
                        }
                    }
                    Err(e) => {
                        self.note = if e.kind() == io::ErrorKind::NotFound {
                            "Folder not found".into()
                        } else if e.kind() == io::ErrorKind::PermissionDenied {
                            "No permission to read this folder".into()
                        } else {
                            format!("Cannot read this folder: {e}")
                        };
                    }
                }
                self.rebuild(files, true);
                changed = true;
            } else if job.failed() {
                self.listing = None;
            }
        }
        if let Some((job, _)) = &self.searching {
            if let Some(f) = job.poll() {
                self.searching = None;
                let root = self.dir().map(|d| fb::base_name(&d)).unwrap_or_default();
                let n = f.entries.len();
                self.note = format!(
                    "{n} found in {root}{}",
                    if f.cancelled {
                        " (stopped)"
                    } else if f.capped {
                        " (the first ones)"
                    } else {
                        ""
                    }
                );
                self.entries = f.entries;
                self.rebuild(files, false);
                changed = true;
            }
        }
        if files.infos.poll() {
            if self.sort == Sort::Length {
                self.resort(files);
            }
            changed = true;
        }
        self.want_headers(files);
        if changed {
            self.dirty = true;
        }
        changed
    }

    /// Ask for the headers of the rows on screen (all of them when
    /// sorting by length).
    fn want_headers(&mut self, files: &mut Files) {
        let key = (self.scroll, self.view.len(), self.entries.len());
        if key == self.headers_for {
            return;
        }
        self.headers_for = key;
        let (a, b) = if self.sort == Sort::Length {
            (0, self.view.len())
        } else {
            let p = self.page();
            (self.scroll, (self.scroll + p + p / 2).min(self.view.len()))
        };
        let e = &self.entries;
        files
            .infos
            .request(self.view[a.min(b)..b].iter().map(|&i| &e[i]));
    }

    /// Filter and sort again; `select` puts the selection on
    /// `select_after` (or keeps the selected path).
    fn rebuild(&mut self, files: &Files, select: bool) {
        let keep = if select {
            self.select_after.take()
        } else {
            self.selected().map(|e| e.path.clone())
        };
        let q = self.filter.trim().to_string();
        self.view = (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                (self.hidden || !e.hidden()) && (q.is_empty() || fb::matches(&e.name, &q))
            })
            .collect();
        let infos = &files.infos;
        // Search hits keep the order found (folders first) unless sorted.
        fb::sort_view(&self.entries, &mut self.view, self.sort, self.desc, &|e| {
            infos.get(e).map(|i| i.seconds)
        });
        self.sel = keep.and_then(|p| self.view.iter().position(|&i| self.entries[i].path == p));
        if let Some(s) = self.sel {
            self.reveal(s);
        } else {
            self.scroll = self.scroll.min(self.view.len().saturating_sub(1));
        }
        self.headers_for = (usize::MAX, 0, 0);
        self.dirty = true;
    }

    fn resort(&mut self, files: &Files) {
        let top = self.scroll;
        self.rebuild(files, false);
        if self.sel.is_none() {
            self.scroll = top.min(self.view.len().saturating_sub(1));
        }
    }

    /// Scroll so row `s` shows.
    fn reveal(&mut self, s: usize) {
        let p = self.page();
        if s < self.scroll {
            self.scroll = s;
        } else if s >= self.scroll + p {
            self.scroll = s + 1 - p;
        }
    }

    fn max_scroll(&self) -> usize {
        self.view.len().saturating_sub(self.page())
    }

    /// Go somewhere new (history).
    pub fn go(&mut self, loc: Loc, files: &mut Files) {
        if let Loc::Dir(d) = &loc {
            if !d.is_dir() {
                self.dirty = true;
                self.note = "Folder not found".into();
                return;
            }
        }
        if !matches!(loc, Loc::Search { .. }) {
            self.filter.clear();
            self.filter_focus = false;
        }
        self.hist.go(loc);
        self.load(files);
    }

    pub fn go_dir(&mut self, d: &Path, files: &mut Files) {
        self.go(Loc::Dir(d.to_path_buf()), files);
    }

    pub fn back(&mut self, files: &mut Files) {
        if self.hist.back() {
            self.load(files);
        }
    }

    pub fn forward(&mut self, files: &mut Files) {
        if self.hist.forward() {
            self.load(files);
        }
    }

    /// Up one folder, with the folder we came from selected.
    pub fn up(&mut self, files: &mut Files) {
        let Some(parent) = self.hist.parent() else {
            return;
        };
        let from = self.dir();
        self.go(Loc::Dir(parent), files);
        self.select_from(from, files);
    }

    fn select_from(&mut self, from: Option<PathBuf>, files: &mut Files) {
        if let Some(f) = from {
            self.select_after = Some(f);
            if self.listing.is_none() {
                self.rebuild(files, true);
            }
        }
    }

    /// Start the recursive search for the filter text.
    pub fn search(&mut self, files: &mut Files) {
        let q = self.filter.trim().to_string();
        let Some(root) = self.dir() else {
            self.note = "Search works in a folder or a place".into();
            self.dirty = true;
            return;
        };
        if q.is_empty() {
            self.note = "Type what to find in the filter first".into();
            self.dirty = true;
            return;
        }
        self.filter.clear();
        self.filter_focus = false;
        self.hist.go(Loc::Search { root, query: q });
        self.load(files);
    }

    /// Stop a running search (what it found so far is shown).
    pub fn stop_search(&mut self) {
        if let Some((job, _)) = &self.searching {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn set_filter(&mut self, text: String, files: &Files) {
        self.filter = text;
        let had = self.selected().map(|e| e.path.clone());
        self.rebuild(files, false);
        if self.sel.is_none() && had.is_some() && !self.view.is_empty() {
            self.sel = Some(0);
            self.scroll = 0;
        }
    }

    pub fn set_sort(&mut self, s: Sort, files: &mut Files) {
        if self.sort == s {
            self.desc = !self.desc;
        } else {
            self.sort = s;
            self.desc = s == Sort::Date;
        }
        self.headers_for = (usize::MAX, 0, 0);
        self.resort(files);
        self.want_headers(files);
    }

    pub fn toggle_hidden(&mut self, files: &Files) {
        self.hidden = !self.hidden;
        self.rebuild(files, false);
    }

    // ------------------------------------------------------ actions

    /// What row `s` does when chosen (Enter, a double click, LOAD).
    fn choose(&mut self, s: usize, files: &mut Files) -> Out {
        let Some(e) = self.entry(s).cloned() else {
            return Out::None;
        };
        if e.dir {
            self.go_dir(&e.path, files);
            return Out::None;
        }
        if self.target.files {
            files
                .store
                .recent
                .push_front(&e.path.to_string_lossy(), fb::RECENT_FILES)
                .ok();
            Out::Load(e.path)
        } else {
            Out::Preview(e.path)
        }
    }

    /// Select row `s` (an arrow key, a click): with Auto preview a file
    /// plays.
    fn select(&mut self, s: usize) -> Out {
        if self.view.is_empty() {
            return Out::None;
        }
        let s = s.min(self.view.len() - 1);
        self.sel = Some(s);
        self.reveal(s);
        self.dirty = true;
        match self.entry(s) {
            Some(e) if self.auto && !e.dir && audible(&e.path) => Out::Preview(e.path.clone()),
            _ => Out::None,
        }
    }

    fn place_path(&self, k: usize, places: &Places) -> Option<PathBuf> {
        match self.side.get(k)? {
            Side::Library => self.target.library.clone(),
            Side::Place(i) => places.list.get(*i).map(|p| p.path.clone()),
            _ => None,
        }
    }

    fn side_click(&mut self, k: usize, button: u8, files: &mut Files) -> Out {
        let Some(item) = self.side.get(k).cloned() else {
            return Out::None;
        };
        if button == 3 {
            return match item {
                Side::Library | Side::Place(_) => {
                    let r = self.side_rect(k);
                    Out::PlaceMenu(k, R::new(r.x + 20.0, r.y, r.w - 20.0, r.h))
                }
                _ => Out::None,
            };
        }
        match item {
            Side::Head(_) => Out::None,
            Side::Library | Side::Place(_) => {
                let Some(p) = self.place_path(k, &files.places) else {
                    return Out::None;
                };
                if item != Side::Library && !p.is_dir() {
                    return Out::Flash(format!(
                        "NOT FOUND: {}",
                        fb::contract(&p, &files.places.home)
                    ));
                }
                self.go_dir(&p, files);
                Out::None
            }
            Side::Add => self.add_place(None, files),
            Side::Favourites => {
                self.go(Loc::Favourites, files);
                Out::None
            }
            Side::Recent => {
                self.go(Loc::Recent, files);
                Out::None
            }
            Side::Link => match &self.target.link {
                Some((_, url)) => Out::Open(url.clone()),
                None => Out::None,
            },
        }
    }

    /// Add `dir` (or the folder shown) as a place.
    pub fn add_place(&mut self, dir: Option<PathBuf>, files: &mut Files) -> Out {
        let Some(d) = dir.or_else(|| match &self.hist.loc {
            Loc::Dir(d) => Some(d.clone()),
            _ => None,
        }) else {
            return Out::Flash("OPEN A FOLDER FIRST".into());
        };
        if Some(&d) == self.target.library.as_ref() {
            return Out::Flash("THE LIBRARY IS ALWAYS THERE".into());
        }
        let out = match files.places.add(&d) {
            Ok(true) => Out::Flash(format!("PLACE ADDED: {}", fb::base_name(&d).to_uppercase())),
            Ok(false) => Out::Flash("ALREADY A PLACE".into()),
            Err(e) => Out::Flash(format!("COULD NOT SAVE PLACES: {e}").to_uppercase()),
        };
        self.places_changed(&files.places);
        out
    }

    pub fn toggle_favourite(&mut self, p: &Path, files: &mut Files) -> Out {
        let on = files
            .store
            .favourites
            .toggle(&p.to_string_lossy())
            .unwrap_or(false);
        self.dirty = true;
        if matches!(self.hist.loc, Loc::Favourites) {
            self.load(files);
        }
        Out::Flash(if on { "STARRED" } else { "STAR REMOVED" }.into())
    }

    /// A context menu command.
    pub fn command(&mut self, cmd: Cmd, files: &mut Files) -> Out {
        match cmd {
            Cmd::Open(p) => {
                self.go_dir(&p, files);
                Out::None
            }
            Cmd::Load(p) => {
                files
                    .store
                    .recent
                    .push_front(&p.to_string_lossy(), fb::RECENT_FILES)
                    .ok();
                Out::Load(p)
            }
            Cmd::Preview(p) => Out::Preview(p),
            Cmd::Favourite(p) => self.toggle_favourite(&p, files),
            Cmd::AddPlace(p) => self.add_place(Some(p), files),
            Cmd::Reveal(p) => {
                if let Some(d) = p.parent() {
                    self.go_dir(d, files);
                    self.select_from(Some(p.clone()), files);
                }
                Out::None
            }
            Cmd::Copy(p) => Out::Copy(p),
            Cmd::UseFolder(p) => Out::UseFolder(p),
            Cmd::OpenFm(p) => Out::Open(p.to_string_lossy().into_owned()),
            Cmd::PlaceUp(i) | Cmd::PlaceDown(i) => {
                let d = if matches!(cmd, Cmd::PlaceUp(_)) {
                    -1
                } else {
                    1
                };
                let r = files.places.shift(i, d);
                self.places_changed(&files.places);
                match r {
                    Ok(_) => Out::None,
                    Err(e) => Out::Flash(format!("COULD NOT SAVE PLACES: {e}").to_uppercase()),
                }
            }
            Cmd::PlaceRemove(i) => {
                let name = files
                    .places
                    .list
                    .get(i)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                let r = files.places.remove(i);
                self.places_changed(&files.places);
                match r {
                    Ok(()) => Out::Flash(format!("REMOVED {}", name.to_uppercase())),
                    Err(e) => Out::Flash(format!("COULD NOT SAVE PLACES: {e}").to_uppercase()),
                }
            }
        }
    }

    /// The commands of a row's menu: (label, command).
    pub fn row_menu(&self, row: usize, files: &Files) -> Vec<(String, Cmd)> {
        let Some(e) = self.entry(row) else {
            return Vec::new();
        };
        let p = e.path.clone();
        let fav = files.store.favourites.contains(&p.to_string_lossy());
        let star = if fav {
            "Remove the star"
        } else {
            "Star (favourites)"
        };
        let mut v = Vec::new();
        if e.dir {
            v.push(("Open".into(), Cmd::Open(p.clone())));
            if self.target.folders {
                v.push(("Use this folder".into(), Cmd::UseFolder(p.clone())));
            }
            v.push((star.into(), Cmd::Favourite(p.clone())));
            v.push(("Add as a place".into(), Cmd::AddPlace(p.clone())));
            v.push(("Open in the file manager".into(), Cmd::OpenFm(p.clone())));
        } else {
            if self.target.files {
                v.push((
                    if e.zip {
                        "Import into the library"
                    } else {
                        "Load"
                    }
                    .into(),
                    Cmd::Load(p.clone()),
                ));
            }
            if audible(&p) {
                v.push(("Preview".into(), Cmd::Preview(p.clone())));
            }
            if self.target.files && self.target.library.is_some() && !e.zip {
                v.push(("Copy to library and load".into(), Cmd::Copy(p.clone())));
            }
            v.push((star.into(), Cmd::Favourite(p.clone())));
            if let Some(d) = p.parent() {
                if self.mixed() {
                    v.push(("Show in its folder".into(), Cmd::Reveal(p.clone())));
                }
                v.push((
                    "Open its folder in the file manager".into(),
                    Cmd::OpenFm(d.to_path_buf()),
                ));
            }
        }
        v
    }

    /// The commands of a place's menu (side index `k`).
    pub fn place_menu(&self, k: usize, places: &Places) -> Vec<(String, Option<Cmd>)> {
        match self.side.get(k) {
            Some(Side::Library) => {
                let mut v = vec![("The plugin's own library".to_string(), None)];
                if let Some(l) = &self.target.library {
                    v.push((
                        "Open in the file manager".into(),
                        Some(Cmd::OpenFm(l.clone())),
                    ));
                }
                v
            }
            Some(Side::Place(i)) => {
                let i = *i;
                let mut v = vec![("Rename".to_string(), None)];
                if i > 0 {
                    v.push(("Move up".into(), Some(Cmd::PlaceUp(i))));
                }
                if i + 1 < places.list.len() {
                    v.push(("Move down".into(), Some(Cmd::PlaceDown(i))));
                }
                v.push(("Remove from places".into(), Some(Cmd::PlaceRemove(i))));
                if let Some(p) = places.list.get(i) {
                    v.push((
                        "Open in the file manager".into(),
                        Some(Cmd::OpenFm(p.path.clone())),
                    ));
                }
                v
            }
            _ => Vec::new(),
        }
    }

    /// The place index of side entry `k` (for Rename).
    pub fn place_of(&self, k: usize) -> Option<usize> {
        match self.side.get(k) {
            Some(Side::Place(i)) => Some(*i),
            _ => None,
        }
    }

    fn preview_or_stop(&self) -> Out {
        if self.playing {
            return Out::StopPreview;
        }
        match self.selected() {
            Some(e) if !e.dir && audible(&e.path) => Out::Preview(e.path.clone()),
            _ => Out::Flash("SELECT A SOUND FILE".into()),
        }
    }

    fn load_selected(&mut self, files: &mut Files) -> Out {
        match self.sel {
            Some(s) => self.choose(s, files),
            None => Out::Flash("SELECT A FILE".into()),
        }
    }

    // -------------------------------------------------------- input

    /// Where a bottom button is (tests, the host test).
    pub fn button_rect(&self, h: BHit) -> Option<R> {
        self.bottom_buttons()
            .into_iter()
            .find(|b| b.0 == h)
            .map(|b| b.1)
    }

    /// Where row `row` of the list is drawn (it may be scrolled away).
    pub fn row_rect(&self, row: usize) -> R {
        let l = self.lay().rows;
        R::new(l.x, l.y + (row as f32 - self.scroll as f32) * ROW, l.w, ROW)
    }

    pub fn side_rect(&self, k: usize) -> R {
        let s = self.lay().side;
        let row = k.saturating_sub(self.side_scroll) as f32;
        R::new(s.x, s.y + row * ROW, s.w, ROW)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<BHit> {
        let l = self.lay();
        if !l.panel.contains(x, y) {
            return None;
        }
        for (h, r) in [
            (BHit::Back, l.back),
            (BHit::Forward, l.fwd),
            (BHit::Up, l.up),
            (BHit::Star, l.star),
            (BHit::Hidden, l.hidden),
            (BHit::Close, l.close),
            (BHit::Filter, l.filter),
            (BHit::Search, l.search),
        ] {
            if r.contains(x, y) {
                return Some(h);
            }
        }
        if l.path.contains(x, y) {
            for (k, (r, _)) in self.crumbs.iter().enumerate() {
                if r.contains(x, y) {
                    return Some(BHit::Crumb(k));
                }
            }
            return None;
        }
        if l.side.contains(x, y) {
            let k = ((y - l.side.y) / ROW).floor() as usize + self.side_scroll;
            return (k < self.side.len() && k < self.side_scroll + self.side_rows())
                .then_some(BHit::Side(k));
        }
        if l.head.contains(x, y) {
            for (c, cx, cw) in self.columns(l.head.w) {
                if x >= l.head.x + cx && x < l.head.x + cx + cw {
                    return Some(BHit::Column(c));
                }
            }
        }
        if l.bar.contains(x, y) && self.view.len() > self.page() {
            return Some(BHit::Scrollbar);
        }
        if l.rows.contains(x, y) {
            let r = ((y - l.rows.y) / ROW).floor() as usize + self.scroll;
            if r < self.view.len() {
                if x < l.rows.x + 20.0 {
                    return Some(BHit::RowStar(r));
                }
                return Some(BHit::Row(r));
            }
            return None;
        }
        for (h, r, _) in self.bottom_buttons() {
            if r.contains(x, y) {
                return Some(h);
            }
        }
        None
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) {
        if let Some((y0, s0)) = self.drag_scroll {
            let l = self.lay();
            let n = self.view.len().max(1) as f32;
            let d = ((y - y0) / l.bar.h * n).round() as i64;
            let s = (s0 as i64 + d).clamp(0, self.max_scroll() as i64) as usize;
            if s != self.scroll {
                self.scroll = s;
                self.dirty = true;
            }
            return;
        }
        let h = self.hit(x, y);
        if h != self.hover {
            self.hover = h;
            self.hover_since = Instant::now();
            self.dirty = true;
        }
    }

    pub fn mouse_up(&mut self) {
        self.drag_scroll = None;
    }

    pub fn leave(&mut self) {
        if self.hover.is_some() && self.drag_scroll.is_none() {
            self.hover = None;
            self.dirty = true;
        }
    }

    pub fn wheel(&mut self, dy: f32, x: f32, y: f32) {
        let l = self.lay();
        let step = 3usize;
        if l.side.contains(x, y) {
            let max = self.side.len().saturating_sub(self.side_rows());
            self.side_scroll = if dy > 0.0 {
                self.side_scroll.saturating_sub(1)
            } else {
                (self.side_scroll + 1).min(max)
            };
        } else {
            self.scroll = if dy > 0.0 {
                self.scroll.saturating_sub(step)
            } else {
                (self.scroll + step).min(self.max_scroll())
            };
        }
        self.dirty = true;
    }

    pub fn mouse_down(&mut self, x: f32, y: f32, button: u8, files: &mut Files) -> Out {
        let hit = self.hit(x, y);
        let now = Instant::now();
        let double = hit.is_some()
            && matches!(self.click, Some((h, t)) if Some(h) == hit && now.duration_since(t) < DOUBLE);
        let again =
            matches!(self.click, Some((h, t)) if Some(h) == hit && now.duration_since(t) < AGAIN);
        self.click = hit.map(|h| (h, now));
        self.dirty = true;
        if hit != Some(BHit::Filter) && button == 1 {
            self.filter_focus = false;
        }
        let Some(hit) = hit else {
            return Out::None;
        };
        match hit {
            BHit::Back => self.back(files),
            BHit::Forward => self.forward(files),
            BHit::Up => self.up(files),
            BHit::Crumb(k) => {
                if let Some((_, p)) = self.crumbs.get(k).cloned() {
                    if Some(p.as_path()) != self.dir().as_deref() || self.mixed() {
                        let from = self.dir();
                        self.go_dir(&p, files);
                        if from.as_ref().is_some_and(|f| f.starts_with(&p)) {
                            // Select the folder we came out of.
                            let child = from.and_then(|f| {
                                let rest = f.strip_prefix(&p).ok()?.components().next()?;
                                Some(p.join(rest))
                            });
                            self.select_from(child, files);
                        }
                    }
                }
            }
            BHit::Star => {
                if let Some(d) = self.dir() {
                    return self.toggle_favourite(&d, files);
                }
            }
            BHit::Hidden => {
                self.toggle_hidden(files);
                return Out::Flash(
                    if self.hidden {
                        "HIDDEN FILES SHOWN"
                    } else {
                        "HIDDEN FILES HIDDEN"
                    }
                    .into(),
                );
            }
            BHit::Close => return Out::Close,
            BHit::Filter => self.filter_focus = true,
            BHit::Search => {
                if self.searching.is_some() {
                    self.stop_search();
                } else {
                    self.search(files);
                }
            }
            BHit::Side(k) => return self.side_click(k, button, files),
            BHit::Column(c) => {
                let s = match c {
                    Col::Name | Col::Folder => Sort::Name,
                    Col::Length => Sort::Length,
                    Col::Date => Sort::Date,
                    Col::Size => Sort::Size,
                    _ => return Out::None,
                };
                self.set_sort(s, files);
            }
            BHit::RowStar(r) => {
                if let Some(p) = self.entry(r).map(|e| e.path.clone()) {
                    return self.toggle_favourite(&p, files);
                }
            }
            BHit::Row(r) => {
                if button == 3 {
                    self.sel = Some(r);
                    return Out::RowMenu(r, R::new(x - 60.0, y, 120.0, 4.0));
                }
                let is_dir = self.entry(r).is_some_and(|e| e.dir);
                let was = self.sel == Some(r);
                if is_dir {
                    if double {
                        return self.choose(r, files);
                    }
                    return self.select(r);
                }
                // A file: with Auto preview the first click plays it and a
                // second click loads it; without, a double click loads.
                if (self.auto && again && was) || double {
                    self.click = None;
                    return self.choose(r, files);
                }
                return self.select(r);
            }
            BHit::Scrollbar => {
                let l = self.lay();
                let n = self.view.len() as f32;
                let th = (l.bar.h * self.page() as f32 / n).max(16.0);
                let ty =
                    l.bar.y + (l.bar.h - th) * self.scroll as f32 / self.max_scroll().max(1) as f32;
                if y >= ty && y < ty + th {
                    self.drag_scroll = Some((y, self.scroll));
                } else if y < ty {
                    self.scroll = self.scroll.saturating_sub(self.page());
                } else {
                    self.scroll = (self.scroll + self.page()).min(self.max_scroll());
                }
            }
            BHit::Load => return self.load_selected(files),
            BHit::UseFolder => {
                return match self.dir() {
                    Some(d) if matches!(self.hist.loc, Loc::Dir(_)) => Out::UseFolder(d),
                    _ => Out::Flash("OPEN A FOLDER FIRST".into()),
                }
            }
            BHit::Preview => return self.preview_or_stop(),
            BHit::Copy => {
                return match self.selected() {
                    Some(e) if !e.dir && !e.zip => Out::Copy(e.path.clone()),
                    _ => Out::Flash("SELECT A FILE TO COPY".into()),
                }
            }
            BHit::NoFile => return Out::NoFile,
            BHit::OpenFm => {
                if let Some(d) = self.dir() {
                    return Out::Open(d.to_string_lossy().into_owned());
                }
            }
            BHit::Auto => return Out::ToggleAuto,
        }
        Out::None
    }

    /// A typed key. `ctrl` and `alt` are the modifiers held.
    pub fn key(
        &mut self,
        ch: Option<char>,
        enter: bool,
        escape: bool,
        backspace: bool,
        ctrl: bool,
        files: &mut Files,
    ) -> Out {
        self.dirty = true;
        if ctrl {
            match ch.map(|c| c.to_ascii_lowercase()) {
                Some('f') => self.filter_focus = true,
                Some('l') => {
                    self.filter_focus = true;
                    self.filter = self
                        .dir()
                        .map(|d| {
                            let mut t = fb::contract(&d, &files.places.home);
                            if !t.ends_with('/') {
                                t.push('/');
                            }
                            t
                        })
                        .unwrap_or_else(|| "~/".into());
                }
                Some('h') => {
                    self.toggle_hidden(files);
                }
                Some('d') => return self.add_place(None, files),
                _ => {}
            }
            return Out::None;
        }
        if self.filter_focus {
            if escape {
                if self.filter.is_empty() {
                    self.filter_focus = false;
                } else {
                    self.set_filter(String::new(), files);
                }
            } else if backspace {
                let mut t = self.filter.clone();
                if t.pop().is_none() {
                    self.filter_focus = false;
                } else {
                    self.set_filter(t, files);
                }
            } else if enter {
                let t = self.filter.trim().to_string();
                if t.starts_with('/') || t.starts_with('~') {
                    let p = fb::expand(&t, &files.places.home);
                    if p.is_dir() {
                        self.go_dir(&p, files);
                    } else if p.is_file() {
                        self.command(Cmd::Reveal(p), files);
                    } else {
                        return Out::Flash("NO SUCH FOLDER".into());
                    }
                } else if !t.is_empty() {
                    self.search(files);
                } else {
                    self.filter_focus = false;
                }
            } else if let Some(c) = ch.filter(|c| !c.is_control()) {
                if self.filter.chars().count() < 120 {
                    let t = format!("{}{c}", self.filter);
                    // A typed path does not filter the list.
                    if t.starts_with('/') || t.starts_with('~') {
                        self.filter = t;
                    } else {
                        self.set_filter(t, files);
                    }
                }
            }
            return Out::None;
        }
        if escape {
            if self.searching.is_some() {
                self.stop_search();
                return Out::None;
            }
            if !self.filter.is_empty() {
                self.set_filter(String::new(), files);
                return Out::None;
            }
            return Out::Close;
        }
        if backspace {
            self.up(files);
            return Out::None;
        }
        if enter {
            return self.load_selected(files);
        }
        let Some(c) = ch.filter(|c| !c.is_control()) else {
            return Out::None;
        };
        if c == '/' {
            self.typed.clear();
            self.filter_focus = true;
            return Out::None;
        }
        let fresh = self.typed_at.elapsed() > Duration::from_millis(1000);
        if c == ' ' && (fresh || self.typed.is_empty()) {
            self.typed.clear();
            return self.preview_or_stop();
        }
        if fresh {
            self.typed.clear();
        }
        self.typed.push(c);
        self.typed_at = Instant::now();
        let names: Vec<&str> = self
            .view
            .iter()
            .map(|&i| self.entries[i].name.as_str())
            .collect();
        // The first letter again steps to the next match.
        let from = match self.sel {
            Some(s) if self.typed.chars().count() == 1 => s + 1,
            Some(s) => s,
            None => 0,
        };
        match fb::type_ahead(&names, from, &self.typed) {
            Some(i) => self.select(i),
            None => Out::None,
        }
    }

    /// Arrow keys, Page Up/Down, Home, End; with `alt` Left and Right go
    /// back and forward and Up goes up.
    pub fn nav(&mut self, k: Nav, alt: bool, files: &mut Files) -> Out {
        self.dirty = true;
        if alt {
            match k {
                Nav::Left => self.back(files),
                Nav::Right => self.forward(files),
                Nav::Up => self.up(files),
                _ => {}
            }
            return Out::None;
        }
        if self.filter_focus && matches!(k, Nav::Left | Nav::Right) {
            return Out::None;
        }
        self.filter_focus = false;
        if self.view.is_empty() {
            if k == Nav::Left {
                self.up(files);
            }
            return Out::None;
        }
        let n = self.view.len();
        let p = self.page().saturating_sub(1).max(1);
        let to = match (k, self.sel) {
            (Nav::Down, Some(s)) => (s + 1).min(n - 1),
            (Nav::Down, None) => 0,
            (Nav::Up, Some(s)) => s.saturating_sub(1),
            (Nav::Up, None) => n - 1,
            (Nav::PageDown, s) => (s.unwrap_or(0) + p).min(n - 1),
            (Nav::PageUp, s) => s.unwrap_or(0).saturating_sub(p),
            (Nav::Home, _) => 0,
            (Nav::End, _) => n - 1,
            (Nav::Left, _) => {
                self.up(files);
                return Out::None;
            }
            (Nav::Right, Some(s)) => {
                if self.entry(s).is_some_and(|e| e.dir) {
                    return self.choose(s, files);
                }
                return Out::None;
            }
            (Nav::Right, None) => return Out::None,
        };
        self.select(to)
    }

    /// Hover help for the LCD.
    pub fn help(&self) -> Option<String> {
        let t = match self.hover? {
            BHit::Back => "Back (Alt+Left)",
            BHit::Forward => "Forward (Alt+Right)",
            BHit::Up => "Up one folder (Backspace)",
            BHit::Star => "Star this folder (favourites)",
            BHit::Hidden => "Show hidden files (Ctrl+H)",
            BHit::Close => "Close (Escape)",
            BHit::Filter => "Filter as you type (/ or Ctrl+F)",
            BHit::Search => "Find in all subfolders (Enter)",
            BHit::Crumb(_) => "Go to this folder",
            BHit::Column(Col::Star) => "Star files to find them again",
            BHit::Column(_) => "Sort by this (again: reverse)",
            BHit::RowStar(_) => "Star or unstar",
            BHit::Row(_) if self.auto => "Click plays, again loads",
            BHit::Row(_) => "Double click loads",
            BHit::Scrollbar => "Drag to scroll",
            BHit::Load => "Load the selected file (Enter)",
            BHit::UseFolder => "Use the folder shown",
            BHit::Preview => "Play or stop the file (Space)",
            BHit::Copy => "Copy into the library, then load",
            BHit::NoFile => "Unload the file",
            BHit::OpenFm => "Open this folder in the file manager",
            BHit::Auto => "Play files when selected",
            BHit::Side(k) => match self.side.get(k)? {
                Side::Add => "Add the folder shown (Ctrl+D)",
                Side::Place(_) => "Right click: rename, move, remove",
                Side::Library => "The plugin's own folder",
                Side::Favourites => "Starred files and folders",
                Side::Recent => "Files loaded last",
                Side::Link => "Open the web page",
                Side::Head(_) => return None,
            },
        };
        Some(t.to_uppercase())
    }

    // ------------------------------------------------------ drawing

    /// Draw the whole panel. `current` is the slot's file.
    pub fn draw(&mut self, c: &mut Canvas, pal: &Palette, files: &Files) {
        self.dirty = false;
        let l = self.lay();
        let hover = self.hover;
        let panel_bg = pal.panel.mix(Rgb::BLACK, 0.12);
        let inset = pal.inset;
        // The panel over the editor (opaque, no shadow to build up).
        c.rect(self.rect, pal.chassis.mix(Rgb::BLACK, 0.45), 1.0);
        c.rrect(l.panel, 7.0, panel_bg, 1.0);
        c.rrect_stroke(l.panel, 7.0, pal.edge, 1.0, 1.0);
        // Back, forward, up.
        let can = [
            (BHit::Back, l.back, self.hist.can_back(), 0),
            (BHit::Forward, l.fwd, self.hist.can_forward(), 1),
            (BHit::Up, l.up, self.hist.parent().is_some(), 2),
        ];
        for (h, r, on, k) in can {
            button(c, r, pal, hover == Some(h) && on, false);
            let col = if on {
                pal.text
            } else {
                pal.label.mix(panel_bg, 0.5)
            };
            let (cx, cy) = (r.cx(), r.cy());
            let pts = match k {
                0 => vec![(cx - 5.0, cy), (cx + 3.0, cy - 5.0), (cx + 3.0, cy + 5.0)],
                1 => vec![(cx + 5.0, cy), (cx - 3.0, cy - 5.0), (cx - 3.0, cy + 5.0)],
                _ => vec![(cx, cy - 5.0), (cx - 5.0, cy + 3.0), (cx + 5.0, cy + 3.0)],
            };
            c.polygon(&pts, col, 1.0);
        }
        // The path bar.
        c.rrect(l.path, 4.0, inset, 1.0);
        c.rrect_stroke(l.path, 4.0, pal.edge, 0.7, 1.0);
        self.draw_crumbs(c, pal, &l, files);
        let fav_dir = self
            .dir()
            .is_some_and(|d| files.store.favourites.contains(&d.to_string_lossy()));
        draw_star(
            c,
            l.star.cx(),
            l.star.cy(),
            6.0,
            pal,
            fav_dir,
            hover == Some(BHit::Star),
        );
        // Hidden and close.
        button(c, l.hidden, pal, hover == Some(BHit::Hidden), self.hidden);
        lamp(c, l.hidden.x + 10.0, l.hidden.cy(), 2.6, pal, self.hidden);
        btn_label(c, l.hidden, "HIDDEN", pal, 18.0);
        button(c, l.close, pal, hover == Some(BHit::Close), false);
        let (cx, cy) = (l.close.cx(), l.close.cy());
        c.line(cx - 5.0, cy - 5.0, cx + 5.0, cy + 5.0, pal.text, 1.0, 1.6);
        c.line(cx - 5.0, cy + 5.0, cx + 5.0, cy - 5.0, pal.text, 1.0, 1.6);
        // The title, the filter, search and the status line.
        let title = fit(
            c,
            Face::Sans,
            9.0,
            &self.target.title.to_uppercase(),
            l.title.w - 4.0,
            1.2,
        );
        c.text_spaced(
            Face::Sans,
            9.0,
            l.title.x + 2.0,
            l.title.y + 7.0,
            Align::Left,
            pal.accent,
            1.0,
            &title,
            1.2,
        );
        c.rrect(l.filter, 4.0, inset, 1.0);
        c.rrect_stroke(
            l.filter,
            4.0,
            if self.filter_focus {
                pal.accent
            } else {
                pal.edge
            },
            if self.filter_focus { 1.0 } else { 0.7 },
            1.0,
        );
        // A magnifier.
        let (mx, my) = (l.filter.x + 12.0, l.filter.cy() - 1.0);
        c.ring(mx, my, 4.0, pal.label, 1.0, 1.3);
        c.line(mx + 3.0, my + 3.0, mx + 6.5, my + 6.5, pal.label, 1.0, 1.5);
        let ftext = if self.filter.is_empty() && !self.filter_focus {
            (String::from("Filter (type /)"), pal.label, 0.7)
        } else {
            let cursor = if self.filter_focus { "_" } else { "" };
            let t = format!("{}{cursor}", self.filter);
            (
                tail_fit(c, Face::Sans, 11.0, &t, l.filter.w - 30.0),
                pal.text,
                1.0,
            )
        };
        c.text(
            Face::Sans,
            11.0,
            l.filter.x + 24.0,
            l.filter.y + 5.0,
            Align::Left,
            ftext.1,
            ftext.2,
            &ftext.0,
        );
        let searching = self.searching.is_some();
        button(c, l.search, pal, hover == Some(BHit::Search), searching);
        btn_label(
            c,
            l.search,
            if searching {
                "STOP SEARCH"
            } else {
                "SEARCH SUBFOLDERS"
            },
            pal,
            0.0,
        );
        let status = self.status_line();
        let st = fit(c, Face::Sans, 10.0, &status, l.status.w, 0.0);
        c.text(
            Face::Sans,
            10.0,
            l.status.right(),
            l.status.y + 6.0,
            Align::Right,
            pal.label,
            0.95,
            &st,
        );
        // Places.
        self.draw_side(c, pal, &l, files);
        // The list.
        self.draw_list(c, pal, &l, files);
        // The buttons at the bottom.
        let can_load = self.selected().is_some_and(|e| !e.dir);
        for (h, r, label) in self.bottom_buttons() {
            let lit = match h {
                BHit::Load => can_load,
                BHit::UseFolder => matches!(self.hist.loc, Loc::Dir(_)),
                BHit::Preview => self.playing,
                BHit::Auto => self.auto,
                _ => false,
            };
            button(c, r, pal, hover == Some(h), lit && h != BHit::Auto);
            if h == BHit::Auto {
                lamp(c, r.x + 10.0, r.cy(), 2.6, pal, self.auto);
                btn_label(c, r, &label, pal, 18.0);
            } else {
                btn_label(c, r, &label, pal, 0.0);
            }
        }
        // The current file, at the bottom right.
        let last = self
            .bottom_buttons()
            .last()
            .map(|b| b.1.right())
            .unwrap_or(l.bottom.x);
        let cur = if self.target.current.is_empty() {
            "No file loaded".to_string()
        } else {
            format!("Loaded: {}", fb::base_name(Path::new(&self.target.current)))
        };
        let w = l.bottom.right() - last - 12.0;
        if w > 60.0 {
            let t = fit(c, Face::Sans, 10.0, &cur, w, 0.0);
            c.text(
                Face::Sans,
                10.0,
                l.bottom.right(),
                l.bottom.y + 6.0,
                Align::Right,
                pal.label,
                0.9,
                &t,
            );
        }
    }

    fn status_line(&self) -> String {
        if let Some((_, t0)) = &self.searching {
            let dots = ".".repeat(1 + (t0.elapsed().as_millis() / 400 % 3) as usize);
            return format!("Searching{dots}");
        }
        if self.listing.is_some() {
            return "Reading...".into();
        }
        if !self.note.is_empty() && !matches!(self.hist.loc, Loc::Dir(_)) {
            return self.note.clone();
        }
        if !self.note.is_empty() {
            return self.note.clone();
        }
        let dirs = self.view.iter().filter(|&&i| self.entries[i].dir).count();
        let n = self.view.len() - dirs;
        let total = self
            .entries
            .iter()
            .filter(|e| self.hidden || !e.hidden())
            .count();
        let mut s = format!(
            "{n} file{}, {dirs} folder{}",
            if n == 1 { "" } else { "s" },
            if dirs == 1 { "" } else { "s" }
        );
        if self.view.len() < total {
            s = format!("{s} of {total} shown");
        }
        s
    }

    fn draw_crumbs(&mut self, c: &mut Canvas, pal: &Palette, l: &Lay, files: &Files) {
        self.crumbs.clear();
        let area = R::new(
            l.path.x + 6.0,
            l.path.y,
            l.path.w - 6.0 - l.star.w - 2.0,
            l.path.h,
        );
        let size = 11.0;
        let (parts, label): (Vec<(String, PathBuf)>, Option<String>) = match &self.hist.loc {
            Loc::Dir(d) => (crumbs_of(d, &files.places.home), None),
            Loc::Search { root, query } => (
                crumbs_of(root, &files.places.home),
                Some(format!("Find \"{query}\"")),
            ),
            Loc::Recent => (Vec::new(), Some("Recent files".into())),
            Loc::Favourites => (Vec::new(), Some("Favourites".into())),
        };
        let sep = 14.0;
        let widths: Vec<f32> = parts
            .iter()
            .map(|(t, _)| c.text_width(Face::Sans, size, t, 0.0) + 8.0)
            .collect();
        let lw = label
            .as_ref()
            .map(|t| c.text_width(Face::Sans, size, t, 0.0) + sep + 8.0)
            .unwrap_or(0.0);
        // Drop crumbs from the start until the rest fits ("..").
        let mut first = 0;
        let dots = c.text_width(Face::Sans, size, "..", 0.0) + sep;
        while first + 1 < parts.len()
            && widths[first..].iter().sum::<f32>()
                + sep * (parts.len() - first - 1) as f32
                + lw
                + if first > 0 { dots } else { 0.0 }
                > area.w
        {
            first += 1;
        }
        let mut x = area.x;
        if first > 0 {
            c.text(
                Face::Sans,
                size,
                x,
                area.y + 5.0,
                Align::Left,
                pal.label,
                0.8,
                "..",
            );
            x += dots;
        }
        let n = parts.len();
        for (k, (t, p)) in parts.iter().enumerate().skip(first) {
            let avail = area.right() - x - lw;
            if avail < 16.0 {
                break;
            }
            let w = widths[k].min(avail);
            let r = R::new(x, area.y + 3.0, w, area.h - 6.0);
            let h = self.hover == Some(BHit::Crumb(self.crumbs.len()));
            let last = k + 1 == n && label.is_none();
            if h {
                c.rrect(r, 3.0, pal.accent, 0.22);
            }
            let tt = fit(c, Face::Sans, size, t, w - 8.0, 0.0);
            c.text(
                Face::Sans,
                size,
                x + 4.0,
                area.y + 5.0,
                Align::Left,
                if last { pal.text } else { pal.label },
                1.0,
                &tt,
            );
            self.crumbs.push((r, p.clone()));
            x += w;
            if k + 1 < n || label.is_some() {
                let cx = x + sep * 0.5 - 2.0;
                let cy = area.cy();
                c.line(cx - 2.0, cy - 4.0, cx + 2.0, cy, pal.label, 0.7, 1.2);
                c.line(cx + 2.0, cy, cx - 2.0, cy + 4.0, pal.label, 0.7, 1.2);
                x += sep;
            }
        }
        if let Some(t) = label {
            let t = fit(c, Face::Sans, size, &t, (area.right() - x).max(0.0), 0.0);
            c.text(
                Face::Sans,
                size,
                x + 4.0,
                area.y + 5.0,
                Align::Left,
                pal.accent,
                1.0,
                &t,
            );
        }
    }

    fn draw_side(&mut self, c: &mut Canvas, pal: &Palette, l: &Lay, files: &Files) {
        let rows = self.side_rows();
        self.side_scroll = self.side_scroll.min(self.side.len().saturating_sub(rows));
        let here = self.hist.loc.clone();
        for (k, item) in self
            .side
            .iter()
            .enumerate()
            .skip(self.side_scroll)
            .take(rows)
        {
            let r = R::new(
                l.side.x,
                l.side.y + (k - self.side_scroll) as f32 * ROW,
                l.side.w,
                ROW,
            );
            let hov = self.hover == Some(BHit::Side(k));
            let (name, path, missing) = match item {
                Side::Head(t) => {
                    c.text_spaced(
                        Face::Sans,
                        8.5,
                        r.x + 4.0,
                        r.y + 7.0,
                        Align::Left,
                        pal.accent,
                        0.9,
                        t,
                        1.0,
                    );
                    continue;
                }
                Side::Library => ("Library".to_string(), self.target.library.clone(), false),
                Side::Place(i) => match files.places.list.get(*i) {
                    Some(p) => (p.name.clone(), Some(p.path.clone()), !p.path.is_dir()),
                    None => continue,
                },
                Side::Add => ("+ Add this folder".to_string(), None, false),
                Side::Favourites => ("Favourites".to_string(), None, false),
                Side::Recent => ("Recent".to_string(), None, false),
                Side::Link => (
                    self.target
                        .link
                        .as_ref()
                        .map(|l| l.0.clone())
                        .unwrap_or_default(),
                    None,
                    false,
                ),
            };
            let active = match (item, &here) {
                (Side::Favourites, Loc::Favourites) | (Side::Recent, Loc::Recent) => true,
                (Side::Library | Side::Place(_), Loc::Dir(d)) => path.as_ref() == Some(d),
                _ => false,
            };
            if active {
                c.rrect(r.shrink(1.0), 3.0, pal.accent, 0.30);
            } else if hov {
                c.rrect(r.shrink(1.0), 3.0, pal.accent, 0.14);
            }
            // An icon: a folder, a star, a clock, a plus.
            let (ix, iy) = (r.x + 12.0, r.cy());
            match item {
                Side::Favourites => draw_star(c, ix, iy, 5.5, pal, true, false),
                Side::Recent => {
                    c.ring(ix, iy, 5.0, pal.label, 1.0, 1.2);
                    c.line(ix, iy, ix, iy - 3.5, pal.label, 1.0, 1.2);
                    c.line(ix, iy, ix + 2.5, iy + 1.0, pal.label, 1.0, 1.2);
                }
                Side::Add | Side::Link => {}
                _ => folder_icon(
                    c,
                    ix,
                    iy,
                    pal,
                    if missing { 0.35 } else { 1.0 },
                    item == &Side::Library,
                ),
            }
            let tx = if matches!(item, Side::Add | Side::Link) {
                r.x + 6.0
            } else {
                r.x + 24.0
            };
            let t = fit(c, Face::Sans, 11.0, &name, r.right() - tx - 4.0, 0.0);
            let col = if matches!(item, Side::Add | Side::Link) {
                pal.accent
            } else if missing {
                pal.label
            } else {
                pal.text
            };
            c.text(
                Face::Sans,
                11.0,
                tx,
                r.y + 4.0,
                Align::Left,
                col,
                if missing { 0.6 } else { 1.0 },
                &t,
            );
        }
        if self.side.len() > rows {
            let track = l.side;
            let h = track.h * rows as f32 / self.side.len() as f32;
            let y = track.y
                + (track.h - h) * self.side_scroll as f32 / (self.side.len() - rows).max(1) as f32;
            c.rrect(R::new(track.right() - 3.0, y, 3.0, h), 1.5, pal.label, 0.5);
        }
    }

    fn draw_list(&mut self, c: &mut Canvas, pal: &Palette, l: &Lay, files: &Files) {
        let inset = pal.inset;
        let area = R::new(l.head.x, l.head.y, l.head.w, l.head.h + l.rows.h);
        c.rrect(area.grow(2.0), 4.0, inset, 1.0);
        c.rrect_stroke(area.grow(2.0), 4.0, pal.edge, 0.6, 1.0);
        let cols = self.columns(l.head.w);
        // Column headers.
        for (col, cx, cw) in &cols {
            let label = match col {
                Col::Star => "",
                Col::Name => "NAME",
                Col::Folder => "FOLDER",
                Col::Length => "LENGTH",
                Col::Rate => "RATE",
                Col::Channels => "CH",
                Col::Size => "SIZE",
                Col::Date => "DATE",
            };
            let sorted = matches!(
                (col, self.sort),
                (Col::Name, Sort::Name)
                    | (Col::Length, Sort::Length)
                    | (Col::Size, Sort::Size)
                    | (Col::Date, Sort::Date)
            );
            let r = R::new(l.head.x + cx, l.head.y, *cw, l.head.h);
            if self.hover == Some(BHit::Column(*col))
                && !matches!(col, Col::Star | Col::Rate | Col::Channels)
            {
                c.rect(r, pal.accent, 0.12);
            }
            let x = l.head.x + cx + 6.0;
            let w = c.text_spaced(
                Face::Sans,
                8.0,
                x,
                l.head.y + 5.0,
                Align::Left,
                if sorted { pal.accent } else { pal.label },
                0.95,
                label,
                0.8,
            );
            if sorted {
                let (ax, ay) = (x + w + 6.0, l.head.cy());
                let pts = if self.desc {
                    vec![(ax - 3.0, ay - 2.0), (ax + 3.0, ay - 2.0), (ax, ay + 2.5)]
                } else {
                    vec![(ax - 3.0, ay + 2.0), (ax + 3.0, ay + 2.0), (ax, ay - 2.5)]
                };
                c.polygon(&pts, pal.accent, 1.0);
            }
        }
        c.rect(
            R::new(l.head.x, l.head.bottom() - 1.0, l.head.w, 1.0),
            pal.edge,
            0.6,
        );
        let page = self.page();
        self.scroll = self.scroll.min(self.max_scroll());
        let now = SystemTime::now();
        let root = match &self.hist.loc {
            Loc::Search { root, .. } => Some(root.clone()),
            _ => None,
        };
        if self.view.is_empty() {
            let msg = if self.listing.is_some() || self.searching.is_some() {
                String::new()
            } else if !self.note.is_empty() && matches!(self.hist.loc, Loc::Dir(_)) {
                self.note.clone()
            } else if !self.filter.is_empty() {
                "Nothing here matches the filter".into()
            } else if self.target.library.as_ref() == self.dir().as_ref() {
                "The library is empty: find files in your places, or COPY TO LIBRARY".into()
            } else {
                match self.hist.loc {
                    Loc::Recent => "Files you load show up here".into(),
                    Loc::Favourites => {
                        "Star files and folders (the star at the left of a row)".into()
                    }
                    Loc::Search { .. } => "Nothing found".into(),
                    Loc::Dir(_) => {
                        format!("No folders or {} files here", self.target.exts.join(", "))
                    }
                }
            };
            let t = fit(c, Face::Sans, 11.0, &msg, l.rows.w - 24.0, 0.0);
            c.text(
                Face::Sans,
                11.0,
                l.rows.cx(),
                l.rows.y + 20.0,
                Align::Center,
                pal.label,
                0.9,
                &t,
            );
        }
        let current = PathBuf::from(&self.target.current);
        for (row, &ei) in self.view.iter().enumerate().skip(self.scroll).take(page) {
            let e = &self.entries[ei];
            let y = l.rows.y + (row - self.scroll) as f32 * ROW;
            let r = R::new(l.rows.x, y, l.rows.w, ROW);
            if (row % 2) == 1 {
                c.rect(r, pal.text, 0.025);
            }
            let selected = self.sel == Some(row);
            let hov = matches!(self.hover, Some(BHit::Row(h)) | Some(BHit::RowStar(h)) if h == row);
            if selected {
                c.rect(r, pal.accent, 0.32);
            } else if hov {
                c.rect(r, pal.accent, 0.12);
            }
            let fav = files.store.favourites.contains(&e.path.to_string_lossy());
            if fav || hov {
                draw_star(
                    c,
                    r.x + 10.0,
                    r.cy(),
                    5.0,
                    pal,
                    fav,
                    self.hover == Some(BHit::RowStar(row)),
                );
            }
            let loaded = !self.target.current.is_empty() && e.path == current;
            let info = files.infos.get(e);
            for (col, cx, cw) in &cols {
                let x = r.x + cx + 6.0;
                let w = cw - 10.0;
                let ty = y + 4.0;
                match col {
                    Col::Star => {}
                    Col::Name => {
                        let mut tx = x;
                        if e.dir {
                            folder_icon(c, x + 6.0, r.cy(), pal, 1.0, false);
                            tx += 18.0;
                        } else if loaded {
                            lamp(c, x + 4.0, r.cy(), 2.6, pal, true);
                            tx += 12.0;
                        }
                        let t = fit(c, Face::Sans, 11.5, &e.name, w - (tx - x), 0.0);
                        c.text(
                            Face::Sans,
                            11.5,
                            tx,
                            y + 3.0,
                            Align::Left,
                            pal.text,
                            if e.hidden() { 0.6 } else { 1.0 },
                            &t,
                        );
                    }
                    Col::Folder => {
                        let parent = e.path.parent().unwrap_or(Path::new("/"));
                        let t = match &root {
                            Some(rt) => parent
                                .strip_prefix(rt)
                                .map(|p| p.to_string_lossy().into_owned())
                                .unwrap_or_else(|_| parent.to_string_lossy().into_owned()),
                            None => fb::contract(parent, &files.places.home),
                        };
                        let t = if t.is_empty() { ".".to_string() } else { t };
                        let t = tail_fit(c, Face::Sans, 10.0, &t, w);
                        c.text(Face::Sans, 10.0, x, ty, Align::Left, pal.label, 0.95, &t);
                    }
                    Col::Length | Col::Rate | Col::Channels => {
                        let t = if e.zip && *col == Col::Length {
                            "ZIP".to_string()
                        } else if let Some(i) = info {
                            match col {
                                Col::Length => fb::format_seconds(i.seconds),
                                Col::Rate => fb::format_rate(i.rate),
                                _ => match i.channels {
                                    1 => "mono".into(),
                                    2 => "st".into(),
                                    n => n.to_string(),
                                },
                            }
                        } else {
                            String::new()
                        };
                        c.text(Face::Sans, 10.0, x, ty, Align::Left, pal.label, 0.95, &t);
                    }
                    Col::Size => {
                        if !e.dir {
                            c.text(
                                Face::Sans,
                                10.0,
                                x,
                                ty,
                                Align::Left,
                                pal.label,
                                0.95,
                                &fb::format_size(e.size),
                            );
                        }
                    }
                    Col::Date => {
                        if let Some(m) = e.modified {
                            c.text(
                                Face::Sans,
                                10.0,
                                x,
                                ty,
                                Align::Left,
                                pal.label,
                                0.95,
                                &fb::format_date(m, now),
                            );
                        }
                    }
                }
            }
        }
        // The scrollbar.
        let n = self.view.len();
        if n > page {
            let b = l.bar;
            c.rrect(b, 3.0, pal.text, 0.05);
            let th = (b.h * page as f32 / n as f32).max(16.0);
            let ty = b.y + (b.h - th) * self.scroll as f32 / self.max_scroll().max(1) as f32;
            let hot = self.hover == Some(BHit::Scrollbar) || self.drag_scroll.is_some();
            c.rrect(
                R::new(b.x + 2.0, ty, b.w - 4.0, th),
                2.5,
                if hot { pal.accent } else { pal.label },
                0.7,
            );
        }
    }
}

/// The folders of `d` from the home folder (or the root) down.
fn crumbs_of(d: &Path, home: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let (start, rest) = match d.strip_prefix(home) {
        Ok(rest) if home != Path::new("/") => {
            out.push(("Home".to_string(), home.to_path_buf()));
            (home.to_path_buf(), rest.to_path_buf())
        }
        _ => {
            out.push(("Root".to_string(), PathBuf::from("/")));
            (
                PathBuf::from("/"),
                d.strip_prefix("/").unwrap_or(d).to_path_buf(),
            )
        }
    };
    let mut p = start;
    for comp in rest.components() {
        p.push(comp);
        out.push((comp.as_os_str().to_string_lossy().into_owned(), p.clone()));
    }
    out
}

/// `text` cut to `w` with ".." at the end.
fn fit(c: &mut Canvas, face: Face, size: f32, text: &str, w: f32, spacing: f32) -> String {
    if c.text_width(face, size, text, spacing) <= w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>() + "..";
        if c.text_width(face, size, &t, spacing) <= w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo]
        .iter()
        .collect::<String>()
        .trim_end()
        .to_string()
        + ".."
}

/// `text` cut to `w` from the start ("..end").
fn tail_fit(c: &mut Canvas, face: Face, size: f32, text: &str, w: f32) -> String {
    if c.text_width(face, size, text, 0.0) <= w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t = String::from("..") + &chars[chars.len() - mid..].iter().collect::<String>();
        if c.text_width(face, size, &t, 0.0) <= w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    String::from("..") + &chars[chars.len() - lo..].iter().collect::<String>()
}

fn btn_label(c: &mut Canvas, r: R, text: &str, pal: &Palette, indent: f32) {
    let size = 8.5;
    let inner = R::new(r.x + indent, r.y, r.w - indent, r.h);
    c.text_spaced(
        Face::Sans,
        size,
        inner.cx(),
        r.y + (r.h - 11.0) * 0.5,
        Align::Center,
        pal.text,
        0.95,
        text,
        0.8,
    );
}

fn folder_icon(c: &mut Canvas, cx: f32, cy: f32, pal: &Palette, a: f32, library: bool) {
    let col = if library {
        pal.accent
    } else {
        pal.label.mix(pal.accent, 0.35)
    };
    c.rrect(R::new(cx - 7.0, cy - 5.0, 6.0, 3.0), 1.0, col, a);
    c.rrect(R::new(cx - 7.0, cy - 3.5, 14.0, 9.0), 1.5, col, a);
    c.rect(R::new(cx - 6.0, cy - 1.5, 12.0, 1.0), Rgb::WHITE, 0.18 * a);
}

fn draw_star(c: &mut Canvas, cx: f32, cy: f32, r: f32, pal: &Palette, on: bool, hot: bool) {
    let pts: Vec<(f32, f32)> = (0..10)
        .map(|k| {
            let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            let rr = if k % 2 == 0 { r } else { r * 0.42 };
            (cx + rr * a.cos(), cy + rr * a.sin())
        })
        .collect();
    if on {
        c.polygon(&pts, pal.led, 1.0);
    } else {
        let mut closed = pts.clone();
        closed.push(pts[0]);
        c.polyline(
            &closed,
            if hot { pal.accent } else { pal.label },
            if hot { 1.0 } else { 0.7 },
            1.1,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("niruaudio-fbui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn target(lib: &Path, start: &Path) -> Target {
        Target {
            slot: 0,
            widget: Some(0),
            title: "Sample".into(),
            exts: vec!["wav".into()],
            files: true,
            folders: false,
            library: Some(lib.to_path_buf()),
            link: None,
            key: "test.0".into(),
            current: String::new(),
            start: Some(start.to_path_buf()),
            own_last: None,
        }
    }

    fn browser(t: Target, files: &mut Files) -> Browser {
        let mut b = Browser::new(
            t,
            R::new(0.0, 52.0, 980.0, 540.0),
            files,
            (false, "name", false, true),
        );
        b.settle(files);
        b
    }

    #[test]
    fn navigation_keys_and_auto_preview() {
        let d = tmp("nav");
        let lib = d.join("lib");
        let m = d.join("Machines");
        for k in ["Alpha Box", "Beta Box"] {
            std::fs::create_dir_all(m.join(k)).unwrap();
        }
        for f in ["Kick 1.wav", "Kick 2.wav", "Snare.wav", "Tom.wav"] {
            std::fs::write(
                m.join("Beta Box").join(f),
                crate::wav::write(44100, 16, false, &[vec![0.0; 441]]),
            )
            .unwrap();
        }
        std::fs::write(m.join("Beta Box/.hidden.wav"), b"x").unwrap();
        let mut files = Files::memory(vec![fb::Place {
            name: "Machines".into(),
            path: m.clone(),
        }]);
        let mut b = browser(target(&lib, &m), &mut files);
        assert_eq!(b.names(), ["Alpha Box", "Beta Box"]);
        // Down selects, Right opens the folder; folders play nothing.
        assert_eq!(b.nav(Nav::Down, false, &mut files), Out::None);
        b.nav(Nav::Down, false, &mut files);
        b.nav(Nav::Right, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.dir(), Some(m.join("Beta Box")));
        assert_eq!(
            b.names(),
            ["Kick 1.wav", "Kick 2.wav", "Snare.wav", "Tom.wav"]
        );
        // An arrow key plays the file; Enter loads it (and Recent keeps it).
        let out = b.nav(Nav::Down, false, &mut files);
        assert_eq!(out, Out::Preview(m.join("Beta Box/Kick 1.wav")));
        let out = b.key(None, true, false, false, false, &mut files);
        assert_eq!(out, Out::Load(m.join("Beta Box/Kick 1.wav")));
        assert_eq!(
            files.store.recent.items[0],
            m.join("Beta Box/Kick 1.wav").to_string_lossy()
        );
        // Type-ahead.
        b.key(Some('s'), false, false, false, false, &mut files);
        assert_eq!(b.selected().unwrap().name, "Snare.wav");
        // End, Home, Page Down.
        b.nav(Nav::End, false, &mut files);
        assert_eq!(b.selected().unwrap().name, "Tom.wav");
        b.nav(Nav::Home, false, &mut files);
        assert_eq!(b.sel, Some(0));
        // Hidden files: Ctrl+H.
        b.key(Some('h'), false, false, false, true, &mut files);
        assert_eq!(b.names().len(), 5);
        b.key(Some('h'), false, false, false, true, &mut files);
        // Backspace goes up with the folder we came from selected.
        b.key(None, false, false, true, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.dir(), Some(m.clone()));
        assert_eq!(b.selected().unwrap().name, "Beta Box");
        // Back and forward.
        b.nav(Nav::Left, true, &mut files);
        b.settle(&mut files);
        assert_eq!(b.dir(), Some(m.join("Beta Box")));
        b.nav(Nav::Right, true, &mut files);
        b.settle(&mut files);
        assert_eq!(b.dir(), Some(m.clone()));
        // The filter narrows as you type; Enter searches subfolders.
        b.key(Some('/'), false, false, false, false, &mut files);
        assert!(b.filter_focus);
        for ch in "kick".chars() {
            b.key(Some(ch), false, false, false, false, &mut files);
        }
        assert!(b.names().is_empty(), "no kick folders here");
        b.key(None, true, false, false, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.names(), ["Kick 1.wav", "Kick 2.wav"]);
        assert!(b.note().starts_with("2 found in Machines"), "{}", b.note());
        assert!(b.mixed());
        // A typed path goes there.
        b.key(Some('l'), false, false, false, true, &mut files);
        assert!(b.filter.ends_with("Machines/"), "{}", b.filter);
        for ch in "Alpha Box".chars() {
            b.key(Some(ch), false, false, false, false, &mut files);
        }
        b.key(None, true, false, false, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.dir(), Some(m.join("Alpha Box")));
        // Ctrl+D adds the folder as a place.
        let out = b.key(Some('d'), false, false, false, true, &mut files);
        assert_eq!(out, Out::Flash("PLACE ADDED: ALPHA BOX".into()));
        assert_eq!(files.places.list.len(), 2);
        // Escape closes.
        assert_eq!(
            b.key(None, false, true, false, false, &mut files),
            Out::Close
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn clicks_places_rows_and_menus() {
        let d = tmp("clicks");
        let lib = d.join("lib");
        let m = d.join("Sounds");
        std::fs::create_dir_all(m.join("Set")).unwrap();
        for f in ["A.wav", "B.wav"] {
            std::fs::write(
                m.join(f),
                crate::wav::write(48000, 16, false, &[vec![0.0; 4800], vec![0.0; 4800]]),
            )
            .unwrap();
        }
        let mut files = Files::memory(vec![
            fb::Place {
                name: "Sounds".into(),
                path: m.clone(),
            },
            fb::Place {
                name: "Gone".into(),
                path: d.join("missing"),
            },
        ]);
        let mut b = browser(target(&lib, &lib), &mut files);
        assert_eq!(b.dir(), Some(lib.clone()));
        assert!(lib.is_dir(), "the library is made when shown");
        assert_eq!(
            b.side(),
            [
                Side::Head("PLACES"),
                Side::Library,
                Side::Place(0),
                Side::Place(1),
                Side::Add,
                Side::Head("COLLECTIONS"),
                Side::Favourites,
                Side::Recent
            ]
        );
        // Click the Sounds place.
        let l = b.lay();
        let at = |k: usize| (l.side.x + 40.0, l.side.y + k as f32 * ROW + 8.0);
        let (x, y) = at(2);
        assert_eq!(b.hit(x, y), Some(BHit::Side(2)));
        b.mouse_down(x, y, 1, &mut files);
        b.settle(&mut files);
        assert_eq!(b.names(), ["Set", "A.wav", "B.wav"]);
        // A missing place says so.
        let (x, y) = at(3);
        assert!(
            matches!(b.mouse_down(x, y, 1, &mut files), Out::Flash(t) if t.starts_with("NOT FOUND"))
        );
        // Rows: one click plays, a second loads.
        let row = |r: usize| (l.rows.x + 100.0, l.rows.y + r as f32 * ROW + 6.0);
        let (x, y) = row(1);
        assert_eq!(
            b.mouse_down(x, y, 1, &mut files),
            Out::Preview(m.join("A.wav"))
        );
        assert_eq!(
            b.mouse_down(x, y, 1, &mut files),
            Out::Load(m.join("A.wav"))
        );
        // Without Auto preview a double click loads.
        b.auto = false;
        let (x, y) = row(2);
        assert_eq!(b.mouse_down(x, y, 1, &mut files), Out::None);
        assert_eq!(
            b.mouse_down(x, y, 1, &mut files),
            Out::Load(m.join("B.wav"))
        );
        // A folder opens on a double click.
        let (x, y) = row(0);
        b.mouse_down(x, y, 1, &mut files);
        b.mouse_down(x, y, 1, &mut files);
        b.settle(&mut files);
        assert_eq!(b.dir(), Some(m.join("Set")));
        b.back(&mut files);
        b.settle(&mut files);
        // The star at the left of a row; Favourites lists it.
        let (_, y) = row(1);
        b.mouse_down(l.rows.x + 8.0, y, 1, &mut files);
        assert!(files
            .store
            .favourites
            .contains(&m.join("A.wav").to_string_lossy()));
        b.go(Loc::Favourites, &mut files);
        assert_eq!(b.names(), ["A.wav"]);
        // Right click a row: its menu.
        let (x, y) = row(0);
        let Out::RowMenu(r, _) = b.mouse_down(x, y, 3, &mut files) else {
            panic!("a row menu")
        };
        let labels: Vec<String> = b.row_menu(r, &files).into_iter().map(|x| x.0).collect();
        assert_eq!(labels[0], "Load");
        assert!(labels.contains(&"Show in its folder".to_string()));
        assert!(labels.contains(&"Copy to library and load".to_string()));
        b.command(Cmd::Reveal(m.join("A.wav")), &mut files);
        b.settle(&mut files);
        assert_eq!(b.dir(), Some(m.clone()));
        assert_eq!(b.selected().unwrap().name, "A.wav");
        // A place's menu: move it, remove it.
        let menu: Vec<String> = b
            .place_menu(2, &files.places)
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert_eq!(
            menu,
            [
                "Rename",
                "Move down",
                "Remove from places",
                "Open in the file manager"
            ]
        );
        b.command(Cmd::PlaceDown(0), &mut files);
        assert_eq!(files.places.list[1].name, "Sounds");
        b.command(Cmd::PlaceRemove(0), &mut files);
        assert_eq!(files.places.list.len(), 1);
        assert_eq!(
            b.side()
                .iter()
                .filter(|s| matches!(s, Side::Place(_)))
                .count(),
            1
        );
        // Sorting by a column header, again to reverse.
        b.set_sort(Sort::Name, &mut files);
        assert!(b.desc);
        assert_eq!(b.names(), ["Set", "B.wav", "A.wav"]);
        // The buttons.
        b.sel = Some(1);
        assert_eq!(b.load_selected(&mut files), Out::Load(m.join("B.wav")));
        assert_eq!(b.preview_or_stop(), Out::Preview(m.join("B.wav")));
        b.playing = true;
        assert_eq!(b.preview_or_stop(), Out::StopPreview);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn folder_mode_starts_at_the_last_folder() {
        let d = tmp("folder");
        let kits = d.join("Kits");
        std::fs::create_dir_all(kits.join("Kit A")).unwrap();
        std::fs::write(kits.join("Kit A/one.wav"), b"x").unwrap();
        let mut files = Files::memory(Vec::new());
        let t = Target {
            slot: 3,
            widget: None,
            title: "Make a kit from a folder".into(),
            exts: vec!["wav".into()],
            files: false,
            folders: true,
            library: None,
            link: None,
            key: "nirubeat.folder".into(),
            current: String::new(),
            start: Some(kits.clone()),
            own_last: None,
        };
        let mut b = browser(t.clone(), &mut files);
        assert_eq!(b.names(), ["Kit A"]);
        assert!(!b.side().contains(&Side::Library));
        b.nav(Nav::Down, false, &mut files);
        b.key(None, true, false, false, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.names(), ["one.wav"]);
        // Enter on a file only plays it; USE THIS FOLDER picks the folder.
        b.nav(Nav::Down, false, &mut files);
        assert!(matches!(
            b.key(None, true, false, false, false, &mut files),
            Out::Preview(_)
        ));
        let l = b.lay();
        let use_btn = b
            .bottom_buttons()
            .into_iter()
            .find(|x| x.0 == BHit::UseFolder)
            .unwrap()
            .1;
        assert!(use_btn.y >= l.rows.bottom());
        assert_eq!(
            b.mouse_down(use_btn.cx(), use_btn.cy(), 1, &mut files),
            Out::UseFolder(kits.join("Kit A"))
        );
        // The editor remembers the folder; the next browser starts there.
        files.store.set_last_folder(&t.key, &kits.join("Kit A"));
        let b = browser(t, &mut files);
        assert_eq!(b.dir(), Some(kits.join("Kit A")));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Going back up the tree: Left and Backspace go up with the folder
    /// we came from selected and in view, Right and Enter open, a crumb
    /// goes straight to its folder; an instance opens where it was even
    /// when another instance browsed elsewhere since.
    #[test]
    fn up_the_tree_by_keys_and_crumbs_and_each_instance_remembers() {
        let d = tmp("tree");
        let deep = d.join("NIRU Drum Samples/NIRU-DS-WINTER/RIDES/Wash20");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("RIDE_Wash20_v1_rr1.wav"), b"x").unwrap();
        for i in 0..40 {
            std::fs::create_dir_all(d.join(format!("NIRU Drum Samples/NIRU-DS-A{i:02}"))).unwrap();
        }
        let mut files = Files::memory(Vec::new());
        let mut t = target(&d, &deep);
        let mut b = browser(t.clone(), &mut files);
        assert_eq!(b.dir(), Some(deep.clone()));
        // Left: up, RIDES shows with Wash20 selected.
        b.nav(Nav::Left, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.dir(), Some(deep.parent().unwrap().to_path_buf()));
        assert_eq!(b.selected().unwrap().name, "Wash20");
        // Backspace: up again, the pack selected.
        b.key(None, false, false, true, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.selected().unwrap().name, "RIDES");
        // Up once more: NIRU-DS-WINTER selected after 40 others, and in
        // view.
        b.up(&mut files);
        b.settle(&mut files);
        assert_eq!(b.selected().unwrap().name, "NIRU-DS-WINTER");
        let s = b.sel.unwrap();
        assert!(s >= b.scroll && s < b.scroll + b.page(), "in view");
        // Right opens the selected folder, Enter too.
        b.nav(Nav::Right, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.names(), ["RIDES"]);
        b.nav(Nav::Down, false, &mut files);
        b.key(None, true, false, false, false, &mut files);
        b.settle(&mut files);
        assert_eq!(b.names(), ["Wash20"]);
        // The crumbs: the path's folders, each one a way back.
        let crumbs: Vec<PathBuf> = crumbs_of(&b.dir().unwrap(), &files.places.home)
            .into_iter()
            .map(|x| x.1)
            .collect();
        assert!(crumbs.contains(&d.join("NIRU Drum Samples")));
        assert!(crumbs.contains(&d.join("NIRU Drum Samples/NIRU-DS-WINTER")));
        // Each instance: its own folder wins over the shared last one.
        files.store.set_last_folder(&t.key, &d);
        t.own_last = Some(deep.clone());
        let b = browser(t.clone(), &mut files);
        assert_eq!(b.dir(), Some(deep.clone()));
        // A new instance (none of its own) starts at the shared one.
        t.own_last = None;
        let b = browser(t, &mut files);
        assert_eq!(b.dir(), Some(d.clone()));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn large_folders_scroll() {
        let d = tmp("large");
        for i in 0..3000 {
            std::fs::write(d.join(format!("Hit {i}.wav")), b"x").unwrap();
        }
        let mut files = Files::memory(Vec::new());
        let t0 = Instant::now();
        let mut b = browser(target(&d, &d), &mut files);
        assert_eq!(b.names().len(), 3000);
        assert!(t0.elapsed() < Duration::from_secs(5));
        // Natural order, a virtual list: Page Down moves a page.
        assert_eq!(b.names()[2], "Hit 2.wav");
        b.nav(Nav::Home, false, &mut files);
        b.nav(Nav::PageDown, false, &mut files);
        assert_eq!(b.sel, Some(b.page() - 1));
        b.nav(Nav::End, false, &mut files);
        assert_eq!(b.scroll, 3000 - b.page());
        b.wheel(1.0, b.lay().rows.cx(), b.lay().rows.cy());
        assert_eq!(b.scroll, 3000 - b.page() - 3);
        std::fs::remove_dir_all(&d).unwrap();
    }
}

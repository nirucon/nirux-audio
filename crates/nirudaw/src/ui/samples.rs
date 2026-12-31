//! The sample panel beside Record (B): the music folder, its
//! Drum-machines folder and NIRUSAMPLE's library. A click hears a file;
//! a drag onto an audio track imports it there, onto an instrument track
//! or the empty space below makes a NIRUSAMPLE track that plays it.
//! 1.7.0 kit: NEW KIT (the folder shown) or a right click on a folder
//! makes a NIRUDRUMS track with the folder's samples as its kit.
use super::view::*;
use super::widgets as w;
use crate::ipc::ToEngine;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::Rgb;
use std::path::{Path, PathBuf};

/// The panel's width.
pub const W: f32 = 270.0;
const ROW: f32 = 20.0;
const HEAD: f32 = 58.0;

#[derive(Clone, Debug, PartialEq)]
struct Ent {
    name: String,
    path: PathBuf,
    dir: bool,
}

pub struct Samples {
    pub open: bool,
    root: usize,
    dir: PathBuf,
    list: Vec<Ent>,
    listed: Option<PathBuf>,
    scroll: usize,
    hover: Option<usize>,
    sel: Option<usize>,
    /// A file being dragged out: (path, x, y).
    pub dragging: Option<(PathBuf, f32, f32)>,
    down: Option<(usize, f32, f32)>,
    // 1.16 browse
    /// The folder to select once the list is read (the one we came up
    /// out of).
    select_after: Option<PathBuf>,
    /// The path's crumbs as last drawn: (where, folder).
    crumbs: Vec<(R, PathBuf)>,
    /// Rows that fit (as last drawn).
    fit: usize,
    /// The last folders, kept for the next start (in memory in tests).
    store: niruaudio::filebrowse::Store,
}

/// The key the last folder of root tab `i` is kept under.
fn last_key(i: usize) -> String {
    format!("nirudaw.samples.{i}")
}

/// The browser's folder memory: on disk, in memory for tests (or when
/// NIRUDAW_MUSIC points elsewhere).
fn store() -> niruaudio::filebrowse::Store {
    if cfg!(test) || std::env::var_os("NIRUDAW_MUSIC").is_some() {
        niruaudio::filebrowse::Store::load(None)
    } else {
        niruaudio::filebrowse::Store::load(Some(&niruaudio::gui::theme::config_home()))
    }
}

#[cfg(test)]
thread_local! {
    /// A test's own music folder (each test runs on its thread).
    static TEST_MUSIC: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The music folder (NIRUDAW_MUSIC for tests).
fn music() -> PathBuf {
    #[cfg(test)]
    if let Some(d) = TEST_MUSIC.with(|m| m.borrow().clone()) {
        return d;
    }
    if let Some(d) = std::env::var_os("NIRUDAW_MUSIC") {
        return PathBuf::from(d);
    }
    niruaudio::filebrowse::home().join("Music")
}

fn roots() -> [(&'static str, PathBuf); 3] {
    [
        ("MUSIC", music()),
        ("DRUMS", music().join("Drum-machines")),
        (
            "LIBRARY",
            nirusample::library::library_dir().unwrap_or_else(|| music().join("NIRUX Samples")),
        ),
    ]
}

impl Default for Samples {
    fn default() -> Self {
        Self::new()
    }
}

impl Samples {
    pub fn new() -> Samples {
        Samples::with_store(store())
    }

    /// With this folder memory: the panel opens where it was last.
    fn with_store(store: niruaudio::filebrowse::Store) -> Samples {
        let mut s = Samples {
            open: false,
            root: 0,
            dir: music(),
            list: Vec::new(),
            listed: None,
            scroll: 0,
            hover: None,
            sel: None,
            dragging: None,
            down: None,
            select_after: None,
            crumbs: Vec::new(),
            fit: 20,
            store,
        };
        // 1.16 browse: where the panel was last time.
        if let Some(d) = s
            .store
            .last_folder("nirudaw.samples")
            .filter(|d| d.is_dir())
        {
            let rs = roots();
            if let Some(i) = (0..rs.len())
                .filter(|&i| d.starts_with(&rs[i].1))
                .max_by_key(|&i| rs[i].1.components().count())
            {
                s.root = i;
                s.dir = d;
            }
        }
        s
    }

    // 1.16 browse
    /// Show folder `d` (remembered for the tab and the next start).
    fn set_dir(&mut self, d: PathBuf) {
        self.store.set_last_folder(&last_key(self.root), &d);
        self.store.set_last_folder("nirudaw.samples", &d);
        self.dir = d;
        self.hover = None;
    }

    /// Whether the folder shown is below its tab's root (it can go up).
    fn can_up(&self) -> bool {
        let root = &roots()[self.root].1;
        self.dir != *root && self.dir.starts_with(root)
    }

    /// Up one folder, the folder we came out of selected and in view.
    pub fn up(&mut self) -> bool {
        if !self.can_up() {
            return false;
        }
        let Some(p) = self.dir.parent().map(Path::to_path_buf) else {
            return false;
        };
        let from = self.dir.clone();
        self.set_dir(p);
        self.select_after = Some(from);
        true
    }

    /// Go to `d` (a crumb): when it is above the folder shown, the
    /// folder on the way down is selected.
    fn go_to(&mut self, d: PathBuf) {
        let from = self.dir.clone();
        let child = from
            .strip_prefix(&d)
            .ok()
            .and_then(|r| r.components().next())
            .map(|c| d.join(c));
        self.set_dir(d);
        self.select_after = child;
    }

    /// The folder shown (tests and the e2e).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The selected row's name.
    pub fn selected_name(&self) -> Option<String> {
        self.sel
            .and_then(|i| self.rows().get(i).map(|e| e.name.clone()))
    }

    /// The panel and the rest of `r`.
    pub fn split(&self, r: R) -> (R, Option<R>) {
        if !self.open || r.w < 700.0 {
            return (r, None);
        }
        (
            R::new(r.x, r.y, r.w - W, r.h),
            Some(R::new(r.right() - W, r.y, W, r.h)),
        )
    }

    fn refresh(&mut self) {
        if self.listed.as_ref() == Some(&self.dir) {
            return;
        }
        self.list = list(&self.dir);
        self.listed = Some(self.dir.clone());
        self.scroll = 0;
        self.sel = None;
        // 1.16 browse: the folder we came up out of, selected and in view.
        if let Some(f) = self.select_after.take() {
            if let Some(i) = self
                .rows()
                .iter()
                .position(|e| e.path == f && e.name != "..")
            {
                self.sel = Some(i);
                let fit = self.fit.max(1);
                if i >= fit {
                    self.scroll = i + 1 - fit / 2 - 1;
                    self.scroll = self.scroll.min(i);
                }
            }
        }
    }

    fn rows(&self) -> Vec<Ent> {
        let mut v = Vec::new();
        let root = &roots()[self.root].1;
        if self.dir != *root && self.dir.starts_with(root) {
            if let Some(p) = self.dir.parent() {
                v.push(Ent {
                    name: "..".into(),
                    path: p.to_path_buf(),
                    dir: true,
                });
            }
        }
        v.extend(self.list.iter().cloned());
        v
    }

    fn list_r(r: R) -> R {
        R::new(r.x + 6.0, r.y + HEAD, r.w - 12.0, r.h - HEAD - 6.0)
    }

    // 1.7.0 kit
    /// NEW KIT: the folder shown as a NIRUDRUMS kit (when it has sounds).
    fn kit_r(r: R) -> R {
        R::new(r.right() - 74.0, r.y + 31.0, 68.0, 20.0)
    }

    fn has_sounds(&self) -> bool {
        self.list.iter().any(|e| !e.dir)
    }

    fn tabs(r: R) -> [R; 3] {
        let bw = (r.w - 24.0) / 3.0;
        [0, 1, 2].map(|i| R::new(r.x + 6.0 + i as f32 * (bw + 6.0), r.y + 6.0, bw, 20.0))
    }

    pub fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        self.refresh();
        let pal = ctx.pal;
        c.rect(r, pal.chassis_lo, 1.0);
        c.rect(R::new(r.x, r.y, 1.0, r.h), Rgb::BLACK, 0.6);
        for (i, tr) in Self::tabs(r).iter().enumerate() {
            w::button(c, *tr, pal, roots()[i].0, false, self.root == i);
        }
        let kit = self.has_sounds();
        if kit {
            w::button(c, Self::kit_r(r), pal, "NEW KIT", false, false);
        }
        // 1.16 browse: the path as crumbs, each a way back up.
        self.draw_crumbs(
            c,
            R::new(
                r.x + 8.0,
                r.y + 32.0,
                r.w - 16.0 - if kit { 76.0 } else { 0.0 },
                18.0,
            ),
            ctx,
        );
        let lr = Self::list_r(r);
        c.rrect(lr, 3.0, pal.inset, 1.0);
        let rows = self.rows();
        let fit = (lr.h / ROW).floor() as usize;
        self.fit = fit.max(1);
        if rows.is_empty() {
            w::text_in(
                c,
                R::new(lr.x + 8.0, lr.y + 6.0, lr.w - 16.0, 18.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.label,
                1.0,
                if self.dir.exists() {
                    "No sounds here."
                } else {
                    "This folder is not there yet."
                },
            );
        }
        for (k, e) in rows.iter().skip(self.scroll).take(fit).enumerate() {
            let i = k + self.scroll;
            let ir = R::new(lr.x + 2.0, lr.y + 2.0 + k as f32 * ROW, lr.w - 4.0, ROW);
            if self.sel == Some(i) {
                c.rrect(ir, 3.0, pal.accent, 0.3);
            } else if self.hover == Some(i) {
                c.rrect(ir, 3.0, pal.accent, 0.12);
            }
            if e.dir {
                // A folder: a tab and a body.
                let (fx, fy) = (ir.x + 4.0, ir.y + 7.0);
                c.rrect(R::new(fx, fy - 2.0, 5.0, 3.0), 1.0, pal.accent, 0.9);
                c.rrect(R::new(fx, fy, 11.0, 8.0), 1.5, pal.accent, 0.9);
            } else {
                // A sound: a little waveform.
                for (k, h) in [3.0f32, 7.0, 10.0, 6.0, 8.0, 4.0, 2.0].iter().enumerate() {
                    let x = ir.x + 4.0 + k as f32 * 1.7;
                    c.rect(R::new(x, ir.cy() - h * 0.5, 1.0, *h), pal.label, 0.9);
                }
            }
            w::text_in(
                c,
                R::new(ir.x + 18.0, ir.y, ir.w - 22.0, ir.h),
                Face::Sans,
                9.5,
                Align::Left,
                if e.dir {
                    pal.text
                } else {
                    pal.text.mix(pal.label, 0.2)
                },
                1.0,
                &e.name,
            );
        }
        if rows.len() > fit && fit > 0 {
            let h = lr.h * fit as f32 / rows.len() as f32;
            let y = lr.y + (lr.h - h) * self.scroll as f32 / (rows.len() - fit) as f32;
            c.rrect(R::new(lr.right() - 4.0, y, 3.0, h), 1.5, pal.label, 0.6);
        }
    }

    // 1.16 browse
    /// The crumbs of the folder shown: the tab's name, then each folder
    /// below it; the first ones go when the rest does not fit.
    fn crumb_list(&self) -> Vec<(String, PathBuf)> {
        let (name, root) = roots()[self.root].clone();
        let mut v = vec![(name.to_string(), root.clone())];
        if let Ok(rest) = self.dir.strip_prefix(&root) {
            let mut p = root;
            for comp in rest.components() {
                p.push(comp);
                v.push((comp.as_os_str().to_string_lossy().into_owned(), p.clone()));
            }
        }
        v
    }

    fn draw_crumbs(&mut self, c: &mut Canvas, at: R, ctx: &Ctx) {
        let pal = ctx.pal;
        self.crumbs.clear();
        let list = self.crumb_list();
        let sep = " > ";
        let sw = c.text_width(Face::Sans, 9.0, sep, 0.0);
        let mut widths: Vec<f32> = list
            .iter()
            .map(|(n, _)| c.text_width(Face::Sans, 9.0, n, 0.0).min(at.w * 0.5))
            .collect();
        let n = list.len();
        let sum = |w: &[f32], from: usize| -> f32 {
            w[0] + w[from..].iter().map(|x| x + sw).sum::<f32>()
                + if from > 1 { c_dots() + sw } else { 0.0 }
        };
        // Too long: the folders between the tab and the one shown get
        // narrower (cut with ".."), then the first ones go ("..").
        if n > 2 && sum(&widths, 1) > at.w {
            let room = at.w - widths[0] - widths[n - 1] - sw * (n - 1) as f32;
            let each = (room / (n - 2) as f32).max(30.0);
            for w in &mut widths[1..n - 1] {
                *w = w.min(each);
            }
        }
        let mut from = 1;
        while from + 1 < n && sum(&widths, from) > at.w {
            from += 1;
        }
        let mut x = at.x;
        let last = list.len() - 1;
        let put = |c: &mut Canvas, k: usize, crumbs: &mut Vec<(R, PathBuf)>, x: &mut f32| {
            let (n, p) = &list[k];
            let wd = widths[k];
            let rr = R::new(*x - 2.0, at.y, wd + 4.0, at.h);
            let here = k == last;
            let shown = fit_to(c, n, wd);
            c.text(
                Face::Sans,
                9.0,
                *x,
                at.y + 4.0,
                Align::Left,
                if here { pal.text } else { pal.label },
                1.0,
                &shown,
            );
            if !here {
                crumbs.push((rr, p.clone()));
            }
            *x += wd;
        };
        put(c, 0, &mut self.crumbs, &mut x);
        if from > 1 {
            c.text(
                Face::Sans,
                9.0,
                x,
                at.y + 4.0,
                Align::Left,
                pal.label,
                1.0,
                sep,
            );
            x += sw;
            c.text(
                Face::Sans,
                9.0,
                x,
                at.y + 4.0,
                Align::Left,
                pal.label,
                1.0,
                "..",
            );
            x += c_dots();
        }
        for k in from..list.len() {
            c.text(
                Face::Sans,
                9.0,
                x,
                at.y + 4.0,
                Align::Left,
                pal.label,
                0.7,
                sep,
            );
            x += sw;
            put(c, k, &mut self.crumbs, &mut x);
        }
    }

    /// The crumbs' places as last drawn (tests and the e2e).
    pub fn crumb_rects(&self) -> Vec<(R, PathBuf)> {
        self.crumbs.clone()
    }

    /// The ghost of a dragged file (drawn over the view).
    pub fn draw_ghost(&self, c: &mut Canvas, ctx: &Ctx, hint: &str) {
        let Some((p, x, y)) = &self.dragging else {
            return;
        };
        let pal = ctx.pal;
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let text = format!("{name}   {hint}");
        let tw = c.text_width(Face::Sans, 10.0, &text, 0.0) + 16.0;
        let gr = R::new(x + 12.0, y + 8.0, tw, 22.0);
        super::widgets::on_top(gr.grow(2.0));
        c.rrect(gr.grow(1.0), 4.0, Rgb::BLACK, 0.5);
        c.rrect(gr, 4.0, pal.chassis_hi, 0.95);
        c.rrect_stroke(gr, 4.0, pal.accent, 0.9, 1.0);
        c.text(
            Face::Sans,
            10.0,
            gr.x + 8.0,
            gr.y + 5.0,
            Align::Left,
            pal.text,
            1.0,
            &text,
        );
    }

    /// A mouse event in the panel `r`. A drag that leaves the panel stays
    /// with it (`dragging`); the view drops it.
    pub fn mouse(&mut self, m: &Mouse, r: R, out: &mut Vec<Action>) -> bool {
        let lr = Self::list_r(r);
        let at = |y: f32, s: &Samples| -> Option<usize> {
            if y < lr.y + 2.0 {
                return None;
            }
            let k = ((y - lr.y - 2.0) / ROW).floor() as usize + s.scroll;
            (k < s.rows().len()).then_some(k)
        };
        match m.ev {
            // 1.11.0 nav: whole wheel clicks come instead (ui/smooth.rs).
            MouseEv::Smooth { .. } => false,
            MouseEv::Down { button, .. } => {
                for (i, tr) in Self::tabs(r).iter().enumerate() {
                    if tr.contains(m.x, m.y) {
                        // 1.16 browse: each tab opens where it was.
                        self.root = i;
                        let root = roots()[i].1.clone();
                        let d = self
                            .store
                            .last_folder(&last_key(i))
                            .filter(|d| d.is_dir() && d.starts_with(&root))
                            .unwrap_or(root);
                        self.set_dir(d);
                        out.push(Action::Redraw);
                        return true;
                    }
                }
                if button == 1 {
                    if let Some((_, p)) =
                        self.crumbs.iter().find(|c| c.0.contains(m.x, m.y)).cloned()
                    {
                        self.go_to(p);
                        out.push(Action::Redraw);
                        return true;
                    }
                }
                // 1.7.0 kit: NEW KIT for the folder shown, a right click
                // for a folder in the list.
                if button == 1 && self.has_sounds() && Self::kit_r(r).contains(m.x, m.y) {
                    self.kit(self.dir.clone(), out);
                    return true;
                }
                if button == 3 && lr.contains(m.x, m.y) {
                    if let Some(e) = at(m.y, self).map(|i| self.rows()[i].clone()) {
                        if e.dir && e.name != ".." {
                            self.kit(e.path, out);
                        }
                    }
                    return true;
                }
                if !lr.contains(m.x, m.y) || button != 1 {
                    return r.contains(m.x, m.y);
                }
                let Some(i) = at(m.y, self) else {
                    return true;
                };
                let e = self.rows()[i].clone();
                if e.dir && e.name == ".." {
                    self.up();
                } else if e.dir {
                    self.set_dir(e.path);
                } else {
                    self.sel = Some(i);
                    self.down = Some((i, m.x, m.y));
                    out.push(Action::Send(ToEngine::Audition {
                        path: Some(e.path.clone()),
                    }));
                    out.push(Action::Say(format!(
                        "{}: drag it onto a track or below them",
                        e.name
                    )));
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Drag => {
                if let Some((i, x0, y0)) = self.down {
                    if self.dragging.is_some() || (m.x - x0).abs() + (m.y - y0).abs() > 6.0 {
                        if let Some(e) = self.rows().get(i) {
                            self.dragging = Some((e.path.clone(), m.x, m.y));
                            out.push(Action::Redraw);
                        }
                    }
                    return true;
                }
                false
            }
            MouseEv::Up { .. } => {
                self.down = None;
                false
            }
            MouseEv::Wheel { dy, .. } => {
                let n = self.rows().len();
                let fit = (lr.h / ROW).floor() as usize;
                let s = self.scroll as i64 - (dy * 3.0) as i64;
                self.scroll = s.clamp(0, n.saturating_sub(fit) as i64) as usize;
                out.push(Action::Redraw);
                true
            }
            MouseEv::Move => {
                let h = if lr.contains(m.x, m.y) {
                    at(m.y, self)
                } else {
                    None
                };
                if h != self.hover {
                    self.hover = h;
                    out.push(Action::Redraw);
                }
                false
            }
            MouseEv::Leave => false,
        }
    }

    // 1.7.0 kit
    /// NEW KIT FROM FOLDER for `dir`.
    fn kit(&self, dir: PathBuf, out: &mut Vec<Action>) {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        out.push(Action::Send(ToEngine::KitFromFolder {
            path: dir,
            index: None,
        }));
        out.push(Action::Say(format!("A NIRUDRUMS kit from {name} ...")));
        out.push(Action::Redraw);
    }

    /// Up and Down move through the files (each one heard), Enter or
    /// Right opens a folder, Backspace or Left goes up (the folder we came
    /// out of selected), Escape stops hearing.
    pub fn key(&mut self, k: &KeyEvent, out: &mut Vec<Action>) -> bool {
        let rows = self.rows();
        match k.key {
            Some(Key::Up) | Some(Key::Down) if !rows.is_empty() => {
                let cur = self.sel.unwrap_or(0) as i64;
                let n = if k.key == Some(Key::Up) {
                    cur - 1
                } else {
                    cur + 1
                };
                let n = n.clamp(0, rows.len() as i64 - 1) as usize;
                self.sel = Some(n);
                if n < self.scroll {
                    self.scroll = n;
                } else if n >= self.scroll + 20 {
                    self.scroll = n + 1 - 20;
                }
                if !rows[n].dir {
                    out.push(Action::Send(ToEngine::Audition {
                        path: Some(rows[n].path.clone()),
                    }));
                }
                out.push(Action::Redraw);
                true
            }
            Some(Key::Enter) | Some(Key::Right) => {
                if let Some(e) = self.sel.and_then(|i| rows.get(i)).cloned() {
                    if e.dir && e.name == ".." {
                        self.up();
                    } else if e.dir {
                        self.set_dir(e.path);
                    }
                    out.push(Action::Redraw);
                }
                true
            }
            Some(Key::Backspace) | Some(Key::Left) => {
                if self.up() {
                    out.push(Action::Redraw);
                }
                true
            }
            Some(Key::Escape) => {
                out.push(Action::Send(ToEngine::Audition { path: None }));
                true
            }
            _ => false,
        }
    }
}

/// The width of "..".
fn c_dots() -> f32 {
    10.0
}

/// `text` cut to `w` (".." at the end).
fn fit_to(c: &mut Canvas, text: &str, w: f32) -> String {
    if c.text_width(Face::Sans, 9.0, text, 0.0) <= w + 0.5 {
        return text.to_string();
    }
    let mut t: String = text.to_string();
    while !t.is_empty() && c.text_width(Face::Sans, 9.0, &format!("{t}.."), 0.0) > w {
        t.pop();
    }
    format!("{t}..")
}

/// A folder's sub-folders and sounds, folders first, by name.
fn list(dir: &Path) -> Vec<Ent> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<Ent> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                return None;
            }
            let path = e.path();
            let dir = path.is_dir();
            (dir || niruaudio::audiofile::is_audio(&path)).then_some(Ent { name, path, dir })
        })
        .collect();
    v.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    v.truncate(2000);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_lists_folders_first_and_only_sounds() {
        let d = std::env::temp_dir().join(format!("nirudaw-samples-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Kits")).unwrap();
        std::fs::write(d.join("b kick.wav"), b"x").unwrap();
        std::fs::write(d.join("A snare.flac"), b"x").unwrap();
        std::fs::write(d.join("notes.txt"), b"x").unwrap();
        std::fs::write(d.join(".hidden.wav"), b"x").unwrap();
        let l = list(&d);
        let names: Vec<&str> = l.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Kits", "A snare.flac", "b kick.wav"]);
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.7.0 kit
    /// NEW KIT for the folder shown, a right click on a folder for that
    /// one; a picture with `NIRUDAW_SHOTS=<dir>`.
    #[test]
    fn new_kit_sends_the_folder_and_a_right_click_a_sub_folder() {
        use crate::ipc::Status;
        use crate::model::Project;
        use niruaudio::gui::canvas::Fonts;
        use niruaudio::gui::theme::{builtin, Palette};
        let d = std::env::temp_dir().join(format!("nirudaw-samples-kit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Toms")).unwrap();
        for f in ["Kick.wav", "Snare.wav", "HiHat Closed.wav"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        let mut s = Samples::new();
        s.open = true;
        s.root = 1;
        s.dir = d.clone();
        let r = R::new(1096.0, 41.0, W, 600.0);
        let p = Project::new("K");
        let tm = crate::tempo::TempoMap::new(&p.time, p.sample_rate);
        let st = Status::default();
        let pal = Palette::from_theme(&builtin("niru-noir").expect("noir").theme());
        let ui = UiState::default();
        let rec = Default::default();
        let setlist = Default::default();
        let ctx = Ctx {
            project: &p,
            dir: &d,
            tm: &tm,
            status: &st,
            pal: &pal,
            ui: &ui,
            version: 1,
            rec: &rec,
            editors: &[],
            setlist: &setlist,
        };
        let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
        let mut fonts = Fonts::new();
        {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, 1366.0, 700.0), pal.chassis, 1.0);
            s.draw(&mut c, r, &ctx);
        }
        if let Some(out) = std::env::var_os("NIRUDAW_SHOTS") {
            let out = PathBuf::from(out);
            std::fs::create_dir_all(&out).unwrap();
            pm.save_png(out.join("kit-sample-panel.png")).unwrap();
        }
        let click = |s: &mut Samples, x: f32, y: f32, button: u8| {
            let mut out = Vec::new();
            s.mouse(
                &Mouse {
                    ev: MouseEv::Down {
                        button,
                        double: false,
                    },
                    x,
                    y,
                    mods: Default::default(),
                },
                r,
                &mut out,
            );
            out
        };
        let kit = |out: &[Action]| {
            out.iter().find_map(|a| match a {
                Action::Send(ToEngine::KitFromFolder { path, index: None }) => Some(path.clone()),
                _ => None,
            })
        };
        let k = Samples::kit_r(r);
        assert_eq!(kit(&click(&mut s, k.cx(), k.cy(), 1)), Some(d.clone()));
        // The first row is the folder Toms: a right click on it.
        let lr = Samples::list_r(r);
        let y = lr.y + 2.0 + ROW * 0.5;
        assert_eq!(kit(&click(&mut s, lr.cx(), y, 3)), Some(d.join("Toms")));
        // A folder without sounds has no NEW KIT.
        s.dir = d.join("Toms");
        s.refresh();
        assert!(!s.has_sounds());
        assert_eq!(kit(&click(&mut s, k.cx(), k.cy(), 1)), None);
        let _ = std::fs::remove_dir_all(d);
    }

    // 1.16 browse
    /// Back up the tree: Backspace or Left goes up with the folder we came
    /// out of selected and in view, Right or Enter opens, a crumb goes
    /// straight back, and the panel opens again where it was; a picture
    /// with `NIRUDAW_SHOTS=<dir>`.
    #[test]
    fn the_panel_goes_up_the_tree_and_remembers_where_it_was() {
        use crate::ipc::Status;
        use crate::model::Project;
        use niruaudio::gui::canvas::Fonts;
        use niruaudio::gui::theme::{builtin, Palette};
        let m = std::env::temp_dir().join(format!("nirudaw-samples-up-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&m);
        TEST_MUSIC.with(|t| *t.borrow_mut() = Some(m.clone()));
        let packs = m.join("Drum-machines/NIRU Drum Samples");
        let rides = packs.join("NIRU-DS-WINTER/RIDES");
        std::fs::create_dir_all(rides.join("Wash20")).unwrap();
        std::fs::write(rides.join("Wash20/RIDE_Wash20_v1_rr1.wav"), b"x").unwrap();
        std::fs::write(rides.join("MIDI.csv"), b"MIDI,Ride").unwrap();
        for i in 0..40 {
            std::fs::create_dir_all(packs.join(format!("NIRU-DS-A{i:02}"))).unwrap();
        }
        let key = |s: &mut Samples, k: Key| {
            let mut out = Vec::new();
            s.key(
                &KeyEvent {
                    key: Some(k),
                    ..Default::default()
                },
                &mut out,
            );
            s.refresh();
        };
        let mut s = Samples::new();
        s.open = true;
        s.root = 1;
        s.set_dir(rides.join("Wash20"));
        s.refresh();
        // Left: up to RIDES, Wash20 selected.
        key(&mut s, Key::Left);
        assert_eq!(s.dir(), rides.as_path());
        assert_eq!(s.selected_name().as_deref(), Some("Wash20"));
        // Backspace: the pack, RIDES selected.
        key(&mut s, Key::Backspace);
        assert_eq!(s.selected_name().as_deref(), Some("RIDES"));
        // Up again: NIRU-DS-WINTER after 40 others, selected and in view.
        key(&mut s, Key::Backspace);
        assert_eq!(s.dir(), packs.as_path());
        assert_eq!(s.selected_name().as_deref(), Some("NIRU-DS-WINTER"));
        let sel = s.sel.unwrap();
        assert!(
            sel >= s.scroll && sel < s.scroll + s.fit,
            "{sel} {}",
            s.scroll
        );
        // Right opens it, Enter opens RIDES (the ".." row first).
        key(&mut s, Key::Right);
        assert_eq!(s.dir(), packs.join("NIRU-DS-WINTER").as_path());
        key(&mut s, Key::Down);
        key(&mut s, Key::Enter);
        assert_eq!(s.dir(), rides.as_path());
        key(&mut s, Key::Down);
        key(&mut s, Key::Enter);
        assert_eq!(s.dir(), rides.join("Wash20").as_path());
        // The crumbs, as drawn: DRUMS > NIRU Drum Samples > ... > Wash20.
        let r = R::new(1096.0, 41.0, W, 600.0);
        let p = Project::new("K");
        let tm = crate::tempo::TempoMap::new(&p.time, p.sample_rate);
        let st = Status::default();
        let pal = Palette::from_theme(&builtin("niru-noir").expect("noir").theme());
        let ui = UiState::default();
        let rec = Default::default();
        let setlist = Default::default();
        let ctx = Ctx {
            project: &p,
            dir: &m,
            tm: &tm,
            status: &st,
            pal: &pal,
            ui: &ui,
            version: 1,
            rec: &rec,
            editors: &[],
            setlist: &setlist,
        };
        let mut pm = tiny_skia::Pixmap::new(1366, 700).unwrap();
        let mut fonts = Fonts::new();
        {
            let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
            c.rect(R::new(0.0, 0.0, 1366.0, 700.0), pal.chassis, 1.0);
            s.draw(&mut c, r, &ctx);
        }
        if let Some(out) = std::env::var_os("NIRUDAW_SHOTS") {
            let out = PathBuf::from(out);
            std::fs::create_dir_all(&out).unwrap();
            pm.save_png(out.join("sample-panel-crumbs.png")).unwrap();
        }
        let crumbs = s.crumb_rects();
        let to = |p: &Path| crumbs.iter().find(|c| c.1 == p).map(|c| c.0);
        let at = to(&packs).expect("a crumb for NIRU Drum Samples");
        assert!(at.y >= r.y && at.right() <= r.right(), "{at:?}");
        assert!(to(&rides).is_some(), "{crumbs:?}");
        // A click on NIRU Drum Samples: there, the pack on the way selected.
        let mut out = Vec::new();
        s.mouse(
            &Mouse {
                ev: MouseEv::Down {
                    button: 1,
                    double: false,
                },
                x: at.cx(),
                y: at.cy(),
                mods: Default::default(),
            },
            r,
            &mut out,
        );
        s.refresh();
        assert_eq!(s.dir(), packs.as_path());
        assert_eq!(s.selected_name().as_deref(), Some("NIRU-DS-WINTER"));
        // The tab (and the next panel) opens where it was.
        s.set_dir(rides.clone());
        let mut n = Samples::with_store(std::mem::replace(
            &mut s.store,
            niruaudio::filebrowse::Store::load(None),
        ));
        assert_eq!((n.root, n.dir()), (1, rides.as_path()));
        let d = n.store.last_folder(&last_key(1));
        assert_eq!(d.as_deref(), Some(rides.as_path()));
        let _ = std::fs::remove_dir_all(&m);
    }
}

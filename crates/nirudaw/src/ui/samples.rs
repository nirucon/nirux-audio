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
}

/// The music folder (NIRUDAW_MUSIC for tests).
fn music() -> PathBuf {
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
        Samples {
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
        }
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
        let rel = self
            .dir
            .strip_prefix(&roots()[self.root].1)
            .ok()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let kit = self.has_sounds();
        if kit {
            w::button(c, Self::kit_r(r), pal, "NEW KIT", false, false);
        }
        w::text_in(
            c,
            R::new(
                r.x + 8.0,
                r.y + 32.0,
                r.w - 16.0 - if kit { 76.0 } else { 0.0 },
                18.0,
            ),
            Face::Sans,
            9.0,
            Align::Left,
            pal.label,
            1.0,
            &format!("{} / {}", roots()[self.root].0, rel),
        );
        let lr = Self::list_r(r);
        c.rrect(lr, 3.0, pal.inset, 1.0);
        let rows = self.rows();
        let fit = (lr.h / ROW).floor() as usize;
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
                        self.root = i;
                        self.dir = roots()[i].1.clone();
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
                if e.dir {
                    self.dir = e.path;
                    self.hover = None;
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

    /// Up and Down move through the files (each one heard), Enter opens
    /// a folder, Backspace goes up, Escape stops hearing.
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
            Some(Key::Enter) => {
                if let Some(e) = self.sel.and_then(|i| rows.get(i)) {
                    if e.dir {
                        self.dir = e.path.clone();
                        out.push(Action::Redraw);
                    }
                }
                true
            }
            Some(Key::Backspace) => {
                if let Some(e) = rows.first().filter(|e| e.name == "..") {
                    self.dir = e.path.clone();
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
}

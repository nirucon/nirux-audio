//! 1.11.0 proj: the PROJECT panel's project templates: SAVE AS TEMPLATE
//! (a name, WITH PARTS for the parts, songs and markers) and YOUR
//! TEMPLATES under NEW PROJECT (a click makes a project from one, with
//! RENAME and DELETE beside it; DELETE asks once more). The list is read
//! from `projtemplates::dir()` when the folder changes.
use super::*;
use crate::projtemplates;

/// A control of the template rows.
#[derive(Clone, Debug, PartialEq)]
pub enum PHit {
    Save,
    Parts,
    /// A new project from template k.
    New(usize),
    Rename(usize),
    RenameOk,
    Delete(usize),
    /// DELETE asked again: yes.
    DeleteOk(usize),
    /// The list moved (more than fit).
    Scroll(i32),
}

/// Template rows shown at most (UP and DOWN show the others).
const ROWS: usize = 4;
const RH: f32 = 24.0;

pub struct PtplUi {
    pub(super) name: TextEdit,
    pub(super) rename: TextEdit,
    /// WITH PARTS (the parts, songs and markers come along).
    pub(super) parts: bool,
    list: Vec<projtemplates::Info>,
    /// The folder's time when the list was read.
    stamp: Option<std::time::SystemTime>,
    read: bool,
    /// The template being renamed / asked about deleting (by name).
    renaming: Option<String>,
    deleting: Option<String>,
    pub(super) top: usize,
}

impl Default for PtplUi {
    fn default() -> Self {
        PtplUi {
            name: TextEdit::new("").with_max_len(60),
            rename: TextEdit::new("").with_max_len(60),
            parts: false,
            list: Vec::new(),
            stamp: None,
            read: false,
            renaming: None,
            deleting: None,
            top: 0,
        }
    }
}

thread_local! {
    static SAVE_NEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// SAVE PROJECT AS TEMPLATE... from a menu: the PROJECT panel opens with
/// the template's name field in focus (`PanelKind::Project`).
pub fn save_template_next() {
    SAVE_NEXT.with(|c| c.set(true));
}

impl PtplUi {
    /// The list again when the folder changed (or never read).
    pub fn refresh(&mut self) {
        let stamp = std::fs::metadata(projtemplates::dir())
            .and_then(|m| m.modified())
            .ok();
        if self.read && stamp == self.stamp {
            return;
        }
        self.read = true;
        self.stamp = stamp;
        self.list = projtemplates::list();
        self.top = self.top.min(self.list.len().saturating_sub(ROWS));
    }

    /// Tests and pictures: this list, never read from disk.
    #[cfg(test)]
    pub(super) fn set_list(&mut self, list: Vec<projtemplates::Info>) {
        self.list = list;
        self.read = true;
        self.stamp = std::fs::metadata(projtemplates::dir())
            .and_then(|m| m.modified())
            .ok();
    }

    /// Read again at the next draw (after a save the engine made).
    pub fn stale(&mut self) {
        self.read = false;
    }
}

impl Panels {
    /// SAVE AS TEMPLATE: the name, WITH PARTS and the button. Returns
    /// the y below it.
    pub(super) fn draw_tpl_save(&mut self, c: &mut Canvas, b: R, y: f32, pal: &Palette) -> f32 {
        if SAVE_NEXT.with(|c| c.replace(false)) {
            self.focus = Some(Field::TplName);
        }
        let bw = 150.0;
        let pw = 96.0;
        self.field(
            c,
            R::new(b.x, y, b.w - bw - pw - 12.0, 24.0),
            pal,
            Field::TplName,
        );
        if self.ptpl.name.is_empty() && self.focus != Some(Field::TplName) {
            c.text(
                Face::Sans,
                9.5,
                b.x + 6.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "a template's name ...",
            );
        }
        let pr = R::new(b.right() - bw - pw - 6.0, y, pw, 24.0);
        w::toggle(c, pr, pal, "WITH PARTS", self.ptpl.parts, pal.accent);
        self.hit(pr, Hit::Ptpl(PHit::Parts));
        self.btn(
            c,
            R::new(b.right() - bw, y, bw, 24.0),
            pal,
            "SAVE AS TEMPLATE",
            false,
            Hit::Ptpl(PHit::Save),
        );
        y + 28.0
    }

    /// YOUR TEMPLATES under NEW PROJECT. Returns the y below it.
    pub(super) fn draw_tpl_list(&mut self, c: &mut Canvas, b: R, mut y: f32, pal: &Palette) -> f32 {
        self.ptpl.refresh();
        Self::section(c, b.x, y, pal, "Your templates");
        y += 14.0;
        if self.ptpl.list.is_empty() {
            c.text(
                Face::Sans,
                8.5,
                b.x,
                y,
                Align::Left,
                pal.label,
                1.0,
                "None yet: SAVE AS TEMPLATE keeps this project's tracks, sounds and routing, no music.",
            );
            return y + 20.0;
        }
        let n = self.ptpl.list.len();
        let top = self.ptpl.top.min(n.saturating_sub(ROWS));
        for k in top..(top + ROWS).min(n) {
            let info = self.ptpl.list[k].clone();
            let rr = R::new(b.x, y, b.w, RH - 2.0);
            if self.ptpl.renaming.as_deref() == Some(info.name.as_str()) {
                self.field(
                    c,
                    R::new(rr.x, rr.y, rr.w - 70.0, rr.h),
                    pal,
                    Field::TplRename,
                );
                self.btn(
                    c,
                    R::new(rr.right() - 64.0, rr.y, 64.0, rr.h),
                    pal,
                    "OK",
                    true,
                    Hit::Ptpl(PHit::RenameOk),
                );
                y += RH;
                continue;
            }
            let del_w = 64.0;
            let ren_w = 64.0;
            let main = R::new(rr.x, rr.y, rr.w - del_w - ren_w - 8.0, rr.h);
            w::button(c, main, pal, "", false, false);
            self.hit(main, Hit::Ptpl(PHit::New(k)));
            w::text_in(
                c,
                R::new(
                    main.x + 8.0,
                    main.y + 4.0,
                    150.0f32.min(main.w * 0.45),
                    14.0,
                ),
                Face::Sans,
                10.5,
                Align::Left,
                pal.text,
                1.0,
                &info.name,
            );
            let dx = main.x + 8.0 + 150.0f32.min(main.w * 0.45) + 8.0;
            w::text_in(
                c,
                R::new(dx, main.y + 5.0, (main.right() - dx - 6.0).max(0.0), 13.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &info.desc,
            );
            self.btn(
                c,
                R::new(rr.right() - del_w - ren_w - 4.0, rr.y, ren_w, rr.h),
                pal,
                "RENAME",
                false,
                Hit::Ptpl(PHit::Rename(k)),
            );
            let asking = self.ptpl.deleting.as_deref() == Some(info.name.as_str());
            self.btn(
                c,
                R::new(rr.right() - del_w, rr.y, del_w, rr.h),
                pal,
                if asking { "SURE?" } else { "DELETE" },
                asking,
                Hit::Ptpl(if asking {
                    PHit::DeleteOk(k)
                } else {
                    PHit::Delete(k)
                }),
            );
            y += RH;
        }
        if n > ROWS {
            c.text(
                Face::Sans,
                8.0,
                b.right() - 96.0,
                y + 3.0,
                Align::Right,
                pal.label,
                1.0,
                &format!("{}-{} of {n}", top + 1, (top + ROWS).min(n)),
            );
            self.btn(
                c,
                R::new(b.right() - 90.0, y, 42.0, 18.0),
                pal,
                "UP",
                false,
                Hit::Ptpl(PHit::Scroll(-1)),
            );
            self.btn(
                c,
                R::new(b.right() - 44.0, y, 44.0, 18.0),
                pal,
                "DOWN",
                false,
                Hit::Ptpl(PHit::Scroll(1)),
            );
            y += 22.0;
        }
        y + 6.0
    }

    pub(super) fn ptpl_hit(&mut self, h: PHit, out: &mut Vec<PanelOut>) {
        let name_of = |s: &Self, k: usize| s.ptpl.list.get(k).map(|i| i.name.clone());
        if !matches!(h, PHit::DeleteOk(_)) {
            self.ptpl.deleting = None;
        }
        match h {
            PHit::Scroll(d) => {
                let n = self.ptpl.list.len();
                let top = self.ptpl.top as i32 + d;
                self.ptpl.top = top.clamp(0, n.saturating_sub(ROWS) as i32) as usize;
            }
            PHit::Parts => self.ptpl.parts = !self.ptpl.parts,
            PHit::Save => {
                let name = self.ptpl.name.text().trim().to_string();
                if name.is_empty() {
                    self.focus = Some(Field::TplName);
                    out.push(PanelOut::Say("type the template's name".into(), false));
                    return;
                }
                out.push(PanelOut::Send(ToEngine::SaveProjectTemplate {
                    name,
                    parts: self.ptpl.parts,
                }));
                self.ptpl.name.set_text("");
                self.focus = None;
                self.ptpl.stale();
            }
            PHit::New(k) => {
                let Some(t) = name_of(self, k) else { return };
                let mut name = self.new_name.text().trim().to_string();
                if name.is_empty() {
                    name = dated(&t);
                }
                out.push(PanelOut::Send(ToEngine::NewFromTemplate {
                    name,
                    template: t,
                }));
                self.new_name.set_text("");
                self.close();
            }
            PHit::Rename(k) => {
                let Some(t) = name_of(self, k) else { return };
                self.ptpl.rename.set_text(&t);
                self.ptpl.renaming = Some(t);
                self.focus = Some(Field::TplRename);
            }
            PHit::RenameOk => {
                let Some(from) = self.ptpl.renaming.take() else {
                    return;
                };
                let to = self.ptpl.rename.text().trim().to_string();
                self.focus = None;
                if to.is_empty() || to == from {
                    return;
                }
                match projtemplates::rename(&from, &to) {
                    Ok(()) => out.push(PanelOut::Say(
                        format!("Project template {from} is {to} now"),
                        false,
                    )),
                    Err(e) => out.push(PanelOut::Say(e, true)),
                }
                self.ptpl.stale();
            }
            PHit::Delete(k) => {
                if let Some(t) = name_of(self, k) {
                    out.push(PanelOut::Say(
                        format!(
                            "Delete project template {t}? Click SURE? (projects made from it stay)"
                        ),
                        false,
                    ));
                    self.ptpl.deleting = Some(t);
                }
            }
            PHit::DeleteOk(k) => {
                let Some(t) = name_of(self, k).filter(|t| self.ptpl.deleting.as_ref() == Some(t))
                else {
                    return;
                };
                self.ptpl.deleting = None;
                match projtemplates::delete(&t) {
                    Ok(()) => out.push(PanelOut::Say(
                        format!("Project template {t} deleted"),
                        false,
                    )),
                    Err(e) => out.push(PanelOut::Say(e, true)),
                }
                self.ptpl.stale();
            }
        }
    }
}

/// "NAME 2026-12-28 1405": a new project's name from a template.
fn dated(template: &str) -> String {
    let d = default_name(Template::Empty);
    format!("{template}{}", d.strip_prefix("Song").unwrap_or(&d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::edit_tests::{demo, tmpdir};
    use niruaudio::gui::canvas::Fonts;

    fn info(name: &str, desc: &str) -> projtemplates::Info {
        projtemplates::Info {
            name: name.into(),
            desc: desc.into(),
            modified: 0,
        }
    }

    /// The PROJECT panel with two templates (pictures with
    /// `NIRUDAW_SHOTS=<dir>`), and its clicks: a new project from one,
    /// DELETE asking first, SAVE AS TEMPLATE with WITH PARTS.
    #[test]
    fn the_project_panel_lists_your_templates() {
        let out = std::env::var_os("NIRUDAW_SHOTS").map(std::path::PathBuf::from);
        let dir = tmpdir("ptpl-panel");
        let mut fx = demo(&dir);
        for theme in ["niru-noir", "niru-carl-larsson"] {
            fx.theme(theme);
            for (w, h) in [(1366.0f32, 768.0f32), (1920.0, 1080.0)] {
                let mut p = Panels::new();
                p.show(PanelKind::Project, false);
                p.ptpl.set_list(vec![
                    info(
                        "Dark set",
                        "8 tracks, 4 busses, master chain, 70 BPM, 4 parts",
                    ),
                    info("Drums 8 mics", "8 tracks, 1 folder, 120 BPM"),
                ]);
                p.ptpl.name.set_text("Band setup");
                p.ptpl.parts = true;
                let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
                let mut fonts = Fonts::new();
                let mut c = Canvas::new(&mut pm, 1.0, &mut fonts);
                c.rect(R::new(0.0, 0.0, w, h), fx.pal.chassis, 1.0);
                let r = p.rect_at(R::new(0.0, 41.0, w, h - 65.0), 1.0);
                p.draw(&mut c, r, &EngineState::default(), &fx.ctx());
                if let Some(o) = &out {
                    std::fs::create_dir_all(o).unwrap();
                    pm.save_png(o.join(format!("project-templates-{theme}-{w}x{h}.png")))
                        .unwrap();
                }
                let hit = |p: &Panels, h: &Hit| p.hits.iter().any(|(_, x)| x == h);
                assert!(hit(&p, &Hit::Ptpl(PHit::New(1))));
                assert!(hit(&p, &Hit::Ptpl(PHit::Save)));
                // SAVE AS TEMPLATE sends the name and WITH PARTS.
                let mut o = Vec::new();
                p.ptpl_hit(PHit::Save, &mut o);
                assert!(o.iter().any(|x| matches!(x, PanelOut::Send(ToEngine::SaveProjectTemplate { name, parts: true }) if name == "Band setup")));
                // DELETE asks first; the template stays.
                let mut o = Vec::new();
                p.ptpl_hit(PHit::Delete(0), &mut o);
                assert_eq!(p.ptpl.deleting.as_deref(), Some("Dark set"));
                // A new project from DRUMS 8 MICS.
                let mut o = Vec::new();
                p.ptpl_hit(PHit::New(1), &mut o);
                assert!(o.iter().any(|x| matches!(x, PanelOut::Send(ToEngine::NewFromTemplate { template, .. }) if template == "Drums 8 mics")));
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_project_from_a_template_is_named_after_it() {
        let n = dated("Dark set");
        assert!(n.starts_with("Dark set 20"), "{n}");
        assert_eq!(n.len(), "Dark set 2026-12-28 1405".len());
    }
}

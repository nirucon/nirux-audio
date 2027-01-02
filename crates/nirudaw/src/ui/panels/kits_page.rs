//! 1.20 kits: the STRIP KITS panel, drawn from `kitsui::KitsUi`.
use super::*;
use crate::ui::kitsui::{KSource, KIT_AB};

/// A control of the STRIP KITS panel.
#[derive(Clone, Debug, PartialEq)]
pub enum KHit {
    Source(KSource),
    /// Row k of the kit list.
    Kit(usize),
    /// Confirm row k one part back or on.
    Prev(usize),
    Next(usize),
    Folders,
    SmartEq,
    Apply,
    Ab,
    Keep,
    Balance,
    Accept,
    Save,
    Delete,
}

const RH: f32 = 20.0;

impl Panels {
    pub(super) fn draw_kits(&mut self, c: &mut Canvas, b: R, track: Option<u32>, ctx: &Ctx) {
        let pal = ctx.pal;
        self.kits.refresh();
        if std::mem::take(&mut self.kits_fresh) {
            // The picked tracks when the panel opened (the anchor among
            // them), else the anchor's folder or every track.
            let picked = &ctx.ui.tracks;
            let p = if track.is_none_or(|t| picked.contains(&t)) {
                picked.clone()
            } else {
                Vec::new()
            };
            self.kits.opened(track, &p);
        }
        let p = ctx.project;
        let mut y = b.y;
        let (_, scope) = self.kits.targets(p);
        w::text_in(
            c,
            R::new(b.x, y, b.w, 16.0),
            Face::Sans,
            11.0,
            Align::Left,
            pal.text,
            1.0,
            &format!("STRIP KIT FOR {scope}"),
        );
        y += 22.0;
        let mut x = b.x;
        for s in KSource::ALL {
            self.btn(
                c,
                R::new(x, y, 72.0, 22.0),
                pal,
                s.label(),
                self.kits.source == s,
                Hit::Kit(KHit::Source(s)),
            );
            x += 76.0;
        }
        let mut ox = b.right() - 84.0;
        self.btn(
            c,
            R::new(ox, y, 84.0, 22.0),
            pal,
            "FOLDERS",
            self.kits.opts.busses,
            Hit::Kit(KHit::Folders),
        );
        if crate::kits::has_smarteq() {
            ox -= 92.0;
            self.btn(
                c,
                R::new(ox, y, 88.0, 22.0),
                pal,
                "SMART EQ",
                self.kits.opts.smarteq,
                Hit::Kit(KHit::SmartEq),
            );
        }
        y += 30.0;
        // The kits.
        let shown = self.kits.shown();
        let list = R::new(b.x, y, b.w, RH * 6.0 + 8.0);
        w::well(c, list, pal);
        if !shown.is_empty() {
            self.sel = self.sel.min(shown.len() - 1);
        }
        let fit = 6usize;
        if self.sel >= self.scroll + fit {
            self.scroll = self.sel + 1 - fit;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        self.scroll = self.scroll.min(shown.len().saturating_sub(fit));
        let loaded = self
            .strips
            .ab
            .as_ref()
            .filter(|a| a.track == KIT_AB)
            .map(|a| a.name.clone());
        for (k, &i) in shown.iter().enumerate().skip(self.scroll).take(fit) {
            let Some(kit) = self.kits.kit(i).cloned() else {
                continue;
            };
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * RH,
                list.w - 8.0,
                RH - 2.0,
            );
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.2);
            }
            let on = loaded.as_deref() == Some(kit.name.as_str());
            if on {
                w::lamp(c, rr.x + 8.0, rr.cy(), 3.0, pal, true);
            }
            w::text_in(
                c,
                R::new(rr.x + 18.0, rr.y + 2.0, rr.w * 0.36, 16.0),
                Face::Sans,
                10.5,
                Align::Left,
                if on || k == self.sel {
                    pal.accent
                } else {
                    pal.text
                },
                1.0,
                &kit.name,
            );
            let sum = w::fit(c, Face::Sans, 8.5, rr.w * 0.6 - 8.0, &kit.summary());
            w::text_in(
                c,
                R::new(rr.x + rr.w * 0.4, rr.y + 4.0, rr.w * 0.6 - 8.0, 13.0),
                Face::Sans,
                8.5,
                Align::Right,
                pal.label,
                1.0,
                &sum,
            );
            self.hit(rr, Hit::Kit(KHit::Kit(k)));
        }
        if shown.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                list.x + 10.0,
                list.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "No kits of your own yet: SAVE KIT below keeps these tracks as one.",
            );
        } else {
            self.list_bar(c, list, shown.len(), fit, pal);
        }
        y = list.bottom() + 6.0;
        let kit = self.kits.kit_at(self.sel).cloned();
        let desc = kit
            .as_ref()
            .map(|k| {
                if k.description.is_empty() {
                    format!("{}: a kit of your own", k.name)
                } else {
                    k.description.clone()
                }
            })
            .unwrap_or_default();
        let desc = w::fit(c, Face::Sans, 9.5, b.w, &desc);
        w::text_in(
            c,
            R::new(b.x, y, b.w, 14.0),
            Face::Sans,
            9.5,
            Align::Left,
            pal.text,
            1.0,
            &desc,
        );
        y += 20.0;
        // The confirm list.
        Self::section(
            c,
            b.x,
            y,
            pal,
            "Track  >  strip (Left/Right or the arrows change a row)",
        );
        y += 14.0;
        let foot = 128.0;
        let box_ = R::new(b.x, y, b.w, (b.bottom() - y - foot).max(RH * 3.0));
        w::well(c, box_, pal);
        let sel = self.sel;
        let rows = self.kits.plan(p, sel).to_vec();
        let busses = self.kits.new_busses(p, sel);
        let n = rows.len() + busses.len();
        let mfit = ((box_.h - 8.0) / RH).floor().max(1.0) as usize;
        let msel = self.kits.msel.min(rows.len().saturating_sub(1));
        let mscroll = (msel + 1).saturating_sub(mfit);
        let mut k = 0usize;
        for (ri, r) in rows.iter().enumerate() {
            if ri < mscroll {
                continue;
            }
            if k >= mfit {
                break;
            }
            let rr = R::new(
                box_.x + 4.0,
                box_.y + 4.0 + k as f32 * RH,
                box_.w - 8.0,
                RH - 2.0,
            );
            k += 1;
            if ri == msel {
                c.rrect(rr, 3.0, pal.accent, 0.12);
            }
            let name = p
                .track(r.track)
                .map(|t| w::track_name(t))
                .unwrap_or_default();
            w::text_in(
                c,
                R::new(rr.x + 6.0, rr.y + 2.0, rr.w * 0.42, 16.0),
                Face::Sans,
                10.0,
                Align::Left,
                pal.text,
                1.0,
                &name,
            );
            let (part, col) = match (r.part, &kit) {
                (Some(i), Some(k)) => (k.parts[i].label(), pal.accent),
                _ => ("untouched".to_string(), pal.label),
            };
            w::text_in(
                c,
                R::new(rr.x + rr.w * 0.45, rr.y + 2.0, rr.w * 0.55 - 52.0, 16.0),
                Face::Sans,
                10.0,
                Align::Left,
                col,
                1.0,
                &part,
            );
            let pr = R::new(rr.right() - 46.0, rr.y, 22.0, rr.h);
            let nr = R::new(rr.right() - 22.0, rr.y, 22.0, rr.h);
            w::button(c, pr, pal, "<", false, false);
            w::button(c, nr, pal, ">", false, false);
            self.hit(pr, Hit::Kit(KHit::Prev(ri)));
            self.hit(nr, Hit::Kit(KHit::Next(ri)));
        }
        for nb in &busses {
            if k >= mfit {
                break;
            }
            let rr = R::new(
                box_.x + 4.0,
                box_.y + 4.0 + k as f32 * RH,
                box_.w - 8.0,
                RH - 2.0,
            );
            k += 1;
            let label = kit
                .as_ref()
                .map(|kk| kk.parts[nb.part].label())
                .unwrap_or_default();
            let t = format!(
                "+ NEW FOLDER {} ({} tracks)  >  {label}",
                nb.name,
                nb.members.len()
            );
            let t = w::fit(c, Face::Sans, 9.5, rr.w - 12.0, &t);
            w::text_in(
                c,
                R::new(rr.x + 6.0, rr.y + 3.0, rr.w - 12.0, 15.0),
                Face::Sans,
                9.5,
                Align::Left,
                pal.label,
                1.0,
                &t,
            );
        }
        if n == 0 {
            c.text(
                Face::Sans,
                10.0,
                box_.x + 10.0,
                box_.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                "No tracks to put a kit on.",
            );
        }
        y = box_.bottom() + 8.0;
        // APPLY, A/B, BALANCE.
        let matched = rows.iter().any(|r| r.part.is_some());
        self.btn(
            c,
            R::new(b.x, y, 86.0, 24.0),
            pal,
            "APPLY",
            matched && !self.strips.busy(),
            Hit::Kit(KHit::Apply),
        );
        let mut bx = b.x + 92.0;
        let ab = self.strips.ab.clone().filter(|a| a.track == KIT_AB);
        if let Some(a) = &ab {
            self.btn(
                c,
                R::new(bx, y, 50.0, 24.0),
                pal,
                "A/B",
                !a.on_b,
                Hit::Kit(KHit::Ab),
            );
            self.btn(
                c,
                R::new(bx + 56.0, y, 56.0, 24.0),
                pal,
                "KEEP",
                false,
                Hit::Kit(KHit::Keep),
            );
            bx += 118.0;
        }
        if kit.as_ref().is_some_and(|k| k.balances()) {
            self.btn(
                c,
                R::new(bx, y, 82.0, 24.0),
                pal,
                "BALANCE",
                self.kits.listen.is_some(),
                Hit::Kit(KHit::Balance),
            );
            bx += 88.0;
            if !self.kits.moves.is_empty() {
                self.btn(
                    c,
                    R::new(bx, y, 74.0, 24.0),
                    pal,
                    "ACCEPT",
                    true,
                    Hit::Kit(KHit::Accept),
                );
                bx += 80.0;
            }
        }
        let line = if self.kits.listen.is_some() {
            "listening while the song plays ...".to_string()
        } else if !self.kits.moves.is_empty() {
            self.kits.moves_words(p)
        } else if let Some(a) = &ab {
            a.words()
        } else {
            String::new()
        };
        let lw = (b.right() - bx).max(0.0);
        let line = w::fit(c, Face::Sans, 8.5, lw, &line);
        w::text_in(
            c,
            R::new(bx, y + 5.0, lw, 14.0),
            Face::Sans,
            8.5,
            Align::Left,
            pal.label,
            1.0,
            &line,
        );
        y += 32.0;
        // SAVE KIT.
        let fw = (b.w - 166.0).max(80.0);
        self.field(c, R::new(b.x, y, fw, 24.0), pal, Field::KitName);
        if self.kit_name.is_empty() && self.focus != Some(Field::KitName) {
            c.text(
                Face::Sans,
                9.5,
                b.x + 8.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "name to keep these tracks as a kit",
            );
        }
        self.btn(
            c,
            R::new(b.x + fw + 6.0, y, 82.0, 24.0),
            pal,
            "SAVE KIT",
            false,
            Hit::Kit(KHit::Save),
        );
        let dr = R::new(b.x + fw + 94.0, y, 72.0, 24.0);
        if kit.as_ref().is_some_and(|k| !k.factory) {
            self.btn(c, dr, pal, "DELETE", false, Hit::Kit(KHit::Delete));
        } else {
            w::button(c, dr, pal, "DELETE", false, false);
            c.rrect(dr, 3.0, pal.chassis, 0.5);
        }
        let hint = w::fit(
            c,
            Face::Sans,
            8.5,
            b.w,
            "Up/Down: kit  ·  PgUp/PgDn: row  ·  Left/Right: its strip  ·  Enter: apply  ·  Ctrl+B: A/B  ·  Esc: close",
        );
        c.text(
            Face::Sans,
            8.5,
            b.x,
            b.bottom() - 12.0,
            Align::Left,
            pal.label,
            1.0,
            &hint,
        );
    }

    /// BALANCE listening, each turn (the kit on the panel's row).
    pub fn kits_poll(
        &mut self,
        st: &crate::ipc::Status,
        p: &crate::model::Project,
    ) -> (bool, Vec<PanelOut>) {
        let sel = self.sel;
        self.kits.poll(st, p, sel)
    }

    fn kits_say(out: &mut Vec<PanelOut>, s: Option<String>) {
        if let Some(s) = s {
            out.push(PanelOut::Say(s, false));
        }
    }

    /// A control of the STRIP KITS panel.
    pub(super) fn kits_hit(
        &mut self,
        h: KHit,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) {
        let p = ctx.project;
        match h {
            KHit::Source(s) => {
                self.kits.source = s;
                self.sel = 0;
                self.scroll = 0;
            }
            KHit::Kit(k) => {
                let again = self.sel == k;
                self.sel = k;
                if again {
                    out.extend(self.kits.apply(p, k, &mut self.strips, st.version));
                }
            }
            KHit::Prev(r) => {
                let s = self.kits.step(p, self.sel, r, -1);
                Self::kits_say(out, s);
            }
            KHit::Next(r) => {
                let s = self.kits.step(p, self.sel, r, 1);
                Self::kits_say(out, s);
            }
            KHit::Folders => self.kits.opts.busses = !self.kits.opts.busses,
            KHit::SmartEq => self.kits.opts.smarteq = !self.kits.opts.smarteq,
            KHit::Apply => {
                let sel = self.sel;
                out.extend(self.kits.apply(p, sel, &mut self.strips, st.version));
            }
            KHit::Ab => out.extend(self.strips.toggle_ab()),
            KHit::Keep => {
                out.extend(self.strips.end_ab());
                out.push(PanelOut::Say("Kept (Ctrl+Z takes it back)".into(), false));
            }
            KHit::Balance => {
                let sel = self.sel;
                if self.kits.listen.is_some() {
                    self.kits.listen = None;
                } else {
                    out.extend(self.kits.balance(p, sel));
                }
            }
            KHit::Accept => out.extend(self.kits.accept()),
            KHit::Save => {
                let name = self.kit_name.text().to_string();
                let o = self.kits.save(p, &name);
                if o.is_empty() {
                    self.focus = Some(Field::KitName);
                    out.push(PanelOut::Say("type a name for the kit".into(), false));
                } else {
                    self.sel = 0;
                    self.scroll = 0;
                    out.extend(o);
                }
            }
            KHit::Delete => {
                let sel = self.sel;
                out.extend(self.kits.delete(sel));
            }
        }
    }

    /// Keys of the STRIP KITS panel (true: taken).
    pub(super) fn kits_key(
        &mut self,
        k: &KeyEvent,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        if k.ctrl && k.ctrl_letter('b') {
            out.extend(self.strips.toggle_ab());
            return true;
        }
        if self.focus == Some(Field::KitName) {
            match k.key {
                Some(Key::Enter) => {
                    self.kits_hit(KHit::Save, st, ctx, out);
                    return true;
                }
                Some(Key::Escape) => {
                    self.focus = None;
                    return true;
                }
                _ => return false,
            }
        }
        let p = ctx.project;
        match k.key {
            Some(Key::Enter) => {
                self.kits_hit(KHit::Apply, st, ctx, out);
                true
            }
            Some(Key::PageUp) | Some(Key::PageDown) => {
                let n = self.kits.plan(p, self.sel).len();
                if n > 0 {
                    let m = self.kits.msel.min(n - 1);
                    self.kits.msel = if k.key == Some(Key::PageUp) {
                        m.saturating_sub(1)
                    } else {
                        (m + 1).min(n - 1)
                    };
                }
                true
            }
            Some(Key::Left) | Some(Key::Right) => {
                let d = if k.key == Some(Key::Left) { -1 } else { 1 };
                let (sel, row) = (self.sel, self.kits.msel);
                let s = self.kits.step(p, sel, row, d);
                Self::kits_say(out, s);
                true
            }
            _ => false,
        }
    }
}

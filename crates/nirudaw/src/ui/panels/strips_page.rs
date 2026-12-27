//! 1.8.0 strips: the STRIPS picker (a track's strip, or a new track from
//! one) and the MASTER presets panel, drawn from `stripsui::StripsUi`.
use super::*;
use crate::masters;
use crate::strips::{self, Mode};
use crate::ui::stripsui::{MRow, Row, Source, StripsUi};

/// A control of the two panels.
#[derive(Clone, Debug, PartialEq)]
pub enum SHit {
    Source(Source),
    Mode(Mode),
    /// Row k of the list (a category folds, a strip is chosen).
    Row(usize),
    /// The star of strip i (its index in the list).
    Star(usize),
    Load,
    Ab,
    Keep,
    Color,
    Save,
    Delete,
    /// MASTER: row k, and the AMOUNT bar of character i.
    MRow(usize),
    Amount(usize),
}

const RH: f32 = 22.0;

impl Panels {
    pub(super) fn strips_rows(&self) -> Vec<Row> {
        self.strips.rows(self.filter.text())
    }

    /// The row the panel's selection is on.
    fn strips_sel(&self) -> Option<Row> {
        self.strips_rows().get(self.sel).cloned()
    }

    pub(super) fn draw_strips(&mut self, c: &mut Canvas, b: R, track: Option<u32>, ctx: &Ctx) {
        let pal = ctx.pal;
        self.strips.refresh();
        let mut y = b.y;
        if std::mem::take(&mut self.strips.prefill) {
            if let Some(t) = track.and_then(|t| ctx.project.track(t)) {
                self.strip_name.set_text(&w::track_name(t));
            }
        }
        let head = match track.and_then(|t| ctx.project.track(t)) {
            Some(t) => format!("STRIP FOR {}", w::track_name(t)),
            None => "A NEW TRACK FROM A STRIP".to_string(),
        };
        w::text_in(
            c,
            R::new(b.x, y, b.w, 16.0),
            Face::Sans,
            11.0,
            Align::Left,
            pal.text,
            1.0,
            &head,
        );
        y += 22.0;
        let mut x = b.x;
        for s in Source::ALL {
            let r = R::new(x, y, 88.0, 22.0);
            self.btn(
                c,
                r,
                pal,
                s.label(),
                self.strips.source == s,
                Hit::Strip(SHit::Source(s)),
            );
            x += 92.0;
        }
        if track.is_some() {
            for (k, (m, l)) in [(Mode::Replace, "REPLACE"), (Mode::Add, "ADD")]
                .into_iter()
                .enumerate()
            {
                let r = R::new(b.right() - 150.0 + k as f32 * 76.0, y, 72.0, 22.0);
                self.btn(
                    c,
                    r,
                    pal,
                    l,
                    self.strips.mode == m,
                    Hit::Strip(SHit::Mode(m)),
                );
            }
        }
        y += 30.0;
        self.field(c, R::new(b.x, y, b.w, 24.0), pal, Field::Filter);
        if self.filter.is_empty() {
            c.text(
                Face::Sans,
                9.5,
                b.x + 8.0,
                y + 6.0,
                Align::Left,
                pal.label,
                1.0,
                "type to search: vocal, dark, wall, bus ...",
            );
        }
        y += 32.0;
        let foot = if track.is_some() { 150.0 } else { 112.0 };
        let list = R::new(b.x, y, b.w, (b.bottom() - y - foot).max(RH * 3.0));
        w::well(c, list, pal);
        let rows = self.strips_rows();
        let fit = ((list.h - 8.0) / RH).floor().max(1.0) as usize;
        if !rows.is_empty() {
            self.sel = self.sel.min(rows.len() - 1);
        }
        if self.sel >= self.scroll + fit {
            self.scroll = self.sel + 1 - fit;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(fit));
        let loaded = self.strips.ab.as_ref().map(|a| a.name.clone());
        for (k, row) in rows.iter().enumerate().skip(self.scroll).take(fit) {
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * RH,
                list.w - 8.0,
                RH - 2.0,
            );
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.2);
            }
            match row {
                Row::Cat(name, n, open) => {
                    super::super::folders_ui::arrow(c, rr.x + 9.0, rr.cy(), *open, pal.text);
                    c.text_spaced(
                        Face::Sans,
                        8.5,
                        rr.x + 20.0,
                        rr.y + 5.0,
                        Align::Left,
                        pal.label,
                        1.0,
                        &format!("{name}  {n}"),
                        0.8,
                    );
                    self.hit(rr, Hit::Strip(SHit::Row(k)));
                }
                Row::Strip(i) => {
                    let Some(s) = self.strips.strip(*i).cloned() else {
                        continue;
                    };
                    let fav = self.strips.is_fav(&s);
                    let star = R::new(rr.x + 14.0, rr.y, 20.0, rr.h);
                    star_mark(
                        c,
                        star.cx(),
                        rr.cy(),
                        5.5,
                        if fav { pal.accent } else { pal.label },
                        if fav { 1.0 } else { 0.55 },
                        fav,
                    );
                    self.hit(star, Hit::Strip(SHit::Star(*i)));
                    let on = loaded.as_deref() == Some(s.name.as_str());
                    if on {
                        w::lamp(c, rr.x + 40.0, rr.cy(), 3.0, pal, true);
                    }
                    w::text_in(
                        c,
                        R::new(rr.x + 48.0, rr.y + 2.0, rr.w * 0.42 - 48.0, 16.0),
                        Face::Sans,
                        10.5,
                        Align::Left,
                        if on || k == self.sel {
                            pal.accent
                        } else {
                            pal.text
                        },
                        1.0,
                        &s.name,
                    );
                    // 1.9.0: a strip whose rack units are not installed
                    // says which pack instead of its chain.
                    let (line, col) = match strips::needs_note(&s.needs_packs()) {
                        Some(n) => (n, pal.accent),
                        None => (s.chain(), pal.label),
                    };
                    let chain = w::fit(c, Face::Sans, 8.5, rr.w * 0.58 - 8.0, &line);
                    w::text_in(
                        c,
                        R::new(rr.x + rr.w * 0.42, rr.y + 4.0, rr.w * 0.58 - 8.0, 13.0),
                        Face::Sans,
                        8.5,
                        Align::Right,
                        col,
                        1.0,
                        &chain,
                    );
                    self.hit(
                        R::new(star.right(), rr.y, rr.right() - star.right(), rr.h),
                        Hit::Strip(SHit::Row(k)),
                    );
                }
            }
        }
        if rows.is_empty() {
            c.text(
                Face::Sans,
                10.0,
                list.x + 10.0,
                list.y + 10.0,
                Align::Left,
                pal.label,
                1.0,
                match self.strips.source {
                    Source::User if self.filter.is_empty() => {
                        "No strips of your own yet: SAVE STRIP AS below keeps this channel."
                    }
                    Source::Favorites if self.filter.is_empty() => {
                        "No favourites yet: click a star."
                    }
                    _ => "Nothing matches.",
                },
            );
        } else if rows.len() > fit {
            let kf = fit as f32 / rows.len() as f32;
            let th = (list.h - 8.0) * kf;
            let ty = list.y
                + 4.0
                + (list.h - 8.0 - th) * self.scroll as f32 / (rows.len() - fit).max(1) as f32;
            c.rrect(R::new(list.right() - 5.0, ty, 3.0, th), 1.5, pal.label, 0.7);
        }
        y = list.bottom() + 8.0;
        // The chosen strip's line.
        let chosen = match self.strips_sel() {
            Some(Row::Strip(i)) => self.strips.strip(i).cloned(),
            _ => None,
        };
        let (d1, d2) = match &chosen {
            Some(s) => (
                if s.description.is_empty() {
                    format!("{}: a strip of your own", s.name)
                } else {
                    s.description.clone()
                },
                match strips::needs_note(&s.needs_packs()) {
                    Some(n) => format!(
                        "{n}: its rack passes the signal dry until the pack is synced in. {}",
                        s.chain()
                    ),
                    None => s.chain(),
                },
            ),
            None => (
                "Enter or Right opens a category, Left folds it.".to_string(),
                String::new(),
            ),
        };
        for (t, col, sz) in [(d1, pal.text, 9.5), (d2, pal.label, 8.5)] {
            let t = w::fit(c, Face::Sans, sz, b.w, &t);
            w::text_in(
                c,
                R::new(b.x, y, b.w, 14.0),
                Face::Sans,
                sz,
                Align::Left,
                col,
                1.0,
                &t,
            );
            y += 15.0;
        }
        y += 4.0;
        let can_load = chosen.is_some() && !self.strips.busy();
        self.btn(
            c,
            R::new(b.x, y, 110.0, 24.0),
            pal,
            if track.is_some() { "LOAD" } else { "NEW TRACK" },
            can_load,
            Hit::Strip(SHit::Load),
        );
        if let Some(a) = self.strips.ab.clone().filter(|a| Some(a.track) == track) {
            self.btn(
                c,
                R::new(b.x + 116.0, y, 56.0, 24.0),
                pal,
                "A/B",
                !a.on_b,
                Hit::Strip(SHit::Ab),
            );
            self.btn(
                c,
                R::new(b.x + 178.0, y, 60.0, 24.0),
                pal,
                "KEEP",
                false,
                Hit::Strip(SHit::Keep),
            );
            let t = w::fit(c, Face::Sans, 8.5, b.w - 246.0, &a.words());
            w::text_in(
                c,
                R::new(b.x + 246.0, y + 5.0, b.w - 246.0, 14.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &t,
            );
        }
        y += 32.0;
        if track.is_some() {
            let fw = (b.w - 236.0).max(80.0);
            self.field(c, R::new(b.x, y, fw, 24.0), pal, Field::StripName);
            if self.strip_name.is_empty() && self.focus != Some(Field::StripName) {
                c.text(
                    Face::Sans,
                    9.5,
                    b.x + 8.0,
                    y + 6.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    "name for this channel's strip",
                );
            }
            self.btn(
                c,
                R::new(b.x + fw + 6.0, y, 70.0, 24.0),
                pal,
                "COLOUR",
                self.strips.color,
                Hit::Strip(SHit::Color),
            );
            self.btn(
                c,
                R::new(b.x + fw + 82.0, y, 76.0, 24.0),
                pal,
                "SAVE AS",
                false,
                Hit::Strip(SHit::Save),
            );
            // DELETE: only a strip of the user's.
            let dr = R::new(b.x + fw + 164.0, y, 72.0, 24.0);
            if chosen.as_ref().is_some_and(|s| !s.factory) {
                self.btn(c, dr, pal, "DELETE", false, Hit::Strip(SHit::Delete));
            } else {
                w::button(c, dr, pal, "DELETE", false, false);
                c.rrect(dr, 3.0, pal.chassis, 0.5);
            }
            y += 30.0;
        }
        let hint = if track.is_some() {
            "Enter: load  ·  Ctrl+B: A/B  ·  Left/Right: fold  ·  star: favourite  ·  Esc: close"
        } else {
            "Enter: a new track with the strip  ·  Left/Right: fold  ·  Esc: close"
        };
        let hint = w::fit(c, Face::Sans, 8.5, b.w, hint);
        c.text(
            Face::Sans,
            8.5,
            b.x,
            y.max(b.bottom() - 12.0),
            Align::Left,
            pal.label,
            1.0,
            &hint,
        );
    }

    pub(super) fn draw_master_presets(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let look = &ctx.project.master.look;
        let mut y = b.y;
        let now = {
            let t = look
                .target
                .as_ref()
                .map(|t| t.name.clone())
                .unwrap_or_else(|| "no target".into());
            let ch: Vec<String> = look
                .characters
                .iter()
                .map(|c| format!("{} {:.0}%", c.name, c.amount * 100.0))
                .collect();
            if ch.is_empty() {
                t
            } else {
                format!("{t}  +  {}", ch.join(", "))
            }
        };
        let now = w::fit(c, Face::Sans, 10.5, b.w, &now);
        w::text_in(
            c,
            R::new(b.x, y, b.w, 16.0),
            Face::Sans,
            10.5,
            Align::Left,
            pal.text,
            1.0,
            &now,
        );
        y += 24.0;
        let rows = StripsUi::master_rows();
        self.sel = self.sel.min(rows.len() - 1);
        // 1.9.0: fourteen characters: the rows give way a little so the
        // description, A/B and the hint keep their room.
        let rh = ((b.h - 140.0) / rows.len() as f32).clamp(16.0, RH);
        let mut drawn_head = (false, false);
        for (k, row) in rows.iter().enumerate() {
            match row {
                MRow::NoTarget if !drawn_head.0 => {
                    Self::section(c, b.x, y, pal, "Target: genre and loudness (one at a time)");
                    y += 14.0;
                    drawn_head.0 = true;
                }
                MRow::Character(_) if !drawn_head.1 => {
                    y += 6.0;
                    Self::section(
                        c,
                        b.x,
                        y,
                        pal,
                        "Character: vintage colour, stacked before the target's limiter",
                    );
                    y += 14.0;
                    drawn_head.1 = true;
                }
                _ => {}
            }
            let rr = R::new(b.x, y, b.w, rh - 2.0);
            if k == self.sel {
                c.rrect(rr, 3.0, pal.accent, 0.2);
            }
            let (name, on, amount) = match row {
                MRow::NoTarget => ("NO TARGET".to_string(), look.target.is_none(), None),
                MRow::Target(i) => {
                    let t = &masters::TARGETS[*i];
                    (
                        t.name.to_string(),
                        look.target.as_ref().is_some_and(|x| x.name == t.name),
                        None,
                    )
                }
                MRow::Character(i) => {
                    let cd = &masters::CHARACTERS[*i];
                    let on = look.characters.iter().find(|x| x.name == cd.name);
                    (cd.name.to_string(), on.is_some(), on.map(|x| x.amount))
                }
            };
            w::lamp(c, rr.x + 10.0, rr.cy(), 3.2, pal, on);
            w::text_in(
                c,
                R::new(rr.x + 22.0, rr.y + 2.0, rr.w * 0.5 - 22.0, 16.0),
                Face::Sans,
                10.0,
                Align::Left,
                if on { pal.accent } else { pal.text },
                1.0,
                &name,
            );
            self.hit(
                R::new(rr.x, rr.y, rr.w * 0.5, rr.h),
                Hit::Strip(SHit::MRow(k)),
            );
            if let (MRow::Character(i), Some(a)) = (row, amount) {
                let bar = R::new(
                    rr.x + rr.w * 0.5,
                    rr.y + 5.0,
                    rr.w * 0.5 - 52.0,
                    rr.h - 10.0,
                );
                c.rrect(bar, 2.0, pal.inset, 1.0);
                c.rrect(
                    R::new(bar.x, bar.y, (bar.w * a).max(2.0), bar.h),
                    2.0,
                    pal.accent,
                    0.85,
                );
                c.text(
                    Face::Mono,
                    8.5,
                    rr.right() - 4.0,
                    rr.y + 5.0,
                    Align::Right,
                    pal.text,
                    1.0,
                    &format!("{:.0} %", a * 100.0),
                );
                self.hit(
                    R::new(bar.x, rr.y, rr.right() - bar.x, rr.h),
                    Hit::Strip(SHit::Amount(*i)),
                );
            } else {
                if let MRow::Character(i) = row {
                    if let Some(n) = strips::needs_note(&masters::CHARACTERS[*i].needs_packs()) {
                        let n = w::fit(c, Face::Sans, 8.5, rr.w * 0.5 - 8.0, &n);
                        w::text_in(
                            c,
                            R::new(rr.x + rr.w * 0.5, rr.y + 4.0, rr.w * 0.5 - 4.0, 13.0),
                            Face::Sans,
                            8.5,
                            Align::Right,
                            pal.accent,
                            1.0,
                            &n,
                        );
                    }
                }
                self.hit(
                    R::new(rr.x + rr.w * 0.5, rr.y, rr.w * 0.5, rr.h),
                    Hit::Strip(SHit::MRow(k)),
                );
            }
            y += rh;
        }
        y += 6.0;
        let desc = match rows.get(self.sel) {
            Some(MRow::NoTarget) => "No target preset: the master's own limiter only.",
            Some(MRow::Target(i)) => masters::TARGETS[*i].description,
            Some(MRow::Character(i)) => masters::CHARACTERS[*i].description,
            None => "",
        };
        let desc = match rows.get(self.sel) {
            Some(MRow::Character(i)) => {
                match strips::needs_note(&masters::CHARACTERS[*i].needs_packs()) {
                    Some(n) => format!("{desc} ({n}: dry until it is synced in)"),
                    None => desc.to_string(),
                }
            }
            _ => desc.to_string(),
        };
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
        y += 22.0;
        if let Some(a) = self.strips.ab.clone().filter(|a| a.track == 0) {
            self.btn(
                c,
                R::new(b.x, y, 56.0, 24.0),
                pal,
                "A/B",
                !a.on_b,
                Hit::Strip(SHit::Ab),
            );
            self.btn(
                c,
                R::new(b.x + 62.0, y, 60.0, 24.0),
                pal,
                "KEEP",
                false,
                Hit::Strip(SHit::Keep),
            );
            let t = w::fit(c, Face::Sans, 8.5, b.w - 130.0, &a.words());
            w::text_in(
                c,
                R::new(b.x + 130.0, y + 5.0, b.w - 130.0, 14.0),
                Face::Sans,
                8.5,
                Align::Left,
                pal.label,
                1.0,
                &t,
            );
        }
        let hint = w::fit(
            c,
            Face::Sans,
            8.5,
            b.w,
            "Enter: on or off  ·  Left/Right: AMOUNT  ·  Ctrl+B: A/B  ·  Esc: close",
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

    /// The track a STRIPS panel is for (None: a new track).
    fn strips_track(&self) -> Option<Option<u32>> {
        match self.open {
            Some(PanelKind::Strips { track, .. }) => Some(track),
            _ => None,
        }
    }

    /// Load the chosen strip.
    fn strips_load(&mut self, st: &EngineState, ctx: &Ctx, out: &mut Vec<PanelOut>) {
        let Some(track) = self.strips_track() else {
            return;
        };
        if let Some(Row::Strip(i)) = self.strips_sel() {
            let inputs = super::super::record::INPUTS.with(|c| c.get());
            out.extend(self.strips.load(ctx.project, track, i, inputs, st.version));
            if track.is_none() {
                self.close();
            }
        }
    }

    /// A control of the STRIPS or MASTER panel.
    pub(super) fn strips_hit(
        &mut self,
        h: SHit,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) {
        match h {
            SHit::Source(s) => {
                self.strips.source = s;
                self.sel = 0;
                self.scroll = 0;
            }
            SHit::Mode(m) => {
                self.strips.set_mode(m);
                out.push(PanelOut::Say(
                    match m {
                        Mode::Replace => "Strips replace the track's effects (its amp stays)",
                        Mode::Add => "Strips go after the track's effects",
                    }
                    .into(),
                    false,
                ));
            }
            SHit::Row(k) => {
                let again = self.sel == k;
                self.sel = k;
                match self.strips_rows().get(k).cloned() {
                    Some(Row::Cat(c, _, open)) => self.strips.fold(&c, !open),
                    Some(Row::Strip(_)) if again => self.strips_load(st, ctx, out),
                    _ => {}
                }
            }
            SHit::Star(i) => {
                if let Some(on) = self.strips.star(i) {
                    let name = self
                        .strips
                        .strip(i)
                        .map(|s| s.name.clone())
                        .unwrap_or_default();
                    out.push(PanelOut::Say(
                        if on {
                            format!("{name}: a favourite")
                        } else {
                            format!("{name}: not a favourite")
                        },
                        false,
                    ));
                }
            }
            SHit::Load => self.strips_load(st, ctx, out),
            SHit::Ab => out.extend(self.strips.toggle_ab()),
            SHit::Keep => {
                out.extend(self.strips.end_ab());
                out.push(PanelOut::Say("Kept (Ctrl+Z takes it back)".into(), false));
            }
            SHit::Color => self.strips.color = !self.strips.color,
            SHit::Save => {
                let name = crate::strips::clean_name(self.strip_name.text());
                match self.strips_track() {
                    Some(Some(track)) if !name.is_empty() => {
                        out.push(PanelOut::Send(ToEngine::SaveStrip {
                            track,
                            name,
                            color: self.strips.color,
                        }));
                        self.strips.source = Source::User;
                        self.sel = 0;
                        self.strips.opened();
                        // The engine writes it now; read again soon.
                        self.strips.refresh_soon();
                    }
                    _ => {
                        self.focus = Some(Field::StripName);
                        out.push(PanelOut::Say("type a name for the strip".into(), false));
                    }
                }
            }
            SHit::Delete => {
                if let Some(Row::Strip(i)) = self.strips_sel() {
                    if let Some(s) = self.strips.strip(i).filter(|s| !s.factory).cloned() {
                        match crate::strips::delete(&s.name) {
                            Ok(()) => {
                                out.push(PanelOut::Say(format!("Strip {} deleted", s.name), false))
                            }
                            Err(e) => out.push(PanelOut::Say(format!("Strip: {e}"), true)),
                        }
                        self.strips.opened();
                    }
                }
            }
            SHit::MRow(k) => {
                // A click puts a preset on (a character on or off).
                self.sel = k;
                if let Some(r) = StripsUi::master_rows().get(k).copied() {
                    out.extend(self.strips.master_pick(ctx.project, r, st.version));
                }
            }
            SHit::Amount(_) => {}
        }
    }

    /// A click on an AMOUNT bar at `x` (the bar's rectangle `r`).
    pub(super) fn amount_at(&self, i: usize, r: R, x: f32, ctx: &Ctx) -> Option<PanelOut> {
        let name = masters::CHARACTERS.get(i)?.name;
        let k = ctx
            .project
            .master
            .look
            .characters
            .iter()
            .position(|c| c.name == name)?;
        let bar_w = (r.w - 52.0).max(1.0);
        let a = ((x - r.x) / bar_w).clamp(0.0, 1.0);
        let a = (a * 100.0).round() / 100.0;
        masters::amount_op(ctx.project, k, a).map(PanelOut::Op)
    }

    /// Keys of the STRIPS and MASTER panels (true: taken).
    pub(super) fn strips_key(
        &mut self,
        k: &KeyEvent,
        st: &EngineState,
        ctx: &Ctx,
        out: &mut Vec<PanelOut>,
    ) -> bool {
        let master = matches!(self.open, Some(PanelKind::MasterPresets));
        if k.ctrl && k.ctrl_letter('b') {
            out.extend(self.strips.toggle_ab());
            return true;
        }
        if master {
            let rows = StripsUi::master_rows();
            match k.key {
                Some(Key::Enter) => {
                    if let Some(r) = rows.get(self.sel).copied() {
                        out.extend(self.strips.master_pick(ctx.project, r, st.version));
                    }
                    return true;
                }
                Some(Key::Left) | Some(Key::Right) => {
                    let d = if k.key == Some(Key::Left) {
                        -0.05
                    } else {
                        0.05
                    };
                    let d = if k.shift { d * 0.2 } else { d };
                    if let Some(r) = rows.get(self.sel).copied() {
                        if let Some(o) = StripsUi::amount_step(ctx.project, r, d) {
                            out.push(o);
                        }
                    }
                    return true;
                }
                _ => return false,
            }
        }
        if self.focus == Some(Field::StripName) {
            match k.key {
                Some(Key::Enter) => {
                    self.strips_hit(SHit::Save, st, ctx, out);
                    return true;
                }
                Some(Key::Escape) => {
                    self.focus = Some(Field::Filter);
                    return true;
                }
                _ => return false,
            }
        }
        match k.key {
            Some(Key::Enter) => {
                match self.strips_sel() {
                    Some(Row::Cat(c, _, open)) => self.strips.fold(&c, !open),
                    Some(Row::Strip(_)) => self.strips_load(st, ctx, out),
                    None => {}
                }
                true
            }
            Some(Key::Left) | Some(Key::Right) => {
                let open = k.key == Some(Key::Right);
                let rows = self.strips_rows();
                // The category of the row the selection is on.
                let cat = rows[..(self.sel + 1).min(rows.len())]
                    .iter()
                    .rev()
                    .find_map(|r| match r {
                        Row::Cat(c, ..) => Some(c.clone()),
                        _ => None,
                    });
                if let Some(c) = cat {
                    self.strips.fold(&c, open);
                    if !open {
                        if let Some(at) = self
                            .strips_rows()
                            .iter()
                            .position(|r| matches!(r, Row::Cat(x, ..) if *x == c))
                        {
                            self.sel = at;
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }
}

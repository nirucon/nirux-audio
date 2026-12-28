//! The TRACKS panel (1.6.2 folders): every track in its folders, with an
//! eye for Record and one for Mix, a search, open/close for folders and
//! SHOW ALL. A hidden track still plays; the panel says so.
use super::*;
use crate::model::{HIDE_MIX, HIDE_RECORD};

/// The rows the panel lists: track indexes in tree order, the search
/// applied (a folder stays when something inside it matches).
pub(super) fn track_rows(p: &crate::model::Project, query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..p.tracks.len()).collect();
    }
    let hit = |i: usize| {
        let t = &p.tracks[i];
        super::super::widgets::track_name(t)
            .to_lowercase()
            .contains(&q)
    };
    (0..p.tracks.len())
        .filter(|&i| {
            hit(i)
                || (p.tracks[i].x.folder
                    && p.descendants(p.tracks[i].id)
                        .iter()
                        .filter_map(|d| p.track_index(*d))
                        .any(hit))
        })
        .collect()
}

impl Panels {
    pub(super) fn draw_tracks(&mut self, c: &mut Canvas, b: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let p = ctx.project;
        let mut y = b.y;
        for line in [
            "Every track, in its folders. The eyes show or hide a track in Record (R)",
            "and in Mix (M). A hidden track still plays: mute it to silence it.",
        ] {
            c.text(Face::Sans, 9.5, b.x, y, Align::Left, pal.label, 1.0, line);
            y += 14.0;
        }
        y += 8.0;
        self.field(
            c,
            R::new(b.x, y, (b.w - 112.0).max(80.0), 24.0),
            pal,
            Field::Filter,
        );
        if self.filter.text().is_empty() && self.focus != Some(Field::Filter) {
            c.text(
                Face::Sans,
                10.0,
                b.x + 8.0,
                y + 6.0,
                Align::Left,
                pal.label,
                0.8,
                "Search tracks",
            );
        }
        let hidden = p.hidden_count();
        self.btn(
            c,
            R::new(b.right() - 104.0, y, 104.0, 24.0),
            pal,
            "SHOW ALL",
            hidden > 0,
            Hit::TracksShowAll,
        );
        y += 32.0;
        // The columns' heads.
        let ex_m = b.right() - 20.0;
        let ex_r = ex_m - 30.0;
        for (x, l) in [(ex_r, "R"), (ex_m, "M")] {
            c.text(Face::Sans, 8.5, x, y, Align::Center, pal.label, 1.0, l);
        }
        c.text(
            Face::Sans,
            8.5,
            b.x + 4.0,
            y,
            Align::Left,
            pal.label,
            1.0,
            &if hidden == 0 {
                format!("{} TRACKS", p.tracks.len())
            } else {
                format!("{} TRACKS, {hidden} HIDDEN", p.tracks.len())
            },
        );
        y += 14.0;
        let list = R::new(b.x, y, b.w, b.bottom() - y);
        w::well(c, list, pal);
        let rows = track_rows(p, self.filter.text());
        if rows.is_empty() {
            c.text(
                Face::Sans,
                10.5,
                list.x + 12.0,
                list.y + 12.0,
                Align::Left,
                pal.label,
                1.0,
                if p.tracks.is_empty() {
                    "No tracks yet."
                } else {
                    "No track by that name."
                },
            );
            return;
        }
        let rh = 24.0;
        let fit = ((list.h - 8.0) / rh).floor().max(1.0) as usize;
        self.sel = self.sel.min(rows.len() - 1);
        if self.sel >= self.scroll + fit {
            self.scroll = self.sel + 1 - fit;
        } else if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(fit));
        for (k, &i) in rows.iter().enumerate().skip(self.scroll).take(fit) {
            let t = &p.tracks[i];
            let rr = R::new(
                list.x + 4.0,
                list.y + 4.0 + (k - self.scroll) as f32 * rh,
                list.w - 8.0,
                rh - 2.0,
            );
            self.hit(rr, Hit::TrackRow(t.id));
            if k == self.sel || ctx.ui.track == Some(t.id) {
                c.rrect(rr, 3.0, pal.accent, if k == self.sel { 0.2 } else { 0.1 });
            }
            let depth = p.depth(t.id).min(6) as f32;
            let mut x = rr.x + 6.0 + depth * 14.0;
            if t.x.folder {
                let ar = R::new(x - 2.0, rr.y, 14.0, rr.h);
                super::super::folders_ui::arrow(c, ar.cx(), ar.cy(), !t.x.collapsed, pal.text);
                self.hit(ar, Hit::TrackFold(t.id));
            }
            x += 14.0;
            let col = super::super::edit::track_color(t.color, pal);
            c.rrect(R::new(x, rr.cy() - 5.0, 10.0, 10.0), 2.0, col, 1.0);
            x += 16.0;
            let dim = t.x.hide != 0 || p.in_closed_folder(t.id);
            let name = super::super::widgets::track_name(t);
            let tag = if t.x.folder {
                format!("FOLDER {}", p.descendants(t.id).len())
            } else {
                match t.kind {
                    crate::model::TrackKind::Bus => "BUS".into(),
                    crate::model::TrackKind::Vca => "VCA".into(),
                    _ => String::new(),
                }
            };
            let room = (ex_r - 18.0 - x).max(20.0);
            let shown = w::fit(
                c,
                Face::Sans,
                10.5,
                room - if tag.is_empty() { 0.0 } else { 60.0 },
                &name,
            );
            w::text_in(
                c,
                R::new(x, rr.y, room, rr.h),
                Face::Sans,
                10.5,
                Align::Left,
                if dim { pal.label } else { pal.text },
                1.0,
                &shown,
            );
            if !tag.is_empty() {
                let tx = x + c.text_width(Face::Sans, 10.5, &shown, 0.0) + 8.0;
                c.text(
                    Face::Sans,
                    8.0,
                    tx,
                    rr.y + 7.0,
                    Align::Left,
                    pal.label,
                    1.0,
                    &tag,
                );
            }
            for (ex, bit) in [(ex_r, HIDE_RECORD), (ex_m, HIDE_MIX)] {
                let er = R::new(ex - 12.0, rr.y, 24.0, rr.h);
                let shown = t.x.hide & bit == 0;
                super::super::folders_ui::eye(
                    c,
                    er.cx(),
                    er.cy(),
                    shown,
                    if shown { pal.text } else { pal.warn },
                );
                self.hit(er, Hit::TrackEye(t.id, bit));
            }
        }
        // 1.11.0 nav: the list's scroll bar (panels.rs, list_bar).
        self.list_bar(c, list, rows.len(), fit, pal);
        if rows.len() > fit {
            c.text(
                Face::Sans,
                8.5,
                list.right() - 14.0,
                list.bottom() - 14.0,
                Align::Right,
                pal.label,
                0.8,
                &format!(
                    "{}-{} OF {}",
                    self.scroll + 1,
                    (self.scroll + fit).min(rows.len()),
                    rows.len()
                ),
            );
        }
    }

    /// What a hit of the TRACKS panel does (true when it was one).
    pub(super) fn tracks_hit(&mut self, h: &Hit, ctx: &Ctx, out: &mut Vec<PanelOut>) -> bool {
        let p = ctx.project;
        match h {
            Hit::TrackRow(id) => {
                if let Some(k) = track_rows(p, self.filter.text())
                    .iter()
                    .position(|i| p.tracks[*i].id == *id)
                {
                    self.sel = k;
                }
                out.push(PanelOut::Select(*id));
            }
            Hit::TrackEye(id, bit) => {
                if let Some(t) = p.track(*id) {
                    let on = t.x.hide & bit == 0;
                    out.push(PanelOut::Op(super::super::folders_ui::hide(t, *bit, on)));
                    if on {
                        out.push(PanelOut::Say(
                            format!(
                                "{} hidden in {} (it still plays)",
                                super::super::widgets::track_name(t),
                                if *bit == HIDE_RECORD { "Record" } else { "Mix" }
                            ),
                            false,
                        ));
                    }
                }
            }
            Hit::TrackFold(id) => {
                if let Some(t) = p.track(*id) {
                    out.push(PanelOut::Op(Op::SetTrack {
                        id: *id,
                        field: crate::ops::TrackField::Collapsed(!t.x.collapsed),
                    }));
                }
            }
            Hit::TracksShowAll => match super::super::folders_ui::show_all(p) {
                Some(op) => {
                    out.push(PanelOut::Op(op));
                    out.push(PanelOut::Say("Every track shown again".into(), false));
                }
                None => out.push(PanelOut::Say("No track is hidden".into(), false)),
            },
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Project, TrackKind};
    use crate::ops::apply;

    #[test]
    fn the_search_keeps_the_folders_around_what_it_finds() {
        let mut p = Project::new("T");
        for n in ["KICK", "SNARE", "BASS"] {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: n.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        let ids: Vec<u32> = p.tracks.iter().take(2).map(|t| t.id).collect();
        apply(
            &mut p,
            &Op::NewFolder {
                ids,
                name: "DRUMS".into(),
                index: None,
            },
        )
        .unwrap();
        assert_eq!(track_rows(&p, "").len(), 4);
        // "sna": SNARE and its folder, in tree order.
        let rows = track_rows(&p, "sna");
        let names: Vec<&str> = rows.iter().map(|i| p.tracks[*i].name.as_str()).collect();
        assert_eq!(names, ["DRUMS", "SNARE"]);
        assert_eq!(track_rows(&p, "bass").len(), 1);
        assert!(track_rows(&p, "zzz").is_empty());
    }
}

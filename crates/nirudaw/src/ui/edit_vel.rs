//! 1.7.0 edit: the velocity lane's gestures beyond painting. A grabbed
//! stem moves the selected velocities together (Alt spreads them around
//! their average, Shift is fine), Ctrl+drag selects the notes in a time
//! span, and ALL DRUMS' lane writes several clips as one undo step. Also
//! the line over the lanes, dragged to size them (kept per track).
//! 1.9.0 edit: a double-clicked stem sets the selection to one velocity,
//! VELOCITY > SET... types it.
use super::super::view::{Action, Ctx, Mouse, MouseEv};
use super::{fit_lanes, Drag, EditView, BAND_START, LANE_MIN, LANE_VEL, STEM_GRAB};
use crate::model::Clip;
use crate::ops::{Op, TrackField};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::textfield::TextEdit;
use niruaudio::gui::theme::Palette;

/// A note of the velocity lane: (clip, note) in its clips.
pub(in crate::ui) type Stem = (usize, usize);

/// A velocity from a lane value (0..1).
pub(super) fn vel_of(v: f32) -> u8 {
    (1.0 + v.clamp(0.0, 1.0) * 126.0).round() as u8
}

impl EditView {
    /// The clips the velocity lane shows, with their tracks: ALL DRUMS'
    /// (one per track of the grid), else the shown one.
    pub(in crate::ui) fn vel_clips(&self, ctx: &Ctx) -> Vec<(u32, Clip)> {
        if self.geo.hits && self.kit {
            let mut v: Vec<(u32, Clip)> = Vec::new();
            for r in self.drum_rows(ctx) {
                let Some(id) = r.clip else {
                    continue;
                };
                if v.iter().any(|(t, c)| *t == r.track && c.id == id) {
                    continue;
                }
                if let Some(c) = self.row_clip(ctx, r.track, Some(id)) {
                    v.push((r.track, c));
                }
            }
            return v;
        }
        match (self.track(ctx), self.clip(ctx)) {
            (Some(t), Some(c)) => vec![(t.id, c.clone())],
            _ => Vec::new(),
        }
    }

    /// The velocity stem nearest x (within `STEM_GRAB` pixels) as (clip,
    /// note) in `clips`, and the notes a drag on it moves: the selection
    /// when it is a selected note's, else the note alone. With notes
    /// selected only their stems grab (`any`: every stem, for the hover).
    pub(in crate::ui) fn stem_at(
        &self,
        ctx: &Ctx,
        clips: &[(u32, Clip)],
        x: f32,
        any: bool,
    ) -> Option<(Stem, Vec<Stem>)> {
        let shown = ctx.ui.edit_clip;
        let mut best: Option<(f32, (usize, usize))> = None;
        for (ci, (_, c)) in clips.iter().enumerate() {
            let Some(t) = c.midi() else {
                continue;
            };
            let mine = Some(c.id) == shown;
            for (i, n) in t.notes.iter().enumerate() {
                if !any && !self.sel.is_empty() && !(mine && self.sel.contains(&i)) {
                    continue;
                }
                // The stem is two pixels wide from its rounded x.
                let d = (self.x_of(c.start + n.0).round() + 1.0 - x).abs();
                if d <= STEM_GRAB && best.is_none_or(|b| d < b.0) {
                    best = Some((d, (ci, i)));
                }
            }
        }
        let (_, grab) = best?;
        let mine = Some(clips[grab.0].1.id) == shown;
        let group = if !self.sel.is_empty() && mine && self.sel.contains(&grab.1) {
            self.sel.iter().map(|&i| (grab.0, i)).collect()
        } else {
            vec![grab]
        };
        Some((grab, group))
    }

    /// A left press in the velocity lane's area: Ctrl selects by time, a
    /// stem moves its notes' velocities, ALL DRUMS paints over its clips
    /// (true: taken; false: paint the shown clip as before).
    pub(in crate::ui) fn vel_down(&mut self, area: R, m: &Mouse, ctx: &Ctx) -> bool {
        let kit = self.geo.hits && self.kit;
        if m.mods.ctrl {
            let prev = if m.mods.shift {
                self.sel.clone()
            } else {
                Vec::new()
            };
            self.drag = Some(Drag::VelBand {
                x0: m.x,
                x1: m.x,
                prev,
                live: false,
            });
            return true;
        }
        let clips = self.vel_clips(ctx);
        // 1.9.0 edit: a double-click on a stem: the grabbed notes all
        // take the velocity the pointer is at, from the press on.
        let same = matches!(m.ev, MouseEv::Down { double: true, .. });
        if !m.mods.shift || same {
            if let Some((grab, group)) = self.stem_at(ctx, &clips, m.x, false) {
                self.drum_work.clear();
                let mut d = Drag::VelRel {
                    x0: m.x,
                    y0: m.y,
                    span: (area.h - 8.0).max(1.0),
                    base: clips,
                    group,
                    grab,
                    kit,
                    shown: None,
                    same,
                };
                if same {
                    self.vel_rel_apply(&mut d, m);
                }
                self.drag = Some(d);
                return true;
            }
        }
        if !kit {
            return false;
        }
        let b = self.beat_at(m.x);
        let v = super::lane_value(LANE_VEL, area, m.y);
        let mut d = Drag::KitVel {
            base: clips,
            start: (b, v),
            last: (b, v),
            line: m.mods.shift,
        };
        self.drum_work.clear();
        self.kit_vel_apply(&mut d, b, v, ctx);
        self.drag = Some(d);
        true
    }

    /// A frame of a velocity lane drag (VelRel, VelBand, KitVel).
    pub(in crate::ui) fn vel_drag(&mut self, d: &mut Drag, m: &Mouse, ctx: &Ctx) {
        match d {
            Drag::VelRel { .. } => self.vel_rel_apply(d, m),
            Drag::VelBand { x0, x1, prev, live } => {
                if !*live && (m.x - *x0).abs() < BAND_START {
                    return;
                }
                *live = true;
                *x1 = m.x;
                let (a, b) = (self.beat_at(x0.min(m.x)), self.beat_at(x0.max(m.x)));
                let mut s = prev.clone();
                if let Some(c) = self.clip(ctx) {
                    if let Some(t) = c.midi() {
                        for (i, n) in t.notes.iter().enumerate() {
                            let at = c.start + n.0;
                            if at >= a && at <= b && !s.contains(&i) {
                                s.push(i);
                            }
                        }
                    }
                }
                s.sort_unstable();
                self.sel = s;
            }
            Drag::KitVel { .. } => {
                if let Some(area) = self.geo.lanes.iter().find(|l| l.0 == LANE_VEL).map(|l| l.2) {
                    let v = super::lane_value(LANE_VEL, area, m.y);
                    let b = self.beat_at(m.x);
                    self.kit_vel_apply(d, b, v, ctx);
                }
            }
            _ => {}
        }
        self.hover = Some((m.x, m.y));
    }

    /// The grabbed velocities from their start: the same change for all
    /// (cut so none leaves 1..127), or with Alt spread around their
    /// average; Shift moves a quarter as fast. After a double-click
    /// (`same`) they all take the velocity at the pointer (Shift: the
    /// grabbed one's, moved a quarter as fast).
    fn vel_rel_apply(&mut self, d: &mut Drag, m: &Mouse) {
        let area = self.geo.lanes.iter().find(|l| l.0 == LANE_VEL).map(|l| l.2);
        let Drag::VelRel {
            y0,
            span,
            base,
            group,
            grab,
            kit,
            shown,
            same,
            ..
        } = d
        else {
            return;
        };
        // Not before the pointer moves: a click is a click.
        if !*same && shown.is_none() && (m.y - *y0).abs() < 2.0 {
            return;
        }
        let mut raw = (*y0 - m.y) / *span * 126.0;
        if m.mods.shift {
            raw *= 0.25;
        }
        let vel = |c: &Clip, i: usize| c.midi().and_then(|t| t.notes.get(i)).map(|n| n.3);
        let olds: Vec<u8> = group
            .iter()
            .filter_map(|&(c, i)| vel(&base[c].1, i))
            .collect();
        let mut clips = base.clone();
        let text = if *same {
            let v = match (m.mods.shift, area) {
                (false, Some(a)) => vel_of(super::lane_value(LANE_VEL, a, m.y)),
                _ => {
                    let v0 = vel(&base[grab.0].1, grab.1).unwrap_or(64) as f32;
                    (v0 + raw).round().clamp(1.0, 127.0) as u8
                }
            };
            for &(ci, i) in group.iter() {
                if let Some(n) = clips[ci].1.midi_mut().and_then(|t| t.notes.get_mut(i)) {
                    n.3 = v;
                }
            }
            format!("VEL {v}")
        } else if m.mods.alt {
            let f = (1.0 + raw / 64.0).max(0.0);
            let mean = olds.iter().map(|&v| v as f32).sum::<f32>() / olds.len().max(1) as f32;
            for (ci, (_, c)) in clips.iter_mut().enumerate() {
                let s: Vec<usize> = group.iter().filter(|g| g.0 == ci).map(|g| g.1).collect();
                if let (false, Some(t)) = (s.is_empty(), c.midi_mut()) {
                    crate::notetools::velocity_spread_around(t, &s, f, mean);
                }
            }
            format!("x{f:.2}")
        } else {
            let dv = crate::notetools::velocity_delta(&olds, raw.round() as i32);
            for &(ci, i) in group.iter() {
                if let Some(n) = clips[ci].1.midi_mut().and_then(|t| t.notes.get_mut(i)) {
                    n.3 = (n.3 as i32 + dv).clamp(1, 127) as u8;
                }
            }
            format!("{dv:+}")
        };
        let news: Vec<u8> = group
            .iter()
            .filter_map(|&(c, i)| vel(&clips[c].1, i))
            .collect();
        let lo = news.iter().copied().min().unwrap_or(1);
        let hi = news.iter().copied().max().unwrap_or(127);
        *shown = Some((text, lo, hi));
        if let Some(v) = vel(&clips[grab.0].1, grab.1) {
            self.last_vel = v;
            if self.geo.hits {
                self.hit_vel = v;
                self.vel_human = false;
            }
        }
        if *kit {
            self.drum_work = clips;
        } else {
            self.preview = clips.into_iter().next().map(|c| c.1);
        }
    }

    /// ALL DRUMS' lane painted freehand (or a line with Shift) from the
    /// last point to (b, v) (absolute beat), over every clip's hits (only
    /// the selected ones when hits are selected).
    fn kit_vel_apply(&mut self, d: &mut Drag, b: f64, v: f32, ctx: &Ctx) {
        let Drag::KitVel {
            base,
            start,
            last,
            line,
        } = d
        else {
            return;
        };
        let from = if *line { *start } else { *last };
        let mut clips = if *line || self.drum_work.is_empty() {
            base.clone()
        } else {
            std::mem::take(&mut self.drum_work)
        };
        let (lo, hi) = if from.0 <= b {
            (from, (b, v))
        } else {
            ((b, v), from)
        };
        let tol = if *line { 1e-9 } else { (4.0 / self.ppb) as f64 };
        let shown = ctx.ui.edit_clip;
        for (_, c) in clips.iter_mut() {
            let mine = Some(c.id) == shown;
            if !self.sel.is_empty() && !mine {
                continue;
            }
            let start = c.start;
            let Some(t) = c.midi_mut() else {
                continue;
            };
            for (i, n) in t.notes.iter_mut().enumerate() {
                if !self.sel.is_empty() && !self.sel.contains(&i) {
                    continue;
                }
                let at = start + n.0;
                if at < lo.0 - tol || at > hi.0 + tol {
                    continue;
                }
                let span = hi.0 - lo.0;
                let f = if span > 1e-9 {
                    ((at - lo.0) / span).clamp(0.0, 1.0) as f32
                } else {
                    1.0
                };
                n.3 = vel_of(lo.1 + (hi.1 - lo.1) * f);
            }
        }
        *last = (b, v);
        self.last_vel = vel_of(v);
        self.hit_vel = self.last_vel;
        self.vel_human = false;
        self.drum_work = clips;
    }

    /// The end of a velocity lane drag: one Op (a Batch over ALL DRUMS'
    /// clips), nothing for a band.
    pub(in crate::ui) fn vel_up(
        &mut self,
        d: Drag,
        preview: Option<Clip>,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        match d {
            // A click on a stem without a move: the velocity where it was
            // clicked, as a click elsewhere in the lane paints it.
            Drag::VelRel {
                x0,
                y0,
                base,
                kit,
                shown: None,
                ..
            } => self.vel_click(x0, y0, base, kit, ctx, out),
            Drag::VelRel { kit: true, .. } | Drag::KitVel { .. } => self.drum_commit(ctx, out),
            Drag::VelRel { .. } => {
                if let Some(c) = preview {
                    self.commit(c, ctx, out);
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn vel_click(
        &mut self,
        x: f32,
        y: f32,
        base: Vec<(u32, Clip)>,
        kit: bool,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let Some(area) = self.geo.lanes.iter().find(|l| l.0 == LANE_VEL).map(|l| l.2) else {
            return;
        };
        let v = super::lane_value(LANE_VEL, area, y);
        let b = self.beat_at(x);
        if kit {
            let mut d = Drag::KitVel {
                base,
                start: (b, v),
                last: (b, v),
                line: false,
            };
            self.drum_work.clear();
            self.kit_vel_apply(&mut d, b, v, ctx);
            self.drum_commit(ctx, out);
            return;
        }
        let Some((_, clip)) = base.into_iter().next() else {
            return;
        };
        let rel = b - clip.start;
        let mut d = Drag::Lane {
            cc: LANE_VEL,
            base: clip,
            start: (rel, v),
            last: (rel, v),
            line: false,
            erase: false,
        };
        self.lane_apply(&mut d, rel, v, ctx);
        if let Some(c) = self.preview.take() {
            self.commit(c, ctx, out);
        }
    }

    // ----- the lanes' height -----

    /// A press on the line over the lanes: its drag sizes them (Alt: the
    /// first lane alone, as its top edge); a double-click gives them the
    /// default heights back.
    pub(in crate::ui) fn split_down(
        &mut self,
        y: f32,
        alt: bool,
        double: bool,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let Some(t) = self.track(ctx) else {
            return false;
        };
        if alt && !self.geo.hits && self.geo.lanes.len() > 1 {
            return self.edge_down(0, y, double, ctx, out);
        }
        if double {
            let mut sets = vec![(None, 0u16)];
            sets.extend(self.lanes_saved(t).1.iter().map(|l| (Some(l.0), 0)));
            self.lanes_send(t.id, &sets, ctx, out);
            out.push(Action::Say("The lanes at their default heights".into()));
            return true;
        }
        let h0: f32 = self.geo.lanes.iter().map(|l| l.2.h).sum();
        self.drag = Some(Drag::LaneSplit {
            y0: y,
            h0,
            track: t.id,
            lane: None,
            max: 0.0,
            moved: false,
        });
        self.lanes_live = Some((t.id, h0));
        true
    }

    /// A press on lane `i`'s top edge: its drag sizes that lane alone;
    /// a double-click gives it the shared height back.
    pub(in crate::ui) fn edge_down(
        &mut self,
        i: usize,
        y: f32,
        double: bool,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let (Some(t), Some(&(cc, _, area))) = (self.track(ctx), self.geo.lanes.get(i)) else {
            return false;
        };
        if double {
            self.lanes_send(t.id, &[(Some(cc), 0)], ctx, out);
            return true;
        }
        let g = &self.geo;
        let others: f32 = g
            .lanes
            .iter()
            .enumerate()
            .filter(|(k, _)| *k != i)
            .map(|(_, l)| l.2.h)
            .sum();
        let rest = g.r.bottom() - g.roll.y;
        self.drag = Some(Drag::LaneSplit {
            y0: y,
            h0: area.h,
            track: t.id,
            lane: Some(cc),
            max: (rest * 0.75 - others).max(LANE_MIN),
            moved: false,
        });
        self.lane_live = Some((t.id, cc, area.h));
        true
    }

    pub(in crate::ui) fn split_drag(&mut self, y: f32, ctx: &Ctx) {
        let Some(Drag::LaneSplit {
            y0,
            h0,
            track,
            lane,
            max,
            moved,
        }) = &mut self.drag
        else {
            return;
        };
        if !*moved && (y - *y0).abs() < 1.0 {
            return;
        }
        *moved = true;
        let g = &self.geo;
        match *lane {
            Some(cc) => {
                let h = (*h0 + (*y0 - y)).min(*max).max(LANE_MIN).round();
                self.lane_live = Some((*track, cc, h));
            }
            None => {
                let rest = g.r.bottom() - g.roll.y;
                let h = fit_lanes(*h0 + (*y0 - y), g.lanes.len().max(1), rest).round();
                self.lanes_live = Some((*track, h));
            }
        }
        self.geo = self.layout(self.geo.r, ctx);
    }

    /// Let go: the track keeps the heights (not an undo step). The line
    /// over the lanes scales the lanes sized on their own with the rest.
    pub(in crate::ui) fn split_up(&mut self, d: Drag, ctx: &Ctx, out: &mut Vec<Action>) {
        let Drag::LaneSplit {
            track,
            lane,
            moved: true,
            ..
        } = d
        else {
            return;
        };
        let Some(t) = ctx.project.track(track) else {
            return;
        };
        let px = |h: f32| h.round().clamp(1.0, 2000.0) as u16;
        let mut sets: Vec<(Option<u8>, u16)> = Vec::new();
        match lane {
            Some(cc) => {
                if let Some((_, _, h)) = self.lane_live {
                    sets.push((Some(cc), px(h)));
                }
            }
            None => {
                let Some((_, total)) = self.lanes_live else {
                    return;
                };
                let saved = self.lanes_saved(t).1;
                let own = |cc: u8| saved.iter().any(|l| l.0 == cc && l.1 > 0);
                let g = &self.geo;
                if g.lanes.iter().any(|l| own(l.0)) {
                    for l in &g.lanes {
                        if own(l.0) {
                            sets.push((Some(l.0), px(l.2.h)));
                        }
                    }
                    if let Some(l) = g.lanes.iter().find(|l| !own(l.0)) {
                        sets.push((None, px(l.2.h * g.lanes.len() as f32)));
                    }
                } else {
                    sets.push((None, px(total)));
                }
            }
        }
        self.lanes_send(track, &sets, ctx, out);
    }

    /// Send lane heights to track `id` (None: the shared `lanes_h`, else
    /// a lane's own; 0 resets), only what changes, and draw them until the
    /// track has them.
    fn lanes_send(
        &mut self,
        id: u32,
        sets: &[(Option<u8>, u16)],
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let Some(t) = ctx.project.track(id) else {
            return;
        };
        let (h0, hs0) = self.lanes_saved(t);
        let mut x = t.x.clone();
        x.lanes_h = h0;
        x.lane_hs = hs0.to_vec();
        for &(lane, v) in sets {
            let field = match lane {
                None if x.lanes_h != v => {
                    x.lanes_h = v;
                    TrackField::LanesH(v)
                }
                Some(cc) if x.lane_h(cc) != v => {
                    x.set_lane_h(cc, v);
                    TrackField::LaneH(cc, v)
                }
                _ => continue,
            };
            out.push(Action::Op(Op::SetTrack { id, field }));
        }
        if (x.lanes_h, &x.lane_hs) != (t.x.lanes_h, &t.x.lane_hs) {
            self.lanes_wait = Some((id, x.lanes_h, x.lane_hs, ctx.version));
        }
        self.geo = self.layout(self.geo.r, ctx);
    }

    // ----- drawing -----

    /// The readout by the pointer in the velocity lane: the change and
    /// range while a stem is dragged, the velocity under the pointer.
    pub(in crate::ui) fn draw_vel_readout(
        &self,
        c: &mut Canvas,
        ctx: &Ctx,
        area: R,
        pal: &Palette,
    ) {
        let Some((x, y)) = self.hover else {
            return;
        };
        let text = match &self.drag {
            Some(Drag::VelRel {
                shown: Some((t, _, _)),
                same: true,
                ..
            }) => t.clone(),
            Some(Drag::VelRel {
                shown: Some((t, lo, hi)),
                ..
            }) => {
                if lo == hi {
                    format!("{t}  {lo}")
                } else {
                    format!("{t}  {lo}..{hi}")
                }
            }
            Some(_) => return,
            None if area.contains(x, y) => {
                let clips = self.vel_clips(ctx);
                let Some(((ci, i), _)) = self.stem_at(ctx, &clips, x, true) else {
                    return;
                };
                let Some(n) = clips[ci].1.midi().and_then(|t| t.notes.get(i)) else {
                    return;
                };
                format!("VEL {}", n.3)
            }
            None => return,
        };
        let size = 9.5;
        let w = c.text_width(Face::Sans, size, &text, 0.0) + 10.0;
        let h = 15.0;
        let bx = (x + 10.0).min(area.right() - w - 2.0).max(area.x + 2.0);
        let by = (y - h - 6.0).clamp(area.y + 1.0, (area.bottom() - h).max(area.y + 1.0));
        let r = R::new(bx, by, w, h);
        let keep = c.clip.replace(area);
        c.rrect(r, 3.0, pal.chassis_hi, 0.95);
        c.rrect_stroke(r, 3.0, pal.accent, 0.9, 1.0);
        c.text(
            Face::Sans,
            size,
            r.cx(),
            r.y + 2.0,
            Align::Center,
            pal.text,
            1.0,
            &text,
        );
        c.clip = keep;
    }

    /// The pointer is on a velocity stem (for the hover readout).
    pub(in crate::ui) fn hover_stem(&self, ctx: &Ctx, x: f32, y: f32) -> Option<(usize, usize)> {
        if !self
            .geo
            .lanes
            .iter()
            .any(|l| l.0 == LANE_VEL && l.2.contains(x, y))
        {
            return None;
        }
        let clips = self.vel_clips(ctx);
        self.stem_at(ctx, &clips, x, true).map(|s| s.0)
    }

    // ----- VELOCITY > SET... (1.9.0 edit) -----

    /// Open the velocity box over `at` (the menu's place): the selected
    /// notes' velocity when they share one, else the first one's.
    pub(in crate::ui) fn open_vel_entry(
        &mut self,
        at: Option<R>,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        out.push(Action::Redraw);
        let Some(t) = self.take(ctx) else {
            return;
        };
        let vels: Vec<u8> = self
            .sel
            .iter()
            .filter_map(|&i| t.notes.get(i).map(|n| n.3))
            .collect();
        let Some(&first) = vels.first() else {
            out.push(Action::Say("Select notes first".into()));
            return;
        };
        let mut ed = TextEdit::new(&first.to_string()).with_max_len(3);
        ed.select_all();
        let g = self.geo.r;
        let (w, h) = (VEL_BOX_W, VEL_BOX_H);
        let a = at.unwrap_or(R::new(g.cx() - w / 2.0, g.cy() - h / 2.0, w, h));
        let x = a.x.min(g.right() - w - 4.0).max(g.x + 4.0);
        let y = a.y.min(g.bottom() - h - 4.0).max(g.y + 4.0);
        self.vel_entry = Some((ed, R::new(x, y, w, h)));
    }

    /// Keys while the velocity is typed: digits, Up/Down a step (Shift
    /// ten, Page Up/Down ten), Enter sets it on every selected note (one
    /// undo step), Escape closes it without a change.
    pub(in crate::ui) fn vel_entry_key(
        &mut self,
        k: &KeyEvent,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let Some((ed, _)) = self.vel_entry.as_mut() else {
            return false;
        };
        out.push(Action::Redraw);
        let step = |ed: &mut TextEdit, d: i32| {
            let v = (ed_value(ed.text()).unwrap_or(64) as i32 + d).clamp(1, 127);
            ed.set_text(&v.to_string());
            ed.select_all();
        };
        match k.key {
            Some(Key::Escape) => self.vel_entry = None,
            Some(Key::Enter) => match ed_value(ed.text()) {
                Some(v) => {
                    self.vel_entry = None;
                    self.vel_set_selected(v, ctx, out);
                }
                None => out.push(Action::Say("Type a velocity 1 to 127".into())),
            },
            Some(Key::Up) => step(ed, if k.shift { 10 } else { 1 }),
            Some(Key::Down) => step(ed, if k.shift { -10 } else { -1 }),
            Some(Key::PageUp) => step(ed, 10),
            Some(Key::PageDown) => step(ed, -10),
            _ => {
                // Only digits go in.
                let digits = k
                    .paste
                    .as_deref()
                    .or(k.text.as_deref())
                    .is_none_or(|t| k.ctrl || k.alt || t.chars().all(|c| c.is_ascii_digit()));
                if digits {
                    super::super::record::edit_key(ed, k);
                }
            }
        }
        true
    }

    /// Every selected note at velocity `v`: one undo step.
    pub(in crate::ui) fn vel_set_selected(&mut self, v: u8, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(mut c) = self.clip(ctx).cloned() else {
            return;
        };
        let sel = self.sel.clone();
        if let Some(t) = c.midi_mut() {
            crate::midiedit::velocity_set(t, &sel, v);
        }
        self.last_vel = v.clamp(1, 127);
        if self.geo.hits {
            self.hit_vel = self.last_vel;
            self.vel_human = false;
        }
        self.commit(c, ctx, out);
        out.push(Action::Say(format!(
            "{} notes at velocity {}",
            sel.len(),
            v.clamp(1, 127)
        )));
    }

    /// The velocity box on top of the view.
    pub(in crate::ui) fn draw_vel_entry(&mut self, c: &mut Canvas, ctx: &Ctx) {
        let Some((ed, r)) = &self.vel_entry else {
            return;
        };
        let pal = ctx.pal;
        let r = *r;
        c.rrect(r.grow(1.0), 4.0, pal.edge, 0.6);
        c.rrect(r, 4.0, pal.chassis_hi, 0.98);
        c.rrect_stroke(r, 4.0, pal.accent, 0.9, 1.0);
        c.text(
            Face::Sans,
            10.0,
            r.x + 10.0,
            r.y + 8.0,
            Align::Left,
            pal.label,
            1.0,
            &format!("VELOCITY  ({} notes)", self.sel.len()),
        );
        let field = R::new(r.x + 10.0, r.y + 24.0, 56.0, 22.0);
        niruaudio::gui::textfield::draw_text_field(
            c,
            field,
            Some(ed),
            "",
            true,
            true,
            Default::default(),
            pal,
        );
        c.text(
            Face::Sans,
            9.0,
            field.right() + 8.0,
            field.y + 6.0,
            Align::Left,
            pal.label,
            1.0,
            "1 to 127  ·  Enter sets  ·  Esc  ·  Up/Down",
        );
    }
}

/// The velocity box's size.
const VEL_BOX_W: f32 = 290.0;
const VEL_BOX_H: f32 = 54.0;

/// A typed velocity, if it is one (1..127).
fn ed_value(t: &str) -> Option<u8> {
    t.trim()
        .parse::<u8>()
        .ok()
        .filter(|v| (1..=127).contains(v))
}

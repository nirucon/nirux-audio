//! The comp strip of the audio clip editor (1.5.0): under the wave of a
//! comped audio clip, which take plays where, and at each comp boundary
//! its crossfade box as in Record's comp lanes. Drag the box to move the
//! boundary, drag its edges for its length (5 to 200 ms), right-click it
//! for lengths and shapes. Every change is one `SetClip`, so an edit
//! group follows it like Record's (`groups::expand`).
use super::edit::EditView;
use super::menu::Menu;
use super::view::{Action, Ctx, Mouse, MouseEv};
use crate::model::Clip;
use crate::ops::Op;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Rgb;

/// The strip's height at the bottom of the wave.
pub const COMP_H: f32 = 26.0;

/// A boundary's crossfade being dragged: `mode` 0 moves the boundary, 1
/// changes its length (`side` the edge, -1 or 1); where it began and
/// where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XfDrag {
    pub clip: u32,
    pub idx: usize,
    pub mode: u8,
    pub side: f32,
    pub x0: f32,
    pub at0: f64,
    pub ms0: f32,
    pub at: f64,
    pub ms: f32,
}

impl EditView {
    /// The comp strip of `clip` (an audio clip with a comp), else None.
    pub(super) fn comp_strip(&self, clip: &Clip) -> Option<R> {
        if clip.is_midi() || clip.comp.len() < 2 {
            return None;
        }
        let roll = self.geo.roll;
        (roll.h > COMP_H * 3.0).then(|| R::new(roll.x, roll.bottom() - COMP_H, roll.w, COMP_H))
    }

    /// Pixels per frame at the clip's start.
    fn px_per_frame(&self, ctx: &Ctx, clip: &Clip) -> f32 {
        self.ppb / ctx.tm.samples_per_beat(clip.start).max(1e-9) as f32
    }

    /// The boundaries' crossfades as drawn: (comp index, x, half width,
    /// ms, curve); the dragged one where it goes.
    pub(super) fn comp_marks(&self, ctx: &Ctx, clip: &Clip) -> Vec<(usize, f32, f32, f32, u8)> {
        if clip.is_midi() || clip.comp.len() < 2 {
            return Vec::new();
        }
        let ppf = self.px_per_frame(ctx, clip);
        let mut v = Vec::with_capacity(clip.comp.len());
        for i in 1..clip.comp.len() {
            let mut at = clip.comp[i].0;
            let (mut ms, curve) = crate::comp::xf_of(clip, at);
            if let Some(d) = self.au.xf.filter(|d| d.clip == clip.id && d.idx == i) {
                at = d.at;
                ms = d.ms;
            }
            let x = self.x_of_frame(ctx, clip, at);
            let hw = (ms / 1000.0 * ctx.tm.rate as f32 * ppf * 0.5).max(1.5);
            v.push((i, x, hw, ms, curve));
        }
        v
    }

    /// The strip under the wave: each comp section in its take's colour
    /// with its take number, then the crossfade boxes.
    pub(super) fn draw_comp_strip(&self, c: &mut Canvas, ctx: &Ctx, clip: &Clip, tcol: Rgb) {
        let Some(s) = self.comp_strip(clip) else {
            return;
        };
        let pal = ctx.pal;
        c.rect(s, Rgb::BLACK, if pal.light { 0.12 } else { 0.45 });
        c.rect(R::new(s.x, s.y, s.w, 1.0), pal.edge, 1.0);
        for (a, b, take) in crate::comp::sections(clip) {
            let xa = self.x_of_frame(ctx, clip, a).max(s.x);
            let xb = self.x_of_frame(ctx, clip, b).min(s.right());
            if xb <= xa {
                continue;
            }
            let col = crate::taketools::info(clip, take)
                .color
                .map(|k| super::widgets::track_color(k, pal))
                .unwrap_or(tcol);
            let r = R::new(xa, s.y + 3.0, xb - xa, s.h - 6.0);
            c.rect(r, col, if take % 2 == 0 { 0.42 } else { 0.26 });
            let t = format!("TAKE {}", take + 1);
            if c.text_width(Face::Sans, 8.0, &t, 0.0) + 10.0 < r.w {
                c.text(
                    Face::Sans,
                    8.0,
                    r.x + 5.0,
                    r.y + 4.0,
                    Align::Left,
                    pal.text,
                    0.95,
                    &t,
                );
            }
        }
        for (i, x, hw, ms, curve) in self.comp_marks(ctx, clip) {
            if x + hw < s.x || x - hw > s.right() {
                continue;
            }
            let hot = self.au.xf.is_some_and(|d| d.clip == clip.id && d.idx == i);
            super::xfbox::draw(c, pal, x, hw, s, ms, curve, hot, pal.text);
        }
    }

    /// A press on the comp strip: a drag of a crossfade or, with the
    /// right button, its menu. True when taken.
    pub(super) fn comp_down(
        &mut self,
        clip: &Clip,
        button: u8,
        x: f32,
        y: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        let Some(s) = self.comp_strip(clip) else {
            return false;
        };
        if !s.contains(x, y) {
            return false;
        }
        let Some((idx, mode, side)) = super::xfbox::hit(&self.comp_marks(ctx, clip), x) else {
            // The strip itself: a click says what it is.
            out.push(Action::Say(
                "the comp: drag a crossfade box to move it, its edges for its length".into(),
            ));
            return true;
        };
        let at = clip.comp[idx].0;
        let (ms, curve) = crate::comp::xf_of(clip, at);
        if button == 3 {
            let rows = super::clipmenu::xf_rows(at, ms, curve);
            self.au.menu = Some(Menu::titled(
                &format!("CROSSFADE {ms:.0} MS"),
                rows,
                x + 2.0,
                y + 2.0,
                self.geo.r,
            ));
            out.push(Action::Redraw);
            return true;
        }
        if button == 1 {
            self.au.xf = Some(XfDrag {
                clip: clip.id,
                idx,
                mode,
                side,
                x0: x,
                at0: at,
                ms0: ms,
                at,
                ms,
            });
            out.push(Action::Say(if mode == 0 {
                "drag the comp boundary; its crossfade moves along".into()
            } else {
                "drag the crossfade's edge: 5 to 200 ms".into()
            }));
            out.push(Action::Redraw);
        }
        true
    }

    /// The mouse while a crossfade is dragged (true: taken).
    pub(super) fn comp_drag(&mut self, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        let Some(mut d) = self.au.xf else {
            return false;
        };
        match m.ev {
            MouseEv::Drag => {
                let Some(clip) = self.clip(ctx).filter(|c| c.id == d.clip) else {
                    self.au.xf = None;
                    return true;
                };
                let ppf = self.px_per_frame(ctx, clip).max(1e-6);
                let frames = (m.x - d.x0) / ppf;
                if d.mode == 0 {
                    d.at = (d.at0 + frames as f64).max(1.0);
                } else {
                    let delta = d.side * 2.0 * frames / ctx.tm.rate as f32 * 1000.0;
                    d.ms = (d.ms0 + delta).clamp(crate::comp::XF_MIN_MS, crate::comp::XF_MAX_MS);
                }
                self.au.xf = Some(d);
                out.push(Action::Redraw);
            }
            MouseEv::Up { .. } => {
                self.au.xf = None;
                if let Some(n) = xf_commit(ctx, d) {
                    let say = if d.mode == 0 {
                        "comp boundary moved".to_string()
                    } else {
                        format!("crossfade {:.0} ms", d.ms)
                    };
                    out.push(Action::Say(say));
                    out.push(Action::Op(Op::SetClip { clip: n }));
                }
                out.push(Action::Redraw);
            }
            _ => {}
        }
        true
    }
}

/// The clip after a crossfade drag, if it changed (as Record's).
pub fn xf_commit(ctx: &Ctx, d: XfDrag) -> Option<Clip> {
    let (_, c) = ctx.project.find_clip(d.clip)?;
    let mut n = (**c).clone();
    if d.mode == 0 {
        let gap = (d.ms as f64 / 1000.0 * ctx.tm.rate).max(2.0);
        crate::comp::move_boundary(&mut n, d.idx, d.at, gap);
    } else {
        let a = n.comp.get(d.idx).map(|s| s.0).unwrap_or(0.0);
        let (_, cv) = crate::comp::xf_of(&n, a);
        crate::comp::set_xf(&mut n, a, d.ms, cv);
    }
    (n != **c).then_some(n)
}

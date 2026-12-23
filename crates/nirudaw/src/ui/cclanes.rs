//! The controller lane menu in Edit (a right click on a lane's name):
//! which controller the lane shows (the instrument's own knob names for
//! K1 to K8), shapes written over the loop or the whole clip (RAMP UP,
//! RAMP DOWN, SINE, DRIFT with a period), THIN POINTS and CLEAR LANE.
//! Each edit is one undo step. A child of the Edit view.
use super::super::menu::{Menu, Out, Row};
use super::super::shapes::Shape;
use super::super::view::{Action, Ctx};
use super::{lane_name, EditView, LANE_ORDER, LANE_VEL};
use crate::model::{clip_end, CC_PROGRAM};

/// What a row of the lane menu does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LaneAct {
    /// Show this controller in the lane.
    Show(u8),
    /// Write a shape: kind, from, to (RAMP), period in bars.
    Shape(Shape, f32, f32, u32),
    Thin,
    Clear,
    Close,
}

/// The controllers the lane can show, in the menu's order.
pub fn choices() -> Vec<u8> {
    let mut v: Vec<u8> = LANE_ORDER.to_vec();
    if !v.contains(&CC_PROGRAM) {
        v.push(CC_PROGRAM);
    }
    v.push(crate::model::CC_POLY);
    v
}

/// `f` on lane `cc` of `t` (POLY AT: the lane of the chosen note's key;
/// None when no key is chosen).
fn lane_do<R>(
    t: &mut crate::model::MidiTake,
    cc: u8,
    sel: &[usize],
    f: impl FnOnce(&mut crate::model::MidiTake) -> R,
) -> Option<R> {
    if cc != crate::model::CC_POLY {
        return Some(f(t));
    }
    let k = super::poly_focus(t, sel)?;
    Some(t.with_poly(k, f))
}

impl EditView {
    /// A right click on lane `i`'s name.
    pub(super) fn open_lane_menu(
        &mut self,
        i: usize,
        x: f32,
        y: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) {
        let Some(&cc) = self.lanes.get(i) else {
            return;
        };
        let knobs = self.entry(ctx).map(|e| e.hw_knobs).unwrap_or(&[]);
        let show: Vec<Row<LaneAct>> = choices()
            .into_iter()
            .map(|c| {
                Row::when(
                    lane_name(c, knobs),
                    c == cc || !self.lanes.contains(&c),
                    LaneAct::Show(c),
                )
                .ticked(c == cc)
            })
            .collect();
        let mut rows = vec![Row::sub("SHOW", show)];
        if cc != LANE_VEL {
            let has = self
                .take(ctx)
                .and_then(|t| {
                    if cc == crate::model::CC_POLY {
                        super::poly_focus(t, &self.sel).and_then(|k| t.poly_lane(k))
                    } else {
                        t.lane(cc)
                    }
                })
                .is_some_and(|l| !l.points.is_empty());
            rows.push(Row::Sep);
            rows.push(Row::item(
                "RAMP UP",
                LaneAct::Shape(Shape::Ramp, 0.0, 1.0, 0),
            ));
            rows.push(Row::item(
                "RAMP DOWN",
                LaneAct::Shape(Shape::Ramp, 1.0, 0.0, 0),
            ));
            let periods = |s: Shape| -> Vec<(String, LaneAct)> {
                [1u32, 2, 4, 8]
                    .iter()
                    .map(|b| {
                        (
                            format!("{b} BAR{}", if *b == 1 { "" } else { "S" }),
                            LaneAct::Shape(s, 0.0, 1.0, *b),
                        )
                    })
                    .collect()
            };
            rows.push(Row::chips("SINE", periods(Shape::Sine), None));
            rows.push(Row::chips("DRIFT", periods(Shape::Drift), None));
            rows.push(Row::Sep);
            rows.push(Row::when("THIN POINTS", has, LaneAct::Thin));
            rows.push(Row::when("CLEAR LANE", has, LaneAct::Clear));
        }
        rows.push(Row::Sep);
        rows.push(Row::item("CLOSE LANE", LaneAct::Close));
        let title = format!("{} · {}", lane_name(cc, knobs), self.shape_span_name(ctx));
        self.lane_menu = Some((i, Menu::titled(&title, rows, x + 2.0, y + 2.0, self.geo.r)));
        out.push(Action::Redraw);
    }

    /// Where shapes go: the loop where it overlaps the clip, else the
    /// whole clip (beats from the clip start).
    fn shape_span(&self, ctx: &Ctx) -> Option<(f64, f64)> {
        let c = self.clip(ctx)?;
        let (s, e) = (c.start, clip_end(c, ctx.tm));
        let l = &ctx.project.looping;
        if l.on && l.end > s + 1e-9 && l.start < e - 1e-9 {
            Some((l.start.max(s) - s, l.end.min(e) - s))
        } else {
            Some((0.0, e - s))
        }
    }

    fn shape_span_name(&self, ctx: &Ctx) -> &'static str {
        let Some(c) = self.clip(ctx) else {
            return "";
        };
        let l = &ctx.project.looping;
        if l.on && l.end > c.start && l.start < clip_end(c, ctx.tm) {
            "SHAPES FILL THE LOOP"
        } else {
            "SHAPES FILL THE CLIP"
        }
    }

    pub(super) fn lane_menu_out(&mut self, o: Out<LaneAct>, ctx: &Ctx, out: &mut Vec<Action>) {
        out.push(Action::Redraw);
        match o {
            Out::Keep => {}
            Out::Close => self.lane_menu = None,
            Out::Pick(a) => {
                let i = self.lane_menu.take().map(|m| m.0).unwrap_or(0);
                self.lane_act(i, a, ctx, out);
            }
        }
    }

    fn lane_act(&mut self, i: usize, a: LaneAct, ctx: &Ctx, out: &mut Vec<Action>) {
        let Some(&cc) = self.lanes.get(i) else {
            return;
        };
        match a {
            LaneAct::Show(c) => {
                if let Some(l) = self.lanes.get_mut(i) {
                    *l = c;
                }
            }
            LaneAct::Close => {
                self.lanes.remove(i);
            }
            LaneAct::Shape(kind, from, to, bars) => {
                let (Some((a, b)), Some(mut clip)) =
                    (self.shape_span(ctx), self.clip(ctx).cloned())
                else {
                    return;
                };
                let period = ctx.tm.bar_len(clip.start + a) * bars.max(1) as f64;
                let seed = (clip.id as u64) << 8 | cc as u64;
                let pts = crate::ccshape::shape(cc, kind, (a, b), (from, to), period, seed);
                if let Some(t) = clip.midi_mut() {
                    lane_do(t, cc, &self.sel, |t| {
                        crate::ccshape::write(t.lane_mut(cc), pts)
                    });
                }
                self.commit(clip, ctx, out);
            }
            LaneAct::Thin => {
                let Some(mut clip) = self.clip(ctx).cloned() else {
                    return;
                };
                let mut n = 0;
                if let Some(t) = clip.midi_mut() {
                    n = lane_do(t, cc, &self.sel, |t| crate::ccshape::thin(t.lane_mut(cc)))
                        .unwrap_or(0);
                }
                if n > 0 {
                    self.commit(clip, ctx, out);
                }
                out.push(Action::Say(format!("{n} points thinned out")));
            }
            LaneAct::Clear => {
                let Some(mut clip) = self.clip(ctx).cloned() else {
                    return;
                };
                if let Some(t) = clip.midi_mut() {
                    lane_do(t, cc, &self.sel, |t| {
                        t.cc.retain(|l| l.cc != cc || l.key.is_some())
                    });
                }
                self.commit(clip, ctx, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CcLane, Clip};
    use crate::ops::Op;
    use crate::ui::edit_tests::{demo, tmpdir, MELODY};
    use crate::ui::view::{Mods, Mouse, MouseEv, View};
    use niruaudio::gui::canvas::R;

    const AT: R = R::new(0.0, 0.0, 1366.0, 700.0);

    fn set_clip(out: &[Action]) -> Vec<Clip> {
        out.iter()
            .filter_map(|a| match a {
                Action::Op(Op::SetClip { clip }) => Some(clip.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_lane_menu_shapes_thins_and_clears_one_step_each() {
        let d = tmpdir("cclanes");
        let mut fx = demo(&d);
        fx.p.looping.on = false;
        let mut v = EditView::new();
        let mut out = Vec::new();
        let mv = Mouse {
            ev: MouseEv::Move,
            x: 1.0,
            y: 1.0,
            mods: Mods::default(),
        };
        v.mouse(&mv, AT, &fx.ctx(), &mut out);
        let i = v
            .lanes
            .iter()
            .position(|&c| c == 1)
            .expect("mod wheel lane");
        let (_, label, _) = v.geo.lanes.iter().copied().find(|l| l.0 == 1).unwrap();
        let rc = Mouse {
            ev: MouseEv::Down {
                button: 3,
                double: false,
            },
            x: label.x + 20.0,
            y: label.y + 8.0,
            mods: Mods::default(),
        };
        out.clear();
        v.mouse(&rc, AT, &fx.ctx(), &mut out);
        assert!(
            v.lane_menu.as_ref().is_some_and(|m| m.0 == i),
            "a right click opens the lane menu"
        );
        assert_eq!(v.lanes[i], 1, "and does not change the lane");
        v.lane_menu = None;

        // RAMP UP over the whole clip: one SetClip, values rising 0 -> 1.
        out.clear();
        v.lane_act(
            i,
            LaneAct::Shape(Shape::Ramp, 0.0, 1.0, 0),
            &fx.ctx(),
            &mut out,
        );
        let c = set_clip(&out);
        assert_eq!(c.len(), 1);
        let end = clip_end(&c[0], &fx.tm) - c[0].start;
        let l = c[0].midi().unwrap().lane(1).unwrap().clone();
        assert_eq!(l.points.first().unwrap(), &(0.0, 0.0));
        assert!((l.points.last().unwrap().0 - end).abs() < 1e-6);
        assert!(
            (l.points.last().unwrap().1 - 1.0).abs() < 1e-6,
            "{:?} end {end}",
            &l.points[l.points.len().saturating_sub(4)..]
        );
        assert!(l.points.windows(2).all(|w| w[1].1 > w[0].1));
        fx.apply(&out);

        // THIN: a dense hand-drawn wobble loses most of its points.
        let mut clip = fx.clip(MELODY).clone();
        let t = clip.midi_mut().unwrap();
        t.cc.retain(|l| l.cc != 1);
        t.cc.push(CcLane {
            cc: 1,
            key: None,
            points: (0..500)
                .map(|k| (k as f64 * 0.01, 0.5 + (k as f32 * 0.002).min(0.3)))
                .collect(),
        });
        fx.apply(&[Action::Op(Op::SetClip { clip })]);
        v.pending = None;
        out.clear();
        v.lane_act(i, LaneAct::Thin, &fx.ctx(), &mut out);
        let c = set_clip(&out);
        assert_eq!(c.len(), 1);
        let n = c[0].midi().unwrap().lane(1).unwrap().points.len();
        assert!(n < 60, "{n} points left");
        fx.apply(&out);
        v.pending = None;

        // CLEAR LANE takes the controller away.
        out.clear();
        v.lane_act(i, LaneAct::Clear, &fx.ctx(), &mut out);
        let c = set_clip(&out);
        assert!(c[0].midi().unwrap().lane(1).is_none());

        // SHOW: the lane shows program changes.
        v.lane_act(i, LaneAct::Show(CC_PROGRAM), &fx.ctx(), &mut out);
        assert_eq!(v.lanes[i], CC_PROGRAM);
        assert_eq!(lane_name(CC_PROGRAM, &[]), "PROGRAM");
        let _ = std::fs::remove_dir_all(d);
    }
}

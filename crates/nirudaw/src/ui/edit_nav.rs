//! 1.11.0 nav: the Edit view's scroll bars and its follow pause.
//!
//! - Under the roll (MIDI) or the wave (audio): a horizontal bar when the
//!   clip (with a little room on both sides) does not fit the view.
//! - At the roll's right: a vertical bar over the 128 keys (or the
//!   scale's rows), and in drum mode (1.16.1) over the drum rows when
//!   they do not all fit.
//! - The thumbs drag, the troughs page, the bars light under the mouse
//!   (ui/scrollbar.rs).
//! - Scrolling or zooming by hand while playing pauses following until
//!   play starts again or FOLLOW (F) is pressed.
use super::edit::EditView;
use super::scrollbar::{Bar, Hit, THICK};
use super::view::{Action, Ctx, Mouse, MouseEv};
use crate::model::clip_end;
use niruaudio::gui::canvas::{Canvas, R};

/// A drag on one of the Edit view's bars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NavDrag {
    pub vertical: bool,
    pub grab: f32,
    /// The horizontal bar's start (beats) as it was at the press.
    pub lo: f64,
    /// The bar as it was at the press (its range stays put while dragged).
    pub bar: Bar,
}

impl EditView {
    /// The horizontal bar and the beat its range starts at.
    pub(super) fn hbar(&self, ctx: &Ctx) -> Option<(Bar, f64)> {
        let c = self.clip(ctx)?;
        let roll = self.geo.roll;
        if roll.w <= 40.0 || roll.h <= 2.0 * THICK {
            return None;
        }
        let end = clip_end(c, ctx.tm);
        let len = (end - c.start).max(1.0);
        let (a, b) = ((c.start - len * 0.04).max(-1.0), end + len * 0.04);
        let view = (roll.w / self.ppb.max(1e-3)) as f64;
        // Only when the clip is not all in view (a view scrolled past it
        // still gets its way back).
        if self.scroll_b <= c.start + 1e-6 && self.scroll_b + view >= end - 1e-6 {
            return None;
        }
        let lo = a.min(self.scroll_b);
        let hi = b.max(self.scroll_b + view);
        let w = roll.w
            - 4.0
            - if self.vbar().is_some() {
                THICK + 1.0
            } else {
                0.0
            };
        let bar = Bar::new(
            R::new(roll.x + 2.0, roll.bottom() - THICK - 1.0, w, THICK),
            false,
            hi - lo,
            view,
            self.scroll_b - lo,
        );
        bar.needed().then_some((bar, lo))
    }

    /// The vertical bar: the piano roll's keys, or drum mode's rows
    /// (not in the audio editor).
    pub(super) fn vbar(&self) -> Option<Bar> {
        if self.geo.audio {
            return None;
        }
        let roll = self.geo.roll;
        if roll.h <= 40.0 {
            return None;
        }
        if self.geo.hits {
            let bar = Bar::new(
                R::new(
                    roll.right() - THICK - 1.0,
                    roll.y + 2.0,
                    THICK,
                    roll.h - 4.0,
                ),
                true,
                self.drum_n as f64,
                self.drum_visible() as f64,
                self.drum_scroll as f64,
            );
            return bar.needed().then_some(bar);
        }
        let bar = Bar::new(
            R::new(
                roll.right() - THICK - 1.0,
                roll.y + 2.0,
                THICK,
                roll.h - 4.0,
            ),
            true,
            self.n_rows() as f64,
            (roll.h / self.row_h.max(1.0)) as f64,
            self.scroll_rows as f64,
        );
        bar.needed().then_some(bar)
    }

    pub(super) fn nav_draw(&self, c: &mut Canvas, ctx: &Ctx) {
        let held = self.nav_drag.map(|d| d.vertical);
        if let Some(b) = self.vbar() {
            b.draw(c, ctx.pal, self.nav_hot == Some(true) || held == Some(true));
        }
        if let Some((b, _)) = self.hbar(ctx) {
            b.draw(
                c,
                ctx.pal,
                self.nav_hot == Some(false) || held == Some(false),
            );
        }
    }

    /// Which bar is at (x, y): true for the vertical one.
    fn nav_at(&self, ctx: &Ctx, x: f32, y: f32) -> Option<bool> {
        if self.vbar().is_some_and(|b| b.at.grow(1.5).contains(x, y)) {
            return Some(true);
        }
        if self
            .hbar(ctx)
            .is_some_and(|(b, _)| b.at.grow(1.5).contains(x, y))
        {
            return Some(false);
        }
        None
    }

    /// The bars' mouse: a press on a bar, its drag and release; a move
    /// lights the bar under the mouse (and goes on to the rest).
    pub(super) fn nav_mouse(&mut self, m: &Mouse, ctx: &Ctx, out: &mut Vec<Action>) -> bool {
        match m.ev {
            MouseEv::Down { button: 1, .. } => {
                let Some(vertical) = self.nav_at(ctx, m.x, m.y) else {
                    return false;
                };
                let (bar, lo) = if vertical {
                    match self.vbar() {
                        Some(b) => (b, 0.0),
                        None => return false,
                    }
                } else {
                    match self.hbar(ctx) {
                        Some(b) => b,
                        None => return false,
                    }
                };
                let (px, py) = (
                    m.x.clamp(bar.at.x, bar.at.right() - 0.01),
                    m.y.clamp(bar.at.y, bar.at.bottom() - 0.01),
                );
                if let Some((hit, pos)) = bar.press(px, py) {
                    self.nav_set(vertical, lo, pos);
                    if !vertical {
                        self.hand_scrolled(ctx);
                    }
                    if let Hit::Thumb { grab } = hit {
                        self.nav_drag = Some(NavDrag {
                            vertical,
                            grab,
                            lo,
                            bar,
                        });
                    }
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Drag => {
                let Some(d) = self.nav_drag else {
                    return false;
                };
                let p = if d.vertical { m.y } else { m.x };
                let pos = d.bar.drag_to(p, d.grab);
                self.nav_set(d.vertical, d.lo, pos);
                if !d.vertical {
                    self.hand_scrolled(ctx);
                }
                out.push(Action::Redraw);
                true
            }
            MouseEv::Up { .. } => {
                if self.nav_drag.take().is_some() {
                    out.push(Action::Redraw);
                    return true;
                }
                false
            }
            MouseEv::Move => {
                let hot = self.nav_at(ctx, m.x, m.y);
                if hot != self.nav_hot {
                    self.nav_hot = hot;
                    out.push(Action::Redraw);
                }
                false
            }
            MouseEv::Leave => {
                if self.nav_hot.take().is_some() {
                    out.push(Action::Redraw);
                }
                false
            }
            _ => false,
        }
    }

    /// Smooth scrolling (a touchpad): the roll or the wave moves by the
    /// delta; Ctrl zooms the time (Ctrl+Shift the rows) smoothly at the
    /// mouse. Over the header, and with Alt (the wave's height), it comes
    /// as whole wheel clicks (false).
    pub(super) fn smooth(
        &mut self,
        m: &Mouse,
        dx: f32,
        dy: f32,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> bool {
        if m.mods.alt || self.geo.items.iter().any(|(_, r)| r.contains(m.x, m.y)) {
            return false;
        }
        let d = if dy != 0.0 { dy } else { dx };
        if m.mods.ctrl && m.mods.shift && !self.geo.audio {
            self.zoom_y(1.15f32.powf(d), m.y);
        } else if m.mods.ctrl {
            self.zoom_x(1.2f32.powf(d), m.x);
            self.hand_scrolled(ctx);
        } else {
            let in_roll = self.geo.keys.union(&self.geo.roll).contains(m.x, m.y);
            if dx != 0.0 {
                self.scroll_b += (dx * 60.0 / self.ppb) as f64;
                self.hand_scrolled(ctx);
            }
            if dy != 0.0 {
                if self.geo.audio || m.mods.shift || !in_roll {
                    self.scroll_b -= (dy * 60.0 / self.ppb) as f64;
                    self.hand_scrolled(ctx);
                } else if self.geo.hits {
                    // 1.16.1: drum mode scrolls its rows (as the wheel).
                    self.drum_scroll_by(-dy * super::drum::WHEEL_ROWS, ctx);
                } else {
                    self.scroll_rows -= dy * 3.0;
                }
            }
        }
        self.clamp_rows();
        self.glide = None;
        out.push(Action::Redraw);
        true
    }

    fn nav_set(&mut self, vertical: bool, lo: f64, pos: f64) {
        if vertical && self.geo.hits {
            self.drum_scroll_to(pos as f32);
        } else if vertical {
            self.scroll_rows = pos as f32;
        } else {
            self.scroll_b = lo + pos;
        }
        self.glide = None;
    }

    /// The view was scrolled or zoomed along the time by hand: while
    /// playing with FOLLOW on, following waits until play starts again.
    pub(super) fn hand_scrolled(&mut self, ctx: &Ctx) {
        if ctx.status.playing && self.follow {
            self.follow_paused = true;
        }
    }

    /// FOLLOW on or off (F, or the header's FOLLOW); either way a pause
    /// ends.
    pub(super) fn toggle_follow(&mut self) {
        self.follow = !self.follow;
        self.follow_paused = false;
    }

    /// Whether the view pages with the playhead now (a new start of play
    /// ends a pause).
    pub(super) fn following(&mut self, ctx: &Ctx) -> bool {
        let playing = ctx.status.playing;
        if playing && !self.was_playing {
            self.follow_paused = false;
        }
        self.was_playing = playing;
        self.follow && playing && !self.follow_paused
    }
}

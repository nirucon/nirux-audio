//! 1.11.0 nav: the slim scroll bar every view shares (Mix's channels,
//! Record's tracks, the editors, long lists). Pure geometry plus one draw:
//! the view keeps its own scroll value and asks the bar where the thumb
//! is, what a press hit and where a drag takes the scroll.
//!
//! - The thumb's length shows how much of the whole is in view.
//! - A press on the thumb drags it (the grab point stays under the mouse).
//! - A press in the trough pages one view towards the press.
//! - The bar is only there when the content does not fit.
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::theme::{Palette, Rgb};

/// The bar's thickness (logical pixels): slim enough for 1366x768.
pub const THICK: f32 = 7.0;
/// The shortest thumb, so it stays easy to grab in a long session.
pub const MIN_THUMB: f32 = 18.0;

/// One scroll bar: where it sits, which way it runs and what it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// The trough.
    pub at: R,
    pub vertical: bool,
    /// The content's whole length (any unit: pixels, beats, rows).
    pub total: f64,
    /// How much of it is in view (same unit).
    pub view: f64,
    /// The scroll: the content at the view's start (same unit).
    pub pos: f64,
}

/// What a press on the bar hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// The thumb, `grab` pixels from its start.
    Thumb { grab: f32 },
    /// The trough before the thumb (page back).
    Before,
    /// The trough after the thumb (page on).
    After,
}

impl Bar {
    pub fn new(at: R, vertical: bool, total: f64, view: f64, pos: f64) -> Bar {
        Bar {
            at,
            vertical,
            total,
            view,
            pos,
        }
    }

    /// Whether the content is longer than the view (the bar is shown).
    pub fn needed(&self) -> bool {
        self.view > 0.0 && self.total > self.view * (1.0 + 1e-4)
    }

    /// The largest scroll.
    pub fn max_pos(&self) -> f64 {
        (self.total - self.view).max(0.0)
    }

    fn len(&self) -> f32 {
        if self.vertical {
            self.at.h
        } else {
            self.at.w
        }
    }

    fn start(&self) -> f32 {
        if self.vertical {
            self.at.y
        } else {
            self.at.x
        }
    }

    /// The thumb's length and offset from the trough's start (pixels).
    fn thumb_span(&self) -> (f32, f32) {
        let len = self.len();
        if !self.needed() || len <= 0.0 {
            return (len.max(0.0), 0.0);
        }
        let k = (self.view / self.total).clamp(0.0, 1.0) as f32;
        let tl = (len * k).max(MIN_THUMB.min(len));
        let free = (len - tl).max(0.0);
        let f = (self.pos / self.max_pos().max(1e-12)).clamp(0.0, 1.0) as f32;
        (tl, free * f)
    }

    /// The thumb's rectangle.
    pub fn thumb(&self) -> R {
        let (tl, off) = self.thumb_span();
        if self.vertical {
            R::new(self.at.x, self.at.y + off, self.at.w, tl)
        } else {
            R::new(self.at.x + off, self.at.y, tl, self.at.h)
        }
    }

    /// What a press at (x, y) hits (None: outside, or no bar).
    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if !self.needed() || !self.at.contains(x, y) {
            return None;
        }
        let t = self.thumb();
        let (p, t0, tl) = if self.vertical {
            (y, t.y, t.h)
        } else {
            (x, t.x, t.w)
        };
        Some(if p < t0 {
            Hit::Before
        } else if p >= t0 + tl {
            Hit::After
        } else {
            Hit::Thumb { grab: p - t0 }
        })
    }

    /// The scroll one page back (`dir` < 0) or on, kept in range (a page
    /// is nine tenths of the view, so a little stays in sight).
    pub fn page(&self, dir: i32) -> f64 {
        let step = self.view * 0.9 * dir.signum() as f64;
        (self.pos + step).clamp(0.0, self.max_pos())
    }

    /// The scroll with the thumb's grab point at `p` (the mouse's x or y).
    pub fn drag_to(&self, p: f32, grab: f32) -> f64 {
        let (tl, _) = self.thumb_span();
        let free = (self.len() - tl).max(1e-3);
        let f = ((p - grab - self.start()) / free).clamp(0.0, 1.0) as f64;
        f * self.max_pos()
    }

    /// The scroll after a press: a page for the trough, the same for the
    /// thumb (the drag moves it).
    pub fn press(&self, x: f32, y: f32) -> Option<(Hit, f64)> {
        let h = self.hit(x, y)?;
        let pos = match h {
            Hit::Before => self.page(-1),
            Hit::After => self.page(1),
            Hit::Thumb { .. } => self.pos,
        };
        Some((h, pos))
    }

    /// Draw it (only when needed): a dark trough, a lighter thumb that
    /// lights in the accent while `hot` (hovered or dragged).
    pub fn draw(&self, c: &mut Canvas, pal: &Palette, hot: bool) {
        if !self.needed() {
            return;
        }
        let rad = (if self.vertical { self.at.w } else { self.at.h } * 0.5).min(3.5);
        c.rrect(self.at, rad, Rgb::BLACK, 0.38);
        let t = self.thumb();
        let t = R::new(
            t.x + 1.0,
            t.y + 1.0,
            (t.w - 2.0).max(1.0),
            (t.h - 2.0).max(1.0),
        );
        let (col, a) = if hot {
            (pal.accent, 0.95)
        } else {
            (pal.label, 0.75)
        };
        c.rrect(t, (rad - 1.0).max(1.0), col, a);
    }
}

/// A drag on a bar in progress: the grab point inside the thumb.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarDrag {
    pub grab: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(total: f64, view: f64, pos: f64) -> Bar {
        Bar::new(R::new(10.0, 100.0, 200.0, THICK), false, total, view, pos)
    }

    #[test]
    fn only_shown_when_the_content_does_not_fit() {
        assert!(!h(100.0, 100.0, 0.0).needed());
        assert!(!h(80.0, 100.0, 0.0).needed());
        assert!(h(101.0, 100.0, 0.0).needed());
        assert_eq!(h(80.0, 100.0, 0.0).hit(50.0, 102.0), None);
    }

    #[test]
    fn the_thumb_shows_how_much_is_in_view() {
        let b = h(400.0, 100.0, 0.0);
        assert!((b.thumb().w - 50.0).abs() < 1e-3);
        assert!((b.thumb().x - 10.0).abs() < 1e-3);
        let end = h(400.0, 100.0, 300.0);
        assert!((end.thumb().right() - 210.0).abs() < 1e-3);
        // A huge session keeps a thumb you can grab.
        assert!(h(1.0e6, 100.0, 0.0).thumb().w >= MIN_THUMB);
    }

    #[test]
    fn the_trough_pages_and_the_thumb_drags() {
        let b = h(400.0, 100.0, 100.0);
        let t = b.thumb();
        assert_eq!(b.hit(t.x + 5.0, t.cy()), Some(Hit::Thumb { grab: 5.0 }));
        assert_eq!(b.press(12.0, 102.0), Some((Hit::Before, 10.0)));
        assert_eq!(b.press(205.0, 102.0), Some((Hit::After, 190.0)));
        // Never past either end.
        assert_eq!(h(400.0, 100.0, 290.0).page(1), 300.0);
        assert_eq!(h(400.0, 100.0, 20.0).page(-1), 0.0);
        // The grab point stays under the mouse: moving it 50 px of the
        // 150 px of free trough moves a third of the 300 scrollable.
        let p0 = b.drag_to(t.x + 5.0, 5.0);
        assert!((p0 - 100.0).abs() < 1e-3);
        let p1 = b.drag_to(t.x + 55.0, 5.0);
        assert!((p1 - 200.0).abs() < 1e-3);
        assert_eq!(b.drag_to(-1000.0, 5.0), 0.0);
        assert_eq!(b.drag_to(1000.0, 5.0), 300.0);
    }

    #[test]
    fn a_vertical_bar_runs_down() {
        let b = Bar::new(R::new(0.0, 0.0, THICK, 300.0), true, 900.0, 300.0, 600.0);
        let t = b.thumb();
        assert!((t.h - 100.0).abs() < 1e-3 && (t.bottom() - 300.0).abs() < 1e-3);
        assert_eq!(b.press(3.0, 10.0).map(|p| p.0), Some(Hit::Before));
    }
}

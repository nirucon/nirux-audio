//! 1.11.0 nav: smooth scrolling from touchpads (and smooth wheels).
//!
//! X11 gives a touchpad's scrolling two ways: whole wheel clicks (core
//! buttons 4 to 7, what every client gets) and, with XInput 2.1, the
//! scroll valuators of each pointer event, in fractions of a click.
//! [`Scroller`] turns those valuators into deltas in clicks (the same
//! signs as `MouseEv::Wheel`: `dy` > 0 up, `dx` > 0 right). The window
//! layer (win.rs) sends them as `MouseEv::Smooth`, and the server's own
//! wheel clicks for the same motion are dropped while smooth deltas flow.
//!
//! A view that scrolls smoothly (Record's timeline and tracks, Edit's
//! roll, Mix's channels) takes `Smooth` as it is; everything else gets
//! whole wheel clicks from [`Clicks`] (a knob or a menu steps once per
//! click, as with a wheel).
use std::collections::HashMap;

/// One scroll axis of a device: its valuator, which way and how far one
/// wheel click goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub number: u16,
    pub vertical: bool,
    pub increment: f64,
}

/// The scroll valuators seen last, per device, turned into deltas.
#[derive(Debug, Default)]
pub struct Scroller {
    /// The scroll axes per source device (None: asked, it has none).
    axes: HashMap<u16, Option<Vec<Axis>>>,
    /// The last value per (device, valuator).
    last: HashMap<(u16, u16), f64>,
    /// The device of the last event (a switch starts again).
    dev: Option<u16>,
}

/// A delta of more than this many clicks in one event is a jump (a
/// device that changed under us), not scrolling.
const JUMP: f64 = 60.0;

impl Scroller {
    pub fn new() -> Scroller {
        Scroller::default()
    }

    /// Whether the device's axes are known (asked for).
    pub fn knows(&self, dev: u16) -> bool {
        self.axes.contains_key(&dev)
    }

    /// The device's scroll axes (empty: none).
    pub fn set_axes(&mut self, dev: u16, axes: Vec<Axis>) {
        self.axes.insert(dev, (!axes.is_empty()).then_some(axes));
        self.last.retain(|(d, _), _| *d != dev);
    }

    /// Start again (the pointer entered or left a window): the next
    /// values are where scrolling starts from, not a delta.
    pub fn reset(&mut self) {
        self.last.clear();
        self.dev = None;
    }

    /// Whether `dev` has scroll axes.
    pub fn scrolls(&self, dev: u16) -> bool {
        matches!(self.axes.get(&dev), Some(Some(_)))
    }

    /// An event of device `dev` with valuator values (number, value):
    /// the scroll delta in clicks (None: no scroll axis moved, or this
    /// is where scrolling starts from).
    pub fn motion(&mut self, dev: u16, values: &[(u16, f64)]) -> Option<(f32, f32)> {
        let Some(Some(axes)) = self.axes.get(&dev) else {
            return None;
        };
        if self.dev != Some(dev) {
            self.last.clear();
            self.dev = Some(dev);
        }
        let (mut dx, mut dy) = (0.0f64, 0.0f64);
        let mut moved = false;
        for &(n, v) in values {
            let Some(a) = axes.iter().find(|a| a.number == n) else {
                continue;
            };
            if a.increment == 0.0 {
                continue;
            }
            let Some(prev) = self.last.insert((dev, n), v) else {
                continue;
            };
            let d = (v - prev) / a.increment;
            if !d.is_finite() || d.abs() > JUMP {
                continue;
            }
            if d != 0.0 {
                moved = true;
            }
            // A valuator growing scrolls down (button 5) or right
            // (button 7); the wheel's dy > 0 is up.
            if a.vertical {
                dy -= d;
            } else {
                dx += d;
            }
        }
        moved.then_some((dx as f32, dy as f32))
    }

    /// Whether any of `numbers` is one of the device's scroll valuators.
    pub fn has_scroll_valuator(&self, dev: u16, numbers: &[u16]) -> bool {
        match self.axes.get(&dev) {
            Some(Some(axes)) => axes.iter().any(|a| numbers.contains(&a.number)),
            _ => false,
        }
    }
}

/// An XInput fixed point 32.32 value.
pub fn fp3232(integral: i32, frac: u32) -> f64 {
    integral as f64 + frac as f64 / 4_294_967_296.0
}

/// The valuator numbers set in an XInput valuator mask, in order (the
/// event's values come in this order).
pub fn mask_numbers(mask: &[u32]) -> Vec<u16> {
    let mut v = Vec::new();
    for (w, bits) in mask.iter().enumerate() {
        for b in 0..32 {
            if bits & (1 << b) != 0 {
                v.push((w * 32 + b) as u16);
            }
        }
    }
    v
}

/// Smooth deltas turned into whole wheel clicks for what steps per click
/// (knobs, menus, lists): the rest waits for the next delta.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clicks {
    x: f32,
    y: f32,
}

impl Clicks {
    /// Add a delta; the whole clicks it makes, as (dx, dy) of ±1 each.
    pub fn feed(&mut self, dx: f32, dy: f32) -> Vec<(f32, f32)> {
        // A turn the other way starts from nothing.
        if dx != 0.0 && dx.signum() != self.x.signum() && self.x != 0.0 {
            self.x = 0.0;
        }
        if dy != 0.0 && dy.signum() != self.y.signum() && self.y != 0.0 {
            self.y = 0.0;
        }
        self.x += dx;
        self.y += dy;
        let mut out = Vec::new();
        while self.y.abs() >= 1.0 {
            let s = self.y.signum();
            out.push((0.0, s));
            self.y -= s;
        }
        while self.x.abs() >= 1.0 {
            let s = self.x.signum();
            out.push((s, 0.0));
            self.x -= s;
        }
        out
    }

    /// Forget what was left (a view took the scrolling).
    pub fn clear(&mut self) {
        *self = Clicks::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad() -> Scroller {
        let mut s = Scroller::new();
        s.set_axes(
            11,
            vec![
                Axis {
                    number: 2,
                    vertical: true,
                    increment: 15.0,
                },
                Axis {
                    number: 3,
                    vertical: false,
                    increment: 15.0,
                },
            ],
        );
        s
    }

    #[test]
    fn valuators_become_fractions_of_a_click() {
        let mut s = pad();
        // The first values are where it starts from.
        assert_eq!(s.motion(11, &[(2, 300.0), (3, 50.0)]), None);
        // Down a fifth of a click: dy < 0 (as the wheel's down).
        assert_eq!(s.motion(11, &[(2, 303.0)]), Some((0.0, -0.2)));
        // Right half a click.
        assert_eq!(s.motion(11, &[(3, 57.5)]), Some((0.5, 0.0)));
        // Up a click and a half.
        assert_eq!(s.motion(11, &[(2, 280.5)]), Some((0.0, 1.5)));
        // Pointer valuators (x, y) alone scroll nothing.
        assert_eq!(s.motion(11, &[(0, 10.0), (1, 20.0)]), None);
        assert!(s.has_scroll_valuator(11, &[0, 2]));
        assert!(!s.has_scroll_valuator(11, &[0, 1]));
    }

    #[test]
    fn a_reset_or_another_device_starts_again() {
        let mut s = pad();
        s.motion(11, &[(2, 0.0)]);
        s.reset();
        assert_eq!(s.motion(11, &[(2, 900.0)]), None);
        assert_eq!(s.motion(11, &[(2, 915.0)]), Some((0.0, -1.0)));
        // A device without scroll axes, and an unknown one, give nothing.
        s.set_axes(12, Vec::new());
        assert!(s.knows(12) && !s.scrolls(12));
        assert_eq!(s.motion(12, &[(2, 1.0)]), None);
        assert_eq!(s.motion(13, &[(2, 1.0)]), None);
        assert!(!s.knows(13));
        // A huge jump is no scroll.
        assert_eq!(s.motion(11, &[(2, 915.0 + 15.0 * 100.0)]), None);
    }

    #[test]
    fn masks_and_fixed_point() {
        assert_eq!(mask_numbers(&[0b1101]), vec![0, 2, 3]);
        assert_eq!(mask_numbers(&[0, 1]), vec![32]);
        assert_eq!(fp3232(2, 1 << 31), 2.5);
        assert_eq!(fp3232(-3, 1 << 31), -2.5);
    }

    #[test]
    fn whole_clicks_for_what_steps() {
        let mut c = Clicks::default();
        assert!(c.feed(0.0, 0.4).is_empty());
        assert!(c.feed(0.0, 0.4).is_empty());
        assert_eq!(c.feed(0.0, 0.4), vec![(0.0, 1.0)]);
        // Turning back drops what was left over.
        assert!(c.feed(0.0, -0.5).is_empty());
        assert_eq!(c.feed(0.0, -0.6), vec![(0.0, -1.0)]);
        assert_eq!(c.feed(2.2, 0.0), vec![(1.0, 0.0), (1.0, 0.0)]);
        c.clear();
        assert!(c.feed(0.9, 0.0).is_empty());
    }
}

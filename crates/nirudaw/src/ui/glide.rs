//! Zoom that glides: a view's visible window moves from where it was to
//! where a zoom key put it over `GLIDE_MS`, eased, instead of jumping.
//! The view draws in full only while a glide runs.
use std::time::Instant;

/// How long a zoom glides.
pub const GLIDE_MS: f32 = 160.0;

/// Up to four numbers that glide together (a time window's left and
/// right edge, a row window's top and bottom).
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    t0: Instant,
    from: [f64; 4],
    to: [f64; 4],
}

impl Glide {
    /// None when nothing moves.
    pub fn new(from: [f64; 4], to: [f64; 4]) -> Option<Glide> {
        let moved = from.iter().zip(&to).any(|(a, b)| (a - b).abs() > 1e-9);
        moved.then(|| Glide {
            t0: Instant::now(),
            from,
            to,
        })
    }

    /// The values now, and whether the glide is over.
    pub fn now(&self) -> ([f64; 4], bool) {
        self.at(self.t0.elapsed().as_secs_f32() * 1000.0)
    }

    /// The values `ms` after the start (ease out, cubic).
    pub fn at(&self, ms: f32) -> ([f64; 4], bool) {
        let t = (ms / GLIDE_MS).clamp(0.0, 1.0) as f64;
        let e = 1.0 - (1.0 - t).powi(3);
        let mut v = [0.0; 4];
        for (k, x) in v.iter_mut().enumerate() {
            *x = self.from[k] + (self.to[k] - self.from[k]) * e;
        }
        (if t >= 1.0 { self.to } else { v }, t >= 1.0)
    }

    /// Where it ends.
    pub fn target(&self) -> [f64; 4] {
        self.to
    }
}

/// A meter's level falling like a needle: `level` after `dt` seconds of
/// fall (time based, the same at any frame rate), or the new reading `v`
/// when that is higher. About 40 dB a second.
pub fn fall(level: f32, v: f32, dt: f32) -> f32 {
    let l = v.max(level * (-dt.max(0.0) / FALL_TAU).exp());
    if l < 0.001 {
        0.0
    } else {
        l
    }
}

/// A held peak's fall once its hold time is over.
pub fn hold_fall(hold: f32, dt: f32) -> f32 {
    let h = hold * (-dt.max(0.0) / HOLD_TAU).exp();
    if h < 0.001 {
        0.0
    } else {
        h
    }
}

/// Seconds since `last` (a frame's worth the first time), and now.
pub fn since(last: Option<Instant>) -> (f32, Instant) {
    let now = Instant::now();
    let dt = last.map_or(1.0 / 30.0, |t| now.duration_since(t).as_secs_f32());
    (dt.min(1.0), now)
}

const FALL_TAU: f32 = 0.22;
const HOLD_TAU: f32 = 0.2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_starts_where_it_was_and_ends_on_the_target() {
        let g = Glide::new([0.0, 16.0, 0.0, 0.0], [4.0, 8.0, 0.0, 0.0]).unwrap();
        assert_eq!(g.at(0.0), ([0.0, 16.0, 0.0, 0.0], false));
        let (mid, done) = g.at(GLIDE_MS * 0.5);
        assert!(!done && mid[0] > 2.0 && mid[0] < 4.0, "{mid:?}");
        assert_eq!(g.at(GLIDE_MS), ([4.0, 8.0, 0.0, 0.0], true));
        assert!(Glide::new([1.0; 4], [1.0; 4]).is_none());
    }

    #[test]
    fn a_meter_falls_the_same_at_any_frame_rate() {
        let mut a = 1.0;
        for _ in 0..30 {
            a = fall(a, 0.0, 1.0 / 30.0);
        }
        let mut b = 1.0;
        for _ in 0..120 {
            b = fall(b, 0.0, 1.0 / 120.0);
        }
        assert!((a - b).abs() < 1e-4, "{a} {b}");
        // About 40 dB in a second.
        let db = 20.0 * a.log10();
        assert!((-42.0..-37.0).contains(&db), "{db}");
        assert_eq!(fall(0.2, 0.5, 0.1), 0.5);
    }
}

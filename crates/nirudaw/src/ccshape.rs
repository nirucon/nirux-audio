//! Controller lanes in MIDI clips: shapes written in one go (a ramp, a
//! sine, a drift, as automation has) and thinning (the hundreds of points
//! a hand or a recording leaves, down to the ones that make the curve).
//! Values are the lane's own (0..1, pitch bend -1..1). MIDI controllers
//! are steps, so shapes come as steps close enough to sound smooth.
use crate::model::{CcLane, CC_PITCHBEND};
use crate::ui::shapes::{self, Shape};

/// The step between written points of a shape (beats): a 32nd note.
pub const STEP: f64 = 0.125;

/// The smallest change thinning keeps: one and a half 7-bit steps.
pub const THIN_TOLERANCE: f32 = 1.5 / 127.0;

/// A shape over `a..b` (beats from the clip start) for lane `cc`:
/// RAMP from `from` to `to`, SINE and DRIFT around the middle with
/// `period` beats; values in the lane's range, every `STEP`.
pub fn shape(
    cc: u8,
    kind: Shape,
    (a, b): (f64, f64),
    (from, to): (f32, f32),
    period: f64,
    seed: u64,
) -> Vec<(f64, f32)> {
    let raw = match kind {
        Shape::Ramp => vec![(a, from), (b, to)],
        Shape::Sine | Shape::Drift => shapes::points(kind, a, b, 0.5, 1.0, period, seed),
        Shape::Point => Vec::new(),
    };
    if raw.len() < 2 {
        return raw;
    }
    // Steps every STEP along the polyline.
    let mut out = Vec::new();
    let mut k = 0;
    let mut t = raw[0].0;
    let end = raw[raw.len() - 1].0;
    while t <= end + 1e-9 {
        while k + 2 < raw.len() && raw[k + 1].0 <= t {
            k += 1;
        }
        let (p, q) = (raw[k], raw[k + 1]);
        let f = if q.0 > p.0 {
            ((t - p.0) / (q.0 - p.0)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let v = p.1 + (q.1 - p.1) * f as f32;
        out.push((t, to_lane(cc, v)));
        t += STEP;
    }
    if out.last().is_some_and(|l| l.0 < end - 1e-9) {
        out.push((end, to_lane(cc, raw[raw.len() - 1].1)));
    }
    // Repeats go, but the last point stays: the shape covers its span.
    let last = out.pop();
    dedupe(cc, &mut out);
    out.extend(last);
    out
}

/// 0..1 to the lane's range (pitch bend -1..1).
fn to_lane(cc: u8, v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if cc == CC_PITCHBEND {
        v * 2.0 - 1.0
    } else {
        v
    }
}

/// The value as the message sends it (7 bits, pitch bend 14).
fn sent(cc: u8, v: f32) -> i32 {
    if cc == CC_PITCHBEND {
        (v.clamp(-1.0, 1.0) * 8192.0) as i32
    } else {
        (v.clamp(0.0, 1.0) * 127.0).round() as i32
    }
}

/// Drop points that send what the one before sent.
fn dedupe(cc: u8, pts: &mut Vec<(f64, f32)>) {
    let mut last: Option<i32> = None;
    pts.retain(|p| {
        let s = sent(cc, p.1);
        let keep = last != Some(s);
        last = Some(s);
        keep
    });
}

/// Write `pts` over a lane: the points in their span are replaced.
pub fn write(lane: &mut CcLane, pts: Vec<(f64, f32)>) {
    shapes::replace(&mut lane.points, pts);
}

/// Thin a lane: every point that differs from the last one kept by less than
/// `THIN_TOLERANCE` (of the lane's range). Controllers are steps, so
/// what plays stays within that tolerance at every moment. The first and
/// last points stay. The number of points removed.
pub fn thin(lane: &mut CcLane) -> usize {
    let before = lane.points.len();
    let cc = lane.cc;
    let tol = if cc == CC_PITCHBEND {
        THIN_TOLERANCE * 2.0
    } else {
        THIN_TOLERANCE
    };
    let n = lane.points.len();
    let mut last: Option<f32> = None;
    let mut k = 0;
    lane.points.retain(|p| {
        k += 1;
        let keep = k == 1 || k == n || last.is_none_or(|l| (p.1 - l).abs() >= tol - 1e-6);
        if keep {
            last = Some(p.1);
        }
        keep
    });
    before - lane.points.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_is_steps_without_repeats() {
        let pts = shape(74, Shape::Ramp, (0.0, 4.0), (0.0, 1.0), 4.0, 1);
        assert_eq!(pts.first().unwrap(), &(0.0, 0.0));
        assert!((pts.last().unwrap().1 - 1.0).abs() < 1e-6);
        assert!(pts.windows(2).all(|w| w[1].1 > w[0].1 && w[1].0 > w[0].0));
        assert!(pts.len() > 20 && pts.len() <= 33);
        // Pitch bend goes -1..1.
        let pb = shape(CC_PITCHBEND, Shape::Ramp, (0.0, 1.0), (0.0, 1.0), 1.0, 1);
        assert!((pb[0].1 + 1.0).abs() < 1e-6 && (pb.last().unwrap().1 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_sine_swings_over_the_whole_range() {
        let pts = shape(1, Shape::Sine, (0.0, 8.0), (0.0, 1.0), 4.0, 1);
        let hi = pts.iter().map(|p| p.1).fold(0.0, f32::max);
        let lo = pts.iter().map(|p| p.1).fold(1.0, f32::min);
        assert!(hi > 0.95 && lo < 0.05, "{lo} {hi}");
    }

    #[test]
    fn thinning_keeps_what_plays_within_the_tolerance() {
        // A hand-drawn line: 400 points from 0 to 1 over 4 beats, then a
        // held value with repeats, then a jump.
        let mut lane = CcLane {
            cc: 1,
            key: None,
            points: Vec::new(),
        };
        for k in 0..400 {
            lane.points.push((k as f64 / 100.0, k as f32 / 399.0));
        }
        for k in 0..50 {
            lane.points.push((4.0 + k as f64 / 50.0, 1.0));
        }
        lane.points.push((6.0, 0.2));
        let orig = lane.clone();
        let removed = thin(&mut lane);
        assert!(removed > 300, "{removed}");
        assert_eq!(lane.points[0], (0.0, 0.0));
        assert_eq!(lane.points.last().unwrap(), &(6.0, 0.2));
        let held = |l: &CcLane, b: f64| l.points.iter().rev().find(|p| p.0 <= b + 1e-12).unwrap().1;
        for p in &orig.points {
            assert!(
                (held(&lane, p.0) - held(&orig, p.0)).abs() <= THIN_TOLERANCE + 1e-4,
                "at {}",
                p.0
            );
        }
    }
}

//! Slow automation shapes drawn in one drag: a ramp, a sine or a random
//! drift over many bars (a drone that opens over 32 bars, a filter that
//! breathes every 8). Values are the lane's normalised 0..1; the Record
//! view turns them into the target's units and writes the lane as one Op.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The usual tool: click adds a point, drag moves it.
    Point,
    /// A straight line from where the drag began to where it ends.
    Ramp,
    /// A sine around where the drag began, as deep as the drag is high.
    Sine,
    /// A smooth random wander around where the drag began.
    Drift,
}

impl Shape {
    pub const ALL: [Shape; 4] = [Shape::Point, Shape::Ramp, Shape::Sine, Shape::Drift];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Point => "POINTS",
            Shape::Ramp => "RAMP",
            Shape::Sine => "SINE",
            Shape::Drift => "DRIFT",
        }
    }

    pub fn next(self, back: bool) -> Shape {
        let i = Shape::ALL.iter().position(|s| *s == self).unwrap_or(0);
        let n = Shape::ALL.len();
        Shape::ALL[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }

    /// Whether the shape has a period (SINE and DRIFT).
    pub fn periodic(self) -> bool {
        matches!(self, Shape::Sine | Shape::Drift)
    }
}

/// The periods the period chip steps through, in bars.
pub const PERIODS: [u32; 6] = [1, 2, 4, 8, 16, 32];

/// The points of `shape` from beat `a` to `b`: `v0` where the drag began
/// and `v1` where it is now (normalised), `period` in beats, `seed` for
/// DRIFT. Points are close enough that the lines between them read as a
/// curve (16 per period, at most one per eighth of a beat).
pub fn points(
    shape: Shape,
    a: f64,
    b: f64,
    v0: f32,
    v1: f32,
    period: f64,
    seed: u64,
) -> Vec<(f64, f32)> {
    let (a, b) = (a.min(b), a.max(b));
    let len = b - a;
    if len <= 1e-9 {
        return Vec::new();
    }
    let clamp = |v: f32| v.clamp(0.0, 1.0);
    match shape {
        Shape::Point => Vec::new(),
        Shape::Ramp => vec![(a, clamp(v0)), (b, clamp(v1))],
        Shape::Sine | Shape::Drift => {
            let period = period.max(0.25);
            let depth = (v1 - v0).abs();
            let step = (period / 16.0).max(0.125);
            let n = ((len / step).ceil() as usize).clamp(2, 4096);
            let mut rng = seed | 1;
            // DRIFT: a random level every period, eased between.
            let knots = (len / period).ceil() as usize + 2;
            let levels: Vec<f32> = (0..knots)
                .map(|k| {
                    if k == 0 {
                        return 0.0;
                    }
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    (rng >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
                })
                .collect();
            (0..=n)
                .map(|i| {
                    let x = (i as f64 * len / n as f64).min(len);
                    let ph = x / period;
                    let y = match shape {
                        Shape::Sine => (ph * std::f64::consts::TAU).sin() as f32,
                        _ => {
                            let k = ph.floor() as usize;
                            let f = (ph - k as f64) as f32;
                            let e = 0.5 - 0.5 * (f * std::f32::consts::PI).cos();
                            let (p, q) = (levels[k.min(knots - 1)], levels[(k + 1).min(knots - 1)]);
                            p + (q - p) * e
                        }
                    };
                    (a + x, clamp(v0 + depth * y))
                })
                .collect()
        }
    }
}

/// `lane` with the points in `a..=b` replaced by `shape`.
pub fn replace(lane: &mut Vec<(f64, f32)>, shape: Vec<(f64, f32)>) {
    let (Some(a), Some(b)) = (shape.first().map(|p| p.0), shape.last().map(|p| p.0)) else {
        return;
    };
    lane.retain(|p| p.0 < a - 1e-9 || p.0 > b + 1e-9);
    lane.extend(shape);
    lane.sort_by(|x, y| x.0.total_cmp(&y.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_is_two_points() {
        assert_eq!(
            points(Shape::Ramp, 64.0, 0.0, 0.2, 0.9, 16.0, 1),
            vec![(0.0, 0.2), (64.0, 0.9)]
        );
    }

    #[test]
    fn a_sine_swings_around_the_start_by_the_depth() {
        let p = points(Shape::Sine, 0.0, 128.0, 0.5, 0.8, 16.0, 1);
        assert_eq!(p.first().unwrap().0, 0.0);
        assert_eq!(p.last().unwrap().0, 128.0);
        let hi = p.iter().map(|q| q.1).fold(0.0f32, f32::max);
        let lo = p.iter().map(|q| q.1).fold(1.0f32, f32::min);
        assert!(
            (hi - 0.8).abs() < 1e-3 && (lo - 0.2).abs() < 1e-3,
            "{lo} {hi}"
        );
        // A quarter period in: the top.
        let q = p.iter().find(|q| (q.0 - 4.0).abs() < 1e-9).unwrap();
        assert!((q.1 - 0.8).abs() < 1e-4);
        // 16 points per period.
        assert_eq!(p.len(), 129);
    }

    #[test]
    fn a_drift_stays_in_its_depth_and_repeats_with_its_seed() {
        let a = points(Shape::Drift, 0.0, 256.0, 0.5, 0.6, 16.0, 7);
        let b = points(Shape::Drift, 0.0, 256.0, 0.5, 0.6, 16.0, 7);
        let c = points(Shape::Drift, 0.0, 256.0, 0.5, 0.6, 16.0, 8);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.iter().all(|q| (q.1 - 0.5).abs() <= 0.1 + 1e-5));
        assert_eq!(a[0].1, 0.5);
        // It moves.
        let spread = a.iter().map(|q| q.1).fold(0.0f32, f32::max)
            - a.iter().map(|q| q.1).fold(1.0f32, f32::min);
        assert!(spread > 0.05, "{spread}");
    }

    #[test]
    fn replacing_keeps_points_outside() {
        let mut l = vec![(0.0, 0.1), (10.0, 0.5), (40.0, 0.3)];
        replace(&mut l, points(Shape::Ramp, 8.0, 32.0, 0.0, 1.0, 4.0, 1));
        assert_eq!(l, vec![(0.0, 0.1), (8.0, 0.0), (32.0, 1.0), (40.0, 0.3)]);
    }

    #[test]
    fn values_stay_in_range() {
        let p = points(Shape::Sine, 0.0, 64.0, 0.9, 0.1, 8.0, 1);
        assert!(p.iter().all(|q| (0.0..=1.0).contains(&q.1)));
    }
}

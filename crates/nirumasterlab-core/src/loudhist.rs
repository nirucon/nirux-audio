//! Loudness over time and its distribution, for the loudness page and
//! the PDF report: the short-term loudness histogram (what LRA is taken
//! from), the short-term peak to loudness ratio over time (PSR: the true
//! peak of the last 3 s over the short-term loudness, how much punch is
//! left at each moment) and its histogram, and percentiles.
//!
//! Inputs are the analysis' lanes: short-term loudness once a second
//! (`Analysis::short_term_curve`, the value at index i is for the 3 s
//! ending at i + 1 s) and the true peak per half second (the app's lane).

/// Short-term values below this, or 20 LU under the integrated loudness,
/// are left out (the gates LRA uses: -70 LUFS absolute, -20 LU relative).
pub const ABS_GATE: f32 = -70.0;
pub const REL_GATE: f32 = -20.0;

/// A histogram: `counts[k]` holds values in `[lo + k step, lo + (k+1) step)`;
/// values outside go to the first or last bin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Histogram {
    pub lo: f32,
    pub step: f32,
    pub counts: Vec<u32>,
}

impl Histogram {
    pub fn new(values: &[f32], lo: f32, hi: f32, step: f32) -> Histogram {
        let n = (((hi - lo) / step).ceil().max(1.0)) as usize;
        let mut counts = vec![0u32; n];
        for &v in values {
            if !v.is_finite() {
                continue;
            }
            let k = ((v - lo) / step).floor();
            let k = (k.max(0.0) as usize).min(n - 1);
            counts[k] += 1;
        }
        Histogram { lo, step, counts }
    }

    pub fn total(&self) -> u32 {
        self.counts.iter().sum()
    }

    pub fn max(&self) -> u32 {
        self.counts.iter().copied().max().unwrap_or(0)
    }

    /// The bin's lower edge.
    pub fn edge(&self, k: usize) -> f32 {
        self.lo + k as f32 * self.step
    }
}

/// The short-term values that count (both gates).
pub fn gated(short: &[f32], integrated: f32) -> Vec<f32> {
    let rel = if integrated.is_finite() {
        integrated + REL_GATE
    } else {
        ABS_GATE
    };
    short
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > ABS_GATE && *v > rel)
        .collect()
}

/// The `p` percentile (0 to 100) by nearest rank of the sorted values;
/// None for none.
pub fn percentile(values: &[f32], p: f32) -> Option<f32> {
    let mut v: Vec<f32> = values.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    let rank = ((p.clamp(0.0, 100.0) / 100.0) * (v.len() - 1) as f32).round() as usize;
    Some(v[rank.min(v.len() - 1)])
}

/// The loudness range the way EBU Tech 3342 takes it from the gated
/// short-term values: the 95th minus the 10th percentile.
pub fn lra(short: &[f32], integrated: f32) -> f32 {
    let g = gated(short, integrated);
    match (percentile(&g, 10.0), percentile(&g, 95.0)) {
        (Some(a), Some(b)) => b - a,
        _ => 0.0,
    }
}

/// PSR over time: for each short-term value, the true peak of the same
/// 3 s (from `tp`, one value per `tp_step` seconds) minus the loudness.
/// Silent seconds give None.
pub fn psr_lane(short: &[f32], tp: &[f32], tp_step: f64) -> Vec<Option<f32>> {
    short
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            if !s.is_finite() || s <= ABS_GATE {
                return None;
            }
            let end = (i + 1) as f64;
            let a = ((end - 3.0).max(0.0) / tp_step).floor() as usize;
            let b = ((end / tp_step).ceil() as usize).min(tp.len());
            let peak = tp
                .get(a..b)?
                .iter()
                .copied()
                .filter(|x| x.is_finite())
                .fold(f32::NEG_INFINITY, f32::max);
            peak.is_finite().then_some(peak - s)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histograms_count_every_value_once() {
        let h = Histogram::new(
            &[-20.0, -19.5, -14.2, -14.0, 5.0, -90.0, f32::NAN],
            -30.0,
            0.0,
            1.0,
        );
        assert_eq!(h.counts.len(), 30);
        assert_eq!(h.total(), 6);
        assert_eq!(h.counts[10], 2); // -20 and -19.5
        assert_eq!(h.counts[15], 1); // -14.2
        assert_eq!(h.counts[16], 1); // -14.0
        assert_eq!(h.counts[29], 1); // 5 clamped to the last
        assert_eq!(h.counts[0], 1); // -90 clamped to the first
        assert_eq!(h.max(), 2);
        assert_eq!(h.edge(16), -14.0);
    }

    #[test]
    fn gates_percentiles_and_lra() {
        assert_eq!(percentile(&[], 50.0), None);
        assert_eq!(percentile(&[3.0, 1.0, 2.0], 50.0), Some(2.0));
        assert_eq!(percentile(&[3.0, 1.0, 2.0], 0.0), Some(1.0));
        assert_eq!(percentile(&[3.0, 1.0, 2.0], 100.0), Some(3.0));
        // 100 values from -20 to -10.1 plus silence and a quiet tail.
        let mut v: Vec<f32> = (0..100).map(|i| -20.0 + i as f32 * 0.1).collect();
        v.extend([-80.0, -45.0, f32::NEG_INFINITY]);
        let g = gated(&v, -14.0);
        assert_eq!(g.len(), 100, "the absolute and relative gates");
        let l = lra(&v, -14.0);
        // 10th: -19.0 (rank 10), 95th: -10.6 (rank 94).
        assert!((l - 8.4).abs() < 0.05, "{l}");
        assert_eq!(lra(&[], -14.0), 0.0);
        // Steady material: no range.
        assert_eq!(lra(&[-12.0; 50], -12.0), 0.0);
    }

    #[test]
    fn psr_uses_the_peaks_of_the_same_three_seconds() {
        // Peaks every half second: -1 dBTP for 2 s, then -6.
        let tp: Vec<f32> = (0..12).map(|i| if i < 4 { -1.0 } else { -6.0 }).collect();
        let short = vec![-10.0, -10.0, -10.0, -12.0, -12.0, -100.0];
        let p = psr_lane(&short, &tp, 0.5);
        assert_eq!(p.len(), 6);
        assert_eq!(p[0], Some(9.0)); // 0 to 1 s: -1 - -10
        assert_eq!(p[2], Some(9.0)); // 0 to 3 s still holds the -1 peaks
        assert_eq!(p[3], Some(11.0)); // 1 to 4 s: -1 (1 to 2 s) - -12
        assert_eq!(p[4], Some(6.0)); // 2 to 5 s: -6 - -12
        assert_eq!(p[5], None); // silence
                                // Past the peak lane's end: nothing to compare.
        assert_eq!(psr_lane(&[-10.0; 10], &tp, 0.5)[9], None);
    }
}

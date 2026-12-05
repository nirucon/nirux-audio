//! The master against a reference track, in the three things people
//! listen for: tone (lows, mids, highs from the long-term spectra, both
//! normalised at 500 Hz to 2 kHz), width (stereo correlation) and punch
//! (PLR: true peak over loudness, and the crest factor). Plain numbers
//! and sentences for the Tonal page.
use crate::analysis::Analysis;
use crate::tonal::{HIGH_RANGE, LOW_RANGE, MID_RANGE};

/// Below this a difference reads "about the same".
pub const SAME_DB: f32 = 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RefDiff {
    /// Master minus reference: lows, mids, highs (dB).
    pub tone: [f32; 3],
    /// (master, reference) correlation: lower is wider.
    pub corr: (f32, f32),
    /// (master, reference) PLR (dB): lower is denser, less punch.
    pub plr: (f32, f32),
    /// (master, reference) crest factor (dB).
    pub crest: (f32, f32),
    /// (master, reference) integrated loudness (LUFS).
    pub lufs: (f32, f32),
}

fn mean_diff(a: &[(f32, f32)], b: &[(f32, f32)], range: (f32, f32)) -> f32 {
    let mut s = 0.0f32;
    let mut n = 0;
    for (f, x) in a {
        if *f < range.0 || *f >= range.1 || *x <= -90.0 {
            continue;
        }
        if let Some((_, y)) = b.iter().find(|p| (p.0 - f).abs() <= 0.01 * f) {
            if *y > -90.0 {
                s += x - y;
                n += 1;
            }
        }
    }
    if n == 0 {
        0.0
    } else {
        s / n as f32
    }
}

/// The master (`m`, its spectrum `ms`) against the reference (`r`, `rs`).
pub fn diff(m: &Analysis, ms: &[(f32, f32)], r: &Analysis, rs: &[(f32, f32)]) -> RefDiff {
    RefDiff {
        tone: [
            mean_diff(ms, rs, LOW_RANGE),
            mean_diff(ms, rs, MID_RANGE),
            mean_diff(ms, rs, HIGH_RANGE),
        ],
        corr: (m.correlation, r.correlation),
        plr: (m.plr, r.plr),
        crest: (m.crest, r.crest),
        lufs: (m.integrated, r.integrated),
    }
}

fn more_less(d: f32, more: &str, less: &str) -> String {
    if d.abs() < SAME_DB {
        "about the same".into()
    } else if d > 0.0 {
        format!("{d:.1} dB {more}")
    } else {
        format!("{:.1} dB {less}", -d)
    }
}

impl RefDiff {
    /// Sentences: tone, width, punch, loudness.
    pub fn lines(&self) -> Vec<String> {
        let t = self.tone;
        let tone = |name: &str, d: f32| -> String {
            if d.abs() < SAME_DB {
                format!("{name} as the reference")
            } else if d > 0.0 {
                format!("{name} {d:.1} dB more")
            } else {
                format!("{name} {:.1} dB less", -d)
            }
        };
        let (mc, rc) = self.corr;
        let width = if (mc - rc).abs() < 0.05 {
            "about as wide as the reference".to_string()
        } else if mc < rc {
            "wider than the reference".to_string()
        } else {
            "narrower than the reference".to_string()
        };
        let (mp, rp) = self.plr;
        vec![
            format!(
                "Tone: {}, {}, {}",
                tone("lows", t[0]),
                tone("mids", t[1]),
                tone("highs", t[2])
            ),
            format!("Width: {width} (correlation {mc:.2} against {rc:.2})"),
            format!(
                "Punch: PLR {mp:.1} against {rp:.1} dB ({}), crest {:.1} against {:.1} dB",
                more_less(mp - rp, "more punch", "denser"),
                self.crest.0,
                self.crest.1
            ),
            format!(
                "Loudness: {:.1} against {:.1} LUFS (the reference plays level matched)",
                self.lufs.0, self.lufs.1
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(low: f32, mid: f32, high: f32) -> Vec<(f32, f32)> {
        [
            40.0f32, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0,
        ]
        .iter()
        .map(|&f| {
            let v = if f < 250.0 {
                low
            } else if f < 4000.0 {
                mid
            } else {
                high
            };
            (f, v)
        })
        .collect()
    }

    #[test]
    fn the_differences_read_the_right_way() {
        let m = Analysis {
            correlation: 0.6,
            plr: 8.0,
            crest: 10.0,
            integrated: -9.0,
            ..Default::default()
        };
        let r = Analysis {
            correlation: 0.8,
            plr: 10.5,
            crest: 12.0,
            integrated: -12.0,
            ..Default::default()
        };
        let d = diff(&m, &spec(3.0, 0.0, -10.0), &r, &spec(1.0, 0.2, -8.0));
        assert!((d.tone[0] - 2.0).abs() < 1e-5);
        assert!((d.tone[1] + 0.2).abs() < 1e-5);
        assert!((d.tone[2] + 2.0).abs() < 1e-5);
        let l = d.lines();
        assert_eq!(
            l[0],
            "Tone: lows 2.0 dB more, mids as the reference, highs 2.0 dB less"
        );
        assert!(l[1].starts_with("Width: wider"), "{}", l[1]);
        assert!(l[2].contains("2.5 dB denser"), "{}", l[2]);
        assert!(l[3].contains("-9.0 against -12.0"));
        // Bands missing on one side, or silent, are left out.
        let d = diff(&m, &spec(3.0, 0.0, -100.0), &r, &[(40.0, 0.0)]);
        assert_eq!(d.tone, [3.0, 0.0, 0.0]);
        let same = diff(&m, &spec(0.0, 0.0, 0.0), &m, &spec(0.0, 0.0, 0.0));
        assert!(same.lines()[1].contains("about as wide"));
        assert!(same.lines()[2].contains("about the same"));
    }
}

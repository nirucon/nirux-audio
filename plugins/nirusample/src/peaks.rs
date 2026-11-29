//! Min and max per block of the edited audio at several block sizes, so
//! the editor draws any zoom of a long sample quickly (a column of pixels
//! reads at most a few hundred blocks).
use crate::audio::Audio;

/// The smallest block, in frames; each level above is four times larger.
pub const BASE: usize = 64;
const LEVELS: usize = 7;

/// Per channel and level: (min, max) per block.
#[derive(Default)]
pub struct Peaks {
    pub levels: Vec<Vec<Vec<(f32, f32)>>>,
}

impl Peaks {
    pub fn new(a: &Audio) -> Peaks {
        let levels =
            a.ch.iter()
                .map(|c| {
                    let mut lv: Vec<Vec<(f32, f32)>> = Vec::with_capacity(LEVELS);
                    let first: Vec<(f32, f32)> = c
                        .chunks(BASE)
                        .map(|b| {
                            b.iter()
                                .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
                        })
                        .collect();
                    lv.push(first);
                    while lv.len() < LEVELS {
                        let next: Vec<(f32, f32)> = lv[lv.len() - 1]
                            .chunks(4)
                            .map(|b| {
                                b.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| {
                                    (lo.min(v.0), hi.max(v.1))
                                })
                            })
                            .collect();
                        lv.push(next);
                    }
                    lv
                })
                .collect();
        Peaks { levels }
    }

    /// Min and max of channel `ch` over frames `a..b` (at least one
    /// frame), from the audio itself for short spans.
    pub fn range(&self, audio: &Audio, ch: usize, a: usize, b: usize) -> (f32, f32) {
        let n = audio.len();
        let Some(data) = audio.ch.get(ch) else {
            return (0.0, 0.0);
        };
        if n == 0 {
            return (0.0, 0.0);
        }
        let a = a.min(n - 1);
        let b = b.clamp(a + 1, n);
        let span = b - a;
        // The largest level whose blocks still fit a few times in the span.
        let mut k = 0;
        let mut size = BASE;
        while k + 1 < LEVELS && size * 4 * 4 <= span {
            k += 1;
            size *= 4;
        }
        if span < BASE * 4 || self.levels.get(ch).is_none() {
            return data[a..b]
                .iter()
                .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        }
        let lv = &self.levels[ch][k];
        let b0 = a / size;
        let b1 = b.div_ceil(size).min(lv.len());
        lv[b0..b1.max(b0 + 1).min(lv.len())]
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| {
                (lo.min(v.0), hi.max(v.1))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_match_the_audio() {
        let n = 200_000;
        let l: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.001).sin()).collect();
        let mut r = l.clone();
        r[123_456] = 0.99;
        let a = Audio::new(48000.0, vec![l, r]);
        let p = Peaks::new(&a);
        let (lo, hi) = p.range(&a, 0, 0, n);
        assert!(lo < -0.99 && hi > 0.99);
        let (_, hi) = p.range(&a, 1, 120_000, 125_000);
        assert!(hi >= 0.99);
        // Short spans read the audio.
        let (lo, hi) = p.range(&a, 0, 10, 12);
        assert!((lo - 0.01).abs() < 1e-3 && (hi - 0.011).abs() < 1e-3);
        // Out of range and empty: no panic.
        p.range(&a, 0, n + 5, n + 9);
        p.range(&a, 5, 0, 10);
        let e = Audio::new(48000.0, vec![vec![]]);
        assert_eq!(Peaks::new(&e).range(&e, 0, 0, 10), (0.0, 0.0));
    }
}

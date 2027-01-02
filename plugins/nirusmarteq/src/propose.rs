//! From a learned spectrum and a target to a few EQ bands with reasons.
//!
//! 1. Narrow peaks (a source that rings) are found against the local
//!    median and clipped from a copy of the spectrum, so they do not count
//!    twice. Tonal roles (drones, pads, bass, keys, summed busses) skip
//!    this: their peaks are the notes.
//! 2. The copy is smoothed to about 1/3 octave and lined up with the
//!    target by the median difference over the role's focus range; the
//!    rest is the difference curve D (positive: too much).
//! 3. Candidates: a low cut where there is rumble below the role's low
//!    cut, a high cut for fizz far above a guitar's target, a narrow cut
//!    per ringing peak, and a bell or a shelf per broad hump or dip of D
//!    (cuts take 65 % of the excess up to 8 dB, boosts 50 % up to the
//!    role's cap, never where the signal is only noise floor).
//! 4. The strongest win (at most `MAX_BANDS`, at most two boosts, none
//!    closer than a third of an octave to a stronger one), sorted low to
//!    high. Each gets a short reason ("mud at 250 Hz").
//!
//! Pure and deterministic.
use crate::analysis::{band_freq, band_of, smooth, FLOOR, NB};
use crate::params::*;
use crate::targets::{curve_at, role_at, Curve, Family};

pub const MAX_BANDS: usize = 6;
const MAX_BOOSTS: usize = 2;
/// Differences smaller than this (dB) are left alone.
const MIN_DB: f32 = 2.0;
const CUT_CAP: f32 = 8.0;
const CUT_SHARE: f32 = 0.65;
const BOOST_SHARE: f32 = 0.5;
/// How far below the loudest band a boost may still go (dB).
const BOOST_FLOOR: f32 = 40.0;

/// A target on the analysis grid.
#[derive(Clone, Debug)]
pub struct Target {
    pub role: usize,
    pub curve: Vec<f32>,
    pub hp_hz: f32,
    pub lp_hz: f32,
}

impl Target {
    pub fn new(role: usize, curve: &Curve, hp_hz: f32) -> Target {
        Target {
            role,
            curve: (0..NB).map(|k| curve_at(curve, band_freq(k))).collect(),
            hp_hz,
            lp_hz: role_at(role).lp_hz,
        }
    }

    /// A target straight from a measured spectrum (an own style's curve on
    /// the analysis grid).
    pub fn from_grid(role: usize, grid: &[f32; NB], hp_hz: f32) -> Target {
        Target {
            role,
            curve: grid.to_vec(),
            hp_hz,
            lp_hz: role_at(role).lp_hz,
        }
    }
}

/// One proposed band.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub kind: usize,
    pub freq: f32,
    pub gain: f32,
    pub q: f32,
    pub reason: String,
    score: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Proposal {
    pub bands: Vec<Band>,
    /// The level the measured spectrum was moved by to meet the target.
    pub offset: f32,
    /// D: measured (smoothed, peaks clipped) minus target minus offset.
    pub diff: Vec<f32>,
}

impl Proposal {
    /// Write the bands into plugin values (the unused bands off).
    pub fn to_values(&self, values: &mut [f32]) {
        for b in 0..BANDS {
            let d = b < self.bands.len();
            let p = self.bands.get(b);
            values[band(b, B_TYPE)] = p.map(|p| p.kind as f32).unwrap_or(0.0);
            values[band(b, B_ON)] = 1.0;
            values[band(b, B_FREQ)] = p.map(|p| p.freq).unwrap_or(BAND_FREQS[b]);
            values[band(b, B_GAIN)] = if d { p.unwrap().gain } else { 0.0 };
            values[band(b, B_Q)] = p.map(|p| p.q).unwrap_or(0.9);
        }
    }
}

/// "250 Hz", "3.1 kHz", "12 kHz".
pub fn fmt_hz(f: f32) -> String {
    if f < 100.0 {
        format!("{:.0} Hz", f)
    } else if f < 1000.0 {
        format!("{:.0} Hz", (f / 10.0).round() * 10.0)
    } else if f < 9950.0 {
        let k = (f / 100.0).round() / 10.0;
        if (k - k.round()).abs() < 0.05 {
            format!("{:.0} kHz", k)
        } else {
            format!("{k:.1} kHz")
        }
    } else {
        format!("{:.0} kHz", f / 1000.0)
    }
}

fn excess_word(f: f32, fam: Family) -> &'static str {
    match f {
        f if f < 60.0 => "sub rumble",
        f if f < 150.0 => "boom",
        f if f < 450.0 => "mud",
        f if f < 900.0 => "boxy",
        f if f < 2000.0 => "honk",
        f if f < 5000.0 => "harsh",
        f if f < 9000.0 => match fam {
            Family::Voice => "sibilance",
            Family::Guitar => "fizz",
            Family::Cymbals | Family::DrumBus => "harsh",
            _ => "brittle",
        },
        _ => "hiss",
    }
}

fn deficit_word(f: f32) -> &'static str {
    match f {
        f if f < 60.0 => "weak sub",
        f if f < 150.0 => "thin",
        f if f < 450.0 => "lacks body",
        f if f < 2000.0 => "hollow",
        f if f < 5000.0 => "lacks presence",
        f if f < 9000.0 => "dull",
        _ => "needs air",
    }
}

fn median(v: &mut [f32]) -> f32 {
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// Q of a bell `oct` octaves wide (between its half-gain points).
fn q_of(oct: f32) -> f32 {
    let r = 2f32.powf(oct.max(0.05));
    r.sqrt() / (r - 1.0)
}

/// The highest band that means something at `sr`.
fn top_band(sr: f32) -> usize {
    band_of((sr * 0.45).min(20000.0)).min(NB - 1)
}

/// How much the measured spectrum is moved to meet the target (the
/// median difference over the role's focus range), and the smoothed,
/// peak-clipped spectrum it was taken from.
pub fn align(spec: &[f32; NB], t: &Target, sr: f32) -> (f32, [f32; NB]) {
    let role = role_at(t.role);
    let clean = if role.resonances {
        clip_peaks(spec).0
    } else {
        *spec
    };
    let s3 = smooth(&clean, 4);
    let top = top_band(sr);
    let (ka, kb) = (band_of(role.focus.0), band_of(role.focus.1).min(top));
    let mut d: Vec<f32> = (ka..=kb)
        .filter(|k| s3[*k] > FLOOR)
        .map(|k| s3[k] - t.curve[k])
        .collect();
    (median(&mut d), s3)
}

/// Narrow peaks: (clipped copy, peaks as (band, height over the local
/// median, width in bands)).
fn clip_peaks(spec: &[f32; NB]) -> ([f32; NB], Vec<(usize, f32, usize)>) {
    let mut out = *spec;
    let mut med = [FLOOR; NB];
    for k in 0..NB {
        let (a, b) = (k.saturating_sub(8), (k + 8).min(NB - 1));
        let mut w: Vec<f32> = spec[a..=b].to_vec();
        med[k] = median(&mut w);
    }
    let mut peaks = Vec::new();
    for k in 2..NB - 2 {
        let h = spec[k] - med[k];
        if spec[k] <= FLOOR || h < 6.0 {
            continue;
        }
        if (k - 2..=k + 2).any(|j| spec[j] > spec[k]) {
            continue;
        }
        let half = spec[k] - h * 0.5;
        let (mut a, mut b) = (k, k);
        while a > 0 && spec[a - 1] > half {
            a -= 1;
        }
        while b + 1 < NB && spec[b + 1] > half {
            b += 1;
        }
        peaks.push((k, h, b - a + 1));
    }
    for k in 0..NB {
        out[k] = spec[k].min(med[k] + 3.0);
    }
    (out, peaks)
}

/// The proposal for a learned spectrum against a target.
pub fn propose(spec: &[f32; NB], t: &Target, sr: f32) -> Proposal {
    let role = role_at(t.role);
    let sr = sr.max(8000.0);
    let top = top_band(sr);
    if spec[..=top].iter().all(|v| *v <= FLOOR) {
        return Proposal::default();
    }
    let (offset, s3) = align(spec, t, sr);
    let diff: Vec<f32> = (0..NB)
        .map(|k| {
            if s3[k] > FLOOR {
                s3[k] - t.curve[k] - offset
            } else {
                0.0
            }
        })
        .collect();
    // D smoothed again over 2/3 octave for broad shapes.
    let dw: Vec<f32> = (0..NB)
        .map(|k| {
            let (a, b) = (k.saturating_sub(8), (k + 8).min(top));
            if a > b {
                return 0.0;
            }
            diff[a..=b].iter().sum::<f32>() / (b - a + 1) as f32
        })
        .collect();
    let pmax = s3[..=top].iter().copied().fold(FLOOR, f32::max);
    let mut cands: Vec<Band> = Vec::new();
    // Bands below `lo` and above `hi` belong to the cuts.
    let (mut lo, mut hi) = (
        band_of(role.focus.0 * 0.8),
        band_of(role.focus.1 * 1.25).min(top),
    );

    // Low cut.
    let h = t.hp_hz.clamp(20.0, 400.0);
    let (ra, rb) = (band_of((h / 3.0).max(20.0)), band_of(h * 0.9));
    if rb > ra {
        let mean = diff[ra..=rb].iter().sum::<f32>() / (rb - ra + 1) as f32;
        let loud = s3[ra..=rb].iter().copied().fold(FLOOR, f32::max);
        if mean > 3.0 && loud > pmax - 50.0 {
            let kind = if mean > 9.0 { T_HP24 } else { T_HP12 };
            let reason = if h < 45.0 {
                format!("subsonic rumble below {}", fmt_hz(h))
            } else {
                format!("rumble below {}", fmt_hz(h))
            };
            cands.push(Band {
                kind,
                freq: h,
                gain: 0.0,
                q: std::f32::consts::FRAC_1_SQRT_2,
                reason,
                score: mean.min(12.0) + 2.0,
            });
            lo = lo.max(band_of(h * 1.3));
        }
    }
    // High cut (guitars).
    if t.lp_hz > 0.0 && t.lp_hz < sr * 0.42 {
        let ka = band_of(t.lp_hz * 1.1);
        if top > ka {
            let mean = diff[ka..=top].iter().sum::<f32>() / (top - ka + 1) as f32;
            if mean > 4.0 {
                cands.push(Band {
                    kind: T_LP12,
                    freq: t.lp_hz,
                    gain: 0.0,
                    q: std::f32::consts::FRAC_1_SQRT_2,
                    reason: format!("fizz above {}", fmt_hz(t.lp_hz)),
                    score: mean.min(12.0) + 1.0,
                });
                hi = hi.min(band_of(t.lp_hz / 1.3));
            }
        }
    }
    // Ringing.
    if role.resonances {
        let (_, peaks) = clip_peaks(spec);
        let (ka, kb) = (band_of(80.0).max(lo), band_of(12000.0).min(hi));
        for (k, hgt, w) in peaks {
            if k < ka || k > kb || spec[k] < pmax - 30.0 {
                continue;
            }
            let oct = (w as f32 / 24.0).max(1.0 / 24.0);
            // Between the bands: a parabola through the peak's three.
            let (a, b, c) = (spec[k - 1], spec[k], spec[k + 1]);
            let den = a - 2.0 * b + c;
            let d = if den < -1e-6 {
                (0.5 * (a - c) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            let f = round_freq(
                crate::analysis::F0 * 2f32.powf((k as f32 + d) / crate::analysis::PER_OCT),
            );
            cands.push(Band {
                kind: T_BELL,
                freq: f,
                gain: -(hgt * 0.8).clamp(3.0, 10.0),
                q: q_of(oct).clamp(2.5, 10.0),
                reason: format!("ringing at {}", fmt_hz(f)),
                score: hgt * 0.9 + 1.0,
            });
        }
    }
    // Broad humps and dips.
    if hi > lo + 4 {
        for k in lo..=hi {
            let m = dw[k];
            if m.abs() < MIN_DB {
                continue;
            }
            let (a, b) = (k.saturating_sub(6).max(lo), (k + 6).min(hi));
            let extreme = if m > 0.0 {
                (a..=b).all(|j| dw[j] <= m)
            } else {
                (a..=b).all(|j| dw[j] >= m)
            };
            if !extreme || (m < 0.0 && m > -2.5) {
                continue;
            }
            // Half-size points.
            let (mut kl, mut kr) = (k, k);
            while kl > lo && dw[kl - 1] * m.signum() > m.abs() * 0.5 {
                kl -= 1;
            }
            while kr < hi && dw[kr + 1] * m.signum() > m.abs() * 0.5 {
                kr += 1;
            }
            let f = round_freq(band_freq(k));
            let excess = m > 0.0;
            if !excess && (s3[k] < pmax - BOOST_FLOOR || f > role.focus.1) {
                continue;
            }
            let gain = |v: f32| {
                if v > 0.0 {
                    -(v * CUT_SHARE).min(CUT_CAP)
                } else {
                    (-v * BOOST_SHARE).min(role.boost_cap)
                }
            };
            let oct = (kr - kl + 1) as f32 / 24.0;
            if kr + 1 >= hi && f >= 5000.0 {
                // The top: a high shelf from the half-size point.
                let mean = dw[kl..=hi].iter().sum::<f32>() / (hi - kl + 1) as f32;
                let fc = round_freq(band_freq(kl).max(3000.0));
                let g = gain(mean);
                let reason = if excess {
                    format!("{} above {}", excess_word(fc, role.family), fmt_hz(fc))
                } else if fc >= 9000.0 {
                    format!("needs air above {}", fmt_hz(fc))
                } else {
                    format!("dull above {}", fmt_hz(fc))
                };
                cands.push(Band {
                    kind: T_HIGH_SHELF,
                    freq: fc,
                    gain: g,
                    q: 0.7,
                    reason,
                    score: g.abs() * 1.5,
                });
            } else if kl <= lo + 1 && f <= 200.0 {
                let mean = dw[lo..=kr].iter().sum::<f32>() / (kr - lo + 1) as f32;
                let fc = round_freq(band_freq(kr).min(300.0));
                let g = gain(mean);
                let reason = if excess {
                    format!("boomy below {}", fmt_hz(fc))
                } else {
                    format!("thin below {}", fmt_hz(fc))
                };
                cands.push(Band {
                    kind: T_LOW_SHELF,
                    freq: fc,
                    gain: g,
                    q: 0.7,
                    reason,
                    score: g.abs() * 1.5,
                });
            } else {
                let g = gain(m);
                let reason = if excess {
                    format!("{} at {}", excess_word(f, role.family), fmt_hz(f))
                } else {
                    format!("{} at {}", deficit_word(f), fmt_hz(f))
                };
                cands.push(Band {
                    kind: T_BELL,
                    freq: f,
                    gain: g,
                    q: q_of(oct).clamp(0.5, 2.5),
                    reason,
                    score: g.abs() * (0.5 + oct.min(2.0)),
                });
            }
        }
    }
    // The strongest first; ties low first.
    cands.retain(|c| !has_gain(c.kind) || c.gain.abs() >= 1.5);
    cands.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.freq.total_cmp(&b.freq)));
    let mut out: Vec<Band> = Vec::new();
    for c in cands {
        if out.len() >= MAX_BANDS {
            break;
        }
        let boost = has_gain(c.kind) && c.gain > 0.0;
        if boost
            && out
                .iter()
                .filter(|o| has_gain(o.kind) && o.gain > 0.0)
                .count()
                >= MAX_BOOSTS
        {
            continue;
        }
        let near = out.iter().any(|o| {
            let same_cut = o.kind == c.kind && !has_gain(c.kind);
            same_cut
                || (has_gain(o.kind)
                    && has_gain(c.kind)
                    && (o.freq / c.freq).log2().abs() < 1.0 / 3.0)
        });
        if near {
            continue;
        }
        out.push(c);
    }
    out.sort_by(|a, b| a.freq.total_cmp(&b.freq));
    for b in &mut out {
        b.gain = (b.gain * 10.0).round() / 10.0;
        b.freq = round_freq(b.freq);
        b.q = (b.q * 100.0).round() / 100.0;
    }
    Proposal {
        bands: out,
        offset,
        diff,
    }
}

/// Round to what a knob shows (three figures).
fn round_freq(f: f32) -> f32 {
    let step = if f < 100.0 {
        1.0
    } else if f < 1000.0 {
        5.0
    } else if f < 10000.0 {
        10.0
    } else {
        100.0
    };
    (f / step).round() * step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequencies_read_well() {
        assert_eq!(fmt_hz(80.0), "80 Hz");
        assert_eq!(fmt_hz(251.0), "250 Hz");
        assert_eq!(fmt_hz(3120.0), "3.1 kHz");
        assert_eq!(fmt_hz(2000.0), "2 kHz");
        assert_eq!(fmt_hz(12000.0), "12 kHz");
        assert!((q_of(1.0) - 1.414).abs() < 0.01);
    }
}

//! Filter design: the whole equaliser as a fixed chain of second-order
//! sections, computed the same way for the audio thread, the curve on the
//! display and auto gain.
//!
//! The kit's `Biquad` keeps its coefficients private, and NIRUEQ needs
//! them (first-order sections, a cheap magnitude for auto gain, and f64
//! state for low shelves at 192 kHz): the sections are `niruaudio::dsp::sos`
//! (they lived here until 0.70).
use crate::params::*;
use std::f64::consts::PI;

pub use niruaudio::dsp::sos::{butterworth_qs, Coefs};

/// Section slots of the chain, in processing order. Sections before
/// `PRE` run before the character stage, the rest after it.
pub const LC0: usize = 0; // 5 slots: 4 biquads + 1 first order
pub const BOOST: usize = 5;
pub const ATTEN: usize = 6;
pub const LM: usize = 7;
pub const HM: usize = 8;
pub const HIGH: usize = 9;
pub const PRE: usize = 10;
pub const TONE0: usize = 10; // 2 slots: the character's tone
pub const HC0: usize = 12; // 3 slots: 2 biquads + 1 first order
pub const N_SECTIONS: usize = 15;

/// Low band: the boost and the cut are separate shelves. The cut sits a
/// little higher and is broader than the resonant boost, so turning both
/// up gives the old passive trick: more weight at the bottom and a dip
/// above it that clears the mud.
pub const BOOST_DB_PER_STEP: f32 = 1.5;
pub const ATTEN_DB_PER_STEP: f32 = 1.0;
pub const BOOST_Q: f32 = 1.0;
pub const ATTEN_Q: f32 = 0.45;
pub const ATTEN_RATIO: f32 = 3.0;

/// High band shapes.
pub const HIGH_SHELF_Q: f32 = 0.6;
pub const HIGH_BELL_Q: f32 = 0.7;

/// Everything the design needs, in plain units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub lowcut_order: usize,
    pub lowcut_freq: f32,
    pub low_freq: f32,
    pub low_boost: f32,
    pub low_atten: f32,
    pub lm_freq: f32,
    pub lm_gain: f32,
    pub lm_q: f32,
    pub hm_freq: f32,
    pub hm_gain: f32,
    pub hm_q: f32,
    pub high_freq: f32,
    pub high_bell: bool,
    pub high_gain: f32,
    pub highcut_order: usize,
    pub highcut_freq: f32,
    pub character: usize,
}

fn idx(v: f32, n: usize) -> usize {
    (v.max(0.0).round() as usize).min(n - 1)
}

impl Settings {
    pub fn from_values(v: &[f32]) -> Settings {
        Settings {
            lowcut_order: LOWCUT_ORDERS[idx(v[LOWCUT_SLOPE], LOWCUT_ORDERS.len())],
            lowcut_freq: v[LOWCUT_FREQ],
            low_freq: LOW_HZ[idx(v[LOW_FREQ], LOW_HZ.len())],
            low_boost: v[LOW_BOOST],
            low_atten: v[LOW_ATTEN],
            lm_freq: v[LM_FREQ],
            lm_gain: v[LM_GAIN],
            lm_q: v[LM_Q],
            hm_freq: v[HM_FREQ],
            hm_gain: v[HM_GAIN],
            hm_q: v[HM_Q],
            high_freq: HIGH_HZ[idx(v[HIGH_FREQ], HIGH_HZ.len())],
            high_bell: v[HIGH_SHAPE] >= 0.5,
            high_gain: v[HIGH_GAIN],
            highcut_order: HIGHCUT_ORDERS[idx(v[HIGHCUT_SLOPE], HIGHCUT_ORDERS.len())],
            highcut_freq: v[HIGHCUT_FREQ],
            character: idx(v[CHARACTER], CHARACTERS.len()),
        }
    }
}

/// The character's fixed tone (two sections): small, level-independent
/// curve shaping that goes with its saturation.
pub fn tone(character: usize, sr: f32) -> [Coefs; 2] {
    match character {
        // Console: a touch of weight at the bottom, the top rounded off
        // like a line transformer.
        1 => [
            Coefs::low_shelf(sr, 35.0, 0.7, 0.5),
            Coefs::high_shelf(sr, 16000.0, 0.7, -0.6),
        ],
        // Tube: a warmer low middle and a softer top.
        2 => [
            Coefs::low_shelf(sr, 110.0, 0.6, 0.8),
            Coefs::high_shelf(sr, 11000.0, 0.6, -1.0),
        ],
        // Tape: the head bump and a gentle loss of air.
        3 => [
            Coefs::peak(sr, 70.0, 1.0, 1.4),
            Coefs::high_shelf(sr, 10000.0, 0.6, -1.8),
        ],
        _ => [Coefs::IDENTITY; 2],
    }
}

/// The whole chain for a set of settings.
pub fn design(s: &Settings, sr: f32) -> [Coefs; N_SECTIONS] {
    let mut c = [Coefs::IDENTITY; N_SECTIONS];
    // Low cut: Butterworth, built from second-order sections plus one
    // first-order section for odd orders.
    let qs = butterworth_qs(s.lowcut_order);
    for (k, q) in qs.iter().enumerate() {
        c[LC0 + k] = Coefs::high_pass(sr, s.lowcut_freq, *q);
    }
    if s.lowcut_order % 2 == 1 {
        c[LC0 + 4] = Coefs::high_pass1(sr, s.lowcut_freq);
    }
    c[BOOST] = Coefs::low_shelf(sr, s.low_freq, BOOST_Q, s.low_boost * BOOST_DB_PER_STEP);
    c[ATTEN] = Coefs::low_shelf(
        sr,
        s.low_freq * ATTEN_RATIO,
        ATTEN_Q,
        -s.low_atten * ATTEN_DB_PER_STEP,
    );
    c[LM] = Coefs::peak(sr, s.lm_freq, s.lm_q, s.lm_gain);
    c[HM] = Coefs::peak(sr, s.hm_freq, s.hm_q, s.hm_gain);
    c[HIGH] = if s.high_bell {
        Coefs::peak(sr, s.high_freq, HIGH_BELL_Q, s.high_gain)
    } else {
        Coefs::high_shelf(sr, s.high_freq, HIGH_SHELF_Q, s.high_gain)
    };
    let t = tone(s.character, sr);
    c[TONE0] = t[0];
    c[TONE0 + 1] = t[1];
    let hq = butterworth_qs(s.highcut_order);
    for (k, q) in hq.iter().enumerate() {
        c[HC0 + k] = Coefs::low_pass(sr, s.highcut_freq, *q);
    }
    if s.highcut_order % 2 == 1 {
        c[HC0 + 2] = Coefs::low_pass1(sr, s.highcut_freq);
    }
    c
}

/// The response of the chain in dB at `f`.
pub fn response_db(c: &[Coefs; N_SECTIONS], sr: f32, f: f32) -> f32 {
    let w = 2.0 * PI * f as f64 / sr as f64;
    let (c1, c2) = (w.cos(), (2.0 * w).cos());
    let p: f64 = c.iter().map(|s| s.mag2_cos(c1, c2)).product();
    (10.0 * p.max(1e-30).log10()) as f32
}

/// Frequencies (and weights) auto gain averages the power over.
pub const AUTO_POINTS: usize = 40;

/// The table auto gain uses: (cos w, cos 2w, weight) at log-spaced
/// frequencies from 20 Hz to 20 kHz (or Nyquist), weighted like a rough
/// loudness curve so that the extremes count less than the middle.
pub fn auto_table(sr: f32) -> [(f64, f64, f64); AUTO_POINTS] {
    let mut t = [(1.0, 1.0, 0.0); AUTO_POINTS];
    for (i, e) in t.iter_mut().enumerate() {
        let f = 20.0 * 1000f64.powf(i as f64 / (AUTO_POINTS - 1) as f64);
        if f >= sr as f64 * 0.47 {
            continue;
        }
        let w = 2.0 * PI * f / sr as f64;
        let lo = 1.0 / (1.0 + (40.0 / f).powi(2)).sqrt();
        let hi = 1.0 / (1.0 + (f / 12000.0).powi(2)).sqrt();
        *e = (w.cos(), (2.0 * w).cos(), lo * hi);
    }
    t
}

/// The gain (linear) that keeps the weighted power of the chain at unity,
/// limited to +-12 dB.
pub fn auto_gain(c: &[Coefs; N_SECTIONS], table: &[(f64, f64, f64); AUTO_POINTS]) -> f32 {
    let mut num = 0.0;
    let mut den = 0.0;
    for &(c1, c2, w) in table.iter() {
        if w <= 0.0 {
            continue;
        }
        let p: f64 = c.iter().map(|s| s.mag2_cos(c1, c2)).product();
        num += w * p;
        den += w;
    }
    if den <= 0.0 || num <= 0.0 {
        return 1.0;
    }
    let g = (den / num).sqrt();
    g.clamp(0.251_188_6, 3.981_071_7) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use niruaudio::param::ParamInfo;

    fn defaults() -> Vec<f32> {
        PARAMS.iter().map(|p: &ParamInfo| p.default).collect()
    }

    /// The analog prototype's magnitude in dB at `f` (corner `f0`).
    fn analog_db(n: [f64; 3], d: [f64; 3], f0: f64, f: f64) -> f64 {
        let o = f / f0;
        let (nr, ni) = (n[2] - n[0] * o * o, n[1] * o);
        let (dr, di) = (d[2] - d[0] * o * o, d[1] * o);
        10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).log10()
    }

    #[test]
    fn high_curves_are_not_cramped_at_nyquist() {
        // The bilinear cookbook squeezes a 12 kHz bell at 44.1 kHz and
        // pulls it to 0 dB at Nyquist (about 9 dB off at the top); the
        // matched sections follow the analog curve within 1 dB.
        for &sr in &[44100.0f32, 48000.0, 96000.0] {
            for &(f0, q, db) in &[
                (12000.0f32, 0.7f32, 9.0f32),
                (16000.0, 1.5, -8.0),
                (8000.0, 0.5, 6.0),
            ] {
                let a = 10f64.powf(db as f64 / 40.0);
                let qq = q as f64;
                let c = Coefs::peak(sr, f0, q, db);
                for k in 1..=18 {
                    let f = (sr as f64 * 0.5) * k as f64 / 20.0;
                    let want =
                        analog_db([1.0, a / qq, 1.0], [1.0, 1.0 / (a * qq), 1.0], f0 as f64, f);
                    let got = 10.0 * c.mag2(sr, f as f32).log10();
                    assert!(
                        (got - want).abs() < 1.0,
                        "bell {f0} {db} at {sr}: {f:.0} Hz {got:.2} for {want:.2}"
                    );
                }
            }
            for &(f0, db) in &[(10000.0f32, 6.0f32), (5000.0, -9.0), (16000.0, 4.0)] {
                let a = 10f64.powf(db as f64 / 40.0);
                let k = a.sqrt() / HIGH_SHELF_Q as f64;
                let c = Coefs::high_shelf(sr, f0, HIGH_SHELF_Q, db);
                for i in 1..=19 {
                    let f = (sr as f64 * 0.5) * i as f64 / 20.0;
                    let want = analog_db([a * a, a * k, a], [1.0, k, a], f0 as f64, f);
                    let got = 10.0 * c.mag2(sr, f as f32).log10();
                    assert!(
                        (got - want).abs() < 1.0,
                        "shelf {f0} {db} at {sr}: {f:.0} Hz {got:.2} for {want:.2}"
                    );
                }
            }
        }
    }

    #[test]
    fn low_curves_are_unchanged_in_shape() {
        // Far below Nyquist the matched sections are the analog curves.
        let sr = 48000.0;
        let c = Coefs::low_shelf(sr, 100.0, 1.0, 6.0);
        assert!((10.0 * c.mag2(sr, 10.0).log10() - 6.0).abs() < 0.1);
        assert!((10.0 * c.mag2(sr, 100.0).log10() - 3.0).abs() < 0.05);
        assert!((10.0 * c.mag2(sr, 5000.0).log10()).abs() < 0.05);
        let b = Coefs::peak(sr, 1000.0, 2.0, -10.0);
        assert!((10.0 * b.mag2(sr, 1000.0).log10() + 10.0).abs() < 0.05);
        assert!((10.0 * b.mag2(sr, 20.0).log10()).abs() < 0.05);
    }

    #[test]
    fn flat_is_identity() {
        let c = design(&Settings::from_values(&defaults()), 48000.0);
        assert!(c.iter().all(|s| *s == Coefs::IDENTITY));
        let t = auto_table(48000.0);
        assert_eq!(auto_gain(&c, &t), 1.0);
    }

    #[test]
    fn first_order_sections_are_3db_at_the_corner() {
        for sr in [44100.0, 96000.0] {
            let hp = Coefs::high_pass1(sr, 100.0);
            let lp = Coefs::low_pass1(sr, 5000.0);
            let db = |c: Coefs, f| 10.0 * c.mag2(sr, f).log10();
            assert!((db(hp, 100.0) + 3.01).abs() < 0.05);
            assert!((db(lp, 5000.0) + 3.01).abs() < 0.05);
            assert!(db(hp, 10000.0).abs() < 0.01);
        }
    }

    /// Print the passive low trick so its shape can be checked by eye.
    #[test]
    fn low_band_boost_and_cut_makes_a_dip_above_the_bump() {
        let mut v = defaults();
        v[LOW_FREQ] = 2.0; // 60 Hz
        v[LOW_BOOST] = 8.0;
        v[LOW_ATTEN] = 6.0;
        let c = design(&Settings::from_values(&v), 48000.0);
        let r = |f| response_db(&c, 48000.0, f);
        let curve: Vec<String> = [
            15.0, 20.0, 30.0, 45.0, 60.0, 90.0, 130.0, 200.0, 300.0, 500.0,
        ]
        .iter()
        .map(|f| format!("{f}: {:.1}", r(*f)))
        .collect();
        eprintln!("boost 8 + atten 6 at 60 Hz: {}", curve.join(", "));
        assert!(r(25.0) > 5.0, "bump {}", r(25.0));
        let dip = [130.0, 160.0, 200.0, 250.0, 300.0]
            .iter()
            .map(|f| r(*f))
            .fold(f32::MAX, f32::min);
        assert!(dip < -1.0, "dip {dip}");
        assert!(r(2000.0).abs() < 0.3);
    }
}

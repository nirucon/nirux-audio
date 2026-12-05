//! Tests of the detail layer (0.15): stage switches, band solo, the
//! multiband's per band controls, the M/S EQ, the limiter's character,
//! dither curves, punch and restore.
use crate::chain::{Chain, Profile, Settings, TrackTone};
use crate::params::*;
use crate::presets::test_mix;

pub fn render(values: &[f32], secs: f32) -> (Vec<f32>, Vec<f32>) {
    render_solo(values, secs, crate::listen::NONE)
}

pub fn render_solo(values: &[f32], secs: f32, solo: u32) -> (Vec<f32>, Vec<f32>) {
    let sr = 48000.0;
    let (mut l, mut r) = test_mix(sr, secs);
    let drive = values[LOUDNESS] + 20.0;
    let s = Settings::new(values, Profile::Master, &TrackTone::default(), 0.0, drive);
    let mut c = Chain::new(sr);
    c.solo = solo;
    c.prepare(&s);
    c.process(&s, &mut l, &mut r);
    (l, r)
}

/// Every macro and stage working.
pub fn all_on() -> Vec<f32> {
    let mut v = defaults();
    for m in MACROS {
        v[m] = if PARAMS[m].min < 0.0 { 60.0 } else { 70.0 };
    }
    v[CLIP] = 40.0;
    v[DEESS] = 50.0;
    v[MB_AMOUNT] = 60.0;
    v[MONO_BELOW] = 120.0;
    v[SIDE_AIR] = 2.0;
    v
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

#[test]
fn every_stage_switch_takes_its_stage_out() {
    let base = render(&all_on(), 2.0);
    for (p, name) in STAGE_SWITCHES {
        let mut v = all_on();
        v[p] = 0.0;
        let off = render(&v, 2.0);
        assert_ne!(off, base, "{name} off changed nothing");
    }
}

#[test]
fn a_stage_off_is_the_same_as_its_amount_at_zero() {
    for (switch, amount) in [(COLOUR_ON, WARMTH), (TAPE_ON, TAPE), (CLIP_ON, CLIP)] {
        let mut a = all_on();
        a[switch] = 0.0;
        let mut b = all_on();
        b[amount] = 0.0;
        assert_eq!(render(&a, 1.5), render(&b, 1.5), "{}", PARAMS[switch].key);
    }
    // EQ off: the tone EQ is flat (Weight, Air and the shelves are gone).
    let mut v = defaults();
    v[WEIGHT] = 80.0;
    v[AIR] = -50.0;
    v[EQ_ON] = 0.0;
    let s = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
    for f in [30.0, 1000.0, 15000.0] {
        assert!(crate::blocks::tone_response_db(&s.tone, 48000.0, f).abs() < 1e-3);
    }
}

#[test]
fn the_limiter_off_lets_peaks_over_the_ceiling_but_not_over_full_scale() {
    let mut v = all_on();
    v[LOUDNESS] = -6.0;
    v[CLIP_ON] = 0.0;
    let (l, r) = render(&v, 2.0);
    let ceiling = niruaudio::dsp::db_to_gain(v[CEILING]);
    assert!(peak(&l).max(peak(&r)) <= ceiling * 1.001);
    v[LIMITER_ON] = 0.0;
    let (l, r) = render(&v, 2.0);
    let p = peak(&l).max(peak(&r));
    assert!(p > ceiling * 1.05, "{p}");
    assert!(p <= 1.0, "{p}");
}

#[test]
fn soloing_a_multiband_band_plays_only_that_band() {
    use crate::listen::{MB_HIGH, MB_LOW};
    // No colour and little limiting, so nothing adds harmonics after it.
    let mut v = all_on();
    v[WARMTH] = 0.0;
    v[TAPE] = 0.0;
    v[CLIP] = 0.0;
    v[LOUDNESS] = -24.0;
    let band = |x: &[f32], lo: f32, hi: f32| {
        use crate::filters::{cascade, Coefs, Section};
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let mut f = [
            Section::new(Coefs::high_pass(48000.0, lo, q)),
            Section::new(Coefs::low_pass(48000.0, hi, q)),
        ];
        let e: f64 = x[48000..]
            .iter()
            .map(|v| cascade(&mut f, *v as f64).powi(2))
            .sum();
        10.0 * (e + 1e-20).log10()
    };
    let (full, _) = render(&v, 2.0);
    let (low, _) = render_solo(&v, 2.0, MB_LOW);
    let (high, _) = render_solo(&v, 2.0, MB_HIGH);
    // The low band keeps the lows and loses the top, the high band the
    // reverse (the colour stages after it add a few harmonics).
    let t = [
        band(&full, 10000.0, 16000.0),
        band(&low, 10000.0, 16000.0),
        band(&full, 30.0, 80.0),
        band(&high, 30.0, 80.0),
        band(&low, 30.0, 80.0),
    ];
    assert!(t[1] < t[0] - 20.0, "{t:?}");
    assert!(t[3] < t[2] - 20.0, "{t:?}");
    assert!((t[4] - t[2]).abs() < 3.0, "{t:?}");
}

#[test]
fn solo_is_never_part_of_the_settings() {
    // Settings (what renders and the measurement keys see) come from the
    // parameters only; solo is a chain field the real-time engine sets.
    let v = all_on();
    let a = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
    let b = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
    assert_eq!(a, b);
    assert_eq!(Chain::new(48000.0).solo, crate::listen::NONE);
}

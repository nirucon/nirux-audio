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
    v[MS_ON] = 1.0;
    v[MS_MID + M_BELL] = 2.0;
    v[MS_SIDE + M_HIGH] = 2.0;
    v[SIDE_CUT] = 80.0;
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

fn band_db(x: &[f32], lo: f32, hi: f32) -> f64 {
    use crate::filters::{cascade, Coefs, Section};
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let mut f = [
        Section::new(Coefs::high_pass(48000.0, lo, q)),
        Section::new(Coefs::low_pass(48000.0, hi, q)),
    ];
    let skip = x.len() / 2;
    let e: f64 = x[skip..]
        .iter()
        .map(|v| cascade(&mut f, *v as f64).powi(2))
        .sum();
    10.0 * (e + 1e-20).log10()
}

/// The multiband alone on the test mix (the rest neutral, no limiting).
fn mb_only(v: &[f32]) -> (Vec<f32>, [f32; 3]) {
    use crate::blocks::Multiband;
    let s = Settings::new(v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
    let (l, r) = test_mix(48000.0, 4.0);
    let mut a: Vec<f64> = l.iter().map(|x| *x as f64).collect();
    let mut b: Vec<f64> = r.iter().map(|x| *x as f64).collect();
    let mut mb = Multiband::new(48000.0);
    mb.jump(&s.mb);
    let mut gr = [0.0f32; 3];
    for (x, y) in a.chunks_mut(32).zip(b.chunks_mut(32)) {
        mb.process(&s.mb, None, x, y);
        for k in 0..3 {
            gr[k] = gr[k].max(mb.peak_gr[k]);
        }
    }
    (a.iter().map(|x| *x as f32).collect(), gr)
}

#[test]
fn multiband_bands_set_by_hand_hold_without_the_amount() {
    let mut v = defaults();
    let (_, gr) = mb_only(&v);
    assert_eq!(gr, [0.0; 3]);
    v[MB_BANDS[0] + B_THR] = 1.0;
    v[MB_BANDS[0] + B_RATIO] = 4.0;
    v[MB_BANDS[0] + B_ATTACK] = 2.0;
    v[MB_BANDS[0] + B_RELEASE] = 80.0;
    let (_, gr) = mb_only(&v);
    assert!(gr[0] > 2.0, "{gr:?}");
    assert!(gr[1] == 0.0 && gr[2] == 0.0, "{gr:?}");
}

#[test]
fn multiband_band_gain_moves_only_its_band() {
    let v = defaults();
    let mut up = defaults();
    up[MB_BANDS[2] + B_GAIN] = 6.0;
    let (a, _) = mb_only(&v);
    let (dry, _) = test_mix(48000.0, 4.0);
    let (b, _) = mb_only(&up);
    // Neutral: the multiband is not running at all.
    assert_eq!(a, dry);
    let hi = band_db(&b, 9000.0, 16000.0) - band_db(&dry, 9000.0, 16000.0);
    let lo = band_db(&b, 30.0, 70.0) - band_db(&dry, 30.0, 70.0);
    assert!((hi - 6.0).abs() < 0.8, "{hi}");
    assert!(lo.abs() < 0.3, "{lo}");
}

#[test]
fn the_multiband_amount_still_works_with_the_bands_on_auto() {
    let mut v = defaults();
    v[MB_AMOUNT] = 80.0;
    let (_, gr) = mb_only(&v);
    assert!(gr.iter().any(|g| *g > 0.5), "{gr:?}");
    // And per band settings at their Auto end are exactly the amount's.
    let s = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
    assert_eq!(s.mb.thr, [None; 3]);
    assert_eq!(s.mb.ratio, [None; 3]);
}

/// Level change (dB) the M/S EQ makes on a centred or a side tone.
fn ms_gain(v: &[f32], f: f32, side: bool) -> f64 {
    use crate::blocks::MsEq;
    let sr = 48000.0;
    let s = Settings::new(v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
    let n = 48000;
    let x: Vec<f64> = (0..n)
        .map(|i| 0.3 * (std::f64::consts::TAU * f as f64 * i as f64 / sr as f64).sin())
        .collect();
    let mut l = x.clone();
    let mut r: Vec<f64> = x.iter().map(|v| if side { -v } else { *v }).collect();
    let mut eq = MsEq::new(sr);
    eq.jump(&s.ms);
    for (a, b) in l.chunks_mut(32).zip(r.chunks_mut(32)) {
        eq.process(&s.ms, a, b);
    }
    let e = |y: &[f64]| y[n / 2..].iter().map(|v| v * v).sum::<f64>();
    10.0 * (e(&l) / e(&x[..])).log10()
}

#[test]
fn ms_eq_works_on_its_own_channel_only() {
    let mut v = defaults();
    // Off by default: nothing at all.
    assert!(ms_gain(&v, 1000.0, false).abs() < 1e-9);
    v[MS_ON] = 1.0;
    v[MS_MID + M_BELL] = 6.0;
    v[MS_MID + M_BELL_HZ] = 1000.0;
    v[MS_SIDE + M_HIGH] = -4.0;
    let mid_1k = ms_gain(&v, 1000.0, false);
    let side_1k = ms_gain(&v, 1000.0, true);
    assert!((mid_1k - 6.0).abs() < 0.2, "{mid_1k}");
    assert!(side_1k.abs() < 0.2, "{side_1k}");
    let side_top = ms_gain(&v, 16000.0, true);
    let mid_top = ms_gain(&v, 16000.0, false);
    assert!((side_top + 4.0).abs() < 0.4, "{side_top}");
    assert!(mid_top.abs() < 0.2, "{mid_top}");
}

#[test]
fn side_low_cut_tightens_the_sides_and_leaves_the_centre() {
    let mut v = defaults();
    v[MS_ON] = 1.0;
    v[SIDE_CUT] = 120.0;
    assert!(ms_gain(&v, 40.0, true) < -20.0);
    assert!(ms_gain(&v, 40.0, false).abs() < 0.1);
    assert!(ms_gain(&v, 1000.0, true).abs() < 0.2);
    // The curve display agrees with the audio.
    let s = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
    let curve = crate::blocks::ms_response_db(&s.ms.side, s.ms.side_cut, 48000.0, 40.0);
    assert!(
        (curve as f64 - ms_gain(&v, 40.0, true)).abs() < 1.0,
        "{curve}"
    );
}

#[test]
fn the_de_esser_on_the_side_leaves_the_centre_alone() {
    use crate::blocks::DynEq;
    let sr = 48000.0;
    let run = |mode: f32, side_tone: bool| {
        let mut v = defaults();
        v[DEESS] = 100.0;
        v[DEESS_MODE] = mode;
        let s = Settings::new(&v, Profile::Master, &TrackTone::default(), 0.0, 0.0);
        let n = 96000;
        // A bed, then a burst of ess in the centre or on the sides.
        let mut l = vec![0.0f64; n];
        let mut r = vec![0.0f64; n];
        for i in 0..n {
            let t = i as f64 / sr as f64;
            let bed = 0.4 * (std::f64::consts::TAU * 200.0 * t).sin();
            let ess = if i > n / 2 {
                0.1 * (std::f64::consts::TAU * 8000.0 * t).sin()
            } else {
                0.0
            };
            l[i] = bed + ess;
            r[i] = bed + if side_tone { -ess } else { ess };
        }
        let x = l.clone();
        let mut d = DynEq::new(sr);
        for (a, b) in l.chunks_mut(32).zip(r.chunks_mut(32)) {
            d.process(&s.dynamics, a, b);
        }
        // Right after the ess comes in (the de-esser reacts to what
        // sticks out of the recent balance).
        // The ess only (a high-pass well above the bed).
        let e = |y: &[f64]| {
            use crate::filters::{cascade, Coefs, Section};
            let c = Coefs::high_pass(sr, 3000.0, std::f64::consts::FRAC_1_SQRT_2);
            let mut f = [Section::new(c), Section::new(c)];
            y.iter()
                .enumerate()
                .map(|(i, v)| (i, cascade(&mut f, *v)))
                .filter(|(i, _)| (n / 2 + 2400..n / 2 + 19200).contains(i))
                .map(|(_, v)| v * v)
                .sum::<f64>()
        };
        10.0 * (e(&l) / e(&x)).log10()
    };
    // Side mode: a centred ess is untouched, a side ess is cut.
    assert!(run(2.0, false).abs() < 0.05, "{}", run(2.0, false));
    assert!(run(2.0, true) < -2.0, "{}", run(2.0, true));
    // Mid mode: the reverse.
    assert!(run(1.0, true).abs() < 0.05, "{}", run(1.0, true));
    assert!(run(1.0, false) < -2.0, "{}", run(1.0, false));
}

#[test]
fn every_limiter_character_holds_the_ceiling_and_sounds_its_own() {
    let mut v = all_on();
    v[LOUDNESS] = -7.0;
    v[CLIP] = 0.0;
    let ceiling = niruaudio::dsp::db_to_gain(v[CEILING]);
    let base = render(&v, 2.0);
    for ch in 1..LIM_CHARACTERS.len() {
        let mut w = v.clone();
        w[LIM_CHARACTER] = ch as f32;
        let out = render(&w, 2.0);
        assert_ne!(out, base, "{}", LIM_CHARACTERS[ch]);
        let p = peak(&out.0).max(peak(&out.1));
        assert!(p <= ceiling * 1.001, "{}: {p}", LIM_CHARACTERS[ch]);
    }
    for la in [0.2, 0.7, 1.2] {
        let mut w = v.clone();
        w[LIM_LOOKAHEAD] = la;
        let out = render(&w, 2.0);
        assert_ne!(out, base);
        let p = peak(&out.0).max(peak(&out.1));
        assert!(p <= ceiling * 1.001, "{la} ms: {p}");
    }
    // The delay never changes (hosts and the app's alignment rely on it).
    let mut c = Chain::new(48000.0);
    let lat = c.latency();
    let mut w = v.clone();
    w[LIM_CHARACTER] = 1.0;
    w[LIM_LOOKAHEAD] = 0.3;
    let s = Settings::new(&w, Profile::Master, &TrackTone::default(), 0.0, 0.0);
    c.prepare(&s);
    assert_eq!(c.latency(), lat);
}

#[test]
fn dither_curves_put_the_noise_where_they_say() {
    use crate::dither::{quantize_block, DitherKind};
    // A quiet 1 kHz tone at 16 bits: the error's share below 4 kHz.
    let n = 1 << 15;
    let x: Vec<f32> = (0..n)
        .map(|i| 0.01 * (std::f32::consts::TAU * 1000.0 * i as f32 / 44100.0).sin())
        .collect();
    let low_noise = |kind: DitherKind| {
        let (mut l, mut r) = (x.clone(), x.clone());
        quantize_block(&mut l, &mut r, 16, kind, 9);
        // Every value on the 16-bit grid.
        assert!(l.iter().all(|v| (v * 32768.0).fract() == 0.0));
        // The error's power below 4 kHz (an FFT of the whole block).
        use niruaudio::dsp::fft::{Complex, Fft};
        let mut buf: Vec<Complex> = l
            .iter()
            .zip(&x)
            .map(|(a, b)| Complex::new(a - b, 0.0))
            .collect();
        Fft::new(n).forward(&mut buf);
        let top = (4000.0 / 44100.0 * n as f64) as usize;
        let acc: f64 = buf[1..top].iter().map(|c| c.norm_sqr() as f64).sum();
        10.0 * (acc / n as f64).log10()
    };
    let tpdf = low_noise(DitherKind::Tpdf);
    for kind in [
        DitherKind::Shaped,
        DitherKind::ShapedLight,
        DitherKind::ShapedE,
        DitherKind::ShapedFirst,
    ] {
        let d = low_noise(kind);
        assert!(d < tpdf - 3.0, "{kind:?}: {d} vs TPDF {tpdf}");
    }
}

#[test]
fn the_dither_choice_reaches_every_word_length() {
    use crate::dither::DitherKind;
    use crate::render::dither_kind;
    let mut v = defaults();
    assert_eq!(dither_kind(&v, 16), DitherKind::Shaped);
    assert_eq!(dither_kind(&v, 24), DitherKind::Tpdf);
    v[DITHER_SHAPE] = 2.0;
    assert_eq!(dither_kind(&v, 16), DitherKind::ShapedE);
    v[DITHER] = 3.0;
    assert_eq!(dither_kind(&v, 24), DitherKind::ShapedE);
    v[DITHER] = 1.0;
    assert_eq!(dither_kind(&v, 24), DitherKind::Off);
    // Old projects without the curve: F-weighted, as before.
    let old: Vec<f32> = defaults()[..DITHER_SHAPE].to_vec();
    assert_eq!(dither_kind(&old, 16), DitherKind::Shaped);
}

#[test]
fn punch_lifts_the_attacks_and_zero_is_off() {
    use crate::blocks::{Punch, PunchSettings};
    let sr = 48000.0;
    let (l, r) = test_mix(sr, 4.0);
    let run = |amount: f32, speed: usize| {
        let s = PunchSettings { amount, speed };
        let mut p = Punch::new(sr);
        p.jump(&s);
        let mut a: Vec<f64> = l.iter().map(|v| *v as f64).collect();
        let mut b: Vec<f64> = r.iter().map(|v| *v as f64).collect();
        for (x, y) in a.chunks_mut(32).zip(b.chunks_mut(32)) {
            p.process(&s, x, y);
        }
        a
    };
    let crest = |x: &[f64]| {
        let x = &x[x.len() / 2..];
        let pk = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let rms = (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt();
        20.0 * (pk / rms).log10()
    };
    let dry: Vec<f64> = l.iter().map(|v| *v as f64).collect();
    assert_eq!(run(0.0, 1), dry);
    for speed in 0..3 {
        let c = crest(&run(0.8, speed));
        assert!(
            c > crest(&dry) + 0.8,
            "speed {speed}: {c} vs {}",
            crest(&dry)
        );
    }
    // In the chain: a stage of its own, off by default.
    let mut v = defaults();
    v[PUNCH] = 60.0;
    assert_ne!(render(&v, 1.0), render(&defaults(), 1.0));
}

#[test]
fn restore_is_a_repair_saved_only_when_used_and_offered_for_squashed_mixes() {
    use crate::project::{Project, Repair, Track};
    use crate::readiness::{apply, Fix, RESTORE_FIX};
    let mut p = Project::default();
    p.tracks.push(Track {
        file: "/x/a.wav".into(),
        ..Default::default()
    });
    let before = p.to_toml();
    assert!(!before.contains("restore ="));
    assert!(!Repair::default().active());
    let mut m = defaults();
    apply(&Fix::Restore(0), &mut p, &mut m);
    assert_eq!(p.tracks[0].repair.restore, RESTORE_FIX);
    assert!(p.tracks[0].repair.active());
    let text = p.to_toml();
    assert!(text.contains("restore = 50"), "{text}");
    let back = Project::from_toml(&text, None).unwrap();
    assert_eq!(back.tracks[0].repair.restore, RESTORE_FIX);
    // The fix leaves the album chain alone.
    assert_eq!(m, defaults());
}

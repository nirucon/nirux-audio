use crate::engine::{defaults, scope, Engine};
use crate::meter::Meter;
use crate::params::*;
use crate::FACTORY;
use niruaudio::preset::parse_preset;
use niruaudio::shared::AtomicF32;

const SR: f32 = 48000.0;

fn noise(n: usize, seed: u32) -> (Vec<f32>, Vec<f32>) {
    let mut s = seed | 1;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let l: Vec<f32> = (0..n).map(|_| 0.3 * next()).collect();
    let r: Vec<f32> = (0..n).map(|_| 0.3 * next()).collect();
    (l, r)
}

fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / SR).sin())
        .collect()
}

fn run_with(e: &mut Engine, v: &[f32], l: &[f32], r: &[f32], block: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut a, mut b) = (l.to_vec(), r.to_vec());
    for (x, y) in a.chunks_mut(block).zip(b.chunks_mut(block)) {
        e.process(v, true, x, y, None);
    }
    (a, b)
}

/// Settle the ramps at `v` first, then render.
fn run(v: &[f32], l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut e = Engine::new(SR);
    let z = vec![0.0; 4800];
    run_with(&mut e, v, &z, &z, 256);
    run_with(&mut e, v, l, r, 256)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn defaults_pass_the_input_bit_for_bit() {
    let (l, r) = noise(20000, 3);
    for block in [1, 17, 512, 4096] {
        let mut e = Engine::new(SR);
        let (a, b) = run_with(&mut e, &defaults(), &l, &r, block);
        assert!(a == l && b == r, "block {block}");
    }
}

#[test]
fn polarity_swap_and_channel_modes() {
    let (l, r) = noise(9600, 5);
    let check = |set: &[(usize, f32)], f: &dyn Fn(f32, f32) -> (f32, f32)| {
        let mut v = defaults();
        for (k, x) in set {
            v[*k] = *x;
        }
        let (a, b) = run(&v, &l, &r);
        for i in 0..l.len() {
            let (ea, eb) = f(l[i], r[i]);
            assert!(
                (a[i] - ea).abs() < 1e-6 && (b[i] - eb).abs() < 1e-6,
                "{set:?} at {i}"
            );
        }
    };
    check(&[(INVERT_L, 1.0)], &|l, r| (-l, r));
    check(&[(INVERT_R, 1.0)], &|l, r| (l, -r));
    check(&[(SWAP, 1.0)], &|l, r| (r, l));
    check(&[(MODE, M_MONO as f32)], &|l, r| {
        (0.5 * (l + r), 0.5 * (l + r))
    });
    check(&[(MODE, M_LEFT as f32)], &|l, _| (l, l));
    check(&[(MODE, M_RIGHT as f32)], &|_, r| (r, r));
    check(&[(MODE, M_SIDE as f32)], &|l, r| {
        (0.5 * (l - r), 0.5 * (l - r))
    });
    check(&[(MODE, M_ENCODE as f32)], &|l, r| {
        (0.5 * (l + r), 0.5 * (l - r))
    });
    check(&[(MONO_CHECK, 1.0)], &|l, r| (0.5 * (l + r), 0.5 * (l + r)));
    check(&[(TRIM, -6.0), (GAIN, 6.0)], &|l, r| (l, r));
}

#[test]
fn ms_encode_then_decode_gives_the_input_back() {
    let (l, r) = noise(9600, 9);
    let mut enc = defaults();
    enc[MODE] = M_ENCODE as f32;
    let mut dec = defaults();
    dec[MODE] = M_DECODE as f32;
    let (m, s) = run(&enc, &l, &r);
    let (a, b) = run(&dec, &m, &s);
    for i in 0..l.len() {
        assert!((a[i] - l[i]).abs() < 1e-6 && (b[i] - r[i]).abs() < 1e-6);
    }
}

#[test]
fn width_zero_is_mono_and_200_doubles_the_side() {
    let (l, r) = noise(9600, 11);
    let mut v = defaults();
    v[WIDTH_PCT] = 0.0;
    let (a, b) = run(&v, &l, &r);
    assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-6));
    v[WIDTH_PCT] = 200.0;
    let (a, b) = run(&v, &l, &r);
    for i in 0..l.len() {
        let s_in = 0.5 * (l[i] - r[i]);
        let s_out = 0.5 * (a[i] - b[i]);
        assert!((s_out - 2.0 * s_in).abs() < 1e-5);
        assert!((0.5 * (a[i] + b[i]) - 0.5 * (l[i] + r[i])).abs() < 1e-5);
    }
}

#[test]
fn bass_mono_removes_low_side_only() {
    let mut v = defaults();
    v[BASS_MONO] = 120.0;
    let side = |f: f32| {
        let x = sine(f, 0.5, 48000);
        let neg: Vec<f32> = x.iter().map(|s| -s).collect();
        let (a, b) = run(&v, &x, &neg);
        let s: Vec<f32> = a.iter().zip(&b).map(|(x, y)| 0.5 * (x - y)).collect();
        20.0 * (rms(&s[24000..]) / rms(&x[24000..])).log10()
    };
    assert!(side(40.0) < -18.0, "{}", side(40.0));
    assert!(side(2000.0).abs() < 0.3, "{}", side(2000.0));
    // The mid is untouched at every frequency.
    let x = sine(40.0, 0.5, 48000);
    let (a, _) = run(&v, &x, &x);
    assert!((rms(&a[24000..]) / rms(&x[24000..]) - 1.0).abs() < 1e-4);
}

#[test]
fn the_dc_filter_removes_offset() {
    let mut v = defaults();
    v[DC] = 1.0;
    let x = vec![0.5f32; 96000];
    let (a, _) = run(&v, &x, &x);
    assert!(a[95000..].iter().all(|s| s.abs() < 1e-3), "{}", a[95999]);
}

#[test]
fn switches_do_not_click() {
    let x = sine(1000.0, 0.5, 48000);
    let mut e = Engine::new(SR);
    let mut v = defaults();
    let (mut a, mut b) = (x.clone(), x.clone());
    let mut max_step = 0.0f32;
    let mut prev = 0.0f32;
    for (k, (cl, cr)) in a.chunks_mut(480).zip(b.chunks_mut(480)).enumerate() {
        // Flip something every 10 ms.
        match k % 6 {
            0 => v[INVERT_L] = 1.0 - v[INVERT_L],
            1 => v[SWAP] = 1.0 - v[SWAP],
            2 => v[MODE] = ((v[MODE] as usize + 1) % MODES.len()) as f32,
            3 => v[MONO_CHECK] = 1.0 - v[MONO_CHECK],
            4 => v[DC] = 1.0 - v[DC],
            _ => v[WIDTH_PCT] = if v[WIDTH_PCT] > 100.0 { 0.0 } else { 200.0 },
        }
        e.process(&v, true, cl, cr, None);
        for s in cl.iter() {
            max_step = max_step.max((s - prev).abs());
            prev = *s;
        }
    }
    // A 1 kHz sine at 0.5 moves at most 0.065 per sample; switching
    // crossfades, so twice the sine's own slope is the limit.
    assert!(max_step < 0.14, "{max_step}");
}

#[test]
fn loudness_matches_ebu_tech_3341() {
    // Test 1 and 2: a 1 kHz stereo sine at -23 and -33 dBFS reads -23 and
    // -33 LUFS (momentary, short-term and integrated).
    for want in [-23.0f32, -33.0] {
        let amp = 10f32.powf(want / 20.0);
        let x = sine(1000.0, amp, 20 * 48000);
        let mut m = Meter::new(SR);
        for s in &x {
            m.tick(*s, *s);
        }
        for (name, got) in [
            ("momentary", m.momentary),
            ("short", m.short_term),
            ("integrated", m.integrated),
        ] {
            assert!((got - want).abs() < 0.1, "{name} {got} for {want}");
        }
    }
    // Gating: 10 s at -36, 60 s at -23, 10 s at -36 reads -23 (test 3).
    let mut m = Meter::new(SR);
    for (secs, db) in [(10, -36.0f32), (60, -23.0), (10, -36.0)] {
        let x = sine(1000.0, 10f32.powf(db / 20.0), secs * 48000);
        for s in &x {
            m.tick(*s, *s);
        }
    }
    assert!((m.integrated + 23.0).abs() < 0.1, "{}", m.integrated);
}

#[test]
fn true_peak_finds_peaks_between_samples() {
    // A quarter-rate sine at 45 degrees: samples at 0.707, the wave at 1.
    let x: Vec<f32> = (0..48000)
        .map(|i| (std::f32::consts::FRAC_PI_2 * i as f32 + std::f32::consts::FRAC_PI_4).sin())
        .collect();
    let mut m = Meter::new(SR);
    for s in &x {
        m.tick(*s, *s);
    }
    assert!(m.true_peak > -0.6 && m.true_peak < 0.3, "{}", m.true_peak);
    let sample_peak = 20.0 * x.iter().fold(0.0f32, |a, s| a.max(s.abs())).log10();
    assert!(m.true_peak > sample_peak + 2.0);
}

#[test]
fn correlation_reads_plus_and_minus_one() {
    let x = sine(440.0, 0.5, 48000);
    let mut m = Meter::new(SR);
    for s in &x {
        m.tick(*s, *s);
    }
    assert!(m.correlation > 0.99);
    let mut m = Meter::new(SR);
    for s in &x {
        m.tick(*s, -*s);
    }
    assert!(m.correlation < -0.99);
}

#[test]
fn the_meters_reach_the_editor() {
    let sc: Vec<AtomicF32> = (0..scope::LEN).map(|_| AtomicF32::new(0.0)).collect();
    let mut e = Engine::new(SR);
    let x = sine(1000.0, 10f32.powf(-23.0 / 20.0), 48000);
    let (mut a, mut b) = (x.clone(), x.clone());
    for (cl, cr) in a.chunks_mut(512).zip(b.chunks_mut(512)) {
        e.process(&defaults(), true, cl, cr, Some(&sc));
    }
    assert!((sc[scope::MOMENTARY].get() + 23.0).abs() < 0.2);
    assert!(sc[scope::CORRELATION].get() > 0.99);
    assert_eq!(sc[scope::RATE].get(), SR);
}

#[test]
fn silence_in_gives_silence_out_for_every_preset() {
    let z = vec![0.0f32; 48000];
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let (a, b) = run(&p.values, &z, &z);
        assert!(a.iter().chain(&b).all(|s| *s == 0.0), "{}", p.name);
    }
}

#[test]
fn presets_load_and_are_named() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        assert!(
            !p.name.is_empty() && names.insert(p.name.clone()),
            "{}",
            p.name
        );
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
}

#[test]
fn parameters_have_keys_short_names_and_help() {
    for p in PARAMS.iter() {
        assert!(!p.key.is_empty() && p.short.len() <= 8, "{}", p.key);
        assert!(
            !p.help.is_empty() && p.help.len() <= 40,
            "{}: {}",
            p.key,
            p.help
        );
    }
}

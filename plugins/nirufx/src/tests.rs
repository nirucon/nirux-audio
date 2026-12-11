//! NIRUFX tests: run with `cargo test -p nirufx --release`.
#![allow(clippy::needless_range_loop)]
use crate::fx::Fx;
use crate::params::*;
use crate::*;
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::dsp::Noise;
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;

/// Tests run one at a time so the cost measurement is not disturbed.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn set(v: &mut [f32], key: &str, text: &str) {
    let i = niruaudio::param::find(&PARAMS, key).unwrap();
    v[i] = PARAMS[i].parse(text).unwrap();
}

/// Run `fx` over stereo buffers in blocks of 256.
fn run_with(fx: &mut Fx, v: &[f32], t: &Transport, l: &mut [f32], r: &mut [f32]) {
    for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        fx.process(v, t, a, b);
    }
}

fn sine(sr: f32, hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / sr).sin())
        .collect()
}

fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut g = Noise::new(seed);
    (0..n).map(|_| amp * g.next()).collect()
}

#[test]
fn factory_presets_are_complete_and_unique() {
    let _serial = serial();
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User", "{} has a category", p.name);
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l == "[params]" {
                in_params = true;
                continue;
            }
            if in_params && !l.is_empty() && !l.starts_with('#') {
                let (k, v) = l.split_once('=').unwrap();
                let i = niruaudio::param::find(&PARAMS, k.trim())
                    .unwrap_or_else(|| panic!("{}: {k}", p.name));
                let v = v.trim().trim_matches('"');
                assert!(PARAMS[i].parse(v).is_some(), "{}: {k} = {v}", p.name);
            }
        }
    }
    // Categories are contiguous, so the menu shows each heading once.
    let cats: Vec<String> = FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true).category)
        .collect();
    for (i, c) in cats.iter().enumerate() {
        if i > 0 && cats[i - 1] != *c {
            assert!(!cats[..i].contains(c), "category {c} is split");
        }
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    assert_eq!(FACTORY.len(), 44);
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let _serial = serial();
    let spec = editor_spec();
    let mut used = vec![false; PARAMS.len()];
    for w in &spec.widgets {
        if let Widget::Knob { param, .. }
        | Widget::Switch { param, .. }
        | Widget::Toggle { param, .. } = w
        {
            used[*param] = true;
        }
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    for p in PARAMS.iter() {
        assert!(p.short.len() <= 8, "{}", p.key);
    }
}

#[test]
fn presets_sound_different() {
    let _serial = serial();
    // Each preset changes a test signal in its own way. The signal has a
    // falling spectrum like music (noise through a gentle low-pass).
    let mut z = 0.0;
    let x: Vec<f32> = noise(48000, 1.0, 11)
        .iter()
        .map(|w| {
            z += 0.06 * (w - z);
            0.9 * z + 0.04 * w
        })
        .collect();
    let mut outs: Vec<(String, Vec<f32>)> = Vec::new();
    // Sweep presets run cycles up to 8 bars long: their level is taken
    // over 16 seconds (whole cycles at 120 BPM), not over the start.
    let mut z = 0.0;
    let x16: Vec<f32> = noise(48000 * 16, 1.0, 11)
        .iter()
        .map(|w| {
            z += 0.06 * (w - z);
            0.9 * z + 0.04 * w
        })
        .collect();
    for text in FACTORY.iter().skip(1) {
        let p = parse_preset(&PARAMS, text, true);
        let sweep = p.values[MODE] as usize == SWEEP;
        let x = if sweep { &x16 } else { &x };
        let mut fx = Fx::new(48000.0);
        let (mut l, mut r) = (x.clone(), x.clone());
        run_with(&mut fx, &p.values, &Transport::default(), &mut l, &mut r);
        let rms = (l.iter().map(|s| s * s).sum::<f32>() / l.len() as f32).sqrt();
        let in_rms = (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
        let db = 20.0 * (rms / in_rms).log10();
        l.truncate(48000);
        eprintln!("{}: {db:+.1} dB", p.name);
        // Presets are level-matched to within a few dB of the input.
        assert!(db.abs() < 1.0, "{}: {db:+.1} dB", p.name);
        outs.push((p.name, l));
    }
    for i in 0..outs.len() {
        for j in i + 1..outs.len() {
            let d: f32 = outs[i]
                .1
                .iter()
                .zip(&outs[j].1)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
                / x.len() as f32;
            assert!(
                d.sqrt() > 0.01,
                "{} and {} sound alike",
                outs[i].0,
                outs[j].0
            );
        }
    }
}

#[test]
fn silence_in_gives_silence_out() {
    let _serial = serial();
    for mode in 0..MODES.len() {
        for order in 0..3 {
            let mut v = defaults();
            v[MODE] = mode as f32;
            v[ORDER] = order as f32;
            v[DEPTH] = 100.0;
            v[FEEDBACK] = 90.0;
            v[CHARACTER] = 1.0;
            v[DRIVE] = 80.0;
            let mut fx = Fx::new(48000.0);
            let mut l = vec![0.0; 24000];
            let mut r = vec![0.0; 24000];
            run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|s| *s == 0.0),
                "{} {order} makes sound from silence",
                MODES[mode]
            );
        }
    }
}

#[test]
fn depth_zero_is_transparent() {
    let _serial = serial();
    let x = noise(24000, 0.4, 5);
    for mode in 0..MODES.len() {
        for order in 0..3 {
            let mut v = defaults();
            v[MODE] = mode as f32;
            v[ORDER] = order as f32;
            v[DEPTH] = 0.0;
            v[MIX] = 100.0;
            v[FEEDBACK] = 50.0;
            v[CHARACTER] = 1.0;
            let mut fx = Fx::new(48000.0);
            let (mut l, mut r) = (x.clone(), x.clone());
            run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
            // The through-zero flanger has a fixed 3 ms reference delay.
            let lag = if mode == FLANGER && order == 1 {
                144
            } else {
                0
            };
            let err = (lag..x.len())
                .map(|i| (l[i] - x[i - lag]).abs().max((r[i] - x[i - lag]).abs()))
                .fold(0.0f32, f32::max);
            assert!(err < 1e-4, "{} {order}: error {err}", MODES[mode]);
        }
    }
}

/// The envelope (RMS over 1 ms) of a signal.
fn envelope(x: &[f32], win: usize) -> Vec<f32> {
    x.chunks(win)
        .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt())
        .collect()
}

/// The period of an envelope in windows, from its upward mean crossings.
fn period(env: &[f32]) -> f32 {
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let ups: Vec<usize> = (1..env.len())
        .filter(|&i| env[i - 1] < mean && env[i] >= mean)
        .collect();
    assert!(
        ups.len() >= 3,
        "no modulation: {} crossings, mean {mean}",
        ups.len()
    );
    (ups[ups.len() - 1] - ups[0]) as f32 / (ups.len() - 1) as f32
}

#[test]
fn tremolo_modulates_at_the_rate() {
    let _serial = serial();
    for (rate, shape) in [(4.0, 0.0), (1.5, 2.0), (7.0, 1.0)] {
        let mut v = defaults();
        v[MODE] = TREMOLO as f32;
        v[ORDER] = 0.0;
        v[DEPTH] = 100.0;
        v[MIX] = 100.0;
        v[RATE] = rate;
        v[SHAPE] = shape;
        let sr = 48000.0;
        let mut fx = Fx::new(sr);
        let (mut l, mut r) = (sine(sr, 1000.0, 0.5, 240000), sine(sr, 1000.0, 0.5, 240000));
        run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
        let env = envelope(&l[9600..], 48);
        let p = period(&env) * 48.0 / sr;
        assert!(
            (p - 1.0 / rate).abs() < 0.01 / rate,
            "rate {rate}: period {p}"
        );
        let (lo, hi) = env
            .iter()
            .fold((1.0f32, 0.0f32), |(a, b), &e| (a.min(e), b.max(e)));
        assert!(hi > 0.3 && lo < 0.03, "rate {rate}: {lo}..{hi}");
    }
}

#[test]
fn harmonic_tremolo_moves_the_bands_against_each_other() {
    let _serial = serial();
    let mut v = defaults();
    v[MODE] = TREMOLO as f32;
    v[ORDER] = 1.0;
    v[DEPTH] = 100.0;
    v[MIX] = 100.0;
    v[RATE] = 3.0;
    let sr = 48000.0;
    let run = |hz: f32| {
        let mut fx = Fx::new(sr);
        let (mut l, mut r) = (sine(sr, hz, 0.5, 48000), sine(sr, hz, 0.5, 48000));
        run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
        envelope(&l[4800..], 480)
    };
    let (low, high) = (run(100.0), run(5000.0));
    let corr: f32 = low
        .iter()
        .zip(&high)
        .map(|(a, b)| (a - 0.25) * (b - 0.25))
        .sum();
    assert!(corr < 0.0, "bands should move in opposition: {corr}");
}

#[test]
fn synced_rate_follows_the_tempo_and_locks_to_the_beat() {
    let _serial = serial();
    let sr = 48000.0;
    for (sync, bpm, beats_per_cycle) in [
        ("1/4", 120.0, 1.0),
        ("1/8 T", 100.0, 1.0 / 3.0),
        ("1 bar", 90.0, 4.0),
    ] {
        let mut v = defaults();
        set(&mut v, "mode", "Tremolo");
        set(&mut v, "sync", sync);
        v[RATE] = 7.7; // ignored while synced
        v[DEPTH] = 100.0;
        v[MIX] = 100.0;
        let mut fx = Fx::new(sr);
        let n = (sr * 8.0) as usize;
        let (mut l, mut r) = (sine(sr, 1000.0, 0.5, n), sine(sr, 1000.0, 0.5, n));
        let start = 0.37; // song position at the first sample
        let mut last_err = 1.0;
        for (k, (a, b)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
            let beats = start + (k * 256) as f64 / sr as f64 * bpm / 60.0;
            let t = Transport {
                playing: true,
                tempo: bpm,
                beats: Some(beats),
                offline: false,
                ..Default::default()
            };
            fx.process(&v, &t, a, b);
            let want = ((beats + 256.0 / sr as f64 * bpm / 60.0) / beats_per_cycle).rem_euclid(1.0);
            let mut e = fx.phase_l as f64 - want;
            e -= e.round();
            last_err = e.abs();
        }
        let env = envelope(&l[(sr as usize)..], 48);
        let p = period(&env) * 48.0 / sr;
        let want = 60.0 / bpm as f32 * beats_per_cycle as f32;
        assert!(
            (p - want).abs() < 0.01 * want,
            "{sync}: period {p}, want {want}"
        );
        assert!(last_err < 0.01, "{sync}: phase error {last_err}");
    }
}

/// The magnitude response (dB) of the effect around now, from an impulse.
fn response(fx: &mut Fx, v: &[f32], fft: &Fft) -> Vec<f32> {
    let n = fft.len();
    let mut l = vec![0.0; n];
    l[0] = 1.0;
    let mut r = l.clone();
    run_with(fx, v, &Transport::default(), &mut l, &mut r);
    let mut buf: Vec<Complex> = l.iter().map(|&s| Complex::new(s, 0.0)).collect();
    fft.forward(&mut buf);
    buf[..n / 2]
        .iter()
        .map(|c| 10.0 * (c.norm_sqr() + 1e-12).log10())
        .collect()
}

/// The deepest notch between 200 Hz and 8 kHz: (frequency, depth in dB
/// below the median).
fn deepest_notch(db: &[f32], sr: f32, n: usize) -> (f32, f32) {
    let bin = sr / n as f32;
    let (a, b) = ((200.0 / bin) as usize, (8000.0 / bin) as usize);
    let mut sorted: Vec<f32> = db[a..b].to_vec();
    sorted.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let median = sorted[sorted.len() / 2];
    let (i, m) = (a..b)
        .map(|i| (i, db[i]))
        .min_by(|x, y| x.1.partial_cmp(&y.1).unwrap())
        .unwrap();
    (i as f32 * bin, median - m)
}

#[test]
fn flanger_and_phaser_notches_move() {
    let _serial = serial();
    let sr = 48000.0;
    let fft = Fft::new(4096);
    for (mode, order) in [
        (FLANGER, 0),
        (FLANGER, 1),
        (FLANGER, 2),
        (PHASER, 0),
        (PHASER, 1),
        (PHASER, 2),
    ] {
        let mut v = defaults();
        v[MODE] = mode as f32;
        v[ORDER] = order as f32;
        v[RATE] = 0.05;
        v[DEPTH] = 70.0;
        v[MIX] = 50.0;
        v[FEEDBACK] = 0.0;
        let mut fx = Fx::new(sr);
        // Settle, then measure two points a quarter cycle apart.
        let mut s = vec![0.0; 48000];
        let mut s2 = s.clone();
        run_with(&mut fx, &v, &Transport::default(), &mut s, &mut s2);
        let a = deepest_notch(&response(&mut fx, &v, &fft), sr, 4096);
        let mut s = vec![0.0; 240000];
        let mut s2 = s.clone();
        run_with(&mut fx, &v, &Transport::default(), &mut s, &mut s2);
        let b = deepest_notch(&response(&mut fx, &v, &fft), sr, 4096);
        assert!(
            a.1 > 15.0 && b.1 > 15.0,
            "{} {order}: notches {a:?} {b:?}",
            MODES[mode]
        );
        let moved = (a.0 / b.0).ln().abs();
        assert!(
            moved > 0.1,
            "{} {order}: notch stays at {a:?} {b:?}",
            MODES[mode]
        );
    }
}

#[test]
fn extremes_stay_bounded_at_every_rate() {
    let _serial = serial();
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 192000.0] {
        for mode in 0..MODES.len() {
            for order in 0..3 {
                for fb in [-100.0, 100.0] {
                    for (rate, center, extra) in [(20.0, 0.0, 0.0), (0.01, 100.0, 1.0)] {
                        let mut v = defaults();
                        v[MODE] = mode as f32;
                        v[ORDER] = order as f32;
                        v[FEEDBACK] = fb;
                        v[RATE] = rate;
                        v[CENTER] = center;
                        v[DEPTH] = 100.0;
                        v[DRIVE] = 100.0 * extra;
                        v[CHARACTER] = extra;
                        v[TONE] = if extra > 0.5 { 100.0 } else { -100.0 };
                        v[SPREAD] = 100.0;
                        v[MIX] = 100.0;
                        v[LOW_KEEP] = 500.0 * extra + 20.0;
                        v[OUTPUT] = 18.0;
                        v[SHAPE] = (order * 2 + extra as usize) as f32;
                        let mut fx = Fx::new(sr);
                        let n = (sr * 0.5) as usize;
                        let mut l = noise(n, 1.0, 3);
                        let mut r = noise(n, 1.0, 4);
                        run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
                        let peak = l.iter().chain(&r).fold(0.0f32, |m, s| {
                            assert!(s.is_finite(), "{} at {sr}: NaN", MODES[mode]);
                            m.max(s.abs())
                        });
                        // +18 dB output on full-scale noise: bounded, not exploding.
                        assert!(
                            peak < 40.0,
                            "{} {order} fb {fb} at {sr}: {peak}",
                            MODES[mode]
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn feedback_resonance_is_bounded() {
    let _serial = serial();
    // Full feedback on a quiet signal never runs away.
    for mode in [CHORUS, FLANGER, PHASER] {
        for order in 0..3 {
            for fb in [-100.0, 100.0] {
                let mut v = defaults();
                v[MODE] = mode as f32;
                v[ORDER] = order as f32;
                v[FEEDBACK] = fb;
                v[DEPTH] = 30.0;
                v[MIX] = 50.0;
                let mut fx = Fx::new(48000.0);
                let (mut l, mut r) = (noise(96000, 0.1, 9), noise(96000, 0.1, 10));
                run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
                let peak = l[48000..].iter().fold(0.0f32, |m, s| m.max(s.abs()));
                assert!(peak < 4.0, "{} {order} {fb}: {peak}", MODES[mode]);
            }
        }
    }
}

/// The largest step between neighbouring samples.
fn max_jump(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn mode_and_order_changes_do_not_click() {
    let _serial = serial();
    let sr = 48000.0;
    let x = sine(sr, 110.0, 0.5, 48000);
    let progs: Vec<(usize, usize)> = (0..MODES.len()).flat_map(|m| [(m, 0), (m, 2)]).collect();
    let run_prog = |fx: &mut Fx, m: usize, o: usize, out: &mut Vec<f32>| {
        let mut v = defaults();
        v[MODE] = m as f32;
        v[ORDER] = o as f32;
        v[DEPTH] = 60.0;
        v[FEEDBACK] = 30.0;
        v[RATE] = 0.8;
        let (mut l, mut r) = (x.clone(), x.clone());
        run_with(fx, &v, &Transport::default(), &mut l, &mut r);
        out.extend_from_slice(&l);
    };
    // Steady-state steps of each setting alone.
    let steady: Vec<f32> = progs
        .iter()
        .map(|&(m, o)| {
            let mut fx = Fx::new(sr);
            let mut out = Vec::new();
            run_prog(&mut fx, m, o, &mut out);
            run_prog(&mut fx, m, o, &mut out);
            max_jump(&out[24000..])
        })
        .collect();
    let mut fx = Fx::new(sr);
    let mut out = Vec::new();
    run_prog(&mut fx, progs[0].0, progs[0].1, &mut out);
    for k in 1..progs.len() {
        let at = out.len();
        run_prog(&mut fx, progs[k].0, progs[k].1, &mut out);
        let j = max_jump(&out[at - 1..at + 4800]);
        let bound = 1.5 * steady[k].max(steady[k - 1]) + 0.005;
        assert!(
            j <= bound,
            "{:?} to {:?}: step {j}, steady {} / {}",
            progs[k - 1],
            progs[k],
            steady[k - 1],
            steady[k]
        );
    }
}

#[test]
fn shape_changes_do_not_click() {
    let _serial = serial();
    let sr = 48000.0;
    let x = sine(sr, 110.0, 0.5, 24000);
    let mut fx = Fx::new(sr);
    let mut out = Vec::new();
    for shape in [0, 2, 3, 4, 5, 1, 0] {
        let mut v = defaults();
        v[MODE] = FLANGER as f32;
        v[DEPTH] = 100.0;
        v[RATE] = 2.0;
        v[SHAPE] = shape as f32;
        let (mut l, mut r) = (x.clone(), x.clone());
        run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
        out.extend_from_slice(&l);
    }
    // A 110 Hz sine at 0.5 steps by at most 0.0072; allow the flanger's comb.
    let j = max_jump(&out[2400..]);
    assert!(j < 0.03, "step {j}");
}

#[test]
fn rotary_ramps_between_speeds() {
    let _serial = serial();
    let sr = 48000.0;
    let mut v = defaults();
    v[MODE] = ROTARY as f32;
    v[ORDER] = 0.0;
    let mut fx = Fx::new(sr);
    let (mut l, mut r) = (sine(sr, 440.0, 0.3, 48000), sine(sr, 440.0, 0.3, 48000));
    run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
    assert!((fx.rotary().2 - 0.8).abs() < 0.05);
    v[ORDER] = 1.0;
    let (mut l, mut r) = (sine(sr, 440.0, 0.3, 24000), sine(sr, 440.0, 0.3, 24000));
    run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
    let half = fx.rotary().2;
    assert!(half > 2.0 && half < 6.0, "horn at {half} Hz after 0.5 s");
    let (mut l, mut r) = (sine(sr, 440.0, 0.3, 192000), sine(sr, 440.0, 0.3, 192000));
    run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
    assert!((fx.rotary().2 - 6.6).abs() < 0.1);
    assert!(fx.rotary().3 > 4.0, "drum {}", fx.rotary().3);
}

#[test]
fn ring_mod_moves_the_spectrum() {
    let _serial = serial();
    // A 1 kHz sine through a 300 Hz sine carrier: 700 and 1300 Hz, no 1 kHz.
    let sr = 48000.0;
    let mut v = defaults();
    v[MODE] = RING as f32;
    v[ORDER] = 0.0;
    v[RATE] = 3.0;
    v[DEPTH] = 100.0;
    v[MIX] = 100.0;
    let mut fx = Fx::new(sr);
    let n = 16384;
    let (mut l, mut r) = (
        sine(sr, 1000.0, 0.5, 48000 + n),
        sine(sr, 1000.0, 0.5, 48000 + n),
    );
    run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
    let fft = Fft::new(n);
    let w = niruaudio::dsp::fft::hann(n);
    let mut buf: Vec<Complex> = l[48000..]
        .iter()
        .zip(&w)
        .map(|(s, w)| Complex::new(s * w, 0.0))
        .collect();
    fft.forward(&mut buf);
    let at = |hz: f32| {
        let b = (hz * n as f32 / sr).round() as usize;
        (b - 2..=b + 2)
            .map(|k| buf[k].norm_sqr())
            .fold(0.0, f32::max)
    };
    assert!(at(700.0) > 100.0 * at(1000.0));
    assert!(at(1300.0) > 100.0 * at(1000.0));
}

#[test]
fn spread_offsets_the_right_channel() {
    let _serial = serial();
    let mut v = defaults();
    v[MODE] = TREMOLO as f32;
    v[DEPTH] = 100.0;
    v[MIX] = 100.0;
    v[RATE] = 2.0;
    v[SPREAD] = 100.0;
    let sr = 48000.0;
    let mut fx = Fx::new(sr);
    let (mut l, mut r) = (sine(sr, 1000.0, 0.5, 48000), sine(sr, 1000.0, 0.5, 48000));
    run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
    let (el, er) = (envelope(&l[4800..], 480), envelope(&r[4800..], 480));
    let corr: f32 = el.iter().zip(&er).map(|(a, b)| (a - 0.2) * (b - 0.2)).sum();
    assert!(corr < 0.0, "left and right should be opposite: {corr}");
}

/// The cost per mode (run with --release): one second of 48 kHz stereo.
#[test]
fn cost_is_low() {
    let _serial = serial();
    let sr = 48000.0;
    let x = noise(48000, 0.3, 1);
    let mut worst = 0.0f64;
    for mode in 0..MODES.len() {
        let mut v = defaults();
        v[MODE] = mode as f32;
        v[ORDER] = 2.0;
        v[DEPTH] = 70.0;
        v[FEEDBACK] = 40.0;
        v[CHARACTER] = 1.0;
        v[DRIVE] = 30.0;
        v[TONE] = -20.0;
        v[LOW_KEEP] = 100.0;
        v[SHAPE] = 4.0;
        // Sweep mode: the dearest filter (two formants), S&H, envelope.
        v[SWEEP_TYPE] = crate::sweep::T_VOWEL as f32;
        v[SWEEP_SHAPE] = crate::sweep::S_SH as f32;
        v[ENVELOPE] = 50.0;
        v[TRIGGER] = 1.0;
        let mut fx = Fx::new(sr);
        let (mut l, mut r) = (x.clone(), x.clone());
        run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
        // The best of several runs: other tests share the machine.
        let mut share = f64::MAX;
        let (mut l, mut r) = (x.clone(), x.clone());
        for _ in 0..8 {
            l.copy_from_slice(&x);
            r.copy_from_slice(&x);
            let start = std::time::Instant::now();
            run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
            share = share.min(start.elapsed().as_secs_f64() * 100.0);
        }
        eprintln!("NIRUFX {}: {share:.2} % of a core", MODES[mode]);
        worst = worst.max(share);
    }
    if !cfg!(debug_assertions) {
        // The target is 1.5 %; allow room for a busy build machine.
        assert!(worst < 3.0, "{worst} % of a core");
    }
}

/// Going from each preset to the next while a tone plays: the switch adds
/// no click beyond what the two presets do on their own (a click is
/// broadband and shows in the second difference).
#[test]
fn switching_presets_does_not_click() {
    let _serial = serial();
    let presets: Vec<(String, Vec<f32>)> = FACTORY
        .iter()
        .map(|t| {
            let p = parse_preset(&PARAMS, t, true);
            (p.name, p.values)
        })
        .collect();
    let click = |s: &[f32]| {
        s.windows(3)
            .fold(0.0f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
    };
    let mut worst = 0.0f32;
    for (a, b) in presets.iter().zip(presets.iter().cycle().skip(1)) {
        let mut fx = Fx::new(48000.0);
        let x = sine(48000.0, 150.0, 0.25, 48000 * 3);
        let (mut l, mut r) = (x[..96000].to_vec(), x[..96000].to_vec());
        run_with(&mut fx, &a.1, &Transport::default(), &mut l, &mut r);
        let (mut l2, mut r2) = (x[96000..].to_vec(), x[96000..].to_vec());
        run_with(&mut fx, &b.1, &Transport::default(), &mut l2, &mut r2);
        let settled_a = click(&l[96000 - 24000..]).max(click(&r[96000 - 24000..]));
        let settled_b = click(&l2[24000..]).max(click(&r2[24000..]));
        let mut jl = l[96000 - 2..].to_vec();
        jl.extend_from_slice(&l2[..2400]);
        let mut jr = r[96000 - 2..].to_vec();
        jr.extend_from_slice(&r2[..2400]);
        let across = click(&jl).max(click(&jr));
        let ratio = across / settled_a.max(settled_b).max(0.001 / 1.5);
        worst = worst.max(ratio);
        // Classic to through-zero flanging crossfades two dry paths 3 ms
        // apart (and the new delay slews into place): up to about 4 times.
        let limit = if a.1[MODE] as usize == FLANGER && a.1[ORDER] != b.1[ORDER] {
            5.0
        } else {
            2.0
        };
        assert!(
            ratio < limit,
            "{} to {}: a click {ratio:.2} times",
            a.0,
            b.0
        );
    }
    eprintln!("worst click across a preset change: {worst:.2}");
}

fn sweep_values() -> Vec<f32> {
    let mut v = defaults();
    v[MODE] = SWEEP as f32;
    v[DEPTH] = 100.0;
    v[MIX] = 100.0;
    v[FEEDBACK] = 0.0;
    v
}

#[test]
fn sweep_locks_to_the_song_and_follows_the_tempo() {
    let _serial = serial();
    let sr = 48000.0;
    // (sync, bpm, shape, quarter notes per cycle, playing)
    for (sync, bpm, shape, beats_per_cycle, playing) in [
        ("1/4", 120.0, "Square", 1.0, true),
        ("1 bar", 90.0, "Square", 4.0, true),
        ("1/8 T", 100.0, "Square", 1.0 / 3.0, true),
        // Steps: the rate is one step, the pattern is eight steps long.
        ("1/16", 110.0, "Steps 8", 2.0, true),
        // Stopped: free running, still at the tempo.
        ("1/4", 140.0, "Square", 1.0, false),
    ] {
        let mut v = sweep_values();
        set(&mut v, "sync", sync);
        set(&mut v, "sweep_shape", shape);
        set(&mut v, "sweep_type", "Low 12");
        v[RATE] = 7.7; // ignored while synced
        let mut fx = Fx::new(sr);
        let n = (sr * 8.0) as usize;
        let (mut l, mut r) = (sine(sr, 1000.0, 0.5, n), sine(sr, 1000.0, 0.5, n));
        let start = 0.37; // song position at the first sample
        let mut worst = 0.0f64;
        for (k, (a, b)) in l.chunks_mut(256).zip(r.chunks_mut(256)).enumerate() {
            let beats = start + (k * 256) as f64 / sr as f64 * bpm / 60.0;
            let t = Transport {
                playing,
                tempo: bpm,
                beats: Some(beats),
                offline: false,
                ..Default::default()
            };
            fx.process(&v, &t, a, b);
            if playing {
                let end = beats + 256.0 / sr as f64 * bpm / 60.0;
                let want = (end / beats_per_cycle).rem_euclid(1.0);
                let mut e = fx.phase_l as f64 - want;
                e -= e.round();
                worst = worst.max(e.abs());
            }
        }
        if playing {
            assert!(worst < 1e-3, "{sync} {shape}: phase error {worst}");
        }
        if shape == "Square" {
            let env = envelope(&l[(sr as usize)..], 48);
            let p = period(&env) * 48.0 / sr;
            let want = 60.0 / bpm as f32 * beats_per_cycle as f32;
            assert!(
                (p - want).abs() < 0.01 * want,
                "{sync} at {bpm}: period {p}, want {want}"
            );
            let (lo, hi) = env
                .iter()
                .fold((1.0f32, 0.0f32), |(a, b), &e| (a.min(e), b.max(e)));
            assert!(hi > 0.3 && lo < 0.05, "{sync}: {lo}..{hi}");
        }
    }
}

#[test]
fn sweep_steps_do_not_click() {
    let _serial = serial();
    // Without resonance, jumps between steps (gate, S&H, square, steps at
    // a 32nd note at 180 BPM) glide: the output steps between samples no
    // much further than when the same filter sweeps slowly over the range
    // (the types' own gain, a formant or the phaser's peaks, is not a
    // click). A gate opening in about 4 ms on a held 220 Hz tone measures
    // up to about 1.45 times; a real click (a jump of the tone's level)
    // would be over 30 times.
    let sr = 48000.0;
    let x = sine(sr, 220.0, 0.5, 96000);
    let t = Transport {
        playing: true,
        tempo: 180.0,
        beats: None,
        offline: false,
        ..Default::default()
    };
    let run = |kind: usize, shape: &str, sync: &str| {
        let mut v = sweep_values();
        v[SWEEP_TYPE] = kind as f32;
        set(&mut v, "sweep_shape", shape);
        set(&mut v, "sync", sync);
        v[ORDER] = 0.0; // sharp: no extra smoothing
        let mut fx = Fx::new(sr);
        let (mut l, mut r) = (x.clone(), x.clone());
        run_with(&mut fx, &v, &t, &mut l, &mut r);
        max_jump(&l[4800..]).max(max_jump(&r[4800..]))
    };
    let mut worst = 0.0f32;
    for kind in 0..crate::sweep::TYPES.len() {
        // A triangle over one bar passes every frequency in the range.
        let slow = run(kind, "Triangle", "1 bar").max(max_jump(&x));
        for shape in ["Gate 3-3-2", "S&H", "Square", "Steps 16"] {
            let j = run(kind, shape, "1/32");
            let ratio = j / slow;
            worst = worst.max(ratio);
            assert!(
                ratio < 1.6,
                "{} {shape}: step {j}, slow sweep {slow} ({ratio:.2} times)",
                crate::sweep::TYPES[kind]
            );
        }
    }
    eprintln!("sweep: steps at most {worst:.2} times a slow sweep's");
}

#[test]
fn sweep_is_stable_at_full_resonance() {
    let _serial = serial();
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 192000.0] {
        for kind in 0..crate::sweep::TYPES.len() {
            for (shape, sync, env, center) in [
                ("Square", "1/32", 100.0, 100.0),
                ("S&H", "1/16", -100.0, 0.0),
                ("Sine", "Off", 100.0, 50.0),
            ] {
                let mut v = sweep_values();
                v[SWEEP_TYPE] = kind as f32;
                set(&mut v, "sweep_shape", shape);
                set(&mut v, "sync", sync);
                v[RATE] = 20.0;
                v[FEEDBACK] = 100.0;
                v[DRIVE] = 100.0;
                v[ENVELOPE] = env;
                v[CENTER] = center;
                v[CHARACTER] = 1.0;
                v[SPREAD] = 100.0;
                v[TRIGGER] = 1.0;
                let mut fx = Fx::new(sr);
                let n = (sr * 0.3) as usize;
                let (mut l, mut r) = (noise(n, 1.0, 3), noise(n, 1.0, 4));
                run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
                let peak = l.iter().chain(&r).fold(0.0f32, |m, s| {
                    assert!(s.is_finite(), "{kind} {shape} at {sr}: NaN");
                    m.max(s.abs())
                });
                assert!(
                    peak < 6.0,
                    "{} {shape} at {sr}: peak {peak}",
                    crate::sweep::TYPES[kind]
                );
                // It rings out: no self-oscillation once the input stops.
                let m = (sr * 0.5) as usize;
                let (mut l, mut r) = (vec![0.0; m], vec![0.0; m]);
                run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
                let tail = l[m - m / 5..]
                    .iter()
                    .chain(&r[m - m / 5..])
                    .fold(0.0f32, |a, s| a.max(s.abs()));
                assert!(
                    tail < 1e-4,
                    "{} {shape} at {sr}: rings on at {tail}",
                    crate::sweep::TYPES[kind]
                );
            }
        }
    }
}

#[test]
fn sweep_input_trigger_restarts_on_hits() {
    let _serial = serial();
    let sr = 48000.0;
    let mut v = sweep_values();
    set(&mut v, "sweep_shape", "Saw Down");
    set(&mut v, "trigger", "Input");
    v[RATE] = 0.3;
    // Decaying noise bursts at uneven times, quiet noise in between.
    let hits = [4800usize, 30000, 41000, 70000, 83000];
    let n = 96000;
    let mut x = noise(n, 0.002, 8);
    let burst = noise(4800, 0.8, 9);
    for &h in &hits {
        for (i, b) in burst.iter().enumerate() {
            x[h + i] += b * (-(i as f32) / 600.0).exp();
        }
    }
    let mut fx = Fx::new(sr);
    let mut seen = 0;
    for (k, c) in x.chunks(64).enumerate() {
        let (mut l, mut r) = (c.to_vec(), c.to_vec());
        fx.process(&v, &Transport::default(), &mut l, &mut r);
        let at = k * 64 + 64;
        if hits.iter().any(|&h| at > h && at <= h + 64) {
            seen += 1;
            // Just restarted: the cycle is at its start.
            assert!(fx.phase_l < 0.01, "phase {} after a hit", fx.phase_l);
        }
    }
    assert_eq!(seen, hits.len());
    assert_eq!(
        fx.sweep_triggers() as usize,
        hits.len(),
        "one restart per hit"
    );
}

#[test]
fn sweep_envelope_opens_the_filter() {
    let _serial = serial();
    let sr = 48000.0;
    let gain = |amp: f32, env: f32| {
        let mut v = sweep_values();
        set(&mut v, "sweep_shape", "Hold");
        set(&mut v, "sweep_type", "Low 12");
        v[CENTER] = 30.0; // about 210 Hz
        v[ENVELOPE] = env;
        let x = sine(sr, 2000.0, amp, 48000);
        let mut fx = Fx::new(sr);
        let (mut l, mut r) = (x.clone(), x.clone());
        run_with(&mut fx, &v, &Transport::default(), &mut l, &mut r);
        let rms = |s: &[f32]| (s.iter().map(|a| a * a).sum::<f32>() / s.len() as f32).sqrt();
        20.0 * (rms(&l[24000..]) / rms(&x[24000..])).log10()
    };
    let (loud, quiet, off) = (gain(0.5, 100.0), gain(0.005, 100.0), gain(0.5, 0.0));
    assert!(
        loud > quiet + 20.0,
        "loud {loud:.1} dB, quiet {quiet:.1} dB"
    );
    assert!(
        loud > off + 20.0,
        "loud {loud:.1} dB, no envelope {off:.1} dB"
    );
}

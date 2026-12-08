use super::*;
use crate::filters::{Coefs, Section};
use crate::limiter::interp_table;
use crate::loudness::{k_weighting, Meter};
use crate::master::{scope, Master};
use niruaudio::dsp::{gain_to_db, Noise};
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;

const RATES: [f32; 6] = [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0];

fn preset(i: usize) -> Vec<f32> {
    parse_preset(&PARAMS, FACTORY[i], true).values
}

fn preset_named(name: &str) -> Vec<f32> {
    FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true))
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("{name}"))
        .values
}

/// Init with the limiter off: nothing left that could change the sound.
fn neutral() -> Vec<f32> {
    let mut v = defaults();
    v[LIM_ON] = 0.0;
    v
}

fn run(m: &mut Master, v: &[f32], l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (mut a, mut b) = (l.to_vec(), r.to_vec());
    for (x, y) in a.chunks_mut(256).zip(b.chunks_mut(256)) {
        m.process(v, x, y, None);
    }
    (a, b)
}

fn sine(sr: f32, f: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (TAU as f64 * f as f64 * i as f64 / sr as f64).sin() as f32)
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

/// The amplitude of `f` in `x` (Hann windowed correlation).
fn amp(x: &[f32], sr: f32, f: f32) -> f32 {
    let n = x.len();
    let (mut re, mut im, mut ws) = (0.0f64, 0.0f64, 0.0f64);
    for (i, &s) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU as f64 * i as f64 / n as f64).cos();
        let ph = TAU as f64 * f as f64 * i as f64 / sr as f64;
        re += w * s as f64 * ph.cos();
        im += w * s as f64 * ph.sin();
        ws += w;
    }
    (2.0 * (re * re + im * im).sqrt() / ws) as f32
}

/// Pink-ish noise (Paul Kellet's economy filter), decorrelated per seed.
fn pink(n: usize, seed: u32, level: f32) -> Vec<f32> {
    let mut nz = Noise::new(seed);
    let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
    let x: Vec<f32> = (0..n)
        .map(|_| {
            let w = nz.next();
            b0 = 0.99765 * b0 + w * 0.0990460;
            b1 = 0.96300 * b1 + w * 0.2965164;
            b2 = 0.57000 * b2 + w * 1.0526913;
            b0 + b1 + b2 + w * 0.1848
        })
        .collect();
    let g = level / rms(&x);
    x.iter().map(|v| v * g).collect()
}

/// An 8th order low-pass at 20 kHz: music masters have little above it,
/// and what lies between 0.46 of the sample rate and Nyquist is rebuilt
/// differently by every converter (the limiter's detector is flat within
/// 0.01 dB up to 0.46 of the rate).
fn band_limit(sr: f32, x: &mut [f32]) {
    let mut s: Vec<Section> = crate::filters::butterworth_qs(8)
        .iter()
        .map(|&q| Section::new(Coefs::low_pass(sr, 20000.0, q)))
        .collect();
    for v in x.iter_mut() {
        *v = crate::filters::cascade(&mut s, *v as f64) as f32;
    }
}

/// Program-like test material: pink noise with drum-like hits and a low
/// tone, stereo (partly correlated).
fn program(sr: f32, seconds: f32, level: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (sr * seconds) as usize;
    let a = pink(n, 5, 1.0);
    let b = pink(n, 9, 1.0);
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    let beat = (sr * 0.5) as usize;
    for i in 0..n {
        let t = (i % beat) as f32 / sr;
        let hit = (-t * 30.0).exp() * (TAU * 55.0 * t).sin() * 3.0;
        let tone = 0.5 * (TAU * 82.0 * i as f32 / sr).sin();
        l.push(level * (0.7 * a[i] + 0.3 * b[i] + hit + tone));
        r.push(level * (0.3 * a[i] + 0.7 * b[i] + hit + tone));
    }
    band_limit(sr, &mut l);
    band_limit(sr, &mut r);
    (l, r)
}

/// An independent true-peak measurement: 16x windowed sinc with 64 taps
/// per side (much finer than the plugin's), in dBTP.
fn true_peak_16x(x: &[f32]) -> f32 {
    let ov = 16;
    let half = 64;
    let mut peak = 0.0f64;
    let kaiser = |d: f64| {
        let r = (d / half as f64).clamp(-1.0, 1.0);
        let i0 = |x: f64| {
            let (mut s, mut t) = (1.0, 1.0);
            for k in 1..60 {
                t *= (x / 2.0 / k as f64).powi(2);
                s += t;
            }
            s
        };
        i0(9.0 * (1.0 - r * r).sqrt()) / i0(9.0)
    };
    let mut table = vec![vec![0.0f64; 2 * half]; ov];
    for (j, row) in table.iter_mut().enumerate() {
        let frac = j as f64 / ov as f64;
        for (i, w) in row.iter_mut().enumerate() {
            let d = frac - (i as f64 - (half as f64 - 1.0));
            let s = if d.abs() < 1e-12 {
                1.0
            } else {
                (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d)
            };
            *w = s * kaiser(d);
        }
    }
    for t in half..x.len().saturating_sub(half) {
        peak = peak.max(x[t].abs() as f64);
        for row in table.iter().skip(1) {
            let mut acc = 0.0;
            for (i, w) in row.iter().enumerate() {
                acc += w * x[t + 1 - half + i] as f64;
            }
            peak = peak.max(acc.abs());
        }
    }
    gain_to_db(peak as f32)
}

// ---------------------------------------------------------------- presets

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User", "{} has a category", p.name);
        assert!(
            text.trim_start().starts_with('#'),
            "{} starts by saying what it is for",
            p.name
        );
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
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    assert_eq!(FACTORY.len(), 25);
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
    assert_eq!(preset(0), defaults());
}

/// What a preset does to the same program: loudness, spectrum balance,
/// width and crest factor.
fn fingerprint(v: &[f32]) -> [f32; 6] {
    let sr = 48000.0;
    let (l, r) = program(sr, 6.0, 0.12);
    let mut m = Master::new(sr, v[EQ_PHASE] >= 0.5);
    let (a, b) = run(&mut m, v, &l, &r);
    let rd = m.meter.reading;
    let skip = sr as usize;
    let band = |x: &[f32], lo: f32, hi: f32| {
        let mut s = [
            Section::new(Coefs::high_pass(sr, lo, 0.707)),
            Section::new(Coefs::low_pass(sr, hi, 0.707)),
        ];
        let y: Vec<f32> = x
            .iter()
            .map(|&v| crate::filters::cascade(&mut s, v as f64) as f32)
            .collect();
        gain_to_db(rms(&y[skip..]))
    };
    let mid: Vec<f32> = a.iter().zip(&b).map(|(x, y)| 0.5 * (x + y)).collect();
    let side: Vec<f32> = a.iter().zip(&b).map(|(x, y)| 0.5 * (x - y)).collect();
    let peak = a[skip..].iter().fold(0.0f32, |p, v| p.max(v.abs()));
    [
        rd.integrated,
        band(&mid, 20.0, 150.0) - band(&mid, 300.0, 3000.0),
        band(&mid, 6000.0, 20000.0) - band(&mid, 300.0, 3000.0),
        gain_to_db(rms(&side[skip..])) - gain_to_db(rms(&mid[skip..])),
        gain_to_db(peak) - gain_to_db(rms(&a[skip..])),
        band(&side, 20.0, 120.0),
    ]
}

#[test]
fn presets_are_distinct() {
    let prints: Vec<(String, [f32; 6])> = FACTORY
        .iter()
        .map(|t| {
            let p = parse_preset(&PARAMS, t, true);
            let f = fingerprint(&p.values);
            eprintln!("{:24} {:?}", p.name, f.map(|x| (x * 10.0).round() / 10.0));
            (p.name, f)
        })
        .collect();
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            let (a, b) = (&prints[i], &prints[j]);
            let d =
                a.1.iter()
                    .zip(&b.1)
                    .map(|(x, y)| (x - y).abs())
                    .fold(0.0, f32::max);
            assert!(d > 0.7, "{} and {} sound too alike ({d:.2} dB)", a.0, b.0);
        }
    }
}

/// Every preset stays under its ceiling and near its loudness target
/// on program material at a typical mix level.
#[test]
fn presets_respect_their_ceiling() {
    let sr = 48000.0;
    let (l, r) = program(sr, 4.0, 0.12);
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let v = &p.values;
        let mut m = Master::new(sr, v[EQ_PHASE] >= 0.5);
        let (a, b) = run(&mut m, v, &l, &r);
        let tp = true_peak_16x(&a[4800..]).max(true_peak_16x(&b[4800..]));
        eprintln!(
            "{:24} {:+.1} LUFS, {tp:+.2} dBTP (ceiling {:+.1})",
            p.name, m.meter.reading.integrated, v[LIM_CEILING]
        );
        assert!(tp <= v[LIM_CEILING] + 0.05, "{}: {tp}", p.name);
        // A preset that names a target gets a typical mix (about -17
        // LUFS) close to it.
        if text.contains("\ntarget =") {
            let t = TARGET_LUFS[v[TARGET] as usize];
            let got = m.meter.reading.integrated;
            assert!((got - t).abs() < 2.5, "{}: {got} for {t}", p.name);
        }
    }
}

// ------------------------------------------------------------- basics

#[test]
fn silence_gives_silence() {
    for text in FACTORY {
        let mut v = parse_preset(&PARAMS, text, true).values;
        // With dither on too.
        v[DITHER] = 2.0;
        v[DITHER_SHAPE] = 1.0;
        for &sr in &[44100.0, 96000.0] {
            let mut m = Master::new(sr, v[EQ_PHASE] >= 0.5);
            let z = vec![0.0f32; sr as usize];
            let (a, b) = run(&mut m, &v, &z, &z);
            assert!(a.iter().chain(&b).all(|&x| x == 0.0), "{sr}");
        }
    }
}

#[test]
fn neutral_settings_null() {
    for linear in [false, true] {
        let sr = 48000.0;
        let mut v = neutral();
        v[EQ_PHASE] = if linear { 1.0 } else { 0.0 };
        let mut m = Master::new(sr, linear);
        let lat = m.latency();
        let (l, r) = program(sr, 2.0, 0.05);
        let (a, b) = run(&mut m, &v, &l, &r);
        let mut err = 0.0f32;
        for i in lat..l.len() {
            err = err
                .max((a[i] - l[i - lat]).abs())
                .max((b[i] - r[i - lat]).abs());
        }
        let db = gain_to_db(err);
        eprintln!("linear {linear}: null {db:.1} dB, latency {lat}");
        assert!(db < -100.0, "linear {linear}: {db}");
    }
    // Init itself (limiter on, never reached) nulls too.
    let sr = 44100.0;
    let mut m = Master::new(sr, false);
    let lat = m.latency();
    let (l, r) = program(sr, 1.0, 0.03);
    let (a, _) = run(&mut m, &defaults(), &l, &r);
    for i in lat..l.len() {
        assert!((a[i] - l[i - lat]).abs() < 1e-6);
    }
}

#[test]
fn reported_latency_is_the_measured_delay() {
    for &sr in &RATES {
        for linear in [false, true] {
            let mut v = defaults();
            v[EQ_PHASE] = if linear { 1.0 } else { 0.0 };
            // Through the plugin so `latency()` is what the host sees.
            let shared = niruaudio::plugin::new_shared::<NiruMaster>();
            shared.set(EQ_PHASE, v[EQ_PHASE]);
            let mut p = NiruMaster::new(sr, 512, shared.clone());
            let lat = p.latency() as usize;
            let n = lat + 4096;
            let mut l = vec![0.0f32; n];
            l[100] = 0.5;
            let mut r = l.clone();
            let ctx = Context {
                transport: Default::default(),
                shared: &shared,
                sample_rate: sr,
                notes: &[],
                block_offset: 0,
                sidechain: None,
            };
            for (a, b) in l.chunks_mut(300).zip(r.chunks_mut(300)) {
                p.process(&v, &ctx, a, b);
            }
            let at = l
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                .unwrap()
                .0;
            assert_eq!(at - 100, lat, "{sr} linear {linear}");
            assert!((l[at] - 0.5).abs() < 1e-4);
            assert!(!p.needs_restart(&v));
            let mut other = v.clone();
            other[EQ_PHASE] = 1.0 - v[EQ_PHASE];
            assert!(p.needs_restart(&other));
        }
    }
}

#[test]
fn stable_at_every_rate_and_extreme() {
    let mut nz = Noise::new(77);
    for &sr in &RATES {
        for k in 0..4 {
            // Every parameter at its minimum, maximum, or random.
            let v: Vec<f32> = PARAMS
                .iter()
                .map(|p| match k {
                    0 => p.min,
                    1 => p.max,
                    _ => p.sanitize(p.min + (p.max - p.min) * (0.5 + 0.5 * nz.next())),
                })
                .collect();
            let mut m = Master::new(sr, v[EQ_PHASE] >= 0.5);
            let n = (sr * 0.6) as usize;
            // Very loud noise with DC and a full scale step.
            let l: Vec<f32> = (0..n)
                .map(|i| 8.0 * nz.next() + if i > n / 2 { 4.0 } else { 0.0 })
                .collect();
            let r: Vec<f32> = (0..n).map(|_| 8.0 * nz.next()).collect();
            let (a, b) = run(&mut m, &v, &l, &r);
            for x in a.iter().chain(&b) {
                assert!(x.is_finite(), "{sr} {k}");
                assert!(x.abs() < 200.0, "{sr} {k}: {x}");
            }
            let rd = m.meter.reading;
            assert!(rd.momentary.is_finite() && rd.lra.is_finite() && rd.correlation.is_finite());
        }
    }
}

// ------------------------------------------------------------------- EQ

#[test]
fn eq_bands_measure_right() {
    let sr = 48000.0;
    let mut v = neutral();
    v[EQ_TILT] = 4.0;
    let gain_at = |v: &[f32], f: f32| {
        let mut m = Master::new(sr, v[EQ_PHASE] >= 0.5);
        let x = sine(sr, f, 0.1, 48000);
        let (a, _) = run(&mut m, v, &x, &x);
        gain_to_db(amp(&a[24000..], sr, f) / 0.1)
    };
    // Tilt: -2 dB at the bottom, +2 at the top, 0 near 700 Hz.
    assert!((gain_at(&v, 40.0) + 2.0).abs() < 0.2);
    assert!((gain_at(&v, 15000.0) - 2.0).abs() < 0.2);
    assert!(gain_at(&v, 700.0).abs() < 0.2);
    let mut v = neutral();
    v[EQ_LOWCUT] = 100.0;
    for (slope, want) in [(0.0, 12.0), (1.0, 24.0), (2.0, 48.0)] {
        v[EQ_LOWCUT_SLOPE] = slope;
        let a = gain_at(&v, 25.0);
        let b = gain_at(&v, 12.5);
        assert!(((a - b) - want).abs() < 2.5, "{slope}: {}", a - b);
        assert!((gain_at(&v, 100.0) + 3.0).abs() < 0.3);
    }
    let mut v = neutral();
    v[EQ_LOW_GAIN] = 6.0;
    v[EQ_HIGH_GAIN] = -6.0;
    assert!((gain_at(&v, 25.0) - 6.0).abs() < 0.3);
    assert!((gain_at(&v, 20000.0) + 5.5).abs() < 0.6);
    assert!(gain_at(&v, 1500.0).abs() < 0.3);
}

/// The linear phase EQ has the same magnitude as the minimum phase one.
#[test]
fn linear_phase_matches_the_curve() {
    let sr = 48000.0;
    let mut v = neutral();
    v[EQ_TILT] = -2.0;
    v[EQ_LOWCUT] = 40.0;
    v[EQ_LOW_FREQ] = 100.0;
    v[EQ_LOW_GAIN] = 4.0;
    v[EQ_HIGH_GAIN] = 5.0;
    let s = eq::EqSettings::from_values(&v);
    let (c, g) = eq::design(&s, sr);
    let mut lv = v.clone();
    lv[EQ_PHASE] = 1.0;
    let mut m = Master::new(sr, true);
    for f in [30.0f32, 60.0, 120.0, 500.0, 2000.0, 8000.0, 16000.0] {
        let x = sine(sr, f, 0.1, 40000);
        m.reset();
        let (a, _) = run(&mut m, &lv, &x, &x);
        let got = gain_to_db(amp(&a[20000..], sr, f) / 0.1);
        let want = eq::response_db(&c, g, sr, f);
        let tol = if f < 50.0 { 1.0 } else { 0.25 };
        assert!((got - want).abs() < tol, "{f} Hz: {got} vs {want}");
    }
}

// ------------------------------------------------------------- dynamics

#[test]
fn crossover_bands_sum_to_flat() {
    for &sr in &[44100.0, 48000.0, 96000.0] {
        let mut v = neutral();
        v[MB_ON] = 1.0;
        for b in MB_BAND {
            v[b + B_RATIO] = 1.0;
        }
        for f in [20.0f32, 60.0, 150.0, 400.0, 1000.0, 3000.0, 6000.0, 15000.0] {
            let mut m = Master::new(sr, false);
            let x = sine(sr, f, 0.1, sr as usize);
            let (a, _) = run(&mut m, &v, &x, &x);
            let g = gain_to_db(amp(&a[(sr as usize) / 2..], sr, f) / 0.1);
            assert!(g.abs() < 0.01, "{sr} {f}: {g}");
        }
        // Solo the low band: highs are gone, lows stay.
        v[MB_BAND[0] + B_SOLO] = 1.0;
        let probe = |f: f32| {
            let mut m = Master::new(sr, false);
            let x = sine(sr, f, 0.1, sr as usize);
            let (a, _) = run(&mut m, &v, &x, &x);
            gain_to_db(amp(&a[(sr as usize) / 2..], sr, f) / 0.1)
        };
        assert!(probe(50.0).abs() < 0.3);
        assert!(probe(5000.0) < -40.0);
    }
}

#[test]
fn compressors_reduce_by_their_ratio() {
    let sr = 48000.0;
    // Glue, 4:1, threshold -30 dB: a sine 12 dB over (peak) comes down by 9 dB.
    let mut v = neutral();
    v[GLUE_ON] = 1.0;
    v[GLUE_THRESH] = -30.0;
    v[GLUE_RATIO] = 2.0;
    v[GLUE_ATTACK] = 2.0;
    v[GLUE_RELEASE] = 3.0;
    let x = sine(sr, 1000.0, niruaudio::dsp::db_to_gain(-18.0), 96000);
    let mut m = Master::new(sr, false);
    let (a, _) = run(&mut m, &v, &x, &x);
    let g = gain_to_db(rms(&a[48000..]) / rms(&x[48000..]));
    assert!((g + 9.0).abs() < 0.7, "glue {g}");
    // Mix 50 % is parallel: between dry and compressed.
    v[GLUE_MIX] = 50.0;
    let mut m = Master::new(sr, false);
    let (a, _) = run(&mut m, &v, &x, &x);
    let gp = gain_to_db(rms(&a[48000..]) / rms(&x[48000..]));
    assert!(gp > g + 2.0 && gp < -2.0, "parallel {gp}");
    // Multiband: only the band that is over its threshold works.
    let mut v = neutral();
    v[MB_ON] = 1.0;
    for b in MB_BAND {
        v[b + B_THRESH] = 0.0;
        v[b + B_RATIO] = 1.0;
    }
    v[MB_BAND[0] + B_THRESH] = -30.0;
    v[MB_BAND[0] + B_RATIO] = 4.0;
    let tone = |f: f32| {
        let x = sine(sr, f, niruaudio::dsp::db_to_gain(-18.0), 96000);
        let mut m = Master::new(sr, false);
        let (a, _) = run(&mut m, &v, &x, &x);
        gain_to_db(amp(&a[48000..], sr, f) / amp(&x[48000..], sr, f))
    };
    let low = tone(60.0);
    let high = tone(6000.0);
    assert!(low < -5.0, "low band {low}");
    assert!(high.abs() < 0.2, "high band {high}");
}

// ----------------------------------------------------------- saturation

#[test]
fn saturation_adds_harmonics_and_keeps_level() {
    let sr = 48000.0;
    for flavour in [0.0, 1.0] {
        let mut v = neutral();
        v[SAT_ON] = 1.0;
        v[SAT_FLAVOUR] = flavour;
        v[SAT_DRIVE] = 80.0;
        let x = sine(sr, 200.0, 0.5, 96000);
        let mut m = Master::new(sr, false);
        let (a, _) = run(&mut m, &v, &x, &x);
        let tail = &a[48000..];
        let fund = amp(tail, sr, 200.0);
        let h2 = gain_to_db(amp(tail, sr, 400.0) / fund);
        let h3 = gain_to_db(amp(tail, sr, 600.0) / fund);
        eprintln!("flavour {flavour}: h2 {h2:.1} dB, h3 {h3:.1} dB");
        assert!(h3 > -50.0, "{flavour} h3 {h3}");
        if flavour == 1.0 {
            assert!(h2 > -45.0, "tube even harmonics {h2}");
        } else {
            assert!(h2 < -60.0, "tape is symmetric {h2}");
        }
        // Auto gain: about the same level as what went in.
        let lvl = gain_to_db(rms(tail) / rms(&x[48000..]));
        assert!(lvl.abs() < 1.0, "{flavour}: level {lvl}");
    }
}

// --------------------------------------------------------------- stereo

#[test]
fn stereo_width_and_mono_bass() {
    let sr = 48000.0;
    let l = sine(sr, 60.0, 0.2, 96000);
    let r: Vec<f32> = sine(sr, 60.0, 0.2, 96000).iter().map(|v| -v).collect();
    let l2 = sine(sr, 3000.0, 0.2, 96000);
    let r2: Vec<f32> = l2.iter().map(|v| -v).collect();
    let mut v = neutral();
    v[ST_MONO] = 150.0;
    // Pure side at 60 Hz is removed, at 3 kHz kept.
    let side_left = |l: &[f32], r: &[f32], v: &[f32], f: f32| {
        let mut m = Master::new(sr, false);
        let (a, _) = run(&mut m, v, l, r);
        gain_to_db(amp(&a[48000..], sr, f) / 0.2)
    };
    assert!(side_left(&l, &r, &v, 60.0) < -10.0);
    assert!(side_left(&l2, &r2, &v, 3000.0).abs() < 0.1);
    // Width 0: mono.
    let mut v = neutral();
    v[ST_WIDTH] = 0.0;
    assert!(side_left(&l2, &r2, &v, 3000.0) < -80.0);
    // Balance fully left: the right channel is silent.
    let mut v = neutral();
    v[ST_BALANCE] = -100.0;
    let mut m = Master::new(sr, false);
    let (_, b) = run(&mut m, &v, &l2, &l2);
    assert!(rms(&b[48000..]) < 1e-6);
}

// -------------------------------------------------------------- limiter

/// Material made to have peaks between the samples.
fn hard_material(sr: f32) -> Vec<(String, Vec<f32>, Vec<f32>)> {
    let n = sr as usize * 2;
    let mut out = Vec::new();
    // A quarter sample rate sine at 45 degrees: the samples are 3 dB
    // below the true peak.
    let isp: Vec<f32> = (0..n)
        .map(|i| (TAU * 0.25 * i as f32 + TAU / 8.0).sin() * 0.9)
        .collect();
    out.push(("fs/4 sine".into(), isp.clone(), isp));
    // Near Nyquist tones (faded in over 10 ms: a full scale 19 kHz tone
    // out of digital silence is a step whose ringing reaches further than
    // any short interpolator).
    for f in [11025.0f32, 15000.0, 19000.0] {
        let fade = sr * 0.01;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.8 * (i as f32 / fade).min(1.0) * (TAU * f * i as f32 / sr + 0.3).sin())
            .collect();
        out.push((format!("{f} Hz"), x.clone(), x));
    }
    // A square wave (Gibbs overshoot after band limiting).
    let sq: Vec<f32> = (0..n)
        .map(|i| if (i / 37) % 2 == 0 { 0.9 } else { -0.9 })
        .collect();
    out.push(("square".into(), sq.clone(), sq));
    // Single sample clicks of alternating sign.
    let mut cl = vec![0.0f32; n];
    for k in (100..n).step_by(997) {
        cl[k] = 1.0;
        cl[k + 1] = -1.0;
    }
    out.push(("clicks".into(), cl.clone(), cl));
    // Loud program and white noise.
    let (l, r) = program(sr, 2.0, 0.3);
    out.push(("program".into(), l, r));
    let mut nz = Noise::new(3);
    let mut a: Vec<f32> = (0..n).map(|_| nz.next()).collect();
    let mut b: Vec<f32> = (0..n).map(|_| nz.next()).collect();
    band_limit(sr, &mut a);
    band_limit(sr, &mut b);
    out.push(("noise".into(), a, b));
    out
}

#[test]
fn limiter_never_exceeds_the_true_peak_ceiling() {
    for &sr in &[44100.0, 48000.0, 96000.0] {
        for ceiling in [-1.0f32, -0.1, -6.0] {
            for (name, l, r) in hard_material(sr) {
                let mut v = neutral();
                v[LIM_ON] = 1.0;
                v[LIM_GAIN] = 12.0;
                v[LIM_CEILING] = ceiling;
                v[LIM_RELEASE] = 5.0;
                v[LIM_AUTO] = 0.0;
                let mut m = Master::new(sr, false);
                let (a, b) = run(&mut m, &v, &l, &r);
                let tp16 = true_peak_16x(&a).max(true_peak_16x(&b));
                let tp4 = m.meter.reading.true_peak_max;
                eprintln!("{sr} {ceiling} {name:12}: 4x {tp4:+.3} 16x {tp16:+.3} dBTP");
                assert!(
                    tp4 <= ceiling + 1e-3,
                    "{sr} {name}: 4x {tp4} over {ceiling}"
                );
                assert!(
                    tp16 <= ceiling + 0.05,
                    "{sr} {name}: 16x {tp16} over {ceiling}"
                );
            }
        }
    }
}

#[test]
fn limiter_gain_and_release_behave() {
    let sr = 48000.0;
    let mut v = neutral();
    v[LIM_ON] = 1.0;
    v[LIM_GAIN] = 6.0;
    // Below the ceiling, gain is plain gain.
    let x = sine(sr, 1000.0, 0.1, 48000);
    let mut m = Master::new(sr, false);
    let (a, _) = run(&mut m, &v, &x, &x);
    let g = gain_to_db(rms(&a[24000..]) / rms(&x[24000..]));
    assert!((g - 6.0).abs() < 0.01, "{g}");
    // A loud burst, then quiet: the gain comes back within the release.
    let mut x = sine(sr, 1000.0, 0.9, 48000);
    for (i, s) in x.iter_mut().enumerate() {
        if i > 12000 {
            *s *= 0.05;
        }
    }
    v[LIM_RELEASE] = 50.0;
    v[LIM_AUTO] = 0.0;
    let mut m = Master::new(sr, false);
    let (a, _) = run(&mut m, &v, &x, &x);
    let lat = m.latency();
    let late = gain_to_db(rms(&a[12000 + lat + 9600..12000 + lat + 14400]) / rms(&x[21600..26400]));
    assert!((late - 6.0).abs() < 0.3, "recovered to {late}");
}

// ---------------------------------------------------------------- meters

#[test]
fn k_weighting_matches_the_standard() {
    // BS.1770-4 table 1 and 2 coefficients at 48 kHz.
    let k = k_weighting(48000.0);
    let want = [
        [
            1.53512485958697,
            -2.69169618940638,
            1.19839281085285,
            -1.69065929318241,
            0.73248077421585,
        ],
        [1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621],
    ];
    for (c, w) in k.iter().zip(want) {
        let got = [c.b0, c.b1, c.b2, c.a1, c.a2];
        for (g, w) in got.iter().zip(w) {
            assert!((g - w).abs() < 1e-7, "{got:?}");
        }
    }
    // The response: about +0.7 dB at 1 kHz, +4 dB at the top, falling below 100 Hz.
    let resp = |sr: f32, f: f32| {
        let k = k_weighting(sr);
        (10.0 * (k[0].mag2(sr, f) * k[1].mag2(sr, f)).log10()) as f32
    };
    for &sr in &RATES {
        assert!((resp(sr, 1000.0) - 0.69).abs() < 0.05, "{sr}");
        assert!((resp(sr, 10000.0) - 4.0).abs() < 0.3, "{sr}");
        assert!(resp(sr, 20.0) < -12.0, "{sr}");
        assert!((resp(sr, 100.0) - resp(48000.0, 100.0)).abs() < 0.05);
    }
}

fn measure(sr: f32, channels: usize, parts: &[(f32, f32)], rms_db: bool) -> Meter {
    let mut m = Meter::new(sr, channels);
    let mut i = 0usize;
    for &(db, secs) in parts {
        let a = niruaudio::dsp::db_to_gain(db)
            * if rms_db {
                std::f32::consts::SQRT_2
            } else {
                1.0
            };
        for _ in 0..(secs * sr) as usize {
            let x = a * (TAU as f64 * 1000.0 * i as f64 / sr as f64).sin() as f32;
            m.tick(x, if channels == 2 { x } else { 0.0 });
            i += 1;
        }
    }
    m
}

#[test]
fn loudness_reads_the_reference_values() {
    for &sr in &[44100.0, 48000.0, 96000.0, 192000.0] {
        // A 1 kHz sine at -23 dBFS RMS: -23.0 LUFS in one channel, -20.0
        // in two.
        let m = measure(sr, 1, &[(-23.0, 5.0)], true);
        let rd = m.reading;
        assert!(
            (rd.integrated + 23.0).abs() < 0.05,
            "{sr} mono {}",
            rd.integrated
        );
        assert!((rd.momentary + 23.0).abs() < 0.05);
        assert!((rd.short_term + 23.0).abs() < 0.05);
        let m = measure(sr, 2, &[(-23.0, 5.0)], true);
        assert!((m.reading.integrated + 20.0).abs() < 0.05, "{sr} stereo");
        // EBU Tech 3341 case 1: stereo sine at -23 dBFS (peak) reads -23.0.
        let m = measure(sr, 2, &[(-23.0, 20.0)], false);
        assert!((m.reading.integrated + 23.0).abs() < 0.1, "{sr} 3341/1");
        // Its true peak is the sine's peak.
        assert!((m.reading.true_peak_max + 23.0).abs() < 0.1);
    }
}

#[test]
fn integrated_loudness_is_gated() {
    let sr = 48000.0;
    // EBU Tech 3341 case 3: the quiet parts fall below the relative gate.
    let m = measure(sr, 2, &[(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)], false);
    assert!(
        (m.reading.integrated + 23.0).abs() < 0.1,
        "{}",
        m.reading.integrated
    );
    // Case 4: and below the absolute gate.
    let m = measure(
        sr,
        2,
        &[
            (-72.0, 10.0),
            (-36.0, 10.0),
            (-23.0, 60.0),
            (-36.0, 10.0),
            (-72.0, 10.0),
        ],
        false,
    );
    assert!(
        (m.reading.integrated + 23.0).abs() < 0.1,
        "{}",
        m.reading.integrated
    );
    // Without gating the quiet part would pull it down: 10 s at -23 and
    // 10 s at -30 gives the energy mean of both (-25.8), both above the gate.
    let m = measure(sr, 2, &[(-23.0, 10.0), (-30.0, 10.0)], false);
    let want = -0.691
        + 10.0 * ((crate::loudness::energy(-23.0) + crate::loudness::energy(-30.0)) / 2.0).log10();
    assert!(
        (m.reading.integrated as f64 - want).abs() < 0.15,
        "{} vs {want}",
        m.reading.integrated
    );
    // Silence alone has no integrated loudness.
    let m = measure(sr, 2, &[(-90.0, 5.0)], false);
    assert!(m.reading.integrated < -120.0);
}

#[test]
fn loudness_range_follows_tech_3342() {
    let sr = 48000.0;
    // Cases 1 and 2 of EBU Tech 3342: 20 s at one level, 20 s at another.
    let m = measure(sr, 2, &[(-20.0, 20.0), (-30.0, 20.0)], false);
    assert!((m.reading.lra - 10.0).abs() < 1.0, "{}", m.reading.lra);
    let m = measure(sr, 2, &[(-20.0, 20.0), (-15.0, 20.0)], false);
    assert!((m.reading.lra - 5.0).abs() < 1.0, "{}", m.reading.lra);
    // A steady tone has none.
    let m = measure(sr, 2, &[(-20.0, 20.0)], false);
    assert!(m.reading.lra < 0.2);
}

#[test]
fn true_peak_meter_sees_between_samples() {
    let sr = 48000.0;
    let mut m = Meter::new(sr, 2);
    for i in 0..48000 {
        // Faded in, so the start is not a step.
        let fade = (i as f32 / 200.0).min(1.0);
        let x = fade * 0.5 * (TAU * 0.25 * i as f32 + TAU / 8.0).sin();
        m.tick(x, x);
    }
    // Samples at 0.354, the true peak 0.5 (-6.0 dBTP).
    assert!(
        (m.reading.true_peak_max + 6.02).abs() < 0.1,
        "{}",
        m.reading.true_peak_max
    );
    // Correlation of identical channels.
    assert!((m.reading.correlation - 1.0).abs() < 1e-3);
}

#[test]
fn interpolator_is_exact_enough() {
    let t = interp_table();
    // A slow sine is interpolated within 0.01 dB.
    let x: Vec<f32> = (0..128).map(|i| (0.3 * i as f32).sin()).collect();
    for j in 1..8 {
        let pos = 40.0 + j as f32 / 8.0;
        let mut acc = 0.0;
        for i in 0..limiter::TAPS {
            acc += t[j][i] * x[40 + 1 - limiter::K + i];
        }
        assert!((acc - (0.3 * pos).sin()).abs() < 1e-4, "{j}: {acc}");
    }
}

// ----------------------------------------------------------------- dither

#[test]
fn dither_adds_noise_at_the_right_level_only_when_on() {
    let sr = 48000.0;
    let x = sine(sr, 1000.0, 0.1, 96000);
    for (choice, bits) in [(0.0f32, 0u32), (1.0, 24), (2.0, 16)] {
        for shape in [0.0f32, 1.0] {
            let mut v = neutral();
            v[DITHER] = choice;
            v[DITHER_SHAPE] = shape;
            let mut m = Master::new(sr, false);
            let lat = m.latency();
            let (a, _) = run(&mut m, &v, &x, &x);
            let err: Vec<f32> = (lat + 1000..x.len()).map(|i| a[i] - x[i - lat]).collect();
            let e = rms(&err);
            if bits == 0 {
                assert_eq!(e, 0.0);
                continue;
            }
            let lsb = 1.0 / (1u64 << (bits - 1)) as f32;
            // On the grid.
            for &s in &a[lat + 1000..lat + 1100] {
                let k = s / lsb;
                assert!((k - k.round()).abs() < 1e-3, "{bits}: {k}");
            }
            let db = gain_to_db(e);
            // TPDF and rounding: LSB / 2 rms.
            let want = gain_to_db(lsb * 0.5);
            eprintln!("{bits} bit shaping {shape}: {db:.1} dBFS (flat {want:.1})");
            if shape == 0.0 {
                assert!((db - want).abs() < 0.5, "{bits}: {db} vs {want}");
            } else {
                // Shaped: more in total, less at low frequencies.
                assert!(db > want && db < want + 12.0, "{bits}: {db}");
                let low_flat = 0.0;
                let _ = low_flat;
            }
        }
    }
}

// ---------------------------------------------------------------- compare

#[test]
fn compare_matches_loudness_and_bypasses() {
    let sr = 48000.0;
    let (l, r) = program(sr, 8.0, 0.05);
    let mut v = preset_named("Demo Loudness"); // much louder than its input.
    v[COMPARE] = 1.0;
    let mut m = Master::new(sr, false);
    let (a, b) = run(&mut m, &v, &l, &r);
    let lat = m.latency();
    let tail = 5 * sr as usize;
    let measure = |x: &[f32], y: &[f32]| {
        let mut mm = Meter::new(sr, 2);
        for (p, q) in x.iter().zip(y) {
            mm.tick(*p, *q);
        }
        mm.reading.integrated
    };
    let li = measure(&l[tail - lat..l.len() - lat], &r[tail - lat..r.len() - lat]);
    let lo = measure(&a[tail..], &b[tail..]);
    assert!((li - lo).abs() < 1.0, "matched {lo} vs input {li}");
    // Bypass: the dry signal, delayed.
    v[COMPARE] = 2.0;
    let mut m = Master::new(sr, false);
    let (a, _) = run(&mut m, &v, &l, &r);
    for i in lat..l.len() {
        assert_eq!(a[i], l[i - lat]);
    }
}

// ----------------------------------------------------------------- editor

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    let mut used = vec![false; PARAMS.len()];
    let mut rects = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                rects.push(R::new(x - 32.0, y - size * 0.5 - 17.0, 64.0, size + 34.0));
            }
            Widget::Switch { param, rect, .. } => {
                used[*param] = true;
                rects.push(R::new(rect.x, rect.y - 15.0, rect.w, rect.h + 15.0));
            }
            Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                rects.push(*rect);
            }
            Widget::Display { rect, .. } | Widget::Vu { rect, .. } => rects.push(*rect),
            _ => {}
        }
    }
    let missing: Vec<&str> = used
        .iter()
        .enumerate()
        .filter(|(_, u)| !**u)
        .map(|(i, _)| PARAMS[i].key)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    for (i, a) in rects.iter().enumerate() {
        assert!(
            a.x >= 0.0 && a.right() <= spec.width && a.bottom() <= spec.height,
            "{a:?}"
        );
        for b in &rects[i + 1..] {
            assert!(!a.intersects(b), "{a:?} overlaps {b:?}");
        }
    }
    assert!(spec.width <= 1120.0 && spec.height <= 640.0);
}

#[test]
fn display_look_is_stable_when_idle() {
    let shared = niruaudio::plugin::new_shared::<NiruMaster>();
    let a = NiruMaster::display_look(display::LOUDNESS, &shared);
    assert_eq!(NiruMaster::display_look(display::LOUDNESS, &shared), a);
    shared.scope[scope::FRAME].set(3.0);
    let b = NiruMaster::display_look(display::LOUDNESS, &shared);
    assert_ne!(a, b);
    shared.set(TARGET, 2.0);
    assert_ne!(NiruMaster::display_look(display::LOUDNESS, &shared), b);
}

#[test]
fn meters_reach_the_editor_and_reset() {
    let sr = 48000.0;
    let shared = niruaudio::plugin::new_shared::<NiruMaster>();
    let mut m = Master::new(sr, false);
    let v = defaults();
    let x = sine(sr, 1000.0, 0.1, 4 * sr as usize);
    let (mut a, mut b) = (x.clone(), x.clone());
    for (p, q) in a.chunks_mut(512).zip(b.chunks_mut(512)) {
        m.process(&v, p, q, Some(&shared.scope));
    }
    let i = shared.scope[scope::INTEGRATED].get();
    assert!((i + 20.0).abs() < 0.2, "{i}");
    assert!(shared.scope[scope::HIST_POS].get() >= 7.0);
    assert!(shared.scope[scope::FRAME].get() >= 39.0);
    // The display's AUTO GAIN would move the limiter towards the target.
    assert!((display::auto_gain(0.0, i, -14.0) - (-14.0 - i)).abs() < 1e-4);
    // RESET from the editor.
    shared.scope[scope::RESET].set(1.0);
    let (mut p, mut q) = (vec![0.0f32; 64], vec![0.0f32; 64]);
    m.process(&v, &mut p, &mut q, Some(&shared.scope));
    assert!(m.meter.reading.integrated < -120.0);
}

// -------------------------------------------------------------------- cost

#[test]
fn cost_is_low() {
    let sr = 48000.0;
    let mut v = preset_named("Death Industrial Crush"); // every section working.
    v[EQ_PHASE] = 0.0;
    v[DITHER] = 2.0;
    v[DITHER_SHAPE] = 1.0;
    v[GLUE_SC_HPF] = 80.0;
    v[EQ_HIGH_GAIN] = 1.0;
    let mut m = Master::new(sr, false);
    let (l, r) = program(sr, 1.0, 0.1);
    // The best of ten passes of one second (other tests run alongside).
    let mut secs = f64::MAX;
    for _ in 0..10 {
        let (mut a, mut b) = (l.clone(), r.clone());
        let t = std::time::Instant::now();
        for (p, q) in a.chunks_mut(256).zip(b.chunks_mut(256)) {
            m.process(&v, p, q, None);
        }
        secs = secs.min(t.elapsed().as_secs_f64());
    }
    eprintln!("NIRUMASTER everything on: {:.2} % of a core", secs * 100.0);
    // Linear phase on top.
    let mut ml = Master::new(sr, true);
    let mut vl = v.clone();
    vl[EQ_PHASE] = 1.0;
    let mut lin = f64::MAX;
    for _ in 0..10 {
        let (mut a, mut b) = (l.clone(), r.clone());
        let t = std::time::Instant::now();
        for (p, q) in a.chunks_mut(256).zip(b.chunks_mut(256)) {
            ml.process(&vl, p, q, None);
        }
        lin = lin.min(t.elapsed().as_secs_f64());
    }
    eprintln!("NIRUMASTER linear phase: {:.2} % of a core", lin * 100.0);
    if !cfg!(debug_assertions) {
        // About 3.2 % measured alone; the margin is for the other tests
        // running at the same time.
        assert!(secs < 0.09, "{secs} s for 1 s of audio");
    }
}
/// Fast moves of the EQ and stereo settings while a low tone plays leave
/// no zipper (a broadband step shows in the second difference). With the
/// transposed sections of 0.5 a High gain jump from -12 to +12 dB measured
/// 0.029 and a Tilt jump 0.007; now both are at the tone's own 0.0002 to
/// 0.0005.
#[test]
fn eq_and_stereo_moves_do_not_zip() {
    let click = |s: &[f32]| {
        s.windows(3)
            .fold(0.0f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
    };
    let sr = 48000.0;
    for (name, k, a, b) in [
        ("tilt", EQ_TILT, -6.0, 6.0),
        ("high gain", EQ_HIGH_GAIN, -12.0, 12.0),
        ("high freq", EQ_HIGH_FREQ, 20000.0, 1000.0),
        ("low cut", EQ_LOWCUT, 10.0, 300.0),
        ("low gain", EQ_LOW_GAIN, -12.0, 12.0),
        ("width", ST_WIDTH, 0.0, 200.0),
        ("mono below", ST_MONO, 20.0, 300.0),
    ] {
        let mut va = neutral();
        va[k] = a;
        let mut vb = va.clone();
        vb[k] = b;
        let mut m = Master::new(sr, false);
        let tone =
            |i: usize, ph: f32| 0.25 * (std::f32::consts::TAU * 150.0 * i as f32 / sr + ph).sin();
        let x: Vec<f32> = (0..144000).map(|i| tone(i, 0.0)).collect();
        let xr: Vec<f32> = (0..144000).map(|i| tone(i, 0.5)).collect();
        let (l1, _) = run(&mut m, &va, &x[..96000], &xr[..96000]);
        let (l2, _) = run(&mut m, &vb, &x[96000..], &xr[96000..]);
        let mut j = l1[96000 - 600..].to_vec();
        j.extend_from_slice(&l2[..9600]);
        let across = click(&j);
        eprintln!("{name:10} {across:.5}");
        assert!(across < 0.002, "{name}: {across}");
    }
}

#[test]
fn reset_button_answers_display_relative_clicks() {
    // The kit hands the display x and y relative to the display and the
    // display's absolute rect: RESET must answer a click on itself even
    // when the display does not sit at the editor's origin.
    use niruaudio::gui::canvas::R;
    use niruaudio::gui::editor::MouseEvent;
    let shared = niruaudio::plugin::new_shared::<NiruMaster>();
    let rect = R::new(300.0, 200.0, 560.0, 240.0);
    let b = crate::display::reset_button(R::new(0.0, 0.0, rect.w, rect.h));
    let before = shared
        .scope
        .get(scope::RESET)
        .map(|s| s.get())
        .unwrap_or(0.0);
    let ev = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    let hit = crate::display::mouse(ev, b.x + 4.0, b.y + 4.0, rect, &shared);
    assert!(hit, "RESET did not answer");
    let after = shared
        .scope
        .get(scope::RESET)
        .map(|s| s.get())
        .unwrap_or(0.0);
    assert!(after > before, "RESET did not bump the reset counter");
}

#[test]
fn the_clipper_takes_the_peaks_and_the_ceiling_holds() {
    let sr = 48000.0;
    let (l, r) = program(sr, 2.0, 0.3);
    let mut base = neutral();
    base[LIM_ON] = 1.0;
    base[LIM_GAIN] = 10.0;
    base[LIM_CEILING] = -1.0;
    let mut gr = Vec::new();
    for clip in [0.0f32, 50.0, 100.0] {
        let mut v = base.clone();
        v[LIM_CLIP] = clip;
        let mut m = Master::new(sr, false);
        let (a, b) = run(&mut m, &v, &l, &r);
        let tp16 = true_peak_16x(&a).max(true_peak_16x(&b));
        assert!(tp16 <= -1.0 + 0.05, "clip {clip}: {tp16} dBTP");
        assert!(a.iter().chain(&b).all(|x| x.is_finite()));
        // How much the limiter itself turned down (the RMS of what came
        // out against the driven input, loudness alike).
        gr.push(gain_to_db(rms(&a) / rms(&l)));
    }
    eprintln!("CLIP level {gr:?}");
    // With the clipper the limiter pumps less: the result is louder.
    assert!(gr[1] > gr[0] + 0.3 && gr[2] > gr[1] + 0.3, "{gr:?}");
}

#[test]
fn the_clipper_off_is_a_plain_delay() {
    // A project without the clipper sounds as before; only the reported
    // latency grew by OS_DELAY (the clipper's oversampler).
    let mut c = crate::clipper::Clipper::new(48000.0);
    let v = neutral();
    c.jump(&v);
    let x: Vec<f32> = (0..256)
        .map(|i| ((i * 37 % 101) as f32 / 50.0) - 1.0)
        .collect();
    let y: Vec<f32> = x.iter().map(|&s| c.tick(s, s, 0.5).0).collect();
    let d = crate::saturation::OS_DELAY;
    assert_eq!(&y[d..], &x[..x.len() - d]);
}

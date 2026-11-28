use super::*;
use crate::chain::Chain;
use niruaudio::dsp::{gain_to_db, Biquad, Noise, Shape};
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;

/// Everything off or flat: only the delay and the fixed filters remain.
fn neutral() -> Vec<f32> {
    let mut v = defaults();
    v[GATE_RANGE] = 0.0;
    v[RES_DEPTH] = 0.0;
    v[DEESS_RANGE] = 0.0;
    v[CONSONANT] = 0.0;
    v[LEVEL_RANGE] = 0.0;
    v[COMP_RATIO] = 1.0;
    v[LOW_CUT] = 20.0;
    v[BODY] = 0.0;
    v[PRESENCE] = 0.0;
    v[AIR] = 0.0;
    v[WARMTH] = 0.0;
    v[OUTPUT] = 0.0;
    v
}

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

fn run(chain: &mut Chain, v: &[f32], input: &[f32]) -> Vec<f32> {
    let mut l = input.to_vec();
    let mut r = input.to_vec();
    for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        chain.process(v, a, b, None);
    }
    let peak = l.iter().fold(1.0f32, |m, v| m.max(v.abs()));
    for (a, b) in l.iter().zip(&r) {
        assert!((a - b).abs() < 1e-4 * peak, "mono in must stay mono");
    }
    l
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    gain_to_db(x)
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

fn sine(sr: f32, f: f32, a: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| a * (TAU * f * i as f32 / sr).sin())
        .collect()
}

/// Band-limited noise (4th order high-pass at `lo`, low-pass at `hi`)
/// scaled to `rms_db`.
fn band_noise(sr: f32, lo: f32, hi: f32, rms_db: f32, n: usize, seed: u32) -> Vec<f32> {
    let mut noise = Noise::new(seed);
    let mut f = [Biquad::default(); 4];
    f[0].design(Shape::HighPass, sr, lo, 0.541, 0.0);
    f[1].design(Shape::HighPass, sr, lo, 1.307, 0.0);
    f[2].design(Shape::LowPass, sr, hi, 0.541, 0.0);
    f[3].design(Shape::LowPass, sr, hi, 1.307, 0.0);
    let mut x: Vec<f32> = (0..n)
        .map(|_| {
            let mut s = noise.next();
            for b in f.iter_mut() {
                s = b.tick(s);
            }
            s
        })
        .collect();
    let k = db_to_gain(rms_db) / rms(&x[n / 10..]);
    x.iter_mut().for_each(|s| *s *= k);
    x
}

use niruaudio::dsp::db_to_gain;

#[test]
fn silence_in_gives_silence_out() {
    for i in 0..FACTORY.len() {
        for low in [false, true] {
            let mut c = Chain::new(48000.0, low);
            let out = run(&mut c, &preset(i), &vec![0.0; 96000]);
            let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak < 1e-9, "preset {i}: {peak}");
        }
    }
}

#[test]
fn latency_equals_the_impulse_delay() {
    for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
        for low in [false, true] {
            let mut c = Chain::new(sr, low);
            let lat = c.latency();
            let expect = suppressor::frame_len(sr, low) + (sr * 0.001).round() as usize + 4;
            assert_eq!(lat, expect);
            let mut x = vec![0.0; lat * 3 + 4000];
            x[1000] = 1.0;
            let out = run(&mut c, &neutral(), &x);
            let (at, peak) = out.iter().enumerate().fold((0, 0.0f32), |m, (i, v)| {
                if v.abs() > m.1 {
                    (i, v.abs())
                } else {
                    m
                }
            });
            eprintln!(
                "{sr} Hz low latency {low}: latency {lat}, impulse at +{}",
                at - 1000
            );
            assert_eq!(at - 1000, lat, "{sr} {low}");
            assert!(peak > 0.5, "{peak}");
        }
    }
}

#[test]
fn neutral_settings_are_transparent() {
    let sr = 48000.0;
    for low in [false, true] {
        let mut c = Chain::new(sr, low);
        let lat = c.latency();
        let n = 48000;
        let mut x = sine(sr, 440.0, 0.3, n);
        for (i, s) in sine(sr, 3100.0, 0.1, n).iter().enumerate() {
            x[i] += s;
        }
        let out = run(&mut c, &neutral(), &x);
        let seg_in = &x[10000..40000];
        let seg_out = &out[10000 + lat..40000 + lat];
        for f in [440.0, 3100.0] {
            let d = db(amp(seg_out, sr, f) / amp(seg_in, sr, f));
            assert!(d.abs() < 0.1, "{low} {f} Hz: {d} dB");
        }
    }
}

/// A voice-like harmonic series with one harmonic boosted 12 dB, as a
/// resonance would: the suppressor pulls it back and leaves the rest.
#[test]
fn resonance_is_reduced_and_neighbours_kept() {
    let sr = 48000.0;
    let n = 96000;
    let mut v = neutral();
    v[RES_DEPTH] = 100.0;
    v[RES_SHARPNESS] = 50.0;
    v[RES_SELECTIVITY] = 30.0;
    v[RES_SPEED] = 60.0;
    // Low latency halves the frequency resolution, so its voice is an
    // octave higher (partials 300 Hz apart instead of 150 Hz).
    for low in [false, true] {
        let f0 = if low { 300.0 } else { 150.0 };
        let mut x = vec![0.0f32; n];
        for k in 1..=(7500.0 / f0) as usize {
            let fk = f0 * k as f32;
            let mut a = 0.05 / (fk / 150.0).powf(0.6);
            if (fk - 2400.0).abs() < 1.0 {
                a *= 4.0;
            }
            let ph = (k * k) as f32 * 0.7;
            for (i, s) in x.iter_mut().enumerate() {
                *s += a * (TAU * fk * i as f32 / sr + ph).sin();
            }
        }
        let mut noise = Noise::new(9);
        x.iter_mut().for_each(|s| *s += 0.0005 * noise.next());
        let mut c = Chain::new(sr, low);
        let out = run(&mut c, &v, &x);
        let lat = c.latency();
        let si = &x[48000..90000];
        let so = &out[48000 + lat..90000 + lat];
        let change = |f: f32| db(amp(so, sr, f) / amp(si, sr, f));
        let res = change(2400.0);
        let near = [change(2400.0 - f0), change(2400.0 + f0)];
        let far = [change(600.0), change(1200.0), change(4800.0)];
        eprintln!("low latency {low}: resonance {res:.1} dB, neighbours {near:.1?}, far {far:.1?}");
        assert!(res < -6.0, "resonance only {res} dB");
        for d in near {
            assert!(d > -3.0, "neighbour {d} dB");
        }
        for d in far {
            assert!(d > -1.0, "far partial {d} dB");
        }
    }
}

#[test]
fn deesser_reduces_sibilance_by_the_range_and_not_a_tone() {
    let sr = 48000.0;
    let n = 48000;
    let mut v = neutral();
    v[DEESS_FREQ] = 4000.0;
    v[DEESS_THRESHOLD] = -45.0;
    v[DEESS_RANGE] = 10.0;
    let mut c = Chain::new(sr, false);
    let lat = c.latency();
    let s = band_noise(sr, 5000.0, 9000.0, -18.0, n, 4);
    let out = run(&mut c, &v, &s);
    let red = db(rms(&out[20000 + lat..n]) / rms(&s[20000..n - lat]));
    eprintln!("sibilance reduced {red:.1} dB (range 10)");
    assert!((-11.0..-7.5).contains(&red), "{red}");
    // A 1 kHz tone alone is left alone.
    let mut c = Chain::new(sr, false);
    let t = sine(sr, 1000.0, 0.25, n);
    let out = run(&mut c, &v, &t);
    let d = db(rms(&out[20000 + lat..n]) / rms(&t[20000..n - lat]));
    assert!(d.abs() < 0.2, "tone {d}");
    // And a tone under a sibilant keeps its level: split band, no lisp.
    let mut c = Chain::new(sr, false);
    let mix: Vec<f32> = t.iter().zip(&s).map(|(a, b)| a + b).collect();
    let out = run(&mut c, &v, &mix);
    let d = db(amp(&out[20000 + lat..n], sr, 1000.0) / amp(&t[20000..n - lat], sr, 1000.0));
    eprintln!("1 kHz under the sibilant: {d:.2} dB");
    assert!(d.abs() < 0.5, "tone under S {d}");
}

#[test]
fn consonant_clicks_are_tamed() {
    let sr = 48000.0;
    let n = 96000;
    let tone = sine(sr, 200.0, 0.1, n);
    // A T or K every 100 ms: a 2 ms burst of 2-9 kHz noise.
    let burst = band_noise(sr, 2500.0, 8000.0, -6.0, n, 11);
    let mut x = tone.clone();
    let period = 4800;
    let len = 96;
    for c in (period..n - period).step_by(period) {
        for i in 0..len {
            let env = (-(i as f32) / 30.0).exp();
            x[c + i] += burst[c + i] * env;
        }
    }
    let measure = |amount: f32| {
        let mut v = neutral();
        v[CONSONANT] = amount;
        let mut ch = Chain::new(sr, false);
        let lat = ch.latency();
        let out = run(&mut ch, &v, &x);
        let mut click = 0.0f64;
        let mut quiet = 0.0f64;
        for c in (period * 2..n - period - lat).step_by(period) {
            for i in 0..len {
                click += (out[c + i + lat] as f64).powi(2);
            }
            for i in 2000..3000 {
                quiet += (out[c + i + lat] as f64).powi(2);
            }
        }
        (click, quiet)
    };
    let (c0, q0) = measure(0.0);
    let (c1, q1) = measure(100.0);
    let click_db = 10.0 * (c1 / c0).log10();
    let tone_db = 10.0 * (q1 / q0).log10();
    eprintln!("clicks {click_db:.1} dB, tone between {tone_db:.2} dB");
    assert!(click_db < -4.0, "{click_db}");
    assert!(tone_db.abs() < 0.3, "{tone_db}");
}

#[test]
fn leveler_evens_passages_ten_db_apart() {
    let sr = 48000.0;
    let sec = 48000;
    let voice = |a: f32| {
        let mut x = vec![0.0; 3 * sec];
        for k in 1..8 {
            for (i, s) in sine(sr, 180.0 * k as f32, a / k as f32, 3 * sec)
                .iter()
                .enumerate()
            {
                x[i] += s;
            }
        }
        x
    };
    let mut x = voice(0.3);
    x.extend(voice(0.3 * db_to_gain(-10.0)));
    let mut v = neutral();
    v[LEVEL_RANGE] = 12.0;
    v[LEVEL_SPEED] = 100.0;
    v[LEVEL_TARGET] = -18.0;
    let mut c = Chain::new(sr, false);
    let out = run(&mut c, &v, &x);
    let lat = c.latency();
    let a_in = db(rms(&x[2 * sec..3 * sec]));
    let b_in = db(rms(&x[5 * sec..6 * sec]));
    let a = db(rms(&out[2 * sec + lat..3 * sec]));
    let b = db(rms(&out[5 * sec + lat..6 * sec]));
    eprintln!("in {a_in:.1} / {b_in:.1} dB, out {a:.1} / {b:.1} dB");
    assert!((a_in - b_in - 10.0).abs() < 0.5);
    assert!((a - b).abs() < 3.0, "{a} {b}");
    assert!((a + 18.0).abs() < 3.0 && (b + 18.0).abs() < 3.0, "{a} {b}");
}

#[test]
fn gate_closes_on_noise_and_opens_on_voice() {
    let sr = 48000.0;
    let n = 48000;
    let mut v = neutral();
    v[GATE_THRESHOLD] = -45.0;
    v[GATE_RANGE] = 30.0;
    v[GATE_HOLD] = 50.0;
    let mut c = Chain::new(sr, false);
    let hiss = band_noise(sr, 200.0, 8000.0, -65.0, n, 5);
    let out = run(&mut c, &v, &hiss);
    let d = db(rms(&out[24000..]) / rms(&hiss[20000..n - 4000]));
    assert!(d < -25.0, "gate closed {d}");
    let mut c = Chain::new(sr, false);
    let voice = sine(sr, 220.0, 0.2, n);
    let out = run(&mut c, &v, &voice);
    let d = db(rms(&out[24000..]) / rms(&voice[20000..n - 4000]));
    assert!(d.abs() < 0.3, "gate open {d}");
}

#[test]
fn compressor_reduces_loud_parts_and_reports_it() {
    let sr = 48000.0;
    let mut v = neutral();
    v[COMP_THRESHOLD] = -30.0;
    v[COMP_RATIO] = 4.0;
    let mut c = Chain::new(sr, false);
    let x = sine(sr, 300.0, 0.5, 48000);
    let out = run(&mut c, &v, &x);
    assert!(c.reduction_db > 10.0, "{}", c.reduction_db);
    assert!(rms(&out[30000..]) < rms(&x[30000..]) * 0.5);
}

#[test]
fn stable_at_extremes_and_all_rates() {
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0] {
        let mins: Vec<f32> = PARAMS.iter().map(|p| p.min).collect();
        let maxs: Vec<f32> = PARAMS.iter().map(|p| p.max).collect();
        let mut noise = Noise::new(1);
        let mut mixed: Vec<f32> = PARAMS
            .iter()
            .map(|p| p.sanitize(p.min + (p.max - p.min) * (0.5 + 0.5 * noise.next())))
            .collect();
        mixed[DEESS_LISTEN] = 0.0;
        for (vi, v) in [
            mins,
            maxs,
            mixed,
            preset(1),
            preset_named("Harsh S and T Control"),
        ]
        .iter()
        .enumerate()
        {
            for low in [false, true] {
                let mut c = Chain::new(sr, low);
                let n = (sr * 0.5) as usize;
                let mut x: Vec<f32> = (0..n)
                    .map(|i| 2.0 * (TAU * 97.0 * i as f32 / sr).sin() + 0.5 * noise.next())
                    .collect();
                for s in x[n / 2..n / 2 + 50].iter_mut() {
                    *s = 8.0;
                }
                let out = run(&mut c, v, &x);
                let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                // Every gain at its maximum may be loud, but never runs away.
                assert!(peak.is_finite() && peak < 2000.0, "{sr} set {vi}: {peak}");
                assert!(c.reduction_db.is_finite());
            }
        }
    }
}

#[test]
fn presets_differ_audibly() {
    // Every preset changes a reference vocal differently (level or tone).
    let sr = 48000.0;
    let n = 48000;
    let mut x = vec![0.0; n];
    for k in 1..30 {
        for (i, s) in sine(sr, 130.0 * k as f32, 0.12 / k as f32, n)
            .iter()
            .enumerate()
        {
            x[i] += s;
        }
    }
    let s = band_noise(sr, 5000.0, 9000.0, -26.0, n, 2);
    for (a, b) in x.iter_mut().zip(&s) {
        *a += b;
    }
    let mut prints: Vec<(String, [f32; 8])> = Vec::new();
    for (i, text) in FACTORY.iter().enumerate() {
        let mut c = Chain::new(sr, false);
        let out = run(&mut c, &preset(i), &x);
        let seg = &out[24000..];
        let fp = [
            db(rms(seg)),
            db(amp(seg, sr, 130.0)),
            db(amp(seg, sr, 260.0)),
            db(amp(seg, sr, 520.0)),
            db(amp(seg, sr, 1040.0)),
            db(amp(seg, sr, 2600.0)),
            db(amp(seg, sr, 4160.0)),
            db(rms(&band_noise_like(seg, sr))),
        ];
        let name = parse_preset(&PARAMS, text, true).name;
        eprintln!("{name:24} {fp:.1?}");
        assert!(fp.iter().all(|v| v.is_finite()));
        // Level-matched: the reference (about -18 dBFS in) lands near -18.
        assert!((-21.0..-16.0).contains(&fp[0]), "{name}: {:.1} dB", fp[0]);
        prints.push((name, fp));
    }
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            let d = prints[i]
                .1
                .iter()
                .zip(&prints[j].1)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(
                d > 0.7,
                "{} and {} sound alike ({d})",
                prints[i].0,
                prints[j].0
            );
        }
    }
}

/// The part of `x` above 5 kHz.
fn band_noise_like(x: &[f32], sr: f32) -> Vec<f32> {
    let mut f = [Biquad::default(); 2];
    f[0].design(Shape::HighPass, sr, 5000.0, 0.541, 0.0);
    f[1].design(Shape::HighPass, sr, 5000.0, 1.307, 0.0);
    x.iter()
        .map(|&s| {
            let t = f[0].tick(s);
            f[1].tick(t)
        })
        .collect()
}

#[test]
fn factory_presets_are_complete_and_unique() {
    assert!(FACTORY.len() >= 18);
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
                let x = PARAMS[i]
                    .parse(v)
                    .unwrap_or_else(|| panic!("{}: {k} = {v}", p.name));
                assert!(
                    x >= PARAMS[i].min
                        && x <= PARAMS[i].max
                        && (x - v.parse::<f32>().unwrap_or(x)).abs() < 1e-4,
                    "{}: {k} = {v} out of range",
                    p.name
                );
            }
        }
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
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
}

#[test]
fn parameter_keys_are_unique_and_short_names_fit() {
    let mut keys = std::collections::HashSet::new();
    for p in PARAMS.iter() {
        assert!(keys.insert(p.key), "{}", p.key);
        assert!(p.short.len() <= 8, "{}", p.short);
        assert!(p
            .key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
    }
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<R> = Vec::new();
    for w in &spec.widgets {
        let r = match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                // Label above, value below, scale dots around.
                R::new(x - 30.0, y - size * 0.5 - 17.0, 60.0, size + 34.0)
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                *rect
            }
            Widget::Display { rect, .. } | Widget::Vu { rect, .. } | Widget::Reduction { rect } => {
                *rect
            }
            Widget::Group { rect, .. } => {
                assert!(rect.right() <= spec.width - 12.0 && rect.bottom() <= spec.height - 20.0);
                continue;
            }
            _ => continue,
        };
        assert!(r.x >= 12.0 && r.right() <= spec.width - 12.0, "{r:?}");
        assert!(r.y >= 56.0 && r.bottom() <= spec.height - 20.0, "{r:?}");
        for o in &boxes {
            assert!(!o.intersects(&r), "{o:?} overlaps {r:?}");
        }
        boxes.push(r);
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
}

#[test]
fn the_plugin_reports_latency_and_fills_the_scope() {
    let shared = niruaudio::plugin::new_shared::<NiruVoc>();
    let mut p = NiruVoc::new(48000.0, 512, shared.clone());
    assert_eq!(p.latency(), 1024 + 48 + 4);
    shared.set(RES_LOW_LATENCY, 1.0);
    // The size changes on reset (activation), not while playing.
    let ctx = Context {
        transport: Default::default(),
        shared: &shared,
        sample_rate: 48000.0,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    let v = preset(1);
    let mut l = sine(48000.0, 220.0, 0.3, 512);
    let mut r = l.clone();
    p.process(&v, &ctx, &mut l, &mut r);
    assert_eq!(p.latency(), 1024 + 48 + 4);
    p.reset();
    assert_eq!(p.latency(), 512 + 48 + 4);
    for _ in 0..200 {
        let mut l = sine(48000.0, 220.0, 0.3, 512);
        let mut r = l.clone();
        p.process(&v, &ctx, &mut l, &mut r);
    }
    let frame = shared.scope[chain::scope::FRAME].get();
    assert!(frame > 10.0, "{frame}");
    let peak = (0..suppressor::BANDS)
        .map(|b| shared.scope[chain::scope::SPEC + b].get())
        .fold(-200.0f32, f32::max);
    assert!((-14.0..-6.0).contains(&peak), "spectrum peak {peak}");
}

#[test]
fn cost_is_low() {
    let sr = 48000.0;
    let v = preset(1);
    let mut c = Chain::new(sr, false);
    let mut noise = Noise::new(3);
    let x: Vec<f32> = (0..96000)
        .map(|i| 0.2 * (TAU * 110.0 * i as f32 / sr).sin() + 0.05 * noise.next())
        .collect();
    // Best of five runs of two seconds: robust when the machine is busy.
    let mut best = f64::MAX;
    for _ in 0..5 {
        let mut l = x.clone();
        let mut r = x.clone();
        let start = std::time::Instant::now();
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            c.process(&v, a, b, None);
        }
        best = best.min(start.elapsed().as_secs_f64());
    }
    let share = best / 2.0 * 100.0;
    eprintln!("NIRUVOC Death Growl: {share:.2} % of a core at 48 kHz stereo");
    if !cfg!(debug_assertions) {
        // About 2 % on an idle machine; the margin covers parallel builds.
        assert!(share < 5.0, "{share} % of a core");
    }
}

#[test]
fn fast_log2_matches_log2() {
    for k in 1..4000 {
        let x = k as f32 * 0.0137;
        assert!((crate::chain::fast_log2(x) - x.log2()).abs() < 1e-3, "{x}");
    }
}

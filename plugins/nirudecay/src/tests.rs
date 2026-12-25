use crate::engine::{Engine, Phase, Tape};
use crate::keep::{self, Link};
use crate::params::*;
use crate::*;
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;
use std::sync::Arc;

const SR: f32 = 48000.0;

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn engine() -> Engine {
    let shared = niruaudio::plugin::new_shared::<NiruDecay>();
    Engine::new(SR, shared, Arc::new(Link::default()))
}

fn tr(playing: bool, at: usize) -> Transport {
    Transport {
        offline: true,
        playing,
        tempo: 120.0,
        beats: Some(at as f64 / SR as f64 * 2.0),
        tsig: Some((4, 4)),
        bar_start: None,
    }
}

/// Run `x` (mono to both sides) through the engine in blocks.
fn run(e: &mut Engine, v: &[f32], x: &[f32], block: usize, start: usize) -> (Vec<f32>, Vec<f32>) {
    let mut l = x.to_vec();
    let mut r = x.to_vec();
    let mut at = 0;
    while at < x.len() {
        let n = block.min(x.len() - at);
        e.process(
            v,
            &tr(true, start + at),
            &mut l[at..at + n],
            &mut r[at..at + n],
        );
        at += n;
    }
    (l, r)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// A dark phrase: a low tone with overtones and a slower one, swelling.
fn phrase(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let sw = 0.6 + 0.4 * (std::f32::consts::TAU * 0.5 * t).sin();
            sw * (0.25 * (std::f32::consts::TAU * 110.0 * t).sin()
                + 0.08 * (std::f32::consts::TAU * 1650.0 * t).sin()
                + 0.04 * (std::f32::consts::TAU * 5200.0 * t).sin())
        })
        .collect()
}

/// High-frequency energy (first difference) against the level.
fn brightness(x: &[f32]) -> f32 {
    let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    db(rms(&d)) - db(rms(x))
}

/// Settings for a one-second loop (half a bar at 120), loop only.
fn one_second(decay: f32) -> Vec<f32> {
    let mut v = defaults();
    v[BARS] = 0.0;
    v[EROSION] = ER_MANUAL as f32;
    v[DECAY] = decay;
    v[DRY] = -60.0;
    v
}

#[test]
fn captures_at_the_bar_and_plays_back_as_captured() {
    let mut e = engine();
    let v = one_second(0.0);
    let n = SR as usize;
    let mut x = phrase(3 * n);
    for s in x[n..].iter_mut() {
        *s = 0.0;
    }
    let (l, _) = run(&mut e, &v, &x, 256, 0);
    assert_eq!(e.phase, Phase::Playing);
    assert_eq!(e.len, n);
    // The second second is the first again (two samples later), after the
    // fade in and the sealed seam.
    let skip = (0.03 * SR) as usize;
    let a = &l[n + skip..2 * n - 100];
    let b = &x[skip - 2..n - 102];
    let diff: Vec<f32> = a.iter().zip(b).map(|(p, q)| p - q).collect();
    let err = db(rms(&diff)) - db(rms(b));
    assert!(err < -45.0, "clean playback differs by {err:.1} dB");
    // And again on the third pass.
    let a = &l[2 * n + skip..3 * n - 100];
    let diff: Vec<f32> = a.iter().zip(b).map(|(p, q)| p - q).collect();
    assert!(db(rms(&diff)) - db(rms(b)) < -45.0);
    assert_eq!(e.passes, 2);
}

#[test]
fn wear_darkens_lowers_and_raises_the_floor() {
    let n = SR as usize;
    let x = phrase(4 * n);
    let mut out = Vec::new();
    for decay in [0.0, 50.0, 100.0] {
        let mut e = engine();
        let mut v = one_second(decay);
        // The content only (the floor is measured below).
        v[HISS] = 0.0;
        // Capture one second, then let it play with silence coming in.
        let mut input = x.clone();
        for s in input[n..].iter_mut() {
            *s = 0.0;
        }
        let (l, _) = run(&mut e, &v, &input, 512, 0);
        out.push(l[2 * n..4 * n].to_vec());
    }
    let (fresh, half, ghost) = (&out[0], &out[1], &out[2]);
    let lv = [db(rms(fresh)), db(rms(half)), db(rms(ghost))];
    let br = [brightness(fresh), brightness(half), brightness(ghost)];
    eprintln!("levels {lv:?} brightness {br:?}");
    assert!(lv[1] < lv[0] - 1.0 && lv[2] < lv[1] - 4.0, "{lv:?}");
    assert!(br[1] < br[0] - 1.0 && br[2] < br[1] - 1.0, "{br:?}");
    assert!(lv[2] > lv[0] - 30.0, "a ghost, not silence: {lv:?}");
    // The floor: in a silent stretch of the loop, noise rises with wear.
    let mut floors = Vec::new();
    for decay in [0.0, 100.0] {
        let mut e = engine();
        let v = one_second(decay);
        let mut input = x.clone();
        for s in input[n / 2..].iter_mut() {
            *s = 0.0;
        }
        let (l, _) = run(&mut e, &v, &input, 512, 0);
        floors.push(db(rms(&l[2 * n + n * 6 / 10..2 * n + n * 9 / 10])));
    }
    eprintln!("floors {floors:?}");
    assert!(
        floors[0] < -120.0 && floors[1] > -60.0 && floors[1] < -25.0,
        "{floors:?}"
    );
}

#[test]
fn silence_captured_stays_silence() {
    let mut e = engine();
    let mut v = one_second(100.0);
    v[HISS] = 200.0;
    let x = vec![0.0f32; 4 * SR as usize];
    let (l, r) = run(&mut e, &v, &x, 128, 0);
    let pk = l.iter().chain(&r).fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(pk < 1e-6, "{pk}");
}

#[test]
fn the_decay_moves_over_minutes_and_over_passes() {
    // One minute to a ghost: six seconds of playing is a tenth.
    let mut e = engine();
    let mut v = one_second(0.0);
    v[EROSION] = ER_MINUTES as f32;
    v[MINUTES] = 0.0;
    let n = SR as usize;
    let x = phrase(7 * n);
    run(&mut e, &v, &x, 1024, 0);
    let sc = &e.link;
    let _ = sc;
    let p = e_progress(&e);
    assert!((p - 0.1).abs() < 0.01, "progress {p}");
    // Four passes to a ghost: two passes are half.
    let mut e = engine();
    let mut v = one_second(0.0);
    v[EROSION] = ER_PASSES as f32;
    v[PASSES] = 2.0; // "4"
    let x = phrase(3 * n);
    run(&mut e, &v, &x, 1024, 0);
    let p = e_progress(&e);
    assert!((p - 0.5).abs() < 0.02, "progress {p}");
    // Frozen, nothing moves.
    let mut e = engine();
    v[FREEZE] = 1.0;
    run(&mut e, &v, &x, 1024, 0);
    assert!(e_progress(&e) < 1e-6);
}

fn e_progress(e: &Engine) -> f32 {
    e.progress()
}

#[test]
fn print_compounds_and_reset_restores() {
    let n = SR as usize;
    let mut e = engine();
    let mut v = one_second(60.0);
    v[PRINT] = 100.0;
    let mut x = phrase(6 * n);
    for s in x[n..].iter_mut() {
        *s = 0.0;
    }
    let (l, _) = run(&mut e, &v, &x, 512, 0);
    // Printing makes every pass quieter than the one before.
    let p2 = rms(&l[2 * n..3 * n]);
    let p5 = rms(&l[5 * n..6 * n]);
    assert!(db(p5) < db(p2) - 3.0, "{} {}", db(p2), db(p5));
    // Reset: back to the capture (decay to 0 as well with Manual 0).
    v[PRINT] = 0.0;
    v[DECAY] = 0.0;
    v[RESET] = 1.0;
    let z = vec![0.0f32; n];
    run(&mut e, &v, &z, 512, 6 * n);
    v[RESET] = 0.0;
    let (l2, _) = run(&mut e, &v, &vec![0.0f32; 2 * n], 512, 7 * n);
    let fresh = rms(&x[..n]);
    let back = rms(&l2[n..2 * n]);
    assert!(
        (db(back) - db(fresh)).abs() < 1.0,
        "{} {}",
        db(back),
        db(fresh)
    );
}

#[test]
fn nothing_runs_away() {
    // Overdub and print at full on a loud input for a minute of passes.
    let n = SR as usize;
    let mut e = engine();
    let mut v = one_second(0.0);
    v[OVERDUB] = 100.0;
    v[PRINT] = 100.0;
    v[DRY] = 6.0;
    v[LOOP] = 6.0;
    v[OUTPUT] = 12.0;
    let x: Vec<f32> = phrase(60 * n).iter().map(|s| s * 4.0).collect();
    let (l, r) = run(&mut e, &v, &x, 512, 0);
    let pk = l.iter().chain(&r).fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(pk <= 0.95, "peak {pk}");
    assert!(l.iter().all(|s| s.is_finite()));
}

#[test]
fn the_block_size_does_not_matter() {
    let n = SR as usize;
    let mut v = one_second(70.0);
    v[EROSION] = ER_PASSES as f32;
    v[DRY] = 0.0;
    let x = phrase(4 * n);
    let mut a = engine();
    let mut b = engine();
    let (la, _) = run(&mut a, &v, &x, 64, 0);
    let (lb, _) = run(&mut b, &v, &x, 1000, 0);
    let diff: Vec<f32> = la.iter().zip(&lb).map(|(p, q)| p - q).collect();
    assert!(rms(&diff) < 1e-6, "{}", rms(&diff));
}

#[test]
fn a_kept_loop_comes_back() {
    let n = (1.5 * SR) as usize;
    let l = phrase(n);
    let r: Vec<f32> = l.iter().map(|s| -0.5 * s).collect();
    let text = niruaudio::audiotext::encode(&niruaudio::audiotext::LoopAudio {
        l: l.clone(),
        r: r.clone(),
        rate: SR,
    });
    let rs = keep::restore_from(&text, "", SR).expect("decodes");
    assert_eq!(rs.len, n);
    let t = rs.tape.as_ref().unwrap();
    let err = l
        .iter()
        .zip(&t.l)
        .chain(r.iter().zip(&t.r))
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(err < 1e-3, "{err}");
    assert!(!rs.printed);
    // An empty loop clears.
    let rs = keep::restore_from("", "", SR).unwrap();
    assert_eq!(rs.len, 0);
    assert!(rs.tape.is_none());
    // At another rate it is resampled to fit.
    let rs = keep::restore_from(&text, "", 96000.0).unwrap();
    assert!((rs.len as i64 - 2 * n as i64).abs() <= 2);
    let _ = Tape::frames_for(SR);
}

#[test]
fn changing_the_medium_does_not_click() {
    let n = SR as usize;
    let mut e = engine();
    let mut v = one_second(70.0);
    let tone: Vec<f32> = (0..6 * n)
        .map(|i| 0.3 * (std::f32::consts::TAU * 150.0 * i as f32 / SR).sin())
        .collect();
    let mut out = Vec::new();
    let mut at = 0;
    for k in 0..(6 * n / 512) {
        v[CHARACTER] = ((k / 120) % 4) as f32;
        let mut l = tone[at..at + 512].to_vec();
        let mut r = l.clone();
        e.process(&v, &tr(true, at), &mut l, &mut r);
        out.extend_from_slice(&l);
        at += 512;
    }
    let click = |s: &[f32]| {
        s.windows(3)
            .fold(0.0f32, |m, w| m.max((w[2] - 2.0 * w[1] + w[0]).abs()))
    };
    // Compare the change at 120 blocks with a settled stretch before it.
    let at = 120 * 512;
    let settled = click(&out[at - 12000..at - 2000]);
    let change = click(&out[at..at + 14400]);
    assert!(change < settled * 2.5 + 0.002, "{change} vs {settled}");
}

#[test]
fn the_loop_follows_the_transport() {
    let n = SR as usize;
    let mut e = engine();
    let v = one_second(0.0);
    let x = phrase(2 * n);
    run(&mut e, &v, &x, 512, 0);
    // Stopped: the loop fades out within a block or two.
    let mut l = vec![0.0f32; 4096];
    let mut r = vec![0.0f32; 4096];
    e.process(&v, &tr(false, 2 * n), &mut l, &mut r);
    assert!(rms(&l[3000..]) < 1e-4);
    // Started again at a later bar: the loop is where the song is.
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    e.process(&v, &tr(true, 5 * n + 4800), &mut l, &mut r);
    let head = e.shared_scope(crate::engine::scope::HEAD);
    let _ = head;
    assert!(e.playhead().abs_diff(4800 + 512) < 4, "{}", e.playhead());
}

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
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
}

#[test]
fn the_editor_uses_every_parameter() {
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
}

#[test]
fn presets_stay_near_the_input_level() {
    // Each preset on a looped phrase at its default wear (fresh): the
    // loop plays back at the level it was captured.
    let n = SR as usize;
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let mut v = p.values.clone();
        v[LENGTH_MODE] = LEN_SECONDS as f32;
        v[SECONDS] = 1000.0;
        v[DRY] = -60.0;
        let mut e = engine();
        let mut x = phrase(3 * n);
        for s in x[n..].iter_mut() {
            *s = 0.0;
        }
        let (l, r) = run(&mut e, &v, &x, 512, 0);
        let out = db(rms(&l[2 * n..3 * n]).max(rms(&r[2 * n..3 * n])));
        let inp = db(rms(&x[..n]));
        eprintln!("{:32} {:+.1} dB", p.name, out - inp);
        assert!(
            out - inp < 1.5 && out - inp > -24.0,
            "{}: {:+.1}",
            p.name,
            out - inp
        );
    }
}

#[test]
fn quiet_after_a_fuzz_with_the_transport_stopped() {
    for sr_seed in [48000u64, 192000] {
        let sr = sr_seed as f32;
        let shared = niruaudio::plugin::new_shared::<NiruDecay>();
        let mut e = Engine::new(sr, shared, Arc::new(Link::default()));
        let mut s = sr_seed;
        let mut rnd = || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (s >> 33) as f32 / (1u64 << 31) as f32
        };
        let mut v = defaults();
        let n = (sr * 4.0) as usize;
        let mut at = 0;
        while at < n {
            let b = ((2f32.powf(rnd() * 12.0)) as usize)
                .clamp(1, 4096)
                .min(n - at);
            for _ in 0..3 {
                let i = (rnd() * PARAMS.len() as f32) as usize % PARAMS.len();
                let p = &PARAMS[i];
                v[i] = p.min + rnd() * (p.max - p.min);
                if p.is_stepped() {
                    v[i] = v[i].round();
                }
            }
            let mut l: Vec<f32> = (0..b).map(|_| 8.0 * rnd() - 4.0).collect();
            let mut r = l.clone();
            let t = Transport {
                offline: true,
                playing: true,
                tempo: 120.0,
                beats: Some(at as f64 / sr as f64 * 2.0),
                tsig: Some((4, 4)),
                bar_start: None,
            };
            e.process(&v, &t, &mut l, &mut r);
            assert!(l.iter().all(|x| x.is_finite()));
            at += b;
        }
        let v = defaults();
        let mut last = 0.0f32;
        for k in 0..(20.0 * sr / 512.0) as usize {
            let mut l = vec![0.0f32; 512];
            let mut r = vec![0.0f32; 512];
            let t = Transport {
                offline: true,
                playing: false,
                tempo: 120.0,
                beats: Some(0.0),
                tsig: Some((4, 4)),
                bar_start: None,
            };
            e.process(&v, &t, &mut l, &mut r);
            if k > 10 {
                last = last.max(l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs())));
            }
        }
        assert!(last < 1e-3, "{sr}: {last} phase {:?}", e.phase);
    }
}

#[test]
fn closing_a_capture_early_does_not_click() {
    for auto in [0.0, 1.0] {
        closing_early(auto, 1.7);
        closing_early(auto, 1.43);
    }
}

fn closing_early(auto: f32, close_s: f32) {
    let mut e = engine();
    let mut v = defaults();
    v[AUTO] = auto;
    let n = 470 * 256;
    let x: Vec<f32> = (0..n)
        .map(|i| 0.3 * (std::f32::consts::TAU * 220.0 * i as f32 / SR).sin())
        .collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < n {
        if at >= (close_s * SR) as usize {
            v[CAPTURE] = 0.0;
        } else if at >= (1.1 * SR) as usize {
            v[CAPTURE] = 1.0;
        }
        let mut l = x[at..at + 256].to_vec();
        let mut r = l.clone();
        e.process(&v, &tr(true, at), &mut l, &mut r);
        out.extend_from_slice(&l);
        at += 256;
    }
    let d2 = |s: &[f32]| {
        s.windows(3).enumerate().fold((0.0f32, 0), |m, (i, w)| {
            let d = (w[2] - 2.0 * w[1] + w[0]).abs();
            if d > m.0 {
                (d, i)
            } else {
                m
            }
        })
    };
    let calm = d2(&out[(0.5 * SR) as usize..(1.0 * SR) as usize]).0;
    let (hit, i) = d2(&out[(1.0 * SR) as usize..(2.4 * SR) as usize]);
    assert!(
        hit < calm * 2.8,
        "auto {auto} close {close_s}: {hit} vs {calm} at {:.4} s",
        1.0 + i as f32 / SR
    );
}

#[test]
fn sweeping_capture_like_the_gate() {
    let mut e = engine();
    let mut v = defaults();
    v[CAPTURE] = 0.0;
    let n = (2.0 * SR) as usize;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            (0.25 * (std::f64::consts::TAU * 110.0 * t).sin()
                + 0.06 * (std::f64::consts::TAU * 1500.0 * t).sin()) as f32
        })
        .collect();
    let (a, b) = ((SR * 0.5) as usize, (SR * 1.75) as usize);
    let half = (b - a) / 2;
    let mut out = Vec::new();
    let mut at = 0;
    while at < n {
        if at >= a && at < b {
            let xx = if at < a + half {
                (at - a) as f32 / half as f32
            } else {
                1.0 - (at - a - half) as f32 / half as f32
            };
            v[CAPTURE] = if xx >= 0.5 { 1.0 } else { 0.0 };
        }
        let mut l = x[at..at + 32].to_vec();
        let mut r = l.clone();
        e.process(&v, &tr(true, at), &mut l, &mut r);
        out.extend_from_slice(&l);
        at += 32;
    }
    let d2 = |s: &[f32]| {
        s.windows(3).enumerate().fold((0.0f32, 0), |m, (i, w)| {
            let d = (w[2] - 2.0 * w[1] + w[0]).abs();
            if d > m.0 {
                (d, i)
            } else {
                m
            }
        })
    };
    let calm = d2(&out[(0.1 * SR) as usize..a]).0;
    let (hit, i) = d2(&out[a..b]);
    assert!(
        hit < calm * 2.8,
        "{hit} vs {calm} at {:.4} s",
        0.5 + i as f32 / SR
    );
}

#[test]
fn the_hardware_knobs_are_shown_in_the_editor() {
    use niruaudio::plugin::Plugin;
    let spec = niruaudio::plugin::editor_spec::<crate::NiruDecay>();
    let knobs = crate::NiruDecay::hw_knobs();
    assert_eq!(knobs.len(), 8);
    niruaudio::hw::check(knobs, crate::NiruDecay::params(), &spec).unwrap();
}

/// 1.6.3: an offline render that starts right after the plugin is made
/// (a project just opened, a kept loop in its state) is the same every
/// time: it waits for the keeper instead of starting empty for however
/// long the keeper took.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    use niruaudio::plugin::{Context, Plugin};
    let n = (1.5 * SR) as usize;
    let l = phrase(n);
    let text = niruaudio::audiotext::encode(&niruaudio::audiotext::LoopAudio {
        l: l.clone(),
        r: l.clone(),
        rate: SR,
    });
    let take = |pause_ms: u64| {
        let shared = niruaudio::plugin::new_shared::<NiruDecay>();
        shared.sample_rate.set(SR);
        let mut p = NiruDecay::new(SR, 512, shared.clone());
        std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        // The project's state after the plugin was made.
        shared.set_string(keep::STR_LOOP, &text);
        let ctx_shared = shared.clone();
        let mut out = Vec::new();
        for k in 0..80 {
            let ctx = Context {
                transport: tr(true, k * 512),
                shared: &ctx_shared,
                sample_rate: SR,
                notes: &[],
                block_offset: 0,
                sidechain: None,
            };
            let mut a = vec![0.0f32; 512];
            let mut b = vec![0.0f32; 512];
            let v = shared.snapshot();
            p.process(&v, &ctx, &mut a, &mut b);
            out.extend(a);
            out.extend(b);
        }
        out
    };
    let x = take(0);
    assert!(x.iter().any(|s| s.abs() > 1e-3), "the kept loop plays");
    for pause in [0, 20, 150] {
        let y = take(pause);
        assert!(
            x.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits()),
            "two offline renders differ"
        );
    }
}

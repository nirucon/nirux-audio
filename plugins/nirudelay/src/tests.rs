//! NIRUDELAY's tests: timing, decay, stability, glides, presets, editor, cost.
use super::*;
use niruaudio::dsp::DenormalGuard;
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

/// Clean, transparent settings for measuring timing and decay.
fn clean(mode: usize) -> Vec<f32> {
    let mut v = defaults();
    v[MODE] = mode as f32;
    v[WOW] = 0.0;
    v[AGE] = 0.0;
    v[DRIVE] = 0.0;
    v[LOW_CUT] = 20.0;
    v[HIGH_CUT] = 18000.0;
    v[MIX] = 100.0;
    v[FEEDBACK] = 0.0;
    v[STEREO] = ST_STEREO as f32;
    v
}

struct Rig {
    p: NiruDelay,
    shared: Arc<Shared>,
    sr: f32,
    bpm: f64,
}

impl Rig {
    fn new(sr: f32) -> Self {
        let shared = niruaudio::plugin::new_shared::<NiruDelay>();
        Rig {
            p: NiruDelay::new(sr, 512, shared.clone()),
            shared,
            sr,
            bpm: 120.0,
        }
    }
    fn run(&mut self, v: &[f32], l: &mut [f32], r: &mut [f32]) {
        let _g = DenormalGuard::new();
        let ctx = Context {
            transport: Transport {
                playing: true,
                tempo: self.bpm,
                ..Default::default()
            },
            shared: &self.shared,
            sample_rate: self.sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            self.p.process(v, &ctx, a, b);
        }
    }
    fn mono(&mut self, v: &[f32], x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = x.to_vec();
        let mut r = x.to_vec();
        self.run(v, &mut l, &mut r);
        (l, r)
    }
}

fn impulse(n: usize) -> Vec<f32> {
    let mut x = vec![0.0; n];
    x[0] = 0.5;
    x
}

fn sine(sr: f32, f: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / sr).sin())
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn argmax(x: &[f32]) -> usize {
    x.iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(i, _)| i)
        .unwrap()
}

#[test]
fn silence_in_gives_silence_out() {
    for mode in 0..MODES.len() {
        for stereo in 0..STEREOS.len() {
            let mut v = defaults();
            v[MODE] = mode as f32;
            v[STEREO] = stereo as f32;
            v[AGE] = 80.0;
            v[FEEDBACK] = 95.0;
            v[DIFFUSION] = 50.0;
            let mut rig = Rig::new(48000.0);
            let (l, r) = rig.mono(&v, &vec![0.0; 48000]);
            assert!(
                l.iter().chain(&r).all(|s| s.abs() < 1e-9),
                "mode {mode} stereo {stereo}"
            );
        }
    }
}

#[test]
fn the_echo_comes_back_at_the_set_time() {
    for mode in [MODE_DIGITAL, MODE_TAPE, MODE_BBD] {
        let mut v = clean(mode);
        v[TIME] = 250.0;
        let mut rig = Rig::new(48000.0);
        let (l, _) = rig.mono(&v, &impulse(24000));
        let at = argmax(&l) as i64;
        let want = 12000;
        // Digital is exact; the tape and BBD filters smear a few samples.
        let tol = if mode == MODE_DIGITAL { 1 } else { 40 };
        assert!((at - want).abs() <= tol, "mode {mode}: {at} vs {want}");
        if mode == MODE_DIGITAL {
            // Unity level for the first repeat of a clean tone.
            let mut rig = Rig::new(48000.0);
            let mut x = sine(48000.0, 200.0, 0.25, 36000);
            x[9600..].fill(0.0);
            let (l, _) = rig.mono(&v, &x);
            let ratio = rms(&l[12000 + 960..12000 + 8640]) / rms(&x[960..8640]);
            assert!((ratio - 1.0).abs() < 0.03, "level {ratio}");
        }
    }
}

#[test]
fn the_echo_follows_the_tempo() {
    for (bpm, sync, ms) in [
        (120.0, "1/8", 250.0),
        (90.0, "1/4 D", 1000.0),
        (100.0, "1/8 T", 200.0),
    ] {
        let mut v = clean(MODE_DIGITAL);
        v[SYNC] = PARAMS[SYNC].parse(sync).unwrap();
        let mut rig = Rig::new(48000.0);
        rig.bpm = bpm;
        let (l, _) = rig.mono(&v, &impulse(60000));
        let want = (ms * 48.0) as i64;
        let at = argmax(&l) as i64;
        assert!((at - want).abs() <= 1, "{sync} at {bpm}: {at} vs {want}");
    }
}

#[test]
fn multi_head_taps_land_on_the_heads() {
    let mut v = clean(MODE_MULTI);
    v[TIME] = 300.0;
    v[HEADS] = 6.0;
    let mut rig = Rig::new(48000.0);
    let (l, _) = rig.mono(&v, &impulse(20000));
    for h in [4800usize, 9600, 14400] {
        let w = &l[h - 50..h + 50];
        let pk = w.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(pk > 0.1, "head at {h}: {pk}");
    }
    assert!(l[1000..4700].iter().all(|s| s.abs() < 1e-3));
}

#[test]
fn repeats_decay_per_feedback() {
    for fb in [30.0, 50.0, 80.0] {
        let mut v = clean(MODE_DIGITAL);
        v[TIME] = 200.0;
        v[FEEDBACK] = fb;
        let mut rig = Rig::new(48000.0);
        let mut x = sine(48000.0, 1000.0, 0.1, 96000);
        x[480..].fill(0.0);
        let (l, _) = rig.mono(&v, &x);
        let win = |k: usize| rms(&l[k * 9600..k * 9600 + 960]);
        for k in 1..4 {
            let ratio = win(k + 1) / win(k);
            assert!(
                (ratio - fb / 100.0).abs() < 0.04,
                "fb {fb}: repeat {k} ratio {ratio}"
            );
        }
    }
}

#[test]
fn feedback_past_100_sings_but_stays_bounded() {
    for mode in 0..MODES.len() {
        let mut v = defaults();
        v[MODE] = mode as f32;
        v[FEEDBACK] = 120.0;
        v[MIX] = 100.0;
        v[DRIVE] = 100.0;
        v[DIFFUSION] = 100.0;
        v[TIME] = 80.0;
        let mut rig = Rig::new(48000.0);
        let mut x = sine(48000.0, 300.0, 0.5, 48000 * 8);
        x[4800..].fill(0.0);
        let (l, r) = rig.mono(&v, &x);
        let max = l.iter().chain(&r).fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(max.is_finite() && max < 4.0, "mode {mode}: {max}");
        let tail = rms(&l[48000 * 7..]);
        assert!(tail > 0.01, "mode {mode} self-oscillates: {tail}");
    }
}

#[test]
fn stable_and_finite_at_extremes_and_rates() {
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 192000.0] {
        for mode in 0..MODES.len() {
            for stereo in 0..STEREOS.len() {
                let mut rig = Rig::new(sr);
                let mut v = defaults();
                v[MODE] = mode as f32;
                v[STEREO] = stereo as f32;
                v[FEEDBACK] = 120.0;
                v[DRIVE] = 100.0;
                v[WOW] = 100.0;
                v[AGE] = 100.0;
                v[DIFFUSION] = 100.0;
                v[DUCKING] = 100.0;
                v[TIME] = if stereo % 2 == 0 { 1.0 } else { 2000.0 };
                v[LOW_CUT] = 1000.0;
                v[HIGH_CUT] = 800.0;
                v[OUTPUT] = 18.0;
                let n = (sr * 0.5) as usize;
                let mut l = sine(sr, 60.0, 2.0, n);
                let mut r = sine(sr, 9000.0, 2.0, n);
                rig.run(&v, &mut l, &mut r);
                v[FREEZE] = 1.0;
                v[TIME] = 700.0;
                let mut l = sine(sr, 60.0, 2.0, n);
                let mut r = sine(sr, 9000.0, 2.0, n);
                rig.run(&v, &mut l, &mut r);
                let max = l.iter().chain(&r).fold(0.0f32, |a, b| a.max(b.abs()));
                assert!(
                    l.iter().chain(&r).all(|s| s.is_finite()) && max < 40.0,
                    "sr {sr} mode {mode} stereo {stereo}: {max}"
                );
            }
        }
    }
}

#[test]
fn freeze_holds_the_loop() {
    let mut v = clean(MODE_TAPE);
    v[TIME] = 300.0;
    v[FEEDBACK] = 50.0;
    let mut rig = Rig::new(48000.0);
    let mut x = sine(48000.0, 440.0, 0.3, 14400);
    x[12000..].fill(0.0);
    let (_l, _) = rig.mono(&v, &x);
    v[FREEZE] = 1.0;
    let (l, _) = rig.mono(&v, &vec![0.0; 48000 * 6]);
    let a = rms(&l[48000..48000 * 2]);
    let b = rms(&l[48000 * 5..]);
    assert!(a > 0.02, "something is frozen: {a}");
    assert!(b > 0.8 * a, "the loop holds: {a} -> {b}");
    assert_eq!(rig.p.tail_samples(), u32::MAX);
    // Unfrozen with feedback below 100 % it dies away again.
    v[FREEZE] = 0.0;
    let (l, _) = rig.mono(&v, &vec![0.0; 48000 * 10]);
    assert!(rms(&l[48000 * 9..]) < 1e-4);
    assert!(rig.p.tail_samples() < u32::MAX);
}

#[test]
fn digital_time_changes_crossfade_without_clicks() {
    let mut v = clean(MODE_DIGITAL);
    v[TIME] = 200.0;
    let sr = 48000.0;
    let mut rig = Rig::new(sr);
    let x = sine(sr, 220.0, 0.5, 48000);
    rig.mono(&v, &x);
    v[TIME] = 331.0;
    let x2: Vec<f32> = sine(sr, 220.0, 0.5, 96000)[48000..].to_vec();
    let (l, _) = rig.mono(&v, &x2);
    let natural = std::f32::consts::TAU * 220.0 / sr * 0.5;
    let jump = l.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
    assert!(jump < 1.6 * natural, "step {jump} vs {natural}");
    // The new time arrived: no pitch change in Digital (zero crossings).
    let zc = l[24000..48000]
        .windows(2)
        .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
        .count();
    assert!((109..=111).contains(&zc), "{zc}");
}

#[test]
fn tape_time_changes_glide_the_pitch() {
    let sr = 48000.0;
    for mode in [MODE_TAPE, MODE_DIGITAL] {
        let mut v = clean(mode);
        v[TIME] = 200.0;
        let mut rig = Rig::new(sr);
        let x = sine(sr, 1000.0, 0.3, 48000 * 3);
        rig.mono(&v, &x[..48000]);
        v[TIME] = 600.0;
        let (l, _) = rig.mono(&v, &x[48000..]);
        // Zero crossings in the first 100 ms after the change.
        let zc = l[480..5280]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        let hz = zc as f32 / 0.1;
        if mode == MODE_TAPE {
            assert!(hz < 700.0, "tape glides down while the time grows: {hz}");
        } else {
            assert!((hz - 1000.0).abs() < 30.0, "digital keeps the pitch: {hz}");
        }
        // Afterwards the tape is at speed again.
        let zc = l[86400..91200]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        assert!((zc as f32 / 0.1 - 1000.0).abs() < 30.0, "mode {mode}: {zc}");
    }
}

#[test]
fn ping_pong_alternates_sides() {
    let mut v = clean(MODE_DIGITAL);
    v[STEREO] = ST_PINGPONG as f32;
    v[TIME] = 100.0;
    v[FEEDBACK] = 60.0;
    let mut rig = Rig::new(48000.0);
    let (l, r) = rig.mono(&v, &impulse(20000));
    let e = |x: &[f32], at: usize| x[at - 10..at + 40].iter().map(|s| s.abs()).sum::<f32>();
    assert!(e(&l, 4800) > 0.4 && e(&r, 4800) < 1e-3);
    assert!(e(&r, 9600) > 0.2 && e(&l, 9600) < 1e-3);
    assert!(e(&l, 14400) > 0.1 && e(&r, 14400) < 1e-3);
}

#[test]
fn ducking_lowers_the_echo_under_the_input() {
    let level = |duck: f32| {
        let mut v = clean(MODE_DIGITAL);
        v[TIME] = 100.0;
        v[FEEDBACK] = 60.0;
        v[MIX] = 50.0;
        v[DUCKING] = duck;
        let mut rig = Rig::new(48000.0);
        let x = sine(48000.0, 300.0, 0.4, 48000);
        let (l, _) = rig.mono(&v, &x);
        rms(&l[24000..])
    };
    let (off, on) = (level(0.0), level(100.0));
    assert!(on < off * 0.8, "{off} -> {on}");
}

#[test]
fn reverse_plays_backwards() {
    // A rising ramp comes back falling.
    let mut v = clean(MODE_REVERSE);
    v[TIME] = 100.0;
    let mut rig = Rig::new(48000.0);
    let mut x = vec![0.0f32; 48000];
    for (i, s) in x.iter_mut().enumerate().take(4800) {
        *s = i as f32 / 4800.0 * 0.5;
    }
    let (l, _) = rig.mono(&v, &x);
    let total: f32 = l.iter().map(|s| s.abs()).sum();
    assert!(total > 10.0, "the reverse echo sounds: {total}");
    // The echo of the ramp's loud end arrives before the echo of its quiet start.
    let first_loud = l.iter().position(|s| s.abs() > 0.1).unwrap();
    assert!(first_loud < 9600, "{first_loud}");
}

#[test]
fn factory_presets_are_complete_and_unique() {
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
}

#[test]
fn every_preset_is_stable_and_audible() {
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let mut rig = Rig::new(48000.0);
        let mut x = sine(48000.0, 110.0, 0.3, 48000 * 3);
        x[24000..].fill(0.0);
        let (l, r) = rig.mono(&p.values, &x);
        let max = l.iter().chain(&r).fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(max.is_finite() && max < 4.0, "{}: {max}", p.name);
        if p.values[FREEZE] < 0.5 {
            let echo = rms(&l[24000..120000]) + rms(&r[24000..120000]);
            assert!(echo > 0.003, "{}: echo {echo}", p.name);
        }
    }
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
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
fn tail_is_honest() {
    let mut v = clean(MODE_TAPE);
    v[TIME] = 500.0;
    v[FEEDBACK] = 50.0;
    let mut rig = Rig::new(48000.0);
    rig.mono(&v, &impulse(4800));
    let t = rig.p.tail_samples();
    // 0.5 ** 13 is about -80 dB: 13 or more repeats of 0.5 s.
    assert!(t > 48000 * 6 && t < 48000 * 12, "{t}");
    v[FEEDBACK] = 110.0;
    rig.mono(&v, &impulse(4800));
    assert_eq!(rig.p.tail_samples(), u32::MAX);
}

/// The cost per stereo sample stays small (run with --release).
#[test]
fn cost_is_low() {
    let sr = 48000.0;
    for (name, mode, diff) in [
        ("Tape", MODE_TAPE, 0.0),
        ("Multi, diffused", MODE_MULTI, 60.0),
        ("BBD", MODE_BBD, 0.0),
        ("Digital", MODE_DIGITAL, 0.0),
        ("Reverse", MODE_REVERSE, 0.0),
    ] {
        let mut v = defaults();
        v[MODE] = mode as f32;
        v[DIFFUSION] = diff;
        v[FEEDBACK] = 60.0;
        let mut rig = Rig::new(sr);
        let mut l = sine(sr, 440.0, 0.3, 48000);
        let mut r = l.clone();
        rig.run(&v, &mut l, &mut r);
        let start = std::time::Instant::now();
        for _ in 0..10 {
            rig.run(&v, &mut l, &mut r);
        }
        let secs = start.elapsed().as_secs_f64();
        eprintln!("NIRUDELAY {name}: {:.2} % of a core", secs / 10.0 * 100.0);
        if !cfg!(debug_assertions) {
            assert!(secs < 0.5, "{name}: {secs} s for 10 s of audio");
        }
    }
}

/// Level, decay and brightness of every factory preset's echoes, for
/// tuning (`cargo test -p nirudelay --release preset_report -- --ignored --nocapture`).
#[test]
#[ignore]
fn preset_report() {
    let sr = 48000.0;
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let mut rig = Rig::new(sr);
        let mut noise = niruaudio::dsp::Noise::new(5);
        // A 250 ms pink-ish burst at -12 dBFS RMS, then 5.75 s of silence.
        let mut lp = 0.0f32;
        let x: Vec<f32> = (0..(sr * 6.0) as usize)
            .map(|i| {
                if i < 12000 {
                    lp += 0.1 * (noise.next() - lp);
                    lp * 2.2
                } else {
                    0.0
                }
            })
            .collect();
        let (l, r) = rig.mono(&p.values, &x);
        let peak = l.iter().chain(&r).fold(0.0f32, |a, b| a.max(b.abs()));
        let db = |v: f32| 20.0 * v.max(1e-9).log10();
        let wet1 = rms(&l[12000..48000]);
        let wet2 = rms(&l[96000..144000]);
        let wet3 = rms(&l[240000..288000]);
        // Brightness: share of first-difference energy.
        let seg = &l[12000..96000];
        let d: f32 = seg.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        let e: f32 = seg.iter().map(|s| s * s).sum();
        eprintln!(
            "{:22} in {:6.1} peak {:6.1}  0.25-1s {:6.1}  2-3s {:6.1}  5-6s {:6.1}  bright {:.3}",
            p.name,
            db(rms(&x[..12000])),
            db(peak),
            db(wet1),
            db(wet2),
            db(wet3),
            d / e.max(1e-12)
        );
    }
}

/// Going from each preset to the next while a tone plays: no click (a
/// broadband step shows in the second difference) beyond what the two
/// presets make on their own.
#[test]
fn switching_presets_does_not_click() {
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
        let mut rig = Rig::new(48000.0);
        let x = sine(48000.0, 150.0, 0.25, 48000 * 4);
        let (mut l, mut r) = (x[..96000].to_vec(), x[..96000].to_vec());
        rig.run(&a.1, &mut l, &mut r);
        let (mut l2, mut r2) = (x[96000..].to_vec(), x[96000..].to_vec());
        rig.run(&b.1, &mut l2, &mut r2);
        // Before the switch, and the new setting a little after it (the
        // old echoes played by the new mode are sound, not a click).
        let settled_a = click(&l[96000 - 9600..]).max(click(&r[96000 - 9600..]));
        let settled_b = click(&l2[2400..7200]).max(click(&r2[2400..7200]));
        let mut joined_l = l[96000 - 2..].to_vec();
        joined_l.extend_from_slice(&l2[..1200]);
        let mut joined_r = r[96000 - 2..].to_vec();
        joined_r.extend_from_slice(&r2[..1200]);
        let across = click(&joined_l).max(click(&joined_r));
        let ratio = across / settled_a.max(settled_b).max(0.001 / 1.5);
        worst = worst.max(ratio);
        assert!(ratio < 2.5, "{} to {}: a click {ratio:.2} times", a.0, b.0);
    }
    eprintln!("worst click across a preset change: {worst:.2}");
}

/// Every preset measured: its level on a steady programme against the
/// input, and its echoes after a burst (level early, middle and late,
/// brightness, stereo spread). Levels stay sane and no two presets
/// measure alike.
#[test]
fn presets_are_level_matched_and_distinct() {
    let sr = 48000.0;
    let db = |v: f32| (20.0 * v.max(1e-9).log10()).max(-90.0);
    let pink = |n: usize, seed: u32| {
        let mut g = niruaudio::dsp::Noise::new(seed);
        let mut lp = 0.0f32;
        (0..n)
            .map(|_| {
                lp += 0.1 * (g.next() - lp);
                lp * 2.2
            })
            .collect::<Vec<f32>>()
    };
    let mut feats: Vec<(String, [f32; 6])> = Vec::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        // Level on a steady phrase.
        let x = pink(48000 * 3, 9);
        let mut rig = Rig::new(sr);
        let (l, r) = rig.mono(&p.values, &x);
        let level = db(rms(&l[48000..]).max(rms(&r[48000..]))) - db(rms(&x[48000..]));
        // Echoes of a 250 ms burst.
        let mut x = pink(48000 * 6, 5);
        x[12000..].fill(0.0);
        let mut rig = Rig::new(sr);
        let (l, r) = rig.mono(&p.values, &x);
        let both = |a: usize, b: usize| db(rms(&l[a..b]).max(rms(&r[a..b])));
        let seg = &l[12000..96000];
        let d: f32 = seg.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
        let e: f32 = seg.iter().map(|s| s * s).sum();
        let bright = 10.0 * (d / e.max(1e-12)).max(1e-9).log10();
        let side: Vec<f32> = l[12000..144000]
            .iter()
            .zip(&r[12000..144000])
            .map(|(a, b)| a - b)
            .collect();
        let spread = db(rms(&side)) - both(12000, 144000);
        let f = [
            both(12000, 48000),
            both(96000, 144000),
            0.5 * both(240000, 288000),
            bright,
            0.5 * spread.max(-40.0),
            level,
        ];
        eprintln!(
            "{:22} level {level:+5.1} dB echoes {:6.1} {:6.1} {:6.1} bright {bright:+5.1} side {spread:+6.1}",
            p.name, f[0], f[1], 2.0 * f[2]
        );
        assert!(
            (-4.0..4.0).contains(&level),
            "{}: level {level:+.1} dB",
            p.name
        );
        feats.push((p.name, f));
    }
    for (i, a) in feats.iter().enumerate() {
        for b in &feats[i + 1..] {
            let d =
                a.1.iter()
                    .zip(&b.1)
                    .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
            assert!(d > 1.5, "{} and {} measure alike ({d:.2} dB)", a.0, b.0);
        }
    }
}

#[test]
fn synced_times_are_not_cut_at_slow_tempos() {
    use crate::params::*;
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    // A whole note at 70 BPM is 3.43 s.
    let whole = SYNC_BEATS
        .iter()
        .position(|b| (*b - 4.0).abs() < 1e-9)
        .unwrap();
    v[SYNC] = whole as f32;
    v[MODE] = MODE_TAPE as f32;
    let ms = time_ms(&v, 70.0);
    assert!((ms - 3428.57).abs() < 1.0, "whole note at 70 BPM: {ms}");
    // Reverse reads twice as far back and keeps the 2 s limit.
    v[MODE] = MODE_REVERSE as f32;
    assert_eq!(time_ms(&v, 70.0), MAX_MS);
}

#[test]
fn the_block_size_does_not_change_the_sound() {
    // Wow and drift advance on the sample clock: a render in blocks of 17
    // and one in blocks of 512 must be the same.
    use crate::params::*;
    let sr = 48000.0;
    let v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    let render = |block: usize| {
        let mut e = crate::echo::Echo::new(sr);
        let n = 48000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| ((i as f32 * 0.031).sin() * 0.3) * if i < 12000 { 1.0 } else { 0.0 })
            .collect();
        let mut r = l.clone();
        let mut i = 0;
        while i < n {
            let e2 = (i + block).min(n);
            e.process(&v, 120.0, &mut l[i..e2], &mut r[i..e2]);
            i = e2;
        }
        l
    };
    let a = render(17);
    let b = render(512);
    let diff = a
        .iter()
        .zip(&b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max);
    assert!(diff < 1e-4, "blocks of 17 and 512 differ by {diff}");
}

//! Whole-plugin tests: presets, the editor, latency, long responses and
//! their cost, stability, capture from start to finish.
use super::*;
use niruaudio::dsp::Noise;
use niruaudio::plugin::{new_shared, Transport};
use niruaudio::preset::parse_preset;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// A private data folder for files the tests write (never the real one).
fn test_home() -> PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("niruspace-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::env::set_var("XDG_DATA_HOME", &d);
        d
    })
    .clone()
}

fn ctx(shared: &Shared, sr: f32) -> Context<'_> {
    Context {
        transport: Transport::default(),
        shared,
        sample_rate: sr,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    }
}

/// A plugin at `sr` with `values` applied, its response loaded.
fn plugin_with(sr: f32, values: &[f32], file: Option<&str>) -> (NiruSpace, Arc<Shared>) {
    let shared = new_shared::<NiruSpace>();
    shared.apply(values, "Test", false);
    if let Some(f) = file {
        shared.set_string(0, f);
    }
    let mut p = NiruSpace::new(sr, 512, shared.clone());
    wait_for_ir(&mut p, &shared, sr);
    (p, shared)
}

fn wait_for_ir(p: &mut NiruSpace, shared: &Shared, sr: f32) {
    let t = Instant::now();
    let v = shared.snapshot();
    let c = ctx(shared, sr);
    while (!p.has_ir() || p.link.fresh.is_full()) && t.elapsed() < Duration::from_secs(60) {
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        p.process(&v, &c, &mut l, &mut r);
        std::thread::sleep(Duration::from_millis(2));
    }
    // Let a fade from an earlier response finish.
    for _ in 0..(sr as usize / 64) {
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        p.process(&v, &c, &mut l, &mut r);
    }
    assert!(p.has_ir(), "the response did not load");
}

/// CPU time of this thread in seconds (Linux), for cost tests that must
/// not count time other programs or tests took the core.
fn thread_cpu() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let ns: f64 = s.split_whitespace().next()?.parse().ok()?;
    Some(ns * 1e-9)
}

/// Cost tests run one at a time.
fn cost_lock() -> std::sync::MutexGuard<'static, ()> {
    static L: std::sync::Mutex<()> = std::sync::Mutex::new(());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn write_ir(name: &str, rate: u32, ch: &[Vec<f32>]) -> String {
    let p = test_home().join(name);
    engine::write_wav(&p, rate, ch).unwrap();
    p.to_string_lossy().into_owned()
}

fn run(p: &mut NiruSpace, shared: &Shared, sr: f32, l: &mut [f32], r: &mut [f32], block: usize) {
    let v = shared.snapshot();
    let c = ctx(shared, sr);
    for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        p.process(&v, &c, a, b);
    }
}

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        assert!(names.insert(p.name.clone()), "duplicate {}", p.name);
        assert_ne!(p.category, "User", "{} has a category", p.name);
        assert!(
            text.lines().next().is_some_and(|l| l.starts_with("# ")),
            "{}: the first line says what it is for",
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
    assert_eq!(FACTORY.len(), 16);
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
}

#[test]
fn every_parameter_has_help() {
    for p in PARAMS.iter() {
        assert!(
            !p.help.is_empty() && p.help.chars().count() < 40,
            "{}: {}",
            p.key,
            p.help
        );
    }
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    let mut used = vec![false; PARAMS.len()];
    let bounds = R::new(0.0, 0.0, spec.width, spec.height);
    let mut boxes: Vec<R> = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                let b = R::new(
                    x - size * 0.5 - 8.0,
                    y - size * 0.5 - 17.0,
                    size + 16.0,
                    size + 33.0,
                );
                assert!(bounds.contains(b.x, b.y) && bounds.contains(b.right(), b.bottom()));
                boxes.push(b);
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                assert!(rect.right() <= spec.width && rect.bottom() <= spec.height);
                boxes.push(*rect);
            }
            Widget::Display { rect, .. } | Widget::File { rect, .. } => {
                assert!(rect.right() <= spec.width && rect.bottom() <= spec.height);
                boxes.push(*rect);
            }
            _ => {}
        }
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            assert!(!a.intersects(b), "{a:?} overlaps {b:?}");
        }
    }
    // The capture help fits its screen.
    let cap = spec
        .widgets
        .iter()
        .find_map(|w| match w {
            Widget::Display { rect, id } if *id == display::CAPTURE_VIEW => Some(*rect),
            _ => None,
        })
        .unwrap();
    assert!(cap.h >= 76.0 + 4.0 * 9.0 + 4.0);
}

#[test]
fn latency_reported_equals_measured() {
    // A response that is a single click at 0 plus a quiet tail.
    let sr = 48000.0;
    let mut h = vec![0.0f32; 24000];
    h[0] = 1.0;
    for (k, v) in h.iter_mut().enumerate().skip(1) {
        *v = 0.01 * (-(k as f32) / 3000.0).exp() * if k % 2 == 0 { 1.0 } else { -1.0 };
    }
    let file = write_ir("click.wav", 48000, &[h]);
    let mut v = defaults();
    v[SPACE] = 0.0;
    v[MIX] = 100.0;
    for pre in [0.0f32, 100.0] {
        v[PREDELAY] = pre;
        let (mut p, shared) = plugin_with(sr, &v, Some(&file));
        let n = 20000;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[1000] = 1.0;
        r[1000] = 1.0;
        run(&mut p, &shared, sr, &mut l, &mut r, 128);
        let at = l
            .iter()
            .enumerate()
            .fold(
                (0, 0.0f32),
                |m, (i, x)| if x.abs() > m.1 { (i, x.abs()) } else { m },
            )
            .0;
        let want = 1000 + p.latency() as usize + (pre * 0.001 * sr) as usize;
        assert_eq!(at, want, "pre-delay {pre}");
        assert_eq!(p.latency(), 0);
    }
}

#[test]
fn true_stereo_files_route_each_input() {
    let sr = 48000.0;
    // LL, LR, RL, RR: each a click at a different time.
    let ch: Vec<Vec<f32>> = (0..4)
        .map(|k| {
            let mut c = vec![0.0f32; 4000];
            c[100 + 500 * k] = 1.0;
            c
        })
        .collect();
    let file = write_ir("quad.wav", 48000, &ch);
    let mut v = defaults();
    v[SPACE] = 0.0;
    v[MIX] = 100.0;
    let (mut p, shared) = plugin_with(sr, &v, Some(&file));
    assert_eq!(shared.scope[engine::S_CH].get(), 4.0);
    let mut l = vec![0.0f32; 6000];
    let mut r = vec![0.0f32; 6000];
    l[0] = 1.0; // left input only
    run(&mut p, &shared, sr, &mut l, &mut r, 256);
    let peak_at = |x: &[f32]| {
        x.iter()
            .enumerate()
            .fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            )
            .0
    };
    assert_eq!(peak_at(&l), 100); // L to L
    assert_eq!(peak_at(&r), 600); // L to R
}

#[test]
fn long_response_is_stable_and_affordable() {
    let sr = 48000.0;
    // 20 s of stereo noise decaying slowly: the longest kept.
    let n = (20.0 * sr) as usize;
    let mut g = Noise::new(99);
    let ch: Vec<Vec<f32>> = (0..2)
        .map(|_| {
            (0..n)
                .map(|i| g.next() * (-(i as f32) / (6.0 * sr)).exp())
                .collect()
        })
        .collect();
    let file = write_ir("long.wav", 48000, &ch);
    let mut v = defaults();
    v[SPACE] = 0.0;
    v[MIX] = 50.0;
    let (mut p, shared) = plugin_with(sr, &v, Some(&file));
    assert!(p.ir_len() >= n - 10, "{}", p.ir_len());
    let secs = if cfg!(debug_assertions) { 2.0 } else { 25.0 };
    let len = (secs * sr) as usize;
    let mut l: Vec<f32> = (0..len).map(|_| 0.3 * g.next()).collect();
    let mut r: Vec<f32> = (0..len).map(|_| 0.3 * g.next()).collect();
    let _one = cost_lock();
    let t = Instant::now();
    let c0 = thread_cpu();
    run(&mut p, &shared, sr, &mut l, &mut r, 256);
    let wall = t.elapsed().as_secs_f64();
    let cost = match (c0, thread_cpu()) {
        (Some(a), Some(b)) => b - a,
        _ => wall,
    } / secs as f64;
    let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
    eprintln!(
        "20 s stereo response: {:.2} % of a core, peak {peak:.2}",
        cost * 100.0
    );
    assert!(l.iter().chain(&r).all(|x| x.is_finite()));
    assert!(peak < 4.0, "{peak}");
    if !cfg!(debug_assertions) {
        assert!(cost < 0.10, "{:.2} %", cost * 100.0);
    }
}

/// The house cost test: a 6 s stereo response at 48 kHz.
#[test]
fn cost_is_low() {
    let sr = 48000.0;
    let n = (6.0 * sr) as usize;
    let mut g = Noise::new(5);
    let ch: Vec<Vec<f32>> = (0..2)
        .map(|_| {
            (0..n)
                .map(|i| g.next() * (-(i as f32) / (1.2 * sr)).exp())
                .collect()
        })
        .collect();
    let file = write_ir("six.wav", 48000, &ch);
    let mut v = defaults();
    v[SPACE] = 0.0;
    v[HIGH_CUT] = 6000.0;
    v[DUCKING] = 30.0;
    v[PREDELAY] = 40.0;
    let (mut p, shared) = plugin_with(sr, &v, Some(&file));
    let secs = if cfg!(debug_assertions) { 1.0 } else { 20.0 };
    let len = (secs * sr) as usize;
    let l: Vec<f32> = (0..len).map(|_| 0.3 * g.next()).collect();
    let r = l.clone();
    let values = shared.snapshot();
    let c = ctx(&shared, sr);
    let src = (l.clone(), r.clone());
    let _one = cost_lock();
    // Three passes over the same audio from the same start: the cost is
    // the first pass's CPU time, a block's time the least of its three
    // (a block another program interrupted once is not the plugin's).
    let mut times = vec![Duration::MAX; len.div_ceil(128)];
    let mut cost = 0.0;
    for pass in 0..3 {
        p.reset();
        let (mut l, mut r) = src.clone();
        let c0 = thread_cpu();
        let t = Instant::now();
        for (k, (a, b)) in l.chunks_mut(128).zip(r.chunks_mut(128)).enumerate() {
            let s = Instant::now();
            p.process(&values, &c, a, b);
            times[k] = times[k].min(s.elapsed());
        }
        let wall = t.elapsed().as_secs_f64();
        if pass == 0 {
            let cpu = match (c0, thread_cpu()) {
                (Some(a), Some(b)) => b - a,
                _ => wall,
            };
            cost = cpu / secs as f64;
        }
    }
    let worst = times.iter().max().copied().unwrap_or_default();
    let mean = times.iter().sum::<Duration>() / times.len() as u32;
    eprintln!(
        "6 s stereo response: {:.2} % of a core; 128-sample blocks: mean {:.1} us, slowest {:.0} us (budget 2667 us)",
        cost * 100.0,
        mean.as_secs_f64() * 1e6,
        worst.as_secs_f64() * 1e6
    );
    drop((l, r));
    if !cfg!(debug_assertions) {
        assert!(cost < 0.04, "{:.2} %", cost * 100.0);
        assert!(worst < Duration::from_micros(1000), "{worst:?}");
    }
}

#[test]
fn silence_gives_silence_and_extremes_stay_sane() {
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        for space in 1..SPACES.len() {
            let mut v = defaults();
            v[SPACE] = space as f32;
            v[DECAY] = 400.0;
            v[WIDTH] = 200.0;
            v[MIX] = 100.0;
            v[OUTPUT] = 12.0;
            v[LOW_CUT] = 1000.0;
            v[HIGH_CUT] = 1000.0;
            v[DUCKING] = 100.0;
            v[REVERSE] = (space % 2) as f32;
            v[TRIM] = if space == 3 { 500.0 } else { 0.0 };
            if sr > 50000.0 && space != 4 {
                continue; // high rates: one space is enough (debug builds)
            }
            let (mut p, shared) = plugin_with(sr, &v, None);
            let n = (sr * 0.5) as usize;
            let mut g = Noise::new(3);
            let mut l: Vec<f32> = (0..n).map(|_| g.next()).collect();
            let mut r: Vec<f32> = (0..n).map(|_| g.next()).collect();
            run(&mut p, &shared, sr, &mut l, &mut r, 333);
            let peak = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{sr} {space}");
            assert!(peak < 30.0, "{sr} {space}: {peak}");
            // Then silence: the tail dies away and stays exactly silent.
            let tail = p.tail_samples() as usize + (sr * 0.5) as usize;
            let mut l = vec![0.0f32; tail];
            let mut r = vec![0.0f32; tail];
            run(&mut p, &shared, sr, &mut l, &mut r, 512);
            let last = &l[tail - 4096..];
            assert!(last.iter().all(|x| x.abs() < 1e-6), "{sr} {space}");
        }
    }
    // A fresh instance with silence in gives silence out.
    let (mut p, shared) = plugin_with(48000.0, &defaults(), None);
    let mut l = vec![0.0f32; 48000];
    let mut r = vec![0.0f32; 48000];
    run(&mut p, &shared, 48000.0, &mut l, &mut r, 128);
    assert!(l.iter().chain(&r).all(|x| *x == 0.0));
}

#[test]
fn wet_controls_do_what_they_say() {
    let sr = 48000.0;
    let mut v = defaults();
    v[MIX] = 100.0;
    let wet = |v: &[f32]| {
        let (mut p, shared) = plugin_with(sr, v, None);
        let n = 48000;
        let mut g = Noise::new(8);
        let mut l: Vec<f32> = (0..n).map(|_| 0.3 * g.next()).collect();
        let mut r = l.clone();
        run(&mut p, &shared, sr, &mut l, &mut r, 256);
        (l, r)
    };
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let bright = |x: &[f32]| {
        let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
        rms(&d) / rms(x)
    };
    let (l0, r0) = wet(&v);
    // Width 0: mono.
    let mut m = v.clone();
    m[WIDTH] = 0.0;
    let (l1, r1) = wet(&m);
    assert!(l1.iter().zip(&r1).all(|(a, b)| (a - b).abs() < 1e-5));
    let side0: f32 = rms(&l0.iter().zip(&r0).map(|(a, b)| a - b).collect::<Vec<_>>());
    assert!(side0 > 0.05 * rms(&l0), "a stereo space has width");
    // High cut darkens, low cut thins.
    let mut d = v.clone();
    d[HIGH_CUT] = 1500.0;
    let (l2, _) = wet(&d);
    assert!(bright(&l2[24000..]) < 0.6 * bright(&l0[24000..]));
    // Swap exchanges the sides.
    let mut s = v.clone();
    s[SWAP] = 1.0;
    let (l3, r3) = wet(&s);
    assert!(l3.iter().zip(&r0).all(|(a, b)| (a - b).abs() < 1e-4));
    assert!(r3.iter().zip(&l0).all(|(a, b)| (a - b).abs() < 1e-4));
    // Ducking lowers the reverb while the input plays.
    let mut k = v.clone();
    k[DUCKING] = 100.0;
    let (l4, _) = wet(&k);
    let drop = 20.0 * (rms(&l4[24000..]) / rms(&l0[24000..])).log10();
    eprintln!("ducking: {drop:.1} dB");
    assert!(drop < -10.0, "{drop}");
}

#[test]
fn presets_are_level_matched_and_distinct() {
    let sr = 48000.0;
    let mut feats: Vec<(String, f32, f32, f32)> = Vec::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let (mut pl, shared) = plugin_with(sr, &p.values, None);
        let n = (sr * 3.0) as usize;
        let mut g = Noise::new(17);
        let mut lp = 0.0f32;
        let src: Vec<f32> = (0..n)
            .map(|_| {
                lp += 0.08 * (g.next() - lp);
                lp * 1.2
            })
            .collect();
        let (mut l, mut r) = (src.clone(), src.clone());
        run(&mut pl, &shared, sr, &mut l, &mut r, 512);
        let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        let level = 20.0 * (rms(&l[n / 2..]) / rms(&src[n / 2..])).log10();
        let rt = shared.scope[engine::S_RT].get();
        let len = shared.scope[engine::S_LEN].get();
        let edc: Vec<f32> = (0..engine::BINS)
            .map(|k| shared.scope[engine::S_EDC + k].get())
            .collect();
        // Shape of the decay: where it crosses -20 dB, as a share of the length.
        let cross = edc.iter().position(|d| *d < -20.0).unwrap_or(engine::BINS) as f32
            / engine::BINS as f32;
        eprintln!(
            "{:16} level {level:+5.1} dB  RT60 {rt:5.2} s  length {len:5.2} s  -20 dB at {cross:.2}",
            p.name
        );
        assert!((-9.0..4.0).contains(&level), "{}: level {level}", p.name);
        feats.push((p.name, rt, len, cross));
    }
    for (i, a) in feats.iter().enumerate() {
        for b in &feats[i + 1..] {
            let d = (a.1 - b.1).abs() + (a.2 - b.2).abs() + (a.3 - b.3).abs();
            assert!(d > 0.1, "{} and {} are alike", a.0, b.0);
        }
    }
}

#[test]
fn picking_a_file_switches_to_it() {
    let sr = 48000.0;
    let mut h = vec![0.0f32; 1000];
    h[0] = 1.0;
    let file = write_ir("pick.wav", 48000, &[h]);
    let (mut p, shared) = plugin_with(sr, &defaults(), None);
    assert_eq!(shared.get(SPACE), 1.0);
    // Opened with the project: the saved Space stays.
    std::thread::sleep(Duration::from_millis(1600));
    shared.set_string(0, &file);
    let t = Instant::now();
    while shared.get(SPACE) != 0.0 && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(shared.get(SPACE), 0.0, "a picked file is heard");
    wait_for_ir(&mut p, &shared, sr);
    assert_eq!(p.ir_len(), 1);
}

/// A capture from start to finish: the plugin plays the sweep into a
/// simulated room (two echoes after a delay), records it, the loader turns
/// it into a response file in the library and loads it.
#[test]
fn capture_records_a_room_and_loads_it() {
    let home = test_home();
    let sr = 48000.0;
    let (mut p, shared) = plugin_with(sr, &defaults(), None);
    shared.data_set(engine::D_SWEEP, 2);
    shared.data_set(engine::D_TAIL, 2);
    shared.data_set(engine::D_LEVEL, 12);
    let sc = &shared.scope;
    display::act(display::Act::Arm, &shared);
    assert_eq!(sc[engine::S_CAP].get(), engine::CAP_WARN);
    display::act(display::Act::Start, &shared);
    // The room: the speaker reaches the mic after 300 samples, a wall
    // answers 700 samples later at half the level.
    let taps = [(300usize, 0.4f32), (1000, 0.2)];
    let block = 256;
    let mut out_hist: Vec<f32> = Vec::new();
    let mut noise = Noise::new(4);
    let v = shared.snapshot();
    let c = ctx(&shared, sr);
    let t = Instant::now();
    let mut started = false;
    loop {
        let at = out_hist.len();
        let mut l: Vec<f32> = (0..block)
            .map(|i| {
                let mut x = 1e-5 * noise.next();
                for (d, g) in taps {
                    if at + i >= d {
                        x += g * out_hist[at + i - d];
                    }
                }
                x
            })
            .collect();
        let mut r = l.clone();
        p.process(&v, &c, &mut l, &mut r);
        out_hist.extend_from_slice(&l);
        let state = sc[engine::S_CAP].get();
        started |= state == engine::CAP_SWEEP;
        if state == engine::CAP_DONE || state == engine::CAP_FAILED {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(120), "stuck in {state}");
        if !started {
            std::thread::sleep(Duration::from_micros(200));
        }
    }
    assert!(started);
    assert_eq!(sc[engine::S_CAP].get(), engine::CAP_DONE);
    let path = shared.string(0);
    assert!(path.starts_with(home.to_string_lossy().as_ref()), "{path}");
    assert_eq!(shared.get(SPACE), 0.0);
    let w = wav::parse(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(w.channels.len(), 1, "a mono mic gives a mono response");
    let h = &w.channels[0];
    let peak_at =
        h.iter().enumerate().fold(
            (0, 0.0f32),
            |m, (i, x)| if x.abs() > m.1 { (i, x.abs()) } else { m },
        );
    // The cut starts 2 ms (96 samples) before the direct sound.
    assert_eq!(peak_at.0, 96, "direct sound at {}", peak_at.0);
    assert!((peak_at.1 - 0.891).abs() < 0.01);
    let echo = h[96 + 700].abs() / peak_at.1;
    assert!((echo - 0.5).abs() < 0.05, "echo {echo}");
    // And it plays.
    wait_for_ir(&mut p, &shared, sr);
    assert!(p.ir_len() > 700);
}

#[test]
fn a_recorded_sweep_wav_becomes_a_response() {
    let home = test_home();
    let sr = 44100.0;
    // Recorded with another program: some silence, then the sweep through
    // a room with one echo, at 44.1 kHz.
    let secs = 4.0;
    let sw = sweep::sweep(sr, secs);
    let lead = 5000;
    let mut rec = vec![0.0f32; lead + sw.len() + 44100];
    for (i, s) in sw.iter().enumerate() {
        rec[lead + i] += 0.3 * s;
        rec[lead + i + 441] += 0.1 * s;
    }
    let file = home.join("space-recordings").join("Stairwell take 1.wav");
    engine::write_wav(&file, 44100, &[rec]).unwrap();
    let shared = new_shared::<NiruSpace>();
    shared.data_set(engine::D_SWEEP, 4);
    let link = Arc::new(Link::default());
    let mut tick = engine::test_worker(shared.clone(), 48000.0, link.clone());
    shared.set_string(1, &file.to_string_lossy());
    tick();
    assert_eq!(shared.scope[engine::S_CAP].get(), engine::CAP_DONE);
    assert_eq!(shared.string(1), "", "the recording slot is emptied");
    let path = shared.string(0);
    assert!(path.ends_with("Stairwell take 1 IR.wav"), "{path}");
    let w = wav::parse(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(w.sample_rate, 44100);
    let h = &w.channels[0];
    let start = (0.002 * sr) as usize;
    let echo = h[start + 441].abs() / h[start].abs();
    assert!((echo - 1.0 / 3.0).abs() < 0.03, "{echo}");
    // The loader then plays it (resampled to 48 kHz).
    tick();
    let e = link.fresh.take(true).expect("a convolver");
    assert!(e.conv.len() > 400);
}

#[test]
fn wav_files_round_trip() {
    let mut g = Noise::new(1);
    let ch: Vec<Vec<f32>> = (0..2)
        .map(|_| (0..1000).map(|_| g.next()).collect())
        .collect();
    let p = test_home().join("round.wav");
    engine::write_wav(&p, 96000, &ch).unwrap();
    let w = wav::parse(&std::fs::read(&p).unwrap()).unwrap();
    assert_eq!(w.sample_rate, 96000);
    assert_eq!(w.channels, ch);
    // Read back at another rate: resampled, same length in time.
    let (ir, rate) = engine::read_wav(&p, 48000.0).unwrap();
    assert_eq!(rate, 96000);
    assert!((ir.len() as i64 - 500).abs() <= 1, "{}", ir.len());
}

#[test]
fn the_display_follows_state() {
    let shared = new_shared::<NiruSpace>();
    let a = display::look(display::IR_VIEW, &shared);
    shared.set(PREDELAY, 120.0);
    assert_ne!(a, display::look(display::IR_VIEW, &shared));
    let b = display::look(display::CAPTURE_VIEW, &shared);
    engine::cycle(&shared, engine::D_SWEEP, &engine::SWEEP_CHOICES);
    assert_ne!(b, display::look(display::CAPTURE_VIEW, &shared));
    assert_eq!(engine::sweep_seconds(&shared), engine::SWEEP_CHOICES[1]);
    // Every state has its buttons inside the screen.
    for st in 0..8 {
        for (r, label, _) in display::buttons(300.0, st as f32, &shared) {
            assert!(r.right() <= 300.0 && r.bottom() <= 124.0, "{st} {label}");
        }
    }
    let s = engine::stamp();
    assert_eq!(s.len(), 19, "{s}");
}

#[test]
fn mono_spread_widens_a_mono_file() {
    let sr = 48000.0;
    // A mono noise IR, 1.5 s.
    let mut g = Noise::new(31);
    let h: Vec<f32> = (0..72000)
        .map(|k| 0.2 * g.next() * (-(k as f32) / 9000.0).exp())
        .collect();
    let file = write_ir("mono-room.wav", 48000, &[h]);
    let mut v = defaults();
    v[SPACE] = 0.0;
    v[MIX] = 100.0;
    let side_share = |v: &[f32]| {
        let (mut p, shared) = plugin_with(sr, v, Some(&file));
        let n = 48000;
        let mut g = Noise::new(8);
        let mut l: Vec<f32> = (0..n).map(|_| 0.3 * g.next()).collect();
        let mut r = l.clone();
        run(&mut p, &shared, sr, &mut l, &mut r, 256);
        let e = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
        let mid: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
        (e(&side) / e(&mid), shared.scope[engine::S_CH].get())
    };
    // Off (as before 0.6): a mono reverb.
    let (s0, ch0) = side_share(&v);
    assert!(s0 < 1e-6, "{s0}");
    assert_eq!(ch0, 1.0);
    // Full spread: side about as strong as mid (bass stays in the middle).
    v[SPREAD] = 100.0;
    let (s1, ch1) = side_share(&v);
    eprintln!("mono spread: side/mid energy {s1:.2}");
    assert!(s1 > 0.5 && s1 < 1.2, "{s1}");
    assert_eq!(ch1, 3.0);
    // Width now works on it: 200 % widens further.
    v[WIDTH] = 200.0;
    let (s2, _) = side_share(&v);
    assert!(s2 > 2.5 * s1, "{s1} {s2}");
}

#[test]
fn a_rebuilt_response_leaves_no_hole_in_the_tail() {
    // The audit found that changing Decay (any rebuild) started the new
    // response with an empty history while the old one heard silence:
    // the tail fell away and built up again.
    let sr = 48000.0;
    let mut v = defaults();
    v[MIX] = 100.0;
    v[DECAY] = PARAMS[DECAY].max;
    let (mut p, shared) = plugin_with(sr, &v, None);
    let mut seed = 1u32;
    let mut noise = |n: usize| -> Vec<f32> {
        (0..n)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                0.2 * ((seed as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect()
    };
    let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
    let block = 512;
    let mut steady = Vec::new();
    for _ in 0..(3.0 * sr) as usize / block {
        let mut l = noise(block);
        let mut r = l.clone();
        run(&mut p, &shared, sr, &mut l, &mut r, block);
        steady.extend_from_slice(&l);
    }
    let level = rms(&steady[steady.len() - 24000..]);
    shared.set(DECAY, PARAMS[DECAY].max * 0.8);
    let mut after = Vec::new();
    let mut swapped = false;
    let t = Instant::now();
    while after.len() < (4.0 * sr) as usize {
        let mut l = noise(block);
        let mut r = l.clone();
        run(&mut p, &shared, sr, &mut l, &mut r, block);
        swapped |= p.old.is_some();
        after.extend_from_slice(&l);
        if after.len() < (1.0 * sr) as usize {
            // Give the loader time to rebuild while the music plays.
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(t.elapsed() < Duration::from_secs(60));
    }
    let worst = after.chunks(2400).map(rms).fold(f32::MAX, f32::min);
    let dip = 20.0 * (worst / level).log10();
    assert!(swapped, "no rebuild happened");
    assert!(dip > -2.5, "the tail fell by {dip:.1} dB");
}

/// 1.6.2: an offline render that starts right after the plugin is made
/// (a project just opened) is the same every time: it waits for the
/// response instead of playing dry for however many blocks the loader
/// took (ENSAMVERK rendered to a slightly different file each run).
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let sr = 48_000.0;
    let render = |pause_ms: u64| {
        let shared = new_shared::<NiruSpace>();
        shared.apply(&defaults(), "Test", false);
        let mut p = NiruSpace::new(sr, 512, shared.clone());
        let v = shared.snapshot();
        let mut c = ctx(&shared, sr);
        c.transport.offline = true;
        let mut out = Vec::new();
        let mut noise = Noise::new(7);
        for _ in 0..40 {
            let mut l: Vec<f32> = (0..256).map(|_| noise.next() * 0.3).collect();
            let mut r = l.clone();
            p.process(&v, &c, &mut l, &mut r);
            out.extend_from_slice(&l);
            out.extend_from_slice(&r);
            // However slow or fast the host is, the loader's timing must
            // not show in the result.
            std::thread::sleep(Duration::from_millis(pause_ms));
        }
        out
    };
    let a = render(0);
    for pause in [0, 3, 0] {
        let b = render(pause);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ"
        );
    }
    // And the response is in from the first block: the tail is wet.
    assert!(a.iter().any(|x| *x != 0.0));
}

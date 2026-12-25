//! The plugin as a whole: loading through the loader thread and the text
//! slots, latency, modes, levels, presets, the editor and the cost.
use super::*;
use crate::nam::tests as nt;
use niruaudio::plugin::{new_shared, Transport};
use niruaudio::preset::parse_preset;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nirunam-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Rig {
    p: NiruNam,
    shared: Arc<Shared>,
    sr: f32,
}

impl Rig {
    fn new(sr: f32) -> Rig {
        let shared = new_shared::<NiruNam>();
        let p = NiruNam::new(sr, 1024, shared.clone());
        Rig { p, shared, sr }
    }

    fn set(&self, i: usize, v: f32) {
        self.shared.set(i, v);
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        let ctx = Context {
            transport: Transport::default(),
            shared: &self.shared,
            sample_rate: self.sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let values = self.shared.snapshot();
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            self.p.process(&values, &ctx, a, b);
        }
    }

    /// Set a text slot and play silence until the loader delivered.
    fn load(&mut self, slot: usize, path: &str) {
        self.shared.set_string(slot, path);
        let start = Instant::now();
        let mut l = vec![0.0; 256];
        let mut r = vec![0.0; 256];
        loop {
            self.run(&mut l, &mut r);
            let done = if slot == 0 {
                self.p.has_model() && !self.p.amp_box.pending()
            } else {
                self.p.has_ir() && !self.p.cab_box.pending()
            };
            if done {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "loading timed out"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        // Let the fade back in finish.
        for _ in 0..20 {
            self.run(&mut l, &mut r);
        }
    }

    fn status(&self) -> String {
        self.shared.status.lock().unwrap().clone()
    }
}

fn write_model(dir: &std::path::Path, name: &str, arch: &str, cfg: &str, seed: u64) -> String {
    let n = nt::count_for(arch, cfg);
    let p = dir.join(name);
    std::fs::write(&p, nt::nam_text(arch, cfg, n, seed, "")).unwrap();
    p.to_string_lossy().into_owned()
}

/// A Linear model that passes its input through (y = x).
fn identity_model(dir: &std::path::Path, rate: u32) -> String {
    let p = dir.join("identity.nam");
    std::fs::write(
        &p,
        format!(
            r#"{{"version": "0.5.4", "architecture": "Linear", "config": {{"receptive_field": 1, "bias": false}},
                "weights": [1.0], "sample_rate": {rate}, "metadata": {{"loudness": -21.5}}}}"#
        ),
    )
    .unwrap();
    p.to_string_lossy().into_owned()
}

fn write_ir(dir: &std::path::Path, rate: u32, len: usize, stereo: bool) -> String {
    let mut rng = nt::Rng::new(9);
    let l: Vec<f32> = (0..len)
        .map(|k| rng.uniform() as f32 * 0.5 * (-(k as f32) / (len as f32 * 0.2)).exp())
        .collect();
    let mut ch = vec![l.clone()];
    if stereo {
        ch.push(l.iter().map(|v| -v).collect());
    }
    let p = dir.join("cab.wav");
    std::fs::write(&p, wav::write(rate, 24, false, &ch)).unwrap();
    p.to_string_lossy().into_owned()
}

fn sine(sr: f32, f: f32, db: f32, n: usize) -> Vec<f32> {
    let a = db_to_gain(db);
    (0..n)
        .map(|i| a * (std::f32::consts::TAU * f * i as f32 / sr).sin())
        .collect()
}

/// What the plugin's DC blocker does to a signal (models may put out an
/// offset, so it is always there after the amp).
fn dc(sr: f32, x: &[f32]) -> Vec<f32> {
    let mut d = tone::DcBlock::new(sr);
    let mut y = x.to_vec();
    d.run(&mut y);
    y
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn loads_models_and_irs_through_the_string_slots() {
    let dir = tmp("load");
    let mut rig = Rig::new(48000.0);
    let model = write_model(&dir, "Amp.nam", "WaveNet", &nt::nano_config(), 4);
    rig.load(0, &model);
    assert_eq!(rig.status(), "WaveNet Nano 48 kHz loaded");
    assert_eq!(rig.shared.scope[engine::S_MODEL].get(), 1.0);
    assert_eq!(rig.shared.scope[engine::S_ARCH].get(), 1.0);
    assert_eq!(rig.shared.scope[engine::S_LOUD].get(), -21.5);
    let ir = write_ir(&dir, 44100, 4410, true);
    rig.load(1, &ir);
    assert!(
        rig.status().starts_with("Cab IR loaded"),
        "{}",
        rig.status()
    );
    assert_eq!(rig.shared.scope[engine::S_IR_CH].get(), 2.0);
    assert!((rig.shared.scope[engine::S_IR_LEN].get() - 0.1).abs() < 0.01);
    // A broken file: refused with a short status, the old model is removed.
    let bad = dir.join("Broken.nam");
    std::fs::write(&bad, "{\"version\": \"0.5.4\"").unwrap();
    rig.shared.set_string(0, &bad.to_string_lossy());
    let start = Instant::now();
    while rig.shared.scope[engine::S_MODEL].get() != 2.0 {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        rig.status().starts_with("not a model file"),
        "{}",
        rig.status()
    );
    let mut l = vec![0.0; 2048];
    let mut r = vec![0.0; 2048];
    rig.run(&mut l, &mut r);
    rig.run(&mut l, &mut r);
    assert!(!rig.p.has_model());
    // Missing files.
    rig.shared.set_string(1, "/no/such/cab.wav");
    let start = Instant::now();
    while rig.shared.scope[engine::S_IR].get() != 2.0 {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rig.status(), "cannot read IR");
    // Saved state carries the files.
    rig.shared.set_string(0, &model);
    let state = niruaudio::plugin::save_state::<NiruNam>(&rig.shared);
    assert!(state.contains("Amp.nam"), "{state}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn reported_latency_is_the_real_delay() {
    let dir = tmp("latency");
    // A model at another rate than 48 kHz is padded to the same delay,
    // unless it needs more (then the display says how much more).
    for (host, model_rate) in [
        (44100.0f32, 48000u32),
        (96000.0, 48000),
        (48000.0, 48000),
        (44100.0, 44100),
        (96000.0, 96000),
        (88200.0, 44100),
    ] {
        let mut rig = Rig::new(host);
        rig.set(params::NORMALIZE, 0.0);
        rig.set(params::CAB, 0.0);
        let want = resample::pair_latency(host as u32, engine::NOMINAL_RATE);
        assert_eq!(rig.p.latency() as usize, want);
        rig.load(0, &identity_model(&dir, model_rate));
        let n = host as usize;
        let x = sine(host, 440.0, -12.0, n);
        let xd = dc(host, &x);
        let (mut l, mut r) = (x.clone(), x.clone());
        rig.run(&mut l, &mut r);
        let natural = resample::pair_latency(host as u32, model_rate);
        let extra = natural.saturating_sub(want);
        assert_eq!(rig.shared.scope[engine::S_EXTRA].get() as usize, extra);
        let lat = rig.p.latency() as usize + extra;
        let err = (lat + 2000..n).fold(0.0f32, |m, k| m.max((l[k] - xd[k - lat]).abs()));
        eprintln!("host {host}, model {model_rate}: latency {lat}, error {err:.1e}");
        assert!(err < 2e-3, "{host} {model_rate}: {err}");
        // The dry path is delayed the same: half mix is the same signal.
        rig.set(params::MIX, 50.0);
        let (mut l, mut r) = (x.clone(), x.clone());
        rig.run(&mut l, &mut r);
        let half: Vec<f32> = x.iter().zip(&xd).map(|(a, b)| 0.5 * (a + b)).collect();
        let err = (lat + 2000..n).fold(0.0f32, |m, k| m.max((l[k] - half[k - lat]).abs()));
        assert!(err < 2e-3, "mix {host}: {err}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn normalize_gate_mix_and_modes_do_what_they_say() {
    let dir = tmp("modes");
    let sr = 48000.0;
    let mut rig = Rig::new(sr);
    rig.set(params::CAB, 0.0);
    rig.load(0, &identity_model(&dir, 48000));
    let n = 24000;
    let x = sine(sr, 220.0, -18.0, n);
    let level = |rig: &mut Rig, x: &[f32]| {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        rig.run(&mut l, &mut r);
        rig.run(&mut l.clone(), &mut r.clone());
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        rig.run(&mut l, &mut r);
        (rms(&l[n / 2..]), rms(&r[n / 2..]))
    };
    // Loudness -21.5 dB -> +3.5 dB to reach -18 dB.
    let on = level(&mut rig, &x).0;
    rig.set(params::NORMALIZE, 0.0);
    let off = level(&mut rig, &x).0;
    let db = 20.0 * (on / off).log10();
    assert!((db - 3.5).abs() < 0.05, "normalize {db}");
    // Output and input gain.
    rig.set(params::OUTPUT, -6.0);
    let out6 = level(&mut rig, &x).0;
    assert!((20.0 * (out6 / off).log10() + 6.0).abs() < 0.05);
    rig.set(params::OUTPUT, 0.0);
    // The gate: quiet noise is cut, playing passes.
    rig.set(params::GATE, -50.0);
    let quiet = sine(sr, 220.0, -70.0, n);
    let q = level(&mut rig, &quiet).0;
    assert!(q < 1e-5, "gate leaves {q}");
    let loud = level(&mut rig, &x).0;
    assert!((loud / off - 1.0).abs() < 0.01);
    rig.set(params::GATE, params::GATE_OFF);
    // Mono sums once and plays both sides the same; stereo keeps them apart.
    let y = sine(sr, 330.0, -18.0, n);
    let run_lr = |rig: &mut Rig| {
        let (mut l, mut r) = (x.clone(), y.clone());
        rig.run(&mut l, &mut r);
        (l, r)
    };
    rig.set(params::MODE, 0.0);
    run_lr(&mut rig);
    let (l, r) = run_lr(&mut rig);
    assert_eq!(l, r);
    rig.set(params::MODE, 1.0);
    run_lr(&mut rig);
    let (l, r) = run_lr(&mut rig);
    let (xd, yd) = (dc(sr, &x), dc(sr, &y));
    // (After the DC blocker forgot the last call's start.)
    let err_l = (12000..n).fold(0.0f32, |m, k| m.max((l[k] - xd[k]).abs()));
    let err_r = (12000..n).fold(0.0f32, |m, k| m.max((r[k] - yd[k]).abs()));
    assert!(err_l < 1e-3 && err_r < 1e-3, "{err_l} {err_r}");
    // Tight and high cut take away lows and highs.
    rig.set(params::MODE, 0.0);
    rig.set(params::TIGHT, 300.0);
    let low = sine(sr, 60.0, -18.0, n);
    let lo = level(&mut rig, &low).0 / rms(&low);
    assert!(lo < 0.1, "tight {lo}");
    rig.set(params::TIGHT, params::TIGHT_OFF);
    rig.set(params::HICUT, 2000.0);
    let high = sine(sr, 9000.0, -18.0, n);
    let hi = level(&mut rig, &high).0 / rms(&high);
    assert!(hi < 0.1, "high cut {hi}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_cabinet_convolves_and_switches() {
    let dir = tmp("cab");
    let sr = 48000.0;
    let mut rig = Rig::new(sr);
    rig.set(params::NORMALIZE, 0.0);
    rig.load(1, &write_ir(&dir, 48000, 2000, false));
    // No model: the input passes, then the cabinet.
    let mut imp = vec![0.0f32; 4096];
    imp[0] = 0.5;
    let (mut l, mut r) = (imp.clone(), imp.clone());
    rig.run(&mut l, &mut r);
    let ir = engine::load_ir(&rig.shared.string(1), sr).unwrap().1;
    let want = dc(sr, &imp);
    let err = (0..2000).fold(0.0f32, |m, k| {
        let y: f32 = (0..=k).map(|j| ir.left[j] * want[k - j]).sum();
        m.max((l[k] - y).abs())
    });
    assert!(err < 1e-4, "{err}");
    rig.set(params::CAB, 0.0);
    let silence = vec![0.0; 8192];
    let (mut a, mut b) = (silence.clone(), silence.clone());
    rig.run(&mut a, &mut b);
    let (mut l, mut r) = (imp.clone(), imp.clone());
    rig.run(&mut l, &mut r);
    let want = dc(sr, &imp);
    assert!(
        (l[0] - want[0]).abs() < 1e-3 && (l[10] - want[10]).abs() < 1e-3,
        "cab off passes"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn silence_stays_silent_and_extremes_stay_finite() {
    let dir = tmp("extremes");
    let model = write_model(&dir, "Std.nam", "WaveNet", &nt::standard_config(), 2);
    let lstm = write_model(
        &dir,
        "Lstm.nam",
        "LSTM",
        r#"{"input_size": 1, "hidden_size": 8, "num_layers": 2}"#,
        3,
    );
    let ir = write_ir(&dir, 96000, 9600, true);
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        for m in [&model, &lstm] {
            let mut rig = Rig::new(sr);
            rig.load(0, m);
            rig.load(1, &ir);
            // Silence in: after the DC blocker settles, silence out.
            let mut l = vec![0.0; sr as usize];
            let mut r = l.clone();
            rig.run(&mut l, &mut r);
            let mut l = vec![0.0; sr as usize];
            let mut r = l.clone();
            rig.run(&mut l, &mut r);
            let tail = l[l.len() - 4096..]
                .iter()
                .fold(0.0f32, |a, v| a.max(v.abs()));
            assert!(tail < 1e-5, "{sr}: silence gives {tail}");
            // Everything at the extremes.
            for (i, v) in [
                (params::INPUT, 24.0),
                (params::BASS, 12.0),
                (params::MID, -12.0),
                (params::TREBLE, 12.0),
                (params::PRESENCE, 12.0),
                (params::TIGHT, 400.0),
                (params::HICUT, 2000.0),
                (params::OUTPUT, 24.0),
                (params::MODE, 1.0),
                (params::GATE, -20.0),
            ] {
                rig.set(i, v);
            }
            let mut noise = niruaudio::dsp::Noise::new(5);
            let mut l: Vec<f32> = (0..sr as usize).map(|_| noise.next()).collect();
            let mut r: Vec<f32> = l.iter().map(|v| -v).collect();
            rig.run(&mut l, &mut r);
            assert!(
                l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 1e4),
                "{sr}"
            );
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn factory_presets_are_complete_and_unique() {
    let mut names = std::collections::HashSet::new();
    assert_eq!(FACTORY.len(), 15);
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
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    let mut used = vec![false; PARAMS.len()];
    let mut files = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                assert!(x - size / 2.0 >= 0.0 && x + size / 2.0 <= spec.width);
                assert!(y + size / 2.0 + 20.0 <= spec.height);
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                assert!(rect.right() <= spec.width && rect.bottom() <= spec.height);
            }
            Widget::File {
                slot,
                exts,
                library,
                ..
            } => files.push((*slot, exts.to_vec(), *library)),
            _ => {}
        }
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    assert_eq!(files, vec![(0, vec!["nam"], "nam"), (1, vec!["wav"], "ir")]);
    assert_eq!(STRINGS.len(), 2);
    assert!(!NiruNam::lv2());
}

/// The whole plugin with a standard WaveNet and a 200 ms cabinet.
/// This thread's CPU time in seconds (`/proc/thread-self/schedstat`).
fn thread_cpu() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let ns: u64 = s.split_whitespace().next()?.parse().ok()?;
    Some(ns as f64 * 1e-9)
}

#[test]
fn cost() {
    let dir = tmp("cost");
    let model = write_model(&dir, "Std.nam", "WaveNet", &nt::standard_config(), 2);
    let ir = write_ir(&dir, 48000, 9600, false);
    for (sr, mode) in [(48000.0f32, 0.0), (48000.0, 1.0), (44100.0, 0.0)] {
        let mut rig = Rig::new(sr);
        rig.load(0, &model);
        rig.load(1, &ir);
        rig.set(params::MODE, mode);
        rig.set(params::BASS, 3.0);
        let secs = 4.0;
        let n = (sr * secs) as usize;
        let x = sine(sr, 110.0, -12.0, n);
        // Thread CPU time (other work on the machine does not count), wall
        // time where it cannot be read; the best of three rounds, since a
        // busy machine (shared cores, lower clocks) only slows a round.
        let mut used = f64::MAX;
        for _ in 0..3 {
            let (mut l, mut r) = (x.clone(), x.clone());
            let (t, c0) = (Instant::now(), thread_cpu());
            rig.run(&mut l, &mut r);
            used = used.min(match (c0, thread_cpu()) {
                (Some(a), Some(b)) if b > a => b - a,
                _ => t.elapsed().as_secs_f64(),
            });
        }
        let share = used / secs as f64 * 100.0;
        eprintln!(
            "NIRUNAM, standard WaveNet + 200 ms IR, {} at {sr} Hz: {share:.2} % of a core",
            if mode > 0.5 { "stereo" } else { "mono" }
        );
        if !cfg!(debug_assertions) && engine_fma() {
            assert!(share < 20.0, "{share}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

fn engine_fma() -> bool {
    crate::nam::kern::has_fma()
}

#[test]
fn switching_mono_to_stereo_does_not_jump() {
    // An LSTM keeps a long memory: in Mono the right model idles with the
    // state it had, so without care the right side starts from it.
    let dir = tmp("widen");
    let sr = 48000.0;
    let mut rig = Rig::new(sr);
    rig.set(params::CAB, 0.0);
    let lstm = write_model(
        &dir,
        "Lstm.nam",
        "LSTM",
        r#"{"input_size": 1, "hidden_size": 8, "num_layers": 1}"#,
        3,
    );
    rig.load(0, &lstm);
    let blk = 4800;
    let x = sine(sr, 110.0, -6.0, blk);
    let quiet = sine(sr, 110.0, -40.0, blk);
    // Stereo with a loud right side, then Mono for a while with a quiet
    // input, then Stereo again: the right side should go on from the left.
    let play = |rig: &mut Rig, a: &[f32], b: &[f32], blocks: usize| {
        let mut out = Vec::new();
        for _ in 0..blocks {
            let (mut l, mut r) = (a.to_vec(), b.to_vec());
            rig.run(&mut l, &mut r);
            out.push((l, r));
        }
        out
    };
    let worst = |rig: &mut Rig| {
        rig.set(params::MODE, 1.0);
        play(rig, &quiet, &x, 10);
        rig.set(params::MODE, 0.0);
        play(rig, &quiet, &quiet, 10);
        rig.set(params::MODE, 1.0);
        let out = play(rig, &quiet, &quiet, 5);
        // How far the right side strays from the left (they get the same
        // input, so they should agree) in the first 300 ms of stereo.
        let l: Vec<f32> = out[..3].iter().flat_map(|o| o.0.clone()).collect();
        let r: Vec<f32> = out[..3].iter().flat_map(|o| o.1.clone()).collect();
        let base = rms(&l).max(1e-9);
        let d: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
        20.0 * (rms(&d) / base).log10()
    };
    let now = worst(&mut rig);
    rig.p.widen_off_for_test = true;
    let before = worst(&mut rig);
    eprintln!("mono to stereo: right side off by {before:.1} dB before, {now:.1} dB now");
    assert!(now < -60.0, "{now}");
    assert!(before > now + 20.0, "{before} {now}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_new_cabinet_crosses_over_without_a_click() {
    let sr = 48000.0;
    let (da, db) = (tmp("cab-a"), tmp("cab-b"));
    // Smooth responses (a noise burst would hide a click in its own).
    let smooth = |dir: &std::path::Path, f: f32, tau: f32| {
        let ir: Vec<f32> = (0..2400)
            .map(|k| {
                let t = k as f32;
                0.05 * (-t / tau).exp() * (std::f32::consts::TAU * f * t / 48000.0).cos()
            })
            .collect();
        let p = dir.join("cab.wav");
        std::fs::write(&p, wav::write(48000, 24, false, &[ir])).unwrap();
        p.to_string_lossy().into_owned()
    };
    let a = smooth(&da, 300.0, 200.0);
    let b = smooth(&db, 900.0, 90.0);
    let mut rig = Rig::new(sr);
    rig.set(params::NORMALIZE, 0.0);
    rig.load(1, &a);
    let d2 = |x: &[f32]| {
        x.windows(3)
            .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    let tone = sine(sr, 220.0, -12.0, 48000);
    let (mut l, mut r) = (tone.clone(), tone.clone());
    rig.run(&mut l, &mut r);
    let steady = d2(&l[24000..]);
    // Switch while the tone plays.
    rig.shared.set_string(1, &b);
    let mut out = Vec::new();
    let mut k = 0;
    let start = Instant::now();
    let addr = |rig: &Rig| rig.p.cab.as_ref().map(|c| &**c as *const _ as usize);
    let first = addr(&rig);
    let mut seen = false;
    let mut after = 0;
    while after < 24000 {
        let mut l: Vec<f32> = (0..256).map(|i| tone[(k * 256 + i) % 48000]).collect();
        // The tone's period divides 48000: the loop is seamless.
        let mut r = l.clone();
        rig.run(&mut l, &mut r);
        out.extend_from_slice(&l);
        k += 1;
        seen |= addr(&rig) != first;
        if seen {
            after += 256;
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the new cabinet did not arrive"
        );
    }
    let (mut l, mut r) = (tone.clone(), tone.clone());
    rig.run(&mut l, &mut r);
    let steady = steady.max(d2(&l[24000..]));
    let switched = d2(&out);
    // Before 0.16 the switch stepped: 0.47 against 0.001.
    assert!(switched < 3.0 * steady, "{switched} against {steady}");
    std::fs::remove_dir_all(&da).unwrap();
    std::fs::remove_dir_all(&db).unwrap();
}

/// 1.6.3: an offline render that starts right after the plugin is made
/// (a project just opened) is the same every time: it waits for the model
/// and the cabinet instead of playing without them for however many
/// blocks the loader took.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let dir = tmp("offline");
    let model = write_model(&dir, "Amp.nam", "WaveNet", &nt::nano_config(), 4);
    let ir = write_ir(&dir, 48000, 2400, true);
    let sr = 48_000.0;
    let render = |pause_ms: u64| {
        let shared = new_shared::<NiruNam>();
        let mut p = NiruNam::new(sr, 1024, shared.clone());
        shared.set_string(0, &model);
        shared.set_string(1, &ir);
        let values = shared.snapshot();
        let ctx = Context {
            transport: Transport {
                offline: true,
                ..Transport::default()
            },
            shared: &shared,
            sample_rate: sr,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        let x = sine(sr, 220.0, -12.0, 256 * 40);
        let mut out = Vec::new();
        for c in x.chunks(256) {
            let mut l = c.to_vec();
            let mut r = c.to_vec();
            p.process(&values, &ctx, &mut l, &mut r);
            out.extend_from_slice(&l);
            out.extend_from_slice(&r);
            // However slow or fast the host is, the loader's timing must
            // not show in the result.
            std::thread::sleep(Duration::from_millis(pause_ms));
        }
        (out, p.has_model() && p.has_ir())
    };
    let (a, loaded) = render(0);
    assert!(loaded, "the model and the cabinet never came in");
    for pause in [0, 3, 0] {
        let (b, _) = render(pause);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ"
        );
    }
}

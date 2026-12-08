//! NIRUDARK tests: run with `cargo test -p nirudark --release`.
#![allow(clippy::needless_range_loop)]
use crate::display;
use crate::engine::Engine;
use crate::modules::{self, Ctl, Module};
use crate::params::*;
use crate::util::SUB;
use crate::*;
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::dsp::Noise;
use niruaudio::preset::parse_preset;

/// Tests run one at a time so the cost measurement is not disturbed.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

const RATES: [f32; 5] = [44100.0, 48000.0, 88200.0, 96000.0, 192000.0];

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

/// Values with slot 1 holding `m` with A..D (percent) and everything else
/// neutral.
fn one(m: usize, abcd: [f32; 4]) -> Vec<f32> {
    let mut v = defaults();
    v[slot_param(0, S_MODULE)] = m as f32;
    for j in 0..4 {
        v[slot_param(0, S_A + j)] = abcd[j];
    }
    v
}

fn run(e: &mut Engine, v: &[f32], l: &mut [f32], r: &mut [f32]) {
    for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
        e.process(v, None, None, a, b);
    }
}

/// Drive one module directly (no slot, no global stage).
fn run_module(m: &mut dyn Module, c: &Ctl, l: &mut [f32], r: &mut [f32]) {
    for (a, b) in l.chunks_mut(SUB).zip(r.chunks_mut(SUB)) {
        m.set(c);
        m.process(a, b);
    }
}

fn module(sr: f32, idx: usize) -> Box<dyn Module> {
    let mut all = modules::all(sr, 7);
    let mut m = all.swap_remove(idx);
    m.reset();
    m
}

fn ctl(a: f32, b: f32, c: f32, d: f32) -> Ctl {
    Ctl {
        a,
        b,
        c,
        d,
        len: SUB,
        ..Default::default()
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

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// Drum-like hits: decaying noise bursts with a low thump, every 0.5 s.
fn hits(sr: f32, n: usize) -> Vec<f32> {
    let mut g = Noise::new(99);
    let period = (0.5 * sr) as usize;
    (0..n)
        .map(|i| {
            let t = (i % period) as f32 / sr;
            let env = (-t * 18.0).exp();
            let thump = (std::f32::consts::TAU * 60.0 * t).sin() * (-t * 9.0).exp();
            0.5 * env * g.next() + 0.5 * thump
        })
        .collect()
}

/// The magnitude spectrum (FFT size `n`) of the middle of `x`.
fn spectrum(x: &[f32], n: usize) -> Vec<f32> {
    let fft = Fft::new(n);
    let w = hann(n);
    let start = (x.len() - n) / 2;
    let mut b: Vec<Complex> = (0..n)
        .map(|i| Complex::new(x[start + i] * w[i], 0.0))
        .collect();
    fft.forward(&mut b);
    b[..n / 2].iter().map(|c| c.norm_sqr().sqrt()).collect()
}

/// The mean frequency from rising zero crossings.
fn zc_hz(x: &[f32], sr: f32) -> f32 {
    let idx: Vec<usize> = x
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
        .map(|(i, _)| i)
        .collect();
    let span = (idx[idx.len() - 1] - idx[0]) as f32;
    (idx.len() - 1) as f32 * sr / span
}

fn centroid(x: &[f32], sr: f32) -> f32 {
    let n = 8192;
    let s = spectrum(x, n);
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for (k, v) in s.iter().enumerate() {
        let p = (*v as f64).powi(2);
        num += p * k as f64;
        den += p;
    }
    (num / den.max(1e-30)) as f32 * sr / n as f32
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
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    assert_eq!(FACTORY.len(), 31);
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
fn the_editor_fits_and_uses_every_parameter() {
    let _serial = serial();
    let spec = editor_spec();
    let mut used = vec![false; PARAMS.len()];
    let bounds = R::new(0.0, 56.0, spec.width, spec.height - 56.0);
    let inside = |r: R| {
        r.x >= bounds.x
            && r.y >= bounds.y
            && r.right() <= bounds.right()
            && r.bottom() <= bounds.bottom()
    };
    let mut displays = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                // The knob with its value read-out.
                let r = R::new(
                    x - size * 0.5 - 8.0,
                    y - size * 0.5 - 8.0,
                    size + 16.0,
                    size + 30.0,
                );
                assert!(inside(r), "knob {param} outside");
                for d in &displays {
                    let d: &R = d;
                    assert!(!d.intersects(&r), "knob {param} under a display");
                }
            }
            Widget::Switch { param, .. } | Widget::Toggle { param, .. } => used[*param] = true,
            Widget::Display { rect, id } => {
                assert!(inside(*rect), "display {id} outside");
                // A slot's screen chooses its module (click, wheel, picker).
                if (display::SLOT0..display::SLOT0 + 4).contains(id) {
                    used[slot_param((id - display::SLOT0) as usize, S_MODULE)] = true;
                }
                displays.push(*rect);
            }
            Widget::Group { rect, .. } => assert!(inside(*rect)),
            _ => {}
        }
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    for p in PARAMS.iter() {
        assert!(p.short.len() <= 8, "{}", p.key);
    }
    assert!(spec.width <= 1120.0 && spec.height <= 640.0);
}

#[test]
fn the_slot_screen_chooses_modules_and_mutate_writes_edits() {
    let _serial = serial();
    use niruaudio::gui::editor::MouseEvent;
    let shared = niruaudio::plugin::new_shared::<NiruDark>();
    let rect = display::slot_rect(1);
    let down = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    let id = display::SLOT0 + 1;
    // The ">" arrow steps to the next module.
    let g = rect.shrink(3.0);
    assert!(NiruDark::display_mouse(
        id,
        down,
        g.w - 40.0,
        12.0,
        rect,
        &shared
    ));
    assert_eq!(shared.get(slot_param(1, S_MODULE)) as usize, GRAIN);
    // The name opens the picker; an entry chooses a module.
    assert!(NiruDark::display_mouse(
        id,
        down,
        rect.w * 0.5,
        12.0,
        rect,
        &shared
    ));
    assert_eq!(shared.scope[crate::engine::UI_PICK].get() as usize, 2);
    // Entry 4 (Metal) is in the left column of the third row.
    assert!(NiruDark::display_mouse(
        id,
        down,
        rect.w * 0.25,
        22.0 + 2.0 * 20.0 + 12.0,
        rect,
        &shared
    ));
    assert_eq!(shared.get(slot_param(1, S_MODULE)) as usize, METAL);
    assert_eq!(shared.scope[crate::engine::UI_PICK].get() as usize, 0);
    let mut edits = Vec::new();
    shared.take_edits(&mut edits, true);
    assert!(!edits.is_empty(), "module changes reach the host");
    // Mutate: every slot gets settings inside the parameter ranges, and
    // the host hears about them.
    for _ in 0..50 {
        display::mutate(&shared, &[0, 1, 2, 3], false);
    }
    edits.clear();
    shared.take_edits(&mut edits, true);
    assert!(edits.len() > 50);
    let mods: Vec<usize> = (0..4)
        .map(|k| shared.get(slot_param(k, S_MODULE)) as usize)
        .collect();
    for k in 0..4 {
        for j in 0..PER_SLOT {
            let p = slot_param(k, j);
            let v = shared.get(p);
            assert!(v >= PARAMS[p].min && v <= PARAMS[p].max);
        }
    }
    for i in 0..4 {
        for j in i + 1..4 {
            assert!(mods[i] == OFF || mods[i] != mods[j], "{mods:?}");
        }
    }
    // Shift keeps the modules.
    display::mutate(&shared, &[0, 1, 2, 3], true);
    let after: Vec<usize> = (0..4)
        .map(|k| shared.get(slot_param(k, S_MODULE)) as usize)
        .collect();
    assert_eq!(mods, after);
}

/// The settings that stress each module: all low, all high, mixed.
fn corners() -> [[f32; 4]; 4] {
    [
        [0.0, 0.0, 0.0, 0.0],
        [100.0, 100.0, 100.0, 100.0],
        [100.0, 0.0, 100.0, 0.0],
        [0.0, 100.0, 0.0, 100.0],
    ]
}

#[test]
fn silence_in_gives_silence_out() {
    let _serial = serial();
    for &sr in &[44100.0, 192000.0] {
        for m in 0..MODULE_COUNT {
            for abcd in corners() {
                let mut abcd = abcd;
                if m == STATIC {
                    // Static makes noise from silence unless it follows.
                    abcd[3] = 100.0;
                }
                let mut v = one(m, abcd);
                v[DARKNESS] = 100.0;
                v[INPUT] = 24.0;
                let mut e = Engine::new(sr);
                let n = (0.6 * sr) as usize;
                let mut l = vec![0.0; n];
                let mut r = vec![0.0; n];
                run(&mut e, &v, &mut l, &mut r);
                assert!(
                    l.iter().chain(&r).all(|s| *s == 0.0),
                    "{} {abcd:?} at {sr} makes sound from silence",
                    MODULES[m]
                );
                assert!(!NiruDark::self_noise(&v), "{}", MODULES[m]);
            }
        }
    }
}

#[test]
fn static_makes_noise_from_silence_and_says_so() {
    let _serial = serial();
    let v = one(STATIC, [60.0, 40.0, 70.0, 0.0]);
    assert!(NiruDark::self_noise(&v));
    let mut e = Engine::new(48000.0);
    let mut l = vec![0.0; 48000];
    let mut r = vec![0.0; 48000];
    run(&mut e, &v, &mut l, &mut r);
    let lv = db(rms(&l[24000..]));
    assert!(lv > -50.0 && lv < -10.0, "noise level {lv:.1} dB");
    // Slot mix 0 or global mix 0: no noise, and no claim of it.
    let mut quiet = v.clone();
    quiet[slot_param(0, S_MIX)] = 0.0;
    assert!(!NiruDark::self_noise(&quiet));
    quiet = v.clone();
    quiet[MIX] = 0.0;
    assert!(!NiruDark::self_noise(&quiet));
}

#[test]
fn stable_at_every_rate_and_extreme() {
    let _serial = serial();
    for &sr in &RATES {
        for m in 1..MODULE_COUNT {
            for abcd in corners() {
                let mut v = one(m, abcd);
                v[DARKNESS] = 100.0;
                v[INPUT] = 24.0;
                v[WIDTH] = 200.0;
                v[OUTPUT] = 24.0;
                // The same module in every slot, all at full tilt.
                for k in 1..SLOTS {
                    v[slot_param(k, S_MODULE)] = m as f32;
                    for j in 0..4 {
                        v[slot_param(k, S_A + j)] = abcd[j];
                    }
                }
                let mut e = Engine::new(sr);
                let n = (0.4 * sr) as usize;
                let mut l = noise(n, 1.0, 3);
                let mut r = noise(n, 1.0, 4);
                for (i, x) in l.iter_mut().enumerate() {
                    *x += if (i / 2000) % 2 == 0 { 0.7 } else { -0.7 };
                }
                run(&mut e, &v, &mut l, &mut r);
                let worst = l.iter().chain(&r).fold(0.0f32, |a, s| a.max(s.abs()));
                assert!(
                    l.iter().chain(&r).all(|s| s.is_finite()) && worst <= 1.5,
                    "{} {abcd:?} at {sr}: peak {worst}",
                    MODULES[m]
                );
            }
        }
    }
}

#[test]
fn abyss_shifts_the_pitch_by_the_chosen_interval() {
    let _serial = serial();
    let sr = 48000.0;
    for (semis, want) in [
        (-12.0f32, 220.0f32),
        (-24.0, 110.0),
        (12.0, 880.0),
        (-7.0, 293.66),
    ] {
        let a = PITCH_STEPS.iter().position(|s| *s == semis).unwrap() as f32 / 9.0;
        let mut m = module(sr, ABYSS);
        let mut l = sine(sr, 440.0, 0.5, 48000);
        let mut r = l.clone();
        run_module(m.as_mut(), &ctl(a, 0.0, 0.0, 0.0), &mut l, &mut r);
        let got = zc_hz(&l[16000..], sr);
        eprintln!("Abyss {semis:+} st: 440 Hz -> {got:.1} Hz (want {want:.1})");
        // The two crossfading heads smear the pitch by up to their
        // crossfade rate; the mean lands within it.
        let ratio: f32 = want / 440.0;
        let win = sr * if ratio < 1.0 { 0.07 } else { 0.045 };
        let wobble = (1.0 - ratio).abs() * sr / win;
        assert!(
            (got - want).abs() < wobble.max(want * 0.01),
            "{semis}: {got} Hz"
        );
    }
    // The second voice adds the octave below the first.
    let mut m = module(sr, ABYSS);
    let mut l = sine(sr, 440.0, 0.5, 48000);
    let mut r = l.clone();
    run_module(m.as_mut(), &ctl(3.0 / 9.0, 0.0, 1.0, 0.0), &mut l, &mut r);
    let s = spectrum(&l[16000..], 16384);
    let bin = |f: f32| (f / sr * 16384.0).round() as usize;
    let around = |f: f32| {
        s[bin(f) - 3..bin(f) + 4]
            .iter()
            .cloned()
            .fold(0.0, f32::max)
    };
    assert!(around(110.0) > 0.3 * around(220.0), "no abyss voice");
}

#[test]
fn abyss_formant_keeps_the_voice_colour() {
    let _serial = serial();
    let sr = 48000.0;
    // A buzzy vowel-like source: a 150 Hz pulse train through a 900 Hz formant.
    let mut f = crate::util::Svf::default();
    f.set(sr, 900.0, 4.0);
    let src: Vec<f32> = (0..48000)
        .map(|i| {
            let p = if i % 320 == 0 { 1.0 } else { 0.0 };
            f.bp(p) * 3.0
        })
        .collect();
    let c_in = centroid(&src[8000..], sr);
    let mut out = [0.0; 2];
    for (k, formant) in [0.0, 1.0].iter().enumerate() {
        let mut m = module(sr, ABYSS);
        let (mut l, mut r) = (src.clone(), src.clone());
        run_module(
            m.as_mut(),
            &ctl(3.0 / 9.0, *formant, 0.0, 0.0),
            &mut l,
            &mut r,
        );
        out[k] = centroid(&l[8000..], sr);
    }
    eprintln!(
        "centroid in {c_in:.0} Hz, -12 st moved {:.0} Hz, kept {:.0} Hz",
        out[0], out[1]
    );
    assert!(out[0] < c_in * 0.7, "formants did not move down");
    assert!(
        (out[1] / c_in).ln().abs() < (out[0] / c_in).ln().abs() * 0.6,
        "formants not kept"
    );
}

#[test]
fn metal_rings_at_the_tuned_partials() {
    let _serial = serial();
    let sr = 48000.0;
    // Pipe, root 100 Hz, long decay, bright.
    let a = (100.0f32 / 30.0).ln() / 27f32.ln();
    for body in [0.0f32, 2.0 / 3.0] {
        let mut m = module(sr, METAL);
        let n = 65536;
        let mut l = vec![0.0; n];
        l[100] = 1.0;
        let mut r = l.clone();
        run_module(m.as_mut(), &ctl(a, 0.6, body, 1.0), &mut l, &mut r);
        let s = spectrum(&l, 32768);
        let bin = |f: f32| (f / sr * 32768.0).round() as usize;
        let peak = |f: f32| {
            s[bin(f) - 2..bin(f) + 3]
                .iter()
                .cloned()
                .fold(0.0, f32::max)
        };
        let root = metal_root_hz(a);
        let ix = if body == 0.0 { [0, 1, 2] } else { [1, 4, 8] };
        for i in ix {
            let (ratio, _) = crate::modules::metal::partial(body, i);
            let f = root * ratio;
            // Between two partials it is much quieter than on them.
            let (r2, _) = crate::modules::metal::partial(body, i + 1);
            let between = root * (ratio * r2).sqrt();
            let on = peak(f);
            let off = peak(between);
            eprintln!(
                "Metal body {body:.2}: {f:.1} Hz {:.1} dB, between {between:.1} Hz {:.1} dB",
                db(on),
                db(off)
            );
            assert!(db(on) - db(off) > 20.0, "{f} Hz");
        }
    }
}

#[test]
fn rust_crushes_bits_and_holds_samples() {
    let _serial = serial();
    let sr = 48000.0;
    let x = sine(sr, 233.0, 0.9, 24000);
    // 3 bits: at most nine levels between -1 and 1.
    let c3 = 13.0 / 14.0;
    let mut m = module(sr, RUST);
    let (mut l, mut r) = (x.clone(), x.clone());
    run_module(m.as_mut(), &ctl(0.0, 0.0, c3, 0.0), &mut l, &mut r);
    let mut levels: Vec<i64> = l.iter().map(|v| (v * 1e4).round() as i64).collect();
    levels.sort();
    levels.dedup();
    assert!(levels.len() <= 9, "{} levels", levels.len());
    assert!(levels.len() >= 5, "{} levels", levels.len());
    // Rate reduction to 1 kHz: each value is held about 48 samples.
    let d = (1000.0f32 / 20000.0).ln() / (400.0f32 / 20000.0).ln();
    let mut m = module(sr, RUST);
    let (mut l, mut r) = (x.clone(), x.clone());
    run_module(m.as_mut(), &ctl(0.0, 0.0, 0.0, d), &mut l, &mut r);
    let changes = l.windows(2).filter(|w| w[0] != w[1]).count();
    let per = l.len() as f32 / changes as f32;
    eprintln!("Rust rate 1 kHz: a new value every {per:.1} samples");
    assert!((per - 48.0).abs() < 2.0, "{per}");
    // The fuzz adds harmonics (odd ones for a symmetric clip).
    let mut m = module(sr, RUST);
    let (mut l, mut r) = (sine(sr, 200.0, 0.5, 48000), sine(sr, 200.0, 0.5, 48000));
    run_module(m.as_mut(), &ctl(0.8, 0.0, 0.0, 0.0), &mut l, &mut r);
    let s = spectrum(&l[8000..], 16384);
    let bin = |f: f32| (f / sr * 16384.0).round() as usize;
    let h1 = s[bin(200.0)];
    let h3 = s[bin(600.0)];
    assert!(db(h3) - db(h1) > -20.0, "no third harmonic");
}

#[test]
fn freeze_holds_the_cloud() {
    let _serial = serial();
    let sr = 48000.0;
    let mut m = module(sr, GRAIN);
    let (mut l, mut r) = (noise(48000, 0.4, 1), noise(48000, 0.4, 2));
    run_module(m.as_mut(), &ctl(0.7, 0.6, 0.3, 0.0), &mut l, &mut r);
    let playing = rms(&l[24000..]);
    // Freeze, then silence for four seconds: the cloud keeps sounding.
    let mut l = vec![0.0; 4 * 48000];
    let mut r = l.clone();
    run_module(m.as_mut(), &ctl(0.7, 0.6, 0.3, 1.0), &mut l, &mut r);
    let held = rms(&l[3 * 48000..]);
    eprintln!(
        "Grain: playing {:.1} dB, frozen after 3 s of silence {:.1} dB",
        db(playing),
        db(held)
    );
    assert!(db(held) > db(playing) - 6.0, "freeze lost its energy");
    assert!(m.tail().is_infinite());
    // Not frozen: it dies away within its tail.
    let mut m = module(sr, GRAIN);
    let (mut l, mut r) = (noise(48000, 0.4, 1), noise(48000, 0.4, 2));
    let c = ctl(0.7, 0.6, 0.3, 0.0);
    run_module(m.as_mut(), &c, &mut l, &mut r);
    let tail = m.tail();
    let n = ((tail + 0.1) * sr) as usize;
    let mut l = vec![0.0; n];
    let mut r = l.clone();
    run_module(m.as_mut(), &c, &mut l, &mut r);
    assert!(
        l[n - 4800..].iter().all(|s| *s == 0.0),
        "grains after the tail"
    );
}

#[test]
fn ritual_voice_makes_vowels() {
    let _serial = serial();
    let sr = 48000.0;
    // U is dark, I has its first formant low and a bright upper group, A
    // sits in the middle: the spectral centroid tells them apart.
    let x = noise(48000, 0.3, 9);
    let mut cs = Vec::new();
    for vowel in [0.0, 0.5, 1.0] {
        let mut m = module(sr, VOICE);
        let (mut l, mut r) = (x.clone(), x.clone());
        run_module(m.as_mut(), &ctl(vowel, 0.0, 0.0, 0.0), &mut l, &mut r);
        cs.push(centroid(&l[8000..], sr));
        let s = spectrum(&l[8000..], 16384);
        let bin = |f: f32| (f / sr * 16384.0).round() as usize;
        let band = |f: f32| {
            let b = bin(f);
            (s[b - 20..b + 20].iter().map(|v| v * v).sum::<f32>()).sqrt()
        };
        let (f1, _, _) = crate::modules::voice::formant(vowel * 4.0, 0);
        assert!(
            db(band(f1)) - db(band(f1 * 2.7)) > 6.0,
            "vowel {vowel}: no first formant"
        );
    }
    eprintln!(
        "vowel centroids U {:.0} A {:.0} I {:.0} Hz",
        cs[0], cs[1], cs[2]
    );
    assert!(cs[0] < cs[1], "U should be darker than A");
}

#[test]
fn reverse_plays_backwards() {
    let _serial = serial();
    let sr = 48000.0;
    // A rising sweep comes back falling.
    let n = 48000;
    let mut phase = 0.0f32;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let f = 200.0 + 1800.0 * (i % 24000) as f32 / 24000.0;
            phase += f / sr;
            0.5 * (std::f32::consts::TAU * phase).sin()
        })
        .collect();
    let mut m = module(sr, REVERSE);
    let a = (500.0f32 / 80.0).ln() / 25f32.ln();
    let (mut l, mut r) = (x.clone(), x.clone());
    run_module(m.as_mut(), &ctl(a, 0.0, 0.0, 0.0), &mut l, &mut r);
    // Zero crossings per 2 ms: falling inside a chunk means time runs back.
    let rate = |s: &[f32]| s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    let win = 960;
    let mut falling = 0;
    let mut rising = 0;
    for k in (12000..40000).step_by(win) {
        let a = rate(&l[k..k + win / 2]);
        let b = rate(&l[k + win / 2..k + win]);
        if b < a {
            falling += 1;
        } else if b > a {
            rising += 1;
        }
    }
    eprintln!("Reverse: {falling} falling, {rising} rising windows");
    assert!(falling > rising * 2, "{falling} {rising}");
}

#[test]
fn tremor_throbs_and_adds_a_sub_octave() {
    let _serial = serial();
    let sr = 48000.0;
    let mut m = module(sr, TREMOR);
    let (mut l, mut r) = (sine(sr, 110.0, 0.4, 96000), sine(sr, 110.0, 0.4, 96000));
    run_module(m.as_mut(), &ctl(0.0, 0.0, 1.0, 0.0), &mut l, &mut r);
    let s = spectrum(&l[48000..], 16384);
    let bin = |f: f32| (f / sr * 16384.0).round() as usize;
    let around = |f: f32| {
        s[bin(f) - 3..bin(f) + 4]
            .iter()
            .cloned()
            .fold(0.0, f32::max)
    };
    eprintln!(
        "Tremor sub: 55 Hz {:.1} dB vs 110 Hz {:.1} dB",
        db(around(55.0)),
        db(around(110.0))
    );
    assert!(db(around(55.0)) > db(around(110.0)) - 12.0, "no sub octave");
    // Depth 100 % at 2 Hz: the level swings deeply.
    let a = (2.0f32 / 0.1).ln() / 120f32.ln();
    let mut m = module(sr, TREMOR);
    let (mut l, mut r) = (sine(sr, 440.0, 0.4, 48000), sine(sr, 440.0, 0.4, 48000));
    run_module(m.as_mut(), &ctl(a, 1.0, 0.0, 0.0), &mut l, &mut r);
    let env: Vec<f32> = l.chunks(480).map(rms).collect();
    let hi = env.iter().cloned().fold(0.0, f32::max);
    let lo = env.iter().cloned().fold(1.0, f32::min);
    assert!(db(hi) - db(lo) > 20.0, "throb {:.1} dB", db(hi) - db(lo));
}

#[test]
fn catacomb_and_smear_decay_as_set_and_report_it() {
    let _serial = serial();
    let sr = 48000.0;
    for (m, abcd) in [
        (CATACOMB, [50.0, 60.0, 20.0, 0.0]),
        (CATACOMB, [80.0, 60.0, 90.0, 40.0]),
        (SMEAR, [60.0, 40.0, 50.0, 30.0]),
        (METAL, [30.0, 50.0, 60.0, 50.0]),
        (REVERSE, [50.0, 50.0, 50.0, 0.0]),
    ] {
        let v = one(m, abcd);
        let mut e = Engine::new(sr);
        let mut l = noise(4800, 0.5, 5);
        l.resize(48000 * 30, 0.0);
        let mut r = l.clone();
        // Run the burst, then read the tail the engine reports.
        run(&mut e, &v, &mut l[..4800], &mut r[..4800]);
        let tail = e.tail();
        let n = ((tail + 0.2) * sr) as usize;
        run(&mut e, &v, &mut l[4800..4800 + n], &mut r[4800..4800 + n]);
        let start = l[..4800 + n].chunks(4800).map(rms).fold(0.0f32, f32::max);
        let end = rms(&l[4800 + n - 4800..4800 + n]);
        eprintln!(
            "{}: tail {tail:.2} s, {:.1} dB after it",
            MODULES[m],
            db(end) - db(start)
        );
        assert!(
            db(end) - db(start) < -55.0,
            "{} rings past its tail",
            MODULES[m]
        );
        // Halfway through the tail it still sounds.
        let mid = 4800 + n / 4;
        assert!(rms(&l[mid..mid + 4800]) > 0.0);
    }
    // A frozen cloud tells the host it never ends.
    let p = NiruDark {
        engine: Engine::new(sr),
        shared: niruaudio::plugin::new_shared::<NiruDark>(),
        sr,
    };
    let mut p = p;
    let v = one(GRAIN, [50.0, 50.0, 50.0, 100.0]);
    let mut l = vec![0.0; 512];
    let mut r = l.clone();
    p.engine.process(&v, None, None, &mut l, &mut r);
    assert_eq!(p.tail_samples(), u32::MAX);
    let v = one(OFF, [50.0; 4]);
    for _ in 0..8 {
        p.engine.process(&v, None, None, &mut l, &mut r);
    }
    assert_eq!(p.tail_samples(), 0);
}

/// The largest step between neighbouring samples in `x[a..b]`.
fn max_step(x: &[f32], a: usize, b: usize) -> f32 {
    x[a..b]
        .windows(2)
        .fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn module_and_slot_changes_do_not_click() {
    let _serial = serial();
    let sr = 48000.0;
    let x = sine(sr, 110.0, 0.4, 72000);
    // Sweep through every pair of neighbours in the module list.
    for from in 0..MODULE_COUNT {
        let to = (from + 1) % MODULE_COUNT;
        let mut v = one(from, [40.0, 30.0, 0.0, 30.0]);
        if from == STATIC || to == STATIC {
            v[slot_param(0, S_A + 1)] = 0.0;
        }
        let mut e = Engine::new(sr);
        let (mut l, mut r) = (x.clone(), x.clone());
        run(&mut e, &v, &mut l[..36000], &mut r[..36000]);
        v[slot_param(0, S_MODULE)] = to as f32;
        // Jump every control at once too (as Mutate does).
        for j in 0..4 {
            v[slot_param(0, S_A + j)] = [70.0, 10.0, 0.0, 60.0][j];
        }
        v[slot_param(0, S_MIX)] = 60.0;
        run(&mut e, &v, &mut l[36000..], &mut r[36000..]);
        let before = max_step(&l, 24000, 36000);
        let after = max_step(&l, 60000, 72000);
        let at = max_step(&l, 35990, 40000);
        assert!(
            at <= 1.3 * before.max(after) + 0.01,
            "{} -> {}: step {at:.4} (steady {before:.4} / {after:.4})",
            MODULES[from],
            MODULES[to]
        );
    }
}

#[test]
fn a_switched_off_module_comes_back_clean() {
    let _serial = serial();
    let sr = 48000.0;
    let mut e = Engine::new(sr);
    let mut v = one(CATACOMB, [80.0, 90.0, 50.0, 0.0]);
    let (mut l, mut r) = (noise(48000, 0.5, 3), noise(48000, 0.5, 4));
    run(&mut e, &v, &mut l, &mut r);
    // Off for a while (the old space is cleared in the background) ...
    v[slot_param(0, S_MODULE)] = OFF as f32;
    let mut l = vec![0.0; 96000];
    let mut r = l.clone();
    run(&mut e, &v, &mut l[..48000], &mut r[..48000]);
    // ... and back on with silence in: nothing of the old tail remains.
    v[slot_param(0, S_MODULE)] = CATACOMB as f32;
    run(&mut e, &v, &mut l[48000..], &mut r[48000..]);
    assert!(
        l[48000..].iter().all(|s| *s == 0.0),
        "the old tail came back"
    );
}

#[test]
fn presets_sound_different_and_level_matched() {
    let _serial = serial();
    let sr = 48000.0;
    let n = 96000;
    let x: Vec<f32> = hits(sr, n)
        .iter()
        .zip(sine(sr, 98.0, 0.12, n))
        .map(|(a, b)| a + b)
        .collect();
    let in_rms = rms(&x);
    let mut bad = Vec::new();
    let mut outs: Vec<(String, Vec<f32>)> = Vec::new();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let mut e = Engine::new(sr);
        let (mut l, mut r) = (x.clone(), x.clone());
        run(&mut e, &p.values, &mut l, &mut r);
        let level = db(rms(&l) / in_rms);
        eprintln!("{:>22}: {level:+.1} dB", p.name);
        if level.abs() >= 6.0 {
            bad.push(format!("{}: {level:+.1} dB", p.name));
        }
        outs.push((p.name, l));
    }
    assert!(bad.is_empty(), "{bad:#?}");
    for i in 0..outs.len() {
        for j in i + 1..outs.len() {
            let d = rms(&outs[i]
                .1
                .iter()
                .zip(&outs[j].1)
                .map(|(a, b)| a - b)
                .collect::<Vec<f32>>());
            assert!(d > 0.01, "{} and {} sound alike", outs[i].0, outs[j].0);
        }
    }
}

#[test]
fn cost_is_low() {
    let _serial = serial();
    let sr = 48000.0;
    let secs = 4.0;
    let n = (secs * sr) as usize;
    let x: Vec<f32> = hits(sr, n)
        .iter()
        .zip(noise(n, 0.05, 2))
        .map(|(a, b)| a + b)
        .collect();
    // The best of three runs in thread CPU time, each divided by how much
    // slower the machine runs a fixed reference right then
    // (niruaudio::cost): load slows both, a slower plugin only itself.
    let measure = |v: &[f32]| -> f64 {
        let mut best = f64::MAX;
        for _ in 0..3 {
            let mut e = Engine::new(sr);
            let (mut l, mut r) = (x.clone(), x.clone());
            let slow = niruaudio::cost::slowdown();
            let t = niruaudio::cost::thread_cpu();
            run(&mut e, v, &mut l, &mut r);
            let used = niruaudio::cost::thread_cpu() - t;
            best = best.min(used / secs as f64 * 100.0 / slow);
        }
        best
    };
    for m in 1..MODULE_COUNT {
        let pct = measure(&one(m, [60.0, 60.0, 60.0, 60.0]));
        eprintln!("NIRUDARK {}: {pct:.2} % of a core", MODULES[m]);
    }
    let mut worst = 0.0f64;
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let pct = measure(&p.values);
        eprintln!("NIRUDARK preset {}: {pct:.2} % of a core", p.name);
        worst = worst.max(pct);
    }
    if !cfg!(debug_assertions) {
        assert!(worst < 5.0, "heaviest preset {worst:.2} %");
    }
}

#[test]
fn modules_keep_the_level_at_middle_settings() {
    let _serial = serial();
    let sr = 48000.0;
    let n = 96000;
    let x: Vec<f32> = hits(sr, n)
        .iter()
        .zip(sine(sr, 98.0, 0.12, n))
        .map(|(a, b)| a + b)
        .collect();
    let pink: Vec<f32> = {
        let mut z = 0.0;
        noise(n, 1.0, 11)
            .iter()
            .map(|w| {
                z += 0.06 * (w - z);
                0.9 * z + 0.04 * w
            })
            .collect()
    };
    let mut bad = Vec::new();
    for m in 1..MODULE_COUNT {
        for (name, sig) in [("hits", &x), ("pink", &pink)] {
            for abcd in [
                [50.0; 4],
                [25.0, 75.0, 25.0, 25.0],
                [75.0, 25.0, 75.0, 75.0],
            ] {
                let mut abcd = abcd;
                if m == STATIC {
                    abcd[3] = 100.0;
                }
                let v = one(m, abcd);
                let mut e = Engine::new(sr);
                let (mut l, mut r) = (sig.clone(), sig.clone());
                run(&mut e, &v, &mut l, &mut r);
                let level = db(rms(&l) / rms(sig));
                eprintln!("{:>14} {name} {abcd:?}: {level:+.1} dB", MODULES[m]);
                if level.abs() >= 9.0 {
                    bad.push(format!("{} {name} {abcd:?}: {level:+.1} dB", MODULES[m]));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Tempo Sync: Tremor throbs at the note value at the host tempo and
/// locks its phase to the song position (the throb's peak on the beat).
#[test]
fn tremor_syncs_to_the_tempo_and_the_song() {
    let sr = 48000.0;
    let mut m = module(sr, TREMOR);
    // 1/8 at 120 BPM: four throbs a second.
    let x = 7.0 / 11.0;
    assert_eq!(sync_note(x).0, "1/8");
    let bps = 2.0;
    let n = (sr * 3.0) as usize;
    let mut out = vec![0.0f32; n];
    let mut pos = 0.3; // starts off the grid
    for chunk in out.chunks_mut(SUB) {
        let mut c = ctl(x, 1.0, 0.0, 0.0);
        c.tempo = Some(modules::Tempo {
            bps,
            pos: Some(pos),
        });
        c.len = chunk.len();
        m.set(&c);
        let mut l = vec![0.5f32; chunk.len()];
        let mut r = l.clone();
        m.process(&mut l, &mut r);
        chunk.copy_from_slice(&l);
        pos += chunk.len() as f64 / sr as f64 * bps;
    }
    // The throbs in the last two seconds: where each dip starts.
    let mut starts = Vec::new();
    let mut low = false;
    for (i, &v) in out.iter().enumerate().skip(n / 3) {
        if v < 0.2 && !low {
            starts.push(i);
            low = true;
        } else if v > 0.4 {
            low = false;
        }
    }
    // (The first dip may be cut by the window.)
    let starts = &starts[1..];
    let period = (starts[starts.len() - 1] - starts[0]) as f32 / (starts.len() - 1) as f32;
    assert!((period / (0.25 * sr) - 1.0).abs() < 0.01, "period {period}");
    let grid: Vec<usize> = (1..12)
        .map(|k| (((0.5 * k as f64 + 2.0) - 0.3) / bps * sr as f64).round() as usize)
        .filter(|&i| i < n)
        .collect();
    for i in grid {
        assert!(out[i] > 0.49, "the peak is on the beat: {} at {i}", out[i]);
    }
}

#[test]
fn spectral_freeze_resynthesises_and_holds() {
    let sr = 48000.0;
    // At rest (no freeze, blur or scatter, flat tone) it gives the input
    // back 2048 samples late.
    let x = noise(24000, 0.3, 5);
    let mut m = module(sr, SPECTRAL);
    let c = ctl(0.0, 0.0, 0.0, 0.5);
    let (mut l, mut r) = (x.clone(), x.clone());
    run_module(m.as_mut(), &c, &mut l, &mut r);
    let d = 2048;
    let err = (8192..24000).fold(0.0f32, |e, i| e.max((l[i] - x[i - d]).abs()));
    assert!(err < 2e-3, "resynthesis error {err}");
    // Frozen: a chord held for ever after the input stops, at a steady
    // level, never silent and never blowing up.
    let mut m = module(sr, SPECTRAL);
    let tone: Vec<f32> = sine(sr, 220.0, 0.2, 48000)
        .iter()
        .zip(sine(sr, 330.0, 0.15, 48000))
        .map(|(a, b)| a + b)
        .collect();
    let (mut l, mut r) = (tone.clone(), tone.clone());
    run_module(m.as_mut(), &ctl(0.0, 0.2, 0.3, 0.5), &mut l, &mut r);
    let mut after = vec![0.0f32; 96000];
    let mut after_r = after.clone();
    run_module(
        m.as_mut(),
        &ctl(1.0, 0.2, 0.3, 0.5),
        &mut after,
        &mut after_r,
    );
    assert!(m.tail().is_infinite());
    let a = rms(&after[24000..48000]);
    let b = rms(&after[72000..96000]);
    assert!(
        a > 0.02 && after.iter().all(|v| v.is_finite()),
        "frozen level {a}"
    );
    assert!((db(b / a)).abs() < 1.0, "the drone drifts: {a} {b}");
}

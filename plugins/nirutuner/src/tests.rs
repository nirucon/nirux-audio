use super::*;
use crate::display::{self, editor_spec};
use crate::params::{COUNT, FAST, MEDIUM, REFERENCE, STEADY};
use crate::tunings::{note_hz, NAMES};
use niruaudio::gui::Widget;
use niruaudio::plugin::{new_shared, Transport};
use std::f64::consts::TAU;

const RATES: [f32; 3] = [44100.0, 48000.0, 96000.0];

/// From the low A of a 5-string bass dropped to A (27.5 Hz is under the
/// tested range, see `reads_a_low_a`) to the 24th fret of a guitar's high E.
const FREQS: [f64; 12] = [
    30.0, 30.868, 41.203, 55.0, 73.416, 98.0, 146.83, 246.94, 392.0, 659.26, 1046.5, 1300.0,
];

#[derive(Clone, Copy, Debug)]
enum Wave {
    Sine,
    /// A band-limited saw (every harmonic under 0.45 of the rate, at most 10 kHz).
    Saw,
    /// A plucked string: harmonics that fade, the high ones faster, with an attack.
    Pluck,
}

fn tone(wave: Wave, sr: f32, hz: f64, secs: f64, level: f64) -> Vec<f32> {
    let n = (secs * sr as f64) as usize;
    let sr = sr as f64;
    let top = (0.45 * sr).min(10_000.0);
    let harmonics = match wave {
        Wave::Sine => 1,
        _ => ((top / hz).floor() as usize).max(1),
    };
    let mut out = vec![0.0f64; n];
    for k in 1..=harmonics {
        let (amp, decay) = match wave {
            Wave::Sine => (1.0, 0.0),
            Wave::Saw => (1.0 / k as f64, 0.0),
            // Fundamental T60 near 4 s, harmonic 10 near 1 s.
            Wave::Pluck => (1.0 / k as f64, 1.7 * (1.0 + 0.3 * (k as f64 - 1.0))),
        };
        // A rotating phasor per harmonic (exact enough in f64).
        let w = TAU * hz * k as f64 / sr;
        let (cw, sw) = (w.cos(), w.sin());
        let phase0 = 0.37 * k as f64;
        let (mut re, mut im) = (phase0.cos(), phase0.sin());
        let g = (-decay / sr).exp();
        let mut a = amp;
        for o in out.iter_mut() {
            *o += a * im;
            let r2 = re * cw - im * sw;
            im = re * sw + im * cw;
            re = r2;
            a *= g;
        }
    }
    let peak = out.iter().fold(1e-12f64, |m, v| m.max(v.abs()));
    out.iter()
        .enumerate()
        .map(|(i, v)| {
            let attack = match wave {
                Wave::Pluck => (i as f64 / (0.004 * sr)).min(1.0),
                _ => 1.0,
            };
            (v / peak * level * attack) as f32
        })
        .collect()
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

fn plugin(sr: f32) -> (NiruTuner, Arc<Shared>) {
    let shared = new_shared::<NiruTuner>();
    shared.sample_rate.set(sr);
    (NiruTuner::new(sr, 512, shared.clone()), shared)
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

/// Run `x` through the plugin in blocks; returns the output (left).
fn run(p: &mut NiruTuner, shared: &Shared, values: &[f32], sr: f32, x: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(x.len());
    for chunk in x.chunks(256) {
        let mut l = chunk.to_vec();
        let mut r = chunk.to_vec();
        p.process(values, &ctx(shared, sr), &mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

/// The raw readings of a tone from 0.45 s on.
fn raw_readings(wave: Wave, sr: f32, hz: f64, secs: f64) -> Vec<f64> {
    let x = tone(wave, sr, hz, secs, 0.5);
    let mut d = detect::Detector::new(sr);
    let skip = (0.45 * sr) as usize;
    let mut got = Vec::new();
    for (i, &s) in x.iter().enumerate() {
        if d.push(s) && i > skip {
            got.push(if d.out.voiced { d.out.hz } else { 0.0 });
        }
    }
    got
}

fn check_accuracy(wave: Wave, secs: f64) {
    let mut worst = 0.0f64;
    for sr in RATES {
        for hz in FREQS {
            let got = raw_readings(wave, sr, hz, secs);
            assert!(got.len() > 10, "{wave:?} {sr} {hz}: {} readings", got.len());
            for g in &got {
                assert!(*g > 0.0, "{wave:?} {sr} Hz {hz}: unvoiced reading");
                let e = cents(*g, hz);
                worst = worst.max(e.abs());
                assert!(
                    e.abs() < 0.5,
                    "{wave:?} at {sr} Hz, {hz} Hz: read {g} ({e:+.3} cents)"
                );
            }
            // The smoothed reading through the plugin.
            let (mut p, shared) = plugin(sr);
            let mut v = defaults();
            v[RESPONSE] = STEADY as f32;
            run(&mut p, &shared, &v, sr, &tone(wave, sr, hz, secs, 0.5));
            assert_eq!(
                shared.scope[SC_STATE].get(),
                STATE_LIVE,
                "{wave:?} {sr} {hz}"
            );
            let e = cents(shared.scope[SC_HZ].get() as f64, hz);
            assert!(e.abs() < 0.5, "{wave:?} {sr} {hz}: shown {e:+.3} cents");
        }
    }
    eprintln!("{wave:?}: worst raw reading {worst:.3} cents");
}

#[test]
fn sines_read_within_half_a_cent() {
    check_accuracy(Wave::Sine, 1.0);
}

#[test]
fn saws_read_within_half_a_cent() {
    check_accuracy(Wave::Saw, 1.0);
}

#[test]
fn plucks_read_within_half_a_cent() {
    check_accuracy(Wave::Pluck, 1.2);
}

#[test]
fn reads_a_low_a() {
    // A 5-string bass dropped to A: 27.5 Hz.
    for sr in RATES {
        for wave in [Wave::Saw, Wave::Pluck] {
            let got = raw_readings(wave, sr, 27.5, 1.2);
            assert!(!got.is_empty());
            for g in got {
                assert!(cents(g, 27.5).abs() < 0.5, "{wave:?} {sr}: {g}");
            }
        }
    }
}

#[test]
fn small_offsets_are_resolved() {
    // Half a cent apart must read half a cent apart.
    let sr = 48000.0;
    for base in [41.203f64, 110.0, 329.63] {
        let mut shown = Vec::new();
        for off in [0.0, 0.5, 1.0] {
            let hz = base * (off / 1200.0f64).exp2();
            let (mut p, shared) = plugin(sr);
            let mut v = defaults();
            v[RESPONSE] = STEADY as f32;
            run(&mut p, &shared, &v, sr, &tone(Wave::Saw, sr, hz, 1.0, 0.3));
            shown.push(cents(shared.scope[SC_HZ].get() as f64, base));
        }
        for (k, s) in shown.iter().enumerate() {
            let want = k as f64 * 0.5;
            assert!((s - want).abs() < 0.2, "{base}: {shown:?}");
        }
    }
}

#[test]
fn the_reading_is_stable() {
    // A steady tone: the shown value moves less than 0.1 cent between updates.
    let sr = 48000.0;
    for resp in [FAST, MEDIUM, STEADY] {
        let (mut p, shared) = plugin(sr);
        let mut v = defaults();
        v[RESPONSE] = resp as f32;
        let x = tone(Wave::Saw, sr, 82.407, 2.0, 0.3);
        let mut lo = f64::MAX;
        let mut hi = f64::MIN;
        for (k, chunk) in x.chunks(1600).enumerate() {
            run(&mut p, &shared, &v, sr, chunk);
            if k as f64 * 1600.0 > 0.8 * sr as f64 {
                let c = cents(shared.scope[SC_HZ].get() as f64, 82.407);
                lo = lo.min(c);
                hi = hi.max(c);
            }
        }
        assert!(hi - lo < 0.1, "response {resp}: {lo} .. {hi}");
    }
}

#[test]
fn the_reading_holds_after_the_note() {
    let sr = 48000.0;
    let (mut p, shared) = plugin(sr);
    let v = defaults();
    run(
        &mut p,
        &shared,
        &v,
        sr,
        &tone(Wave::Pluck, sr, 110.0, 1.0, 0.5),
    );
    assert_eq!(shared.scope[SC_STATE].get(), STATE_LIVE);
    run(&mut p, &shared, &v, sr, &vec![0.0; 48000]);
    assert_eq!(shared.scope[SC_STATE].get(), STATE_HOLD);
    assert!(cents(shared.scope[SC_HZ].get() as f64, 110.0).abs() < 0.5);
    let s = display::shown(&shared).unwrap();
    assert!(!s.live);
    assert_eq!(s.target.midi, 45);
}

#[test]
fn a_new_note_takes_over() {
    let sr = 48000.0;
    let (mut p, shared) = plugin(sr);
    let v = defaults();
    run(
        &mut p,
        &shared,
        &v,
        sr,
        &tone(Wave::Pluck, sr, 110.0, 0.8, 0.5),
    );
    run(
        &mut p,
        &shared,
        &v,
        sr,
        &tone(Wave::Pluck, sr, 146.83, 0.8, 0.5),
    );
    let s = display::shown(&shared).unwrap();
    assert_eq!(s.target.midi, 50, "{}", s.hz);
    assert!(s.target.cents.abs() < 0.5);
}

#[test]
fn the_reference_moves_the_target() {
    let sr = 48000.0;
    let (mut p, shared) = plugin(sr);
    let mut v = defaults();
    v[REFERENCE] = 432.0;
    shared.set(REFERENCE, 432.0);
    run(
        &mut p,
        &shared,
        &v,
        sr,
        &tone(Wave::Saw, sr, 432.0, 1.0, 0.4),
    );
    let s = display::shown(&shared).unwrap();
    assert_eq!(s.target.midi, 69);
    assert!(s.target.cents.abs() < 0.5, "{}", s.target.cents);
    // The same tone against 440: 31.8 cents flat.
    shared.set(REFERENCE, 440.0);
    let s = display::shown(&shared).unwrap();
    assert!((s.target.cents + 31.77).abs() < 0.5, "{}", s.target.cents);
    // And 415 (baroque) makes 440 Hz a semitone and 1.3 cents high: A#4.
    shared.set(REFERENCE, 415.0);
    run(
        &mut p,
        &shared,
        &v,
        sr,
        &tone(Wave::Saw, sr, 440.0, 1.0, 0.4),
    );
    let s = display::shown(&shared).unwrap();
    assert_eq!(s.target.midi, 70);
    assert!((s.target.cents - 1.27).abs() < 0.5, "{}", s.target.cents);
    // Its own A4 at 466 (high baroque).
    shared.set(REFERENCE, 466.0);
    run(
        &mut p,
        &shared,
        &v,
        sr,
        &tone(Wave::Saw, sr, 466.0, 1.0, 0.4),
    );
    let s = display::shown(&shared).unwrap();
    assert_eq!(s.target.midi, 69);
    assert!(s.target.cents.abs() < 0.5);
}

#[test]
fn strings_are_targeted_through_the_plugin() {
    let sr = 44100.0;
    for (tuning, midi, string, off) in [
        ("Guitar Standard", 40, 0usize, 3.0f64),
        ("Guitar Standard", 64, 5, -8.0),
        ("Drop D", 38, 0, 12.0),
        ("Drop A", 33, 0, -4.0),
        ("8-string F#", 30, 0, 2.0),
        ("Bass 5 Standard", 23, 0, -6.0),
        ("Bass Drop A", 21, 0, 5.0),
        ("Bass C Standard", 24, 0, 0.0),
        ("DADGAD", 57, 4, 7.0),
        ("C# Standard", 37, 0, -9.0),
        ("A Standard", 33, 0, 4.0),
        ("Open G", 43, 1, -3.0),
        ("Bass B Standard", 23, 0, 6.0),
    ] {
        let t = NAMES.iter().position(|n| *n == tuning).unwrap();
        let (mut p, shared) = plugin(sr);
        shared.set(TUNING, t as f32);
        let mut v = defaults();
        v[TUNING] = t as f32;
        let hz = note_hz(midi as f32, 440.0) as f64 * (off / 1200.0).exp2();
        run(
            &mut p,
            &shared,
            &v,
            sr,
            &tone(Wave::Pluck, sr, hz, 1.2, 0.5),
        );
        let s = display::shown(&shared).unwrap();
        assert_eq!(s.target.string, Some(string), "{tuning} {midi}");
        assert_eq!(s.target.midi, midi);
        assert!(
            (s.target.cents as f64 - off).abs() < 0.5,
            "{tuning}: {}",
            s.target.cents
        );
    }
}

#[test]
fn pass_through_is_bit_exact_and_mute_silences() {
    let sr = 48000.0;
    let (mut p, shared) = plugin(sr);
    let mut v = defaults();
    let mut noise = niruaudio::dsp::Noise::new(7);
    let x: Vec<f32> = (0..48000).map(|_| noise.next() * 0.7).collect();
    let y = run(&mut p, &shared, &v, sr, &x);
    assert!(x.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits()));
    // Stereo stays stereo, untouched.
    let mut l = x[..512].to_vec();
    let mut r: Vec<f32> = x[512..1024].to_vec();
    p.process(&v, &ctx(&shared, sr), &mut l, &mut r);
    assert!(l
        .iter()
        .zip(&x[..512])
        .all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(r
        .iter()
        .zip(&x[512..1024])
        .all(|(a, b)| a.to_bits() == b.to_bits()));
    // Mute: silent after the 5 ms ramp.
    v[MUTE] = 1.0;
    let y = run(&mut p, &shared, &v, sr, &x);
    assert!(y[480..].iter().all(|s| *s == 0.0));
    assert!(y[..240].iter().any(|s| *s != 0.0), "the mute ramps");
    // The tuner still reads while muted.
    let t = tone(Wave::Saw, sr, 110.0, 1.0, 0.4);
    let y = run(&mut p, &shared, &v, sr, &t);
    assert!(y.iter().all(|s| *s == 0.0));
    assert_eq!(shared.scope[SC_STATE].get(), STATE_LIVE);
    // Unmuted: bit exact again after the ramp.
    v[MUTE] = 0.0;
    let y = run(&mut p, &shared, &v, sr, &x);
    let bad = x[480..]
        .iter()
        .zip(&y[480..])
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert!(bad.is_none(), "differs at {bad:?}");
}

#[test]
fn silence_gives_silence_and_no_reading() {
    for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
        let (mut p, shared) = plugin(sr);
        let y = run(&mut p, &shared, &defaults(), sr, &vec![0.0; sr as usize]);
        assert!(y.iter().all(|s| *s == 0.0));
        assert_eq!(shared.scope[SC_STATE].get(), STATE_NONE);
        // Noise is not a note.
        let mut noise = niruaudio::dsp::Noise::new(3);
        let x: Vec<f32> = (0..sr as usize).map(|_| noise.next() * 0.3).collect();
        run(&mut p, &shared, &defaults(), sr, &x);
        assert_ne!(
            shared.scope[SC_STATE].get(),
            STATE_LIVE,
            "{sr}: noise read as a note"
        );
    }
}

#[test]
fn no_nan_with_extreme_input() {
    for sr in [8000.0, 22050.0, 44100.0, 96000.0, 192000.0] {
        let (mut p, shared) = plugin(sr);
        for v in [
            defaults(),
            PARAMS.iter().map(|p| p.min).collect::<Vec<_>>(),
            PARAMS.iter().map(|p| p.max).collect::<Vec<_>>(),
        ] {
            let n = sr as usize / 2;
            let inputs: [Vec<f32>; 5] = [
                vec![1.0; n],
                (0..n)
                    .map(|i| if i % 2 == 0 { 1e30 } else { -1e30 })
                    .collect(),
                (0..n)
                    .map(|i| if i % 97 == 0 { f32::NAN } else { 0.3 })
                    .collect(),
                (0..n)
                    .map(|i| if i % 50 == 0 { f32::INFINITY } else { 0.0 })
                    .collect(),
                tone(Wave::Saw, sr, 20.0, 0.5, 1.0),
            ];
            for x in inputs {
                run(&mut p, &shared, &v, sr, &x);
                for k in 0..SCOPE_LEN {
                    assert!(shared.scope[k].get().is_finite(), "{sr}: slot {k}");
                }
            }
            // It still reads afterwards.
            let mut v2 = v.clone();
            v2[MUTE] = 0.0;
            run(
                &mut p,
                &shared,
                &v2,
                sr,
                &tone(Wave::Saw, sr, 220.0, 1.0, 0.4),
            );
            let hz = shared.scope[SC_HZ].get() as f64;
            assert!(cents(hz, 220.0).abs() < 1.0, "{sr}: {hz}");
        }
    }
}

#[test]
fn every_factory_preset_loads_with_known_keys() {
    let mut names = Vec::new();
    for text in FACTORY {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = niruaudio::preset::parse_preset(&PARAMS, text, true);
        assert_ne!(p.name, "Untitled");
        assert_ne!(p.category, "User");
        let mut in_params = false;
        for line in text.lines() {
            let l = line.trim();
            if l == "[params]" {
                in_params = true;
                continue;
            }
            if in_params && !l.is_empty() && !l.starts_with('#') {
                let key = l.split('=').next().unwrap().trim();
                let i = niruaudio::param::find(&PARAMS, key)
                    .unwrap_or_else(|| panic!("{}: unknown key {key}", p.name));
                let val = l.split('=').nth(1).unwrap().trim().trim_matches('"');
                assert!(PARAMS[i].parse(val).is_some(), "{}: {key} = {val}", p.name);
            }
        }
        assert!(p.values.iter().all(|v| v.is_finite()));
        names.push(p.name);
    }
    assert_eq!(
        names,
        [
            "Init",
            "Guitar Standard",
            "Drop D",
            "C# Standard",
            "Drop C",
            "B Standard",
            "Baritone B",
            "A Standard",
            "Open G",
            "Bass Standard",
            "Bass B Standard",
            "Bass 5 Standard",
            "Chromatic 432 Hz"
        ]
    );
    let init = niruaudio::preset::parse_preset(&PARAMS, FACTORY[0], true);
    assert_eq!(init.values[TUNING], 0.0);
    assert_eq!(init.values[REFERENCE], 440.0);
    let bass5 = niruaudio::preset::parse_preset(&PARAMS, FACTORY[11], true);
    assert_eq!(NAMES[bass5.values[TUNING] as usize], "Bass 5 Standard");
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    let mut used = vec![false; COUNT];
    let mut rects = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                let r = size * 0.5 + 20.0;
                rects.push(niruaudio::gui::canvas::R::new(
                    x - 40.0,
                    y - r,
                    80.0,
                    2.0 * r,
                ));
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                rects.push(*rect);
            }
            Widget::Display { rect, id } if *id != display::DISP_FRAME => rects.push(*rect),
            _ => {}
        }
        let r = match w {
            Widget::Group { rect, .. } | Widget::Display { rect, .. } => *rect,
            _ => continue,
        };
        assert!(r.x >= 0.0 && r.right() <= spec.width, "{r:?}");
        assert!(r.y >= 52.0 && r.bottom() <= spec.height, "{r:?}");
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(!a.intersects(b), "{a:?} overlaps {b:?}");
        }
    }
    // The inner panes sit on the glass.
    for r in [
        display::NOTE_RECT,
        display::METER_RECT,
        display::STROBE_RECT,
        display::STRINGS_RECT,
    ] {
        let f = display::FRAME_RECT;
        assert!(r.x >= f.x && r.right() <= f.right() && r.y >= f.y && r.bottom() <= f.bottom());
    }
}

#[test]
fn clicking_the_list_picks_a_tuning() {
    let shared = new_shared::<NiruTuner>();
    let ev = niruaudio::gui::editor::MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    let r = display::LIST_RECT;
    assert!(display::mouse(
        display::DISP_LIST,
        ev,
        20.0,
        2.0 + display::ROW_H * 3.5,
        r,
        &shared
    ));
    assert_eq!(shared.get(TUNING), 3.0);
    let up = niruaudio::gui::editor::MouseEvent::Wheel {
        dy: -1.0,
        shift: false,
    };
    display::mouse(display::DISP_LIST, up, 20.0, 10.0, r, &shared);
    assert_eq!(shared.get(TUNING), 4.0);
    assert!(!display::mouse(
        display::DISP_NOTE,
        ev,
        20.0,
        10.0,
        r,
        &shared
    ));
}

#[test]
fn texts() {
    assert_eq!(display::cents_text(12.34), "+12.3");
    assert_eq!(display::cents_text(-0.04), "+0.0");
    assert_eq!(display::cents_text(-0.46), "-0.5");
    assert_eq!(display::cents_text(-250.2), "-250");
    assert_eq!(display::hz_text(110.0), "110.000");
    assert_eq!(display::hz_text(30.8677), "30.8677");
    assert_eq!(display::hz_text(1318.51), "1318.51");
}

#[test]
fn cost_is_low() {
    let sr = 48000.0;
    let (mut p, shared) = plugin(sr);
    let v = defaults();
    let x = tone(Wave::Saw, sr, 82.407, 10.0, 0.3);
    let (mut l, mut r) = (x.clone(), x.clone());
    // The best of three in this thread's CPU time (other tests and
    // programs run at the same time); wall time where it cannot be read.
    let cpu = || -> Option<f64> {
        let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
        Some(s.split_whitespace().next()?.parse::<u64>().ok()? as f64 * 1e-9)
    };
    let mut secs = f64::MAX;
    for _ in 0..3 {
        let (start, c0) = (std::time::Instant::now(), cpu());
        for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            p.process(&v, &ctx(&shared, sr), a, b);
        }
        let used = match (c0, cpu()) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => start.elapsed().as_secs_f64(),
        };
        secs = secs.min(used);
    }
    eprintln!("NIRUTUNER: {:.3} % of a core", secs / 10.0 * 100.0);
    if !cfg!(debug_assertions) {
        assert!(secs < 0.1, "{secs} s for 10 s of audio");
    }
}

#[test]
fn a_moving_frame_is_cheap() {
    let sr = 48000.0;
    let (mut p, shared) = plugin(sr);
    let mut v = defaults();
    v[TUNING] = 1.0;
    shared.set(TUNING, 1.0);
    run(
        &mut p,
        &shared,
        &v,
        sr,
        &tone(Wave::Saw, sr, 110.0 * 1.004, 1.0, 0.3),
    );
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruTuner>(),
        NiruTuner::info(),
        NiruTuner::params(),
        NiruTuner::factory_presets(),
        shared.clone(),
        1.0,
    );
    ed.preview_theme("niru-noir", 1.0);
    ed.tick();
    let mut spent = std::time::Duration::ZERO;
    let frames = 60;
    for k in 0..frames {
        // What 1/30 s of a 7 cent sharp note does.
        shared.scope[SC_HZ].set(110.0 * (7.0 / 1200.0f32).exp2() + k as f32 * 0.001);
        let ph = shared.scope[SC_PHASE].get();
        shared.scope[SC_PHASE].set((ph + 7.0 * STROBE_RATE / 30.0).rem_euclid(1.0));
        let t = std::time::Instant::now();
        let dirty = ed.tick();
        spent += t.elapsed();
        assert!(!dirty.is_empty(), "frame {k} drew nothing");
    }
    let ms = spent.as_secs_f64() * 1000.0 / frames as f64;
    eprintln!("NIRUTUNER: a moving frame takes {ms:.3} ms");
    if !cfg!(debug_assertions) {
        assert!(ms < 1.5, "{ms} ms a frame");
    }
}

#[test]
fn stiff_strings_read_their_fundamental() {
    // Real strings are stiff: partial k sits at k f sqrt(1 + B k^2), a
    // little sharp. The reading must stay with the first partial.
    let sr = 48000.0f32;
    for (hz, b) in [
        (41.203f64, 1e-4f64),
        (30.868, 1.5e-4),
        (82.407, 3e-5),
        (329.63, 2e-5),
    ] {
        let n = (1.2 * sr as f64) as usize;
        let mut x = vec![0.0f64; n];
        let mut k = 1;
        while k as f64 * hz * (1.0 + b * (k * k) as f64).sqrt() < 6000.0 {
            let f = k as f64 * hz * (1.0 + b * (k * k) as f64).sqrt();
            let dec = 1.7 * (1.0 + 0.3 * (k as f64 - 1.0));
            for (i, o) in x.iter_mut().enumerate() {
                let t = i as f64 / sr as f64;
                *o += (TAU * f * t + 0.37 * k as f64).sin() / k as f64 * (-dec * t).exp();
            }
            k += 1;
        }
        let x: Vec<f32> = x.iter().map(|v| (v * 0.2) as f32).collect();
        let mut d = detect::Detector::new(sr);
        let mut last = 0.0;
        for &s in &x {
            if d.push(s) && d.out.voiced {
                last = d.out.hz;
            }
        }
        let first = hz * (1.0 + b).sqrt();
        let e = cents(last, first);
        eprintln!("stiff string {hz} Hz, B {b}: {e:+.3} cents");
        assert!(e.abs() < 0.5, "{hz} Hz, B {b}: {e:+.3} cents");
    }
}

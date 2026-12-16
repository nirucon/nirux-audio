use super::*;
use crate::params::{SRC_BASS, SRC_METAL};

const NAMES: [[&str; 6]; 2] = [
    [
        "Bowed Cymbal",
        "Bowed Gong",
        "Scraped Sheet",
        "Water Rods",
        "Struck Plate",
        "Struck Gong",
    ],
    [
        "Pizzicato",
        "Fingered",
        "Arco",
        "Muted",
        "Night Walk",
        "Deep Arco",
    ],
];

fn play(source: usize, variant: usize) -> Play {
    Play {
        source,
        variant,
        darkness: 0.3,
        motion: 0.3,
        length: 0.5,
        texture: 0.5,
        attack: 0.02,
        decay: 0.3,
        sustain: 1.0,
        release: 0.4,
        octave: 0,
        tune: 0.0,
        bend: 0.0,
        poly: 8,
        glide: 0.0,
        legato: false,
        velocity: 1.0,
        bpm: 120.0,
        beats: 0.0,
        playing: false,
        bar_beats: 4.0,
        seed: 7,
    }
}

fn key_of(source: usize) -> u8 {
    if source == SRC_BASS {
        40
    } else {
        57
    }
}

/// Render `secs` seconds in 64-sample chunks.
fn run(m: &mut Modal, p: &Play, sr: f32, secs: f32, l: &mut Vec<f32>, r: &mut Vec<f32>) {
    let n = (secs * sr) as usize;
    let mut done = 0;
    while done < n {
        let c = (n - done).min(64);
        let mut a = [0.0f32; 64];
        let mut b = [0.0f32; 64];
        m.render(p, &mut a[..c], &mut b[..c]);
        l.extend_from_slice(&a[..c]);
        r.extend_from_slice(&b[..c]);
        done += c;
    }
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Brightness: RMS of the first difference over RMS (rises with the centroid).
fn brightness(x: &[f32]) -> f32 {
    let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    rms(&d) / rms(x).max(1e-12)
}

fn all() -> impl Iterator<Item = (usize, usize)> {
    [SRC_METAL, SRC_BASS]
        .into_iter()
        .flat_map(|s| (0..6).map(move |v| (s, v)))
}

fn name(s: usize, v: usize) -> &'static str {
    NAMES[(s == SRC_BASS) as usize][v]
}

#[test]
fn every_variant_finite_and_bounded_at_four_rates() {
    for sr in [44_100.0f32, 48_000.0, 96_000.0, 192_000.0] {
        for (s, v) in all() {
            let mut p = play(s, v);
            p.darkness = 0.0;
            p.texture = 1.0;
            p.motion = 1.0;
            let mut m = Modal::new(sr);
            let (mut l, mut r) = (Vec::new(), Vec::new());
            let k = key_of(s);
            for (i, kk) in [k, k + 7, k + 12, k + 24, k - 12].iter().enumerate() {
                m.note_on(&p, *kk, 1.0 - 0.1 * i as f32);
            }
            run(&mut m, &p, sr, 0.8, &mut l, &mut r);
            p.bend = 2.0;
            run(&mut m, &p, sr, 0.3, &mut l, &mut r);
            m.notes_off();
            run(&mut m, &p, sr, 0.5, &mut l, &mut r);
            let peak = l.iter().chain(r.iter()).fold(0.0f32, |a, x| {
                assert!(x.is_finite(), "{} at {sr}", name(s, v));
                a.max(x.abs())
            });
            assert!(peak < 3.0, "{} at {sr}: peak {peak}", name(s, v));
            assert!(peak > 1e-3, "{} at {sr}: silent", name(s, v));
        }
    }
}

#[test]
fn strikes_decay_to_idle() {
    for (s, v) in [(SRC_METAL, 4), (SRC_METAL, 5), (SRC_BASS, 0), (SRC_BASS, 3)] {
        let mut p = play(s, v);
        p.length = 0.0;
        let sr = 48_000.0;
        let mut m = Modal::new(sr);
        m.note_on(&p, key_of(s), 1.0);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        run(&mut m, &p, sr, 0.05, &mut l, &mut r);
        assert!(!m.idle());
        // Held: a strike still rings out by itself.
        let mut t = 0.0;
        while !m.idle() && t < 30.0 {
            l.clear();
            r.clear();
            run(&mut m, &p, sr, 0.5, &mut l, &mut r);
            t += 0.5;
        }
        assert!(m.idle(), "{} never idle", name(s, v));
        assert!(t <= m.tail_s(&p) + 1.0, "{}: {t} s", name(s, v));
        // Idle means quiet.
        l.clear();
        r.clear();
        run(&mut m, &p, sr, 0.1, &mut l, &mut r);
        assert!(l.iter().all(|x| *x == 0.0));
    }
}

#[test]
fn bowed_sustains_while_held_then_releases() {
    for (s, v) in [
        (SRC_METAL, 0),
        (SRC_METAL, 1),
        (SRC_METAL, 2),
        (SRC_METAL, 3),
        (SRC_BASS, 2),
        (SRC_BASS, 5),
    ] {
        let mut p = play(s, v);
        p.attack = 0.3;
        p.release = 1.0;
        let sr = 48_000.0;
        let mut m = Modal::new(sr);
        m.note_on(&p, key_of(s), 0.9);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        run(&mut m, &p, sr, 4.0, &mut l, &mut r);
        let early = rms(&l[48_000..72_000]);
        let late = rms(&l[168_000..192_000]);
        assert!(early > 1e-3, "{}: {early}", name(s, v));
        assert!(late > 0.5 * early, "{}: {early} -> {late}", name(s, v));
        m.note_off(&p, key_of(s));
        l.clear();
        r.clear();
        run(&mut m, &p, sr, 2.0, &mut l, &mut r);
        let after = rms(&l[48_000..]);
        assert!(after < 0.1 * late, "{}: {late} -> {after}", name(s, v));
        let mut t = 2.0;
        while !m.idle() && t < 20.0 {
            run(&mut m, &p, sr, 0.5, &mut l, &mut r);
            t += 0.5;
        }
        assert!(m.idle(), "{} still sounding", name(s, v));
    }
}

#[test]
fn velocity_changes_level_and_brightness() {
    for (s, v) in [(SRC_METAL, 4), (SRC_METAL, 5), (SRC_BASS, 0), (SRC_BASS, 4)] {
        let p = play(s, v);
        let sr = 48_000.0;
        let mut res = [(0.0, 0.0); 2];
        for (i, vel) in [0.3f32, 1.0].iter().enumerate() {
            let mut m = Modal::new(sr);
            m.note_on(&p, key_of(s), *vel);
            let (mut l, mut r) = (Vec::new(), Vec::new());
            run(&mut m, &p, sr, 0.5, &mut l, &mut r);
            res[i] = (rms(&l), brightness(&l));
        }
        assert!(res[1].0 > 1.5 * res[0].0, "{} level {res:?}", name(s, v));
        assert!(res[1].1 > 1.05 * res[0].1, "{} bright {res:?}", name(s, v));
    }
}

/// The strongest frequency near `f` (Hann-windowed DFT probe, 0.25 cent steps).
fn peak_near(x: &[f32], sr: f32, f: f32) -> f32 {
    let n = x.len();
    let mut best = (0.0f32, f);
    for c in -200..=200 {
        let fc = f * 2f32.powf(c as f32 * 0.25 / 1200.0);
        let w = std::f64::consts::TAU * fc as f64 / sr as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let h = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
            let a = w * i as f64;
            re += *v as f64 * h * a.cos();
            im += *v as f64 * h * a.sin();
        }
        let mag = (re * re + im * im) as f32;
        if mag > best.0 {
            best = (mag, fc);
        }
    }
    best.1
}

#[test]
fn bass_fundamental_in_tune() {
    let sr = 48_000.0;
    // Muted is a short thump, too short to measure at 41 Hz.
    for v in [0usize, 1, 2, 4, 5] {
        for key in [28u8, 40, 52] {
            let mut p = play(SRC_BASS, v);
            p.motion = 0.0;
            let mut m = Modal::new(sr);
            m.note_on(&p, key, 0.8);
            let (mut l, mut r) = (Vec::new(), Vec::new());
            run(&mut m, &p, sr, 2.0, &mut l, &mut r);
            let f = 440.0 * 2f32.powf((key as f32 - 69.0) / 12.0);
            let got = peak_near(&l[24_000..96_000], sr, f);
            let cents = 1200.0 * (got / f).log2();
            assert!(
                cents.abs() < 5.0,
                "{} key {key}: {cents} cents",
                name(SRC_BASS, v)
            );
        }
    }
    // Tune and octave move it.
    let mut p = play(SRC_BASS, 0);
    p.motion = 0.0;
    p.octave = -1;
    p.tune = 50.0;
    let mut m = Modal::new(sr);
    m.note_on(&p, 52, 0.8);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    run(&mut m, &p, sr, 2.0, &mut l, &mut r);
    let f = 440.0 * 2f32.powf((40.5 - 69.0) / 12.0);
    let cents = 1200.0 * (peak_near(&l[24_000..96_000], sr, f) / f).log2();
    assert!(cents.abs() < 5.0, "tuned: {cents}");
}

#[test]
fn mono_glides_and_returns() {
    let sr = 48_000.0;
    let mut p = play(SRC_BASS, 2);
    p.poly = 1;
    p.glide = 0.05;
    p.motion = 0.0;
    let mut m = Modal::new(sr);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    m.note_on(&p, 40, 0.8);
    run(&mut m, &p, sr, 0.3, &mut l, &mut r);
    m.note_on(&p, 45, 0.8);
    run(&mut m, &p, sr, 1.5, &mut l, &mut r);
    assert_eq!(m.v.iter().filter(|v| v.active()).count(), 1);
    assert_eq!(m.v.iter().find(|v| v.active()).map(|v| v.pitch), Some(45.0));
    let f = 440.0 * 2f32.powf((45.0 - 69.0) / 12.0);
    let n = l.len();
    let cents = 1200.0 * (peak_near(&l[n - 60_000..], sr, f) / f).log2();
    assert!(cents.abs() < 6.0, "glide: {cents}");
    m.note_off(&p, 45);
    run(&mut m, &p, sr, 0.3, &mut l, &mut r);
    assert!(!m.idle());
    assert_eq!(m.v.iter().find(|v| v.active()).map(|v| v.key), Some(40));
}

#[test]
fn stealing_keeps_poly_and_does_not_click() {
    let sr = 48_000.0;
    let mut p = play(SRC_METAL, 4);
    p.poly = 4;
    let mut m = Modal::new(sr);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    for i in 0..12u8 {
        m.note_on(&p, 48 + i, 0.8);
        run(&mut m, &p, sr, 0.05, &mut l, &mut r);
        let sounding = m.v.iter().filter(|v| v.active() && v.steal >= 1.0).count();
        assert!(sounding <= 4);
    }
    // No jump between samples bigger than the strike itself makes.
    let jump = l.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
    assert!(jump < 0.5, "jump {jump}");
}

/// The twelve sit near each other: report RMS and check the spread.
#[test]
fn levels_roughly_matched() {
    let sr = 48_000.0;
    let mut out = Vec::new();
    for (s, v) in all() {
        let p = play(s, v);
        let mut m = Modal::new(sr);
        m.note_on(&p, key_of(s), 0.8);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        run(&mut m, &p, sr, 2.0, &mut l, &mut r);
        let db = 20.0 * (0.5 * (rms(&l) + rms(&r))).max(1e-9).log10();
        let peak = l.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        out.push((name(s, v), db, peak));
    }
    let mut sorted: Vec<f32> = out.iter().map(|o| o.1).collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = sorted[6];
    for (n, db, peak) in &out {
        eprintln!("RMS {n:14} {db:6.1} dBFS  peak {peak:.2}");
    }
    for (n, db, peak) in &out {
        assert!((db - med).abs() < 8.0, "{n}: {db} vs median {med}");
        assert!(*peak < 0.75, "{n}: peak {peak}");
    }
}

/// Never shrill: little energy above 8 kHz, even bright and hard.
#[test]
fn never_shrill() {
    let sr = 48_000.0;
    for (s, v) in all() {
        let mut p = play(s, v);
        p.darkness = 0.0;
        p.texture = 1.0;
        let mut m = Modal::new(sr);
        m.note_on(&p, key_of(s) + 12, 1.0);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        run(&mut m, &p, sr, 1.0, &mut l, &mut r);
        // A steep high-pass (8th-order difference) leaves only the top.
        let mut h = l.clone();
        for _ in 0..8 {
            h = h.windows(2).map(|w| 0.5 * (w[1] - w[0])).collect();
        }
        let ratio = rms(&h) / rms(&l).max(1e-9);
        assert!(ratio < 0.05, "{}: top {ratio}", name(s, v));
    }
}

/// This thread's CPU time in seconds (other tests do not count).
fn thread_cpu() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid timespec to fill.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}

#[test]
fn cost_eight_voices() {
    let sr = 48_000.0;
    let mut worst = 0.0f64;
    for (s, v) in all() {
        let mut p = play(s, v);
        p.length = 1.0;
        // Best of four short runs (other tests share the CPU), each with
        // eight fresh voices so even the shortest variant keeps sounding.
        let mut pct = f64::MAX;
        for _ in 0..4 {
            let mut m = Modal::new(sr);
            for i in 0..8u8 {
                m.note_on(&p, key_of(s) + 3 * i, 0.8);
            }
            let mut a = [0.0f32; 64];
            let mut b = [0.0f32; 64];
            for _ in 0..20 {
                m.render(&p, &mut a, &mut b);
            }
            let chunks = (0.4 * sr / 64.0) as usize;
            let t = thread_cpu();
            for _ in 0..chunks {
                m.render(&p, &mut a, &mut b);
            }
            pct = pct.min((thread_cpu() - t) / 0.4 * 100.0);
            assert!(a.iter().all(|x| x.is_finite()));
            assert_eq!(m.v.iter().filter(|v| v.active()).count(), 8);
        }
        eprintln!("COST {:14} 8 voices {pct:.2} % of a core", name(s, v));
        worst = worst.max(pct);
    }
    // Loose in debug builds; about 1.7 % at worst measured alone, twice
    // that allowed for the tests sharing the cores (hyperthreads).
    let limit = if cfg!(debug_assertions) { 60.0 } else { 4.0 };
    assert!(worst < limit, "worst {worst} %");
}

/// Writes a short WAV per variant (run with --ignored).
#[test]
#[ignore]
fn render_wavs() {
    let dir =
        std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("Projects/.wt-4t/modal-wavs");
    std::fs::create_dir_all(&dir).unwrap();
    let sr = 48_000.0;
    for (s, v) in all() {
        let p = play(s, v);
        let mut m = Modal::new(sr);
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let k = key_of(s);
        let notes: &[(u8, f32)] = if s == SRC_BASS {
            &[
                (k, 0.9),
                (k + 3, 0.6),
                (k + 5, 0.8),
                (k + 7, 0.5),
                (k - 5, 1.0),
            ]
        } else {
            &[(k, 0.9), (k - 7, 0.6), (k + 5, 1.0)]
        };
        let hold = if s == SRC_BASS { 0.6 } else { 2.0 };
        for (key, vel) in notes {
            m.note_on(&p, *key, *vel);
            run(&mut m, &p, sr, hold, &mut l, &mut r);
            m.note_off(&p, *key);
        }
        run(&mut m, &p, sr, 2.0, &mut l, &mut r);
        let file = format!("{}.wav", name(s, v).to_lowercase().replace(' ', "-"));
        // Spectrum sanity: the RMS frequency (from the slope) stays dark.
        let hz = sr / std::f32::consts::PI * (0.5 * brightness(&l)).min(1.0).asin();
        eprintln!(
            "WAV {:14} rms {:6.1} dBFS  rms frequency {hz:5.0} Hz",
            name(s, v),
            20.0 * rms(&l).log10()
        );
        assert!(hz < 2500.0, "{}: {hz} Hz", name(s, v));
        let bytes = niruaudio::wav::write(48_000, 24, false, &[l, r]);
        std::fs::write(dir.join(file), bytes).unwrap();
    }
}

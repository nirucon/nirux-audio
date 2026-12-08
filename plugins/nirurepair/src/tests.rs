use crate::engine::{defaults, Engine, DATA_LEN, D_FRAMES, LATENCY};
use crate::params::*;
use crate::FACTORY;
use niruaudio::preset::parse_preset;
use niruaudio::shared::Shared;

const SR: f32 = 48000.0;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut r = Rng(seed | 1);
    (0..n).map(|_| amp * r.next()).collect()
}

fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / SR).sin())
        .collect()
}

fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(x, y)| x + y).collect()
}

fn shared() -> Shared {
    let mut s = Shared::with_extras(&PARAMS, 0, crate::engine::scope::LEN);
    s.init_data(DATA_LEN);
    s
}

fn run(e: &mut Engine, v: &[f32], sh: Option<&Shared>, x: &[f32]) -> Vec<f32> {
    let (mut a, mut b) = (x.to_vec(), x.to_vec());
    for (cl, cr) in a.chunks_mut(512).zip(b.chunks_mut(512)) {
        e.process(v, sh, cl, cr);
    }
    a
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

/// The level of one frequency (a Goertzel over the whole slice).
fn tone(x: &[f32], f: f32) -> f32 {
    let w = std::f64::consts::TAU * f as f64 / SR as f64;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, s) in x.iter().enumerate() {
        re += *s as f64 * (w * i as f64).cos();
        im += *s as f64 * (w * i as f64).sin();
    }
    (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
}

#[test]
fn defaults_delay_the_input_bit_for_bit() {
    let x = noise(30000, 0.4, 3);
    let mut e = Engine::new(SR);
    let (mut a, mut b) = (x.clone(), x.clone());
    for (k, (cl, cr)) in a.chunks_mut(97).zip(b.chunks_mut(97)).enumerate() {
        e.process(&defaults(), None, cl, cr);
        let _ = k;
    }
    assert!(a[..LATENCY].iter().all(|s| *s == 0.0));
    assert_eq!(&a[LATENCY..], &x[..x.len() - LATENCY]);
    assert_eq!(a, b);
}

#[test]
fn the_reported_latency_holds_with_everything_on() {
    let mut v = defaults();
    v[DENOISE] = 20.0;
    v[HUM] = HUM_50 as f32;
    v[DECLICK] = 50.0;
    v[DEPLOSIVE] = 50.0;
    v[DECLIP] = 1.0;
    // Noise through it: the output lines up with the input LATENCY later
    // (the peak of the cross-correlation).
    let x = noise(48000, 0.3, 5);
    let mut e = Engine::new(SR);
    let y = run(&mut e, &v, None, &x);
    let corr = |lag: usize| -> f32 { (20000..40000).map(|i| y[i] * x[i - lag]).sum() };
    let best = (LATENCY - 300..LATENCY + 300)
        .max_by(|a, b| corr(*a).total_cmp(&corr(*b)))
        .unwrap();
    assert_eq!(best, LATENCY);
}

#[test]
fn learned_noise_comes_down_and_the_music_stays() {
    let sh = shared();
    let mut e = Engine::new(SR);
    let n = noise(5 * 48000, 0.01, 7);
    let mut v = defaults();
    v[LEARN] = 1.0;
    run(&mut e, &v, Some(&sh), &n[..2 * 48000]);
    v[LEARN] = 0.0;
    v[DENOISE] = 30.0;
    let y = run(&mut e, &v, Some(&sh), &n[2 * 48000..]);
    let cut = db(rms(&y[48000..]) / rms(&n[48000..]));
    assert!(cut < -18.0, "noise cut {cut}");
    assert!(sh.data_get(D_FRAMES) > 0);
    // A sine well above the noise keeps its level.
    let s = sine(1000.0, 0.3, 3 * 48000);
    let y = run(&mut e, &v, Some(&sh), &add(&s, &n[..3 * 48000]));
    let keep = db(tone(&y[48000..], 1000.0) / 0.3);
    assert!(keep.abs() < 0.5, "sine {keep}");
}

#[test]
fn the_profile_is_saved_and_restored() {
    let sh = shared();
    let mut e = Engine::new(SR);
    let n = noise(3 * 48000, 0.01, 9);
    let mut v = defaults();
    v[LEARN] = 1.0;
    run(&mut e, &v, Some(&sh), &n[..48000]);
    v[LEARN] = 0.0;
    run(&mut e, &v, Some(&sh), &[0.0; 512]);
    // A new instance on the same saved data cleans at once.
    let mut f = Engine::new(SR);
    v[DENOISE] = 30.0;
    let y = run(&mut f, &v, Some(&sh), &n[48000..]);
    assert!(f.denoise.learned);
    assert!(db(rms(&y[48000..]) / rms(&n[48000..])) < -18.0);
}

#[test]
fn without_a_profile_it_follows_the_floor() {
    let mut e = Engine::new(SR);
    let n = noise(6 * 48000, 0.01, 11);
    let mut v = defaults();
    v[DENOISE] = 20.0;
    let y = run(&mut e, &v, None, &n);
    let cut = db(rms(&y[4 * 48000..]) / rms(&n[4 * 48000..]));
    assert!(cut < -8.0, "{cut}");
}

#[test]
fn hum_goes_and_the_music_stays() {
    for (mode, base) in [(HUM_50, 50.0f32), (HUM_60, 60.0), (HUM_AUTO, 60.0)] {
        let n = 6 * 48000;
        let mut hum = vec![0.0f32; n];
        for h in 1..=6 {
            hum = add(&hum, &sine(base * h as f32, 0.05 / h as f32, n));
        }
        let music = sine(1000.0, 0.3, n);
        let x = add(&hum, &music);
        let mut v = defaults();
        v[HUM] = mode as f32;
        v[HARMONICS] = 5.0;
        let mut e = Engine::new(SR);
        let y = run(&mut e, &v, None, &x);
        let tail = &y[4 * 48000..];
        for h in 1..=6 {
            let f = base * h as f32;
            let cut = db(tone(tail, f) / (0.05 / h as f32));
            assert!(cut < -25.0, "mode {mode} {f} Hz: {cut}");
        }
        let keep = db(tone(tail, 1000.0) / 0.3);
        assert!(keep.abs() < 0.2, "mode {mode}: 1 kHz {keep}");
    }
}

#[test]
fn clicks_are_removed_and_clean_audio_is_untouched() {
    let n = 2 * 48000;
    // A tone with a 10 ms fade-in.
    let clean: Vec<f32> = sine(440.0, 0.3, n)
        .iter()
        .enumerate()
        .map(|(i, s)| s * (i as f32 / 480.0).min(1.0))
        .collect();
    let mut v = defaults();
    v[DECLICK] = 70.0;
    v[DECRACKLE] = 50.0;
    // A pure tone: nothing is found, the output is the input delayed.
    let mut e = Engine::new(SR);
    let y = run(&mut e, &v, None, &clean);
    assert_eq!(&y[LATENCY..], &clean[..n - LATENCY]);
    // Clicks every 100 ms.
    let mut x = clean.clone();
    for k in 1..19 {
        let i = k * 4800 + 37;
        x[i] += if k % 2 == 0 { 0.6 } else { -0.6 };
        x[i + 1] += 0.3;
    }
    let mut e = Engine::new(SR);
    let y = run(&mut e, &v, None, &x);
    let err = |y: &[f32]| {
        let d: Vec<f32> = y[LATENCY..]
            .iter()
            .zip(&clean[..n - LATENCY])
            .map(|(a, b)| a - b)
            .collect();
        rms(&d)
    };
    let before = {
        let d: Vec<f32> = x.iter().zip(&clean).map(|(a, b)| a - b).collect();
        rms(&d)
    };
    assert!(db(err(&y) / before) < -20.0, "{}", db(err(&y) / before));
}

#[test]
fn clipped_peaks_are_drawn_again() {
    let n = 48000;
    let clean = sine(200.0, 1.4, n);
    let x: Vec<f32> = clean.iter().map(|s| s.clamp(-1.0, 1.0)).collect();
    let mut v = defaults();
    v[DECLIP] = 1.0;
    v[CLIP_LEVEL] = 0.0;
    let mut e = Engine::new(SR);
    let y = run(&mut e, &v, None, &x);
    let err = |y: &[f32], off: usize| {
        let d: Vec<f32> = y[off + 4800..]
            .iter()
            .zip(&clean[4800..n - off])
            .map(|(a, b)| a - b)
            .collect();
        rms(&d)
    };
    let gain = db(err(&y, LATENCY) / err(&x, 0));
    assert!(gain < -6.0, "{gain}");
    assert!(y.iter().fold(0.0f32, |m, s| m.max(s.abs())) > 1.1);
}

#[test]
fn plosives_come_down_and_steady_bass_does_not() {
    let n = 3 * 48000;
    let voice = sine(2000.0, 0.1, n);
    // A steady bass line: left alone.
    let bass = sine(80.0, 0.3, n);
    let mut v = defaults();
    v[DEPLOSIVE] = 80.0;
    let mut e = Engine::new(SR);
    let y = run(&mut e, &v, None, &add(&voice, &bass));
    let keep = db(tone(&y[2 * 48000..], 80.0) / 0.3);
    assert!(keep > -1.0, "steady bass {keep}");
    // A 60 ms low burst over the voice (a P): turned down.
    let mut x = voice.clone();
    let pop = sine(60.0, 0.6, 2880);
    for (i, p) in pop.iter().enumerate() {
        let env = (std::f32::consts::PI * i as f32 / 2880.0).sin();
        x[48000 + i] += p * env;
    }
    let mut e = Engine::new(SR);
    let y = run(&mut e, &v, None, &x);
    let o = 48000 + LATENCY;
    let cut = db(tone(&y[o..o + 2880], 60.0) / tone(&x[48000..48000 + 2880], 60.0));
    assert!(cut < -6.0, "plosive {cut}");
    let voice_keep = db(tone(&y[o + 9600..o + 48000], 2000.0) / 0.1);
    assert!(voice_keep.abs() < 0.3, "voice {voice_keep}");
}

#[test]
fn delta_is_what_was_removed() {
    let n = 4 * 48000;
    let x = add(&sine(50.0, 0.1, n), &sine(1000.0, 0.3, n));
    let mut v = defaults();
    v[HUM] = HUM_50 as f32;
    let mut e = Engine::new(SR);
    let wet = run(&mut e, &v, None, &x);
    v[DELTA] = 1.0;
    let mut e = Engine::new(SR);
    let delta = run(&mut e, &v, None, &x);
    for i in 48000..n {
        let sum = wet[i] + delta[i];
        assert!((sum - x[i - LATENCY]).abs() < 1e-5, "{i}");
    }
    // The delta is mostly the hum.
    assert!(db(tone(&delta[2 * 48000..], 50.0) / 0.1) > -1.0);
    let left = db(tone(&delta[2 * 48000..], 1000.0) / 0.3);
    // The hum notches shift the phase a little away from the hum.
    assert!(left < -28.0, "{left}");
}

#[test]
fn switches_do_not_click() {
    let x = sine(1000.0, 0.5, 4 * 48000);
    let mut e = Engine::new(SR);
    let mut v = defaults();
    let (mut a, mut b) = (x.clone(), x.clone());
    for (k, (cl, cr)) in a.chunks_mut(2400).zip(b.chunks_mut(2400)).enumerate() {
        match k % 5 {
            0 => v[HUM] = ((v[HUM] as usize + 1) % HUM_MODES.len()) as f32,
            1 => v[DENOISE] = if v[DENOISE] > 0.0 { 0.0 } else { 20.0 },
            2 => v[DELTA] = 1.0 - v[DELTA],
            3 => v[HARMONICS] = if v[HARMONICS] > 5.0 { 0.0 } else { 11.0 },
            _ => v[DEPLOSIVE] = if v[DEPLOSIVE] > 0.0 { 0.0 } else { 100.0 },
        }
        e.process(&v, None, cl, cr);
    }
    let mut step = 0.0f32;
    for w in a[LATENCY + 4800..].windows(2) {
        step = step.max((w[1] - w[0]).abs());
    }
    // The sine moves 0.065 per sample at most.
    assert!(step < 0.14, "{step}");
}

#[test]
fn silence_in_gives_silence_out_for_every_preset() {
    let z = vec![0.0f32; 48000];
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let mut e = Engine::new(SR);
        let y = run(&mut e, &p.values, None, &z);
        assert!(y.iter().all(|s| *s == 0.0), "{}", p.name);
    }
}

#[test]
fn presets_load_and_are_named() {
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        assert!(
            !p.name.is_empty() && names.insert(p.name.clone()),
            "{}",
            p.name
        );
    }
}

#[test]
fn parameters_have_keys_short_names_and_help() {
    for p in PARAMS.iter() {
        assert!(!p.key.is_empty() && p.short.len() <= 8, "{}", p.key);
        assert!(
            !p.help.is_empty() && p.help.len() <= 40,
            "{}: {}",
            p.key,
            p.help
        );
    }
}

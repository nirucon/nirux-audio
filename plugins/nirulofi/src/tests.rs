// The loops run over mode ids, which are also parameter values.
#![allow(clippy::needless_range_loop)]

use super::*;
use crate::engine::Engine;
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::dsp::{db_to_gain, gain_to_db, Noise};
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;

const SR: f32 = 48000.0;

fn preset(i: usize) -> Vec<f32> {
    parse_preset(&PARAMS, FACTORY[i], true).values
}

/// Everything off: the medium, the speaker, the sampler, the glitches.
fn neutral() -> Vec<f32> {
    let mut v = defaults();
    v[MEDIUM] = M_OFF as f32;
    v[SPEAKER] = S_OFF as f32;
    v[NOISE] = PARAMS[NOISE].min;
    v
}

fn medium(m: usize, age: f32, drift: f32) -> Vec<f32> {
    let mut v = neutral();
    v[MEDIUM] = m as f32;
    v[AGE] = age;
    v[DRIFT] = drift;
    v
}

fn playing(beat: f64) -> Transport {
    Transport {
        playing: true,
        tempo: 120.0,
        beats: Some(beat),
        ..Default::default()
    }
}

/// Run stereo input through a fresh engine at `sr` in blocks of 256, with
/// the transport moving along. Checks the output is finite.
fn run_sr(sr: f32, v: &[f32], l: &[f32], r: &[f32], tr: Transport) -> (Vec<f32>, Vec<f32>) {
    let mut e = Engine::new(sr);
    run_engine(&mut e, sr, v, l, r, tr)
}

fn run_engine(
    e: &mut Engine,
    sr: f32,
    v: &[f32],
    l: &[f32],
    r: &[f32],
    tr: Transport,
) -> (Vec<f32>, Vec<f32>) {
    // Like the kit's Instance: denormals flush to zero.
    let _guard = niruaudio::dsp::DenormalGuard::new();
    let (mut l, mut r) = (l.to_vec(), r.to_vec());
    let mut start = 0;
    while start < l.len() {
        let end = (start + 256).min(l.len());
        let mut t = tr;
        if let Some(b) = t.beats {
            t.beats = Some(b + start as f64 / sr as f64 * t.bpm() / 60.0);
        }
        e.process(v, &t, 0, &mut l[start..end], &mut r[start..end], None);
        start = end;
    }
    for (a, b) in l.iter().zip(&r) {
        assert!(a.is_finite() && b.is_finite());
    }
    (l, r)
}

fn run(v: &[f32], x: &[f32]) -> Vec<f32> {
    run_sr(SR, v, x, x, Transport::default()).0
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    gain_to_db(x)
}

fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (TAU * f * i as f32 / SR).sin())
        .collect()
}

fn noise(n: usize, amp: f32, seed: u32) -> Vec<f32> {
    let mut g = Noise::new(seed);
    (0..n).map(|_| amp * g.next()).collect()
}

/// Something like music at about -18 dBFS RMS: pink-ish noise, a bass
/// tone with harmonics and drum hits.
fn program(n: usize) -> Vec<f32> {
    let mut g = Noise::new(9);
    let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
    (0..n)
        .map(|i| {
            let w = g.next();
            b0 = 0.997 * b0 + 0.029 * w;
            b1 = 0.985 * b1 + 0.032 * w;
            b2 = 0.95 * b2 + 0.048 * w;
            let pink = (b0 + b1 + b2 + 0.02 * w) * 0.9;
            let t = i as f32 / SR;
            let bass: f32 = (1..6)
                .map(|k| (TAU * 110.0 * k as f32 * t).sin() / k as f32)
                .sum();
            let beat = (i % 24000) as f32 / SR;
            let hit = (-beat * 30.0).exp() * (TAU * 70.0 * beat).sin();
            0.35 * pink + 0.07 * bass + 0.3 * hit
        })
        .collect()
}

/// The loudness-weighted RMS in dB (the BS.1770 K-weighting: a high-pass
/// at 38 Hz and a +4 dB shelf above 1.7 kHz), so a band-limited medium
/// is matched by ear and not by its missing bass.
fn kdb(x: &[f32]) -> f32 {
    use niruaudio::dsp::{Biquad, Shape};
    let mut hp = Biquad::default();
    hp.design(Shape::HighPass, SR, 38.0, 0.5, 0.0);
    let mut sh = Biquad::default();
    sh.design(Shape::HighShelf, SR, 1681.0, 0.71, 4.0);
    let y: Vec<f32> = x.iter().map(|v| sh.tick(hp.tick(*v))).collect();
    db(rms(&y[4800.min(y.len() / 2)..]))
}

/// The frequency of a tone from its zero crossings.
fn zc_hz(x: &[f32]) -> f32 {
    let mut first = None;
    let mut last = 0;
    let mut count = 0;
    for i in 1..x.len() {
        if x[i - 1] <= 0.0 && x[i] > 0.0 {
            if first.is_none() {
                first = Some(i);
            } else {
                count += 1;
            }
            last = i;
        }
    }
    match first {
        Some(f) if last > f => count as f32 * SR / (last - f) as f32,
        _ => 0.0,
    }
}

/// The level of `f` in `x` (Goertzel), as an amplitude.
fn tone_amp(x: &[f32], f: f32, sr: f32) -> f32 {
    let w = TAU * f / sr;
    let k = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s0 = v as f64 + k as f64 * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let p = s1 * s1 + s2 * s2 - k as f64 * s1 * s2;
    (2.0 * p.max(0.0).sqrt() / x.len() as f64) as f32
}

/// Average spectrum in half-octave bands from 63 Hz to 16 kHz, in dB.
fn bands_db(x: &[f32]) -> Vec<f32> {
    let n = 2048;
    let fft = Fft::new(n);
    let win = hann(n);
    let mut acc = vec![0.0f64; n / 2];
    let mut frames = 0;
    let mut buf = vec![Complex::ZERO; n];
    let mut start = 0;
    while start + n <= x.len() {
        for i in 0..n {
            buf[i] = Complex::new(x[start + i] * win[i], 0.0);
        }
        fft.forward(&mut buf);
        for (k, a) in acc.iter_mut().enumerate() {
            *a += buf[k].norm_sqr() as f64;
        }
        frames += 1;
        start += n;
    }
    let mut out = Vec::new();
    let mut f = 63.0f32;
    while f < 16000.0 {
        let (lo, hi) = (f / 2f32.powf(0.25), f * 2f32.powf(0.25));
        let (a, b) = (
            (lo / SR * n as f32) as usize,
            ((hi / SR * n as f32) as usize).max((lo / SR * n as f32) as usize + 1),
        );
        let e: f64 = acc[a..b.min(n / 2)].iter().sum::<f64>() / frames.max(1) as f64;
        out.push(10.0 * (e + 1e-12).log10() as f32);
        f *= 2f32.sqrt();
    }
    out
}

/// Thread CPU time in seconds (busy machines do not inflate it).
fn thread_cpu() -> f64 {
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|ns| ns * 1e-9)
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0)
        })
}

// ------------------------------------------------------------ basics

#[test]
fn silence_in_gives_silence_out_without_noise() {
    let x = vec![0.0f32; 96000];
    for i in 0..FACTORY.len() {
        let mut v = preset(i);
        v[NOISE] = PARAMS[NOISE].min;
        let (l, r) = run_sr(SR, &v, &x, &x, playing(0.0));
        let peak = l.iter().chain(&r).fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak < 1e-6, "preset {i}: {peak}");
        assert!(!NiruLofi::self_noise(&v));
    }
}

#[test]
fn the_noise_bed_plays_from_silence_and_says_so() {
    let x = vec![0.0f32; 96000];
    for m in 1..MEDIA.len() {
        let mut v = medium(m, 50.0, 30.0);
        v[NOISE] = 0.0;
        v[NOISE_MODE] = NM_ALWAYS as f32;
        assert!(NiruLofi::self_noise(&v));
        let y = run(&v, &x);
        let level = db(rms(&y[24000..]));
        eprintln!("noise bed {:>10}: {level:+.1} dBFS RMS", MEDIA[m]);
        assert!((-75.0..-25.0).contains(&level), "{}: {level}", MEDIA[m]);
        // Noise follows the knob.
        v[NOISE] = -20.0;
        let quiet = db(rms(&run(&v, &x)[24000..]));
        assert!(
            (level - quiet - 20.0).abs() < 2.0,
            "{}: {level} {quiet}",
            MEDIA[m]
        );
    }
}

// ------------------------------------------------------------ noise mode

/// The largest step from one sample to the next.
fn max_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn noise_mode_defaults_to_follow() {
    assert_eq!(PARAMS[NOISE_MODE].default as usize, NM_FOLLOW);
    assert_eq!(defaults()[NOISE_MODE] as usize, NM_FOLLOW);
    assert_eq!(NOISE_MODES[NM_FOLLOW], "Follow");
    assert_eq!(NOISE_MODES[NM_ALWAYS], "Always");
    // Saved states and presets without the key get Follow.
    let old =
        "# Old\nname = \"Old\"\ncategory = \"Start\"\n\n[params]\nmedium = \"Vinyl\"\nnoise = 0\n";
    let p = parse_preset(&PARAMS, old, true);
    assert_eq!(p.values[NOISE_MODE] as usize, NM_FOLLOW);
    assert_eq!(preset(0)[NOISE_MODE] as usize, NM_FOLLOW);
    let mut v = medium(M_VINYL, 50.0, 30.0);
    v[NOISE] = 0.0;
    assert!(!NiruLofi::self_noise(&v));
    v[NOISE_MODE] = NM_ALWAYS as f32;
    assert!(NiruLofi::self_noise(&v));
}

#[test]
fn follow_fades_the_bed_out_after_the_input_stops() {
    // A second of program, then silence: the bed holds 1 s, fades over
    // 2 s and the output is silent by 3.5 s after the input stopped.
    let mut x = program(48000);
    x.extend(vec![0.0; 48000 * 5]);
    let quiet_at = 48000;
    let mut cases: Vec<(String, Vec<f32>)> = (1..MEDIA.len())
        .map(|m| {
            let mut v = medium(m, 50.0, 30.0);
            v[NOISE] = 0.0;
            (MEDIA[m].to_string(), v)
        })
        .collect();
    for t in FACTORY {
        let p = parse_preset(&PARAMS, t, true);
        let mut v = p.values;
        v[NOISE_MODE] = NM_FOLLOW as f32;
        cases.push((p.name, v));
    }
    for (name, v) in &cases {
        assert!(!NiruLofi::self_noise(v), "{name}");
        let (l, r) = run_sr(SR, v, &x, &x, playing(0.0));
        let late = quiet_at + (3.5 * SR) as usize;
        let peak = l[late..]
            .iter()
            .chain(&r[late..])
            .fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak < 1e-6, "{name}: {peak} after 3.5 s");
        // (The codec's bed is sparse clicks, too few to measure here; the
        // walkie keeps its own carrier hiss while the bed holds its
        // squelch open, then closes with its tail.)
        let kind = v[MEDIUM] as usize;
        let walkie = v[SPEAKER] as usize == S_WALKIE;
        if kind != M_OFF && kind != M_CODEC && !walkie && v[NOISE] > PARAMS[NOISE].min + 0.01 {
            // Still there in the hold (no pumping between phrases) ...
            let hold = &l[quiet_at + 24000..quiet_at + 44000];
            assert!(db(rms(hold)) > -100.0, "{name}: no bed in the hold");
            // ... and fading smoothly, not cut: half way through the fade
            // it is still audible, a quarter of the way from the end less.
            let mid = db(rms(&l[quiet_at + 96000 - 2400..quiet_at + 96000 + 2400]));
            let end = db(rms(&l[quiet_at + 132000 - 2400..quiet_at + 132000 + 2400]));
            assert!(mid > end + 6.0, "{name}: {mid} {end}");
        }
    }
}

#[test]
fn follow_brings_the_bed_back_quickly_without_a_click() {
    let n0 = 48000 * 5;
    for m in [M_VINYL, M_SHELLAC, M_AM, M_SHORTWAVE, M_FILM, M_VHS] {
        let mut v = medium(m, 50.0, 0.0);
        v[NOISE] = 0.0;
        // A quiet tone (-54 dBFS) after five seconds of silence: above the
        // follower's threshold, too small to step by itself.
        let mut x = vec![0.0f32; n0];
        x.extend(sine(100.0, 0.002, 48000));
        let mut e = Engine::new(SR);
        let (y, _) = run_engine(&mut e, SR, &v, &x, &x, playing(0.0));
        assert!(e.follow_gain() > 0.999);
        // Silent before, the bed back within 100 ms.
        assert!(db(rms(&y[n0 - 4800..n0])) < -120.0, "{}", MEDIA[m]);
        v[NOISE_MODE] = NM_ALWAYS as f32;
        let (full, _) = run_sr(SR, &v, &x, &x, playing(0.0));
        let back = db(rms(&y[n0 + 4800..n0 + 24000]));
        let steady = db(rms(&full[n0 + 4800..n0 + 24000]));
        // (The machines' clatter and hum pick up at another phase.)
        assert!((back - steady).abs() < 2.5, "{}: {back} {steady}", MEDIA[m]);
        // A fade, not a switch: the first 2 ms are well under the bed and
        // no step is larger than the bed's own steps in a steady second.
        let first = db(rms(&y[n0..n0 + 96]));
        assert!(first < steady - 12.0, "{}: {first} {steady}", MEDIA[m]);
        // Around the onset the steps are a fraction of the bed's own (a
        // switch would jump at once); later the bed's own hits and pops.
        let own = max_step(&full[n0 + 4800..n0 + 48000]);
        let onset = max_step(&y[n0 - 480..n0 + 480]);
        assert!(onset < own * 0.25, "{}: {onset} {own}", MEDIA[m]);
        let jump = max_step(&y[n0 - 480..n0 + 4800]);
        assert!(jump < own * 1.3, "{}: {jump} {own}", MEDIA[m]);
    }
}

#[test]
fn always_keeps_the_bed_in_silence() {
    let x = vec![0.0f32; 48000 * 6];
    for m in 1..MEDIA.len() {
        let mut v = medium(m, 50.0, 30.0);
        v[NOISE] = 0.0;
        v[NOISE_MODE] = NM_ALWAYS as f32;
        let y = run(&v, &x);
        let early = db(rms(&y[24000..72000]));
        let late = db(rms(&y[48000 * 5..]));
        assert!(early > -80.0 && late > -100.0, "{}: {early}", MEDIA[m]);
        // The codec's bed is sparse bit-error clicks, the rest is steady.
        if m != M_CODEC {
            assert!((early - late).abs() < 3.0, "{}: {early} {late}", MEDIA[m]);
        }
    }
}

#[test]
fn the_kit_lets_a_following_bed_sleep_and_wakes_it() {
    use niruaudio::plugin::{Instance, Status};
    let mut v = medium(M_VINYL, 60.0, 30.0);
    v[NOISE] = 0.0;
    for mode in [NM_FOLLOW, NM_ALWAYS] {
        v[NOISE_MODE] = mode as f32;
        let shared = niruaudio::plugin::new_shared::<NiruLofi>();
        for (i, x) in v.iter().enumerate() {
            shared.set(i, *x);
        }
        let mut inst = Instance::<NiruLofi>::new(shared);
        inst.activate(SR, 512);
        let mut block = |x: &[f32]| -> (Status, Vec<f32>) {
            let mut il = x.to_vec();
            let mut ir = x.to_vec();
            il.resize(512, 0.0);
            ir.resize(512, 0.0);
            let (mut ol, mut or) = (vec![0.0f32; 512], vec![0.0f32; 512]);
            let st = unsafe {
                inst.process(
                    &[il.as_ptr(), ir.as_ptr()],
                    &[ol.as_mut_ptr(), or.as_mut_ptr()],
                    512,
                    Transport::default(),
                    &mut std::iter::empty(),
                )
            };
            (st, ol)
        };
        let prog = program(48000);
        for c in prog.chunks(512) {
            block(c);
        }
        // Silence: the bed's hold and fade, then two silent seconds.
        let silence = [0.0f32; 512];
        let mut slept_at = None;
        let mut last_sound = 0.0f32;
        for k in 0..(48000 * 8 / 512) {
            let (st, y) = block(&silence);
            if st == Status::Silent && slept_at.is_none() {
                slept_at = Some(k * 512);
            }
            if y.iter().any(|s| s.abs() > 1e-6) {
                last_sound = (k * 512) as f32 / SR;
                assert!(slept_at.is_none(), "sound after sleeping");
            }
        }
        if mode == NM_ALWAYS {
            assert!(slept_at.is_none(), "Always must stay awake");
            continue;
        }
        let slept = slept_at.expect("Follow sleeps") as f32 / SR;
        assert!(last_sound > 1.5 && last_sound < 3.5, "{last_sound}");
        assert!(slept > last_sound + 1.9 && slept < 6.0, "{slept}");
        // Waking: the input comes back, and so does the bed, from a fade.
        let tone = sine(100.0, 0.002, 48000 / 2);
        let mut out = Vec::new();
        for c in tone.chunks(512) {
            let (st, y) = block(c);
            assert_eq!(st, Status::Sound);
            out.extend(y);
        }
        assert!(db(rms(&out[4800..24000])) > -75.0);
        assert!(max_step(&out[..4800]) < 0.05);
    }
}

#[test]
fn the_noise_never_repeats() {
    // 1 s windows of a 12 s noise bed: no two are alike at zero lag.
    for m in [M_VINYL, M_SHELLAC, M_AM, M_SHORTWAVE, M_FILM, M_VHS] {
        let mut v = medium(m, 60.0, 30.0);
        v[NOISE] = 0.0;
        v[NOISE_MODE] = NM_ALWAYS as f32;
        let y = run(&v, &vec![0.0; 12 * 48000]);
        let w: Vec<&[f32]> = y.chunks_exact(48000).skip(1).collect();
        for i in 0..w.len() {
            for j in i + 1..w.len() {
                let (mut ab, mut aa, mut bb) = (0.0f64, 0.0f64, 0.0f64);
                for (a, b) in w[i].iter().zip(w[j]) {
                    ab += (a * b) as f64;
                    aa += (a * a) as f64;
                    bb += (b * b) as f64;
                }
                let c = ab / (aa * bb).sqrt().max(1e-20);
                // Mains hum and the film's clatter are periodic on purpose;
                // the rest must not be.
                assert!(c < 0.6, "{} windows {i} and {j}: {c}", MEDIA[m]);
            }
        }
    }
}

#[test]
fn a_reset_plays_the_same_render_again() {
    let x = program(48000 * 2);
    for i in 0..FACTORY.len() {
        let v = preset(i);
        let mut e = Engine::new(SR);
        let (a, _) = run_engine(&mut e, SR, &v, &x, &x, playing(0.0));
        e.reset();
        let (b, _) = run_engine(&mut e, SR, &v, &x, &x, playing(0.0));
        assert!(a == b, "preset {i}");
    }
}

#[test]
fn stable_at_every_rate_and_extreme() {
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        let n = (sr * 1.5) as usize;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.9 * (TAU * 97.0 * i as f32 / sr).sin())
            .collect();
        for m in 0..MEDIA.len() {
            for s in 0..SPEAKERS.len() {
                for hi in [false, true] {
                    let mut v = defaults();
                    for (i, p) in PARAMS.iter().enumerate() {
                        v[i] = if hi { p.max } else { p.min };
                    }
                    v[MEDIUM] = m as f32;
                    v[SPEAKER] = s as f32;
                    v[OUTPUT] = 0.0;
                    v[MIX] = 100.0;
                    v[AMOUNT] = 100.0;
                    v[RATE] = if hi { 1000.0 } else { RATE_OFF };
                    let (l, r) = run_sr(sr, &v, &x, &x, playing(0.0));
                    let peak = l.iter().chain(&r).fold(0.0f32, |a, b| a.max(b.abs()));
                    assert!(peak < 1.5, "{sr} {m} {s} {hi}: {peak}");
                }
            }
        }
    }
}

#[test]
fn amount_zero_is_nearly_clean() {
    let x = program(48000);
    for m in 0..MEDIA.len() {
        for s in [S_OFF, S_PHONE, S_MEGAPHONE, S_CABINET] {
            let mut v = medium(m, 70.0, 70.0);
            v[SPEAKER] = s as f32;
            v[DRIVE] = 80.0;
            v[BITS] = 8.0;
            v[RATE] = 6000.0;
            v[AMOUNT] = 0.0;
            let y = run(&v, &x);
            let d = db(rms(&y) / rms(&x));
            assert!(d.abs() < 0.5, "{} {}: {d:+.2} dB", MEDIA[m], SPEAKERS[s]);
            let a = bands_db(&x);
            let b = bands_db(&y);
            let worst = a
                .iter()
                .zip(&b)
                .map(|(p, q)| (p - q).abs())
                .fold(0.0, f32::max);
            assert!(worst < 1.5, "{} {}: {worst} dB", MEDIA[m], SPEAKERS[s]);
        }
    }
}

#[test]
fn changing_medium_or_speaker_does_not_click() {
    let n = 48000 * 4;
    let x = sine(200.0, 0.5, n);
    let mut e = Engine::new(SR);
    let (mut l, mut r) = (x.clone(), x.clone());
    let mut start = 0;
    let mut k = 0;
    while start < n {
        let mut v = neutral();
        v[MEDIUM] = ((k / 40) % MEDIA.len()) as f32;
        v[SPEAKER] = ((k / 57) % SPEAKERS.len()) as f32;
        let end = (start + 256).min(n);
        e.process(
            &v,
            &Transport::default(),
            0,
            &mut l[start..end],
            &mut r[start..end],
            None,
        );
        start = end;
        k += 1;
    }
    let step = l
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(step < 0.25, "largest step {step}");
}

// ------------------------------------------------------------ media

#[test]
fn vinyl_age_dulls_the_top_and_drift_warps_the_pitch() {
    let x = noise(96000, 0.2, 4);
    let new = bands_db(&run(&medium(M_VINYL, 0.0, 0.0), &x));
    let old = bands_db(&run(&medium(M_VINYL, 100.0, 0.0), &x));
    let top = new.len() - 2;
    assert!(new[top] - old[top] > 6.0, "{} {}", new[top], old[top]);
    assert!((new[6] - old[6]).abs() < 1.5, "the middle stays");
    // Warp: the pitch of a 1 kHz tone swings at the turn rate.
    let tone = sine(1000.0, 0.3, 48000 * 4);
    let swing = |d: f32| {
        let y = run(&medium(M_VINYL, 0.0, d), &tone);
        let f: Vec<f32> = y[9600..].chunks(4800).map(zc_hz).collect();
        f.iter().fold(0.0f32, |a, b| a.max(*b)) - f.iter().fold(9e9f32, |a, b| a.min(*b))
    };
    let (still, warped) = (swing(0.0), swing(100.0));
    assert!(still < 1.0 && warped > 4.0, "{still} {warped}");
}

#[test]
fn shellac_is_mono_and_narrow() {
    let x = noise(96000, 0.2, 5);
    let r = noise(96000, 0.2, 6);
    let (yl, yr) = run_sr(
        SR,
        &medium(M_SHELLAC, 40.0, 20.0),
        &x,
        &r,
        Transport::default(),
    );
    // After the 30 ms fade in from Off.
    assert!(yl[4800..]
        .iter()
        .zip(&yr[4800..])
        .all(|(a, b)| (a - b).abs() < 1e-6));
    // The change per band against the input: 63, 89, 126 Hz ... the
    // 1 kHz band is index 8, the 8 kHz band index 14.
    let b: Vec<f32> = bands_db(&yl[4800..])
        .iter()
        .zip(bands_db(&x[4800..]))
        .map(|(o, i)| o - i)
        .collect();
    assert!(b[8] - b[0] > 20.0, "lows {}", b[8] - b[0]);
    assert!(b[8] - b[14] > 20.0, "highs {}", b[8] - b[14]);
}

#[test]
fn am_radio_compresses_like_a_broadcast() {
    let v = medium(M_AM, 0.0, 0.0);
    let soft = db(rms(
        &run(&v, &sine(800.0, db_to_gain(-30.0), 48000))[24000..]
    ));
    let loud = db(rms(&run(&v, &sine(800.0, db_to_gain(-6.0), 48000))[24000..]));
    let spread = loud - soft;
    assert!(spread < 14.0, "24 dB in becomes {spread} dB out");
}

#[test]
fn shortwave_mistunes_by_the_reported_shift() {
    let x = sine(1000.0, 0.3, 48000 * 2);
    let v = medium(M_SHORTWAVE, 100.0, 0.0);
    let mut e = Engine::new(SR);
    let (y, _) = run_engine(&mut e, SR, &v, &x, &x, Transport::default());
    let shift = e.medium().shift_hz;
    assert!((shift - 12.0).abs() < 0.01, "{shift}");
    let f = zc_hz(&y[24000..]);
    assert!((f - 1012.0).abs() < 1.5, "{f}");
    // Drift makes it wander.
    let v = medium(M_SHORTWAVE, 0.0, 100.0);
    let y = run(&v, &sine(1000.0, 0.3, 48000 * 6));
    let f: Vec<f32> = y[48000..].chunks(12000).map(zc_hz).collect();
    let swing = f.iter().fold(0.0f32, |a, b| a.max(*b)) - f.iter().fold(9e9f32, |a, b| a.min(*b));
    assert!(swing > 5.0, "{f:?}");
}

#[test]
fn the_codec_drops_bands_and_packets() {
    let x = program(48000 * 3);
    let v = medium(M_CODEC, 100.0, 0.0);
    let mut e = Engine::new(SR);
    let (y, _) = run_engine(&mut e, SR, &v, &x, &x, Transport::default());
    let m = e.medium();
    assert!(m.lost_history.count_ones() > 0, "packets were lost");
    // Frames sound different from the input: the warble and the holes.
    let diff: Vec<f32> = x.iter().zip(&y).map(|(a, b)| a - b).collect();
    assert!(db(rms(&diff) / rms(&x)) > -12.0);
    // Clean at Age 0: nothing lost, gains near one.
    let mut e = Engine::new(SR);
    let _ = run_engine(
        &mut e,
        SR,
        &medium(M_CODEC, 0.0, 0.0),
        &x,
        &x,
        Transport::default(),
    );
    assert_eq!(e.medium().lost_history, 0);
}

#[test]
fn film_and_vhs_have_their_machines_in_the_noise() {
    let x = vec![0.0f32; 96000];
    let mut v = medium(M_VHS, 50.0, 0.0);
    v[NOISE] = 0.0;
    v[NOISE_MODE] = NM_ALWAYS as f32;
    let y = run(&v, &x);
    let whine = tone_amp(&y[24000..], 15625.0, SR);
    let buzz = tone_amp(&y[24000..], 150.0, SR);
    assert!(whine > 3e-4 && buzz > 1e-4, "{whine} {buzz}");
    let mut v = medium(M_FILM, 50.0, 0.0);
    v[NOISE] = 0.0;
    v[NOISE_MODE] = NM_ALWAYS as f32;
    let y = run(&v, &x);
    assert!(tone_amp(&y[24000..], 15625.0, SR) < whine * 0.1);
    assert!(tone_amp(&y[24000..], 50.0, SR) > 1e-3, "projector hum");
}

#[test]
fn film_flutters_at_the_frame_rate() {
    let x = sine(2000.0, 0.3, 48000 * 2);
    let y = run(&medium(M_FILM, 0.0, 100.0), &x);
    // Flutter at 24 Hz shows as sidebands 24 Hz either side.
    let side = tone_amp(&y[24000..], 2024.0, SR) + tone_amp(&y[24000..], 1976.0, SR);
    let y0 = run(&medium(M_FILM, 0.0, 0.0), &x);
    let side0 = tone_amp(&y0[24000..], 2024.0, SR) + tone_amp(&y0[24000..], 1976.0, SR);
    assert!(side > 4.0 * side0 && side > 1e-3, "{side} {side0}");
}

// ------------------------------------------------------------ sampler

#[test]
fn the_sampler_aliases_without_filters_and_not_with_them() {
    let x = sine(15000.0, 0.5, 48000);
    let mut v = neutral();
    v[RATE] = 8000.0;
    v[AA] = AA_NONE as f32;
    let raw = run(&v, &x);
    // 15 kHz held at 8 kHz folds to 1 kHz.
    let alias = tone_amp(&raw[4800..], 1000.0, SR);
    assert!(alias > 0.2, "{alias}");
    v[AA] = AA_CLEAN as f32;
    let clean = run(&v, &x);
    assert!(rms(&clean[4800..]) < 0.01, "{}", rms(&clean[4800..]));
}

#[test]
fn bits_quantise_to_the_step() {
    let x = sine(441.0, 0.5, 48000);
    let mut v = neutral();
    v[BITS] = 8.0; // "4"
    assert_eq!(BIT_NAMES[8], "4");
    let y = run(&v, &x);
    let err: Vec<f32> = x.iter().zip(&y).map(|(a, b)| a - b).collect();
    let e = rms(&err[4800..]);
    // A step of 1/8: the error is about step / sqrt(12).
    assert!((0.025..0.05).contains(&e), "{e}");
    // Every sample sits on the grid.
    assert!(y[4800..]
        .iter()
        .all(|s| ((s * 8.0) - (s * 8.0).round()).abs() < 1e-4));
}

// ------------------------------------------------------------ speakers

fn speaker(s: usize, drive: f32) -> Vec<f32> {
    let mut v = neutral();
    v[SPEAKER] = s as f32;
    v[DRIVE] = drive;
    v
}

#[test]
fn the_phone_keeps_only_the_voice_band() {
    let v = speaker(S_PHONE, 0.0);
    // The tone itself (the line's mu-law grain stays as noise).
    let at = |f: f32| db(tone_amp(&run(&v, &sine(f, 0.1, 48000))[9600..], f, SR));
    let (lo, mid) = (at(100.0), at(1000.0));
    // Above the line nothing of the tone gets through, aliased or not.
    let hi = db(rms(&run(&v, &sine(6000.0, 0.1, 48000))[9600..]) * 2f32.sqrt());
    assert!(mid - lo > 18.0, "{lo} {mid}");
    assert!(mid - hi > 18.0, "{hi} {mid}");
}

#[test]
fn every_speaker_is_a_band_with_a_voice() {
    let x = noise(96000, 0.1, 12);
    let mut seen: Vec<Vec<f32>> = Vec::new();
    for s in 1..SPEAKERS.len() {
        let b = bands_db(&run(&speaker(s, 30.0), &x));
        let peak = b.iter().fold(-200.0f32, |a, v| a.max(*v));
        assert!(peak - b[0] > 12.0, "{}: no low cut", SPEAKERS[s]);
        for (j, o) in seen.iter().enumerate() {
            let d = b
                .iter()
                .zip(o)
                .map(|(p, q)| (p - q).abs())
                .fold(0.0, f32::max);
            assert!(d > 3.0, "{} is like {}", SPEAKERS[s], SPEAKERS[j + 1]);
        }
        seen.push(b);
    }
}

#[test]
fn drive_adds_harmonics() {
    for s in 1..SPEAKERS.len() {
        let x = sine(500.0, 0.3, 48000);
        let h = |d: f32| {
            let y = run(&speaker(s, d), &x);
            let f = tone_amp(&y[9600..], 500.0, SR);
            let h3 = tone_amp(&y[9600..], 1500.0, SR) + tone_amp(&y[9600..], 1000.0, SR);
            h3 / f.max(1e-9)
        };
        let (clean, dirty) = (h(0.0), h(100.0));
        assert!(
            dirty > clean * 2.0 && dirty > 0.03,
            "{}: {clean} {dirty}",
            SPEAKERS[s]
        );
    }
}

#[test]
fn the_walkie_closes_with_a_squelch_tail() {
    let mut x = sine(700.0, 0.3, 24000);
    x.extend(vec![0.0; 72000]);
    let mut v = speaker(S_WALKIE, 40.0);
    v[NOISE] = 0.0;
    let y = run(&v, &x);
    // The tail starts 150 ms after the voice and lasts about 170 ms.
    let tail = db(rms(&y[24000 + 9600..24000 + 15800]));
    let after = db(rms(&y[24000 + 24000..]));
    assert!(tail > -45.0, "{tail}");
    assert!(after < -100.0, "{after}");
    v[NOISE] = PARAMS[NOISE].min;
    let y = run(&v, &x);
    assert!(db(rms(&y[24000 + 9600..24000 + 15800])) < -80.0);
}

#[test]
fn rattle_buzzes_on_loud_lows_only() {
    let mut v = speaker(S_POCKET, 30.0);
    v[RATTLE] = 100.0;
    let hi_band = |y: &[f32]| {
        let mut f = crate::dsp::Lp1::default();
        f.set(SR, 3000.0);
        let h: Vec<f32> = y.iter().map(|s| f.hp(*s)).collect();
        rms(&h[9600..])
    };
    let loud = hi_band(&run(&v, &sine(80.0, 0.9, 48000)));
    let quiet = hi_band(&run(&v, &sine(80.0, 0.02, 48000)));
    v[RATTLE] = 0.0;
    let none = hi_band(&run(&v, &sine(80.0, 0.9, 48000)));
    assert!(loud > none * 2.0, "{loud} {none}");
    assert!(quiet < loud * 0.05, "{quiet} {loud}");
}

// ------------------------------------------------------------ glitches

#[test]
fn glitches_on_the_grid_repeat_exactly_and_follow_the_seed() {
    let x = program(48000 * 4);
    let mut v = neutral();
    v[STUTTER] = 60.0;
    v[STRETCH] = 40.0;
    v[DROPOUT] = 40.0;
    v[GRID] = 4.0; // 1/16
    let mut e = Engine::new(SR);
    let (a, _) = run_engine(&mut e, SR, &v, &x, &x, playing(8.0));
    assert!(e.breaks().count > 10, "{}", e.breaks().count);
    let (b, _) = run_sr(SR, &v, &x, &x, playing(8.0));
    assert_eq!(a, b, "the same song position plays the same glitches");
    v[SEED] = 5.0;
    let (c, _) = run_sr(SR, &v, &x, &x, playing(8.0));
    assert_ne!(a, c);
    // Glitches start on the grid: a sixteenth at 120 bpm is 6000 samples.
    let diff: Vec<usize> = a
        .iter()
        .zip(&x)
        .enumerate()
        .filter(|(_, (p, q))| (*p - *q).abs() > 1e-4)
        .map(|(i, _)| i)
        .collect();
    let first = diff[0];
    assert!(first % 6000 < 48, "first change at {first}");
}

#[test]
fn free_glitches_repeat_from_a_reset() {
    let x = program(48000 * 3);
    let mut v = neutral();
    v[STUTTER] = 50.0;
    v[DROPOUT] = 50.0;
    v[STRETCH] = 50.0;
    let a = run(&v, &x);
    let b = run(&v, &x);
    assert_eq!(a, b);
    assert!(a.iter().zip(&x).any(|(p, q)| (p - q).abs() > 1e-3));
    // Dropouts are silent.
    let mut v = neutral();
    v[DROPOUT] = 100.0;
    let y = run(&v, &sine(300.0, 0.5, 48000 * 3));
    let holes = y.chunks(480).filter(|c| rms(c) < 1e-4).count();
    assert!(holes > 5, "{holes}");
}

#[test]
fn stutter_repeats_a_slice() {
    let x: Vec<f32> = (0..48000 * 2)
        .map(|i| (i % 4801) as f32 / 4801.0 - 0.5)
        .collect();
    let mut v = neutral();
    v[STUTTER] = 100.0;
    v[GRID] = 2.0; // 1/4: 24000 samples
    let mut e = Engine::new(SR);
    let (y, _) = run_engine(&mut e, SR, &v, &x, &x, playing(0.0));
    assert!(e.breaks().count >= 2);
    // Inside a stutter step the output repeats with the slice period.
    let seg = &y[24000 + 400..48000 - 400];
    let mut best = (0usize, f32::MAX);
    for p in [3000usize, 6000, 12000] {
        let d: f32 = seg[..seg.len() - p]
            .iter()
            .zip(&seg[p..])
            .take(2000)
            .map(|(a, b)| (a - b).abs())
            .sum();
        if d < best.1 {
            best = (p, d);
        }
    }
    assert!(best.1 < 2000.0 * 0.02, "{best:?}");
}

// ------------------------------------------------------------ presets

#[test]
fn factory_presets_are_complete_and_unique() {
    assert!((20..=30).contains(&FACTORY.len()));
    let mut names = std::collections::HashSet::new();
    for text in FACTORY {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        assert!(!text.contains('\u{2013}') && !text.contains('\u{2014}'));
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
                    x >= PARAMS[i].min && x <= PARAMS[i].max,
                    "{}: {k} = {v} out of range",
                    p.name
                );
            }
        }
    }
    assert_eq!(parse_preset(&PARAMS, FACTORY[0], true).name, "Init");
    for name in [
        "Numbers Station",
        "1930s Gramophone",
        "Payphone Ghost",
        "Broken Sampler Drums",
        "Dead Channel",
        "Shellac Choir",
        "Megaphone Sermon",
        "Haunted Radio Pad",
    ] {
        assert!(names.contains(name), "{name}");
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
}

#[test]
fn presets_keep_the_bed_under_the_music() {
    // Where the noise is the point the bed plays always; everywhere else
    // it follows the input and sits at least 20 dB under the program.
    let always = [
        "Last Transmission",
        "Haunted Radio Pad",
        "Dead Channel",
        "Numbers Station",
        "Late Night AM",
        "Signal from the Crypt",
    ];
    let x = program(48000 * 3);
    let z = vec![0.0f32; 48000 * 3];
    for t in FACTORY {
        let p = parse_preset(&PARAMS, t, true);
        let mode = p.values[NOISE_MODE] as usize;
        let want = if always.contains(&p.name.as_str()) {
            NM_ALWAYS
        } else {
            NM_FOLLOW
        };
        assert_eq!(mode, want, "{}", p.name);
        if mode == NM_ALWAYS {
            continue;
        }
        let mut v = p.values.clone();
        v[NOISE_MODE] = NM_ALWAYS as f32;
        let (y, _) = run_sr(SR, &v, &x, &x, playing(0.0));
        let (b, _) = run_sr(SR, &v, &z, &z, playing(0.0));
        let gap = kdb(&y[48000..]) - kdb(&b[48000..]);
        eprintln!("{:>26}: the bed {gap:.1} dB under the program", p.name);
        assert!(gap >= 20.0, "{}: {gap:.1} dB", p.name);
    }
}

/// Each preset's output on the program, measured.
fn preset_outputs() -> Vec<(String, Vec<f32>)> {
    let x = program(48000 * 4);
    FACTORY
        .iter()
        .map(|t| {
            let p = parse_preset(&PARAMS, t, true);
            let (y, _) = run_sr(SR, &p.values, &x, &x, playing(0.0));
            (p.name, y)
        })
        .collect()
}

#[test]
fn media_and_speakers_keep_the_level() {
    let x = program(48000 * 3);
    let k_in = kdb(&x);
    let mut bad = Vec::new();
    for m in 1..MEDIA.len() {
        for age in [0.0, 40.0, 80.0] {
            let y = run(&medium(m, age, 30.0), &x);
            let level = kdb(&y) - k_in;
            eprintln!("medium {:>10} age {age:>3}: {level:+.1} dB", MEDIA[m]);
            if level.abs() > 2.5 {
                bad.push(format!("{} {age}: {level:+.1}", MEDIA[m]));
            }
        }
    }
    for s in 1..SPEAKERS.len() {
        for drive in [0.0, 30.0, 80.0] {
            let y = run(&speaker(s, drive), &x);
            let level = kdb(&y) - k_in;
            eprintln!(
                "speaker {:>10} drive {drive:>3}: {level:+.1} dB",
                SPEAKERS[s]
            );
            if level.abs() > 2.5 {
                bad.push(format!("{} {drive}: {level:+.1}", SPEAKERS[s]));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn presets_are_level_matched_and_distinct() {
    let x = program(48000 * 4);
    let in_db = kdb(&x);
    let outs = preset_outputs();
    let mut bad = Vec::new();
    let mut feats = Vec::new();
    let tones: Vec<f32> = sine(440.0, 0.25, 48000 * 2)
        .iter()
        .zip(sine(2700.0, 0.12, 48000 * 2))
        .map(|(a, b)| a + b)
        .collect();
    for (name, y) in &outs {
        let level = kdb(y) - in_db;
        eprintln!("{name:>26}: {level:+.1} dB");
        if level.abs() > 2.0 {
            bad.push(format!("{name}: {level:+.1} dB"));
        }
        // The spectrum and how the level moves (glitches, fades).
        let mut f = bands_db(y);
        let frames: Vec<f32> = y.chunks(4800).map(|c| db(rms(c)).max(-80.0)).collect();
        let mean = frames.iter().sum::<f32>() / frames.len() as f32;
        let var = frames.iter().map(|v| (v - mean).abs()).sum::<f32>() / frames.len() as f32;
        f.push(var * 3.0);
        // Two steady tones show grit, aliasing and noise floors.
        let p = parse_preset(&PARAMS, FACTORY[feats.len()], true);
        let (t, _) = run_sr(SR, &p.values, &tones, &tones, playing(0.0));
        f.extend(bands_db(&t[9600..]).iter().map(|v| v.max(-30.0)));
        feats.push((name.clone(), f));
    }
    assert!(bad.is_empty(), "{bad:#?}");
    let mut alike = Vec::new();
    for i in 0..feats.len() {
        for j in i + 1..feats.len() {
            let d = feats[i]
                .1
                .iter()
                .zip(&feats[j].1)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            if d <= 3.0 {
                alike.push(format!("{} and {} ({d:.1} dB)", feats[i].0, feats[j].0));
            }
        }
    }
    assert!(alike.is_empty(), "{alike:#?}");
}

// ------------------------------------------------------------ editor

#[test]
fn parameters_have_keys_short_names_and_help() {
    let mut keys = std::collections::HashSet::new();
    for p in PARAMS.iter() {
        assert!(keys.insert(p.key), "{}", p.key);
        assert!(p.short.len() <= 8, "{}", p.short);
        assert!(p
            .key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'));
        assert!(
            !p.help.is_empty() && p.help.len() < 40,
            "{}: {}",
            p.key,
            p.help
        );
        assert!(!p.help.contains('\u{2013}') && !p.help.contains('\u{2014}'));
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
                R::new(x - 30.0, y - size * 0.5 - 17.0, 60.0, size + 34.0)
            }
            Widget::Switch { param, rect, .. } => {
                used[*param] = true;
                R::new(rect.x, rect.y - 15.0, rect.w, rect.h + 15.0)
            }
            Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                *rect
            }
            Widget::Display { rect, .. } => *rect,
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
    // Group titles sit in the top 16 px of a group, above the knob labels.
    for w in &spec.widgets {
        if let Widget::Group { rect, .. } = w {
            let title = R::new(rect.x, rect.y, 120.0, 16.0);
            for b in &boxes {
                assert!(
                    !title.intersects(b),
                    "the {rect:?} title is covered by {b:?}"
                );
            }
        }
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
}

#[test]
fn the_display_explains_every_spot() {
    let shared = niruaudio::plugin::new_shared::<NiruLofi>();
    let rect = display::RECT;
    for m in 0..MEDIA.len() {
        for s in 0..SPEAKERS.len() {
            shared.set(MEDIUM, m as f32);
            shared.set(SPEAKER, s as f32);
            let mut y = 2.0;
            while y < rect.h - 2.0 {
                let mut x = 4.0;
                while x < rect.w - 4.0 {
                    let t = display::help(x, y, rect, &shared).expect("help everywhere");
                    assert!(t.len() < 40, "{t}");
                    assert!(!t.contains('\u{2013}') && !t.contains('\u{2014}'));
                    x += 9.0;
                }
                y += 7.0;
            }
        }
    }
}

#[test]
fn the_plugin_fills_the_scope() {
    let shared = niruaudio::plugin::new_shared::<NiruLofi>();
    let v = preset(2);
    for (i, x) in v.iter().enumerate() {
        shared.set(i, *x);
    }
    let mut p = NiruLofi::new(SR, 512, shared.clone());
    let x = program(48000);
    let (mut l, mut r) = (x.clone(), x.clone());
    for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        let ctx = Context {
            transport: playing(0.0),
            shared: &shared,
            sample_rate: SR,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        p.process(&v, &ctx, a, b);
    }
    assert!(shared.scope[engine::scope::POS].get() > 50.0);
    assert!(shared.scope[engine::scope::LEVEL].get() > 0.01);
    let wave = (0..engine::scope::WAVE_LEN)
        .map(|k| shared.scope[engine::scope::WAVE + k].get().abs())
        .fold(0.0f32, f32::max);
    assert!(wave > 0.05);
    let _ = display::cached_pictures();
}

// ------------------------------------------------------------ cost

#[test]
fn cost_is_low() {
    let secs = 3.0;
    let x = program((secs * SR) as usize);
    let measure = |v: &[f32]| -> f64 {
        let mut best = f64::MAX;
        for _ in 0..3 {
            let mut e = Engine::new(SR);
            let t = thread_cpu();
            let _ = run_engine(&mut e, SR, v, &x, &x, playing(0.0));
            best = best.min(thread_cpu() - t);
        }
        best / secs as f64 * 100.0
    };
    let mut worst = 0.0f64;
    for m in 0..MEDIA.len() {
        let mut v = medium(m, 60.0, 60.0);
        v[NOISE] = 0.0;
        let pct = measure(&v);
        eprintln!("NIRULOFI medium {:>10}: {pct:.2} % of a core", MEDIA[m]);
        worst = worst.max(pct);
    }
    for s in 1..SPEAKERS.len() {
        let mut v = speaker(s, 60.0);
        v[RATTLE] = 50.0;
        let pct = measure(&v);
        eprintln!("NIRULOFI speaker {:>10}: {pct:.2} % of a core", SPEAKERS[s]);
    }
    // Everything at once: sampler, glitches, shortwave and the walkie.
    let mut v = medium(M_SHORTWAVE, 60.0, 60.0);
    v[NOISE] = 0.0;
    v[SPEAKER] = S_WALKIE as f32;
    v[RATTLE] = 50.0;
    v[BITS] = 3.0;
    v[RATE] = 22000.0;
    v[AA] = AA_CLEAN as f32;
    v[STUTTER] = 50.0;
    v[STRETCH] = 50.0;
    v[GRID] = 3.0;
    let all = measure(&v);
    eprintln!("NIRULOFI everything on: {all:.2} % of a core");
    for i in 0..FACTORY.len() {
        let pct = measure(&preset(i));
        eprintln!(
            "NIRULOFI preset {:>26}: {pct:.2} %",
            parse_preset(&PARAMS, FACTORY[i], true).name
        );
        worst = worst.max(pct);
    }
    if !cfg!(debug_assertions) {
        assert!(worst < 2.0, "heaviest {worst:.2} %");
        assert!(all < 3.0, "everything {all:.2} %");
    }
}

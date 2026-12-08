//! NIRUDIST's tests: silence, stability, each circuit doing what it
//! claims, aliasing, auto level, presets (complete, level-matched,
//! distinct), the editor and the cost.
// Modes and qualities are numbered: indexing reads clearer than zips.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::circuits;
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::dsp::{db_to_gain, gain_to_db, Noise};
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

const SR: f32 = 48000.0;

fn preset(i: usize) -> Vec<f32> {
    parse_preset(&PARAMS, FACTORY[i], true).values
}

fn values(mode: usize, drive: f32, ch: f32, tone: f32) -> Vec<f32> {
    let mut v = defaults();
    v[MODE] = mode as f32;
    v[DRIVE] = drive;
    v[CHARACTER] = ch;
    v[TONE] = tone;
    v
}

fn plugin(sr: f32, v: &[f32]) -> (NiruDist, Arc<Shared>) {
    let shared = niruaudio::plugin::new_shared::<NiruDist>();
    shared.sample_rate.set(sr);
    for (i, x) in v.iter().enumerate() {
        shared.set(i, *x);
    }
    let p = NiruDist::new(sr, 512, shared.clone());
    (p, shared)
}

/// Run `l`, `r` through the plugin in blocks of 256; checks finite output.
fn run_stereo(p: &mut NiruDist, s: &Shared, v: &[f32], l: &mut [f32], r: &mut [f32]) {
    let rate = s.sample_rate.get();
    let mut start = 0;
    while start < l.len() {
        let end = (start + 256).min(l.len());
        let ctx = Context {
            transport: Transport::default(),
            shared: s,
            sample_rate: rate,
            notes: &[],
            block_offset: 0,
            sidechain: None,
        };
        p.process(v, &ctx, &mut l[start..end], &mut r[start..end]);
        start = end;
    }
    for (a, b) in l.iter().zip(r.iter()) {
        assert!(a.is_finite() && b.is_finite());
    }
}

/// Mono `input` on both channels; returns the left output.
fn run_at(sr: f32, v: &[f32], input: &[f32]) -> Vec<f32> {
    let (mut p, s) = plugin(sr, v);
    let mut l = input.to_vec();
    let mut r = input.to_vec();
    run_stereo(&mut p, &s, v, &mut l, &mut r);
    l
}

fn run(v: &[f32], input: &[f32]) -> Vec<f32> {
    run_at(SR, v, input)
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

/// Scale `x` to an RMS level in dBFS.
fn to_rms(mut x: Vec<f32>, dbfs: f32) -> Vec<f32> {
    let k = db_to_gain(dbfs) / rms(&x).max(1e-12);
    for v in x.iter_mut() {
        *v *= k;
    }
    x
}

/// A plucked note: a decaying sum of harmonics (1/k) up to `top` Hz.
fn pluck(out: &mut [f32], start: usize, f: f32, amp: f32, decay_s: f32, top: f32) {
    let len = out.len() - start;
    let harmonics = ((top / f) as usize).max(1);
    for (i, o) in out[start..].iter_mut().enumerate().take(len) {
        let t = i as f32 / SR;
        let env = (-t / decay_s).exp() * (1.0 - (-t * 400.0).exp());
        let mut s = 0.0;
        for k in 1..=harmonics {
            let kf = k as f32;
            s += (TAU * f * kf * t + kf * 0.7).sin() / kf * (-(kf - 1.0) * t * 2.0).exp();
        }
        *o += amp * env * s;
    }
}

/// Guitar-like: power chords on E and A, then a held note, at -18 dBFS RMS.
fn guitar(n: usize) -> Vec<f32> {
    let mut x = vec![0.0; n];
    let notes = [(82.41, 0), (110.0, 1), (98.0, 2), (82.41, 3)];
    for &(f, k) in notes.iter() {
        let s = k * n / 4;
        if s < n {
            let end = ((k + 1) * n / 4).min(n);
            let mut seg = vec![0.0; end - s];
            for (fr, a) in [(f, 1.0), (f * 1.5, 0.8), (f * 2.0, 0.6)] {
                pluck(&mut seg, 0, fr, a, 0.9, 4000.0);
            }
            x[s..end].copy_from_slice(&seg);
        }
    }
    let mut noise = Noise::new(9);
    for v in x.iter_mut() {
        *v += 0.0003 * noise.next();
    }
    to_rms(x, -18.0)
}

/// Bass-like: low notes with harmonics, -18 dBFS RMS.
fn bass_line(n: usize) -> Vec<f32> {
    let mut x = vec![0.0; n];
    for (k, f) in [41.2f32, 55.0, 49.0, 41.2].iter().enumerate() {
        let s = k * n / 4;
        let end = ((k + 1) * n / 4).min(n);
        let mut seg = vec![0.0; end - s];
        pluck(&mut seg, 0, *f, 1.0, 1.2, 2500.0);
        x[s..end].copy_from_slice(&seg);
    }
    to_rms(x, -18.0)
}

/// Drum hits: a kick (falling sine) and a snare (noise and a tone), -18 dBFS RMS.
fn drums(n: usize) -> Vec<f32> {
    let mut x = vec![0.0; n];
    let mut noise = Noise::new(5);
    let beat = (SR * 0.25) as usize;
    let mut k = 0;
    while k * beat < n {
        let s = k * beat;
        for i in 0..beat.min(n - s) {
            let t = i as f32 / SR;
            x[s + i] += if k % 2 == 0 {
                let f = 50.0 + 90.0 * (-t * 30.0).exp();
                (TAU * f * t).sin() * (-t * 12.0).exp()
            } else {
                (noise.next() * 0.7 + 0.5 * (TAU * 190.0 * t).sin()) * (-t * 25.0).exp()
            };
        }
        k += 1;
    }
    to_rms(x, -18.0)
}

/// A voice-like buzz with vowel formants, -20 dBFS RMS.
fn voice(n: usize) -> Vec<f32> {
    let mut x = vec![0.0; n];
    for (i, o) in x.iter_mut().enumerate() {
        let t = i as f32 / SR;
        let f0 = 140.0 * (1.0 + 0.02 * (TAU * 5.0 * t).sin());
        let mut s = 0.0;
        for k in 1..40 {
            let f = f0 * k as f32;
            let formant = |c: f32, bw: f32| 1.0 / (1.0 + ((f - c) / bw).powi(2));
            let a =
                formant(700.0, 150.0) + 0.6 * formant(1200.0, 200.0) + 0.3 * formant(2600.0, 300.0);
            s += a * (TAU * f0 * k as f32 * t).sin() / k as f32;
        }
        let env = 0.6 + 0.4 * (TAU * 1.5 * t).sin().abs();
        *o = s * env;
    }
    to_rms(x, -20.0)
}

/// A synth drone: two detuned saws, -18 dBFS RMS.
fn drone(n: usize) -> Vec<f32> {
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let saw = |f: f32| 2.0 * ((f * t).fract()) - 1.0;
            saw(65.4) + saw(65.9) + 0.5 * saw(130.8)
        })
        .collect();
    to_rms(x, -18.0)
}

/// The test signal that suits a preset category.
fn signal_for(category: &str, n: usize) -> Vec<f32> {
    match category {
        "Bass" => bass_line(n),
        "Drums" => drums(n),
        "Vocals" => voice(n),
        "Synth" => drone(n),
        "Bus" => {
            let g = guitar(n);
            let d = drums(n);
            to_rms(g.iter().zip(&d).map(|(a, b)| a + b).collect(), -18.0)
        }
        _ => guitar(n),
    }
}

/// Power spectrum (Hann, `n` points) of the tail of `x`.
fn power(x: &[f32], n: usize) -> Vec<f32> {
    let fft = Fft::new(n);
    let w = hann(n);
    let s = &x[x.len() - n..];
    let mut b: Vec<Complex> = s
        .iter()
        .zip(&w)
        .map(|(v, w)| Complex::new(v * w, 0.0))
        .collect();
    fft.forward(&mut b);
    b[..n / 2].iter().map(|c| c.norm_sqr()).collect()
}

/// The level in dB of the band `lo..hi` Hz of a power spectrum.
fn band_db(p: &[f32], n: usize, lo: f32, hi: f32) -> f32 {
    let bin = SR / n as f32;
    let a = ((lo / bin) as usize).max(1);
    let b = ((hi / bin) as usize).min(p.len() - 1).max(a + 1);
    10.0 * (p[a..b].iter().map(|v| *v as f64).sum::<f64>().max(1e-30)).log10() as f32
}

/// The amplitude of a sinusoid at `f` (power near its bin, Hann).
fn tone_db(p: &[f32], n: usize, f: f32) -> f32 {
    let bin = SR / n as f32;
    let k = (f / bin).round() as usize;
    band_db(
        p,
        n,
        (k.saturating_sub(2)) as f32 * bin,
        (k + 3) as f32 * bin,
    )
}

#[test]
fn silence_in_gives_silence_out() {
    for i in 0..FACTORY.len() {
        let v = preset(i);
        let out = run(&v, &vec![0.0; 48000]);
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak < 1e-12, "preset {i}: {peak}");
    }
    for m in 0..MODES.len() {
        let mut v = values(m, 100.0, 100.0, 100.0);
        v[LOW_KEEP] = 200.0;
        let out = run(&v, &vec![0.0; 24000]);
        assert!(out.iter().all(|x| x.abs() < 1e-12), "{}", MODES[m]);
    }
}

#[test]
fn stable_at_all_rates_and_extremes() {
    let mut noise = Noise::new(3);
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        let n = (sr * 0.5) as usize;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / sr;
                (TAU * 55.0 * t).sin() * 0.9 + 0.1 * noise.next()
            })
            .collect();
        for m in 0..MODES.len() {
            for (d, c, t) in [(100.0, 100.0, 100.0), (100.0, 0.0, 0.0), (0.0, 100.0, 50.0)] {
                for q in 0..3 {
                    let mut v = values(m, d, c, t);
                    v[QUALITY] = q as f32;
                    v[PRE_MID] = 12.0;
                    v[POST_LOW] = 12.0;
                    v[LOW_KEEP] = 400.0;
                    v[LOW_LEVEL] = 6.0;
                    v[TIGHT] = 800.0;
                    let y = run_at(sr, &v, &x);
                    let peak = y.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                    // Every boost at its top adds up, but nothing runs away.
                    assert!(peak < 60.0, "{} at {sr}: {peak}", MODES[m]);
                }
            }
        }
    }
}

/// Every mode turns a clean sine into something else, and the modes
/// differ from each other.
#[test]
fn every_mode_distorts_and_modes_differ() {
    let n = 16384;
    let x = sine(220.0, 0.2, 48000);
    let mut profiles: Vec<Vec<f32>> = Vec::new();
    for m in 0..MODES.len() {
        let mut v = values(m, 60.0, 60.0, 60.0);
        v[AUTO_LEVEL] = 0.0;
        let y = run(&v, &x);
        let p = power(&y, n);
        let f1 = tone_db(&p, n, 220.0);
        let total = band_db(&p, n, 20.0, 20000.0);
        // Everything that is not the fundamental, relative to all.
        let rest = 10.0
            * (10f32.powf(total / 10.0) - 10f32.powf(f1 / 10.0))
                .max(1e-30)
                .log10();
        let thd = rest - total;
        eprintln!("{:10} THD+N {thd:6.1} dB", MODES[m]);
        // The Mix circuits are gentle on purpose (still clearly audible).
        let need = if m >= M_MIX_TAPE { -40.0 } else { -30.0 };
        assert!(thd > need, "{} hardly distorts: {thd}", MODES[m]);
        // Octave bands from 110 Hz to 14 kHz, relative to the total.
        let mut prof: Vec<f32> = (0..7)
            .map(|k| {
                let lo = 110.0 * 2f32.powi(k);
                band_db(&p, n, lo, lo * 2.0) - total
            })
            .collect();
        // The first harmonics, relative to the fundamental.
        for h in 2..6 {
            prof.push((tone_db(&p, n, 220.0 * h as f32) - f1).max(-80.0));
        }
        for (j, o) in profiles.iter().enumerate() {
            let d = prof
                .iter()
                .zip(o)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(d > 2.0, "{} is like {}: {d} dB", MODES[m], MODES[j]);
        }
        profiles.push(prof);
    }
}

#[test]
fn drive_has_a_mid_hump() {
    // Noise through the overdrive at low gain: the mids gain on the lows.
    let mut nz = Noise::new(1);
    let x: Vec<f32> = (0..96000).map(|_| 0.02 * nz.next()).collect();
    let n = 32768;
    let px = power(&x, n);
    let mut v = values(M_DRIVE, 30.0, 70.0, 50.0);
    v[AUTO_LEVEL] = 0.0;
    let p = power(&run(&v, &x), n);
    let gain = |lo: f32, hi: f32| band_db(&p, n, lo, hi) - band_db(&px, n, lo, hi);
    let lows = gain(60.0, 150.0);
    let mids = gain(700.0, 1400.0);
    eprintln!("Drive: lows {lows:.1} dB, mids {mids:.1} dB");
    assert!(mids - lows > 6.0, "hump {}", mids - lows);
}

#[test]
fn distort_hardness_adds_upper_harmonics() {
    // Moderate drive, where the knee shows: the hard knee makes more high
    // harmonics of a 200 Hz tone than the soft one.
    let n = 16384;
    let x = sine(200.0, 0.15, 48000);
    let upper = |ch: f32| {
        let mut v = values(M_DISTORT, 25.0, ch, 100.0);
        v[AUTO_LEVEL] = 0.0;
        let p = power(&run(&v, &x), n);
        band_db(&p, n, 1900.0, 12000.0) - tone_db(&p, n, 200.0)
    };
    let (soft, hard) = (upper(0.0), upper(100.0));
    eprintln!("Distort harmonics above 2 kHz: soft {soft:.1} dB, hard {hard:.1} dB");
    assert!(hard > soft + 6.0, "{soft} {hard}");
}

#[test]
fn chainsaw_boosts_lows_and_upper_mids() {
    let mut nz = Noise::new(2);
    let x: Vec<f32> = (0..96000).map(|_| 0.05 * nz.next()).collect();
    let n = 32768;
    let shape = |ch: f32| {
        let mut v = values(M_CHAINSAW, 50.0, ch, 50.0);
        v[AUTO_LEVEL] = 0.0;
        let p = power(&run(&v, &x), n);
        let b400 = band_db(&p, n, 330.0, 500.0);
        (
            band_db(&p, n, 80.0, 125.0) - b400,
            band_db(&p, n, 1100.0, 1600.0) - b400,
        )
    };
    let (flat_lo, flat_hi) = shape(0.0);
    let (saw_lo, saw_hi) = shape(100.0);
    eprintln!("Chainsaw: 100 Hz {flat_lo:.1} -> {saw_lo:.1}, 1.3 kHz {flat_hi:.1} -> {saw_hi:.1} (re 400 Hz)");
    assert!(saw_lo - flat_lo > 6.0 && saw_hi - flat_hi > 6.0);
}

#[test]
fn muff_scoops_the_mids() {
    let mut nz = Noise::new(4);
    let x: Vec<f32> = (0..96000).map(|_| 0.05 * nz.next()).collect();
    let n = 32768;
    let scoop = |ch: f32| {
        let mut v = values(M_MUFF, 60.0, ch, 50.0);
        v[AUTO_LEVEL] = 0.0;
        let p = power(&run(&v, &x), n);
        let mid = band_db(&p, n, 700.0, 1400.0);
        (band_db(&p, n, 150.0, 300.0) + band_db(&p, n, 3000.0, 6000.0)) * 0.5 - mid
    };
    let (flat, full) = (scoop(0.0), scoop(100.0));
    eprintln!("Muff scoop: {flat:.1} dB flat, {full:.1} dB full");
    assert!(full - flat > 4.0, "{flat} {full}");
}

#[test]
fn fuzz_bias_makes_even_harmonics() {
    let n = 16384;
    let x = sine(250.0, 0.1, 48000);
    let second = |ch: f32| {
        let mut v = values(M_FUZZ, 40.0, ch, 100.0);
        v[AUTO_LEVEL] = 0.0;
        let p = power(&run(&v, &x), n);
        tone_db(&p, n, 500.0) - tone_db(&p, n, 250.0)
    };
    let (lo, hi) = (second(0.0), second(100.0));
    eprintln!("Fuzz 2nd harmonic: {lo:.1} dB at bias 0, {hi:.1} dB at bias 100");
    assert!(hi > -20.0 && hi > lo + 6.0, "{lo} {hi}");
}

/// A decaying note: the starved fuzz goes silent in gaps (sputter), the
/// plain fuzz does not.
#[test]
fn velcro_sputters_and_gates_the_decay() {
    let mut x = vec![0.0; 96000];
    pluck(&mut x, 0, 110.0, 0.3, 0.5, 2000.0);
    let dead = |m: usize, ch: f32| {
        let mut v = values(m, 50.0, ch, 50.0);
        v[AUTO_LEVEL] = 0.0;
        let y = run(&v, &x);
        // The share of near-silent samples in the second half second.
        let t = &y[24000..48000];
        let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        t.iter().filter(|v| v.abs() < peak * 0.01).count() as f32 / t.len() as f32
    };
    let (fuzz, velcro) = (dead(M_FUZZ, 30.0), dead(M_VELCRO, 90.0));
    eprintln!("near-silent share in the decay: fuzz {fuzz:.2}, velcro {velcro:.2}");
    assert!(velcro > fuzz + 0.2, "{fuzz} {velcro}");
}

#[test]
fn octave_adds_the_octave_up_and_down() {
    let n = 16384;
    let x = sine(220.0, 0.2, 48000);
    let rel = |m: usize, ch: f32, f: f32| {
        let mut v = values(m, 40.0, ch, 60.0);
        v[AUTO_LEVEL] = 0.0;
        let p = power(&run(&v, &x), n);
        tone_db(&p, n, f) - tone_db(&p, n, 220.0)
    };
    let up_oct = rel(M_OCTAVE, 0.0, 440.0);
    let up_fuzz = rel(M_FUZZ, 0.0, 440.0);
    let down_off = rel(M_OCTAVE, 0.0, 110.0);
    let down_on = rel(M_OCTAVE, 100.0, 110.0);
    eprintln!("Octave: 440 Hz {up_oct:.1} dB (fuzz {up_fuzz:.1}), 110 Hz {down_off:.1} -> {down_on:.1} dB");
    assert!(up_oct > -6.0 && up_oct > up_fuzz + 6.0);
    assert!(down_on > -12.0 && down_on > down_off + 20.0);
}

/// Low Keep: a low sine passes clean (and at the dry level) while the
/// band above is driven.
#[test]
fn low_keep_keeps_the_low_end_clean() {
    let n = 16384;
    let x = sine(45.0, 0.3, 48000);
    let thd = |keep: f32| {
        let mut v = values(M_BASS, 80.0, 50.0, 50.0);
        v[LOW_KEEP] = keep;
        v[AUTO_LEVEL] = 0.0;
        let y = run(&v, &x);
        let p = power(&y, n);
        let f1 = tone_db(&p, n, 45.0);
        (
            band_db(&p, n, 80.0, 20000.0) - f1,
            f1 - tone_db(&power(&x, n), n, 45.0),
        )
    };
    let (off, _) = thd(30.0);
    let (on, lvl) = thd(200.0);
    eprintln!("Bass at 45 Hz: harmonics {off:.1} dB without Low Keep, {on:.1} dB with; fundamental {lvl:+.1} dB");
    assert!(on < off - 12.0, "{off} {on}");
    assert!(lvl.abs() < 3.0, "{lvl}");
}

#[test]
fn crush_reduces_bits_and_rate() {
    let x = sine(440.0, 0.5, 48000);
    let mut v = values(M_CRUSH, 100.0, 0.0, 100.0);
    v[AUTO_LEVEL] = 0.0;
    v[MIX] = 100.0;
    // 3 bits: few distinct levels before the post filters.
    let mut e = engine::Engine::new(SR, &v);
    let mut l = x.clone();
    let mut r = x.clone();
    e.process(&v, &mut l, &mut r, None);
    let step = circuits::crush_step(1.0);
    assert!((step - 0.25).abs() < 1e-6, "{step}");
    // Rate: at character 100 the output holds for ~70 samples.
    let n = 16384;
    let mut v2 = values(M_CRUSH, 0.0, 100.0, 100.0);
    v2[AUTO_LEVEL] = 0.0;
    let p = power(&run(&v2, &x), n);
    // Holding at 689 Hz images the 440 Hz tone at 689 - 440 = 249 Hz.
    let image = tone_db(&p, n, 249.0) - tone_db(&p, n, 440.0);
    eprintln!("Crush at rate 100: image at 249 Hz {image:.1} dB");
    assert!(image > -20.0, "{image}");
}

#[test]
fn industrial_crackles_only_with_signal() {
    let n = 16384;
    let x = sine(200.0, 0.2, 48000);
    let noise_floor = |ch: f32| {
        let mut v = values(M_INDUSTRIAL, 40.0, ch, 50.0);
        v[AUTO_LEVEL] = 0.0;
        let p = power(&run(&v, &x), n);
        // Between the harmonics: 290..310 Hz holds no harmonic of 200 Hz.
        band_db(&p, n, 280.0, 320.0) - tone_db(&p, n, 200.0)
    };
    let (clean, grit) = (noise_floor(0.0), noise_floor(100.0));
    eprintln!("Industrial noise between harmonics: {clean:.1} dB -> {grit:.1} dB");
    assert!(grit > clean + 20.0, "{clean} {grit}");
}

#[test]
fn gate_shuts_noise_before_the_drive() {
    let mut nz = Noise::new(8);
    let mut x: Vec<f32> = (0..96000).map(|_| 0.001 * nz.next()).collect();
    // A loud note in the first half.
    for (i, v) in x.iter_mut().enumerate().take(24000) {
        *v += 0.3 * (TAU * 110.0 * i as f32 / SR).sin();
    }
    let mut v = values(M_CHAINSAW, 90.0, 100.0, 50.0);
    v[GATE] = -50.0;
    v[MIX] = 100.0;
    let y = run(&v, &x);
    let note = rms(&y[4800..24000]);
    let hiss = rms(&y[60000..96000]);
    eprintln!(
        "gate: note {:.1} dBFS, after {:.1} dBFS",
        db(note),
        db(hiss)
    );
    assert!(db(note) - db(hiss) > 70.0);
    v[GATE] = PARAMS[GATE].min;
    let y = run(&v, &x);
    assert!(
        db(note) - db(rms(&y[60000..96000])) < 30.0,
        "without the gate the hiss is driven"
    );
}

/// Auto Level keeps the output near the input level over the whole drive
/// range, in every mode.
#[test]
fn auto_level_matches_the_input() {
    let x = guitar(4 * 48000);
    let lin = rms(&x[96000..]);
    for m in 0..MODES.len() {
        for d in [0.0, 50.0, 100.0] {
            let v = values(m, d, 50.0, 50.0);
            let y = run(&v, &x);
            let diff = db(rms(&y[96000..])) - db(lin);
            assert!(diff.abs() < 1.5, "{} at {d}: {diff:+.1} dB", MODES[m]);
        }
    }
}

/// Auto Level off: the static makeup keeps every mode within a few dB at
/// the calibration level.
#[test]
fn static_makeup_is_near_unity() {
    let x = guitar(2 * 48000);
    let lin = rms(&x[48000..]);
    for m in 0..MODES.len() {
        for d in [0.0, 25.0, 50.0, 75.0, 100.0] {
            let mut v = values(m, d, 50.0, 50.0);
            v[AUTO_LEVEL] = 0.0;
            let y = run(&v, &x);
            let diff = db(rms(&y[48000..])) - db(lin);
            assert!(diff.abs() < 3.0, "{} at {d}: {diff:+.1} dB", MODES[m]);
        }
    }
}

/// Prints the static makeup table for `circuits::MAKEUP`:
/// `cargo test -p nirudist --release calibrate -- --ignored --nocapture`.
#[test]
#[ignore]
fn calibrate_static_makeup() {
    let x = guitar(2 * 48000);
    let lin = db(rms(&x[48000..]));
    for m in 0..MODES.len() {
        let row: Vec<String> = [0.0, 25.0, 50.0, 75.0, 100.0]
            .iter()
            .map(|&d| {
                let mut v = values(m, d, 50.0, 50.0);
                v[AUTO_LEVEL] = 0.0;
                let y = run(&v, &x);
                let have = db(rms(&y[48000..])) - circuits::makeup_db(m, d);
                format!("{:.1}", lin - have)
            })
            .collect();
        println!("    [{}], // {}", row.join(", "), MODES[m]);
    }
}

/// Mix 50 % with a clean setting: the dry path runs through the same
/// oversampling filters, so nothing combs.
#[test]
fn mix_is_phase_aligned() {
    let mut v = values(M_WARM, 0.0, 0.0, 50.0);
    v[AUTO_LEVEL] = 0.0;
    v[MIX] = 50.0;
    for f in [1000.0f32, 5000.0, 10000.0, 16000.0] {
        let x = sine(f, 0.01, 24000);
        let y = run(&v, &x);
        let full = {
            let mut w = v.clone();
            w[MIX] = 100.0;
            rms(&run(&w, &x)[12000..])
        };
        let dry = rms(&x[12000..]);
        // An aligned blend sits between the two levels.
        let got = rms(&y[12000..]);
        let (lo, hi) = (dry.min(full), dry.max(full));
        assert!(
            got > lo * 0.93 && got < hi * 1.07,
            "{f} Hz: {got} not in {lo}..{hi}"
        );
    }
}

/// Aliasing: a bin-exact 4 kHz sine through hard clipping. Everything not
/// on a harmonic is aliasing; the strongest alias and the sum are shown
/// relative to the fundamental, for each oversampling factor and with no
/// oversampling at all (the memoryless curve at the base rate).
#[test]
fn aliasing_is_low() {
    let n = 16384;
    // Bin-exact tones near 1 kHz and 4 kHz at -12 dBFS.
    for k0 in [341usize, 1365] {
        let f0 = k0 as f32 * SR / n as f32;
        let x = sine(f0, 0.25, 3 * n);
        let measure = |y: &[f32]| -> (f32, f32) {
            let p = power(y, n);
            let harmonic = |k: usize| {
                let mut h = 1;
                while h * k0 < n / 2 + 3 {
                    if k.abs_diff(h * k0) <= 3 {
                        return true;
                    }
                    h += 1;
                }
                false
            };
            let f1: f32 = p[k0 - 3..=k0 + 3].iter().sum();
            let mut strongest = 0.0f32;
            let mut sum = 0.0f64;
            for (k, v) in p.iter().enumerate().skip(4) {
                if !harmonic(k) {
                    sum += *v as f64;
                    strongest = strongest.max(*v);
                }
            }
            // Each tone spreads over ~3 bins with Hann: compare like with like.
            (
                10.0 * (strongest * 1.5 / f1).log10(),
                10.0 * (sum as f32 / f1).log10(),
            )
        };
        for (m, name) in [
            (M_DISTORT, "Distort hard"),
            (M_CHAINSAW, "Chainsaw"),
            (M_MUFF, "Muff"),
            (M_FUZZ, "Fuzz"),
            (M_INDUSTRIAL, "Industrial"),
        ] {
            // Industrial without its crackle, which is noise, not aliasing.
            let ch = if m == M_INDUSTRIAL { 0.0 } else { 100.0 };
            let mut v = values(m, 70.0, ch, 100.0);
            v[AUTO_LEVEL] = 0.0;
            let g = db_to_gain(circuits::gain_db(m, 70.0));
            let naive: Vec<f32> = x
                .iter()
                .map(|&s| circuits::curve(m, g, ch * 0.01, s))
                .collect();
            let (s1, t1) = measure(&naive);
            let mut line = format!("{f0:5.0} Hz {name:12} none {s1:6.1} / {t1:6.1}");
            let mut last = s1;
            for q in 0..3 {
                v[QUALITY] = q as f32;
                let (s, t) = measure(&run(&v, &x));
                line += &format!("   {} {s:6.1} / {t:6.1}", QUALITIES[q]);
                assert!(s < last + 1.0, "{name} {}", QUALITIES[q]);
                last = s;
                if q == 1 && k0 == 1365 {
                    // The folder's corners are the point of Industrial.
                    let limit = if m == M_INDUSTRIAL { -50.0 } else { -60.0 };
                    assert!(s < limit, "{name} 4x: {s}");
                }
            }
            eprintln!("{line}  (strongest alias / sum, dB re fundamental)");
        }
    }
}

/// The oversampler is minimum phase: its group delay is nearly flat in the
/// low and mid range, and that delay (rounded) is the reported latency.
#[test]
fn latency_matches_the_group_delay() {
    for (q, f) in [2usize, 4, 8].into_iter().enumerate() {
        let mut v = defaults();
        v[QUALITY] = q as f32;
        let (p, _) = plugin(SR, &v);
        let mut gd1k = 0.0;
        let mut line = format!("{f}x group delay:");
        let mut os = crate::os::Os::new(f);
        for freq in [100.0f32, 1000.0, 5000.0, 10000.0] {
            os.reset();
            // The phase of a tone after the filters gives its delay; a
            // nearby second tone gives the slope (group delay).
            let phase = |os: &mut crate::os::Os, fr: f32| {
                os.reset();
                let w = TAU * fr / SR;
                let (mut c, mut s) = (0.0f64, 0.0f64);
                for i in 0..48000 {
                    let x = (w * i as f32).sin();
                    let y = os.process([x, 0.0, 0.0, 0.0], |u| u)[0];
                    if i >= 24000 {
                        c += (y * (w * i as f32).cos()) as f64;
                        s += (y * (w * i as f32).sin()) as f64;
                    }
                }
                c.atan2(s)
            };
            let df = 20.0;
            let mut dphi = phase(&mut os, freq + df) - phase(&mut os, freq);
            while dphi > std::f64::consts::PI {
                dphi -= 2.0 * std::f64::consts::PI;
            }
            while dphi < -std::f64::consts::PI {
                dphi += 2.0 * std::f64::consts::PI;
            }
            let gd = -dphi / (2.0 * std::f64::consts::PI * df as f64) * SR as f64;
            line += &format!("  {freq:.0} Hz {gd:.2}");
            if freq == 1000.0 {
                gd1k = gd;
            }
        }
        eprintln!("{line} samples");
        assert_eq!(p.latency(), gd1k.round() as u32, "{f}x");
        assert_eq!(p.latency(), engine::latency_for(f));
    }
}

#[test]
fn mode_and_quality_changes_do_not_click() {
    let x = sine(110.0, 0.2, 4 * 48000);
    // Character 0: no crackle, whose random peaks would blur the measure.
    let v0 = values(M_WARM, 20.0, 0.0, 50.0);
    let (mut p, s) = plugin(SR, &v0);
    let mut out = Vec::new();
    let mut switches = Vec::new();
    let mut last = (usize::MAX, usize::MAX);
    for (k, chunk) in x.chunks(256).enumerate() {
        let mut v = v0.clone();
        let now = (k / 24 % MODES.len(), k / 60 % 3);
        v[MODE] = now.0 as f32;
        v[QUALITY] = now.1 as f32;
        if now != last {
            switches.push(k * 256);
            last = now;
        }
        let mut l = chunk.to_vec();
        let mut r = chunk.to_vec();
        run_stereo(&mut p, &s, &v, &mut l, &mut r);
        out.extend(l);
    }
    // The largest step just after a switch is no larger than what the
    // modes on either side make on their own (square-ish clippers have
    // steep edges).
    switches.push(out.len());
    let step = |a: usize, b: usize| {
        (a.max(1)..b.min(out.len()))
            .map(|i| (out[i] - out[i - 1]).abs())
            .fold(0.0f32, f32::max)
    };
    let steady: Vec<f32> = switches
        .windows(2)
        .map(|w| step(w[0] + 1024, w[1]))
        .collect();
    let mut worst = 0.0f32;
    for k in 1..switches.len() - 1 {
        let s = switches[k];
        let at = step(s.saturating_sub(64), s + 1024);
        let allowed = steady[k - 1].max(steady[k]) * 1.1 + 0.01;
        worst = worst.max(at / allowed);
        assert!(at <= allowed, "switch {k} at {s}: {at} > {allowed}");
    }
    eprintln!(
        "largest step at a switch: {:.0} % of the allowed",
        worst * 100.0
    );
}

// Presets.

#[test]
fn factory_presets_are_complete_and_unique() {
    assert!((20..=30).contains(&FACTORY.len()), "{}", FACTORY.len());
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
    for name in [
        "Swedish Chainsaw",
        "Funeral Doom Fuzz",
        "Sludge Bass",
        "Industrial Snare Crush",
        "Goth Bass Grit",
        "Radio Vocal Burn",
    ] {
        assert!(names.contains(name), "{name}");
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
    for c in ["Guitar", "Bass", "Synth", "Drums", "Vocals", "Bus"] {
        assert!(cats.iter().any(|x| x == c), "{c}");
    }
}

/// Every preset comes out at its input level on material of its kind
/// (plus its Output setting).
#[test]
fn presets_are_level_matched() {
    for (i, text) in FACTORY.iter().enumerate() {
        let p = parse_preset(&PARAMS, text, true);
        let x = signal_for(&p.category, 3 * 48000);
        let y = run(&p.values, &x);
        // Matched before the Output knob (a boost preset may push on purpose).
        let diff = db(rms(&y[72000..])) - db(rms(&x[72000..])) - p.values[OUTPUT];
        eprintln!("{:2} {:24} {diff:+.2} dB", i + 1, p.name);
        assert!(diff.abs() < 1.5, "{}: {diff:+.1} dB", p.name);
    }
}

/// The octave-band profile of a preset's output on guitar and on a drone.
fn fingerprint(v: &[f32], g: &[f32], d: &[f32]) -> Vec<f32> {
    let n = 32768;
    let mut f = Vec::new();
    for x in [g, d] {
        let y = run(v, x);
        let p = power(&y, n);
        let total = band_db(&p, n, 20.0, 20000.0);
        for k in 0..9 {
            let lo = 40.0 * 2f32.powi(k);
            f.push(band_db(&p, n, lo, lo * 2.0) - total);
        }
        // Dynamics: the level of the quiet end of the decays.
        let frames: Vec<f32> = y[48000..]
            .chunks(960)
            .map(|c| db(rms(c)).max(-100.0))
            .collect();
        let mut s = frames.clone();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        f.push(s[s.len() / 10] - s[s.len() * 9 / 10]);
    }
    f
}

#[test]
fn presets_are_distinct() {
    let g = guitar(3 * 48000);
    let d = drone(3 * 48000);
    let mut seen: Vec<(String, Vec<f32>)> = Vec::new();
    let mut closest = f32::MAX;
    for text in FACTORY.iter().skip(1) {
        let p = parse_preset(&PARAMS, text, true);
        let f = fingerprint(&p.values, &g, &d);
        for (name, o) in &seen {
            let dist = f
                .iter()
                .zip(o)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            closest = closest.min(dist);
            assert!(dist > 2.0, "{} is like {name}: {dist:.1} dB", p.name);
        }
        seen.push((p.name, f));
    }
    eprintln!("closest pair of presets differs by {closest:.1} dB");
}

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
            !p.help.is_empty() && p.help.len() <= 40,
            "{}: {}",
            p.key,
            p.help
        );
        assert!(!p.help.contains('\u{2013}') && !p.help.contains('\u{2014}'));
    }
    for t in circuits::CHARACTER_HELP
        .iter()
        .chain(circuits::MODE_HELP.iter())
    {
        assert!(t.len() < 40, "{t}");
    }
}

#[test]
fn display_help_covers_the_display() {
    let shared = niruaudio::plugin::new_shared::<NiruDist>();
    let r = display::RECT;
    let mut y = 2.0;
    while y < r.h {
        let mut x = 2.0;
        while x < r.w {
            let t = NiruDist::display_help(display::SCREEN, x, y, r, &shared)
                .unwrap_or_else(|| panic!("no help at {x} {y}"));
            assert!(!t.is_empty() && t.len() < 40, "{t}");
            x += 7.0;
        }
        y += 7.0;
    }
    for m in 0..MODES.len() {
        shared.set(MODE, m as f32);
        let t = NiruDist::display_help(display::SCREEN, 20.0, 8.0, r, &shared).unwrap();
        assert_eq!(t, circuits::CHARACTER_HELP[m]);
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
fn the_plugin_fills_the_scope() {
    let v = preset(1);
    let (mut p, s) = plugin(SR, &v);
    let x = guitar(48000);
    let mut l = x.clone();
    let mut r = x;
    run_stereo(&mut p, &s, &v, &mut l, &mut r);
    assert!(s.scope[engine::scope::FRAME].get() > 10.0);
    assert!(s.scope[engine::scope::PEAK].get() > 0.01);
    let ring_in = rms(&(0..engine::scope::RING)
        .map(|i| s.scope[engine::scope::IN + i].get())
        .collect::<Vec<_>>());
    assert!(ring_in > 0.01, "{ring_in}");
    assert_eq!(s.scope[engine::scope::FACTOR].get(), 4.0);
}

/// The time this thread spent on a CPU (Linux: from the scheduler, so
/// other work on the machine does not count), else the wall clock.
/// (After NIRUBEAT's tests.)
struct CpuClock(Option<u64>, Instant);

impl CpuClock {
    fn cpu_ns() -> Option<u64> {
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .ok()?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    }

    fn now() -> CpuClock {
        CpuClock(Self::cpu_ns(), Instant::now())
    }

    fn elapsed(&self) -> Duration {
        match (self.0, Self::cpu_ns()) {
            (Some(a), Some(b)) => Duration::from_nanos(b.saturating_sub(a)),
            _ => self.1.elapsed(),
        }
    }
}

#[test]
fn cost_is_low() {
    let secs = 1.0;
    let n = (SR * secs) as usize;
    let x = guitar(n);
    let mut worst4 = 0.0f64;
    for m in 0..MODES.len() {
        let mut line = format!("{:10}", MODES[m]);
        for q in 0..3 {
            let mut v = values(m, 70.0, 60.0, 50.0);
            v[QUALITY] = q as f32;
            v[GATE] = -70.0;
            v[TIGHT] = 80.0;
            v[PRE_MID] = 3.0;
            v[POST_LOW] = 2.0;
            v[HIGH_CUT] = 9000.0;
            v[LOW_KEEP] = 100.0;
            v[MIX] = 80.0;
            // Best of five: robust when other work shares the core.
            let mut share = f64::MAX;
            for _ in 0..5 {
                let (mut p, s) = plugin(SR, &v);
                let mut l = x.clone();
                let mut r = x.clone();
                let t = CpuClock::now();
                run_stereo(&mut p, &s, &v, &mut l, &mut r);
                share = share.min(t.elapsed().as_secs_f64() / secs as f64 * 100.0);
            }
            line += &format!("  {}: {share:5.2} %", QUALITIES[q]);
            if q == 1 {
                worst4 = worst4.max(share);
            }
        }
        eprintln!("{line}");
    }
    eprintln!("NIRUDIST, every stage on, 4x: at most {worst4:.2} % of a core at 48 kHz stereo");
    // The factory presets as shipped.
    let mut worst_preset = (0.0f64, String::new());
    for text in FACTORY {
        let p = parse_preset(&PARAMS, text, true);
        let mut share = f64::MAX;
        for _ in 0..3 {
            let (mut pl, s) = plugin(SR, &p.values);
            let mut l = x.clone();
            let mut r = x.clone();
            let t = CpuClock::now();
            run_stereo(&mut pl, &s, &p.values, &mut l, &mut r);
            share = share.min(t.elapsed().as_secs_f64() / secs as f64 * 100.0);
        }
        if share > worst_preset.0 {
            worst_preset = (share, p.name);
        }
    }
    eprintln!(
        "heaviest factory preset: {} at {:.2} % of a core",
        worst_preset.1, worst_preset.0
    );
    // About 1.3 % on a quiet core; the bound leaves room for a busy build
    // machine, where clock scaling has shown up to 3.3 %.
    if !cfg!(debug_assertions) {
        assert!(worst4 < 4.0, "{worst4} % of a core");
    }
}

/// Auto Level was a toggle up to 0.15 and is Static / Riding now: a saved
/// project keeps what it had (Off was the calibrated makeup, now Static; On
/// is Riding) and a new instance starts on Static.
#[test]
fn auto_level_states_from_0_15_keep_their_meaning() {
    use niruaudio::preset::parse;
    assert_eq!(
        parse(&PARAMS, "[params]\nauto_level = 1\n").1[AUTO_LEVEL],
        1.0
    );
    assert_eq!(
        parse(&PARAMS, "[params]\nauto_level = 0\n").1[AUTO_LEVEL],
        0.0
    );
    assert_eq!(
        parse(&PARAMS, "[params]\nauto_level = true\n").1[AUTO_LEVEL],
        1.0
    );
    assert_eq!(LEVEL_MODES[PARAMS[AUTO_LEVEL].default as usize], "Static");
    for m in [0.0, 1.0] {
        let mut v = defaults();
        v[AUTO_LEVEL] = m;
        let t = niruaudio::preset::write(&PARAMS, &[], &v);
        assert_eq!(parse(&PARAMS, &t).1[AUTO_LEVEL], m, "{t}");
    }
}

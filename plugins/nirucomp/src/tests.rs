// Loops over the characters read clearer by index.
#![allow(clippy::needless_range_loop)]

use super::*;
use crate::engine::{lookahead_samples, static_gr};
use niruaudio::dsp::{db_to_gain, gain_to_db, Noise};
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;

const SR: f32 = 48000.0;

fn preset(i: usize) -> Vec<f32> {
    parse_preset(&PARAMS, FACTORY[i], true).values
}

fn preset_name(i: usize) -> String {
    parse_preset(&PARAMS, FACTORY[i], true).name
}

/// A plain compressor for measuring: no makeup, no punch, no colour.
fn plain(ch: usize, thr: f32, ratio: f32, knee: f32, att: f32, rel: f32) -> Vec<f32> {
    let mut v = defaults();
    v[CHARACTER] = ch as f32;
    v[THRESHOLD] = thr;
    v[RATIO] = ratio;
    v[KNEE] = knee;
    v[ATTACK] = att;
    v[RELEASE] = rel;
    v[AUTO_MAKEUP] = 0.0;
    v
}

/// A plugin instance with `v` loaded (so the look-ahead is right).
fn plugin(sr: f32, v: &[f32]) -> (NiruComp, Arc<Shared>) {
    let shared = niruaudio::plugin::new_shared::<NiruComp>();
    shared.sample_rate.set(sr);
    for (i, x) in v.iter().enumerate() {
        shared.set(i, *x);
    }
    let p = NiruComp::new(sr, 512, shared.clone());
    (p, shared)
}

/// Run a stereo signal through the plugin in blocks; `sc` feeds the
/// sidechain. Checks every sample is finite.
#[allow(clippy::too_many_arguments)]
fn run_st(
    p: &mut NiruComp,
    shared: &Shared,
    v: &[f32],
    l: &[f32],
    r: &[f32],
    sc: Option<(&[f32], &[f32])>,
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (l.to_vec(), r.to_vec());
    let rate = shared.sample_rate.get();
    let mut start = 0;
    while start < l.len() {
        let end = (start + block).min(l.len());
        let ctx = Context {
            transport: Default::default(),
            shared,
            sample_rate: rate,
            notes: &[],
            block_offset: 0,
            sidechain: sc.map(|(a, b)| (&a[start..end], &b[start..end])),
        };
        p.process(v, &ctx, &mut l[start..end], &mut r[start..end]);
        start = end;
    }
    for (a, b) in l.iter().zip(&r) {
        assert!(a.is_finite() && b.is_finite());
    }
    (l, r)
}

/// Mono in on both channels, the left channel out (checks stereo stays
/// identical for identical input).
fn run_sr(sr: f32, v: &[f32], x: &[f32], sc: Option<&[f32]>) -> Vec<f32> {
    let (mut p, s) = plugin(sr, v);
    let (l, r) = run_st(&mut p, &s, v, x, x, sc.map(|k| (k, k)), 256);
    for (a, b) in l.iter().zip(&r) {
        assert!((a - b).abs() < 1e-6, "stereo must stay linked");
    }
    l
}

fn run(v: &[f32], x: &[f32]) -> Vec<f32> {
    run_sr(SR, v, x, None)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    gain_to_db(x)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

fn sine_at(sr: f32, f: f32, db_peak: f32, n: usize) -> Vec<f32> {
    let a = db_to_gain(db_peak);
    (0..n)
        .map(|i| a * (TAU * f * i as f32 / sr).sin())
        .collect()
}

fn sine(f: f32, db_peak: f32, n: usize) -> Vec<f32> {
    sine_at(SR, f, db_peak, n)
}

/// The gain over a window, output over input, in dB.
fn gain_db(x: &[f32], y: &[f32], a: usize, b: usize) -> f32 {
    db(rms(&y[a..b]) / rms(&x[a..b]).max(1e-12))
}

/// A DC signal whose level changes: (dBFS, samples) per segment. On DC
/// the gain is simply output over input, sample by sample.
fn dc_steps(segs: &[(f32, usize)]) -> Vec<f32> {
    segs.iter()
        .flat_map(|&(lv, n)| std::iter::repeat_n(db_to_gain(lv), n))
        .collect()
}

/// The reduction per sample (dB, positive) of a DC run.
fn reduction(x: &[f32], y: &[f32]) -> Vec<f32> {
    x.iter().zip(y).map(|(a, b)| -db(b / a)).collect()
}

/// Samples from `from` until the reduction has moved 63.2 % of the way
/// from its value at `from` to `to_value`.
fn time_to_63(gr: &[f32], from: usize, to_value: f32) -> f32 {
    let start = gr[from];
    let goal = start + 0.632 * (to_value - start);
    let k = gr[from..]
        .iter()
        .position(|&g| {
            if to_value > start {
                g >= goal
            } else {
                g <= goal
            }
        })
        .unwrap_or(gr.len() - from);
    k as f32
}

/// A small synthetic kit at 120 BPM: kick, snare and hats, peaks near
/// -6 dBFS, with a bass and a pad under it (for presets).
fn material(seconds: f32) -> Vec<f32> {
    let n = (seconds * SR) as usize;
    let beat = (0.5 * SR) as usize;
    let mut noise = Noise::new(11);
    let mut x = vec![0.0f32; n];
    for (i, s) in x.iter_mut().enumerate() {
        let b = i % (4 * beat);
        let in_beat = i % beat;
        let t = in_beat as f32 / SR;
        let mut y = 0.0;
        // Kick on 1 and 3 (and the "and" of 3).
        let kick_at = [0, 2 * beat, 2 * beat + beat / 2];
        for &k in &kick_at {
            if b >= k && b < k + beat / 2 {
                let tk = (b - k) as f32 / SR;
                let f = 50.0 + 90.0 * (-tk * 30.0).exp();
                let ph = TAU * (50.0 * tk + 90.0 / 30.0 * (1.0 - (-tk * 30.0).exp()));
                let _ = f;
                y += 0.55 * ph.sin() * (-tk * 9.0).exp();
                y += 0.25 * noise.next() * (-tk * 400.0).exp();
            }
        }
        // Snare on 2 and 4.
        if b / beat == 1 || b / beat == 3 {
            y += 0.3 * noise.next() * (-t * 22.0).exp();
            y += 0.25 * (TAU * 190.0 * t).sin() * (-t * 30.0).exp();
        }
        // Hats on eighths.
        let te = (i % (beat / 2)) as f32 / SR;
        y += 0.06 * noise.next() * (-te * 120.0).exp();
        // Bass: a note per bar, and a quiet pad.
        let tt = i as f32 / SR;
        let bar = i / (4 * beat);
        let bf = [55.0, 49.0, 41.2, 46.2][bar % 4];
        y += 0.12 * (TAU * bf * tt).sin() * (0.6 + 0.4 * (-(b as f32 / SR) * 1.5).exp());
        y += 0.03 * ((TAU * 220.0 * tt).sin() + (TAU * 330.7 * tt).sin());
        *s = y;
    }
    x
}

#[test]
fn silence_in_gives_silence_out() {
    for i in 0..FACTORY.len() {
        let v = preset(i);
        let z = vec![0.0; 96000];
        let out = run_sr(SR, &v, &z, Some(&z));
        assert!(peak(&out) < 1e-12, "preset {i}: {}", peak(&out));
    }
}

#[test]
fn silence_after_sound_decays_to_nothing() {
    for i in 0..FACTORY.len() {
        let v = preset(i);
        let mut x = material(1.0);
        x.extend(std::iter::repeat_n(0.0, 48000));
        let out = run(&v, &x);
        let tail = peak(&out[48000 + 14400..]);
        assert!(tail < 1e-5, "preset {i}: {tail}");
    }
}

/// The measured static curve of every character matches its formula,
/// and Clean's is the textbook one.
#[test]
fn static_curve_matches_theory() {
    let (thr, ratio, knee) = (-30.0, 4.0, 6.0);
    for ch in 0..CHARACTERS.len() {
        for all_in in [false, true] {
            let mut v = plain(ch, thr, ratio, knee, 1.0, 1000.0);
            v[ALL_IN] = all_in as u8 as f32;
            // All-in adds drive and punch; take them out to measure the curve.
            v[DRIVE] = 0.0;
            for lv in (-50..=0).step_by(5) {
                let lv = lv as f32;
                let x = sine(997.0, lv, 72000);
                let mut p = plugin(SR, &v);
                let (y, _) = run_st(&mut p.0, &p.1, &v, &x, &x, None, 256);
                let got = -gain_db(&x, &y, 48000, 72000);
                let want = static_gr(ch, lv - thr, ratio, knee, all_in);
                // All-in's drive (it adds a little) colours the level a bit.
                let tol = if all_in { 0.6 } else { 0.25 };
                assert!(
                    (got - want).abs() < tol,
                    "{} all-in {all_in} at {lv}: {got} vs {want}",
                    CHARACTERS[ch]
                );
            }
        }
    }
    // Clean against the textbook: no reduction below the knee, (L - T)(1 - 1/R) above.
    for (lv, want) in [(-40.0, 0.0), (-20.0, 7.5), (-10.0, 15.0), (0.0, 22.5)] {
        let got = static_gr(CLEAN, lv - thr, ratio, knee, false);
        assert!((got - want).abs() < 1e-4, "{lv}: {got}");
    }
    // In the knee: half way at the threshold (knee^2 / 8 * slope / knee).
    let at = static_gr(CLEAN, 0.0, 4.0, 6.0, false);
    assert!((at - 0.75 * 6.0 / 8.0).abs() < 1e-4, "{at}");
    // Ratio 20 is limit-like: 1 dB more out for 20 dB more in.
    let lim = static_gr(CLEAN, 20.0, 20.0, 0.0, false);
    assert!((20.0 - lim - 1.0).abs() < 1e-4);
}

#[test]
fn all_in_over_compresses() {
    let mut v = plain(FET, -30.0, 4.0, 0.0, 0.5, 300.0);
    v[ALL_IN] = 1.0;
    v[DRIVE] = 0.0;
    let out_at = |lv: f32| {
        let x = sine(997.0, lv, 48000);
        let y = run(&v, &x);
        db(rms(&y[24000..]) * 2f32.sqrt())
    };
    let (a, b) = (out_at(-12.0), out_at(0.0));
    assert!(b < a - 1.0, "louder in, quieter out: {a} {b}");
}

#[test]
fn attack_and_release_times_are_as_set() {
    for (ch, sr) in [
        (FET, 48000.0),
        (FET, 44100.0),
        (FET, 192000.0),
        (CLEAN, 48000.0),
        (CLEAN, 96000.0),
    ] {
        let ms = |t: f32| (t * 0.001 * sr) as usize;
        let v = plain(ch, -30.0, 10.0, 0.0, 10.0, 100.0);
        let x = dc_steps(&[(-40.0, ms(300.0)), (-10.0, ms(500.0)), (-40.0, ms(1000.0))]);
        let y = run_sr(sr, &v, &x, None);
        let gr = reduction(&x, &y);
        let att = time_to_63(&gr, ms(300.0), 18.0) / sr * 1000.0;
        assert!(
            (att - 10.0).abs() < 0.5,
            "{} {sr}: attack {att} ms",
            CHARACTERS[ch]
        );
        let rel = time_to_63(&gr, ms(800.0), 0.0) / sr * 1000.0;
        // Clean holds its peaks 12.5 ms (and lets the detector fall) first.
        let extra = if ch == CLEAN { 12.5 } else { 0.0 };
        assert!(
            rel - extra > 98.0 && rel - extra < 108.0,
            "{} {sr}: release {rel} ms",
            CHARACTERS[ch]
        );
    }
}

/// Release after a short burst and after long reduction (ms to 63 %).
fn release_after(v: &[f32], burst_ms: f32) -> f32 {
    let ms = |t: f32| (t * 0.001 * SR) as usize;
    let x = dc_steps(&[
        (-40.0, ms(200.0)),
        (-10.0, ms(burst_ms)),
        (-40.0, ms(4000.0)),
    ]);
    let y = run(v, &x);
    let gr = reduction(&x, &y);
    let from = ms(200.0) + ms(burst_ms);
    time_to_63(&gr, from, 0.0) / SR * 1000.0
}

#[test]
fn opto_releases_in_two_stages() {
    let v = plain(OPTO, -30.0, 10.0, 0.0, 2.0, 200.0);
    let short = release_after(&v, 40.0);
    let long = release_after(&v, 3000.0);
    eprintln!("Opto release to 63 %: after 40 ms {short:.0} ms, after 3 s {long:.0} ms");
    assert!(short < 200.0, "{short}");
    assert!(long > 2.5 * short, "{short} {long}");
}

#[test]
fn auto_release_is_program_dependent() {
    let mut v = plain(CLEAN, -30.0, 10.0, 0.0, 1.0, 200.0);
    v[AUTO_RELEASE] = 1.0;
    let short = release_after(&v, 30.0);
    let long = release_after(&v, 3000.0);
    eprintln!("auto release to 63 %: after 30 ms {short:.0} ms, after 3 s {long:.0} ms");
    assert!(short < 120.0 && long > 2.0 * short, "{short} {long}");
}

#[test]
fn smash_releases_in_a_straight_line() {
    let ms = |t: f32| (t * 0.001 * SR) as usize;
    let v = plain(SMASH, -30.0, 10.0, 0.0, 0.1, 200.0);
    let x = dc_steps(&[(-10.0, ms(500.0)), (-40.0, ms(1000.0))]);
    let y = run(&v, &x);
    let gr = reduction(&x, &y);
    let at = |t: f32| gr[ms(500.0) + ms(t)];
    assert!((gr[ms(499.0)] - 18.0).abs() < 0.1);
    // 10 dB per release time.
    assert!((at(100.0) - 13.0).abs() < 0.3, "{}", at(100.0));
    assert!((at(200.0) - 8.0).abs() < 0.3, "{}", at(200.0));
}

#[test]
fn tube_and_opto_knees_are_softer() {
    // Just under the threshold Clean does nothing, Opto and Tube already work.
    let c = static_gr(CLEAN, -4.0, 4.0, 6.0, false);
    let o = static_gr(OPTO, -4.0, 4.0, 6.0, false);
    let t = static_gr(TUBE, -4.0, 4.0, 6.0, false);
    assert!(c == 0.0 && o > 0.1 && t > o, "{c} {o} {t}");
    // FET's knee is harder: nothing 2 dB under, closer to the corner at it.
    assert!(static_gr(FET, -2.0, 4.0, 6.0, false) == 0.0);
    assert!(static_gr(CLEAN, -2.0, 4.0, 6.0, false) > 0.0);
    assert!(static_gr(FET, 0.0, 4.0, 6.0, false) < static_gr(CLEAN, 0.0, 4.0, 6.0, false));
}

#[test]
fn auto_makeup_matches_the_level() {
    for ch in 0..CHARACTERS.len() {
        for drive in [0.0, 60.0] {
            let mut v = plain(ch, -30.0, 4.0, 6.0, 5.0, 200.0);
            v[AUTO_MAKEUP] = 1.0;
            v[DRIVE] = drive;
            let x = sine(220.0, -8.0, 96000);
            let y = run(&v, &x);
            let g = gain_db(&x, &y, 72000, 96000);
            assert!(g.abs() < 0.3, "{} drive {drive}: {g} dB", CHARACTERS[ch]);
        }
    }
    // On drums too, with parallel mix.
    for mix in [100.0, 50.0] {
        let mut v = plain(FET, -30.0, 8.0, 2.0, 1.0, 80.0);
        v[AUTO_MAKEUP] = 1.0;
        v[MIX] = mix;
        let x = material(6.0);
        let y = run(&v, &x);
        let g = gain_db(&x, &y, 96000, x.len());
        assert!(g.abs() < 0.6, "drums mix {mix}: {g} dB");
    }
    // The makeup knob trims on top.
    let mut v = plain(CLEAN, -30.0, 4.0, 6.0, 5.0, 200.0);
    v[AUTO_MAKEUP] = 1.0;
    v[MAKEUP] = -3.0;
    let x = sine(220.0, -8.0, 96000);
    let g = gain_db(&x, &run(&v, &x), 72000, 96000);
    assert!((g + 3.0).abs() < 0.3, "{g}");
}

#[test]
fn sidechain_key_works_and_falls_back() {
    let x = sine(1000.0, -40.0, 48000);
    let key = sine(100.0, -6.0, 48000);
    let mut v = plain(CLEAN, -30.0, 4.0, 0.0, 1.0, 100.0);
    v[KEY_SOURCE] = 1.0;
    let y = run_sr(SR, &v, &x, Some(&key));
    let g = gain_db(&x, &y, 24000, 48000);
    let want = -static_gr(CLEAN, 24.0, 4.0, 0.0, false);
    assert!((g - want).abs() < 0.3, "keyed {g} vs {want}");
    // Internal key: the quiet input is not touched.
    v[KEY_SOURCE] = 0.0;
    let y = run_sr(SR, &v, &x, Some(&key));
    assert!(gain_db(&x, &y, 24000, 48000).abs() < 0.01);
    // Sidechain chosen but none connected: the input keys itself.
    v[KEY_SOURCE] = 1.0;
    let loud = sine(1000.0, -6.0, 48000);
    let y = run_sr(SR, &v, &loud, None);
    assert!((gain_db(&loud, &y, 24000, 48000) - want).abs() < 0.3);
    // Key listen plays the key.
    v[KEY_LISTEN] = 1.0;
    let y = run_sr(SR, &v, &x, Some(&key));
    assert!((rms(&y[1000..]) / rms(&key[1000..]) - 1.0).abs() < 0.01);
}

#[test]
fn key_high_pass_ignores_lows() {
    let x = sine(50.0, -6.0, 48000);
    let mut v = plain(CLEAN, -30.0, 4.0, 0.0, 1.0, 100.0);
    let full = gain_db(&x, &run(&v, &x), 24000, 48000);
    v[KEY_HPF] = 400.0;
    let cut = gain_db(&x, &run(&v, &x), 24000, 48000);
    assert!(full < -15.0 && cut > full + 12.0, "{full} {cut}");
}

#[test]
fn stereo_link_shares_the_reduction() {
    let l = sine(1000.0, -6.0, 48000);
    let r = sine(700.0, -40.0, 48000);
    for (link, linked) in [(100.0, true), (0.0, false)] {
        let mut v = plain(CLEAN, -30.0, 4.0, 0.0, 1.0, 100.0);
        v[LINK] = link;
        let (mut p, s) = plugin(SR, &v);
        let (yl, yr) = run_st(&mut p, &s, &v, &l, &r, None, 256);
        let gl = gain_db(&l, &yl, 24000, 48000);
        let gr = gain_db(&r, &yr, 24000, 48000);
        if linked {
            assert!((gl - gr).abs() < 0.05 && gl < -15.0, "{gl} {gr}");
        } else {
            assert!(gl < -15.0 && gr.abs() < 0.05, "{gl} {gr}");
        }
    }
}

#[test]
fn thick_keeps_the_lows() {
    let mut v = plain(CLEAN, -30.0, 10.0, 0.0, 1.0, 100.0);
    v[THICK] = 100.0;
    let lo = sine(40.0, -6.0, 48000);
    let hi = sine(2000.0, -6.0, 48000);
    let g_lo = gain_db(&lo, &run(&v, &lo), 24000, 48000);
    let g_hi = gain_db(&hi, &run(&v, &hi), 24000, 48000);
    assert!(g_lo > -1.5 && g_hi < -20.0, "{g_lo} {g_hi}");
    // At 0 % nothing changes against plain compression.
    v[THICK] = 0.0;
    assert!(gain_db(&lo, &run(&v, &lo), 24000, 48000) < -20.0);
}

#[test]
fn punch_lets_hits_through() {
    // Hits: a tone burst every 0.25 s.
    let x: Vec<f32> = (0..48000)
        .map(|i| {
            let t = (i % 12000) as f32 / SR;
            0.5 * (TAU * 200.0 * t).sin() * (-t * 12.0).exp()
        })
        .collect();
    let mut v = plain(CLEAN, -30.0, 10.0, 0.0, 0.1, 100.0);
    let a = run(&v, &x);
    v[PUNCH] = 100.0;
    let b = run(&v, &x);
    let first = |y: &[f32]| peak(&y[24000..24000 + 240]);
    let (pa, pb) = (db(first(&a)), db(first(&b)));
    assert!(pb > pa + 6.0, "{pa} {pb}");
    // Later in the hit the reduction is back.
    let late = |y: &[f32]| rms(&y[24000 + 2400..24000 + 4800]);
    assert!((db(late(&a)) - db(late(&b))).abs() < 2.0);
}

#[test]
fn look_ahead_latency_equals_the_measured_delay() {
    for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
        for k in 0..LOOKAHEAD_MS.len() {
            let mut v = plain(CLEAN, -30.0, 4.0, 0.0, 1.0, 100.0);
            v[LOOKAHEAD] = k as f32;
            let (mut p, s) = plugin(sr, &v);
            assert!(!p.needs_restart(&v));
            let mut x = vec![0.0f32; 4096];
            x[100] = 0.01; // below the threshold: gain 1
            let (y, _) = run_st(&mut p, &s, &v, &x, &x, None, 128);
            let at = y.iter().position(|s| s.abs() > 0.005).unwrap();
            assert_eq!(at - 100, p.latency() as usize, "{sr} {k}");
            assert_eq!(p.latency() as usize, lookahead_samples(sr, k));
            assert!((y[at] - 0.01).abs() < 1e-6);
            let mut w = v.clone();
            w[LOOKAHEAD] = ((k + 1) % LOOKAHEAD_MS.len()) as f32;
            assert!(p.needs_restart(&w));
        }
    }
    // Look-ahead catches the start of a hit.
    let x: Vec<f32> = (0..24000)
        .map(|i| {
            if i >= 12000 {
                0.5 * (TAU * 300.0 * i as f32 / SR).sin()
            } else {
                0.0
            }
        })
        .collect();
    let mut v = plain(FET, -30.0, 20.0, 0.0, 1.0, 100.0);
    let (mut p, s) = plugin(SR, &v);
    let (a, _) = run_st(&mut p, &s, &v, &x, &x, None, 256);
    v[LOOKAHEAD] = 3.0;
    let (mut p, s) = plugin(SR, &v);
    let (b, _) = run_st(&mut p, &s, &v, &x, &x, None, 256);
    let lat = p.latency() as usize;
    let pa = db(peak(&a[12000..12480]));
    let pb = db(peak(&b[12000 + lat..12480 + lat]));
    assert!(pb < pa - 6.0, "{pa} {pb}");
}

/// The largest second difference of a signal: a click or a step shows
/// up here far above a smooth tone's own.
fn d2(y: &[f32]) -> f32 {
    y.windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .fold(0.0f32, f32::max)
}

/// Run `x` in 100 ms blocks, letting `change` move the settings per block.
fn run_moving(v: &mut Vec<f32>, x: &[f32], change: impl Fn(usize, &mut Vec<f32>)) -> Vec<f32> {
    let (mut p, s) = plugin(SR, v);
    let mut out = Vec::new();
    for (k, c) in x.chunks(4800).enumerate() {
        change(k, v);
        let (y, _) = run_st(&mut p, &s, v, c, c, None, 4800);
        out.extend(y);
    }
    out
}

#[test]
fn moving_settings_do_not_click() {
    // A 150 Hz tone; the threshold jumps 30 dB, the mix, makeup and
    // output jump and auto makeup switches, with a fast attack (0.5 ms: with a 20 us attack a raw
    // peak detector steps its reduction at every half wave while the
    // threshold falls, as the hardware does). The output's second
    // difference must stay near the character's own.
    let x = sine(150.0, -6.0, 48000 * 2);
    let tone = d2(&x);
    for ch in 0..CHARACTERS.len() {
        let mut v = plain(ch, -10.0, 8.0, 0.0, 0.5, 300.0);
        v[DRIVE] = 30.0;
        // The character's own roughness at either threshold (a raw peak
        // detector with a 20 us attack follows the wave a little).
        let mut own = tone;
        for thr in [-10.0, -40.0] {
            for auto in [0.0, 1.0] {
                let mut w = v.clone();
                w[THRESHOLD] = thr;
                w[AUTO_MAKEUP] = auto;
                // The loudest the moving run gets (makeup up, output at 0).
                w[MAKEUP] = 6.0;
                own = own.max(d2(&run(&w, &x)[4800..]));
            }
        }
        let out = run_moving(&mut v, &x, |k, v| {
            v[THRESHOLD] = if k % 2 == 0 { -10.0 } else { -40.0 };
            v[MIX] = if k % 3 == 0 { 100.0 } else { 60.0 };
            v[MAKEUP] = if k % 4 < 2 { 0.0 } else { 6.0 };
            v[OUTPUT] = if k % 5 < 2 { 0.0 } else { -6.0 };
            v[AUTO_MAKEUP] = if k % 6 < 3 { 1.0 } else { 0.0 };
        });
        let got = d2(&out[4800..]);
        assert!(got < 2.0 * own, "{}: {got} vs {own}", CHARACTERS[ch]);
    }
    // Changing the character fades the colour and keeps the reduction:
    // no worse than the roughest character on its own (FET and Smash
    // read the raw peak, so their gain ripples on a low tone).
    let mut v = plain(CLEAN, -30.0, 4.0, 6.0, 1.0, 300.0);
    v[DRIVE] = 70.0;
    let mut own = 0.0f32;
    for ch in 0..CHARACTERS.len() {
        v[CHARACTER] = ch as f32;
        own = own.max(d2(&run(&v, &x)[4800..]));
    }
    let out = run_moving(&mut v, &x, |k, v| {
        v[CHARACTER] = (k % CHARACTERS.len()) as f32;
    });
    let got = d2(&out[4800..]);
    assert!(got < 1.5 * own, "{got} vs {own}");
}

#[test]
fn stable_at_extremes_and_all_rates() {
    let mut noise = Noise::new(5);
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 192000.0] {
        for corner in 0..8 {
            let mut v = defaults();
            for (i, p) in PARAMS.iter().enumerate() {
                let t = ((i * 7 + corner * 3) % 5) as f32 / 4.0;
                v[i] = p.sanitize(p.min + t * (p.max - p.min));
            }
            v[KEY_LISTEN] = 0.0;
            let (mut p, s) = plugin(sr, &v);
            let n = sr as usize;
            let x: Vec<f32> = (0..n)
                .map(|i| 2.0 * noise.next() * if i % 9000 < 300 { 1.0 } else { 0.01 })
                .collect();
            let key: Vec<f32> = x.iter().rev().copied().collect();
            let (y, z) = run_st(&mut p, &s, &v, &x, &key, Some((&key, &x)), 97);
            // At most +24 makeup, +30 auto, +24 output on a 2.0 peak.
            let lim = 2.0 * db_to_gain(24.0 + 30.0 + 24.0 + 1.0);
            assert!(peak(&y) < lim && peak(&z) < lim, "{sr} {corner}");
            // Denormal-sized input stays finite and silent-ish.
            p.reset();
            let tiny = vec![1e-30f32; 4096];
            let (a, _) = run_st(&mut p, &s, &v, &tiny, &tiny, None, 64);
            assert!(peak(&a) < 1e-3, "{sr} {corner}: {}", peak(&a));
        }
    }
}

#[test]
fn times_hold_at_every_rate() {
    // The same settings give the same reduction curve at every rate.
    let mut seen = Vec::new();
    for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
        for ch in 0..CHARACTERS.len() {
            let v = plain(ch, -30.0, 6.0, 4.0, 5.0, 150.0);
            let x = sine_at(sr, 440.0, -10.0, sr as usize);
            let y = run_sr(sr, &v, &x, None);
            let at = |t: f32| (t * sr) as usize;
            let g = gain_db(&x, &y, at(0.5), at(1.0));
            seen.push((sr, ch, g));
        }
    }
    for ch in 0..CHARACTERS.len() {
        let gs: Vec<f32> = seen.iter().filter(|s| s.1 == ch).map(|s| s.2).collect();
        let (lo, hi) = gs
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), &g| (a.min(g), b.max(g)));
        assert!(hi - lo < 0.3, "{}: {gs:?}", CHARACTERS[ch]);
    }
}

/// The level of each 10 ms frame in dB (down to -90), and of its
/// first difference (the top end), for comparing presets.
fn features(x: &[f32]) -> Vec<f32> {
    let f = 480;
    let mut v: Vec<f32> = x.chunks_exact(f).map(|c| db(rms(c)).max(-90.0)).collect();
    let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
    v.extend(d.chunks_exact(f).map(|c| db(rms(c)).max(-90.0)));
    v
}

fn mean_distance(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(p, q)| (p - q).abs()).sum::<f32>() / a.len() as f32
}

/// Every factory preset on the test material: output level within 1 dB
/// of the input (measured after the auto makeup settles), it changes the
/// sound, and no two presets sound alike.
#[test]
fn presets_are_level_matched_and_distinct() {
    let x = material(6.0);
    let from = 96000;
    let ex = features(&x[from..]);
    let mut seen: Vec<(String, Vec<f32>)> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for i in 0..FACTORY.len() {
        let v = preset(i);
        let name = preset_name(i);
        let y = run_sr(SR, &v, &x, None);
        let (mut p, _) = plugin(SR, &v);
        p.reset();
        let lat = p.latency() as usize;
        let level = gain_db(
            &x[from..x.len() - lat],
            &y[from + lat..],
            0,
            x.len() - lat - from,
        );
        if level.abs() >= 1.0 {
            bad.push(format!("{name}: {level} dB"));
        }
        let ey = features(&y[from + lat..]);
        let n = ex.len().min(ey.len());
        let d = mean_distance(&ey[..n], &ex[..n]);
        let mut near = (f32::MAX, "-".to_string());
        for (other, o) in &seen {
            let n = o.len().min(ey.len());
            let d = mean_distance(&ey[..n], &o[..n]);
            if d < near.0 {
                near = (d, other.clone());
            }
        }
        let near_text = if near.0 < f32::MAX {
            format!("{:.2} {}", near.0, near.1)
        } else {
            "-".to_string()
        };
        eprintln!("{name:24} {level:+.2} dB  dry {d:.2}  nearest {near_text}");
        if i > 0 && d <= 0.2 {
            bad.push(format!("{name} changes the sound: {d}"));
        }
        if near.0 <= 0.3 {
            bad.push(format!("{name} is like {}: {}", near.1, near.0));
        }
        seen.push((name, ey));
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn factory_presets_are_complete_and_unique() {
    assert!((30..=40).contains(&FACTORY.len()), "{}", FACTORY.len());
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
        "Fat Kick",
        "Kick Punch",
        "Snare Crack",
        "Fat Snare",
        "Room Smash",
        "Drum Bus Glue",
        "Parallel Drum Crush",
        "NIRUBEAT Machine Bus",
        "Industrial Squash",
        "Doom Drum Weight",
        "Beat Glue",
        "Kick Pump",
        "Mix Bus Glue",
        "Master Gentle",
        "Clean Vocal Level",
        "Death Growl Wall",
        "Doom Chant",
        "Whisper Upfront",
        "Backing Vocals",
        "Bass Even",
        "Goth Bass Pick",
        "Sludge Bass",
        "Guitar Wall",
        "Clean Guitar Sustain",
        "Acoustic Strum",
        "Pad Breathe",
        "Drone Glue",
        "Synth Lead",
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
            !p.help.is_empty() && p.help.chars().count() < 40,
            "{}: {}",
            p.key,
            p.help
        );
        assert!(!p.help.contains('\u{2013}') && !p.help.contains('\u{2014}'));
    }
    for t in CHARACTER_HELP {
        assert!(t.chars().count() < 40, "{t}");
    }
}

#[test]
fn display_help_covers_both_displays() {
    let shared = niruaudio::plugin::new_shared::<NiruComp>();
    for (id, r) in [
        (display::HISTORY, display::HISTORY_RECT),
        (display::CURVE, display::CURVE_RECT),
    ] {
        let mut y = 1.0;
        while y < r.h {
            let mut x = 1.0;
            while x < r.w {
                let t = NiruComp::display_help(id, x, y, r, &shared)
                    .unwrap_or_else(|| panic!("no help at {id} {x} {y}"));
                assert!(!t.is_empty() && t.chars().count() < 40, "{t}");
                x += 5.0;
            }
            y += 5.0;
        }
    }
    for ch in 0..CHARACTERS.len() {
        shared.set(CHARACTER, ch as f32);
        let t = NiruComp::display_help(display::CURVE, 20.0, 6.0, display::CURVE_RECT, &shared);
        assert_eq!(t.as_deref(), Some(CHARACTER_HELP[ch]));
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
                // Label above, value below, scale dots around.
                R::new(x - 30.0, y - size * 0.5 - 17.0, 60.0, size + 34.0)
            }
            Widget::Switch { param, rect, .. } => {
                used[*param] = true;
                // The engraved label sits 15 px above.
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
    // 716 since the multiband row (0.16); NIRUSYNTH is 748.
    assert!(spec.width <= 980.0 && spec.height <= 716.0);
}

#[test]
fn the_plugin_fills_the_scope_and_reports_reduction() {
    let v = preset(1);
    let (mut p, s) = plugin(SR, &v);
    let x = material(3.0);
    let _ = run_st(&mut p, &s, &v, &x, &x, None, 256);
    let pos = s.scope[engine::scope::POS].get();
    assert!(pos > 10.0, "{pos}");
    let top = (0..engine::scope::HIST_LEN)
        .map(|i| s.scope[engine::scope::IN + i].get())
        .fold(-200.0f32, f32::max);
    assert!((-12.0..0.0).contains(&top), "input peak {top}");
    let deepest = (0..engine::scope::HIST_LEN)
        .map(|i| s.scope[engine::scope::GR + i].get())
        .fold(0.0f32, f32::max);
    assert!(deepest > 3.0, "{deepest}");
    assert!(s.scope[engine::scope::AUTO_MK].get() > 0.5);
}

/// A moving frame of the editor (both displays changing) is cheap.
#[test]
fn a_moving_frame_is_cheap() {
    let shared = niruaudio::plugin::new_shared::<NiruComp>();
    let p = parse_preset(&PARAMS, FACTORY[1], true);
    shared.apply(&p.values, &p.name, false);
    let mut dsp = NiruComp::new(SR, 512, shared.clone());
    let v = shared.snapshot();
    let x = material(4.0);
    let _ = run_st(&mut dsp, &shared, &v, &x, &x, None, 512);
    let mut ed = niruaudio::gui::Editor::new(
        niruaudio::plugin::editor_spec::<NiruComp>(),
        NiruComp::info(),
        &PARAMS,
        FACTORY,
        shared.clone(),
        1.0,
    );
    ed.preview_theme("niru-noir", 1.0);
    ed.tick();
    // Many frames, the median of the quickest half: the other tests (and
    // other builds) running at the same time only add time.
    let frames = 160;
    let mut times = Vec::new();
    for k in 0..frames {
        let c = &x[(k * 960) % 96000..][..960];
        let _ = run_st(&mut dsp, &shared, &v, c, c, None, 480);
        let t = thread_cpu_ns();
        ed.tick();
        times.push(thread_cpu_ns() - t);
    }
    times.sort();
    // In CPU time of this thread.
    let ms = times[frames / 4] as f64 * 1e-6;
    eprintln!("a moving frame: {ms:.2} ms");
    if !cfg!(debug_assertions) {
        assert!(ms < 1.0, "{ms} ms");
    }
}

#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

extern "C" {
    fn clock_gettime(clock: i32, ts: *mut Timespec) -> i32;
}

/// CPU time of this thread (ns): CLOCK_THREAD_CPUTIME_ID, so time spent
/// waiting while other builds run does not count. Falls back to the
/// scheduler's account in /proc.
fn thread_cpu_ns() -> u64 {
    let mut ts = Timespec { sec: 0, nsec: 0 };
    // SAFETY: `ts` is a valid out pointer; clock 3 is the thread CPU clock on Linux.
    if unsafe { clock_gettime(3, &mut ts) } == 0 {
        return ts.sec as u64 * 1_000_000_000 + ts.nsec as u64;
    }
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

#[test]
fn cost_is_low() {
    // Everything on: link 50 %, key high-pass, look-ahead, punch, thick,
    // drive and auto makeup, with a sidechain connected.
    for ch in 0..CHARACTERS.len() {
        let mut v = plain(ch, -30.0, 4.0, 6.0, 5.0, 150.0);
        v[AUTO_MAKEUP] = 1.0;
        v[AUTO_RELEASE] = 1.0;
        v[LINK] = 50.0;
        v[KEY_HPF] = 80.0;
        v[LOOKAHEAD] = 2.0;
        v[PUNCH] = 50.0;
        v[THICK] = 50.0;
        v[DRIVE] = 50.0;
        let (mut p, s) = plugin(SR, &v);
        let x = material(2.0);
        let key: Vec<f32> = x.iter().rev().copied().collect();
        // Best of many runs: other tests running at the same time only add.
        let mut best = f64::MAX;
        for _ in 0..20 {
            let t0 = thread_cpu_ns();
            let (y, _) = run_st(&mut p, &s, &v, &x, &key, Some((&key, &x)), 256);
            let spent = (thread_cpu_ns() - t0) as f64 * 1e-9;
            best = best.min(spent);
            assert!(y[0].is_finite());
        }
        let share = best / 2.0 * 100.0;
        eprintln!(
            "NIRUCOMP {} all on: {share:.2} % of a core at 48 kHz stereo",
            CHARACTERS[ch]
        );
        if !cfg!(debug_assertions) && thread_cpu_ns() > 0 {
            assert!(share < 1.5, "{share} % of a core");
        }
    }
}

#[test]
fn fast_math_matches() {
    for k in 1..4000 {
        let x = k as f32 * 0.0137;
        assert!((engine::fast_log2(x) - x.log2()).abs() < 1e-3, "{x}");
        let y = k as f32 * 0.01 - 20.0;
        assert!((engine::fast_exp2(y) / y.exp2() - 1.0).abs() < 1e-3, "{y}");
    }
}

/// Auto Makeup was a toggle up to 0.15 and is Off / Riding / Static now:
/// a saved project keeps what it had (On is Riding), a new instance starts
/// on Static.
#[test]
fn auto_makeup_states_from_0_15_keep_their_meaning() {
    use niruaudio::preset::parse;
    let on = "[params]\nauto_makeup = 1\n";
    let off = "[params]\nauto_makeup = 0\n";
    let word = "[params]\nauto_makeup = true\n";
    assert_eq!(parse(&PARAMS, on).1[AUTO_MAKEUP], MK_RIDING as f32);
    assert_eq!(parse(&PARAMS, off).1[AUTO_MAKEUP], 0.0);
    assert_eq!(parse(&PARAMS, word).1[AUTO_MAKEUP], MK_RIDING as f32);
    assert_eq!(PARAMS[AUTO_MAKEUP].default, MK_STATIC as f32);
    // A full state written now reads back to the same choice.
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    for m in [0.0, 1.0, 2.0] {
        v[AUTO_MAKEUP] = m;
        let t = niruaudio::preset::write(&PARAMS, &[], &v);
        assert_eq!(parse(&PARAMS, &t).1[AUTO_MAKEUP], m, "{t}");
    }
}

/// Static makeup follows the settings and not the music: the gain after a
/// loud passage is the same as before it.
#[test]
fn static_makeup_does_not_ride() {
    let mut v: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    v[AUTO_MAKEUP] = MK_STATIC as f32;
    v[THRESHOLD] = -24.0;
    v[RATIO] = 4.0;
    let quiet = 0.01f32;
    let mut x = Vec::new();
    for k in 0..3 * 48000 {
        let a = if (48000..2 * 48000).contains(&k) {
            0.5
        } else {
            quiet
        };
        x.push(a * (k as f32 * 0.05).sin());
    }
    let mut e = crate::engine::Engine::new(48000.0, 0);
    let (mut l, mut r) = (x.clone(), x.clone());
    for (cl, cr) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
        e.process(&v, None, cl, cr, None);
    }
    let rms = |a: &[f32]| (a.iter().map(|s| s * s).sum::<f32>() / a.len() as f32).sqrt();
    let before = rms(&l[24000..48000]) / rms(&x[24000..48000]);
    let after = rms(&l[2 * 48000 + 36000..]) / rms(&x[2 * 48000 + 36000..]);
    assert!((before / after - 1.0).abs() < 0.02, "{before} {after}");
    assert!(
        before > 1.5,
        "static makeup should lift a quiet part: {before}"
    );
}

fn tone(f: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| amp * (TAU * f * i as f32 / SR).sin())
        .collect()
}

#[test]
fn multiband_bands_sum_flat_when_idle() {
    // No compression (ratio 1): the three bands add up to the input's
    // level at every frequency (an all-pass), within 0.1 dB.
    let mut v = plain(CLEAN, 0.0, 1.0, 0.0, 10.0, 100.0);
    v[BANDS] = 1.0;
    for f in [40.0, 150.0, 400.0, 1000.0, 3000.0, 8000.0, 16000.0] {
        let x = tone(f, 0.3, 24000);
        let y = run(&v, &x);
        let g = db(rms(&y[12000..]) / rms(&x[12000..]));
        assert!(g.abs() < 0.1, "{f} Hz: {g:+.2} dB");
    }
}

#[test]
fn multiband_keeps_the_highs_from_pumping_with_the_bass() {
    // A loud 60 Hz pulse and a steady quiet 5 kHz tone: in one band the
    // bass turns the tone down with it; in three bands the tone stays.
    let n = 96000;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let pulse = if (t * 2.0).fract() < 0.5 { 0.8 } else { 0.05 };
            pulse * (TAU * 60.0 * t).sin() + 0.05 * (TAU * 5000.0 * t).sin()
        })
        .collect();
    let mut v = plain(CLEAN, -30.0, 8.0, 0.0, 1.0, 40.0);
    let tone_swing = |y: &[f32]| {
        // The 5 kHz part's level in the loud and the quiet half-seconds.
        let mut hp = crate::filter::Biquad::default();
        hp.design(niruaudio::dsp::Shape::HighPass, SR, 2500.0, 0.707, 0.0);
        let mut hp2 = hp;
        let h: Vec<f32> = y.iter().map(|&s| hp2.tick(hp.tick(s))).collect();
        let loud = rms(&h[48000 + 1200..48000 + 10800]);
        let quiet = rms(&h[48000 + 13200..48000 + 22800]);
        db(loud / quiet)
    };
    let single = tone_swing(&run(&v, &x));
    v[BANDS] = 1.0;
    let multi = tone_swing(&run(&v, &x));
    eprintln!("MB swing single {single:.1} multi {multi:.1}");
    assert!(single < -6.0, "single band should pump: {single}");
    assert!(multi.abs() < 1.0, "the highs must stay: {multi}");
}

#[test]
fn switching_bands_does_not_click() {
    let n = 48000;
    let x = tone(220.0, 0.5, n);
    let mut v = plain(FET, -20.0, 4.0, 6.0, 5.0, 100.0);
    let (mut p, s) = plugin(SR, &v);
    let (a, _) = run_st(&mut p, &s, &v, &x, &x, None, 256);
    v[BANDS] = 1.0;
    let (b, _) = run_st(&mut p, &s, &v, &x, &x, None, 256);
    v[BANDS] = 0.0;
    let (c, _) = run_st(&mut p, &s, &v, &x, &x, None, 256);
    let d2 = |y: &[f32]| {
        y.windows(3)
            .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    // Steady in either mode (the bands compress the 220 Hz tone a little
    // differently: part of it is in the low band).
    let steady = d2(&a[24000..]).max(d2(&b[24000..]));
    let worst = d2(&b).max(d2(&c));
    assert!(worst < 2.0 * steady, "{worst} against {steady}");
}

#[test]
fn single_mode_ignores_the_band_settings() {
    // Projects from before 0.16 (Bands Single): the band controls do
    // nothing, the output is the one compressor's, sample for sample.
    let x: Vec<f32> = {
        let mut nz = Noise::new(5);
        (0..24000).map(|_| 0.4 * nz.next()).collect()
    };
    let v = plain(OPTO, -24.0, 4.0, 6.0, 10.0, 200.0);
    let a = run(&v, &x);
    let mut w = v.clone();
    w[X_LOW] = 500.0;
    w[LOW_THR] = -20.0;
    w[HIGH_THR] = 10.0;
    assert_eq!(a, run(&w, &x));
}

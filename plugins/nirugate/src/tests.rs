use super::*;
use niruaudio::dsp::{db_to_gain, gain_to_db, Noise};
use niruaudio::plugin::Transport;
use niruaudio::preset::parse_preset;
use std::f32::consts::TAU;

const SR: f32 = 48000.0;

fn preset(i: usize) -> Vec<f32> {
    parse_preset(&PARAMS, FACTORY[i], true).values
}

fn preset_named(name: &str) -> Vec<f32> {
    FACTORY
        .iter()
        .map(|t| parse_preset(&PARAMS, t, true))
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("{name}"))
        .values
}

/// Everything off: only the look-ahead delay remains.
fn neutral() -> Vec<f32> {
    let mut v = defaults();
    v[GATE_ON] = 0.0;
    v[SHAPE_ON] = 0.0;
    v[DUCK_MODE] = DUCK_OFF as f32;
    v
}

/// A plugin instance with `v` loaded (so the look-ahead is right).
fn plugin(sr: f32, v: &[f32]) -> (NiruGate, Arc<Shared>) {
    let shared = niruaudio::plugin::new_shared::<NiruGate>();
    shared.sample_rate.set(sr);
    for (i, x) in v.iter().enumerate() {
        shared.set(i, *x);
    }
    let p = NiruGate::new(sr, 512, shared.clone());
    (p, shared)
}

struct Run<'a> {
    transport: Transport,
    sidechain: Option<&'a [f32]>,
    block: usize,
}

impl Default for Run<'_> {
    fn default() -> Self {
        Run {
            transport: Transport::default(),
            sidechain: None,
            block: 256,
        }
    }
}

/// Run mono `input` (on both channels) through the plugin; checks stereo
/// stays linked and finite. With `sidechain`, it feeds `Context::sidechain`.
fn run_with(p: &mut NiruGate, shared: &Shared, v: &[f32], input: &[f32], o: &Run) -> Vec<f32> {
    let mut l = input.to_vec();
    let mut r = input.to_vec();
    let rate = shared.sample_rate.get();
    let mut start = 0;
    while start < l.len() {
        let end = (start + o.block).min(l.len());
        let mut tr = o.transport;
        if let Some(b) = tr.beats {
            tr.beats = Some(b + start as f64 / rate as f64 * tr.bpm() / 60.0);
        }
        let sc = o.sidechain.map(|s| (&s[start..end], &s[start..end]));
        let ctx = Context {
            transport: tr,
            shared,
            sample_rate: rate,
            notes: &[],
            block_offset: 0,
            sidechain: sc,
        };
        p.process(v, &ctx, &mut l[start..end], &mut r[start..end]);
        start = end;
    }
    for (a, b) in l.iter().zip(&r) {
        assert!(a.is_finite() && b.is_finite());
        assert!((a - b).abs() < 1e-6, "stereo must stay linked");
    }
    l
}

fn run(v: &[f32], input: &[f32]) -> Vec<f32> {
    let (mut p, s) = plugin(SR, v);
    run_with(&mut p, &s, v, input, &Run::default())
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| (v * v) as f64).sum::<f64>() / x.len().max(1) as f64).sqrt() as f32
}

fn db(x: f32) -> f32 {
    gain_to_db(x)
}

fn sine(f: f32, db_peak: f32, n: usize) -> Vec<f32> {
    let a = db_to_gain(db_peak);
    (0..n)
        .map(|i| a * (TAU * f * i as f32 / SR).sin())
        .collect()
}

/// A tone whose level changes every `seg` samples (dB peak per segment).
fn steps(f: f32, levels: &[f32], seg: usize) -> Vec<f32> {
    let mut x = Vec::with_capacity(levels.len() * seg);
    for (k, &lv) in levels.iter().enumerate() {
        let a = db_to_gain(lv);
        for i in 0..seg {
            let t = (k * seg + i) as f32 / SR;
            x.push(a * (TAU * f * t).sin());
        }
    }
    x
}

/// The gain the plugin applied over a window, from output over input.
fn gain_db(input: &[f32], output: &[f32], from: usize, to: usize) -> f32 {
    db(rms(&output[from..to]) / rms(&input[from..to]).max(1e-12))
}

fn gate_values(thr: f32, hyst: f32, hold_ms: f32) -> Vec<f32> {
    let mut v = neutral();
    v[GATE_ON] = 1.0;
    v[GATE_MODE] = MODE_GATE as f32;
    v[THRESHOLD] = thr;
    v[HYSTERESIS] = hyst;
    v[HOLD] = hold_ms;
    v[ATTACK] = 0.05;
    v[RELEASE] = 5.0;
    v[RANGE] = 60.0;
    v
}

#[test]
fn silence_in_gives_silence_out() {
    for i in 0..FACTORY.len() {
        let v = preset(i);
        let (mut p, s) = plugin(SR, &v);
        let o = Run {
            transport: Transport {
                playing: true,
                tempo: 120.0,
                beats: Some(0.0),
                ..Default::default()
            },
            ..Default::default()
        };
        let out = run_with(&mut p, &s, &v, &vec![0.0; 96000], &o);
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak < 1e-12, "preset {i}: {peak}");
    }
}

#[test]
fn gate_opens_and_closes_at_threshold_with_hysteresis_and_hold() {
    // Threshold -30, close at -36, hold 100 ms.
    let v = gate_values(-30.0, 6.0, 100.0);
    let seg = 24000; // 0.5 s
                     // closed, open, inside the band (stays open), below (hold, then closed),
                     // inside the band again (stays closed).
    let levels = [-45.0, -24.0, -33.0, -45.0, -33.0];
    let x = steps(200.0, &levels, seg);
    let (mut p, s) = plugin(SR, &v);
    let mut open = Vec::new();
    let mut out = Vec::new();
    for chunk in x.chunks(240) {
        let y = run_with(&mut p, &s, &v, chunk, &Run::default());
        out.extend(y);
        open.push(p.engine().gate_open);
    }
    let blk = |sample: usize| open[sample / 240];
    let g = |k: usize, a: f32, b: f32| {
        gain_db(
            &x,
            &out,
            k * seg + (a * seg as f32) as usize,
            k * seg + (b * seg as f32) as usize,
        )
    };
    assert!(!blk(seg / 2), "below threshold: closed");
    assert!(g(0, 0.3, 0.9) < -55.0, "{}", g(0, 0.3, 0.9));
    assert!(blk(seg + seg / 2), "above threshold: open");
    assert!(g(1, 0.3, 0.9).abs() < 0.2, "{}", g(1, 0.3, 0.9));
    assert!(
        blk(2 * seg + seg / 2),
        "in the hysteresis band it stays open"
    );
    assert!(g(2, 0.1, 0.9).abs() < 0.2);
    // Below the close level: held for 100 ms (plus the detector decay).
    let below = 3 * seg;
    assert!(blk(below + (0.08 * SR) as usize), "held open");
    assert!(!blk(below + (0.16 * SR) as usize), "closed after the hold");
    assert!(g(3, 0.5, 0.9) < -55.0);
    assert!(
        !blk(4 * seg + seg / 2),
        "the band does not reopen a closed gate"
    );
    assert!(g(4, 0.1, 0.9) < -55.0);
    // Gain reduction reaches the meter slot.
    assert!(p.reduction_db() > 50.0, "{}", p.reduction_db());
}

#[test]
fn expander_turns_down_by_the_ratio() {
    let mut v = gate_values(-30.0, 0.0, 0.0);
    v[RANGE] = 60.0;
    v[RELEASE] = 20.0;
    for (mode, ratio_m1) in [(1usize, 1.0f32), (2, 3.0)] {
        v[GATE_MODE] = mode as f32;
        let x = sine(200.0, -40.0, 48000);
        let y = run(&v, &x);
        let g = gain_db(&x, &y, 24000, 48000);
        let expect = -10.0 * ratio_m1;
        assert!((g - expect).abs() < 1.5, "mode {mode}: {g} vs {expect}");
    }
}

#[test]
fn look_ahead_latency_equals_the_measured_delay() {
    for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
        for k in 0..LOOKAHEAD_MS.len() {
            let mut v = neutral();
            v[LOOKAHEAD] = k as f32;
            let (mut p, s) = plugin(sr, &v);
            let lat = p.latency() as usize;
            assert_eq!(lat, (sr * LOOKAHEAD_MS[k] * 0.001).round() as usize);
            assert_eq!(p.tail_samples() as usize, lat);
            let mut x = vec![0.0; lat + 3000];
            x[1000] = 1.0;
            let y = run_with(&mut p, &s, &v, &x, &Run::default());
            let at = y.iter().enumerate().fold((0, 0.0f32), |m, (i, s)| {
                if s.abs() > m.1 {
                    (i, s.abs())
                } else {
                    m
                }
            });
            assert_eq!(at.0 - 1000, lat, "{sr} Hz choice {k}");
            assert!((at.1 - 1.0).abs() < 1e-6);
            // A change of look-ahead asks for a restart and applies on reset.
            let mut w = v.clone();
            w[LOOKAHEAD] = ((k + 1) % LOOKAHEAD_MS.len()) as f32;
            assert!(p.needs_restart(&w));
            s.set(LOOKAHEAD, w[LOOKAHEAD]);
            p.reset();
            assert!(!p.needs_restart(&w));
            assert_eq!(
                p.latency() as usize,
                (sr * LOOKAHEAD_MS[(k + 1) % LOOKAHEAD_MS.len()] * 0.001).round() as usize
            );
        }
    }
}

#[test]
fn look_ahead_opens_before_the_hit() {
    // A hit after silence: with 5 ms look-ahead the first 2 ms pass whole.
    let mut v = gate_values(-30.0, 4.0, 10.0);
    v[ATTACK] = 2.0;
    let mut x = vec![0.0; 48000];
    for i in 0..4800 {
        x[24000 + i] = 0.5 * (TAU * 100.0 * i as f32 / SR).sin();
    }
    let first = |v: &[f32]| {
        let (mut p, s) = plugin(SR, v);
        let lat = p.latency() as usize;
        let y = run_with(&mut p, &s, v, &x, &Run::default());
        let a = 24000 + lat;
        db(rms(&y[a..a + 96]) / rms(&x[24000..24096]))
    };
    let none = first(&v);
    v[LOOKAHEAD] = 3.0;
    let ahead = first(&v);
    assert!(none < -3.0, "without look-ahead the start is lost: {none}");
    assert!(ahead > -0.5, "with look-ahead it passes: {ahead}");
}

#[test]
fn key_filter_changes_detection() {
    let v = gate_values(-30.0, 4.0, 0.0);
    // 60 Hz at -20 dB opens the gate; a 500 Hz key high-pass ignores it.
    let low = sine(60.0, -20.0, 48000);
    assert!(gain_db(&low, &run(&v, &low), 24000, 48000).abs() < 0.3);
    let mut w = v.clone();
    w[KEY_HPF] = 500.0;
    assert!(gain_db(&low, &run(&w, &low), 24000, 48000) < -50.0);
    // 8 kHz at -20 dB, a 500 Hz key low-pass ignores it.
    let high = sine(8000.0, -20.0, 48000);
    assert!(gain_db(&high, &run(&v, &high), 24000, 48000).abs() < 0.3);
    let mut w = v.clone();
    w[KEY_LPF] = 500.0;
    assert!(gain_db(&high, &run(&w, &high), 24000, 48000) < -50.0);
}

#[test]
fn sidechain_keys_the_gate_and_falls_back_to_internal() {
    let mut v = gate_values(-30.0, 4.0, 0.0);
    v[KEY_SOURCE] = 1.0;
    // The track is loud enough to open on its own.
    let x = sine(200.0, -20.0, 48000);
    // Quiet key: the sidechain holds the gate shut.
    let quiet = sine(100.0, -60.0, 48000);
    let (mut p, s) = plugin(SR, &v);
    let o = Run {
        sidechain: Some(&quiet),
        ..Default::default()
    };
    let y = run_with(&mut p, &s, &v, &x, &o);
    assert!(gain_db(&x, &y, 24000, 48000) < -50.0);
    assert_eq!(s.scope[engine::scope::FLAGS].get() as u32 & 5, 5);
    // A loud burst on the key opens it, the track itself stays the same.
    let mut key = vec![0.0; 48000];
    key[24000..36000].copy_from_slice(&sine(100.0, -10.0, 12000));
    let (mut p, s) = plugin(SR, &v);
    let o = Run {
        sidechain: Some(&key),
        ..Default::default()
    };
    let y = run_with(&mut p, &s, &v, &x, &o);
    assert!(gain_db(&x, &y, 4800, 23000) < -50.0, "closed before");
    assert!(
        gain_db(&x, &y, 26000, 35000).abs() < 0.3,
        "open with the key"
    );
    assert!(gain_db(&x, &y, 40000, 48000) < -50.0, "closed after");
    // No sidechain from the host: the input keys the gate.
    let y = run(&v, &x);
    assert!(gain_db(&x, &y, 24000, 48000).abs() < 0.3);
}

#[test]
fn key_listen_plays_the_filtered_key() {
    let mut v = gate_values(-30.0, 4.0, 0.0);
    v[KEY_LISTEN] = 1.0;
    v[KEY_HPF] = 1000.0;
    let low = sine(60.0, -6.0, 48000);
    let y = run(&v, &low);
    assert!(gain_db(&low, &y, 24000, 48000) < -40.0);
    let high = sine(5000.0, -6.0, 48000);
    let y = run(&v, &high);
    assert!(gain_db(&high, &y, 24000, 48000).abs() < 0.5);
    // From the sidechain when asked.
    v[KEY_SOURCE] = 1.0;
    let (mut p, s) = plugin(SR, &v);
    let o = Run {
        sidechain: Some(&high),
        ..Default::default()
    };
    let y = run_with(&mut p, &s, &v, &vec![0.0; 48000], &o);
    assert!((db(rms(&y[24000..])) - db(rms(&high[24000..]))).abs() < 0.5);
}

/// Drum-like hits: a sharp onset, an exponential decay, every 250 ms.
fn hits(peak_db: f32, n: usize) -> Vec<f32> {
    let a = db_to_gain(peak_db);
    let mut noise = Noise::new(9);
    (0..n)
        .map(|i| {
            let t = (i % 12000) as f32 / SR;
            let env = (-t / 0.06).exp();
            a * env * (0.7 * (TAU * 180.0 * t).sin() + 0.3 * noise.next())
        })
        .collect()
}

/// Energy (dB) of the first `a..b` ms after each hit, summed over hits 2..
fn window_db(x: &[f32], a: f32, b: f32) -> f32 {
    let (a, b) = ((a * 48.0) as usize, (b * 48.0) as usize);
    let mut e = 0.0f64;
    for h in 2..x.len() / 12000 {
        for s in &x[h * 12000 + a..h * 12000 + b] {
            e += (*s as f64) * (*s as f64);
        }
    }
    10.0 * e.max(1e-30).log10() as f32
}

#[test]
fn transient_shaper_moves_attack_and_sustain_and_is_level_independent() {
    let base = {
        let mut v = neutral();
        v[SHAPE_ON] = 1.0;
        v
    };
    let mut results = Vec::new();
    for level in [-6.0f32, -30.0] {
        let x = hits(level, 12000 * 10);
        let change = |att: f32, sus: f32| {
            let mut v = base.clone();
            v[TR_ATTACK] = att;
            v[TR_SUSTAIN] = sus;
            let y = run(&v, &x);
            (
                window_db(&y, 0.0, 6.0) - window_db(&x, 0.0, 6.0),
                window_db(&y, 60.0, 200.0) - window_db(&x, 60.0, 200.0),
            )
        };
        let up = change(12.0, 0.0);
        let down = change(-12.0, 0.0);
        let sus_up = change(0.0, 12.0);
        let sus_down = change(0.0, -12.0);
        eprintln!(
            "{level} dB: attack +12 {up:?} -12 {down:?}, sustain +12 {sus_up:?} -12 {sus_down:?}"
        );
        assert!(up.0 > 4.0 && up.1.abs() < 1.0, "{up:?}");
        assert!(down.0 < -4.0 && down.1.abs() < 1.0, "{down:?}");
        assert!(sus_up.1 > 4.0 && sus_up.0 < 1.5, "{sus_up:?}");
        assert!(sus_down.1 < -4.0 && sus_down.0 > -1.5, "{sus_down:?}");
        results.push([up, down, sus_up, sus_down]);
    }
    // The same change at -6 and -30 dBFS.
    for (a, b) in results[0].iter().zip(results[1].iter()) {
        assert!(
            (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5,
            "{a:?} {b:?}"
        );
    }
}

#[test]
fn clip_guard_keeps_peaks_under_full_scale() {
    let mut v = neutral();
    v[SHAPE_ON] = 1.0;
    v[TR_ATTACK] = 15.0;
    v[CLIP_GUARD] = 1.0;
    let x = hits(-1.0, 12000 * 4);
    let y = run(&v, &x);
    let peak = y.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak <= 1.0, "{peak}");
    // Below -1 dBFS it does nothing.
    assert_eq!(engine::soft_ceiling(0.5), 0.5);
}

/// Energy away from `f` (its harmonics and sidebands) relative to the
/// energy at `f`, in dB: how much the gain moves inside a steady tone.
fn distortion_db(x: &[f32], f: f32) -> f32 {
    use niruaudio::dsp::fft::{hann, Complex, Fft};
    let n = 1usize << 16;
    let x = &x[x.len() - n..];
    let w = hann(n);
    let mut buf: Vec<Complex> = (0..n).map(|i| Complex::new(x[i] * w[i], 0.0)).collect();
    Fft::new(n).forward(&mut buf);
    let bin = SR / n as f32;
    let (mut on, mut off) = (0.0f64, 0.0f64);
    for (k, c) in buf.iter().enumerate().take(n / 2).skip(2) {
        let p = c.norm_sqr() as f64;
        if (k as f32 * bin - f).abs() < 4.0 * bin {
            on += p;
        } else {
            off += p;
        }
    }
    (10.0 * (off / on.max(1e-30)).log10()) as f32
}

#[test]
fn low_notes_near_the_threshold_do_not_chatter() {
    // E1 (41.2 Hz, a down-tuned bass or 7-string guitar) 1 dB over the
    // threshold, Hold 0 and a fast release: the old detector (8 ms decay
    // from each peak) fell below the close level between the peaks, so
    // the gate flapped at twice the note; it now holds the peak 12.5 ms.
    let f = 41.2;
    let x = sine(f, -29.0, 96000 + 65536);
    let mut v = gate_values(-30.0, 4.0, 0.0);
    v[RELEASE] = 20.0;
    let mut out = Vec::new();
    for hold in [0.0f32, 12.5] {
        let (mut p, s) = plugin(SR, &v);
        p.engine_mut().env_hold_ms = hold;
        let y = run_with(&mut p, &s, &v, &x, &Run::default());
        // The gain over the steady part (where the tone is not near zero).
        let lo = (x.len() - 65536..x.len())
            .filter(|&i| x[i].abs() > 0.02)
            .map(|i| y[i] / x[i])
            .fold(f32::MAX, f32::min);
        out.push((distortion_db(&y, f), db(lo)));
    }
    eprintln!(
        "E1 near the threshold: (distortion, lowest gain) before {:?}, now {:?}",
        out[0], out[1]
    );
    assert!(
        out[0].0 > -35.0 && out[0].1 < -1.5,
        "the old detector chattered: {:?}",
        out[0]
    );
    // Now the gate stays open: the gain does not move (the measure's own
    // floor, the window's leakage, is about -48 dB).
    assert!(out[1].0 < -45.0 && out[1].1 > -0.01, "{:?}", out[1]);
    // The same with a keyed ducker on a bass under a held low note.
    let mut v = neutral();
    v[DUCK_MODE] = DUCK_SELF as f32;
    v[DUCK_DEPTH] = 12.0;
    v[DUCK_THRESHOLD] = -32.0;
    v[DUCK_ATTACK] = 1.0;
    v[DUCK_HOLD] = 0.0;
    v[DUCK_RELEASE] = 10.0;
    let mut out = Vec::new();
    for hold in [0.0f32, 12.5] {
        let (mut p, s) = plugin(SR, &v);
        p.engine_mut().env_hold_ms = hold;
        let y = run_with(&mut p, &s, &v, &x, &Run::default());
        out.push(distortion_db(&y, f));
    }
    eprintln!(
        "self duck on E1: distortion {:.1} dB before, {:.1} dB now",
        out[0], out[1]
    );
    assert!(out[1] < out[0] - 20.0, "{out:?}");
}

#[test]
fn ducker_ducks_while_the_key_is_present_and_recovers() {
    let mut v = neutral();
    v[DUCK_MODE] = DUCK_KEY as f32;
    v[DUCK_DEPTH] = 12.0;
    v[DUCK_THRESHOLD] = -30.0;
    v[DUCK_ATTACK] = 1.0;
    v[DUCK_HOLD] = 20.0;
    v[DUCK_RELEASE] = 100.0;
    let x = sine(110.0, -12.0, 96000);
    let mut key = vec![0.0; 96000];
    key[24000..48000].copy_from_slice(&sine(60.0, -10.0, 24000));
    let (mut p, s) = plugin(SR, &v);
    let o = Run {
        sidechain: Some(&key),
        ..Default::default()
    };
    let y = run_with(&mut p, &s, &v, &x, &o);
    assert!(
        gain_db(&x, &y, 2000, 23000).abs() < 0.1,
        "no key, no ducking"
    );
    let during = gain_db(&x, &y, 26000, 47000);
    assert!((during + 12.0).abs() < 0.6, "ducked by the depth: {during}");
    let after = gain_db(&x, &y, 48000 + 48000 / 2, 96000);
    assert!(after.abs() < 0.2, "recovered: {after}");
    // Without a sidechain, Key mode follows the input itself.
    let y = run(&v, &x);
    assert!(gain_db(&x, &y, 24000, 48000) < -6.0);
}

#[test]
fn self_duck_follows_the_input() {
    let mut v = neutral();
    v[DUCK_MODE] = DUCK_SELF as f32;
    v[DUCK_DEPTH] = 20.0;
    v[DUCK_THRESHOLD] = -30.0;
    let loud = sine(200.0, -10.0, 48000);
    assert!(gain_db(&loud, &run(&v, &loud), 24000, 48000) < -15.0);
    let quiet = sine(200.0, -45.0, 48000);
    assert!(gain_db(&quiet, &run(&v, &quiet), 24000, 48000).abs() < 0.1);
}

/// Sample positions of the deepest dips of the gain, one per period.
fn dips(gain: &[f32], period: usize) -> Vec<usize> {
    gain.chunks(period)
        .enumerate()
        .filter(|(_, c)| c.len() == period)
        .map(|(k, c)| {
            let (i, _) =
                c.iter().enumerate().fold(
                    (0, f32::MAX),
                    |m, (i, g)| if *g < m.1 { (i, *g) } else { m },
                );
            k * period + i
        })
        .collect()
}

#[test]
fn pump_follows_the_host_tempo() {
    let mut v = neutral();
    v[DUCK_MODE] = DUCK_PUMP as f32;
    v[DUCK_DEPTH] = 20.0;
    v[DUCK_ATTACK] = 2.0;
    v[DUCK_HOLD] = 0.0;
    v[DUCK_RELEASE] = 200.0;
    v[PUMP_RATE] = 1.0; // 1/4
    for (bpm, rate, beats) in [(120.0, 1usize, 1.0), (90.0, 1, 1.0), (140.0, 5, 1.0 / 3.0)] {
        v[PUMP_RATE] = rate as f32;
        let period = (beats * 60.0 / bpm * SR as f64).round() as usize;
        let x = vec![0.5f32; period * 8];
        let (mut p, s) = plugin(SR, &v);
        let o = Run {
            transport: Transport {
                playing: true,
                tempo: bpm,
                beats: Some(0.0),
                ..Default::default()
            },
            block: 333,
            ..Default::default()
        };
        let y = run_with(&mut p, &s, &v, &x, &o);
        let g: Vec<f32> = y.iter().map(|s| s / 0.5).collect();
        let d = dips(&g, period);
        // The deepest point is the end of the attack (2 ms) of each beat.
        for (k, at) in d.iter().enumerate() {
            let expect = k * period + (0.002 * SR) as usize;
            assert!(
                (*at as i64 - expect as i64).abs() < 100,
                "{bpm} BPM: dip {k} at {at}, expected {expect}"
            );
            assert!(db(g[*at]) < -19.0, "{}", db(g[*at]));
        }
        for w in d.windows(2) {
            assert!(
                (w[1] as i64 - w[0] as i64 - period as i64).abs() < 4,
                "{d:?}"
            );
        }
        // Recovered before the next beat.
        assert!(db(g[period - 10]) > -0.5);
        assert!((s.scope[engine::scope::BPM].get() - bpm as f32).abs() < 1e-3);
    }
}

#[test]
fn pump_runs_free_without_a_playing_host() {
    let mut v = preset_named("Pad Pump 1/4");
    v[DUCK_DEPTH] = 20.0;
    let x = vec![0.5f32; 96000];
    let (mut p, s) = plugin(SR, &v);
    let y = run_with(&mut p, &s, &v, &x, &Run::default());
    // 120 BPM default, 1/4: dips every 24000 samples.
    let g: Vec<f32> = y.iter().map(|s| s / 0.5).collect();
    let d = dips(&g, 24000);
    for w in d.windows(2) {
        assert!((w[1] as i64 - w[0] as i64 - 24000).abs() < 4, "{d:?}");
    }
}

#[test]
fn stable_at_extremes_and_all_rates() {
    let mut noise = Noise::new(5);
    for sr in [44100.0, 48000.0, 96000.0, 192000.0] {
        for corner in 0..6 {
            let mut v = defaults();
            for (i, p) in PARAMS.iter().enumerate() {
                let t = ((i * 7 + corner * 3) % 5) as f32 / 4.0;
                v[i] = p.sanitize(p.min + t * (p.max - p.min));
            }
            v[KEY_LISTEN] = 0.0;
            let (mut p, s) = plugin(sr, &v);
            let x: Vec<f32> = (0..(sr as usize))
                .map(|i| 2.0 * noise.next() * if i % 9000 < 300 { 1.0 } else { 0.05 })
                .collect();
            let key: Vec<f32> = x.iter().rev().copied().collect();
            let o = Run {
                transport: Transport {
                    playing: true,
                    tempo: 174.0,
                    beats: Some(3.3),
                    ..Default::default()
                },
                sidechain: Some(&key),
                block: 97,
            };
            let y = run_with(&mut p, &s, &v, &x, &o);
            let peak = y.iter().fold(0.0f32, |m, s| m.max(s.abs()));
            // At most +15 dB of punch and +24 dB of output on a 2.0 peak.
            assert!(
                peak < 2.0 * db_to_gain(15.0 + 24.0 + 1.0),
                "{sr} {corner}: {peak}"
            );
        }
    }
}

/// Loud hits 0.75 s apart with softer ones and quiet bleed between, so
/// even slow gates close and every gate sees something to decide on.
fn spaced_hits() -> Vec<f32> {
    hits(-12.0, 12000 * 9)
        .chunks(12000)
        .enumerate()
        .flat_map(|(k, c)| {
            let g = [1.0, 0.003, 0.003, 0.12, 0.003, 0.003][k % 6];
            c.iter().map(move |s| s * g).collect::<Vec<f32>>()
        })
        .collect()
}

/// The level of each 2 ms frame in dB (down to -90).
fn frames_db(x: &[f32]) -> Vec<f32> {
    x.chunks_exact(96).map(|c| db(rms(c)).max(-90.0)).collect()
}

/// The largest level difference of two frame lists in dB.
fn distance(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(p, q)| (p - q).abs())
        .fold(0.0, f32::max)
}

#[test]
fn presets_differ_and_do_something() {
    let x = spaced_hits();
    let mut seen: Vec<Vec<f32>> = Vec::new();
    for i in 1..FACTORY.len() {
        let v = preset(i);
        let (mut p, s) = plugin(SR, &v);
        let o = Run {
            transport: Transport {
                playing: true,
                tempo: 120.0,
                beats: Some(0.0),
                ..Default::default()
            },
            sidechain: Some(&x),
            ..Default::default()
        };
        let y = run_with(&mut p, &s, &v, &x, &o);
        let lat = p.latency() as usize;
        let ey = frames_db(&y[lat..]);
        let d = distance(&ey, &frames_db(&x));
        assert!(d > 4.0, "preset {i} changes the sound: {d} dB");
        for (j, o) in seen.iter().enumerate() {
            let diff = distance(&ey, o);
            assert!(diff > 3.0, "preset {i} is like preset {}: {diff} dB", j + 1);
        }
        seen.push(ey);
    }
}

#[test]
fn factory_presets_are_complete_and_unique() {
    assert_eq!(FACTORY.len(), 20);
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
        "Tight Industrial Kick",
        "Snare Gate",
        "Tom Cleaner",
        "Gated Reverb Tail",
        "Doom Guitar Gate",
        "Noise Gate Vocal",
        "Punch Up",
        "Soften Drums",
        "Sustain Swell",
        "Sidechain Duck",
        "Pad Pump 1/4",
        "Pump 1/8 Triplet",
        "Choppy Gate",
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
    assert!(spec.width <= 980.0 && spec.height <= 560.0);
}

#[test]
fn the_plugin_fills_the_scope_and_reports_reduction() {
    let v = preset(1);
    let (mut p, s) = plugin(SR, &v);
    let x = spaced_hits();
    let _ = run_with(&mut p, &s, &v, &x, &Run::default());
    let pos = s.scope[engine::scope::POS].get();
    assert!(pos > 10.0, "{pos}");
    let top = (0..engine::scope::HIST_LEN)
        .map(|i| s.scope[engine::scope::IN + i].get())
        .fold(-200.0f32, f32::max);
    assert!((-14.0..-10.0).contains(&top), "input peak {top}");
    let low = (0..engine::scope::HIST_LEN)
        .map(|i| s.scope[engine::scope::GAIN + i].get())
        .fold(0.0f32, f32::min);
    assert!(low < -40.0, "the gate closes between hits: {low}");
    assert!(Shared::get(&s, LOOKAHEAD) == 1.0 && p.latency() == 48);
}

#[test]
fn cost_is_low() {
    // Everything on: gate with look-ahead and key filters, shaper, ducker.
    let mut v = preset(1);
    v[DUCK_MODE] = DUCK_KEY as f32;
    v[GATE_MODE] = 1.0;
    let (mut p, s) = plugin(SR, &v);
    let x = hits(-12.0, 96000);
    let key: Vec<f32> = x.iter().rev().copied().collect();
    let o = Run {
        sidechain: Some(&key),
        ..Default::default()
    };
    // Best of five runs of two seconds: robust when the machine is busy.
    let mut best = f64::MAX;
    for _ in 0..5 {
        let start = std::time::Instant::now();
        let y = run_with(&mut p, &s, &v, &x, &o);
        best = best.min(start.elapsed().as_secs_f64());
        assert!(y[0].is_finite());
    }
    let share = best / 2.0 * 100.0;
    eprintln!("NIRUGATE all stages: {share:.2} % of a core at 48 kHz stereo");
    if !cfg!(debug_assertions) {
        assert!(share < 1.5, "{share} % of a core");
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

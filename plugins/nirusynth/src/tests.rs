//! Engine tests: pitch, timing, envelopes, voice handling, aliasing,
//! filters, LFO sync, stability, presets, the editor and the cost.
use crate::dsp::*;
use crate::params::*;
use crate::synth::Synth;
use crate::{editor_spec, FACTORY, HEIGHT, WIDTH};
use niruaudio::dsp::fft::{Complex, Fft};
use niruaudio::gui::Widget;
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::preset::parse_preset;
use std::sync::Mutex;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn set(v: &mut [f32], key: &str, text: &str) {
    let i = niruaudio::param::find(&PARAMS, key).unwrap_or_else(|| panic!("no {key}"));
    v[i] = PARAMS[i]
        .parse(text)
        .unwrap_or_else(|| panic!("{key} = {text}"));
}

/// A plain sine through no filter and no effects: for pitch and timing.
fn plain(wave: &str) -> Vec<f32> {
    let mut v = defaults();
    set(&mut v, "o1_wave", wave);
    set(&mut v, "o1_level", "100");
    set(&mut v, "f1_type", "Off");
    set(&mut v, "drift", "0");
    set(&mut v, "velocity", "0");
    set(&mut v, "amp_attack", "1");
    set(&mut v, "amp_release", "50");
    set(&mut v, "amp_sustain", "100");
    set(&mut v, "limiter", "Off");
    v
}

fn on(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::On { key, velocity: 0.8 })
}

fn off(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::Off { key, velocity: 0.0 })
}

/// Render `n` samples in blocks of `block`, with events at absolute times.
fn render_with(
    s: &mut Synth,
    v: &[f32],
    events: &[(usize, NoteKind)],
    n: usize,
    block: usize,
    t: Transport,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut notes: Vec<Note> = Vec::new();
    while pos < n {
        let end = (pos + block).min(n);
        notes.clear();
        for &(at, kind) in events {
            if at >= pos && at < end {
                notes.push(Note {
                    offset: (at - pos) as u32,
                    kind,
                    channel: 0,
                });
            }
        }
        notes.sort_by_key(|n| n.offset);
        let mut tt = t;
        if let Some(b) = t.beats {
            tt.beats = Some(b + pos as f64 / s_rate(s) as f64 * t.bpm() / 60.0);
        }
        s.process(v, &tt, 0, &notes, &mut l[pos..end], &mut r[pos..end]);
        pos = end;
    }
    (l, r)
}

fn s_rate(s: &Synth) -> f32 {
    s.sample_rate()
}

fn render(
    s: &mut Synth,
    v: &[f32],
    events: &[(usize, NoteKind)],
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    render_with(s, v, events, n, 256, Transport::default())
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

/// Frequency by interpolated upward zero crossings.
fn frequency(x: &[f32], sr: f32) -> f32 {
    let mut first = None;
    let mut last = 0.0;
    let mut count = 0;
    for i in 1..x.len() {
        if x[i - 1] < 0.0 && x[i] >= 0.0 {
            let t = (i - 1) as f64 + (-x[i - 1] / (x[i] - x[i - 1])) as f64;
            if first.is_none() {
                first = Some(t);
            } else {
                count += 1;
            }
            last = t;
        }
    }
    let first = first.unwrap_or(0.0);
    (count as f64 / ((last - first) / sr as f64)) as f32
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2()
}

#[test]
fn silence_without_notes() {
    let _s = serial();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let mut s = Synth::new(48000.0);
        let (l, r) = render(&mut s, &p.values, &[], 48000);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0), "{}", p.name);
    }
}

#[test]
fn notes_have_the_right_pitch() {
    let _s = serial();
    for sr in [44100.0, 48000.0, 96000.0] {
        let v = plain("Sine");
        for key in [28u8, 40, 52, 64, 69, 76, 88, 100] {
            let mut s = Synth::new(sr);
            let n = sr as usize;
            let (l, _) = render(&mut s, &v, &[on(0, key)], n);
            let f = frequency(&l[n / 10..], sr);
            let want = pitch_hz(key as f32);
            assert!(
                cents(f, want).abs() < 1.0,
                "{sr} key {key}: {f} Hz, want {want}"
            );
        }
    }
    // Saw and the wavetables keep the pitch too (fundamental via a sine
    // reference: zero crossings of the sum are not reliable, so check the
    // saw only, through a low-pass that leaves the fundamental).
    let mut v = plain("Saw");
    set(&mut v, "f1_type", "Low");
    set(&mut v, "f1_cutoff", "300");
    set(&mut v, "f1_key", "0");
    set(&mut v, "f1_env", "0");
    set(&mut v, "f1_reso", "0");
    let mut s = Synth::new(48000.0);
    let (l, _) = render(&mut s, &v, &[on(0, 45)], 48000);
    let f = frequency(&l[4800..], 48000.0);
    assert!(cents(f, 110.0).abs() < 1.5, "saw {f}");
}

#[test]
fn pitch_bend_moves_the_pitch() {
    let _s = serial();
    for (range, bend, semis) in [("2", 1.0f32, 2.0f32), ("12", -0.5, -6.0), ("24", 1.0, 24.0)] {
        let mut v = plain("Sine");
        set(&mut v, "bend_range", range);
        let mut s = Synth::new(48000.0);
        let (l, _) = render(&mut s, &v, &[on(0, 57), (100, NoteKind::Bend(bend))], 48000);
        let f = frequency(&l[9600..], 48000.0);
        let want = pitch_hz(57.0 + semis);
        assert!(
            cents(f, want).abs() < 2.0,
            "bend {range} {bend}: {f} want {want}"
        );
    }
}

#[test]
fn notes_start_on_their_sample() {
    let _s = serial();
    let v = plain("Saw");
    for at in [0usize, 1, 37, 100, 255, 256, 300] {
        let mut s = Synth::new(48000.0);
        let (l, _) = render(&mut s, &v, &[on(at, 60)], 1024);
        let first = l.iter().position(|x| x.abs() > 1e-9).unwrap();
        assert!(first == at || first == at + 1, "{at} {first}");
    }
}

#[test]
fn release_ends_within_the_release_time() {
    let _s = serial();
    for rel in ["50", "300", "2000"] {
        let mut v = plain("Saw");
        set(&mut v, "amp_release", rel);
        let rel_s = PARAMS[AMP_RELEASE].parse(rel).unwrap() * 0.001;
        let sr = 48000.0;
        let off_at = 24000;
        let n = off_at + ((rel_s + 0.05) * sr) as usize;
        let mut s = Synth::new(sr);
        let (l, _) = render(&mut s, &v, &[on(0, 60), off(off_at, 60)], n);
        let before = rms(&l[off_at - 4800..off_at]);
        let end = (off_at as f32 + rel_s * sr) as usize;
        let after = l[end..].iter().fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(before > 0.05, "{before}");
        assert!(after < 1e-6, "release {rel}: {after}");
        assert_eq!(s.active_voices(), 0);
        // And it was still sounding half way through the release.
        let mid = (off_at as f32 + rel_s * sr * 0.3) as usize;
        assert!(rms(&l[mid - 200..mid]) > before * 0.01, "{rel}");
    }
}

fn max_jump(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn voice_stealing_does_not_click() {
    let _s = serial();
    // Low sines: their own sample-to-sample steps are tiny, a click is not.
    let mut v = plain("Sine");
    set(&mut v, "voices", "2");
    set(&mut v, "amp_release", "2000");
    let mut s = Synth::new(48000.0);
    let ev = [
        on(0, 40),
        on(4000, 44),
        on(8000, 47),
        on(12000, 52),
        on(12000, 55),
    ];
    let (l, r) = render(&mut s, &v, &ev, 24000);
    let natural = 2.0 * std::f32::consts::PI * pitch_hz(55.0) / 48000.0 * 0.8;
    for x in [&l, &r] {
        let j = max_jump(x);
        assert!(j < natural * 2.0, "jump {j} vs {natural}");
    }
    assert!(s.active_voices() <= 2);
}

#[test]
fn structure_changes_do_not_click() {
    let _s = serial();
    let mut v = plain("Sine");
    let mut s = Synth::new(48000.0);
    let (a, _) = render(&mut s, &v, &[on(0, 45)], 9600);
    // Another wave and filter type: smooth ones, so any jump is the switch.
    set(&mut v, "o1_wave", "Triangle");
    set(&mut v, "f1_type", "Low");
    set(&mut v, "f1_cutoff", "1000");
    let (b, _) = render(&mut s, &v, &[], 9600);
    let natural = max_jump(&a[4800..]);
    let joined: Vec<f32> = a[9000..].iter().chain(&b[..2400]).copied().collect();
    let j = max_jump(&joined);
    assert!(j < natural * 1.5, "{j} vs {natural}");
    assert!(rms(&b[4800..]) > 0.01);
}

/// Energy of `x` outside the harmonics of `f0`, below `limit` Hz, relative
/// to the total (dB), with a Blackman-Harris window.
fn inharmonic_db(x: &[f32], sr: f32, f0: f32, limit: f32) -> f32 {
    let n = 1 << 15;
    let fft = Fft::new(n);
    let mut buf: Vec<Complex> = (0..n)
        .map(|i| {
            let t = i as f64 / n as f64 * std::f64::consts::TAU;
            let w =
                0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
            Complex::new(x[i] * w as f32, 0.0)
        })
        .collect();
    fft.forward(&mut buf);
    let bin = sr / n as f32;
    let (mut total, mut bad) = (0.0f64, 0.0f64);
    for (k, c) in buf.iter().enumerate().take(n / 2).skip(1) {
        let f = k as f32 * bin;
        let e = c.norm_sqr() as f64;
        total += e;
        let h = (f / f0).round();
        let near = h >= 1.0 && (f - h * f0).abs() < 8.0 * bin;
        if f < limit && !near {
            bad += e;
        }
    }
    10.0 * (bad / total).log10() as f32
}

#[test]
fn high_saws_do_not_alias() {
    let _s = serial();
    for sr in [44100.0f32, 48000.0, 96000.0] {
        for key in [40u8, 60, 84, 96, 103, 108] {
            for (wave, div) in [
                ("Saw", 1.0),
                ("Square", 1.0),
                ("Choir", 1.0),
                ("Metal", 4.0),
                ("Hurdy", 2.0),
                ("Radio", 4.0),
                ("PCM", 1.0),
            ] {
                let mut v = plain(wave);
                set(&mut v, "o1_shape", "30");
                let mut s = Synth::new(sr);
                let n = (1 << 15) + 4096;
                let (l, _) = render(&mut s, &v, &[on(0, key)], n);
                let f0 = pitch_hz(key as f32) / div;
                let d = inharmonic_db(&l[4096..], sr, f0, 16000.0);
                // The radio's energy sits high in each mip level, where the
                // linear read's images are strongest (see the notes).
                let limit = if wave == "Radio" { -68.0 } else { -70.0 };
                assert!(d < limit, "{wave} key {key} at {sr}: {d:.1} dB");
            }
        }
    }
}

#[test]
fn naive_saw_would_alias() {
    // The measure itself sees aliasing: a naive saw at key 103 fails it.
    let sr = 48000.0;
    let f0 = pitch_hz(103.0);
    let x: Vec<f32> = (0..(1 << 15))
        .map(|i| 2.0 * (i as f32 * f0 / sr).fract() - 1.0)
        .collect();
    assert!(inharmonic_db(&x, sr, f0, 16000.0) > -40.0);
}

/// The gain of a filter at `f`, measured with a sine.
fn measured_gain(ty: usize, c: &FilterCoefs, sr: f32, f: f32) -> f32 {
    let mut st = FilterState::new();
    let n = (sr * 0.5) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = 0.05 * (std::f32::consts::TAU * f * i as f32 / sr).sin();
        out.push(st.tick(ty, x, c));
    }
    rms(&out[n / 2..]) / (0.05 / std::f32::consts::SQRT_2)
}

#[test]
fn filters_respond_as_designed() {
    let sr = 48000.0;
    // Ladder: 24 dB per octave above the cutoff, flat below.
    let c = design(F_LADDER, sr, 1000.0, 0.0, 0.0, 0.0);
    let lo = db(measured_gain(F_LADDER, &c, sr, 100.0));
    let o1 = db(measured_gain(F_LADDER, &c, sr, 4000.0));
    let o2 = db(measured_gain(F_LADDER, &c, sr, 8000.0));
    assert!(lo.abs() < 1.0, "{lo}");
    assert!((o1 - o2) > 18.0 && (o1 - o2) < 30.0, "{o1} {o2}");
    // The linear model the display draws agrees with the filter.
    for f in [200.0, 1000.0, 3000.0] {
        let m = db(magnitude(F_LADDER, &c, sr, f));
        let g = db(measured_gain(F_LADDER, &c, sr, f));
        assert!((m - g).abs() < 0.5, "{f}: {m} {g}");
    }
    // Resonance raises a peak at the cutoff.
    let r0 = db(measured_gain(
        F_LADDER,
        &design(F_LADDER, sr, 1000.0, 0.0, 0.0, 0.0),
        sr,
        1000.0,
    ));
    let r8 = db(measured_gain(
        F_LADDER,
        &design(F_LADDER, sr, 1000.0, 0.85, 0.0, 0.0),
        sr,
        1000.0,
    ));
    assert!(r8 - r0 > 8.0, "{r0} {r8}");
    // Full resonance self-oscillates near the cutoff and stays bounded.
    let c = design(F_LADDER, sr, 440.0, 1.0, 0.0, 0.0);
    let mut st = FilterState::new();
    let mut out = Vec::new();
    for i in 0..(sr as usize * 2) {
        let x = if i < 10 { 0.5 } else { 0.0 };
        out.push(st.tick(F_LADDER, x, &c));
    }
    let tail = &out[out.len() - 24000..];
    assert!(rms(tail) > 0.05, "{}", rms(tail));
    assert!(tail.iter().all(|x| x.abs() < 4.0));
    let f = frequency(tail, sr);
    assert!(cents(f, 440.0).abs() < 150.0, "{f}");
    // SVF modes.
    let c = design(F_LOW, sr, 1000.0, 0.3, 0.0, 0.0);
    assert!(db(measured_gain(F_LOW, &c, sr, 8000.0)) < -30.0);
    let c = design(F_HIGH, sr, 1000.0, 0.3, 0.0, 0.0);
    assert!(db(measured_gain(F_HIGH, &c, sr, 100.0)) < -30.0);
    let c = design(F_BAND, sr, 1000.0, 0.6, 0.0, 0.0);
    let peak = measured_gain(F_BAND, &c, sr, 1000.0);
    assert!(peak > 4.0 * measured_gain(F_BAND, &c, sr, 4000.0));
    let c = design(F_NOTCH, sr, 1000.0, 0.3, 0.0, 0.0);
    assert!(db(measured_gain(F_NOTCH, &c, sr, 1000.0)) < -20.0);
    // Formant: vowel A has its first formant near 650 Hz, I near 290 Hz.
    let a = design(F_FORMANT, sr, 1000.0, 0.5, 0.0, 0.0);
    let i = design(F_FORMANT, sr, 1000.0, 0.5, 0.0, 0.5);
    assert!(
        measured_gain(F_FORMANT, &a, sr, 650.0) > 3.0 * measured_gain(F_FORMANT, &a, sr, 290.0)
    );
    assert!(
        measured_gain(F_FORMANT, &i, sr, 290.0) > 3.0 * measured_gain(F_FORMANT, &i, sr, 650.0)
    );
    // Comb: peaks at multiples of its frequency, dips between.
    let c = design(F_COMB, sr, 200.0, 0.8, 0.0, 0.0);
    let p = measured_gain(F_COMB, &c, sr, 400.0);
    let d = measured_gain(F_COMB, &c, sr, 500.0);
    assert!(p > 4.0 * d, "{p} {d}");
}

/// The spectral centroid of a signal (Hz).
fn centroid(x: &[f32], sr: f32) -> f32 {
    let n = 1 << 14;
    let fft = Fft::new(n);
    let mut buf: Vec<Complex> = x[..n].iter().map(|v| Complex::new(*v, 0.0)).collect();
    fft.forward(&mut buf);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for (k, c) in buf.iter().enumerate().take(n / 2) {
        let m = c.norm_sqr().sqrt() as f64;
        a += m * k as f64 * sr as f64 / n as f64;
        b += m;
    }
    (a / b) as f32
}

#[test]
fn cutoff_darkens_the_synth() {
    let _s = serial();
    let mut c = Vec::new();
    for cut in ["300", "1200", "6000"] {
        let mut v = plain("Saw");
        set(&mut v, "f1_type", "Ladder");
        set(&mut v, "f1_cutoff", cut);
        set(&mut v, "f1_env", "0");
        set(&mut v, "f1_key", "0");
        let mut s = Synth::new(48000.0);
        let (l, _) = render(&mut s, &v, &[on(0, 45)], 24000);
        c.push(centroid(&l[4000..], 48000.0));
    }
    assert!(c[0] < c[1] && c[1] < c[2], "{c:?}");
}

#[test]
fn mono_and_legato() {
    let _s = serial();
    let mut v = plain("Sine");
    set(&mut v, "voice_mode", "Mono");
    set(&mut v, "amp_attack", "200");
    let mut s = Synth::new(48000.0);
    render(&mut s, &v, &[on(0, 48), on(2400, 60)], 4800);
    assert_eq!(s.active_voices(), 1);
    let vc = s.voices.iter().find(|v| v.active).unwrap();
    assert_eq!(vc.key, 60);
    // Mono retriggers: the amp envelope is in its attack again.
    assert_eq!(vc.env[0].stage, Stage::Attack);
    // Releasing the top key returns to the held one.
    render(&mut s, &v, &[off(0, 60)], 480);
    let vc = s.voices.iter().find(|v| v.active).unwrap();
    assert_eq!(vc.key, 48);
    assert!(vc.gate);

    // Legato: an overlapping note does not retrigger.
    set(&mut v, "voice_mode", "Legato");
    set(&mut v, "amp_attack", "5");
    let mut s = Synth::new(48000.0);
    render(&mut s, &v, &[on(0, 48)], 9600);
    render(&mut s, &v, &[on(0, 55)], 480);
    let vc = s.voices.iter().find(|v| v.active).unwrap();
    assert_ne!(vc.env[0].stage, Stage::Attack);
    assert_eq!(vc.key, 55);
    // A detached note does.
    render(&mut s, &v, &[off(0, 48), off(0, 55)], 480);
    render(&mut s, &v, &[on(0, 50)], 32);
    let vc = s.voices.iter().find(|v| v.active && v.gate).unwrap();
    assert_eq!(vc.env[0].stage, Stage::Attack);
}

#[test]
fn glide_takes_the_glide_time() {
    let _s = serial();
    let mut v = plain("Sine");
    set(&mut v, "voice_mode", "Mono");
    set(&mut v, "glide", "100");
    let mut s = Synth::new(48000.0);
    render(&mut s, &v, &[on(0, 48)], 4800);
    render(&mut s, &v, &[on(0, 60)], 2400);
    let p = s.voices.iter().find(|v| v.active).unwrap().pitch;
    assert!((p - 54.0).abs() < 0.3, "half way: {p}");
    render(&mut s, &v, &[], 2600);
    let p = s.voices.iter().find(|v| v.active).unwrap().pitch;
    assert_eq!(p, 60.0);
}

#[test]
fn hold_sustains_until_the_next_chord() {
    let _s = serial();
    let mut v = plain("Sine");
    set(&mut v, "hold", "On");
    let mut s = Synth::new(48000.0);
    render(
        &mut s,
        &v,
        &[on(0, 48), on(0, 55), off(4800, 48), off(4800, 55)],
        24000,
    );
    assert_eq!(s.active_voices(), 2, "held after release");
    // A new chord replaces it.
    let (l, _) = render(&mut s, &v, &[on(0, 60), off(100, 60)], 24000);
    assert_eq!(s.active_voices(), 1);
    assert!(s.voices.iter().any(|v| v.active && v.key == 60));
    assert!(rms(&l[20000..]) > 0.05);
    // Turning hold off releases it.
    set(&mut v, "hold", "Off");
    render(&mut s, &v, &[], 9600);
    assert_eq!(s.active_voices(), 0);
    // The sustain pedal holds too, and lets go.
    let mut v = plain("Sine");
    set(&mut v, "amp_release", "10");
    let mut s = Synth::new(48000.0);
    render(
        &mut s,
        &v,
        &[(0, NoteKind::Cc(64, 1.0)), on(10, 50), off(100, 50)],
        9600,
    );
    assert_eq!(s.active_voices(), 1);
    render(&mut s, &v, &[(0, NoteKind::Cc(64, 0.0))], 9600);
    assert_eq!(s.active_voices(), 0);
}

#[test]
fn synced_lfo_follows_the_tempo() {
    let _s = serial();
    // LFO 1, a square at 1/4, gates the amplitude; at 120 BPM the period
    // is half a second, at 90 BPM two thirds of one.
    for (bpm, period) in [(120.0, 0.5f32), (90.0, 2.0 / 3.0)] {
        for mode in ["Voice", "Global"] {
            let mut v = plain("Sine");
            set(&mut v, "o1_oct", "+2");
            set(&mut v, "lfo1_shape", "Square");
            set(&mut v, "lfo1_sync", "1/4");
            set(&mut v, "lfo1_mode", mode);
            set(&mut v, "m1_src", "LFO 1");
            set(&mut v, "m1_dst", "Amp");
            set(&mut v, "m1_amount", "100");
            let sr = 48000.0;
            let mut s = Synth::new(sr);
            let t = Transport {
                tempo: bpm,
                playing: true,
                beats: Some(0.0),
                ..Default::default()
            };
            let n = (sr * 3.0) as usize;
            let (l, _) = render_with(&mut s, &v, &[on(0, 60)], n, 256, t);
            // The envelope in 5 ms windows; count rising edges.
            let w = 240;
            let env: Vec<f32> = l.chunks(w).map(rms).collect();
            let thr = env.iter().fold(0.0f32, |a, b| a.max(*b)) * 0.5;
            let edges: Vec<usize> = (1..env.len())
                .filter(|&i| env[i - 1] < thr && env[i] >= thr)
                .collect();
            assert!(edges.len() >= 3, "{edges:?}");
            let p = (edges[edges.len() - 1] - edges[0]) as f32 * w as f32
                / (edges.len() - 1) as f32
                / sr;
            assert!(
                (p - period).abs() < 0.012,
                "{bpm} {mode}: {p} want {period}"
            );
        }
    }
}

#[test]
fn extremes_stay_finite_at_every_rate() {
    let _s = serial();
    let mut sets: Vec<Vec<f32>> = Vec::new();
    sets.push(PARAMS.iter().map(|p| p.max).collect());
    sets.push(PARAMS.iter().map(|p| p.min).collect());
    let mut lo = defaults();
    for (i, p) in PARAMS.iter().enumerate() {
        lo[i] = if i % 2 == 0 { p.max } else { p.min };
    }
    sets.push(lo);
    for text in FACTORY.iter() {
        sets.push(parse_preset(&PARAMS, text, true).values);
    }
    // Every matrix slot on something, at full amount.
    let mut m = defaults();
    for s in 0..8 {
        m[M1_SRC + s * MOD_STRIDE] = (1 + s) as f32;
        m[M1_DST + s * MOD_STRIDE] = (1 + s * 3) as f32;
        m[M1_AMOUNT + s * MOD_STRIDE] = 100.0;
    }
    set(&mut m, "o1_unison", "7");
    set(&mut m, "fm_amount", "100");
    sets.push(m);
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0] {
        for (k, v) in sets.iter().enumerate() {
            let mut s = Synth::new(sr);
            let ev: Vec<(usize, NoteKind)> = [0u8, 12, 24, 36, 60, 96, 120, 127]
                .iter()
                .enumerate()
                .map(|(i, &key)| on(i * 300, key))
                .chain([(50, NoteKind::Bend(1.0)), (70, NoteKind::Cc(1, 1.0))])
                .chain([off(9000, 60), off(9000, 0)])
                .collect();
            let (l, r) = render(&mut s, v, &ev, 12000);
            for x in l.iter().chain(&r) {
                assert!(x.is_finite(), "set {k} at {sr}");
                assert!(x.abs() <= 4.0, "set {k} at {sr}: {x}");
            }
        }
    }
}

#[test]
fn the_limiter_keeps_peaks_below_full_scale() {
    let _s = serial();
    let mut v = defaults();
    set(&mut v, "o1_unison", "7");
    set(&mut v, "o2_level", "100");
    set(&mut v, "o3_level", "100");
    set(&mut v, "sub_level", "100");
    set(&mut v, "f1_drive", "100");
    set(&mut v, "output", "12");
    set(&mut v, "voices", "16");
    let ev: Vec<(usize, NoteKind)> = (0..16).map(|i| on(i * 10, 30 + i as u8 * 3)).collect();
    let mut s = Synth::new(48000.0);
    let (l, r) = render(&mut s, &v, &ev, 48000);
    let peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(peak <= 0.98, "{peak}");
    assert!(s.last_reduction > 3.0);
}

#[test]
fn presets_are_complete_and_unique() {
    let mut names = Vec::new();
    let mut cats: Vec<String> = Vec::new();
    for text in FACTORY.iter() {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let p = parse_preset(&PARAMS, text, true);
        let mut in_params = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_params = line == "[params]";
                continue;
            }
            if !in_params || line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, val) = line.split_once('=').unwrap();
            let k = k.trim();
            let i = niruaudio::param::find(&PARAMS, k).unwrap_or_else(|| panic!("{}: {k}", p.name));
            let val = val.trim().trim_matches('"');
            assert!(PARAMS[i].parse(val).is_some(), "{}: {k} = {val}", p.name);
        }
        assert!(!p.category.is_empty());
        assert!(!names.contains(&p.name), "{}", p.name);
        names.push(p.name);
        if !cats.contains(&p.category) {
            cats.push(p.category);
        }
    }
    assert!(FACTORY.len() >= 140, "{} presets", FACTORY.len());
    // The menu lists categories first: keep them few enough to read (25
    // until the sweep presets added Sweeps and Pulses as the 26th).
    assert!(cats.len() <= 26, "{} categories", cats.len());
}

/// The power-weighted mean of log2(frequency) over 16k-sample frames.
fn log_centroid(x: &[f32], sr: f32) -> f32 {
    let n = 1 << 14;
    let fft = Fft::new(n);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for frame in x.chunks_exact(n) {
        let mut buf: Vec<Complex> = frame.iter().map(|v| Complex::new(*v, 0.0)).collect();
        fft.forward(&mut buf);
        for (k, c) in buf.iter().enumerate().take(n / 2).skip(1) {
            let p = c.norm_sqr() as f64;
            a += p * ((k as f64) * sr as f64 / n as f64).log2();
            b += p;
        }
    }
    (a / b.max(1e-30)) as f32
}

/// What a preset does with a chord held for four seconds: level (dB),
/// spectral centre (log2 Hz), swell (late minus early, dB), tail after the
/// release (dB), stereo width (side over mid, dB) and movement (how much
/// the 20 ms level varies while held).
struct Print {
    level: f32,
    centre: f32,
    swell: f32,
    tail: f32,
    width: f32,
    motion: f32,
    /// Energy in half-octave bands from 63 Hz to 16 kHz (dB, relative to
    /// the total), while held.
    bands: Vec<f32>,
}

/// Half-octave band energies of `x` (dB re the total), over 16k frames.
fn band_profile(x: &[f32], sr: f32) -> Vec<f32> {
    let n = 1 << 14;
    let fft = Fft::new(n);
    let mut e = [0.0f64; 16];
    for frame in x.chunks_exact(n) {
        let mut buf: Vec<Complex> = frame.iter().map(|v| Complex::new(*v, 0.0)).collect();
        fft.forward(&mut buf);
        for (k, c) in buf.iter().enumerate().take(n / 2).skip(1) {
            let f = k as f64 * sr as f64 / n as f64;
            let b = ((f / 62.5).log2() * 2.0).floor();
            if (0.0..16.0).contains(&b) {
                e[b as usize] += c.norm_sqr() as f64;
            }
        }
    }
    let total: f64 = e.iter().sum::<f64>().max(1e-30);
    e.iter()
        .map(|v| (10.0 * (v / total).max(1e-6).log10()) as f32)
        .collect()
}

fn fingerprint_with(values: &[f32], pattern: [u32; crate::arp::STEPS]) -> Print {
    let sr = 48000.0;
    let mut s = Synth::new(sr);
    s.pattern = pattern;
    let ev = [
        on(0, 48),
        on(0, 55),
        on(0, 60),
        off(192000, 48),
        off(192000, 55),
        off(192000, 60),
    ];
    let (l, r) = render(&mut s, values, &ev, 288000);
    let mid: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
    let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
    let early = rms(&mid[2400..24000]);
    let late = rms(&mid[144000..192000]);
    let tail = rms(&mid[240000..288000]);
    let env: Vec<f32> = mid[48000..192000].chunks(960).map(rms).collect();
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let var = env.iter().map(|e| (e - mean).powi(2)).sum::<f32>() / env.len() as f32;
    Print {
        level: db(early.max(late)),
        centre: log_centroid(&mid[..192000], sr),
        swell: db(late) - db(early),
        tail: db(tail) - db(late),
        width: db(rms(&side[..192000])) - db(rms(&mid[..192000])),
        motion: var.sqrt() / mean.max(1e-9),
        bands: band_profile(&mid[..192000], sr),
    }
}

#[test]
fn presets_sound_different_and_balanced() {
    let _s = serial();
    let mut prints: Vec<(String, Print)> = Vec::new();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let f = fingerprint_with(&p.values, pattern_of(text));
        eprintln!(
            "{:22} level {:6.1} dB  centre {:6.0} Hz  swell {:+6.1}  tail {:+6.1}  width {:+6.1}  motion {:.2}",
            p.name,
            f.level,
            f.centre.exp2(),
            f.swell,
            f.tail.max(-99.0),
            f.width.max(-99.0),
            f.motion
        );
        prints.push((p.name, f));
    }
    for (name, f) in &prints {
        assert!(
            f.level > -20.0 && f.level < -6.0,
            "{name} level {}",
            f.level
        );
    }
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            let (a, b) = (&prints[i].1, &prints[j].1);
            let d = (a.centre - b.centre).abs() / 0.3
                + (a.swell - b.swell).abs() / 4.0
                + (a.tail.max(-60.0) - b.tail.max(-60.0)).abs() / 6.0
                + (a.width.max(-40.0) - b.width.max(-40.0)).abs() / 4.0
                + (a.motion - b.motion).abs() / 0.08;
            assert!(
                d > 1.0,
                "{} and {} sound alike ({d:.2})",
                prints[i].0,
                prints[j].0
            );
        }
    }
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    assert!(spec.width <= 1120.0 && spec.height <= 748.0);
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<(f32, f32, f32, f32, usize)> = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                let r = size * 0.5;
                // The knob, its label above and its value below.
                boxes.push((x - 20.0, y - r - 17.0, x + 20.0, y + r + 16.0, *param));
                assert!(x - 20.0 >= 0.0 && x + 20.0 <= WIDTH && y + r + 16.0 <= HEIGHT);
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                boxes.push((rect.x, rect.y, rect.right(), rect.bottom(), *param));
                assert!(rect.right() <= WIDTH && rect.bottom() <= HEIGHT);
            }
            _ => {}
        }
    }
    let missing: Vec<&str> = used
        .iter()
        .enumerate()
        .filter(|(_, u)| !**u)
        .map(|(i, _)| PARAMS[i].key)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    for i in 0..boxes.len() {
        for j in i + 1..boxes.len() {
            let (a, b) = (boxes[i], boxes[j]);
            let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
            assert!(!overlap, "{} overlaps {}", PARAMS[a.4].key, PARAMS[b.4].key);
        }
    }
    for p in PARAMS.iter() {
        assert!(p.short.len() <= 8, "{}", p.key);
    }
}

/// Seconds this thread has run on a CPU (Linux, in 10 ms ticks).
fn thread_cpu() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
    let rest = &s[s.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks: u64 = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    Some(ticks as f64 / 100.0)
}

#[test]
fn cost_is_reasonable() {
    let _s = serial();
    let rich = |v: &mut Vec<f32>| {
        set(v, "o1_wave", "Saw");
        set(v, "o1_unison", "5");
        set(v, "o1_detune", "35");
        set(v, "o2_wave", "Choir");
        set(v, "o2_level", "70");
        set(v, "o2_unison", "5");
        set(v, "o2_shape", "40");
        set(v, "o3_wave", "Square");
        set(v, "o3_level", "50");
        set(v, "o3_unison", "3");
        set(v, "o3_shape", "30");
        set(v, "sub_level", "40");
        set(v, "noise_level", "10");
        set(v, "f2_type", "Formant");
        set(v, "m1_src", "LFO 1");
        set(v, "m1_dst", "Cutoff");
        set(v, "m1_amount", "20");
        set(v, "m2_src", "LFO 2");
        set(v, "m2_dst", "Shape 2");
        set(v, "m2_amount", "30");
        set(v, "tape_drive", "30");
        set(v, "chorus_mix", "50");
        set(v, "delay_mix", "20");
        set(v, "reverb_mix", "30");
        set(v, "amp_sustain", "100");
    };
    let mut results = Vec::new();
    for (name, voices) in [("rich pad", 8usize), ("one voice", 1)] {
        let mut v = defaults();
        rich(&mut v);
        let sr = 48000.0;
        let mut s = Synth::new(sr);
        let ev: Vec<(usize, NoteKind)> = (0..voices).map(|i| on(0, 36 + i as u8 * 5)).collect();
        render(&mut s, &v, &ev, 4800);
        let secs = 5.0;
        let (wall, cpu) = (std::time::Instant::now(), thread_cpu());
        render(&mut s, &v, &[], (sr * secs) as usize);
        let used = match (cpu, thread_cpu()) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => wall.elapsed().as_secs_f64(),
        };
        let pct = used / secs as f64 * 100.0;
        eprintln!(
            "NIRUSYNTH {name}: {pct:.2} % of a core at 48 kHz ({:.2} % per voice)",
            pct / voices as f64
        );
        results.push(pct);
    }
    if !cfg!(debug_assertions) {
        assert!(results[0] < 15.0, "{}", results[0]);
    }
}

/// The presets released with 0.3.0 and the file that holds their sound.
const RELEASED: usize = 32;
const GOLDEN: &str = "testdata/presets-0.3.0.txt";

/// A fixed performance of a preset for the golden comparison: a chord with
/// mixed velocities, a later note, the mod wheel and a bend, released after
/// three seconds and rendered on into the tail. Returns, per channel, the
/// energy of 40 blocks of 4800 samples and 100 single samples.
fn golden_print(values: &[f32]) -> Vec<f64> {
    let sr = 48000.0;
    let mut s = Synth::new(sr);
    let ev = [
        (
            0,
            NoteKind::On {
                key: 48,
                velocity: 0.9,
            },
        ),
        (
            0,
            NoteKind::On {
                key: 55,
                velocity: 0.6,
            },
        ),
        (
            37,
            NoteKind::On {
                key: 60,
                velocity: 0.75,
            },
        ),
        (
            48000,
            NoteKind::On {
                key: 67,
                velocity: 0.5,
            },
        ),
        (60000, NoteKind::Cc(1, 0.7)),
        (90000, NoteKind::Bend(0.3)),
        off(144000, 48),
        off(144000, 55),
        off(144000, 60),
        off(150000, 67),
    ];
    let n = 192000;
    let (l, r) = render(&mut s, values, &ev, n);
    let mut out = Vec::new();
    for x in [&l, &r] {
        for b in x.chunks(4800) {
            out.push(b.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>());
        }
        for k in 0..100 {
            out.push(x[13 + k * 1913] as f64);
        }
    }
    out
}

#[test]
fn released_presets_sound_exactly_as_before() {
    let _s = serial();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN);
    let mut lines = Vec::new();
    for text in FACTORY.iter().take(RELEASED) {
        let p = parse_preset(&PARAMS, text, true);
        let v = golden_print(&p.values);
        let nums: Vec<String> = v.iter().map(|x| format!("{x:e}")).collect();
        lines.push(format!("{}\t{}", p.name, nums.join(" ")));
    }
    if std::env::var_os("NIRUSYNTH_BLESS_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).expect("the golden file");
    let want: Vec<&str> = want.lines().collect();
    assert_eq!(want.len(), RELEASED);
    for (got, want) in lines.iter().zip(&want) {
        let (gn, gv) = got.split_once('\t').unwrap();
        let (wn, wv) = want.split_once('\t').unwrap();
        assert_eq!(gn, wn, "the released presets keep their order and names");
        let g: Vec<f64> = gv.split(' ').map(|x| x.parse().unwrap()).collect();
        let w: Vec<f64> = wv.split(' ').map(|x| x.parse().unwrap()).collect();
        assert_eq!(g.len(), w.len());
        for (k, (a, b)) in g.iter().zip(&w).enumerate() {
            // Within a channel: 40 block energies, then 100 samples.
            let energy = k % 140 < 40;
            let tol = if energy { 1e-5 * b.abs() + 1e-9 } else { 1e-6 };
            assert!((a - b).abs() <= tol, "{gn}: value {k}: {a} vs {b}");
        }
    }
}

#[test]
fn new_presets_add_new_sounds() {
    let _s = serial();
    let prints: Vec<(String, String, Print)> = FACTORY
        .iter()
        .map(|text| {
            let p = parse_preset(&PARAMS, text, true);
            let f = fingerprint_with(&p.values, pattern_of(text));
            (p.name, p.category, f)
        })
        .collect();
    let released: Vec<&str> = prints[..RELEASED].iter().map(|p| p.1.as_str()).collect();
    for (i, (name, cat, a)) in prints.iter().enumerate().skip(RELEASED) {
        // New categories come after the released ones, never mixed in.
        assert!(!released.contains(&cat.as_str()), "{name}: {cat}");
        assert!(
            i == RELEASED
                || prints[i - 1].1 == *cat
                || !prints[RELEASED..i].iter().any(|p| p.1 == *cat),
            "{name}: its category is split"
        );
        // Level matched like the released presets.
        assert!((a.level + 13.0).abs() < 1.5, "{name} level {}", a.level);
        let mut nearest = (f32::MAX, f32::MAX);
        for (j, (other, _, b)) in prints.iter().enumerate() {
            if i == j {
                continue;
            }
            let d = (a.centre - b.centre).abs() / 0.3
                + (a.swell - b.swell).abs() / 4.0
                + (a.tail.max(-60.0) - b.tail.max(-60.0)).abs() / 6.0
                + (a.width.max(-40.0) - b.width.max(-40.0)).abs() / 4.0
                + (a.motion - b.motion).abs() / 0.08;
            let spectrum = a
                .bands
                .iter()
                .zip(&b.bands)
                .map(|(x, y)| (x.max(-50.0) - y.max(-50.0)).abs())
                .sum::<f32>()
                / a.bands.len() as f32;
            nearest = (nearest.0.min(d), nearest.1.min(spectrum));
            assert!(d > 1.0, "{name} and {other} sound alike ({d:.2})");
            assert!(
                spectrum > 1.5,
                "{name} and {other} have the same spectrum ({spectrum:.2} dB)"
            );
        }
        eprintln!(
            "{name:24} level {:6.1} dB, nearest print {:.2}, nearest spectrum {:.2} dB",
            a.level, nearest.0, nearest.1
        );
    }
}

#[test]
fn tape_age_and_wow_do_what_they_say() {
    let _s = serial();
    let sr = 48000.0;
    // Age takes the top off: a high sine loses level, a low one hardly.
    let level = |key: u8, age: &str| {
        let mut v = plain("Sine");
        set(&mut v, "tape_age", age);
        let mut s = Synth::new(sr);
        let (l, _) = render(&mut s, &v, &[on(0, key)], 48000);
        rms(&l[24000..])
    };
    let high = db(level(120, "100")) - db(level(120, "0"));
    let low = db(level(57, "100")) - db(level(57, "0"));
    assert!(high < -12.0, "8 kHz through an old tape: {high:.1} dB");
    assert!(low.abs() < 3.0, "220 Hz: {low:.1} dB");
    // Hiss and crackle while it plays, nothing once it has stopped.
    let mut v = plain("Sine");
    set(&mut v, "tape_age", "100");
    set(&mut v, "amp_release", "20");
    let mut s = Synth::new(sr);
    let (l, _) = render(&mut s, &v, &[on(0, 57), off(48000, 57)], 48000 * 7);
    let hiss = inharmonic_db(&l[8000..8000 + (1 << 15)], sr, pitch_hz(57.0), 16000.0);
    assert!(hiss > -60.0 && hiss < -20.0, "hiss {hiss:.1} dB");
    let end = l[48000 * 6..].iter().fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(end < 1e-6, "after the note: {end}");
    // Wow moves the pitch by a few cents; none without it.
    let wobble = |wow: &str| {
        let mut v = plain("Sine");
        set(&mut v, "o1_oct", "+1");
        set(&mut v, "tape_wow", wow);
        let mut s = Synth::new(sr);
        let (l, _) = render(&mut s, &v, &[on(0, 69)], 48000 * 4);
        let want = pitch_hz(81.0);
        let c: Vec<f32> = l[24000..]
            .chunks(4800)
            .map(|w| cents(frequency(w, sr), want))
            .collect();
        let lo = c.iter().fold(f32::MAX, |a, b| a.min(*b));
        let hi = c.iter().fold(f32::MIN, |a, b| a.max(*b));
        hi - lo
    };
    let still = wobble("0");
    let moving = wobble("100");
    assert!(still < 1.0, "no wow: {still:.2} cents");
    assert!(moving > 6.0 && moving < 40.0, "wow: {moving:.2} cents");
}

// ---------------------------------------------------------------- arpeggiator

use crate::arp::{self, Out};

/// A plain patch with the arpeggiator on.
fn arp_patch(mode: &str, rate: &str, octaves: &str) -> Vec<f32> {
    let mut v = plain("Sine");
    set(&mut v, "arp_mode", mode);
    set(&mut v, "arp_rate", rate);
    set(&mut v, "arp_octaves", octaves);
    set(&mut v, "voices", "16");
    v
}

fn held(at: usize, keys: &[u8]) -> Vec<(usize, NoteKind)> {
    keys.iter()
        .enumerate()
        .map(|(i, &k)| {
            (
                at + i,
                NoteKind::On {
                    key: k,
                    velocity: 0.8,
                },
            )
        })
        .collect()
}

/// The notes started by the arpeggiator: (sample, key, velocity).
fn ons(s: &Synth) -> Vec<(u64, u8, f32)> {
    s.arp_log
        .iter()
        .filter_map(|&(t, o)| match o {
            Out::On { key, vel } => Some((t, key, vel)),
            _ => None,
        })
        .collect()
}

fn offs(s: &Synth) -> Vec<(u64, u8)> {
    s.arp_log
        .iter()
        .filter_map(|&(t, o)| match o {
            Out::Off { key } => Some((t, key)),
            _ => None,
        })
        .collect()
}

/// Every note the arpeggiator started has ended, and no voice is gated.
fn assert_all_ended(s: &Synth, what: &str) {
    let mut on = [0i32; 128];
    for &(_, o) in &s.arp_log {
        match o {
            Out::On { key, .. } => on[key as usize] += 1,
            Out::Off { key } => on[key as usize] -= 1,
        }
    }
    for (k, n) in on.iter().enumerate() {
        assert!(*n <= 0, "{what}: key {k} left on");
    }
    assert!(
        s.voices.iter().all(|v| !v.active || v.dying || !v.gate),
        "{what}: a voice is still held"
    );
}

#[test]
fn arp_plays_each_mode_in_order() {
    let _s = serial();
    let sr = 48000.0;
    // 1/16 at 120 BPM free running: 6000 samples a step.
    let keys = [64u8, 60, 67];
    let order = |mode: &str, octaves: &str, steps: usize| -> Vec<Vec<u8>> {
        let v = arp_patch(mode, "1/16", octaves);
        let mut s = Synth::new(sr);
        // The keys of a chord arrive a sample apart.
        render(&mut s, &v, &held(100, &keys), 6000 * (steps - 1) + 200);
        let mut by_step: Vec<Vec<u8>> = vec![Vec::new(); steps];
        for (t, k, _) in ons(&s) {
            let step = (t - 100) as usize / 6000;
            if step > 0 {
                assert_eq!((t - 100) % 6000, 0, "{mode}: step {step} at {t}");
            }
            by_step[step].push(k);
        }
        by_step
    };
    let single = |mode: &str, octaves: &str, steps: usize| -> Vec<u8> {
        let o = order(mode, octaves, steps);
        assert!(
            o[1..].iter().all(|c| c.len() == 1),
            "{mode}: one note a step"
        );
        // The first step may start on the first key and move to the right
        // note when the rest of the chord arrives.
        o.into_iter().map(|c| *c.last().unwrap()).collect()
    };
    assert_eq!(single("Up", "2", 8), [60, 64, 67, 72, 76, 79, 60, 64]);
    assert_eq!(single("Down", "2", 7), [79, 76, 72, 67, 64, 60, 79]);
    assert_eq!(
        single("Up-Down", "2", 12),
        [60, 64, 67, 72, 76, 79, 76, 72, 67, 64, 60, 64]
    );
    assert_eq!(single("As played", "1", 5), [64, 60, 67, 64, 60]);
    assert_eq!(single("As played", "2", 6), [64, 60, 67, 76, 72, 79]);
    let r = single("Random", "2", 60);
    let pool = [60u8, 64, 67, 72, 76, 79];
    assert!(r.iter().all(|k| pool.contains(k)), "{r:?}");
    assert!(r.windows(2).all(|w| w[0] != w[1]), "no repeats: {r:?}");
    assert!(pool.iter().all(|k| r.contains(k)), "{r:?}");
    let c = order("Chord", "2", 3);
    let mut c0 = c[0].clone();
    c0.sort();
    let mut c1 = c[1].clone();
    c1.sort();
    assert_eq!(c0, [60, 64, 67]);
    assert_eq!(c1, [72, 76, 79]);
    assert_eq!(c.len(), 3);
}

#[test]
fn arp_timing_follows_the_tempo_and_swing() {
    let _s = serial();
    let sr = 48000.0;
    for (bpm, rate, beats) in [(90.0, "1/16", 0.25), (140.0, "1/8 T", 1.0 / 3.0)] {
        for swing in [0.0f64, 50.0] {
            let mut v = arp_patch("Up", rate, "1");
            set(&mut v, "arp_swing", &format!("{swing}"));
            set(&mut v, "arp_gate", "50");
            let mut s = Synth::new(sr);
            let t = Transport {
                playing: true,
                tempo: bpm,
                beats: Some(0.0),
                ..Default::default()
            };
            // Odd blocks so steps land inside blocks and slices.
            let (_, _) = render_with(&mut s, &v, &held(0, &[50, 57]), 96000, 389, t);
            let step = beats * 60.0 / bpm * sr as f64;
            let on = ons(&s);
            assert!(on.len() > 10, "{bpm}: {}", on.len());
            for (k, &(at, _, _)) in on.iter().enumerate() {
                let late = if k % 2 == 1 { swing * 0.01 * 0.5 } else { 0.0 };
                let want = ((k as f64 + late) * step - 1e-6).ceil() as u64;
                assert!(
                    at.abs_diff(want) <= 1,
                    "{bpm} BPM swing {swing}: step {k} at {at}, want {want}"
                );
            }
            // The gate: half of each step's length.
            let off = offs(&s);
            for (k, &(at, _)) in off.iter().enumerate().take(on.len() - 1) {
                let a = if k % 2 == 1 { swing * 0.01 * 0.5 } else { 0.0 };
                let b = if k % 2 == 0 { swing * 0.01 * 0.5 } else { 0.0 };
                let dur = (1.0 + b - a) * step;
                let want = on[k].0 as f64 + (0.5 * dur).round();
                assert!(
                    (at as f64 - want).abs() <= 1.0,
                    "{bpm} BPM: gate {k} ends at {at}, want {want}"
                );
            }
        }
    }
    // Locked to the song: a key in the middle of a step waits for the next.
    let v = arp_patch("Up", "1/4", "1");
    let mut s = Synth::new(sr);
    let t = Transport {
        playing: true,
        tempo: 120.0,
        beats: Some(0.0),
        ..Default::default()
    };
    render_with(&mut s, &v, &[on(10000, 60)], 72000, 256, t);
    let at: Vec<u64> = ons(&s).iter().map(|o| o.0).collect();
    assert_eq!(at, [24000, 48000]);
    // Free running (stopped transport): the first note on the key.
    let mut s = Synth::new(sr);
    let t = Transport {
        playing: false,
        tempo: 100.0,
        beats: Some(3.3),
        ..Default::default()
    };
    render_with(&mut s, &v, &[on(1234, 60)], 72000, 256, t);
    let at: Vec<u64> = ons(&s).iter().map(|o| o.0).collect();
    assert_eq!(at, [1234, 1234 + 28800, 1234 + 57600]);
}

#[test]
fn arp_latch_keeps_playing_until_a_new_chord() {
    let _s = serial();
    let sr = 48000.0;
    let mut v = arp_patch("Up", "1/16", "1");
    set(&mut v, "arp_latch", "On");
    let mut s = Synth::new(sr);
    let mut ev = held(0, &[60, 63]);
    ev.extend([off(3000, 60), off(3000, 63)]);
    // A new chord after the release replaces the latched one.
    ev.extend(held(30000, &[55]));
    ev.push(off(31000, 55));
    render(&mut s, &v, &ev, 60000);
    let keys: Vec<u8> = ons(&s).iter().map(|o| o.1).collect();
    assert_eq!(&keys[..5], [60, 63, 60, 63, 60]);
    assert!(keys[5..].iter().all(|&k| k == 55), "{keys:?}");
    // Latch off: the arpeggio stops at the end of its gate.
    set(&mut v, "arp_latch", "Off");
    render(&mut s, &v, &[], 12000);
    let n = ons(&s).len();
    render(&mut s, &v, &[], 24000);
    assert_eq!(ons(&s).len(), n, "nothing plays after the latch is off");
    assert_all_ended(&s, "latch off");
    // Drone Hold latches the arpeggio as well; the voices themselves are not held.
    let mut v = arp_patch("Up", "1/16", "1");
    set(&mut v, "hold", "On");
    let mut s = Synth::new(sr);
    render(&mut s, &v, &[on(0, 48), off(100, 48)], 30000);
    assert_eq!(ons(&s).len(), 5);
    assert!(offs(&s).len() >= 4);
}

#[test]
fn sequencer_steps_ties_and_transposes() {
    let _s = serial();
    let sr = 48000.0;
    let mut v = arp_patch("Up", "1/16", "1");
    set(&mut v, "arp_seq", "On");
    set(&mut v, "arp_steps", "6");
    set(&mut v, "arp_gate", "50");
    let mut s = Synth::new(sr);
    s.pattern = [0; arp::STEPS];
    s.pattern[1] = arp::word(false, false, false, 0); // rest
    s.pattern[2] = arp::word(true, true, false, 12); // accent, up an octave
    s.pattern[3] = arp::word(true, false, false, -5);
    s.pattern[4] = arp::word(true, false, true, 7); // tied to step 3
    s.pattern[5] = arp::word(true, false, false, 3);
    // Beyond the six steps: never played.
    s.pattern[6] = arp::word(true, true, false, 12);
    let n = 6000 * 12;
    render(&mut s, &v, &[on(0, 60)], n - 100);
    let on = ons(&s);
    let keys: Vec<(u64, u8)> = on.iter().map(|o| (o.0 / 6000, o.1)).collect();
    // Steps 0, 2, 3, 5, then again 6, 8, 9, 11; step 4 ties, 1 rests.
    assert_eq!(
        keys,
        [
            (0, 60),
            (2, 72),
            (3, 55),
            (5, 63),
            (6, 60),
            (8, 72),
            (9, 55),
            (11, 63)
        ]
    );
    // Plain steps play at 75 % of the key's velocity, accents at full.
    assert!((on[0].2 - 0.8 * arp::PLAIN_VELOCITY).abs() < 1e-6);
    assert!((on[1].2 - 1.0).abs() < 1e-6);
    // The tied note holds through step 4 and ends at that step's gate.
    let off = offs(&s);
    let tied = off.iter().find(|o| o.1 == 55).unwrap();
    assert_eq!(tied.0, 4 * 6000 + 3000);
    let first = off.iter().find(|o| o.1 == 60).unwrap();
    assert_eq!(first.0, 3000);
}

#[test]
fn arp_leaves_no_stuck_notes() {
    let _s = serial();
    let sr = 48000.0;
    let playing = Transport {
        playing: true,
        tempo: 128.0,
        beats: Some(0.0),
        ..Default::default()
    };
    let stopped = Transport {
        playing: false,
        tempo: 128.0,
        beats: Some(8.0),
        ..Default::default()
    };
    // Gate 100 %, ties and a chord: the hardest case for note offs.
    let mut v = arp_patch("Chord", "1/16", "2");
    set(&mut v, "arp_gate", "100");
    set(&mut v, "arp_seq", "On");
    let pattern = {
        let mut p = [0u32; arp::STEPS];
        for (i, w) in p.iter_mut().enumerate() {
            *w = arp::word(true, i % 3 == 0, i % 2 == 1, (i as i32 % 5) - 2);
        }
        p
    };
    // 1. The transport stops while keys are held.
    let mut s = Synth::new(sr);
    s.pattern = pattern;
    render_with(&mut s, &v, &held(0, &[48, 55, 63]), 30000, 512, playing);
    render_with(&mut s, &v, &[], 30000, 512, stopped);
    assert_all_ended(&s, "transport stop");
    // 2. The mode changes, then the arpeggiator is turned off.
    for mode in ["Up", "Random", "Off"] {
        let mut s = Synth::new(sr);
        s.pattern = pattern;
        render(&mut s, &v, &held(0, &[48, 55, 63]), 20000);
        let mut w = v.clone();
        set(&mut w, "arp_mode", mode);
        render(&mut s, &w, &[], 100);
        if mode == "Off" {
            assert_all_ended(&s, "arp off");
        }
        render(&mut s, &w, &[off(0, 48), off(0, 55), off(0, 63)], 30000);
        assert_all_ended(&s, mode);
    }
    // 3. The keys are released at every point within a step.
    for gate in ["5", "60", "100"] {
        for at in [0usize, 1, 2999, 3000, 5999, 6000, 6001] {
            let mut w = arp_patch("Up-Down", "1/16", "3");
            set(&mut w, "arp_gate", gate);
            let mut s = Synth::new(sr);
            let mut ev = held(0, &[50, 53]);
            ev.extend([off(12000 + at, 50), off(12000 + at, 53)]);
            render_with(&mut s, &w, &ev, 30000, 97, Transport::default());
            assert_all_ended(&s, &format!("release at {at}, gate {gate}"));
        }
    }
    // 4. All notes off, and the sound dies away.
    let mut s = Synth::new(sr);
    s.pattern = pattern;
    render(&mut s, &v, &held(0, &[48, 55]), 20000);
    render(&mut s, &v, &[(0, NoteKind::AllOff { sound: true })], 100);
    assert_all_ended(&s, "all notes off");
    let (l, _) = render(&mut s, &v, &[], 24000);
    assert!(l[12000..].iter().all(|x| x.abs() < 1e-6));
}

#[test]
fn arp_off_changes_nothing() {
    let _s = serial();
    // Off, the arpeggiator is out of the way entirely: the same notes as
    // without it, whatever its other settings.
    let v = plain("Saw");
    let mut w = v.clone();
    set(&mut w, "arp_rate", "1/32");
    set(&mut w, "arp_seq", "On");
    set(&mut w, "arp_latch", "On");
    let ev = [on(0, 48), on(17, 55), off(20000, 48), off(30000, 55)];
    let mut a = Synth::new(48000.0);
    let mut b = Synth::new(48000.0);
    b.pattern = [arp::word(false, true, true, 5); arp::STEPS];
    let (la, _) = render(&mut a, &v, &ev, 48000);
    let (lb, _) = render(&mut b, &w, &ev, 48000);
    assert_eq!(la, lb);
    assert!(b.arp_log.is_empty());
}

/// The pattern a preset carries.
fn pattern_of(text: &str) -> [u32; arp::STEPS] {
    let mut p = [0u32; arp::STEPS];
    if let Some(d) = parse_preset(&PARAMS, text, true).data {
        for (i, c) in d.trim().as_bytes().chunks(8).enumerate().take(arp::STEPS) {
            p[i] = u32::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap();
        }
    }
    p
}

#[test]
fn arp_presets_play_their_patterns() {
    let _s = serial();
    let mut count = 0;
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        if p.values[ARP_MODE] < 0.5 {
            assert!(
                p.data.is_none(),
                "{}: a pattern without the arpeggiator",
                p.name
            );
            continue;
        }
        count += 1;
        let mut s = Synth::new(48000.0);
        s.pattern = pattern_of(text);
        let ev = [
            on(0, 48),
            on(0, 55),
            on(0, 60),
            off(96000, 48),
            off(96000, 55),
            off(96000, 60),
        ];
        render(&mut s, &p.values, &ev, 96000 * 2);
        assert!(ons(&s).len() >= 4, "{}: {} notes", p.name, ons(&s).len());
        // A latched arpeggio stops when the latch is let go.
        let mut v = p.values.clone();
        v[ARP_LATCH] = 0.0;
        render(&mut s, &v, &[], 96000);
        assert_all_ended(&s, &p.name);
        if p.values[ARP_SEQ] >= 0.5 {
            assert!(p.data.is_some(), "{}: no pattern", p.name);
        }
    }
    assert!(count >= 8, "{count} arpeggiator presets");
}

/// For tuning presets: `cargo test -p nirusynth --release preset_levels -- --ignored --nocapture`.
#[test]
#[ignore]
fn preset_levels() {
    for text in FACTORY.iter().skip(RELEASED) {
        let p = parse_preset(&PARAMS, text, true);
        let f = fingerprint_with(&p.values, pattern_of(text));
        // The deepest limiter reduction on the fingerprint chord.
        let mut syn = Synth::new(48000.0);
        syn.pattern = pattern_of(text);
        let mut gr = 0.0f32;
        for k in 0..375 {
            let ev = if k == 0 {
                vec![on(0, 48), on(0, 55), on(0, 60)]
            } else {
                Vec::new()
            };
            render(&mut syn, &p.values, &ev, 512);
            gr = gr.max(syn.last_reduction);
        }
        println!(
            "LEVEL {} = {:.2} out {:.1} motion {:.2} centre {:.0} limiter {gr:.1} dB",
            p.name,
            f.level,
            p.values[OUTPUT],
            f.motion,
            f.centre.exp2()
        );
    }
}

#[test]
fn the_pattern_is_edited_in_the_display() {
    use niruaudio::gui::editor::MouseEvent;
    let shared = niruaudio::plugin::new_shared::<crate::NiruSynth>();
    assert_eq!(shared.data.len(), arp::STEPS);
    let spec = editor_spec();
    let rect = spec
        .widgets
        .iter()
        .find_map(|w| match w {
            Widget::Display { rect, id } if *id == crate::display::SEQ => Some(*rect),
            _ => None,
        })
        .expect("the sequencer display");
    let cw = (rect.w - 8.0 - 58.0) / 16.0;
    let col = |i: usize| 58.0 + cw * (i as f32 + 0.5);
    let down = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    let m = |ev, x, y| crate::display::mouse(crate::display::SEQ, ev, x, y, rect, &shared);
    // Click step 3 off, then drag across to paint 4 and 5 off too.
    assert!(m(down, col(2), 25.0));
    assert!(m(MouseEvent::Drag, col(4), 25.0));
    m(MouseEvent::Up, col(4), 25.0);
    let on: Vec<bool> = (0..6).map(|i| arp::step_on(shared.data_get(i))).collect();
    assert_eq!(on, [true, true, false, false, false, true]);
    // Accent and tie rows.
    assert!(m(down, col(0), 41.0));
    m(MouseEvent::Up, col(0), 41.0);
    assert!(arp::accent(shared.data_get(0)));
    assert!(m(down, col(1), 53.0));
    m(MouseEvent::Up, col(1), 53.0);
    assert!(arp::tie(shared.data_get(1)));
    // The wheel moves the transpose a semitone; a double click resets it.
    for _ in 0..3 {
        m(
            MouseEvent::Wheel {
                dy: 1.0,
                shift: false,
            },
            col(7),
            80.0,
        );
    }
    assert_eq!(arp::transpose(shared.data_get(7)), 3);
    // High in the note row is up, low is down.
    m(down, col(8), 63.0);
    m(MouseEvent::Up, col(8), 63.0);
    assert!(arp::transpose(shared.data_get(8)) >= 9);
    let dbl = MouseEvent::Down {
        button: 1,
        shift: false,
        double: true,
    };
    m(dbl, col(7), 80.0);
    assert_eq!(arp::transpose(shared.data_get(7)), 0);
    // It is saved with the project.
    let state = niruaudio::plugin::save_state::<crate::NiruSynth>(&shared);
    assert!(state.contains("data"));
}

#[test]
fn every_parameter_has_a_short_help_line() {
    for p in PARAMS.iter() {
        let n = p.help.chars().count();
        assert!(n > 0 && n < 40, "{}: help is {n} characters", p.key);
        assert!(
            !p.help.contains(['\u{2013}', '\u{2014}']),
            "{}: no long dashes",
            p.key
        );
    }
}

// ------------------------------------------------------------ sweep

use crate::sweep::{self, Clock, Sweep};

/// The sweep's settings by name, on, from the defaults.
fn sweep_settings(kind: &str, shape: &str, rate: &str) -> sweep::Settings {
    let find = |list: &[&str], name: &str| {
        list.iter()
            .position(|s| *s == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    sweep::Settings {
        on: true,
        kind: find(&sweep::TYPES, kind),
        shape: find(&sweep::SHAPES, shape),
        beats: sweep::RATE_BEATS[find(&sweep::RATES, rate)],
        ..Default::default()
    }
}

/// Run the module over `l`/`r` in slices of 16 samples from song
/// position `beats` (None: the host is stopped).
fn run_sweep(
    sw: &mut Sweep,
    s: &sweep::Settings,
    sr: f32,
    bpm: f64,
    beats: Option<f64>,
    l: &mut [f32],
    r: &mut [f32],
) {
    let mut pos = 0;
    while pos < l.len() {
        let end = (pos + 16).min(l.len());
        let clock = Clock {
            bpm,
            song_beats: beats.map(|b| b + pos as f64 / sr as f64 * bpm / 60.0),
        };
        sw.process(s, clock, &mut l[pos..end], &mut r[pos..end]);
        pos = end;
    }
}

#[test]
fn sweep_off_is_transparent() {
    let _s = serial();
    // Every sweep setting moved, the module off: the same samples.
    let mut a = defaults();
    set(&mut a, "o1_unison", "3");
    set(&mut a, "reverb_mix", "20");
    let mut b = a.clone();
    for (k, val) in [
        ("sw_type", "Phaser"),
        ("sw_shape", "Steps 8"),
        ("sw_rate", "1/16"),
        ("sw_low", "80"),
        ("sw_high", "9000"),
        ("sw_reso", "100"),
        ("sw_drive", "100"),
        ("sw_mix", "50"),
        ("sw_trigger", "Each note"),
        ("sw_phase", "30"),
        ("sw_stereo", "180 deg"),
        ("sw_smooth", "80"),
    ] {
        set(&mut b, k, val);
    }
    let ev = [on(0, 48), on(100, 55), off(30000, 48), off(30000, 55)];
    let t = Transport {
        tempo: 133.0,
        playing: true,
        beats: Some(3.3),
        ..Default::default()
    };
    let mut sa = Synth::new(48000.0);
    let mut sb = Synth::new(48000.0);
    let (la, ra) = render_with(&mut sa, &a, &ev, 60000, 256, t);
    let (lb, rb) = render_with(&mut sb, &b, &ev, 60000, 256, t);
    assert_eq!(la, lb);
    assert_eq!(ra, rb);
    // A saved state or preset without the sweep keys loads with it off.
    for text in FACTORY.iter().take(RELEASED) {
        let p = parse_preset(&PARAMS, text, true);
        assert_eq!(p.values[SW_ON], 0.0, "{}", p.name);
    }
    // The module itself leaves the samples alone when off.
    let mut sw = Sweep::new(48000.0);
    let s = sweep::Settings::default();
    let x: Vec<f32> = (0..999).map(|i| (i as f32 * 0.37).sin()).collect();
    let (mut l, mut r) = (x.clone(), x.clone());
    run_sweep(&mut sw, &s, 48000.0, 120.0, None, &mut l, &mut r);
    assert_eq!(l, x);
    assert_eq!(r, x);
}

#[test]
fn sweep_locks_to_the_song_position() {
    let sr = 48000.0;
    for shape in ["Triangle", "Saw Up", "Steps 8", "S&H"] {
        let mut s = sweep_settings("Ladder 24", shape, "1/4");
        s.stereo_deg = 90.0;
        // One run from the song start, one that joins at beat 5.3: after a
        // moment they sit at the same place (and S&H at the same value).
        let start = 5.3;
        let mut a = Sweep::new(sr);
        let n = (start * 0.5 * sr as f64) as usize;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        run_sweep(&mut a, &s, sr, 120.0, Some(0.0), &mut l, &mut r);
        let mut b = Sweep::new(sr);
        let m = 2400;
        let (mut l, mut r) = (vec![0.0; m], vec![0.0; m]);
        run_sweep(&mut a, &s, sr, 120.0, Some(start), &mut l, &mut r);
        run_sweep(&mut b, &s, sr, 120.0, Some(start), &mut l, &mut r);
        let (pa, pb) = (a.position(), b.position());
        for c in 0..2 {
            assert!((pa[c] - pb[c]).abs() < 1e-3, "{shape}: {pa:?} vs {pb:?}");
        }
        // And where the song is: beat 5.35 (each step is a quarter, the
        // right channel runs a quarter cycle ahead).
        let now = start + m as f64 / sr as f64 * 2.0;
        let units = sweep::units_per_cycle(s.shape) as f64;
        let want = sweep::shape_value(s.shape, now / units);
        let want_r = sweep::shape_value(s.shape, now / units + 0.25);
        assert!((pa[0] - want).abs() < 0.02, "{shape}: {} vs {want}", pa[0]);
        assert!(
            (pa[1] - want_r).abs() < 0.02,
            "{shape}: {} vs {want_r}",
            pa[1]
        );
    }
}

/// The times (seconds) the left position crosses 0.5 upwards.
fn sweep_rises(
    s: &sweep::Settings,
    bpm: f64,
    beats: Option<f64>,
    secs: f32,
    note_at: &[usize],
) -> Vec<f32> {
    let sr = 48000.0;
    let mut sw = Sweep::new(sr);
    let mut rises = Vec::new();
    let mut last = 0.0;
    let n = (secs * sr) as usize;
    let mut pos = 0;
    while pos < n {
        if note_at.contains(&pos) {
            sw.note_on(true);
        }
        let (mut l, mut r) = ([0.0f32; 16], [0.0f32; 16]);
        let clock = Clock {
            bpm,
            song_beats: beats.map(|b| b + pos as f64 / sr as f64 * bpm / 60.0),
        };
        sw.process(s, clock, &mut l, &mut r);
        let p = sw.position()[0];
        if last < 0.5 && p >= 0.5 {
            rises.push(pos as f32 / sr);
        }
        last = p;
        pos += 16;
    }
    rises
}

#[test]
fn sweep_rates_follow_the_tempo() {
    // Square: open for the first half of each cycle.
    for (bpm, rate, beats) in [
        (120.0, "1/4", 1.0),
        (90.0, "1/4", 1.0),
        (120.0, "1/8 D", 0.75),
        (140.0, "1/8 T", 1.0 / 3.0),
        (100.0, "1 bar", 4.0),
    ] {
        let s = sweep_settings("Ladder 24", "Square", rate);
        for song in [None, Some(0.0)] {
            let rises = sweep_rises(&s, bpm, song, 9.0, &[]);
            assert!(rises.len() >= 2, "{rate}");
            let p = (rises[rises.len() - 1] - rises[0]) / (rises.len() - 1) as f32;
            let want = (beats * 60.0 / bpm) as f32;
            assert!((p - want).abs() < 0.001, "{bpm} {rate}: {p} want {want}");
        }
    }
    // A step shape takes one rate unit per step: Gate 3-3-2 at 1/16 opens
    // on steps 0, 3 and 6 of eight.
    let s = sweep_settings("Ladder 24", "Gate 3-3-2", "1/16");
    let rises = sweep_rises(&s, 120.0, Some(0.0), 2.0, &[]);
    let step = 0.125f32;
    let gaps: Vec<f32> = rises.windows(2).map(|w| (w[1] - w[0]) / step).collect();
    for g in gaps.iter().take(6) {
        assert!(
            [3.0, 3.0, 2.0].iter().any(|w| (g - w).abs() < 0.02),
            "{gaps:?}"
        );
    }
    // Free: the rate in Hz.
    let mut s = sweep_settings("Ladder 24", "Square", "Free");
    s.hz = 3.0;
    let rises = sweep_rises(&s, 120.0, None, 4.0, &[]);
    let p = (rises[rises.len() - 1] - rises[0]) / (rises.len() - 1) as f32;
    assert!((p - 1.0 / 3.0).abs() < 0.001, "{p}");
    // First note restarts it: a note at 0.7 s (the square is closed then)
    // opens it at once.
    let mut s = sweep_settings("Ladder 24", "Square", "1/2");
    s.trigger = sweep::TR_FIRST;
    let at = 33600;
    let rises = sweep_rises(&s, 120.0, Some(0.0), 1.0, &[at]);
    assert!(rises.iter().any(|t| (t - 0.7).abs() < 0.002), "{rises:?}");
}

/// A test tone through the module: the largest step between two samples.
fn sweep_max_step(s: &sweep::Settings, sr: f32, bpm: f64, secs: f32) -> (f32, f32) {
    let n = (secs * sr) as usize;
    let x: Vec<f32> = (0..n)
        .map(|i| 0.5 * (std::f32::consts::TAU * 110.0 * i as f32 / sr).sin())
        .collect();
    let (mut l, mut r) = (x.clone(), x.clone());
    let mut sw = Sweep::new(sr);
    run_sweep(&mut sw, s, sr, bpm, Some(0.0), &mut l, &mut r);
    let step = l
        .windows(2)
        .chain(r.windows(2))
        .fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
    let peak = l.iter().chain(&r).fold(0.0f32, |a, v| a.max(v.abs()));
    (step, peak)
}

#[test]
fn sweep_steps_do_not_click() {
    let sr = 48000.0;
    // The tone's own largest step.
    let tone = 0.5 * std::f32::consts::TAU * 110.0 / sr;
    // Without resonance the output can only move as fast as the tone
    // (times the filter's gain) plus what the slewed cutoff adds; with
    // resonance a jump of the cutoff rings at the new frequency (that is
    // the sound; a 12 dB filter with a Q of 7 also lifts the tone sevenfold
    // when it stops on it), which stays bounded.
    for (reso, bound, most) in [(0.0, 3.0 * tone, 1.2), (0.6, 0.35, 4.0)] {
        for kind in sweep::TYPES {
            for shape in ["Gate 3-3-2", "Steps 16", "Square", "Saw Down", "S&H"] {
                let mut s = sweep_settings(kind, shape, "1/32");
                s.low_hz = 60.0;
                s.high_hz = 6000.0;
                s.reso = reso;
                s.stereo_deg = 180.0;
                let (step, peak) = sweep_max_step(&s, sr, 180.0, 1.0);
                eprintln!("sweep step {kind} {shape} reso {reso}: {step:.4} peak {peak:.2}");
                assert!(
                    step < bound,
                    "{kind} {shape} {reso}: step {step} (tone {tone})"
                );
                assert!(peak < most, "{kind} {shape}: peak {peak}");
            }
        }
    }
    // Switching on and off and changing the type while a tone plays.
    let n = 48000;
    let x: Vec<f32> = (0..n)
        .map(|i| 0.5 * (std::f32::consts::TAU * 110.0 * i as f32 / sr).sin())
        .collect();
    let (mut l, mut r) = (x.clone(), x.clone());
    let mut sw = Sweep::new(sr);
    let mut s = sweep_settings("Ladder 24", "Sine", "1/4");
    s.low_hz = 60.0;
    s.reso = 0.8;
    let mut pos = 0;
    while pos < n {
        s.on = (pos / 6000) % 2 == 1 || pos > 30000;
        s.kind = (pos / 4000) % sweep::TYPES.len();
        let end = pos + 16;
        let clock = Clock {
            bpm: 120.0,
            song_beats: None,
        };
        sw.process(&s, clock, &mut l[pos..end], &mut r[pos..end]);
        pos = end;
    }
    let step = l.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
    assert!(step < 8.0 * tone, "switching: {step}");
}

#[test]
fn sweep_is_stable_at_full_resonance_at_every_rate() {
    for sr in [44100.0f32, 48000.0, 88200.0, 96000.0, 192000.0] {
        for (k, kind) in sweep::TYPES.iter().enumerate() {
            for shape in ["Steps 16", "S&H", "Saw Up"] {
                let mut s = sweep_settings(kind, shape, "1/32");
                s.low_hz = 20.0;
                s.high_hz = 20000.0;
                s.reso = 1.0;
                s.drive = if k % 2 == 0 { 1.0 } else { 0.0 };
                s.stereo_deg = 90.0;
                let n = (sr * 0.5) as usize;
                // Loud noise, then an impulse, then silence.
                let mut seed = 0x1234_5678u32;
                let mut x: Vec<f32> = (0..n)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        (seed >> 8) as f32 / 8_388_608.0 - 1.0
                    })
                    .collect();
                x.extend((0..n).map(|i| if i == 10 { 1.0 } else { 0.0 }));
                x.extend(std::iter::repeat_n(0.0, 2 * n));
                let (mut l, mut r) = (x.clone(), x.clone());
                let mut sw = Sweep::new(sr);
                run_sweep(&mut sw, &s, sr, 999.0, None, &mut l, &mut r);
                for v in l.iter().chain(&r) {
                    assert!(v.is_finite() && v.abs() < 16.0, "{kind} {shape} {sr}: {v}");
                }
                // Silence comes back to exactly zero.
                let tail = &l[l.len() - 1000..];
                assert!(
                    tail.iter().all(|v| *v == 0.0),
                    "{kind} {shape} {sr}: ringing"
                );
            }
        }
    }
}

#[test]
fn sweep_presets_end_silent() {
    let _s = serial();
    let mut count = 0;
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        if p.values[SW_ON] < 0.5 {
            continue;
        }
        count += 1;
        let sr = 48000.0;
        let mut s = Synth::new(sr);
        s.pattern = pattern_of(text);
        let ev = [
            on(0, 48),
            on(0, 55),
            on(0, 60),
            off(48000, 48),
            off(48000, 55),
            off(48000, 60),
        ];
        render(&mut s, &p.values, &ev, 96000);
        let tail = (s.tail_s * sr) as usize;
        render(&mut s, &p.values, &[], tail);
        assert_eq!(s.active_voices(), 0, "{}", p.name);
        let (l, r) = render(&mut s, &p.values, &[], 24000);
        let peak = l.iter().chain(&r).fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(peak < 2e-3, "{}: {peak} after the tail", p.name);
    }
    assert!(count >= 15, "{count} sweep presets");
}

#[test]
fn sweep_cost_is_small() {
    let _s = serial();
    let sr = 48000.0;
    let secs = 4.0;
    let n = (sr * secs) as usize;
    let x: Vec<f32> = (0..n).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
    let mut worst = 0.0f64;
    for kind in sweep::TYPES {
        let mut s = sweep_settings(kind, "Steps 16", "1/16");
        s.stereo_deg = 90.0;
        s.drive = 0.5;
        let mut sw = Sweep::new(sr);
        let (mut l, mut r) = (x.clone(), x.clone());
        let (wall, cpu) = (std::time::Instant::now(), thread_cpu());
        run_sweep(&mut sw, &s, sr, 120.0, Some(0.0), &mut l, &mut r);
        let used = match (cpu, thread_cpu()) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => wall.elapsed().as_secs_f64(),
        };
        let pct = used / secs as f64 * 100.0;
        eprintln!("NIRUSYNTH sweep {kind}: {pct:.2} % of a core at 48 kHz");
        worst = worst.max(pct);
        assert!(l.iter().all(|v| v.is_finite()));
    }
    if !cfg!(debug_assertions) {
        assert!(worst < 2.0, "{worst}");
    }
}

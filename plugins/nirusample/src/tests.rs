//! Tests: WAV loading and resampling, Classic pitch, loops, reverse,
//! slices and transients, granular stretch and freeze, voices and
//! envelopes, stuck notes, stability, presets, the editor and the cost.
use crate::engine::Engine;
use crate::params::*;
use crate::sample::{self, Sample};
use crate::{editor_spec, wav, NiruSample, FACTORY, HEIGHT_PX, WIDTH_PX};
use niruaudio::dsp::fft::{hann, Complex, Fft};
use niruaudio::gui::Widget;
use niruaudio::plugin::{Context, Note, NoteKind, Plugin, Transport};
use niruaudio::preset::parse_preset;
use std::sync::{Mutex, MutexGuard};

/// Tests run one at a time, so the cost test measures a quiet machine.
pub(crate) fn serial() -> MutexGuard<'static, ()> {
    static M: Mutex<()> = Mutex::new(());
    M.lock().unwrap_or_else(|e| e.into_inner())
}

const SR: f32 = 48000.0;

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn set(v: &mut [f32], key: &str, text: &str) {
    let i = niruaudio::param::find(&PARAMS, key).unwrap_or_else(|| panic!("{key}"));
    v[i] = PARAMS[i]
        .parse(text)
        .unwrap_or_else(|| panic!("{key} = {text}"));
}

fn on(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::On { key, velocity: 1.0 })
}

fn off(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::Off { key, velocity: 0.0 })
}

fn sine(freq: f32, secs: f32, rate: f32, amp: f32) -> Vec<f32> {
    (0..(secs * rate) as usize)
        .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / rate).sin())
        .collect()
}

fn engine(data: Vec<f32>) -> Engine {
    let mut e = Engine::new(SR);
    e.swap_sample(Some(Box::new(Sample::new(&[data], SR))));
    e
}

/// Render `n` samples with events at absolute sample positions, in
/// blocks of 256 (the events are split with the blocks).
fn render(
    e: &mut Engine,
    v: &[f32],
    events: &[(usize, NoteKind)],
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut at = 0;
    while at < n {
        let len = 256.min(n - at);
        let notes: Vec<Note> = events
            .iter()
            .filter(|(t, _)| *t >= at && *t < at + len)
            .map(|(t, k)| Note {
                offset: (t - at) as u32,
                kind: *k,
                channel: 0,
            })
            .collect();
        e.process(v, &notes, &mut l[at..at + len], &mut r[at..at + len]);
        at += len;
    }
    (l, r)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The frequency of the strongest FFT bin (refined between bins).
fn peak_hz(x: &[f32], sr: f32) -> f32 {
    let mut n = 1usize << 15;
    while n > x.len() {
        n >>= 1;
    }
    let w = hann(n);
    let mut buf: Vec<Complex> = (0..n).map(|i| Complex::new(x[i] * w[i], 0.0)).collect();
    Fft::new(n).forward(&mut buf);
    let mag: Vec<f32> = buf[..n / 2].iter().map(|c| c.norm_sqr().sqrt()).collect();
    let k = (2..n / 2 - 1)
        .max_by(|&a, &b| mag[a].total_cmp(&mag[b]))
        .unwrap();
    let (a, b, c) = (mag[k - 1], mag[k], mag[k + 1]);
    let d = 0.5 * (a - c) / (a - 2.0 * b + c);
    (k as f32 + d) * sr / n as f32
}

/// The power-weighted mean frequency within 10 % of `near`.
fn centre_hz(x: &[f32], sr: f32, near: f32) -> f32 {
    let mut n = 1usize << 15;
    while n > x.len() {
        n >>= 1;
    }
    let w = hann(n);
    let mut buf: Vec<Complex> = (0..n).map(|i| Complex::new(x[i] * w[i], 0.0)).collect();
    Fft::new(n).forward(&mut buf);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for (k, c) in buf.iter().enumerate().take(n / 2) {
        let f = k as f32 * sr / n as f32;
        if (f / near - 1.0).abs() < 0.1 {
            let p = c.norm_sqr() as f64;
            a += p * f as f64;
            b += p;
        }
    }
    (a / b.max(1e-30)) as f32
}

// ------------------------------------------------------------ files

#[test]
fn wav_files_load_in_every_format_and_are_resampled() {
    let _s = serial();
    let dir = std::env::temp_dir().join(format!("nirusample-wav-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for rate in [44100u32, 48000, 96000] {
        for (bits, float) in [(16u16, false), (24, false), (32, false), (32, true)] {
            for chans in [1usize, 2] {
                let a = sine(440.0, 0.5, rate as f32, 0.5);
                let b = sine(660.0, 0.5, rate as f32, 0.25);
                let data: Vec<Vec<f32>> = if chans == 1 { vec![a] } else { vec![a, b] };
                let path = dir.join(format!("t-{rate}-{bits}-{float}-{chans}.wav"));
                std::fs::write(&path, wav::write(rate, bits, float, &data)).unwrap();
                let (w, s) = sample::load_file(&path.to_string_lossy(), SR).unwrap();
                assert_eq!(w.rate, rate);
                assert_eq!(s.channels, chans);
                assert!(
                    (s.len as i64 - 24000).abs() <= 2,
                    "{rate} {bits}: {}",
                    s.len
                );
                let l: Vec<f32> = (0..s.len).map(|i| s.frame(i).0).collect();
                let f = peak_hz(&l[..16384], SR);
                assert!((f - 440.0).abs() < 1.5, "{rate} {bits} {float}: {f}");
                let lvl = rms(&l[2000..20000]) * 2f32.sqrt();
                assert!((lvl - 0.5).abs() < 0.01, "{lvl}");
                if chans == 2 {
                    let r: Vec<f32> = (0..s.len).map(|i| s.frame(i).1).collect();
                    let f = peak_hz(&r[..16384], SR);
                    assert!((f - 660.0).abs() < 1.5, "{f}");
                }
                // Normalize brings the peak to -1 dBFS.
                assert!((s.norm * 0.5 - 0.891).abs() < 0.01, "{}", s.norm);
            }
        }
    }
    assert!(sample::load_file(&dir.join("missing.wav").to_string_lossy(), SR).is_err());
    std::fs::write(dir.join("bad.wav"), b"RIFF....WAVEjunk").unwrap();
    assert!(sample::load_file(&dir.join("bad.wav").to_string_lossy(), SR).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_loader_thread_loads_and_swaps_samples() {
    let _s = serial();
    let dir = std::env::temp_dir().join(format!("nirusample-load-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tone.wav");
    std::fs::write(
        &path,
        wav::write(44100, 16, false, &[sine(220.0, 1.0, 44100.0, 0.5)]),
    )
    .unwrap();
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let mut p = NiruSample::new(SR, 512, shared.clone());
    let v = defaults();
    shared.set_string(0, &path.to_string_lossy());
    let ctx = |notes: &'static [Note]| Context {
        transport: Transport::default(),
        shared: &shared,
        sample_rate: SR,
        notes,
        block_offset: 0,
        sidechain: None,
    };
    let mut l = vec![0.0; 512];
    let mut r = vec![0.0; 512];
    for _ in 0..2000 {
        p.process(&v, &ctx(&[]), &mut l, &mut r);
        if p.has_sample() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(p.has_sample());
    assert_eq!(shared.scope[sample::S_STATE].get(), 2.0);
    static NOTE: [Note; 1] = [Note {
        offset: 0,
        kind: NoteKind::On {
            key: 60,
            velocity: 1.0,
        },
        channel: 0,
    }];
    l.fill(0.0);
    r.fill(0.0);
    p.process(&v, &ctx(&NOTE), &mut l, &mut r);
    let mut peak = 0.0f32;
    for _ in 0..20 {
        l.fill(0.0);
        r.fill(0.0);
        p.process(&v, &ctx(&[]), &mut l, &mut r);
        peak = peak.max(l.iter().fold(0.0, |m, x| m.max(x.abs())));
    }
    assert!(peak > 0.2, "{peak}");
    // A broken file: the voices fade out, the sample goes away.
    std::fs::write(dir.join("bad.wav"), b"nonsense").unwrap();
    shared.set_string(0, &dir.join("bad.wav").to_string_lossy());
    for _ in 0..2000 {
        l.fill(0.0);
        r.fill(0.0);
        p.process(&v, &ctx(&[]), &mut l, &mut r);
        if !p.has_sample() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(!p.has_sample());
    assert_eq!(shared.scope[sample::S_STATE].get(), 3.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------ Classic

#[test]
fn classic_pitch_follows_the_key_from_the_root() {
    let _s = serial();
    let mut v = defaults();
    set(&mut v, "root", "A4");
    for (key, want) in [
        (69u8, 440.0f32),
        (81, 880.0),
        (57, 220.0),
        (64, 329.63),
        (76, 659.26),
    ] {
        let mut e = engine(sine(440.0, 3.0, SR, 0.5));
        let (l, _) = render(&mut e, &v, &[on(0, key)], 40000);
        let f = peak_hz(&l[4000..], SR);
        assert!(
            (f / want - 1.0).abs() < 0.002,
            "key {key}: {f} Hz, want {want}"
        );
    }
    // Transpose and fine tune.
    set(&mut v, "transpose", "7");
    set(&mut v, "fine", "-50");
    let mut e = engine(sine(440.0, 3.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 69)], 40000);
    let want = 440.0 * (6.5f32 / 12.0).exp2();
    let f = peak_hz(&l[4000..], SR);
    assert!((f / want - 1.0).abs() < 0.002, "{f} {want}");
    // Pitch bend: two semitones up at full bend.
    set(&mut v, "transpose", "0");
    set(&mut v, "fine", "0");
    let mut e = engine(sine(440.0, 3.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 69), (10, NoteKind::Bend(1.0))], 40000);
    let f = peak_hz(&l[4000..], SR);
    assert!((f / 493.88 - 1.0).abs() < 0.003, "{f}");
}

#[test]
fn drum_and_one_shot_triggers_play_to_the_end() {
    let _s = serial();
    let mut v = defaults();
    set(&mut v, "root", "A4");
    set(&mut v, "release", "5");
    // Keys: a note off ends the sound.
    let mut e = engine(sine(440.0, 1.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 69), off(2000, 69)], 30000);
    assert!(rms(&l[20000..24000]) < 1e-4, "keys stop at the note off");
    // 1-shot: on to the end of the sample, still at the key's pitch.
    set(&mut v, "trigger", "1-shot");
    let mut e = engine(sine(440.0, 1.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 81), off(2000, 81)], 30000);
    assert!(rms(&l[8000..12000]) > 0.05, "a one-shot plays on");
    let f = peak_hz(&l[4000..12000], SR);
    assert!((f / 880.0 - 1.0).abs() < 0.01, "{f}");
    // Drum: on to the end at the sample's own pitch on any key.
    set(&mut v, "trigger", "Drum");
    let mut e = engine(sine(440.0, 1.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 51), off(2000, 51)], 30000);
    assert!(rms(&l[8000..12000]) > 0.05, "a drum plays on");
    let f = peak_hz(&l[4000..20000], SR);
    assert!((f / 440.0 - 1.0).abs() < 0.01, "{f}");
}

/// A tap whose note-off arrives at the same instant as its note-on (a
/// host that gives live notes no offsets, a zero-length note) still
/// sounds: the off waits a few milliseconds instead of ending the voice
/// before its attack (the owner's silent kick in NIRUDAW 1.1.0).
#[test]
fn a_note_off_at_the_note_on_instant_still_sounds() {
    let _s = serial();
    let v = defaults();
    for at in [0, 100, 250, 255] {
        let mut e = engine(sine(110.0, 0.13, SR, 0.8));
        let (l, _) = render(&mut e, &v, &[on(at, 60), off(at, 60)], 12000);
        let p = l.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(p > 0.05, "tap at {at}: peak {p}");
        // And it still ends: the release follows the short gate.
        let mut e = engine(sine(110.0, 1.0, SR, 0.8));
        let (l, _) = render(&mut e, &v, &[on(at, 60), off(at, 60)], 48000);
        assert!(rms(&l[40000..48000]) < 0.01, "tap at {at} ends");
    }
}

#[test]
fn a_short_hit_in_a_granular_preset_offers_the_drum_one_shot() {
    let _s = serial();
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    shared.set_string(0, "/x/Kick.wav");
    shared.scope[crate::sample::S_STATE].set(2.0);
    shared.scope[crate::sample::S_SECONDS].set(0.14);
    let mode = niruaudio::param::find(&PARAMS, "mode").unwrap();
    shared.edit(mode, 1.0, niruaudio::shared::Gesture::Single);
    assert!(crate::display::suggests_drum(&shared));
    crate::display::apply_drum(&shared);
    assert!(!crate::display::suggests_drum(&shared));
    assert_eq!(
        shared.get(crate::params::TRIGGER) as usize,
        crate::params::T_DRUM
    );
    // A long sample is left alone.
    shared.edit(mode, 1.0, niruaudio::shared::Gesture::Single);
    shared.scope[crate::sample::S_SECONDS].set(12.0);
    assert!(!crate::display::suggests_drum(&shared));
}

#[test]
fn a_sample_at_another_rate_keeps_its_pitch() {
    let _s = serial();
    let dir = std::env::temp_dir().join(format!("nirusample-rate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.wav");
    std::fs::write(
        &path,
        wav::write(44100, 24, false, &[sine(440.0, 2.0, 44100.0, 0.5)]),
    )
    .unwrap();
    let (_, s) = sample::load_file(&path.to_string_lossy(), SR).unwrap();
    let mut e = Engine::new(SR);
    e.swap_sample(Some(Box::new(s)));
    let mut v = defaults();
    set(&mut v, "root", "A4");
    let (l, _) = render(&mut e, &v, &[on(0, 69)], 40000);
    let f = peak_hz(&l[4000..], SR);
    assert!((f - 440.0).abs() < 1.0, "{f}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The largest step between neighbouring samples.
fn max_step(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn loops_are_seamless_with_a_crossfade() {
    let _s = serial();
    // A tone whose loop points fall on very different values.
    let mut data = sine(201.3, 2.0, SR, 0.6);
    for (i, x) in data.iter_mut().enumerate() {
        *x *= 0.6 + 0.4 * (i as f32 / 96000.0);
    }
    let (l0, l1) = (28800usize, 52800usize); // 30 % and 55 %
    let jump = (data[l0] - data[l1]).abs();
    assert!(jump > 0.3, "the test needs a mismatched seam ({jump})");
    let tone_step = max_step(&data) * 0.6;
    let mut v = defaults();
    set(&mut v, "loop", "On");
    set(&mut v, "loop_start", "30");
    set(&mut v, "loop_end", "55");
    set(&mut v, "attack", "0");
    for rev in ["Off", "On"] {
        set(&mut v, "reverse", rev);
        set(&mut v, "xfade", "20");
        let mut e = engine(data.clone());
        let (l, _) = render(&mut e, &v, &[on(0, 60)], 5 * 48000);
        // Past the attack, through several loop passes.
        let smooth = max_step(&l[2000..]);
        assert!(
            smooth < tone_step * 1.6,
            "{rev}: step {smooth} vs {tone_step}"
        );
        assert!(rms(&l[4 * 48000..]) > 0.1, "{rev}: the loop keeps sounding");
        set(&mut v, "xfade", "0");
        let mut e = engine(data.clone());
        let (l, _) = render(&mut e, &v, &[on(0, 60)], 5 * 48000);
        let hard = max_step(&l[2000..]);
        assert!(
            hard > smooth * 2.0,
            "{rev}: without a crossfade the seam clicks ({hard})"
        );
    }
}

#[test]
fn reverse_plays_backwards_and_one_shots_end() {
    let _s = serial();
    let ramp: Vec<f32> = (0..48000).map(|i| 0.9 * i as f32 / 48000.0).collect();
    let mut v = defaults();
    set(&mut v, "attack", "0");
    for rev in [false, true] {
        set(&mut v, "reverse", if rev { "On" } else { "Off" });
        let mut e = engine(ramp.clone());
        let (l, _) = render(&mut e, &v, &[on(0, 60)], 60000);
        let early = rms(&l[4000..8000]);
        let late = rms(&l[36000..40000]);
        if rev {
            assert!(early > late * 2.0, "{early} {late}");
        } else {
            assert!(late > early * 2.0, "{early} {late}");
        }
        // The one-shot ends at the end of the sample and the voice is freed.
        assert!(l[50000..].iter().all(|x| x.abs() < 1e-6));
        assert_eq!(e.busy_voices(), 0);
    }
}

// ------------------------------------------------------------ Slice

#[test]
fn equal_slices_map_to_keys_from_c1() {
    let _s = serial();
    // Each eighth of the sample holds a different level.
    let data: Vec<f32> = (0..80000).map(|i| 0.1 + 0.1 * (i / 10000) as f32).collect();
    let mut v = defaults();
    set(&mut v, "mode", "Slice");
    set(&mut v, "slices", "8");
    set(&mut v, "attack", "0");
    for k in 0..8u8 {
        let mut e = engine(data.clone());
        let (l, _) = render(&mut e, &v, &[on(0, SLICE_KEY + k)], 12000);
        let want = (0.1 + 0.1 * k as f32) * VOICE_GAIN_TEST;
        let got = l[2000..8000].iter().sum::<f32>() / 6000.0;
        // Normalize scales by 0.891 / 0.8.
        let norm = 0.891 / 0.8;
        assert!((got / (want * norm) - 1.0).abs() < 0.02, "slice {k}: {got}");
        // A slice is 10000 samples long and then stops.
        assert!(l[10100..].iter().all(|x| x.abs() < 1e-6), "slice {k} ends");
        assert_eq!(e.nslices, 8);
    }
    for key in [SLICE_KEY - 1, SLICE_KEY + 8] {
        let mut e = engine(data.clone());
        let (l, _) = render(&mut e, &v, &[on(0, key)], 4000);
        assert!(l.iter().all(|x| *x == 0.0), "key {key} has no slice");
    }
}

/// The level of one voice (engine::VOICE_GAIN) at full velocity.
const VOICE_GAIN_TEST: f32 = 0.6;

/// Hits (noise bursts with a fast decay) at `at` seconds over a quiet floor.
fn hits(at: &[f32], secs: f32, floor: f32) -> Vec<f32> {
    let mut n = niruaudio::dsp::Noise::new(5);
    let mut x: Vec<f32> = (0..(secs * SR) as usize)
        .map(|_| floor * n.next())
        .collect();
    for (k, &t) in at.iter().enumerate() {
        let a = (t * SR) as usize;
        let level = 0.3 + 0.6 * ((k * 7) % 5) as f32 / 4.0;
        for i in a..(a + 12000).min(x.len()) {
            let d = (i - a) as f32 / SR;
            x[i] += level * n.next() * (-d / 0.04).exp();
        }
    }
    x
}

#[test]
fn transients_are_found_and_sliced() {
    let _s = serial();
    let at = [0.0f32, 0.31, 0.52, 0.9, 1.07, 1.6, 1.75, 2.2, 2.9, 3.3];
    let x = hits(&at, 3.8, 0.001);
    let mut v = defaults();
    set(&mut v, "mode", "Slice");
    set(&mut v, "slice_mode", "Transient");
    set(&mut v, "slices", "64");
    set(&mut v, "sensitivity", "50");
    let mut e = engine(x.clone());
    render(&mut e, &v, &[], 256);
    assert_eq!(e.nslices, at.len(), "{:?}", &e.bounds[..e.nslices + 1]);
    for (k, &t) in at.iter().enumerate().skip(1) {
        let got = e.bounds[k] / SR as f64;
        assert!(
            (got - t as f64).abs() < 0.003 && got <= t as f64 + 0.0005,
            "hit {k}: {got} s, want {t} s"
        );
    }
    // Fewer slices allowed: the first ones are kept.
    set(&mut v, "slices", "4");
    render(&mut e, &v, &[], 256);
    assert_eq!(e.nslices, 4);
    // On a drone, soft hits need more sensitivity.
    let drone = sine(70.0, 3.8, SR, 0.15);
    let mixed: Vec<f32> = x.iter().zip(&drone).map(|(a, b)| a * 0.4 + b).collect();
    set(&mut v, "slices", "64");
    let mut counts = Vec::new();
    for sens in ["10", "50", "90"] {
        set(&mut v, "sensitivity", sens);
        let mut e = engine(mixed.clone());
        render(&mut e, &v, &[], 256);
        counts.push(e.nslices);
    }
    assert!(
        counts[0] <= counts[1] && counts[1] <= counts[2],
        "{counts:?}"
    );
    assert!(counts[2] >= at.len() - 1, "{counts:?}");
    // Each key starts its hit.
    set(&mut v, "sensitivity", "50");
    set(&mut v, "attack", "0");
    let mut e = engine(x);
    render(&mut e, &v, &[], 256);
    for k in [2usize, 5] {
        let (l, _) = render(&mut e, &v, &[on(0, SLICE_KEY + k as u8)], 4000);
        let first = l.iter().position(|s| s.abs() > 0.05).unwrap();
        assert!(first < 100, "slice {k} starts with its hit ({first})");
        render(&mut e, &v, &[off(0, SLICE_KEY + k as u8)], 48000);
    }
}

// ------------------------------------------------------------ Granular

fn granular(v: &mut [f32]) {
    set(v, "mode", "Granular");
    set(v, "root", "A4");
    set(v, "spray", "0");
    set(v, "grain_size", "80");
    set(v, "density", "50");
    set(v, "scatter", "0");
    set(v, "attack", "0");
}

#[test]
fn granular_stretch_keeps_the_pitch() {
    let _s = serial();
    let mut v = defaults();
    granular(&mut v);
    set(&mut v, "stretch", "8");
    set(&mut v, "grain_size", "200");
    for (key, want) in [(69u8, 440.0f32), (81, 880.0), (62, 293.66)] {
        let mut e = engine(sine(440.0, 3.0, SR, 0.5));
        let (l, _) = render(&mut e, &v, &[on(0, key)], 48000 + 32768);
        let f = centre_hz(&l[48000..], SR, want);
        assert!((f / want - 1.0).abs() < 0.003, "key {key}: {f}");
        let p = peak_hz(&l[48000..], SR);
        assert!((p / want - 1.0).abs() < 0.02, "key {key}: peak {p}");
        // One second in, the playhead has moved 1/8 s.
        let head = e.first_head().unwrap();
        let want_head = (48000.0 + 32768.0) / 8.0;
        assert!((head - want_head).abs() < 200.0, "{head} {want_head}");
        assert!(rms(&l[48000..]) > 0.05);
    }
    // A long sound stays continuous: no gaps between grains.
    let mut e = engine(sine(440.0, 3.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 69)], 4 * 48000);
    let mut lowest = f32::MAX;
    for w in l[4800..].chunks(2400) {
        lowest = lowest.min(rms(w));
    }
    assert!(lowest > 0.05, "{lowest}");
}

#[test]
fn freeze_holds_the_moment() {
    let _s = serial();
    // A rising sweep: 200 Hz to 3.2 kHz over four seconds.
    let n = 4 * 48000;
    let mut ph = 0.0f64;
    let chirp: Vec<f32> = (0..n)
        .map(|i| {
            let f = 200.0 * 16f64.powf(i as f64 / n as f64);
            ph += f / SR as f64;
            (0.5 * (std::f64::consts::TAU * ph).sin()) as f32
        })
        .collect();
    let mut v = defaults();
    granular(&mut v);
    set(&mut v, "position", "25");
    set(&mut v, "freeze", "On");
    let mut e = engine(chirp.clone());
    let (l, _) = render(&mut e, &v, &[on(0, 69)], 3 * 48000);
    // The sweep at 25 %, read by 80 ms grains: about 411 Hz at their centre.
    let want = 400.0 * 16f32.powf(0.04 / 4.0);
    let a = centre_hz(&l[24000..24000 + 32768], SR, want);
    let b = centre_hz(&l[100000..100000 + 32768], SR, want);
    assert!((a / want - 1.0).abs() < 0.01, "{a}");
    assert!((a / b - 1.0).abs() < 0.005, "{a} {b}");
    // Not frozen: the sweep moves on.
    set(&mut v, "freeze", "Off");
    set(&mut v, "stretch", "1");
    let mut e = engine(chirp);
    let (l, _) = render(&mut e, &v, &[on(0, 69)], 3 * 48000);
    let a = peak_hz(&l[24000..24000 + 32768], SR);
    let b = peak_hz(&l[100000..100000 + 32768], SR);
    assert!(b > a * 1.5, "{a} {b}");
}

// ------------------------------------------------------------ voices

#[test]
fn envelopes_shape_the_level() {
    let _s = serial();
    let mut v = defaults();
    set(&mut v, "loop", "On");
    set(&mut v, "attack", "200");
    set(&mut v, "release", "300");
    let mut e = engine(sine(220.0, 2.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 60), off(48000, 60)], 3 * 48000);
    let start = rms(&l[0..2400]);
    let full = rms(&l[14400..19200]);
    assert!(db(full) - db(start) > 10.0, "{start} {full}");
    let after = rms(&l[48000 + 4800 * 3..48000 + 4800 * 4]);
    assert!(db(full) - db(after) > 12.0, "{full} {after}");
    assert!(l[2 * 48000..].iter().all(|x| x.abs() < 1e-4));
    assert_eq!(e.busy_voices(), 0);
    // Velocity sensitivity.
    set(&mut v, "attack", "0");
    set(&mut v, "velocity", "100");
    let mut e = engine(sine(220.0, 2.0, SR, 0.5));
    let soft = [(
        0,
        NoteKind::On {
            key: 60,
            velocity: 0.5,
        },
    )];
    let (l, _) = render(&mut e, &v, &soft, 9600);
    let quiet = rms(&l[2400..]);
    let mut e = engine(sine(220.0, 2.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 60)], 9600);
    let loud = rms(&l[2400..]);
    assert!((quiet / loud - 0.25).abs() < 0.02, "{quiet} {loud}");
}

#[test]
fn voices_are_limited_and_mono_glides() {
    let _s = serial();
    let mut v = defaults();
    set(&mut v, "loop", "On");
    for (count, n) in [("8", 8usize), ("12", 12), ("16", 16)] {
        set(&mut v, "voices", count);
        let mut e = engine(sine(220.0, 1.0, SR, 0.5));
        let ev: Vec<_> = (0..24).map(|k| on(k * 100, 36 + k as u8)).collect();
        let (l, _) = render(&mut e, &v, &ev, 9600);
        assert_eq!(e.active_voices(), n, "{count}");
        assert!(l.iter().all(|x| x.is_finite()));
    }
    // Mono: one voice; Legato glides to the new key.
    set(&mut v, "voice_mode", "Legato");
    set(&mut v, "root", "A4");
    set(&mut v, "glide", "500");
    let mut e = engine(sine(440.0, 2.0, SR, 0.5));
    let (l, _) = render(&mut e, &v, &[on(0, 69), on(24000, 81)], 24000 + 48000);
    assert_eq!(e.active_voices(), 1);
    let mid = peak_hz(&l[24000 + 9000..24000 + 9000 + 4096], SR);
    let end = peak_hz(&l[24000 + 30000..24000 + 30000 + 16384], SR);
    assert!(mid > 500.0 && mid < 820.0, "{mid}");
    assert!((end - 880.0).abs() < 3.0, "{end}");
    // Back to the held key on release.
    let (l, _) = render(&mut e, &v, &[off(0, 81)], 72000);
    let back = peak_hz(&l[40000..40000 + 16384], SR);
    assert!((back - 440.0).abs() < 2.0, "{back}");
    assert_eq!(e.active_voices(), 1);
    set(&mut v, "voice_mode", "Mono");
    let ev = [on(0, 60), on(1000, 62), on(2000, 64)];
    let mut e = engine(sine(440.0, 2.0, SR, 0.5));
    render(&mut e, &v, &ev, 9600);
    assert_eq!(e.active_voices(), 1);
}

#[test]
fn no_note_gets_stuck() {
    let _s = serial();
    let mut rng = 12345u32;
    let mut rand = |m: u32| {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng % m
    };
    for mode in ["Classic", "Granular", "Slice"] {
        for vm in ["Poly", "Mono", "Legato"] {
            let mut v = defaults();
            set(&mut v, "mode", mode);
            set(&mut v, "voice_mode", vm);
            set(&mut v, "loop", "On");
            set(&mut v, "release", "100");
            let mut e = engine(sine(300.0, 1.0, SR, 0.5));
            let mut ev = Vec::new();
            let mut down = Vec::new();
            for k in 0..400 {
                let t = k * 97;
                let key = 24 + rand(48) as u8;
                match rand(5) {
                    0 | 1 => {
                        ev.push(on(t, key));
                        down.push(key);
                    }
                    2 | 3 if !down.is_empty() => {
                        let i = rand(down.len() as u32) as usize;
                        ev.push(off(t, down.swap_remove(i)));
                    }
                    _ => ev.push((t, NoteKind::Cc(64, if rand(2) == 0 { 1.0 } else { 0.0 }))),
                }
            }
            let end = 400 * 97;
            for key in down.drain(..) {
                ev.push(off(end, key));
            }
            ev.push((end + 1, NoteKind::Cc(64, 0.0)));
            let (l, _) = render(&mut e, &v, &ev, end + 48000);
            assert_eq!(e.busy_voices(), 0, "{mode} {vm}");
            assert!(
                l[end + 30000..].iter().all(|x| x.abs() < 1e-5),
                "{mode} {vm}"
            );
            // All notes off and choke stop everything at once.
            let ev = [
                on(0, 40),
                on(0, 45),
                (100, NoteKind::Choke { key: 40 }),
                (200, NoteKind::AllOff { sound: true }),
            ];
            render(&mut e, &v, &ev, 1000);
            assert_eq!(e.busy_voices(), 0, "{mode} {vm} all off");
        }
    }
}

// ------------------------------------------------------------ the plugin

fn plugin_with(sr: f32, data: Vec<f32>) -> (NiruSample, std::sync::Arc<niruaudio::shared::Shared>) {
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let mut p = NiruSample::new(sr, 512, shared.clone());
    p.engine
        .swap_sample(Some(Box::new(Sample::new(&[data], sr))));
    (p, shared)
}

fn run(
    p: &mut NiruSample,
    shared: &niruaudio::shared::Shared,
    v: &[f32],
    sr: f32,
    events: &[(usize, NoteKind)],
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut at = 0;
    while at < n {
        let len = 512.min(n - at);
        let notes: Vec<Note> = events
            .iter()
            .filter(|(t, _)| *t >= at && *t < at + len)
            .map(|(t, k)| Note {
                offset: (t - at) as u32,
                kind: *k,
                channel: 0,
            })
            .collect();
        let ctx = Context {
            transport: Transport::default(),
            shared,
            sample_rate: sr,
            notes: &notes,
            block_offset: 0,
            sidechain: None,
        };
        p.process(v, &ctx, &mut l[at..at + len], &mut r[at..at + len]);
        at += len;
    }
    (l, r)
}

#[test]
fn silence_without_notes_and_without_a_sample() {
    let _s = serial();
    let v = defaults();
    let (mut p, shared) = plugin_with(SR, sine(220.0, 1.0, SR, 0.5));
    let (l, r) = run(&mut p, &shared, &v, SR, &[], 48000);
    assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let mut p = NiruSample::new(SR, 512, shared.clone());
    let (l, _) = run(&mut p, &shared, &v, SR, &[on(0, 60)], 9600);
    assert!(l.iter().all(|x| *x == 0.0));
}

#[test]
fn stable_at_every_rate_with_extreme_settings() {
    let _s = serial();
    for sr in [44100.0f32, 48000.0, 96000.0, 192000.0] {
        for extreme in 0..3 {
            let mut v = defaults();
            for (i, p) in PARAMS.iter().enumerate() {
                v[i] = match extreme {
                    0 => p.min,
                    1 => p.max,
                    _ => {
                        if i % 2 == 0 {
                            p.max
                        } else {
                            p.min
                        }
                    }
                };
            }
            for mode in ["Classic", "Granular", "Slice"] {
                set(&mut v, "mode", mode);
                let mut n = niruaudio::dsp::Noise::new(3);
                let data: Vec<f32> = (0..(sr * 0.7) as usize).map(|_| n.next()).collect();
                let (mut p, shared) = plugin_with(sr, data);
                let ev: Vec<_> = (0..20u8)
                    .map(|k| on(k as usize * 1000, 24 + k * 3))
                    .chain([(9000, NoteKind::Bend(1.0)), (20000, NoteKind::Bend(-1.0))])
                    .collect();
                let (l, r) = run(&mut p, &shared, &v, sr, &ev, (sr * 1.5) as usize);
                for x in l.iter().chain(&r) {
                    assert!(
                        x.is_finite() && x.abs() <= 1.0,
                        "{sr} {extreme} {mode}: {x}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_display_markers_can_be_dragged() {
    let _s = serial();
    use niruaudio::gui::editor::MouseEvent;
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    shared.scope[sample::S_STATE].set(2.0);
    let rect = crate::WAVE_RECT;
    let wa_x = 8.0;
    let wa_w = rect.w - 16.0;
    let at = |pct: f32| wa_x + pct * 0.01 * wa_w;
    let down = MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    // Grab the end marker at 100 % and pull it to 60 %.
    assert!(crate::display::mouse(
        0,
        down,
        at(100.0) - 3.0,
        50.0,
        rect,
        &shared
    ));
    assert!(crate::display::mouse(
        0,
        MouseEvent::Drag,
        at(60.0),
        50.0,
        rect,
        &shared
    ));
    assert!(crate::display::mouse(
        0,
        MouseEvent::Up,
        at(60.0),
        50.0,
        rect,
        &shared
    ));
    assert!((shared.get(END) - 60.0).abs() < 0.2, "{}", shared.get(END));
    // The start cannot pass the end.
    assert!(crate::display::mouse(0, down, at(0.0), 50.0, rect, &shared));
    crate::display::mouse(0, MouseEvent::Drag, at(90.0), 50.0, rect, &shared);
    crate::display::mouse(0, MouseEvent::Up, at(90.0), 50.0, rect, &shared);
    assert!(shared.get(START) < shared.get(END));
    // Granular: a click away from the markers moves the position.
    shared.set(MODE, M_GRANULAR as f32);
    shared.set(START, 0.0);
    assert!(crate::display::mouse(
        0,
        down,
        at(30.0),
        50.0,
        rect,
        &shared
    ));
    crate::display::mouse(0, MouseEvent::Up, at(30.0), 50.0, rect, &shared);
    assert!((shared.get(POSITION) - 30.0).abs() < 0.2);
    // Loop markers only in Classic with the loop on.
    shared.set(MODE, M_CLASSIC as f32);
    assert!(!crate::display::mouse(
        0,
        down,
        at(45.0),
        50.0,
        rect,
        &shared
    ));
    let mut edits = Vec::new();
    shared.take_edits(&mut edits, true);
    assert!(edits.len() >= 6);
}

// ------------------------------------------------------------ presets, editor

#[test]
fn presets_are_complete_and_unique() {
    let _s = serial();
    let mut names = Vec::new();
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
    }
    assert_eq!(FACTORY.len(), 22);
}

/// A test recording: struck metal over a low drone (like the snap demo).
fn demo_recording(sr: f32) -> Vec<f32> {
    let n = (sr * 6.0) as usize;
    let mut noise = niruaudio::dsp::Noise::new(9);
    let mut lp = 0.0f32;
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            lp += 0.02 * (noise.next() - lp);
            0.2 * (std::f32::consts::TAU * 55.0 * t).sin() + 0.8 * lp
        })
        .collect();
    for (k, h) in [0.1f32, 0.8, 1.5, 2.3, 3.0, 3.6, 4.4, 5.1]
        .iter()
        .enumerate()
    {
        let a = (h * sr) as usize;
        let base = 150.0 + 110.0 * k as f32;
        let end = (a + (sr * 0.9) as usize).min(n);
        for (i, xi) in x.iter_mut().enumerate().take(end).skip(a) {
            let t = (i - a) as f32 / sr;
            let env = (-t / 0.2).exp();
            *xi += 0.5
                * env
                * [1.0f32, 2.76, 5.4]
                    .iter()
                    .map(|r| (std::f32::consts::TAU * base * r * t).sin())
                    .sum::<f32>();
        }
    }
    x
}

#[test]
fn presets_play_at_a_sensible_level() {
    let _s = serial();
    let mut bad = Vec::new();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let v = p.values.clone();
        let (mut pl, shared) = plugin_with(SR, demo_recording(SR));
        let keys: Vec<u8> = if v[MODE] as usize == M_SLICE {
            vec![SLICE_KEY, SLICE_KEY + 2, SLICE_KEY + 4]
        } else {
            vec![48, 55, 60]
        };
        let mut ev: Vec<_> = keys
            .iter()
            .enumerate()
            .map(|(k, &key)| on(k * 4800, key))
            .collect();
        ev.extend(keys.iter().map(|&k| off(4 * 48000, k)));
        let (l, r) = run(&mut pl, &shared, &v, SR, &ev, 5 * 48000);
        let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
        // The loudest half second.
        let level = db(mono[..4 * 48000].chunks(24000).map(rms).fold(0.0, f32::max));
        let peak = db(mono.iter().fold(0.0, |m, x| m.max(x.abs())));
        eprintln!("{:18} level {level:6.1} dB  peak {peak:6.1} dB", p.name);
        bad.extend(
            (!(level > -24.0 && level < -8.0 && peak < -0.2))
                .then(|| format!("{} {level} {peak}", p.name)),
        );
    }
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let _s = serial();
    let spec = editor_spec();
    // 0.9: 34 px taller for the page tabs.
    assert!(spec.width <= 980.0 && spec.height <= 594.0);
    assert_eq!(spec.widget_page.len(), spec.widgets.len());
    // The tabs lie above everything on the PLAY page (PLAY/STOP and LOOP
    // sit beside them, 0.10).
    let tabs = spec.page_tabs;
    assert!(crate::ui::TRANSPORT_R.x > tabs.right());
    assert!(crate::ui::TRANSPORT_R.bottom() < crate::WAVE_RECT.y - 20.0);
    let top = spec
        .widgets
        .iter()
        .filter_map(|w| match w {
            Widget::File { rect, .. } | Widget::Switch { rect, .. } => Some(rect.y - 15.0),
            Widget::Display { rect, .. } if rect.x < tabs.right() => Some(rect.y),
            _ => None,
        })
        .fold(f32::MAX, f32::min);
    assert!(spec.page_tabs.bottom() <= top, "tabs overlap");
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<(f32, f32, f32, f32, String)> = Vec::new();
    // Each page is checked for overlaps on its own (PLAY here; the other
    // pages are one display each).
    for (w, _) in spec
        .widgets
        .iter()
        .zip(&spec.widget_page)
        .filter(|(_, p)| **p == 0)
    {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                let r = size * 0.5;
                // The knob, its label above and its value below.
                boxes.push((
                    x - 26.0,
                    y - r - 17.0,
                    x + 26.0,
                    y + r + 16.0,
                    PARAMS[*param].key.into(),
                ));
                assert!(x - 26.0 >= 0.0 && x + 26.0 <= WIDTH_PX && y + r + 16.0 <= HEIGHT_PX);
            }
            Widget::Switch { param, rect, .. } => {
                used[*param] = true;
                boxes.push((
                    rect.x,
                    rect.y - 16.0,
                    rect.right(),
                    rect.bottom(),
                    PARAMS[*param].key.into(),
                ));
                assert!(rect.right() <= WIDTH_PX && rect.bottom() <= HEIGHT_PX);
            }
            Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                boxes.push((
                    rect.x,
                    rect.y,
                    rect.right(),
                    rect.bottom(),
                    PARAMS[*param].key.into(),
                ));
                assert!(rect.right() <= WIDTH_PX && rect.bottom() <= HEIGHT_PX);
            }
            Widget::Display { rect, .. } => {
                boxes.push((
                    rect.x,
                    rect.y,
                    rect.right(),
                    rect.bottom(),
                    "display".into(),
                ));
            }
            Widget::File { rect, .. } => {
                boxes.push((
                    rect.x,
                    rect.y - 15.0,
                    rect.right(),
                    rect.bottom(),
                    "file".into(),
                ));
            }
            _ => {}
        }
    }
    let missing: Vec<&str> = used
        .iter()
        .enumerate()
        // MULTI's articulation, wheel and sustain, and the drum pieces'
        // layer crossfade, curve, round robin and CC4, are set on the
        // PACKS page (its display draws them with the pack's own names).
        .filter(|(i, u)| {
            !**u && ![
                ARTICULATION,
                WHEEL_XF,
                SUSTAIN_MODE,
                LAYER_XF,
                VEL_CURVE,
                RR_MODE,
                HAT_CC4,
            ]
            .contains(i)
        })
        .map(|(i, _)| PARAMS[i].key)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    // PLAY/STOP and LOOP are on every page, so on PLAY too.
    let t = crate::ui::TRANSPORT_R;
    boxes.push((t.x, t.y, t.right(), t.bottom(), "transport".into()));
    for i in 0..boxes.len() {
        for j in i + 1..boxes.len() {
            let (a, b) = (&boxes[i], &boxes[j]);
            let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
            assert!(!overlap, "{} overlaps {}", a.4, b.4);
        }
    }
    for p in PARAMS.iter() {
        assert!(p.short.len() <= 8, "{}", p.key);
        assert!(
            !p.help.is_empty() && p.help.chars().count() < 40,
            "{}: {}",
            p.key,
            p.help
        );
    }
}

// ------------------------------------------------------------ cost

#[test]
fn cost_is_low() {
    let _s = serial();
    let mut results = Vec::new();
    for (name, mode) in [("granular", "Granular"), ("classic", "Classic")] {
        let mut v = defaults();
        set(&mut v, "mode", mode);
        set(&mut v, "loop", "On");
        // 15 grains at a time per voice (120 in all), as in Bowed Metal.
        set(&mut v, "grain_size", "250");
        set(&mut v, "density", "60");
        set(&mut v, "spray", "200");
        set(&mut v, "scatter", "0.2");
        set(&mut v, "stretch", "4");
        set(&mut v, "filter", "Ladder");
        set(&mut v, "cutoff", "3000");
        set(&mut v, "reso", "30");
        set(&mut v, "lfo_pitch", "10");
        set(&mut v, "drive", "30");
        set(&mut v, "age", "30");
        set(&mut v, "reverb", "40");
        let (mut p, shared) = plugin_with(SR, demo_recording(SR));
        let ev: Vec<_> = (0..8u8).map(|k| on(0, 36 + k * 5)).collect();
        run(&mut p, &shared, &v, SR, &ev, 9600);
        assert_eq!(p.engine.active_voices(), 8);
        // The best of three rounds, each in thread CPU time and divided
        // by how much slower the machine runs a fixed reference right then
        // (niruaudio::cost): a busy machine or CI runner slows both, a
        // slower plugin only itself.
        let secs = 3.0;
        let mut pct = f64::MAX;
        for _ in 0..3 {
            let slow = niruaudio::cost::slowdown();
            let cpu = niruaudio::cost::thread_cpu();
            run(&mut p, &shared, &v, SR, &[], (SR * secs) as usize);
            let used = niruaudio::cost::thread_cpu() - cpu;
            pct = pct.min(used / secs as f64 * 100.0 / slow);
        }
        assert_eq!(p.engine.active_voices(), 8);
        eprintln!("NIRUSAMPLE 8 voices {name}: {pct:.2} % of a core at 48 kHz");
        results.push(pct);
    }
    if !cfg!(debug_assertions) {
        // About 7 % (granular) and 3 % (classic) on a laptop i7-1165G7;
        // some room for a busy machine.
        assert!(results[0] < 8.5, "{}", results[0]);
        assert!(results[1] < 4.0, "{}", results[1]);
    }
}

// ------------------------------------------------------------ aliasing

/// A band-limited sawtooth at `f0` (every harmonic below Nyquist).
fn saw(f0: f32, secs: f32, rate: f32) -> Vec<f32> {
    let n = (secs * rate) as usize;
    let top = ((0.5 * rate / f0) as usize).max(1);
    let mut x = vec![0.0f32; n];
    for h in 1..=top {
        let w = std::f64::consts::TAU * (f0 as f64 * h as f64) / rate as f64;
        let a = 0.3 / h as f32;
        for (i, v) in x.iter_mut().enumerate() {
            *v += a * (w * i as f64).sin() as f32;
        }
    }
    x
}

/// Of a sawtooth played at `f`: the energy away from its harmonics
/// (aliasing) relative to all of it, and the energy of the harmonics
/// above 8 kHz relative to an ideal sawtooth's (the top kept), in dB.
fn alias_and_top(x: &[f32], f: f32, sr: f32) -> (f32, f32) {
    let n = 1usize << 15;
    let w = hann(n);
    let mut buf: Vec<Complex> = (0..n).map(|i| Complex::new(x[i] * w[i], 0.0)).collect();
    Fft::new(n).forward(&mut buf);
    let bin = sr / n as f32;
    let (mut alias, mut all, mut top) = (0.0f64, 0.0f64, 0.0f64);
    let mut fund = 0.0f64;
    for (k, c) in buf.iter().enumerate().take(n / 2).skip(4) {
        let p = c.norm_sqr() as f64;
        let fk = k as f32 * bin;
        let h = (fk / f).round().max(1.0);
        let near = (fk - h * f).abs() < 8.0 * bin;
        all += p;
        if !near {
            alias += p;
        } else if h == 1.0 {
            fund += p;
        } else if fk > 8000.0 {
            top += p;
        }
    }
    // An ideal sawtooth's harmonics above 8 kHz relative to its first.
    let ideal: f64 = (1..)
        .map(|h| h as f64)
        .take_while(|h| h * (f as f64) < 0.5 * sr as f64 - 200.0)
        .filter(|h| h * f as f64 > 8000.0)
        .map(|h| 1.0 / (h * h))
        .sum();
    (
        (10.0 * (alias / all.max(1e-30)).log10()) as f32,
        (10.0 * (top / fund.max(1e-30) / ideal.max(1e-30)).log10()) as f32,
    )
}

#[test]
fn classic_is_band_limited_far_above_the_root() {
    let _s = serial();
    // Not a divisor of the rate, so aliases fall between the harmonics.
    let f0 = 201.3;
    // Long enough to play 2^15 samples eight times faster without a wrap.
    let data = saw(f0, 5.6, SR);
    let s = Sample::new(std::slice::from_ref(&data), SR);
    let n = 1usize << 15;
    let wrap = s.len as f64 - 8.0;
    let mut rows = Vec::new();
    for semis in [5u8, 7, 9, 12, 14, 16, 17, 19, 21, 24, 28, 31, 36] {
        let inc = (semis as f64 / 12.0).exp2();
        let f = f0 * inc as f32;
        let at = |i: usize| (2000.0 + i as f64 * inc) % wrap;
        // Before: plain cubic reads of the sample at every pitch.
        let old: Vec<f32> = (0..n).map(|i| s.read(at(i)).0).collect();
        let lod = s.lod(inc);
        let new: Vec<f32> = (0..n).map(|i| s.read_bl(at(i), &lod).0).collect();
        let (a_old, t_old) = alias_and_top(&old, f, SR);
        let (a_new, t_new) = alias_and_top(&new, f, SR);
        rows.push((semis, a_old, a_new, t_new));
        eprintln!(
            "+{semis:2}: alias {a_old:6.1} -> {a_new:6.1} dB, top {t_old:5.1} -> {t_new:5.1} dB"
        );
    }
    for &(semis, a_old, a_new, t_new) in &rows {
        if semis <= 5 {
            // Near the root nothing changes.
            assert!((a_new - a_old).abs() < 0.1, "+{semis}: {a_old} {a_new}");
        } else if semis % 12 == 0 {
            // Whole octaves read a copy at its own rate: alias free.
            assert!(a_new < -55.0, "+{semis}: {a_old} -> {a_new}");
        } else if semis > 12 {
            assert!(a_new < a_old - 6.0, "+{semis}: {a_old} -> {a_new}");
            assert!(a_new < -27.0, "+{semis}: {a_new}");
        } else {
            assert!(a_new <= a_old + 0.1, "+{semis}: {a_old} -> {a_new}");
        }
        // The highs that belong to the sound stay (within 3 dB).
        assert!(t_new > -3.0, "+{semis}: top {t_new}");
    }
    // Building the copies is quick on the loader thread (a minute of
    // stereo) and costs less memory than the sample itself.
    let long = vec![0.1f32; (60.0 * SR) as usize];
    let t = std::time::Instant::now();
    let big = Sample::new(&[long.clone(), long], SR);
    let took = t.elapsed().as_secs_f64();
    let extra: usize = big.mips.iter().map(|m| m.data.len()).sum();
    eprintln!(
        "copies of 60 s stereo: {took:.2} s, {:.2} x the sample",
        extra as f64 / big.data.len() as f64
    );
    assert!(extra < big.data.len());
    assert!(took < 6.0, "{took}");
    // The engine plays these copies: two octaves up, the same pitch and
    // no more aliasing than the reads above.
    let mut e = engine(data);
    let (l, _) = render(&mut e, &defaults(), &[on(0, 84)], 12000);
    let f = peak_hz(&l[2000..10192], SR);
    assert!((f / (4.0 * f0) - 1.0).abs() < 0.01, "{f}");
}

#[test]
fn an_offline_render_waits_for_the_sample() {
    let _s = serial();
    let dir = std::env::temp_dir().join(format!("nirusample-offline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tone.wav");
    std::fs::write(
        &path,
        wav::write(44100, 16, false, &[sine(220.0, 1.0, 44100.0, 0.5)]),
    )
    .unwrap();
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let mut p = NiruSample::new(SR, 512, shared.clone());
    shared.set_string(0, &path.to_string_lossy());
    let ctx = Context {
        transport: Transport {
            offline: true,
            ..Transport::default()
        },
        shared: &shared,
        sample_rate: SR,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    let mut l = vec![0.0; 512];
    let mut r = vec![0.0; 512];
    // The first offline block already has the sample: no sleeping here.
    p.process(&defaults(), &ctx, &mut l, &mut r);
    assert!(p.has_sample());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 1.6.3: offline renders from fresh instances are the same every time,
/// however the loader's timing falls (the sample is taken in the first
/// block even while the loader holds its mailbox).
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let _s = serial();
    let dir = std::env::temp_dir().join(format!("nirusample-offrep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tone.wav");
    std::fs::write(
        &path,
        wav::write(44100, 16, false, &[sine(220.0, 1.0, 44100.0, 0.5)]),
    )
    .unwrap();
    let take = |pause_ms: u64| {
        let shared = niruaudio::plugin::new_shared::<NiruSample>();
        let mut p = NiruSample::new(SR, 512, shared.clone());
        std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        shared.set_string(0, &path.to_string_lossy());
        let (at, kind) = on(0, 60);
        let note = Note {
            offset: at as u32,
            kind,
            channel: 0,
        };
        let mut out = Vec::new();
        for k in 0..40 {
            let notes: &[Note] = if k == 0 {
                std::slice::from_ref(&note)
            } else {
                &[]
            };
            let ctx = Context {
                transport: Transport {
                    offline: true,
                    ..Transport::default()
                },
                shared: &shared,
                sample_rate: SR,
                notes,
                block_offset: 0,
                sidechain: None,
            };
            let mut l = vec![0.0; 256];
            let mut r = vec![0.0; 256];
            p.process(&shared.snapshot(), &ctx, &mut l, &mut r);
            out.extend(l);
            out.extend(r);
        }
        out
    };
    let a = take(0);
    assert!(a.iter().any(|x| x.abs() > 1e-3), "it plays");
    for pause in [0, 3, 40] {
        let b = take(pause);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------ 1.7.0 timing

#[test]
fn trim_finds_where_the_sound_starts_with_a_little_pre_roll() {
    let _s = serial();
    // 10 ms of near silence (-50 dB), then the hit.
    let mut x = vec![0.003f32; 480];
    x.extend((0..4800).map(|i| 0.9 * (-(i as f32) / 800.0).exp()));
    let s = Sample::new(&[x.clone()], SR);
    let t = sample::trim_point(&s, SR);
    let pre = (sample::TRIM_PRE_ROLL * SR).round() as usize;
    assert_eq!((t * s.len as f32).round() as usize, 480 - pre);
    // Starting on its first sample: 0. Silence: 0.
    assert_eq!(
        sample::trim_point(&Sample::new(&[x[480..].to_vec()], SR), SR),
        0.0
    );
    assert_eq!(
        sample::trim_point(&Sample::new(&[vec![0.0; 100]], SR), SR),
        0.0
    );
}

/// A shared state as after loading a sample of `secs` seconds.
fn loaded(secs: f32, trim: f32) -> std::sync::Arc<niruaudio::shared::Shared> {
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    shared.set_string(0, "/x/Snare.wav");
    shared.scope[sample::S_STATE].set(2.0);
    shared.scope[sample::S_SECONDS].set(secs);
    shared.scope[sample::S_TRIM].set(trim);
    shared
}

#[test]
fn a_short_hit_on_keys_offers_the_drum_one_shot_and_trims_the_start() {
    let _s = serial();
    let shared = loaded(0.26, 0.031);
    shared.edit(START, 3.4, niruaudio::shared::Gesture::Single);
    // Classic, attack 2, no loop: the plain KEYS case the hint missed.
    shared.edit(ATTACK, 2.0, niruaudio::shared::Gesture::Single);
    assert!(crate::display::suggests_drum(&shared));
    crate::display::apply_drum(&shared);
    assert!(!crate::display::suggests_drum(&shared));
    assert_eq!(shared.get(TRIGGER) as usize, T_DRUM);
    assert!(
        (shared.get(START) - 3.1).abs() < 1e-4,
        "{}",
        shared.get(START)
    );
    // KEYS chosen by hand: no hint (it pitches on purpose).
    let shared = loaded(0.26, 0.0);
    shared.set_string(sample::STR_TRIGGER_SET, "1");
    assert!(!crate::display::suggests_drum(&shared));
    // TRIM alone moves only the start.
    let shared = loaded(0.26, 0.5);
    crate::display::trim(&shared);
    assert_eq!(shared.get(START), 50.0);
    assert_eq!(shared.get(TRIGGER) as usize, T_KEYS);
    assert_eq!(crate::display::start_ms_text(&shared), "S 130.0 MS");
}

#[test]
fn a_short_sample_becomes_a_drum_unless_the_trigger_was_chosen() {
    let _s = serial();
    let shared = loaded(0.3, 0.0);
    shared.edit(START, 5.0, niruaudio::shared::Gesture::Single);
    assert!(sample::auto_drum(&shared));
    assert_eq!(shared.get(TRIGGER) as usize, T_DRUM);
    assert_eq!(shared.get(START), 0.0);
    // Already a drum: nothing to do.
    assert!(!sample::auto_drum(&shared));
    // Long, chosen by hand, another mode, another trigger: left alone.
    for prep in [
        |s: &niruaudio::shared::Shared| s.scope[sample::S_SECONDS].set(2.5),
        |s: &niruaudio::shared::Shared| s.set_string(sample::STR_TRIGGER_SET, "1"),
        |s: &niruaudio::shared::Shared| s.edit(MODE, 1.0, niruaudio::shared::Gesture::Single),
        |s: &niruaudio::shared::Shared| s.edit(TRIGGER, 1.0, niruaudio::shared::Gesture::Single),
    ] {
        let s = loaded(0.3, 0.0);
        let before = s.get(TRIGGER);
        prep(&s);
        let t = s.get(TRIGGER);
        assert!(!sample::auto_drum(&s));
        assert_eq!(s.get(TRIGGER), t);
        let _ = before;
    }
}

/// Wait (up to 4 s) for the loader to have loaded something.
fn wait_loaded(p: &mut NiruSample, shared: &niruaudio::shared::Shared) {
    let v = defaults();
    let ctx = Context {
        transport: Transport::default(),
        shared,
        sample_rate: SR,
        notes: &[],
        block_offset: 0,
        sidechain: None,
    };
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    for _ in 0..2000 {
        p.process(&v, &ctx, &mut l, &mut r);
        if shared.scope[sample::S_STATE].get() == 2.0 && p.has_sample() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(p.has_sample());
}

#[test]
fn loading_a_short_sample_by_hand_makes_a_drum_and_a_project_keeps_its_trigger() {
    let _s = serial();
    let dir = std::env::temp_dir().join(format!("nirusample-auto-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let hit = dir.join("hit.wav");
    std::fs::write(
        &hit,
        wav::write(48000, 16, false, &[sine(90.0, 0.25, SR, 0.8)]),
    )
    .unwrap();
    let pad = dir.join("pad.wav");
    std::fs::write(
        &pad,
        wav::write(48000, 16, false, &[sine(90.0, 3.0, SR, 0.5)]),
    )
    .unwrap();
    let hit_s = hit.to_string_lossy().to_string();
    // Loaded in a running instance: a drum one-shot.
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let mut p = NiruSample::new(SR, 512, shared.clone());
    shared.set_string(0, &hit_s);
    wait_loaded(&mut p, &shared);
    let t0 = std::time::Instant::now();
    while shared.get(TRIGGER) as usize != T_DRUM && t0.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(shared.get(TRIGGER) as usize, T_DRUM);
    drop(p);
    // A long one stays on KEYS.
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let mut p = NiruSample::new(SR, 512, shared.clone());
    shared.set_string(0, &pad.to_string_lossy());
    wait_loaded(&mut p, &shared);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(shared.get(TRIGGER) as usize, T_KEYS);
    drop(p);
    // A project's instance (made with the sample) keeps KEYS: it plays
    // as it was saved.
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    shared.set_string(0, &hit_s);
    let mut p = NiruSample::new(SR, 512, shared.clone());
    wait_loaded(&mut p, &shared);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(shared.get(TRIGGER) as usize, T_KEYS);
    drop(p);
    // KEYS chosen by hand (the trigger moved while it ran) is kept for a
    // short sample loaded after.
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let mut p = NiruSample::new(SR, 512, shared.clone());
    shared.edit(TRIGGER, 1.0, niruaudio::shared::Gesture::Single);
    let t0 = std::time::Instant::now();
    while shared.string(sample::STR_TRIGGER_SET) != "1" && t0.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    shared.edit(TRIGGER, 0.0, niruaudio::shared::Gesture::Single);
    shared.set_string(0, &hit_s);
    wait_loaded(&mut p, &shared);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(shared.get(TRIGGER) as usize, T_KEYS);
    assert_eq!(shared.string(sample::STR_TRIGGER_SET), "1");
    drop(p);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_trigger_chosen_flag_is_saved_and_old_states_have_none() {
    let _s = serial();
    let shared = niruaudio::plugin::new_shared::<NiruSample>();
    let old = niruaudio::plugin::save_state::<NiruSample>(&shared);
    assert!(!old.contains("trigger_set = \"1\""), "{old}");
    shared.set_string(sample::STR_TRIGGER_SET, "1");
    let text = niruaudio::plugin::save_state::<NiruSample>(&shared);
    let back = niruaudio::plugin::new_shared::<NiruSample>();
    assert!(niruaudio::plugin::load_state::<NiruSample>(&back, &text));
    assert_eq!(back.string(sample::STR_TRIGGER_SET), "1");
    // A state from before 1.7.0 loads with it unset.
    let back = niruaudio::plugin::new_shared::<NiruSample>();
    assert!(niruaudio::plugin::load_state::<NiruSample>(&back, &old));
    assert_eq!(back.string(sample::STR_TRIGGER_SET), "");
}

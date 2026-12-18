//! Engine tests: pitch, the ladder (response, self-oscillation tracking),
//! the sweep's lock to the song, voice modes, glide, the arpeggiator,
//! stability, presets (complete, distinct, level matched, silent after
//! release), the editor and the cost.
use crate::dsp::{exp2, ladder_magnitude, Stage};
use crate::engine::Engine;
use crate::params::*;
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

/// One oscillator, the filter wide open, no drift, no effects.
fn plain(wave: &str) -> Vec<f32> {
    let mut v = defaults();
    set(&mut v, "o1_wave", wave);
    set(&mut v, "o1_level", "50");
    set(&mut v, "cutoff", "20000");
    set(&mut v, "contour", "0");
    set(&mut v, "vintage", "0");
    set(&mut v, "vel_amp", "0");
    set(&mut v, "vel_filter", "0");
    set(&mut v, "a_attack", "1");
    set(&mut v, "a_sustain", "100");
    set(&mut v, "a_release", "30");
    set(&mut v, "limiter", "Off");
    v
}

fn on(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::On { key, velocity: 0.8 })
}

fn off(at: usize, key: u8) -> (usize, NoteKind) {
    (at, NoteKind::Off { key, velocity: 0.0 })
}

/// Render `n` samples in blocks of `block` with events at absolute times;
/// a playing transport's song position moves on with each block.
fn render_with(
    s: &mut Engine,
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
    let sr = s.sample_rate() as f64;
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
            tt.beats = Some(b + pos as f64 / sr * t.bpm() / 60.0);
        }
        s.process(v, &tt, &notes, &mut l[pos..end], &mut r[pos..end]);
        pos = end;
    }
    (l, r)
}

fn render(
    s: &mut Engine,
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

fn key_hz(key: u8) -> f32 {
    440.0 * 2f32.powf((key as f32 - 69.0) / 12.0)
}

/// A gentle low-pass for counting the fundamental's zero crossings.
fn smooth(x: &[f32], sr: f32, f: f32) -> Vec<f32> {
    let a = 1.0 - (-std::f32::consts::TAU * f / sr).exp();
    let mut out = Vec::with_capacity(x.len());
    let (mut z1, mut z2) = (0.0f32, 0.0f32);
    for &s in x {
        z1 += a * (s - z1);
        z2 += a * (z1 - z2);
        out.push(z2);
    }
    out
}

// ------------------------------------------------------------ parameters

const KEYS: [&str; COUNT] = [
    "o1_wave",
    "o1_range",
    "o1_tune",
    "o2_wave",
    "o2_range",
    "o2_tune",
    "o3_wave",
    "o3_range",
    "o3_tune",
    "o3_low",
    "o3_kbd",
    "o1_level",
    "o2_level",
    "o3_level",
    "noise_level",
    "noise_color",
    "feedback",
    "cutoff",
    "emphasis",
    "contour",
    "key_track",
    "filter_mode",
    "drive",
    "bass_comp",
    "f_attack",
    "f_decay",
    "f_sustain",
    "f_release",
    "a_attack",
    "a_decay",
    "a_sustain",
    "a_release",
    "decay_rel",
    "vel_amp",
    "vel_filter",
    "lfo_shape",
    "lfo_rate",
    "lfo_sync",
    "mod_src",
    "mod_pitch",
    "mod_filter",
    "mod_pw",
    "mod_amp",
    "mod_wheel",
    "sweep_shape",
    "sweep_rate",
    "sweep_free",
    "sweep_depth",
    "sweep_amp",
    "sweep_phase",
    "sweep_smooth",
    "sweep_pattern",
    "voice_mode",
    "voices",
    "unison",
    "detune",
    "glide",
    "glide_mode",
    "bend_range",
    "vintage",
    "arp_mode",
    "arp_rate",
    "arp_oct",
    "arp_gate",
    "arp_latch",
    "chorus_mode",
    "chorus_mix",
    "delay_time",
    "delay_feedback",
    "delay_mix",
    "space_mode",
    "space_decay",
    "space_mix",
    "output",
    "limiter",
];

#[test]
fn parameter_table_is_stable() {
    // The position of a row is its id in CLAP and VST3: append only.
    assert_eq!(PARAMS.len(), 75);
    for (i, k) in KEYS.iter().enumerate() {
        assert_eq!(PARAMS[i].key, *k, "row {i}");
    }
    for (i, p) in PARAMS.iter().enumerate() {
        assert!(p.short.len() <= 8, "{}", p.key);
        assert!(p.default >= p.min && p.default <= p.max, "{}", p.key);
        assert!(
            PARAMS[..i].iter().all(|q| q.key != p.key),
            "{} twice",
            p.key
        );
    }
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

#[test]
fn names_avoid_the_trademark() {
    let bad = ["moog", "minimoog"];
    let mut texts: Vec<String> = PARAMS
        .iter()
        .flat_map(|p| [p.name.to_string(), p.help.to_string()])
        .collect();
    texts.extend(FACTORY.iter().map(|t| t.to_string()));
    texts.push(crate::INFO.description.to_string());
    for t in texts {
        let low = t.to_lowercase();
        for b in bad {
            assert!(!low.contains(b), "{t}");
        }
    }
}

// ------------------------------------------------------------ pitch and silence

#[test]
fn silence_without_notes() {
    let _s = serial();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let mut s = Engine::new(48000.0);
        let (l, r) = render(&mut s, &p.values, &[], 9600);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0), "{}", p.name);
    }
}

#[test]
fn notes_have_the_right_pitch() {
    let _s = serial();
    for sr in [44100.0, 48000.0, 96000.0] {
        for wave in ["Saw", "Triangle", "Square", "Shark"] {
            for key in [33u8, 45, 57, 69, 81, 93] {
                let v = plain(wave);
                let mut s = Engine::new(sr);
                let n = (sr * if key < 50 { 1.5 } else { 0.6 }) as usize;
                let (l, _) = render(&mut s, &v, &[on(0, key)], n);
                let f0 = key_hz(key);
                let sig = smooth(&smooth(&l[n / 4..], sr, f0 * 1.3), sr, f0 * 1.3);
                // Past the smoothing's own start.
                let f = frequency(&sig[sig.len() / 4..], sr);
                let c = cents(f, f0).abs();
                assert!(c < 1.0, "{wave} key {key} at {sr}: {f} Hz ({c} cents)");
            }
        }
    }
}

#[test]
fn ranges_and_tune_move_by_octaves_and_semitones() {
    let _s = serial();
    let sr = 48000.0;
    for (range, tune, expect) in [("16'", "0", -12.0f32), ("4'", "0", 12.0), ("8'", "7", 7.0)] {
        let mut v = plain("Triangle");
        set(&mut v, "o1_range", range);
        set(&mut v, "o1_tune", tune);
        let mut s = Engine::new(sr);
        let (l, _) = render(&mut s, &v, &[on(0, 57)], 24000);
        let f0 = key_hz(57) * 2f32.powf(expect / 12.0);
        let f = frequency(&smooth(&l[8000..], sr, f0 * 1.3), sr);
        assert!(cents(f, f0).abs() < 1.0, "{range} {tune}: {f}");
    }
}

#[test]
fn pitch_bend_moves_the_pitch() {
    let _s = serial();
    let sr = 48000.0;
    for (range, semis) in [("2", 2.0f32), ("12", 12.0)] {
        let mut v = plain("Triangle");
        set(&mut v, "bend_range", range);
        let mut s = Engine::new(sr);
        let ev = [on(0, 57), (100, NoteKind::Bend(1.0))];
        let (l, _) = render(&mut s, &v, &ev, 24000);
        let f0 = key_hz(57) * 2f32.powf(semis / 12.0);
        let f = frequency(&smooth(&l[8000..], sr, f0 * 1.3), sr);
        assert!(cents(f, f0).abs() < 2.0, "{range}: {f}");
    }
}

#[test]
fn high_saws_stay_clean() {
    let _s = serial();
    let sr = 48000.0;
    for key in [96u8, 103] {
        let v = plain("Saw");
        let mut s = Engine::new(sr);
        let n = 1 << 15;
        let (l, _) = render(&mut s, &v, &[on(0, key)], n + 4800);
        let x = &l[4800..];
        let fft = Fft::new(n);
        let mut buf: Vec<Complex> = x
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos();
                Complex::new(v * w, 0.0)
            })
            .collect();
        fft.forward(&mut buf);
        let f0 = key_hz(key);
        let (mut harm, mut other) = (0.0f64, 0.0f64);
        for (k, c) in buf.iter().enumerate().take(n / 2).skip(2) {
            let f = k as f32 * sr / n as f32;
            if f > 16000.0 {
                continue;
            }
            let h = f / f0;
            let p = c.norm_sqr() as f64;
            if (h - h.round()).abs() * f0 < 40.0 {
                harm += p;
            } else {
                other += p;
            }
        }
        let ratio = 10.0 * (other / harm).log10();
        eprintln!("saw key {key}: inharmonic {ratio:.1} dB");
        assert!(ratio < -50.0, "key {key}: {ratio}");
    }
}

// ------------------------------------------------------------ the ladder

/// No oscillators, full emphasis: the ladder sings by itself.
fn singing(cutoff: &str) -> Vec<f32> {
    let mut v = plain("Saw");
    set(&mut v, "o1_level", "0");
    set(&mut v, "cutoff", cutoff);
    set(&mut v, "emphasis", "100");
    set(&mut v, "key_track", "Full");
    v
}

#[test]
fn self_oscillation_tracks_the_keyboard() {
    let _s = serial();
    for sr in [44100.0, 48000.0, 96000.0] {
        let v = singing("261.63");
        for key in [36u8, 48, 60, 72, 84] {
            let mut s = Engine::new(sr);
            let n = (sr * 1.2) as usize;
            let (l, _) = render(&mut s, &v, &[on(0, key)], n);
            let tail = &l[n / 2..];
            let level = rms(tail);
            assert!(level > 0.05, "key {key} at {sr}: level {level}");
            let f0 = key_hz(key);
            let f = frequency(&smooth(tail, sr, f0 * 1.5), sr);
            let c = cents(f, f0);
            eprintln!("self-oscillation key {key} at {sr}: {f:.2} Hz ({c:+.2} cents)");
            assert!(c.abs() < 5.0, "key {key} at {sr}: {f} Hz ({c} cents)");
        }
    }
}

#[test]
fn self_oscillation_starts_at_once() {
    let _s = serial();
    let sr = 48000.0;
    let v = singing("120");
    let mut s = Engine::new(sr);
    let (l, _) = render(&mut s, &v, &[on(0, 60)], 4800);
    // Within 20 ms it rings near full level (kicks and toms need this).
    let early = rms(&l[480..960]);
    let late = rms(&l[3800..4800]);
    assert!(early > 0.3 * late && late > 0.05, "{early} {late}");
}

/// The level of a steady sine through the engine's filter.
fn filter_gain(v: &[f32], hz: f32) -> f32 {
    let sr = 48000.0;
    let mut s = Engine::new(sr);
    // Osc 1 as a triangle near a sine is not exact; use the response of a
    // saw's fundamental instead: measure the ratio with the filter open.
    let key = (69.0 + 12.0 * (hz / 440.0).log2()).round() as u8;
    let (l, _) = render(&mut s, v, &[on(0, key)], 24000);
    let mut open = v.to_vec();
    open[CUTOFF] = 20000.0;
    open[EMPHASIS] = 0.0;
    let mut s2 = Engine::new(sr);
    let (l2, _) = render(&mut s2, &open, &[on(0, key)], 24000);
    rms(&l[12000..]) / rms(&l2[12000..])
}

#[test]
fn the_ladder_responds_as_designed() {
    let _s = serial();
    // The analog model the display draws: -12 dB at the cutoff for k = 0
    // (four poles at -3 dB), 24 dB per octave far above.
    let m = ladder_magnitude(1000.0, 0.0, 0.0, false, 1000.0);
    assert!((db(m) + 12.04).abs() < 0.1, "{}", db(m));
    let a = ladder_magnitude(1000.0, 0.0, 0.0, false, 8000.0);
    let b = ladder_magnitude(1000.0, 0.0, 0.0, false, 16000.0);
    assert!((db(a) - db(b) - 24.0).abs() < 1.0);
    let a2 = ladder_magnitude(1000.0, 0.0, 0.0, true, 8000.0);
    let b2 = ladder_magnitude(1000.0, 0.0, 0.0, true, 16000.0);
    assert!((db(a2) - db(b2) - 12.0).abs() < 1.0);
    // The running filter: a low cutoff darkens a triangle a lot.
    let mut v = plain("Triangle");
    set(&mut v, "cutoff", "200");
    let g = filter_gain(&v, 880.0);
    assert!(db(g) < -20.0, "{}", db(g));
    // Emphasis lifts the band at the cutoff.
    let mut v = plain("Triangle");
    set(&mut v, "o1_level", "20");
    set(&mut v, "cutoff", "440");
    let flat = filter_gain(&v, 440.0);
    set(&mut v, "emphasis", "80");
    let peak = filter_gain(&v, 440.0);
    assert!(db(peak) - db(flat) > 6.0, "{} {}", db(flat), db(peak));
}

#[test]
fn emphasis_loses_bass_unless_compensated() {
    let _s = serial();
    let mut v = plain("Triangle");
    set(&mut v, "o1_level", "20");
    set(&mut v, "cutoff", "2000");
    set(&mut v, "key_track", "Off");
    let lo = |v: &[f32]| filter_gain(v, 110.0);
    let clean = lo(&v);
    set(&mut v, "emphasis", "85");
    let thin = lo(&v);
    set(&mut v, "bass_comp", "On");
    let comp = lo(&v);
    eprintln!(
        "bass at 110 Hz: {:.1} dB, emphasis {:.1} dB, compensated {:.1} dB",
        db(clean),
        db(thin),
        db(comp)
    );
    assert!(db(thin) < db(clean) - 6.0);
    assert!(db(comp) > db(thin) + 4.0);
}

#[test]
fn cutoff_and_contour_change_the_brightness() {
    let _s = serial();
    let sr = 48000.0;
    // The share of energy above 1 kHz (half-octave bands 8 and up).
    let highs = |v: &[f32], at: usize| {
        let mut s = Engine::new(sr);
        let (l, _) = render(&mut s, v, &[on(0, 45)], 16384 + at);
        let b = band_profile(&l[at..], sr);
        10.0 * b[8..]
            .iter()
            .map(|x| 10f32.powf(x / 10.0))
            .sum::<f32>()
            .log10()
    };
    let mut v = plain("Saw");
    set(&mut v, "cutoff", "300");
    let dark = highs(&v, 4800);
    set(&mut v, "cutoff", "3000");
    let bright = highs(&v, 4800);
    assert!(bright > dark + 20.0, "{dark} {bright}");
    // The contour opens the filter at the start and closes it in the decay.
    set(&mut v, "cutoff", "300");
    set(&mut v, "contour", "80");
    set(&mut v, "f_decay", "3000");
    set(&mut v, "f_sustain", "0");
    let early = highs(&v, 0);
    let late = highs(&v, 192000);
    assert!(early > late + 10.0, "{early} {late}");
}

// ------------------------------------------------------------ the sweep

fn gated(shape: &str, rate: &str) -> Vec<f32> {
    // A square has a steady level, so the gate's edges show clearly.
    let mut v = plain("Square");
    set(&mut v, "sweep_shape", shape);
    set(&mut v, "sweep_rate", rate);
    set(&mut v, "sweep_amp", "100");
    set(&mut v, "sweep_smooth", "0");
    v
}

/// Sample positions where the 1 ms level rises through half its range.
fn rising_edges(x: &[f32], sr: f32) -> Vec<f32> {
    let w = (sr * 0.001) as usize;
    let env: Vec<f32> = x.chunks(w).map(rms).collect();
    let top = env.iter().cloned().fold(0.0, f32::max);
    let mut out = Vec::new();
    for i in 1..env.len() {
        if env[i - 1] < 0.5 * top && env[i] >= 0.5 * top {
            out.push((i * w) as f32);
        }
    }
    out
}

#[test]
fn sweep_locks_to_the_song_position() {
    let _s = serial();
    let sr = 48000.0;
    for (bpm, start) in [(120.0f64, 0.37f64), (90.0, 2.8), (140.0, 0.0)] {
        let v = gated("Square", "1/4");
        let mut s = Engine::new(sr);
        let t = Transport {
            playing: true,
            tempo: bpm,
            beats: Some(start),
            offline: false,
            ..Default::default()
        };
        let n = 96000;
        let (l, _) = render_with(&mut s, &v, &[on(0, 57)], n, 300, t);
        let spb = 60.0 / bpm * sr as f64;
        let edges = rising_edges(&l, sr);
        assert!(edges.len() >= 2, "{bpm}: {edges:?}");
        for e in edges.into_iter().filter(|e| *e > 0.03 * sr) {
            // The square is up in the first half of each beat.
            let beat = start + e as f64 / spb;
            let off = (beat - beat.round()).abs() * spb / sr as f64 * 1000.0;
            assert!(off < 3.0, "{bpm} BPM: an edge {off:.2} ms off the beat");
        }
        // The engine's position is the song's.
        let expect = (start + n as f64 / spb) / 1.0;
        assert!(
            (s.sweep_now - expect).abs() < 1e-3,
            "{} {}",
            s.sweep_now,
            expect
        );
    }
}

#[test]
fn sweep_runs_free_at_the_tempo_from_the_note() {
    let _s = serial();
    let sr = 48000.0;
    for bpm in [100.0f64, 150.0] {
        let v = gated("Square", "1/8");
        let mut s = Engine::new(sr);
        let t = Transport {
            playing: false,
            tempo: bpm,
            beats: None,
            offline: false,
            ..Default::default()
        };
        let start = 7000;
        let (l, _) = render_with(&mut s, &v, &[on(start, 57)], 96000, 256, t);
        let period = 0.5 * 60.0 / bpm as f32 * sr;
        let edges = rising_edges(&l, sr);
        assert!(edges.len() >= 3);
        for (k, e) in edges.iter().enumerate() {
            // The first edge is the note; later ones a period apart.
            let want = start as f32 + period * k as f32;
            assert!(
                (e - want).abs() < 0.003 * sr,
                "{bpm}: edge {k} at {e}, want {want}"
            );
        }
    }
}

#[test]
fn sweep_moves_the_cutoff_by_its_depth_and_stereo_phase_differs() {
    let _s = serial();
    let sr = 48000.0;
    let mut v = plain("Saw");
    set(&mut v, "cutoff", "500");
    set(&mut v, "sweep_shape", "Square");
    set(&mut v, "sweep_rate", "1/2");
    set(&mut v, "sweep_depth", "50");
    set(&mut v, "sweep_smooth", "0");
    let mut s = Engine::new(sr);
    let mut highs = Vec::new();
    let mut notes = vec![on(0, 45)];
    let mut l = vec![0.0; 256];
    let mut r = vec![0.0; 256];
    for k in 0..400 {
        let ev: Vec<Note> = notes
            .drain(..)
            .map(|(at, kind)| Note {
                offset: at as u32,
                kind,
                channel: 0,
            })
            .collect();
        s.process(&v, &Transport::default(), &ev, &mut l, &mut r);
        if k > 4 {
            highs.push(s.cutoff_now().unwrap());
        }
    }
    let lo = highs.iter().cloned().fold(f32::MAX, f32::min);
    let hi = highs.iter().cloned().fold(f32::MIN, f32::max);
    // 50 % depth: +-2 octaves around the knob (minus the soft velocity).
    assert!((hi - lo - 4.0).abs() < 0.3, "{lo} {hi}");
    // Stereo phase: half a cycle apart, the channels differ.
    set(&mut v, "sweep_phase", "100");
    let mut s = Engine::new(sr);
    let (l, r) = render(&mut s, &v, &[on(0, 45)], 48000);
    let d: f32 = l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum();
    assert!(d > 100.0, "{d}");
}

// ------------------------------------------------------------ voices

fn engine_with(v: &[f32]) -> Engine {
    let mut s = Engine::new(48000.0);
    let mut l = vec![0.0; 64];
    let mut r = vec![0.0; 64];
    s.process(v, &Transport::default(), &[], &mut l, &mut r);
    s
}

fn play(s: &mut Engine, v: &[f32], ev: &[(usize, NoteKind)], n: usize) {
    render(s, v, ev, n);
}

#[test]
fn mono_retriggers_and_legato_glides() {
    let _s = serial();
    let mut v = plain("Saw");
    set(&mut v, "glide", "200");
    set(&mut v, "glide_mode", "Legato");
    set(&mut v, "a_attack", "50");
    set(&mut v, "a_sustain", "50");
    // Legato: an overlapping note glides and does not retrigger.
    set(&mut v, "voice_mode", "Legato");
    let mut s = engine_with(&v);
    play(&mut s, &v, &[on(0, 48)], 9600);
    assert_eq!(s.chans[0].aenv.stage, Stage::Decay);
    play(&mut s, &v, &[on(0, 60)], 2400);
    assert_eq!(s.chans[0].aenv.stage, Stage::Decay, "no retrigger");
    let p = s.sets[0].pitch;
    assert!(p > 50.0 && p < 59.0, "gliding: {p}");
    play(&mut s, &v, &[], 48000);
    assert!((s.sets[0].pitch - 60.0).abs() < 0.01);
    // Releasing the top note returns to the held one.
    play(&mut s, &v, &[off(0, 60)], 48000);
    assert!((s.sets[0].pitch - 48.0).abs() < 0.01);
    assert!(!s.chans[0].released);
    // A detached note retriggers and, in Legato glide mode, jumps.
    play(&mut s, &v, &[off(0, 48)], 48000);
    play(&mut s, &v, &[on(0, 55)], 64);
    assert_eq!(s.chans[0].aenv.stage, Stage::Attack);
    assert!((s.sets[0].pitch - 55.0).abs() < 0.01);
    // Always: a detached note glides from the last one.
    set(&mut v, "glide_mode", "Always");
    play(&mut s, &v, &[off(0, 55)], 48000);
    play(&mut s, &v, &[on(0, 43)], 2400);
    let p = s.sets[0].pitch;
    assert!(p > 44.0 && p < 54.5, "always glides: {p}");
    // Mono: every note retriggers.
    set(&mut v, "voice_mode", "Mono");
    let mut s = engine_with(&v);
    play(&mut s, &v, &[on(0, 48)], 9600);
    play(&mut s, &v, &[on(0, 52)], 64);
    assert_eq!(s.chans[0].aenv.stage, Stage::Attack);
    assert_eq!(s.active_voices(), 1);
}

#[test]
fn unison_stacks_voices_on_one_note() {
    let _s = serial();
    let mut v = plain("Saw");
    set(&mut v, "unison", "4");
    set(&mut v, "detune", "40");
    let mut s = engine_with(&v);
    play(&mut s, &v, &[on(0, 48)], 4800);
    assert_eq!(s.active_voices(), 4);
    let d: Vec<f32> = s.sets[..4].iter().map(|x| x.detune).collect();
    assert!(
        d[0] < 0.0 && d[3] > 0.0 && (d[0] + d[3]).abs() < 1e-6,
        "{d:?}"
    );
    set(&mut v, "voice_mode", "Poly");
    set(&mut v, "unison", "2");
    let mut s = engine_with(&v);
    play(&mut s, &v, &[on(0, 48), on(0, 52), on(0, 55)], 4800);
    assert_eq!(s.active_voices(), 6);
}

#[test]
fn poly_allocates_and_steals() {
    let _s = serial();
    let mut v = plain("Saw");
    set(&mut v, "voice_mode", "Poly");
    let mut s = engine_with(&v);
    play(
        &mut s,
        &v,
        &[on(0, 48), on(10, 52), on(20, 55), on(30, 59)],
        4800,
    );
    assert_eq!(s.active_voices(), 4);
    let mut keys: Vec<u8> = s.chans.iter().filter(|c| c.active).map(|c| c.key).collect();
    keys.sort();
    assert_eq!(keys, [48, 52, 55, 59]);
    // Two voices: the oldest note is taken.
    set(&mut v, "voices", "2");
    let mut s = engine_with(&v);
    play(&mut s, &v, &[on(0, 48), on(10, 52), on(20, 55)], 4800);
    let mut keys: Vec<u8> = s
        .chans
        .iter()
        .filter(|c| c.active && !c.released)
        .map(|c| c.key)
        .collect();
    keys.sort();
    assert_eq!(keys, [52, 55]);
    // Releases end the voices.
    play(&mut s, &v, &[off(0, 52), off(0, 55)], 48000);
    assert_eq!(s.active_voices(), 0);
}

#[test]
fn paraphonic_shares_one_filter() {
    let _s = serial();
    let mut v = plain("Saw");
    set(&mut v, "voice_mode", "Para");
    let mut s = engine_with(&v);
    play(&mut s, &v, &[on(0, 48), on(5, 55), on(9, 60)], 4800);
    assert_eq!(s.active_voices(), 1, "one filter and amplifier");
    let mut keys: Vec<u8> = s.sets.iter().filter(|x| x.active).map(|x| x.key).collect();
    keys.sort();
    assert_eq!(keys, [48, 55, 60]);
    // A key up while others are held fades only its oscillators.
    play(&mut s, &v, &[off(0, 55)], 4800);
    let keys: Vec<u8> = s.sets.iter().filter(|x| x.active).map(|x| x.key).collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    assert!(!s.chans[0].released);
    // The last key up releases the shared contour; then all is quiet.
    play(&mut s, &v, &[off(0, 48), off(0, 60)], 64);
    assert!(s.chans[0].released);
    play(&mut s, &v, &[], 48000);
    assert_eq!(s.active_voices(), 0);
    assert!(s.sets.iter().all(|x| !x.active));
}

// ------------------------------------------------------------ arpeggiator

fn arp_patch(mode: &str, rate: &str, oct: &str) -> Vec<f32> {
    let mut v = plain("Saw");
    set(&mut v, "arp_mode", mode);
    set(&mut v, "arp_rate", rate);
    set(&mut v, "arp_oct", oct);
    set(&mut v, "arp_gate", "50");
    v
}

/// The notes started, one per step: a chord's keys arrive a sample apart
/// and the first step is played again with each, so keep the last start
/// within 30 ms of the one before.
fn ons(s: &Engine) -> Vec<(u64, u8)> {
    let mut out: Vec<(u64, u8)> = Vec::new();
    for e in s.log.iter().filter(|e| e.2) {
        let first = out.len() == 1;
        match out.last_mut() {
            Some(last) if first && e.0 - last.0 < 1440 => last.1 = e.1,
            _ => out.push((e.0, e.1)),
        }
    }
    out
}

#[test]
fn arp_plays_each_mode_in_order() {
    let _s = serial();
    let chord = [on(0, 64), on(1, 60), on(2, 67)];
    for (mode, oct, want) in [
        ("Up", "2", vec![60u8, 64, 67, 72, 76, 79, 60]),
        ("Down", "1", vec![67, 64, 60, 67, 64, 60, 67]),
        ("Up-Down", "1", vec![60, 64, 67, 64, 60, 64, 67]),
        ("Order", "1", vec![64, 60, 67, 64, 60, 67, 64]),
    ] {
        let v = arp_patch(mode, "1/16", oct);
        let mut s = Engine::new(48000.0);
        render(&mut s, &v, &chord, 6000 * 7 + 100);
        let got: Vec<u8> = ons(&s).iter().map(|e| e.1).collect();
        assert_eq!(got[..7], want[..], "{mode}");
        // Free running at 120 BPM: a sixteenth is 6000 samples.
        let times: Vec<u64> = ons(&s).iter().map(|e| e.0).collect();
        for (k, t) in times.iter().enumerate().skip(1).take(5) {
            assert_eq!(*t, k as u64 * 6000, "{mode} step {k}");
        }
    }
    // Random never repeats a place twice in a row.
    let v = arp_patch("Random", "1/32", "2");
    let mut s = Engine::new(48000.0);
    render(&mut s, &v, &chord, 48000);
    let got: Vec<u8> = ons(&s).iter().map(|e| e.1).collect();
    assert!(got.windows(2).all(|w| w[0] != w[1]));
}

#[test]
fn arp_follows_the_song_and_ends_its_notes() {
    let _s = serial();
    let v = arp_patch("Up", "1/8", "1");
    let t = Transport {
        playing: true,
        tempo: 100.0,
        beats: Some(0.2),
        offline: false,
        ..Default::default()
    };
    let mut s = Engine::new(48000.0);
    let ev = [on(0, 60), on(0, 63), off(60000, 60), off(60000, 63)];
    render_with(&mut s, &v, &ev, 96000, 333, t);
    let spb = 60.0 / 100.0 * 48000.0;
    let times: Vec<u64> = ons(&s).iter().map(|e| e.0).collect();
    assert!(times.len() >= 4);
    for t in &times {
        let beat = 0.2 + *t as f64 / spb;
        let frac = (beat / 0.5).fract();
        assert!(frac < 1e-3 || frac > 0.999, "a step at beat {beat}");
    }
    // The key went up mid-step: the note ended and nothing still sounds.
    assert!(s.arp.sounding.is_none());
    assert_eq!(s.active_voices(), 0);
}

#[test]
fn arp_latch_holds_until_a_new_chord() {
    let _s = serial();
    let mut v = arp_patch("Up", "1/16", "1");
    set(&mut v, "arp_latch", "On");
    let mut s = Engine::new(48000.0);
    render(
        &mut s,
        &v,
        &[on(0, 60), on(0, 64), off(100, 60), off(100, 64)],
        30000,
    );
    assert_eq!(s.arp.held(), &[60, 64]);
    assert!(ons(&s).len() >= 4);
    render(&mut s, &v, &[on(0, 50)], 100);
    assert_eq!(s.arp.held(), &[50]);
    // Latch off with no keys down: it stops.
    set(&mut v, "arp_latch", "Off");
    render(&mut s, &v, &[off(0, 50)], 48000);
    assert!(s.arp.is_empty());
    assert_eq!(s.active_voices(), 0);
}

#[test]
fn arp_off_and_all_notes_off_leave_nothing_on() {
    let _s = serial();
    let mut v = arp_patch("Up", "1/16", "3");
    let mut s = Engine::new(48000.0);
    render(&mut s, &v, &[on(0, 60), on(0, 64)], 10000);
    set(&mut v, "arp_mode", "Off");
    render(&mut s, &v, &[], 48000);
    assert_eq!(s.active_voices(), 0);
    set(&mut v, "arp_mode", "Up");
    render(&mut s, &v, &[on(0, 60)], 10000);
    render(&mut s, &v, &[(0, NoteKind::AllOff { sound: true })], 48000);
    assert_eq!(s.active_voices(), 0);
}

// ------------------------------------------------------------ stability

#[test]
fn extremes_stay_finite_at_every_rate() {
    let _s = serial();
    let mut sets: Vec<Vec<f32>> = Vec::new();
    sets.push(PARAMS.iter().map(|p| p.max).collect());
    sets.push(PARAMS.iter().map(|p| p.min).collect());
    let mut alt = defaults();
    for (i, p) in PARAMS.iter().enumerate() {
        alt[i] = if i % 2 == 0 { p.max } else { p.min };
    }
    sets.push(alt);
    let mut hot = defaults();
    for k in [
        "o1_level",
        "o2_level",
        "o3_level",
        "noise_level",
        "feedback",
        "drive",
        "emphasis",
    ] {
        set(&mut hot, k, "100");
    }
    set(&mut hot, "mod_src", "Osc 3");
    set(&mut hot, "mod_filter", "100");
    set(&mut hot, "mod_pitch", "100");
    set(&mut hot, "voice_mode", "Poly");
    set(&mut hot, "unison", "4");
    set(&mut hot, "sweep_depth", "100");
    set(&mut hot, "sweep_phase", "100");
    set(&mut hot, "bass_comp", "On");
    sets.push(hot);
    for text in FACTORY.iter() {
        sets.push(parse_preset(&PARAMS, text, true).values);
    }
    for sr in [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0] {
        for (k, v) in sets.iter().enumerate() {
            let mut s = Engine::new(sr);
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
    for k in ["o1_level", "o2_level", "o3_level", "drive"] {
        set(&mut v, k, "100");
    }
    set(&mut v, "output", "12");
    set(&mut v, "voice_mode", "Poly");
    let ev: Vec<(usize, NoteKind)> = (0..8).map(|i| on(i * 10, 30 + i as u8 * 5)).collect();
    let mut s = Engine::new(48000.0);
    let (l, r) = render(&mut s, &v, &ev, 48000);
    let peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(peak <= 0.98, "{peak}");
    assert!(s.last_reduction > 3.0);
}

// ------------------------------------------------------------ presets

/// Presets whose sweep follows the tempo (a synced rate and some depth or
/// amp gate).
fn tempo_sweep(v: &[f32]) -> bool {
    v[SWEEP_RATE] >= 1.0 && (v[SWEEP_DEPTH].abs() >= 10.0 || v[SWEEP_AMP] >= 20.0)
}

#[test]
fn presets_are_complete_and_unique() {
    let mut names = Vec::new();
    let mut cats: Vec<String> = Vec::new();
    let mut sweeps = 0;
    for text in FACTORY.iter() {
        assert!(text.starts_with("# "), "a preset starts with a comment");
        let first = text.lines().next().unwrap();
        assert!(!first.contains(['\u{2013}', '\u{2014}']), "{first}");
        let p = parse_preset(&PARAMS, text, true);
        let (h, _) = niruaudio::preset::parse(&PARAMS, text);
        let tags = h
            .get("tags")
            .unwrap_or_else(|| panic!("{}: no tags", p.name));
        assert!(!tags.trim().is_empty(), "{}", p.name);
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
        names.push(p.name.clone());
        if !cats.contains(&p.category) {
            cats.push(p.category.clone());
        }
        if tempo_sweep(&p.values) {
            sweeps += 1;
        }
    }
    eprintln!(
        "{} presets, {} categories, {sweeps} tempo sweeps",
        FACTORY.len(),
        cats.len()
    );
    assert!(FACTORY.len() >= 85, "{} presets", FACTORY.len());
    assert!(cats.len() <= 10, "{} categories", cats.len());
    assert!(sweeps >= 15, "{sweeps} tempo sweeps");
    // Categories are contiguous, so the menu reads in order.
    let mut seen: Vec<String> = Vec::new();
    for text in FACTORY.iter() {
        let c = parse_preset(&PARAMS, text, true).category;
        if seen.last() != Some(&c) {
            assert!(!seen.contains(&c), "{c} is split");
            seen.push(c);
        }
    }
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

/// Half-octave band energies (dB re the total), over 16k frames.
fn band_profile(x: &[f32], sr: f32) -> Vec<f32> {
    let n = 1 << 14;
    let fft = Fft::new(n);
    let mut e = [0.0f64; 16];
    for frame in x.chunks_exact(n) {
        // Hann window: no leakage from strong low partials into the highs.
        let mut buf: Vec<Complex> = frame
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos();
                Complex::new(*v * w, 0.0)
            })
            .collect();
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

/// What a preset does with a chord (48, 55, 60) held for four seconds at
/// 120 BPM (free running): level, spectral centre, swell, tail, width,
/// movement and band profile, plus the peak.
struct Print {
    level: f32,
    centre: f32,
    swell: f32,
    tail: f32,
    width: f32,
    motion: f32,
    bands: Vec<f32>,
    peak: f32,
    end: f32,
}

fn fingerprint(values: &[f32]) -> Print {
    let sr = 48000.0;
    let mut s = Engine::new(sr);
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
    let held = rms(&mid[2400..192000]);
    // Short hits are matched by their loudest 50 ms, 4 dB down.
    let loudest = mid[..96000].chunks(2400).map(rms).fold(0.0f32, f32::max);
    let env: Vec<f32> = mid[48000..192000].chunks(960).map(rms).collect();
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let var = env.iter().map(|e| (e - mean).powi(2)).sum::<f32>() / env.len() as f32;
    // Then the tail must die out: render on until it is silent.
    let mut end = 0.0f32;
    let (l2, r2) = render(&mut s, values, &[], 48000 * 14);
    for x in l2[48000 * 13..].iter().chain(&r2[48000 * 13..]) {
        end = end.max(x.abs());
    }
    Print {
        level: db(held.max(late).max(early)).max(db(loudest) - 4.0),
        centre: log_centroid(&mid[..192000], sr),
        swell: db(late) - db(early),
        tail: db(tail) - db(late),
        width: db(rms(&side[..192000])) - db(rms(&mid[..192000])),
        motion: var.sqrt() / mean.max(1e-9),
        bands: band_profile(&mid[..192000], sr),
        peak: l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs())),
        end,
    }
}

/// The level every preset is matched to (dBFS RMS on the chord).
const TARGET_DB: f32 = -13.0;

#[test]
fn presets_sound_different_balanced_and_end() {
    let _s = serial();
    let mut prints: Vec<(String, Print)> = Vec::new();
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let f = fingerprint(&p.values);
        eprintln!(
            "{:24} level {:6.1} dB  peak {:5.2}  centre {:6.0} Hz  swell {:+6.1}  tail {:+6.1}  width {:+6.1}  motion {:.2}",
            p.name,
            f.level,
            f.peak,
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
            (f.level - TARGET_DB).abs() < 2.0,
            "{name} level {}",
            f.level
        );
        assert!(f.peak <= 0.99, "{name} peak {}", f.peak);
        assert!(
            f.end < 1e-4,
            "{name} still sounds after its tail: {}",
            f.end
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
            let bands = a
                .bands
                .iter()
                .zip(&b.bands)
                .map(|(x, y)| (x - y).abs())
                .sum::<f32>()
                / a.bands.len() as f32;
            assert!(
                d > 1.0 || bands > 1.5,
                "{} and {} sound alike ({d:.2}, bands {bands:.2} dB)",
                prints[i].0,
                prints[j].0
            );
        }
    }
}

/// For tuning presets:
/// `cargo test -p nirumood --release preset_levels -- --ignored --nocapture`.
#[test]
#[ignore]
fn preset_levels() {
    for text in FACTORY.iter() {
        let p = parse_preset(&PARAMS, text, true);
        let f = fingerprint(&p.values);
        println!(
            "LEVEL {}|{:.2}|{:.1}|{:.2}|{:.0}|{:.2}|{:.2}",
            p.name,
            f.level,
            p.values[OUTPUT],
            f.peak,
            f.centre.exp2(),
            f.motion,
            f.end
        );
    }
}

// ------------------------------------------------------------ editor and cost

#[test]
fn the_editor_fits_and_uses_every_parameter() {
    let spec = editor_spec();
    assert!(spec.width <= 1120.0 && spec.height <= 620.0);
    let mut used = vec![false; PARAMS.len()];
    let mut boxes: Vec<(f32, f32, f32, f32, usize)> = Vec::new();
    for w in &spec.widgets {
        match w {
            Widget::Knob {
                param, x, y, size, ..
            } => {
                used[*param] = true;
                let r = size * 0.5;
                boxes.push((x - 20.0, y - r - 17.0, x + 20.0, y + r + 16.0, *param));
                assert!(x - 20.0 >= 0.0 && x + 20.0 <= WIDTH && y + r + 16.0 <= HEIGHT);
            }
            Widget::Switch { param, rect, .. } | Widget::Toggle { param, rect, .. } => {
                used[*param] = true;
                boxes.push((rect.x, rect.y, rect.right(), rect.bottom(), *param));
                assert!(rect.right() <= WIDTH && rect.bottom() <= HEIGHT);
            }
            Widget::Group { rect, .. } | Widget::Display { rect, .. } => {
                assert!(rect.x >= 0.0 && rect.right() <= WIDTH && rect.bottom() <= HEIGHT);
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
    // Groups and the scope do not overlap one another.
    let rects: Vec<_> = spec
        .widgets
        .iter()
        .filter_map(|w| match w {
            Widget::Group { rect, .. } => Some(*rect),
            Widget::Display { rect, id } if *id == crate::display::MAIN => Some(*rect),
            _ => None,
        })
        .collect();
    for i in 0..rects.len() {
        for j in i + 1..rects.len() {
            assert!(!rects[i].intersects(&rects[j]), "groups {i} and {j}");
        }
    }
}

#[test]
fn the_scope_has_hover_help() {
    let spec = editor_spec();
    let rect = spec
        .widgets
        .iter()
        .find_map(|w| match w {
            Widget::Display { rect, id } if *id == crate::display::MAIN => Some(*rect),
            _ => None,
        })
        .unwrap();
    let top = crate::display::help(rect.cx(), rect.y + 20.0, rect).unwrap();
    let bottom = crate::display::help(rect.cx(), rect.bottom() - 20.0, rect).unwrap();
    assert_ne!(top, bottom);
    assert!(top.len() < 40 && bottom.len() < 40);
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
fn cost_is_low() {
    let _s = serial();
    let full = |v: &mut Vec<f32>| {
        set(v, "o2_level", "60");
        set(v, "o3_level", "50");
        set(v, "o3_wave", "Square");
        set(v, "noise_level", "10");
        set(v, "emphasis", "60");
        set(v, "mod_filter", "20");
        set(v, "mod_wheel", "0");
        set(v, "sweep_depth", "40");
        set(v, "sweep_phase", "50");
        set(v, "a_sustain", "100");
        set(v, "vintage", "50");
    };
    let mut results = Vec::new();
    for (name, voices, fx) in [
        ("one voice", 1usize, false),
        ("eight voices", 8, false),
        ("eight voices with all effects", 8, true),
    ] {
        let mut v = defaults();
        full(&mut v);
        if voices > 1 {
            set(&mut v, "voice_mode", "Poly");
        }
        if fx {
            set(&mut v, "chorus_mode", "Ensemble");
            set(&mut v, "delay_mix", "20");
            set(&mut v, "space_mix", "25");
        }
        let sr = 48000.0;
        let mut s = Engine::new(sr);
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
            "NIRUMOOD {name}: {pct:.2} % of a core at 48 kHz ({:.2} % per voice)",
            pct / voices as f64
        );
        results.push(pct);
    }
    if !cfg!(debug_assertions) {
        // Generous bounds: the machine may be busy with other builds.
        assert!(results[0] < 3.5, "one voice {}", results[0]);
        assert!(results[1] < 18.0, "eight voices {}", results[1]);
    }
}

#[test]
fn exp2_matches_the_library_for_cutoffs() {
    for i in 0..100 {
        let x = 3.0 + i as f32 * 0.12;
        assert!((exp2(x) / x.exp2() - 1.0).abs() < 1e-5);
    }
}

#[test]
/// The gate swept Delay Mix up from 0 and found a step where the first
/// echo arrived: a new line started at full level (fixed in 0.16).
fn turning_the_echo_up_does_not_click() {
    let sr = 48000.0;
    let n = 96000;
    let a = 24000;
    let b = 84000;
    let half = (b - a) / 2;
    let d2 = |x: &[f32]| -> (f32, usize) {
        let mut m = (0.0f32, 0usize);
        for i in 2..x.len() {
            let d = (x[i] - 2.0 * x[i - 1] + x[i - 2]).abs();
            if d > m.0 {
                m = (d, i);
            }
        }
        m
    };
    let mut refmax = 0.0f32;
    for mix in [0.0f32, 25.0, 50.0, 75.0, 100.0] {
        let mut v = defaults();
        v[DELAY_MIX] = mix;
        let mut s = Engine::new(sr);
        let ev = vec![on(0, 48), on(0, 55), on(0, 60)];
        let (l, _) = render_with(&mut s, &v, &ev, n, 256, Transport::default());
        refmax = refmax.max(d2(&l[a..b]).0);
    }
    let mut v = defaults();
    v[DELAY_MIX] = 0.0;
    let mut s = Engine::new(sr);
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut first = true;
    while pos < n {
        let end = (pos + 32).min(n);
        if pos >= a && pos < b {
            let x = if pos < a + half {
                (pos - a) as f32 / half as f32
            } else {
                1.0 - (pos - a - half) as f32 / half as f32
            };
            v[DELAY_MIX] = 100.0 * x;
        }
        let notes: Vec<Note> = if first {
            [48u8, 55, 60]
                .iter()
                .map(|k| Note {
                    offset: 0,
                    kind: NoteKind::On {
                        key: *k,
                        velocity: 0.8,
                    },
                    channel: 0,
                })
                .collect()
        } else {
            Vec::new()
        };
        first = false;
        s.process(
            &v,
            &Transport::default(),
            &notes,
            &mut l[pos..end],
            &mut r[pos..end],
        );
        pos = end;
    }
    let (m, _) = d2(&l[a..b]);
    assert!(m < 2.0 * refmax, "{m} against {refmax}");
}

#[test]
fn the_hardware_knobs_are_shown_in_the_editor() {
    use niruaudio::plugin::Plugin;
    let spec = niruaudio::plugin::editor_spec::<crate::NiruMood>();
    let knobs = crate::NiruMood::hw_knobs();
    assert_eq!(knobs.len(), 8);
    niruaudio::hw::check(knobs, crate::NiruMood::params(), &spec).unwrap();
}

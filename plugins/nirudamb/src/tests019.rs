//! Tests of the 0.19 additions: the FX slot, the master's new stages,
//! Input, Resample, Stretch, MIDI channel routing, pedal triggers, notes
//! from the editor and undo.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::damb::scope;
use crate::tests::{defaults, instance, render, render_blocks, rms};
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::shared::Gesture;

const SR: f32 = 48000.0;
const RELEASE_BUILD: bool = !cfg!(debug_assertions);

fn secs(s: f32) -> usize {
    (s * SR) as usize
}

fn on(key: u8, vel: f32) -> NoteKind {
    NoteKind::On { key, velocity: vel }
}

fn off(key: u8) -> NoteKind {
    NoteKind::Off { key, velocity: 0.0 }
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, s| a.max(s.abs()))
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn max_jump(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()))
}

fn held(p: &NiruDamb, c: usize) -> f32 {
    p.shared.scope[scope::CH + c * scope::CH_STRIDE + 2].get()
}

/// Only channel `c` audible, source `src`, voice `voice`, the sends off
/// (the master's own stages tested alone).
fn solo(c: usize, src: usize, voice: usize) -> Vec<f32> {
    let mut v = defaults();
    for k in 0..CHANNELS {
        v[ch(k, C_MUTE)] = if k == c { 0.0 } else { 1.0 };
    }
    v[ch(c, C_SOURCE)] = src as f32;
    v[ch(c, C_VOICE)] = voice as f32;
    v[ch(c, C_SEND_A)] = 0.0;
    v[ch(c, C_SEND_B)] = 0.0;
    v[ch(c, C_ATTACK)] = 50.0;
    v
}

/// Render with notes on given MIDI channels: (sample, note, MIDI channel).
fn render_ch(
    p: &mut NiruDamb,
    v: &[f32],
    ev: &[(usize, NoteKind, u8)],
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut pos = 0;
    let mut notes = Vec::new();
    while pos < n {
        let end = (pos + 256).min(n);
        notes.clear();
        for (at, k, c) in ev {
            if *at >= pos && *at < end {
                notes.push(Note {
                    offset: (at - pos) as u32,
                    kind: *k,
                    channel: *c,
                });
            }
        }
        p.damb.process(
            v,
            &Transport::default(),
            &notes,
            &mut l[pos..end],
            &mut r[pos..end],
            &mut [],
        );
        pos = end;
    }
    (l, r)
}

/// A sine in the input buffers (the plugin reads its input from l/r).
fn render_input(
    p: &mut NiruDamb,
    v: &[f32],
    ev: &[(usize, NoteKind)],
    n: usize,
    amp: f32,
    hz: f32,
) -> (Vec<f32>, Vec<f32>) {
    let mut l: Vec<f32> = (0..n)
        .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / SR).sin())
        .collect();
    let mut r = l.clone();
    let mut pos = 0;
    let mut notes = Vec::new();
    while pos < n {
        let end = (pos + 256).min(n);
        notes.clear();
        for (at, k) in ev {
            if *at >= pos && *at < end {
                notes.push(Note {
                    offset: (at - pos) as u32,
                    kind: *k,
                    channel: 0,
                });
            }
        }
        p.damb.process(
            v,
            &Transport::default(),
            &notes,
            &mut l[pos..end],
            &mut r[pos..end],
            &mut [],
        );
        pos = end;
    }
    (l, r)
}

// ------------------------------------------------------------- FX slot

#[test]
fn every_channel_effect_sounds_and_stays_sane() {
    let base = solo(0, SRC_DRONE, 0);
    let ev = vec![(0, on(48, 0.8)), (0, on(55, 0.8))];
    let (dl, _) = render(&mut instance(SR), &base, &ev, secs(3.0));
    let dry = rms(&dl[secs(1.5)..]);
    for fx in 1..FX_NAMES.len() {
        let mut v = base.clone();
        v[cx(0, CX_FX)] = fx as f32;
        v[cx(0, CX_AMOUNT)] = 60.0;
        v[cx(0, CX_FX_MIX)] = 100.0;
        let mut p = instance(SR);
        let (l, r) = render(&mut p, &v, &ev, secs(3.0));
        assert!(
            l.iter().chain(&r).all(|s| s.is_finite()),
            "{}",
            FX_NAMES[fx]
        );
        let level = rms(&l[secs(1.5)..]);
        let change: Vec<f32> = l.iter().zip(&dl).map(|(a, b)| a - b).collect();
        let change = db(rms(&change[secs(1.5)..])) - db(dry);
        eprintln!(
            "{:15} {:+.1} dB against dry, changes it by {change:+.1} dB, peak {:.2}",
            FX_NAMES[fx],
            db(level) - db(dry),
            peak(&l).max(peak(&r))
        );
        assert!(change > -20.0, "{} does little", FX_NAMES[fx]);
        assert!(peak(&l).max(peak(&r)) < 0.99, "{}", FX_NAMES[fx]);
        assert!(
            db(level) > db(dry) - 24.0 && db(level) < db(dry) + 12.0,
            "{}: {:.1} dB against dry",
            FX_NAMES[fx],
            db(level) - db(dry)
        );
    }
}

#[test]
fn switching_the_effect_never_clicks() {
    let mut v = solo(0, SRC_DRONE, 0);
    v[cx(0, CX_AMOUNT)] = 50.0;
    v[cx(0, CX_FX_MIX)] = 100.0;
    let ev = [(0, on(48, 0.8)), (0, on(55, 0.8))];
    let mut p = instance(SR);
    render(&mut p, &v, &ev, secs(1.5));
    // Held still, then stepping through every effect.
    let (a, _) = render(&mut p, &v, &[], secs(1.0));
    let natural = max_jump(&a);
    let mut worst = 0.0f32;
    for fx in (0..FX_NAMES.len()).chain([0, 3, 8, 1, 6, 0]) {
        v[cx(0, CX_FX)] = fx as f32;
        let (l, r) = render(&mut p, &v, &[], secs(0.25));
        assert!(l.iter().all(|s| s.is_finite()));
        worst = worst.max(max_jump(&l)).max(max_jump(&r));
    }
    eprintln!("effect changes: steepest step {worst:.4}, held {natural:.4}");
    assert!(worst < 4.0 * natural + 0.01, "{worst} vs {natural}");
}

#[test]
fn metal_and_the_ring_follow_the_key() {
    // The tuned effects change with the key played (not one fixed pitch).
    for fx in [FX_METAL, FX_RING] {
        let mut v = solo(0, SRC_SUB, 0);
        v[cx(0, CX_FX)] = fx as f32;
        v[cx(0, CX_FX_MIX)] = 100.0;
        let (a, _) = render(&mut instance(SR), &v, &[(0, on(36, 0.8))], secs(1.5));
        let (b, _) = render(&mut instance(SR), &v, &[(0, on(43, 0.8))], secs(1.5));
        let crossings = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let (ca, cb) = (crossings(&a[secs(0.5)..]), crossings(&b[secs(0.5)..]));
        eprintln!("{}: {ca} and {cb} crossings", FX_NAMES[fx]);
        assert!(ca != cb);
    }
}

// ------------------------------------------------------------- master

#[test]
fn the_new_master_stages_sound_and_stay_finite() {
    let base = {
        let mut v = solo(0, SRC_CHOIR, 0);
        v[ch(0, C_SEND_B)] = 40.0;
        v
    };
    let ev = vec![
        (0, on(48, 0.8)),
        (0, on(55, 0.8)),
        (secs(1.5), off(48)),
        (secs(1.5), off(55)),
    ];
    let (ref_l, _) = render(&mut instance(SR), &base, &ev, secs(3.0));
    let cases: [(&str, &[(usize, f32)]); 3] = [
        ("Distance", &[(DISTANCE, 80.0)]),
        ("Shimmer", &[(SHIMMER, 100.0)]),
        ("Breath", &[(BREATH, 100.0), (BREATH_RATE, 5.0)]),
    ];
    for (name, set) in cases {
        let mut v = base.clone();
        for (i, x) in set {
            v[*i] = *x;
        }
        let mut p = instance(SR);
        let (l, r) = render(&mut p, &v, &ev, secs(3.0));
        assert!(l.iter().chain(&r).all(|s| s.is_finite()), "{name}");
        assert!(peak(&l).max(peak(&r)) <= 1.0, "{name}");
        let diff: f32 = l
            .iter()
            .zip(&ref_l)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
            .sqrt();
        eprintln!("{name}: {:.1} dB, differs by {diff:.2}", db(rms(&l)));
        assert!(diff > 0.1, "{name} does nothing");
    }
}

#[test]
fn freeze_holds_the_sound_after_the_notes() {
    for mode in [1.0, 2.0] {
        let mut v = solo(0, SRC_CHOIR, 0);
        v[ch(0, C_SEND_B)] = 50.0;
        let ev = vec![(0, on(48, 0.8)), (secs(1.5), off(48))];
        // Without Freeze the choir dies; frozen while it sounds, it holds.
        let (a, _) = render(&mut instance(SR), &v, &ev, secs(8.0));
        let mut p = instance(SR);
        render(&mut p, &v, &ev[..1], secs(1.0));
        v[FREEZE] = mode;
        let (b, _) = render(&mut p, &v, &[(secs(0.5), off(48))], secs(7.0));
        let (qa, qb) = (db(rms(&a[secs(7.0)..])), db(rms(&b[secs(6.0)..])));
        eprintln!("freeze {mode}: 6 s after the note {qa:.1} dB free, {qb:.1} dB frozen");
        assert!(qb > qa + 20.0 && qb > -50.0, "{mode}");
        assert!(b.iter().all(|s| s.is_finite()));
    }
}

/// Wait for the loader (a Space room, a sample, a Resample).
fn wait_for(p: &mut NiruDamb, v: &[f32], mut done: impl FnMut(&NiruDamb) -> bool) {
    // The loader reads the values the editor and the host see.
    p.shared.apply(v, "test", false);
    let t0 = std::time::Instant::now();
    while !done(p) {
        assert!(t0.elapsed().as_secs() < 20, "the loader never answered");
        render(p, v, &[], 512);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn space_rooms_ring_on() {
    let mut base = solo(0, SRC_STRINGS, 0);
    base[ch(0, C_RELEASE)] = PARAMS[ch(0, C_RELEASE)].min;
    let ev = vec![(0, on(52, 0.8)), (secs(0.5), off(52))];
    let (dry, _) = render(&mut instance(SR), &base, &ev, secs(3.0));
    for room in 1..SPACES.len() - 1 {
        let mut v = base.clone();
        v[SPACE] = room as f32;
        v[SPACE_MIX] = 60.0;
        let mut p = instance(SR);
        // The loader builds the room; then it fades in.
        wait_for(&mut p, &v, |p| {
            !p.damb.master.x.space_busy() && p.damb.master.x.has_space()
        });
        render(&mut p, &v, &[], secs(0.3));
        let (l, r) = render(&mut p, &v, &ev, secs(3.0));
        assert!(l.iter().chain(&r).all(|s| s.is_finite()));
        let tail = db(rms(&l[secs(0.7)..secs(1.5)]));
        let tail_dry = db(rms(&dry[secs(0.7)..secs(1.5)]));
        eprintln!("{}: tail {tail:.1} dB, dry {tail_dry:.1} dB", SPACES[room]);
        assert!(tail > tail_dry + 10.0, "{}", SPACES[room]);
    }
}

// ------------------------------------------------------------- Input

#[test]
fn the_input_plays_through_a_channel() {
    for voice in 0..6 {
        let v = solo(0, SRC_INPUT, voice);
        let mut p = instance(SR);
        let (l, _) = render_input(&mut p, &v, &[], secs(1.0), 0.25, 220.0);
        let keyed = voice >= 4;
        let level = db(rms(&l[secs(0.5)..]));
        if keyed {
            assert!(level < -80.0, "voice {voice}: {level:.1} dB without a key");
            let (l, _) = render_input(&mut p, &v, &[(0, on(60, 0.9))], secs(1.0), 0.25, 220.0);
            let level = db(rms(&l[secs(0.5)..]));
            assert!(level > -30.0, "voice {voice}: {level:.1} dB with a key");
        } else {
            assert!(level > -30.0, "voice {voice}: {level:.1} dB");
        }
    }
    // No Input channel: the input is not heard.
    let v = solo(0, SRC_DRONE, 0);
    let (l, _) = render_input(&mut instance(SR), &v, &[], secs(1.0), 0.25, 220.0);
    assert!(peak(&l[secs(0.2)..]) < 1e-4);
}

#[test]
fn the_input_gate_closes_on_quiet_input() {
    let mut v = solo(0, SRC_INPUT, 0);
    v[IN_GATE] = -30.0;
    let mut p = instance(SR);
    let (l, _) = render_input(&mut p, &v, &[], secs(1.0), 0.003, 220.0);
    assert!(db(rms(&l[secs(0.5)..])) < -80.0);
    let (l, _) = render_input(&mut p, &v, &[], secs(1.0), 0.3, 220.0);
    assert!(db(rms(&l[secs(0.5)..])) > -30.0);
    // Input Gain lifts it.
    v[IN_GATE] = -80.0;
    v[IN_GAIN] = 12.0;
    let (a, _) = render_input(&mut instance(SR), &v, &[], secs(1.0), 0.02, 220.0);
    v[IN_GAIN] = 0.0;
    let (b, _) = render_input(&mut instance(SR), &v, &[], secs(1.0), 0.02, 220.0);
    let d = db(rms(&a[secs(0.5)..])) - db(rms(&b[secs(0.5)..]));
    assert!((d - 12.0).abs() < 1.5, "{d}");
}

// ------------------------------------------------------------- Resample

fn private_data() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let d = std::env::temp_dir().join(format!("nirudamb-data-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        std::env::set_var("XDG_DATA_HOME", &d);
    });
}

#[test]
fn resample_records_bars_into_a_channel_as_a_loop() {
    private_data();
    let mut v = solo(0, SRC_DRONE, 0);
    v[ch(5, C_MUTE)] = 0.0;
    v[RS_SOURCE] = 0.0; // channel 1
    v[RS_DEST] = 5.0; // into channel 6
    v[RS_BARS] = 0.0; // one bar
    let mut p = instance(SR);
    p.shared.apply(&v, "test", false);
    let tr = Transport {
        playing: true,
        tempo: 120.0,
        beats: Some(0.0),
        ..Default::default()
    };
    // Channel 1 plays; Resample is asked for.
    let mut pos = 0usize;
    let mut l = vec![0.0f32; 256];
    let mut r = vec![0.0f32; 256];
    let mut step = |p: &mut NiruDamb, notes: &[Note], pos: &mut usize| -> u64 {
        let mut t = tr;
        t.beats = Some(*pos as f64 / SR as f64 * 2.0);
        let a0 = crate::tests::alloc_count::this_thread();
        p.damb.process(&v, &t, notes, &mut l, &mut r, &mut []);
        *pos += 256;
        crate::tests::alloc_count::this_thread() - a0
    };
    let chord = [Note {
        offset: 0,
        kind: on(48, 0.8),
        channel: 0,
    }];
    step(&mut p, &chord, &mut pos);
    for _ in 0..200 {
        step(&mut p, &[], &mut pos);
    }
    p.shared.scope[scope::RS_STATE].set(live::RS_ASK);
    let t0 = std::time::Instant::now();
    let mut allocs = 0;
    let mut saw_recording = false;
    loop {
        let st = p.shared.scope[scope::RS_STATE].get();
        saw_recording |= st == live::RS_RECORDING;
        if st == live::RS_IDLE && saw_recording {
            break;
        }
        assert!(t0.elapsed().as_secs() < 30, "stuck in state {st}");
        allocs += step(&mut p, &[], &mut pos);
        if st != live::RS_RECORDING {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    assert_eq!(allocs, 0, "the audio thread allocated while resampling");
    // The loop is a WAV in the library and channel 6's sample.
    let path = p.shared.string(STR_SAMPLE + 5);
    assert!(path.contains("resampled"), "{path}");
    let w = niruaudio::wav::parse(&std::fs::read(&path).unwrap()).unwrap();
    let want = (2.0 * SR) as usize + (crate::sampler::XFADE_S * SR) as usize;
    assert_eq!(
        w.channels[0].len(),
        want,
        "one bar at 120 BPM and the crossfade"
    );
    assert!(rms(&w.channels[0]) > 1e-3, "it recorded sound");
    // Channel 6 plays it, latched, from the next bar.
    for _ in 0..((3.0 * SR) as usize / 256) {
        step(&mut p, &[], &mut pos);
    }
    assert_eq!(p.shared.get(ch(5, C_SOURCE)) as usize, SRC_SAMPLE);
    assert_eq!(p.shared.get(ch(5, C_PLAY)) as usize, 1);
    assert!(held(&p, 5) > 0.5, "channel 6 plays the loop");
}

#[test]
fn resample_can_be_cancelled() {
    private_data();
    let mut v = solo(0, SRC_DRONE, 0);
    v[RS_BARS] = 4.0;
    let mut p = instance(SR);
    p.shared.apply(&v, "test", false);
    let tr = Transport {
        playing: true,
        tempo: 120.0,
        beats: Some(0.0),
        ..Default::default()
    };
    p.shared.scope[scope::RS_STATE].set(live::RS_ASK);
    let t0 = std::time::Instant::now();
    while p.shared.scope[scope::RS_STATE].get() == live::RS_ASK {
        assert!(t0.elapsed().as_secs() < 10);
        render_blocks(&mut p, &v, &[], 256, &[256], tr);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    render_blocks(&mut p, &v, &[], secs(0.5), &[256], tr);
    p.shared.scope[scope::RS_STATE].set(live::RS_CANCEL);
    render_blocks(&mut p, &v, &[], 1024, &[256], tr);
    assert_eq!(p.shared.scope[scope::RS_STATE].get(), live::RS_IDLE);
    assert!(p.shared.string(STR_SAMPLE + 5).is_empty());
}

// ------------------------------------------------------------- Stretch

#[test]
fn stretch_moves_through_the_sample_slower() {
    // A rising sweep: stretched, the pitch half a second in is lower.
    let n = secs(1.0);
    let mut ph = 0.0f32;
    let sweep: Vec<f32> = (0..n)
        .map(|i| {
            let hz = 200.0 + 600.0 * i as f32 / n as f32;
            ph += hz / SR;
            0.5 * (std::f32::consts::TAU * ph).sin()
        })
        .collect();
    let data = std::sync::Arc::new(crate::sampler::SampleData {
        l: sweep.clone(),
        r: sweep,
        rate: SR,
        path: "sweep".into(),
        ..Default::default()
    });
    let crossings = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let mut counts = Vec::new();
    for stretch in [1.0f32, 10.0] {
        let mut v = solo(0, SRC_SAMPLE, crate::sampler::FIXED);
        v[ch(0, C_ATTACK)] = 5.0;
        v[ch(0, C_CHARACTER)] = 0.0;
        v[ch(0, C_MOTION)] = 0.0;
        v[cx(0, CX_STRETCH)] = stretch;
        let mut p = instance(SR);
        let a = p.damb.active;
        p.damb.cores[a][0].smp.data = Some(data.clone());
        let (l, _) = render(&mut p, &v, &[(0, on(60, 0.9))], secs(0.7));
        assert!(l.iter().all(|s| s.is_finite()));
        assert!(rms(&l[secs(0.4)..]) > 1e-3, "stretch {stretch} is silent");
        counts.push(crossings(&l[secs(0.5)..secs(0.7)]));
    }
    eprintln!(
        "crossings in 0.5..0.7 s: plain {}, stretched {}",
        counts[0], counts[1]
    );
    assert!(counts[1] + 20 < counts[0], "{counts:?}");
}

// ------------------------------------------------------------- routing

#[test]
fn routing_by_midi_channel_splits_keyboards() {
    let mut v = defaults();
    for c in 0..CHANNELS {
        v[ch(c, C_SOURCE)] = SRC_DRONE as f32;
        v[ch(c, C_KEY_LO)] = 0.0;
        v[ch(c, C_KEY_HI)] = 127.0;
        v[ch(c, C_MUTE)] = 0.0;
    }
    let mut p = instance(SR);
    let set = crate::ui2::ROUTE_SET;
    // Channel 1 hears MIDI 1, channel 2 MIDI 2, the rest nothing; the
    // global controls MIDI 16.
    p.shared.data_set(ROUTE_BASE, set | 1);
    p.shared.data_set(ROUTE_BASE + 1, set | 2);
    for c in 2..CHANNELS {
        p.shared.data_set(ROUTE_BASE + c, set);
    }
    p.shared.data_set(ROUTE_BASE + ROUTE_GLOBAL, set | 1 << 15);
    render_ch(&mut p, &v, &[(0, on(60, 0.8), 0)], 512);
    assert!(held(&p, 0) > 0.5 && held(&p, 1) < 0.5 && held(&p, 2) < 0.5);
    render_ch(&mut p, &v, &[(0, on(62, 0.8), 1)], 512);
    assert!(held(&p, 1) > 0.5);
    // A program change on MIDI 1 is not global; on MIDI 16 it is.
    let before = p.shared.get(PATCH);
    render_ch(&mut p, &v, &[(0, NoteKind::Program(3), 0)], 512);
    assert_eq!(p.shared.get(PATCH), before);
    render_ch(&mut p, &v, &[(0, NoteKind::Program(3), 15)], 512);
    assert_eq!(p.shared.get(PATCH), 3.0);
}

#[test]
fn a_routing_change_while_keys_are_held_leaves_nothing_stuck() {
    let mut v = defaults();
    v[ch(0, C_SOURCE)] = SRC_DRONE as f32;
    v[ch(0, C_MUTE)] = 0.0;
    let mut p = instance(SR);
    let set = crate::ui2::ROUTE_SET;
    render_ch(&mut p, &v, &[(0, on(60, 0.8), 0)], 512);
    assert!(held(&p, 0) > 0.5);
    // Channel 1 now listens to MIDI 3 only: the note-off on MIDI 1 still
    // reaches the note it started.
    p.shared.data_set(ROUTE_BASE, set | 4);
    render_ch(&mut p, &v, &[(0, off(60), 0)], 512);
    for c in 0..CHANNELS {
        assert_eq!(held(&p, c), 0.0, "channel {} holds a note", c + 1);
    }
    let _ = &mut v;
}

#[test]
fn a_pedal_triggers_a_channel() {
    let mut v = defaults();
    v[ch(2, C_SOURCE)] = SRC_DRONE as f32;
    v[ch(3, C_SOURCE)] = SRC_DRONE as f32;
    // Channels 3 and 4 only answer their triggers here (no keys).
    for c in 0..CHANNELS {
        v[ch(c, C_KEY_LO)] = 127.0;
        v[ch(c, C_KEY_HI)] = 127.0;
        v[ch(c, C_MUTE)] = 0.0;
    }
    let mut p = instance(SR);
    // Learn: channel 3 waits, CC 67 comes in.
    p.shared.scope[scope::LEARN_TRIG].set(3.0);
    render_ch(&mut p, &v, &[(0, NoteKind::Cc(67, 1.0), 0)], 512);
    assert_eq!(p.shared.scope[scope::LEARN_TRIG].get(), 0.0);
    let w = p.shared.data_get(TRIG_BASE + 2 * TRIG_WORDS);
    assert!(w >> 31 == 1 && (w >> 16) & 0x7f == 67, "{w:x}");
    // Channel 4: CC 64 (the sustain pedal), latched.
    p.shared
        .data_set(TRIG_BASE + 3 * TRIG_WORDS, crate::ui2::trigger_for_cc(64));
    p.shared
        .data_set(TRIG_BASE + 3 * TRIG_WORDS + 1, 1 << 16 | 100 << 8 | 48);
    render_ch(&mut p, &v, &[(0, NoteKind::Cc(67, 0.0), 0)], 512);
    // CC 67 pressed: channel 3 plays while held.
    render_ch(&mut p, &v, &[(0, NoteKind::Cc(67, 1.0), 0)], 512);
    assert!(held(&p, 2) > 0.5);
    render_ch(&mut p, &v, &[(0, NoteKind::Cc(67, 0.0), 0)], 512);
    assert!(held(&p, 2) < 0.5);
    // CC 64 latched: a press starts it, the release keeps it, the next
    // press stops it; channel 3 never hears it.
    render_ch(&mut p, &v, &[(0, NoteKind::Cc(64, 1.0), 0)], 512);
    render_ch(&mut p, &v, &[(0, NoteKind::Cc(64, 0.0), 0)], 512);
    assert!(held(&p, 3) > 0.5 && held(&p, 2) < 0.5);
    render_ch(&mut p, &v, &[(0, NoteKind::Cc(64, 1.0), 0)], 512);
    assert!(held(&p, 3) < 0.5);
}

// ------------------------------------------------------------- editor

#[test]
fn notes_from_the_editor_play_and_panic_stops_them() {
    let mut v = defaults();
    v[ch(0, C_SOURCE)] = SRC_DRONE as f32;
    v[ch(0, C_MUTE)] = 0.0;
    let mut p = instance(SR);
    crate::ui2::play(&p.shared, true, 60, 0.8);
    render(&mut p, &v, &[], 512);
    assert!(held(&p, 0) > 0.5);
    crate::ui2::play(&p.shared, false, 60, 0.0);
    render(&mut p, &v, &[], 512);
    assert!(held(&p, 0) < 0.5);
    crate::ui2::play(&p.shared, true, 64, 0.8);
    render(&mut p, &v, &[], 512);
    p.handoff().notes.push_panic();
    render(&mut p, &v, &[], 512);
    for c in 0..CHANNELS {
        assert_eq!(held(&p, c), 0.0);
    }
    let _ = &mut v;
}

#[test]
fn undo_and_redo_editor_edits() {
    let p = instance(SR);
    let s = &p.shared;
    let mut h = crate::undo::History::default();
    h.pull(s);
    // A drag is one step.
    s.edit(DARKNESS, 10.0, Gesture::Begin);
    s.edit(DARKNESS, 20.0, Gesture::Drag);
    s.edit(DARKNESS, 30.0, Gesture::Drag);
    s.edit(DARKNESS, 30.0, Gesture::End);
    h.pull(s);
    s.edit(ch(0, C_MUTE), 1.0, Gesture::Single);
    h.pull(s);
    assert_eq!(h.len(), (2, 0));
    assert!(h.undo(s));
    assert_eq!(s.get(ch(0, C_MUTE)), 0.0);
    assert!(h.undo(s));
    assert_eq!(s.get(DARKNESS), PARAMS[DARKNESS].default);
    assert!(!h.undo(s));
    assert!(h.redo(s));
    assert_eq!(s.get(DARKNESS), 30.0);
    // A new edit drops the redo steps.
    s.edit(MASTER, -6.0, Gesture::Single);
    h.pull(s);
    assert!(!h.redo(s));
    assert_eq!(h.len(), (2, 0));
}

// ------------------------------------------------------------- cost

#[test]
fn cost_with_the_new_effects() {
    let _alone = crate::tests::alone();
    // Every channel playing with an effect in its slot, the master's new
    // stages on and a Space room: the heaviest NIRUDAMB can be.
    let (v0, _) = {
        let t = FACTORY[1];
        let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
        (pr.values, pr.data)
    };
    let mut v = v0;
    let fx = [
        FX_GRAIN,
        FX_ABYSS,
        FX_METAL,
        FX_SPECTRAL,
        FX_REVERSE,
        FX_VOICE,
    ];
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = 0.0;
        v[cx(c, CX_FX)] = fx[c] as f32;
        v[cx(c, CX_FX_MIX)] = 60.0;
    }
    v[DISTANCE] = 40.0;
    v[SHIMMER] = 50.0;
    v[BREATH] = 30.0;
    v[SPACE] = 4.0;
    v[SPACE_MIX] = 35.0;
    let mut p = instance(SR);
    wait_for(&mut p, &v, |p| {
        !p.damb.master.x.space_busy() && p.damb.master.x.has_space()
    });
    let ev: Vec<(usize, NoteKind)> = [36u8, 43, 48, 55]
        .iter()
        .map(|k| (0, on(*k, 0.8)))
        .collect();
    render(&mut p, &v, &ev, secs(1.0));
    let secs_audio = if RELEASE_BUILD { 4.0 } else { 1.0 };
    let mut pct = f64::MAX;
    for _ in 0..3 {
        let slow = niruaudio::cost::slowdown();
        let t = niruaudio::cost::thread_cpu();
        render(&mut p, &v, &[], secs(secs_audio));
        let used = niruaudio::cost::thread_cpu() - t;
        pct = pct.min(used / secs_audio as f64 * 100.0 / slow);
    }
    eprintln!("NIRUDAMB: six channels with effects, the new master stages and a room: {pct:.2} % of a core");
    if RELEASE_BUILD {
        assert!(pct < 35.0, "{pct}");
    }
}

#[test]
#[ignore]
fn cost_per_effect() {
    for fx in 0..FX_NAMES.len() {
        let mut v = solo(0, SRC_DRONE, 0);
        v[cx(0, CX_FX)] = fx as f32;
        let mut p = instance(SR);
        render(&mut p, &v, &[(0, on(48, 0.8))], secs(1.0));
        let t = niruaudio::cost::thread_cpu();
        render(&mut p, &v, &[], secs(5.0));
        eprintln!(
            "{:15} {:.2} %",
            FX_NAMES[fx],
            (niruaudio::cost::thread_cpu() - t) / 5.0 * 100.0
        );
    }
}

// ------------------------------------------------------------- rapid

#[test]
fn rapid_switching_with_input_and_resample_stays_clean() {
    private_data();
    let len = if RELEASE_BUILD { 16.0 } else { 5.0 };
    let mut v = defaults();
    v[ch(0, C_SOURCE)] = SRC_DRONE as f32;
    v[ch(4, C_SOURCE)] = SRC_INPUT as f32;
    v[ch(4, C_LEVEL)] = -12.0;
    v[RS_SOURCE] = 6.0; // master
    v[RS_DEST] = 5.0;
    v[RS_BARS] = 0.0;
    let mut p = instance(SR);
    p.shared.apply(&v, "test", false);
    let tr = Transport {
        playing: true,
        tempo: 110.0,
        beats: Some(0.0),
        ..Default::default()
    };
    let n = secs(len);
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    let mut allocs = 0;
    let mut k = 0usize;
    let mut pos = 0;
    let mut notes: Vec<Note> = Vec::with_capacity(16);
    let mut asked = false;
    while pos < n {
        let end = (pos + 256).min(n);
        // The input: a voice-like tone.
        for i in pos..end {
            let s = 0.2 * (std::f32::consts::TAU * 196.0 * i as f32 / SR).sin();
            l[i] = s;
            r[i] = s;
        }
        notes.clear();
        if pos % secs(0.17) < 256 {
            let key = 40 + (k % 24) as u8;
            notes.push(Note {
                offset: 0,
                kind: on(key, 0.8),
                channel: 0,
            });
            notes.push(Note {
                offset: 128,
                kind: off(40 + ((k + 23) % 24) as u8),
                channel: 0,
            });
            match k % 5 {
                0 => v[cx(0, CX_FX)] = (k / 5 % FX_NAMES.len()) as f32,
                1 => v[ch(4, C_VOICE)] = (k % 6) as f32,
                2 => notes.push(Note {
                    offset: 64,
                    kind: NoteKind::Program((k / 5 % 4) as u8),
                    channel: 0,
                }),
                3 => v[FREEZE] = (k % 3) as f32,
                _ => v[SCENE] = (k % 8) as f32,
            }
            k += 1;
        }
        if !asked && pos > secs(1.0) {
            p.shared.scope[scope::RS_STATE].set(live::RS_ASK);
            asked = true;
        }
        let mut t = tr;
        t.beats = Some(pos as f64 / SR as f64 * 110.0 / 60.0);
        let a0 = crate::tests::alloc_count::this_thread();
        p.damb
            .process(&v, &t, &notes, &mut l[pos..end], &mut r[pos..end], &mut []);
        allocs += crate::tests::alloc_count::this_thread() - a0;
        pos = end;
        if pos % 4096 == 0 {
            // Let the loader work as it would in real time.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    assert_eq!(allocs, 0, "the audio path allocated {allocs} times");
    assert!(l.iter().chain(&r).all(|s| s.is_finite()));
    assert!(peak(&l).max(peak(&r)) <= 1.0);
    // The resampled loop is in (it plays latched), then everything off:
    // no note stays.
    let t0 = std::time::Instant::now();
    while p.shared.scope[scope::RS_STATE].get() != live::RS_IDLE {
        assert!(t0.elapsed().as_secs() < 30, "Resample never finished");
        render(&mut p, &v, &[], 4096);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    render(&mut p, &v, &[], secs(3.0));
    let mut tail = vec![0.0f32; 4096];
    let mut tail_r = vec![0.0f32; 4096];
    // (The last key is still held: a panic lets it go.)
    p.damb.panic_pending = true;
    v = defaults();
    for _ in 0..(40.0 * SR / 4096.0) as usize {
        p.damb.process(
            &v,
            &Transport::default(),
            &[],
            &mut tail,
            &mut tail_r,
            &mut [],
        );
        tail.fill(0.0);
        tail_r.fill(0.0);
    }
    for c in 0..CHANNELS {
        assert_eq!(held(&p, c), 0.0, "channel {} holds a note", c + 1);
    }
}

#[test]
fn the_starting_room_is_made_with_the_instance() {
    for (i, text) in FACTORY.iter().enumerate() {
        let pr = niruaudio::preset::parse_preset(&PARAMS, text, true);
        let room = pr.values[SPACE] as usize;
        if !(1..=4).contains(&room) {
            continue;
        }
        let shared = niruaudio::plugin::new_shared::<NiruDamb>();
        shared.apply(&pr.values, &pr.name, false);
        let mut p = NiruDamb::new(SR, 1024, shared);
        p.damb.standalone = false;
        assert!(
            p.damb.hand_rooms() & (1 << (room - 1)) != 0,
            "{i} {}",
            pr.name
        );
        let v = pr.values.clone();
        render(&mut p, &v, &[], 512);
        assert!(
            p.damb.master.x.has_space() || p.damb.master.x.space_busy(),
            "{}",
            pr.name
        );
    }
}

/// 1.6.3: an offline render that starts right after the plugin is made
/// (a project just opened, a Space room in its settings) is the same
/// every time: it waits for the loader's room instead of playing dry for
/// however many blocks the loader took.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let mut v = solo(0, SRC_STRINGS, 0);
    v[SPACE] = 2.0;
    v[SPACE_MIX] = 60.0;
    let take = |pause_ms: u64| {
        let mut p = instance(SR);
        std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        // The project's settings after the plugin was made.
        p.shared.apply(&v, "test", false);
        let t = Transport {
            offline: true,
            playing: true,
            tempo: 120.0,
            ..Default::default()
        };
        let mut out = Vec::new();
        for k in 0..120 {
            let mut l = vec![0.0f32; 256];
            let mut r = vec![0.0f32; 256];
            let notes = [Note {
                offset: 0,
                kind: on(52, 0.8),
                channel: 0,
            }];
            let ns: &[Note] = if k == 0 { &notes } else { &[] };
            p.damb.process(&v, &t, ns, &mut l, &mut r, &mut []);
            out.extend(l);
            out.extend(r);
        }
        out
    };
    let a = take(0);
    assert!(peak(&a) > 1e-3, "it plays");
    for pause in [0, 3, 60] {
        let b = take(pause);
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "two offline renders differ"
        );
    }
}

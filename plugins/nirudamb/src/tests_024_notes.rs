//! 0.24: All Notes Off (CC 123) is a note-off for every note, with the
//! normal release (held, sustained and latched notes alike); All Sound Off
//! (CC 120) stays the hard stop of every voice and tail.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::tests::instance;
use crate::tests_fix::patch;
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;
const CHORD: [u8; 5] = [48, 55, 60, 63, 67];

fn secs(s: f64) -> usize {
    (s * SR as f64) as usize
}

fn host(bpm: f64, beats: f64) -> Transport {
    Transport {
        offline: false,
        playing: true,
        tempo: bpm,
        beats: Some(beats),
        tsig: None,
        bar_start: None,
    }
}

fn ev(kind: NoteKind) -> Note {
    Note {
        offset: 0,
        kind,
        channel: 0,
    }
}

fn on(key: u8) -> Note {
    ev(NoteKind::On { key, velocity: 0.9 })
}

fn off(key: u8) -> Note {
    ev(NoteKind::Off { key, velocity: 0.0 })
}

fn cc(num: u8, value: u8) -> Note {
    Note::from_midi(0, [0xb0, num, value]).unwrap()
}

/// Render `n` samples from `pos0` in 256-sample blocks, `events` at the
/// start: the main out (left) and the six channel outs summed (left), so
/// the voices can be heard apart from the master's tails.
fn play(
    p: &mut NiruDamb,
    v: &[f32],
    events: &[Note],
    pos0: usize,
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    let bpm = v[TEMPO] as f64;
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut voices = vec![0.0; n];
    let mut a = vec![[vec![0.0f32; 256], vec![0.0f32; 256]]; 7];
    let mut pos = 0;
    while pos < n {
        let end = (pos + 256).min(n);
        let e: &[Note] = if pos == 0 { events } else { &[] };
        let t = host(bpm, (pos0 + pos) as f64 / SR as f64 * bpm / 60.0);
        let len = end - pos;
        for [x, y] in a.iter_mut() {
            x.fill(0.0);
            y.fill(0.0);
        }
        let mut aux: Vec<(&mut [f32], &mut [f32])> = a
            .iter_mut()
            .map(|[x, y]| (&mut x[..len], &mut y[..len]))
            .collect();
        p.damb
            .process(v, &t, e, &mut l[pos..end], &mut r[pos..end], &mut aux);
        for (x, _) in aux.iter() {
            for i in 0..len {
                voices[pos + i] += x[i];
            }
        }
        pos = end;
    }
    (l, voices)
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

/// Cathedral Breath with every channel on its own output, `setup` applied,
/// the chord held for two seconds (then `before` sent).
fn chord(setup: impl Fn(&mut Vec<f32>), before: &[Note]) -> (NiruDamb, Vec<f32>) {
    let mut p = instance(SR);
    let mut v = patch(&p, "Cathedral Breath");
    for c in 0..CHANNELS {
        v[ch(c, C_OUT)] = 1.0;
    }
    setup(&mut v);
    let mut first: Vec<Note> = before.to_vec();
    first.extend(CHORD.iter().map(|k| on(*k)));
    let (_, voices) = play(&mut p, &v, &first, 0, secs(2.0));
    assert!(peak(&voices[secs(1.5)..]) > 1e-3, "the chord sounds");
    (p, v)
}

fn all_keys_up() -> Vec<Note> {
    CHORD.iter().map(|k| off(*k)).collect()
}

fn close(a: &[f32], b: &[f32], what: &str) {
    let scale = peak(a).max(peak(b)).max(1e-6);
    let diff = a
        .iter()
        .zip(b)
        .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
    assert!(
        diff <= scale * 1e-3,
        "{what}: differs by {diff} (peak {scale})"
    );
}

#[test]
fn all_notes_off_is_a_note_off_for_every_key() {
    // Reference: the keys let go one by one. CC 123 must sound the same:
    // the voices go into their own release, nothing is cut.
    let (mut a, va) = chord(|_| {}, &[]);
    let (mut b, vb) = chord(|_| {}, &[]);
    let (main_a, voices_a) = play(&mut a, &va, &all_keys_up(), secs(2.0), secs(3.0));
    let (main_b, voices_b) = play(&mut b, &vb, &[cc(123, 0)], secs(2.0), secs(3.0));
    close(
        &voices_a,
        &voices_b,
        "channel outs after CC 123 against note-offs",
    );
    // The master's own motion follows the playing and may differ a little,
    // so the main out is only heard ringing.
    assert!(peak(&main_a[secs(0.5)..]) > 1e-3 && peak(&main_b[secs(0.5)..]) > 1e-3);
    // The release is heard: 50 ms on, the voices still sound.
    assert!(
        rms(&voices_b[secs(0.05)..secs(0.15)]) > 1e-4,
        "the voices were cut instead of released"
    );
}

#[test]
fn all_notes_off_on_the_kit_path_too() {
    // A host whose wrapper sends NoteKind::AllOff { sound: false }.
    let (mut a, va) = chord(|_| {}, &[]);
    let (mut b, vb) = chord(|_| {}, &[]);
    let (_, voices_a) = play(&mut a, &va, &all_keys_up(), secs(2.0), secs(1.0));
    let (_, voices_b) = play(
        &mut b,
        &vb,
        &[ev(NoteKind::AllOff { sound: false })],
        secs(2.0),
        secs(1.0),
    );
    close(
        &voices_a,
        &voices_b,
        "AllOff { sound: false } against note-offs",
    );
}

#[test]
fn all_notes_off_releases_sustained_notes() {
    // Sustain held, keys up: the notes go on. CC 123 then releases them
    // as the pedal coming up would.
    let (mut a, va) = chord(|_| {}, &[cc(64, 127)]);
    let (mut b, vb) = chord(|_| {}, &[cc(64, 127)]);
    let (_, held) = play(&mut a, &va, &all_keys_up(), secs(2.0), secs(0.5));
    play(&mut b, &vb, &all_keys_up(), secs(2.0), secs(0.5));
    assert!(rms(&held[secs(0.3)..]) > 1e-3, "the pedal holds the notes");
    let (_, voices_a) = play(&mut a, &va, &[cc(64, 0)], secs(2.5), secs(2.0));
    let (_, voices_b) = play(&mut b, &vb, &[cc(123, 0)], secs(2.5), secs(2.0));
    close(&voices_a, &voices_b, "CC 123 against the pedal coming up");
}

#[test]
fn all_notes_off_releases_latched_notes() {
    let latch = |v: &mut Vec<f32>| {
        for c in 0..CHANNELS {
            v[ch(c, C_PLAY)] = 1.0;
        }
    };
    let (mut a, va) = chord(latch, &[]);
    let (mut b, vb) = chord(latch, &[]);
    play(&mut a, &va, &all_keys_up(), secs(2.0), secs(0.5));
    play(&mut b, &vb, &all_keys_up(), secs(2.0), secs(0.5));
    let (_, latched) = play(&mut a, &va, &[], secs(2.5), secs(3.0));
    let (_, released) = play(&mut b, &vb, &[cc(123, 0)], secs(2.5), secs(3.0));
    assert!(rms(&latched[secs(2.5)..]) > 1e-3, "latched notes go on");
    assert!(
        rms(&released[secs(0.05)..secs(0.15)]) > 1e-4,
        "released, not cut"
    );
    assert!(
        rms(&released[secs(2.5)..]) < rms(&latched[secs(2.5)..]) * 0.1,
        "the latched notes end: {} against {}",
        rms(&released[secs(2.5)..]),
        rms(&latched[secs(2.5)..])
    );
}

#[test]
fn all_sound_off_cuts_voices_and_tails_where_notes_off_releases() {
    let (mut a, va) = chord(|_| {}, &[]);
    let (mut b, vb) = chord(|_| {}, &[]);
    let (main_a, voices_a) = play(&mut a, &va, &[cc(120, 0)], secs(2.0), secs(1.0));
    let (main_b, voices_b) = play(&mut b, &vb, &[cc(123, 0)], secs(2.0), secs(1.0));
    let fade = secs(0.02);
    assert!(
        peak(&voices_a[fade..]) < 1e-6,
        "CC 120: voices silent after 20 ms"
    );
    assert!(
        peak(&main_a[fade..]) < 1e-6,
        "CC 120: tails silent after 20 ms"
    );
    assert!(
        rms(&voices_b[fade..secs(0.15)]) > 1e-4,
        "CC 123: voices release"
    );
    assert!(peak(&main_b[secs(0.5)..]) > 1e-3, "CC 123: tails ring");
}

#[test]
fn plays_again_after_all_notes_off() {
    let (mut p, v) = chord(|_| {}, &[]);
    play(&mut p, &v, &[cc(123, 0)], secs(2.0), secs(4.0));
    let (_, voices) = play(&mut p, &v, &[on(60)], secs(6.0), secs(1.5));
    assert!(peak(&voices[secs(1.0)..]) > 1e-3, "a new note plays");
}

#[test]
fn a_new_pitch_or_source_under_held_keys_leaves_no_note_hanging() {
    // 0.24: a pitch or source change inside one engine (drone to metal)
    // sent the old notes' releases to a slot that engine never plays, so
    // they hung for ever after the keys came up.
    for change in [C_PITCH, C_SOURCE] {
        let mut p = instance(SR);
        let mut v = patch(&p, "Cathedral Breath");
        for c in 0..CHANNELS {
            v[ch(c, C_OUT)] = 1.0;
            v[ch(c, C_SOURCE)] = SRC_DRONE as f32;
            v[ch(c, C_PLAY)] = 0.0;
            v[ch(c, C_RELEASE)] = 200.0;
        }
        let ev: Vec<Note> = CHORD.iter().map(|k| on(*k)).collect();
        play(&mut p, &v, &ev, 0, secs(1.0));
        for c in 0..CHANNELS {
            if change == C_PITCH {
                v[ch(c, C_PITCH)] += 5.0;
            } else {
                v[ch(c, C_SOURCE)] = SRC_METAL as f32;
            }
        }
        play(&mut p, &v, &[], secs(1.0), secs(1.0));
        let (_, voices) = play(&mut p, &v, &all_keys_up(), secs(2.0), secs(12.0));
        assert!(
            peak(&voices[secs(10.0)..]) < 1e-4,
            "change {change}: still {:.0} dBFS ten seconds after the keys came up",
            20.0 * peak(&voices[secs(10.0)..]).max(1e-9).log10()
        );
    }
}

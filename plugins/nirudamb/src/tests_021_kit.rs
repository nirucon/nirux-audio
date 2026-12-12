//! 0.21: All Sound Off (CC 120) is a hard stop, All Notes Off (CC 123)
//! lets the tails ring; a MIDI learn on the audio thread marks the
//! project changed without a lock.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::tests::{defaults, instance};
use crate::tests_fix::patch;
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;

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

fn on(key: u8) -> Note {
    Note {
        offset: 0,
        kind: NoteKind::On { key, velocity: 0.9 },
        channel: 0,
    }
}

/// Render `n` samples from `pos0` in 256-sample blocks, `ev` at the start;
/// main out and the six channel outs summed.
fn play(
    p: &mut NiruDamb,
    v: &[f32],
    ev: &[Note],
    pos0: usize,
    n: usize,
) -> (Vec<f32>, Vec<f32>, f32) {
    let bpm = v[TEMPO] as f64;
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut aux_peak = 0.0f32;
    let mut a = vec![[vec![0.0f32; 256], vec![0.0f32; 256]]; 7];
    let mut pos = 0;
    while pos < n {
        let end = (pos + 256).min(n);
        let e: &[Note] = if pos == 0 { ev } else { &[] };
        let t = host(bpm, (pos0 + pos) as f64 / SR as f64 * bpm / 60.0);
        let len = end - pos;
        let mut aux: Vec<(&mut [f32], &mut [f32])> = a
            .iter_mut()
            .map(|[x, y]| (&mut x[..len], &mut y[..len]))
            .collect();
        p.damb
            .process(v, &t, e, &mut l[pos..end], &mut r[pos..end], &mut aux);
        for (x, y) in aux.iter() {
            for i in 0..len {
                aux_peak = aux_peak.max(x[i].abs()).max(y[i].abs());
            }
        }
        pos = end;
    }
    (l, r, aux_peak)
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()))
}

/// A patch with long tails playing a chord for three seconds.
fn ringing() -> (NiruDamb, Vec<f32>) {
    let mut p = instance(SR);
    let mut v = patch(&p, "Cathedral Breath");
    // Every channel heard on its own output too.
    for c in 0..CHANNELS {
        v[ch(c, C_OUT)] = 1.0;
    }
    let chord: Vec<Note> = [48, 55, 60, 63, 67].iter().map(|k| on(*k)).collect();
    let (l, _, _) = play(&mut p, &v, &chord, 0, secs(3.0));
    assert!(peak(&l[secs(2.5)..]) > 1e-3, "the chord sounds");
    (p, v)
}

fn cc(num: u8) -> Note {
    Note::from_midi(0, [0xb0, num, 0]).unwrap()
}

#[test]
fn all_notes_off_lets_the_tails_ring() {
    let (mut p, v) = ringing();
    let (l, r, _) = play(&mut p, &v, &[cc(123)], secs(3.0), secs(1.0));
    let tail = peak(&l[secs(0.5)..]).max(peak(&r[secs(0.5)..]));
    assert!(
        tail > 1e-3,
        "the reverb still rings half a second later: {:.0} dBFS",
        20.0 * tail.max(1e-9).log10()
    );
}

#[test]
fn all_sound_off_stops_everything_at_once_without_a_click() {
    let (mut p, v) = ringing();
    // The steepest step of the sound just before, for the click check.
    let (pre_l, _, _) = play(&mut p, &v, &[], secs(3.0), secs(0.05));
    let before = max_step(&pre_l);
    let (l, r, aux) = play(&mut p, &v, &[cc(120)], secs(3.05), secs(3.0));
    let fade = secs(0.02);
    assert!(
        max_step(&l[..fade]) <= before * 1.5 + 1e-4,
        "the stop clicks: step {} against {before}",
        max_step(&l[..fade])
    );
    let after = peak(&l[fade..]).max(peak(&r[fade..]));
    assert!(
        after < 1e-6,
        "still sounding 20 ms after CC 120: {:.0} dBFS",
        20.0 * after.max(1e-9).log10()
    );
    assert!(aux < 2.0, "{aux}");
    let (_, _, aux_after) = play(&mut p, &v, &[], secs(6.05), secs(0.5));
    assert!(aux_after < 1e-6, "channel outputs silent: {aux_after}");
    // It plays again at once.
    let (l2, _, _) = play(&mut p, &v, &[on(60)], secs(6.55), secs(2.0));
    assert!(peak(&l2[secs(1.0)..]) > 1e-3, "plays after the stop");
}

#[test]
fn all_sound_off_on_the_controller_path_too() {
    // A host that sends the controller itself (NoteKind::Cc) is handled
    // the same way.
    let (mut p, v) = ringing();
    let ev = [Note {
        offset: 0,
        kind: NoteKind::Cc(120, 0.0),
        channel: 0,
    }];
    let (l, _, _) = play(&mut p, &v, &ev, secs(3.0), secs(0.5));
    assert!(peak(&l[secs(0.02)..]) < 1e-6);
}

#[test]
fn a_midi_learn_marks_the_project_changed_without_a_lock() {
    let mut p = instance(SR);
    let v = defaults();
    play(&mut p, &v, &[], 0, 512);
    p.shared.mark_preset("Init");
    assert!(!p.shared.modified());
    // The editor armed a learn of Darkness; the controller arrives.
    p.shared.scope[damb::scope::LEARN].set(DARKNESS as f32 + 1.0);
    let ev = [Note {
        offset: 0,
        kind: NoteKind::Cc(21, 0.5),
        channel: 0,
    }];
    play(&mut p, &v, &ev, 512, 512);
    assert!(p.shared.modified(), "the unsaved mark shows");
    assert!(p.shared.take_rt_request(), "the wrapper asks the host");
    assert!(p.shared.take_dirty(), "the main thread tells the host");
}

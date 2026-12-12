//! 0.21: KEY (global harmony) and RITUAL (the self-evolving performance).
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::damb::{scope, Damb};
use crate::harmony::Scale;
use crate::tests::{alloc_count, defaults};

/// An instance with 0.22's register (none): these tests pin KEY and
/// RITUAL as 0.21 made them (REGISTER has its own, tests_023_reg.rs).
fn instance(sr: f32) -> NiruDamb {
    let p = crate::tests::instance(sr);
    crate::register::Defaults::NEUTRAL.to_scope(&p.shared.scope);
    p
}
use crate::tests_fix::patch;
use niruaudio::plugin::{Note, NoteKind, Transport};

const SR: f32 = 48000.0;

fn secs(s: f64) -> usize {
    (s * SR as f64) as usize
}

fn note(kind: NoteKind) -> Note {
    Note {
        offset: 0,
        kind,
        channel: 0,
    }
}

fn on(key: u8) -> Note {
    note(NoteKind::On { key, velocity: 0.8 })
}

fn off(key: u8) -> Note {
    note(NoteKind::Off { key, velocity: 0.0 })
}

fn host(bpm: f64, beats: f64, playing: bool) -> Transport {
    Transport {
        offline: false,
        playing,
        tempo: bpm,
        beats: Some(beats),
        ..Default::default()
    }
}

/// A host session: `n` samples at `bpm` from beat `*b`, 256-sample blocks,
/// `notes` in the first block.
fn play(p: &mut NiruDamb, v: &[f32], notes: &[Note], n: usize, bpm: f64, b: &mut f64) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let mut done = 0;
    while done < n {
        let len = 256.min(n - done);
        let t = host(bpm, *b, true);
        let ev: &[Note] = if done == 0 { notes } else { &[] };
        p.damb
            .process(v, &t, ev, &mut l[..len], &mut r[..len], &mut []);
        out.extend_from_slice(&l[..len]);
        done += len;
        *b += len as f64 * bpm / 60.0 / SR as f64;
    }
    out
}

/// The keys sounding on channel `c` (the active core).
fn sounding(p: &NiruDamb, c: usize) -> Vec<u8> {
    let chn = &p.damb.cores[p.damb.active][c];
    (0..128u8).filter(|k| chn.sounding[*k as usize]).collect()
}

/// Only channel 1 plays (a drone), long attack and release out of the way.
fn one_channel() -> Vec<f32> {
    let mut v = defaults();
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = if c == 0 { 0.0 } else { 1.0 };
    }
    v[ch(0, C_ATTACK)] = 20.0;
    v[ch(0, C_RELEASE)] = 50.0;
    v
}

fn key(v: &mut [f32], on: f32, root: usize, mode: usize) {
    v[K_ON] = on;
    v[K_ROOT] = root as f32;
    v[K_MODE] = mode as f32;
}

fn all_counts_zero(p: &NiruDamb) -> bool {
    p.damb.nmap.count.iter().all(|c| c.iter().all(|n| *n == 0))
}

#[test]
fn key_off_leaves_every_key_as_it_was() {
    let mut p = instance(SR);
    let v = one_channel();
    let mut b = 0.0;
    play(&mut p, &v, &[on(61), on(66)], 2400, 120.0, &mut b);
    assert_eq!(sounding(&p, 0), vec![61, 66]);
    play(&mut p, &v, &[off(61), off(66)], 2400, 120.0, &mut b);
    assert!(all_counts_zero(&p));
}

#[test]
fn snap_and_ignore_put_keys_in_the_key() {
    // D phrygian: D Eb F G A Bb C.
    let mut p = instance(SR);
    let mut v = one_channel();
    key(&mut v, 1.0, 2, 2);
    let mut b = 0.0;
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    play(&mut p, &v, &[on(64), on(66), on(71)], 2400, 120.0, &mut b);
    assert_eq!(sounding(&p, 0), vec![63, 65, 70]);
    play(
        &mut p,
        &v,
        &[off(64), off(66), off(71)],
        secs(0.5),
        120.0,
        &mut b,
    );
    assert!(all_counts_zero(&p));
    assert!(sounding(&p, 0).is_empty() || p.damb.cores[0][0].held_count() == 0);
    // Ignore: off-scale keys play nothing, scale keys play.
    let mut p = instance(SR);
    v[K_ON] = 2.0;
    let mut b = 0.0;
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    play(&mut p, &v, &[on(64), on(65)], 2400, 120.0, &mut b);
    assert_eq!(sounding(&p, 0), vec![65]);
}

#[test]
fn two_keys_on_one_note_hold_it_until_both_are_up() {
    let mut p = instance(SR);
    let mut v = one_channel();
    key(&mut v, 1.0, 2, 2);
    let mut b = 0.0;
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    // Eb (63) is in the key; E (64) snaps down to it.
    play(&mut p, &v, &[on(63), on(64)], 2400, 120.0, &mut b);
    assert_eq!(sounding(&p, 0), vec![63]);
    assert_eq!(p.damb.nmap.count[0][63], 2);
    play(&mut p, &v, &[off(63)], 2400, 120.0, &mut b);
    assert_eq!(sounding(&p, 0), vec![63], "still held by E");
    play(&mut p, &v, &[off(64)], secs(0.3), 120.0, &mut b);
    assert!(all_counts_zero(&p));
    assert!(!p.damb.cores[0][0].sounding[63] || p.damb.cores[0][0].held_count() == 0);
}

#[test]
fn chord_mode_plays_a_voicing_from_the_mode() {
    let mut p = instance(SR);
    let mut v = one_channel();
    key(&mut v, 1.0, 2, 0); // D aeolian
    v[K_CHORD] = 2.0; // Triad
    let mut b = 0.0;
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    play(&mut p, &v, &[on(62)], 2400, 120.0, &mut b);
    assert_eq!(sounding(&p, 0), vec![62, 65, 69]);
    // Changing the voicing while it is held moves the held notes.
    v[K_CHORD] = 7.0; // Abyss: octave below, key, fifth
    play(&mut p, &v, &[], 2400, 120.0, &mut b);
    assert_eq!(p.damb.nmap.count[0][50], 1);
    assert_eq!(p.damb.nmap.count[0][65], 0);
    play(&mut p, &v, &[off(62)], secs(0.3), 120.0, &mut b);
    assert!(all_counts_zero(&p));
}

#[test]
fn a_channel_with_pitch_still_lands_in_the_key() {
    let mut p = instance(SR);
    let mut v = one_channel();
    key(&mut v, 1.0, 2, 0); // D aeolian: D E F G A Bb C
    v[ch(0, C_PITCH)] = 24.0 + 7.0; // a fifth up
    let mut b = 0.0;
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    // G# (56) is heard as D# (63): snapped down to D (62), sent as G (55).
    play(&mut p, &v, &[on(56)], 2400, 120.0, &mut b);
    assert_eq!(sounding(&p, 0), vec![55]);
}

#[test]
fn harmonic_drift_moves_the_chord_and_leaves_nothing_stuck() {
    let mut p = instance(SR);
    let mut v = one_channel();
    key(&mut v, 1.0, 9, 2); // A phrygian
    v[K_DRIFT] = 100.0;
    v[ch(0, C_PLAY)] = 1.0; // latch
    let sc = Scale::new(9, 2);
    let mut b = 0.0;
    play(&mut p, &v, &[], 256, 240.0, &mut b);
    play(&mut p, &v, &[on(57), on(64)], 2400, 240.0, &mut b);
    let mut seen = std::collections::BTreeSet::new();
    // 240 BPM: a move may come every 8 bars (8 s).
    for _ in 0..40 {
        play(&mut p, &v, &[], secs(2.0), 240.0, &mut b);
        let s = sounding(&p, 0);
        let counted: Vec<u8> = (0..128u8)
            .filter(|k| p.damb.nmap.count[0][*k as usize] > 0)
            .collect();
        for k in &counted {
            assert!(sc.contains(*k as i32), "{k} not in the key");
        }
        seen.insert(counted.clone());
        let _ = s;
    }
    assert!(seen.len() > 1, "the drift never moved: {seen:?}");
    play(&mut p, &v, &[off(57), off(64)], secs(0.2), 240.0, &mut b);
    assert!(all_counts_zero(&p));
}

#[test]
fn pulse_voices_with_a_pitch_follow_the_key() {
    let mut p = instance(SR);
    let mut v = defaults();
    let mut b = 0.0;
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert!(p.damb.pulse.key.is_none());
    key(&mut v, 1.0, 4, 3);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert_eq!(p.damb.pulse.key, Some(Scale::new(4, 3)));
}

// ------------------------------------------------------------ RITUAL

/// A patch with four stored scenes from quiet to full, RITUAL on.
fn ritual_patch(p: &NiruDamb, activity: f32) -> Vec<f32> {
    let mut v = defaults();
    let levels: [&[usize]; 4] = [&[0, 1], &[0, 1, 2], &[0, 1, 2, 3], &[0, 1, 2, 3, 4, 5]];
    for (s, on) in levels.iter().enumerate() {
        for c in 0..CHANNELS {
            v[ch(c, C_MUTE)] = if on.contains(&c) { 0.0 } else { 1.0 };
            v[ch(c, C_ATTACK)] = 300.0;
            v[ch(c, C_RELEASE)] = 1500.0;
        }
        p.shared.apply(&v, "ritual test", false);
        Damb::store_scene(&p.shared, s);
    }
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = if c < 2 { 0.0 } else { 1.0 };
    }
    p.shared.apply(&v, "ritual test", false);
    v[R_ON] = 1.0;
    v[R_ACTIVITY] = activity;
    v[R_LENGTH] = 0.0; // 10 minutes
    v[R_ARC] = 0.0; // rise
    v[K_DRIFT] = 60.0;
    v
}

/// What the ritual decided at each phrase.
fn ritual_line(p: &mut NiruDamb, v: &[f32], seconds: f64) -> Vec<(u64, crate::ritual::State)> {
    let mut line = Vec::new();
    let mut b = 0.0;
    let blocks = secs(seconds) / 256;
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    for _ in 0..blocks {
        p.damb
            .process(v, &host(240.0, b, true), &[], &mut l, &mut r, &mut []);
        b += 256.0 * 240.0 / 60.0 / SR as f64;
        let k = p.damb.rit.k;
        if line.last().map(|x: &(u64, _)| x.0) != Some(k) {
            line.push((k, p.damb.rit.st));
        }
    }
    line
}

#[test]
fn ritual_repeats_with_its_seed_and_follows_a_jump() {
    let mut a = instance(SR);
    let v = ritual_patch(&a, 90.0);
    let la = ritual_line(&mut a, &v, 120.0);
    let mut b = instance(SR);
    let vb = ritual_patch(&b, 90.0);
    let lb = ritual_line(&mut b, &vb, 120.0);
    assert_eq!(la, lb);
    assert!(la.len() >= 25, "{}", la.len());
    let changes = la.windows(2).filter(|w| !w[0].1.sounds_as(&w[1].1)).count();
    assert!(changes >= 5, "only {changes} changes");
    // Another seed, another ritual.
    let mut c = instance(SR);
    let mut vc = ritual_patch(&c, 90.0);
    vc[R_SEED] = 9.0;
    let lc = ritual_line(&mut c, &vc, 120.0);
    assert_ne!(la, lc);
    // A host that starts in the middle lands on the same phrase state.
    let mut d = instance(SR);
    let vd = ritual_patch(&d, 90.0);
    let mid = la[17];
    let beat = mid.0 as f64 * 16.0 + 1.0; // 4 bars of 4/4 a phrase
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    d.damb
        .process(&vd, &host(240.0, beat, true), &[], &mut l, &mut r, &mut []);
    assert_eq!(d.damb.rit.k, mid.0);
    assert_eq!(d.damb.rit.st, mid.1);
}

#[test]
fn ritual_waits_while_the_host_is_stopped() {
    let mut p = instance(SR);
    let v = ritual_patch(&p, 50.0);
    let mut b = 0.0;
    play(&mut p, &v, &[], secs(5.0), 240.0, &mut b);
    assert!(p.damb.rit.active);
    let pos = p.damb.rit.pos;
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    for _ in 0..600 {
        p.damb
            .process(&v, &host(240.0, b, false), &[], &mut l, &mut r, &mut []);
    }
    assert!(!p.damb.rit.active);
    assert_eq!(p.damb.rit.pos, pos);
    // Its fades go back to full while it waits.
    for i in 0..crate::ritual::TARGETS {
        assert!((p.damb.rit.ramps[i].at(p.damb.rit.clock) - 1.0).abs() < 1e-6);
    }
}

#[test]
fn the_app_runs_its_own_ritual_clock() {
    let mut p = instance(SR);
    p.damb.standalone = true;
    let v = ritual_patch(&p, 50.0);
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    for _ in 0..secs(3.0) / 256 {
        p.damb
            .process(&v, &Transport::default(), &[], &mut l, &mut r, &mut []);
    }
    assert!(p.damb.rit.active);
    // 3 s at the patch's own 70 BPM.
    let want = 3.0 * 70.0 / 60.0;
    assert!((p.damb.rit.pos - want).abs() < 0.05, "{}", p.damb.rit.pos);
}

#[test]
fn a_hand_on_a_strip_or_a_scene_comes_first() {
    let mut p = instance(SR);
    let mut v = ritual_patch(&p, 100.0);
    let mut b = 0.0;
    play(&mut p, &v, &[], secs(8.0), 240.0, &mut b);
    // A fader moved by hand: that channel comes in (whatever RITUAL had)
    // and stays in for two phrases.
    v[ch(3, C_LEVEL)] = -3.0;
    play(&mut p, &v, &[], secs(2.0), 240.0, &mut b);
    let clock = p.damb.rit.clock;
    assert!((p.damb.rit.ramps[3].at(clock) - 1.0).abs() < 1e-6);
    // A scene chosen by hand: RITUAL keeps it for two phrases.
    v[SCENE] = 3.0;
    play(&mut p, &v, &[], 256, 240.0, &mut b);
    for _ in 0..30 {
        play(&mut p, &v, &[], secs(0.25), 240.0, &mut b);
        assert_eq!(p.damb.vals[SCENE] as usize, 3);
    }
}

#[test]
fn ritual_fades_glide_and_its_notes_end_with_it() {
    let _alone = crate::tests::alone();
    let mut p = instance(SR);
    let mut v = ritual_patch(&p, 100.0);
    v[R_PLAY] = 2.0; // chord
    v[K_ROOT] = 2.0;
    v[K_MODE] = 2.0;
    let mut b = 0.0;
    let warm = play(&mut p, &v, &[], secs(1.0), 240.0, &mut b);
    assert!(warm.iter().all(|x| x.is_finite()));
    // It holds notes in the key on the channels.
    let sc = Scale::new(2, 2);
    let held: Vec<u8> = (0..128u8)
        .filter(|k| p.damb.nmap.count[0][*k as usize] > 0)
        .collect();
    assert!(!held.is_empty());
    assert!(held.iter().all(|k| sc.contains(*k as i32)), "{held:?}");
    // No allocation and no jump in the fade gains for two minutes of
    // phrases, scene morphs and fades.
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let mut allocs = 0;
    let mut max_step = 0.0f32;
    let mut last = [1.0f32; 7];
    for (c, l) in last.iter_mut().enumerate().take(CHANNELS) {
        *l = p.damb.cores[p.damb.active][c].ext[1];
    }
    let mut out = Vec::with_capacity(secs(120.0));
    for _ in 0..secs(120.0) / 256 {
        let a0 = alloc_count::this_thread();
        p.damb
            .process(&v, &host(240.0, b, true), &[], &mut l, &mut r, &mut []);
        allocs += alloc_count::this_thread() - a0;
        b += 256.0 * 4.0 / SR as f64;
        out.extend_from_slice(&l);
        for c in 0..CHANNELS {
            let e = p.damb.cores[p.damb.active][c].ext;
            max_step = max_step.max((e[1] - last[c]).abs());
            last[c] = e[1];
        }
    }
    assert_eq!(allocs, 0, "the ritual allocated");
    // The fastest fade is two bars (2 s at 240 BPM): a 256-sample block
    // moves the gain by well under a tenth.
    assert!(max_step < 0.1, "a fade step of {max_step}");
    assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.0));
    // Off: its notes go.
    v[R_ON] = 0.0;
    play(&mut p, &v, &[], secs(0.5), 240.0, &mut b);
    assert!(all_counts_zero(&p));
}

#[test]
fn the_end_of_the_arc_can_go_to_the_next_patch() {
    let mut p = instance(SR);
    p.damb.standalone = true;
    let mut v = patch(&p, "Blood Altar");
    v[PATCH] = 1.0;
    v[R_ON] = 1.0;
    v[R_END] = 2.0;
    v[R_LENGTH] = 0.0;
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    p.damb
        .process(&v, &Transport::default(), &[], &mut l, &mut r, &mut []);
    // Just before the phrase that starts after ten minutes at the patch's
    // tempo (16 beats a phrase in 4/4).
    let bpm = p.damb.vals[TEMPO] as f64;
    let phrase_s = 16.0 * 60.0 / bpm;
    p.damb.rit.pos = (600.0 / phrase_s).ceil() * 16.0 - 0.01;
    for _ in 0..200 {
        p.damb
            .process(&v, &Transport::default(), &[], &mut l, &mut r, &mut []);
    }
    assert_eq!(p.damb.vals[PATCH] as usize, 2);
    assert!(p.damb.rit.pos < 10.0);
}

#[test]
fn ritual_off_and_key_off_change_nothing_in_a_factory_patch() {
    // Every factory patch: the strips' fade gains stay at exactly one and
    // the keys map onto themselves.
    let mut p = instance(SR);
    let v = patch(&p, "Ceremony of Ash");
    let mut b = 0.0;
    play(&mut p, &v, &[on(48), on(55)], secs(2.0), 100.0, &mut b);
    for c in 0..CHANNELS {
        assert_eq!(p.damb.cores[p.damb.active][c].ext, [1.0, 1.0]);
    }
    assert_eq!(p.damb.pulse.ext, [1.0, 1.0]);
    assert!(p.shared.scope[scope::RIT_ON].get() == 0.0);
}

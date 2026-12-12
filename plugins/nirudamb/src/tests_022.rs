//! 0.22: the decaying loopers, DESCENT and the gestures, in the engine.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::damb::scope;
use crate::descent::{self, Gest, GEST_WORDS};
use crate::looper::{self, LoopBuf, Phase};
use crate::tests::{alloc_count, defaults, instance};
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
        ..Default::default()
    }
}

fn on(key: u8) -> Note {
    Note {
        offset: 0,
        kind: NoteKind::On { key, velocity: 0.8 },
        channel: 0,
    }
}

/// `n` samples at `bpm` from beat `*b` in 256-sample blocks; `notes` in
/// the first block. Returns the left output.
fn play(p: &mut NiruDamb, v: &[f32], notes: &[Note], n: usize, bpm: f64, b: &mut f64) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let mut done = 0;
    while done < n {
        let len = 256.min(n - done);
        let ev: &[Note] = if done == 0 { notes } else { &[] };
        p.damb
            .process(v, &host(bpm, *b), ev, &mut l[..len], &mut r[..len], &mut []);
        out.extend_from_slice(&l[..len]);
        done += len;
        *b += len as f64 * bpm / 60.0 / SR as f64;
    }
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Channel 1 alone, a drone held.
fn one_channel() -> Vec<f32> {
    let mut v = defaults();
    for c in 0..CHANNELS {
        v[ch(c, C_MUTE)] = if c == 0 { 0.0 } else { 1.0 };
    }
    v
}

/// Give looper `c` its buffer, as the loader would.
fn buffer(p: &mut NiruDamb, c: usize) {
    p.damb.mem.loops[c].buf = Some(LoopBuf::new(SR));
}

#[test]
fn a_looper_asks_for_its_buffer_then_records_at_the_bar_and_plays() {
    let mut p = instance(SR);
    let mut v = one_channel();
    let mut b = 0.3;
    play(&mut p, &v, &[on(50)], secs(1.0), 120.0, &mut b);
    // No buffer yet: Record asks the loader and waits.
    v[lp(0, LP_STATE)] = looper::L_RECORD as f32;
    v[lp(0, LP_BARS)] = 0.0; // 1 bar: 2 s at 120
    play(&mut p, &v, &[], 512, 120.0, &mut b);
    assert_eq!(p.damb.shared.scope[scope::LOOP_WANT].get() as u32, 1);
    assert_eq!(p.damb.shared.scope[scope::LOOP_PHASE].get(), 1.0);
    assert_eq!(p.damb.mem.loops[0].phase, Phase::Empty);
    buffer(&mut p, 0);
    play(&mut p, &v, &[], 512, 120.0, &mut b);
    assert_eq!(p.damb.mem.loops[0].phase, Phase::Armed);
    // The bar line (beat 4): recording; a bar later it plays and the state
    // reads Play.
    play(&mut p, &v, &[], secs(1.0), 120.0, &mut b);
    assert_eq!(p.damb.mem.loops[0].phase, Phase::Recording);
    play(&mut p, &v, &[], secs(2.2), 120.0, &mut b);
    assert_eq!(p.damb.mem.loops[0].phase, Phase::Playing);
    assert_eq!(p.damb.vals[lp(0, LP_STATE)] as usize, looper::L_PLAY);
    assert!((p.damb.mem.loops[0].len as f32 - 2.0 * SR).abs() < 2.0);
    // The channel muted: the loop goes on.
    let live = rms(&play(&mut p, &v, &[], secs(2.0), 120.0, &mut b));
    v[ch(0, C_MUTE)] = 1.0;
    play(&mut p, &v, &[], secs(1.0), 120.0, &mut b);
    let looped = rms(&play(&mut p, &v, &[], secs(2.0), 120.0, &mut b));
    assert!(looped > live * 0.3, "{looped} {live}");
    assert!(p.damb.mem.loops[0].passes >= 2);
    // Empty clears it, with a fade.
    v[lp(0, LP_STATE)] = looper::L_EMPTY as f32;
    play(&mut p, &v, &[], secs(0.5), 120.0, &mut b);
    play(&mut p, &v, &[], secs(0.5), 120.0, &mut b);
    // (The reverb may still ring; the looper itself is silent.)
    assert_eq!(p.damb.mem.loops[0].peak, 0.0);
    assert_eq!(p.damb.mem.loops[0].phase, Phase::Empty);
    assert_eq!(p.damb.mem.loops[0].len, 0);
}

#[test]
fn presses_record_play_overdub_and_panic_stops_the_loops() {
    let mut p = instance(SR);
    let v = one_channel();
    let mut b = 0.0;
    buffer(&mut p, 2);
    play(&mut p, &v, &[on(50)], secs(0.5), 120.0, &mut b);
    let press = |p: &mut NiruDamb, c: usize, clear: bool| {
        let s = &p.damb.shared.scope[scope::LOOP_PRESS];
        s.set((s.get() as u32 | 1 << (c + if clear { 8 } else { 0 })) as f32);
    };
    press(&mut p, 2, false);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert_eq!(p.damb.vals[lp(2, LP_STATE)] as usize, looper::L_RECORD);
    // A press while recording ends the loop at the next bar line.
    play(&mut p, &v, &[], secs(2.0), 120.0, &mut b);
    assert_eq!(p.damb.mem.loops[2].phase, Phase::Recording);
    press(&mut p, 2, false);
    play(&mut p, &v, &[], secs(3.0), 120.0, &mut b);
    assert_eq!(p.damb.mem.loops[2].phase, Phase::Playing);
    assert_eq!(p.damb.vals[lp(2, LP_STATE)] as usize, looper::L_PLAY);
    press(&mut p, 2, false);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert_eq!(p.damb.vals[lp(2, LP_STATE)] as usize, looper::L_DUB);
    press(&mut p, 2, false);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert_eq!(p.damb.vals[lp(2, LP_STATE)] as usize, looper::L_PLAY);
    // Panic: the loop stops (and keeps what it holds).
    p.damb.panic();
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert_eq!(p.damb.vals[lp(2, LP_STATE)] as usize, looper::L_STOP);
    assert_eq!(p.damb.mem.loops[2].phase, Phase::Stopped);
    assert!(p.damb.mem.loops[2].len > 0);
    // Clear.
    press(&mut p, 2, true);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert_eq!(p.damb.vals[lp(2, LP_STATE)] as usize, looper::L_EMPTY);
    assert_eq!(p.damb.mem.loops[2].phase, Phase::Empty);
}

#[test]
fn loops_play_on_through_a_patch_change_and_never_allocate() {
    let mut p = instance(SR);
    let mut v = one_channel();
    let mut b = 0.0;
    for c in 0..CHANNELS {
        buffer(&mut p, c);
        v[lp(c, LP_STATE)] = looper::L_RECORD as f32;
        v[lp(c, LP_BARS)] = 0.0;
        v[lp(c, LP_DECAY)] = 60.0;
        v[lp(c, LP_CHAR)] = (c % 4) as f32;
        v[lp(c, LP_SOURCE)] = (c % 3) as f32;
    }
    play(&mut p, &v, &[on(48)], secs(5.0), 120.0, &mut b);
    assert!(p.damb.mem.loops.iter().all(|l| l.phase == Phase::Playing));
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    v[lp(1, LP_STATE)] = looper::L_DUB as f32;
    let mut allocs = 0;
    for _ in 0..secs(20.0) / 256 {
        let a0 = alloc_count::this_thread();
        p.damb
            .process(&v, &host(120.0, b), &[], &mut l, &mut r, &mut []);
        allocs += alloc_count::this_thread() - a0;
        b += 256.0 * 2.0 / SR as f64;
        assert!(l.iter().all(|x| x.is_finite() && x.abs() < 4.0));
    }
    assert_eq!(allocs, 0, "the loopers allocated");
    // A rig setting: a new patch keeps the loops playing.
    v[PATCH] = 3.0;
    play(&mut p, &v, &[], secs(1.0), 120.0, &mut b);
    assert!(p.damb.mem.loops.iter().all(|l| l.phase == Phase::Playing));
    assert!(p.damb.mem.loops[0].passes > 5);
}

#[test]
fn descent_at_zero_changes_nothing_and_at_full_darkens_without_editing() {
    let render = |amount: f32| {
        let mut p = instance(SR);
        let mut v = one_channel();
        v[DESCENT] = amount;
        let mut b = 0.0;
        let out = play(&mut p, &v, &[on(57)], secs(4.0), 120.0, &mut b);
        (out, p)
    };
    let (plain, _) = render(0.0);
    let mut fresh = instance(SR);
    let mut b = 0.0;
    let v = one_channel();
    let base = play(&mut fresh, &v, &[on(57)], secs(4.0), 120.0, &mut b);
    assert_eq!(plain, base, "DESCENT at 0 must not change the sound");
    let (deep, p) = render(100.0);
    let tail = |x: &[f32]| x[secs(2.0)..].to_vec();
    let hf = |x: &[f32]| rms(&x.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
    let (a, d) = (tail(&plain), tail(&deep));
    assert!(hf(&d) / rms(&d) < hf(&a) / rms(&a) * 0.9, "darker");
    // The knobs it moved are where they were.
    let m = descent::factory_map(&p.damb.vals);
    for (id, _) in m.iter() {
        assert_eq!(p.damb.vals[id], v[id], "{}", PARAMS[id].key);
        assert_eq!(p.damb.shared.get(id), v[id], "{}", PARAMS[id].key);
    }
    assert!((p.damb.shared.scope[scope::DESC_AMOUNT].get() - 1.0).abs() < 1e-3);
}

#[test]
fn a_patch_mapping_replaces_the_factory_one() {
    let mut p = instance(SR);
    let mut v = one_channel();
    // No sends: no reverb tail after the fader.
    v[ch(0, C_SEND_A)] = 0.0;
    v[ch(0, C_SEND_B)] = 0.0;
    // DESCENT pulls channel 1's fader all the way down.
    p.damb
        .shared
        .data_set(DESC_BASE, descent::map_word(ch(0, C_LEVEL), -1.0));
    let mut b = 0.0;
    let loud = rms(&play(&mut p, &v, &[on(57)], secs(2.0), 120.0, &mut b)[secs(1.0)..]);
    v[DESCENT] = 100.0;
    play(&mut p, &v, &[], secs(0.5), 120.0, &mut b);
    let quiet = rms(&play(&mut p, &v, &[], secs(1.0), 120.0, &mut b));
    assert!(quiet < loud * 0.05, "{quiet} {loud}");
    assert_eq!(p.damb.shared.scope[scope::DESC_USER].get(), 1.0);
}

fn header(p: &NiruDamb, k: usize) -> Gest {
    Gest::unpack(p.damb.shared.data_get(GEST_BASE + k * GEST_WORDS))
}

#[test]
fn a_gesture_records_a_bar_of_descent_and_plays_it_in_step() {
    let mut p = instance(SR);
    let mut v = one_channel();
    let mut b = 0.5;
    play(&mut p, &v, &[on(50)], 256, 120.0, &mut b);
    p.damb.shared.scope[scope::GEST_CMD].set(descent::G_RECORD as f32);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert_eq!(header(&p, 0).target, Some(DESCENT));
    // The host moves DESCENT up over the bar (beats 4 to 8) from 0 to 100.
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    while b < 9.0 {
        // (Done just before the bar ends: a move after it is a hand.)
        v[DESCENT] = ((b - 4.0) / 3.9).clamp(0.0, 1.0) as f32 * 100.0;
        p.damb
            .process(&v, &host(120.0, b), &[], &mut l, &mut r, &mut []);
        b += 256.0 * 2.0 / SR as f64;
    }
    let g = header(&p, 0);
    assert!(g.recorded && g.on);
    assert_eq!(p.damb.shared.scope[scope::GEST_STATE].get(), 3.0);
    // Playing: the host leaves DESCENT alone; the gesture moves it, a
    // ramp in each bar.
    let mut seen = Vec::new();
    while b < 17.0 {
        p.damb
            .process(&v, &host(120.0, b), &[], &mut l, &mut r, &mut []);
        b += 256.0 * 2.0 / SR as f64;
        seen.push((b, p.damb.vals[DESCENT]));
    }
    for &(bb, x) in &seen {
        let want = ((bb - 0.03).rem_euclid(4.0) / 4.0 * 100.0) as f32;
        if (bb.rem_euclid(4.0)) > 0.2 && (bb.rem_euclid(4.0)) < 3.8 {
            assert!((x - want).abs() < 6.0, "beat {bb}: {x} vs {want}");
        }
    }
    // A hand on DESCENT: the gesture waits a bar.
    v[DESCENT] = 10.0;
    play(&mut p, &v, &[], 1024, 120.0, &mut b);
    let held = p.damb.vals[DESCENT];
    assert_eq!(held, 10.0);
    // Stop, then the patch's own gesture comes back with the patch.
    p.damb.shared.scope[scope::GEST_CMD].set(descent::G_STOP as f32);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert!(!header(&p, 0).on);
    assert_eq!(p.damb.shared.scope[scope::GEST_STATE].get(), 0.0);
    // Clear forgets the points.
    p.damb.shared.scope[scope::GEST_CMD].set(descent::G_CLEAR as f32);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert!(!header(&p, 0).recorded);
    assert!((1..GEST_WORDS).all(|w| p.damb.shared.data_get(GEST_BASE + w) == 0));
}

#[test]
fn a_gesture_left_on_plays_when_its_patch_loads() {
    let mut p = instance(SR);
    let v = one_channel();
    // Gesture 2 on DARKNESS, recorded flat at 80 %.
    let g = Gest {
        target: Some(DARKNESS),
        bars: 0,
        recorded: true,
        on: true,
    };
    let base = GEST_BASE + GEST_WORDS;
    p.damb.shared.data_set(base, g.pack());
    let pt = descent::to_point(0.8) as u32;
    for w in 1..GEST_WORDS {
        p.damb
            .shared
            .data_set(base + w, pt | pt << 8 | pt << 16 | pt << 24);
    }
    let mut b = 0.0;
    play(&mut p, &v, &[], secs(1.0), 120.0, &mut b);
    assert_eq!(p.damb.shared.scope[scope::GEST_STATE + 1].get(), 3.0);
    let want = PARAMS[DARKNESS].from_normalized(pt as f32 / 255.0);
    assert!((p.damb.vals[DARKNESS] - want).abs() < 0.5);
}

#[test]
fn a_learned_pedal_presses_a_looper_and_no_longer_sustains() {
    let mut p = instance(SR);
    let v = one_channel();
    let mut b = 0.0;
    buffer(&mut p, 0);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    // Learn: the next controller (the sustain pedal) presses looper 1.
    p.damb.shared.scope[scope::LEARN].set((crate::damb::LEARN_LOOP + 1) as f32);
    let cc = |val: f32| Note {
        offset: 0,
        kind: NoteKind::Cc(64, val),
        channel: 0,
    };
    play(&mut p, &v, &[cc(1.0)], 256, 120.0, &mut b);
    assert_eq!(p.damb.shared.scope[scope::LEARN].get(), 0.0);
    play(&mut p, &v, &[cc(0.0)], 256, 120.0, &mut b);
    play(&mut p, &v, &[cc(1.0)], 256, 120.0, &mut b);
    assert_eq!(p.damb.vals[lp(0, LP_STATE)] as usize, looper::L_RECORD);
    // The keys held do not sustain with this pedal down.
    assert!(!p.damb.cores[p.damb.active][0].sustain);
}

#[test]
fn a_playing_loop_is_in_its_channels_stem() {
    let mut p = instance(SR);
    let mut v = one_channel();
    let mut b = 0.3;
    buffer(&mut p, 0);
    play(&mut p, &v, &[on(50)], secs(1.0), 120.0, &mut b);
    v[lp(0, LP_STATE)] = looper::L_RECORD as f32;
    v[lp(0, LP_BARS)] = 0.0;
    play(&mut p, &v, &[], secs(5.0), 120.0, &mut b);
    assert_eq!(p.damb.mem.loops[0].phase, Phase::Playing);
    // The channel muted: what is left in its stem is the loop.
    v[ch(0, C_MUTE)] = 1.0;
    play(&mut p, &v, &[], secs(1.0), 120.0, &mut b);
    p.damb.stems = Some(Box::new(crate::stems::StemBufs::new()));
    p.damb.stems.as_mut().unwrap().on = true;
    let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
    let (mut stem, mut other) = (0.0f32, 0.0f32);
    for _ in 0..200 {
        p.damb
            .process(&v, &host(120.0, b), &[], &mut l, &mut r, &mut []);
        b += 256.0 * 120.0 / 60.0 / SR as f64;
        let s = p.damb.stems.as_ref().unwrap();
        stem = stem.max(s.l[0][..256].iter().fold(0.0f32, |m, x| m.max(x.abs())));
        for k in 1..CHANNELS {
            other = other.max(s.l[k][..256].iter().fold(0.0f32, |m, x| m.max(x.abs())));
        }
    }
    assert!(stem > 0.01, "{stem}");
    assert_eq!(other, 0.0);
}

#[test]
fn play_set_on_an_empty_looper_stands_silent_and_a_press_records() {
    // (A host's value comes back as set, with or without audio: CLAP's
    // flush and process agree.)
    let mut p = instance(SR);
    let mut v = one_channel();
    let mut b = 0.0;
    buffer(&mut p, 1);
    v[lp(1, LP_STATE)] = looper::L_PLAY as f32;
    play(&mut p, &v, &[], secs(0.5), 120.0, &mut b);
    assert_eq!(p.damb.vals[lp(1, LP_STATE)] as usize, looper::L_PLAY);
    assert_eq!(p.damb.mem.loops[1].phase, Phase::Empty);
    assert_eq!(p.damb.shared.scope[scope::LOOP_PHASE + 1].get(), 0.0);
    assert_eq!(p.damb.mem.loops[1].peak, 0.0);
    let s = &p.damb.shared.scope[scope::LOOP_PRESS];
    s.set((1u32 << 1) as f32);
    play(&mut p, &v, &[], 256, 120.0, &mut b);
    assert_eq!(p.damb.vals[lp(1, LP_STATE)] as usize, looper::L_RECORD);
}

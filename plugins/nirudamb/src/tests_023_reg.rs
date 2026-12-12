//! 0.23 tests: REGISTER (a global transpose with a ceiling and a floor),
//! RITUAL's sink, DESCENT's register, the app default, and the factory
//! brightness measurement.
#![allow(clippy::needless_range_loop)]
use super::*;
use crate::damb::scope;
use crate::harmony::{KeyRule, Scale, MAX_MAP};
use crate::register::{self, Defaults};
use crate::tests::{defaults, instance};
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

fn on(key: u8, vel: f32) -> Note {
    Note {
        offset: 0,
        kind: NoteKind::On { key, velocity: vel },
        channel: 0,
    }
}

fn off(key: u8) -> Note {
    Note {
        offset: 0,
        kind: NoteKind::Off { key, velocity: 0.0 },
        channel: 0,
    }
}

fn rule(on: u8, semis: i8, steps: i8, floor: u8, ceil: u8) -> KeyRule {
    KeyRule {
        on,
        scale: Scale::new(2, 0), // D aeolian
        chord: 0,
        shift: 0,
        reg_semis: semis,
        reg_steps: steps,
        floor,
        ceil,
    }
}

fn map(r: &KeyRule, key: u8, pitch: i32) -> Vec<u8> {
    let mut out = [0u8; MAX_MAP];
    let n = r.map(key, pitch, &mut out);
    out[..n].to_vec()
}

// ------------------------------------------------------------ the rules

#[test]
fn fold_brings_every_note_into_the_range_by_octaves() {
    for n in -20..150 {
        let f = register::fold(n, 24, 60);
        assert!((24..=60).contains(&f), "{n} -> {f}");
        assert_eq!((f - n).rem_euclid(12), 0, "{n} -> {f}");
    }
    // Inside stays.
    assert_eq!(register::fold(48, 24, 60), 48);
    assert_eq!(register::fold(60, 24, 60), 60);
    // Above: down an octave until inside; below: up.
    assert_eq!(register::fold(73, 24, 60), 49);
    assert_eq!(register::fold(10, 24, 60), 34);
}

#[test]
fn a_range_under_an_octave_is_widened() {
    let d = Defaults {
        amount: 0,
        unit: 0,
        ceil: 40,
        floor: 36,
    }
    .sane();
    assert!(d.ceil >= d.floor + 12);
    for n in 0..128 {
        let f = register::fold(n, d.floor, d.ceil);
        assert!(f >= d.floor as i32 && f <= d.ceil as i32);
    }
}

#[test]
fn key_off_semitones_and_octaves_move_every_key() {
    let r = rule(0, -5, 0, 0, 127);
    assert!(!r.identity());
    assert_eq!(map(&r, 60, 0), vec![55]);
    // A channel a fifth up: heard 67, moved to 62, played as 55.
    assert_eq!(map(&r, 60, 7), vec![55]);
    let oct = register::shift(
        Defaults {
            amount: -1,
            unit: 1,
            ceil: 127,
            floor: 0,
        },
        0,
        false,
        7,
    );
    assert_eq!((oct.semis, oct.steps), (-12, 0));
    // Steps with KEY off: an octave's share of the mode.
    let st = register::shift(
        Defaults {
            amount: -7,
            unit: 2,
            ceil: 127,
            floor: 0,
        },
        0,
        false,
        7,
    );
    assert_eq!((st.semis, st.steps), (-12, 0));
    let st = register::shift(
        Defaults {
            amount: -2,
            unit: 2,
            ceil: 127,
            floor: 0,
        },
        0,
        false,
        7,
    );
    assert_eq!(st.semis, -3);
    // With KEY on steps stay steps.
    let st = register::shift(
        Defaults {
            amount: -2,
            unit: 2,
            ceil: 127,
            floor: 0,
        },
        -1,
        true,
        7,
    );
    assert_eq!((st.semis, st.steps), (0, -3));
}

#[test]
fn key_on_register_stays_in_the_key() {
    let s = Scale::new(2, 0);
    for semis in -12..=12i8 {
        for steps in -7..=7i8 {
            let r = KeyRule {
                chord: 2,
                ..rule(1, semis, steps, 24, 72)
            };
            for k in 30..100u8 {
                for &o in &map(&r, k, 0) {
                    assert!(s.contains(o as i32), "{semis} {steps} {k} -> {o}");
                    assert!((24..=72).contains(&o), "{semis} {steps} {k} -> {o}");
                }
            }
        }
    }
    // Scale steps move degrees: D (62) two steps down is Bb (58).
    assert_eq!(map(&rule(1, 0, -2, 0, 127), 62, 0), vec![58]);
    // Octaves are exact.
    assert_eq!(map(&rule(1, -12, 0, 0, 127), 62, 0), vec![50]);
    // A semitone register snaps back into the key: D - 3 = B, snapped to Bb... B (59) lies
    // between Bb (58) and C (60): the tie goes down.
    assert_eq!(map(&rule(1, -3, 0, 0, 127), 62, 0), vec![58]);
}

#[test]
fn chords_respect_the_ceiling_and_the_floor() {
    let r = KeyRule {
        chord: 6, // Open: over two octaves
        ..rule(1, 0, 0, 36, 60)
    };
    for k in 20..110u8 {
        for &o in &map(&r, k, 0) {
            assert!((36..=60).contains(&o), "{k} -> {o}");
        }
    }
    // A channel tuned an octave up folds as heard.
    for k in 20..110u8 {
        for &o in &map(&r, k, 12) {
            assert!((36..=60).contains(&(o as i32 + 12)), "{k} -> {o}");
        }
    }
}

#[test]
fn a_wide_range_and_no_register_is_the_0_22_rule() {
    let r = rule(0, 0, 0, 0, 127);
    assert!(r.identity());
    for k in 0..128u8 {
        assert_eq!(map(&r, k, 5), vec![k]);
    }
    // KEY on with no register and a wide range maps as 0.22 did.
    let r = rule(1, 0, 0, 0, 127);
    assert_eq!(map(&r, 63, 0), vec![62]);
    let own0 = register::base(
        &{
            let mut v = defaults();
            v[REG_OWN] = 1.0;
            v[REG_AMOUNT] = 24.0;
            v[REG_CEIL] = (REG_CEILS.len() - 1) as f32;
            v[REG_FLOOR] = 0.0;
            v
        },
        Defaults::BUILTIN,
    );
    assert_eq!(own0.amount, 0);
    assert_eq!(own0.floor, 0);
    assert_eq!(own0.ceil, 108);
}

#[test]
fn the_ritual_sink_goes_down_through_the_arc() {
    // Fall: none at the start, the whole depth at the end, never back up.
    let mut last = 0;
    for i in 0..=100 {
        let s = register::sink_steps(7, false, 3, i as f64 / 100.0);
        assert!(s <= last, "{i}: {s} after {last}");
        last = s;
    }
    assert_eq!(register::sink_steps(7, false, 3, 0.0), 0);
    assert_eq!(register::sink_steps(7, false, 3, 1.0), -7);
    assert_eq!(register::sink_steps(7, false, 3, 2.0), -7);
    // Tide sinks; Rise only with every arc.
    assert_eq!(register::sink_steps(5, false, 4, 1.0), -5);
    assert_eq!(register::sink_steps(5, false, 0, 1.0), 0);
    assert_eq!(register::sink_steps(5, true, 0, 1.0), -5);
    // Arc sinks in its fall only.
    assert_eq!(register::sink_steps(5, true, 1, 0.4), 0);
    assert_eq!(register::sink_steps(5, true, 1, 1.0), -5);
    assert_eq!(register::sink_steps(0, true, 3, 1.0), 0);
}

#[test]
fn descent_steps_follow_the_knob_with_hysteresis() {
    assert_eq!(register::descent_steps(0.0, 0, 0), 0);
    assert_eq!(register::descent_steps(1.0, 5, 0), -5);
    assert_eq!(register::descent_steps(0.0, 5, -5), 0);
    // Near a boundary the last step is kept.
    let a = register::descent_steps(0.5, 5, 0); // 2.5
    assert!(a == -2 || a == -3);
    assert_eq!(register::descent_steps(0.52, 5, a), a);
    assert_eq!(register::descent_steps(0.48, 5, a), a);
    // Up and down in order.
    let mut prev = 0;
    for i in 0..=100 {
        let s = register::descent_steps(i as f32 / 100.0, 7, prev);
        assert!(s <= prev);
        prev = s;
    }
    assert_eq!(prev, -7);
}

#[test]
fn the_defaults_file_round_trips() {
    let d = Defaults {
        amount: -4,
        unit: 2,
        ceil: 59,
        floor: 26,
    };
    assert_eq!(Defaults::parse(&d.to_text()), d);
    let t = "# x\namount = +2\nunit = octaves\nceiling = C5\nfloor = 30\n";
    let p = Defaults::parse(t);
    assert_eq!((p.amount, p.unit, p.ceil, p.floor), (2, 1, 72, 30));
    // Rubbish keeps the shipped defaults.
    assert_eq!(Defaults::parse("nonsense\namount = x"), Defaults::BUILTIN);
    // Out of range is kept sane.
    let p = Defaults::parse("amount = -99\nceiling = C0\nfloor = C4");
    assert_eq!(p.amount, -24);
    assert!(p.ceil >= p.floor + 12);
}

#[test]
fn the_shipped_default_is_darker() {
    let d = Defaults::BUILTIN;
    assert!(d.amount < 0 && d.amount >= -7, "a modest move down");
    assert!(d.ceil <= 67 && d.ceil >= 55, "a ceiling around C4");
    assert!(d.floor >= 21 && d.floor <= 28, "a floor around C1");
}

// ------------------------------------------------------------ the engine

/// Hold `keys` for a while on a patch and return the notes each channel
/// plays, as heard (after its Pitch).
fn heard_notes(p: &mut NiruDamb, v: &[f32], keys: &[u8]) -> Vec<Vec<i32>> {
    let mut l = [0.0f32; 512];
    let mut r = [0.0f32; 512];
    let ev: Vec<Note> = keys.iter().map(|k| on(*k, 0.8)).collect();
    let mut at = 0usize;
    for i in 0..20 {
        let t = host(120.0, at as f64 / SR as f64 * 2.0);
        let e: &[Note] = if i == 0 { &ev } else { &[] };
        p.damb.process(v, &t, e, &mut l, &mut r, &mut []);
        at += 512;
    }
    (0..CHANNELS)
        .map(|c| {
            let pitch = v[ch(c, C_PITCH)] as i32 - 24;
            (0..128)
                .filter(|&n| p.damb.nmap.count[c][n] > 0)
                .map(|n| n as i32 + pitch)
                .collect()
        })
        .collect()
}

#[test]
fn old_patches_follow_the_app_default_and_own_ones_their_own() {
    let mut p = instance(SR);
    let mut v = defaults();
    // The default patch: channel 1 drone, keys over all.
    Defaults {
        amount: -5,
        unit: 0,
        ceil: 127,
        floor: 0,
    }
    .to_scope(&p.shared.scope);
    let a = heard_notes(&mut p, &v, &[48]);
    assert!(a[0].contains(&43), "{:?}", a[0]);
    // An own register of +0 plays the key as it is.
    let mut q = instance(SR);
    v[REG_OWN] = 1.0;
    v[REG_AMOUNT] = 24.0;
    v[REG_CEIL] = (REG_CEILS.len() - 1) as f32;
    v[REG_FLOOR] = 0.0;
    Defaults {
        amount: -5,
        unit: 0,
        ceil: 127,
        floor: 0,
    }
    .to_scope(&q.shared.scope);
    let b = heard_notes(&mut q, &v, &[48]);
    assert!(b[0].contains(&48), "{:?}", b[0]);
}

#[test]
fn a_state_from_before_0_23_loads_and_follows_the_default() {
    // A 0.22 state has no register rows: they come out at their defaults
    // (own off), so the app's default applies.
    let p = instance(SR);
    let text = niruaudio::plugin::save_state::<NiruDamb>(&p.shared);
    let old: String = text
        .lines()
        .filter(|l| {
            !l.contains("register") && !l.contains("ritual_sink") && !l.contains("descent_register")
        })
        .map(|l| format!("{l}\n"))
        .collect();
    let q = instance(SR);
    q.shared.set(REG_OWN, 1.0);
    assert!(niruaudio::plugin::load_state::<NiruDamb>(&q.shared, &old));
    assert_eq!(q.shared.get(REG_OWN), 0.0);
    assert_eq!(q.shared.get(R_SINK), 0.0);
    assert_eq!(q.shared.get(REG_DESC), 0.0);
    // The factory patches have no own register; a few sink with RITUAL's
    // Fall or Tide, or let DESCENT take their notes down.
    let (mut sinks, mut descs) = (Vec::new(), Vec::new());
    for t in FACTORY {
        let pr = niruaudio::preset::parse_preset(&PARAMS, t, true);
        assert_eq!(pr.values[REG_OWN], 0.0, "{}", pr.name);
        if pr.values[R_SINK] > 0.0 {
            // Only on arcs that sink by default.
            assert!(matches!(pr.values[R_ARC] as usize, 3 | 4), "{}", pr.name);
            sinks.push(pr.name.clone());
        }
        if pr.values[REG_DESC] > 0.0 {
            descs.push(pr.name.clone());
        }
    }
    assert!((3..=6).contains(&sinks.len()), "{sinks:?}");
    assert!((3..=6).contains(&descs.len()), "{descs:?}");
}

#[test]
fn register_rows_are_learnable_patch_parameters() {
    for id in [
        REG_OWN,
        REG_AMOUNT,
        REG_UNIT,
        REG_CEIL,
        REG_FLOOR,
        R_SINK,
        R_SINK_ARCS,
        REG_DESC,
    ] {
        let p = &PARAMS[id];
        assert!(p.automatable, "{}", p.key);
        assert!(!p.keep, "{} belongs to the patch", p.key);
        assert!(!p.help.is_empty(), "{}", p.key);
    }
    // MIDI learn of the register: learn it, then move a controller.
    let mut p = instance(SR);
    let mut v = defaults();
    p.shared.scope[scope::LEARN].set((REG_AMOUNT + 1) as f32);
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let cc = |n: u8, x: u8| Note {
        offset: 0,
        kind: NoteKind::Cc(n, x as f32 / 127.0),
        channel: 0,
    };
    p.damb.process(
        &v,
        &host(120.0, 0.0),
        &[cc(21, 64)],
        &mut l,
        &mut r,
        &mut [],
    );
    p.damb
        .process(&v, &host(120.0, 0.1), &[cc(21, 0)], &mut l, &mut r, &mut []);
    v = p.shared.snapshot();
    assert_eq!(
        v[REG_AMOUNT], 0.0,
        "learned CC 21 moved the register to -24"
    );
}

#[test]
fn changing_the_register_revoices_held_keys_without_hanging_notes() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[REG_OWN] = 1.0;
    v[REG_CEIL] = (REG_CEILS.len() - 1) as f32;
    v[REG_FLOOR] = 0.0;
    let keys = [48u8, 55, 60];
    let mut l = [0.0f32; 512];
    let mut r = [0.0f32; 512];
    let ev: Vec<Note> = keys.iter().map(|k| on(*k, 0.8)).collect();
    let mut at = 0;
    for i in 0..40 {
        v[REG_AMOUNT] = 24.0 - (i % 9) as f32;
        let e: &[Note] = if i == 0 { &ev } else { &[] };
        p.damb.process(
            &v,
            &host(120.0, at as f64 / 24000.0),
            e,
            &mut l,
            &mut r,
            &mut [],
        );
        at += 512;
        let held: usize = (0..CHANNELS)
            .map(|c| p.damb.nmap.count[c].iter().filter(|n| **n > 0).count())
            .sum();
        assert!(held > 0);
    }
    let ev: Vec<Note> = keys.iter().map(|k| off(*k)).collect();
    p.damb
        .process(&v, &host(120.0, 1.0), &ev, &mut l, &mut r, &mut []);
    for c in 0..CHANNELS {
        assert!(p.damb.nmap.count[c].iter().all(|n| *n == 0), "channel {c}");
    }
}

#[test]
fn ritual_notes_respect_the_ceiling_floor_and_sink_in_key() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[R_ON] = 1.0;
    v[R_PLAY] = 2.0;
    v[R_ARC] = 3.0; // Fall
    v[R_LENGTH] = 0.0; // 10 min
    v[R_SINK] = 4.0; // an octave
    v[K_CHORD] = 6.0; // Open
    v[REG_OWN] = 1.0;
    v[REG_AMOUNT] = 24.0;
    v[REG_CEIL] = (60 - REG_CEIL_LO) as f32;
    v[REG_FLOOR] = 24.0;
    let s = Scale::new(v[K_ROOT] as usize, v[K_MODE] as usize);
    let mut l = vec![0.0f32; 4800];
    let mut r = vec![0.0f32; 4800];
    let bpm = 240.0;
    let mut at = 0usize;
    let mut first: Option<Vec<i32>> = None;
    let mut last = Vec::new();
    // Ten minutes at 240 BPM in 0.1 s blocks.
    while at < secs(620.0) {
        let t = host(bpm, at as f64 / SR as f64 * bpm / 60.0);
        p.damb.process(&v, &t, &[], &mut l, &mut r, &mut []);
        at += 4800;
        let mut notes = Vec::new();
        for c in 0..CHANNELS {
            let pitch = v[ch(c, C_PITCH)] as i32 - 24;
            for n in 0..p.damb.rit.nnotes[c] as usize {
                let h = p.damb.rit.notes[c][n] as i32 + pitch;
                assert!((24..=60).contains(&h), "{h}");
                assert!(s.contains(h), "{h} out of the key");
                notes.push(h);
            }
        }
        if !notes.is_empty() {
            if first.is_none() {
                first = Some(notes.clone());
            }
            last = notes;
        }
    }
    let first = first.expect("RITUAL played notes");
    assert_eq!(p.damb.reg.sink, -7, "the whole sink at the end of a Fall");
    let mean = |x: &[i32]| x.iter().sum::<i32>() as f32 / x.len().max(1) as f32;
    assert!(
        mean(&last) < mean(&first) - 2.0 || last.iter().all(|n| *n < 36),
        "sank: {first:?} -> {last:?}"
    );
}

#[test]
fn descent_lowers_the_notes_in_steps() {
    let mut p = instance(SR);
    let mut v = defaults();
    v[REG_OWN] = 1.0;
    v[REG_AMOUNT] = 24.0;
    v[REG_CEIL] = (REG_CEILS.len() - 1) as f32;
    v[REG_FLOOR] = 0.0;
    v[REG_DESC] = 5.0; // an octave
    v[K_ON] = 1.0;
    let a = heard_notes(&mut p, &v, &[62]);
    v[DESCENT] = 100.0;
    let mut l = [0.0f32; 512];
    let mut r = [0.0f32; 512];
    for i in 0..40 {
        p.damb.process(
            &v,
            &host(120.0, 1.0 + i as f64 * 0.02),
            &[],
            &mut l,
            &mut r,
            &mut [],
        );
    }
    assert_eq!(p.damb.reg.desc, -7);
    let pitch = v[ch(0, C_PITCH)] as i32 - 24;
    let now: Vec<i32> = (0..128)
        .filter(|&n| p.damb.nmap.count[0][n] > 0)
        .map(|n| n as i32 + pitch)
        .collect();
    assert_eq!(now.len(), a[0].len());
    for (x, y) in a[0].iter().zip(&now) {
        assert_eq!(x - 12, *y);
    }
}

#[test]
fn pulse_pitched_voices_move_with_the_register_samples_do_not() {
    use crate::harmony::{pulse_f0, pulse_tune, pulse_tune_reg};
    let s = Scale::new(2, 2);
    for v in 0..8 {
        for k in 0..4 {
            // No register: as 0.22.
            assert_eq!(
                pulse_tune_reg(Some(&s), v, k, 0.0, 0, 0),
                pulse_tune(&s, v, k, 0.0)
            );
            assert_eq!(pulse_tune_reg(None, v, k, 1.5, 0, 0), 1.5);
            let t = pulse_tune_reg(None, v, k, 0.0, -5, 0);
            match pulse_f0(v, k) {
                Some(_) => assert!((t + 5.0).abs() < 1e-4),
                None => assert_eq!(t, 0.0),
            }
            // Never more than about an octave.
            let t = pulse_tune_reg(Some(&s), v, k, 0.0, -24, -3);
            assert!(t >= -13.0, "{t}");
        }
    }
}

#[test]
fn register_changes_do_not_allocate() {
    use crate::tests::alloc_count;
    let mut p = instance(SR);
    let mut v = defaults();
    v[K_ON] = 1.0;
    v[K_CHORD] = 2.0;
    v[R_ON] = 1.0;
    v[R_SINK] = 6.0;
    v[R_SINK_ARCS] = 1.0;
    v[REG_DESC] = 5.0;
    let mut l = [0.0f32; 256];
    let mut r = [0.0f32; 256];
    let ev = [on(48, 0.8), on(55, 0.8)];
    for i in 0..20 {
        let e: &[Note] = if i == 0 { &ev } else { &[] };
        p.damb.process(
            &v,
            &host(120.0, i as f64 * 0.01),
            e,
            &mut l,
            &mut r,
            &mut [],
        );
    }
    let before = alloc_count::this_thread();
    for i in 0..400 {
        v[REG_OWN] = (i / 50 % 2) as f32;
        v[REG_AMOUNT] = (12 + i % 25) as f32;
        v[REG_UNIT] = (i / 7 % 3) as f32;
        v[REG_CEIL] = (i % 40) as f32;
        v[DESCENT] = (i % 100) as f32;
        p.damb.process(
            &v,
            &host(120.0, 0.2 + i as f64 * 0.01),
            &[],
            &mut l,
            &mut r,
            &mut [],
        );
    }
    let n = alloc_count::this_thread() - before;
    assert_eq!(n, 0, "{n} allocations");
}

// ------------------------------------------------------------ measurement

/// A factory patch's audit render (tests_p2_b's: a five note chord for
/// 30 s, scenes 1 to 4 every 7.5 s, the host playing, 10 s of release)
/// under default register `d`, measured: heard notes (min, median, max),
/// spectral centroid (Hz), the energy below 120 Hz and from 120 to 400 Hz
/// (shares of the whole) and integrated loudness.
pub(crate) struct Row {
    pub name: String,
    pub lo: i32,
    pub med: i32,
    pub hi: i32,
    pub centroid: f32,
    pub low: f32,
    pub lowmid: f32,
    pub lufs: f32,
    /// The centroid above 150 Hz (the sub left out: what the ear calls
    /// bright or dark), the share above 2 kHz.
    pub upper: f32,
    pub hi_share: f32,
    /// A high hand (C4 to G5) held: the heard notes' median and the share
    /// above 2 kHz (where a ceiling acts).
    pub hand_med: i32,
    pub hand_hi: f32,
    pub hand_upper: f32,
}

/// The spectrum of a mono mix over `from..to` (Hann, 8192 points, half
/// overlap): power per bin.
fn spectrum(l: &[f32], r: &[f32], from: usize, to: usize) -> Vec<f64> {
    let fft = niruaudio::dsp::fft::Fft::new(8192);
    let mut acc = vec![0.0f64; 4097];
    let win: Vec<f32> = (0..8192)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / 8192.0).cos())
        .collect();
    let mut buf = vec![niruaudio::dsp::fft::Complex::ZERO; 8192];
    let mut s = from;
    while s + 8192 <= to {
        for i in 0..8192 {
            buf[i] = niruaudio::dsp::fft::Complex::new(0.5 * (l[s + i] + r[s + i]) * win[i], 0.0);
        }
        fft.forward(&mut buf);
        for k in 0..=4096 {
            acc[k] += buf[k].norm_sqr() as f64;
        }
        s += 4096;
    }
    acc
}

/// (centroid 20 Hz up, centroid 150 Hz up, share < 120 Hz, share 120 to
/// 400 Hz, share > 2 kHz).
fn shape(acc: &[f64]) -> (f32, f32, f32, f32, f32) {
    let hz = |k: usize| k as f64 * SR as f64 / 8192.0;
    let (mut tot, mut fw, mut lowe, mut lme, mut up, mut upw, mut hie) =
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for k in 1..acc.len() {
        let f = hz(k);
        if f < 20.0 {
            continue;
        }
        tot += acc[k];
        fw += f * acc[k];
        if f < 120.0 {
            lowe += acc[k];
        } else if f < 400.0 {
            lme += acc[k];
        }
        if (150.0..16000.0).contains(&f) {
            up += acc[k];
            upw += f * acc[k];
        }
        if f >= 2000.0 {
            hie += acc[k];
        }
    }
    let tot = tot.max(1e-30);
    (
        (fw / tot) as f32,
        (upw / up.max(1e-30)) as f32,
        (lowe / tot) as f32,
        (lme / tot) as f32,
        (hie / tot) as f32,
    )
}

/// The heard notes of every sounding channel now.
fn heard_now(p: &NiruDamb, v: &[f32]) -> Vec<i32> {
    let mut heard = Vec::new();
    for c in 0..CHANNELS {
        let src = v[ch(c, C_SOURCE)] as usize;
        if v[ch(c, C_MUTE)] > 0.5 || src == SRC_INPUT {
            continue;
        }
        let pitch = v[ch(c, C_PITCH)] as i32 - 24;
        for k in 0..128 {
            if p.damb.nmap.count[c][k] > 0 {
                heard.push(k as i32 + pitch);
            }
        }
    }
    heard.sort();
    heard
}

/// A high hand (C4 E4 G4 C5 G5) held for 12 s on scene 1: the median heard
/// note, the share above 2 kHz and the centroid above 150 Hz.
fn hand(text: &str, d: Defaults) -> (i32, f32, f32) {
    let text = &probe_text(text);
    let pr = niruaudio::preset::parse_preset(&PARAMS, text, true);
    let mut p = instance(SR);
    d.to_scope(&p.shared.scope);
    p.shared.apply(&pr.values, &pr.name, false);
    if let Some(dd) = &pr.data {
        p.shared.set_data_hex(dd);
    }
    let v = pr.values.clone();
    let bpm = v[TEMPO] as f64;
    let n = secs(12.0);
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let keys = [60u8, 64, 67, 72, 79];
    let mut heard = Vec::new();
    let mut pos = 0;
    while pos < n {
        let end = (pos + 512).min(n);
        let ev: Vec<Note> = if pos == 0 {
            keys.iter().map(|k| on(*k, 0.7)).collect()
        } else {
            Vec::new()
        };
        let t = host(bpm, pos as f64 / SR as f64 * bpm / 60.0);
        p.damb
            .process(&v, &t, &ev, &mut l[pos..end], &mut r[pos..end], &mut []);
        if pos <= secs(1.0) && end > secs(1.0) {
            heard = heard_now(&p, &v);
        }
        pos = end;
    }
    let (_, upper, _, _, hi) = shape(&spectrum(&l, &r, secs(2.0), n));
    (heard.get(heard.len() / 2).copied().unwrap_or(0), hi, upper)
}

/// A probe for tuning a patch: `NIRUDAMB_REG_SET="Patch|key = value|..."`
/// replaces (or adds) those rows in that patch's text.
fn probe_text(text: &str) -> String {
    let Ok(set) = std::env::var("NIRUDAMB_REG_SET") else {
        return text.to_string();
    };
    let mut parts = set.split('|');
    let name = parts.next().unwrap_or("").trim();
    if !text.contains(&format!("name = \"{name}\"")) {
        return text.to_string();
    }
    let rows: Vec<&str> = parts.map(str::trim).collect();
    let keys: Vec<&str> = rows
        .iter()
        .map(|r| r.split('=').next().unwrap_or("").trim())
        .collect();
    let mut out = String::new();
    for line in text.lines() {
        let k = line.split('=').next().unwrap_or("").trim();
        if line.contains('=') && keys.contains(&k) && !line.starts_with("scene") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if line.trim() == "[params]" {
            for r in &rows {
                out.push_str(r);
                out.push('\n');
            }
        }
    }
    out
}

pub(crate) fn measure(text: &str, d: Defaults) -> Row {
    let text = &probe_text(text);
    let pr = niruaudio::preset::parse_preset(&PARAMS, text, true);
    let mut p = instance(SR);
    d.to_scope(&p.shared.scope);
    p.shared.apply(&pr.values, &pr.name, false);
    if let Some(dd) = &pr.data {
        p.shared.set_data_hex(dd);
    }
    let mut v = pr.values.clone();
    let bpm = v[TEMPO] as f64;
    let n = secs(40.0);
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let keys = [(36, 0.8), (43, 0.7), (48, 0.7), (55, 0.6), (60, 0.6)];
    let mut heard: Vec<i32> = Vec::new();
    let mut pos = 0;
    while pos < n {
        let end = (pos + 512).min(n);
        let tsec = pos as f64 / SR as f64;
        let mut ev = Vec::new();
        if pos == 0 {
            ev.extend(keys.iter().map(|(k, vel)| on(*k, *vel)));
        }
        if pos <= secs(30.0) && end > secs(30.0) {
            ev.extend(keys.iter().map(|(k, _)| off(*k)));
        }
        v[SCENE] = ((tsec / 7.5) as usize).min(3) as f32;
        let t = host(bpm, tsec * bpm / 60.0);
        p.damb
            .process(&v, &t, &ev, &mut l[pos..end], &mut r[pos..end], &mut []);
        if pos <= secs(1.0) && end > secs(1.0) {
            heard = heard_now(&p, &v);
        }
        pos = end;
    }
    let (lo, med, hi_note) = if heard.is_empty() {
        (0, 0, 0)
    } else {
        (heard[0], heard[heard.len() / 2], heard[heard.len() - 1])
    };
    let (centroid, upper, low, lowmid, hi) = shape(&spectrum(&l, &r, secs(1.0), secs(30.0)));
    let (hand_med, hand_hi, hand_upper) = hand(text, d);
    Row {
        name: pr.name,
        lo,
        med,
        hi: hi_note,
        centroid,
        low,
        lowmid,
        lufs: nirumasterlab_core::offline::integrated(&l, &r, SR as u32),
        upper,
        hi_share: hi,
        hand_med,
        hand_hi,
        hand_upper,
    }
}

/// Every factory patch measured under `d`, on all cores.
pub(crate) fn measure_all(d: Defaults) -> Vec<Row> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let out = std::sync::Mutex::new(Vec::new());
    // NIRUDAMB_REG_ONLY="Patch,Patch": measure only those.
    let only = std::env::var("NIRUDAMB_REG_ONLY").unwrap_or_default();
    let factory: Vec<&str> = FACTORY
        .iter()
        .copied()
        .filter(|t| {
            only.is_empty()
                || only
                    .split(',')
                    .any(|n| t.contains(&format!("name = \"{}\"", n.trim())))
        })
        .collect();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(factory.len());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= factory.len() {
                    break;
                }
                let row = measure(factory[i], d);
                out.lock().unwrap().push((i, row));
            });
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

fn note_name(n: i32) -> &'static str {
    crate::names::NOTE_NAMES[n.clamp(0, 127) as usize]
}

/// The brightness window the factory patches sit in at the shipped
/// default (NOTES.md, "REGISTER"): the centroid above 150 Hz of the audit
/// chord and of the high hand, and the low end of the audit chord (below
/// 120 Hz and from 120 to 400 Hz) so darker never means muddy.
pub(crate) const UPPER_MAX: f32 = 900.0;
pub(crate) const HAND_UPPER_MAX: f32 = 950.0;
pub(crate) const HAND_HI_MAX: f32 = 0.12;
pub(crate) const LOW_MAX: f32 = 0.86;
pub(crate) const LOWMID_MAX: f32 = 0.70;
/// Patches whose job is the very low end (a sub engine, the input).
const LOW_EXEMPT: [&str; 2] = ["Iron Lung", "Live Input"];

fn parse_try(t: &str) -> Option<Defaults> {
    let w: Vec<&str> = t.split_whitespace().collect();
    (w.len() == 4).then(|| {
        Defaults {
            amount: w[0].parse().unwrap_or(0),
            unit: w[1].parse().unwrap_or(0),
            ceil: register::note_of(w[2]).unwrap_or(127),
            floor: register::note_of(w[3]).unwrap_or(0),
        }
        .sane()
    })
}

/// The factory brightness table (run alone, it uses every core):
///   cargo test --release -p nirudamb --lib factory_brightness -- --ignored --nocapture
/// `NIRUDAMB_REG_TRY="amount unit ceiling floor; ..."` measures candidate
/// defaults too; `NIRUDAMB_REG_NEUTRAL=1` adds 0.22's column (no register).
#[test]
#[ignore]
fn factory_brightness_at_the_default() {
    let _alone = crate::tests::alone();
    let mut cols: Vec<(String, Defaults)> = Vec::new();
    if std::env::var("NIRUDAMB_REG_NEUTRAL").is_ok() {
        cols.push(("0.22".into(), Defaults::NEUTRAL));
    }
    if let Ok(t) = std::env::var("NIRUDAMB_REG_TRY") {
        for c in t.split(';') {
            if let Some(d) = parse_try(c) {
                cols.push((c.trim().to_string(), d));
            }
        }
    }
    cols.push(("default".into(), Defaults::BUILTIN));
    let mut last = Vec::new();
    for (label, d) in &cols {
        let rows = measure_all(*d);
        eprintln!(
            "\n== {label}: amount {} unit {} ceiling {} floor {}",
            d.amount,
            d.unit,
            note_name(d.ceil as i32),
            note_name(d.floor as i32)
        );
        eprintln!("ROW | patch | chord notes | median | hand median | centroid | upper centroid | >2 kHz | hand upper | hand >2 kHz | <120 Hz | 120-400 Hz | LUFS");
        for r in &rows {
            eprintln!(
                "ROW | {} | {}-{} | {} | {} | {:.0} | {:.0} | {:.1} % | {:.0} | {:.1} % | {:.0} % | {:.0} % | {:.1}",
                r.name,
                note_name(r.lo),
                note_name(r.hi),
                note_name(r.med),
                note_name(r.hand_med),
                r.centroid,
                r.upper,
                r.hi_share * 100.0,
                r.hand_upper,
                r.hand_hi * 100.0,
                r.low * 100.0,
                r.lowmid * 100.0,
                r.lufs
            );
        }
        let med = |f: &dyn Fn(&Row) -> f32| {
            let mut x: Vec<f32> = rows.iter().map(f).collect();
            x.sort_by(|a, b| a.total_cmp(b));
            x[x.len() / 2]
        };
        let mean = |f: &dyn Fn(&Row) -> f32| rows.iter().map(f).sum::<f32>() / rows.len() as f32;
        eprintln!(
            "SUM | {label} | upper centroid median {:.0} mean {:.0} | hand upper median {:.0} | >2 kHz mean {:.1} % hand {:.1} % | <120 mean {:.0} % | 120-400 mean {:.0} % | hand median note {}",
            med(&|r| r.upper),
            mean(&|r| r.upper),
            med(&|r| r.hand_upper),
            mean(&|r| r.hi_share) * 100.0,
            mean(&|r| r.hand_hi) * 100.0,
            mean(&|r| r.low) * 100.0,
            mean(&|r| r.lowmid) * 100.0,
            note_name(med(&|r| r.hand_med as f32) as i32),
        );
        last = rows;
    }
    let mut bad = Vec::new();
    for r in &last {
        if r.upper > UPPER_MAX || r.hand_upper > HAND_UPPER_MAX || r.hand_hi > HAND_HI_MAX {
            bad.push(format!(
                "{} upper {:.0} hand {:.0} hand above 2 kHz {:.2}",
                r.name, r.upper, r.hand_upper, r.hand_hi
            ));
        }
        if !LOW_EXEMPT.contains(&r.name.as_str()) && (r.low > LOW_MAX || r.lowmid > LOWMID_MAX) {
            bad.push(format!(
                "{} low {:.2} lowmid {:.2}",
                r.name, r.low, r.lowmid
            ));
        }
    }
    assert!(bad.is_empty(), "outside the brightness window: {bad:?}");
}

/// A patch change while a key is held, to a patch whose rule differs (its
/// key's root): the held key is played again once in the new patch, and
/// let go, nothing is left sounding (0.23: the rule's move and the
/// patch's retrigger both voiced it, one note hung).
#[test]
fn a_patch_change_under_a_held_key_leaves_nothing_hung() {
    let _alone = crate::tests::alone();
    for prog in 1..12u8 {
        let mut p = instance(SR);
        let v = defaults();
        let mut l = vec![0.0; 256];
        let mut r = vec![0.0; 256];
        let ev = |kind| Note {
            offset: 37,
            kind,
            channel: 0,
        };
        let mut run = |p: &mut NiruDamb, notes: &[Note]| {
            p.damb
                .process(&v, &Transport::default(), notes, &mut l, &mut r, &mut []);
        };
        run(
            &mut p,
            &[ev(NoteKind::On {
                key: 48,
                velocity: 0.8,
            })],
        );
        for _ in 0..8 {
            run(&mut p, &[]);
        }
        run(&mut p, &[ev(NoteKind::Program(prog))]);
        for _ in 0..40 {
            run(&mut p, &[]);
        }
        run(
            &mut p,
            &[ev(NoteKind::Off {
                key: 48,
                velocity: 0.0,
            })],
        );
        for _ in 0..((SR * 30.0) as usize / 256) {
            run(&mut p, &[]);
        }
        for c in 0..CHANNELS {
            let n = p.shared.scope[scope::CH + c * scope::CH_STRIDE + 2].get();
            assert_eq!(n, 0.0, "program {prog}: channel {} holds {n} notes", c + 1);
        }
    }
}

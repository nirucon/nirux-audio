//! The instrument as a whole: timing, choke, repeat, swell, learn,
//! samples (loading and missing), state and stability.
use crate::engine::{scope, sget, sset, Engine, CHUNK};
use crate::loader::{self, Hand};
use crate::params::*;
use niruaudio::plugin::{Note, NoteKind, Transport};
use niruaudio::shared::Shared;
use std::sync::Arc;

const SR: f32 = 48000.0;

pub fn shared() -> Arc<Shared> {
    let mut s = Shared::with_extras(&PARAMS, STRING_KEYS.len(), scope::END);
    s.init_data(DATA_LEN);
    Arc::new(s)
}

fn engine() -> (Engine, Arc<Shared>, Arc<Hand>) {
    let s = shared();
    let h = Arc::new(Hand::new());
    (Engine::new(SR, s.clone(), h.clone()), s, h)
}

fn on(offset: u32, key: u8, velocity: f32) -> Note {
    Note {
        offset,
        kind: NoteKind::On { key, velocity },
        channel: 0,
    }
}

fn off(offset: u32, key: u8) -> Note {
    Note {
        offset,
        kind: NoteKind::Off { key, velocity: 0.0 },
        channel: 0,
    }
}

/// A plain kit: one dry pad (no space, no sends, no master effects).
fn dry() -> Vec<f32> {
    let mut v = defaults();
    for p in 0..PADS {
        v[pp(p, P_SOURCE)] = SRC_EMPTY as f32;
        v[pp(p, P_DISTANCE)] = 0.0;
        v[pp(p, P_REVERB)] = 0.0;
        v[pp(p, P_DELAY)] = 0.0;
        v[pp(p, P_VARY)] = 0.0;
    }
    v[MACRO_DISTANCE] = 0.0;
    v[DLY_ON] = 0.0;
    v[REV_ON] = 0.0;
    v[GLUE_ON] = 0.0;
    v[pp(0, P_SOURCE)] = (SRC_FIRST_MODEL + 13) as f32; // Wood Log
    v
}

fn transport(bpm: f64, beats: Option<f64>) -> Transport {
    Transport {
        playing: true,
        tempo: bpm,
        beats,
        ..Default::default()
    }
}

/// Render `n` samples in blocks of `block` with `notes` in the first.
fn run(
    e: &mut Engine,
    v: &[f32],
    n: usize,
    block: usize,
    notes: &[Note],
    bpm: f64,
) -> (Vec<f32>, Vec<f32>) {
    let mut ol = Vec::new();
    let mut or = Vec::new();
    let mut done = 0;
    while done < n {
        let m = block.min(n - done);
        let ns: &[Note] = if done == 0 { notes } else { &[] };
        let mut l = vec![0.0; m];
        let mut r = vec![0.0; m];
        let t = transport(bpm, Some(done as f64 / SR as f64 * bpm / 60.0));
        e.process(v, &t, ns, &mut l, &mut r, &mut []);
        ol.extend(l);
        or.extend(r);
        done += m;
    }
    (ol, or)
}

#[test]
fn a_hit_lands_on_its_sample() {
    let v = dry();
    for at in [0u32, 1, 63, 64, 300, 511] {
        let (mut e, _s, _h) = engine();
        let (l, _) = run(&mut e, &v, 2048, 512, &[on(at, 36, 1.0)], 60.0);
        let first = l.iter().position(|x| x.abs() > 1e-5).unwrap();
        assert!(
            first >= at as usize && first <= at as usize + 2,
            "at {at}: first sound at {first}"
        );
    }
}

#[test]
fn distance_delays_and_darkens() {
    let mut v = dry();
    let (mut e, _s, _h) = engine();
    let (near, _) = run(&mut e, &v, 24000, 256, &[on(0, 36, 1.0)], 60.0);
    v[pp(0, P_DISTANCE)] = 100.0;
    v[MACRO_DISTANCE] = 50.0;
    let (mut e, _s, _h) = engine();
    let (far, _) = run(&mut e, &v, 24000, 256, &[on(0, 36, 1.0)], 60.0);
    let first = |x: &[f32]| x.iter().position(|s| s.abs() > 1e-4).unwrap();
    assert!(
        first(&far) > first(&near) + (0.03 * SR) as usize,
        "{} {}",
        first(&far),
        first(&near)
    );
    let pk = |x: &[f32]| x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(pk(&far) < pk(&near) * 0.8);
}

#[test]
fn a_choke_group_silences_the_other_pad() {
    let mut v = dry();
    v[pp(0, P_SOURCE)] = (SRC_FIRST_MODEL + 9) as f32; // Gong: long
    v[pp(1, P_SOURCE)] = (SRC_FIRST_MODEL + 13) as f32;
    v[pp(0, P_OUTPUT)] = 1.0;
    let tail = |choke: bool| {
        let mut v = v.clone();
        if choke {
            v[pp(0, P_CHOKE)] = 1.0;
            v[pp(1, P_CHOKE)] = 1.0;
        }
        let (mut e, _s, _h) = engine();
        let mut a0 = vec![0.0f32; 512];
        let mut a1 = vec![0.0f32; 512];
        let mut energy = 0.0f32;
        for b in 0..60 {
            let notes = match b {
                0 => vec![on(0, 36, 1.0)],
                20 => vec![on(0, 37, 1.0)],
                _ => vec![],
            };
            let mut l = vec![0.0; 512];
            let mut r = vec![0.0; 512];
            a0.fill(0.0);
            a1.fill(0.0);
            let mut aux: Vec<niruaudio::plugin::AuxBus> = vec![(&mut a0[..], &mut a1[..])];
            e.process(&v, &transport(60.0, None), &notes, &mut l, &mut r, &mut aux);
            if b > 24 {
                energy += a0.iter().map(|x| x * x).sum::<f32>();
            }
        }
        energy
    };
    let free = tail(false);
    let choked = tail(true);
    assert!(free > 1e-3, "{free}");
    assert!(choked < free * 1e-4, "choked {choked} free {free}");
}

#[test]
fn holding_a_key_repeats_in_time() {
    let mut v = dry();
    v[REPEAT] = 1.0; // 1/4
    let (mut e, _s, _h) = engine();
    let bpm = 120.0;
    let n = (SR * 2.2) as usize;
    let mut done = 0;
    let mut at = Vec::new();
    let mut seen = 0;
    while done < n {
        let notes: Vec<Note> = if done == 0 {
            vec![on(0, 36, 0.9)]
        } else if done == (SR * 2.1) as usize / CHUNK * CHUNK {
            vec![off(0, 36)]
        } else {
            vec![]
        };
        let mut l = vec![0.0; CHUNK];
        let mut r = vec![0.0; CHUNK];
        e.process(
            &v,
            &transport(bpm, Some(done as f64 / SR as f64 * 2.0)),
            &notes,
            &mut l,
            &mut r,
            &mut [],
        );
        if e.hit_count() != seen {
            seen = e.hit_count();
            at.push(done);
        }
        done += CHUNK;
    }
    // 0, 0.5, 1.0, 1.5, 2.0 s.
    assert_eq!(at.len(), 5, "{at:?}");
    for (k, a) in at.iter().enumerate() {
        let want = (k as f32 * 0.5 * SR) as usize;
        assert!(
            a.abs_diff(want) <= CHUNK,
            "repeat {k} at {a}, wanted {want}"
        );
    }
}

#[test]
fn a_swell_lands_its_hit_on_the_beat() {
    let mut v = dry();
    v[pp(0, P_SWELL)] = 2.0; // 1/4
    let (mut e, _s, _h) = engine();
    let mut done = 0;
    let mut first_hit = None;
    let mut early = 0.0f32;
    while done < SR as usize * 2 {
        let notes = if done == 0 {
            vec![on(0, 36, 1.0)]
        } else {
            vec![]
        };
        let mut l = vec![0.0; CHUNK];
        let mut r = vec![0.0; CHUNK];
        e.process(&v, &transport(60.0, None), &notes, &mut l, &mut r, &mut []);
        if first_hit.is_none() && e.hit_count() > 0 {
            first_hit = Some(done);
        }
        if done < SR as usize / 2 {
            early += l.iter().map(|x| x.abs()).sum::<f32>();
        }
        done += CHUNK;
    }
    // A quarter at 60 BPM: the hit one second later, the swell before it.
    let at = first_hit.unwrap();
    assert!(at.abs_diff(SR as usize) <= CHUNK, "{at}");
    assert!(early > 0.0);
}

#[test]
fn learn_takes_the_next_key() {
    let v = dry();
    let (mut e, s, _h) = engine();
    let mut vv = v.clone();
    sset(&s, scope::LEARN, 3.0); // pad 3
    run(&mut e, &vv, 512, 512, &[on(5, 50, 0.8)], 60.0);
    assert_eq!(s.get(NOTE_MAP) as usize, MAP_LEARNED);
    assert_eq!(s.get(pp(2, P_NOTE)), 50.0);
    // The others keep the keys they had.
    assert_eq!(s.get(pp(0, P_NOTE)), 36.0);
    assert_eq!(sget(&s, scope::LEARN), 0.0);
    vv[NOTE_MAP] = MAP_LEARNED as f32;
    vv[pp(2, P_NOTE)] = 50.0;
    assert_eq!(pad_key(&vv, MAP_LEARNED, 2), 50);
}

#[test]
fn white_keys_map_from_c3() {
    let mut v = defaults();
    v[NOTE_MAP] = MAP_WHITE as f32;
    let keys: Vec<u8> = (0..PADS).map(|p| pad_key(&v, MAP_WHITE, p)).collect();
    assert_eq!(keys, vec![60, 62, 64, 65, 67, 69, 71, 72]);
    assert_eq!(note_name(60), "C3");
    assert_eq!(note_name(36), "C1");
    assert_eq!(note_name(43), "G1");
}

fn write_wav(path: &std::path::Path, secs: f32) {
    let n = (secs * 44100.0) as usize;
    let x: Vec<f32> = (0..n)
        .map(|i| 0.4 * (i as f32 * 0.03).sin() * (-(i as f32) / 6000.0).exp())
        .collect();
    std::fs::write(
        path,
        niruaudio::audiofile::write_aiff(44100, &[x.clone(), x]),
    )
    .unwrap();
}

#[test]
fn a_sample_pad_loads_and_plays_its_layers() {
    let dir = std::env::temp_dir().join(format!("nirupulse-smp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("hit a.aiff");
    let b = dir.join("hit b.aiff");
    write_wav(&a, 0.5);
    write_wav(&b, 0.3);
    let mut v = dry();
    v[pp(0, P_SOURCE)] = SRC_SAMPLE as f32;
    let (mut e, s, h) = engine();
    s.set_string(str_slot(0, 0), &a.to_string_lossy());
    s.set_string(str_slot(0, 1), &b.to_string_lossy());
    let (smp, info) = loader::load_pad(&s, 0);
    let smp = smp.expect("decoded");
    assert_eq!(smp.spans.len(), 2);
    assert_eq!(smp.rate, 44100.0);
    assert!(info.missing.iter().all(Option::is_none));
    assert_eq!(info.layers(), 2);
    assert!(s.data_get(sig_word(0, 0)) > 0, "the file's size is kept");
    h.put(0, Some(smp));
    let (l, _) = run(&mut e, &v, 24000, 256, &[on(10, 36, 1.0)], 60.0);
    let pk = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(pk > 0.05, "{pk}");
    assert!(l.iter().all(|x| x.is_finite()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_sample_is_reported_and_silent() {
    let mut v = dry();
    v[pp(0, P_SOURCE)] = SRC_SAMPLE as f32;
    let (mut e, s, h) = engine();
    s.set_string(str_slot(0, 0), "/nowhere/at/all/thud.wav");
    let (smp, info) = loader::load_pad(&s, 0);
    assert!(smp.is_none());
    assert_eq!(info.missing[0].as_deref(), Some("not found"));
    assert!(info.any_missing());
    assert_eq!(crate::kit::missing(&s).len(), 1);
    h.put(0, smp);
    let (l, _) = run(&mut e, &v, 4096, 256, &[on(0, 36, 1.0)], 60.0);
    assert!(l.iter().all(|x| *x == 0.0));
}

#[test]
fn state_round_trips_with_samples_and_learned_keys() {
    use crate::NiruPulse;
    let a = shared();
    a.set(pp(3, P_PITCH), -7.0);
    a.set(NOTE_MAP, MAP_LEARNED as f32);
    a.set(pp(3, P_NOTE), 61.0);
    a.set_string(str_slot(3, 1), "/some/where/low.wav");
    a.data_set(sig_word(3, 1), 12345);
    let text = niruaudio::plugin::save_state::<NiruPulse>(&a);
    let b = shared();
    assert!(niruaudio::plugin::load_state::<NiruPulse>(&b, &text));
    assert_eq!(b.get(pp(3, P_PITCH)), -7.0);
    assert_eq!(b.get(NOTE_MAP) as usize, MAP_LEARNED);
    assert_eq!(b.get(pp(3, P_NOTE)), 61.0);
    assert_eq!(b.string(str_slot(3, 1)), "/some/where/low.wav");
    assert_eq!(b.data_get(sig_word(3, 1)), 12345);
}

#[test]
fn reversed_synth_pads_play_once_baked() {
    let mut v = dry();
    v[pp(0, P_SOURCE)] = (SRC_FIRST_MODEL + 9) as f32; // Gong
    v[pp(0, P_REVERSE)] = 1.0;
    let (mut e, s, _h) = engine();
    let (l, _) = run(
        &mut e,
        &v,
        (SR * 6.0) as usize,
        256,
        &[on(0, 36, 1.0)],
        60.0,
    );
    assert_eq!(sget(&s, scope::REV_READY), 1.0);
    let pk = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(pk > 0.01 && l.iter().all(|x| x.is_finite()), "{pk}");
    // Reversed: it grows, so its loudest is late.
    let at = l.iter().position(|x| x.abs() >= pk * 0.99).unwrap();
    assert!(at > (SR * 0.5) as usize, "{at}");
}

/// Every source on every pad with everything on and pushed: finite, under
/// the ceiling, silent at the end of its tail, any block size.
#[test]
fn everything_on_stays_finite_and_under_the_ceiling() {
    let mut v = defaults();
    for p in 0..PADS {
        v[pp(p, P_ENSEMBLE)] = 11.0;
        v[pp(p, P_DRIVE)] = 100.0;
        v[pp(p, P_SWEEP)] = if p % 2 == 0 { 100.0 } else { -100.0 };
        v[pp(p, P_DISTANCE)] = (p * 14) as f32;
        v[pp(p, P_LEVEL)] = 6.0;
        v[pp(p, P_SWELL)] = (p % 5) as f32;
        v[pp(p, P_REVERSE)] = if p == 3 { 1.0 } else { 0.0 };
    }
    for g in [DRV_ON, SWP_ON, DEG_ON, GLUE_ON, DLY_ON, REV_ON] {
        v[g] = 1.0;
    }
    v[MASTER] = 6.0;
    for round in 0..(SOURCE_COUNT.div_ceil(PADS)) {
        for p in 0..PADS {
            v[pp(p, P_SOURCE)] = ((round * PADS + p) % SOURCE_COUNT) as f32;
        }
        let (mut e, _s, _h) = engine();
        let notes: Vec<Note> = (0..PADS as u8)
            .map(|k| on(k as u32 * 3, 36 + k, 1.0))
            .collect();
        for block in [1usize, 37, 512] {
            let (l, r) = run(&mut e, &v, 12000, block, &notes, 60.0);
            for x in l.iter().chain(&r) {
                assert!(
                    x.is_finite() && x.abs() <= crate::master::CEILING + 1e-5,
                    "{x}"
                );
            }
        }
    }
}

#[test]
fn bend_and_the_wheel_move_sounding_hits_safely() {
    let mut v = dry();
    v[pp(0, P_SOURCE)] = (SRC_FIRST_MODEL + 8) as f32; // Dark Bell
    let (mut e, _s, _h) = engine();
    let notes = vec![
        on(0, 36, 1.0),
        Note {
            offset: 100,
            kind: NoteKind::Bend(1.0),
            channel: 0,
        },
        Note {
            offset: 200,
            kind: NoteKind::Cc(1, 1.0),
            channel: 0,
        },
    ];
    let (l, _) = run(&mut e, &v, 48000, 128, &notes, 60.0);
    assert!(l.iter().all(|x| x.is_finite()));
    assert!(l.iter().any(|x| x.abs() > 1e-3));
}

#[test]
fn all_sound_off_stops_everything_at_once() {
    let mut v = dry();
    v[REV_ON] = 1.0;
    v[pp(0, P_REVERB)] = 100.0;
    let (mut e, _s, _h) = engine();
    run(&mut e, &v, 4800, 256, &[on(0, 36, 1.0)], 60.0);
    let (l, _) = run(
        &mut e,
        &v,
        4800,
        256,
        &[Note {
            offset: 0,
            kind: NoteKind::AllOff { sound: true },
            channel: 0,
        }],
        60.0,
    );
    let late = l[2400..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(
        late < 1e-4,
        "{late} at {:?}",
        l.iter().rposition(|x| x.abs() >= 1e-4)
    );
    assert!(e.idle() || late < 1e-4);
}

// ------------------------------------------------------------ controllers

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn bank_b_plays_the_pads_ghosts_on_the_ghost_channel() {
    let v = dry();
    let (mut e, _s, _h) = engine();
    let (full, _) = run(&mut e, &v, 24000, 512, &[on(0, 36, 1.0)], 60.0);
    let (mut e, _s, _h) = engine();
    let mut ghost_note = on(0, 44, 1.0);
    ghost_note.channel = 9;
    let (ghost, _) = run(&mut e, &v, 24000, 512, &[ghost_note], 60.0);
    // It sounds, softer and darker (0.4 of the gain before the pad's
    // tone and the output stage: measured about 4.4 dB lower in RMS).
    let (a, b) = (rms(&full), rms(&ghost));
    assert!(b > 0.0 && b < a * 0.7, "{a} {b}");
    // On another channel (the keys), or with the Ghost Channel off (a
    // project from before 0.30), note 44 is nothing, as before.
    let (mut e, _s, _h) = engine();
    let (keys, _) = run(&mut e, &v, 24000, 512, &[on(0, 44, 1.0)], 60.0);
    assert_eq!(rms(&keys), 0.0);
    let mut off = v.clone();
    off[GHOST_CH] = 0.0;
    let (mut e, _s, _h) = engine();
    let (old, _) = run(&mut e, &off, 24000, 512, &[ghost_note], 60.0);
    assert_eq!(rms(&old), 0.0);
    assert_eq!(PARAMS[GHOST_CH].legacy, Some(0.0));
    assert_eq!(crate::engine::ghost_pad(44), Some(0));
    assert_eq!(crate::engine::ghost_pad(51), Some(7));
    assert_eq!(crate::engine::ghost_pad(43), None);
    // A pad learned to 44 plays itself there, not a ghost.
    let mut lv = dry();
    lv[NOTE_MAP] = MAP_LEARNED as f32;
    for p in 0..PADS {
        lv[pp(p, P_NOTE)] = 60.0 + p as f32;
    }
    lv[pp(0, P_NOTE)] = 44.0;
    let (mut e, _s, _h) = engine();
    let (learned, _) = run(&mut e, &lv, 24000, 512, &[on(0, 44, 1.0)], 60.0);
    assert!(
        (rms(&learned) - a).abs() < a * 0.05,
        "{} {a}",
        rms(&learned)
    );
}

#[test]
fn the_sustain_pedal_holds_a_repeating_pad() {
    let mut v = dry();
    v[REPEAT] = 1.0; // 1/4
    let bpm = 120.0;
    let count = |pedal: bool| {
        let (mut e, _s, _h) = engine();
        let n = (SR * 2.2) as usize;
        let mut done = 0;
        let mut hits = 0;
        let mut seen = 0;
        while done < n {
            let mut notes: Vec<Note> = Vec::new();
            if done == 0 {
                if pedal {
                    notes.push(Note {
                        offset: 0,
                        kind: NoteKind::Cc(64, 1.0),
                        channel: 0,
                    });
                }
                notes.push(on(0, 36, 0.9));
            } else if done == (SR * 0.2) as usize / CHUNK * CHUNK {
                notes.push(off(0, 36));
            }
            let mut l = vec![0.0; CHUNK];
            let mut r = vec![0.0; CHUNK];
            e.process(
                &v,
                &transport(bpm, Some(done as f64 / SR as f64 * 2.0)),
                &notes,
                &mut l,
                &mut r,
                &mut [],
            );
            if e.hit_count() != seen {
                seen = e.hit_count();
                hits += 1;
            }
            done += CHUNK;
        }
        hits
    };
    // Let go at once: one hit. With the pedal down it repeats on.
    assert_eq!(count(false), 1);
    assert_eq!(count(true), 5);
}

#[test]
fn the_hardware_knobs_are_shown_in_the_editor() {
    use niruaudio::plugin::Plugin;
    let spec = niruaudio::plugin::editor_spec::<crate::NiruPulse>();
    let knobs = crate::NiruPulse::hw_knobs();
    assert_eq!(knobs.len(), 8);
    niruaudio::hw::check(knobs, crate::NiruPulse::params(), &spec).unwrap();
}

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

// ------------------------------------------------ Repeat Grid (0.31)

/// Hold pad 1 from `press_at` for the rest of `n` samples in blocks of
/// `block`, with the song position `beats(done)` and `playing`; the
/// samples at which a hit started (to within a block).
fn grid_hits(
    v: &[f32],
    bpm: f64,
    block: usize,
    n: usize,
    playing: bool,
    press_at: usize,
    beats: impl Fn(usize) -> Option<f64>,
) -> Vec<usize> {
    let (mut e, _s, _h) = engine();
    let mut done = 0;
    let mut at = Vec::new();
    let mut seen = 0;
    let mut l = vec![0.0; block];
    let mut r = vec![0.0; block];
    while done < n {
        let m = block.min(n - done);
        let notes: Vec<Note> = if done <= press_at && press_at < done + m {
            vec![on((press_at - done) as u32, 36, 0.9)]
        } else {
            vec![]
        };
        let t = Transport {
            playing,
            tempo: bpm,
            beats: beats(done),
            ..Default::default()
        };
        e.process(v, &t, &notes, &mut l[..m], &mut r[..m], &mut []);
        if e.hit_count() != seen {
            seen = e.hit_count();
            at.push(done);
        }
        done += m;
    }
    at
}

fn grid_kit(repeat: f32) -> Vec<f32> {
    let mut v = dry();
    v[REPEAT] = repeat;
    v[REPEAT_GRID] = GRID_BEAT as f32;
    v
}

fn assert_near(at: &[usize], want: &[usize], tol: usize, what: &str) {
    assert_eq!(at.len(), want.len(), "{what}: {at:?} wanted {want:?}");
    for (a, w) in at.iter().zip(want) {
        assert!(a.abs_diff(*w) <= tol, "{what}: hit at {a}, wanted {w}");
    }
}

/// Pressed off the grid, the press sounds at once and the repeats land
/// on the song's beats (any tempo, any block size).
#[test]
fn grid_repeats_land_on_the_song_beats() {
    let v = grid_kit(1.0); // 1/4
    for bpm in [60.0, 97.3, 133.0] {
        let spb = SR as f64 * 60.0 / bpm;
        for (block, beats_long) in [(1usize, 2.5f64), (64, 4.5), (256, 4.5), (1000, 4.5)] {
            let b0 = 10.3;
            let n = (beats_long * spb) as usize;
            let at = grid_hits(&v, bpm, block, n, true, 0, |d| Some(b0 + d as f64 / spb));
            let mut want = vec![0usize];
            let mut k = 11.0;
            while (k - b0) * spb < n as f64 {
                want.push(((k - b0) * spb) as usize);
                k += 1.0;
            }
            assert_near(&at, &want, block, &format!("{bpm} BPM, block {block}"));
        }
    }
    // Bars of the host's meter, from its bar start (3/4 bars from 0.5).
    let v = grid_kit(3.0); // 1 bar
    let spb = SR as f64 * 60.0 / 120.0;
    let (mut e, _s, _h) = engine();
    let mut seen = 0;
    let mut at = Vec::new();
    let n = (13.0 * spb) as usize;
    let mut done = 0;
    let mut l = vec![0.0; 128];
    let mut r = vec![0.0; 128];
    while done < n {
        let b = 0.5 + done as f64 / spb;
        let t = Transport {
            playing: true,
            tempo: 120.0,
            beats: Some(b),
            tsig: Some((3, 4)),
            bar_start: Some(0.5 + ((b - 0.5) / 3.0).floor() * 3.0),
            ..Default::default()
        };
        let notes = if done == 0 {
            vec![on(0, 36, 0.9)]
        } else {
            vec![]
        };
        e.process(&v, &t, &notes, &mut l, &mut r, &mut []);
        if e.hit_count() != seen {
            seen = e.hit_count();
            at.push(done);
        }
        done += 128;
    }
    // Pressed on a bar line: the next lines 3, 6, 9 and 12 beats later.
    let want: Vec<usize> = [0.0, 3.0, 6.0, 9.0, 12.0]
        .iter()
        .map(|b| (b * spb) as usize)
        .collect();
    assert_near(&at, &want, 128, "3/4 bars");
}

/// A press just before a line is that line's hit: no second hit right
/// after it.
#[test]
fn a_press_just_before_a_line_is_not_doubled() {
    let v = grid_kit(1.0);
    let spb = SR as f64;
    let at = grid_hits(&v, 60.0, 64, (2.5 * spb) as usize, true, 0, |d| {
        Some(10.98 + d as f64 / spb)
    });
    // The press, then beats 12 and 13 (11 was the press).
    let want = [0usize, (1.02 * spb) as usize, (2.02 * spb) as usize];
    assert_near(&at, &want, 64, "just before a line");
}

/// A loop back in the song: the repeats go on from the new place on its
/// grid, without a burst of hits.
#[test]
fn a_loop_back_keeps_the_grid() {
    let v = grid_kit(1.0);
    let spb = SR as f64 * 60.0 / 120.0;
    // Beats 0 to 3.6, then back to 0.7.
    let jump = (3.6 * spb) as usize / 64 * 64;
    let pos = move |d: usize| {
        if d < jump {
            d as f64 / spb
        } else {
            0.7 + (d - jump) as f64 / spb
        }
    };
    let at = grid_hits(&v, 120.0, 64, jump + (2.5 * spb) as usize, true, 0, |d| {
        Some(pos(d))
    });
    let jb = pos(jump);
    let want = [
        0usize,
        spb as usize,
        (2.0 * spb) as usize,
        (3.0 * spb) as usize,
        jump + ((1.0 - jb) * spb) as usize,
        jump + ((2.0 - jb) * spb) as usize,
        jump + ((3.0 - jb) * spb) as usize,
    ];
    assert_near(&at, &want, 64, "loop back");
}

/// The app's beat grid runs while its transport is stopped: the repeats
/// follow it. A stopped host's standing position does not: they count
/// from the press, as Key does.
#[test]
fn a_running_position_counts_while_stopped_a_standing_one_does_not() {
    let v = grid_kit(1.0);
    let spb = SR as f64;
    let press = 4 * 256 + 17;
    let n = press + (3.5 * spb) as usize;
    let running = grid_hits(&v, 60.0, 256, n, false, press, |d| {
        Some(7.25 + d as f64 / spb)
    });
    let p0 = 7.25 + press as f64 / spb;
    let first = ((p0.floor() + 1.0 - 7.25) * spb) as usize;
    let mut want = vec![press];
    for k in 0..3 {
        want.push(first + k * spb as usize);
    }
    assert_near(&running, &want, 256, "running while stopped");
    let standing = grid_hits(&v, 60.0, 256, n, false, press, |_| Some(5.5));
    let none = grid_hits(&v, 60.0, 256, n, false, press, |_| None);
    assert_eq!(standing, none);
    let want: Vec<usize> = (0..4).map(|k| press + k * spb as usize).collect();
    assert_near(&standing, &want, 256, "standing");
}

/// Key (a project from before 0.31) counts from the press exactly as
/// 0.30 did, also with the song playing off the grid; a saved project
/// without the parameter loads as Key, a new instance is on Beat.
#[test]
fn key_and_old_projects_count_from_the_press() {
    let mut key = grid_kit(1.0);
    key[REPEAT_GRID] = GRID_KEY as f32;
    let spb = SR as f64;
    let render = |v: &[f32], song: bool| {
        let (mut e, _s, _h) = engine();
        let mut out = Vec::new();
        let mut done = 0;
        while done < (3.5 * spb) as usize {
            let notes = if done == 0 {
                vec![on(5, 36, 0.9)]
            } else {
                vec![]
            };
            let mut l = vec![0.0; 256];
            let mut r = vec![0.0; 256];
            let beats = song.then_some(10.3 + done as f64 / spb);
            e.process(v, &transport(60.0, beats), &notes, &mut l, &mut r, &mut []);
            out.extend(l);
            done += 256;
        }
        out
    };
    // Key with an off-grid song is the count from the press, sample for
    // sample (what 0.30 played).
    let a = render(&key, true);
    assert_eq!(a, render(&key, false));
    // On Beat the same press repeats elsewhere.
    assert_ne!(render(&grid_kit(1.0), true), a);
    // Projects and defaults.
    use niruaudio::plugin::{load_state, new_shared, save_state};
    assert_eq!(PARAMS[REPEAT_GRID].default, GRID_BEAT as f32);
    assert_eq!(PARAMS[REPEAT_GRID].legacy, Some(GRID_KEY as f32));
    let s = new_shared::<crate::NiruPulse>();
    let text = save_state::<crate::NiruPulse>(&s);
    assert!(text.contains("repeat_grid"), "{text}");
    let old: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("repeat_grid"))
        .map(|l| format!("{l}\n"))
        .collect();
    let s2 = new_shared::<crate::NiruPulse>();
    assert!(load_state::<crate::NiruPulse>(&s2, &old));
    assert_eq!(s2.get(REPEAT_GRID), GRID_KEY as f32);
    let s3 = new_shared::<crate::NiruPulse>();
    assert!(load_state::<crate::NiruPulse>(&s3, &text));
    assert_eq!(s3.get(REPEAT_GRID), GRID_BEAT as f32);
}

/// The sustain pedal keeps a pad repeating on the grid.
#[test]
fn the_pedal_holds_a_pad_on_the_grid() {
    let v = grid_kit(1.0);
    let spb = SR as f64 * 60.0 / 120.0;
    let (mut e, _s, _h) = engine();
    let mut seen = 0;
    let mut at = Vec::new();
    let mut done = 0;
    let n = (4.5 * spb) as usize;
    while done < n {
        let mut notes = Vec::new();
        if done == 0 {
            notes.push(Note {
                offset: 0,
                kind: NoteKind::Cc(64, 1.0),
                channel: 0,
            });
            notes.push(on(0, 36, 0.9));
        } else if done == 64 * 20 {
            notes.push(off(0, 36));
        }
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        let t = transport(120.0, Some(2.6 + done as f64 / spb));
        e.process(&v, &t, &notes, &mut l, &mut r, &mut []);
        if e.hit_count() != seen {
            seen = e.hit_count();
            at.push(done);
        }
        done += 64;
    }
    let want: Vec<usize> = [0.0, 0.4, 1.4, 2.4, 3.4, 4.4]
        .iter()
        .map(|b| (b * spb) as usize)
        .collect();
    assert_near(&at, &want, 64, "pedal");
}

/// 1.6.3: an offline render that starts right after the instrument is
/// made (a project just opened, a sample pad in its state) is the same
/// every time: it waits for the loader instead of hitting the pad before
/// its sample is in.
#[test]
fn offline_renders_from_a_fresh_instance_are_identical() {
    let dir = std::env::temp_dir().join(format!("nirupulse-offline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("hit.aiff");
    write_wav(&a, 0.5);
    let mut v = dry();
    v[pp(0, P_SOURCE)] = SRC_SAMPLE as f32;
    let take = |pause_ms: u64| {
        let (mut e, s, h) = engine();
        let lh = loader::spawn(s.clone(), h.clone()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        s.set_string(str_slot(0, 0), &a.to_string_lossy());
        let mut out = Vec::new();
        for k in 0..60 {
            let mut l = vec![0.0; 256];
            let mut r = vec![0.0; 256];
            let notes = [on(10, 36, 1.0)];
            let ns: &[Note] = if k == 0 { &notes } else { &[] };
            let t = Transport {
                offline: true,
                ..transport(60.0, Some(k as f64 * 256.0 / SR as f64))
            };
            e.process(&v, &t, ns, &mut l, &mut r, &mut []);
            out.extend(l);
            out.extend(r);
        }
        h.stop.store(true, std::sync::atomic::Ordering::Release);
        lh.join().unwrap();
        out
    };
    let x = take(0);
    assert!(x.iter().any(|s| s.abs() > 0.05), "the sample plays");
    for pause in [0, 3, 50] {
        let y = take(pause);
        assert!(
            x.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits()),
            "two offline renders differ"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

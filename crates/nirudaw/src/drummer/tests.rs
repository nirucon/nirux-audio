//! DRUMMER: the role resolver, grooves, .mid import, limb check,
//! phrases, rules and pad clean up. Generated fixtures only.
use super::grooves::{fills, starter, starters, PATTERN_TOMS};
use super::*;
use crate::model::{DrumView, Note, Project, Time, Track, TrackKind};
use crate::ops::{apply, Op, TrackField};
use std::sync::Arc;

fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
}

fn add(p: &mut Project, name: &str, plugin: Option<&str>) -> u32 {
    op(
        p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: name.into(),
            plugin: plugin.map(str::to_string),
            index: None,
        },
    );
    p.tracks.iter().map(|t| t.id).max().unwrap()
}

fn track_mut(p: &mut Project, id: u32) -> &mut Track {
    Arc::make_mut(p.tracks.iter_mut().find(|t| t.id == id).unwrap())
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("nirudaw-drummer-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const SNARE: Slot = Slot::new(Drum::Snare, Art::Hit, 0);
const KICK: Slot = Slot::new(Drum::Kick, Art::Hit, 0);
const HAT: Slot = Slot::new(Drum::Hihat, Art::Closed, 0);

fn hit(at: f64, slot: Slot, vel: u8) -> Hit {
    Hit {
        at,
        len: 0.25,
        slot,
        vel,
    }
}

#[test]
fn gm_keys_and_slots_go_both_ways() {
    let k = KitKeys::gm();
    for (key, s) in GM {
        assert_eq!(k.key(*s), Some(*key), "{s:?}");
        assert_eq!(k.slot(*key), Some(*s));
        assert_eq!(Slot::parse(&s.text()), Some(*s));
    }
    // The core keys of the brief.
    let want = [
        (Drum::Kick, Art::Hit, 0, 36),
        (Drum::Snare, Art::SideStick, 0, 37),
        (Drum::Snare, Art::Rimshot, 0, 40),
        (Drum::Hihat, Art::Pedal, 0, 44),
        (Drum::Hihat, Art::Open, 0, 46),
        (Drum::Ride, Art::Bell, 0, 53),
        (Drum::Cymbal, Art::Crash, 1, 57),
        (Drum::Cymbal, Art::China, 0, 52),
        (Drum::Snare, Art::Rim, 0, 60),
        (Drum::Hihat, Art::HalfOpen, 0, 66),
        (Drum::Cymbal, Art::Choke, 0, 70),
        (Drum::Ride, Art::Crash, 0, 74),
    ];
    for (d, a, i, key) in want {
        assert_eq!(k.key(Slot::new(d, a, i)), Some(key), "{d:?} {a:?}");
    }
    // Six-tom keys from a file read as toms.
    assert_eq!(gm_slot(50).map(|s| s.drum), Some(Drum::Tom));
    assert_eq!(gm_slot(47).map(|s| s.drum), Some(Drum::Tom));
}

#[test]
fn a_missing_slot_plays_the_nearest_the_kit_has() {
    let small = KitKeys::of(
        &[
            (36, KICK, "KICK".into()),
            (38, SNARE, "SNARE".into()),
            (42, HAT, "HAT".into()),
            (46, Slot::new(Drum::Hihat, Art::Open, 0), "HAT OPEN".into()),
            (49, Slot::new(Drum::Cymbal, Art::Crash, 0), "CRASH".into()),
            (57, Slot::new(Drum::Cymbal, Art::Crash, 1), "CRASH 2".into()),
            (48, Slot::new(Drum::Tom, Art::Hit, 0), "TOM 1".into()),
        ],
        KitFrom::Names,
    );
    // Half open plays open, tight plays closed.
    assert_eq!(
        small.key(Slot::new(Drum::Hihat, Art::HalfOpen, 0)),
        Some(46)
    );
    assert_eq!(
        small.key(Slot::new(Drum::Hihat, Art::TightClosed, 0)),
        Some(42)
    );
    // A third crash plays the second; a china plays a crash.
    assert_eq!(small.key(Slot::new(Drum::Cymbal, Art::Crash, 2)), Some(57));
    assert_eq!(small.key(Slot::new(Drum::Cymbal, Art::China, 0)), Some(49));
    // No ride: a crash stands in; a rimshot plays the snare.
    assert_eq!(small.key(Slot::new(Drum::Ride, Art::Bow, 0)), Some(49));
    assert_eq!(small.key(Slot::new(Drum::Snare, Art::Rimshot, 0)), Some(38));
    // No hi-hat pedal: nothing (a foot never becomes a hand).
    assert_eq!(small.key(Slot::new(Drum::Hihat, Art::Pedal, 0)), None);
}

#[test]
fn fit_to_kit_keeps_every_hit_on_its_drum() {
    // A groove written in General MIDI, fitted to a kit with its own keys.
    let gm = KitKeys::gm();
    let other = KitKeys::of(
        &[
            (24, KICK, "K".into()),
            (26, SNARE, "S".into()),
            (30, HAT, "H".into()),
            (31, Slot::new(Drum::Hihat, Art::Open, 0), "HO".into()),
            (33, Slot::new(Drum::Tom, Art::Hit, 0), "T1".into()),
            (34, Slot::new(Drum::Tom, Art::Hit, 1), "T2".into()),
            (35, Slot::new(Drum::Cymbal, Art::Crash, 0), "C".into()),
        ],
        KitFrom::Pack,
    );
    let notes = vec![
        Note(0.0, 0.25, 36, 100, 0),
        Note(0.0, 0.25, 49, 120, 0),
        Note(1.0, 0.25, 38, 100, 0),
        Note(1.5, 0.25, 46, 80, 0),
        Note(2.0, 0.25, 48, 90, 0),
        Note(2.25, 0.25, 45, 90, 0),
        Note(2.5, 0.25, 43, 90, 0),
        Note(2.75, 0.25, 41, 90, 0),
        Note(3.0, 0.25, 99, 90, 0),
    ];
    let (out, missing) = retarget(&notes, &gm, &other);
    assert_eq!(missing, 0);
    let keys: Vec<u8> = out.iter().map(|n| n.2).collect();
    // Four toms spread over two: high, high, low, low.
    assert_eq!(keys, vec![24, 35, 26, 31, 33, 33, 34, 34, 99]);
    // Velocities and times stay.
    for (a, b) in notes.iter().zip(&out) {
        assert_eq!((a.0, a.3), (b.0, b.3));
    }
    // And back: every drum on its General MIDI key again.
    let (back, _) = retarget(&out, &other, &gm);
    assert_eq!(back[0].2, 36);
    assert_eq!(back[2].2, 38);
    assert_eq!(back[3].2, 46);
}

#[test]
fn the_kit_of_one_midi_track_comes_from_its_piece_tracks() {
    let mut p = Project::new("drummer");
    let src = add(&mut p, "DRUMS", None);
    let pieces = [
        ("KICK_Deep", "=36"),
        ("SNARE_Dry", "Hit=38,Rimshot=40"),
        ("HAT", "Closed=42,Pedal=44,Open=46"),
        ("TOM_Hi", "=48"),
        ("TOM_Floor", "=41"),
        ("CRASH_Big", "=49"),
        ("AUX_SideStick", "=37"),
    ];
    for (id, map) in pieces {
        let t = add(&mut p, id, Some("nirusample"));
        let tr = track_mut(&mut p, t);
        let st = tr
            .instrument
            .as_ref()
            .map(|s| s.state.clone())
            .unwrap_or_default();
        let st = crate::drumkit::set_string(&st, "piece", id);
        let st = crate::drumkit::set_string(&st, "piece_map", map);
        tr.instrument = Some(Slot_(t, st));
        op(
            &mut p,
            Op::SetTrack {
                id: t,
                field: TrackField::MidiFrom(Some(src)),
            },
        );
    }
    let t = p.tracks.iter().find(|t| t.id == src).unwrap().clone();
    let k = kit_of(&p, &t, std::path::Path::new("/nonexistent"));
    assert_eq!(k.from, KitFrom::PieceTracks);
    assert_eq!(k.key(KICK), Some(36));
    assert_eq!(k.key(Slot::new(Drum::Snare, Art::Rimshot, 0)), Some(40));
    assert_eq!(k.key(Slot::new(Drum::Snare, Art::SideStick, 0)), Some(37));
    assert_eq!(k.key(Slot::new(Drum::Hihat, Art::Pedal, 0)), Some(44));
    assert_eq!(k.key(Slot::new(Drum::Hihat, Art::Open, 0)), Some(46));
    // The high tom is tom 1, the floor tom tom 2.
    assert_eq!(k.key(Slot::new(Drum::Tom, Art::Hit, 0)), Some(48));
    assert_eq!(k.key(Slot::new(Drum::Tom, Art::Hit, 1)), Some(41));
    assert_eq!(k.key(Slot::new(Drum::Cymbal, Art::Crash, 0)), Some(49));
}

#[allow(non_snake_case)]
fn Slot_(id: u32, state: String) -> crate::model::Slot {
    crate::model::Slot {
        id: id * 100 + 7,
        plugin: "nirusample".into(),
        state,
        bypass: false,
    }
}

#[test]
fn row_names_give_the_kit_when_nothing_else_does() {
    let mut p = Project::new("drummer");
    let id = add(&mut p, "BEAT", None);
    let tr = track_mut(&mut p, id);
    tr.instrument = None;
    for (k, n) in [
        (24, "Kick"),
        (25, "Snare"),
        (26, "Hat Closed"),
        (27, "Hat Open"),
        (28, "Ride Bell"),
        (29, "China"),
    ] {
        tr.drum.names.insert(k, n.into());
    }
    let t = p.tracks[0].clone();
    let k = kit_of(&p, &t, std::path::Path::new("/nonexistent"));
    assert_eq!(k.from, KitFrom::Names);
    assert_eq!(k.key(KICK), Some(24));
    assert_eq!(k.key(SNARE), Some(25));
    assert_eq!(k.key(HAT), Some(26));
    assert_eq!(k.key(Slot::new(Drum::Hihat, Art::Open, 0)), Some(27));
    assert_eq!(k.key(Slot::new(Drum::Ride, Art::Bell, 0)), Some(28));
    assert_eq!(k.key(Slot::new(Drum::Cymbal, Art::China, 0)), Some(29));
    // No names at all: General MIDI.
    let mut p2 = Project::new("drummer");
    let id2 = add(&mut p2, "X", None);
    track_mut(&mut p2, id2).instrument = None;
    let k2 = kit_of(&p2, &p2.tracks[0].clone(), std::path::Path::new("/x"));
    assert_eq!(k2.from, KitFrom::Gm);
}

#[test]
fn a_drum_pack_kit_gives_its_keys_by_role() {
    let d = tmp("pack");
    let x = vec![0.2f32; 480];
    for f in [
        "KICK_Test_v1_rr1.wav",
        "SNARE_Test_v1_rr1.wav",
        "HAT_Closed_v1_rr1.wav",
        "HAT_Open_v1_rr1.wav",
        "HAT_Pedal_v1_rr1.wav",
        "RIDE_Bow_v1_rr1.wav",
        "RIDE_Bell_v1_rr1.wav",
        "CRASH_A_v1_rr1.wav",
        "TOM_Hi_v1_rr1.wav",
        "TOM_Floor_v1_rr1.wav",
    ] {
        // Sounds sit in folders under the pack (docs/DRUMPACK.md).
        std::fs::create_dir_all(d.join("Hits")).unwrap();
        crate::capture::write_wav24(&d.join("Hits").join(f), 48_000, &x).unwrap();
    }
    let mut p = Project::new("drummer");
    let id = add(&mut p, "KIT", Some("nirudrums"));
    let tr = track_mut(&mut p, id);
    let s = tr.instrument.get_or_insert_with(|| crate::model::Slot {
        id: 9,
        plugin: "nirudrums".into(),
        state: String::new(),
        bypass: false,
    });
    s.plugin = "nirudrums".into();
    s.state = crate::drumkit::set_string(&s.state, "kit", &d.to_string_lossy());
    let t = p.tracks[0].clone();
    let kp = crate::drumkit::totracks::kit_path(&t, &d);
    let pk = kp.as_deref().map(niruaudio::drumpack::is_kit_pack);
    let rd = kp.as_deref().map(|k| {
        niruaudio::drumpack::read(k).map(|x| {
            (
                x.kits.len(),
                x.pieces.len(),
                niruaudio::drumpack::auto_kit(&x).map(|a| a.rows.len()),
            )
        })
    });
    let k = kit_of(&p, &t, &d);
    assert_eq!(
        k.from,
        KitFrom::Pack,
        "{kp:?} {pk:?} {rd:?} {:?}",
        t.instrument
    );
    for s in [
        KICK,
        SNARE,
        HAT,
        Slot::new(Drum::Hihat, Art::Open, 0),
        Slot::new(Drum::Hihat, Art::Pedal, 0),
        Slot::new(Drum::Ride, Art::Bell, 0),
        Slot::new(Drum::Cymbal, Art::Crash, 0),
        Slot::new(Drum::Tom, Art::Hit, 0),
    ] {
        let key = k.key(s).unwrap_or_else(|| panic!("{s:?} in {k:?}"));
        assert_eq!(k.slot(key).map(|x| x.drum), Some(s.drum), "{s:?}");
    }
    assert_eq!(k.count(Drum::Tom), 2);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn starter_grooves_are_all_there_and_playable() {
    let names: Vec<&str> = starters().iter().map(|p| p.name).collect();
    assert_eq!(
        names,
        vec![
            "BLAST BEAT",
            "D-BEAT",
            "DOOM HALF TIME",
            "FUNERAL DOOM",
            "BLACK METAL TREMOLO",
            "DEATH GALLOP",
            "AMBIENT RITUAL"
        ]
    );
    for p in starters().into_iter().chain(fills()) {
        assert!(!p.hits(0.0, p.beats()).is_empty(), "{}", p.name);
        // Every line as long as the others.
        let n = p.lines[0].1.len();
        assert!(p.lines.iter().all(|l| l.1.len() == n), "{}", p.name);
        assert!(p
            .lines
            .iter()
            .all(|l| l.0.drum != Drum::Tom || l.0.index < PATTERN_TOMS));
    }
    for p in starters() {
        assert!((p.beats() % 4.0).abs() < 1e-9, "{} whole bars", p.name);
        // A drummer plays them as written at their tempo (double kick
        // and blasts are fine).
        let bpm = p.bpm as f64;
        let hits = p.hits(0.0, 16.0);
        let flags = limbs::check(&hits, |b| b * 60.0 / bpm);
        assert!(flags.is_empty(), "{}: {flags:?}", p.name);
        // On a General MIDI kit every hit has a key.
        let (notes, dropped) = to_notes(&hits, &KitKeys::gm(), PATTERN_TOMS);
        assert_eq!(dropped, 0);
        assert_eq!(notes.len(), hits.len());
    }
    // A pattern repeats to fill a clip and stops at its end.
    let blast = starter("BLAST BEAT").unwrap();
    let h = blast.hits(0.0, 6.0);
    assert!(h.iter().all(|h| h.at < 6.0));
    assert_eq!(h.iter().filter(|h| h.slot == SNARE).count(), 12);
}

fn smf_bytes(events: &[(f64, [u8; 3])]) -> Vec<u8> {
    let out = crate::smf::Out {
        name: "drums".into(),
        events: events.iter().map(|(b, m)| (*b, 1u8, *m)).collect(),
        end: 4.0,
    };
    crate::smf::write("t", &Time::default(), 0.0, &[out])
}

#[test]
fn any_mid_file_imports_by_role() {
    // Channel 10: kick, snare, open hat, a six-tom high tom, and a note
    // on another channel (left out when the file has channel 10).
    let b = smf_bytes(&[
        (0.0, [0x99, 36, 110]),
        (0.25, [0x89, 36, 0]),
        (1.0, [0x99, 38, 90]),
        (1.25, [0x89, 38, 0]),
        (1.5, [0x99, 46, 70]),
        (1.75, [0x89, 46, 0]),
        (2.0, [0x99, 50, 80]),
        (2.25, [0x89, 50, 0]),
        (3.0, [0x90, 60, 80]),
        (3.25, [0x80, 60, 0]),
    ]);
    let im = import::read(&b).unwrap();
    let slots: Vec<Slot> = im.hits.iter().map(|h| h.slot).collect();
    assert_eq!(
        slots,
        vec![
            KICK,
            SNARE,
            Slot::new(Drum::Hihat, Art::Open, 0),
            Slot::new(Drum::Tom, Art::Hit, 0)
        ]
    );
    assert_eq!(im.hits[1].vel, 90);
    assert_eq!(im.beats, 4.0);
    // On a kit with its own keys.
    let kit = KitKeys::of(
        &[
            (10, KICK, "K".into()),
            (11, SNARE, "S".into()),
            (12, Slot::new(Drum::Hihat, Art::Open, 0), "HO".into()),
            (13, Slot::new(Drum::Tom, Art::Hit, 0), "T".into()),
        ],
        KitFrom::Pack,
    );
    let (n, dropped) = to_notes(&im.hits, &kit, PATTERN_TOMS);
    assert_eq!(dropped, 0);
    assert_eq!(
        n.iter().map(|n| n.2).collect::<Vec<_>>(),
        vec![10, 11, 12, 13]
    );
    // Demo MIDI in a pack's folders is offered.
    let d = tmp("mid");
    std::fs::create_dir_all(d.join("MIDI")).unwrap();
    std::fs::create_dir_all(d.join("Demos")).unwrap();
    std::fs::write(d.join("MIDI/groove one.mid"), &b).unwrap();
    std::fs::write(d.join("Demos/demo.MID"), &b).unwrap();
    std::fs::write(d.join("MIDI/readme.txt"), "x").unwrap();
    let proj = tmp("midproj");
    let found = import::offered(Some(&d), &proj, 50);
    assert!(found.iter().any(|p| p.ends_with("MIDI/groove one.mid")));
    assert!(found.iter().any(|p| p.ends_with("Demos/demo.MID")));
    assert!(!found.iter().any(|p| p.ends_with("readme.txt")));
    // A file with no drum notes says so.
    let none = smf_bytes(&[(0.0, [0x99, 5, 100]), (0.5, [0x89, 5, 0])]);
    assert!(import::read(&none).is_err());
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&proj);
}

#[test]
fn limb_check_marks_only_what_a_drummer_cannot_play() {
    let secs = |b: f64| b * 0.5; // 120 bpm
                                 // Three hands at once.
    let three = [
        hit(0.0, SNARE, 100),
        hit(0.0, HAT, 100),
        hit(0.0, Slot::new(Drum::Cymbal, Art::Crash, 0), 100),
    ];
    let f = limbs::check(&three, secs);
    assert_eq!(f.len(), 1);
    assert!(f[0].what.contains("3 hands"), "{f:?}");
    // An open hat while the foot closes it.
    let hat = [
        hit(1.0, Slot::new(Drum::Hihat, Art::Open, 0), 100),
        hit(1.0, Slot::new(Drum::Hihat, Art::Pedal, 0), 80),
    ];
    assert!(limbs::check(&hat, secs)[0].what.contains("open hi-hat"));
    // Snare at 128ths at 120 bpm (about 16 ms) is too fast for two hands.
    let fast: Vec<Hit> = (0..8).map(|i| hit(i as f64 / 32.0, SNARE, 90)).collect();
    assert!(limbs::check(&fast, secs)
        .iter()
        .any(|f| f.what.contains("two hands")));
    // Double kick on sixteenths and a blast beat are fine.
    let mut ok: Vec<Hit> = (0..16).map(|i| hit(i as f64 / 4.0, KICK, 100)).collect();
    ok.extend((0..8).map(|i| hit(i as f64 / 2.0, HAT, 90)));
    ok.extend((0..8).map(|i| hit(i as f64 / 2.0 + 0.25, SNARE, 90)));
    assert!(limbs::check(&ok, secs).is_empty());
    // A flam (two snare strokes, together) and a choke are two hands.
    let flam = [
        hit(0.0, SNARE, 60),
        hit(0.0, SNARE, 100),
        hit(0.0, KICK, 100),
    ];
    assert!(limbs::check(&flam, secs).is_empty());
}

#[test]
fn phrases_save_vary_and_fill() {
    let d = tmp("phr");
    let f = d.join("drum-phrases.json");
    let groove = starter("D-BEAT").unwrap().hits(4.0, 8.0);
    let ph = phrase::Phrase::of("MINE", &groove, 4.0).unwrap();
    assert_eq!(ph.beats, 4.0);
    assert_eq!(ph.hits[0].0, 0.0);
    phrase::save(&f, ph.clone()).unwrap();
    phrase::save(
        &f,
        phrase::Phrase {
            name: "TWO".into(),
            ..ph.clone()
        },
    )
    .unwrap();
    phrase::save(&f, ph.clone()).unwrap();
    let all = phrase::load(&f);
    assert_eq!(all.len(), 2);
    assert_eq!(phrase::free_name(&all), "PHRASE 1");
    // Put back at bar 5 (beat 16): the same hits, moved.
    let back = all[1].hits_at(16.0);
    assert_eq!(back.len(), groove.len());
    assert!((back[0].at - 16.0).abs() < 1e-9);
    // Vary.
    let busier = phrase::vary(&groove, 4.0, 4.0, phrase::Vary::Busier, 0.25);
    assert!(busier.len() > groove.len());
    let sparser = phrase::vary(&groove, 4.0, 4.0, phrase::Vary::Sparser, 0.25);
    assert!(sparser.len() < groove.len());
    assert!(sparser.iter().any(|h| h.slot.drum == Drum::Cymbal));
    let longer = phrase::vary(&groove, 4.0, 4.0, phrase::Vary::Longer, 0.25);
    assert_eq!(longer.len(), groove.len() * 2);
    assert!(longer.iter().all(|h| h.at < 12.0));
    let shorter = phrase::vary(&groove, 4.0, 4.0, phrase::Vary::Shorter, 0.25);
    assert!(shorter.iter().all(|h| h.at < 6.0));
    // A fill at the end of the bar, the crash and kick on the 1 after.
    let two_bars = starter("D-BEAT").unwrap().hits(0.0, 8.0);
    let fl = fills();
    let with = phrase::put_fill(&two_bars, &fl[0], 4.0, true);
    assert!(with
        .iter()
        .any(|h| h.slot.drum == Drum::Tom && h.at >= 2.0 && h.at < 4.0));
    assert!(!with
        .iter()
        .any(|h| h.slot.drum == Drum::Hihat && h.at >= 2.0 && h.at < 4.0));
    let one: Vec<&Hit> = with.iter().filter(|h| (h.at - 4.0).abs() < 1e-9).collect();
    assert!(one
        .iter()
        .any(|h| h.slot.drum == Drum::Cymbal && h.vel >= 120));
    assert!(one.iter().any(|h| h.slot.drum == Drum::Kick));
    assert!(!one.iter().any(|h| h.slot.drum == Drum::Hihat));
    // Which fill it is, and the next one swaps in.
    assert_eq!(phrase::which_fill(&with, 2.0, 4.0, &fl), Some(0));
    let swapped = phrase::put_fill(&with, &fl[1], 4.0, true);
    assert_eq!(phrase::which_fill(&swapped, 2.0, 4.0, &fl), Some(1));
    // Without the accent rule, no crash comes.
    let plain = phrase::put_fill(
        &starter("DOOM HALF TIME").unwrap().hits(0.0, 4.0),
        &fl[0],
        4.0,
        false,
    );
    assert!(!plain.iter().any(|h| h.at >= 4.0));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_crash_closes_an_open_hat_unless_turned_off() {
    let open = Slot::new(Drum::Hihat, Art::Open, 0);
    let crash = Slot::new(Drum::Cymbal, Art::Crash, 0);
    let mut h = vec![
        hit(0.0, open, 90),
        hit(1.0, crash, 120),
        hit(2.0, crash, 120),
    ];
    assert_eq!(rules::crash_closes_hat(&mut h), 1);
    let pedal: Vec<&Hit> = h.iter().filter(|x| x.slot.art == Art::Pedal).collect();
    assert_eq!(pedal.len(), 1);
    assert_eq!(pedal[0].at, 1.0);
    // Closed hat: nothing to close.
    let mut h2 = vec![hit(0.0, HAT, 90), hit(1.0, crash, 120)];
    assert_eq!(rules::crash_closes_hat(&mut h2), 0);
    // The rule bits stay apart.
    assert_ne!(RULE_CRASH_CLOSES_HAT, RULE_ACCENT_AFTER_FILL);
    let dv = DrumView {
        rules_off: RULE_CRASH_CLOSES_HAT,
        ..Default::default()
    };
    let s = serde_json::to_string(&dv).unwrap();
    let back: DrumView = serde_json::from_str(&s).unwrap();
    assert_eq!(back, dv);
    // An older project without the fields reads as all on.
    let old: DrumView = serde_json::from_str("{}").unwrap();
    assert_eq!(old.rules_off, 0);
    assert!(old.roles.is_empty());
}

#[test]
fn pad_hits_clean_up_keeps_dynamics() {
    let secs = |b: f64| b * 0.5;
    // A bounce 10 ms after a hit (0.02 beats at 120 bpm), one late hit.
    let mut n = vec![
        Note(0.0, 0.1, 38, 80, 0),
        Note(0.02, 0.1, 38, 110, 0),
        Note(1.1, 0.1, 38, 45, 0),
        Note(1.1, 0.1, 36, 100, 0),
    ];
    let r = pads::clean(&mut n, &[], 0.0, 0.25, 0.5, secs);
    assert_eq!(r.doubles, 1);
    assert_eq!(n.len(), 3);
    // The harder hit of the double stays; others keep their velocity.
    assert_eq!(n[0].3, 110);
    let ghost = n.iter().find(|x| x.3 == 45).unwrap();
    // Half way to the grid line at 1.0.
    assert!((ghost.0 - 1.05).abs() < 1e-9, "{}", ghost.0);
    // Two pads at once are no double.
    let mut m = vec![Note(0.0, 0.1, 38, 80, 0), Note(0.0, 0.1, 36, 80, 0)];
    assert_eq!(pads::clean(&mut m, &[], 0.0, 0.25, 0.0, secs).doubles, 0);
    assert_eq!(m.len(), 2);
}

#[test]
fn rows_order_by_limb_groups() {
    let mut slots: Vec<Slot> = GM.iter().map(|g| g.1).collect();
    slots.sort_by_key(|s| s.row_order());
    let groups: Vec<Group> = slots.iter().map(|s| s.group()).collect();
    let mut sorted = groups.clone();
    sorted.sort();
    assert_eq!(groups, sorted, "cymbals, then drums, then feet");
    assert_eq!(slots.last().map(|s| s.drum), Some(Drum::Kick));
    assert_eq!(Slot::new(Drum::Hihat, Art::Pedal, 0).group(), Group::Feet);
    assert_eq!(HAT.group(), Group::Cymbals);
    assert_eq!(Slot::new(Drum::Cymbal, Art::Crash, 1).label(), "CRASH 2");
    assert_eq!(Slot::new(Drum::Hihat, Art::Open, 0).label(), "HAT OPEN");
}

#[test]
fn names_say_the_drum_and_nirudrums_keeps_its_own_keys() {
    let g = guess;
    assert_eq!(
        g("23 Hi-hat Half Open"),
        Some((Drum::Hihat, Art::HalfOpen, None))
    );
    assert_eq!(
        g("21 Hi-hat Foot Splash"),
        Some((Drum::Hihat, Art::FootSplash, None))
    );
    assert_eq!(
        g("Crash 2 Choke"),
        Some((Drum::Cymbal, Art::Choke, Some(1)))
    );
    assert_eq!(g("Tom 3 Flam"), Some((Drum::Tom, Art::Flam, Some(2))));
    assert_eq!(
        g("Snare Side Stick"),
        Some((Drum::Snare, Art::SideStick, None))
    );
    assert_eq!(g("BD"), Some((Drum::Kick, Art::Hit, None)));
    assert_eq!(g("China"), Some((Drum::Cymbal, Art::China, None)));
    assert_eq!(g("Tambourine").map(|x| x.0), Some(Drum::Perc));
    assert_eq!(g("Drone"), None);
    // NIRUDRUMS without a pack: General MIDI, its own articulation keys.
    let mut p = Project::new("drummer");
    let id = add(&mut p, "KIT", Some("nirudrums"));
    let t = p.tracks.iter().find(|t| t.id == id).unwrap().clone();
    let k = kit_of(&p, &t, std::path::Path::new("/nonexistent"));
    assert_eq!(k.from, KitFrom::Plugin);
    assert_eq!(k.key(KICK), Some(36));
    assert_eq!(k.key(Slot::new(Drum::Hihat, Art::HalfOpen, 0)), Some(23));
    assert_eq!(k.key(Slot::new(Drum::Hihat, Art::FootSplash, 0)), Some(21));
    assert_eq!(k.key(Slot::new(Drum::Hihat, Art::TightClosed, 0)), Some(22));
    assert_eq!(k.key(Slot::new(Drum::Snare, Art::Flam, 0)), Some(25));
    assert_eq!(k.key(Slot::new(Drum::Cymbal, Art::Choke, 1)), Some(27));
    assert_eq!(k.key(Slot::new(Drum::Tom, Art::Flam, 0)), Some(32));
    assert_eq!(k.count(Drum::Tom), 4, "{:?}", k.rows);
    assert_eq!(k.slot(50), None, "a second key of tom 1");
    // The groove's four toms land on the kit's four.
    let h: Vec<Hit> = (0..4)
        .map(|i| hit(i as f64, Slot::new(Drum::Tom, Art::Hit, i), 100))
        .collect();
    let (n, _) = to_notes(&h, &k, PATTERN_TOMS);
    assert_eq!(
        n.iter().map(|n| n.2).collect::<Vec<_>>(),
        vec![48, 45, 43, 41]
    );
}

/// 1.16 drums2: a NIRUDRUMS 2.0 kit of several packs (`kitspec`) gives
/// its drums' keys by role, ahead of the pack slots.
#[test]
fn a_nirudrums_kit_spec_gives_the_keys_of_its_drums() {
    let mut p = Project::new("drummer");
    let id = add(&mut p, "KIT", Some("nirudrums"));
    let spec = "name = \"Mixed\"\n\n[[piece]]\npack = \"A\"\npiece = \"KICK_Stone\"\nrole = \"kick\"\nkeys = [\"=36\"]\n\n\
                [[piece]]\npack = \"B\"\npiece = \"SNARE_Iron\"\nrole = \"snare\"\nkeys = [\"=70\"]\n\n\
                [[piece]]\npack = \"B\"\npiece = \"HAT_Dark\"\nrole = \"hihat\"\nkeys = [\"Closed=42\", \"Open=46\", \"Pedal=44\"]\n";
    let tr = track_mut(&mut p, id);
    let s = tr.instrument.as_mut().unwrap();
    s.state = crate::drumkit::set_string(&s.state, "kitspec", spec);
    let t = p.track(id).unwrap().clone();
    let k = kit_of(&p, &t, std::path::Path::new("/nowhere"));
    assert_eq!(k.key(KICK), Some(36));
    assert_eq!(k.key(SNARE), Some(70));
    assert_eq!(k.key(HAT), Some(42));
    assert_eq!(k.key(Slot::new(Drum::Hihat, Art::Open, 0)), Some(46));
}

/// 1.16 drums2: LIMB CHECK is a setting of the drum track, saved with the
/// project: on for new tracks and for projects from before.
#[test]
fn limb_check_off_is_kept_per_track_in_the_project() {
    let dv = DrumView {
        limb_off: true,
        ..Default::default()
    };
    let s = serde_json::to_string(&dv).unwrap();
    assert!(s.contains("limb_off"), "{s}");
    let back: DrumView = serde_json::from_str(&s).unwrap();
    assert_eq!(back, dv);
    // On (the default) is not written, and a project from before reads on.
    let on = serde_json::to_string(&DrumView::default()).unwrap();
    assert!(!on.contains("limb_off"), "{on}");
    let old: DrumView = serde_json::from_str("{\"mode\":\"auto\"}").unwrap();
    assert!(!old.limb_off);
    // Through a whole project: one track off, the other on.
    let mut p = Project::new("limbs");
    let a = add(&mut p, "KIT A", Some("nirudrums"));
    let b = add(&mut p, "KIT B", Some("nirudrums"));
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Drum(dv.clone()),
        },
    );
    let text = serde_json::to_string(&p).unwrap();
    let back: Project = serde_json::from_str(&text).unwrap();
    assert!(back.track(a).unwrap().drum.limb_off);
    assert!(!back.track(b).unwrap().drum.limb_off);
}

/// A NIRUDRUMS track with a DRUMMER part on General MIDI keys (kick,
/// snare, closed hat, china), its roles kept.
fn written_part() -> (Project, u32, u32) {
    let mut p = Project::new("autofit");
    let id = add(&mut p, "KIT", Some("nirudrums"));
    let notes = vec![
        Note(0.0, 0.25, 36, 110, 0),
        Note(1.0, 0.25, 38, 100, 0),
        Note(2.0, 0.25, 36, 110, 0),
        Note(3.0, 0.25, 38, 100, 0),
        Note(0.0, 0.25, 42, 80, 0),
        Note(0.5, 0.25, 42, 60, 0),
        Note(3.5, 0.25, 52, 120, 0),
    ];
    let t = track_mut(&mut p, id);
    t.drum.roles = KitKeys::gm().roles();
    t.clips.push(Arc::new(crate::model::Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 9001,
        start: 0.0,
        name: "beat".into(),
        mute: false,
        take: 0,
        data: crate::model::ClipData::Midi {
            looped: None,
            len: 4.0,
            takes: vec![crate::model::MidiTake {
                notes,
                cc: Vec::new(),
            }],
        },
    }));
    let slot = t.instrument.as_ref().unwrap().id;
    (p, id, slot)
}

fn part_notes(p: &Project, id: u32) -> Vec<Note> {
    p.track(id).unwrap().clips[0].midi().unwrap().notes.clone()
}

/// The state of the NIRUDRUMS slot with a NIRUDRUMS 2.0 kit spec.
fn with_spec(p: &Project, id: u32, spec: &str) -> String {
    let s = p.track(id).unwrap().instrument.as_ref().unwrap();
    crate::drumkit::set_string(&s.state, "kitspec", spec)
}

const SPEC_MOVED: &str = "name = \"Moved\"\n\n[[piece]]\npack = \"A\"\npiece = \"KICK_Stone\"\nrole = \"kick\"\nkeys = [\"=36\"]\n\n\
    [[piece]]\npack = \"B\"\npiece = \"SNARE_Iron\"\nrole = \"snare\"\nkeys = [\"=70\"]\n\n\
    [[piece]]\npack = \"B\"\npiece = \"HAT_Dark\"\nrole = \"hihat\"\nkeys = [\"Closed=42\", \"Open=46\", \"Pedal=44\"]\n";

const SPEC_SAME: &str = "name = \"Same\"\n\n[[piece]]\npack = \"A\"\npiece = \"KICK_Stone\"\nrole = \"kick\"\nkeys = [\"=36\"]\n\n\
    [[piece]]\npack = \"B\"\npiece = \"SNARE_Iron\"\nrole = \"snare\"\nkeys = [\"=38\"]\n\n\
    [[piece]]\npack = \"B\"\npiece = \"HAT_Dark\"\nrole = \"hihat\"\nkeys = [\"Closed=42\", \"Open=46\", \"Pedal=44\"]\n\n\
    [[piece]]\npack = \"B\"\npiece = \"CHINA_Rust\"\nrole = \"cymbals\"\nkeys = [\"China=52\"]\n";

const NOWHERE: &str = "/nonexistent";

/// 1.16 drums2: a new NIRUDRUMS kit moves the DRUMMER part to the same
/// roles on the new kit, in one undo step with the kit change; the
/// roles it lacks keep their notes and are named.
#[test]
fn a_kit_change_fits_the_part_in_one_undo_step() {
    let (mut p, id, slot) = written_part();
    let before = part_notes(&p, id);
    let state0 = p
        .track(id)
        .unwrap()
        .instrument
        .as_ref()
        .unwrap()
        .state
        .clone();
    let change = Op::SetSlotState {
        id: slot,
        state: with_spec(&p, id, SPEC_MOVED),
    };
    let fit = autofit::hook(&p, &change, std::path::Path::new(NOWHERE))
        .expect("the part follows the kit");
    assert_eq!(fit.moved, 2, "the two snares: {fit:?}");
    let text = fit.text();
    assert!(
        text.starts_with("Moved 2 hits to the new kit (Ctrl+Z undoes)"),
        "{text}"
    );
    assert!(
        text.contains("no china in this kit: 1 hit kept on key 52"),
        "{text}"
    );
    let mut h = crate::ops::History::default();
    h.apply(&mut p, &fit.op).unwrap();
    let after = part_notes(&p, id);
    assert_eq!(after.len(), before.len());
    let count = |ns: &[Note], k: u8| ns.iter().filter(|n| n.2 == k).count();
    assert_eq!(count(&after, 70), 2, "snares on the new snare key");
    assert_eq!(count(&after, 38), 0);
    assert_eq!(count(&after, 36), 2, "kicks stay");
    assert_eq!(count(&after, 42), 2, "hats stay");
    assert_eq!(count(&after, 52), 1, "the china keeps its note");
    // Timing and velocity never change.
    let tv = |ns: &[Note]| {
        let mut v: Vec<(u64, u64, u8)> = ns
            .iter()
            .map(|n| (n.0.to_bits(), n.1.to_bits(), n.3))
            .collect();
        v.sort();
        v
    };
    assert_eq!(tv(&before), tv(&after));
    assert_eq!(
        p.track(id).unwrap().drum.roles.get(&70).map(|s| s.as_str()),
        Some("snare.0.hit")
    );
    // One undo step brings back both the kit and the part.
    assert!(h.undo(&mut p).is_some());
    assert_eq!(tv(&part_notes(&p, id)), tv(&before));
    let keys = |ns: &[Note]| {
        let mut v: Vec<(u64, u8)> = ns.iter().map(|n| (n.0.to_bits(), n.2)).collect();
        v.sort();
        v
    };
    assert_eq!(keys(&part_notes(&p, id)), keys(&before));
    assert_eq!(
        p.track(id).unwrap().instrument.as_ref().unwrap().state,
        state0
    );
    assert!(!h.can_undo(), "one step only");
}

/// The same keys for the roles the part uses: nothing is touched.
#[test]
fn a_kit_change_with_the_same_keys_touches_nothing() {
    let (p, id, slot) = written_part();
    let change = Op::SetSlotState {
        id: slot,
        state: with_spec(&p, id, SPEC_SAME),
    };
    assert!(autofit::hook(&p, &change, std::path::Path::new(NOWHERE)).is_none());
    // A part DRUMMER never wrote (no roles) is left alone too.
    let (mut p, id, slot) = written_part();
    track_mut(&mut p, id).drum.roles.clear();
    let change = Op::SetSlotState {
        id: slot,
        state: with_spec(&p, id, SPEC_MOVED),
    };
    assert!(autofit::hook(&p, &change, std::path::Path::new(NOWHERE)).is_none());
    // Other ops are no kit changes.
    let mute = Op::SetTrack {
        id,
        field: TrackField::Mute(true),
    };
    assert!(autofit::hook(&p, &mute, std::path::Path::new(NOWHERE)).is_none());
}

/// 1.17 drums: FIT TO KIT is not automatic. A kit change that leaves
/// notes silent gives a notice with their number; the click on it fits
/// the whole part as one undo step of its own.
#[test]
fn a_kit_change_asks_before_fitting_and_the_fit_is_one_step() {
    let (mut p, id, slot) = written_part();
    let before = part_notes(&p, id);
    let change = Op::SetSlotState {
        id: slot,
        state: with_spec(&p, id, SPEC_MOVED),
    };
    let dir = std::path::Path::new(NOWHERE);
    let n = autofit::notice(&p, &change, dir).expect("the snares and the china go silent");
    assert_eq!(n.track, id);
    assert_eq!(n.silent, 3, "{n:?}");
    assert!(n
        .text()
        .starts_with("3 notes have no sound in this kit: FIT TO KIT?"));
    let mut h = crate::ops::History::default();
    h.apply(&mut p, &change).unwrap();
    // Nothing moved with the kit change.
    assert_eq!(part_notes(&p, id), before);
    let fit = autofit::fit_track(&p, id, &n.from, dir).expect("the snares move");
    assert_eq!(fit.moved, 2);
    h.apply(&mut p, &fit.op).unwrap();
    let after = part_notes(&p, id);
    assert_eq!(after.iter().filter(|x| x.2 == 70).count(), 2);
    // One undo: the notes back, the new kit stays.
    h.undo(&mut p).unwrap();
    assert_eq!(part_notes(&p, id), before);
    assert!(h.can_undo(), "the kit change is its own step");
    // The same keys: no notice.
    let (p, id, slot) = written_part();
    let same = Op::SetSlotState {
        id: slot,
        state: with_spec(&p, id, SPEC_SAME),
    };
    assert!(autofit::notice(&p, &same, dir).is_none());
}

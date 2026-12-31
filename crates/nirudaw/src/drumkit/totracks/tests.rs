//! KIT TO TRACKS: the plan from an SFZ kit, a layered pack folder and a
//! kit map, one undo step in both ways, MIDI from the kit track, FEEL
//! roles, and tracks that render as the kit did (within -60 dB). Every
//! kit here is generated (decaying tones named like a layered pack).
use super::*;
use crate::drumkit::made_kit_state;
use crate::feel::Role;
use crate::model::{Clip, ClipData, MidiTake, Note, Project, TrackKind};
use crate::ops::{History, Op, TrackField};

pub(crate) fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "nirudaw-k2t-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A one-shot: a decaying tone at `hz`, mono, 48 kHz.
fn write_hit(path: &Path, hz: f32, secs: f32, amp: f32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let rate = 48_000.0;
    let n = (secs * rate) as usize;
    let s: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            amp * (std::f32::consts::TAU * hz * t).sin() * (-t / (secs * 0.4)).exp()
        })
        .collect();
    crate::engine::media::write_wav_f32(path, 48_000, &[&s]).unwrap();
}

/// A small layered pack with its own SFZ kit (`KIT.sfz`) and CSV map:
/// a kick, a snare on a key that is not GM's (70, uneven layers), three
/// hi-hat articulations in one choke group, a ride (bow, bell), a crash.
/// Every file its own pitch, so a wrong layer or take shows.
pub(crate) fn kit_pack(root: &Path) -> PathBuf {
    let dir = root.join("NIRU-DS-TESTKIT");
    let mut hz = 90.0f32;
    let mut sfz = String::from("<group> loop_mode=one_shot amp_veltrack=22\n");
    let pieces: [(&str, u8, u32, u32, f32, &str); 8] = [
        ("KICK/KICK_Stone", 36, 3, 2, 0.4, ""),
        ("SNARE/RAW/SNARE_Iron_RAW", 70, 4, 2, 0.35, ""),
        (
            "HAT/HAT_Closed",
            42,
            3,
            3,
            0.15,
            " group=1 off_by=1 off_mode=fast",
        ),
        (
            "HAT/HAT_Open",
            46,
            3,
            2,
            1.2,
            " group=1 off_by=1 off_mode=fast",
        ),
        (
            "HAT/HAT_Pedal",
            44,
            2,
            1,
            0.12,
            " group=1 off_by=1 off_mode=fast",
        ),
        ("RIDE/RIDE_Bow", 51, 2, 2, 0.8, ""),
        ("RIDE/RIDE_Bell", 53, 2, 1, 0.8, ""),
        ("CYM/CYM_Dark16", 49, 2, 2, 1.0, ""),
    ];
    for (rel, key, layers, takes, secs, extra) in pieces {
        let (folder, stem) = rel.rsplit_once('/').unwrap();
        for v in 1..=layers {
            let (lo, hi) = if key == 70 {
                [(1, 30), (31, 70), (71, 100), (101, 127)][v as usize - 1]
            } else {
                ((v - 1) * 127 / layers + 1, v * 127 / layers)
            };
            for rr in 1..=takes {
                let name = format!("{stem}_v{v}_rr{rr}.wav");
                write_hit(
                    &dir.join(folder).join(&name),
                    hz,
                    secs,
                    0.08 + 0.02 * v as f32,
                );
                hz *= 1.07;
                sfz.push_str(&format!(
                    "<region> key={key} lovel={lo} hivel={hi} seq_length={takes} seq_position={rr}{extra} sample={folder}/{name}\n"
                ));
            }
        }
    }
    std::fs::write(dir.join("KIT.sfz"), sfz).unwrap();
    std::fs::write(
        dir.join("KIT.csv"),
        "MIDI,Instrument,Version,Layers,RR\n36,Stone,,3,2\n70,Iron,RAW,4,2\n42,Closed,,3,3\n\
         46,Open,,3,2\n44,Pedal,,2,1\n51,Bow,,2,2\n53,Bell,,2,1\n49,Dark16,,2,2\n",
    )
    .unwrap();
    dir
}

fn midi(start: f64, len: f64, notes: Vec<Note>) -> Clip {
    Clip {
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len,
            takes: vec![MidiTake {
                notes,
                cc: Vec::new(),
            }],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    }
}

/// A groove over 8 beats: kicks and snares at several velocities (ghosts
/// too), eighth hats, an open hat closed by the next closed one, the
/// pedal, the ride and its bell, crashes.
fn groove() -> Vec<Note> {
    let mut n = Vec::new();
    for (b, v) in [
        (0.0, 120),
        (1.5, 70),
        (2.0, 127),
        (4.0, 100),
        (5.5, 30),
        (6.0, 90),
    ] {
        n.push(Note(b, 0.25, 36, v, 0));
    }
    for (b, v) in [
        (1.0, 115),
        (2.75, 28),
        (3.0, 105),
        (3.25, 45),
        (5.0, 110),
        (7.0, 80),
    ] {
        n.push(Note(b, 0.25, 70, v, 0));
    }
    for i in 0..8 {
        let b = i as f64 * 0.5;
        if (b - 2.5).abs() < 1e-9 {
            n.push(Note(b, 0.25, 46, 100, 0));
        } else {
            n.push(Note(b, 0.25, 42, if i % 2 == 0 { 96 } else { 52 }, 0));
        }
    }
    n.push(Note(4.25, 0.25, 44, 70, 0));
    for (b, k, v) in [
        (4.0, 51, 90),
        (4.5, 51, 60),
        (5.0, 51, 100),
        (6.0, 53, 120),
        (6.5, 51, 40),
    ] {
        n.push(Note(b, 0.25, k, v, 0));
    }
    n.push(Note(0.0, 0.25, 49, 127, 0));
    n.push(Note(7.0, 0.25, 49, 64, 0));
    n.sort_by(|a, b| a.0.total_cmp(&b.0));
    n
}

/// A project with a NIRUDRUMS track playing `kit` (nothing added: no
/// humanizing, variation, room or look-ahead; Mapping: Kit), its snare
/// 6 dB down, the hi-hat channel 3 dB down and the cymbals panned.
fn drums_project(kit: &Path) -> (Project, u32) {
    use nirudrums::params as dp;
    let mut p = Project::new("k2t");
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "DRUMS".into(),
            plugin: Some("nirudrums".into()),
            index: None,
        },
    )
    .unwrap();
    let t = p.tracks.iter().find(|t| t.name == "DRUMS").unwrap().clone();
    let e = crate::plugins::find("nirudrums").unwrap();
    let state = e.with_values(&made_kit_state(kit).unwrap(), |v| {
        let mut v = v.to_vec();
        v[dp::piece_param(nirudrums::kit::P_SNARE, dp::P_LEVEL)] = -6.0;
        v[dp::bus_param(nirudrums::kit::B_HIHAT, dp::B_LEVEL)] = -3.0;
        v[dp::bus_param(nirudrums::kit::B_CYMBALS, dp::B_PAN)] = 40.0;
        v
    });
    crate::ops::apply(
        &mut p,
        &Op::SetSlotState {
            id: t.instrument.as_ref().unwrap().id,
            state,
        },
    )
    .unwrap();
    crate::ops::apply(
        &mut p,
        &Op::AddClip {
            track: t.id,
            clip: midi(0.0, 8.0, groove()),
        },
    )
    .unwrap();
    (p, t.id)
}

#[test]
fn an_sfz_kit_becomes_pieces_with_their_keys_levels_and_roles() {
    let d = tmp("plan");
    let kit = kit_pack(&d).join("KIT.sfz");
    let (p, id) = drums_project(&kit);
    let t = p.track(id).unwrap();
    assert_eq!(used_keys(t), [36, 42, 44, 46, 49, 51, 53, 70]);
    let plan = plan(t, &d, None).unwrap();
    assert_eq!(plan.kit, "KIT");
    let got: Vec<(&str, &str, Option<Role>)> = plan
        .pieces
        .iter()
        .map(|x| (x.label.as_str(), x.piece.as_str(), x.role))
        .collect();
    assert_eq!(
        got,
        [
            ("KICK STONE", "sfz:KIT.sfz:36", Some(Role::Kick)),
            ("HAT", "sfz:KIT.sfz:42,44,46", Some(Role::Hihat)),
            ("CYM DARK16", "sfz:KIT.sfz:49", Some(Role::Cymbal)),
            ("RIDE", "sfz:KIT.sfz:51,53", Some(Role::Ride)),
            ("SNARE IRON RAW", "sfz:KIT.sfz:70", Some(Role::Snare)),
        ]
    );
    let by = |l: &str| plan.pieces.iter().find(|x| x.label == l).unwrap();
    // Velocity: amp_veltrack 22 at Dynamics 60 %.
    assert!((by("HAT").velocity - 22.0).abs() < 1e-3);
    assert!(
        by("HAT").cycle && !by("HAT").cc4,
        "the kit's own map: keys, not the pedal"
    );
    // Mono samples sit in the middle (-3 dB each side), the snare 6 dB
    // down, the hat channel 3 dB, the cymbals panned right.
    assert!((by("KICK STONE").volume_db + 3.0103).abs() < 0.01);
    assert!((by("SNARE IRON RAW").volume_db + 9.0103).abs() < 0.01);
    assert!((by("HAT").volume_db + 6.0103).abs() < 0.01);
    let cym = by("CYM DARK16");
    assert!(cym.pan > 0.3, "{}", cym.pan);
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    // The rows of the MIDI track named after the files.
    let names = row_names(by("HAT"));
    assert_eq!(
        names,
        [
            (42, "HAT CLOSED".to_string()),
            (44, "HAT PEDAL".into()),
            (46, "HAT OPEN".into())
        ]
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn one_midi_track_is_one_undo_step_and_the_pieces_play_its_notes() {
    let d = tmp("one");
    let kit = kit_pack(&d).join("KIT.sfz");
    let (mut p, id) = drums_project(&kit);
    let plan = plan(p.track(id).unwrap(), &d, None).unwrap();
    let op = ops(&p, id, &plan, false).unwrap();
    let before = p.clone();
    let mut h = History::default();
    h.apply(&mut p, &op).unwrap();
    let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        &names[..7],
        [
            "KIT",
            "DRUMS MIDI",
            "KICK STONE",
            "HAT",
            "CYM DARK16",
            "RIDE",
            "SNARE IRON RAW"
        ]
    );
    let folder = p.tracks[0].id;
    let src = p.track(id).unwrap();
    assert!(src.instrument.as_ref().unwrap().bypass);
    assert_eq!(src.x.parent, Some(folder));
    assert_eq!(src.clips.len(), 1, "the clips stay on the MIDI track");
    assert_eq!(
        src.drum.names.get(&70).map(String::as_str),
        Some("SNARE IRON RAW")
    );
    for t in &p.tracks[2..7] {
        assert_eq!(t.x.midi_from, Some(id), "{}", t.name);
        assert_eq!(t.x.parent, Some(folder));
        assert!(t.clips.is_empty());
        let st = &t.instrument.as_ref().unwrap().state;
        assert_eq!(t.instrument.as_ref().unwrap().plugin, "nirusample");
        assert!(string_slot(st, "piece")
            .unwrap()
            .starts_with("sfz:KIT.sfz:"));
    }
    // FEEL reads the piece tracks' roles from their pieces.
    let hat = p.tracks.iter().find(|t| t.name == "HAT").unwrap();
    assert_eq!(crate::feel::suggest_role(hat), Some(Role::Hihat));
    let sn = p
        .tracks
        .iter()
        .find(|t| t.name == "SNARE IRON RAW")
        .unwrap();
    assert_eq!(crate::feel::suggest_role(sn), Some(Role::Snare));
    // Deleting the MIDI track leaves the pieces with their own MIDI only.
    let mut q = p.clone();
    crate::ops::apply(&mut q, &Op::RemoveTrack { id }).unwrap();
    assert!(q.tracks.iter().all(|t| t.x.midi_from.is_none()));
    // A track cannot play its own MIDI, nor a track that plays another's.
    let k = p.tracks[2].id;
    let h2 = p.tracks[3].id;
    assert!(crate::ops::apply(
        &mut q.clone(),
        &Op::SetTrack {
            id: k,
            field: TrackField::MidiFrom(Some(k))
        }
    )
    .is_err());
    assert!(crate::ops::apply(
        &mut p.clone(),
        &Op::SetTrack {
            id: k,
            field: TrackField::MidiFrom(Some(h2))
        }
    )
    .is_err());
    h.undo(&mut p).unwrap();
    assert_eq!(p, before);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn split_clips_gives_every_piece_its_notes_and_its_feel_role() {
    let d = tmp("split");
    let kit = kit_pack(&d).join("KIT.sfz");
    let (mut p, id) = drums_project(&kit);
    crate::ops::apply(
        &mut p,
        &Op::SetTrack {
            id,
            field: TrackField::Feel(Some(crate::feel::TrackFeel {
                role: Role::Kit,
                amount: 0.8,
                on: true,
            })),
        },
    )
    .unwrap();
    let plan = plan(p.track(id).unwrap(), &d, None).unwrap();
    let op = ops(&p, id, &plan, true).unwrap();
    let before = p.clone();
    let mut h = History::default();
    h.apply(&mut p, &op).unwrap();
    let src = p.track(id).unwrap();
    assert!(src.mute && src.x.feel.is_none());
    assert!(!src.instrument.as_ref().unwrap().bypass);
    let hat = p.tracks.iter().find(|t| t.name == "HAT").unwrap();
    assert_eq!(hat.clips.len(), 1);
    let keys: Vec<u8> = hat.clips[0]
        .midi()
        .unwrap()
        .notes
        .iter()
        .map(|n| n.2)
        .collect();
    assert_eq!(keys.len(), 9);
    assert!(keys.iter().all(|k| [42, 44, 46].contains(k)));
    assert_eq!(
        hat.x.feel.map(|f| (f.role, f.amount)),
        Some((Role::Hihat, 0.8))
    );
    let sn = p
        .tracks
        .iter()
        .find(|t| t.name == "SNARE IRON RAW")
        .unwrap();
    assert_eq!(sn.x.feel.map(|f| f.role), Some(Role::Snare));
    assert!(sn.x.midi_from.is_none());
    let all: usize = p
        .tracks
        .iter()
        .filter(|t| t.id != id)
        .flat_map(|t| t.clips.iter())
        .map(|c| c.midi().unwrap().notes.len())
        .sum();
    assert_eq!(all, groove().len(), "every note once");
    h.undo(&mut p).unwrap();
    assert_eq!(p, before);
    let _ = std::fs::remove_dir_all(d);
}

fn err_db(a: &(Vec<f32>, Vec<f32>), b: &(Vec<f32>, Vec<f32>)) -> (f64, f64) {
    let (mut err, mut all) = (0.0f64, 0.0f64);
    for (x, y) in [(&a.0, &b.0), (&a.1, &b.1)] {
        for i in 0..x.len().min(y.len()) {
            err += ((x[i] - y[i]) as f64).powi(2);
            all += (y[i] as f64).powi(2);
        }
    }
    (10.0 * (err / all.max(1e-30)).log10(), all)
}

/// The tracks render as NIRUDRUMS rendered the kit: layers, round robins
/// in turn, the hi-hat choke, levels and pans, within -60 dB, in both
/// ways.
#[test]
fn the_piece_tracks_render_as_the_kit_did() {
    let d = tmp("render");
    let kit = kit_pack(&d).join("KIT.sfz");
    let (p, id) = drums_project(&kit);
    let n = 5 * 48_000;
    let render = |q: &Project| crate::engine::host::render(q, &d, 48_000.0, 0, n, 512);
    let want = render(&p);
    let plan = plan(p.track(id).unwrap(), &d, None).unwrap();
    // Each piece alone first (a message that says which one is off).
    for pc in &plan.pieces {
        let mut a = p.clone();
        let mut c = (*a.track(id).unwrap().clips[0]).clone();
        if let ClipData::Midi { takes, .. } = &mut c.data {
            takes[0].notes.retain(|n| pc.keys.contains(&n.2));
        }
        crate::ops::apply(&mut a, &Op::SetClip { clip: c }).unwrap();
        let want1 = render(&a);
        let mut q = a.clone();
        let one = Plan {
            kit: plan.kit.clone(),
            pieces: vec![pc.clone()],
            notes: Vec::new(),
        };
        crate::ops::apply(&mut q, &ops(&a, id, &one, false).unwrap()).unwrap();
        let (db, _) = err_db(&render(&q), &want1);
        eprintln!("{}: {db:.1} dB", pc.label);
        assert!(db < -60.0, "{}: {db} dB", pc.label);
    }
    for split in [false, true] {
        let mut q = p.clone();
        crate::ops::apply(&mut q, &ops(&p, id, &plan, split).unwrap()).unwrap();
        let got = render(&q);
        let (db, all) = err_db(&got, &want);
        eprintln!("split {split}: {db:.1} dB");
        assert!(all > 1.0, "the kit is heard: {all}");
        assert!(db < -60.0, "split {split}: {db} dB");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_pack_folder_kit_and_a_kit_map_give_the_pack_pieces() {
    let d = tmp("pack");
    let dir = kit_pack(&d);
    // A NIRUDRUMS track playing the pack folder (its GM map).
    let (mut p, id) = drums_project(&dir.join("KIT.sfz"));
    let t = p.track(id).unwrap().clone();
    let slot = t.instrument.as_ref().unwrap().id;
    let st = set_string(
        &t.instrument.as_ref().unwrap().state,
        "kit",
        &dir.to_string_lossy(),
    );
    let e = crate::plugins::find("nirudrums").unwrap();
    let st = e.with_values(&st, |v| {
        let mut v = v.to_vec();
        v[nirudrums::params::MAPPING] = 0.0;
        v
    });
    crate::ops::apply(
        &mut p,
        &Op::SetSlotState {
            id: slot,
            state: st,
        },
    )
    .unwrap();
    // GM keys: 38 for the snare there.
    let mut c = (*p.track(id).unwrap().clips[0]).clone();
    if let ClipData::Midi { takes, .. } = &mut c.data {
        for n in takes[0].notes.iter_mut().filter(|n| n.2 == 70) {
            n.2 = 38;
        }
    }
    crate::ops::apply(&mut p, &Op::SetClip { clip: c }).unwrap();
    let pl = plan(p.track(id).unwrap(), &d, None).unwrap();
    let got: Vec<(&str, &str)> = pl
        .pieces
        .iter()
        .map(|x| (x.piece.as_str(), x.map.as_str()))
        .collect();
    for want in [
        ("KICK_Stone", "=36"),
        ("SNARE_Iron_RAW", "=38"),
        ("HAT", "Closed=42,Pedal=44,Open=46"),
        ("RIDE", "Bow=51,Bell=53"),
    ] {
        assert!(got.contains(&want), "{want:?} in {got:?}");
    }
    // A kit map of the pack: its keys (the CSV says 70 for the snare).
    let (p2, id2) = drums_project(&dir.join("KIT.sfz"));
    let pl = plan(p2.track(id2).unwrap(), &d, Some(&dir.join("KIT.csv"))).unwrap();
    let sn = pl
        .pieces
        .iter()
        .find(|x| x.piece == "SNARE_Iron_RAW")
        .unwrap();
    assert_eq!((sn.map.as_str(), sn.keys.clone()), ("=70", vec![70]));
    assert_eq!(sn.role, Some(Role::Snare));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn kit_notes_take_their_role_from_the_rows_and_ghosts_stay_soft() {
    use crate::feel::*;
    let mut p = Project::new("ghost");
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "KIT MIDI".into(),
            plugin: Some("nirudrums".into()),
            index: None,
        },
    )
    .unwrap();
    let id = p.tracks.iter().find(|t| t.name == "KIT MIDI").unwrap().id;
    // A layered kit's own keys: snares on 70, a half closed hat on 55
    // (GM: a splash), a tom on 58.
    let mut t = p.track(id).unwrap().drum.clone();
    t.names.insert(70, "SNARE IRON RAW".into());
    t.names.insert(55, "HAT HALFCLOSED".into());
    t.names.insert(58, "TOM SUBFLOOR".into());
    t.names.insert(36, "KICK STONE".into());
    crate::ops::apply(
        &mut p,
        &Op::SetTrack {
            id,
            field: TrackField::Drum(t),
        },
    )
    .unwrap();
    let tr = p.track(id).unwrap();
    assert_eq!(kit_key_role(tr, 70), Role::Snare);
    assert_eq!(kit_key_role(tr, 55), Role::Hihat);
    assert_eq!(kit_key_role(tr, 58), Role::Toms);
    assert_eq!(kit_key_role(tr, 49), Role::Cymbal, "no name: GM");
    // Ghosts (under 50) stay in the two soft layers of a five-layer
    // piece (1-30, 31-55), backbeats in the loud ones, at full FEEL.
    let mut notes = Vec::new();
    for bar in 0..8 {
        let b = bar as f64 * 4.0;
        for (o, v) in [(1.0, 112u8), (3.0, 110), (1.75, 34), (2.5, 42), (3.75, 26)] {
            notes.push(Note(b + o, 0.2, 70, v, 0));
        }
    }
    notes.sort_by(|a, b| a.0.total_cmp(&b.0));
    crate::ops::apply(
        &mut p,
        &Op::AddClip {
            track: id,
            clip: midi(0.0, 32.0, notes.clone()),
        },
    )
    .unwrap();
    crate::ops::apply(
        &mut p,
        &Op::SetTrack {
            id,
            field: TrackField::Feel(Some(TrackFeel::new(Role::Kit))),
        },
    )
    .unwrap();
    for style in [Style::Doom, Style::BlackRaw, Style::FuneralDoom] {
        let mut f = Feel::default().with_style(style);
        f.on = true;
        crate::ops::apply(&mut p, &Op::SetFeel { feel: Some(f) }).unwrap();
        let out = project_map(&p).unwrap();
        let cid = p.track(id).unwrap().clips[0].id;
        let mut felt = out.clips[&cid].notes.clone();
        felt.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(felt.len(), notes.len());
        let mut low = 127;
        for (a, b) in notes.iter().zip(felt.iter()) {
            if a.3 < 50 {
                assert!(b.3 <= 49 && b.3 >= 1, "{style:?}: ghost {} -> {}", a.3, b.3);
            } else {
                low = low.min(b.3);
            }
        }
        eprintln!("{style:?}: softest backbeat {low}");
        assert!(low >= 81, "{style:?}: a backbeat at {low}");
    }
}

/// 1.16 drums2: BAKE of the whole KIT TO TRACKS folder (ONE MIDI TRACK)
/// gives the same mix as audio; the MIDI track itself is not baked, and
/// UNBAKE brings the piece tracks back.
#[test]
fn baking_the_piece_tracks_folder_keeps_the_mix() {
    use crate::drumkit::bake;
    let d = tmp("bake");
    let kit = kit_pack(&d).join("KIT.sfz");
    let (mut p, id) = drums_project(&kit);
    let n = 5 * 48_000;
    let render = |q: &Project| crate::engine::host::render(q, &d, 48_000.0, 0, n, 512);
    let want = render(&p);
    let plan = plan(p.track(id).unwrap(), &d, None).unwrap();
    let op = ops(&p, id, &plan, false).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    let folder = p.track(id).unwrap().x.parent.unwrap();
    let ids = bake::targets(&p, folder);
    assert_eq!(
        ids.len(),
        plan.pieces.len(),
        "the pieces, not the MIDI track"
    );
    assert!(!ids.contains(&id));
    let rs: Vec<bake::Render> = ids
        .iter()
        .map(|t| {
            let (file, frames, start) =
                crate::export::render_bake(&p, &d, *t, true, &mut |_| {}).unwrap();
            bake::Render {
                track: *t,
                file,
                frames,
                start,
            }
        })
        .collect();
    let mut q = p.clone();
    crate::ops::apply(&mut q, &bake::ops(&p, &rs, true).unwrap()).unwrap();
    let (db, all) = err_db(&render(&q), &want);
    eprintln!("baked: {db:.1} dB");
    assert!(all > 1.0);
    assert!(db < -50.0, "baked: {db} dB");
    // The piece tracks are muted and hidden, kept; UNBAKE brings them back.
    assert!(ids.iter().all(|t| q.track(*t).unwrap().mute));
    let op = bake::unbake_ops(&q, &bake::unbake_targets(&q, folder)).unwrap();
    crate::ops::apply(&mut q, &op).unwrap();
    assert!(ids.iter().all(|t| !q.track(*t).unwrap().mute));
    assert_eq!(q.tracks.len(), p.tracks.len());
    let (db, _) = err_db(&render(&q), &want);
    assert!(db < -60.0, "unbaked: {db} dB");
    let _ = std::fs::remove_dir_all(d);
}

/// 1.16 drums2: a NIRUDRUMS 2.0 kit of two packs (text slot `kitspec`)
/// gives piece tracks from both, with the kit's levels and pans; a drum
/// of a pack that is not here is named, the rest are made.
#[test]
fn a_mixed_pack_kit_spec_gives_pieces_from_each_pack() {
    let d = tmp("spec");
    let a = kit_pack(&d.join("a"));
    let b = kit_pack(&d.join("b"));
    let (mut p, id) = drums_project(&a.join("KIT.sfz"));
    let pa = drumpack::read(&a).unwrap();
    let pb = drumpack::read(&b).unwrap();
    let kick = pa.pieces.iter().find(|x| x.id.starts_with("KICK")).unwrap();
    let snare = pb
        .pieces
        .iter()
        .find(|x| x.id.starts_with("SNARE"))
        .unwrap();
    let spec = format!(
        "name = \"Mixed\"\n\n[[piece]]\npack = \"a/NIRU-DS-TESTKIT\"\npiece = \"{}\"\nrole = \"kick\"\nkeys = [\"=36\"]\nlevel = -3.000\npan = -0.500\n\n\
         [[piece]]\npack = \"b/NIRU-DS-TESTKIT\"\npiece = \"{}\"\nrole = \"snare\"\nkeys = [\"=38+70\"]\n\n\
         [[piece]]\npack = \"gone/NIRU-DS-NOWHERE\"\npiece = \"CYM_Lost\"\nrole = \"cymbals\"\nkeys = [\"=49\"]\n",
        kick.id, snare.id
    );
    let slot = p.track(id).unwrap().instrument.clone().unwrap();
    let state = crate::drumkit::set_string(&slot.state, "kitspec", &spec);
    crate::ops::apply(&mut p, &Op::SetSlotState { id: slot.id, state }).unwrap();
    let t = p.track(id).unwrap();
    assert!(can(t, &d));
    let pl = plan(t, &d, None).unwrap();
    assert_eq!(pl.kit, "MIXED");
    let k = pl.pieces.iter().find(|x| x.piece == kick.id).unwrap();
    assert!(k.dir.ends_with("a/NIRU-DS-TESTKIT"), "{:?}", k.dir);
    assert_eq!(k.keys, [36]);
    let s = pl.pieces.iter().find(|x| x.piece == snare.id).unwrap();
    assert!(s.dir.ends_with("b/NIRU-DS-TESTKIT"), "{:?}", s.dir);
    assert!(s.keys.contains(&70));
    assert_eq!(pl.pieces.len(), 2);
    // The kit's level shows on the kick track against the snare's.
    assert!(
        (k.volume_db - s.volume_db + 3.0).abs() < 0.01,
        "{} {}",
        k.volume_db,
        s.volume_db
    );
    assert!(
        pl.notes
            .iter()
            .any(|n| n.contains("CYM_Lost") && n.contains("nirux samples sync")),
        "{:?}",
        pl.notes
    );
    let op = ops(&p, id, &pl, false).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    let _ = std::fs::remove_dir_all(d);
}

//! NIRU-DS drum pack v1.1 (docs/DRUMPACK.md): the four naming styles of
//! the owner's packs, read without a sidecar file. Groups from folder
//! names (`Kicks/`, `RAW/`), stacked mic layers (`RoomOnly/`,
//! `CrushedOnly/`) that play with the close hit at the kit map's level and
//! keep their start delay, the `MIDI,Sample,Channel,Additional` CSV,
//! characters (variants), the MIDI note in a name, and the AUTO KIT for
//! packs without maps. Every pack here is generated: the shapes mimic the
//! styles, the names are made up.
use crate::multi::drumpack::{self, KitKind, PieceMap};
use crate::multi::inst::StreamMode;
use crate::params::*;
use crate::tests::serial;
use crate::tests_drums::{hit, level, load, on, rig, values, write, Codes, Tmp};
use std::path::{Path, PathBuf};

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

/// Style 4 (layered, folder groups, mic layers), smaller: the close hits
/// in `Kicks/`, `RAW/`, `ROOM/`, `Hats/`, `Aux/`, the room and crushed
/// mics of the kick and the snare in `RoomOnly/` and `CrushedOnly/`
/// (their sound starts 200 frames late, as a far mic does), two kit maps
/// (SFZ + CSV each) that stack the mics at different levels.
fn frost_pack(root: &Path) -> (PathBuf, Codes) {
    let dir = root.join("NIRU-DS-FROSTLIKE");
    let mut c = Codes(Vec::new());
    let put = |rel: &str, layers: u32, takes: u32, late: usize, c: &mut Codes| {
        for v in 1..=layers {
            for rr in 1..=takes {
                let stem = format!(
                    "{}_v{v}_rr{rr}",
                    Path::new(rel).file_name().unwrap().to_string_lossy()
                );
                let code = c.add(&format!(
                    "{}/{stem}",
                    Path::new(rel).parent().unwrap().display()
                ));
                let mut h = hit(code, 0.25);
                for x in h[0].iter_mut().take(late) {
                    *x = 0.0;
                }
                let parent = Path::new(rel).parent().unwrap();
                write(&dir.join(parent).join(format!("{stem}.wav")), &h, false);
            }
        }
    };
    put("Kicks/Grim24", 4, 3, 0, &mut c);
    put("RAW/Oak", 5, 3, 0, &mut c);
    put("ROOM/Oak", 5, 3, 0, &mut c);
    put("Hats/Dusk15_Closed", 2, 1, 0, &mut c);
    put("Hats/Dusk15_Open", 2, 1, 0, &mut c);
    put("Aux/SideStick", 3, 1, 0, &mut c);
    put("RoomOnly/Grim24", 4, 3, 200, &mut c);
    put("RoomOnly/Oak", 5, 3, 200, &mut c);
    put("CrushedOnly/Grim24", 4, 3, 200, &mut c);
    std::fs::write(dir.join("README.txt"), "not a sound").unwrap();
    let kick = |sfz: &mut String, mic: Option<(&str, f32)>| {
        let tops = [(1, 35), (36, 67), (68, 99), (100, 127)];
        for (v, (lo, hi)) in tops.iter().enumerate() {
            for rr in 1..=3 {
                sfz.push_str(&format!(
                    "<region> key=36 volume=0 lovel={lo} hivel={hi} seq_length=3 seq_position={rr} sample=Kicks/Grim24_v{}_rr{rr}.wav\n",
                    v + 1
                ));
                if let Some((f, vol)) = mic {
                    sfz.push_str(&format!(
                        "<region> key=36 volume={vol} lovel={lo} hivel={hi} seq_length=3 seq_position={rr} sample={f}/Grim24_v{}_rr{rr}.wav\n",
                        v + 1
                    ));
                }
            }
        }
    };
    let snare = |sfz: &mut String, folder: &str| {
        let tops = [(1, 30), (31, 55), (56, 80), (81, 105), (106, 127)];
        for (v, (lo, hi)) in tops.iter().enumerate() {
            for rr in 1..=3 {
                sfz.push_str(&format!(
                    "<region> key=38 volume=0 lovel={lo} hivel={hi} seq_length=3 seq_position={rr} sample={folder}/Oak_v{}_rr{rr}.wav\n",
                    v + 1
                ));
            }
        }
    };
    let mut a = String::from("<group> loop_mode=one_shot amp_veltrack=20\n");
    kick(&mut a, Some(("RoomOnly", -12.0)));
    snare(&mut a, "RAW");
    std::fs::write(dir.join("GRIM.sfz"), a).unwrap();
    std::fs::write(
        dir.join("GRIM.csv"),
        "MIDI,Sample,Channel,Additional\n36,Grim24,Kicks,RoomOnly\n37,SideStick,Aux,\n38,Oak,RAW,\n42,Dusk15_Closed,Hats,\n46,Dusk15_Open,Hats,\n",
    )
    .unwrap();
    let mut b = String::from("<group> loop_mode=one_shot amp_veltrack=20\n");
    kick(&mut b, Some(("CrushedOnly", -8.0)));
    snare(&mut b, "ROOM");
    std::fs::write(dir.join("CRUSH.sfz"), b).unwrap();
    std::fs::write(
        dir.join("CRUSH.csv"),
        "MIDI,Sample,Channel,Additional\n36,Grim24,Kicks,CrushedOnly\n38,Oak,ROOM,\n",
    )
    .unwrap();
    (dir, c)
}

#[test]
fn folder_groups_characters_and_mic_layers_are_read_from_a_layered_pack() {
    let _s = serial();
    let t = Tmp::new("frost");
    let (dir, _c) = frost_pack(&t.0);
    assert!(drumpack::is_drum_pack(&dir));
    assert!(drumpack::is_kit_pack(&dir));
    let d = drumpack::read(&dir).unwrap();
    // Mic layers from the folders that end in "Only".
    let mics: Vec<(&str, &str)> = d
        .mics
        .iter()
        .map(|m| (m.name.as_str(), m.folder.as_str()))
        .collect();
    assert_eq!(mics, [("Crushed", "CrushedOnly"), ("Room", "RoomOnly")]);
    // Groups from the folders; the snare variants are characters.
    let kick = d.pieces.iter().find(|p| p.base == "KICK_Grim24").unwrap();
    assert_eq!(kick.role, "kick");
    assert_eq!(kick.layers(), 4);
    assert_eq!(kick.takes(), 3);
    assert_eq!(kick.files(), 12, "mic files are not close hits");
    assert_eq!(kick.mics.len(), 2);
    let snares: Vec<&str> = d
        .pieces
        .iter()
        .filter(|p| p.base == "SNARE_Oak")
        .map(|p| p.variant.as_str())
        .collect();
    assert_eq!(snares, ["RAW", "ROOM"]);
    assert_eq!(drumpack::characters(&d), ["RAW", "ROOM"]);
    assert_eq!(drumpack::default_character(&d).as_deref(), Some("RAW"));
    let hat = d.pieces.iter().find(|p| p.group == "HAT").unwrap();
    let arts: Vec<&str> = hat.arts.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(arts, ["Closed", "Open"]);
    assert!(d
        .pieces
        .iter()
        .any(|p| p.role == "perc" && p.name == "SideStick"));
    // Two kits, each from its SFZ and CSV twin.
    let kits: Vec<String> = drumpack::kit_choices(&d)
        .iter()
        .map(|&i| d.kits[i].name.clone())
        .collect();
    assert_eq!(kits, ["CRUSH", "GRIM"]);
    let level_of = |kit: &str, kind: KitKind| -> Vec<(String, f32)> {
        let k = d
            .kits
            .iter()
            .find(|k| k.name == kit && k.kind == kind)
            .unwrap();
        k.row(36)
            .unwrap()
            .mics
            .iter()
            .map(|(m, x)| (d.mics[*m].name.clone(), *x))
            .collect()
    };
    assert_eq!(
        level_of("GRIM", KitKind::Sfz),
        [("Room".to_string(), -12.0)]
    );
    assert_eq!(
        level_of("CRUSH", KitKind::Sfz),
        [("Crushed".to_string(), -8.0)]
    );
    // The CSV says which layer, its SFZ twin how loud.
    assert_eq!(
        level_of("GRIM", KitKind::Csv),
        [("Room".to_string(), -12.0)]
    );
    let g = d
        .kits
        .iter()
        .find(|k| k.name == "GRIM" && k.kind == KitKind::Csv)
        .unwrap();
    assert!(g.row(38).unwrap().mics.is_empty());
    assert_eq!(d.pieces[g.row(38).unwrap().piece].variant, "RAW");
    let cr = d
        .kits
        .iter()
        .find(|k| k.name == "CRUSH" && k.kind == KitKind::Csv)
        .unwrap();
    assert_eq!(d.pieces[cr.row(38).unwrap().piece].variant, "ROOM");
    // The other character on the same kit.
    let room = drumpack::with_character(&d, g, "ROOM");
    assert_eq!(d.pieces[room.row(38).unwrap().piece].variant, "ROOM");
    // pack-check tells all of it and finds nothing wrong.
    let (text, ok) = drumpack::check(&dir);
    assert!(ok);
    assert!(text.contains("mic layers: Crushed (CrushedOnly/"), "{text}");
    assert!(text.contains("GRIM (sfz + csv)"), "{text}");
    assert!(text.trim_end().ends_with("OK"), "{text}");
}

#[test]
fn a_mic_layer_plays_with_the_close_hit_at_its_level_and_keeps_its_delay() {
    let _s = serial();
    let t = Tmp::new("frostplay");
    let (dir, c) = frost_pack(&t.0);
    let code = |s: &str| c.0.iter().position(|x| x == s).unwrap() + 1;
    let map = |mic: Option<f32>| {
        PieceMap {
            keys: vec![(String::new(), vec![36])],
            mics: vec![("Room".into(), mic), ("Crushed".into(), None)],
        }
        .text()
    };
    let mut v = values();
    v[RR_MODE] = 1.0;
    // With the room at -12 dB: the close take and the room take of the
    // same layer and round robin, the room one 200 frames late.
    let mut r = rig(load(
        &dir,
        "KICK_Grim24",
        &map(Some(-12.0)),
        StreamMode::Never,
    ));
    let mut seen = Vec::new();
    for _ in 0..3 {
        r.e.reset();
        let out = r.render(&v, &[(0, on(36, 127))], 2048);
        let rr = (1..=3)
            .find(|rr| (out[100] - level(code(&format!("Kicks/Grim24_v4_rr{rr}")))).abs() < 1e-5)
            .expect("the loudest layer's close hit alone before the room starts");
        let want = level(code(&format!("Kicks/Grim24_v4_rr{rr}")))
            + level(code(&format!("RoomOnly/Grim24_v4_rr{rr}"))) * db(-12.0);
        assert!((out[1000] - want).abs() < 1e-4, "{} vs {want}", out[1000]);
        seen.push(rr);
    }
    seen.sort();
    assert_eq!(seen, [1, 2, 3], "the takes go round together");
    // The room off: the close hit only.
    let mut r = rig(load(&dir, "KICK_Grim24", &map(None), StreamMode::Never));
    let out = r.render(&v, &[(0, on(36, 1))], 2048);
    assert!((1..=3)
        .any(|rr| (out[1000] - level(code(&format!("Kicks/Grim24_v1_rr{rr}")))).abs() < 1e-5));
}

#[test]
fn the_kit_map_brings_its_mic_levels_to_kit_to_tracks() {
    let _s = serial();
    let t = Tmp::new("frostmap");
    let (dir, _c) = frost_pack(&t.0);
    let d = drumpack::read(&dir).unwrap();
    let k = d
        .kits
        .iter()
        .find(|k| k.name == "CRUSH" && k.kind == KitKind::Sfz)
        .unwrap();
    let r = k.row(36).unwrap();
    assert_eq!(r.mics.len(), 1);
    assert_eq!(d.mics[r.mics[0].0].folder, "CrushedOnly");
    // A map text round trip keeps the mic levels.
    let m = PieceMap::parse("Hit=36,mic:Room=off,mic:Crushed=-8");
    assert_eq!(
        m.mics,
        [
            ("Room".to_string(), None),
            ("Crushed".to_string(), Some(-8.0))
        ]
    );
    assert_eq!(PieceMap::parse(&m.text()), m);
}

/// Style 1: one folder of `NN_Name.wav` (the key in the name) and one SFZ.
fn note_pack(root: &Path) -> PathBuf {
    let dir = root.join("NIRU-DS-NOTELIKE");
    let names = [
        (36, "Stump"),
        (38, "Hide"),
        (42, "Twig"),
        (46, "Bark"),
        (47, "Frame"),
        (37, "Knock"),
        (49, "Gong"),
    ];
    let mut sfz = String::from("<group> loop_mode=one_shot\n");
    for (i, (k, n)) in names.iter().enumerate() {
        write(
            &dir.join(format!("WAV/{k}_{n}.wav")),
            &hit(i + 1, 0.05),
            false,
        );
        sfz.push_str(&format!("<region> key={k} sample=WAV/{k}_{n}.wav\n"));
    }
    std::fs::write(dir.join("NIRU-DS-NOTELIKE.sfz"), sfz).unwrap();
    dir
}

#[test]
fn style_one_the_key_in_the_name_gives_the_drum() {
    let _s = serial();
    let t = Tmp::new("notes");
    let dir = note_pack(&t.0);
    assert!(drumpack::is_kit_pack(&dir));
    let d = drumpack::read(&dir).unwrap();
    let role = |n: &str| d.pieces.iter().find(|p| p.name == n).unwrap().role.clone();
    assert_eq!(role("Stump"), "kick");
    assert_eq!(role("Hide"), "snare");
    assert_eq!(role("Twig"), "hihat");
    assert_eq!(role("Frame"), "toms");
    assert_eq!(role("Gong"), "cymbals");
    let p = d.pieces.iter().find(|p| p.name == "Frame").unwrap();
    assert_eq!(p.note, Some(47));
    assert_eq!(p.label, "Frame", "labelled by its own name");
    assert_eq!(d.kits.len(), 1);
    assert_eq!(d.kits[0].rows.len(), names_len());
    let (text, ok) = drumpack::check(&dir);
    assert!(ok && text.trim_end().ends_with("OK"), "{text}");
}

fn names_len() -> usize {
    7
}

/// Style 2: `NN_GROUP_NN_Name.wav` in character folders, an SFZ per
/// character and a `MIDI,Sample` CSV, demo grooves in `MIDI/`.
fn era_pack(root: &Path) -> PathBuf {
    let dir = root.join("NIRU-DS-ERALIKE");
    let names = [
        (36, "KICK_01_Coal"),
        (35, "KICK_02_Slag"),
        (38, "SNARE_01_Vault"),
        (42, "HAT_01_Closed"),
        (46, "HAT_03_Open"),
        (49, "CYM_01_CrashDim"),
        (51, "CYM_04_Ride"),
        (50, "TOM_01_High"),
        (41, "TOM_06_Floor"),
        (60, "PERC_01_Pipe"),
    ];
    let mut csv = String::from("MIDI,Sample\n");
    for (i, ch) in ["TAPE", "DESK"].iter().enumerate() {
        let mut sfz = String::from("<group> loop_mode=one_shot\n");
        for (j, (k, n)) in names.iter().enumerate() {
            write(
                &dir.join(format!("{ch}/{k}_{n}.wav")),
                &hit(i * 20 + j + 1, 0.05),
                false,
            );
            sfz.push_str(&format!("<region> key={k} sample={ch}/{k}_{n}.wav\n"));
            if i == 0 {
                csv.push_str(&format!("{k},{n}\n"));
            }
        }
        std::fs::write(dir.join(format!("ERA-{ch}.sfz")), sfz).unwrap();
    }
    std::fs::write(dir.join("MIDI.csv"), csv).unwrap();
    std::fs::create_dir_all(dir.join("MIDI")).unwrap();
    std::fs::write(dir.join("MIDI/90-TAPE.mid"), b"MThd").unwrap();
    dir
}

#[test]
fn style_two_keys_groups_and_characters_from_names_and_folders() {
    let _s = serial();
    let t = Tmp::new("era");
    let dir = era_pack(&t.0);
    let d = drumpack::read(&dir).unwrap();
    assert_eq!(drumpack::characters(&d), ["DESK", "TAPE"]);
    let ride = d.pieces.iter().find(|p| p.name == "Ride").unwrap();
    assert_eq!(ride.role, "ride", "a ride among the cymbals plays as one");
    assert_eq!(ride.group, "CYM");
    let hat: Vec<_> = d.pieces.iter().filter(|p| p.role == "hihat").collect();
    assert!(!hat.is_empty());
    let kits: Vec<String> = drumpack::kit_choices(&d)
        .iter()
        .map(|&i| d.kits[i].name.clone())
        .collect();
    assert_eq!(kits, ["ERA-DESK", "ERA-TAPE", "MIDI"]);
    // The CSV names files without their key and character: it finds them.
    let m = d.kits.iter().find(|k| k.name == "MIDI").unwrap();
    assert_eq!(m.rows.len(), 10, "{:?}", m.warnings);
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    let (text, ok) = drumpack::check(&dir);
    assert!(ok && text.trim_end().ends_with("OK"), "{text}");
}

/// Style 3: `GROUP_NN_Name_CHARACTER.wav` in character folders, no maps,
/// many sounds that are not drums.
fn ritual_pack(root: &Path, drums: bool) -> PathBuf {
    let dir = root.join(if drums {
        "NIRU-DS-RITELIKE"
    } else {
        "NIRU-DS-AMBLIKE"
    });
    let mut names: Vec<&str> = vec![
        "BELL_01_Ash",
        "BELL_02_Toll",
        "DRONE_01_Deep",
        "FIELD_01_Rain",
    ];
    if drums {
        names.extend([
            "KICK_01_Pyre",
            "KICK_02_Mound",
            "SNARE_01_Bone",
            "HAT_01_Closed",
            "HAT_02_HalfOpen",
            "HAT_03_Open",
            "RIDE_01_Iron",
            "RIDE_02_Bell",
            "CRASH_01_Smoke",
            "CHINA_01_Rust",
            "TOM_01_High",
            "TOM_02_Mid",
            "TOM_03_Floor",
        ]);
    }
    let mut code = 0;
    for ch in ["DRY", "WET"] {
        for n in &names {
            code += 1;
            write(
                &dir.join(format!("{ch}/{n}_{ch}.wav")),
                &hit(code, 0.05),
                false,
            );
        }
    }
    dir
}

#[test]
fn style_three_builds_an_auto_kit_with_extra_pads_after_the_drums() {
    let _s = serial();
    let t = Tmp::new("rite");
    let dir = ritual_pack(&t.0, true);
    assert!(drumpack::is_kit_pack(&dir));
    let d = drumpack::read(&dir).unwrap();
    assert_eq!(drumpack::characters(&d), ["DRY", "WET"]);
    let k = d.kits.iter().find(|k| k.kind == KitKind::Auto).unwrap();
    let at = |key: u8| -> String {
        let r = k
            .row(key)
            .unwrap_or_else(|| panic!("no key {key}: {:?}", k.rows));
        d.pieces[r.piece].base.clone()
    };
    assert_eq!(at(36), "KICK_Pyre");
    assert_eq!(at(35), "KICK_Mound");
    assert_eq!(at(38), "SNARE_Bone");
    assert_eq!(at(42), "HAT_Closed");
    assert_eq!(at(46), "HAT_Open");
    assert_eq!(at(51), "RIDE_Iron");
    assert_eq!(at(53), "RIDE_Bell");
    assert_eq!(at(49), "CRASH_Smoke");
    assert_eq!(at(52), "CHINA_Rust");
    // Toms high to low on the GM tom keys.
    let toms: Vec<u8> = k
        .rows
        .iter()
        .filter(|r| d.pieces[r.piece].role == "toms")
        .map(|r| r.key)
        .collect();
    assert_eq!(toms.len(), 3);
    assert!(
        k.row(at_key(&d, k, "TOM_High")).unwrap().key
            > k.row(at_key(&d, k, "TOM_Floor")).unwrap().key
    );
    // Every drum piece starts in the default character.
    assert!(k.rows.iter().all(|r| d.pieces[r.piece].variant == "DRY"));
    // The other sounds on pads after the articulation block.
    let pads: Vec<(u8, String)> = k
        .rows
        .iter()
        .filter(|r| r.pad)
        .map(|r| (r.key, d.pieces[r.piece].base.clone()))
        .collect();
    assert_eq!(pads.len(), 4, "{pads:?}");
    assert!(pads.iter().map(|x| x.0).eq(75..79));
    // The half-open hat (no GM key) in the block.
    assert_eq!(at(66), "HAT_HalfOpen");
    assert!(pads.iter().any(|x| x.1 == "BELL_Ash") && pads.iter().any(|x| x.1 == "FIELD_Rain"));
    let (text, ok) = drumpack::check(&dir);
    assert!(ok, "{text}");
    assert!(text.contains("AUTO KIT"), "{text}");
    assert!(text.contains("OTHER SOUNDS"), "{text}");
    assert!(text.contains("BELL 2"), "{text}");
}

fn at_key(d: &drumpack::DrumPack, k: &drumpack::KitMap, base: &str) -> u8 {
    k.rows
        .iter()
        .find(|r| d.pieces[r.piece].base == base)
        .unwrap()
        .key
}

#[test]
fn a_pack_with_no_drums_puts_its_sounds_on_pads_from_36() {
    let _s = serial();
    let t = Tmp::new("amb");
    let dir = ritual_pack(&t.0, false);
    let d = drumpack::read(&dir).unwrap();
    let k = d.kits.iter().find(|k| k.kind == KitKind::Auto).unwrap();
    let keys: Vec<u8> = k.rows.iter().map(|r| r.key).collect();
    assert_eq!(keys, [36, 37, 38, 39]);
    assert!(k.rows.iter().all(|r| r.pad));
    // A sound on a pad plays through NIRUSAMPLE like any piece.
    let r0 = &k.rows[0];
    let id = d.pieces[r0.piece].id.clone();
    let mut r = rig(load(&dir, &id, "Hit=36", StreamMode::Never));
    assert!(r.one(&values(), 36, 100).abs() > 0.0);
}

#[test]
fn the_auto_kit_keeps_the_gm_core_for_gm_drums_and_never_doubles_a_key() {
    let _s = serial();
    let t = Tmp::new("gmcore");
    let dir = t.0.join("NIRU-DS-GMLIKE");
    let mut code = 0;
    let mut put = |rel: &str| {
        for v in 1..=2 {
            code += 1;
            write(
                &dir.join(format!("{rel}_v{v}_rr1.wav")),
                &hit(code, 0.05),
                false,
            );
        }
    };
    for a in [
        "TightClosed",
        "Closed",
        "HalfClosed",
        "Pedal",
        "HalfOpen",
        "Open",
        "FootSplash",
    ] {
        put(&format!("HAT/HAT_{a}"));
    }
    for tom in ["Tom10", "Tom12", "Tom14", "Tom16"] {
        put(&format!("TOM/TOM_{tom}"));
    }
    put("KICK/KICK_Ox");
    put("SNARE/SNARE_Hide");
    put("RIDE/RIDE_Bow");
    put("RIDE/RIDE_Bell");
    put("RIDE/RIDE_Choke");
    put("BELL/BELL_Toll");
    let d = drumpack::read(&dir).unwrap();
    let k = d.kits.iter().find(|k| k.kind == KitKind::Auto).unwrap();
    let mut keys: Vec<u8> = k.rows.iter().map(|r| r.key).collect();
    let n = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), n, "a key twice: {:?}", k.rows);
    let at = |key: u8| {
        k.row(key).map(|r| {
            let p = &d.pieces[r.piece];
            (p.role.clone(), p.arts[r.art].name.clone())
        })
    };
    let s = |a: &str, b: &str| Some((a.to_string(), b.to_string()));
    assert_eq!(at(42), s("hihat", "Closed"));
    assert_eq!(at(44), s("hihat", "Pedal"));
    assert_eq!(at(46), s("hihat", "Open"));
    assert_eq!(at(51), s("ride", "Bow"));
    assert_eq!(at(53), s("ride", "Bell"));
    // The four toms on GM tom keys, high to low; no hi-hat there.
    let toms: Vec<u8> = k
        .rows
        .iter()
        .filter(|r| d.pieces[r.piece].role == "toms")
        .map(|r| r.key)
        .collect();
    assert_eq!(toms.len(), 4);
    assert!(
        toms.iter().all(|t| [41, 43, 45, 47, 48, 50].contains(t)),
        "{toms:?}"
    );
    for r in &k.rows {
        if (35..=59).contains(&r.key) {
            assert!(!r.pad, "an extra pad in the GM core: {r:?}");
        }
    }
    // The other articulations in the documented block.
    assert_eq!(at(64), s("hihat", "TightClosed"));
    assert_eq!(at(65), s("hihat", "HalfClosed"));
    assert_eq!(at(66), s("hihat", "HalfOpen"));
    assert_eq!(at(67), s("hihat", "FootSplash"));
    assert_eq!(at(69), s("ride", "Choke"));
    // The bell (not a drum) after the block.
    let bell = k.rows.iter().find(|r| r.pad).unwrap();
    assert!(bell.key > drumpack::EXTRA_KEYS_TO);
}

/// The reference v1.1 shape (the biggest pack): mic layer folders with
/// group folders in them, three mic layers, a CSV row per key and mic
/// layer, close regions at -12 dB and the mics against that.
#[test]
fn mic_folders_with_group_folders_and_a_csv_row_per_mic_layer() {
    let _s = serial();
    let t = Tmp::new("ref");
    let dir = t.0.join("NIRU-DS-REFLIKE");
    let mut code = 0;
    let mut sfz = String::from("<group> loop_mode=one_shot amp_veltrack=20\n");
    for (mic, vol) in [
        ("", -12.0),
        ("RoomOnly/", -20.0),
        ("CrushedOnly/", -24.0),
        ("FarOnly/", -30.0),
    ] {
        for v in 1..=5 {
            for rr in 1..=4 {
                code += 1;
                let rel = format!("{mic}KICK/KICK_Rot24_v{v}_rr{rr}.wav");
                write(&dir.join(&rel), &hit(code, 0.02), false);
                let lo = (v - 1) * 25 + 1;
                let hi = if v == 5 { 127 } else { v * 25 };
                sfz.push_str(&format!(
                    "<region> key=35 lovel={lo} hivel={hi} seq_length=4 seq_position={rr} volume={vol} sample={rel}\n"
                ));
            }
        }
    }
    std::fs::write(dir.join("REF.sfz"), sfz).unwrap();
    std::fs::write(
        dir.join("REF.csv"),
        "MIDI,Sample,Channel,Additional\n35,Rot24,KICK,\n35,Rot24,KICK,RoomOnly\n35,Rot24,KICK,CrushedOnly\n35,Rot24,KICK,FarOnly\n",
    )
    .unwrap();
    let d = drumpack::read(&dir).unwrap();
    let mut names: Vec<&str> = d.mics.iter().map(|m| m.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["Crushed", "Far", "Room"]);
    let p = d.pieces.iter().find(|p| p.base == "KICK_Rot24").unwrap();
    assert_eq!(p.files(), 20);
    assert_eq!(p.mics.len(), 3);
    assert!(p.mics.iter().all(|m| m.files == 20));
    let lv = |kind: KitKind| -> Vec<(String, f32)> {
        let k = d.kits.iter().find(|k| k.kind == kind).unwrap();
        let mut v: Vec<(String, f32)> = k
            .row(35)
            .unwrap()
            .mics
            .iter()
            .map(|(m, x)| (d.mics[*m].name.clone(), *x))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    let want = vec![
        ("Crushed".to_string(), -12.0),
        ("Far".to_string(), -18.0),
        ("Room".to_string(), -8.0),
    ];
    assert_eq!(lv(KitKind::Sfz), want, "against the close hit's -12");
    assert_eq!(lv(KitKind::Csv), want, "one key, its three mic rows");
    let (text, ok) = drumpack::check(&dir);
    assert!(ok && text.trim_end().ends_with("OK"), "{text}");
}

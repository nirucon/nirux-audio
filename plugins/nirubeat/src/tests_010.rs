//! Tests of the 0.10 additions: kits that carry samples, the mapping of
//! sample folders to the voices (`kitmap`), MAKE KIT FROM FOLDER
//! (`kitmake`) and the `nirux-audio kits` command (`kitgen`). Every sound
//! and folder here is generated; no real sample collection is used.
use super::*;
use crate::kitgen::{self, Options, Outcome};
use crate::kitmap::{self, role_of, Cand, Features, Role};
use std::path::{Path, PathBuf};

fn named(stem: &str) -> (Role, Option<i8>) {
    let n = role_of(stem).unwrap_or_else(|| panic!("{stem}: no role"));
    (n.role, n.height)
}

#[test]
fn names_of_every_style_map_to_roles() {
    use Role::*;
    let cases: &[(&str, Role)] = &[
        // Kicks.
        ("BD", Kick),
        ("Bd01", Kick),
        ("BD0010", Kick),
        ("Kick", Kick),
        ("Kik", Kick),
        ("KICK3", Kick),
        ("BassDrum_Room_1", Kick),
        ("BassDrum_Wood", Kick),
        ("Bass_BassDrum04", Kick),
        ("BDRUM12", Kick),
        ("Bass D1", Kick),
        ("Bass2", Kick),
        ("K3", Kick),
        ("Heavy K2", Kick),
        ("BT3A0D7", Kick),
        ("BTAA0DA", Kick),
        ("Fx Kick Amb", Kick),
        // Snares.
        ("SD", Snare),
        ("Sd2", Snare),
        ("SN05", Snare),
        ("Snare_Hard", Snare),
        ("SnareDrum D2", Snare),
        ("Snr", Snare),
        ("Snar4", Snare),
        ("Bass_Snare03", Snare),
        ("Hevy Sn", Snare),
        ("Sd RocRim", Snare),
        ("ST0T3S7", Snare),
        ("STAT7SA", Snare),
        ("Heavy S1", Snare),
        // Rims, claps.
        ("Rim", Rim),
        ("RS02", Rim),
        ("Rimshot3", Rim),
        ("Rim Sht", Rim),
        ("Sst", Rim),
        ("Crosstix", Rim),
        ("Clap", Clap),
        ("CP", Clap),
        ("Clp07", Clap),
        ("HANDCLP2", Clap),
        ("Hndclap", Clap),
        ("Hcp", Clap),
        ("Fsnap", Snap),
        // Hats.
        ("CH", HatClosed),
        ("Chh", HatClosed),
        ("Hat_C04", HatClosed),
        ("HH_c", HatClosed),
        ("hh 808_cl", HatClosed),
        ("Hi Hat Closed", HatClosed),
        ("Closedhat", HatClosed),
        ("Clhh_1", HatClosed),
        ("HHCD6", HatClosed),
        ("HHCLOSE2", HatClosed),
        ("Hihat_Closed2", HatClosed),
        ("OH", HatOpen),
        ("Ohh", HatOpen),
        ("Hat_O02", HatOpen),
        ("Hh Op 1", HatOpen),
        ("Openhat", HatOpen),
        ("Bass_OpenHat03", HatOpen),
        ("HHOD8", HatOpen),
        ("Ophat1", HatOpen),
        ("Hat_P", HatPedal),
        ("HH_pedal1", HatPedal),
        ("Hat", Hat),
        ("HH1", Hat),
        ("Hats 0012", Hat),
        // Toms and drums.
        ("Tom", Tom),
        ("Tom Lo", Tom),
        ("LT0D3", Tom),
        ("HTAD7", Tom),
        ("Ht", Tom),
        ("Mt01", Tom),
        ("Etom2", Tom),
        ("Floortom", Tom),
        ("Tom 1a Hi", Tom),
        ("Heavy T3", Tom),
        ("Conga Hi", Conga),
        ("Lcnga", Conga),
        ("Hi-Conga-Open", Conga),
        ("p Conga Op_H", Conga),
        ("Bongo L", Bongo),
        ("TimbaleHi", Timbale),
        ("Tmbll", Timbale),
        ("Taiko", BigDrum),
        ("Timpani", BigDrum),
        ("Tymp", BigDrum),
        ("Tabla2", HandDrum),
        // Metal, rattles, cymbals.
        ("Cowbell", Cowbell),
        ("CB", Cowbell),
        ("Cow", Cowbell),
        ("Cowb", Cowbell),
        ("Agogo H", Agogo),
        ("Hagog", Agogo),
        ("Clave", Clave),
        ("Claves", Clave),
        ("Clvs", Clave),
        ("Hiblock", Block),
        ("Wood1", Block),
        ("Tri", Triangle),
        ("Tamb", Tamb),
        ("Tamborine", Tamb),
        ("Tam", Tamb),
        ("Shaker", Shaker),
        ("Shakr", Shaker),
        ("Maraca2", Maraca),
        ("Cabasa", Cabasa),
        ("Crash", Crash),
        ("CSHD4", Crash),
        ("Crs", Crash),
        ("cy crash_2", Crash),
        ("Ride", Ride),
        ("RIDED2", Ride),
        ("Rid", Ride),
        ("Ri07", Ride),
        ("cy ride_bell", RideBell),
        ("Cup", RideBell),
        ("China", China),
        ("Cymbal", Cymbal),
        ("Cymb03", Cymbal),
        ("CY", Cymbal),
        ("Gong", Gong),
        // Not one hit.
        ("Loop", Skip),
        ("Groove02", Skip),
        ("Fill3", Skip),
        ("Bass Synth", Skip),
        ("Synbass1", Skip),
        ("OPCL2", Skip),
        ("Whistle", Skip),
    ];
    let mut bad = Vec::new();
    for (stem, want) in cases {
        let got = role_of(stem).map(|n| n.role);
        if got != Some(*want) {
            bad.push(format!("{stem}: {got:?}, want {want:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // Names that say nothing are heard instead.
    for stem in ["01", "17", "SAMPLE5", "Linn_Bp", "Gorgon"] {
        assert!(role_of(stem).is_none(), "{stem}");
    }
    // A generic name is weak: the sound decides.
    assert_eq!(named("Perc 12").0, Perc);
    assert_eq!(named("PC2").0, Perc);
}

#[test]
fn heights_and_variants_come_from_the_name() {
    assert_eq!(named("Tom Lo"), (Role::Tom, Some(-1)));
    assert_eq!(named("TomHi"), (Role::Tom, Some(1)));
    assert_eq!(named("Tom Medium"), (Role::Tom, Some(0)));
    assert_eq!(named("LT7DA"), (Role::Tom, Some(-1)));
    assert_eq!(named("MT0D0"), (Role::Tom, Some(0)));
    assert_eq!(named("Ht03"), (Role::Tom, Some(1)));
    assert_eq!(named("Toml"), (Role::Tom, Some(-1)));
    assert_eq!(named("Congahh"), (Role::Conga, Some(1)));
    assert_eq!(named("Congal"), (Role::Conga, Some(-1)));
    assert_eq!(named("Low-Timbale"), (Role::Timbale, Some(-1)));
    assert_eq!(named("Agogo H"), (Role::Agogo, Some(1)));
    // Effects and rooms are worse takes than plain or dry ones.
    let q = |s: &str| role_of(s).unwrap().quality;
    assert!(q("BassDrum_Dry_1") > q("BassDrum_Reverb"));
    assert!(q("Kick") > q("Fx Kick Amb"));
    assert!(q("Snare") > q("Snare_Hard"));
    assert!(q("Hat_C01") > q("Hat_C_OD"));
    assert!(role_of("Floortom").unwrap().big);
    assert!(role_of("Hi-Conga-Mute").unwrap().muted);
    assert_eq!(
        kitmap::words("Bass_BassDrum04 hhCl"),
        vec!["bass", "bass", "drum", "04", "hh", "cl"]
    );
}

fn feat(dur: f32, rms: f32, pitch: f32) -> Features {
    Features {
        dur,
        peak_db: rms + 10.0,
        rms_db: rms,
        low: 0.3,
        mid: 0.4,
        upper: 0.2,
        high: 0.1,
        pitch,
        bursts: 1,
    }
}

fn cand(stem: &str, f: Features) -> Cand {
    let n = role_of(stem);
    Cand {
        path: PathBuf::from(format!("/kit/{stem}.wav")),
        stem: stem.into(),
        role: n.map(|n| n.role).unwrap_or(Role::Perc),
        height: n.and_then(|n| n.height),
        quality: n.map(|n| n.quality).unwrap_or(-5),
        big: n.is_some_and(|n| n.big),
        muted: n.is_some_and(|n| n.muted),
        by_sound: n.is_none(),
        feat: f,
    }
}

fn file(p: &Option<kitmap::Pick>) -> String {
    p.as_ref()
        .map(|p| p.path.file_stem().unwrap().to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[test]
fn the_most_representative_take_is_chosen() {
    let a = cand("Kick01", feat(0.2, -12.0, 50.0));
    let b = cand("Kick02", feat(0.5, -12.0, 50.0));
    let c = cand("Kick03", feat(0.9, -12.0, 50.0));
    let d = cand("Kick04", feat(1.4, -12.0, 50.0));
    let fx = cand("Fx Kick Rev", feat(0.6, -6.0, 50.0));
    // One is itself; of several the median length; effects lose.
    assert_eq!(kitmap::pick(&[&a]).unwrap().stem, "Kick01");
    assert_eq!(kitmap::pick(&[&d, &c, &a, &b, &fx]).unwrap().stem, "Kick02");
    assert_eq!(kitmap::pick(&[&a, &b, &c]).unwrap().stem, "Kick02");
    // Two velocity layers: the louder.
    let soft = cand("RIM63", feat(0.1, -20.0, 0.0));
    let loud = cand("RIM127", feat(0.1, -12.0, 0.0));
    assert_eq!(kitmap::pick(&[&soft, &loud]).unwrap().stem, "RIM127");
    assert_eq!(kitmap::pick(&[]), None);
}

#[test]
fn a_full_machine_fills_every_voice() {
    let names = [
        "BD", "BD2", "SD", "Clap", "LT", "MT", "HT", "Conga Lo", "Conga Hi", "CH", "OH", "Cowbell",
        "Shaker", "Crash", "Ride", "Rim",
    ];
    let cs: Vec<Cand> = names
        .iter()
        .enumerate()
        .map(|(i, n)| cand(n, feat(0.2 + 0.1 * i as f32, -12.0, 60.0 + 20.0 * i as f32)))
        .collect();
    let k = kitmap::assign(&cs);
    let got: Vec<String> = k.iter().map(file).collect();
    assert_eq!(
        got,
        vec![
            "BD", "BD2", "SD", "Clap", "LT", "HT", "Conga Hi", "CH", "OH", "Cowbell", "Shaker",
            "Crash"
        ]
    );
    assert!(k.iter().flatten().all(|p| !p.by_sound && p.tune == 0.0));
}

#[test]
fn small_and_odd_machines_map_coherently() {
    // One tom: it plays both toms, the high one a fourth up.
    let cs = vec![
        cand("Kick", feat(0.4, -10.0, 50.0)),
        cand("Snare", feat(0.2, -12.0, 0.0)),
        cand("Tom", feat(0.4, -12.0, 120.0)),
        cand("Rim", feat(0.05, -14.0, 0.0)),
        cand("Rim2", feat(0.05, -14.0, 0.0)),
    ];
    let k = kitmap::assign(&cs);
    assert_eq!(file(&k[TOM_LO]), "Tom");
    assert_eq!(file(&k[TOM_HI]), "Tom");
    assert_eq!(k[TOM_HI].as_ref().unwrap().tune, 5.0);
    // A rim goes to Frame Drum, and not again to Metal.
    assert_eq!(k[FRAME].as_ref().unwrap().role, Role::Rim);
    assert!(k[METAL].is_none());
    assert!(k[WAR].is_none() && k[GONG].is_none() && k[CLAP].is_none());
    // A percussion machine: congas to War Drum and Frame Drum, timbales
    // to the toms, agogo to Metal, maracas to Chain.
    let cs = vec![
        cand("Low-Conga", feat(0.4, -12.0, 120.0)),
        cand("Hi-Conga-Open", feat(0.3, -12.0, 200.0)),
        cand("Hi-Conga-Mute", feat(0.1, -12.0, 220.0)),
        cand("Low-Timbale", feat(0.3, -12.0, 300.0)),
        cand("Hi-Timbale", feat(0.3, -12.0, 400.0)),
        cand("Hi-Agogo", feat(0.4, -12.0, 900.0)),
        cand("Maracas", feat(0.1, -18.0, 0.0)),
    ];
    let k = kitmap::assign(&cs);
    assert_eq!(file(&k[WAR]), "Low-Conga");
    assert_eq!(file(&k[FRAME]), "Hi-Conga-Open");
    assert_eq!(file(&k[TOM_LO]), "Low-Timbale");
    assert_eq!(file(&k[TOM_HI]), "Hi-Timbale");
    assert_eq!(file(&k[METAL]), "Hi-Agogo");
    assert_eq!(file(&k[CHAIN]), "Maracas");
    assert!(k[KICK].is_none() && k[SNARE].is_none());
    // A great drum is the War Drum before a second kick.
    let cs = vec![
        cand("Kick1", feat(0.3, -10.0, 50.0)),
        cand("Kick2", feat(0.6, -10.0, 45.0)),
        cand("Taiko", feat(1.2, -10.0, 70.0)),
    ];
    assert_eq!(file(&kitmap::assign(&cs)[WAR]), "Taiko");
    // Toms by measured pitch when the names say nothing.
    let cs = vec![
        cand("Tom1", feat(0.3, -10.0, 220.0)),
        cand("Tom2", feat(0.3, -10.0, 90.0)),
        cand("Tom3", feat(0.3, -10.0, 150.0)),
    ];
    let k = kitmap::assign(&cs);
    assert_eq!(
        (file(&k[TOM_LO]), file(&k[TOM_HI]), file(&k[WAR])),
        ("Tom2".into(), "Tom1".into(), "Tom3".into())
    );
}

#[test]
fn files_named_by_number_only_fill_what_names_leave_empty() {
    let mut hat = feat(0.08, -18.0, 0.0);
    hat.high = 0.8;
    hat.low = 0.0;
    let mut kick = feat(0.4, -10.0, 55.0);
    kick.low = 0.7;
    let mut a = cand("01", hat);
    a.role = kitmap::role_by_sound(&hat);
    let mut b = cand("02", kick);
    b.role = kitmap::role_by_sound(&kick);
    assert_eq!((a.role, b.role), (Role::HatClosed, Role::Kick));
    let named_kick = cand("BD", kick);
    let k = kitmap::assign(&[a.clone(), b.clone(), named_kick]);
    assert_eq!(file(&k[KICK]), "BD");
    assert_eq!(file(&k[HAT_C]), "01");
    assert!(k[HAT_C].as_ref().unwrap().by_sound);
}

/// A drum-like test sound at 44.1 kHz.
fn sound(kind: &str) -> Vec<f32> {
    let sr = 44100.0;
    let mut noise = niruaudio::dsp::Noise::new(7);
    let n = (sr * 1.5) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / sr;
            let nz = noise.next();
            match kind {
                "kick" => {
                    let f = 50.0 + 150.0 * (-t * 30.0).exp();
                    (std::f32::consts::TAU * f * t).sin() * (-t * 7.0).exp() * 0.9
                }
                "tom" => (std::f32::consts::TAU * 150.0 * t).sin() * (-t * 8.0).exp() * 0.8,
                "hat" => {
                    let hp = nz - 0.0;
                    hp * (-t * 60.0).exp() * 0.5
                }
                "open" => nz * (-t * 9.0).exp() * 0.5,
                "crash" => nz * (-t * 2.0).exp() * 0.5,
                "clap" => {
                    let burst = [0.0, 0.011, 0.022, 0.034]
                        .iter()
                        .map(|s| if t >= *s && t < s + 0.006 { 1.0 } else { 0.0 })
                        .fold(0.0f32, f32::max);
                    let tail = if t > 0.034 {
                        (-(t - 0.034) * 25.0).exp()
                    } else {
                        0.0
                    };
                    nz * (burst + 0.6 * tail) * 0.5
                }
                _ => 0.0,
            }
        })
        .collect()
}

#[test]
fn sounds_are_told_apart_when_names_say_nothing() {
    let mut hp = niruaudio::dsp::Biquad::default();
    hp.design(niruaudio::dsp::Shape::HighPass, 44100.0, 7000.0, 0.707, 0.0);
    let hiss = |x: Vec<f32>| -> Vec<f32> {
        let mut f = hp;
        f.reset();
        x.into_iter().map(|v| f.tick(v)).collect()
    };
    let r = |x: &[f32]| kitmap::role_by_sound(&kitmap::analyse(x, 44100));
    assert_eq!(r(&sound("kick")), Role::Kick);
    assert_eq!(r(&sound("tom")), Role::Tom);
    assert_eq!(r(&hiss(sound("hat"))), Role::HatClosed);
    assert_eq!(r(&hiss(sound("open"))), Role::HatOpen);
    assert_eq!(r(&hiss(sound("crash"))), Role::Crash);
    // A clap's noise sits between 1 and 3.5 kHz.
    let mut bp = niruaudio::dsp::Biquad::default();
    bp.design(niruaudio::dsp::Shape::HighPass, 44100.0, 1000.0, 0.707, 0.0);
    let mut lp = niruaudio::dsp::Biquad::default();
    lp.design(niruaudio::dsp::Shape::LowPass, 44100.0, 3500.0, 0.707, 0.0);
    let clap: Vec<f32> = sound("clap")
        .into_iter()
        .map(|v| lp.tick(bp.tick(v)))
        .collect();
    let f = kitmap::analyse(&clap, 44100);
    assert!(f.bursts >= 3, "{f:?}");
    assert_eq!(kitmap::role_by_sound(&f), Role::Clap);
    let t = kitmap::analyse(&sound("tom"), 44100);
    assert!((t.pitch - 150.0).abs() < 8.0, "{t:?}");
    assert_eq!(kitmap::analyse(&[], 44100).peak_db, -120.0);
}

#[test]
fn levels_are_matched_and_unmapped_voices_muted() {
    // A loud kick comes down, a quiet hat goes up, the peak stays below
    // -3 dBFS, and the knob's range holds.
    let loud = Features {
        rms_db: -6.0,
        peak_db: 0.0,
        ..Default::default()
    };
    let quiet = Features {
        rms_db: -40.0,
        peak_db: -30.0,
        ..Default::default()
    };
    assert_eq!(kitmap::level_for(KICK, &loud), -9.0);
    assert_eq!(kitmap::level_for(HAT_C, &quiet), 6.0);
    let spiky = Features {
        rms_db: -40.0,
        peak_db: -6.0,
        ..Default::default()
    };
    assert_eq!(kitmap::level_for(HAT_C, &spiky), 3.0);
    let cs = vec![cand("Kick", loud), cand("Snare", loud)];
    let kit = kitmap::Kit {
        picks: kitmap::assign(&cs),
        files: 2,
    };
    let v = kit.values();
    assert_eq!(v[voice_param(KICK, F_LEVEL)], -9.0);
    assert_eq!(v[voice_param(KICK, F_MUTE)], 0.0);
    assert_eq!(v[voice_param(GONG, F_MUTE)], 1.0);
    assert_eq!(v[voice_param(GONG, F_LEVEL)], 0.0);
    // Everything else is at its default, the patterns' settings too.
    for (i, p) in PARAMS.iter().enumerate() {
        if (GLOBALS..OLD_COUNT).contains(&i) && matches!((i - GLOBALS) % FIELDS, F_LEVEL | F_MUTE) {
            continue;
        }
        assert_eq!(v[i], p.default, "{}", p.key);
    }
}

fn write_wav(path: &Path, kind: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut x = sound(kind);
    if x.iter().all(|v| *v == 0.0) {
        x = sound("tom");
    }
    x.truncate(44100 / 2);
    std::fs::write(path, wav::write(44100, 16, false, std::slice::from_ref(&x))).unwrap();
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nirubeat-010-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A synthetic collection in the layout of a real one: groups, machines
/// with flat files, numbered files, 909-style sets and kit folders, a
/// misc folder and a zip folder to skip.
fn collection(root: &Path) {
    let g = root.join("Goth Machines");
    for (f, k) in [
        ("Kick01", "kick"),
        ("Kick02", "kick"),
        ("Snare", "clap"),
        ("Clap", "clap"),
        ("Hat_C01", "hat"),
        ("Hat_O01", "open"),
        ("TomLo", "tom"),
        ("TomHi", "tom"),
        ("Crash", "crash"),
        ("Loop", "kick"),
    ] {
        write_wav(&g.join(format!("Box One/{f}.wav")), k);
    }
    for (f, k) in [("00", "kick"), ("01", "hat"), ("02", "tom")] {
        write_wav(&g.join(format!("Numbers Box/{f}.wav")), k);
    }
    let i = root.join("Industrial Machines");
    for set in ["Set1", "Set2"] {
        for (f, k) in [
            ("BD01", "kick"),
            ("SD01", "clap"),
            ("CH01", "hat"),
            ("OH01", "open"),
        ] {
            write_wav(&i.join(format!("Rhythm 99/{set}/{f}.WAV")), k);
        }
    }
    for kit in ["Kit 1", "Kit 2"] {
        for (f, k) in [
            ("Kick", "kick"),
            ("Snare", "clap"),
            ("Hi Hat Closed", "hat"),
        ] {
            write_wav(&i.join(format!("Tribe ER/{kit}/{f}.wav")), k);
        }
    }
    // Flat files and a folder of numbered extras (pooled with them).
    for (f, k) in [
        ("BassDrum1", "kick"),
        ("Snare1", "clap"),
        ("HH_close1", "hat"),
    ] {
        write_wav(&i.join(format!("Simmers/{f}.wav")), k);
    }
    for (f, k) in [("01", "tom"), ("02", "crash")] {
        write_wav(&i.join(format!("Simmers/misc/{f}.wav")), k);
    }
    write_wav(&root.join("_zip/Ignored/Kick.wav"), "kick");
}

#[test]
fn the_kits_command_makes_kits_and_sfz_files_and_keeps_edits() {
    let base = tmp("cmd");
    let root = base.join("Drum-machines");
    collection(&root);
    let o = Options {
        root: root.clone(),
        presets: base.join("presets"),
        drumkits: base.join("drumkits"),
        force: false,
        dry: false,
        sfz: true,
    };
    let rows = kitgen::run(&o, &mut |_| {});
    let names: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.group.as_str(), r.kit.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("Goth Machines", "Box One"),
            ("Goth Machines", "Numbers Box"),
            ("Industrial Machines", "Rhythm 99 Set1"),
            ("Industrial Machines", "Rhythm 99 Set2"),
            ("Industrial Machines", "Simmers"),
            ("Industrial Machines", "Tribe ER Kit 1"),
            ("Industrial Machines", "Tribe ER Kit 2"),
        ]
    );
    assert!(rows.iter().all(|r| r.kit_file == Outcome::New), "{rows:?}");
    assert!(rows.iter().all(|r| r.sfz == Some(Outcome::New)), "{rows:?}");
    let box_one = &rows[0];
    assert_eq!(box_one.mapped, 9);
    assert_eq!(box_one.files, 9, "the loop is left out");
    assert!(rows[1]
        .warnings
        .iter()
        .any(|w| w.contains("guessed by sound")));
    // The misc folder adds to the flat files of its machine.
    assert_eq!(rows[4].files, 5);
    // The kit file: category, samples, levels.
    let kit_path = o.presets.join("Vintage Goth Machines/Box One.toml");
    let text = std::fs::read_to_string(&kit_path).unwrap();
    assert!(kitgen::untouched(&text));
    let mut p = parse_preset(&PARAMS, &text, false);
    p.path = Some(kit_path.clone());
    assert_eq!(p.category, "Vintage: Goth Machines");
    assert!(p.tags.contains(&"vintage".to_string()));
    let kick = p.string_path("sample_kick");
    assert!(Path::new(&kick).is_file(), "{kick}");
    assert!(kick.ends_with("Kick01.wav") || kick.ends_with("Kick02.wav"));
    assert!(p.string_path("sample_war").ends_with(".wav"));
    assert_eq!(p.string_path("sample_frame"), "");
    assert_eq!(p.values[voice_param(FRAME, F_MUTE)], 1.0);
    assert!(p.values[voice_param(KICK, F_LEVEL)] < 0.0);
    // NIRUBEAT lists it in its category.
    let list = niruaudio::preset::list_user(&PARAMS, &o.presets);
    assert_eq!(list.len(), 7);
    assert!(list
        .iter()
        .any(|k| k.name == "Box One" && k.category == "Vintage: Goth Machines"));
    // The SFZ: General MIDI keys, samples relative to the SFZ file.
    let sfz_path = o.drumkits.join("Vintage Goth Machines/Box One.sfz");
    let sfz = std::fs::read_to_string(&sfz_path).unwrap();
    for key in ["key=36", "key=38", "key=39", "key=42", "key=46", "key=49"] {
        assert!(sfz.contains(key), "{key}\n{sfz}");
    }
    let dp = sfz
        .lines()
        .find_map(|l| l.strip_prefix("default_path="))
        .unwrap();
    assert!(dp.starts_with("../"), "{dp}");
    let sample = sfz.lines().find_map(|l| l.strip_prefix("sample=")).unwrap();
    assert!(sfz_path.parent().unwrap().join(dp).join(sample).is_file());
    assert!(sfz.contains("group=1\noff_by=2"));

    // Again: nothing changes.
    let again = kitgen::run(&o, &mut |_| {});
    assert!(again
        .iter()
        .all(|r| r.kit_file == Outcome::Unchanged && r.sfz == Some(Outcome::Unchanged)));
    // The owner edits one kit (or saves it from NIRUBEAT): it is kept.
    std::fs::write(&kit_path, text.replace("kick_tune = 0", "kick_tune = 3")).unwrap();
    let kept = kitgen::run(&o, &mut |_| {});
    assert_eq!(kept[0].kit_file, Outcome::Kept);
    assert!(std::fs::read_to_string(&kit_path)
        .unwrap()
        .contains("kick_tune = 3"));
    // A new sample in a machine updates only that machine's files.
    write_wav(&root.join("Goth Machines/Numbers Box/03.wav"), "crash");
    let upd = kitgen::run(&o, &mut |_| {});
    assert_eq!(upd[1].kit_file, Outcome::Updated);
    assert_eq!(upd[2].kit_file, Outcome::Unchanged);
    // A dry run writes nothing; --force replaces the edited kit.
    let dry = kitgen::run(
        &Options {
            dry: true,
            force: true,
            ..o_clone(&o)
        },
        &mut |_| {},
    );
    assert_eq!(dry[0].kit_file, Outcome::Would);
    assert!(std::fs::read_to_string(&kit_path)
        .unwrap()
        .contains("kick_tune = 3"));
    let forced = kitgen::run(
        &Options {
            force: true,
            ..o_clone(&o)
        },
        &mut |_| {},
    );
    assert_eq!(forced[0].kit_file, Outcome::Updated);
    assert_eq!(std::fs::read_to_string(&kit_path).unwrap(), text);
    let table = kitgen::table(&forced);
    assert!(table.contains("Vintage: Goth Machines\nBox One"), "{table}");
    std::fs::remove_dir_all(&base).unwrap();
}

fn o_clone(o: &Options) -> Options {
    Options {
        root: o.root.clone(),
        presets: o.presets.clone(),
        drumkits: o.drumkits.clone(),
        force: o.force,
        dry: o.dry,
        sfz: o.sfz,
    }
}

#[test]
fn set_names_and_relative_paths() {
    assert_eq!(
        kitgen::set_label("Simmons SDS5", "Simmons_sds5_kits"),
        "Kits"
    );
    assert_eq!(kitgen::set_label("Korg Electribe ER-1", "Kit 1"), "Kit 1");
    assert_eq!(kitgen::set_label("Roland TR-909", "Set2"), "Set2");
    assert_eq!(
        kitgen::set_label("Roland TR727", "different set"),
        "Different Set"
    );
    assert_eq!(
        kitgen::relative(Path::new("/h/Music/D/M"), Path::new("/h/.local/share/k/V")),
        PathBuf::from("../../../../Music/D/M")
    );
    assert_eq!(kitgen::category(""), "Vintage");
    assert_eq!(
        kitgen::folder("Goth and Coldwave"),
        "Vintage Goth and Coldwave"
    );
    assert_eq!(
        kitgen::tags("Ritual and Dark Ambient"),
        vec!["vintage", "sampled", "ritual", "dark", "ambient"]
    );
}

#[test]
fn factory_kits_carry_no_samples() {
    for t in FACTORY {
        assert!(!t.contains("[strings]"));
        assert!(parse_preset(&PARAMS, t, true).strings.is_empty());
    }
    assert_eq!(samples::STRINGS[samples::KIT_SLOT], "kit_folder");
    assert_eq!(<NiruBeat as Plugin>::preset_strings().len(), VOICES);
    for (v, &s) in <NiruBeat as Plugin>::preset_strings().iter().enumerate() {
        assert_eq!(s, v);
        assert!(samples::STRINGS[s].starts_with("sample_"));
    }
}

fn wait(what: &str, mut f: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !f() {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "{what} timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_user_kit_loads_its_samples_and_names_a_missing_file() {
    let dir = tmp("userkit");
    write_wav(&dir.join("samples/Kick.wav"), "kick");
    write_wav(&dir.join("samples/Hat.wav"), "hat");
    // A kit file next to its samples, with relative paths.
    let text = niruaudio::preset::write_full(
        &PARAMS,
        &[("name", "Mine"), ("category", "User")],
        &[
            ("sample_kick", "samples/Kick.wav"),
            ("sample_hat_closed", "samples/Hat.wav"),
            ("sample_snare", "samples/Gone.wav"),
        ],
        &PARAMS.iter().map(|p| p.default).collect::<Vec<_>>(),
    );
    let kit_path = dir.join("Mine.toml");
    std::fs::write(&kit_path, &text).unwrap();
    let mut p = parse_preset(&PARAMS, &text, false);
    p.path = Some(kit_path);
    let mut rig = Rig::new(48000.0);
    lane_on(&rig.shared, 0, KICK, &[0, 4]);
    let before = rig.shared.data_hex();
    // What the editor does when the kit is chosen.
    rig.shared.apply(&p.values, &p.name, true);
    for &s in <NiruBeat as Plugin>::preset_strings() {
        rig.shared
            .set_string(s, &p.string_path(samples::STRINGS[s]));
    }
    let shared = rig.shared.clone();
    wait("samples", || {
        rig.block(256, Transport::default(), &[], 0);
        rig.p.has_sample(KICK)
            && rig.p.has_sample(HAT_C)
            && shared.scope[samples::S_SAMPLE + SNARE].get() == 2.0
    });
    // The missing file: the snare stays synthesised, the status names it.
    assert!(!rig.p.has_sample(SNARE));
    let status = rig.shared.status.lock().unwrap().clone();
    assert!(status.contains("Gone.wav"), "{status}");
    assert_eq!(kitmake::lcd_note(&rig.shared), "2 samples, 1 missing");
    let out = rig.play_notes(&[(38, 1.0)], 0.2);
    assert!(peak(&out) > 0.05);
    // The kit never touches the patterns.
    assert_eq!(rig.shared.data_hex(), before);
    // The editor's slot shows the selected voice's sample.
    seq::set_ui(&rig.shared, HAT_C, 0);
    wait("edit slot", || {
        rig.shared.string(samples::EDIT_SLOT).ends_with("Hat.wav")
    });
    // A kit without samples (a factory kit) clears them: synth again.
    rig.preset("Ritual");
    for &s in <NiruBeat as Plugin>::preset_strings() {
        rig.shared.set_string(s, "");
    }
    wait("cleared", || {
        rig.block(256, Transport::default(), &[], 0);
        !rig.p.has_sample(KICK) && !rig.p.has_sample(HAT_C)
    });
    assert_eq!(kitmake::lcd_note(&rig.shared), "");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn make_kit_from_folder_loads_a_kit_and_leaves_the_patterns() {
    let dir = tmp("fromfolder");
    let folder = dir.join("My Machine");
    for (f, k) in [
        ("BD", "kick"),
        ("SD", "clap"),
        ("CH", "hat"),
        ("OH", "open"),
        ("Crash", "crash"),
    ] {
        write_wav(&folder.join(format!("{f}.wav")), k);
    }
    let mut rig = Rig::new(48000.0);
    lane_on(&rig.shared, 0, SNARE, &[4, 12]);
    rig.set(SWING, 30.0);
    let before = rig.shared.data_hex();
    rig.shared
        .set_string(samples::KIT_SLOT, folder.to_str().unwrap());
    let shared = rig.shared.clone();
    wait("kit", || {
        rig.block(256, Transport::default(), &[], 0);
        shared.string(samples::KIT_SLOT).is_empty()
            && rig.p.has_sample(KICK)
            && rig.p.has_sample(GONG)
    });
    assert_eq!(rig.shared.preset_name(), "My Machine");
    assert!(!rig.shared.modified());
    assert!(rig.shared.string(KICK).ends_with("BD.wav"));
    assert!(rig.shared.string(GONG).ends_with("Crash.wav"));
    assert_eq!(rig.shared.get(voice_param(WAR, F_MUTE)), 1.0);
    assert_eq!(rig.shared.get(voice_param(KICK, F_MUTE)), 0.0);
    // Patterns and their settings are left alone.
    assert_eq!(rig.shared.data_hex(), before);
    assert_eq!(rig.shared.get(SWING), 30.0);
    // The host heard the changes (automation, undo).
    let mut edits = Vec::new();
    rig.shared.take_edits(&mut edits, true);
    assert!(!edits.is_empty());
    // An empty folder: a status, nothing changes.
    let empty = dir.join("Empty");
    std::fs::create_dir_all(&empty).unwrap();
    rig.shared
        .set_string(samples::KIT_SLOT, empty.to_str().unwrap());
    wait("empty", || rig.shared.string(samples::KIT_SLOT).is_empty());
    assert!(rig.shared.status.lock().unwrap().contains("No WAV files"));
    assert_eq!(rig.shared.preset_name(), "My Machine");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_kit_button_asks_for_a_folder() {
    let shared = new_shared::<NiruBeat>();
    let r = display::KIT_BTN_R;
    let down = niruaudio::gui::editor::MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    assert!(display::mouse(
        display::KIT_BTN,
        down,
        10.0,
        10.0,
        r,
        &shared
    ));
    let (slot, _) = shared.take_folder_request().expect("a folder request");
    assert_eq!(slot, samples::KIT_SLOT);
    assert!(help::help(display::KIT_BTN, 5.0, 5.0, r, &shared).is_some());
    let spec = display::editor_spec();
    assert!(spec.widgets.iter().any(
        |w| matches!(w, niruaudio::gui::Widget::Display { id, .. } if *id == display::KIT_BTN)
    ));
}

#[test]
fn a_big_machine_gives_several_coherent_kits() {
    let mut cs = Vec::new();
    for i in 1..=6 {
        cs.push(cand(
            &format!("Kick{i}"),
            feat(0.2 + 0.05 * i as f32, -10.0, 50.0),
        ));
        cs.push(cand(
            &format!("Snare{i}"),
            feat(0.2 + 0.03 * i as f32, -12.0, 0.0),
        ));
        cs.push(cand(
            &format!("Hat_C{i}"),
            feat(0.05 + 0.01 * i as f32, -18.0, 0.0),
        ));
    }
    // A family of takes across kinds ("Elec").
    cs.push(cand("BassDrum_Elec", feat(0.4, -10.0, 50.0)));
    cs.push(cand("Sd elec_1", feat(0.3, -12.0, 0.0)));
    cs.push(cand("hh elec_cl", feat(0.06, -18.0, 0.0)));
    assert_eq!(kitmap::families(&cs), vec!["elec"]);
    assert_eq!(kitmap::depth(&cs), 7);
    // Seven takes of each kind and a family: eight kits.
    let v = kitmap::variants(&cs, 8);
    assert_eq!(v.len(), 8);
    assert_eq!(v[0].0, "");
    assert_eq!(v[1].0, "Elec");
    assert_eq!(file(&v[1].1.picks[KICK]), "BassDrum_Elec");
    assert_eq!(file(&v[1].1.picks[SNARE]), "Sd elec_1");
    assert_eq!(file(&v[1].1.picks[HAT_C]), "hh elec_cl");
    // Every kit has its own kick, snare and hat set.
    let mut cores: Vec<Vec<String>> = v
        .iter()
        .map(|(_, k)| {
            [KICK, SNARE, HAT_C]
                .iter()
                .map(|&x| file(&k.picks[x]))
                .collect()
        })
        .collect();
    cores.sort();
    cores.dedup();
    assert_eq!(cores.len(), 8);
    // The first numbered kit after the family takes the second takes.
    let r = kitmap::ranked(
        &cs.iter()
            .filter(|c| c.role == Role::Kick)
            .collect::<Vec<_>>(),
    );
    assert_eq!(file(&v[2].1.picks[KICK]), r[1].stem);
    // A small machine still gives one kit.
    assert_eq!(kitmap::variants(&cs[..3], 1).len(), 1);
}

#[test]
fn the_sfz_keeps_every_sound() {
    let mut cs = Vec::new();
    for i in 1..=70 {
        cs.push(cand(&format!("Kick{i:02}"), feat(0.3, -10.0, 50.0)));
    }
    for i in 1..=20 {
        cs.push(cand(&format!("Snare{i:02}"), feat(0.2, -12.0, 0.0)));
    }
    cs.push(cand("CH", feat(0.05, -18.0, 0.0)));
    let kit = kitmap::Kit {
        picks: kitmap::assign(&cs),
        files: cs.len(),
    };
    let map = kitmap::gm_map(&cs, &kit);
    let mut all: Vec<usize> = map.iter().flat_map(|e| e.2.clone()).collect();
    all.sort();
    assert_eq!(all, (0..cs.len()).collect::<Vec<_>>(), "every file once");
    assert!(map.iter().any(|e| e.0 == 36 && e.2.len() == 1));
    let extra: Vec<&(u8, String, Vec<usize>)> = map.iter().filter(|e| e.0 >= 84).collect();
    assert_eq!(extra.len(), 44, "keys 84 to 127");
    assert!(extra[0].1.starts_with("Kick extra"));
    // More sounds than keys: kicks share keys in turn, snares follow.
    assert!(extra.iter().any(|e| e.2.len() > 1));
    let first_snare = extra.iter().position(|e| e.1.starts_with("Snare")).unwrap();
    assert!(extra[..first_snare].iter().all(|e| e.1.starts_with("Kick")));
    // Few sounds: one key each.
    let small = &cs[..5];
    let kit = kitmap::Kit {
        picks: kitmap::assign(small),
        files: 5,
    };
    let map = kitmap::gm_map(small, &kit);
    assert!(map.iter().all(|e| e.2.len() == 1));
    assert_eq!(map.iter().map(|e| e.2.len()).sum::<usize>(), 5);
}

#[test]
fn a_voice_steps_through_samples_of_its_kind() {
    let dir = tmp("variants");
    for f in ["Kick1", "Kick2", "Kick10", "Snare", "Loop"] {
        write_wav(&dir.join(format!("{f}.wav")), "kick");
    }
    let shared = new_shared::<NiruBeat>();
    let k = |f: &str| dir.join(format!("{f}.wav")).to_string_lossy().into_owned();
    shared.set_string(KICK, &k("Kick2"));
    crate::variants::forget();
    assert_eq!(crate::variants::position(&shared, KICK), Some((2, 3)));
    assert!(crate::variants::step(&shared, KICK, 1));
    assert_eq!(shared.string(KICK), k("Kick10"));
    assert!(crate::variants::step(&shared, KICK, 1));
    assert_eq!(shared.string(KICK), k("Kick1"), "wraps around");
    assert!(crate::variants::step(&shared, KICK, -1));
    assert_eq!(shared.string(KICK), k("Kick10"));
    // The snare has no other snare; a synth voice has nothing to step.
    shared.set_string(SNARE, &k("Snare"));
    assert!(!crate::variants::step(&shared, SNARE, 1));
    assert!(!crate::variants::step(&shared, CLAP, 1));
    // The control: < and > in the voice panel, and its help line.
    seq::set_ui(&shared, KICK, 0);
    let r = display::SAMPLE_NAV_R;
    let down = niruaudio::gui::editor::MouseEvent::Down {
        button: 1,
        shift: false,
        double: false,
    };
    assert!(display::mouse(
        display::SAMPLE_NAV,
        down,
        r.w - 5.0,
        10.0,
        r,
        &shared
    ));
    assert_eq!(shared.string(KICK), k("Kick1"));
    assert!(help::help(display::SAMPLE_NAV, 5.0, 5.0, r, &shared)
        .unwrap()
        .contains('3'));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_kits_command_gives_a_big_machine_its_own_submenu() {
    let base = tmp("big");
    let root = base.join("Drum-machines");
    for i in 1..=14 {
        write_wav(&root.join(format!("Iron/Big Box/Kick{i}.wav")), "kick");
        write_wav(&root.join(format!("Iron/Big Box/Snare{i}.wav")), "clap");
        write_wav(&root.join(format!("Iron/Big Box/Hat_C{i}.wav")), "hat");
    }
    let o = Options {
        root,
        presets: base.join("presets"),
        drumkits: base.join("drumkits"),
        force: false,
        dry: false,
        sfz: true,
    };
    let rows = kitgen::run(&o, &mut |_| {});
    assert!(
        rows.len() > 1 && rows.len() <= kitgen::MAX_KITS,
        "{}",
        rows.len()
    );
    assert_eq!(rows[0].kit, "Big Box 1");
    let list = niruaudio::preset::list_user(&PARAMS, &o.presets);
    assert_eq!(list.len(), rows.len());
    assert!(list.iter().all(|k| k.category == "Vintage: Iron / Big Box"));
    assert!(o
        .presets
        .join("Vintage Iron/Big Box/Big Box 1.toml")
        .is_file());
    // One SFZ for the machine with every file.
    let sfz = std::fs::read_to_string(o.drumkits.join("Vintage Iron/Big Box.sfz")).unwrap();
    assert_eq!(sfz.matches("<region>").count(), 42);
    assert_eq!(rows.iter().filter(|r| r.sfz.is_some()).count(), 1);
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_preview_plays_through_the_plugin_output() {
    use niruaudio::plugin::{Instance, Status};
    let dir = tmp("preview");
    let f = dir.join("Kick7.wav");
    write_wav(&f, "kick");
    let shared = new_shared::<NiruBeat>();
    let mut inst: Instance<NiruBeat> = Instance::new(shared.clone());
    inst.activate(48000.0, 512);
    let mut l = vec![0.0f32; 512];
    let mut r = vec![0.0f32; 512];
    let mut run = |inst: &mut Instance<NiruBeat>| {
        l.fill(0.0);
        r.fill(0.0);
        let outs = [l.as_mut_ptr(), r.as_mut_ptr()];
        let st = unsafe {
            inst.process(
                &[],
                &outs,
                512,
                Transport::default(),
                &mut std::iter::empty(),
            )
        };
        (l.iter().fold(0.0f32, |m, v| m.max(v.abs())), st)
    };
    // Silent without notes or a preview.
    assert!(run(&mut inst).0 < 1e-4);
    shared.request_preview(f.to_str().unwrap());
    let start = std::time::Instant::now();
    let (peak, status) = loop {
        let (p, s) = run(&mut inst);
        if p > 0.05 {
            break (p, s);
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "no preview heard"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert!(peak < 1.0);
    assert_eq!(status, Status::Sound);
    assert!(shared
        .preview
        .playing
        .load(std::sync::atomic::Ordering::Acquire));
    // The variant control auditions through the same path.
    let n = shared
        .preview
        .requests
        .load(std::sync::atomic::Ordering::Relaxed);
    write_wav(&dir.join("Kick8.wav"), "kick");
    shared.set_string(KICK, f.to_str().unwrap());
    crate::variants::forget();
    assert!(crate::variants::step(&shared, KICK, 1));
    assert_eq!(
        shared
            .preview
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        n + 1
    );
    shared.stop_preview();
    let start = std::time::Instant::now();
    while shared
        .preview
        .playing
        .load(std::sync::atomic::Ordering::Acquire)
    {
        run(&mut inst);
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
    inst.deactivate();
    std::fs::remove_dir_all(&dir).unwrap();
}

/// PULSE (NIRUDAMB) imports NIRUBEAT kits through the kit's list of the
/// sample slots and voices: it must stay NIRUBEAT's.
#[test]
fn the_kit_import_knows_the_sample_slots() {
    use niruaudio::engines::beat::kitfile::{NIRUBEAT_SAMPLE_KEYS, NIRUBEAT_VOICES};
    assert_eq!(
        &crate::samples::STRINGS[..VOICES],
        &NIRUBEAT_SAMPLE_KEYS[..]
    );
    assert_eq!(&VOICE_NAMES[..], &NIRUBEAT_VOICES[..]);
}

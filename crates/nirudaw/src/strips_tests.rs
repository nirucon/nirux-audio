use super::*;
use crate::ops::History;
use crate::presetcheck as pc;

fn add(p: &mut Project, kind: TrackKind, name: &str) -> u32 {
    apply(
        p,
        &Op::AddTrack {
            kind,
            name: name.into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    p.tracks.iter().find(|t| t.name == name).unwrap().id
}

fn slot(p: &mut Project, track: u32, plugin: &str) {
    apply(
        p,
        &Op::AddSlot {
            track,
            plugin: plugin.into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    )
    .unwrap();
}

fn plugins(p: &Project, id: u32) -> Vec<String> {
    p.track(id)
        .unwrap()
        .fx
        .iter()
        .map(|s| s.plugin.clone())
        .collect()
}

#[test]
fn every_factory_strip_loads_with_all_its_plugins_and_a_description() {
    let f = factory();
    assert!(f.len() >= 22, "{} factory strips", f.len());
    for (s, d) in f.iter().zip(DEFS) {
        assert_eq!(s.fx.len(), d.fx.len(), "{}: a preset was not found", s.name);
        assert!(!s.description.is_empty(), "{}", s.name);
        assert!(s.description.len() <= 96, "{}: one line", s.name);
        assert!(CATEGORIES.contains(&s.category.as_str()), "{}", s.name);
        assert!(
            s.fx.iter().all(|x| !is_amp(&x.plugin)),
            "{}: no amp",
            s.name
        );
        for (x, fd) in s.fx.iter().zip(d.fx) {
            if fd.preset != "Init" {
                let (name, _) = crate::ui::presets::state_preset(&x.state);
                assert_eq!(name, fd.preset, "{}: {}", s.name, x.plugin);
            }
        }
    }
    for want in [
        "VOCAL CLEAN",
        "VOCAL DARK",
        "VOCAL WHISPER",
        "VOCAL SCREAM",
        "VOCAL BUS",
        "GUITAR DI",
        "GUITAR WALL L",
        "GUITAR WALL R",
        "GUITAR AMBIENT",
        "GUITAR BUS",
        "BASS DI",
        "BASS DRIVE",
        "KICK",
        "SNARE",
        "ROOM",
        "DRUM BUS",
        "PAD",
        "DRONE",
        "SYNTH LEAD",
        "REVERB RETURN",
        "DELAY RETURN",
        "MIX BUS",
    ] {
        assert!(f.iter().any(|s| s.name == want), "{want} missing");
    }
    // The walls pan apart.
    let l = f.iter().find(|s| s.name == "GUITAR WALL L").unwrap();
    let r = f.iter().find(|s| s.name == "GUITAR WALL R").unwrap();
    assert!(l.pan.unwrap() < 0.0 && r.pan.unwrap() > 0.0);
    assert!(f.iter().find(|s| s.name == "DRUM BUS").unwrap().bus);
    assert!(!f.iter().find(|s| s.name == "KICK").unwrap().bus);
}

#[test]
fn replace_keeps_the_amp_and_is_one_undo_step() {
    let mut p = Project::new("S");
    let gtr = add(&mut p, TrackKind::Audio, "GTR");
    for pl in ["nirurig", "nirucomp", "nirudist"] {
        slot(&mut p, gtr, pl);
    }
    let before = p.clone();
    let mut h = History::default();
    let s = find("GUITAR DI").unwrap();
    let a = apply_ops(&p, gtr, &s, Mode::Replace).unwrap();
    assert!(matches!(a.op, Op::Batch { .. }));
    h.apply(&mut p, &a.op).unwrap();
    assert_eq!(plugins(&p, gtr), ["nirurig", "nirueq", "nirucomp"]);
    assert_eq!(p.track(gtr).unwrap().volume_db, 0.0);
    assert!(a.say.contains("GUITAR DI"), "{}", a.say);
    // ADD keeps what is there.
    let w = find("GUITAR WALL L").unwrap();
    let a2 = apply_ops(&p, gtr, &w, Mode::Add).unwrap();
    h.apply(&mut p, &a2.op).unwrap();
    assert_eq!(
        plugins(&p, gtr),
        ["nirurig", "nirueq", "nirucomp", "nirueq", "nirucomp"]
    );
    assert!((p.track(gtr).unwrap().pan + 0.6).abs() < 1e-6);
    // One undo each.
    h.undo(&mut p).unwrap();
    assert_eq!(plugins(&p, gtr), ["nirurig", "nirueq", "nirucomp"]);
    h.undo(&mut p).unwrap();
    assert_eq!(p, before);
}

#[test]
fn sends_find_a_return_or_make_one_once() {
    let mut p = Project::new("S");
    let vox = add(&mut p, TrackKind::Audio, "VOX");
    let vox2 = add(&mut p, TrackKind::Audio, "VOX 2");
    let s = find("VOCAL CLEAN").unwrap();
    let a = apply_ops(&p, vox, &s, Mode::Replace).unwrap();
    assert_eq!(a.made.len(), 2, "a reverb and a delay return");
    apply(&mut p, &a.op).unwrap();
    let busses: Vec<&str> = p
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Bus)
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(busses, ["VERB", "DLY"]);
    let t = p.track(vox).unwrap();
    assert_eq!(t.sends.len(), 2);
    assert_eq!(t.sends[0].level_db, -16.0);
    assert_eq!(p.track(t.sends[0].to).unwrap().fx[0].plugin, "niruverb");
    // The second vocal uses the same returns; the same strip again only
    // sets the levels.
    let b = apply_ops(&p, vox2, &s, Mode::Replace).unwrap();
    assert!(b.made.is_empty());
    apply(&mut p, &b.op).unwrap();
    let again = apply_ops(&p, vox, &s, Mode::Replace).unwrap();
    apply(&mut p, &again.op).unwrap();
    assert_eq!(p.track(vox).unwrap().sends.len(), 2);
    assert_eq!(
        p.tracks.iter().filter(|t| t.kind == TrackKind::Bus).count(),
        2
    );
    // A reverb bus by another name is found by what it is.
    let mut q = Project::new("Q");
    let g = add(&mut q, TrackKind::Audio, "GTR");
    let hall = add(&mut q, TrackKind::Bus, "HALL");
    slot(&mut q, hall, "niruverb");
    let amb = find("GUITAR AMBIENT").unwrap();
    let c = apply_ops(&q, g, &amb, Mode::Replace).unwrap();
    assert_eq!(c.made.len(), 1, "only the delay is made");
    apply(&mut q, &c.op).unwrap();
    assert_eq!(q.track(g).unwrap().sends[0].to, hall);
    // A return strip on the return itself never sends to itself.
    let rr = find("REVERB RETURN").unwrap();
    let d = apply_ops(&q, hall, &rr, Mode::Replace).unwrap();
    apply(&mut q, &d.op).unwrap();
    assert!(q.track(hall).unwrap().sends.is_empty());
    assert_eq!(plugins(&q, hall), ["nirueq", "niruverb"]);
}

#[test]
fn a_saved_strip_comes_back_the_same() {
    let d = std::env::temp_dir().join(format!("nirudaw-strips-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let mut p = Project::new("S");
    let gtr = add(&mut p, TrackKind::Audio, "GTR");
    let verb = add(&mut p, TrackKind::Bus, "VERB");
    slot(&mut p, verb, "niruverb");
    for pl in ["nirurig", "nirueq", "nirucomp"] {
        slot(&mut p, gtr, pl);
    }
    let eq = p.track(gtr).unwrap().fx[1].id;
    let st = state_of("nirueq", "Doom Guitar Wall", &[]).unwrap();
    apply(&mut p, &Op::SetSlotState { id: eq, state: st }).unwrap();
    for f in [
        TrackField::Volume(-3.5),
        TrackField::Pan(0.25),
        TrackField::Color(5),
    ] {
        apply(&mut p, &Op::SetTrack { id: gtr, field: f }).unwrap();
    }
    apply(
        &mut p,
        &Op::AddSend {
            track: gtr,
            to: verb,
            level_db: -9.0,
            pre: true,
        },
    )
    .unwrap();
    let s = StripPreset::of(&p, p.track(gtr).unwrap(), " my wall ", true);
    assert_eq!(s.name, "MY WALL");
    assert_eq!(s.fx.len(), 2, "the amp is not part of a strip");
    assert_eq!(s.sends[0].to, "VERB");
    assert_eq!(s.sends[0].kind, Some(Return::Reverb));
    save_in(&d, &s).unwrap();
    let back = user_in(&d);
    assert_eq!(back.len(), 1);
    assert_eq!(back[0], s);
    assert_eq!(back[0].category, "USER");
    // Into a new project: the reverb return is made, the rest as it was.
    let mut q = Project::new("Q");
    let t = add(&mut q, TrackKind::Audio, "G2");
    let a = apply_ops(&q, t, &back[0], Mode::Replace).unwrap();
    apply(&mut q, &a.op).unwrap();
    let tt = q.track(t).unwrap();
    assert_eq!(tt.volume_db, -3.5);
    assert_eq!(tt.pan, 0.25);
    assert_eq!(tt.color, 5);
    assert_eq!(tt.fx[0].state, p.track(gtr).unwrap().fx[1].state);
    assert!(tt.sends[0].pre);
    assert_eq!(q.track(tt.sends[0].to).unwrap().name, "VERB");
    // Saved again under the same name, it replaces the file.
    save_in(&d, &s).unwrap();
    assert_eq!(user_in(&d).len(), 1);
    // An old or hand-written file without the optional parts loads.
    std::fs::write(
        d.join("BARE.json"),
        r#"{"name":"BARE","fx":[{"plugin":"nirucomp"}]}"#,
    )
    .unwrap();
    let all = user_in(&d);
    assert_eq!(all[0].name, "BARE");
    assert_eq!(all[0].category, "USER");
    assert!(all[0].volume_db.is_none());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_new_track_from_a_strip_is_one_step_and_a_bus_for_bus_strips() {
    let mut p = Project::new("S");
    let mut h = History::default();
    let (op, id, say) = new_track_ops(&p, &find("KICK").unwrap(), 8).unwrap();
    h.apply(&mut p, &op).unwrap();
    let t = p.track(id).unwrap();
    assert_eq!(t.name, "KICK");
    assert_eq!(t.kind, TrackKind::Audio);
    assert_eq!(t.fx.len(), 3);
    assert!(say.contains("KICK"));
    let (op, id, _) = new_track_ops(&p, &find("DRUM BUS").unwrap(), 8).unwrap();
    h.apply(&mut p, &op).unwrap();
    assert_eq!(p.track(id).unwrap().kind, TrackKind::Bus);
    assert_eq!(p.track(id).unwrap().name, "DRUM BUS");
    h.undo(&mut p).unwrap();
    h.undo(&mut p).unwrap();
    assert!(p.tracks.is_empty());
}

/// The signal a strip is checked with, and how far its loudness may move.
fn signal_for(s: &StripPreset) -> ((Vec<f32>, Vec<f32>), f32, &'static str) {
    let secs = 6.0;
    match s.name.as_str() {
        "VOCAL SCREAM" => (pc::voice(secs, -20.0, true), 3.0, "scream"),
        n if n.starts_with("VOCAL") => (pc::voice(secs, -20.0, false), 3.0, "voice"),
        n if n.starts_with("GUITAR") => (pc::guitar(secs, -18.0), 3.0, "guitar"),
        n if n.starts_with("BASS") => (pc::bass(secs, -18.0), 3.0, "bass"),
        "KICK" | "KICK FATSO" => (pc::hit(secs, -18.0, false), 3.0, "kick"),
        // The gate closes on the ring between hits: quieter by design.
        "SNARE" => (pc::hit(secs, -18.0, true), 8.0, "snare"),
        "ROOM" | "DRUM BUS" | "DRUM BUS FATSO" => (pc::drums(secs, -18.0), 3.5, "drums"),
        "PAD" | "DRONE" | "SYNTH LEAD" | "KEYS SHELFORD" | "DRONE IRON" | "LO-FI CASSETTE" => {
            (pc::pad(secs, -20.0), 3.0, "pad")
        }
        // Fully wet returns: a reverb or delay is meant to sound other.
        "REVERB RETURN" | "DELAY RETURN" => (pc::voice(secs, -20.0, false), 9.0, "voice"),
        _ => (pc::mix(secs, -18.0), 3.0, "mix"),
    }
}

/// Every factory strip on test signals: sound comes out, nothing clips,
/// the loudness stays within about 3 dB of the input. `--nocapture`
/// prints the table.
#[test]
fn factory_strips_keep_their_level_and_never_clip() {
    // No rack unit installed (as on CI): the outboard strips' racks pass
    // the signal dry.
    let _rack = pc::rack_roots(None);
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    for s in factory() {
        let ((l, r), tol, sig) = signal_for(&s);
        let a = pc::num(&l, &r);
        let (ol, or) = pc::render(&s.fx, &l, &r);
        let b = pc::num(&ol, &or);
        let fader = s.volume_db.unwrap_or(0.0);
        let d = b.lufs - a.lufs;
        rows.push(format!(
            "| {:<15} | {:<6} | {:>6.1} | {:>6.1} | {:>+5.1} | {:>5.1} | {:>+5.1} |",
            s.name, sig, a.lufs, b.lufs, d, b.tp, fader
        ));
        if !b.finite || b.lufs < -60.0 {
            bad.push(format!("{}: silent or broken ({:.1} LUFS)", s.name, b.lufs));
        }
        if b.peak > 0.0 || b.tp > 0.5 {
            bad.push(format!(
                "{}: clips ({:.1} dBFS, {:.1} dBTP)",
                s.name, b.peak, b.tp
            ));
        }
        if d.abs() > tol {
            bad.push(format!("{}: {:+.1} dB", s.name, d));
        }
    }
    println!("| STRIP           | SIGNAL | IN LUFS | OUT LUFS | CHANGE | OUT dBTP | FADER |");
    for r in &rows {
        println!("{r}");
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ---------------------------------------------------------------- 1.9.0 outboard

/// The strips 1.8.0 shipped, as they were then (a fingerprint of each,
/// taken before NIRURACK came in): a new strip never changes an old one.
const OLD_STRIPS: usize = 22;
const OLD_STRIPS_FNV: u64 = 0x9134_42a9_ef6d_4e69;

/// The outboard strips and the NIRURACK units they name.
const RACK_STRIPS: &[&str] = &[
    "VOCAL VINTAGE",
    "VOCAL TUBE",
    "GUITAR 610",
    "BASS MOTOWN",
    "BASS 4-710",
    "KICK FATSO",
    "DRUM BUS FATSO",
    "KEYS SHELFORD",
    "DRONE IRON",
    "LO-FI CASSETTE",
    "MIX BUS SSL",
    "MIX BUS NEVE",
];

/// The text without release numbers (x.y.z): plugin states carry the
/// nirux-audio version, which changes with every release, not the sound.
pub(crate) fn without_versions(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let mut parts = 0;
        let mut j = i;
        loop {
            let d = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j == d {
                break;
            }
            parts += 1;
            if parts < 3 && j + 1 < b.len() && b[j] == b'.' && b[j + 1].is_ascii_digit() {
                j += 1;
            } else {
                break;
            }
        }
        if parts == 3 && (start == 0 || !b[start - 1].is_ascii_digit() && b[start - 1] != b'.') {
            out.push_str("x.y.z");
            i = j;
        } else {
            let c = text[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

fn old_strips_fnv() -> u64 {
    let text: String = factory()
        .iter()
        .take(OLD_STRIPS)
        .map(|s| serde_json::to_string(s).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    pc::fnv(&without_versions(&text))
}

#[test]
fn the_strips_of_1_8_are_unchanged() {
    let f = factory();
    assert_eq!(
        &f[OLD_STRIPS - 1].name,
        "MIX BUS",
        "the old strips come first"
    );
    assert_eq!(f.len(), OLD_STRIPS + RACK_STRIPS.len());
    let h = old_strips_fnv();
    assert_eq!(h, OLD_STRIPS_FNV, "an old strip changed: {h:#x}");
}

/// The units a strip's racks name: (unit, setting).
fn rack_units(s: &StripPreset) -> Vec<(String, String)> {
    let e = crate::plugins::find("nirurack").unwrap();
    let mut v = Vec::new();
    for f in s.fx.iter().filter(|f| f.plugin == "nirurack") {
        let st = e.strings_of(&f.state);
        for k in 0..4 {
            let get = |key: String| {
                st.iter()
                    .find(|(x, _)| *x == key)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default()
            };
            let u = get(format!("s{}_unit", k + 1));
            if !u.is_empty() {
                v.push((u, get(format!("s{}_set", k + 1))));
            }
        }
    }
    v
}

#[test]
fn outboard_strips_name_real_units_and_say_which_pack_is_missing() {
    let _rack = pc::rack_roots(None);
    let f = factory();
    for name in RACK_STRIPS {
        let s = f
            .iter()
            .find(|s| s.name == *name)
            .unwrap_or_else(|| panic!("{name}"));
        assert!(
            s.fx.iter().any(|x| x.plugin == "nirurack"),
            "{name}: a rack"
        );
        assert!(
            s.fx.iter().any(|x| x.plugin != "nirurack"),
            "{name}: more than the rack, so it works without the pack"
        );
        let units = rack_units(s);
        assert!(!units.is_empty(), "{name}: the rack names its units");
        for (u, set) in &units {
            assert!(
                nirurack::catalog::UNIT_NAMES.iter().any(|(x, _)| x == u),
                "{name}: {u} is not an outboard unit"
            );
            assert!(set.starts_with(&format!("{u}--")), "{name}: {set}");
        }
        assert_eq!(s.needs_packs(), ["nirurack-outboard"], "{name}");
        assert_eq!(
            needs_note(&s.needs_packs()).as_deref(),
            Some("NEEDS PACK nirurack-outboard")
        );
        assert_eq!(
            s.bus,
            name.contains(" BUS"),
            "{name}: a bus strip makes a bus"
        );
    }
    // The old strips need nothing.
    for s in f.iter().take(OLD_STRIPS) {
        assert!(s.needs_packs().is_empty(), "{}", s.name);
    }
    // Applied without the pack, the whole chain goes on.
    let mut p = Project::new("S");
    let vox = add(&mut p, TrackKind::Audio, "VOX");
    let a = apply_ops(&p, vox, &find("VOCAL VINTAGE").unwrap(), Mode::Replace).unwrap();
    apply(&mut p, &a.op).unwrap();
    assert_eq!(plugins(&p, vox), ["nirurack", "nirueq", "nirucomp"]);
    assert!(!a.say.contains("unknown"), "{}", a.say);
}

/// Every outboard strip with the real pack (and, as CI has it, without):
/// sound, no clipping, the level within about 3 dB, the same bits twice,
/// and with the pack the rack is heard. Set NIRURACK_TEST_PACKS to a
/// folder holding nirurack-outboard/; without it the pack half is left
/// out. `--nocapture` prints the table.
#[test]
fn outboard_strips_play_with_and_without_the_pack() {
    let real = pc::real_packs();
    if real.is_none() {
        println!(
            "NIRURACK_TEST_PACKS not set: the outboard strips are checked without the pack only"
        );
    }
    let mut bad = Vec::new();
    println!(
        "| STRIP           | PACK | SIGNAL | IN LUFS | OUT LUFS | CHANGE | OUT dBTP | RACK dB |"
    );
    let mut runs = vec![None];
    if let Some(r) = real.as_deref() {
        runs.push(Some(r));
    }
    for packs in runs {
        let _rack = pc::rack_roots(packs);
        for name in RACK_STRIPS {
            let s = find(name).unwrap();
            if packs.is_some() {
                assert!(s.needs_packs().is_empty(), "{name}: {:?}", s.needs_packs());
            }
            let ((l, r), tol, sig) = signal_for(&s);
            let a = pc::num(&l, &r);
            let out = pc::render(&s.fx, &l, &r);
            let b = pc::num(&out.0, &out.1);
            let again = pc::render(&s.fx, &l, &r);
            if !pc::same(&out, &again) {
                bad.push(format!("{name}: two renders differ"));
            }
            // What the rack adds: the chain with its racks bypassed.
            let mut dry = s.fx.clone();
            for x in dry.iter_mut().filter(|x| x.plugin == "nirurack") {
                x.bypass = true;
            }
            let o2 = pc::render(&dry, &l, &r);
            let diff: Vec<f32> = out.0.iter().zip(&o2.0).map(|(x, y)| x - y).collect();
            let rack_db = pc::num(&diff, &diff).lufs - b.lufs;
            println!(
                "| {:<15} | {:<4} | {:<6} | {:>7.1} | {:>8.1} | {:>+6.1} | {:>8.1} | {:>7.1} |",
                name,
                if packs.is_some() { "yes" } else { "no" },
                sig,
                a.lufs,
                b.lufs,
                b.lufs - a.lufs,
                b.tp,
                rack_db
            );
            if !b.finite || b.lufs < -60.0 {
                bad.push(format!("{name}: silent or broken ({:.1} LUFS)", b.lufs));
            }
            if b.peak > 0.0 || b.tp > 0.5 {
                bad.push(format!(
                    "{name}: clips ({:.1} dBFS, {:.1} dBTP)",
                    b.peak, b.tp
                ));
            }
            if (b.lufs - a.lufs).abs() > tol {
                bad.push(format!("{name}: {:+.1} dB", b.lufs - a.lufs));
            }
            match packs {
                // Without the pack the rack is a wire.
                None if !pc::same(&out, &o2) => {
                    bad.push(format!("{name}: the empty rack is heard"))
                }
                // With it, the units colour the sound.
                Some(_) if rack_db < -40.0 => {
                    bad.push(format!("{name}: the rack adds nothing ({rack_db:.1} dB)"))
                }
                _ => {}
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

use super::*;
use crate::ops::History;
use crate::presetcheck as pc;
use crate::templates::TSlot;

fn add(p: &mut Project, kind: TrackKind, name: &str) -> u32 {
    let before: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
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
    p.tracks
        .iter()
        .map(|t| t.id)
        .find(|id| !before.contains(id))
        .unwrap()
}

fn audio(p: &mut Project, name: &str) -> u32 {
    add(p, TrackKind::Audio, name)
}

fn kit(name: &str) -> Kit {
    factory()
        .into_iter()
        .find(|k| k.name == name)
        .unwrap_or_else(|| panic!("kit {name}"))
}

fn role(name: &str) -> Option<&'static str> {
    let mut p = Project::new("R");
    let id = audio(&mut p, name);
    role_of(p.track(id).unwrap())
}

fn part_name(k: &Kit, rows: &[PlanRow], p: &Project, track: &str) -> Option<String> {
    let id = p.tracks.iter().find(|t| t.name == track)?.id;
    let r = rows.iter().find(|r| r.track == id)?;
    r.part.map(|i| k.parts[i].label())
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
fn every_factory_kit_is_complete() {
    let f = factory();
    let names: Vec<&str> = f.iter().map(|k| k.name.as_str()).collect();
    for want in [
        "DRUMS",
        "GUITAR PACK",
        "VOCALS",
        "BASS",
        "DOOM",
        "BLACK METAL",
        "DEATH/DOOM",
        "POST-BLACK",
        "DARK AMBIENT",
        "PAGAN/RITUAL",
        "AMBIENT",
        "DUNGEON SYNTH",
        "DUNGEON WINTER",
    ] {
        assert!(names.contains(&want), "{want} missing: {names:?}");
    }
    for k in &f {
        assert!(k.factory && !k.description.is_empty(), "{}", k.name);
        assert!(k.description.len() <= 100, "{}: one line", k.name);
        assert!(factory_defs::CATEGORIES.contains(&k.category.as_str()));
        assert!(k.balances(), "{}: balance targets", k.name);
        for pt in &k.parts {
            assert!(!pt.strip.fx.is_empty(), "{} {}", k.name, pt.role);
            for f in &pt.strip.fx {
                assert!(
                    crate::plugins::find(&f.plugin).is_some() && !f.state.is_empty(),
                    "{} {}: {}",
                    k.name,
                    pt.role,
                    f.plugin
                );
            }
            // Every part names the NIRUSMARTEQ role it starts from; genre
            // kits give it their style.
            let se = pt.smarteq.as_ref().expect("smarteq role");
            assert!(
                SMARTEQ_ROLES.iter().any(|(r, _)| *r == se.role),
                "{}",
                se.role
            );
            assert_eq!(se.style, k.style, "{} {}", k.name, pt.role);
            if let Some(b) = &pt.bus {
                assert!(
                    k.parts.iter().any(|x| x.is_bus() && x.takes(b)),
                    "{} {}: no bus part {b}",
                    k.name,
                    pt.role
                );
            }
        }
        if let Some(s) = &k.style {
            assert!(SMARTEQ_STYLES.contains(&s.as_str()), "{s}");
        }
    }
    // The band kits carve: the guitars' KIT EQ cuts lows the bass keeps.
    let doom = kit("DOOM");
    let low = |role: &str| {
        let pt = &doom.parts[doom.part_for(role).unwrap()];
        let e = crate::plugins::find("nirueq").unwrap();
        let i = e.param("lowcut_freq").unwrap();
        let mut got = 0.0;
        e.with_values(&pt.strip.fx[0].state, |v| {
            got = v[i];
            v.to_vec()
        });
        got
    };
    assert!(low("gtr_l") >= 90.0 && low("bass_di") <= 40.0);
}

#[test]
fn track_names_find_their_role_in_english_and_swedish() {
    for (n, r) in [
        ("KICK", "kick"),
        ("Kick In", "kick"),
        ("BD", "kick"),
        ("Bastrumma", "kick"),
        ("bass drum", "kick"),
        ("SNR", "snare"),
        ("Virvel", "snare"),
        ("TOM 1", "tom"),
        ("Golvtom", "tom"),
        ("OH L", "oh"),
        ("Overheads", "oh"),
        ("HH", "oh"),
        ("ROOM", "room"),
        ("Rum", "room"),
        ("BAS", "bass_di"),
        ("Bass DI", "bass_di"),
        ("Basgitarr", "bass_di"),
        ("BASS AMP", "bass_amp"),
        ("GTR L", "gtr_l"),
        ("Gitarr V", "gtr"),
        ("Gitarr vänster", "gtr_l"),
        ("GUITAR RIGHT", "gtr_r"),
        ("GIT H\u{f6}ger", "gtr_r"),
        ("GTR", "gtr"),
        ("LEAD", "gtr_lead"),
        ("SOLO GTR", "gtr_lead"),
        ("VOX", "vox_lead"),
        ("Lead vox", "vox_lead"),
        ("Sång", "vox_lead"),
        ("VOX 2", "vox_double"),
        ("VOX2", "vox_double"),
        ("Kör", "vox_double"),
        ("DBL", "vox_double"),
        ("Skrik", "vox_scream"),
        ("GROWL", "vox_scream"),
        ("Berättare", "narration"),
        ("Synth lead", "keys"),
        ("PAD", "pad"),
        ("Drone", "drone"),
        ("Ramtrumma", "frame_drum"),
        ("Shaman drum", "frame_drum"),
        ("Flöjt", "natural"),
        ("Nyckelharpa", "natural"),
        ("Skallra", "perc"),
    ] {
        assert_eq!(role(n), Some(r), "{n}");
    }
    for n in ["CLICK", "REF", "Audio 3", ""] {
        assert_eq!(role(n), None, "{n}");
    }
    // Busses and folders by their bus words; returns never.
    let mut p = Project::new("B");
    let d = add(&mut p, TrackKind::Bus, "DRUMS");
    let t = add(&mut p, TrackKind::Bus, "Trummor");
    let g = audio(&mut p, "GTR BUS");
    let v = add(&mut p, TrackKind::Bus, "VERB");
    apply(
        &mut p,
        &Op::AddSlot {
            track: v,
            plugin: "niruverb".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    )
    .unwrap();
    assert_eq!(role_of(p.track(d).unwrap()), Some("drum_bus"));
    assert_eq!(role_of(p.track(t).unwrap()), Some("drum_bus"));
    assert_eq!(role_of(p.track(g).unwrap()), Some("gtr_bus"));
    assert_eq!(role_of(p.track(v).unwrap()), None);
}

/// A band as the owner names tracks: drums, bass, guitars, vocals, a
/// pad, a click that no kit touches.
fn band() -> Project {
    let mut p = Project::new("BAND");
    for n in [
        "KICK", "SNR", "TOM 1", "OH L", "ROOM", "BAS", "BASS AMP", "GTR", "GTR", "LEAD", "VOX",
        "VOX 2", "SKRIK", "PAD", "CLICK",
    ] {
        audio(&mut p, n);
    }
    p
}

#[test]
fn a_band_kit_maps_every_track_by_name_and_leaves_the_rest() {
    let p = band();
    let k = kit("DOOM");
    let (t, words) = targets(&p, None, &[]);
    assert_eq!(words, "ALL TRACKS");
    let rows = propose(&p, &k, &t);
    assert_eq!(rows.len(), 15);
    let got = |n: &str| part_name(&k, &rows, &p, n);
    assert_eq!(got("KICK").as_deref(), Some("KICK"));
    assert_eq!(got("SNR").as_deref(), Some("SNARE"));
    assert_eq!(got("TOM 1").as_deref(), Some("TOMS"));
    assert_eq!(got("OH L").as_deref(), Some("OVERHEADS"));
    assert_eq!(got("BAS").as_deref(), Some("BASS DI"));
    assert_eq!(got("BASS AMP").as_deref(), Some("BASS DRIVE"));
    assert_eq!(got("LEAD").as_deref(), Some("GUITAR LEAD"));
    assert_eq!(got("VOX").as_deref(), Some("VOCAL DARK"));
    assert_eq!(got("VOX 2").as_deref(), Some("VOCAL DOUBLE"));
    assert_eq!(got("SKRIK").as_deref(), Some("VOCAL SCREAM"));
    assert_eq!(got("CLICK"), None, "unmatched: untouched");
    // The two plain guitars take left and right in turn.
    let g: Vec<String> = rows
        .iter()
        .filter(|r| p.track(r.track).unwrap().name == "GTR")
        .filter_map(|r| r.part.map(|i| k.parts[i].label()))
        .collect();
    assert_eq!(g, ["GUITAR WALL L", "GUITAR WALL R"]);
    // Only bus parts for busses, None first.
    let c = choices(&p, &k, rows[0].track);
    assert_eq!(c[0], None);
    assert!(c[1..].iter().all(|i| !k.parts[i.unwrap()].is_bus()));
    // The folders it would make.
    let nb = new_busses(&p, &k, &rows, Opts::default());
    let names: Vec<&str> = nb.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["DRUMS", "GUITARS", "VOCALS"]);
    assert_eq!(nb[0].members.len(), 5);
    assert!(new_busses(
        &p,
        &k,
        &rows,
        Opts {
            busses: false,
            ..Opts::default()
        }
    )
    .is_empty());
}

#[test]
fn applying_a_kit_is_one_undo_step_with_folders_returns_and_routing() {
    let mut p = band();
    let gtr = p.tracks.iter().find(|t| t.name == "LEAD").unwrap().id;
    for pl in ["nirurig", "nirudist"] {
        apply(
            &mut p,
            &Op::AddSlot {
                track: gtr,
                plugin: pl.into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        )
        .unwrap();
    }
    let before = p.clone();
    let k = kit("BLACK METAL");
    let (t, _) = targets(&p, None, &[]);
    let rows = propose(&p, &k, &t);
    let a = apply_ops(&p, &k, &rows, Opts::default()).unwrap();
    assert!(matches!(a.op, Op::Batch { .. }) && a.op.undoable());
    let mut h = History::default();
    h.apply(&mut p, &a.op).unwrap();
    assert!(a.say.contains("BLACK METAL"), "{}", a.say);
    assert_eq!(a.tracks.len(), 14 + 3, "14 tracks and 3 new busses");
    // VERB and DLY made once with the genre's reverb, three folders.
    let verb = p.tracks.iter().find(|t| t.name == "VERB").expect("VERB");
    assert_eq!(verb.fx[1].plugin, "niruverb");
    let (name, _) = crate::ui::presets::state_preset(&verb.fx[1].state);
    assert_eq!(name, "Cathedral of Ash");
    assert!(p.tracks.iter().any(|t| t.name == "DLY"));
    for f in ["DRUMS", "GUITARS", "VOCALS"] {
        let ft = p.tracks.iter().find(|t| t.name == f).expect(f);
        assert!(ft.x.folder, "{f}");
        assert!(!ft.fx.is_empty(), "{f}: its bus strip");
    }
    let drums = p.tracks.iter().find(|t| t.name == "DRUMS").unwrap().id;
    let kick = p.tracks.iter().find(|t| t.name == "KICK").unwrap();
    assert_eq!(kick.x.parent, Some(drums));
    // NIRUSMARTEQ (when built) first, then the KIT EQ; after an amp.
    let kp = plugins(&p, kick.id);
    let lead = plugins(&p, gtr);
    if has_smarteq() {
        assert_eq!(kp[0], SMARTEQ_SLUG, "NIRUSMARTEQ first");
        assert_eq!(kp[1], "nirueq", "then the KIT EQ");
        assert_eq!(lead[1], SMARTEQ_SLUG, "NIRUSMARTEQ after the amp");
        let (role, style) = smarteq_values(&kick.fx[0].state);
        assert_eq!(role, nirusmarteq::targets::ROLE_KICK);
        assert_eq!(
            style,
            nirusmarteq::targets::STYLE_BLACK_METAL,
            "the kit's genre"
        );
    } else {
        assert_eq!(kp[0], "nirueq", "the KIT EQ first");
    }
    // The amp stays first; its old effects made way.
    assert_eq!(lead[0], "nirurig");
    assert!(!lead.contains(&"nirudist".to_string()));
    // Bass is not put in a folder of one.
    let bas = p.tracks.iter().find(|t| t.name == "BAS").unwrap();
    assert!(bas.x.parent.is_none());
    // Untouched.
    let click = p.tracks.iter().find(|t| t.name == "CLICK").unwrap();
    assert!(click.fx.is_empty() && click.x.parent.is_none());
    // No NIRUSMARTEQ in this build: nothing of it.
    if !has_smarteq() {
        assert!(p
            .tracks
            .iter()
            .all(|t| t.fx.iter().all(|s| s.plugin != SMARTEQ_SLUG)));
    }
    // The same kit again: the folders and returns are found, not made.
    let (t2, _) = targets(&p, None, &[]);
    let rows2 = propose(&p, &k, &t2);
    let b = apply_ops(&p, &k, &rows2, Opts::default()).unwrap();
    assert!(b.made.is_empty(), "{:?}", b.made);
    h.apply(&mut p, &b.op).unwrap();
    assert_eq!(p.tracks.iter().filter(|t| t.name == "VERB").count(), 1);
    assert_eq!(p.tracks.iter().filter(|t| t.x.folder).count(), 3);
    // One undo each.
    h.undo(&mut p).unwrap();
    h.undo(&mut p).unwrap();
    assert_eq!(p, before);
}

#[test]
fn a_folder_of_drums_gets_the_drum_kit_and_becomes_its_bus() {
    let mut p = Project::new("F");
    let ids: Vec<u32> = ["Bastrumma", "Virvel", "OH", "Rum"]
        .iter()
        .map(|n| audio(&mut p, n))
        .collect();
    let gtr = audio(&mut p, "GTR");
    apply(
        &mut p,
        &Op::NewFolder {
            ids: ids.clone(),
            name: "TRUMMOR".into(),
            index: None,
        },
    )
    .unwrap();
    let f = p.tracks.iter().find(|t| t.x.folder).unwrap().id;
    let k = kit("DRUMS");
    let (t, words) = targets(&p, Some(f), &[]);
    assert_eq!(words, "FOLDER TRUMMOR");
    assert!(!t.contains(&gtr));
    let rows = propose(&p, &k, &t);
    assert_eq!(
        part_name(&k, &rows, &p, "TRUMMOR").as_deref(),
        Some("DRUM BUS")
    );
    assert!(new_busses(&p, &k, &rows, Opts::default()).is_empty());
    let a = apply_ops(&p, &k, &rows, Opts::default()).unwrap();
    apply(&mut p, &a.op).unwrap();
    // The shared DRUM ROOM is made; snare sends to it.
    let room = p.tracks.iter().find(|t| t.name == "DRUM ROOM").unwrap().id;
    let snare = p.track(ids[1]).unwrap();
    assert!(snare.sends.iter().any(|s| s.to == room));
    assert_eq!(p.tracks.iter().filter(|t| t.x.folder).count(), 1);
    assert!(plugins(&p, f).contains(&"nirustrip".to_string()));
    assert!(p.track(gtr).unwrap().fx.is_empty());
    // Picked tracks: only those.
    let (t2, w2) = targets(&p, None, &[ids[0], ids[1]]);
    assert_eq!(t2, vec![ids[0], ids[1]]);
    assert_eq!(w2, "2 PICKED TRACKS");
}

#[test]
fn a_changed_row_and_an_empty_plan() {
    let p = band();
    let k = kit("GUITAR PACK");
    let (t, _) = targets(&p, None, &[]);
    let mut rows = propose(&p, &k, &t);
    // Only the guitars matched.
    assert_eq!(rows.iter().filter(|r| r.part.is_some()).count(), 3);
    // The owner takes LEAD out.
    let lead = p.tracks.iter().find(|t| t.name == "LEAD").unwrap().id;
    rows.iter_mut().find(|r| r.track == lead).unwrap().part = None;
    let a = apply_ops(&p, &k, &rows, Opts::default()).unwrap();
    let mut q = p.clone();
    apply(&mut q, &a.op).unwrap();
    assert!(q.track(lead).unwrap().fx.is_empty());
    for r in rows.iter_mut() {
        r.part = None;
    }
    assert!(apply_ops(&p, &k, &rows, Opts::default()).is_err());
}

#[test]
fn a_saved_kit_comes_back_and_goes_on_another_song() {
    let d = std::env::temp_dir().join(format!("nirudaw-kits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let mut p = band();
    let k = kit("DEATH/DOOM");
    let (t, _) = targets(&p, None, &[]);
    let rows = propose(&p, &k, &t);
    let a = apply_ops(&p, &k, &rows, Opts::default()).unwrap();
    apply(&mut p, &a.op).unwrap();
    let drums = p.tracks.iter().find(|t| t.name == "DRUMS").unwrap().id;
    let mut picked = vec![drums];
    picked.extend(p.descendants(drums));
    let mine = Kit::of(&p, &picked, " my drums ");
    assert_eq!(mine.name, "MY DRUMS");
    assert_eq!(mine.parts.len(), 6);
    let kick = mine.parts.iter().find(|x| x.role == "kick").unwrap();
    assert_eq!(kick.bus.as_deref(), Some("drum_bus"));
    assert_eq!(kick.names, ["KICK"]);
    assert!(mine.parts.iter().any(|x| x.is_bus()));
    assert!(
        mine.returns.iter().any(|r| r.name == "VERB"),
        "SNARE sends to it"
    );
    save_in(&d, &mine).unwrap();
    let back = user_in(&d);
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].parts, mine.parts);
    assert_eq!(back[0].category, "USER");
    // Onto a new song with the same names: the same chains and a VERB.
    let mut q = Project::new("Q");
    for n in ["KICK", "SNR", "TOM 1", "OH L", "ROOM"] {
        audio(&mut q, n);
    }
    let (t, _) = targets(&q, None, &[]);
    let rows = propose(&q, &back[0], &t);
    let b = apply_ops(&q, &back[0], &rows, Opts::default()).unwrap();
    apply(&mut q, &b.op).unwrap();
    let qk = q.tracks.iter().find(|t| t.name == "KICK").unwrap();
    let pk = p.tracks.iter().find(|t| t.name == "KICK").unwrap();
    let st = |t: &Track| t.fx.iter().map(|s| s.state.clone()).collect::<Vec<_>>();
    assert_eq!(st(qk), st(pk));
    // The saved strip brought its NIRUSMARTEQ (DOOM, as the kit set it):
    // no second one.
    if has_smarteq() {
        let n = qk.fx.iter().filter(|s| s.plugin == SMARTEQ_SLUG).count();
        assert_eq!(n, 1, "one NIRUSMARTEQ");
        assert_eq!(
            smarteq_values(&qk.fx[0].state),
            (
                nirusmarteq::targets::ROLE_KICK,
                nirusmarteq::targets::STYLE_DOOM
            )
        );
    }
    assert!(q.tracks.iter().any(|t| t.name == "VERB"));
    assert!(q.tracks.iter().any(|t| t.x.folder && t.name == "DRUMS"));
    // A bare hand-written file loads; one with no parts is skipped.
    std::fs::write(
        d.join("BARE.json"),
        r#"{"name":"BARE","parts":[{"role":"kick","strip":{"name":"K","fx":[]}}]}"#,
    )
    .unwrap();
    std::fs::write(d.join("EMPTY.json"), r#"{"name":"EMPTY"}"#).unwrap();
    let all = user_in(&d);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].name, "BARE");
    assert!(save_in(
        &d,
        &Kit {
            parts: vec![],
            ..mine.clone()
        }
    )
    .is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn balance_moves_faders_toward_the_targets_and_keeps_the_whole() {
    let p = band();
    let k = kit("DOOM");
    let (t, _) = targets(&p, None, &[]);
    let rows = propose(&p, &k, &t);
    let id = |n: &str| p.tracks.iter().find(|t| t.name == n).unwrap().id;
    let (kick, vox, pad, snr) = (id("KICK"), id("VOX"), id("PAD"), id("SNR"));
    let avg_at = |db: f32| {
        let mut a = Avg::default();
        let lin = 10f32.powf(db / 20.0);
        for _ in 0..200 {
            a.add(lin);
        }
        a
    };
    // Kick -10, vocal -10, pad -10 (all the same), snare heard too little.
    let avg = |t: u32| {
        if t == kick || t == vox || t == pad {
            Some(avg_at(-10.0))
        } else if t == snr {
            let mut a = Avg::default();
            a.add(0.5);
            Some(a)
        } else {
            None
        }
    };
    let m = balance(&p, &k, &rows, &avg);
    // DOOM: kick 0, vocal -1, pad -9: the mean is -10/3; kick comes up,
    // the pad down, and the moves add up to about nothing.
    let mv = |t: u32| m.iter().find(|x| x.track == t).map(|x| x.to - x.from);
    assert!(mv(kick).unwrap() > 2.5, "{m:?}");
    assert!(mv(pad).unwrap() < -5.0, "{m:?}");
    assert!(mv(snr).is_none());
    assert!(mv(vox).is_some(), "{m:?}");
    let sum: f32 = m.iter().map(|x| x.to - x.from).sum();
    assert!(sum.abs() <= 1.0, "{sum}");
    let op = balance_op(&m).unwrap();
    let mut q = p.clone();
    apply(&mut q, &op).unwrap();
    let want = m.iter().find(|x| x.track == kick).unwrap().to;
    assert_eq!(q.track(kick).unwrap().volume_db, want);
    // Nothing heard: no moves.
    assert!(balance(&p, &k, &rows, &|_| None).is_empty());
}

/// NIRUSMARTEQ's role and style values in a state, and that every band
/// is off (the slot is NEUTRAL until LEARN).
fn smarteq_values(state: &str) -> (usize, usize) {
    let e = crate::plugins::find(SMARTEQ_SLUG).unwrap();
    let mut got = Vec::new();
    e.with_values(state, |v| {
        got = v.to_vec();
        v.to_vec()
    });
    for b in 1..=6 {
        let i = e.param(&format!("b{b}_type")).unwrap();
        assert_eq!(got[i], 0.0, "band {b} off until LEARN");
    }
    let (r, s) = (e.param("role").unwrap(), e.param("style").unwrap());
    (got[r] as usize, got[s] as usize)
}

#[test]
fn the_smarteq_hook_gives_the_plugins_own_role_and_style_values() {
    use nirusmarteq::targets as t;
    // Every kit role is a NIRUSMARTEQ role of the same id.
    for (r, also) in SMARTEQ_ROLES {
        let v = smarteq_role_value(r).unwrap_or_else(|| panic!("{r}"));
        assert_eq!(t::ROLE_IDS[v], *r);
        for w in *also {
            assert_eq!(smarteq_role_value(w), Some(v), "{w}");
        }
    }
    assert_eq!(smarteq_role_value("tom"), Some(t::ROLE_TOMS));
    assert_eq!(smarteq_role_value("OH"), Some(t::ROLE_OVERHEADS));
    assert_eq!(smarteq_role_value("perc"), Some(t::ROLE_PERC));
    assert_eq!(smarteq_role_value("narration"), Some(t::ROLE_NARRATION));
    assert_eq!(smarteq_role_value("bass_bus"), Some(t::ROLE_BASS_BUS));
    assert_eq!(smarteq_role_value("kazoo"), None);
    // Every kit role the factory and SAVE KIT give maps.
    for r in [
        "kick",
        "snare",
        "tom",
        "oh",
        "room",
        "drum_bus",
        "gtr_l",
        "gtr_bus",
        "vox_lead",
        "vox_scream",
        "vox_bus",
        "narration",
        "bass_di",
        "bass_bus",
        "drone",
        "pad",
        "keys",
        "frame_drum",
        "perc",
        "natural",
    ] {
        let se = smarteq_role(r).unwrap_or_else(|| panic!("{r}"));
        assert!(smarteq_role_value(se).is_some(), "{r} -> {se}");
    }
    // Every kit style is a NIRUSMARTEQ style; DEATH/DOOM is its DOOM.
    for s in SMARTEQ_STYLES {
        assert!(nirusmarteq::api::style_index(s).is_some(), "{s}");
    }
    assert_eq!(
        nirusmarteq::api::style_index("death_doom"),
        Some(t::STYLE_DOOM)
    );
    if !has_smarteq() {
        // Without the plugin in the build the hook gives nothing.
        assert!(smarteq_slot(&SmartEq {
            role: "kick".into(),
            style: None
        })
        .is_none());
    } else {
        let slot = smarteq_slot(&SmartEq {
            role: "tom".into(),
            style: Some("death_doom".into()),
        })
        .unwrap();
        assert_eq!(slot.plugin, SMARTEQ_SLUG);
        assert!(!slot.bypass);
        assert_eq!(smarteq_values(&slot.state), (t::ROLE_TOMS, t::STYLE_DOOM));
        // No style: NEUTRAL.
        let s2 = smarteq_slot(&SmartEq {
            role: "perc".into(),
            style: None,
        })
        .unwrap();
        assert_eq!(smarteq_values(&s2.state), (t::ROLE_PERC, t::STYLE_NEUTRAL));
        // Every factory kit's parts get the role and style they name.
        for k in factory() {
            for pt in &k.parts {
                let se = pt.smarteq.as_ref().unwrap();
                let sl = smarteq_slot(se).unwrap();
                let (r, st) = smarteq_values(&sl.state);
                assert_eq!(Some(r), smarteq_role_value(&se.role), "{}", k.name);
                let want = se
                    .style
                    .as_deref()
                    .map(|x| nirusmarteq::api::style_index(x).unwrap())
                    .unwrap_or(t::STYLE_NEUTRAL);
                assert_eq!(st, want, "{} {}", k.name, pt.role);
            }
        }
    }
    // The format: optional, and a part without it reads.
    let j = r#"{"role":"kick","strip":{"name":"K"},"smarteq":{"role":"kick","style":"doom"}}"#;
    let pt: KitPart = serde_json::from_str(j).unwrap();
    assert_eq!(pt.smarteq.unwrap().style.as_deref(), Some("doom"));
}

/// A stereo render.
type Audio = (Vec<f32>, Vec<f32>);

/// The test signal for a part's role and how far its level may move.
fn signal(role: &str, secs: f32) -> ((Vec<f32>, Vec<f32>), f32) {
    match role {
        "kick" | "frame_drum" => (pc::hit(secs, -18.0, false), 4.0),
        // Gates close on the ring between hits: quieter by design.
        "tom" => (pc::hit(secs, -18.0, false), 9.0),
        "snare" | "perc" => (pc::hit(secs, -18.0, true), 9.0),
        // The test signal is a whole kit: an overhead's low cut takes its
        // kick out, by design.
        "oh" => (pc::drums(secs, -18.0), 6.5),
        "room" => (pc::drums(secs, -18.0), 4.5),
        "bass_di" | "bass_amp" => (pc::bass(secs, -18.0), 4.0),
        r if r.starts_with("gtr") || r == "natural" => (pc::guitar(secs, -18.0), 4.0),
        "vox_scream" => (pc::voice(secs, -20.0, true), 4.0),
        r if r.starts_with("vox") || r == "narration" => (pc::voice(secs, -20.0, false), 4.0),
        _ => (pc::pad(secs, -20.0), 4.5),
    }
}

/// `fx` with every NIRUSTRIP on console unit 1, as the audio gate plays
/// it (`gate/config.txt`: fix nirustrip Unit 1): a new NIRUSTRIP takes a
/// unit of its own (its analog tolerances) on purpose, so two renders of
/// a factory state differ by design; with the unit held they must not.
fn pinned(fx: &[TSlot]) -> Vec<TSlot> {
    fx.iter()
        .map(|s| {
            let mut s = s.clone();
            if s.plugin == "nirustrip" {
                let e = crate::plugins::find("nirustrip").unwrap();
                let i = e.param("unit").unwrap();
                s.state = e.with_values(&s.state, |v| {
                    let mut v = v.to_vec();
                    v[i] = 1.0;
                    v
                });
            }
            s
        })
        .collect()
}

/// Every factory kit on test signals: each part (its KIT EQ and strip)
/// on its job's signal, then each bus on its members summed at their
/// faders. Sound comes out, nothing clips, the parts' levels stay sane,
/// and the same kit renders the same bits twice. `--nocapture` prints
/// the table.
#[test]
fn factory_kits_render_clean_sane_and_the_same_every_time() {
    let _rack = pc::rack_roots(None);
    let secs = 4.0;
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    for k in factory() {
        let mut outs: Vec<(usize, Audio)> = Vec::new();
        for (i, pt) in k.parts.iter().enumerate().filter(|(_, p)| !p.is_bus()) {
            let ((l, r), tol) = signal(&pt.role, secs);
            let a = pc::num(&l, &r);
            let o = pc::render(&pinned(&pt.strip.fx), &l, &r);
            let b = pc::num(&o.0, &o.1);
            let d = b.lufs - a.lufs;
            rows.push(format!(
                "| {:<12} | {:<10} | {:>6.1} | {:>6.1} | {:>+5.1} | {:>5.1} |",
                k.name, pt.role, a.lufs, b.lufs, d, b.tp
            ));
            let who = format!("{} {}", k.name, pt.role);
            if !b.finite || b.lufs < -60.0 {
                bad.push(format!("{who}: silent or broken ({:.1} LUFS)", b.lufs));
            }
            if b.peak > 0.0 || b.tp > 0.5 {
                bad.push(format!(
                    "{who}: clips ({:.1} dBFS, {:.1} dBTP)",
                    b.peak, b.tp
                ));
            }
            if d.abs() > tol {
                bad.push(format!("{who}: {d:+.1} dB"));
            }
            outs.push((i, o));
        }
        for (bi, bp) in k.parts.iter().enumerate().filter(|(_, p)| p.is_bus()) {
            let members: Vec<&(usize, Audio)> = outs
                .iter()
                .filter(|(i, _)| k.parts[*i].bus.as_deref().is_some_and(|b| bp.takes(b)))
                .collect();
            if members.is_empty() {
                bad.push(format!("{} {}: a bus with nothing in it", k.name, bp.role));
                continue;
            }
            let n = members[0].1 .0.len();
            let mut l = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            for (i, (ml, mr)) in members.iter().map(|(i, o)| (*i, (&o.0, &o.1))) {
                let g = 10f32.powf(k.parts[i].strip.volume_db.unwrap_or(0.0) / 20.0) * 0.5;
                for (o, x) in l.iter_mut().zip(ml.iter()) {
                    *o += x * g;
                }
                for (o, x) in r.iter_mut().zip(mr.iter()) {
                    *o += x * g;
                }
            }
            // The members' sum as a bus gets it (about -22 LUFS: close
            // mics and hits peak high).
            let g = 10f32.powf((-22.0 - pc::num(&l, &r).lufs) / 20.0);
            for x in l.iter_mut().chain(r.iter_mut()) {
                *x *= g;
            }
            let o = pc::render(&pinned(&bp.strip.fx), &l, &r);
            let b = pc::num(&o.0, &o.1);
            let a = pc::num(&l, &r);
            rows.push(format!(
                "| {:<12} | {:<10} | {:>6.1} | {:>6.1} | {:>+5.1} | {:>5.1} |",
                k.name,
                bp.role,
                a.lufs,
                b.lufs,
                b.lufs - a.lufs,
                b.tp
            ));
            let who = format!("{} {}", k.name, bp.role);
            if !b.finite || b.lufs < -60.0 {
                bad.push(format!("{who}: silent ({:.1} LUFS)", b.lufs));
            }
            if b.peak > 0.0 || b.tp > 0.5 {
                bad.push(format!(
                    "{who}: clips ({:.1} dBFS, {:.1} dBTP)",
                    b.peak, b.tp
                ));
            }
            if (b.lufs - a.lufs).abs() > 6.0 {
                bad.push(format!("{who}: {:+.1} dB", b.lufs - a.lufs));
            }
            // Bit for bit again.
            if bi == k.parts.len() - 1 || bp.role == "drum_bus" {
                let again = pc::render(&pinned(&bp.strip.fx), &l, &r);
                if !pc::same(&o, &again) {
                    bad.push(format!("{who}: not the same twice"));
                }
            }
        }
        // A part again, bit for bit.
        if let Some((i, o)) = outs.first() {
            let ((l, r), _) = signal(&k.parts[*i].role, secs);
            if !pc::same(o, &pc::render(&pinned(&k.parts[*i].strip.fx), &l, &r)) {
                bad.push(format!("{}: a part not the same twice", k.name));
            }
        }
    }
    println!("| KIT          | PART       | IN LUFS | OUT LUFS | CHANGE | dBTP |");
    for r in &rows {
        println!("{r}");
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// 1.21: a dungeon synth session as NIRUDDS multi-out or separate
/// instruments would name it, in English and Swedish.
fn dungeon_session() -> Project {
    let mut p = Project::new("DUNGEON");
    for n in [
        "ORGAN", "Kör", "STRINGS", "HORN", "Flöjt", "Bordun", "Timpani", "WIND", "PAD", "CLICK",
    ] {
        audio(&mut p, n);
    }
    p
}

#[test]
fn the_dungeon_synth_kits_take_their_own_words_and_make_their_crypt() {
    // The kit's own words come first; the roles elsewhere are as before.
    assert_eq!(role("ORGAN"), Some("keys"));
    assert_eq!(role("Kör"), Some("vox_double"));
    assert_eq!(role("HORN"), Some("natural"));
    assert_eq!(role("Timpani"), None);
    for (kit_name, tag, verb, verb_preset) in [
        ("DUNGEON SYNTH", "DUNGEON", "CRYPT", "The Abyss"),
        ("DUNGEON WINTER", "WINTER", "FROST", "Frozen Glacier"),
    ] {
        let mut p = dungeon_session();
        let k = kit(kit_name);
        assert_eq!(k.style.as_deref(), Some("dark_ambient"));
        let (t, _) = targets(&p, None, &[]);
        let rows = propose(&p, &k, &t);
        let got = |n: &str| part_name(&k, &rows, &p, n);
        for (track, part) in [
            ("ORGAN", "ORGAN"),
            ("Kör", "CHOIR"),
            ("STRINGS", "STRINGS"),
            ("HORN", "BRASS"),
            ("Flöjt", "LEAD"),
            ("Timpani", "DRUMS"),
            ("WIND", "ATMOS"),
            ("PAD", "STRINGS"),
        ] {
            assert_eq!(
                got(track),
                Some(format!("{tag} {part}")),
                "{kit_name}: {track}"
            );
        }
        assert_eq!(got("Bordun").as_deref(), Some("DRONE"));
        assert_eq!(got("CLICK"), None, "unmatched: untouched");
        // The bus folder, the crypt reverb and its delay, one undo step.
        let nb = new_busses(&p, &k, &rows, Opts::default());
        assert_eq!(nb.len(), 1);
        assert_eq!(nb[0].name, format!("{tag} BUS"));
        assert_eq!(nb[0].members.len(), 9);
        let before = p.clone();
        let a = apply_ops(&p, &k, &rows, Opts::default()).unwrap();
        let mut h = History::default();
        h.apply(&mut p, &a.op).unwrap();
        let v = p.tracks.iter().find(|t| t.name == verb).expect("reverb");
        let slot = v.fx.iter().find(|s| s.plugin == "niruverb").unwrap();
        let (name, _) = crate::ui::presets::state_preset(&slot.state);
        assert_eq!(name, verb_preset);
        assert!(p.tracks.iter().any(|t| t.name == format!("{verb} DLY")));
        let bus = p
            .tracks
            .iter()
            .find(|t| t.name == format!("{tag} BUS"))
            .unwrap();
        assert!(bus.x.folder && bus.fx.iter().any(|s| s.plugin == "nirutape"));
        let organ = p.tracks.iter().find(|t| t.name == "ORGAN").unwrap();
        assert_eq!(organ.x.parent, Some(bus.id));
        assert!(organ.sends.iter().any(|s| s.to == v.id), "the crypt send");
        h.undo(&mut p).unwrap();
        assert_eq!(p, before);
    }
    // A bus named for the synth takes the bus part by the kit's words.
    let mut p = Project::new("F");
    let f = add(&mut p, TrackKind::Bus, "NIRUDDS");
    let k = kit("DUNGEON SYNTH");
    let rows = propose(&p, &k, &[f]);
    assert_eq!(
        part_name(&k, &rows, &p, "NIRUDDS").as_deref(),
        Some("DUNGEON BUS")
    );
}

// 1.21
/// Every name NIRUDDS' PART OUTPUTS gives a part track finds a part of
/// both DUNGEON kits.
#[test]
fn nirudds_part_track_names_find_their_dungeon_kit_part() {
    let mut names: Vec<&str> = (0..nirudds::voices::COUNT)
        .filter_map(nirudds::voices::role_name)
        .collect();
    names.sort();
    names.dedup();
    assert!(names.len() >= 10, "{names:?}");
    for kit_name in ["DUNGEON SYNTH", "DUNGEON WINTER"] {
        let mut p = Project::new("DDS");
        for n in &names {
            audio(&mut p, n);
        }
        let k = kit(kit_name);
        let (t, _) = targets(&p, None, &[]);
        let rows = propose(&p, &k, &t);
        for n in &names {
            assert!(
                part_name(&k, &rows, &p, n).is_some(),
                "{kit_name}: {n} finds no part"
            );
        }
    }
}

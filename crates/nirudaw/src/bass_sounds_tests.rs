use super::*;
use crate::model::Project;
use crate::ops::History;
use crate::presetcheck as pc;
use niruaudio::plugin::Transport;

/// The tests that point NIRURIG at a packs folder take turns (it is one
/// for the whole process).
static PACKS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Hold NIRURIG's packs folder for a test: `root`, or an empty folder (no
/// capture installed, what CI sees).
fn packs(root: Option<&std::path::Path>) -> std::sync::MutexGuard<'static, ()> {
    let g = PACKS.lock().unwrap_or_else(|e| e.into_inner());
    let empty = std::env::temp_dir().join(format!("nirudaw-no-packs-{}", std::process::id()));
    nirurig::packs::set_packs_root(Some(root.map(|r| r.to_path_buf()).unwrap_or(empty)));
    g
}

/// The real NIRURIG packs for the tests that play the captures
/// (`NIRURIG_TEST_PACKS`: the packs folder, never in git). None: those
/// tests say so and pass.
fn real_packs() -> Option<std::path::PathBuf> {
    let d = std::path::PathBuf::from(std::env::var_os("NIRURIG_TEST_PACKS")?);
    d.join("classic-amps")
        .join("pack.toml")
        .is_file()
        .then_some(d)
}

fn render(s: &BassSound) -> (Vec<f32>, Vec<f32>) {
    render_riff(s)
}

/// Where every sound plays the riff (integrated LUFS on its fader).
const TARGET_LUFS: f32 = -20.0;
/// How far a sound may be from it.
const LEVEL_TOL: f32 = 2.0;

/// The label of choice `key` in `state` of plugin `e`.
fn choice(e: &crate::plugins::Entry, state: &str, key: &str) -> String {
    let i = e.param(key).unwrap();
    let mut x = 0.0;
    e.with_values(state, |v| {
        x = v[i];
        v.to_vec()
    });
    e.params[i].format(x)
}

#[test]
fn every_sound_is_complete() {
    let all = all();
    assert!(all.len() >= 20, "{} sounds", all.len());
    let mut names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all.len(), "two sounds share a name");
    for want in [
        "FUNERAL WALL",
        "SLUDGE PICK",
        "RICK GROWL",
        "BLACK DOOM DRIVE",
        "STONER FUZZ",
        "MOTOWN FLATS",
        "B-15 WARM",
        "POST-ROCK JAZZ",
        "FRETLESS DRONE",
        "AMBIENT SUB",
    ] {
        assert!(find(want).is_some(), "no {want}");
    }
    let bass = crate::plugins::find(crate::bass::SLUG).unwrap();
    let rig = crate::plugins::find("nirurig").unwrap();
    for s in all.iter() {
        assert!(CATEGORIES.contains(&s.category.as_str()), "{}", s.name);
        assert!(!s.description.is_empty() && !s.amp.is_empty(), "{}", s.name);
        assert!(
            s.description.len() <= 110,
            "{}: description too long",
            s.name
        );
        // NIRUBASS plays the voice, tuning and strings it says.
        let (cfg, _) = crate::bass::setup(&s.bass);
        assert_eq!(cfg.layout.tuning, s.tuning, "{}", s.name);
        assert_eq!(cfg.layout.strings, s.strings, "{}", s.name);
        let v = {
            let mut v = Vec::new();
            bass.with_values(&s.bass, |x| {
                v = x.to_vec();
                v.clone()
            });
            v
        };
        assert_eq!(
            v[bass.param("voice").unwrap()] as usize,
            s.voice,
            "{}",
            s.name
        );
        // LOW END on the low tunings, so F#0 and B0 read on small speakers.
        let low_end = v[bass.param("low_end").unwrap()];
        match s.tuning {
            Tuning::FSharp => assert!(low_end >= 35.0, "{}: LOW END {low_end}", s.name),
            Tuning::B => assert!(low_end >= 15.0, "{}: LOW END {low_end}", s.name),
            Tuning::E => assert!(low_end <= 20.0, "{}: LOW END {low_end}", s.name),
        }
        // NIRURIG names the capture it was voiced for and LEVIATHAN to
        // stand in for it.
        let strings: std::collections::HashMap<&str, String> =
            rig.strings_of(&s.rig).into_iter().collect();
        match s.captures.first() {
            Some(c) => {
                assert_eq!(&strings["pack_nam"], c, "{}", s.name);
                assert!(
                    strings["stand_in"].to_lowercase().starts_with("leviathan"),
                    "{}: {}",
                    s.name,
                    strings["stand_in"]
                );
                assert_eq!(choice(rig, &s.rig, "amp"), "NAM Capture", "{}", s.name);
            }
            None => assert_eq!(choice(rig, &s.rig, "amp"), "Leviathan", "{}", s.name),
        }
        for f in &s.fx {
            assert!(crate::plugins::find(&f.plugin).is_some(), "{}", s.name);
            assert!(!f.state.is_empty(), "{}", s.name);
        }
        assert!(
            s.chain().starts_with("NIRUBASS > NIRURIG ("),
            "{}",
            s.chain()
        );
    }
}

/// Every sound without its pack (as CI has it, LEVIATHAN standing in) and,
/// with NIRURIG_TEST_PACKS, with the captures: sound, no NaN, no clipping,
/// the level within LEVEL_TOL of TARGET_LUFS, the same bits twice, and
/// the stand-in within 3 dB of its capture. `--nocapture` prints the
/// table.
#[test]
fn sounds_render_level_matched_with_and_without_their_captures() {
    let real = real_packs();
    if real.is_none() {
        println!(
            "NIRURIG_TEST_PACKS not set: the sounds are checked with LEVIATHAN standing in only"
        );
    }
    let mut bad = Vec::new();
    println!("| SOUND              | CAPTURE | LUFS  | dBTP  | PEAK  |");
    let mut stand_in = std::collections::HashMap::new();
    let mut runs = vec![None];
    if let Some(r) = real.as_deref() {
        runs.push(Some(r));
    }
    for root in runs {
        let _p = packs(root);
        for s in all().iter() {
            let here = s.capture_here().map(str::to_string);
            if root.is_some() && !s.captures.is_empty() {
                assert!(here.is_some(), "{}: no capture installed", s.name);
            }
            if root.is_none() {
                assert_eq!(s.stands_in(), !s.captures.is_empty(), "{}", s.name);
            }
            let out = render(s);
            let n = pc::num(&out.0, &out.1);
            println!(
                "| {:<18} | {:<7} | {:>5.1} | {:>5.1} | {:>5.1} |",
                s.name,
                match (&here, s.captures.is_empty()) {
                    (_, true) => "none",
                    (Some(_), _) => "yes",
                    (None, _) => "stands",
                },
                n.lufs,
                n.tp,
                n.peak
            );
            if !n.finite {
                bad.push(format!("{}: NaN or infinity", s.name));
            }
            if n.lufs < -60.0 {
                bad.push(format!("{}: silent ({:.1} LUFS)", s.name, n.lufs));
            }
            if n.tp > -1.0 || n.peak > -1.0 {
                bad.push(format!(
                    "{}: too hot ({:.1} dBTP, {:.1} dBFS)",
                    s.name, n.tp, n.peak
                ));
            }
            if (n.lufs - TARGET_LUFS).abs() > LEVEL_TOL {
                bad.push(format!(
                    "{} ({}): {:.1} LUFS, not {TARGET_LUFS}",
                    s.name,
                    if here.is_some() {
                        "capture"
                    } else {
                        "stand-in"
                    },
                    n.lufs
                ));
            }
            match root {
                None => {
                    stand_in.insert(s.name.clone(), n.lufs);
                    if !pc::same(&out, &render(s)) {
                        bad.push(format!("{}: two renders differ", s.name));
                    }
                }
                Some(_) if here.is_some() => {
                    let d = n.lufs - stand_in[&s.name];
                    if d.abs() > 3.0 {
                        bad.push(format!("{}: the stand-in is {:+.1} dB off", s.name, -d));
                    }
                }
                _ => {}
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A tiny NAM capture that is a gain (a Linear model).
fn gain_model(g: f32) -> String {
    format!(
        r#"{{"version": "0.5.0", "architecture": "Linear", "config": {{"receptive_field": 1, "bias": false}}, "weights": [{g}], "sample_rate": 48000.0}}"#
    )
}

#[test]
fn a_missing_capture_falls_back_to_another_pack_then_to_leviathan() {
    let d = std::env::temp_dir().join(format!("nirudaw-bass-packs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    // Only the second pack FUNERAL WALL names is here.
    let noir = d.join("noir");
    std::fs::create_dir_all(noir.join("nam")).unwrap();
    std::fs::write(
        noir.join("pack.toml"),
        "name = \"Noir\"\nversion = \"1.0.0\"\nrequires = \"nirurig >= 1.0\"\n",
    )
    .unwrap();
    std::fs::write(noir.join("nam/sunn-t-reissue-doom.nam"), gain_model(1.0)).unwrap();
    let s = find("FUNERAL WALL").unwrap();
    let rig = crate::plugins::find("nirurig").unwrap();
    let pack_nam = |state: &str| -> String {
        rig.strings_of(state)
            .into_iter()
            .find(|(k, _)| *k == "pack_nam")
            .map(|x| x.1)
            .unwrap()
    };
    {
        let _p = packs(Some(&d));
        assert_eq!(s.capture_here(), Some("noir/sunn-t-reissue-doom"));
        assert!(!s.stands_in());
        assert_eq!(s.needs_note(), None);
        assert_eq!(pack_nam(&s.rig_here()), "noir/sunn-t-reissue-doom");
        // It plays the capture: NIRURIG says no stand-in.
        let mut slot = rig.instantiate(&s.rig_here(), pc::RATE, 512);
        let (mut l, mut r) = pc::bass(0.5, -18.0);
        slot.process(&mut l, &mut r, &[], Transport::default(), &[]);
        assert_eq!(
            slot.shared().scope[nirurig::engine::SC_NAM_FALLBACK].get(),
            0.0
        );
    }
    {
        // No pack at all: the first capture is kept (it comes in when the
        // pack is synced) and LEVIATHAN stands in.
        let _p = packs(None);
        assert_eq!(s.capture_here(), None);
        assert!(s.stands_in());
        assert_eq!(
            s.needs_note().as_deref(),
            Some("NEEDS PACK classic-amps: LEVIATHAN STANDS IN")
        );
        assert_eq!(pack_nam(&s.rig_here()), "classic-amps/modelt-doom");
        let mut slot = rig.instantiate(&s.rig_here(), pc::RATE, 512);
        let (mut l, mut r) = pc::bass(0.5, -18.0);
        slot.process(&mut l, &mut r, &[], Transport::default(), &[]);
        let sh = slot.shared();
        assert_eq!(sh.scope[nirurig::engine::SC_NAM_FALLBACK].get(), 1.0);
        assert_eq!(nirurig::engine::stand_in_of(sh), 6, "LEVIATHAN stands in");
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(pc::num(&l, &r).lufs > -60.0, "the stand-in is silent");
    }
    // A sound with no capture never needs a pack.
    let _p = packs(None);
    let di = find("STUDIO DI").unwrap();
    assert!(!di.stands_in() && di.needs_note().is_none());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_sound_on_a_bass_track_is_one_undo_step_with_its_return() {
    let _p = packs(None);
    let mut p = Project::new("t");
    let mut h = History::default();
    h.apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "BASS".into(),
            plugin: Some(crate::bass::SLUG.into()),
            index: None,
        },
    )
    .unwrap();
    let id = p.tracks[0].id;
    let s = find("FRETLESS DRONE").unwrap();
    let (ops, made) = chain_ops(&p, id, &s).unwrap();
    h.apply(&mut p, &Op::Batch { ops }).unwrap();
    let t = p.track(id).unwrap();
    let fx: Vec<&str> = t.fx.iter().map(|x| x.plugin.as_str()).collect();
    assert_eq!(fx, vec!["nirurig", "nirucomp"]);
    assert_eq!(t.fx[0].state, s.rig_here());
    // A reverb and a delay return made, the sends on them.
    assert_eq!(made.len(), 2);
    assert_eq!(t.sends.len(), 2);
    assert_eq!(p.tracks.len(), 3);
    assert_eq!(t.volume_db, s.volume_db);
    h.undo(&mut p).unwrap();
    assert!(p.track(id).unwrap().fx.is_empty());
    assert_eq!(p.tracks.len(), 1);
    // Not on an audio track.
    h.apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Audio,
            name: "A".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let a = p.tracks[1].id;
    assert!(chain_ops(&p, a, &s).is_err());
}

#[test]
fn the_bass_tab_may_change_voice_and_tuning_and_keeps_the_settings() {
    let s = find("FUNERAL WALL").unwrap();
    assert_eq!(s.bass_with(s.voice, s.tuning, s.strings), s.bass);
    let other = s.bass_with(6, Tuning::B, 4);
    let (cfg, _) = crate::bass::setup(&other);
    assert_eq!(cfg.layout.tuning, Tuning::B);
    assert_eq!(cfg.layout.strings, 4);
    let e = crate::plugins::find(crate::bass::SLUG).unwrap();
    let value = |st: &str, k: &str| {
        let mut out = 0.0;
        e.with_values(st, |v| {
            out = v[e.param(k).unwrap()];
            v.to_vec()
        });
        out
    };
    assert_eq!(value(&other, "voice"), 6.0);
    assert_eq!(value(&other, "low_end"), value(&s.bass, "low_end"));
    assert_eq!(value(&other, "tone"), value(&s.bass, "tone"));
}

#[test]
fn reaper_fx_chains_carry_every_plugin_and_state() {
    let d = std::env::temp_dir().join(format!("nirudaw-rfx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let files = write_reaper(&d).unwrap();
    assert_eq!(files.len(), all().len() + 1);
    let readme = std::fs::read_to_string(d.join("README.txt")).unwrap();
    for s in all().iter() {
        let text = std::fs::read_to_string(d.join(rfx_name(s))).unwrap();
        let claps: Vec<&str> = text.lines().filter(|l| l.starts_with("<CLAP ")).collect();
        assert_eq!(claps.len(), 2 + s.fx.len(), "{}", s.name);
        assert!(claps[0].contains("CLAP: NIRUBASS (NIRUX)"), "{}", claps[0]);
        assert!(claps[1].contains("CLAP: NIRURIG (NIRUX)"), "{}", claps[1]);
        // The states, base64 in each STATE block, in order.
        let mut states = Vec::new();
        let mut cur: Option<String> = None;
        for l in text.lines().map(str::trim) {
            match l {
                "<STATE" => cur = Some(String::new()),
                ">" if cur.is_some() => states.push(cur.take().unwrap()),
                _ => {
                    if let Some(c) = cur.as_mut() {
                        c.push_str(l);
                    }
                }
            }
        }
        assert_eq!(states[0], crate::rpp::base64(s.bass.as_bytes()));
        assert_eq!(states[1], crate::rpp::base64(s.rig.as_bytes()));
        assert!(!text.contains("SHOW 0"), "the chain window's lines");
        assert!(readme.contains(&s.name), "{}", s.name);
    }
    // The same files every time.
    let again: Vec<String> = all().iter().map(rfxchain).collect();
    for (s, t) in all().iter().zip(again) {
        assert_eq!(std::fs::read_to_string(d.join(rfx_name(s))).unwrap(), t);
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_riff_stays_on_the_neck_of_every_tuning() {
    for t in Tuning::ALL {
        for n in [4, 5] {
            let l = nirubass::perform::Layout::new(t, n);
            let low = l.open_key(0);
            for (at, key, vel, len) in riff(low) {
                assert!((0.0..16.0).contains(&at) && len > 0.0 && vel > 0);
                if !crate::bass::is_keyswitch(key) {
                    assert!(key >= low && key <= low + 24, "{key}");
                }
            }
        }
    }
}

// 1.12.1 bass
/// A NIRUBASS track in a fresh project (with its history).
fn bass_track() -> (Project, History, u32) {
    let mut p = Project::new("t");
    let mut h = History::default();
    h.apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "BASS".into(),
            plugin: Some(crate::bass::SLUG.into()),
            index: None,
        },
    )
    .unwrap();
    let id = p.tracks[0].id;
    (p, h, id)
}

fn add_fx(p: &mut Project, h: &mut History, track: u32, plugin: &str, index: Option<usize>) -> u32 {
    h.apply(
        p,
        &Op::AddSlot {
            track,
            plugin: plugin.into(),
            instrument: false,
            index,
            state: String::new(),
        },
    )
    .unwrap();
    let t = p.track(track).unwrap();
    t.fx[index.unwrap_or(t.fx.len() - 1)].id
}

fn plugins_of(p: &Project, track: u32) -> Vec<String> {
    p.track(track)
        .unwrap()
        .fx
        .iter()
        .map(|x| x.plugin.clone())
        .collect()
}

/// Choosing a sound on a track that has one replaces what the last sound
/// placed (marked when placed), in its place, and keeps the user's own
/// effects and sends; DI ONLY takes the chain and its sends away. Each is
/// one undo step.
#[test]
fn a_sound_replaces_only_what_the_last_sound_placed() {
    let _p = packs(None);
    let (mut p, mut h, id) = bass_track();
    let drone = find("FRETLESS DRONE").unwrap();
    let (ops, made) = chain_ops(&p, id, &drone).unwrap();
    h.apply(&mut p, &Op::Batch { ops }).unwrap();
    let t = p.track(id).unwrap().clone();
    let m =
        t.x.bass_sound
            .clone()
            .expect("NEW TRACK marks what it placed");
    assert_eq!(m.name, "FRETLESS DRONE");
    assert_eq!(m.slots, t.fx.iter().map(|x| x.id).collect::<Vec<_>>());
    assert_eq!(m.sends, made, "its two returns");
    // The user's own: a gate before the chain, a delay after it, a send
    // to a bus of their own.
    let gate = add_fx(&mut p, &mut h, id, "nirugate", Some(0));
    let delay = add_fx(&mut p, &mut h, id, "nirudelay", None);
    h.apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Bus,
            name: "MINE".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let mine = p.tracks.iter().find(|t| t.name == "MINE").unwrap().id;
    h.apply(
        &mut p,
        &Op::AddSend {
            track: id,
            to: mine,
            level_db: -6.0,
            pre: false,
        },
    )
    .unwrap();
    let wall = find("FUNERAL WALL").unwrap();
    let (op, made, say) = apply_ops(&p, id, Some(&wall)).unwrap();
    eprintln!("{say}");
    assert!(made.is_empty());
    assert!(
        say.contains("FUNERAL WALL") && say.contains("FRETLESS DRONE's"),
        "{say}"
    );
    assert!(say.contains("your 2 effects kept"), "{say}");
    let before = p.clone();
    h.apply(&mut p, &op).unwrap();
    let t = p.track(id).unwrap().clone();
    assert_eq!(
        plugins_of(&p, id),
        vec!["nirugate", "nirurig", "nirueq", "nirucomp", "nirudelay"],
        "the chain in the old one's place, the user's around it"
    );
    assert_eq!(t.fx[0].id, gate);
    assert_eq!(t.fx[4].id, delay);
    assert_eq!(t.fx[1].state, wall.rig_here());
    assert_eq!(t.instrument.as_ref().unwrap().state, wall.bass);
    let m = t.x.bass_sound.clone().unwrap();
    assert_eq!(m.name, "FUNERAL WALL");
    assert_eq!(m.slots, t.fx[1..4].iter().map(|x| x.id).collect::<Vec<_>>());
    assert!(m.sends.is_empty());
    // FRETLESS DRONE's sends went; the user's stays.
    assert_eq!(t.sends.len(), 1);
    assert_eq!(t.sends[0].to, mine);
    assert_eq!(p.tracks.len(), 4, "the returns stay for other tracks");
    // One undo step.
    h.undo(&mut p).unwrap();
    assert_eq!(p, before);
    h.redo(&mut p).unwrap();
    // Again with a sound that sends: its return is found, not made again.
    let space = all().iter().find(|s| s.sends.len() == 2).cloned().unwrap();
    let (op, made, _) = apply_ops(&p, id, Some(&space)).unwrap();
    assert!(made.is_empty(), "the reverb and delay returns are there");
    h.apply(&mut p, &op).unwrap();
    let t = p.track(id).unwrap().clone();
    assert_eq!(t.sends.len(), 3);
    assert_eq!(plugins_of(&p, id)[0], "nirugate");
    assert_eq!(plugins_of(&p, id).last().unwrap(), "nirudelay");
    // DI ONLY: NIRUBASS alone with the user's effects and send.
    let (op, _, say) = apply_ops(&p, id, None).unwrap();
    assert!(say.contains("DI ONLY"), "{say}");
    h.apply(&mut p, &op).unwrap();
    let t = p.track(id).unwrap().clone();
    assert_eq!(plugins_of(&p, id), vec!["nirugate", "nirudelay"]);
    assert_eq!(t.sends.len(), 1);
    assert!(t.x.bass_sound.is_none());
    assert_eq!(
        t.instrument.as_ref().unwrap().state,
        space.bass,
        "DI ONLY keeps NIRUBASS as it is"
    );
    // Not on another instrument.
    h.apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "SYNTH".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        },
    )
    .unwrap();
    let synth = p.tracks.iter().find(|t| t.name == "SYNTH").unwrap().id;
    assert!(apply_ops(&p, synth, Some(&wall)).is_err());
}

/// A track without the mark (made before 1.12.1): a NIRURIG first in the
/// inserts is the sound's amp (with a bass sound's effects right after
/// it); with no NIRURIG first the chain goes first, before the user's.
#[test]
fn an_unmarked_track_keeps_its_own_effects() {
    let _p = packs(None);
    let (mut p, mut h, id) = bass_track();
    let rig = add_fx(&mut p, &mut h, id, "nirurig", None);
    let comp = add_fx(&mut p, &mut h, id, "nirucomp", None);
    let delay = add_fx(&mut p, &mut h, id, "nirudelay", None);
    let t = p.track(id).unwrap();
    assert!(t.x.bass_sound.is_none());
    let (gone, at) = replaced(t);
    assert_eq!(gone, vec![rig, comp], "an old BASS track's chain");
    assert_eq!(at, 0);
    let wall = find("FUNERAL WALL").unwrap();
    let (op, _, _) = apply_ops(&p, id, Some(&wall)).unwrap();
    h.apply(&mut p, &op).unwrap();
    assert_eq!(
        plugins_of(&p, id),
        vec!["nirurig", "nirueq", "nirucomp", "nirudelay"]
    );
    assert_eq!(p.track(id).unwrap().fx[3].id, delay);
    // The user's effects only: the chain goes first.
    let (mut p, mut h, id) = bass_track();
    let eq = add_fx(&mut p, &mut h, id, "nirueq", None);
    let (gone, at) = replaced(p.track(id).unwrap());
    assert!(gone.is_empty());
    assert_eq!(at, 0);
    let (op, _, say) = apply_ops(&p, id, Some(&wall)).unwrap();
    assert!(say.contains("your effect kept"), "{say}");
    h.apply(&mut p, &op).unwrap();
    assert_eq!(
        plugins_of(&p, id),
        vec!["nirurig", "nirueq", "nirucomp", "nirueq"]
    );
    assert_eq!(p.track(id).unwrap().fx[3].id, eq, "the user's EQ after it");
    // A marked slot moved by the user: the new chain takes its place.
    let t = p.track(id).unwrap().clone();
    let marked = t.x.bass_sound.clone().unwrap().slots;
    h.apply(
        &mut p,
        &Op::MoveSlot {
            id: marked[2],
            index: 3,
        },
    )
    .unwrap();
    let (gone, at) = replaced(p.track(id).unwrap());
    assert_eq!(gone.len(), 3);
    assert_eq!(at, 0);
}

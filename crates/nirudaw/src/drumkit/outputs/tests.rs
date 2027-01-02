//! KIT OUTPUTS on NIRUDRUMS' built-in kit: the same mix through a track
//! per drum, nothing twice, lined up; one undo step. BAKE and UNBAKE of
//! the outputs: the same mix again.
use super::*;
use crate::drumkit::bake;
use crate::model::{Clip, ClipData, MidiTake, Note, Project, TrackKind};
use crate::ops::{History, Op};
use std::path::PathBuf;

pub(crate) fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "nirudaw-outs-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn midi(notes: Vec<Note>) -> Clip {
    Clip {
        id: 0,
        start: 0.0,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len: 8.0,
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

/// A NIRUDRUMS track (its built-in kit) playing kick, snare and hats.
pub(crate) fn kit_project() -> (Project, u32) {
    let mut p = Project::new("outs");
    p.master.limiter = false;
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
    let id = p.tracks.iter().find(|t| t.name == "DRUMS").unwrap().id;
    let mut n = Vec::new();
    for b in 0..8 {
        n.push(Note(
            b as f64,
            0.25,
            if b % 2 == 0 { 36 } else { 38 },
            110,
            0,
        ));
        n.push(Note(b as f64 + 0.5, 0.25, 42, 80, 0));
    }
    crate::ops::apply(
        &mut p,
        &Op::AddClip {
            track: id,
            clip: midi(n),
        },
    )
    .unwrap();
    for t in p.tracks.iter_mut() {
        std::sync::Arc::make_mut(t).arm = false;
    }
    (p, id)
}

pub(crate) fn mix(p: &Project, d: &std::path::Path) -> Vec<f32> {
    let (l, r) = crate::engine::host::render(p, d, 48000.0, 0, 48000 * 4, 480);
    l.into_iter().zip(r).flat_map(|(a, b)| [a, b]).collect()
}

pub(crate) fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |a, v| a.max(v.abs()))
}

pub(crate) fn diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
}

#[test]
fn kit_outputs_play_the_same_mix_through_a_track_per_drum() {
    let d = tmp("same");
    let (mut p, id) = kit_project();
    let t = p.track(id).unwrap();
    assert!(can(t));
    let names = outputs_of(t);
    assert!(names.len() >= 15, "{names:?}");
    let before = mix(&p, &d);
    assert!(peak(&before) > 0.05, "the kit plays");
    let again = mix(&p, &d);
    assert!(
        diff(&before, &again) < 1e-6,
        "renders are the same: {}",
        diff(&before, &again)
    );
    // SHOW ALL OUTPUTS: every output on a track.
    let op = ops_for(&p, id, None, true).unwrap();
    let mut h = History::default();
    let undo = p.clone();
    h.apply(&mut p, &op).unwrap();
    // A track per output, named after the drums, in a folder with the kit.
    let outs = existing(&p, id);
    assert_eq!(outs.len(), names.len());
    let kick = p.tracks.iter().find(|t| t.name == "KICK").unwrap();
    assert_eq!(kick.kind, TrackKind::Audio);
    assert_eq!(kick.x.aux_from.map(|a| a.out), Some(0));
    let kit = p.track(id).unwrap();
    assert!(kit.x.parent.is_some());
    assert_eq!(kick.x.parent, kit.x.parent);
    // The same sound: the drums through their tracks, none twice.
    let after = mix(&p, &d);
    assert!(
        diff(&before, &after) < 1e-3 * peak(&before).max(1.0),
        "{} vs peak {}",
        diff(&before, &after),
        peak(&before)
    );
    // The kit track alone is silent now (MAIN off), the kick track not.
    let mut only = p.clone();
    for t in only.tracks.iter_mut() {
        let t = std::sync::Arc::make_mut(t);
        t.mute = t.x.aux_from.is_some();
    }
    assert!(peak(&mix(&only, &d)) < 1e-4, "nothing twice");
    // Muting the kit track mutes its outputs.
    let mut m = p.clone();
    crate::ops::apply(
        &mut m,
        &Op::SetTrack {
            id,
            field: crate::ops::TrackField::Mute(true),
        },
    )
    .unwrap();
    assert!(peak(&mix(&m, &d)) < 1e-4);
    // Again: nothing new to make.
    assert!(ops(&p, id).is_err());
    assert!(!more(&p, id));
    // One undo step back.
    h.undo(&mut p);
    assert_eq!(p.tracks.len(), undo.tracks.len());
    assert!(existing(&p, id).is_empty());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_outputs_the_kit_says_it_uses_get_tracks() {
    let (mut p, id) = kit_project();
    let e = crate::plugins::find("nirudrums").unwrap();
    let slot = p.track(id).unwrap().instrument.clone().unwrap();
    let mut st = slot.state.clone();
    if !st.is_empty() && !st.ends_with('\n') {
        st.push('\n');
    }
    st.push_str("string.outputs_used=0,2,12\n");
    let _ = e;
    crate::ops::apply(
        &mut p,
        &Op::SetSlotState {
            id: slot.id,
            state: st,
        },
    )
    .unwrap();
    let t = p.track(id).unwrap();
    assert_eq!(used_outputs(t), [0, 2, 12]);
    let op = ops(&p, id).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    let mut outs: Vec<usize> = existing(&p, id).iter().map(|x| x.0).collect();
    outs.sort();
    assert_eq!(outs, [0, 2, 12]);
}

#[test]
fn baking_the_outputs_keeps_the_mix_and_unbake_brings_the_kit_back() {
    let d = tmp("bake");
    let (mut p, id) = kit_project();
    let before = mix(&p, &d);
    let op = ops(&p, id).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    let folder = p.track(id).unwrap().x.parent.unwrap();
    let ids = bake::targets(&p, folder);
    assert_eq!(
        ids.len(),
        existing(&p, id).len(),
        "the folder bakes its outputs"
    );
    let mut rs = Vec::new();
    for t in &ids {
        match crate::export::render_bake(&p, &d, *t, true, &mut |_| {}) {
            Ok((file, frames, start)) => rs.push(bake::Render {
                track: *t,
                file,
                frames,
                start,
            }),
            Err(e) => panic!("{e}"),
        }
    }
    let mut h = History::default();
    let op = bake::ops(&p, &rs, true).unwrap();
    let unbaked = p.clone();
    h.apply(&mut p, &op).unwrap();
    assert!(ids
        .iter()
        .all(|t| p.track(*t).unwrap().x.aux_from.is_none()));
    assert!(ids.iter().all(|t| bake::baked(p.track(*t).unwrap())));
    let baked = mix(&p, &d);
    assert!(
        diff(&before, &baked) < 2e-3 * peak(&before).max(1.0),
        "baked {} vs peak {}",
        diff(&before, &baked),
        peak(&before)
    );
    // UNBAKE: the outputs play the kit again.
    let op = bake::unbake_ops(&p, &bake::unbake_targets(&p, folder)).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    assert!(ids
        .iter()
        .all(|t| p.track(*t).unwrap().x.aux_from.is_some()));
    assert!(ids.iter().all(|t| !bake::baked(p.track(*t).unwrap())));
    assert!(diff(&before, &mix(&p, &d)) < 1e-3 * peak(&before).max(1.0));
    // And Ctrl+Z on the bake is the same.
    let mut q = unbaked.clone();
    let mut h2 = History::default();
    let op = bake::ops(&q, &rs, true).unwrap();
    h2.apply(&mut q, &op).unwrap();
    h2.undo(&mut q);
    assert_eq!(q.tracks, unbaked.tracks);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn with_lookahead_latency_the_outputs_stay_lined_up_with_the_rest() {
    use nirudrums::params as dp;
    let d = tmp("pdc");
    let (mut p, id) = kit_project();
    let slot = p.track(id).unwrap().instrument.clone().unwrap();
    let e = crate::plugins::find("nirudrums").unwrap();
    let state = e.with_values(&slot.state, |v| {
        let mut v = v.to_vec();
        v[dp::LOOKAHEAD] = 1.0;
        v
    });
    crate::ops::apply(&mut p, &Op::SetSlotState { id: slot.id, state }).unwrap();
    // The kit plays later inside the plugin; its outputs as late.
    let before = mix(&p, &d);
    let op = ops(&p, id).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    let after = mix(&p, &d);
    assert!(
        diff(&before, &after) < 1e-3 * peak(&before).max(1.0),
        "{}",
        diff(&before, &after)
    );
    let first = |x: &[f32]| x.iter().position(|v| v.abs() > 0.01);
    assert_eq!(first(&before), first(&after));
    let _ = std::fs::remove_dir_all(d);
}

/// 1.17 drums: a 1.x kit (the built-in kit here, no outputs list) gets
/// tracks only for the outputs its notes reach: kick, snare and hi-hat
/// close mics with the overheads and the room; SHOW ALL OUTPUTS makes
/// the rest in a second step. The mix stays the same either way.
#[test]
fn a_1x_kit_gets_tracks_for_the_drums_its_notes_play() {
    let d = tmp("notes");
    let (mut p, id) = kit_project();
    use nirudrums::kit as k;
    let t = p.track(id).unwrap();
    assert!(!pack_kit(t, None));
    assert_eq!(
        wanted_outputs(&p, t, None),
        [k::B_KICK, k::B_SNARE, k::B_HIHAT, k::B_OH, k::B_ROOM]
    );
    let before = mix(&p, &d);
    let op = ops(&p, id).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    let mut outs: Vec<usize> = existing(&p, id).iter().map(|x| x.0).collect();
    outs.sort();
    assert_eq!(
        outs,
        [k::B_KICK, k::B_SNARE, k::B_HIHAT, k::B_OH, k::B_ROOM]
    );
    assert!(more(&p, id), "SHOW ALL OUTPUTS has more to make");
    let after = mix(&p, &d);
    assert!(
        diff(&before, &after) < 1e-3 * peak(&before).max(1.0),
        "{} vs {}",
        diff(&before, &after),
        peak(&before)
    );
    let op = ops_for(&p, id, None, true).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    assert_eq!(
        existing(&p, id).len(),
        outputs_of(p.track(id).unwrap()).len()
    );
    assert!(!more(&p, id));
    // A kit with a kit map (a 2.0 pack) keeps its own list.
    let (mut q, qid) = kit_project();
    let slot = q.track(qid).unwrap().instrument.clone().unwrap();
    let st = crate::drumkit::set_string(&slot.state, "kitmap", "BLACK-DOOM");
    let st = crate::drumkit::set_string(&st, "outputs_used", "0,2");
    crate::ops::apply(
        &mut q,
        &Op::SetSlotState {
            id: slot.id,
            state: st,
        },
    )
    .unwrap();
    let t = q.track(qid).unwrap();
    assert!(pack_kit(t, None));
    assert_eq!(wanted_outputs(&q, t, None), [0, 2]);
    let _ = std::fs::remove_dir_all(d);
}

// 1.21
/// NIRUDDS: PART OUTPUTS makes a track per part the notes' channels
/// play, and those parts leave the main output (To Main off).
#[test]
fn nirudds_gets_a_track_per_part_it_plays() {
    let mut p = Project::new("dds");
    p.master.limiter = false;
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "DDS".into(),
            plugin: Some("nirudds".into()),
            index: None,
        },
    )
    .unwrap();
    let id = p.tracks.iter().find(|t| t.name == "DDS").unwrap().id;
    // Channels 1 and 3: parts 1 and 3.
    let n = vec![Note(0.0, 2.0, 48, 100, 0), Note(0.0, 2.0, 60, 100, 2)];
    crate::ops::apply(
        &mut p,
        &Op::AddClip {
            track: id,
            clip: midi(n),
        },
    )
    .unwrap();
    let t = p.track(id).unwrap().clone();
    assert!(can(&t));
    assert_eq!(outputs_of(&t).len(), 16);
    assert_eq!(wanted_outputs(&p, &t, None), vec![0, 2]);
    let op = ops(&p, id).unwrap();
    let mut h = History::default();
    h.apply(&mut p, &op).unwrap();
    let outs = existing(&p, id);
    let mut got: Vec<usize> = outs.iter().map(|o| o.0).collect();
    got.sort();
    assert_eq!(got, vec![0, 2]);
    let names: Vec<String> = outs
        .iter()
        .map(|o| p.track(o.1).unwrap().name.clone())
        .collect();
    // Named after what the parts play (the DUNGEON kits know the words).
    let role = |k: usize| {
        nirudds::voices::role_name(nirudds::params::PART_VOICE_DEFAULT[k])
            .unwrap()
            .to_string()
    };
    assert!(names.contains(&role(0)), "{names:?}");
    assert!(names.contains(&role(2)), "{names:?}");
    assert!(!names.iter().any(|n| n.starts_with("PART")), "{names:?}");
    // Parts 1 and 3 off the main output, part 2 still on it.
    let slot = p.track(id).unwrap().instrument.clone().unwrap();
    let e = crate::plugins::find("nirudds").unwrap();
    let main = |k: usize| {
        let i = e.param(&format!("p{k:02}_main")).unwrap();
        let mut v = 1.0;
        e.with_values(&slot.state, |x| {
            v = x[i];
            x.to_vec()
        });
        v
    };
    assert_eq!(main(1), 0.0);
    assert_eq!(main(2), 1.0);
    assert_eq!(main(3), 0.0);
}

// 1.21
/// NIRUDDS part tracks take the part's voice (ORGAN, WAR DRUMS ...), a
/// part's own sample its file name, and a second part of the same kind a
/// free name.
#[test]
fn nirudds_part_tracks_are_named_after_their_voices() {
    let mut p = Project::new("dds");
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "DDS".into(),
            plugin: Some("nirudds".into()),
            index: None,
        },
    )
    .unwrap();
    let id = p.tracks.iter().find(|t| t.name == "DDS").unwrap().id;
    let e = crate::plugins::find("nirudds").unwrap();
    let voice = |key: &str| {
        nirudds::voices::VOICES
            .iter()
            .position(|v| v.key == key)
            .unwrap() as f32
    };
    let slot = p.track(id).unwrap().instrument.clone().unwrap();
    let state = e.with_values(&slot.state, |v| {
        let mut v = v.to_vec();
        let set = |v: &mut Vec<f32>, k: &str, x: f32| v[e.param(k).unwrap()] = x;
        set(&mut v, "p01_voice", voice("crypt_organ"));
        set(&mut v, "p02_voice", voice("abyss_organ"));
        set(&mut v, "p03_voice", voice("war_drums"));
        set(&mut v, "p04_voice", nirudds::voices::USER_SAMPLE as f32);
        v
    });
    // The part's own sample (the saved state has the slot, empty).
    let mut state: String = state
        .lines()
        .filter(|l| !l.trim_start().starts_with("string.p04_sample"))
        .map(|l| format!("{l}\n"))
        .collect();
    state.push_str("string.p04_sample = \"/x/Bone Horn.sfz\"\n");
    crate::ops::apply(&mut p, &Op::SetSlotState { id: slot.id, state }).unwrap();
    let n = (0..4)
        .map(|c| Note(0.0, 2.0, 48, 100, c))
        .collect::<Vec<_>>();
    crate::ops::apply(
        &mut p,
        &Op::AddClip {
            track: id,
            clip: midi(n),
        },
    )
    .unwrap();
    let op = ops(&p, id).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    let mut outs = existing(&p, id);
    outs.sort();
    let names: Vec<String> = outs
        .iter()
        .map(|o| p.track(o.1).unwrap().name.clone())
        .collect();
    assert_eq!(names, ["ORGAN", "ORGAN 2", "WAR DRUMS", "BONE HORN"]);
}

//! 1.6.1 mod: modulators in the engine (LFO, DRIFT, FOLLOWER, STEPS).
use super::host::{pair, render, render_threads};
use super::media::write_wav_f32;
use super::rt::Cmd;
use super::tests::{audio_clip, midi_clip, op, tmp};
use crate::model::*;
use crate::modulate::{ModKind, ModTarget, Modulator, Rate, Shape};
use crate::ops::{apply, History, Op, TrackField};

fn add(p: &mut Project, kind: TrackKind, name: &str, plugin: Option<&str>) -> u32 {
    op(
        p,
        Op::AddTrack {
            kind,
            name: name.into(),
            plugin: plugin.map(|s| s.into()),
            index: None,
        },
    );
    p.tracks.iter().find(|t| t.name == name).unwrap().id
}

/// A project with a steady 0.5 on track "PAD" (and nothing else).
fn dc_project(d: &std::path::Path) -> (Project, u32) {
    let x = vec![0.5f32; 400_000];
    write_wav_f32(&d.join("media/dc.wav"), 48000, &[&x, &x]).unwrap();
    let mut p = Project::new("mods");
    p.master.limiter = false;
    let pad = add(&mut p, TrackKind::Audio, "PAD", None);
    op(
        &mut p,
        Op::SetTrack {
            id: pad,
            field: TrackField::Input(Input { audio: vec![0, 1] }),
        },
    );
    op(
        &mut p,
        Op::AddClip {
            track: pad,
            clip: audio_clip("media/dc.wav", 0.0, 400_000),
        },
    );
    (p, pad)
}

fn lfo(shape: Shape, rate: Rate) -> ModKind {
    ModKind::Lfo {
        shape,
        rate,
        phase: 0.0,
        seed: 1,
    }
}

fn target(track: u32, target: Target, depth: f32) -> ModTarget {
    ModTarget {
        track,
        target,
        depth,
    }
}

#[test]
fn an_lfo_on_a_fader_moves_it_by_its_depth() {
    let d = tmp("mod-lfo");
    let (mut p, pad) = dc_project(&d);
    // One cycle a beat (24000 frames at 120 BPM), a quarter of full
    // depth: +-6 dB.
    op(
        &mut p,
        Op::AddMod {
            kind: lfo(Shape::Sine, Rate::Beats(1.0)),
            targets: vec![target(pad, Target::Volume, 0.25)],
        },
    );
    let (l, r) = render(&p, &d, 48000.0, 0, 48_000, 512);
    let near = |a: f32, b: f32| (a - b).abs() < 2e-3;
    assert!(near(l[0], 0.5), "{}", l[0]);
    assert!(near(l[6000], 0.5 * db_to_gain(6.0)), "{}", l[6000]);
    assert!(near(l[12000], 0.5), "{}", l[12000]);
    assert!(near(l[18000], 0.5 * db_to_gain(-6.0)), "{}", l[18000]);
    assert_eq!(l, r);
    // The fader is the centre: at -6 dB the LFO swings around -6 dB.
    op(
        &mut p,
        Op::SetTrack {
            id: pad,
            field: TrackField::Volume(-6.0),
        },
    );
    let (l, _) = render(&p, &d, 48000.0, 0, 48_000, 512);
    assert!(near(l[6000], 0.5), "{}", l[6000]);
    assert!(near(l[18000], 0.5 * db_to_gain(-12.0)), "{}", l[18000]);
    let _ = std::fs::remove_dir_all(d);
}

/// A project with every kind of modulator on faders, pans, sends and a
/// plugin parameter.
fn busy(d: &std::path::Path) -> Project {
    let (mut p, pad) = dc_project(d);
    let bus = add(&mut p, TrackKind::Bus, "VERB", Some("niruverb"));
    op(
        &mut p,
        Op::AddSend {
            track: pad,
            to: bus,
            level_db: -6.0,
            pre: false,
        },
    );
    let syn = add(&mut p, TrackKind::Instrument, "SYN", Some("nirusynth"));
    op(
        &mut p,
        Op::AddClip {
            track: syn,
            clip: midi_clip(0.0, 16.0, vec![Note(0.0, 12.0, 48, 100, 0)]),
        },
    );
    let slot = p.track(syn).unwrap().instrument.as_ref().unwrap().id;
    let key = crate::plugins::find("nirusynth").unwrap().params[0].key;
    let kick = add(&mut p, TrackKind::Audio, "KICK", None);
    let x: Vec<f32> = (0..400_000)
        .map(|i| if (i / 6000) % 4 == 0 { 0.8 } else { 0.0 })
        .collect();
    write_wav_f32(&d.join("media/kick.wav"), 48000, &[&x]).unwrap();
    op(
        &mut p,
        Op::AddClip {
            track: kick,
            clip: audio_clip("media/kick.wav", 0.0, 400_000),
        },
    );
    op(
        &mut p,
        Op::AddMod {
            kind: lfo(Shape::Triangle, Rate::Hz(3.0)),
            targets: vec![
                target(pad, Target::Pan, 0.5),
                target(syn, Target::Param(slot, key.into()), 0.3),
            ],
        },
    );
    op(
        &mut p,
        Op::AddMod {
            kind: ModKind::Drift { secs: 0.5, seed: 9 },
            targets: vec![target(pad, Target::Send(0), 0.5)],
        },
    );
    op(
        &mut p,
        Op::AddMod {
            kind: ModKind::new_of("steps", 0, 0).unwrap(),
            targets: vec![target(syn, Target::Volume, 0.2)],
        },
    );
    // The pad (first in the project) ducks under the kick (after it).
    op(
        &mut p,
        Op::AddMod {
            kind: ModKind::Follower {
                source: kick,
                attack_ms: 2.0,
                release_ms: 80.0,
                gain_db: 0.0,
                invert: false,
            },
            targets: vec![target(pad, Target::Volume, -0.5)],
        },
    );
    p
}

/// The mixer side of `busy` only (no plugins): faders, pans and sends
/// moved by every kind of modulator.
fn mixer_only(d: &std::path::Path) -> Project {
    let mut p = busy(d);
    for t in p.tracks.iter_mut() {
        let t = std::sync::Arc::make_mut(t);
        t.fx.clear();
        if t.kind == TrackKind::Instrument {
            t.instrument = None;
        }
    }
    for m in p.mods.iter_mut() {
        m.targets.retain(|t| !matches!(t.target, Target::Param(..)));
    }
    p
}

#[test]
fn modulated_mixing_is_the_same_at_any_block_size() {
    let d = tmp("mod-blocks");
    let p = mixer_only(&d);
    let want = render(&p, &d, 48000.0, 0, 120_000, 256);
    assert!(want.0.iter().any(|v| v.abs() > 0.01));
    for block in [16, 32, 100, 333, 1024] {
        let got = render(&p, &d, 48000.0, 0, 120_000, block);
        assert_eq!(got, want, "block {block}");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn modulated_renders_are_the_same_every_time() {
    let d = tmp("mod-again");
    let p = busy(&d);
    let want = render(&p, &d, 48000.0, 0, 120_000, 512);
    assert!(want.0.iter().any(|v| v.abs() > 0.01));
    assert_eq!(render(&p, &d, 48000.0, 0, 120_000, 512), want, "again");
    let got = render_threads(&p, &d, 48000.0, 0, 120_000, 512, 3, |_| {});
    assert_eq!(got, want, "worker threads");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_lfo_render_from_the_middle_matches_the_same_bars_played_through() {
    let d = tmp("mod-mid");
    let (mut p, pad) = dc_project(&d);
    op(
        &mut p,
        Op::AddMod {
            kind: lfo(Shape::Sine, Rate::Beats(3.0)),
            targets: vec![target(pad, Target::Volume, 0.3)],
        },
    );
    op(
        &mut p,
        Op::AddMod {
            kind: ModKind::Drift { secs: 2.0, seed: 4 },
            targets: vec![target(pad, Target::Pan, 0.7)],
        },
    );
    let (whole, _) = render(&p, &d, 48000.0, 0, 200_000, 512);
    let (part, _) = render(&p, &d, 48000.0, 96_000, 100_000, 512);
    for k in 0..100_000 {
        assert!((whole[96_000 + k] - part[k]).abs() < 1e-5, "{k}");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_follower_ducks_the_pad_under_a_muted_kick() {
    let d = tmp("mod-duck");
    let (mut p, pad) = dc_project(&d);
    let kick = add(&mut p, TrackKind::Audio, "KICK", None);
    // The kick: 0.5 from beat 1 to beat 2, else silence.
    let x: Vec<f32> = (0..200_000)
        .map(|i| {
            if (24_000..48_000).contains(&i) {
                0.5
            } else {
                0.0
            }
        })
        .collect();
    write_wav_f32(&d.join("media/k.wav"), 48000, &[&x]).unwrap();
    op(
        &mut p,
        Op::AddClip {
            track: kick,
            clip: audio_clip("media/k.wav", 0.0, 200_000),
        },
    );
    // A ghost kick: muted, it still drives the follower.
    op(
        &mut p,
        Op::SetTrack {
            id: kick,
            field: TrackField::Mute(true),
        },
    );
    op(
        &mut p,
        Op::AddMod {
            kind: ModKind::Follower {
                source: kick,
                attack_ms: 1.0,
                release_ms: 20.0,
                gain_db: 0.0,
                invert: false,
            },
            targets: vec![target(pad, Target::Volume, -1.0)],
        },
    );
    let (l, _) = render(&p, &d, 48000.0, 0, 96_000, 256);
    // Before the kick: untouched.
    assert!((l[12_000] - 0.5).abs() < 1e-4, "{}", l[12_000]);
    // In it: a 0.5 kick reads 42/48 of full: -21 dB on the pad.
    let want = 0.5 * db_to_gain(-24.0 * (42.0 / 48.0));
    assert!((l[36_000] - want).abs() < 2e-3, "{} vs {want}", l[36_000]);
    // Well after it (20 ms release): back up.
    assert!(l[60_000] > 0.49, "{}", l[60_000]);
    // Inverted: the pad comes up only while the kick plays.
    let mut q = p.clone();
    let mut m = q.mods[0].clone();
    if let ModKind::Follower { invert, .. } = &mut m.kind {
        *invert = true;
    }
    op(&mut q, Op::SetMod { m });
    let (l, _) = render(&q, &d, 48000.0, 0, 96_000, 256);
    assert!(
        (l[12_000] - 0.5 * db_to_gain(-24.0)).abs() < 1e-3,
        "{}",
        l[12_000]
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_parameter_moves_without_changing_its_knob() {
    let d = tmp("mod-param");
    let mut p = Project::new("param");
    p.master.limiter = false;
    let syn = add(&mut p, TrackKind::Instrument, "SYN", Some("nirusynth"));
    op(
        &mut p,
        Op::AddClip {
            track: syn,
            clip: midi_clip(0.0, 16.0, vec![Note(0.0, 12.0, 52, 100, 0)]),
        },
    );
    let slot = p.track(syn).unwrap().instrument.as_ref().unwrap().id;
    let e = crate::plugins::find("nirusynth").unwrap();
    let (i, info) = e
        .params
        .iter()
        .enumerate()
        .find(|(_, x)| x.key.contains("cut"))
        .unwrap_or((0, &e.params[0]));
    let plain = render(&p, &d, 48000.0, 0, 48_000, 256);
    op(
        &mut p,
        Op::AddMod {
            kind: lfo(Shape::Square, Rate::Hz(4.0)),
            targets: vec![target(syn, Target::Param(slot, info.key.into()), 0.6)],
        },
    );
    let moved = render(&p, &d, 48000.0, 0, 48_000, 256);
    assert_ne!(plain, moved, "{} moved nothing", info.key);
    // Played live: the stored value (the knob, the saved state) stays.
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    let before = host.slots.get(&slot).unwrap().shared.get(i);
    host.send(Cmd::Play);
    let n = 256;
    let (mut a, mut b, mut c, mut x) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    for _ in 0..200 {
        rt.process(&[], [&mut a, &mut b, &mut c, &mut x]);
        host.collect();
    }
    let after = host.slots.get(&slot).unwrap().shared.get(i);
    assert_eq!(before, after);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn no_modulator_leaves_a_render_as_it_was() {
    let d = tmp("mod-none");
    let (mut p, pad) = dc_project(&d);
    let want = render(&p, &d, 48000.0, 0, 30_000, 256);
    // A modulator that is off, or has no target, is not there.
    op(
        &mut p,
        Op::AddMod {
            kind: lfo(Shape::Sine, Rate::Hz(2.0)),
            targets: vec![],
        },
    );
    assert_eq!(render(&p, &d, 48000.0, 0, 30_000, 256), want);
    let mut m = p.mods[0].clone();
    m.targets.push(target(pad, Target::Volume, 1.0));
    m.on = false;
    op(&mut p, Op::SetMod { m });
    assert_eq!(render(&p, &d, 48000.0, 0, 30_000, 256), want);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_circle_through_a_follower_is_refused() {
    let mut p = Project::new("circle");
    let a = add(&mut p, TrackKind::Audio, "A", None);
    let bus = add(&mut p, TrackKind::Bus, "B", None);
    op(
        &mut p,
        Op::AddSend {
            track: a,
            to: bus,
            level_db: 0.0,
            pre: false,
        },
    );
    let follow = |source| ModKind::Follower {
        source,
        attack_ms: 5.0,
        release_ms: 50.0,
        gain_db: 0.0,
        invert: false,
    };
    // A follows the bus it feeds: a circle.
    let e = apply(
        &mut p.clone(),
        &Op::AddMod {
            kind: follow(bus),
            targets: vec![target(a, Target::Volume, -0.5)],
        },
    );
    assert!(e.is_err());
    // Itself: refused.
    assert!(apply(
        &mut p.clone(),
        &Op::AddMod {
            kind: follow(a),
            targets: vec![target(a, Target::Volume, -0.5)],
        },
    )
    .is_err());
    // The bus following A is fine; a send from the bus back would close
    // the circle and is refused then.
    op(
        &mut p,
        Op::AddMod {
            kind: follow(a),
            targets: vec![target(bus, Target::Volume, -0.5)],
        },
    );
    let c = add(&mut p, TrackKind::Bus, "C", None);
    op(
        &mut p,
        Op::AddMod {
            kind: follow(c),
            targets: vec![target(a, Target::Pan, 0.5)],
        },
    );
    assert!(apply(
        &mut p.clone(),
        &Op::AddSend {
            track: bus,
            to: c,
            level_db: 0.0,
            pre: false,
        },
    )
    .is_err());
    // Deleting the followed track takes its follower with it.
    op(&mut p, Op::RemoveTrack { id: c });
    assert_eq!(p.mods.len(), 1);
}

#[test]
fn modulators_save_load_and_undo() {
    let mut p = Project::new("save");
    let a = add(&mut p, TrackKind::Audio, "A", None);
    let mut h = History::default();
    h.apply(
        &mut p,
        &Op::AddMod {
            kind: lfo(Shape::Smooth, Rate::Beats(16.0)),
            targets: vec![target(a, Target::Volume, 0.2)],
        },
    )
    .unwrap();
    assert_eq!(p.mods.len(), 1);
    assert_eq!(p.mods[0].name, "LFO 1");
    let json = serde_json::to_string(&p).unwrap();
    let back: Project = serde_json::from_str(&json).unwrap();
    assert_eq!(back.mods, p.mods);
    let mut m: Modulator = p.mods[0].clone();
    m.name = "BREATH".into();
    h.apply(&mut p, &Op::SetMod { m }).unwrap();
    assert_eq!(p.mods[0].name, "BREATH");
    h.undo(&mut p);
    assert_eq!(p.mods[0].name, "LFO 1");
    h.undo(&mut p);
    assert!(p.mods.is_empty());
    // A project without modulators saves as before (no "mods" key) and
    // an old one loads with none.
    let json = serde_json::to_string(&p).unwrap();
    assert!(!json.contains("\"mods\""));
    let old: Project = serde_json::from_str(&json).unwrap();
    assert!(old.mods.is_empty());
}

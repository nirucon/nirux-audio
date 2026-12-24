//! 1.6.1 STUDIO: sidechain keys, VCA faders, cue mixes, the monitor
//! section and modulators together.
use super::host::{pair, render, render_threads, Host};
use super::media::write_wav_f32;
use super::monitor::MonitorCmd;
use super::rt::{Cmd, Rt};
use super::tests::{audio_clip, op, tmp};
use crate::cues::CueField;
use crate::model::*;
use crate::modulate::{ModKind, ModTarget, Rate, Shape};
use crate::ops::{apply, Op, TrackField};

fn add(p: &mut Project, kind: TrackKind, name: &str) -> u32 {
    op(
        p,
        Op::AddTrack {
            kind,
            name: name.into(),
            plugin: None,
            index: None,
        },
    );
    p.tracks.iter().find(|t| t.name == name).unwrap().id
}

/// Audio tracks `names`, each playing a steady 0.5 (a noise burst for
/// "KICK"), no limiter.
fn project(d: &std::path::Path, names: &[&str]) -> (Project, Vec<u32>) {
    write_wav_f32(&d.join("media/c.wav"), 48000, &[&vec![0.5f32; 200_000]]).unwrap();
    let kick: Vec<f32> = (0..200_000)
        .map(|i| {
            if (i / 6000) % 2 == 0 {
                0.8 * (i as f32 * 0.013).sin()
            } else {
                0.0
            }
        })
        .collect();
    write_wav_f32(&d.join("media/k.wav"), 48000, &[&kick]).unwrap();
    let mut p = Project::new("studio");
    p.master.limiter = false;
    let mut ids = Vec::new();
    for n in names {
        let id = add(&mut p, TrackKind::Audio, n);
        let file = if *n == "KICK" {
            "media/k.wav"
        } else {
            "media/c.wav"
        };
        op(
            &mut p,
            Op::AddClip {
                track: id,
                clip: audio_clip(file, 0.0, 200_000),
            },
        );
        ids.push(id);
    }
    (p, ids)
}

fn comp(p: &mut Project, track: u32) -> u32 {
    op(
        p,
        Op::AddSlot {
            track,
            plugin: "nirucomp".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    p.track(track).unwrap().fx.last().unwrap().id
}

fn follower(source: u32) -> ModKind {
    ModKind::Follower {
        source,
        attack_ms: 5.0,
        release_ms: 50.0,
        gain_db: 0.0,
        invert: false,
    }
}

fn target(track: u32) -> ModTarget {
    ModTarget {
        track,
        target: Target::Volume,
        depth: -0.5,
    }
}

/// Play `blocks` blocks of 256 live: (main left, CUE 1 left).
fn play(rt: &mut Rt, host: &mut Host, blocks: usize) -> (Vec<f32>, Vec<f32>) {
    let n = 256;
    let (mut main, mut cue1) = (Vec::new(), Vec::new());
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut bufs: Vec<(Vec<f32>, Vec<f32>)> =
        (0..5).map(|_| (vec![0.0; n], vec![0.0; n])).collect();
    for _ in 0..blocks {
        {
            let mut it = bufs.iter_mut();
            let mut aux: niruio::multi::Aux =
                std::array::from_fn(|_| it.next().map(|(a, b)| (&mut a[..], &mut b[..])));
            rt.process_aux(&[], [&mut l, &mut r, &mut c, &mut e], &mut aux);
        }
        main.extend_from_slice(&l);
        cue1.extend_from_slice(&c);
        host.collect();
    }
    (main, cue1)
}

#[test]
fn a_vca_moves_the_main_mix_and_never_the_headphones() {
    let d = tmp("studio-vca-cue");
    let (mut p, ids) = project(&d, &["GTR"]);
    let a = ids[0];
    op(
        &mut p,
        Op::SetCueMix {
            cue: 0,
            field: CueField::Track { id: a, db: -6.0 },
        },
    );
    op(
        &mut p,
        Op::SetCueMix {
            cue: 0,
            field: CueField::On(true),
        },
    );
    op(
        &mut p,
        Op::NewVca {
            name: "ALL".into(),
            members: vec![a],
        },
    );
    let v = p.tracks.last().unwrap().id;
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let (main0, cue0) = play(&mut rt, &mut host, 60);
    let (m0, c0) = (*main0.last().unwrap(), *cue0.last().unwrap());
    assert!(m0 > 0.0 && c0 > 0.0);
    // The VCA down 12 dB: the main mix follows, the cue does not.
    op(
        &mut p,
        Op::SetTrack {
            id: v,
            field: TrackField::Volume(-12.0),
        },
    );
    host.sync(&p, &d);
    let (main1, cue1) = play(&mut rt, &mut host, 60);
    let db = 20.0 * (main1.last().unwrap() / m0).log10();
    assert!((db + 12.0).abs() < 0.01, "{db}");
    assert!((cue1.last().unwrap() - c0).abs() < 1e-6);
    // The VCA muted: the main mix is silent, the headphones keep playing
    // (like a send before the fader).
    op(
        &mut p,
        Op::SetTrack {
            id: v,
            field: TrackField::Mute(true),
        },
    );
    host.sync(&p, &d);
    let (main2, cue2) = play(&mut rt, &mut host, 60);
    assert_eq!(*main2.last().unwrap(), 0.0);
    assert!((cue2.last().unwrap() - c0).abs() < 1e-6);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn copy_main_mix_takes_the_vca_and_a_vca_is_no_cue_channel() {
    let mut p = Project::new("copy");
    let a = add(&mut p, TrackKind::Audio, "A");
    let b = add(&mut p, TrackKind::Audio, "B");
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Volume(-3.0),
        },
    );
    op(
        &mut p,
        Op::NewVca {
            name: "V".into(),
            members: vec![a],
        },
    );
    let v = p.tracks.last().unwrap().id;
    op(
        &mut p,
        Op::SetTrack {
            id: v,
            field: TrackField::Volume(-6.0),
        },
    );
    op(
        &mut p,
        Op::SetCueMix {
            cue: 0,
            field: CueField::CopyMain,
        },
    );
    let c = &p.cues[0];
    assert_eq!(c.level(a).unwrap().0, -9.0);
    assert_eq!(c.level(b).unwrap().0, 0.0);
    assert!(c.level(v).is_none(), "a VCA has no cue level");
    // A muted VCA: its tracks copy as silent.
    op(
        &mut p,
        Op::SetTrack {
            id: v,
            field: TrackField::Mute(true),
        },
    );
    op(
        &mut p,
        Op::SetCueMix {
            cue: 0,
            field: CueField::CopyMain,
        },
    );
    assert!(p.cues[0].level(a).is_none(), "silent: out of the cue");
    // A VCA's fader in a cue view: refused with words, not ignored.
    let e = apply(
        &mut p.clone(),
        &Op::SetCueMix {
            cue: 0,
            field: CueField::Track { id: v, db: -3.0 },
        },
    );
    assert!(e.unwrap_err().contains("VCA"));
}

#[test]
fn a_vca_can_neither_be_modulated_nor_followed() {
    let mut p = Project::new("vcamod");
    let a = add(&mut p, TrackKind::Audio, "A");
    op(
        &mut p,
        Op::NewVca {
            name: "V".into(),
            members: vec![a],
        },
    );
    let v = p.tracks.last().unwrap().id;
    let lfo = ModKind::Lfo {
        shape: Shape::Sine,
        rate: Rate::Hz(1.0),
        phase: 0.0,
        seed: 1,
    };
    let e = apply(
        &mut p.clone(),
        &Op::AddMod {
            kind: lfo,
            targets: vec![target(v)],
        },
    );
    assert!(e.unwrap_err().contains("VCA"));
    let e = apply(
        &mut p.clone(),
        &Op::AddMod {
            kind: follower(v),
            targets: vec![target(a)],
        },
    );
    assert!(e.unwrap_err().contains("VCA"));
}

#[test]
fn a_circle_through_a_key_and_a_follower_is_refused_either_way() {
    // A keys B's compressor; a follower of B moving A closes a circle.
    let mut p = Project::new("keyfollow");
    let a = add(&mut p, TrackKind::Audio, "A");
    let b = add(&mut p, TrackKind::Audio, "B");
    let cb = comp(&mut p, b);
    let mut q = p.clone();
    op(
        &mut q,
        Op::SetKey {
            slot: cb,
            from: Some(a),
        },
    );
    let e = apply(
        &mut q.clone(),
        &Op::AddMod {
            kind: follower(b),
            targets: vec![target(a)],
        },
    );
    assert!(e.is_err(), "follower after the key");
    // The other way round: the follower first, then the key.
    let mut q = p.clone();
    op(
        &mut q,
        Op::AddMod {
            kind: follower(b),
            targets: vec![target(a)],
        },
    );
    let e = apply(
        &mut q.clone(),
        &Op::SetKey {
            slot: cb,
            from: Some(a),
        },
    );
    assert!(e.is_err(), "key after the follower");
}

#[test]
fn keys_and_followers_share_one_order_and_render_the_same_threaded() {
    let d = tmp("studio-order");
    // PAD first, then the KICK that keys PAD's compressor; a follower of
    // the KICK moves the BASS (after the kick in the order too).
    let (mut p, ids) = project(&d, &["PAD", "BASS", "KICK"]);
    let (pad, bass, kick) = (ids[0], ids[1], ids[2]);
    let cp = comp(&mut p, pad);
    // A second plugin, so the worker threads have two tracks to share.
    comp(&mut p, bass);
    op(
        &mut p,
        Op::SetKey {
            slot: cp,
            from: Some(kick),
        },
    );
    op(
        &mut p,
        Op::AddMod {
            kind: follower(kick),
            targets: vec![target(bass)],
        },
    );
    // The engine's order (`program::compile` uses the same).
    let order = crate::modulate::reorder(&p, &[0, 1, 2]);
    let at = |id: u32| {
        let i = p.track_index(id).unwrap();
        order.iter().position(|&k| k == i).unwrap()
    };
    assert!(at(kick) < at(pad), "the key before the keyed track");
    assert!(
        at(kick) < at(bass),
        "the followed track before the moved one"
    );
    let one = render(&p, &d, 48000.0, 0, 48000, 256);
    let again = render(&p, &d, 48000.0, 0, 48000, 256);
    assert_eq!(one, again);
    let threaded = render_threads(&p, &d, 48000.0, 0, 48000, 256, 3, |_| {});
    assert_eq!(one, threaded);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn everything_on_never_allocates() {
    let d = tmp("studio-alloc");
    let (mut p, ids) = project(&d, &["PAD", "BASS", "KICK"]);
    let (pad, bass, kick) = (ids[0], ids[1], ids[2]);
    let cp = comp(&mut p, pad);
    op(
        &mut p,
        Op::SetKey {
            slot: cp,
            from: Some(kick),
        },
    );
    op(
        &mut p,
        Op::NewVca {
            name: "V".into(),
            members: vec![pad, bass],
        },
    );
    let v = p.tracks.last().unwrap().id;
    op(
        &mut p,
        Op::SetLane {
            track: v,
            lane: Lane {
                target: Target::Volume,
                points: vec![(0.0, -3.0), (8.0, 0.0)],
                on: true,
            },
        },
    );
    op(
        &mut p,
        Op::AddMod {
            kind: follower(kick),
            targets: vec![target(bass)],
        },
    );
    op(
        &mut p,
        Op::AddMod {
            kind: ModKind::Lfo {
                shape: Shape::Sine,
                rate: Rate::Beats(1.0),
                phase: 0.0,
                seed: 1,
            },
            targets: vec![target(pad)],
        },
    );
    for k in 0..4 {
        for &t in &ids {
            op(
                &mut p,
                Op::SetCueMix {
                    cue: k,
                    field: CueField::Track { id: t, db: -3.0 },
                },
            );
        }
        op(
            &mut p,
            Op::SetCueMix {
                cue: k,
                field: CueField::On(true),
            },
        );
    }
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    host.send(Cmd::Monitor(MonitorCmd {
        mono: true,
        phone: true,
        dim: true,
        speaker: 1,
        ..MonitorCmd::default()
    }));
    let _ = play(&mut rt, &mut host, 10);
    let n = 256;
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut bufs: Vec<(Vec<f32>, Vec<f32>)> =
        (0..5).map(|_| (vec![0.0; n], vec![0.0; n])).collect();
    let before = crate::alloc_count::this_thread();
    for _ in 0..200 {
        let mut it = bufs.iter_mut();
        let mut aux: niruio::multi::Aux =
            std::array::from_fn(|_| it.next().map(|(a, b)| (&mut a[..], &mut b[..])));
        rt.process_aux(&[], [&mut l, &mut r, &mut c, &mut e], &mut aux);
    }
    let after = crate::alloc_count::this_thread();
    assert_eq!(after - before, 0);
    host.collect();
    let _ = std::fs::remove_dir_all(d);
}

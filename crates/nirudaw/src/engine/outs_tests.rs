//! 1.6.1 outs: cue mixes and the monitor section on the audio thread.
use super::host::{pair, render, render_with, Host};
use super::media::write_wav_f32;
use super::monitor::MonitorCmd;
use super::rt::{Cmd, Rt};
use super::tests::{audio_clip, op, tmp};
use crate::cues::CueField;
use crate::model::*;
use crate::ops::{Op, TrackField};

/// A constant 0.5 on one audio track at -20 dB, and a bus.
fn project(dir: &std::path::Path) -> (Project, u32) {
    write_wav_f32(&dir.join("media/c.wav"), 48000, &[&vec![0.5f32; 200_000]]).unwrap();
    let mut p = Project::new("cues");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "GTR".into(),
            plugin: None,
            index: None,
        },
    );
    let a = p.tracks[0].id;
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/c.wav", 0.0, 200_000),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Volume(-20.0),
        },
    );
    (p, a)
}

fn cue(p: &mut Project, cue: u8, f: CueField) {
    op(p, Op::SetCueMix { cue, field: f });
}

struct Run {
    main: Vec<f32>,
    cue1: Vec<f32>,
    aux: Vec<Vec<f32>>,
}

/// Play `blocks` blocks of 256 on a live engine, with every aux pair
/// connected.
fn play(rt: &mut Rt, host: &mut Host, blocks: usize) -> Run {
    let n = 256;
    let mut out = Run {
        main: Vec::new(),
        cue1: Vec::new(),
        aux: vec![Vec::new(); 5],
    };
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut bufs: Vec<(Vec<f32>, Vec<f32>)> =
        (0..5).map(|_| (vec![0.0; n], vec![0.0; n])).collect();
    for _ in 0..blocks {
        for b in bufs.iter_mut() {
            b.0.fill(0.0);
            b.1.fill(0.0);
        }
        {
            let mut it = bufs.iter_mut();
            let mut aux: niruio::multi::Aux =
                std::array::from_fn(|_| it.next().map(|(a, b)| (&mut a[..], &mut b[..])));
            rt.process_aux(&[], [&mut l, &mut r, &mut c, &mut e], &mut aux);
        }
        out.main.extend_from_slice(&l);
        out.cue1.extend_from_slice(&c);
        for (k, b) in bufs.iter().enumerate() {
            out.aux[k].extend_from_slice(&b.0);
        }
        host.collect();
    }
    out
}

fn last(v: &[f32]) -> f32 {
    *v.last().unwrap()
}

fn db(a: f32, b: f32) -> f32 {
    20.0 * (a / b).abs().log10()
}

#[test]
fn a_cue_mix_plays_the_signal_before_the_fader_at_its_own_level() {
    let d = tmp("cue1");
    let (mut p, a) = project(&d);
    cue(&mut p, 0, CueField::Track { id: a, db: -6.0 });
    cue(&mut p, 0, CueField::On(true));
    cue(&mut p, 2, CueField::Track { id: a, db: 0.0 });
    cue(&mut p, 2, CueField::On(true));
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let o = play(&mut rt, &mut host, 100);
    // Main -20 dB, CUE 1 -6 dB, CUE 3 (aux pair 1) 0 dB: of the same
    // signal before the fader.
    assert!(last(&o.main) > 0.0);
    assert!((db(last(&o.cue1), last(&o.main)) - 14.0).abs() < 0.01);
    assert!((db(last(&o.aux[1]), last(&o.main)) - 20.0).abs() < 0.01);
    // CUE 2 is not on: its pair stays silent.
    assert!(o.aux[0].iter().all(|x| *x == 0.0));
    // The main fader does not move the cues.
    let before = last(&o.cue1);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Volume(-40.0),
        },
    );
    host.sync(&p, &d);
    let o = play(&mut rt, &mut host, 50);
    assert!((last(&o.cue1) - before).abs() < 1e-6);
    assert!((db(last(&o.cue1), last(&o.main)) - 34.0).abs() < 0.01);
    // Muted: out of the cues too.
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Mute(true),
        },
    );
    host.sync(&p, &d);
    let o = play(&mut rt, &mut host, 50);
    assert_eq!(last(&o.cue1), 0.0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn without_a_cue_mix_the_cue_outputs_carry_the_main_mix_as_before() {
    let d = tmp("cue0");
    let (mut p, a) = project(&d);
    // A cue that is set up but off changes nothing.
    cue(&mut p, 0, CueField::Track { id: a, db: 6.0 });
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let o = play(&mut rt, &mut host, 40);
    assert_eq!(o.main, o.cue1);
    assert!(o.aux.iter().all(|v| v.iter().all(|x| *x == 0.0)));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn renders_ignore_the_cue_mixes_and_the_monitor() {
    let d = tmp("cuer");
    let (plain, a) = project(&d);
    let want = render(&plain, &d, 48000.0, 0, 50_000, 256);
    let mut p = plain.clone();
    cue(&mut p, 0, CueField::CopyMain);
    cue(&mut p, 1, CueField::Track { id: a, db: 3.0 });
    cue(&mut p, 1, CueField::On(true));
    let got = render_with(&p, &d, 48000.0, 0, 50_000, 256, |h| {
        h.send(Cmd::Monitor(MonitorCmd {
            mono: true,
            dim: true,
            mute: false,
            phone: true,
            speaker: 0,
            dim_gain: 0.1,
            trims: [0.5, 1.0, 1.0],
            // 1.20 listen: nor LISTEN.
            listen: crate::outs::Listen::Crossfeed,
            ..MonitorCmd::default()
        }))
    });
    assert_eq!(got, want);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_monitor_dims_sums_and_switches_speakers_on_the_device_only() {
    let d = tmp("mon");
    let (p, _) = project(&d);
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let plain = play(&mut rt, &mut host, 40);
    let lvl = last(&plain.main);
    host.send(Cmd::Monitor(MonitorCmd {
        dim: true,
        dim_gain: db_to_gain(-20.0),
        ..MonitorCmd::default()
    }));
    let o = play(&mut rt, &mut host, 100);
    assert!((db(last(&o.main), lvl) + 20.0).abs() < 1e-3);
    // The headphones (CUE 1 carries the mix) are not dimmed.
    assert!((last(&o.cue1) - lvl).abs() < 1e-6);
    // Speakers B at -6 dB: on aux pair 3, the main outputs silent.
    host.send(Cmd::Monitor(MonitorCmd {
        speaker: 1,
        trims: [1.0, db_to_gain(-6.0), 1.0],
        ..MonitorCmd::default()
    }));
    let o = play(&mut rt, &mut host, 100);
    assert_eq!(last(&o.main), 0.0);
    assert!((db(last(&o.aux[3]), lvl) + 6.0).abs() < 1e-3);
    assert!(o.aux[4].iter().all(|x| *x == 0.0));
    // Back to neutral: exactly as before.
    host.send(Cmd::Monitor(MonitorCmd::default()));
    let _ = play(&mut rt, &mut host, 100);
    let o = play(&mut rt, &mut host, 10);
    assert_eq!(last(&o.main), lvl);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_correlation_is_measured_while_playing() {
    let d = tmp("corr");
    let (p, _) = project(&d);
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    assert_eq!(host.status.correlation.get(), super::rt::NO_CORRELATION);
    host.send(Cmd::Play);
    let _ = play(&mut rt, &mut host, 100);
    // One mono clip panned centre: fully correlated.
    assert!(host.status.correlation.get() > 0.99);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn cue_mixes_and_the_monitor_never_allocate() {
    let d = tmp("cuealloc");
    let (mut p, a) = project(&d);
    for k in 0..4 {
        cue(&mut p, k, CueField::Track { id: a, db: -3.0 });
        cue(&mut p, k, CueField::On(true));
    }
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let _ = play(&mut rt, &mut host, 5);
    let n = 256;
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut bufs: Vec<(Vec<f32>, Vec<f32>)> =
        (0..5).map(|_| (vec![0.0; n], vec![0.0; n])).collect();
    host.send(Cmd::Monitor(MonitorCmd {
        mono: true,
        phone: true,
        dim: true,
        speaker: 2,
        listen: crate::outs::Listen::Mid,
        ..MonitorCmd::default()
    }));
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

#[test]
fn a_muted_track_fades_out_of_a_cue_and_back_in() {
    let d = tmp("cuemute");
    let (mut p, a) = project(&d);
    cue(&mut p, 0, CueField::Track { id: a, db: 0.0 });
    cue(&mut p, 0, CueField::On(true));
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let o = play(&mut rt, &mut host, 40);
    let full = last(&o.cue1);
    assert!(full > 0.1);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Mute(true),
        },
    );
    host.sync(&p, &d);
    let o = play(&mut rt, &mut host, 20);
    // No jump: each step is a small part of the level, then silence.
    let mut prev = full;
    for x in &o.cue1 {
        assert!((x - prev).abs() < full * 0.05, "{prev} to {x}");
        prev = *x;
    }
    assert_eq!(last(&o.cue1), 0.0);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Mute(false),
        },
    );
    host.sync(&p, &d);
    let o = play(&mut rt, &mut host, 20);
    assert!(o.cue1[0].abs() < full * 0.05);
    assert!((last(&o.cue1) - full).abs() < 1e-6);
}

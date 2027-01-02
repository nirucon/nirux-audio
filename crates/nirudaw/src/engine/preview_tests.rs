//! 1.19 browse: the media explorer's preview in the engine: its level,
//! a loop that waits for its bar, and a preview heard through a track.
use super::host::pair;
use super::rt::{Cmd, PreviewOpts, Rt};
use super::tests::{op, tmp};
use crate::model::*;
use crate::ops::{Op, TrackField};
use niruaudio::preview::Clip;

fn main_out(rt: &mut Rt, host: &mut super::host::Host, blocks: usize) -> Vec<f32> {
    let n = 480;
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut out = Vec::with_capacity(blocks * n);
    for _ in 0..blocks {
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        out.extend_from_slice(&l);
        host.collect();
    }
    out
}

fn dc(n: usize, v: f32) -> Box<Clip> {
    Box::new(Clip {
        l: vec![v; n],
        r: vec![v; n],
    })
}

fn project() -> (Project, u32) {
    let mut p = Project::new("preview");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "A".into(),
            plugin: None,
            index: None,
        },
    );
    let id = p.tracks[0].id;
    (p, id)
}

#[test]
fn the_preview_level_follows_the_volume() {
    let d = tmp("pv-level");
    let (p, _) = project();
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Preview(Some(dc(4800, 0.5))));
    let a = main_out(&mut rt, &mut host, 5);
    host.send(Cmd::PreviewOpts(PreviewOpts {
        gain: 0.5,
        ..Default::default()
    }));
    host.send(Cmd::Preview(Some(dc(4800, 0.5))));
    let b = main_out(&mut rt, &mut host, 5);
    assert!((a[100] - 0.5).abs() < 1e-4, "{}", a[100]);
    assert!((b[100] - 0.25).abs() < 1e-4, "{}", b[100]);
    // It ends (not a loop): 4800 frames, ten blocks.
    main_out(&mut rt, &mut host, 5);
    let c = main_out(&mut rt, &mut host, 20);
    assert!(c.iter().all(|x| *x == 0.0));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_loop_waits_for_its_bar_and_goes_round() {
    let d = tmp("pv-loop");
    let (p, _) = project();
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::PreviewOpts(PreviewOpts {
        gain: 1.0,
        looped: true,
        wait: 1000,
        track: None,
    }));
    host.send(Cmd::Preview(Some(dc(700, 0.5))));
    let a = main_out(&mut rt, &mut host, 10);
    assert!(a[..1000].iter().all(|x| *x == 0.0), "it waits");
    assert!(
        a[1000..4800].iter().all(|x| (*x - 0.5).abs() < 1e-4),
        "it loops"
    );
    host.send(Cmd::Preview(None));
    let b = main_out(&mut rt, &mut host, 3);
    assert!(b.iter().all(|x| *x == 0.0), "stopped");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn thru_plays_the_preview_through_the_track_and_its_fader() {
    let d = tmp("pv-thru");
    let (mut p, id) = project();
    // Through the track: heard at its fader (-6 dB here).
    op(
        &mut p,
        Op::SetTrack {
            id,
            field: TrackField::Volume(-6.0206),
        },
    );
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::PreviewOpts(PreviewOpts {
        gain: 1.0,
        looped: false,
        wait: 0,
        track: Some(id),
    }));
    host.send(Cmd::Preview(Some(dc(9600, 0.5))));
    let a = main_out(&mut rt, &mut host, 10);
    let mid = a[4000];
    assert!(mid > 0.1 && mid < 0.4, "through the fader: {mid}");
    // A muted track: not heard at all.
    op(
        &mut p,
        Op::SetTrack {
            id,
            field: TrackField::Mute(true),
        },
    );
    host.sync(&p, &d);
    main_out(&mut rt, &mut host, 2);
    host.send(Cmd::Preview(Some(dc(9600, 0.5))));
    let b = main_out(&mut rt, &mut host, 10);
    assert!(b[2000..].iter().all(|x| x.abs() < 1e-3), "muted");
    // A track that is not there: after the master as before.
    host.send(Cmd::PreviewOpts(PreviewOpts {
        track: Some(9999),
        ..Default::default()
    }));
    host.send(Cmd::Preview(Some(dc(9600, 0.5))));
    let c = main_out(&mut rt, &mut host, 10);
    assert!((c[4000] - 0.5).abs() < 1e-4);
    let _ = std::fs::remove_dir_all(d);
}

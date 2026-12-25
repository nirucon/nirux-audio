//! 1.6.2 folders: a folder sounds exactly like the same bus routing, and
//! its mute and solo reach the tracks inside it.
use super::host::render;
use super::media::write_wav_f32;
use super::tests::{audio_clip, op, tmp};
use crate::model::*;
use crate::ops::{Op, TrackField};

fn noise(seed: u32, n: usize) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.4
        })
        .collect()
}

/// Three audio tracks A, B, C on different noise.
fn base(d: &std::path::Path) -> (Project, [u32; 3]) {
    let mut p = Project::new("folders");
    p.master.limiter = false;
    let mut ids = [0u32; 3];
    for (k, name) in ["A", "B", "C"].iter().enumerate() {
        let f = format!("media/{name}.wav");
        write_wav_f32(&d.join(&f), 48000, &[&noise(k as u32 + 3, 24000)]).unwrap();
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: (*name).into(),
                plugin: None,
                index: None,
            },
        );
        let id = p.tracks.last().unwrap().id;
        op(
            &mut p,
            Op::AddClip {
                track: id,
                clip: audio_clip(&f, 0.0, 24000),
            },
        );
        ids[k] = id;
    }
    (p, ids)
}

/// The bus (or folder) `bus` gets an effect, -3 dB and some pan.
fn dress(p: &mut Project, bus: u32) {
    op(
        p,
        Op::AddSlot {
            track: bus,
            plugin: "nirucomp".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    op(
        p,
        Op::SetTrack {
            id: bus,
            field: TrackField::Volume(-3.0),
        },
    );
    op(
        p,
        Op::SetTrack {
            id: bus,
            field: TrackField::Pan(0.3),
        },
    );
}

/// A and B in a folder (made with NEW FOLDER), C outside.
fn folder_project(d: &std::path::Path) -> (Project, [u32; 3], u32) {
    let (mut p, ids) = base(d);
    op(
        &mut p,
        Op::NewFolder {
            ids: vec![ids[0], ids[1]],
            name: "F".into(),
            index: None,
        },
    );
    let f = p.tracks.iter().find(|t| t.x.folder).unwrap().id;
    dress(&mut p, f);
    (p, ids, f)
}

/// The same by hand: a plain bus where the folder is, A and B routed to it.
fn bus_project(d: &std::path::Path) -> (Project, [u32; 3], u32) {
    let (mut p, ids) = base(d);
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Bus,
            name: "F".into(),
            plugin: None,
            index: Some(0),
        },
    );
    let b = p.tracks[0].id;
    for t in [ids[0], ids[1]] {
        op(
            &mut p,
            Op::SetTrack {
                id: t,
                field: TrackField::Output(Some(b)),
            },
        );
    }
    dress(&mut p, b);
    (p, ids, b)
}

fn r(p: &Project, d: &std::path::Path) -> (Vec<f32>, Vec<f32>) {
    render(p, d, 48000.0, 0, 24000, 256)
}

fn silent(x: &(Vec<f32>, Vec<f32>)) -> bool {
    x.0.iter().chain(x.1.iter()).all(|v| *v == 0.0)
}

fn set(p: &mut Project, id: u32, f: TrackField) {
    op(p, Op::SetTrack { id, field: f });
}

#[test]
fn a_folder_renders_bit_for_bit_like_the_same_bus_routing() {
    let d = tmp("folder-bus");
    let (fp, _, _) = folder_project(&d);
    let (bp, _, _) = bus_project(&d);
    let got = r(&fp, &d);
    assert!(!silent(&got));
    assert_eq!(got, r(&bp, &d), "folder = bus routing");
    // Closed, hidden or not: the same sound.
    let mut closed = fp.clone();
    let f = closed.tracks.iter().find(|t| t.x.folder).unwrap().id;
    set(&mut closed, f, TrackField::Collapsed(true));
    set(&mut closed, f, TrackField::MixCollapsed(true));
    let a = closed.tracks.iter().find(|t| t.name == "A").unwrap().id;
    set(&mut closed, a, TrackField::Hide(3));
    assert_eq!(r(&closed, &d), got, "hidden tracks still play");
}

#[test]
fn a_muted_folder_silences_its_tracks_and_a_soloed_one_lets_them_through() {
    let d = tmp("folder-mute");
    let (fp, ids, f) = folder_project(&d);
    // Folder muted = C alone.
    let mut m = fp.clone();
    set(&mut m, f, TrackField::Mute(true));
    let mut only_c = fp.clone();
    set(&mut only_c, ids[0], TrackField::Mute(true));
    set(&mut only_c, ids[1], TrackField::Mute(true));
    let c_alone = r(&only_c, &d);
    assert_eq!(r(&m, &d), c_alone, "a muted folder = its tracks muted");
    // Folder soloed = C muted.
    let mut s = fp.clone();
    set(&mut s, f, TrackField::Solo(true));
    let mut no_c = fp.clone();
    set(&mut no_c, ids[2], TrackField::Mute(true));
    assert_eq!(r(&s, &d), r(&no_c, &d), "a soloed folder plays all inside");
    // A track soloed in the folder plays through it; the rest are quiet.
    let mut a = fp.clone();
    set(&mut a, ids[0], TrackField::Solo(true));
    let mut just_a = fp.clone();
    set(&mut just_a, ids[1], TrackField::Mute(true));
    set(&mut just_a, ids[2], TrackField::Mute(true));
    let ja = r(&just_a, &d);
    assert!(!silent(&ja));
    assert_eq!(r(&a, &d), ja, "a soloed child plays through its folder");
}

#[test]
fn nested_folders_mute_inside_and_unfoldering_routes_up() {
    let d = tmp("folder-nest");
    let (fp, ids, f) = folder_project(&d);
    let want = r(&fp, &d);
    // A folder around the folder (at unity, no effect) changes nothing.
    let mut n = fp.clone();
    op(
        &mut n,
        Op::NewFolder {
            ids: vec![f],
            name: "OUTER".into(),
            index: None,
        },
    );
    let outer = n.tracks.iter().find(|t| t.name == "OUTER").unwrap().id;
    assert_eq!(n.folder_of(f), Some(outer));
    assert_eq!(n.folder_of(ids[0]), Some(f));
    assert_eq!(r(&n, &d), want, "a unity folder around it is transparent");
    // Muting the outer folder silences the inner one's tracks too.
    let mut m = n.clone();
    set(&mut m, outer, TrackField::Mute(true));
    let mut only_c = fp.clone();
    set(&mut only_c, ids[0], TrackField::Mute(true));
    set(&mut only_c, ids[1], TrackField::Mute(true));
    assert_eq!(r(&m, &d), r(&only_c, &d));
    // UNFOLDER: the tracks go up a level (here to the master), routed
    // there; the old folder stays as a bus with nothing in it.
    let mut u = fp.clone();
    op(&mut u, Op::Unfolder { id: f });
    assert!(!u.has_folders());
    assert!(u.tracks.iter().all(|t| t.output.is_none()));
    let (mut bp, bids, _) = bus_project(&d);
    for t in [bids[0], bids[1]] {
        set(&mut bp, t, TrackField::Output(None));
    }
    assert_eq!(
        r(&u, &d),
        r(&bp, &d),
        "unfoldered = the tracks to the master"
    );
}

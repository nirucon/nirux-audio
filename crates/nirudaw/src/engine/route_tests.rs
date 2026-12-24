//! 1.6.1 route: sidechain keys and VCA faders (renders, ops, the compiled
//! program's latency math).
use super::host::{render, render_threads};
use super::media::write_wav_f32;
use super::tests::{audio_clip, op, tmp};
use crate::model::*;
use crate::ops::{apply, History, Op, TrackField};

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

fn fx(p: &mut Project, track: u32, plugin: &str, state: String) -> u32 {
    op(
        p,
        Op::AddSlot {
            track,
            plugin: plugin.into(),
            instrument: false,
            index: None,
            state,
        },
    );
    p.track(track).unwrap().fx.last().unwrap().id
}

/// A hard compressor that listens to its key: -20 dB threshold, 20:1,
/// fast, no makeup.
fn keyed_comp() -> String {
    let e = crate::plugins::find("nirucomp").unwrap();
    e.with_values(&e.default_state(), |v| {
        let mut v = v.to_vec();
        let set = |v: &mut Vec<f32>, k: &str, x: f32| {
            if let Some(i) = e.param(k) {
                v[i] = x;
            }
        };
        set(&mut v, "threshold", -20.0);
        set(&mut v, "ratio", 20.0);
        set(&mut v, "attack", 0.5);
        set(&mut v, "release", 20.0);
        set(&mut v, "knee", 0.0);
        set(&mut v, "auto_makeup", 0.0);
        set(&mut v, "makeup", 0.0);
        set(&mut v, "key_source", 1.0);
        v
    })
}

/// KICK: 100 Hz bursts (on 0.25 s, off 0.25 s, loud); PAD: a steady
/// 440 Hz tone at -30 dB with the keyed compressor. Returns the project,
/// the kick, the pad and the compressor's slot.
fn duck_project(d: &std::path::Path) -> (Project, u32, u32, u32) {
    let rate = 48000.0f32;
    let n = 96000;
    let kick: Vec<f32> = (0..n)
        .map(|i| {
            let on = (i / 12000) % 2 == 0;
            if on {
                0.8 * (i as f32 * 100.0 * std::f32::consts::TAU / rate).sin()
            } else {
                0.0
            }
        })
        .collect();
    let pad: Vec<f32> = (0..n)
        .map(|i| 0.0316 * (i as f32 * 440.0 * std::f32::consts::TAU / rate).sin())
        .collect();
    write_wav_f32(&d.join("media/kick.wav"), 48000, &[&kick]).unwrap();
    write_wav_f32(&d.join("media/pad.wav"), 48000, &[&pad]).unwrap();
    let mut p = Project::new("duck");
    p.master.limiter = false;
    let k = add(&mut p, TrackKind::Audio, "KICK");
    let a = add(&mut p, TrackKind::Audio, "PAD");
    op(
        &mut p,
        Op::AddClip {
            track: k,
            clip: audio_clip("media/kick.wav", 0.0, n as u64),
        },
    );
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/pad.wav", 0.0, n as u64),
        },
    );
    let c = fx(&mut p, a, "nirucomp", keyed_comp());
    // Only the pad is heard: a muted key track still keys.
    op(
        &mut p,
        Op::SetTrack {
            id: k,
            field: TrackField::Mute(true),
        },
    );
    (p, k, a, c)
}

fn q_dry(d: &std::path::Path) -> Project {
    duck_project(d).0
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[test]
fn a_key_ducks_the_track_it_keys_and_a_muted_key_still_keys() {
    let d = tmp("duck");
    let (mut p, k, _a, c) = duck_project(&d);
    let (dry, _) = render(&p, &d, 48000.0, 0, 96000, 256);
    op(
        &mut p,
        Op::SetKey {
            slot: c,
            from: Some(k),
        },
    );
    assert_eq!(p.key_of(c), Some(k));
    let (wet, wr) = render(&p, &d, 48000.0, 0, 96000, 256);
    // While the kick plays (after the attack) the pad is held far down;
    // between the hits (after the release) it is as before.
    let on = 2000..11000;
    let off = 16000..23000;
    let duck = 20.0 * (rms(&wet[on.clone()]) / rms(&dry[on])).log10();
    let rest = 20.0 * (rms(&wet[off.clone()]) / rms(&dry[off])).log10();
    assert!(duck < -10.0, "ducked by {duck} dB");
    assert!(rest > -1.0, "between the hits {rest} dB");
    // Without a key the comp listens to the pad (below its threshold).
    let steady = 20.0 * (rms(&dry[2000..11000]) / rms(&dry[16000..23000])).log10();
    assert!(steady.abs() < 0.5, "no key: {steady} dB");
    // Any block size, any number of worker threads: the same.
    assert_eq!(render(&p, &d, 48000.0, 0, 96000, 37), (wet, wr));
    // Worker threads (two tracks with plugins): the keyed pad waits for
    // the kick, bit for bit what one thread renders.
    fx(&mut p, k, "nirueq", String::new());
    let one = render(&p, &d, 48000.0, 0, 96000, 256);
    assert_eq!(
        render_threads(&p, &d, 48000.0, 0, 96000, 256, 3, |_| {}),
        one
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_key_from_a_track_after_it_reorders_and_a_bus_key_works() {
    let d = tmp("duckorder");
    let (mut p, k, a, c) = duck_project(&d);
    // The pad first: the key track still plays before it.
    op(&mut p, Op::MoveTrack { id: a, index: 0 });
    op(
        &mut p,
        Op::SetKey {
            slot: c,
            from: Some(k),
        },
    );
    let (wet, _) = render(&p, &d, 48000.0, 0, 96000, 256);
    let (mut q, k2, _, c2) = duck_project(&d);
    op(
        &mut q,
        Op::SetKey {
            slot: c2,
            from: Some(k2),
        },
    );
    assert_eq!(render(&q, &d, 48000.0, 0, 96000, 256).0, wet);
    // The kick through a drum bus, keyed from the bus.
    let b = add(&mut p, TrackKind::Bus, "DRUMS");
    op(
        &mut p,
        Op::SetTrack {
            id: k,
            field: TrackField::Mute(false),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: k,
            field: TrackField::Output(Some(b)),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: b,
            field: TrackField::Mute(true),
        },
    );
    op(
        &mut p,
        Op::SetKey {
            slot: c,
            from: Some(b),
        },
    );
    let (bus, _) = render(&p, &d, 48000.0, 0, 96000, 256);
    let (dry, _) = render(&q_dry(&d), &d, 48000.0, 0, 96000, 256);
    let duck = 20.0 * (rms(&bus[2000..11000]) / rms(&dry[2000..11000])).log10();
    assert!(duck < -10.0, "a bus key ducks too: {duck} dB");
    assert_eq!(render(&p, &d, 48000.0, 0, 96000, 64).0, bus);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn keys_that_make_a_loop_or_make_no_sense_are_refused() {
    let d = tmp("keyloop");
    let (mut p, k, a, c) = duck_project(&d);
    let b = add(&mut p, TrackKind::Bus, "B");
    let v = {
        op(
            &mut p,
            Op::NewVca {
                name: String::new(),
                members: vec![],
            },
        );
        p.tracks.last().unwrap().id
    };
    // Its own track, a VCA fader, nothing: refused.
    for from in [a, v, 999] {
        assert!(apply(
            &mut p.clone(),
            &Op::SetKey {
                slot: c,
                from: Some(from)
            }
        )
        .is_err());
    }
    // A plugin without a key input.
    let eq = fx(&mut p, a, "nirueq", String::new());
    assert!(apply(
        &mut p.clone(),
        &Op::SetKey {
            slot: eq,
            from: Some(k)
        }
    )
    .is_err());
    // PAD plays into B; B keys a comp on KICK; KICK can not key PAD's comp
    // then, if KICK also plays into... a loop: PAD -> B -> KICK -> PAD.
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Output(Some(b)),
        },
    );
    let kc = fx(&mut p, k, "nirugate", String::new());
    op(
        &mut p,
        Op::SetKey {
            slot: kc,
            from: Some(b),
        },
    );
    let e = apply(
        &mut p.clone(),
        &Op::SetKey {
            slot: c,
            from: Some(k),
        },
    )
    .unwrap_err();
    assert!(e.contains("loop"), "{e}");
    // A send that would close the loop is refused too.
    let mut q = p.clone();
    op(
        &mut q,
        Op::SetKey {
            slot: kc,
            from: None,
        },
    );
    op(
        &mut q,
        Op::SetKey {
            slot: c,
            from: Some(k),
        },
    );
    assert!(apply(
        &mut q.clone(),
        &Op::SetKey {
            slot: kc,
            from: Some(b)
        }
    )
    .is_err());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn keys_and_vcas_save_undo_and_follow_track_edits() {
    let d = tmp("keysave");
    let (mut p, k, a, c) = duck_project(&d);
    // An old project (no keys, no VCAs) saves as it did.
    let old = serde_json::to_string(&p).unwrap();
    assert!(!old.contains("\"keys\"") && !old.contains("\"vcas\""));
    let mut h = History::default();
    h.apply(
        &mut p,
        &Op::SetKey {
            slot: c,
            from: Some(k),
        },
    )
    .unwrap();
    h.apply(
        &mut p,
        &Op::NewVca {
            name: String::new(),
            members: vec![a, k],
        },
    )
    .unwrap();
    let v = p.tracks.last().unwrap().id;
    assert_eq!(p.track(v).unwrap().name, "VCA 1");
    assert_eq!(p.track(v).unwrap().kind, TrackKind::Vca);
    assert_eq!(p.vca_members(v).count(), 2);
    let saved = serde_json::to_string(&p).unwrap();
    let back: Project = serde_json::from_str(&saved).unwrap();
    assert_eq!(back, p);
    // Undo: the VCA goes, then the key.
    h.undo(&mut p);
    assert!(p.track(v).is_none());
    assert_eq!(p.key_of(c), Some(k));
    h.undo(&mut p);
    assert_eq!(p.key_of(c), None);
    h.redo(&mut p);
    h.redo(&mut p);
    // A duplicate keeps its keys on its own plugins and follows the VCA.
    op(
        &mut p,
        Op::DuplicateTrack {
            id: a,
            clips: false,
            index: None,
            states: Vec::new(),
        },
    );
    let dup = p.tracks.iter().find(|t| t.name == "PAD 2").unwrap().clone();
    let dc = dup.fx[0].id;
    assert_ne!(dc, c);
    assert_eq!(p.key_of(dc), Some(k));
    assert!(dup.x.vcas.contains(&v));
    // The key track deleted: no key; the VCA deleted: no member follows.
    let mut q = p.clone();
    op(&mut q, Op::RemoveTrack { id: k });
    assert_eq!(q.key_of(c), None);
    op(&mut q, Op::RemoveTrack { id: v });
    assert!(q.tracks.iter().all(|t| t.x.vcas.is_empty()));
    // The keyed plugin removed: its key goes with it.
    op(&mut p, Op::RemoveSlot { id: c });
    assert!(p.track(a).unwrap().x.keys.is_empty());
    // A VCA has no sound of its own.
    let mut r = p.clone();
    op(
        &mut r,
        Op::SetTrack {
            id: v,
            field: TrackField::Arm(true),
        },
    );
    assert!(!r.track(v).unwrap().arm);
    assert!(apply(
        &mut p.clone(),
        &Op::AddClip {
            track: v,
            clip: audio_clip("media/pad.wav", 0.0, 100)
        }
    )
    .is_err());
    assert!(apply(
        &mut p.clone(),
        &Op::SetTrack {
            id: a,
            field: TrackField::Vcas(vec![k])
        }
    )
    .is_err());
    let _ = std::fs::remove_dir_all(d);
}

/// Two audio tracks of noise, no limiter.
fn vca_project(d: &std::path::Path) -> (Project, u32, u32) {
    let mut seed = 7u32;
    let x: Vec<f32> = (0..48000)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.5
        })
        .collect();
    write_wav_f32(&d.join("media/n.wav"), 48000, &[&x]).unwrap();
    let mut p = Project::new("vca");
    p.master.limiter = false;
    let a = add(&mut p, TrackKind::Audio, "A");
    let b = add(&mut p, TrackKind::Audio, "B");
    for t in [a, b] {
        op(
            &mut p,
            Op::AddClip {
                track: t,
                clip: audio_clip("media/n.wav", 0.0, 48000),
            },
        );
    }
    (p, a, b)
}

#[test]
fn a_vca_at_minus_six_is_exactly_the_members_faders_at_minus_six() {
    let d = tmp("vca");
    let (plain, a, b) = vca_project(&d);
    let mut faders = plain.clone();
    for t in [a, b] {
        op(
            &mut faders,
            Op::SetTrack {
                id: t,
                field: TrackField::Volume(-6.0),
            },
        );
    }
    let mut p = plain.clone();
    op(
        &mut p,
        Op::NewVca {
            name: "DRUMS".into(),
            members: vec![a, b],
        },
    );
    let v = p.tracks.last().unwrap().id;
    // At 0 dB a VCA changes nothing, bit for bit.
    let base = render(&plain, &d, 48000.0, 0, 48000, 256);
    assert_eq!(render(&p, &d, 48000.0, 0, 48000, 256), base);
    op(
        &mut p,
        Op::SetTrack {
            id: v,
            field: TrackField::Volume(-6.0),
        },
    );
    let want = render(&faders, &d, 48000.0, 0, 48000, 256);
    let got = render(&p, &d, 48000.0, 0, 48000, 256);
    assert_eq!(got, want, "VCA -6 dB = both faders at -6 dB");
    let g = db_to_gain(-6.0);
    for k in (100..48000).step_by(997) {
        assert!((got.0[k] - base.0[k] * g).abs() < 1e-5);
    }
    // The members' own faders add: -3 on A and -6 on the VCA is -9 on A.
    let mut q = p.clone();
    op(
        &mut q,
        Op::SetTrack {
            id: a,
            field: TrackField::Volume(-3.0),
        },
    );
    let mut r = plain.clone();
    op(
        &mut r,
        Op::SetTrack {
            id: a,
            field: TrackField::Volume(-9.0),
        },
    );
    op(
        &mut r,
        Op::SetTrack {
            id: b,
            field: TrackField::Volume(-6.0),
        },
    );
    let (ql, _) = render(&q, &d, 48000.0, 0, 48000, 256);
    let (rl, _) = render(&r, &d, 48000.0, 0, 48000, 256);
    for k in (0..48000).step_by(101) {
        assert!((ql[k] - rl[k]).abs() < 1e-6, "{k}: {} {}", ql[k], rl[k]);
    }
    // Automation of the VCA: a flat lane at -6 sounds like its fader at -6.
    let mut au = p.clone();
    op(
        &mut au,
        Op::SetTrack {
            id: v,
            field: TrackField::Volume(0.0),
        },
    );
    op(
        &mut au,
        Op::SetLane {
            track: v,
            lane: Lane {
                target: Target::Volume,
                points: vec![(0.0, -6.0), (64.0, -6.0)],
                on: true,
            },
        },
    );
    let (al, _) = render(&au, &d, 48000.0, 0, 48000, 256);
    for k in (0..48000).step_by(101) {
        assert!((al[k] - got.0[k]).abs() < 1e-6);
    }
    // Its mute mutes the members; its solo solos them.
    let mut m = p.clone();
    op(
        &mut m,
        Op::SetTrack {
            id: v,
            field: TrackField::Mute(true),
        },
    );
    assert!(render(&m, &d, 48000.0, 0, 48000, 256)
        .0
        .iter()
        .all(|x| *x == 0.0));
    let c = add(&mut m, TrackKind::Audio, "C");
    op(
        &mut m,
        Op::AddClip {
            track: c,
            clip: audio_clip("media/n.wav", 0.0, 48000),
        },
    );
    op(
        &mut m,
        Op::SetTrack {
            id: v,
            field: TrackField::Mute(false),
        },
    );
    op(
        &mut m,
        Op::SetTrack {
            id: v,
            field: TrackField::Solo(true),
        },
    );
    let solo = render(&m, &d, 48000.0, 0, 48000, 256);
    assert_eq!(solo, got, "C is not heard while the VCA is soloed");
    let _ = std::fs::remove_dir_all(d);
}

/// The compiled program lines keys up with the plugin delay compensation.
#[test]
fn keys_are_lined_up_with_the_plugin_delays() {
    use super::program::{compile, Resolve};
    use std::collections::HashMap;
    struct R {
        lat: HashMap<u32, u32>,
        n: usize,
        map: HashMap<u32, usize>,
    }
    impl Resolve for R {
        fn track_rt(&mut self, id: u32) -> Option<usize> {
            let n = self.map.len();
            Some(*self.map.entry(id).or_insert(n))
        }
        fn slot_rt(&mut self, id: u32) -> Option<usize> {
            self.n += 1;
            Some(id as usize)
        }
        fn param(&mut self, _: u32, _: &str) -> Option<usize> {
            None
        }
        fn latency(&mut self, slot: u32) -> u32 {
            self.lat.get(&slot).copied().unwrap_or(0)
        }
        fn media(&mut self, _: &str) -> Option<std::sync::Arc<super::media::Media>> {
            None
        }
    }
    let d = tmp("keylat");
    let (mut p, k, a, c) = duck_project(&d);
    op(
        &mut p,
        Op::SetKey {
            slot: c,
            from: Some(k),
        },
    );
    // A plugin delays the kick by 300 frames: the pad's sound waits for
    // its key before the compressor (and so the pad is 300 frames late,
    // like the kick, for the delay compensation).
    let kd = fx(&mut p, k, "nirueq", String::new());
    let mut r = R {
        lat: HashMap::from([(kd, 300)]),
        n: 0,
        map: HashMap::new(),
    };
    let prog = compile(&p, 48000.0, 1, &mut r);
    let pt = prog.tracks.iter().find(|t| t.id == a).unwrap();
    let kt = prog.tracks.iter().find(|t| t.id == k).unwrap();
    assert!(kt.key_tap);
    assert_eq!(pt.keys.len(), 1);
    assert_eq!(pt.keys[0].delay, -300);
    assert_eq!(pt.delay, 0, "the pad is the slowest now");
    assert_eq!(kt.delay, 0);
    // A plugin before the compressor on the pad instead: the key waits.
    let mut q = p.clone();
    op(&mut q, Op::RemoveSlot { id: kd });
    let pd = {
        op(
            &mut q,
            Op::AddSlot {
                track: a,
                plugin: "nirueq".into(),
                instrument: false,
                index: Some(0),
                state: String::new(),
            },
        );
        q.track(a).unwrap().fx[0].id
    };
    let mut r = R {
        lat: HashMap::from([(pd, 200)]),
        n: 0,
        map: HashMap::new(),
    };
    let prog = compile(&q, 48000.0, 1, &mut r);
    let pt = prog.tracks.iter().find(|t| t.id == a).unwrap();
    assert_eq!(pt.keys[0].delay, 200);
    // The keyed pad waits for the kick on worker threads.
    let ki = prog.tracks.iter().position(|t| t.id == k).unwrap();
    assert!(pt.wait > ki);
    let _ = std::fs::remove_dir_all(d);
}

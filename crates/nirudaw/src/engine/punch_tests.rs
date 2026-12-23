//! 1.4.1 punch and crossfade renders: a punch over a clip plays old, new,
//! old with no doubling and no clicks, boundaries cross equal power, a
//! clip inside another plays on top in new projects, older projects and
//! 1.4 comps keep their sound, and tape-style monitoring switches between
//! the clips and the input around the punch.
use super::host::{pair, render};
use super::media::{write_wav_f32, StreamWriter};
use super::rt::{Cmd, RecordSet};
use super::tests::tmp;
use crate::model::*;
use crate::ops::{apply, Op, TrackField};
use crate::punch::{punch_ops, Pass};
use crate::tempo::TempoMap;

const RATE: u32 = 48_000;

fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
}

fn noise(n: usize, seed: u32, amp: f32) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((s >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 2.0 * amp
        })
        .collect()
}

fn sine(n: usize, hz: f32, phase: f32, amp: f32) -> Vec<f32> {
    (0..n)
        .map(|k| amp * (k as f32 / RATE as f32 * hz * std::f32::consts::TAU + phase).sin())
        .collect()
}

fn aclip(file: &str, start_s: i64, frames: u64, src: u64) -> Clip {
    let tm = TempoMap::new(&Time::default(), RATE);
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start: tm.sample_to_beat(start_s as f64),
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: vec![AudioTake {
                file: file.into(),
                src,
            }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    }
}

/// A project with one stereo audio track (no limiter).
fn project(name: &str) -> (Project, u32) {
    let mut p = Project::new(name);
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "GTR".into(),
            plugin: None,
            index: None,
        },
    );
    let a = p.tracks.last().unwrap().id;
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Input(Input { audio: vec![0, 1] }),
        },
    );
    (p, a)
}

fn punched(p: &Project, a: u32, passes: &[Pass], ranges: &[(i64, i64)], xf: f32) -> Project {
    let tm = TempoMap::new(&p.time, RATE);
    let t = p.track(a).unwrap().clone();
    let ops = punch_ops(&t, &tm, "media/new.wav", passes, ranges, xf);
    assert!(!ops.is_empty());
    let mut q = p.clone();
    op(&mut q, Op::Batch { ops });
    q
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// The punch: before the crossfade only the old take, inside the range
/// only the new one (no doubling), after it the old one again, and the
/// level holds through each 20 ms equal-power crossfade.
#[test]
fn a_punch_plays_old_new_old_without_doubling() {
    let d = tmp("punch");
    let n = 192_000;
    let old = noise(n, 1, 0.3);
    let new = noise(n, 2, 0.3);
    write_wav_f32(&d.join("media/old.wav"), RATE, &[&old, &old]).unwrap();
    // The new file began 0.5 s in (the pre-roll), so it has handles.
    write_wav_f32(
        &d.join("media/new.wav"),
        RATE,
        &[&new[24_000..], &new[24_000..]],
    )
    .unwrap();
    let (mut p, a) = project("punch");
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: aclip("media/old.wav", 0, n as u64, 0),
        },
    );
    let (pa, pb) = (72_000i64, 120_000i64);
    let q = punched(
        &p,
        a,
        &[Pass {
            fs: 24_000,
            n: (n - 24_000) as u64,
        }],
        &[(pa, pb)],
        20.0,
    );
    let out = render(&q, &d, RATE as f32, 0, n, 256).0;
    let ref_old = render(&p, &d, RATE as f32, 0, n, 256).0;
    // The new take alone where it would play: a project with only it.
    let (mut pn, an) = project("new");
    op(
        &mut pn,
        Op::AddClip {
            track: an,
            clip: aclip("media/new.wav", 24_000, (n - 24_000) as u64, 0),
        },
    );
    let ref_new = render(&pn, &d, RATE as f32, 0, n, 256).0;
    let h = 480usize;
    let (pa, pb) = (pa as usize, pb as usize);
    for k in (0..pa - h).chain(pb + h..n) {
        assert!((out[k] - ref_old[k]).abs() < 1e-6, "old at {k}");
    }
    for k in pa + h..pb - h {
        assert!((out[k] - ref_new[k]).abs() < 1e-6, "new at {k} (doubled?)");
    }
    // The level through the crossfades (2 ms windows) against the steady.
    let steady = rms(&out[10_000..60_000]);
    for c in [pa, pb] {
        for w in (c - h..c + h).step_by(96) {
            let r = rms(&out[w..w + 96]);
            let db = 20.0 * (r / steady).log10();
            assert!(db.abs() < 2.5, "level {db:.1} dB at {w}");
        }
    }
    // The comp in the model: old, new, old, the new take time-aligned.
    let c = &q.track(a).unwrap().clips;
    assert!(c.iter().any(|c| c.comp.len() == 3 && c.takes() == 2));
    let _ = std::fs::remove_dir_all(d);
}

/// A punch boundary between two takes of the same tone in other phases:
/// the steps between samples stay as small as in the steady tone (no
/// click), with every crossfade shape.
#[test]
fn punch_boundaries_never_click() {
    let d = tmp("punchclick");
    let n = 96_000;
    let old = sine(n, 220.0, 0.0, 0.5);
    let new = sine(n, 220.0, 1.9, 0.5);
    write_wav_f32(&d.join("media/old.wav"), RATE, &[&old, &old]).unwrap();
    write_wav_f32(&d.join("media/new.wav"), RATE, &[&new, &new]).unwrap();
    for curve in 0..4u8 {
        let (mut p, a) = project("click");
        op(
            &mut p,
            Op::AddClip {
                track: a,
                clip: aclip("media/old.wav", 0, n as u64, 0),
            },
        );
        let mut q = punched(
            &p,
            a,
            &[Pass { fs: 0, n: n as u64 }],
            &[(40_000, 60_000)],
            20.0,
        );
        // The boundary's shape from its menu.
        let t = q.track(a).unwrap().clone();
        let mut c = (*t.clips[0]).clone();
        for at in crate::comp::boundaries(&c) {
            crate::comp::set_xf(&mut c, at, 20.0, curve);
        }
        op(&mut q, Op::SetClip { clip: c });
        let out = render(&q, &d, RATE as f32, 0, n, 128).0;
        let step = |a: usize, b: usize| {
            (a..b)
                .map(|k| (out[k + 1] - out[k]).abs())
                .fold(0.0f32, f32::max)
        };
        let calm = step(5_000, 30_000);
        let edge = step(39_000, 41_000).max(step(59_000, 61_000));
        assert!(edge < calm * 1.3, "curve {curve}: {edge} vs {calm}");
    }
    let _ = std::fs::remove_dir_all(d);
}

/// Each boundary has its own length: a 100 ms crossfade is 100 ms long.
#[test]
fn a_boundary_crossfade_has_its_own_length() {
    let d = tmp("xflen");
    let n = 96_000;
    let x = vec![0.25f32; n];
    write_wav_f32(&d.join("media/old.wav"), RATE, &[&x, &x]).unwrap();
    let z = vec![0.0f32; n];
    write_wav_f32(&d.join("media/new.wav"), RATE, &[&z, &z]).unwrap();
    let (mut p, a) = project("len");
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: aclip("media/old.wav", 0, n as u64, 0),
        },
    );
    let q = punched(
        &p,
        a,
        &[Pass { fs: 0, n: n as u64 }],
        &[(48_000, 90_000)],
        100.0,
    );
    let out = render(&q, &d, RATE as f32, 0, n, 256).0;
    // The old (DC) fades out over 4800 frames centred on 48000.
    let full = out[10_000];
    assert!((out[48_000 - 2_500] - full).abs() < 1e-6);
    assert!(out[48_000 - 2_300] < full);
    assert!(out[48_000 + 2_300] > 0.0);
    assert!(out[48_000 + 2_500].abs() < 1e-9);
    let _ = std::fs::remove_dir_all(d);
}

/// A 1.4 comp (no version) still crossfades over the fixed 10 ms in the
/// clip's fade shape; the new one over its 20 ms equal power.
#[test]
fn a_1_4_comp_keeps_its_10_ms_crossfades() {
    let mut c = aclip("media/a.wav", 0, 10_000, 0);
    if let ClipData::Audio { takes, .. } = &mut c.data {
        takes.push(AudioTake {
            file: "media/b.wav".into(),
            src: 0,
        });
    }
    c.comp = vec![(0.0, 0), (5_000.0, 1)];
    assert_eq!(c.x.v, 0);
    assert_eq!(crate::comp::xf_of(&c, 5_000.0), (10.0, 0));
    let old = crate::comp::audio_sections(&c, 480);
    assert_eq!(old[0], (0, 5_240, 0, 0, 480));
    // A swipe is a new edit: the boundary it had keeps its 10 ms.
    crate::comp::swipe(&mut c, 8_000.0, 10_000.0, 0);
    assert_eq!(c.x.v, 1);
    assert_eq!(crate::comp::xf_of(&c, 5_000.0), (10.0, 0));
    assert_eq!(crate::comp::xf_of(&c, 8_000.0), (20.0, 1));
    let s = crate::comp::audio_sections_v1(&c, 48_000.0);
    assert_eq!(s.len(), 3);
    assert_eq!((s[1].xin, s[1].cin, s[1].xout, s[1].cout), (480, 0, 960, 1));
}

/// A project from 1.4 (no `on_top`, no clip version) reads as it was.
#[test]
fn an_old_project_file_reads_without_the_new_behaviour() {
    let mut p = Project::new("old");
    p.on_top = false;
    let mut js = serde_json::to_value(&p).unwrap();
    js.as_object_mut().unwrap().remove("on_top");
    let back: Project = serde_json::from_value(js).unwrap();
    assert!(!back.on_top);
    let c = aclip("media/a.wav", 0, 100, 0);
    let js = serde_json::to_string(&c).unwrap();
    assert!(!js.contains("\"x\""), "{js}");
    assert!(Project::new("new").on_top);
}

/// New projects: a clip placed wholly inside another plays on top of it,
/// crossfaded at both edges; older projects sum the two (as 1.4 did).
#[test]
fn a_clip_inside_another_plays_on_top_in_new_projects() {
    let d = tmp("ontop");
    let n = 96_000;
    let big = noise(n, 3, 0.3);
    let small = noise(n, 4, 0.3);
    write_wav_f32(&d.join("media/big.wav"), RATE, &[&big, &big]).unwrap();
    write_wav_f32(&d.join("media/small.wav"), RATE, &[&small, &small]).unwrap();
    let (mut p, a) = project("ontop");
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: aclip("media/big.wav", 0, n as u64, 0),
        },
    );
    let (mut alone, aa) = project("alone");
    op(
        &mut alone,
        Op::AddClip {
            track: aa,
            clip: aclip("media/small.wav", 30_000, 20_000, 30_000),
        },
    );
    let ref_big = render(&p, &d, RATE as f32, 0, n, 256).0;
    let ref_small = render(&alone, &d, RATE as f32, 0, n, 256).0;
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: aclip("media/small.wav", 30_000, 20_000, 30_000),
        },
    );
    for xf in [true, false] {
        p.xfades = xf;
        p.on_top = true;
        let out = render(&p, &d, RATE as f32, 0, n, 256).0;
        for k in (0..29_000).chain(51_000..n) {
            assert!((out[k] - ref_big[k]).abs() < 1e-6, "big at {k}");
        }
        for k in 31_000..49_000 {
            assert!((out[k] - ref_small[k]).abs() < 1e-6, "on top at {k}");
        }
        let steady = rms(&out[1_000..25_000]);
        for w in (29_000..31_000).chain(49_000..51_000).step_by(96) {
            let db = 20.0 * (rms(&out[w..w + 96]) / steady).log10();
            assert!(db.abs() < 2.5, "level {db:.1} dB at {w}");
        }
        // An older project sums them.
        p.on_top = false;
        let old = render(&p, &d, RATE as f32, 0, n, 256).0;
        assert!((old[40_000] - (ref_big[40_000] + ref_small[40_000])).abs() < 1e-5);
    }
    let _ = std::fs::remove_dir_all(d);
}

/// Tape-style monitoring: an armed track on AUTO plays its clip before
/// and after the punch range and hears its input inside it, switching
/// smoothly; without a punch range it hears only the input, as before.
#[test]
fn auto_punch_monitors_like_tape() {
    let d = tmp("tapemon");
    let n = 192_000;
    let x = vec![0.25f32; n];
    write_wav_f32(&d.join("media/old.wav"), RATE, &[&x, &x]).unwrap();
    let (mut p, a) = project("tape");
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: aclip("media/old.wav", 0, n as u64, 0),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Arm(true),
        },
    );
    p.click.count_in = 0;
    let run = |punch: Option<(i64, i64)>| -> Vec<f32> {
        let (mut host, mut rt) = pair(RATE as f32, None);
        host.sync(&p, &d);
        let (_w, tap) = StreamWriter::create(&d.join("media/take.wav"), 2, RATE, 4.0).unwrap();
        host.send(Cmd::Record(
            Box::new(RecordSet {
                inputs: vec![(a, tap)],
                outputs: vec![],
                master: None,
                start: 0,
                frames: 0,
                punch,
                punch_h: 480,
                fly: false,
                count: false,
            }),
            false,
        ));
        let input = vec![-0.5f32; 480];
        let mut out = Vec::new();
        let (mut l, mut r, mut c, mut e) = (
            vec![0.0; 480],
            vec![0.0; 480],
            vec![0.0; 480],
            vec![0.0; 480],
        );
        for _ in 0..200 {
            rt.process(&[&input, &input], [&mut l, &mut r, &mut c, &mut e]);
            out.extend_from_slice(&l);
            host.collect();
        }
        out
    };
    let tape = run(Some((24_000, 48_000)));
    let plain = run(None);
    let clip = tape[10_000];
    assert!(clip > 0.0, "the clip before the punch");
    assert!(tape[36_000] < 0.0, "the input inside it");
    assert!((tape[60_000] - clip).abs() < 1e-6, "the clip after it");
    // Never a jump between two samples bigger than the ramp allows.
    let (at, jump) = tape
        .windows(2)
        .enumerate()
        .map(|(k, w)| (k, (w[1] - w[0]).abs()))
        // From well after the transport started (no fade at a start).
        .skip(4_800)
        .fold((0, 0.0f32), |a, b| if b.1 > a.1 { b } else { a });
    assert!(jump < 0.01, "{jump} at {at}");
    assert!(plain[10_000] < 0.0 && plain[60_000] < 0.0, "input only");
    let _ = std::fs::remove_dir_all(d);
}

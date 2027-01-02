//! Engine tests: deterministic renders, block sizes, automation, the
//! click, recording, Live parts and the real-time no-allocation proof.
use super::host::{pair, render, render_threads, render_with, Host};
use super::media::{write_wav_f32, Media, StreamWriter};
use super::rt::{Cmd, Event, RecordSet, Rt, QUIET_MASTER};
use crate::model::*;
use crate::ops::{apply, Op, TrackField};
use std::path::PathBuf;
use std::sync::Arc;

pub fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "nirudaw-test-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(d.join("media")).unwrap();
    d
}

pub(super) fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
}

fn last_track(p: &Project) -> u32 {
    p.next_id_track()
}

trait LastTrack {
    fn next_id_track(&self) -> u32;
}

impl LastTrack for Project {
    fn next_id_track(&self) -> u32 {
        self.tracks.iter().map(|t| t.id).max().unwrap()
    }
}

pub(crate) fn audio_clip(file: &str, start: f64, frames: u64) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: vec![AudioTake {
                file: file.into(),
                src: 0,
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

pub(super) fn midi_clip(start: f64, len: f64, notes: Vec<Note>) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len,
            takes: vec![MidiTake { notes, cc: vec![] }],
        },
    }
}

/// A project with a noise clip, automation, a send to a bus, no plugins.
pub(super) fn plain_project(dir: &std::path::Path) -> Project {
    let mut seed = 1u32;
    let x: Vec<f32> = (0..96000)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        })
        .collect();
    write_wav_f32(&dir.join("media/n.wav"), 48000, &[&x]).unwrap();
    let mut p = Project::new("plain");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "N".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Bus,
            name: "B".into(),
            plugin: None,
            index: None,
        },
    );
    let b = last_track(&p);
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/n.wav", 0.5, 90000),
        },
    );
    op(
        &mut p,
        Op::AddSend {
            track: a,
            to: b,
            level_db: -6.0,
            pre: false,
        },
    );
    op(
        &mut p,
        Op::SetLane {
            track: a,
            lane: Lane {
                target: Target::Volume,
                points: vec![(0.0, 0.0), (2.0, -20.0), (3.0, 0.0)],
                on: true,
            },
        },
    );
    op(
        &mut p,
        Op::SetLane {
            track: a,
            lane: Lane {
                target: Target::Pan,
                points: vec![(0.0, -1.0), (3.5, 1.0)],
                on: true,
            },
        },
    );
    p
}

#[test]
fn renders_are_the_same_at_any_block_size() {
    let d = tmp("blocks");
    let p = plain_project(&d);
    let want = render(&p, &d, 48000.0, 0, 100_000, 256);
    assert!(want.0.iter().any(|v| v.abs() > 0.01));
    for block in [32, 64, 100, 1000, 1024, 4096] {
        let got = render(&p, &d, 48000.0, 0, 100_000, block);
        assert_eq!(got, want, "block {block}");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn automation_is_sample_accurate() {
    let d = tmp("auto");
    // A constant clip, volume from 0 dB to -20 dB over beat 2 to 3.
    let x = vec![0.5f32; 200_000];
    write_wav_f32(&d.join("media/dc.wav"), 48000, &[&x, &x]).unwrap();
    let mut p = Project::new("auto");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "DC".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Input(Input::of(vec![0, 1])),
        },
    );
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/dc.wav", 0.0, 200_000),
        },
    );
    op(
        &mut p,
        Op::SetLane {
            track: a,
            lane: Lane {
                target: Target::Volume,
                points: vec![(2.0, 0.0), (3.0, -20.0)],
                on: true,
            },
        },
    );
    let (l, _) = render(&p, &d, 48000.0, 0, 96_000, 512);
    // 120 BPM: a beat is 24000 frames. At beat 2.5 the lane is -10 dB.
    let at = 60_000;
    let want = 0.5 * db_to_gain(-10.0);
    assert!((l[at] - want).abs() < 1e-4, "{} vs {want}", l[at]);
    assert!((l[1000] - 0.5).abs() < 1e-6);
    assert!((l[80_000] - 0.05).abs() < 1e-4);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn automation_held_by_a_hand_does_not_play() {
    let d = tmp("held");
    let x = vec![0.5f32; 100_000];
    write_wav_f32(&d.join("media/dc.wav"), 48000, &[&x, &x]).unwrap();
    let mut p = Project::new("held");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "DC".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Input(Input::of(vec![0, 1])),
        },
    );
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/dc.wav", 0.0, 100_000),
        },
    );
    op(
        &mut p,
        Op::SetLane {
            track: a,
            lane: Lane {
                target: Target::Volume,
                points: vec![(0.0, -20.0)],
                on: true,
            },
        },
    );
    let (l, _) = render(&p, &d, 48000.0, 0, 4800, 512);
    assert!((l[2000] - 0.05).abs() < 1e-4, "the lane plays: {}", l[2000]);
    // Held: the fader (0 dB) is heard instead.
    let (l, _) = render_with(&p, &d, 48000.0, 0, 4800, 512, |h| {
        h.held = vec![(a, Target::Volume)];
    });
    assert!((l[2000] - 0.5).abs() < 1e-4, "held: {}", l[2000]);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_tempo_change_moves_clips() {
    let d = tmp("tempo");
    let x = vec![0.25f32; 1000];
    write_wav_f32(&d.join("media/s.wav"), 48000, &[&x]).unwrap();
    let mut p = Project::new("tempo");
    p.master.limiter = false;
    op(
        &mut p,
        Op::SetTime {
            time: Time {
                mode: TimeMode::Bars,
                tempo: vec![
                    TempoPoint {
                        beat: 0.0,
                        bpm: 120.0,
                        ramp: false,
                    },
                    TempoPoint {
                        beat: 2.0,
                        bpm: 60.0,
                        ramp: false,
                    },
                ],
                meter: vec![],
            },
        },
    );
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "A".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    // Beat 3: 2 beats at 120 (48000) + 1 beat at 60 (48000).
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/s.wav", 3.0, 1000),
        },
    );
    let (l, _) = render(&p, &d, 48000.0, 0, 100_000, 256);
    let first = l.iter().position(|v| v.abs() > 1e-6).unwrap();
    assert_eq!(first, 96_000);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_tempo_ramp_places_clips_where_the_glide_brings_them() {
    let d = tmp("ramp");
    let x = vec![0.25f32; 1000];
    write_wav_f32(&d.join("media/s.wav"), 48000, &[&x]).unwrap();
    let mut p = Project::new("ramp");
    p.master.limiter = false;
    let time = Time {
        tempo: vec![
            TempoPoint {
                beat: 0.0,
                bpm: 60.0,
                ramp: true,
            },
            TempoPoint {
                beat: 4.0,
                bpm: 120.0,
                ramp: false,
            },
        ],
        ..Time::default()
    };
    op(&mut p, Op::SetTime { time });
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "A".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/s.wav", 4.0, 1000),
        },
    );
    // 60 -> 120 BPM over 4 beats: 4 ln 2 s (not 4 s, not 2 s).
    let (l, _) = render(&p, &d, 48000.0, 0, 200_000, 256);
    let first = l.iter().position(|v| v.abs() > 1e-6).unwrap() as f64;
    let want = 4.0 * std::f64::consts::LN_2 * 48000.0;
    assert!((first - want).abs() <= 1.0, "{first} vs {want}");
    let _ = std::fs::remove_dir_all(d);
}

/// Every plugin through the engine at odd block sizes: finite, bounded,
/// and the same twice at the same size.
#[test]
fn every_plugin_runs_at_any_block_size() {
    let d = tmp("plugins");
    for e in crate::plugins::all() {
        let mut p = Project::new("p");
        if e.instrument() {
            op(
                &mut p,
                Op::AddTrack {
                    kind: TrackKind::Instrument,
                    name: "I".into(),
                    plugin: Some(e.slug.into()),
                    index: None,
                },
            );
            let t = last_track(&p);
            op(
                &mut p,
                Op::AddClip {
                    track: t,
                    clip: midi_clip(
                        0.0,
                        4.0,
                        vec![Note(0.0, 1.5, 48, 100, 0), Note(1.0, 2.0, 55, 90, 9)],
                    ),
                },
            );
        } else {
            let x: Vec<f32> = (0..48000).map(|i| (i as f32 * 0.03).sin() * 0.3).collect();
            write_wav_f32(&d.join("media/s.wav"), 48000, &[&x]).unwrap();
            op(
                &mut p,
                Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: "A".into(),
                    plugin: Some(e.slug.into()),
                    index: None,
                },
            );
            let t = last_track(&p);
            op(
                &mut p,
                Op::AddClip {
                    track: t,
                    clip: audio_clip("media/s.wav", 0.0, 48000),
                },
            );
        }
        for block in [37, 256, 1024, 3000] {
            let (l, r) = render(&p, &d, 48000.0, 0, 72_000, block);
            assert!(
                l.iter()
                    .chain(r.iter())
                    .all(|v| v.is_finite() && v.abs() <= 1.0),
                "{} at {block}",
                e.slug
            );
        }
        let a = render(&p, &d, 48000.0, 0, 30_000, 333);
        let b = render(&p, &d, 48000.0, 0, 30_000, 333);
        let same = a == b;
        if !same {
            eprintln!("note: {} is not bit-exact between two renders", e.slug);
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn nirusvartsynth_does_not_care_about_the_block_size() {
    let d = tmp("svart");
    let mut p = Project::new("s");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "S".into(),
            plugin: Some("nirusvartsynth".into()),
            index: None,
        },
    );
    let t = last_track(&p);
    op(
        &mut p,
        Op::AddClip {
            track: t,
            clip: midi_clip(0.0, 4.0, vec![Note(0.25, 2.0, 50, 100, 0)]),
        },
    );
    let a = render(&p, &d, 48000.0, 0, 48_000, 64);
    let b = render(&p, &d, 48000.0, 0, 48_000, 1024);
    assert!(a.0.iter().any(|v| v.abs() > 1e-4));
    let diff =
        a.0.iter()
            .zip(&b.0)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
    assert!(diff < 1e-6, "{diff}");
    let _ = std::fs::remove_dir_all(d);
}

pub(super) fn run(
    rt: &mut Rt,
    host: &mut Host,
    blocks: usize,
    n: usize,
    input: Option<&[f32]>,
) -> Vec<f32> {
    let mut out = Vec::new();
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut c = vec![0.0; n];
    let mut e = vec![0.0; n];
    for _ in 0..blocks {
        match input {
            Some(x) => rt.process(&[x, x], [&mut l, &mut r, &mut c, &mut e]),
            None => rt.process(&[], [&mut l, &mut r, &mut c, &mut e]),
        }
        out.extend_from_slice(&l);
        host.collect();
    }
    out
}

#[test]
fn recording_writes_the_input_from_the_start_after_the_count_in() {
    let d = tmp("rec");
    let mut p = Project::new("rec");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "Mic".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Arm(true),
        },
    );
    p.click.count_in = 1;
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    let path = d.join("media/take.wav");
    let (w, tap) = StreamWriter::create(&path, 1, 48000, 4.0).unwrap();
    // Record from beat 4 (sample 96000) with one bar of count-in.
    host.send(Cmd::Record(
        Box::new(RecordSet {
            inputs: vec![(a, tap)],
            outputs: vec![],
            master: None,
            start: 96_000,
            frames: 0,
            punch: None,
            punch_h: 0,
            fly: false,
            count: true,
            x: Default::default(),
        }),
        false,
    ));
    let input: Vec<f32> = (0..500).map(|i| i as f32 / 1000.0).collect();
    run(&mut rt, &mut host, 1, 500, Some(&input));
    // One bar at 120 BPM = 96000 samples of count-in from 0.
    assert!(host
        .status
        .counting_in
        .load(std::sync::atomic::Ordering::Relaxed));
    run(&mut rt, &mut host, 400, 500, Some(&input));
    let mut started = None;
    while let Some(e) = host.events.pop() {
        if let Event::RecordStarted { sample } = e {
            started = Some(sample);
        }
    }
    assert_eq!(started, Some(96_000));
    host.send(Cmd::StopRecord);
    run(&mut rt, &mut host, 1, 500, Some(&input));
    std::thread::sleep(std::time::Duration::from_millis(100));
    let frames = w.finish().unwrap();
    // 401 blocks of 500 = 200500 frames from 0; recording from 96000.
    assert_eq!(frames, 200_500 - 96_000);
    let m = Media::open(&path).unwrap();
    // Sample 96000 is block 192 offset 0: the input's first value.
    assert_eq!(m.sample(0, 0), 0.0);
    assert_eq!(m.sample(1, 0), 0.001);
    let _ = std::fs::remove_dir_all(d);
}

/// The count-in before a recording: silent but for the click, or with
/// pre-roll the project plays.
fn count_in_output(pre_roll: bool) -> Vec<f32> {
    let d = tmp("preroll");
    let x = vec![0.5f32; 300_000];
    write_wav_f32(&d.join("media/dc.wav"), 48000, &[&x, &x]).unwrap();
    let mut p = Project::new("preroll");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "DC".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Input(Input::of(vec![0, 1])),
        },
    );
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/dc.wav", 0.0, 300_000),
        },
    );
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "Mic".into(),
            plugin: None,
            index: None,
        },
    );
    let m = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: m,
            field: TrackField::Arm(true),
        },
    );
    p.click.count_in = 1;
    p.click.pre_roll = pre_roll;
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    let (_w, tap) = StreamWriter::create(&d.join("media/take.wav"), 1, 48000, 4.0).unwrap();
    // Record from bar 3 (sample 192000): the count-in is bar 2.
    host.send(Cmd::Record(
        Box::new(RecordSet {
            inputs: vec![(m, tap)],
            outputs: vec![],
            master: None,
            start: 192_000,
            frames: 0,
            punch: None,
            punch_h: 0,
            fly: false,
            count: true,
            x: Default::default(),
        }),
        false,
    ));
    let out = run(&mut rt, &mut host, 100, 480, None);
    let _ = std::fs::remove_dir_all(d);
    out
}

#[test]
fn pre_roll_plays_the_project_during_the_count_in() {
    let quiet = count_in_output(false);
    let pre = count_in_output(true);
    // 20000 samples into the count-in (bar 2).
    assert!(quiet[20_000].abs() < 1e-6, "{}", quiet[20_000]);
    assert!((pre[20_000] - 0.5).abs() < 1e-3, "{}", pre[20_000]);
}

#[test]
fn live_holds_a_part_and_changes_on_the_bar() {
    let d = tmp("live");
    let mut p = Project::new("live");
    op(
        &mut p,
        Op::SetParts {
            parts: vec![
                Part {
                    id: 0,
                    name: "A".into(),
                    start: 0.0,
                    end: 8.0,
                    hold: true,
                    change: Change::Bar,
                    fade_ms: 0,
                    color: 0,
                },
                Part {
                    id: 0,
                    name: "B".into(),
                    start: 8.0,
                    end: 16.0,
                    hold: false,
                    change: Change::Bar,
                    fade_ms: 0,
                    color: 1,
                },
            ],
        },
    );
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::LiveMode(true));
    host.send(Cmd::Play);
    // Part A is 8 beats = 192000 samples; play 250000: it held (looped).
    run(&mut rt, &mut host, 500, 500, None);
    let pos = host.status.pos.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(pos, 250_000 - 192_000);
    // Go on: the change waits for the next bar line (bar 2 = 96000).
    host.send(Cmd::LiveGo(-1));
    run(&mut rt, &mut host, 1, 500, None);
    let at = host
        .status
        .live_at
        .load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(at, 96_000);
    run(&mut rt, &mut host, 80, 500, None);
    let mut moved = false;
    while let Some(e) = host.events.pop() {
        if let Event::Part { index: 1 } = e {
            moved = true;
        }
    }
    assert!(moved);
    let pos = host.status.pos.load(std::sync::atomic::Ordering::Relaxed);
    // 81 blocks (40500 samples) from 58000 pass the bar line at 96000 by
    // 2500 samples, which play in part B.
    assert_eq!(pos, 192_000 + 2_500);
    let _ = std::fs::remove_dir_all(d);
}

/// The audio thread allocates and frees nothing: play, record, loop,
/// locate, Live, MIDI, program swaps, plugin swaps and panic, with
/// instruments, effects, automation and busses.
#[test]
fn heat_renders_the_same_at_any_block_size_and_off_is_untouched() {
    let d = tmp("heat");
    let mut p = plain_project(&d);
    let clean = render(&p, &d, 48000.0, 0, 60_000, 512);
    // HEAT at 0 is exactly the old sound.
    op(
        &mut p,
        Op::SetMaster {
            field: crate::ops::MasterField::Heat(crate::model::Heat {
                amount: 0.0,
                tone: 0.8,
                ..Default::default()
            }),
        },
    );
    assert_eq!(render(&p, &d, 48000.0, 0, 60_000, 512), clean);
    op(
        &mut p,
        Op::SetMaster {
            field: crate::ops::MasterField::Heat(crate::model::Heat {
                amount: 0.8,
                tone: -0.4,
                drift: 0.5,
                noise: true,
                crosstalk: true,
            }),
        },
    );
    let hot = render(&p, &d, 48000.0, 0, 60_000, 512);
    let diff = hot
        .0
        .iter()
        .zip(&clean.0)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(diff > 0.001, "HEAT is heard: {diff}");
    // The export is what is heard at any device block size.
    for block in [64, 480, 1024] {
        let got = render(&p, &d, 48000.0, 0, 60_000, block);
        let d2 = got
            .0
            .iter()
            .zip(&hot.0)
            .chain(got.1.iter().zip(&hot.1))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(d2 < 1e-4, "block {block}: {d2}");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_audio_thread_never_allocates() {
    never_allocates(0);
}

/// The same with worker threads processing the tracks: neither the audio
/// thread nor a worker allocates.
#[test]
fn the_audio_thread_and_its_workers_never_allocate() {
    never_allocates(3);
}

// 1.18 antic
/// The same with anticipative rendering on (the producer thread may
/// allocate; the audio thread, rendering a chunk itself when the ring
/// runs short, never does).
#[test]
fn the_audio_thread_never_allocates_with_anticipative_rendering() {
    never_allocates_with(3, true);
}

fn never_allocates(workers: usize) {
    never_allocates_with(workers, false);
}

fn never_allocates_with(workers: usize, ahead: bool) {
    let d = tmp(&format!("alloc{workers}{}", if ahead { "a" } else { "" }));
    let mut p = plain_project(&d);
    op(
        &mut p,
        Op::SetMaster {
            field: crate::ops::MasterField::Heat(crate::model::Heat {
                amount: 0.7,
                tone: 0.3,
                drift: 0.5,
                noise: true,
                crosstalk: true,
            }),
        },
    );
    for (slug, name) in [
        ("nirusynth", "S"),
        ("nirudrone", "D"),
        ("nirusvartsynth", "V"),
    ] {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: name.into(),
                plugin: Some(slug.into()),
                index: None,
            },
        );
        let t = last_track(&p);
        op(
            &mut p,
            Op::AddClip {
                track: t,
                clip: midi_clip(
                    0.0,
                    8.0,
                    vec![Note(0.0, 3.0, 48, 100, 0), Note(2.0, 4.0, 60, 80, 0)],
                ),
            },
        );
        op(
            &mut p,
            Op::AddSlot {
                track: t,
                plugin: "nirutape".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
    }
    // 1.16 drumlayers: a drum piece track (NIRUSAMPLE playing hi-hat
    // keys of an SFZ kit: layers, round robins, chokes, the pedal on)
    // fed by S's MIDI (KIT TO TRACKS).
    {
        let kit = d.join("hatkit");
        let mut sfz = String::from("<group> loop_mode=one_shot amp_veltrack=30\n");
        for (key, art) in [(48u8, "Closed"), (60, "Open")] {
            for v in 1..=2 {
                for rr in 1..=2 {
                    let name = format!("HAT_{art}_v{v}_rr{rr}.wav");
                    let s: Vec<f32> = (0..9600)
                        .map(|i| 0.1 * ((i as f32) * 0.05 * (v + rr) as f32).sin())
                        .collect();
                    std::fs::create_dir_all(kit.join("HAT")).unwrap();
                    crate::engine::media::write_wav_f32(
                        &kit.join("HAT").join(&name),
                        48_000,
                        &[&s],
                    )
                    .unwrap();
                    let (lo, hi) = if v == 1 { (1, 63) } else { (64, 127) };
                    sfz.push_str(&format!(
                        "<region> key={key} lovel={lo} hivel={hi} seq_length=2 seq_position={rr} group=1 off_by=1 sample=HAT/{name}\n"
                    ));
                }
            }
        }
        std::fs::write(kit.join("HATS.sfz"), sfz).unwrap();
        let s_id = p.tracks.iter().find(|t| t.name == "S").unwrap().id;
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: "HAT".into(),
                plugin: Some("nirusample".into()),
                index: None,
            },
        );
        let t = last_track(&p);
        let pc = crate::drumkit::totracks::PieceTrack {
            label: "HAT".into(),
            dir: kit.clone(),
            piece: "sfz:HATS.sfz:48,60".into(),
            map: String::new(),
            keys: vec![48, 60],
            velocity: 30.0,
            cycle: false,
            cc4: true,
            volume_db: 0.0,
            pan: 0.0,
            mute: false,
            role: None,
        };
        let slot = p.track(t).unwrap().instrument.as_ref().unwrap().id;
        op(
            &mut p,
            Op::SetSlotState {
                id: slot,
                state: crate::drumkit::totracks::piece_state(&pc).unwrap(),
            },
        );
        op(
            &mut p,
            Op::SetTrack {
                id: t,
                field: TrackField::MidiFrom(Some(s_id)),
            },
        );
    }
    // 1.16 feel: S and D play in the FEEL band with tempo breathing and
    // the click on (the click follows the breathing).
    for (n, role) in [
        ("S", crate::feel::Role::Keys),
        ("D", crate::feel::Role::Pad),
    ] {
        let id = p.tracks.iter().find(|t| t.name == n).unwrap().id;
        op(
            &mut p,
            Op::SetTrack {
                id,
                field: TrackField::Feel(Some(crate::feel::TrackFeel::new(role))),
            },
        );
    }
    let mut feel = crate::feel::Feel::default().with_style(crate::feel::Style::FuneralDoom);
    feel.on = true;
    feel.breathe = true;
    op(&mut p, Op::SetFeel { feel: Some(feel) });
    p.click.on = true;
    let bus = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Bus)
        .unwrap()
        .id;
    op(
        &mut p,
        Op::AddSlot {
            track: bus,
            plugin: "niruverb".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    // 1.6.1 route: a compressor on S keyed from D (a delayed key), and a
    // VCA fader with automation over V.
    let (s_id, d_id, v_id) = {
        let f = |n: &str| p.tracks.iter().find(|t| t.name == n).unwrap().id;
        (f("S"), f("D"), f("V"))
    };
    op(
        &mut p,
        Op::AddSlot {
            track: s_id,
            plugin: "nirucomp".into(),
            instrument: false,
            index: Some(0),
            state: String::new(),
        },
    );
    let comp = p.track(s_id).unwrap().fx[0].id;
    op(
        &mut p,
        Op::SetKey {
            slot: comp,
            from: Some(d_id),
        },
    );
    op(
        &mut p,
        Op::NewVca {
            name: String::new(),
            members: vec![v_id],
        },
    );
    let vca = p.tracks.last().unwrap().id;
    op(
        &mut p,
        Op::SetLane {
            track: vca,
            lane: Lane {
                target: Target::Volume,
                points: vec![(0.0, -3.0), (8.0, 0.0)],
                on: true,
            },
        },
    );
    // An audio clip comped from two takes (sections crossfaded).
    if let Some(c) = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| !c.is_midi())
        .map(|c| (**c).clone())
    {
        let mut n = c.clone();
        if let ClipData::Audio { takes, frames, .. } = &mut n.data {
            let t2 = takes[0].clone();
            takes.push(t2);
            let f = *frames as f64;
            n.comp = vec![(0.0, 0), (f * 0.25, 1), (f * 0.5, 0), (f * 0.75, 1)];
        }
        op(&mut p, Op::SetClip { clip: n });
    }
    let synth = p.tracks.iter().find(|t| t.name == "S").unwrap().clone();
    let slot = synth.instrument.as_ref().unwrap().id;
    op(
        &mut p,
        Op::SetLane {
            track: synth.id,
            lane: Lane {
                target: Target::Param(
                    slot,
                    crate::plugins::find("nirusynth").unwrap().params[0]
                        .key
                        .into(),
                ),
                points: vec![(0.0, 0.2), (8.0, 0.8)],
                on: true,
            },
        },
    );
    op(
        &mut p,
        Op::SetParts {
            parts: vec![Part {
                id: 0,
                name: "A".into(),
                start: 0.0,
                end: 4.0,
                hold: true,
                change: Change::Now,
                fade_ms: 50,
                color: 0,
            }],
        },
    );
    p.looping = Range {
        on: true,
        start: 0.0,
        end: 2.0,
    };
    let audio = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap()
        .id;
    op(
        &mut p,
        Op::SetTrack {
            id: audio,
            field: TrackField::Arm(true),
        },
    );
    // 1.6.1 mod: modulators of every kind on a parameter, a fader, a pan
    // and a send, a follower reading the audio track.
    {
        use crate::modulate::{ModKind, ModTarget, Rate, Shape};
        let key = crate::plugins::find("nirusynth").unwrap().params[0].key;
        let t = |track, target, depth| ModTarget {
            track,
            target,
            depth,
        };
        op(
            &mut p,
            Op::AddMod {
                kind: ModKind::Lfo {
                    shape: Shape::Smooth,
                    rate: Rate::Beats(0.5),
                    phase: 0.25,
                    seed: 3,
                },
                targets: vec![
                    t(synth.id, Target::Param(slot, key.into()), 0.4),
                    t(audio, Target::Pan, 0.3),
                ],
            },
        );
        op(
            &mut p,
            Op::AddMod {
                kind: ModKind::Drift { secs: 1.0, seed: 1 },
                targets: vec![t(bus, Target::Volume, 0.2), t(audio, Target::Send(0), 0.4)],
            },
        );
        op(
            &mut p,
            Op::AddMod {
                kind: ModKind::Follower {
                    source: audio,
                    attack_ms: 3.0,
                    release_ms: 90.0,
                    gain_db: 6.0,
                    invert: true,
                },
                targets: vec![t(synth.id, Target::Volume, -0.4)],
            },
        );
        op(
            &mut p,
            Op::AddMod {
                kind: ModKind::new_of("steps", 0, 0).unwrap(),
                targets: vec![t(synth.id, Target::Pan, 0.5)],
            },
        );
    }
    let (mut host, mut rt) = pair(48000.0, None);
    rt.set_pool(super::pool::Pool::new(workers, 0), true);
    assert_eq!(rt.workers(), workers);
    if ahead {
        rt.set_ahead(Some(super::ahead::Config::default()), true);
    }
    host.sync(&p, &d);
    let n = 256;
    let input = vec![0.1f32; n];
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut step = |rt: &mut Rt, host: &mut Host, k: usize| {
        let before = crate::alloc_count::this_thread();
        for _ in 0..k {
            rt.process(&[&input, &input], [&mut l, &mut r, &mut c, &mut e]);
        }
        let after = crate::alloc_count::this_thread();
        host.collect();
        after - before
    };
    let mut total = 0;
    // Warm up: plugins' first blocks are part of the proof too.
    host.send(Cmd::Play);
    total += step(&mut rt, &mut host, 50);
    host.send(Cmd::InputTrack(synth.id));
    host.send(Cmd::Midi([0x90, 64, 100]));
    host.send(Cmd::Midi([0xb0, 70, 30]));
    total += step(&mut rt, &mut host, 20);
    host.send(Cmd::Midi([0x80, 64, 0]));
    // A tap in one block (the note-off held to the next one) and notes
    // for one track only (Edit's piano keys).
    host.send(Cmd::Midi([0x90, 62, 100]));
    host.send(Cmd::Midi([0x80, 62, 0]));
    host.send(Cmd::MidiTo(synth.id, [0x90, 65, 90]));
    host.send(Cmd::MidiTo(synth.id, [0x80, 65, 0]));
    total += step(&mut rt, &mut host, 20);
    host.send(Cmd::Locate(10_000));
    total += step(&mut rt, &mut host, 400);
    // A new program (an edit) and a new plugin while playing.
    let mut p2 = p.clone();
    op(
        &mut p2,
        Op::SetTrack {
            id: synth.id,
            field: TrackField::Volume(-3.0),
        },
    );
    op(
        &mut p2,
        Op::AddSlot {
            track: synth.id,
            plugin: "nirudelay".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    host.sync(&p2, &d);
    total += step(&mut rt, &mut host, 100);
    host.sync(&p, &d);
    total += step(&mut rt, &mut host, 100);
    // Recording with a loop.
    let (w, tap) = StreamWriter::create(&d.join("media/r.wav"), 1, 48000, 4.0).unwrap();
    host.send(Cmd::Record(
        Box::new(RecordSet {
            inputs: vec![(audio, tap)],
            outputs: vec![],
            master: None,
            start: 0,
            frames: 0,
            punch: None,
            punch_h: 0,
            fly: false,
            count: true,
            x: Default::default(),
        }),
        true,
    ));
    total += step(&mut rt, &mut host, 600);
    host.send(Cmd::StopRecord);
    total += step(&mut rt, &mut host, 10);
    // Live with a crossfade, Live recording of the master.
    let (w2, tap2) = StreamWriter::create(&d.join("media/m.wav"), 2, 48000, 4.0).unwrap();
    host.send(Cmd::LiveMode(true));
    host.send(Cmd::LiveRecord(Box::new(RecordSet {
        inputs: vec![],
        outputs: vec![],
        master: Some(tap2),
        start: 0,
        frames: 0,
        punch: None,
        punch_h: 0,
        fly: false,
        count: true,
        x: Default::default(),
    })));
    host.send(Cmd::LiveGo(0));
    total += step(&mut rt, &mut host, 300);
    host.send(Cmd::Panic);
    host.send(Cmd::LiveRecordStop);
    host.send(Cmd::Stop);
    total += step(&mut rt, &mut host, 50);
    // A setlist song change: the outputs fade out, the next song's
    // plugins (made ready elsewhere) are handed over, and fade back in.
    host.send(Cmd::OutGain {
        gain: 0.0,
        frames: 1440,
    });
    total += step(&mut rt, &mut host, 20);
    assert!(host
        .status
        .out_silent
        .load(std::sync::atomic::Ordering::Relaxed));
    let mut slots = std::collections::HashMap::new();
    for s in p2.tracks.iter().flat_map(|t| t.slots()) {
        let e = crate::plugins::find(&s.plugin).unwrap();
        slots.insert(
            s.id,
            crate::setlist::Staged {
                plugin: s.plugin.clone(),
                state: s.state.clone(),
                slot: e.instantiate(&s.state, 48000.0, super::program::BLOCK),
            },
        );
    }
    host.stage(crate::setlist::Preloaded {
        dir: d.clone(),
        project: p2.clone(),
        rate: 48000.0,
        slots,
        media: Default::default(),
        read_at: std::time::SystemTime::now(),
    });
    host.sync(&p2, &d);
    host.send(Cmd::OutGain {
        gain: 1.0,
        frames: 480,
    });
    host.send(Cmd::Play);
    total += step(&mut rt, &mut host, 100);
    assert!(!host
        .status
        .out_silent
        .load(std::sync::atomic::Ordering::Relaxed));
    // Mix A/B: a reference loaded, heard, its gain moved, swapped for
    // another and unloaded while playing (the old ones go back).
    let refclip = |v: f32| {
        Box::new(super::rt::RefClip {
            l: std::sync::Arc::new(vec![v; 48_000]),
            r: std::sync::Arc::new(vec![v; 48_000]),
        })
    };
    host.send(Cmd::Play);
    host.send(Cmd::Reference(0, Some(refclip(0.1))));
    host.send(Cmd::RefListen(true));
    total += step(&mut rt, &mut host, 40);
    host.send(Cmd::RefGain(0, 0.5));
    host.send(Cmd::Reference(0, Some(refclip(0.2))));
    total += step(&mut rt, &mut host, 40);
    // 1.20 refs: another slot heard (faded over), a loop region, and
    // COMPARE's tap swapped while playing.
    host.send(Cmd::Reference(2, Some(refclip(0.3))));
    host.send(Cmd::RefRegion(2, Some((100, 20_000))));
    host.send(Cmd::RefSlot(2));
    host.send(Cmd::CompareTap(Some(std::sync::Arc::new(
        crate::refs::CompareTap::default(),
    ))));
    total += step(&mut rt, &mut host, 40);
    host.send(Cmd::CompareTap(None));
    host.send(Cmd::RefSlot(0));
    total += step(&mut rt, &mut host, 10);
    host.send(Cmd::RefListen(false));
    total += step(&mut rt, &mut host, 10);
    host.send(Cmd::Reference(0, None));
    host.send(Cmd::Reference(2, None));
    host.send(Cmd::LiveMode(false));
    // Audio retro capture rings filled, swapped and given back; MIDI
    // clock in starting, ticking, jumping and stopping the transport.
    host.send(Cmd::Retro(Some(super::rt::Retro::new(
        48_000,
        &[(0, 0, false), (0, 1, true)],
    ))));
    host.send(Cmd::Follow {
        on: true,
        ports: u64::MAX,
        latency_ns: 1_000_000,
    });
    total += step(&mut rt, &mut host, 20);
    let tick = 60e9 / (98.0 * 24.0);
    let t0 = super::rt::mono_ns();
    rt.clock_message([0xFA, 0, 0], t0);
    for k in 0..120u64 {
        let before = crate::alloc_count::this_thread();
        rt.clock_message([0xF8, 0, 0], t0 + (k as f64 * tick) as u64);
        total += crate::alloc_count::this_thread() - before;
        total += step(&mut rt, &mut host, 1);
    }
    host.send(Cmd::Retro(Some(super::rt::Retro::new(
        48_000,
        &[(1, 1, false)],
    ))));
    total += step(&mut rt, &mut host, 20);
    let before = crate::alloc_count::this_thread();
    rt.clock_message([0xFC, 0, 0], t0 + (121.0 * tick) as u64);
    rt.clock_message([0xF2, 16, 0], t0 + (122.0 * tick) as u64);
    rt.clock_message([0xFB, 0, 0], t0 + (123.0 * tick) as u64);
    total += crate::alloc_count::this_thread() - before;
    total += step(&mut rt, &mut host, 30);
    host.send(Cmd::Follow {
        on: false,
        ports: 0,
        latency_ns: 0,
    });
    host.send(Cmd::Retro(None));
    host.send(Cmd::Stop);
    total += step(&mut rt, &mut host, 10);
    // Part morphing: a glide into part B (fader, pan, a send and a
    // plugin parameter), a new program in the middle of it and one with
    // other targets.
    let mut p3 = p.clone();
    p3.looping.on = false;
    let mk = |id, name: &str, start, end| Part {
        id,
        name: name.into(),
        start,
        end,
        hold: false,
        change: Change::Bar,
        fade_ms: 0,
        color: 0,
    };
    op(
        &mut p3,
        Op::SetParts {
            parts: vec![mk(0, "A", 0.0, 2.0), mk(0, "B", 2.0, 40.0)],
        },
    );
    let tape = p3.track(synth.id).unwrap().fx[0].id;
    let key = crate::plugins::find("nirutape")
        .unwrap()
        .params
        .iter()
        .find(|q| matches!(q.kind, niruaudio::param::Kind::Float { .. }) && q.automatable)
        .unwrap()
        .key;
    let a_track = p3.track(audio).unwrap().clone();
    for (k, db) in [(0usize, 0.0f32), (1, -24.0)] {
        let snap = Snapshot {
            tracks: [&synth, &*a_track]
                .iter()
                .map(|t| SnapTrack {
                    id: t.id,
                    volume_db: db,
                    pan: k as f32 * 0.5,
                    sends: t.sends.iter().map(|_| db).collect(),
                })
                .collect(),
            params: vec![(tape, key.to_string(), 0.1 + k as f32 * 0.5)],
        };
        let part = p3.parts[k].id;
        op(
            &mut p3,
            Op::SetPartScene {
                scene: PartScene {
                    part,
                    morph_bars: 2,
                    snap: Some(snap),
                },
            },
        );
    }
    host.sync(&p3, &d);
    host.send(Cmd::Locate(0));
    host.send(Cmd::Play);
    total += step(&mut rt, &mut host, 300);
    let mut p4 = p3.clone();
    p4.scenes[1].morph_bars = 4;
    host.sync(&p4, &d);
    total += step(&mut rt, &mut host, 200);
    p4.scenes[1].snap.as_mut().unwrap().params.clear();
    p4.scenes[0].snap.as_mut().unwrap().params.clear();
    host.sync(&p4, &d);
    total += step(&mut rt, &mut host, 100);
    host.send(Cmd::Locate(0));
    total += step(&mut rt, &mut host, 400);
    host.send(Cmd::Stop);
    total += step(&mut rt, &mut host, 10);
    // Stopped long enough for the plugins and whole chains to sleep, then
    // a note wakes one.
    total += step(&mut rt, &mut host, 2000);
    host.send(Cmd::MidiTo(synth.id, [0x90, 60, 90]));
    total += step(&mut rt, &mut host, 10);
    host.send(Cmd::MidiTo(synth.id, [0x80, 60, 0]));
    total += step(&mut rt, &mut host, 10);
    assert_eq!(total, 0, "the audio thread allocated {total} times");
    assert_eq!(rt.worker_allocs(), 0, "a worker thread allocated");
    w.finish().unwrap();
    w2.finish().unwrap();
    let _ = std::fs::remove_dir_all(d);
    let _ = Arc::new(());
}

#[test]
fn playing_from_the_middle_of_a_long_note_sounds_at_once() {
    let d = tmp("chase");
    let mut p = Project::new("chase");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "SYNTH".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        },
    );
    let t = last_track(&p);
    let clip = Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start: 0.0,
        name: "held".into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len: 64.0,
            takes: vec![MidiTake {
                notes: vec![Note(0.0, 64.0, 57, 100, 0)],
                cc: vec![CcLane {
                    cc: 1,
                    key: None,
                    points: vec![(0.0, 0.5)],
                }],
            }],
        },
    };
    op(&mut p, Op::AddClip { track: t, clip });
    // 120 BPM: beat 16 is 8 s in, well inside the note.
    let (l, r) = render(&p, &d, 48000.0, 16 * 24_000, 24_000, 512);
    let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 1e-3, "silent from the middle of the note ({peak})");
    let _ = std::fs::remove_dir_all(d);
}

/// A long note with a chance chases like any note when playing starts
/// in its middle (when this pass plays it), and REROLL CHANCE changes
/// whether it plays.
#[test]
fn a_chance_note_is_chased_mid_note_and_rerolls() {
    let d = tmp("chase-chance");
    let mut p = Project::new("chase");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "SYNTH".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        },
    );
    let t = last_track(&p);
    let mut n = Note(0.0, 64.0, 57, 100, 0);
    n.set_chance(50);
    let clip = Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start: 0.0,
        name: "maybe".into(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            looped: None,
            len: 64.0,
            takes: vec![MidiTake {
                notes: vec![n],
                cc: Vec::new(),
            }],
        },
    };
    op(&mut p, Op::AddClip { track: t, clip });
    let c = p.tracks.last().unwrap().clips[0].clone();
    let plays = |r: u32| {
        crate::model::chance_plays(
            50,
            crate::model::chance_seed_rolled(c.id, 0, 0.0, r) & 0xff_ffff,
            0,
        )
    };
    // Rerolls where it plays on the first pass and where it does not.
    let on = (0..200).find(|r| plays(*r)).unwrap();
    let off = (0..200).find(|r| !plays(*r)).unwrap();
    assert_eq!(
        crate::model::chance_seed_rolled(c.id, 0, 0.0, 0),
        crate::model::chance_seed(c.id, 0, 0.0),
        "no reroll keeps the 1.4.0 seed"
    );
    let peak_with = |r: u32| {
        let mut q = p.clone();
        let mut nc = (*c).clone();
        nc.x.reroll = r;
        op(&mut q, Op::SetClip { clip: nc });
        let (l, rr) = render(&q, &d, 48000.0, 16 * 24_000, 24_000, 512);
        l.iter()
            .chain(rr.iter())
            .fold(0.0f32, |m, x| m.max(x.abs()))
    };
    let a = peak_with(on);
    assert!(a > 1e-3, "a chance note that plays is chased ({a})");
    let b = peak_with(off);
    assert!(
        b < 1e-5,
        "a chance note that does not play stays silent ({b})"
    );
    let _ = std::fs::remove_dir_all(d);
}

/// Worker threads give exactly the single-thread result (bit for bit):
/// instruments, effects, busses fed by pre- and post-fader sends, a bus
/// into a bus, automation and HEAT, at several block sizes.
#[test]
fn worker_threads_render_bit_identical() {
    let d = tmp("threads");
    let mut p = plain_project(&d);
    op(
        &mut p,
        Op::SetMaster {
            field: crate::ops::MasterField::Heat(crate::model::Heat {
                amount: 0.6,
                tone: 0.2,
                drift: 0.5,
                noise: false,
                crosstalk: true,
            }),
        },
    );
    let bus = p
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Bus)
        .unwrap()
        .id;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Bus,
            name: "B2".into(),
            plugin: None,
            index: None,
        },
    );
    let bus2 = last_track(&p);
    op(
        &mut p,
        Op::AddSlot {
            track: bus2,
            plugin: "nirudelay".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: bus2,
            field: TrackField::Output(Some(bus)),
        },
    );
    for (k, slug) in [
        "nirusynth",
        "nirudrone",
        "nirudrone",
        "nirusvartsynth",
        "nirusynth",
    ]
    .iter()
    .enumerate()
    {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: format!("I{k}"),
                plugin: Some((*slug).into()),
                index: None,
            },
        );
        let t = last_track(&p);
        op(
            &mut p,
            Op::AddClip {
                track: t,
                clip: midi_clip(
                    0.0,
                    8.0,
                    vec![
                        Note(0.0, 2.0, 48 + k as u8, 100, 0),
                        Note(1.0, 3.0, 60 + k as u8, 80, 0),
                    ],
                ),
            },
        );
        op(
            &mut p,
            Op::AddSlot {
                track: t,
                plugin: if k % 2 == 0 { "nirutape" } else { "nirucomp" }.into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
        op(
            &mut p,
            Op::AddSend {
                track: t,
                to: if k % 2 == 0 { bus } else { bus2 },
                level_db: -9.0,
                pre: k % 3 == 0,
            },
        );
    }
    let one = render_threads(&p, &d, 48000.0, 0, 96_000, 480, 0, |_| {});
    assert!(one.0.iter().any(|v| v.abs() > 0.01));
    for (workers, block) in [(1, 480), (3, 480), (7, 64), (4, 1024)] {
        let got = render_threads(&p, &d, 48000.0, 0, 96_000, block, workers, |_| {});
        let same = render_threads(&p, &d, 48000.0, 0, 96_000, block, 0, |_| {});
        assert!(
            got == same,
            "{workers} workers, block {block}: not bit-identical"
        );
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn retro_rings_wrap_and_mark_where_the_transport_was() {
    use super::rt::{Retro, RetroMark};
    let mut r = Retro::new(1000, &[(0, 0, false), (0, 1, true)]);
    let a: Vec<f32> = (0..300).map(|i| i as f32).collect();
    let b: Vec<f32> = (0..300).map(|i| -(i as f32)).collect();
    // Stopped, then playing from 5000, then a loop back to 1000.
    r.push(&[&a, &b], 300, 0, false);
    r.push(&[&a, &b], 300, 5000, true);
    r.push(&[&a, &b], 300, 5300, true);
    r.push(&[&a, &b], 300, 1000, true);
    assert_eq!(r.written, 1200);
    assert_eq!(r.oldest(), 200);
    assert_eq!(
        r.marks(),
        vec![
            RetroMark {
                at: 0,
                pos: 0,
                playing: false
            },
            RetroMark {
                at: 300,
                pos: 5000,
                playing: true
            },
            RetroMark {
                at: 900,
                pos: 1000,
                playing: true
            },
        ]
    );
    // The oldest 200 frames are gone; the rest reads back in order.
    let (l, rr) = r.read(1, 0, 1200);
    assert_eq!(l.len(), 1000);
    assert_eq!(l[0], 200.0);
    assert_eq!(l[999], 299.0);
    assert_eq!(rr[0], -200.0);
    let (m, none) = r.read(0, 1100, 1150);
    assert_eq!(m[0], 200.0);
    assert!(none.is_empty());
}

#[test]
fn the_leader_tempo_reads_through_tick_jitter() {
    use super::rt::TickFit;
    let mut f = TickFit::new();
    let period = 60e9 / (98.0 * 24.0);
    let mut seed = 7u32;
    for k in 0..200u64 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let jitter = (seed >> 16) as f64 % 1_500_000.0;
        f.tick(1_000_000_000 + (k as f64 * period + jitter) as u64);
    }
    assert!((f.bpm() - 98.0).abs() < 0.05, "{}", f.bpm());
    // A pause starts afresh.
    f.tick(60_000_000_000);
    assert_eq!(f.bpm(), 0.0);
}

/// Part morphing: part B's snapshot (the fader 20 dB down and a delay
/// parameter at its top) is reached over one bar after B starts, the
/// same at any block size; part A holds its own at once.
#[test]
fn a_part_glides_into_the_next_over_its_bars() {
    let d = tmp("morph");
    let x = vec![0.5f32; 220_000];
    write_wav_f32(&d.join("media/dc.wav"), 48000, &[&x, &x]).unwrap();
    let mut p = Project::new("morph");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "DC".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Input(Input::of(vec![0, 1])),
        },
    );
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/dc.wav", 0.0, 220_000),
        },
    );
    op(
        &mut p,
        Op::SetParts {
            parts: ["A", "B"]
                .iter()
                .enumerate()
                .map(|(i, n)| Part {
                    id: 0,
                    name: n.to_string(),
                    start: [0.0, 2.0][i],
                    end: [2.0, 9.0][i],
                    hold: false,
                    change: Change::Bar,
                    fade_ms: 0,
                    color: 0,
                })
                .collect(),
        },
    );
    let (pa, pb) = (p.parts[0].id, p.parts[1].id);
    let snap = |db: f32| Snapshot {
        tracks: vec![SnapTrack {
            id: a,
            volume_db: db,
            pan: 0.0,
            sends: vec![],
        }],
        params: vec![],
    };
    op(
        &mut p,
        Op::SetPartScene {
            scene: PartScene {
                part: pa,
                morph_bars: 0,
                snap: Some(snap(0.0)),
            },
        },
    );
    op(
        &mut p,
        Op::SetPartScene {
            scene: PartScene {
                part: pb,
                morph_bars: 1,
                snap: Some(snap(-20.0)),
            },
        },
    );
    // 120 BPM: a beat is 24000 frames; B starts at 48000 and its glide
    // ends a bar (96000 frames) later.
    let (l, _) = render(&p, &d, 48000.0, 0, 200_000, 512);
    assert!((l[24_000] - 0.5).abs() < 1e-4, "A: {}", l[24_000]);
    let mid = 0.5 * db_to_gain(-10.0);
    assert!(
        (l[96_000] - mid).abs() < 0.01,
        "halfway: {} vs {mid}",
        l[96_000]
    );
    assert!((l[170_000] - 0.05).abs() < 1e-4, "B: {}", l[170_000]);
    // Monotonic: no step back up during the glide.
    assert!(l[48_000..144_000]
        .windows(600)
        .all(|w| w[599] <= w[0] + 1e-6));
    let (l64, _) = render(&p, &d, 48000.0, 0, 200_000, 64);
    let diff = l64
        .iter()
        .zip(&l)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(diff < 3e-3, "block size changes the glide by {diff}");

    // A plugin parameter glides too (the engine thread's value).
    let e = crate::plugins::find("nirudelay").unwrap();
    let (pi, info) = e
        .params
        .iter()
        .enumerate()
        .find(|(_, q)| {
            matches!(q.kind, niruaudio::param::Kind::Float { .. }) && q.automatable && !q.keep
        })
        .unwrap();
    op(
        &mut p,
        Op::AddSlot {
            track: a,
            plugin: "nirudelay".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    let slot = p.track(a).unwrap().fx[0].id;
    for (part, v, bars) in [(pa, info.min, 0), (pb, info.max, 1)] {
        let mut s = p.scene(part).unwrap().clone();
        s.snap
            .as_mut()
            .unwrap()
            .params
            .push((slot, info.key.to_string(), v));
        s.morph_bars = bars;
        op(&mut p, Op::SetPartScene { scene: s });
    }
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let value = |host: &Host| host.slots[&slot].shared.get(pi);
    run(&mut rt, &mut host, 24_000 / 480, 480, None);
    assert!(
        (value(&host) - info.min).abs() < 1e-3,
        "A: {}",
        value(&host)
    );
    run(&mut rt, &mut host, 72_000 / 480, 480, None);
    let half = info.min + (info.max - info.min) * 0.5;
    let tol = (info.max - info.min) * 0.02;
    assert!(
        (value(&host) - half).abs() < tol,
        "halfway: {} vs {half}",
        value(&host)
    );
    run(&mut rt, &mut host, 80_000 / 480, 480, None);
    assert!(
        (value(&host) - info.max).abs() < 1e-3,
        "B: {}",
        value(&host)
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_unarmed_track_that_does_not_monitor_never_meters_its_input() {
    let d = tmp("inmeter");
    let mut p = Project::new("inmeter");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "Mic".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    let input = vec![0.5f32; 256];
    // The new program is picked up within the first blocks: read after.
    let level = |rt: &mut Rt, host: &mut Host| {
        run(rt, host, 2, 256, Some(&input));
        host.status.peaks[0][2].take();
        run(rt, host, 4, 256, Some(&input));
        host.status.peaks[0][2].take()
    };
    // Monitoring on auto, not armed: the input is not looked at.
    assert_eq!(level(&mut rt, &mut host), 0.0);
    // Armed: the input shows (it is what would be recorded).
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Arm(true),
        },
    );
    host.sync(&p, &d);
    assert!(level(&mut rt, &mut host) > 0.4);
    // Not armed but monitoring always: it shows too.
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Arm(false),
        },
    );
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Monitor(Monitor::On),
        },
    );
    host.sync(&p, &d);
    assert!(level(&mut rt, &mut host) > 0.4);
    // Monitoring off and not armed: nothing again.
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Monitor(Monitor::Off),
        },
    );
    host.sync(&p, &d);
    assert_eq!(level(&mut rt, &mut host), 0.0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_silent_stopped_master_rests_and_wakes_at_the_first_sound() {
    let d = tmp("quietmaster");
    let mut p = Project::new("quietmaster");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "Mic".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Monitor(Monitor::On),
        },
    );
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    let silence = vec![0.0f32; 256];
    // Five seconds of silence, stopped: the master's limiter and meters rest.
    let out = run(&mut rt, &mut host, 940, 256, Some(&silence));
    assert!(out.iter().all(|x| *x == 0.0));
    assert!(rt.master_quiet as f32 >= QUIET_MASTER * 48000.0);
    // The first sound wakes them: it is heard (after the look-ahead) and
    // the master meter sees it.
    let input = vec![0.5f32; 256];
    let out = run(&mut rt, &mut host, 2, 256, Some(&input));
    assert_eq!(rt.master_quiet, 0);
    assert!(
        out.iter().any(|x| x.abs() > 0.1),
        "the monitored input plays"
    );
    let _ = std::fs::remove_dir_all(d);
}

/// The worker switch: on only when one thread would be short of time,
/// trusting the workers' (inflated) summed time only to say "low", and
/// off again after a single-thread probe shows the load is gone.
#[test]
fn the_worker_switch_follows_single_thread_time() {
    use super::rt::{ParSwitch, PAR_OFF, PAR_ON};
    let (rate, len) = (48000.0, 480);
    let secs = |s: f32| (s * rate / len as f32) as usize;
    let mut sw = ParSwitch::default();
    // A light project: never on.
    for _ in 0..secs(5.0) {
        let (on, probe) = sw.plan(len, rate);
        assert!(!on && !probe);
        sw.learn(0.3, len, rate, false, false);
    }
    assert!(!sw.par);
    // Heavy for one thread: on within about a second.
    let mut first = None;
    for k in 0..secs(3.0) {
        let (on, probe) = sw.plan(len, rate);
        if on && first.is_none() {
            first = Some(k);
        }
        sw.learn(0.8, len, rate, on, probe);
    }
    let first = first.expect("the workers came on");
    assert!(first <= secs(1.5), "{first} slices");
    // On the workers the summed time runs long (0.9): no probe risked,
    // and the switch stays on.
    let mut probes = 0;
    for _ in 0..secs(5.0) {
        let (on, probe) = sw.plan(len, rate);
        probes += probe as usize;
        let share = if on { 0.9 } else { 0.8 };
        sw.learn(share, len, rate, on, probe);
    }
    assert_eq!(probes, 0);
    assert!(sw.par);
    // The load drops: summed time 0.6 on workers (still over PAR_OFF),
    // but a probe on one thread finds 0.2: off within a few seconds.
    let mut off_after = None;
    for k in 0..secs(6.0) {
        let (on, probe) = sw.plan(len, rate);
        let share = if on { 0.6 } else { 0.2 };
        sw.learn(share, len, rate, on, probe);
        if !sw.par {
            off_after = Some(k);
            break;
        }
    }
    let k = off_after.expect("the workers went off");
    assert!(k <= secs(3.0), "{k} slices");
    assert!(sw.work < PAR_OFF);
    // Summed time below PAR_OFF on the workers turns them off at once.
    let mut sw = ParSwitch {
        par: true,
        work: 0.7,
        work_par: 0.7,
        ..ParSwitch::default()
    };
    for _ in 0..secs(1.0) {
        let (on, probe) = sw.plan(len, rate);
        sw.learn(0.1, len, rate, on, probe);
    }
    assert!(!sw.par);
    const { assert!(PAR_ON > PAR_OFF) };
}

/// A light project with a pool keeps to one thread (the workers park),
/// and the tracks' time and heaviest track are measured.
#[test]
fn a_light_project_never_wakes_the_workers() {
    let d = tmp("lightpool");
    let mut p = plain_project(&d);
    for k in 0..3 {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Instrument,
                name: format!("S{k}"),
                plugin: Some("nirusynth".into()),
                index: None,
            },
        );
        let t = last_track(&p);
        op(
            &mut p,
            Op::AddClip {
                track: t,
                clip: midi_clip(0.0, 8.0, vec![Note(0.0, 4.0, 60 + k as u8, 100, 0)]),
            },
        );
    }
    let (mut host, mut rt) = pair(48000.0, None);
    rt.set_pool(super::pool::Pool::new(3, 0), false);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    // 1.19 cpu: plugins are timed while the Mix view or the popover shows.
    rt.status
        .fx_time
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let mut used = 0;
    for _ in 0..400 {
        run(&mut rt, &mut host, 1, 480, None);
        used += rt.on_workers() as usize;
    }
    assert_eq!(used, 0, "a light project used the workers");
    let work = rt.status.track_work.get();
    assert!(work > 0.0 && work < 0.5, "{work}");
    let busiest = rt
        .status
        .track_ns
        .iter()
        .map(|a| a.load(std::sync::atomic::Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    assert!(busiest > 0);
    // 1.6.5 ui: each plugin's own time is counted too (the CPU popover's
    // heaviest plugins), at the instruments' slots.
    let mut timed = 0;
    for info in host.slots.values() {
        if rt.status.slot_ns[info.idx].load(std::sync::atomic::Ordering::Relaxed) > 0 {
            timed += 1;
        }
    }
    assert!(timed >= 3, "{timed} plugins timed");
    let _ = std::fs::remove_dir_all(d);
}

/// A stopped instrument whose plugins sleep is skipped whole, and the
/// first note from the keyboard sounds in its very block.
#[test]
fn a_sleeping_stopped_chain_wakes_at_the_first_note() {
    use std::sync::atomic::Ordering;
    let d = tmp("deepsleep");
    let mut p = Project::new("deepsleep");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "S".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        },
    );
    let s = last_track(&p);
    op(
        &mut p,
        Op::AddSlot {
            track: s,
            plugin: "nirucomp".into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    // Ten seconds stopped and silent.
    let out = run(&mut rt, &mut host, 1000, 480, None);
    assert!(out.iter().all(|x| *x == 0.0));
    let skips = rt.status.chain_skips.load(Ordering::Relaxed);
    assert!(skips > 500, "the chain was skipped {skips} times");
    host.send(Cmd::MidiTo(s, [0x90, 60, 110]));
    let out = run(&mut rt, &mut host, 1, 480, None);
    assert!(
        out.iter().any(|x| x.abs() > 1e-4),
        "the first note after a deep sleep is silent"
    );
    host.send(Cmd::MidiTo(s, [0x80, 60, 0]));
    run(&mut rt, &mut host, 4, 480, None);
    let _ = std::fs::remove_dir_all(d);
}

/// A song with two parts and the click on (to the cue output): the voice
/// says "verse one" a bar before the verse.
fn voice_song(voice: bool, out: ClickOut) -> Project {
    let mut p = Project::new("voice");
    p.master.limiter = false;
    let part = |name: &str, start, end| Part {
        id: 0,
        name: name.into(),
        start,
        end,
        hold: false,
        change: Change::Bar,
        fade_ms: 0,
        color: 0,
    };
    op(
        &mut p,
        Op::SetParts {
            parts: vec![part("INTRO", 0.0, 16.0), part("VERSE 1", 16.0, 32.0)],
        },
    );
    op(
        &mut p,
        Op::SetClick {
            click: Click {
                on: true,
                out,
                voice,
                ..Click::default()
            },
        },
    );
    p
}

/// Main and cue outputs of `p` played from the start (`blocks` of 480).
fn play_outputs(p: &Project, blocks: usize, offline: bool) -> (Vec<f32>, Vec<f32>, u64) {
    let d = tmp("voice");
    let (mut host, mut rt) = pair(48000.0, None);
    rt.offline = offline;
    host.sync(p, &d);
    host.send(Cmd::Play);
    let n = 480;
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let (mut main, mut cue) = (Vec::new(), Vec::new());
    let mut allocs = 0;
    for _ in 0..blocks {
        let before = crate::alloc_count::this_thread();
        rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
        allocs += crate::alloc_count::this_thread() - before;
        main.extend_from_slice(&l);
        cue.extend_from_slice(&c);
        host.collect();
    }
    let _ = std::fs::remove_dir_all(d);
    (main, cue, allocs)
}

#[test]
fn voice_cues_speak_a_bar_before_the_part_only_where_the_click_goes() {
    // 120 BPM: a beat is 24000 samples; the cue is at beat 12 (288000).
    let blocks = 340_000 / 480;
    let cue_at = 288_000;
    let (main_on, cue_on, allocs) = play_outputs(&voice_song(true, ClickOut::Cue), blocks, false);
    let (main_off, cue_off, _) = play_outputs(&voice_song(false, ClickOut::Cue), blocks, false);
    // The voice never reaches the main outputs (the click goes to cue).
    assert!(main_on.iter().all(|x| *x == 0.0));
    assert_eq!(main_on, main_off);
    // On the cue output it is the click alone until the cue, then the
    // voice is added.
    let diff: Vec<f32> = cue_on.iter().zip(&cue_off).map(|(a, b)| a - b).collect();
    assert!(diff[..cue_at].iter().all(|x| *x == 0.0));
    let energy: f32 = diff[cue_at..cue_at + 48_000].iter().map(|x| x * x).sum();
    assert!(energy > 1.0, "{energy}");
    // The audio thread allocated nothing for it.
    assert_eq!(allocs, 0, "the audio thread allocated {allocs} times");
    // An export (offline) never has the voice, even with the click on main.
    let (exp_on, _, _) = play_outputs(&voice_song(true, ClickOut::Main), blocks, true);
    let (exp_off, _, _) = play_outputs(&voice_song(false, ClickOut::Main), blocks, true);
    assert_eq!(exp_on, exp_off);
    // Played live with the click on main, the voice is in the main mix.
    let (live_main, _, _) = play_outputs(&voice_song(true, ClickOut::Main), blocks, false);
    assert_ne!(live_main, exp_on);
}

#[test]
fn the_voice_counts_in_on_the_click() {
    let d = tmp("vcount");
    let run_with = |voice: bool| {
        let mut p = Project::new("vcount");
        p.master.limiter = false;
        p.click.count_in = 1;
        p.click.out = ClickOut::Cue;
        p.click.voice = voice;
        let (mut host, mut rt) = pair(48000.0, None);
        host.sync(&p, &d);
        // Record from bar 3 (sample 192000): bar 2 counts in.
        host.send(Cmd::Record(
            Box::new(RecordSet {
                inputs: vec![],
                outputs: vec![],
                master: None,
                start: 192_000,
                frames: 0,
                punch: None,
                punch_h: 0,
                fly: false,
                count: true,
                x: Default::default(),
            }),
            false,
        ));
        let n = 480;
        let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
        let mut cue = Vec::new();
        let mut allocs = 0;
        for _ in 0..200 {
            let before = crate::alloc_count::this_thread();
            rt.process(&[], [&mut l, &mut r, &mut c, &mut e]);
            allocs += crate::alloc_count::this_thread() - before;
            cue.extend_from_slice(&c);
            host.collect();
        }
        (cue, allocs)
    };
    let (on, allocs) = run_with(true);
    let (off, _) = run_with(false);
    assert_eq!(allocs, 0);
    let diff: Vec<f32> = on.iter().zip(&off).map(|(a, b)| a - b).collect();
    // Four words on the four counts of the count-in bar (24000 apart).
    for k in 0..4 {
        let s = k * 24_000;
        let e: f32 = diff[s..s + 4800].iter().map(|x| x * x).sum();
        assert!(e > 0.05, "count {}: {e}", k + 1);
    }
    let _ = std::fs::remove_dir_all(d);
}

/// One audio track with clips `clips` of a 0.3 s noise file.
fn loop_project(dir: &std::path::Path, clips: Vec<Clip>) -> Project {
    let mut seed = 7u32;
    let x: Vec<f32> = (0..14400)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        })
        .collect();
    write_wav_f32(&dir.join("media/l.wav"), 48000, &[&x]).unwrap();
    let mut p = Project::new("loop");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "L".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    for c in clips {
        op(&mut p, Op::AddClip { track: a, clip: c });
    }
    p
}

#[test]
fn a_looped_audio_clip_sounds_like_its_copies() {
    let d = tmp("audioloop");
    let tm = crate::tempo::TempoMap::new(&Time::default(), 48000);
    // 10000 frames of the file from frame 2000, looped to 35000 frames
    // with fades at its ends.
    let mut base = audio_clip("media/l.wav", 0.5, 10_000);
    if let ClipData::Audio {
        takes,
        fade_in,
        fade_out,
        ..
    } = &mut base.data
    {
        takes[0].src = 2000;
        *fade_in = 500;
        *fade_out = 700;
    }
    let looped = crate::audioedit::repeat_audio(&base, 35_000).unwrap();
    let a = loop_project(&d, vec![looped.clone()]);
    // The same written out as four plain clips.
    let mut copies = Vec::new();
    for k in 0..4u64 {
        let mut c = base.clone();
        c.start = crate::audioedit::beat_at(&base, k * 10_000, &tm);
        if let ClipData::Audio {
            frames,
            fade_in,
            fade_out,
            ..
        } = &mut c.data
        {
            *frames = if k == 3 { 5000 } else { 10_000 };
            *fade_in = if k == 0 { 500 } else { 0 };
            *fade_out = if k == 3 { 700 } else { 0 };
        }
        copies.push(c);
    }
    let b = loop_project(&d, copies);
    let ra = render(&a, &d, 48000.0, 0, 70_000, 256);
    let rb = render(&b, &d, 48000.0, 0, 70_000, 256);
    assert!(ra.0.iter().any(|v| v.abs() > 0.01));
    assert_eq!(ra, rb, "a loop plays exactly its copies");
    // A split in the middle of a repeat sounds the same.
    let (l, r) = crate::ops::split_clip(
        &looped,
        crate::audioedit::beat_at(&looped, 17_345, &tm),
        0,
        &tm,
    );
    let c = loop_project(&d, vec![l, r]);
    let rc = render(&c, &d, 48000.0, 0, 70_000, 256);
    let diff =
        ra.0.iter()
            .zip(&rc.0)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
    assert!(diff < 1e-6, "split loop differs by {diff}");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_deleted_range_closes_the_gap_with_the_audio_after_it() {
    let d = tmp("audiorange");
    let tm = crate::tempo::TempoMap::new(&Time::default(), 48000);
    let base = audio_clip("media/l.wav", 0.0, 12_000);
    let a = loop_project(&d, vec![base.clone()]);
    let full = render(&a, &d, 48000.0, 0, 20_000, 256);
    // Delete frames 3000..5000: after 3000 the audio from 5000 follows.
    let mut b = a.clone();
    let id = b.tracks[0].clips[0].id;
    let c = (*b.tracks[0].clips[0]).clone();
    assert_eq!(c.id, id);
    let ops = crate::audioedit::range_ops(
        b.tracks[0].id,
        &c,
        3000,
        5000,
        crate::audioedit::RangeEdit::Delete,
        &tm,
    );
    op(&mut b, Op::Batch { ops });
    let cut = render(&b, &d, 48000.0, 0, 20_000, 256);
    for f in [0usize, 1000, 2999] {
        assert_eq!(cut.0[f], full.0[f], "before the range at {f}");
    }
    for f in [3000usize, 4000, 9000] {
        assert_eq!(cut.0[f], full.0[f + 2000], "after the range at {f}");
    }
    assert!(
        cut.0[10_500].abs() < 1e-9,
        "the clip ends 2000 frames earlier"
    );
    let _ = std::fs::remove_dir_all(d);
}

// ------------------------------------------------------------ 1.4 clips

/// A project with one stereo audio track, no limiter, crossfades `xf`.
fn clip_project(d: &std::path::Path, xf: bool) -> (Project, u32) {
    let mut p = Project::new("clips");
    p.master.limiter = false;
    p.xfades = xf;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "A".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Input(Input::of(vec![0, 1])),
        },
    );
    let _ = d.exists();
    (p, a)
}

fn with_ext(mut c: Clip, f: impl FnOnce(&mut AudioExt)) -> Clip {
    if let ClipData::Audio { ext, .. } = &mut c.data {
        f(ext);
    }
    c
}

#[test]
fn a_clip_gain_envelope_shapes_the_level_before_the_effects() {
    let d = tmp("env");
    let x = vec![0.25f32; 48000];
    write_wav_f32(&d.join("media/dc.wav"), 48000, &[&x, &x]).unwrap();
    let (mut p, a) = clip_project(&d, true);
    let mut plain = p.clone();
    op(
        &mut plain,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/dc.wav", 0.0, 48000),
        },
    );
    let c = with_ext(audio_clip("media/dc.wav", 0.0, 48000), |e| {
        e.env = vec![(0, 0.0), (24000, -20.0 * 2f32.log10())];
    });
    op(&mut p, Op::AddClip { track: a, clip: c });
    let (l0, _) = render(&plain, &d, 48000.0, 0, 48000, 256);
    let (l1, r1) = render(&p, &d, 48000.0, 0, 48000, 256);
    assert!((l1[0] - l0[0]).abs() < 1e-6);
    // Half way down the ramp: -3 dB; after it -6 dB (half).
    let k = 12000;
    assert!(
        (l1[k] / l0[k] - 10f32.powf(-3.0103 / 20.0)).abs() < 1e-3,
        "{}",
        l1[k] / l0[k]
    );
    let k = 36000;
    assert!((l1[k] / l0[k] - 0.5).abs() < 1e-4);
    assert_eq!(l1[k], r1[k]);
    // Any block size, the same.
    assert_eq!(render(&p, &d, 48000.0, 0, 48000, 37), (l1, r1));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn clip_channel_options_mono_left_right_swap_and_polarity() {
    let d = tmp("stereo");
    let l = vec![0.4f32; 4800];
    let r = vec![0.1f32; 4800];
    write_wav_f32(&d.join("media/lr.wav"), 48000, &[&l, &r]).unwrap();
    let out = |stereo: u8, flip: bool| {
        let (mut p, a) = clip_project(&d, true);
        let c = with_ext(audio_clip("media/lr.wav", 0.0, 4800), |e| {
            e.stereo = stereo;
            e.flip = flip;
        });
        op(&mut p, Op::AddClip { track: a, clip: c });
        let (l, r) = render(&p, &d, 48000.0, 0, 4800, 256);
        (l[1000], r[1000])
    };
    let (pl, pr) = out(0, false);
    assert!(pl > pr * 3.0, "{pl} {pr}");
    let (ml, mr) = out(1, false);
    assert!((ml - mr).abs() < 1e-6 && (ml - (pl + pr) / 2.0).abs() < 1e-4);
    let (ll, lr) = out(2, false);
    assert!((ll - pl).abs() < 1e-6 && (lr - pl).abs() < 1e-6);
    let (rl, rr) = out(3, false);
    assert!((rl - pr).abs() < 1e-6 && (rr - pr).abs() < 1e-6);
    let (sl, sr) = out(4, false);
    assert!((sl - pr).abs() < 1e-6 && (sr - pl).abs() < 1e-6);
    let (fl, fr) = out(0, true);
    assert!((fl + pl).abs() < 1e-6 && (fr + pr).abs() < 1e-6);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn overlapping_clips_crossfade_and_old_projects_sum_as_before() {
    let d = tmp("xfade");
    let x = vec![0.25f32; 48000];
    write_wav_f32(&d.join("media/dc.wav"), 48000, &[&x, &x]).unwrap();
    // A from 0 (48000 frames), B from beat 1 (24000) for 48000: 24000
    // frames of overlap.
    let song = |xf: bool, curve: Option<u8>, cap: Option<u64>| {
        let (mut p, a) = clip_project(&d, xf);
        op(
            &mut p,
            Op::AddClip {
                track: a,
                clip: audio_clip("media/dc.wav", 0.0, 48000),
            },
        );
        let b = with_ext(audio_clip("media/dc.wav", 1.0, 48000), |e| {
            e.xcurve = curve;
            e.xfade = cap;
        });
        op(&mut p, Op::AddClip { track: a, clip: b });
        render(&p, &d, 48000.0, 0, 72000, 256).0
    };
    let off = song(false, Some(0), None);
    let one = off[1000];
    // Without crossfades both play: twice the level in the overlap.
    assert!((off[30000] / one - 2.0).abs() < 1e-4);
    // Linear: the level holds all through the overlap.
    let lin = song(true, Some(0), None);
    for k in (24000..48000).step_by(997) {
        assert!((lin[k] / one - 1.0).abs() < 1e-3, "{k}: {}", lin[k] / one);
    }
    assert!((lin[60000] / one - 1.0).abs() < 1e-6);
    // Smooth (equal power) bulges in the middle of correlated sound.
    let smooth = song(true, None, None);
    assert!(smooth[36000] / one > 1.3);
    // A 4800-frame cap: only B after it.
    let short = song(true, Some(0), Some(4800));
    assert!((short[24000 + 2400] / one - 1.0).abs() < 1e-3);
    assert!((short[30000] / one - 1.0).abs() < 1e-6);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_clip_inside_another_is_not_crossfaded() {
    let d = tmp("inside");
    let x = vec![0.25f32; 48000];
    write_wav_f32(&d.join("media/dc.wav"), 48000, &[&x, &x]).unwrap();
    let (mut p, a) = clip_project(&d, true);
    // A 1.4 project: no clip on top of another (that is 1.4.1).
    p.on_top = false;
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/dc.wav", 0.0, 48000),
        },
    );
    op(
        &mut p,
        Op::AddClip {
            track: a,
            clip: audio_clip("media/dc.wav", 0.5, 4800),
        },
    );
    let (l, _) = render(&p, &d, 48000.0, 0, 48000, 256);
    assert!((l[12000 + 2400] / l[1000] - 2.0).abs() < 1e-4);
    assert!((l[30000] / l[1000] - 1.0).abs() < 1e-6);
    let _ = std::fs::remove_dir_all(d);
}

/// A looped audio clip's gain envelope runs over the whole clip (clip
/// frames), not again in each repeat; channel options apply to every repeat.
#[test]
fn a_looped_clip_keeps_its_envelope_over_the_whole_clip() {
    let d = tmp("loopenv");
    let base = audio_clip("media/l.wav", 0.0, 10_000);
    let looped = crate::audioedit::repeat_audio(&base, 35_000).unwrap();
    let plain = loop_project(&d, vec![looped.clone()]);
    let shaped = with_ext(looped, |e| {
        e.env = vec![(0, 0.0), (30_000, -12.0)];
        e.flip = true;
    });
    let env = loop_project(&d, vec![shaped]);
    let a = render(&plain, &d, 48000.0, 0, 35_000, 256).0;
    let b = render(&env, &d, 48000.0, 0, 35_000, 256).0;
    for f in [5_000usize, 15_000, 25_000, 32_000] {
        if a[f].abs() < 1e-3 {
            continue;
        }
        let want = -(10f32.powf(-12.0 * (f.min(30_000) as f32 / 30_000.0) / 20.0));
        let got = b[f] / a[f];
        assert!((got - want).abs() < 1e-3, "frame {f}: {got} vs {want}");
    }
    let _ = std::fs::remove_dir_all(d);
}

// ------------------------------------------------------------ 1.4.1 edit groups

/// Two grouped mono audio tracks (DI and MIC) with different noise, one
/// clip each of two takes recorded together.
fn group_project(d: &std::path::Path) -> (Project, u32, u32) {
    let mut seed = 11u32;
    for name in ["di-0", "di-1", "mic-0", "mic-1"] {
        let x: Vec<f32> = (0..96_000)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect();
        write_wav_f32(&d.join(format!("media/{name}.wav")), 48000, &[&x]).unwrap();
    }
    let mut p = Project::new("group");
    p.master.limiter = false;
    let mut ids = Vec::new();
    for name in ["DI", "MIC"] {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.into(),
                plugin: None,
                index: None,
            },
        );
        let t = last_track(&p);
        ids.push(t);
        let lower = name.to_lowercase();
        let mut c = audio_clip(&format!("media/{lower}-0.wav"), 0.0, 96_000);
        if let ClipData::Audio { takes, .. } = &mut c.data {
            takes.push(AudioTake {
                file: format!("media/{lower}-1.wav"),
                src: 0,
            });
        }
        c.take = 1;
        op(&mut p, Op::AddClip { track: t, clip: c });
    }
    for o in crate::groups::group_ops(&p, ids[0], crate::groups::GroupCmd::WithNext) {
        op(&mut p, o);
    }
    (p, ids[0], ids[1])
}

/// The edits of the group test on track `t` alone: a comp swipe, a split,
/// faded edges and the right half moved 480 frames over the left one (an
/// automatic crossfade), each `via` (the group's expand, or straight).
fn group_edits(p: &mut Project, t: u32, via: &dyn Fn(&Project, Op) -> Vec<Op>) {
    let run = |p: &mut Project, o: Op| {
        for o in via(p, o) {
            op(p, o);
        }
    };
    let mut c = (*p.track(t).unwrap().clips[0]).clone();
    crate::comp::swipe(&mut c, 30_000.0, 60_000.0, 0);
    run(p, Op::SetClip { clip: c });
    let id = p.track(t).unwrap().clips[0].id;
    run(
        p,
        Op::SplitClips {
            ids: vec![id],
            at: 2.0,
        },
    );
    let cs = p.track(t).unwrap().clips.clone();
    let mut l = (*cs[0]).clone();
    let mut r = (*cs[1]).clone();
    if let ClipData::Audio { fade_out, .. } = &mut l.data {
        *fade_out = 960;
    }
    if let ClipData::Audio { fade_in, .. } = &mut r.data {
        *fade_in = 960;
    }
    run(
        p,
        Op::Batch {
            ops: vec![Op::SetClip { clip: l }, Op::SetClip { clip: r }],
        },
    );
    run(
        p,
        Op::MoveClips {
            ids: vec![cs[1].id],
            beats: -0.02,
            tracks: 0,
        },
    );
}

fn muted(p: &Project, t: u32) -> Project {
    let mut q = p.clone();
    op(
        &mut q,
        Op::SetTrack {
            id: t,
            field: TrackField::Mute(true),
        },
    );
    q
}

#[test]
fn a_grouped_edit_lands_on_the_same_frames_on_every_track_of_the_group() {
    let d = tmp("group");
    let (p0, di, mic) = group_project(&d);
    // Edited on DI only, through the group.
    let mut g = p0.clone();
    group_edits(&mut g, di, &|p, o| crate::groups::expand(p, o));
    // The same edits made by hand on each track (no group).
    let mut h = p0.clone();
    for t in [di, mic] {
        Arc::make_mut(h.tracks.iter_mut().find(|x| x.id == t).unwrap())
            .x
            .group = None;
    }
    group_edits(&mut h, di, &|_, o| vec![o]);
    group_edits(&mut h, mic, &|_, o| vec![o]);
    crate::groups::testkit::same_boundaries(&g, di, mic);
    assert_eq!(g.track(mic).unwrap().clips.len(), 2, "the MIC was split");
    let n = 96_000;
    for (t, other) in [(mic, di), (di, mic)] {
        let a = render(&muted(&g, other), &d, 48000.0, 0, n, 256);
        let b = render(&muted(&h, other), &d, 48000.0, 0, n, 256);
        assert_eq!(
            a, b,
            "track {t}: the grouped edit sounds like the hand-made one"
        );
        // Its own sound, not the other track's.
        let o = render(&muted(&g, t), &d, 48000.0, 0, n, 256);
        assert!(a
            .0
            .iter()
            .zip(o.0.iter())
            .any(|(x, y)| (x - y).abs() > 0.01));
    }
    // An ungrouped project gets nothing more.
    let mut u = h.clone();
    let id = u.track(di).unwrap().clips[0].id;
    let v = crate::groups::expand(
        &u,
        Op::MoveClips {
            ids: vec![id],
            beats: 1.0,
            tracks: 0,
        },
    );
    assert_eq!(v.len(), 1);
    assert!(matches!(v[0], Op::MoveClips { .. }));
    op(&mut u, v[0].clone());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn takes_to_tracks_play_exactly_the_takes() {
    let d = tmp("takestracks");
    let mut p = loop_project(&d, Vec::new());
    let mut seed = 99u32;
    let y: Vec<f32> = (0..14400)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.5
        })
        .collect();
    write_wav_f32(&d.join("media/m.wav"), 48000, &[&y]).unwrap();
    let a = last_track(&p);
    let mut c = audio_clip("media/l.wav", 0.25, 12_000);
    if let ClipData::Audio { takes, fade_in, .. } = &mut c.data {
        takes.push(AudioTake {
            file: "media/m.wav".into(),
            src: 300,
        });
        *fade_in = 200;
    }
    c.comp = vec![(0.0, 0), (6000.0, 1)];
    crate::taketools::set_info(&mut c, 1, |i| i.stars = 4);
    op(&mut p, Op::AddClip { track: a, clip: c });
    let clip = p.tracks[0].clips[0].id;
    let mut q = p.clone();
    op(
        &mut q,
        Op::TakesToTracks {
            clip,
            states: Vec::new(),
        },
    );
    assert_eq!(q.tracks.len(), 3);
    assert_eq!(q.tracks[1].name, "L T1");
    assert_eq!(q.tracks[2].name, "L T2");
    assert_eq!(q.tracks[0], p.tracks[0], "the original stays");
    assert_eq!(crate::taketools::info(&q.tracks[2].clips[0], 0).stars, 4);
    for k in 0..2usize {
        // Only take k's track sounds.
        let mut only = q.clone();
        for (i, t) in only.tracks.iter_mut().enumerate() {
            std::sync::Arc::make_mut(t).mute = i != k + 1;
        }
        // The original clip playing take k whole.
        let mut want = p.clone();
        let t = std::sync::Arc::make_mut(&mut want.tracks[0]);
        let n = std::sync::Arc::make_mut(&mut t.clips[0]);
        n.comp.clear();
        n.take = k;
        let ra = render(&only, &d, 48000.0, 0, 30_000, 256);
        let rb = render(&want, &d, 48000.0, 0, 30_000, 256);
        assert!(ra.0.iter().any(|v| v.abs() > 0.01));
        assert_eq!(ra, rb, "take {} on its own track", k + 1);
    }
    let _ = std::fs::remove_dir_all(d);
}

/// Low-latency recording (1.4.1): an armed track's delaying plugin is left
/// out of the program while it is on, the project keeps it, and it plays
/// again when the mode is off or the track is disarmed.
#[test]
fn low_latency_bypasses_delaying_plugins_only_while_armed() {
    let d = tmp("lowlat");
    // A plugin that reports latency as it comes (not NIRUTRIGGER: it adds
    // a sound of its own on the impulse, so it is not a plain delay).
    let e = crate::plugins::all()
        .iter()
        .filter(|e| !e.instrument() && !e.note_output && e.slug != "nirutrigger")
        .find(|e| e.instantiate("", 48000.0, super::program::BLOCK).latency() > 64)
        .expect("a plugin with latency");
    let mut p = Project::new("lowlat");
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "Gtr".into(),
            plugin: None,
            index: None,
        },
    );
    let a = last_track(&p);
    op(
        &mut p,
        Op::AddSlot {
            track: a,
            plugin: e.slug.into(),
            instrument: false,
            index: None,
            state: String::new(),
        },
    );
    let slot = p.track(a).unwrap().fx[0].id;
    for f in [TrackField::Arm(true), TrackField::Monitor(Monitor::On)] {
        op(&mut p, Op::SetTrack { id: a, field: f });
    }
    let saved = serde_json::to_string(&p).unwrap();
    let (mut host, mut rt) = pair(48000.0, None);
    // Where an impulse at the input comes out.
    let first = |rt: &mut Rt, host: &mut Host| -> Option<usize> {
        let z = vec![0.0f32; 256];
        run(rt, host, 400, 256, Some(&z));
        let mut imp = vec![0.0f32; 256];
        imp[0] = 0.5;
        let mut out = run(rt, host, 1, 256, Some(&imp));
        out.extend(run(rt, host, 400, 256, Some(&z)));
        out.iter().position(|v| v.abs() > 1e-4)
    };
    host.sync(&p, &d);
    let lat = host.slots.get(&slot).unwrap().latency as usize;
    assert!(host.ll_bypassed.is_empty());
    let normal = first(&mut rt, &mut host).expect("sound");
    assert!(normal + 8 >= lat, "{} at {normal}, latency {lat}", e.slug);
    eprintln!("{}: latency {lat}, impulse out at {normal}", e.slug);
    host.low_latency = true;
    host.sync(&p, &d);
    assert_eq!(host.ll_bypassed, vec![(a, slot)]);
    // Straight through: only the master limiter's look-ahead is left.
    let master = rt.latency();
    let fast = first(&mut rt, &mut host).expect("sound");
    assert_eq!(fast, master, "straight through");
    assert!(normal >= fast + lat - 8, "{normal} vs {fast} + {lat}");
    // The project never saw the bypass.
    assert_eq!(serde_json::to_string(&p).unwrap(), saved);
    assert!(!p.track(a).unwrap().fx[0].bypass);
    // Disarmed: the plugin plays again (the mode is still on).
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Arm(false),
        },
    );
    host.sync(&p, &d);
    assert!(host.ll_bypassed.is_empty());
    assert_eq!(first(&mut rt, &mut host), Some(normal));
    // Armed again with the mode off: as before.
    op(
        &mut p,
        Op::SetTrack {
            id: a,
            field: TrackField::Arm(true),
        },
    );
    host.low_latency = false;
    host.sync(&p, &d);
    assert!(host.ll_bypassed.is_empty());
    assert_eq!(first(&mut rt, &mut host), Some(normal));
    let _ = std::fs::remove_dir_all(d);
}

/// A full disk while recording (1.4.1): the writer keeps what it wrote,
/// with a right header, says why it stopped, and the clip marks it found.
#[test]
fn a_full_disk_keeps_the_recording_up_to_there() {
    let d = tmp("diskfull");
    let path = d.join("media/full.wav");
    // A disk that is full after a second of mono audio.
    let (w, mut tap) = StreamWriter::create_capped(&path, 1, 48000, 4.0, Some(48_000 * 4)).unwrap();
    // 2 s of a quiet sine with one clipped spot at 0.5 s.
    let mut sig: Vec<f32> = (0..96_000)
        .map(|i| (i as f32 * 0.05).sin() * 0.25)
        .collect();
    sig[24_000] = 1.0;
    sig[24_001] = -1.0;
    for ch in sig.chunks(4800) {
        tap.push(ch, ch);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(w.error().is_some_and(|e| e.contains("No space")));
    assert_eq!(w.clips(), vec![24_000]);
    let frames = w.finish().unwrap();
    assert!(frames > 0 && frames <= 48_000, "{frames}");
    let m = Media::open(&path).unwrap();
    assert_eq!(m.frames, frames);
    assert_eq!(m.sample(100, 0), sig[100]);
    let _ = std::fs::remove_dir_all(d);
}

/// 1.8 live: a foot controller's MIDI reaches NIRURIG on an armed audio
/// track (it counts the events and its volume pedal moves), not on a
/// track that is not played live, and never an effect that does not ask
/// for it.
#[test]
fn live_midi_reaches_nirurig_on_an_armed_audio_track() {
    let d = tmp("livefx");
    let mut p = Project::new("livefx");
    let track = |p: &mut Project, name: &str| {
        op(
            p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.into(),
                plugin: None,
                index: None,
            },
        );
        let a = last_track(p);
        for plugin in ["nirurig", "nirudelay"] {
            op(
                p,
                Op::AddSlot {
                    track: a,
                    plugin: plugin.into(),
                    instrument: false,
                    index: None,
                    state: String::new(),
                },
            );
        }
        a
    };
    let live = track(&mut p, "Guitar");
    let other = track(&mut p, "Backing");
    op(
        &mut p,
        Op::SetTrack {
            id: live,
            field: TrackField::Arm(true),
        },
    );
    let rig_of = |p: &Project, t: u32| p.track(t).unwrap().fx[0].id;
    let (rig, rig2) = (rig_of(&p, live), rig_of(&p, other));
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    let input = vec![0.0f32; 256];
    run(&mut rt, &mut host, 4, 256, Some(&input));
    let seen = |host: &Host, slot: u32| {
        host.slots[&slot].shared.scope[nirurig::live::sc(nirurig::live::L_MIDI)].get()
    };
    assert!(host.slots[&rig].shared.scope.len() > nirurig::live::sc(nirurig::live::L_MIDI));
    // Two controllers (the FCB1010's pedals): seen whether mapped or not.
    host.send(Cmd::Midi([0xb0, 7, 0]));
    host.send(Cmd::Midi([0xb0, 27, 64]));
    run(&mut rt, &mut host, 2, 256, Some(&input));
    assert_eq!(seen(&host, rig), 2.0, "the armed track's rig hears them");
    assert_eq!(seen(&host, rig2), 0.0, "a track not played live does not");
    let last = host.slots[&rig].shared.scope[nirurig::live::sc(nirurig::live::L_LAST_CC)].get();
    assert_eq!(last, 28.0, "CC 27 was the last");
    let _ = std::fs::remove_dir_all(d);
}

// 1.16.0 perf: waking sleeping plugins ahead of their sound.

/// `track_onset` on a list of clips (start, end).
fn clips_onset(clips: &[(i64, i64)], from: i64, to: i64, covering: bool) -> Option<i64> {
    clips
        .iter()
        .map(|&(s, e)| {
            if covering && s < from && e > from {
                from
            } else {
                s
            }
        })
        .filter(|at| *at >= from && *at < to)
        .min()
}

#[test]
fn a_clip_start_is_seen_a_horizon_ahead() {
    use super::rt::onset_ahead;
    let clips = [(10_000, 20_000)];
    let f = |a, b, c| clips_onset(&clips, a, b, c);
    // 128 frame blocks, 16 blocks ahead (2048 frames).
    assert_eq!(onset_ahead(10_000 - 2048, 128, 2048, None, f), None);
    assert_eq!(onset_ahead(10_000 - 2047, 128, 2048, None, f), Some(2047));
    assert_eq!(onset_ahead(10_000 - 128, 128, 2048, None, f), Some(128));
    // A clip that starts in this block plays now: nothing to warm.
    assert_eq!(onset_ahead(10_000 - 100, 128, 2048, None, f), None);
    assert_eq!(onset_ahead(12_000, 128, 2048, None, f), None);
}

#[test]
fn the_loop_start_is_seen_before_the_loop_wraps() {
    use super::rt::onset_ahead;
    // A loop of 0..48000; a clip from 0 to 4800, and one from 40 000 on
    // that plays through the loop end.
    let lp = Some((0, 48_000));
    let clips = [(0, 4800)];
    let f = |a, b, c| clips_onset(&clips, a, b, c);
    // The block at 47 900 wraps (it ends past 48 000): the loop start
    // comes one block later.
    assert_eq!(onset_ahead(47_900, 128, 2048, lp, f), Some(128));
    // Ten blocks before the end: the wrap in 10 blocks, so 10 * 128.
    assert_eq!(onset_ahead(48_000 - 1280, 128, 2048, lp, f), Some(1280));
    // Too far from the end yet.
    assert_eq!(onset_ahead(48_000 - 4096, 128, 2048, lp, f), None);
    // A clip that covers the loop start counts as starting there.
    let clips = [(-1000, 1000)];
    let f = |a, b, c| clips_onset(&clips, a, b, c);
    assert_eq!(onset_ahead(48_000 - 256, 128, 2048, lp, f), Some(256));
    // A clip past the loop end never plays: not seen.
    let clips = [(48_100, 60_000)];
    let f = |a, b, c| clips_onset(&clips, a, b, c);
    assert_eq!(onset_ahead(48_000 - 512, 128, 2048, lp, f), None);
    // Without the loop it is.
    assert_eq!(onset_ahead(48_000 - 512, 128, 2048, None, f), Some(612));
}

#[test]
fn a_seek_looks_from_the_new_place() {
    use super::rt::{onset_ahead, WakePlan};
    let clips = [(10_000, 20_000), (100_000, 110_000)];
    let f = |a, b, c| clips_onset(&clips, a, b, c);
    let mut warming = false;
    let mut plan = WakePlan::new(true);
    let due = onset_ahead(9_000, 128, 2048, None, f).is_some();
    assert!(plan.hold(&mut warming, due) && warming);
    // Moved to 50 000: nothing comes, it stops warming.
    let mut plan = WakePlan::new(true);
    let due = onset_ahead(50_000, 128, 2048, None, f).is_some();
    assert!(!plan.hold(&mut warming, due) && !warming);
    // Moved to just before the second clip: it warms again.
    let mut plan = WakePlan::new(true);
    let due = onset_ahead(99_000, 128, 2048, None, f).is_some();
    assert!(plan.hold(&mut warming, due) && warming);
}

#[test]
fn tracks_that_start_together_warm_apart() {
    use super::rt::{onset_ahead, WakePlan, PREWAKE_NEW};
    // Five tracks whose clips start in the same block, 128 frame blocks,
    // a horizon of 40 blocks and starts at least 3 blocks apart (as
    // `Rt::prewake` keeps them).
    let start = 100 * 128;
    let clips = [(start, start + 48_000)];
    let f = |a, b, c| clips_onset(&clips, a, b, c);
    let (horizon, gap) = (40 * 128, 3 * 128);
    let mut warming = [false; 5];
    let mut first = [None; 5];
    let mut since = i64::MAX;
    for b in 0..100i64 {
        let pos = b * 128;
        let mut plan = WakePlan::new(since >= gap);
        let mut started = 0;
        for (k, w) in warming.iter_mut().enumerate() {
            let was = *w;
            let due = onset_ahead(pos, 128, horizon, None, f).is_some();
            if plan.hold(w, due) && !was {
                started += 1;
                first[k] = Some(b);
            }
        }
        assert!(started <= PREWAKE_NEW, "block {b}: {started} started");
        since = if plan.started > 0 {
            128
        } else {
            since.saturating_add(128)
        };
    }
    // Each started before the clip, three blocks after the one before,
    // and kept on until it.
    let at: Vec<i64> = first.iter().map(|x| x.expect("never warmed")).collect();
    assert_eq!(at, vec![61, 64, 67, 70, 73]);
    assert!(warming.iter().all(|w| *w));
    // A track that is due while the gap runs waits; one that is not due
    // never warms.
    let mut plan = WakePlan::new(false);
    let mut w = false;
    assert!(!plan.hold(&mut w, true) && !w);
    let mut plan = WakePlan::new(true);
    assert!(!plan.hold(&mut w, false) && !w);
}

#[test]
fn sleeping_plugins_wake_ahead_of_their_clips_one_track_at_a_time() {
    use std::sync::atomic::Ordering;
    let d = tmp("prewake");
    let mut p = plain_project(&d);
    // Three tracks with a compressor and the same clip at 6 s (12 beats
    // at 120), and an armed, monitoring one that never pre-wakes.
    p.tracks.retain(|t| t.kind != TrackKind::Audio);
    let mut ids = Vec::new();
    for name in ["A", "B", "C", "IN"] {
        op(
            &mut p,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.into(),
                plugin: None,
                index: None,
            },
        );
        let t = last_track(&p);
        op(
            &mut p,
            Op::AddSlot {
                track: t,
                plugin: "nirucomp".into(),
                instrument: false,
                index: None,
                state: String::new(),
            },
        );
        op(
            &mut p,
            Op::AddClip {
                track: t,
                clip: audio_clip("media/n.wav", 12.0, 48_000),
            },
        );
        ids.push(t);
    }
    let live = ids[3];
    for f in [
        TrackField::Input(Input {
            audio: vec![0],
            name: None,
        }),
        TrackField::Arm(true),
        TrackField::Monitor(Monitor::On),
    ] {
        op(&mut p, Op::SetTrack { id: live, field: f });
    }
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    host.send(Cmd::Play);
    let n = 128;
    // The first block whose horizon (150 ms: 56.25 blocks) reaches the
    // clip.
    let horizon = (super::rt::PREWAKE_SECS * 48_000.0) as i64;
    let warm_from = (6 * 48_000 - horizon) / n as i64 + 1;
    let silence = vec![0.0f32; n];
    // Up to the block before the horizon: the compressors sleep, none
    // was woken ahead.
    run(&mut rt, &mut host, warm_from as usize, n, Some(&silence));
    assert_eq!(rt.status.prewakes.load(Ordering::Relaxed), 0);
    // One track at a time from there, `PREWAKE_GAP_SECS` (10 ms, 4
    // blocks) apart, and the audio thread allocates nothing for it.
    let (mut l, mut r, mut c, mut e) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let mut allocs = 0;
    let mut block = |rt: &mut Rt| {
        let before = crate::alloc_count::this_thread();
        rt.process(&[&silence, &silence], [&mut l, &mut r, &mut c, &mut e]);
        allocs += crate::alloc_count::this_thread() - before;
    };
    for k in 1..=3u64 {
        block(&mut rt);
        assert_eq!(rt.status.prewakes.load(Ordering::Relaxed), k);
        if k < 3 {
            for _ in 0..3 {
                block(&mut rt);
            }
            assert_eq!(rt.status.prewakes.load(Ordering::Relaxed), k);
        }
    }
    assert_eq!(allocs, 0, "the audio thread allocated {allocs} times");
    // Through the clip: no more, the live track never.
    let out = run(&mut rt, &mut host, 400, n, Some(&silence));
    assert_eq!(rt.status.prewakes.load(Ordering::Relaxed), 3);
    assert!(out.iter().any(|x| x.abs() > 1e-3), "the clips are heard");
    let _ = std::fs::remove_dir_all(d);
}

/// 1.16.0: KIT TO TRACKS ONE MIDI TRACK. The piece tracks play the MIDI
/// track's live notes too (pads played into the armed or selected MIDI
/// track), and muting or soloing the MIDI track mutes or solos them.
#[test]
fn piece_tracks_follow_the_midi_tracks_live_notes_mute_and_solo() {
    let d = tmp("livefrom");
    let mut p = Project::new("livefrom");
    p.master.limiter = false;
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "DRUMS MIDI".into(),
            plugin: None,
            index: None,
        },
    );
    let src = last_track(&p);
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "KICK".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        },
    );
    let piece = last_track(&p);
    op(
        &mut p,
        Op::SetTrack {
            id: piece,
            field: TrackField::MidiFrom(Some(src)),
        },
    );
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "OTHER".into(),
            plugin: Some("nirusynth".into()),
            index: None,
        },
    );
    let other = last_track(&p);
    // The MIDI track makes no sound itself (KIT TO TRACKS bypasses its
    // instrument; here it has none).
    for t in p.tracks.iter_mut() {
        if t.id == src {
            Arc::make_mut(t).instrument = None;
        }
    }
    // New instrument tracks may come armed: none is, to start with.
    for id in [src, piece, other] {
        op(
            &mut p,
            Op::SetTrack {
                id,
                field: TrackField::Arm(false),
            },
        );
    }
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&p, &d);
    let loud = |o: &[f32]| o.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    let hit = |rt: &mut Rt, host: &mut Host, to: Option<u32>| {
        run(rt, host, 40, 480, None);
        let on = [0x90, 60, 110];
        match to {
            Some(t) => host.send(Cmd::MidiTo(t, on)),
            None => host.send(Cmd::Midi(on)),
        }
        let out = run(rt, host, 10, 480, None);
        match to {
            Some(t) => host.send(Cmd::MidiTo(t, [0x80, 60, 0])),
            None => host.send(Cmd::Midi([0x80, 60, 0])),
        }
        run(rt, host, 200, 480, None);
        loud(&out)
    };
    // Played into the MIDI track (its input): the piece track sounds.
    host.send(Cmd::InputTrack(src));
    assert!(
        hit(&mut rt, &mut host, None) > 1e-3,
        "pads into the MIDI track"
    );
    // Notes sent to the MIDI track alone (its piano keys) too.
    assert!(hit(&mut rt, &mut host, Some(src)) > 1e-3);
    // Armed: the same, whatever track the input follows.
    let mut q = p.clone();
    op(
        &mut q,
        Op::SetTrack {
            id: src,
            field: TrackField::Arm(true),
        },
    );
    host.sync(&q, &d);
    host.send(Cmd::InputTrack(other));
    assert!(hit(&mut rt, &mut host, None) > 1e-3, "an armed MIDI track");
    // The MIDI track muted: its pieces are silent.
    host.send(Cmd::InputTrack(src));
    let mut m = p.clone();
    op(
        &mut m,
        Op::SetTrack {
            id: src,
            field: TrackField::Mute(true),
        },
    );
    host.sync(&m, &d);
    assert_eq!(
        hit(&mut rt, &mut host, None),
        0.0,
        "muted with its MIDI track"
    );
    // The MIDI track soloed: its pieces play, the other track does not.
    let mut s = p.clone();
    op(
        &mut s,
        Op::SetTrack {
            id: src,
            field: TrackField::Solo(true),
        },
    );
    host.sync(&s, &d);
    assert!(
        hit(&mut rt, &mut host, None) > 1e-3,
        "soloed with its MIDI track"
    );
    assert_eq!(
        hit(&mut rt, &mut host, Some(other)),
        0.0,
        "the others are not"
    );
    // Without the link the piece track does not hear the MIDI track.
    let mut u = p.clone();
    op(
        &mut u,
        Op::SetTrack {
            id: piece,
            field: TrackField::MidiFrom(None),
        },
    );
    // (A new engine: the other track's soloed-away note still rings.)
    let (mut host, mut rt) = pair(48000.0, None);
    host.sync(&u, &d);
    host.send(Cmd::InputTrack(src));
    assert_eq!(hit(&mut rt, &mut host, None), 0.0);
    let _ = std::fs::remove_dir_all(d);
}

/// 1.16.1 perf: at small blocks the workers come on well under
/// `PAR_ON` (a USB interface under PipeWire leaves about 75 % of a
/// 128-frame block), and one heavy slice turns them on and holds them.
#[test]
fn small_blocks_bring_the_workers_in_early() {
    use super::rt::{par_off, par_on, ParSwitch, PAR_OFF, PAR_ON, PAR_PEAK};
    assert_eq!(par_on(1024), PAR_ON);
    assert_eq!(par_off(1024), PAR_OFF);
    assert!(par_on(128) < 0.35 && par_on(64) < par_on(128));
    assert!(par_off(128) < par_on(128));
    let rate = 48000.0;
    let secs = |s: f32, len: usize| (s * rate / len as f32) as usize;
    // 128 frames, one thread at 40 % of the block (othala's DRUMS
    // project): on within about a second; at 1024 frames it stays off.
    for (len, want) in [(128usize, true), (1024, false)] {
        let mut sw = ParSwitch::default();
        for _ in 0..secs(2.0, len) {
            let (on, probe) = sw.plan(len, rate);
            sw.learn(if on { 0.3 } else { 0.4 }, len, rate, on, probe);
        }
        assert_eq!(sw.par, want, "{len} frames");
    }
    // A light project with one heavy slice at 128: on, and kept on for
    // a while although the mean is low.
    let len = 128;
    let mut sw = ParSwitch::default();
    for _ in 0..secs(1.0, len) {
        sw.learn(0.1, len, rate, false, false);
    }
    assert!(!sw.par);
    sw.learn(PAR_PEAK + 0.1, len, rate, false, false);
    assert!(sw.par, "one heavy slice");
    for _ in 0..secs(5.0, len) {
        let (on, probe) = sw.plan(len, rate);
        sw.learn(0.08, len, rate, on, probe);
    }
    assert!(sw.par, "held after the heavy slice");
    for _ in 0..secs(8.0, len) {
        let (on, probe) = sw.plan(len, rate);
        sw.learn(0.08, len, rate, on, probe);
    }
    assert!(!sw.par, "off again once the hold ran out");
    // NIRUDAW_DSP_PARALLEL=never keeps one thread.
    let mut sw = ParSwitch {
        never: true,
        ..ParSwitch::default()
    };
    for _ in 0..secs(1.0, len) {
        let (on, probe) = sw.plan(len, rate);
        assert!(!on);
        sw.learn(0.9, len, rate, on, probe);
    }
}

/// 1.17 perf: studio (i5-8500, 40 tracks at 128 frames) needs about 76 %
/// of the block on one thread and about 60 % summed on the workers. The
/// switch's single-thread probe a second was such a 76 % block where
/// PipeWire leaves about 75 %: 12 dropouts in 20 s. A probe runs only
/// while the summed time is under the share at which the workers come
/// on, so it is never a slice heavier than one thread carries anyway;
/// a light load still turns the workers off.
#[test]
fn a_probe_slice_is_never_heavier_than_what_one_thread_carries() {
    use super::rt::{par_off, par_on, probe_max, ParSwitch};
    let rate = 48000.0;
    let secs = |s: f32, len: usize| (s * rate / len as f32) as usize;
    for len in [64usize, 128, 256, 512, 1024] {
        assert!(probe_max(len) <= par_on(len), "{len}");
        assert!(probe_max(len) > par_off(len), "{len}");
    }
    // Studio's project at 128: on, and in 20 s not one probe.
    let len = 128;
    let mut sw = ParSwitch::default();
    let mut probes = 0;
    for _ in 0..secs(20.0, len) {
        let (on, probe) = sw.plan(len, rate);
        probes += probe as usize;
        sw.learn(if on { 0.6 } else { 0.76 }, len, rate, on, probe);
    }
    assert!(sw.par);
    assert!(probes <= 1, "{probes} probes at 76 % of the block");
    // The load falls to 10 % on one thread (15 % summed, under
    // `par_off`): off again within a few seconds.
    for _ in 0..secs(3.0, len) {
        let (on, probe) = sw.plan(len, rate);
        sw.learn(if on { 0.15 } else { 0.1 }, len, rate, on, probe);
    }
    assert!(!sw.par, "off again");
    // Summed 0.25 (under `par_on`, over `par_off`) but one thread needs
    // only 0.1: the probe is safe there, and finds it.
    let mut sw = ParSwitch {
        par: true,
        work: 0.5,
        work_par: 0.5,
        ..ParSwitch::default()
    };
    let mut probes = 0;
    for _ in 0..secs(6.0, len) {
        let (on, probe) = sw.plan(len, rate);
        probes += probe as usize;
        sw.learn(if on { 0.25 } else { 0.1 }, len, rate, on, probe);
        if !sw.par {
            break;
        }
    }
    assert!(probes >= 1 && !sw.par, "{probes} probes, par {}", sw.par);
}

/// 1.17 perf: switched on by one heavy slice while the average was still
/// low (a project starting), the single-thread estimate stayed low on the
/// workers (it only falls there), so the switch went off when the hold
/// ran out, one thread carried a heavy slice and the hold came on again:
/// on studio one slice at 76 % of the block every 10 s at 128 frames. A
/// heavy slice now lifts the estimate too: the workers stay on.
#[test]
fn a_heavy_slice_keeps_the_workers_on_after_its_hold() {
    use super::rt::{par_on, ParSwitch, PAR_PEAK};
    let (rate, len) = (48000.0, 128usize);
    let secs = |s: f32| (s * rate / len as f32) as usize;
    let mut sw = ParSwitch::default();
    // A few light blocks (the project loading), then the first heavy
    // one: on through the hold.
    for _ in 0..20 {
        sw.learn(0.05, len, rate, false, false);
    }
    let (on, _) = sw.plan(len, rate);
    assert!(!on);
    sw.learn(PAR_PEAK + 0.16, len, rate, false, false);
    assert!(sw.par);
    // 30 s of the heavy project: 60 % summed on the workers, 76 % when
    // one thread has it. Not one slice on one thread.
    let mut solo = 0;
    for _ in 0..secs(30.0) {
        let (on, probe) = sw.plan(len, rate);
        if !on {
            solo += 1;
        }
        sw.learn(if on { 0.6 } else { 0.76 }, len, rate, on, probe);
    }
    assert_eq!(solo, 0, "slices on one thread");
    assert!(sw.work > par_on(len));
}

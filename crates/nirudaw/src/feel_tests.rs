//! 1.16 feel: the models, determinism, pins, bake, restore and undo.
//! Generated MIDI only.
use crate::feel::*;
use crate::model::*;
use crate::ops::{apply, History, Op, TrackField};

fn op(p: &mut Project, o: Op) {
    apply(p, &o).unwrap_or_else(|e| panic!("{o:?}: {e}"));
}

fn clip(start: f64, len: f64, notes: Vec<Note>) -> Clip {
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

fn track(p: &mut Project, name: &str, plugin: &str, notes: Vec<Note>, len: f64) -> u32 {
    op(
        p,
        Op::AddTrack {
            kind: TrackKind::Instrument,
            name: name.into(),
            plugin: Some(plugin.into()),
            index: None,
        },
    );
    let id = p.tracks.iter().map(|t| t.id).max().unwrap();
    op(
        p,
        Op::AddClip {
            track: id,
            clip: clip(0.0, len, notes),
        },
    );
    id
}

fn join(p: &mut Project, id: u32, role: Role) {
    op(
        p,
        Op::SetTrack {
            id,
            field: TrackField::Feel(Some(TrackFeel::new(role))),
        },
    );
}

fn start(p: &mut Project, style: Style) {
    let mut f = Feel::default().with_style(style);
    f.on = true;
    op(p, Op::SetFeel { feel: Some(f) });
}

fn feel_mut(p: &mut Project, f: impl FnOnce(&mut Feel)) {
    let mut x = *p.feel.clone().unwrap();
    f(&mut x);
    op(p, Op::SetFeel { feel: Some(x) });
}

fn project(bpm: f64) -> Project {
    let mut p = Project::new("band");
    p.time.tempo[0].bpm = bpm;
    p
}

/// Every `step` beats for `beats` beats on `key` at `vel`.
fn grid(step: f64, beats: f64, key: u8, vel: u8) -> Vec<Note> {
    let n = (beats / step).round() as usize;
    (0..n)
        .map(|i| Note(i as f64 * step, step * 0.5, key, vel, 0))
        .collect()
}

fn first_clip(p: &Project, id: u32) -> u32 {
    p.track(id).unwrap().clips[0].id
}

/// The played notes of a track's first clip with FEEL.
fn felt(p: &Project, id: u32) -> Vec<Note> {
    project_map(p)
        .expect("feel on")
        .clips
        .get(&first_clip(p, id))
        .expect("the clip is in the band")
        .notes
        .clone()
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

fn sd(v: &[f32]) -> f32 {
    let m = mean(v);
    (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len().max(1) as f32).sqrt()
}

#[test]
fn off_by_default_and_old_projects_load_and_save_unchanged() {
    let mut p = project(120.0);
    let id = track(&mut p, "HAT", "nirusample", grid(0.5, 8.0, 42, 100), 8.0);
    assert!(p.feel.is_none() && project_map(&p).is_none());
    let j = serde_json::to_string(&p).unwrap();
    assert!(!j.contains("feel"), "{j}");
    // An old project (no feel anywhere) loads as off.
    let back: Project = serde_json::from_str(&j).unwrap();
    assert_eq!(back, p);
    assert_eq!(back.format, FORMAT);
    // In the band but FEEL off: nothing changes.
    join(&mut p, id, Role::Hihat);
    assert!(project_map(&p).is_none());
    // A project with FEEL round-trips.
    start(&mut p, Style::BlackRaw);
    let j = serde_json::to_string(&p).unwrap();
    let back: Project = serde_json::from_str(&j).unwrap();
    assert_eq!(back.feel, p.feel);
    assert_eq!(back.track(id).unwrap().x.feel, p.track(id).unwrap().x.feel);
}

#[test]
fn roles_are_suggested_from_names_samples_and_instruments() {
    let mut p = project(120.0);
    for (name, plugin, want) in [
        ("KICK", "nirusample", Role::Kick),
        ("Snare top", "nirusample", Role::Snare),
        ("HH", "nirusample", Role::Hihat),
        ("Ride", "nirusample", Role::Ride),
        ("Tom 2", "nirusample", Role::Toms),
        ("Crash L", "nirusample", Role::Cymbal),
        ("DRUMS", "nirudrums", Role::Kit),
        ("anything", "nirubass", Role::Bass),
        ("BASS", "nirusynth", Role::Bass),
        ("Piano", "nirusample", Role::Keys),
        ("PAD", "nirusynth", Role::Pad),
    ] {
        let id = track(&mut p, name, plugin, vec![], 4.0);
        assert_eq!(suggest_role(p.track(id).unwrap()), Some(want), "{name}");
    }
    // A NIRUSAMPLE track named "1" with a NIRU-DS hat sample.
    let id = track(&mut p, "1", "nirusample", vec![], 4.0);
    let t = p.track_mut(id).unwrap();
    t.instrument.as_mut().unwrap().state =
        "string.sample = \"/x/NIRU-DS-BLACK/NIRU-DS-BLACK_HIHAT_v1.flac\"\n".into();
    assert_eq!(suggest_role(p.track(id).unwrap()), Some(Role::Hihat));
    // Audio tracks have no role.
    op(
        &mut p,
        Op::AddTrack {
            kind: TrackKind::Audio,
            name: "GTR".into(),
            plugin: None,
            index: None,
        },
    );
    let a = p.tracks.iter().find(|t| t.name == "GTR").unwrap();
    assert_eq!(suggest_role(a), None);
}

#[test]
fn accents_follow_the_place_in_the_bar_not_noise() {
    let mut p = project(100.0);
    let id = track(&mut p, "HAT", "nirusample", grid(0.5, 64.0, 42, 96), 64.0);
    join(&mut p, id, Role::Hihat);
    start(&mut p, Style::Doom);
    let n = felt(&p, id);
    let at = |pred: &dyn Fn(f64) -> bool| -> Vec<f32> {
        n.iter()
            .filter(|x| pred((x.0 + 0.1).rem_euclid(4.0)))
            .map(|x| x.3 as f32)
            .collect()
    };
    let down = at(&|b| b < 0.3);
    let back = at(&|b| (0.9..1.3).contains(&b) || (2.9..3.3).contains(&b));
    let off = at(&|b| (b - 0.1 - (b - 0.1).floor() - 0.5).abs() < 0.2);
    assert!(
        mean(&down) > mean(&off) + 4.0,
        "{} {}",
        mean(&down),
        mean(&off)
    );
    // The hat is lighter on the backbeat than on the downbeat.
    assert!(mean(&back) < mean(&down) - 4.0);
    // Velocities vary, timing too, but stays near the grid.
    assert!(sd(&n.iter().map(|x| x.3 as f32).collect::<Vec<_>>()) > 2.0);
    let dev: Vec<f64> = n.iter().map(|x| x.0 - (x.0 * 2.0).round() / 2.0).collect();
    assert!(dev.iter().any(|d| d.abs() > 1e-4));
    assert!(dev.iter().all(|d| d.abs() < 0.09), "{dev:?}");
}

#[test]
fn drift_is_smooth_and_shared_by_the_band() {
    // Smooth noise is continuous: no jumps between close points.
    let mut last = smooth(7, 3, 0.0);
    for i in 1..20_000 {
        let v = smooth(7, 3, i as f64 * 0.001);
        assert!((v - last).abs() < 0.02, "{i}: {last} -> {v}");
        assert!((-1.0..=1.0).contains(&v));
        last = v;
    }
    // Two tracks in the band lean together (the band stream): their
    // timing offsets correlate.
    let mut p = project(90.0);
    let a = track(
        &mut p,
        "KICK",
        "nirusample",
        grid(1.0, 128.0, 36, 100),
        128.0,
    );
    let b = track(
        &mut p,
        "HAT",
        "nirusample",
        grid(1.0, 128.0, 42, 100),
        128.0,
    );
    join(&mut p, a, Role::Kick);
    join(&mut p, b, Role::Hihat);
    start(&mut p, Style::FuneralDoom);
    feel_mut(&mut p, |f| f.more.drift = 2.0);
    let off = |n: &[Note]| -> Vec<f64> { n.iter().map(|x| x.0 - x.0.round()).collect() };
    let (oa, ob) = (off(&felt(&p, a)), off(&felt(&p, b)));
    let corr = {
        let ma = oa.iter().sum::<f64>() / oa.len() as f64;
        let mb = ob.iter().sum::<f64>() / ob.len() as f64;
        let cov: f64 = oa.iter().zip(&ob).map(|(x, y)| (x - ma) * (y - mb)).sum();
        let va: f64 = oa.iter().map(|x| (x - ma).powi(2)).sum();
        let vb: f64 = ob.iter().map(|y| (y - mb).powi(2)).sum();
        cov / (va * vb).sqrt()
    };
    assert!(corr > 0.4, "the band leans together: {corr}");
}

#[test]
fn fast_notes_are_lower_and_even_slow_notes_wide() {
    let mut p = project(180.0);
    // 32 beats of quarters, then 32 beats of 16ths (12 a second).
    let mut notes = grid(1.0, 32.0, 38, 100);
    notes.extend(grid(0.25, 32.0, 38, 100).into_iter().map(|mut n| {
        n.0 += 32.0;
        n
    }));
    let id = track(&mut p, "SNARE", "nirusample", notes, 64.0);
    join(&mut p, id, Role::Snare);
    start(&mut p, Style::BlackRaw);
    let n = felt(&p, id);
    let slow: Vec<f32> = n
        .iter()
        .filter(|x| x.0 < 31.5)
        .map(|x| x.3 as f32)
        .collect();
    let fast: Vec<f32> = n
        .iter()
        .filter(|x| x.0 > 33.0 && x.0 < 40.0)
        .map(|x| x.3 as f32)
        .collect();
    assert!(
        mean(&fast) < mean(&slow) - 5.0,
        "{} {}",
        mean(&fast),
        mean(&slow)
    );
    assert!(sd(&fast) < sd(&slow), "{} {}", sd(&fast), sd(&slow));
}

#[test]
fn fatigue_sinks_in_a_long_blast_and_recovers_after_a_break() {
    let mut p = project(200.0);
    // Double kick 16ths for 64 beats (about 19 s), 16 beats rest, again.
    let mut notes = grid(0.25, 64.0, 36, 110);
    notes.extend(grid(0.25, 16.0, 36, 110).into_iter().map(|mut n| {
        n.0 += 80.0;
        n
    }));
    let id = track(&mut p, "KICK", "nirusample", notes, 100.0);
    join(&mut p, id, Role::Kick);
    start(&mut p, Style::BlackRaw);
    let n = felt(&p, id);
    let span = |a: f64, b: f64| -> Vec<f32> {
        n.iter()
            .filter(|x| x.0 >= a && x.0 < b)
            .map(|x| x.3 as f32)
            .collect()
    };
    let early = mean(&span(0.0, 4.0));
    let late = mean(&span(56.0, 64.0));
    let after = mean(&span(80.0, 84.0));
    assert!(late < early - 4.0, "sinks: {early} -> {late}");
    assert!(after > late + 3.0, "recovers: {late} -> {after}");
    // Timing wobbles more when tired.
    let dev = |a: f64, b: f64| -> f64 {
        let v: Vec<f64> = n
            .iter()
            .filter(|x| x.0 >= a && x.0 < b)
            .map(|x| x.0 - (x.0 * 4.0).round() / 4.0)
            .collect();
        let m = v.iter().sum::<f64>() / v.len() as f64;
        (v.iter().map(|d| (d - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    };
    assert!(
        dev(48.0, 64.0) > dev(0.0, 16.0),
        "{} {}",
        dev(0.0, 16.0),
        dev(48.0, 64.0)
    );
    // The left foot is weaker: odd hits of the run are softer on average.
    let run: Vec<&Note> = n.iter().filter(|x| x.0 < 16.0).collect();
    let even: Vec<f32> = run.iter().step_by(2).map(|x| x.3 as f32).collect();
    let odd: Vec<f32> = run.iter().skip(1).step_by(2).map(|x| x.3 as f32).collect();
    assert!(mean(&odd) < mean(&even), "{} {}", mean(&odd), mean(&even));
}

#[test]
fn ghost_notes_stay_soft_and_fills_rise() {
    let mut p = project(120.0);
    let mut notes = Vec::new();
    for bar in 0..8 {
        let b = bar as f64 * 4.0;
        notes.push(Note(b + 1.0, 0.2, 38, 110, 0));
        notes.push(Note(b + 3.0, 0.2, 38, 110, 0));
        notes.push(Note(b + 1.75, 0.1, 38, 30, 0));
        notes.push(Note(b + 2.5, 0.1, 38, 28, 0));
    }
    let id = track(&mut p, "SNARE", "nirusample", notes, 32.0);
    join(&mut p, id, Role::Snare);
    start(&mut p, Style::DeathOldSchool);
    feel_mut(&mut p, |f| f.amount = 1.0);
    for n in felt(&p, id) {
        if n.3 < 60 {
            assert!(n.3 <= 49, "a ghost stays a ghost: {n:?}");
        }
    }
    // A tom fill of 8 sixteenths rises.
    let mut q = project(120.0);
    let fill: Vec<Note> = (0..8)
        .map(|i| Note(i as f64 * 0.25, 0.2, 45, 100, 0))
        .collect();
    let t = track(&mut q, "TOMS", "nirusample", fill, 4.0);
    join(&mut q, t, Role::Toms);
    start(&mut q, Style::DeathOldSchool);
    let n = felt(&q, t);
    let a = mean(&n[..3].iter().map(|x| x.3 as f32).collect::<Vec<_>>());
    let z = mean(&n[5..].iter().map(|x| x.3 as f32).collect::<Vec<_>>());
    assert!(z > a + 3.0, "{a} -> {z}");
}

#[test]
fn timing_is_a_fraction_of_the_step_not_fixed_ms() {
    // The same pattern at half the step moves half as far (per-note part).
    let spread = |step: f64| -> f64 {
        // Slow enough that no fatigue comes into it.
        let mut p = project(40.0);
        let id = track(&mut p, "HAT", "nirusample", grid(step, 64.0, 42, 100), 64.0);
        join(&mut p, id, Role::Hihat);
        start(&mut p, Style::BlackRaw);
        feel_mut(&mut p, |f| f.more.drift = 0.0);
        let n = felt(&p, id);
        let v: Vec<f64> = n
            .iter()
            .map(|x| x.0 - (x.0 / step).round() * step)
            .collect();
        let m = v.iter().sum::<f64>() / v.len() as f64;
        (v.iter().map(|d| (d - m) * (d - m)).sum::<f64>() / v.len() as f64).sqrt()
    };
    let (a, b) = (spread(0.25), spread(0.125));
    assert!(b < a * 0.75 && b > a * 0.25, "{a} {b}");
}

#[test]
fn bass_locks_to_the_kick_and_doom_lays_back() {
    let mk = |style: Style| -> (Vec<Note>, Vec<Note>) {
        let mut p = project(140.0);
        let k = track(&mut p, "KICK", "nirusample", grid(0.5, 32.0, 36, 110), 32.0);
        let b = track(&mut p, "BASS", "nirubass", grid(0.5, 32.0, 28, 100), 32.0);
        join(&mut p, k, Role::Kick);
        join(&mut p, b, Role::Bass);
        start(&mut p, style);
        (felt(&p, k), felt(&p, b))
    };
    let (k, b) = mk(Style::DeathTight);
    for (x, y) in k.iter().zip(&b) {
        assert!((x.0 - y.0).abs() < 1e-9, "locked: {x:?} {y:?}");
    }
    let (k, b) = mk(Style::FuneralDoom);
    let lag: f64 = k.iter().zip(&b).map(|(x, y)| y.0 - x.0).sum::<f64>() / k.len() as f64;
    assert!(lag > 0.002, "doom bass lays back: {lag}");
    // Lengths vary and never run into the next note.
    let lens: Vec<f32> = b.iter().map(|n| n.1 as f32).collect();
    assert!(sd(&lens) > 1e-4);
    for w in b.windows(2) {
        assert!(w[0].0 + w[0].1 <= w[1].0 + 0.03, "{:?}", w);
    }
}

#[test]
fn keys_spread_chords_lift_the_top_voice_and_soften_the_left_hand() {
    let mut p = project(80.0);
    let mut notes = Vec::new();
    for bar in 0..16 {
        let b = bar as f64 * 4.0;
        for k in [36u8, 43, 60, 64, 67, 72] {
            notes.push(Note(b, 3.5, k, 90, 0));
        }
    }
    let id = track(&mut p, "PIANO", "nirusample", notes, 64.0);
    join(&mut p, id, Role::Keys);
    start(&mut p, Style::AmbientRitual);
    let n = felt(&p, id);
    for bar in 0..16 {
        let b = bar as f64 * 4.0;
        let ch: Vec<&Note> = n.iter().filter(|x| (x.0 - b).abs() < 0.3).collect();
        assert_eq!(ch.len(), 6);
        let at = |k: u8| ch.iter().find(|x| x.2 == k).unwrap();
        // Rolled upwards: the top note comes after the lowest right-hand
        // note.
        assert!(at(72).0 > at(60).0, "bar {bar}");
    }
    let vel = |k: u8| {
        mean(
            &n.iter()
                .filter(|x| x.2 == k)
                .map(|x| x.3 as f32)
                .collect::<Vec<_>>(),
        )
    };
    assert!(vel(72) > vel(64) + 3.0, "top voice {} {}", vel(72), vel(64));
    assert!(vel(36) < vel(64), "left hand {} {}", vel(36), vel(64));
    let lens: Vec<f32> = n.iter().map(|x| x.1 as f32).collect();
    assert!(sd(&lens) > 0.01);
    // A pad varies less than keys.
    let mut q = p.clone();
    op(
        &mut q,
        Op::SetTrack {
            id,
            field: TrackField::Feel(Some(TrackFeel::new(Role::Pad))),
        },
    );
    let pn = felt(&q, id);
    let sv = |v: &[Note]| sd(&v.iter().map(|x| x.3 as f32).collect::<Vec<_>>());
    assert!(sv(&pn) < sv(&n));
}

#[test]
fn the_same_seed_gives_the_same_take_and_new_take_another() {
    let mut p = project(120.0);
    let id = track(&mut p, "HAT", "nirusample", grid(0.25, 32.0, 42, 100), 32.0);
    join(&mut p, id, Role::Hihat);
    start(&mut p, Style::BlackAtmospheric);
    let a = felt(&p, id);
    assert_eq!(felt(&p.clone(), id), a);
    // Through JSON (another machine, a saved project): the same.
    let q: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(felt(&q, id), a);
    feel_mut(&mut p, |f| f.new_take());
    assert_ne!(felt(&p, id), a);
    // Stored notes never move.
    assert_eq!(
        p.track(id).unwrap().clips[0].midi().unwrap().notes,
        grid(0.25, 32.0, 42, 100)
    );
}

#[test]
fn pinned_notes_play_as_written() {
    let mut p = project(120.0);
    let mut notes = grid(0.5, 16.0, 42, 100);
    for n in notes.iter_mut().step_by(3) {
        n.set_pinned(true);
    }
    let id = track(&mut p, "HAT", "nirusample", notes.clone(), 16.0);
    join(&mut p, id, Role::Hihat);
    start(&mut p, Style::BlackRaw);
    feel_mut(&mut p, |f| f.breathe = true);
    let n = felt(&p, id);
    for pin in notes.iter().filter(|n| n.pinned()) {
        assert!(n.contains(pin), "{pin:?}");
    }
    assert!(notes.iter().filter(|n| !n.pinned()).any(|x| !n.contains(x)));
}

#[test]
fn energy_by_part_and_curve() {
    let mut p = project(120.0);
    let id = track(&mut p, "SNARE", "nirusample", grid(1.0, 32.0, 38, 90), 32.0);
    join(&mut p, id, Role::Snare);
    p.parts = vec![
        Part {
            id: 50,
            name: "VERSE".into(),
            start: 0.0,
            end: 16.0,
            hold: false,
            change: Default::default(),
            fade_ms: 0,
            color: 0,
        },
        Part {
            id: 51,
            name: "CHORUS".into(),
            start: 16.0,
            end: 32.0,
            hold: false,
            change: Default::default(),
            fade_ms: 0,
            color: 0,
        },
    ];
    start(&mut p, Style::Doom);
    feel_mut(&mut p, |f| f.part_energy = vec![(50, 0.1), (51, 0.95)]);
    let n = felt(&p, id);
    let v = |a: f64, b: f64| {
        mean(
            &n.iter()
                .filter(|x| x.0 >= a && x.0 < b)
                .map(|x| x.3 as f32)
                .collect::<Vec<_>>(),
        )
    };
    assert!(v(16.0, 32.0) > v(0.0, 16.0) + 8.0);
    // A curve wins over the parts.
    feel_mut(&mut p, |f| f.energy_points = vec![(0.0, 1.0), (32.0, 1.0)]);
    let f = p.feel.clone().unwrap();
    assert_eq!(f.energy_at(&p, 4.0), 1.0);
}

/// The compiled events of every track (sample, message).
fn events(p: &Project) -> Vec<Vec<(i64, [u8; 3])>> {
    let mut m = crate::engine::program::Maps::default();
    for (i, t) in p.tracks.iter().enumerate() {
        m.tracks.insert(t.id, i);
    }
    let prog = crate::engine::program::compile(p, 48000.0, 1, &mut m);
    prog.tracks.iter().map(|t| t.midi.clone()).collect()
}

fn band(p: &mut Project) -> (u32, u32, u32) {
    let mut kick = grid(0.25, 32.0, 36, 110);
    kick.push(Note(31.9, 0.05, 36, 100, 0));
    let k = track(p, "KICK", "nirusample", kick, 32.0);
    let h = track(p, "HAT", "nirusample", grid(0.5, 32.0, 42, 96), 32.0);
    let b = track(p, "BASS", "nirubass", grid(0.5, 32.0, 28, 100), 32.0);
    // A second clip on the kick, looped (written out when it plays).
    let mut c = clip(32.0, 16.0, grid(0.5, 4.0, 36, 100));
    if let ClipData::Midi { looped, .. } = &mut c.data {
        *looped = Some(4.0);
    }
    op(p, Op::AddClip { track: k, clip: c });
    join(p, k, Role::Kick);
    join(p, h, Role::Hihat);
    join(p, b, Role::Bass);
    (k, h, b)
}

#[test]
fn bake_plays_exactly_as_the_feel_did_and_undo_and_restore_bring_it_back() {
    let mut p = project(150.0);
    let (k, h, _) = band(&mut p);
    start(&mut p, Style::DeathOldSchool);
    feel_mut(&mut p, |f| f.breathe = true);
    let before = p.clone();
    let played = events(&p);
    let plain = {
        let mut q = p.clone();
        feel_mut(&mut q, |f| f.on = false);
        events(&q)
    };
    assert_ne!(played, plain, "FEEL is heard");
    // Bake one clip: everything plays the same, sample for sample, with
    // the same velocities (the other clips keep their context).
    let mut hist = History::default();
    let kc = first_clip(&p, k);
    hist.apply(&mut p, &Op::BakeFeel { clips: vec![kc] })
        .unwrap();
    assert_eq!(events(&p), played);
    let c = &p.track(k).unwrap().clips[0];
    assert!(c.x.feel_off && c.x.pre_feel.is_some());
    // Bake everything (the looped clip too): still the same.
    let all: Vec<u32> = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.id))
        .collect();
    hist.apply(&mut p, &Op::BakeFeel { clips: all.clone() })
        .unwrap();
    assert_eq!(events(&p), played);
    // Undo, undo: as before the bakes.
    hist.undo(&mut p);
    hist.undo(&mut p);
    assert_eq!(p, before);
    // Bake, save, load, restore: the clips as they were and FEEL plays.
    hist.apply(&mut p, &Op::BakeFeel { clips: all.clone() })
        .unwrap();
    let mut q: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    op(&mut q, Op::RestoreFeel { clips: all.clone() });
    assert_eq!(events(&q), played);
    for t in [k, h] {
        assert_eq!(q.track(t).unwrap().clips, before.track(t).unwrap().clips);
    }
    // Discard: nothing to restore any more.
    op(&mut p, Op::DiscardPreFeel { clips: all.clone() });
    assert!(apply(&mut p, &Op::RestoreFeel { clips: all }).is_err());
    assert_eq!(events(&p), played);
}

#[test]
fn feel_off_for_a_clip_and_a_b_and_lock() {
    let mut p = project(120.0);
    let (k, _, _) = band(&mut p);
    start(&mut p, Style::Doom);
    let kc = first_clip(&p, k);
    op(
        &mut p,
        Op::ClipFeel {
            clips: vec![kc],
            off: true,
        },
    );
    assert!(!project_map(&p).unwrap().clips.contains_key(&kc));
    op(
        &mut p,
        Op::ClipFeel {
            clips: vec![kc],
            off: false,
        },
    );
    assert!(project_map(&p).unwrap().clips.contains_key(&kc));
    // LOCK FEEL: no change to the sound until unlocked.
    feel_mut(&mut p, |f| f.locked = true);
    let mut f = *p.feel.clone().unwrap();
    f.amount = 0.9;
    assert!(apply(
        &mut p,
        &Op::SetFeel {
            feel: Some(f.clone())
        }
    )
    .is_err());
    assert!(apply(
        &mut p,
        &Op::SetTrack {
            id: k,
            field: TrackField::Feel(None)
        }
    )
    .is_err());
    f.locked = false;
    f.amount = p.feel.as_ref().unwrap().amount;
    op(&mut p, Op::SetFeel { feel: Some(f) });
    feel_mut(&mut p, |f| f.amount = 0.9);
}

#[test]
fn early_notes_keep_their_end_after_their_place() {
    // Pushed early, a note still sounds at its written place, so a start
    // or a loop there plays it (the engine chases held notes).
    let mut p = project(120.0);
    let id = track(&mut p, "HAT", "nirusample", grid(0.25, 64.0, 42, 100), 64.0);
    join(&mut p, id, Role::Hihat);
    start(&mut p, Style::BlackRaw);
    feel_mut(&mut p, |f| f.more.push = -1.0);
    let orig = grid(0.25, 64.0, 42, 100);
    let n = felt(&p, id);
    let mut early = 0;
    for (o, x) in orig.iter().zip(&n) {
        if x.0 < o.0 {
            early += 1;
            assert!(x.0 + x.1 > o.0, "{o:?} {x:?}");
        }
        assert!(x.0 >= 0.0);
    }
    assert!(early > 10);
}

#[test]
fn breathing_moves_the_click_with_the_band() {
    let mut p = project(120.0);
    let id = track(&mut p, "KICK", "nirusample", grid(1.0, 32.0, 36, 100), 32.0);
    join(&mut p, id, Role::Kick);
    start(&mut p, Style::FuneralDoom);
    assert!(project_map(&p).unwrap().warp.is_empty());
    feel_mut(&mut p, |f| f.breathe = true);
    let m = project_map(&p).unwrap();
    assert!(m.warp.iter().any(|w| w.1.abs() > 1e-3));
    assert!(!audio_under(&p));
}

/// The cost of working FEEL out (on the control thread, once per compile)
/// for a long song: `cargo test --release --lib feel_cost -- --ignored
/// --nocapture`.
#[test]
#[ignore]
fn feel_cost_of_a_long_band() {
    let mut p = project(180.0);
    let beats = 4.0 * 200.0;
    let parts = [
        ("KICK", Role::Kick, grid(0.25, beats, 36, 110)),
        ("SNARE", Role::Snare, grid(1.0, beats, 38, 110)),
        ("HIHAT", Role::Hihat, grid(0.5, beats, 42, 100)),
        ("RIDE", Role::Ride, grid(0.5, beats, 51, 100)),
        ("TOMS", Role::Toms, grid(2.0, beats, 45, 100)),
        ("BASS", Role::Bass, grid(0.25, beats, 28, 100)),
        ("KEYS", Role::Keys, grid(0.5, beats, 60, 90)),
        ("PAD", Role::Pad, grid(4.0, beats, 48, 80)),
    ];
    let mut notes = 0;
    for (name, role, n) in parts {
        notes += n.len();
        let id = track(&mut p, name, "nirusample", n, beats);
        join(&mut p, id, role);
    }
    start(&mut p, Style::DeathTight);
    let t = std::time::Instant::now();
    let runs = 5;
    for _ in 0..runs {
        std::hint::black_box(project_map(&p));
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / runs as f64;
    eprintln!("FEEL: {notes} notes in 8 tracks over 200 bars: {ms:.2} ms a compile");
}

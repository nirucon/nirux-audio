//! 1.13.0 trigger on synthetic drums: two tom mics recorded together
//! (each with the other's bleed and a little noise, the hits a little off
//! the grid), the results' placement to the sample, the MIDI notes and
//! velocities, one undo step and REPLACE's takes.
use super::*;
use crate::drumsmidi::synth::{noise, tom};
use crate::model::{Song, Time};
use crate::ops::History;
use std::path::PathBuf;

pub(crate) const RATE: u32 = 48_000;
const BPM: f64 = 110.0;

/// A temporary project folder, removed with the guard.
pub(crate) struct Tmp(pub PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn tmp(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("nirudaw-trig-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("media")).unwrap();
    Tmp(d)
}

/// The truth of the tom recording: where each tom was struck (samples)
/// and which (0: TOM L high, 1: TOM R low).
pub(crate) struct Truth {
    pub hits: Vec<(usize, usize)>,
}

/// A project at 110 BPM with TOM L, TOM R (recorded together: each mic
/// hears its own tom and the other's at -14 dB, over a little noise) and
/// a SNARE track, two songs; hits every 0.75 s, a few ms off the grid,
/// at changing strengths. Returns it and the truth.
pub(crate) fn toms(dir: &Path) -> (Project, Truth) {
    let secs = 12.0;
    let n = (secs * RATE as f64) as usize;
    let mut l = noise(n, 0.0008, 3);
    let mut r = noise(n, 0.0008, 4);
    let mut hits = Vec::new();
    let step = (0.75 * RATE as f64) as usize;
    let mut at = RATE as usize / 2;
    let mut k = 0usize;
    while at + RATE as usize / 2 < n {
        let which = if k % 3 == 2 { 1 } else { 0 };
        let amp = 0.35 + 0.1 * (k % 4) as f32;
        let off = (k * 37 % 11) * 13;
        let a = at + off;
        let (own, other) = if which == 0 {
            (&mut l, &mut r)
        } else {
            (&mut r, &mut l)
        };
        let hz = if which == 0 { 180.0 } else { 95.0 };
        tom(own, a, amp, hz);
        tom(other, a, amp * 0.2, hz);
        hits.push((a, which));
        at += step;
        k += 1;
    }
    let snare = noise(n, 0.001, 9);
    let mut time = Time::default();
    time.tempo[0].bpm = BPM;
    let mut p = crate::tempofrom::tests::project_with(
        dir,
        &["TOM L", "TOM R", "SNARE"],
        &[l, r, snare],
        time,
    );
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let half = tm.secs_to_beat(secs / 2.0);
    p.songs = vec![
        Song {
            id: 1,
            name: "Intro".into(),
            start: 0.0,
            end: half,
            ..Default::default()
        },
        Song {
            id: 2,
            name: "Doom".into(),
            start: half,
            end: tm.secs_to_beat(secs),
            ..Default::default()
        },
    ];
    (p, Truth { hits })
}

pub(crate) fn id(p: &Project, name: &str) -> u32 {
    p.tracks.iter().find(|t| t.name == name).unwrap().id
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn names(p: &Project) -> Vec<String> {
    p.tracks.iter().map(|t| t.name.clone()).collect()
}

/// The take of both toms, the sum as the guide.
fn both(p: &Project) -> Take {
    let (a, b) = (id(p, "TOM L"), id(p, "TOM R"));
    take_of(p, &[a, b], Some(a), &[], None).unwrap()
}

fn two_slots() -> Settings {
    let mut st = Settings {
        slots: vec![SlotSet::new(0, "synth:tom"), SlotSet::new(1, "synth:boom")],
        ..Default::default()
    };
    st.slots[0].name = "HI".into();
    st.slots[1].name = "LO".into();
    st.split = Split::Auto(2);
    st
}

#[test]
fn the_take_is_the_tracks_picked_or_the_clips_and_the_selection() {
    let t = tmp("take");
    let (p, _) = toms(&t.0);
    let (l, r, sn) = (id(&p, "TOM L"), id(&p, "TOM R"), id(&p, "SNARE"));
    // Picked in another order: the project's order, the selected one home.
    let k = take_of(&p, &[r, l], Some(r), &[], None).unwrap();
    assert_eq!(k.tracks, vec![l, r]);
    assert_eq!(k.home, r);
    assert_eq!(k.span, (0, 12 * RATE as u64));
    // A time selection, inside the audio.
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let k = take_of(&p, &[l], None, &[], Some((2.0, 4.0))).unwrap();
    assert_eq!(k.span.0, tm.beat_to_sample(2.0).round() as u64);
    // A selected clip stands for its track.
    let c = p.track(sn).unwrap().clips[0].id;
    let k = take_of(&p, &[], None, &[c], None).unwrap();
    assert_eq!(k.tracks, vec![sn]);
    // No audio track: why.
    assert!(take_of(&p, &[], None, &[], None).is_err());
}

/// `nirudaw trigger`: the dry run prints the hits per song and per slot
/// and changes nothing; --apply makes a track per slot under the source
/// and keeps the project as it was as a version.
#[test]
fn the_command_prints_the_hits_per_song_and_slot_and_applies() {
    let t = tmp("cli");
    let (p, truth) = toms(&t.0);
    crate::project::save(&t.0, &p).unwrap();
    let dir = t.0.display().to_string();
    let args = s(&[
        &dir,
        "--tracks",
        "TOM L,TOM R",
        "--slot",
        "HI=synth:tom",
        "--slot",
        "LO=synth:boom",
        "--auto-split",
        "2",
    ]);
    let text = cli::run_text(&args, false).unwrap();
    assert!(
        text.contains("trigger: TOM L, TOM R (guide: the sum)"),
        "{text}"
    );
    assert!(text.contains("| song | hits | HI | LO | none |"), "{text}");
    assert!(
        text.contains("| Intro |") && text.contains("| Doom |"),
        "{text}"
    );
    let total: usize = text
        .lines()
        .filter(|l| l.starts_with("| Intro") || l.starts_with("| Doom"))
        .map(|l| {
            l.split('|')
                .nth(2)
                .unwrap()
                .trim()
                .parse::<usize>()
                .unwrap()
        })
        .sum();
    let n = truth.hits.len();
    assert!(
        total * 100 >= n * 98 && total <= n + n / 100,
        "{total} hits of {n}\n{text}"
    );
    assert!(text.contains("a dry run"), "{text}");
    let same = crate::project::load(&t.0, false).unwrap();
    assert_eq!(same.tracks.len(), 3, "the dry run changes nothing");
    // Wrong words say why.
    let mut bad = args.clone();
    bad.extend(s(&["--to", "nowhere"]));
    assert!(cli::run_text(&bad, false).unwrap_err().contains("--to"));
    let mut bad = args.clone();
    bad[2] = "NOPE".into();
    assert!(cli::run_text(&bad, false).unwrap_err().contains("no track"));
    // Apply: one track per slot, right under TOM R.
    let mut apply = args.clone();
    apply.extend(s(&["--to", "audio-per-slot", "--apply"]));
    let text = cli::run_text(&apply, false).unwrap();
    assert!(text.contains("kept as a version"), "{text}");
    let q = crate::project::load(&t.0, false).unwrap();
    assert_eq!(
        names(&q),
        ["TOM L", "TOM R", "TOM L TRIG HI", "TOM L TRIG LO", "SNARE"]
    );
    assert!(
        !crate::project::versions(&t.0).is_empty(),
        "the project as it was"
    );
}

/// NEW AUDIO TRACK: the clip starts on the very sample the take does, the
/// project plays exactly what was rendered, and each slot's onset sits
/// within 0.1 ms of the tom it was triggered by.
#[test]
fn a_new_audio_track_is_sample_exact_under_the_source() {
    let t = tmp("exact");
    let (p, truth) = toms(&t.0);
    let st = Settings {
        slots: vec![SlotSet::new(0, "synth:click")],
        ..Default::default()
    };
    let job = Job {
        take: both(&p),
        settings: st,
        to: To::Audio,
    };
    let f = Found::of(&t.0, &p, &job).unwrap();
    let (op, say, files) = make_found(&t.0, &p, &job, &f, &mut |_| {}).unwrap();
    assert!(say.contains("1 new track under TOM L"), "{say}");
    assert_eq!(files.len(), 1);
    let mut q = p.clone();
    apply(&mut q, &op).unwrap();
    assert_eq!(names(&q), ["TOM L", "TOM R", "TOM L TRIG CLICK", "SNARE"]);
    let tr = q.track(id(&q, "TOM L TRIG CLICK")).unwrap();
    let tm = TempoMap::new(&q.time, q.sample_rate);
    let (a, _) = clip_samples(&tr.clips[0], &tm).unwrap();
    assert_eq!(
        a, job.take.span.0,
        "the clip starts on the take's first sample"
    );
    assert_eq!(tm.beat_to_sample(tr.clips[0].start), job.take.span.0 as f64);
    // What the project plays is the render, sample for sample.
    let out = render_take(&f, &job);
    let len = job.take.len() as u64;
    let heard = crate::tempofrom::read_sum(&t.0, &q, &[tr.id], 0, len).unwrap();
    for i in (0..len as usize).step_by(7) {
        let want = (out.samples[0][i] + out.samples[1][i]) / 2.0;
        assert!(
            (heard[i] - want).abs() < 1e-6,
            "sample {i}: {} {want}",
            heard[i]
        );
    }
    // Every tom struck has a hit (found within half a millisecond), and
    // the slot's sound starts on the hit's own sample.
    let tol = 0.5e-3 * RATE as f64;
    let x = &out.slots[0][0];
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let mut found = 0;
    for (at, _) in &truth.hits {
        let w0 = at.saturating_sub(RATE as usize / 100);
        let on = (w0..at + RATE as usize / 100)
            .find(|i| x[*i].abs() > 1e-3 * peak)
            .map(|i| i as f64);
        if let Some(on) = on {
            let h = f.hits[near(&f.hits, on, RATE).expect("a hit there")].pos;
            // The first audible sample (-60 dB) is on the hit's
            // sub-sample onset, give or take the interpolation that
            // places it between samples (two samples either way).
            assert!(
                (on - h).abs() <= 2.0,
                "the slot starts at {on}, the hit at {h}"
            );
            assert!(
                (h - *at as f64).abs() <= tol,
                "the hit at {h}, the tom at {at}"
            );
            found += 1;
        }
    }
    assert!(
        found * 100 >= truth.hits.len() * 98,
        "{found} of {}",
        truth.hits.len()
    );
}

/// NEW MIDI TRACK WITH NIRUDRUMS: a NIRUDRUMS track under the source, a
/// note per hit on its slot's note, the hit's velocity, as played.
#[test]
fn a_new_midi_track_has_a_note_per_hit_with_its_velocity() {
    let t = tmp("midi");
    let (p, _) = toms(&t.0);
    let mut st = two_slots();
    st.slots[0].note = 48;
    st.slots[1].note = 43;
    let job = Job {
        take: both(&p),
        settings: st,
        to: To::Midi,
    };
    let f = Found::of(&t.0, &p, &job).unwrap();
    let (op, say, files) = make_found(&t.0, &p, &job, &f, &mut |_| {}).unwrap();
    assert!(files.is_empty());
    assert!(say.contains("NIRUDRUMS"), "{say}");
    let mut q = p.clone();
    apply(&mut q, &op).unwrap();
    assert_eq!(names(&q)[2], "TOM L TRIG MIDI");
    let tr = q.tracks[2].clone();
    assert_eq!(tr.kind, TrackKind::Instrument);
    assert_eq!(tr.instrument.as_ref().unwrap().plugin, "nirudrums");
    let c = &tr.clips[0];
    let notes = &c.midi().unwrap().notes;
    let playing: Vec<&api::Hit> = f
        .hits
        .iter()
        .filter(|h| plays(h, 0) || plays(h, 1))
        .collect();
    assert_eq!(notes.len(), playing.len());
    // NIRUTRIGGER's velocities: the loudest hit 127, the rest in step.
    let top = playing.iter().map(|h| h.velocity).fold(1e-6f32, f32::max);
    let tm = TempoMap::new(&q.time, q.sample_rate);
    for (n, h) in notes.iter().zip(&playing) {
        let want = tm.sample_to_beat(job.take.span.0 as f64 + h.pos) - c.start;
        assert!((n.0 - want).abs() < 1e-9, "{} {want}", n.0);
        let key = if plays(h, 0) { 48 } else { 43 };
        assert_eq!(n.2, key);
        let vel = (1.0 + 126.0 * (h.velocity / top).clamp(0.0, 1.0)).round() as u8;
        assert_eq!(n.3, vel);
        assert_eq!(n.4, 9, "the drum channel");
    }
    // Louder toms, louder notes.
    let v: Vec<u8> = notes.iter().map(|n| n.3).collect();
    assert!(v.iter().max() > v.iter().min());
}

/// Every result is one undo step that takes the whole of it back.
#[test]
fn every_result_is_one_undo_step() {
    let t = tmp("undo");
    let (p, _) = toms(&t.0);
    for to in [To::Audio, To::AudioPerSlot, To::Midi, To::Replace] {
        let job = Job {
            take: both(&p),
            settings: two_slots(),
            to,
        };
        let (op, _, _) = make(&t.0, &p, &job, &mut |_| {}).unwrap();
        assert!(matches!(op, Op::Batch { .. }));
        let mut q = p.clone();
        let mut h = History::default();
        h.apply(&mut q, &op).unwrap();
        assert_ne!(q, p, "{to:?} changes the project");
        h.undo(&mut q).unwrap();
        assert_eq!(q, p, "{to:?}: one undo takes it all back");
        assert!(!h.can_undo(), "{to:?}");
    }
}

/// REPLACE IN PLACE: the home track's clip plays a new take (its sound
/// with the slots); the recording stays under TAKES, one click away. In
/// LAYER the other mic is left alone.
#[test]
fn replace_in_place_keeps_the_original_under_takes() {
    let t = tmp("replace");
    let (p, _) = toms(&t.0);
    let (l, r) = (id(&p, "TOM L"), id(&p, "TOM R"));
    let job = Job {
        take: both(&p),
        settings: two_slots(),
        to: To::Replace,
    };
    let (op, say, files) = make(&t.0, &p, &job, &mut |_| {}).unwrap();
    assert!(say.contains("TAKES"), "{say}");
    assert_eq!(files.len(), 1, "TOM R is not touched in LAYER");
    let mut q = p.clone();
    apply(&mut q, &op).unwrap();
    let before = p.track(l).unwrap().clips[0].clone();
    let c = q.track(l).unwrap().clips[0].clone();
    let ClipData::Audio { takes, frames, .. } = &c.data else {
        panic!()
    };
    assert_eq!(takes.len(), 2);
    assert_eq!(c.take, 1, "the new take plays");
    assert_eq!(takes[0], *before.audio().unwrap(), "the recording stays");
    assert_eq!(takes[1].file, files[0]);
    assert_eq!(c.start, before.start);
    let m = crate::engine::media::Media::open(&t.0.join(&takes[1].file)).unwrap();
    assert_eq!(m.frames, *frames, "the take is the clip's length");
    assert_eq!(q.track(r).unwrap().clips[0], p.track(r).unwrap().clips[0]);
    // In REPLACE mode the other mic is ducked too: a take each.
    let mut st = two_slots();
    for x in st.slots.iter_mut() {
        x.mode = Mode::Replace;
    }
    let job = Job {
        take: both(&p),
        settings: st,
        to: To::Replace,
    };
    let (op, _, files) = make(&t.0, &p, &job, &mut |_| {}).unwrap();
    assert_eq!(files.len(), 2);
    // No clicks: the duck is a short fade, so the ducked mic never steps
    // harder than the recording itself does (the largest change from one
    // sample to the next).
    let mut q = p.clone();
    apply(&mut q, &op).unwrap();
    let samples = |dir: &std::path::Path, file: &str| -> Vec<f32> {
        let m = crate::engine::media::Media::open(&dir.join(file)).unwrap();
        (0..m.frames).map(|i| m.sample(i, 0)).collect()
    };
    let c = q.track(r).unwrap().clips[0].clone();
    let ClipData::Audio { takes, .. } = &c.data else {
        panic!()
    };
    let orig = samples(&t.0, &takes[0].file);
    let new = samples(&t.0, &takes[1].file);
    assert_eq!(orig.len(), new.len());
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    let (so, sn) = (step(&orig), step(&new));
    assert!(
        sn <= so * 1.05 + 1e-4,
        "the ducked mic steps {sn}, the recording {so}"
    );
    // Before the first hit (and its fade) it is the recording.
    let first = 24_000 - RATE as usize / 200;
    assert!(orig[..first]
        .iter()
        .zip(&new[..first])
        .all(|(a, b)| (a - b).abs() < 1e-6));
    assert!(
        new[first..].iter().map(|x| x.abs()).sum::<f32>()
            < orig[first..].iter().map(|x| x.abs()).sum::<f32>() * 0.5,
        "ducked"
    );
    // The second difference finds a corner a step test misses.
    let corner = |x: &[f32]| {
        x.windows(3)
            .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
            .fold(0.0f32, f32::max)
    };
    let (co, cn) = (corner(&orig), corner(&new));
    assert!(
        cn <= co * 1.05 + 1e-4,
        "a corner of {cn} in the ducked mic ({co} in the recording)"
    );
}

/// The job goes to the engine as plain data and finds the same hits.
#[test]
fn a_job_finds_the_same_hits_again_with_the_users_clicks() {
    let t = tmp("job");
    let (p, _) = toms(&t.0);
    let mut st = two_slots();
    let take = both(&p);
    let f0 = Found::of(
        &t.0,
        &p,
        &Job {
            take: take.clone(),
            settings: st.clone(),
            to: To::Audio,
        },
    )
    .unwrap();
    // Two hits moved to the other slot, one left out, one added.
    let a = f0.hits[0].pos;
    let b = f0.hits[1].pos;
    let c = f0.hits[2].pos;
    let added = (f0.hits[3].pos + f0.hits[4].pos) / 2.0;
    st.edits = vec![
        Edit::Slot(a + 20.0, Some(1)),
        Edit::Slot(b, Some(0)),
        Edit::Slot(c, None),
        Edit::Add(added, Some(1)),
    ];
    let job = Job {
        take,
        settings: st,
        to: To::Audio,
    };
    let wire = serde_json::to_string(&job).unwrap();
    let back: Job = serde_json::from_str(&wire).unwrap();
    // Positions travel as JSON numbers (the last bit may differ).
    assert_eq!(back.take, job.take);
    assert_eq!(back.to, job.to);
    assert_eq!(back.settings.slots, job.settings.slots);
    assert_eq!(back.settings.edits.len(), job.settings.edits.len());
    let f = Found::of(&t.0, &p, &back).unwrap();
    assert_eq!(f.hits.len(), f0.hits.len() + 1);
    let at = |pos: f64| f.hits[near(&f.hits, pos, RATE).unwrap()];
    assert_eq!(at(a).class, Some(1));
    assert_eq!(at(b).class, Some(0));
    assert!(!plays(&at(c), 0) && !plays(&at(c), 1), "left out");
    assert_eq!(at(added).class, Some(1));
    assert_eq!(per_slot(&f.hits, 2)[2], 1);
}

/// ADD AS PLUGIN: the plugin's state holds the dialog's slots, detection,
/// mix and the classes it learned, and plays the same hits.
#[test]
fn the_plugin_gets_the_dialogs_settings_and_classes() {
    let t = tmp("plugin");
    let (p, _) = toms(&t.0);
    let mut st = two_slots();
    st.mix = 0.8;
    st.detect.threshold_db = -33.0;
    st.slots[1].mode = Mode::Replace;
    st.slots[1].pitch = -3.0;
    let job = Job {
        take: both(&p),
        settings: st,
        to: To::Plugin,
    };
    let f = Found::of(&t.0, &p, &job).unwrap();
    let (op, say, _) = make_found(&t.0, &p, &job, &f, &mut |_| {}).unwrap();
    assert!(say.contains("NIRUTRIGGER"), "{say}");
    let mut q = p.clone();
    apply(&mut q, &op).unwrap();
    let home = q.track(job.take.home).unwrap();
    let slot = home.fx.last().expect("an insert");
    assert_eq!(slot.plugin, SLUG);
    let rate = f.read.rate as f32;
    let got = api::Setup::from_state(&slot.state, rate).expect("NIRUTRIGGER's state");
    assert!(got.split, "split");
    assert_eq!(got.name, "TRIGGER", "the name the plugin shows");
    assert!((got.mix.mix - 0.8).abs() < 0.01);
    assert!((got.detect.threshold_db + 33.0).abs() < 0.01);
    assert_eq!(got.slots[0].source.to_text(), "synth:tomtone");
    assert_eq!(got.slots[1].source.to_text(), "synth:boom");
    assert_eq!(got.slots[1].mode, api::Mode::Replace);
    assert!((got.slots[1].pitch + 3.0).abs() < 0.01);
    assert!(!got.slots[2].source.is_on(), "the rest off");
    // The plugin sorts the hits as the dialog did.
    let mut hits = api::detect(&[&f.read.guide], rate, &got.detect, None);
    got.classifier.classify(&mut hits);
    let mut same = 0;
    for h in &hits {
        if let Some(i) = near(&f.hits, h.pos, f.read.rate) {
            let want = f.hits[i].class.filter(|c| *c != api::NONE);
            if h.class == want {
                same += 1;
            }
        }
    }
    assert!(
        same * 100 >= f.hits.len() * 90,
        "{same} of {}",
        f.hits.len()
    );
}

//! 1.19 editx: ripple, razor, lock, marker spans and colour rules.
use crate::editx::*;
use crate::model::*;
use crate::ops::{apply, History, Op, TrackField};
use std::sync::Arc;

fn midi(start: f64, len: f64, notes: Vec<Note>) -> Clip {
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

/// Two instrument tracks A and B, each with clips at 0, 4 and 8 (4 beats
/// long); a marker at 8, a part 8..12, a tempo change at 8.
fn project() -> (Project, u32, u32) {
    let mut p = Project::new("t");
    for n in ["A", "B"] {
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Instrument,
                name: n.into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
    }
    let (a, b) = (p.tracks[0].id, p.tracks[1].id);
    for t in [a, b] {
        for k in 0..3 {
            let notes = vec![Note(0.0, 1.0, 60 + k as u8, 100, 0)];
            apply(
                &mut p,
                &Op::AddClip {
                    track: t,
                    clip: midi(k as f64 * 4.0, 4.0, notes),
                },
            )
            .unwrap();
        }
    }
    p.markers.push(Marker {
        id: 500,
        name: "CHORUS".into(),
        beat: 8.0,
        color: None,
    });
    p.parts.push(Part {
        id: 501,
        name: "CHORUS".into(),
        start: 8.0,
        end: 12.0,
        hold: false,
        change: Default::default(),
        fade_ms: 0,
        color: 0,
    });
    p.time.tempo.push(TempoPoint {
        beat: 8.0,
        bpm: 90.0,
        ramp: false,
    });
    (p, a, b)
}

fn starts(p: &Project, t: u32) -> Vec<f64> {
    p.track(t).unwrap().clips.iter().map(|c| c.start).collect()
}

fn clip_at(p: &Project, t: u32, start: f64) -> u32 {
    p.track(t)
        .unwrap()
        .clips
        .iter()
        .find(|c| (c.start - start).abs() < 1e-9)
        .unwrap()
        .id
}

fn run(p: &mut Project, op: &Op) {
    let mut h = History::default();
    h.apply(p, op).unwrap();
}

#[test]
fn ripple_off_changes_nothing() {
    let (p, a, _) = project();
    let op = Op::RemoveClips {
        ids: vec![clip_at(&p, a, 4.0)],
    };
    assert_eq!(with_ripple(&p, op.clone(), RippleMode::Off, true), op);
}

#[test]
fn ripple_track_delete_closes_the_gap_on_that_track_only() {
    let (mut p, a, b) = project();
    let id = clip_at(&p, a, 4.0);
    let op = with_ripple(
        &p,
        Op::RemoveClips { ids: vec![id] },
        RippleMode::Track,
        true,
    );
    assert!(matches!(op, Op::Batch { .. }), "{op:?}");
    run(&mut p, &op);
    assert_eq!(starts(&p, a), vec![0.0, 4.0]);
    assert_eq!(starts(&p, b), vec![0.0, 4.0, 8.0]);
    // The song's own things stay in TRACK mode.
    assert_eq!(p.markers[0].beat, 8.0);
    assert_eq!(p.parts[0].start, 8.0);
}

#[test]
fn ripple_all_delete_moves_every_track_markers_parts_and_tempo_in_one_undo_step() {
    let (mut p, a, b) = project();
    let before = p.clone();
    let id = clip_at(&p, a, 4.0);
    let op = with_ripple(&p, Op::RemoveClips { ids: vec![id] }, RippleMode::All, true);
    let mut h = History::default();
    h.apply(&mut p, &op).unwrap();
    assert_eq!(starts(&p, a), vec![0.0, 4.0]);
    assert_eq!(starts(&p, b), vec![0.0, 4.0, 4.0]);
    assert_eq!(p.markers[0].beat, 4.0);
    assert_eq!((p.parts[0].start, p.parts[0].end), (4.0, 8.0));
    assert!(p
        .time
        .tempo
        .iter()
        .any(|t| (t.beat - 4.0).abs() < 1e-9 && t.bpm == 90.0));
    h.undo(&mut p).unwrap();
    assert_eq!(p, before);
}

#[test]
fn ripple_move_and_trim_push_later_clips() {
    let (mut p, a, b) = project();
    let id = clip_at(&p, a, 0.0);
    let op = with_ripple(
        &p,
        Op::MoveClips {
            ids: vec![id],
            beats: 2.0,
            tracks: 0,
        },
        RippleMode::Track,
        true,
    );
    run(&mut p, &op);
    assert_eq!(starts(&p, a), vec![2.0, 6.0, 10.0]);
    assert_eq!(starts(&p, b), vec![0.0, 4.0, 8.0]);
    // A trim of the end by one beat.
    let c = p.find_clip(clip_at(&p, b, 0.0)).unwrap().1.clone();
    let mut n = (*c).clone();
    if let ClipData::Midi { len, .. } = &mut n.data {
        *len = 5.0;
    }
    let op = with_ripple(&p, Op::SetClip { clip: n }, RippleMode::Track, true);
    run(&mut p, &op);
    assert_eq!(starts(&p, b), vec![0.0, 5.0, 9.0]);
    // A fade or a rename (same end) does not ripple.
    let c = p.find_clip(clip_at(&p, b, 0.0)).unwrap().1.clone();
    let mut n = (*c).clone();
    n.name = "x".into();
    assert!(matches!(
        with_ripple(&p, Op::SetClip { clip: n }, RippleMode::All, true),
        Op::SetClip { .. }
    ));
}

#[test]
fn ripple_track_follows_the_edit_group() {
    let (mut p, a, b) = project();
    for t in [a, b] {
        let i = p.track_index(t).unwrap();
        Arc::make_mut(&mut p.tracks[i]).x.group = Some(1);
    }
    let id = clip_at(&p, a, 4.0);
    let op = with_ripple(
        &p,
        Op::RemoveClips { ids: vec![id] },
        RippleMode::Track,
        true,
    );
    let ops = crate::groups::expand(&p, op);
    for o in &ops {
        run(&mut p, o);
    }
    // The partner clip went too, and both tracks closed up once.
    assert_eq!(starts(&p, a), vec![0.0, 4.0]);
    assert_eq!(starts(&p, b), vec![0.0, 4.0]);
}

#[test]
fn razor_deletes_midi_and_open_automation_in_the_range() {
    let (mut p, a, b) = project();
    let ai = p.track_index(a).unwrap();
    {
        let t = Arc::make_mut(&mut p.tracks[ai]);
        t.x.auto_open = true;
        t.automation.push(Lane {
            target: Target::Volume,
            points: vec![(0.0, 0.0), (12.0, 1.0)],
            on: true,
        });
    }
    let op = Op::Razor {
        ranges: vec![Span {
            start: 2.0,
            end: 6.0,
            tracks: vec![a],
        }],
        by: 0.0,
        copy: false,
    };
    run(&mut p, &op);
    let t = p.track(a).unwrap();
    let spans: Vec<(f64, f64)> = t
        .clips
        .iter()
        .map(|c| (c.start, c.start + c.len_beats_midi()))
        .collect();
    assert_eq!(spans, vec![(0.0, 2.0), (6.0, 8.0), (8.0, 12.0)]);
    // The lane keeps its values at the edges, nothing inside.
    let pts = &t.automation[0].points;
    assert!(
        pts.iter().all(|q| q.0 <= 2.0 + 1e-9 || q.0 >= 6.0 - 1e-9),
        "{pts:?}"
    );
    assert!((value_at(pts, 0.0).unwrap() - 0.0).abs() < 1e-6);
    assert!((value_at(pts, 12.0).unwrap() - 1.0).abs() < 1e-6);
    // Track B untouched.
    assert_eq!(starts(&p, b), vec![0.0, 4.0, 8.0]);
}

trait Len {
    fn len_beats_midi(&self) -> f64;
}

impl Len for Arc<Clip> {
    fn len_beats_midi(&self) -> f64 {
        match &self.data {
            ClipData::Midi { len, .. } => *len,
            _ => 0.0,
        }
    }
}

#[test]
fn razor_moves_and_copies_a_range_over_tracks() {
    let (mut p, a, b) = project();
    let r = vec![Span {
        start: 0.0,
        end: 4.0,
        tracks: vec![a, b],
    }];
    let mut q = p.clone();
    run(
        &mut q,
        &Op::Razor {
            ranges: r.clone(),
            by: 12.0,
            copy: true,
        },
    );
    assert_eq!(starts(&q, a), vec![0.0, 4.0, 8.0, 12.0]);
    assert_eq!(starts(&q, b), vec![0.0, 4.0, 8.0, 12.0]);
    // Moved onto the clip at 8: it is replaced there.
    run(
        &mut p,
        &Op::Razor {
            ranges: r,
            by: 8.0,
            copy: false,
        },
    );
    assert_eq!(starts(&p, a), vec![4.0, 8.0]);
    let moved = p.track(a).unwrap().clips[1].clone();
    assert_eq!(moved.midi().unwrap().notes[0].2, 60);
    // Ids stay unique.
    let mut ids: Vec<u32> = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.id))
        .collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n);
}

#[test]
fn lock_refuses_moves_trims_deletes_razor_and_ripple_but_allows_a_rename() {
    let (mut p, a, b) = project();
    let id = clip_at(&p, a, 4.0);
    let mut c = (**p.find_clip(id).unwrap().1).clone();
    c.x.lock = true;
    run(&mut p, &Op::SetClip { clip: c.clone() });
    assert!(refusal(&p, &Op::RemoveClips { ids: vec![id] }).is_some());
    assert!(refusal(
        &p,
        &Op::MoveClips {
            ids: vec![id],
            beats: 1.0,
            tracks: 0
        }
    )
    .is_some());
    let mut trim = c.clone();
    if let ClipData::Midi { len, .. } = &mut trim.data {
        *len = 2.0;
    }
    assert!(refusal(&p, &Op::SetClip { clip: trim }).is_some());
    let mut named = c.clone();
    named.name = "KEEP".into();
    named.x.notes = "the good one".into();
    assert!(refusal(&p, &Op::SetClip { clip: named }).is_none());
    let razor = Op::Razor {
        ranges: vec![Span {
            start: 5.0,
            end: 6.0,
            tracks: vec![a],
        }],
        by: 0.0,
        copy: false,
    };
    assert!(refusal(&p, &razor).is_some());
    // A ripple from an earlier delete would move it.
    let first = clip_at(&p, a, 0.0);
    let rip = with_ripple(
        &p,
        Op::RemoveClips { ids: vec![first] },
        RippleMode::Track,
        true,
    );
    assert!(refusal(&p, &rip).is_some());
    // Track B is free.
    assert!(refusal(
        &p,
        &Op::RemoveClips {
            ids: vec![clip_at(&p, b, 0.0)]
        }
    )
    .is_none());
    // A locked track locks its clips and takes no new ones.
    run(
        &mut p,
        &Op::SetTrack {
            id: b,
            field: TrackField::Lock(true),
        },
    );
    assert!(refusal(
        &p,
        &Op::RemoveClips {
            ids: vec![clip_at(&p, b, 0.0)]
        }
    )
    .is_some());
    assert!(refusal(
        &p,
        &Op::AddClip {
            track: b,
            clip: midi(20.0, 1.0, vec![])
        }
    )
    .is_some());
}

#[test]
fn marker_spans_run_from_marker_to_marker_and_skip_good_moments() {
    let (mut p, _, _) = project();
    p.markers.push(Marker {
        id: 600,
        name: "INTRO".into(),
        beat: 0.0,
        color: None,
    });
    p.markers.push(Marker {
        id: 601,
        name: "GOOD 1".into(),
        beat: 2.0,
        color: Some(3),
    });
    let s = marker_spans(&p, Some(16.0));
    let v: Vec<(&str, f64, f64)> = s
        .iter()
        .map(|m| (m.name.as_str(), m.start, m.end))
        .collect();
    assert_eq!(v, vec![("INTRO", 0.0, 8.0), ("CHORUS", 8.0, 16.0)]);
    assert_eq!(marker_step(&p, 0.0, true).unwrap().beat, 2.0);
    assert_eq!(marker_step(&p, 8.0, false).unwrap().beat, 2.0);
    assert!(marker_step(&p, 8.0, true).is_none());
    let (ms, id) = add_marker(&p, 3.0);
    assert!(ms
        .iter()
        .any(|m| m.id == id && m.beat == 3.0 && m.name == "M4"));
    assert!(ms.windows(2).all(|w| w[0].beat <= w[1].beat));
}

#[test]
fn colour_rules_colour_by_name_and_never_over_a_hand_colour() {
    let rules = default_rules();
    let pal = |n: &str| {
        crate::ui::edit::PALETTE
            .iter()
            .position(|(x, _)| *x == n)
            .unwrap() as u8
    };
    assert_eq!(rule_colour(&rules, "Kick In"), Some(pal("BLOOD")));
    assert_eq!(rule_colour(&rules, "GUITAR L"), Some(pal("RUST")));
    assert_eq!(rule_colour(&rules, "Bass DI"), Some(pal("NAVY")));
    assert_eq!(rule_colour(&rules, "GTR DI"), Some(pal("RUST")));
    assert_eq!(rule_colour(&rules, "BASS"), Some(pal("NAVY")));
    assert_eq!(rule_colour(&rules, "Lead Vox"), Some(pal("BONE")));
    assert_eq!(rule_colour(&rules, "DRONE 2"), Some(pal("PLUM")));
    assert_eq!(rule_colour(&rules, "Shaman drum"), Some(pal("MOSS")));
    assert_eq!(rule_colour(&rules, "FRAME"), Some(pal("MOSS")));
    assert_eq!(rule_colour(&rules, "OH2"), Some(pal("BLOOD")));
    // Short words only as words: no OH in JOHN, no DI in AUDIO.
    assert_eq!(rule_colour(&rules, "JOHN"), None);
    assert_eq!(rule_colour(&rules, "AUDIO 1"), None);
    let mut p = Project::new("t");
    for n in ["KICK", "VOX"] {
        apply(
            &mut p,
            &Op::AddTrack {
                kind: TrackKind::Audio,
                name: n.into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
    }
    let vox = p.tracks[1].id;
    apply(
        &mut p,
        &Op::SetTrack {
            id: vox,
            field: TrackField::Color(1),
        },
    )
    .unwrap();
    let ops = colour_ops(&p, &rules, None);
    assert_eq!(ops.len(), 1, "{ops:?}");
    for o in &ops {
        apply(&mut p, o).unwrap();
    }
    assert_eq!(p.tracks[0].color, pal("BLOOD"));
    assert!(!p.tracks[0].x.color_set);
    assert_eq!(p.tracks[1].color, 1);
    assert!(colour_ops(&p, &rules, None).is_empty());
}

#[test]
fn old_projects_read_without_the_new_fields_and_plain_ones_write_none() {
    let (p, _, _) = project();
    let text = serde_json::to_string(&p).unwrap();
    assert!(!text.contains("\"lock\"") && !text.contains("color_set"));
    let back: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(back, p);
}

#[test]
fn colour_watch_colours_new_tracks_and_renamed_automatic_ones_only() {
    use crate::editx::{default_rules, ColourWatch};
    let rules = default_rules();
    let mut p = Project::new("t");
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Audio,
            name: "OLD GTR".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let mut w = ColourWatch::default();
    w.reset(&p);
    // A project opened: its tracks keep their colours.
    assert!(w.changed(&p, &rules).is_empty());
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Audio,
            name: "AUDIO 2".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let new = p.tracks.last().unwrap().id;
    // New: looked at (no rule for AUDIO, so no op), then renamed BASS.
    assert_eq!(w.changed(&p, &rules), vec![new]);
    assert!(crate::editx::colour_ops(&p, &rules, Some(&[new])).is_empty());
    crate::ops::apply(
        &mut p,
        &Op::SetTrack {
            id: new,
            field: TrackField::Name("BASS DI".into()),
        },
    )
    .unwrap();
    assert_eq!(w.changed(&p, &rules), vec![new]);
    let ops = crate::editx::colour_ops(&p, &rules, Some(&[new]));
    assert_eq!(ops.len(), 1);
    crate::ops::apply(&mut p, &ops[0]).unwrap();
    assert_eq!(p.track(new).unwrap().color, crate::editx::pal("NAVY"));
    assert!(!p.track(new).unwrap().x.color_set);
    // The old track renamed: its colour was not a rule's, so it stays.
    let old = p.tracks[0].id;
    crate::ops::apply(
        &mut p,
        &Op::SetTrack {
            id: old,
            field: TrackField::Name("VOX".into()),
        },
    )
    .unwrap();
    assert!(w.changed(&p, &rules).is_empty());
    // A colour picked by hand is never changed.
    crate::ops::apply(
        &mut p,
        &Op::SetTrack {
            id: new,
            field: TrackField::Color(3),
        },
    )
    .unwrap();
    assert!(p.track(new).unwrap().x.color_set);
    assert!(crate::editx::colour_ops(&p, &rules, None)
        .iter()
        .all(|o| !matches!(o, Op::SetTrack { id, .. } if *id == new)));
}

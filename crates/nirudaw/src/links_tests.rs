use super::*;
use crate::ops::{apply, History};

fn midi(start: f64, len: f64, notes: Vec<Note>) -> Clip {
    Clip {
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Midi {
            len,
            takes: vec![MidiTake {
                notes,
                cc: Vec::new(),
            }],
            looped: None,
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    }
}

fn audio(file: &str, start: f64, frames: u64, takes: usize) -> Clip {
    Clip {
        id: 0,
        start,
        name: String::new(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: (0..takes)
                .map(|k| AudioTake {
                    file: format!("{file}-{k}.wav"),
                    src: 0,
                })
                .collect(),
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
        color: None,
        comp: Vec::new(),
        x: Default::default(),
    }
}

fn part(id: u32, name: &str, start: f64, end: f64) -> Part {
    Part {
        id,
        name: name.into(),
        start,
        end,
        hold: false,
        change: Change::Bar,
        fade_ms: 0,
        color: 0,
    }
}

/// What the engine does (control.rs `link_hook` + `apply`): Ok(message)
/// or the refusal.
fn edit(p: &mut Project, h: &mut History, op: Op, live: bool) -> Result<String, String> {
    let mut post = p.clone();
    apply(&mut post, &op)?;
    let (op, text) = match hook(p, &post, &op, live) {
        Hook::Keep => (op, String::new()),
        Hook::Also(more, text) => {
            let mut ops = vec![op];
            ops.extend(more);
            (Op::Batch { ops }, text)
        }
        Hook::Refuse(t) => return Err(t),
    };
    h.apply(p, &op)?;
    Ok(text)
}

/// Two tracks (synth, audio), VERSE 0..8 and CHORUS 8..16 with music,
/// a volume lane, and CHORUS duplicated linked to 16..24.
fn song() -> (Project, History, u32, u32) {
    let mut p = Project::new("L");
    for (kind, name) in [(TrackKind::Instrument, "S"), (TrackKind::Audio, "A")] {
        apply(
            &mut p,
            &Op::AddTrack {
                kind,
                name: name.into(),
                plugin: None,
                index: None,
            },
        )
        .unwrap();
    }
    let (s, a) = (p.tracks[0].id, p.tracks[1].id);
    for c in [
        midi(0.0, 8.0, vec![Note(0.0, 1.0, 60, 100, 0)]),
        midi(8.0, 4.0, vec![Note(1.0, 1.0, 62, 100, 0)]),
        midi(12.0, 4.0, vec![Note(0.0, 2.0, 64, 90, 0)]),
    ] {
        apply(&mut p, &Op::AddClip { track: s, clip: c }).unwrap();
    }
    // 2 beats at 120 BPM, 48 kHz.
    apply(
        &mut p,
        &Op::AddClip {
            track: a,
            clip: audio("gtr", 9.0, 48000, 2),
        },
    )
    .unwrap();
    p.track_mut(s).unwrap().automation.push(Lane {
        target: Target::Volume,
        points: vec![(0.0, -6.0), (10.0, -3.0), (14.0, 0.0)],
        on: true,
    });
    p.parts.push(part(91, "VERSE", 0.0, 8.0));
    p.parts.push(part(92, "CHORUS", 8.0, 16.0));
    let mut h = History::default();
    edit(
        &mut p,
        &mut h,
        Op::Batch {
            ops: vec![
                Op::CopyTime {
                    start: 8.0,
                    end: 16.0,
                    to: 16.0,
                },
                Op::LinkParts {
                    from: 92,
                    starts: vec![16.0],
                },
            ],
        },
        false,
    )
    .unwrap();
    (p, h, s, a)
}

fn part_at(p: &Project, start: f64) -> Part {
    p.parts
        .iter()
        .find(|q| (q.start - start).abs() < 1e-9)
        .cloned()
        .unwrap()
}

fn music(p: &Project, start: f64) -> Content {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    content(p, &tm, &part_at(p, start)).0
}

fn same(p: &Project) -> bool {
    music(p, 8.0) == music(p, 16.0)
}

fn clip_in(p: &Project, track: u32, at: f64) -> Clip {
    (**p.track(track)
        .unwrap()
        .clips
        .iter()
        .find(|c| (c.start - at).abs() < 1e-9)
        .unwrap())
    .clone()
}

fn ids_unique(p: &Project) -> bool {
    let mut ids: Vec<u32> = p
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.id))
        .collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    ids.len() == n && ids.iter().all(|&i| i <= p.next_id)
}

#[test]
fn a_linked_duplicate_shares_its_music() {
    let (p, _, _, _) = song();
    let c2 = part_at(&p, 16.0);
    assert_eq!(members(&p, 92).len(), 2);
    assert_eq!(set_of(&p, c2.id), set_of(&p, 92));
    assert!(same(&p));
    assert_eq!(set_of(&p, 91), 0);
    assert!(ids_unique(&p));
}

#[test]
fn a_new_clip_in_one_linked_part_comes_in_all() {
    let (mut p, mut h, s, _) = song();
    let text = edit(
        &mut p,
        &mut h,
        Op::AddClip {
            track: s,
            clip: midi(18.0, 1.0, vec![Note(0.0, 0.5, 70, 100, 0)]),
        },
        false,
    )
    .unwrap();
    assert!(text.contains("CHORUS"), "{text}");
    assert!(same(&p));
    assert_eq!(clip_in(&p, s, 10.0).data, clip_in(&p, s, 18.0).data);
    assert!(ids_unique(&p));
    // One undo step takes both away.
    h.undo(&mut p).unwrap();
    assert!(p.track(s).unwrap().clips.iter().all(|c| c.start != 10.0));
    assert!(p.track(s).unwrap().clips.iter().all(|c| c.start != 18.0));
    // The verse is never touched.
    assert_eq!(clip_in(&p, s, 0.0).start, 0.0);
}

#[test]
fn note_edits_move_trim_split_and_delete_are_mirrored_with_stable_ids() {
    let (mut p, mut h, s, _) = song();
    let id2 = clip_in(&p, s, 20.0).id;
    // Notes edited in the second chorus.
    let mut c = clip_in(&p, s, 16.0);
    if let ClipData::Midi { takes, .. } = &mut c.data {
        takes[0].notes.push(Note(2.0, 0.5, 67, 80, 0));
    }
    edit(&mut p, &mut h, Op::SetClip { clip: c }, false).unwrap();
    assert!(same(&p));
    // The first chorus' copy keeps its id.
    let first = clip_in(&p, s, 8.0);
    assert!(matches!(&first.data, ClipData::Midi { takes, .. } if takes[0].notes.len() == 2));
    // Trim (shorter) in the first chorus.
    let mut c = clip_in(&p, s, 12.0);
    if let ClipData::Midi { len, .. } = &mut c.data {
        *len = 3.0;
    }
    edit(&mut p, &mut h, Op::SetClip { clip: c }, false).unwrap();
    assert!(same(&p));
    assert_eq!(
        clip_in(&p, s, 20.0).id,
        id2,
        "an untouched copy keeps its id"
    );
    // Move inside the part.
    let id = clip_in(&p, s, 12.0).id;
    edit(
        &mut p,
        &mut h,
        Op::MoveClips {
            ids: vec![id],
            beats: 0.5,
            tracks: 0,
        },
        false,
    )
    .unwrap();
    assert!(same(&p));
    assert_eq!(clip_in(&p, s, 20.5).id, id2);
    // Split.
    let id = clip_in(&p, s, 16.0).id;
    edit(
        &mut p,
        &mut h,
        Op::SplitClips {
            ids: vec![id],
            at: 18.0,
        },
        false,
    )
    .unwrap();
    assert!(same(&p));
    assert!(p.track(s).unwrap().clips.iter().any(|c| c.start == 10.0));
    // Delete.
    let id = clip_in(&p, s, 10.0).id;
    edit(&mut p, &mut h, Op::RemoveClips { ids: vec![id] }, false).unwrap();
    assert!(same(&p));
    assert!(p.track(s).unwrap().clips.iter().all(|c| c.start != 18.0));
    assert!(ids_unique(&p));
    // Every step is one undo: back to the start.
    for _ in 0..5 {
        h.undo(&mut p).unwrap();
        assert!(same(&p));
    }
    let (q, _, _, _) = song();
    assert_eq!(music(&p, 16.0), music(&q, 16.0));
}

#[test]
fn a_clip_moved_out_of_a_linked_part_leaves_all_of_them() {
    let (mut p, mut h, s, _) = song();
    let id = clip_in(&p, s, 12.0).id;
    // Out of the first chorus, into the verse's time... no: past the
    // set, beyond the song end (beat 30).
    edit(
        &mut p,
        &mut h,
        Op::MoveClips {
            ids: vec![id],
            beats: 18.0,
            tracks: 0,
        },
        false,
    )
    .unwrap();
    assert!(same(&p));
    assert!(p.track(s).unwrap().clips.iter().all(|c| c.start != 20.0));
    assert_eq!(clip_in(&p, s, 30.0).id, id);
}

#[test]
fn comp_and_take_changes_on_audio_are_mirrored() {
    let (mut p, mut h, _, a) = song();
    let mut c = clip_in(&p, a, 9.0);
    c.take = 1;
    c.comp = vec![(0.0, 0), (1.0, 1)];
    edit(&mut p, &mut h, Op::SetClip { clip: c }, false).unwrap();
    assert!(same(&p));
    let c2 = clip_in(&p, a, 17.0);
    assert_eq!(c2.take, 1);
    assert_eq!(c2.comp, vec![(0.0, 0), (1.0, 1)]);
}

#[test]
fn automation_inside_is_mirrored_and_outside_stays() {
    let (mut p, mut h, s, _) = song();
    let mut lane = p.track(s).unwrap().automation[0].clone();
    // A new point in the second chorus and one in the verse.
    lane.points.push((19.0, -12.0));
    lane.points.sort_by(|a, b| a.0.total_cmp(&b.0));
    edit(
        &mut p,
        &mut h,
        Op::SetLane {
            track: s,
            lane: lane.clone(),
        },
        false,
    )
    .unwrap();
    assert!(same(&p));
    let pts = &p.track(s).unwrap().automation[0].points;
    assert!(pts.contains(&(11.0, -12.0)));
    assert!(pts.contains(&(0.0, -6.0)));
    // A point in the verse only: nothing mirrored.
    let mut lane = p.track(s).unwrap().automation[0].clone();
    lane.points.push((4.0, -1.0));
    lane.points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let text = edit(&mut p, &mut h, Op::SetLane { track: s, lane }, false).unwrap();
    assert!(text.is_empty());
    assert!(same(&p));
}

#[test]
fn an_edit_across_a_linked_edge_is_refused() {
    let (mut p, mut h, s, _) = song();
    // The verse clip (0..8) made longer: into the first chorus.
    let mut c = clip_in(&p, s, 0.0);
    if let ClipData::Midi { len, .. } = &mut c.data {
        *len = 10.0;
    }
    let before = p.clone();
    let e = edit(&mut p, &mut h, Op::SetClip { clip: c }, false).unwrap_err();
    assert!(e.contains("edge"), "{e}");
    assert_eq!(p, before);
}

#[test]
fn edits_that_change_linked_parts_differently_are_refused() {
    let (mut p, mut h, s, _) = song();
    let mut a = clip_in(&p, s, 8.0);
    let mut b = clip_in(&p, s, 16.0);
    for (c, k) in [(&mut a, 70u8), (&mut b, 72u8)] {
        if let ClipData::Midi { takes, .. } = &mut c.data {
            takes[0].notes.push(Note(3.0, 0.5, k, 80, 0));
        }
    }
    let before = p.clone();
    let e = edit(
        &mut p,
        &mut h,
        Op::Batch {
            ops: vec![Op::SetClip { clip: a }, Op::SetClip { clip: b }],
        },
        false,
    )
    .unwrap_err();
    assert!(e.contains("different"), "{e}");
    assert_eq!(p, before);
}

#[test]
fn the_same_edit_on_both_linked_parts_is_kept_once() {
    let (mut p, mut h, s, _) = song();
    let ids = vec![clip_in(&p, s, 12.0).id, clip_in(&p, s, 20.0).id];
    edit(&mut p, &mut h, Op::RemoveClips { ids }, false).unwrap();
    assert!(same(&p));
    assert_eq!(
        p.track(s).unwrap().clips.len(),
        3,
        "verse, two chorus clips left"
    );
}

#[test]
fn a_recording_into_a_linked_part_unlinks_it_and_copies_nothing() {
    let (mut p, mut h, s, _) = song();
    let text = edit(
        &mut p,
        &mut h,
        Op::AddClip {
            track: s,
            clip: midi(17.0, 1.0, vec![Note(0.0, 0.5, 50, 100, 0)]),
        },
        true,
    )
    .unwrap();
    assert!(text.contains("Unlinked CHORUS 2"), "{text}");
    assert!(!same(&p));
    assert!(p.track(s).unwrap().clips.iter().all(|c| c.start != 9.0));
    // A set of one is no set.
    assert!(p.links.is_empty());
}

#[test]
fn linking_checks_length_tempo_overlap_and_replaces_only_when_asked() {
    let (mut p, mut h, s, _) = song();
    // VERSE (0..8) differs from CHORUS: linking replaces its music.
    assert_eq!(
        can_link(&p, &part_at(&p, 8.0), &part_at(&p, 0.0)),
        Ok(false)
    );
    edit(
        &mut p,
        &mut h,
        Op::LinkParts {
            from: 92,
            starts: vec![0.0],
        },
        false,
    )
    .unwrap();
    assert_eq!(music(&p, 0.0), music(&p, 8.0));
    assert_eq!(members(&p, 92).len(), 3);
    assert!(ids_unique(&p));
    // Undo gives the verse its music back.
    h.undo(&mut p).unwrap();
    assert_eq!(clip_in(&p, s, 0.0).start, 0.0);
    assert_eq!(members(&p, 92).len(), 2);
    // A shorter part cannot link.
    p.parts.push(part(95, "TAG", 24.0, 28.0));
    assert!(can_link(&p, &part_at(&p, 8.0), &part_at(&p, 24.0)).is_err());
    let e = apply(
        &mut p.clone(),
        &Op::LinkParts {
            from: 92,
            starts: vec![24.0],
        },
    );
    assert!(e.is_err());
    // Overlapping parts cannot link.
    p.parts.push(part(96, "HALF", 12.0, 20.0));
    assert!(can_link(&p, &part_at(&p, 0.0), &part_at(&p, 12.0)).is_err());
    // Another tempo: no.
    let (mut q, _, _, _) = song();
    q.time.tempo.push(TempoPoint {
        beat: 18.0,
        bpm: 90.0,
        ramp: false,
    });
    q.time.tempo.push(TempoPoint {
        beat: 24.0,
        bpm: 120.0,
        ramp: false,
    });
    q.links.clear();
    let e = can_link(&q, &part_at(&q, 8.0), &part_at(&q, 16.0)).unwrap_err();
    assert!(e.contains("tempo"), "{e}");
}

#[test]
fn unlink_keeps_the_music_and_ends_a_set_of_two() {
    let (mut p, mut h, s, _) = song();
    edit(
        &mut p,
        &mut h,
        Op::LinkParts {
            from: 0,
            starts: vec![16.0],
        },
        false,
    )
    .unwrap();
    assert!(p.links.is_empty());
    assert!(same(&p));
    // Now edits stay where they are made.
    edit(
        &mut p,
        &mut h,
        Op::AddClip {
            track: s,
            clip: midi(18.0, 1.0, vec![]),
        },
        false,
    )
    .unwrap();
    assert!(!same(&p));
}

#[test]
fn time_edits_keep_links_and_a_part_cut_short_is_unlinked() {
    let (mut p, mut h, s, _) = song();
    // Ctrl+D on a linked part: the copy is linked too.
    edit(
        &mut p,
        &mut h,
        Op::CopyTime {
            start: 16.0,
            end: 24.0,
            to: 24.0,
        },
        false,
    )
    .unwrap();
    assert_eq!(members(&p, 92).len(), 3);
    // Moving the verse after the choruses keeps the set.
    edit(
        &mut p,
        &mut h,
        Op::MoveTime {
            start: 0.0,
            end: 8.0,
            to: 32.0,
        },
        false,
    )
    .unwrap();
    assert_eq!(members(&p, 92).len(), 3);
    assert_eq!(music(&p, 0.0), music(&p, 16.0));
    // An edit after the move is still mirrored.
    edit(
        &mut p,
        &mut h,
        Op::AddClip {
            track: s,
            clip: midi(1.0, 1.0, vec![]),
        },
        false,
    )
    .unwrap();
    assert_eq!(music(&p, 0.0), music(&p, 16.0));
    assert_eq!(music(&p, 8.0), music(&p, 16.0));
    // Two bars of the last chorus deleted: it is cut short and leaves.
    let text = edit(
        &mut p,
        &mut h,
        Op::DeleteTime {
            start: 20.0,
            end: 24.0,
        },
        false,
    )
    .unwrap();
    assert!(text.contains("Unlinked"), "{text}");
    assert_eq!(members(&p, 92).len(), 2);
}

#[test]
fn a_tempo_change_in_one_linked_part_unlinks_it() {
    let (mut p, mut h, _, _) = song();
    let mut time = p.time.clone();
    time.tempo.push(TempoPoint {
        beat: 20.0,
        bpm: 100.0,
        ramp: false,
    });
    let text = edit(&mut p, &mut h, Op::SetTime { time }, false).unwrap();
    assert!(text.contains("Unlinked"), "{text}");
    assert!(p.links.is_empty());
}

#[test]
fn a_part_dragged_over_a_linked_part_unlinks() {
    let (mut p, mut h, _, _) = song();
    let mut parts = p.parts.clone();
    let i = parts.iter().position(|q| q.start == 8.0).unwrap();
    parts[i].end = 18.0;
    let text = edit(&mut p, &mut h, Op::SetParts { parts }, false).unwrap();
    assert!(text.contains("Unlinked"), "{text}");
}

#[test]
fn projects_without_links_are_untouched() {
    let mut p = Project::new("old");
    apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Instrument,
            name: "S".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let s = p.tracks[0].id;
    let op = Op::AddClip {
        track: s,
        clip: midi(0.0, 4.0, vec![]),
    };
    let mut post = p.clone();
    apply(&mut post, &op).unwrap();
    assert!(matches!(hook(&p, &post, &op, false), Hook::Keep));
    let json = serde_json::to_string(&post).unwrap();
    assert!(!json.contains("\"links\""));
    // A 1.4.1 file (no links field) reads.
    let back: Project = serde_json::from_str(&json).unwrap();
    assert!(back.links.is_empty());
}

#[test]
fn group_style_edits_on_several_tracks_in_one_part_are_mirrored() {
    let (mut p, mut h, s, a) = song();
    // Pushed over the chorus' end (12..16 to 12.25..16.25): refused.
    let ids = vec![clip_in(&p, s, 12.0).id, clip_in(&p, a, 9.0).id];
    let e = edit(
        &mut p,
        &mut h,
        Op::MoveClips {
            ids,
            beats: 0.25,
            tracks: 0,
        },
        false,
    )
    .unwrap_err();
    assert!(e.contains("edge"), "{e}");
    // An edit group moves the synth and the guitar clips together.
    let ids = vec![clip_in(&p, s, 8.0).id, clip_in(&p, a, 9.0).id];
    edit(
        &mut p,
        &mut h,
        Op::MoveClips {
            ids,
            beats: 0.25,
            tracks: 0,
        },
        false,
    )
    .unwrap();
    assert!(same(&p));
    assert_eq!(clip_in(&p, a, 17.25).start, 17.25);
}

#[test]
fn a_linked_part_moved_stays_linked_and_keeps_its_automation() {
    let (mut p, mut h, s, _) = song();
    // CHORUS (8..16) moved after CHORUS 2: now CHORUS 2 8..16, CHORUS 16..24.
    let text = edit(
        &mut p,
        &mut h,
        Op::MoveTime {
            start: 8.0,
            end: 16.0,
            to: 24.0,
        },
        false,
    )
    .unwrap();
    assert!(text.is_empty(), "{text}");
    assert_eq!(members(&p, 92).len(), 2);
    assert_eq!(part_at(&p, 16.0).id, 92);
    assert!(same(&p));
    // Still mirrored.
    edit(
        &mut p,
        &mut h,
        Op::AddClip {
            track: s,
            clip: midi(9.5, 0.5, vec![]),
        },
        false,
    )
    .unwrap();
    assert!(same(&p));
    assert!(ids_unique(&p));
}

#[test]
fn clips_across_the_edges_are_split_to_link() {
    let (mut p, mut h, s, _) = song();
    p.links.clear();
    // A pad across the verse and the chorus (4..12) and one across the
    // chorus' end (14..20, over CHORUS 2's start).
    for c in [
        midi(4.0, 8.0, vec![Note(0.0, 8.0, 40, 70, 0)]),
        midi(14.0, 6.0, vec![]),
    ] {
        apply(&mut p, &Op::AddClip { track: s, clip: c }).unwrap();
    }
    let (a, b) = (part_at(&p, 8.0), part_at(&p, 16.0));
    assert!(can_link(&p, &a, &b).is_err());
    assert_eq!(edge_splits(&p, &a).len(), 2);
    let (ops, _same) = link_ops(&p, a.id, b.id).unwrap();
    assert!(ops.len() >= 3);
    edit(&mut p, &mut h, Op::Batch { ops }, false).unwrap();
    assert_eq!(members(&p, a.id).len(), 2);
    assert!(same(&p));
    assert!(music(&p, 8.0).edges.is_empty());
    assert!(ids_unique(&p));
    // The verse keeps its piece of the pad.
    assert!(p
        .track(s)
        .unwrap()
        .clips
        .iter()
        .any(|c| c.start == 4.0 && matches!(c.data, ClipData::Midi { len, .. } if len == 4.0)));
}

// ------------------------------------------------- 1.5.0 integration

/// What an edit would do with no link rules at all.
fn plain(p: &Project, op: &Op) -> Project {
    let mut q = p.clone();
    apply(&mut q, op).unwrap();
    q
}

fn tracks_eq(a: &Project, b: &Project) -> bool {
    a.tracks.len() == b.tracks.len()
        && a.tracks
            .iter()
            .zip(&b.tracks)
            .all(|(x, y)| x.clips == y.clips && x.automation == y.automation)
}

/// QUANTIZE AUDIO inside a linked part is an edit like any other: the
/// slices come in every linked part, one undo step takes them all away.
#[test]
fn audio_quantize_in_a_linked_part_is_mirrored_and_undoes_in_one() {
    let (mut p, mut h, _, a) = song();
    let before = p.clone();
    let c = clip_in(&p, a, 9.0);
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let sl = crate::groove::slices(
        48_000,
        &[12_000, 30_000],
        &[11_900, 29_900],
        &[-300, 400],
        96,
    );
    let op = crate::groove::quantize_ops(a, &c, &sl, &tm).expect("an op");
    let text = edit(&mut p, &mut h, op, false).unwrap();
    assert!(text.contains("Linked: also"), "{text}");
    assert!(same(&p), "both linked parts have the slices");
    assert_ne!(music(&p, 8.0), music(&before, 8.0));
    assert!(ids_unique(&p));
    h.undo(&mut p).unwrap();
    assert!(tracks_eq(&p, &before), "one undo");
}

/// TEMPO FROM PLAYING (a SetTime with every clip kept at its seconds) and
/// a tempo-row Retime are time edits: the links are checked, never
/// mirrored, so no part's music is replaced by another's.
#[test]
fn tempo_edits_never_copy_music_between_linked_parts() {
    // Tempo from playing: a new map that differs inside the linked copy.
    let (mut p, mut h, _, _) = song();
    let mut time = p.time.clone();
    time.tempo = vec![
        TempoPoint {
            beat: 0.0,
            bpm: 120.0,
            ramp: false,
        },
        TempoPoint {
            beat: 18.0,
            bpm: 97.0,
            ramp: false,
        },
    ];
    let mut ops = crate::groove::keep_time_ops(&p, &time, 0.0);
    ops.push(Op::SetTime { time: time.clone() });
    let op = Op::Batch { ops };
    let want = plain(&p, &op);
    let text = edit(&mut p, &mut h, op, false).unwrap();
    assert!(tracks_eq(&p, &want), "nothing copied: {text}");
    assert!(text.is_empty() || text.contains("Unlinked"), "{text}");
    // A Retime from the tempo row, same map: also only checked.
    let (mut p, mut h, _, _) = song();
    let op = Op::Retime {
        time: time.clone(),
        step: false,
    };
    let want = plain(&p, &op);
    let text = edit(&mut p, &mut h, op, false).unwrap();
    assert!(tracks_eq(&p, &want), "nothing copied: {text}");
    assert!(text.contains("Unlinked"), "{text}");
    // A Retime after the linked parts (they stay alike) keeps the link.
    // (One before them moves their audio by seconds, not beats, so they
    // differ and are unlinked, as above.)
    let (mut p, mut h, _, _) = song();
    let mut t2 = p.time.clone();
    t2.tempo.push(TempoPoint {
        beat: 32.0,
        bpm: 100.0,
        ramp: false,
    });
    let op = Op::Retime {
        time: t2,
        step: false,
    };
    let want = plain(&p, &op);
    edit(&mut p, &mut h, op, false).unwrap();
    assert!(tracks_eq(&p, &want));
    assert!(!p.links.is_empty(), "still linked");
    assert!(same(&p));
}

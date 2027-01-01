//! BAKE of a piece track (an instrument playing a ONE MIDI TRACK's notes
//! or its own): an audio track under it with its fader and output, the
//! piece track muted and hidden; FEEL in the audio; UNBAKE takes it back.
use super::*;
use crate::drumkit::outputs::tests::{diff, kit_project, mix, peak, tmp};
use crate::ops::{History, Op, TrackField};

#[test]
fn a_piece_track_bakes_to_an_audio_track_under_it_and_unbakes() {
    let d = tmp("piece");
    let (mut p, id) = kit_project();
    crate::ops::apply(
        &mut p,
        &Op::SetTrack {
            id,
            field: TrackField::Volume(-4.0),
        },
    )
    .unwrap();
    let before = mix(&p, &d);
    let t = p.track(id).unwrap().clone();
    assert!(can(&p, &t));
    assert_eq!(targets(&p, id), [id]);
    let (file, frames, start) = crate::export::render_bake(&p, &d, id, false, &mut |_| {}).unwrap();
    let rs = [Render {
        track: id,
        file,
        frames,
        start,
    }];
    let mut h = History::default();
    let op = ops(&p, &rs, false).unwrap();
    let was = p.clone();
    h.apply(&mut p, &op).unwrap();
    let src = p.track(id).unwrap();
    assert!(src.mute);
    assert_eq!(src.x.hide, HIDE_RECORD | HIDE_MIX);
    let i = p.track_index(id).unwrap();
    let a = &p.tracks[i + 1];
    assert_eq!(a.kind, TrackKind::Audio);
    assert_eq!(a.name, "DRUMS BAKED");
    assert_eq!(a.volume_db, -4.0);
    assert_eq!(a.x.baked.as_ref().and_then(|b| b.source), Some(id));
    assert_eq!(a.clips.len(), 1);
    let after = mix(&p, &d);
    assert!(
        diff(&before, &after) < 2e-3 * peak(&before).max(1.0),
        "{} vs {}",
        diff(&before, &after),
        peak(&before)
    );
    // UNBAKE: the audio track goes, the piece track plays and shows.
    let aid = a.id;
    let op = unbake_ops(&p, &unbake_targets(&p, aid)).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    assert!(p.track(aid).is_none());
    let src = p.track(id).unwrap();
    assert!(!src.mute);
    assert_eq!(src.x.hide, 0);
    assert_eq!(p.tracks.len(), was.tracks.len());
    // Ctrl+Z of the bake.
    let mut q = was.clone();
    let mut h2 = History::default();
    h2.apply(&mut q, &ops(&was, &rs, false).unwrap()).unwrap();
    h2.undo(&mut q);
    assert_eq!(q.tracks, was.tracks);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn nothing_baked_twice_and_frozen_or_empty_tracks_are_not_baked() {
    let (mut p, id) = kit_project();
    let folder_less = targets(&p, id);
    assert_eq!(folder_less, [id]);
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Audio,
            name: "VOX".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    let vox = p.tracks.iter().find(|t| t.name == "VOX").unwrap().id;
    assert!(targets(&p, vox).is_empty());
    assert!(unbake_ops(&p, &[vox]).is_err());
}

// 1.17 drums
#[test]
fn bake_all_drums_finds_the_drum_tracks_and_a_baked_track_knows_its_hidden_source() {
    let (mut p, id) = kit_project();
    assert_eq!(drum_targets(&p), [id], "the kit's track plays drums");
    assert!(all_baked(&p).is_empty());
    // A track that is not drums is not baked by BAKE ALL DRUMS.
    crate::ops::apply(
        &mut p,
        &Op::AddTrack {
            kind: TrackKind::Audio,
            name: "VOX".into(),
            plugin: None,
            index: None,
        },
    )
    .unwrap();
    assert_eq!(drum_targets(&p), [id]);
    let rs = [Render {
        track: id,
        file: "media/drums-baked.wav".into(),
        frames: 48000,
        start: 0.0,
    }];
    let op = ops(&p, &rs, false).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    let baked_id = all_baked(&p)[0];
    let a = p.track(baked_id).unwrap().clone();
    assert_eq!(hidden_source(&p, &a), Some(id), "muted and hidden under it");
    assert!(
        drum_targets(&p).is_empty(),
        "the hidden source is not baked again"
    );
    // Shown again by hand: nothing to restore.
    let mut q = p.clone();
    crate::ops::apply(
        &mut q,
        &Op::SetTrack {
            id,
            field: TrackField::Mute(false),
        },
    )
    .unwrap();
    crate::ops::apply(
        &mut q,
        &Op::SetTrack {
            id,
            field: TrackField::Hide(0),
        },
    )
    .unwrap();
    assert_eq!(hidden_source(&q, &a), None);
    // UNBAKE ALL takes every baked track back.
    let op = unbake_ops(&p, &all_baked(&p)).unwrap();
    crate::ops::apply(&mut p, &op).unwrap();
    assert!(all_baked(&p).is_empty());
    assert!(!p.track(id).unwrap().mute);
}

//! 1.16 drums2: BAKE TO AUDIO and UNBAKE. When the drums are done, a
//! kit output track (KIT OUTPUTS) or a piece track (KIT TO TRACKS, or
//! any instrument track) becomes audio for the mix: rendered with FEEL
//! and the clips as they play, before or after the track's effects.
//!
//! - A kit output track keeps its place, fader, sends and output: the
//!   audio goes on it as a clip and it stops playing the instrument's
//!   output (post FX: its effects are bypassed, they are in the audio).
//! - A piece track (an instrument) gets an audio track right under it
//!   with the same fader, pan, output, sends and folder (pre FX: copies
//!   of its effects); the piece track is muted and hidden, kept.
//!
//! The MIDI, the instrument and the effects stay in the project, so one
//! Ctrl+Z, or UNBAKE at any time later, brings everything back.
use crate::model::*;
use crate::ops::{Op, TrackField};

/// Whether track `t` can be baked: a kit output, or an instrument track
/// that plays notes (its own MIDI clips or a ONE MIDI TRACK's), not
/// baked or frozen already.
pub fn can(p: &Project, t: &Track) -> bool {
    if t.frozen.is_some() || t.x.baked.is_some() {
        return false;
    }
    match t.kind {
        TrackKind::Audio => t.x.aux_from.is_some_and(|a| p.track(a.track).is_some()),
        TrackKind::Instrument => {
            t.instrument.is_some()
                && (t.x.midi_from.is_some() || t.clips.iter().any(|c| c.is_midi() && !c.mute))
        }
        _ => false,
    }
}

/// Whether the track menu offers BAKE for `t` (without the project: a
/// folder always, the engine says when nothing in it bakes).
pub fn may_bake(t: &Track) -> bool {
    if t.x.folder {
        return true;
    }
    if t.frozen.is_some() || t.x.baked.is_some() {
        return false;
    }
    match t.kind {
        TrackKind::Audio => t.x.aux_from.is_some(),
        TrackKind::Instrument => {
            t.instrument.is_some()
                && (t.x.midi_from.is_some() || t.clips.iter().any(|c| c.is_midi() && !c.mute))
        }
        _ => false,
    }
}

/// Whether track `t` was baked (UNBAKE shows then).
pub fn baked(t: &Track) -> bool {
    t.x.baked.is_some()
}

/// The tracks BAKE takes for track `id`: the track itself, or for a
/// folder every track in it that can be baked (a whole kit at once).
pub fn targets(p: &Project, id: u32) -> Vec<u32> {
    let Some(t) = p.track(id) else {
        return Vec::new();
    };
    if t.x.folder {
        // A kit's own track (the one its outputs or piece tracks play)
        // is not baked: its sound is on those tracks.
        return p
            .tracks
            .iter()
            .filter(|x| in_folder(p, x.id, id) && can(p, x) && !feeds(p, x.id))
            .map(|x| x.id)
            .collect();
    }
    if can(p, t) && !feeds(p, id) {
        vec![id]
    } else {
        Vec::new()
    }
}

/// The baked tracks UNBAKE takes for track `id` (a folder: all in it).
pub fn unbake_targets(p: &Project, id: u32) -> Vec<u32> {
    let Some(t) = p.track(id) else {
        return Vec::new();
    };
    if t.x.folder {
        return p
            .tracks
            .iter()
            .filter(|x| in_folder(p, x.id, id) && baked(x))
            .map(|x| x.id)
            .collect();
    }
    if baked(t) {
        vec![id]
    } else {
        Vec::new()
    }
}

// 1.17 drums
/// Whether track `t` is drums: a drum instrument (a kit, a drum machine,
/// NIRUSAMPLE playing drums), a kit output, or a piece track of one.
pub fn is_drums(p: &Project, t: &Track) -> bool {
    if let Some(a) = t.x.aux_from {
        return p.track(a.track).is_some_and(|k| k.hits() || k.auto_hits());
    }
    if t.kind != TrackKind::Instrument {
        return false;
    }
    if crate::drumkit::piece_sample(t).is_some() {
        return true;
    }
    t.hits()
        || t.x
            .midi_from
            .and_then(|m| p.track(m))
            .is_some_and(|m| m.hits())
}

/// BAKE ALL DRUMS: every drum track that bakes (kit outputs and piece
/// tracks; a kit whose sound is on those tracks is not baked itself).
pub fn drum_targets(p: &Project) -> Vec<u32> {
    p.tracks
        .iter()
        .filter(|t| can(p, t) && !feeds(p, t.id) && is_drums(p, t) && !source_of_bake(p, t.id))
        .map(|t| t.id)
        .collect()
}

/// Whether a baked track came from track `id` (it is muted and hidden
/// under its audio, not baked again).
fn source_of_bake(p: &Project, id: u32) -> bool {
    p.tracks
        .iter()
        .any(|b| b.x.baked.as_ref().and_then(|x| x.source) == Some(id))
}

/// UNBAKE ALL: every baked track.
pub fn all_baked(p: &Project) -> Vec<u32> {
    p.tracks.iter().filter(|t| baked(t)).map(|t| t.id).collect()
}

/// The source track a baked piece track left muted and hidden (None: a
/// kit output baked in place, or the source is gone or shown again).
pub fn hidden_source(p: &Project, t: &Track) -> Option<u32> {
    let src = t.x.baked.as_ref()?.source?;
    let s = p.track(src)?;
    (s.x.hide != 0 || s.mute).then_some(src)
}

/// Whether other tracks play track `id`'s notes or outputs.
fn feeds(p: &Project, id: u32) -> bool {
    p.tracks.iter().any(|x| {
        x.id != id && (x.x.midi_from == Some(id) || x.x.aux_from.is_some_and(|a| a.track == id))
    })
}

fn in_folder(p: &Project, id: u32, folder: u32) -> bool {
    let mut at = p.track(id).and_then(|t| t.x.parent);
    for _ in 0..32 {
        match at {
            Some(f) if f == folder => return true,
            Some(f) => at = p.track(f).and_then(|t| t.x.parent),
            None => return false,
        }
    }
    false
}

/// One baked render: the track, the file (relative to the project), its
/// frames and the beat it starts at.
#[derive(Clone, Debug, PartialEq)]
pub struct Render {
    pub track: u32,
    pub file: String,
    pub frames: u64,
    pub start: f64,
}

fn audio_clip(name: &str, r: &Render) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start: r.start,
        name: name.to_string(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames: r.frames,
            takes: vec![AudioTake {
                file: r.file.clone(),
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

/// The new clip ids between two states of a project.
fn new_clip(before: &Project, after: &Project) -> Option<u32> {
    after
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter().map(|c| c.id))
        .find(|id| before.find_clip(*id).is_none())
}

/// The one undo step of BAKE for the renders `rs` (`fx`: they were
/// rendered after the effects).
pub fn ops(p: &Project, rs: &[Render], fx: bool) -> Result<Op, String> {
    let mut sim = p.clone();
    let mut ops: Vec<Op> = Vec::new();
    let push = |sim: &mut Project, ops: &mut Vec<Op>, op: Op| -> Result<(), String> {
        crate::ops::apply(sim, &op)?;
        ops.push(op);
        Ok(())
    };
    let feel = p.feel.as_ref().is_some_and(|f| f.on);
    for r in rs {
        let t = sim.track(r.track).cloned().ok_or("a baked track is gone")?;
        if !can(&sim, &t) {
            return Err(format!("{} cannot be baked", t.name));
        }
        let name = format!("{} BAKED", t.name);
        let fx_of =
            |t: &Track| -> Vec<(u32, bool)> { t.fx.iter().map(|s| (s.id, s.bypass)).collect() };
        if t.kind == TrackKind::Audio {
            let before = sim.clone();
            push(
                &mut sim,
                &mut ops,
                Op::AddClip {
                    track: t.id,
                    clip: audio_clip(&name, r),
                },
            )?;
            let clip = new_clip(&before, &sim).ok_or("no clip")?;
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id: t.id,
                    field: TrackField::AuxFrom(None),
                },
            )?;
            let mut was = Vec::new();
            if fx {
                was = fx_of(&t);
                for (id, b) in &was {
                    if !b {
                        push(&mut sim, &mut ops, Op::BypassSlot { id: *id, on: true })?;
                    }
                }
            }
            push(
                &mut sim,
                &mut ops,
                Op::SetTrack {
                    id: t.id,
                    field: TrackField::Baked(Some(Baked {
                        clips: vec![clip],
                        aux_from: t.x.aux_from,
                        fx: was,
                        feel,
                        ..Default::default()
                    })),
                },
            )?;
            continue;
        }
        // A piece track: an audio track under it.
        let before = sim.clone();
        let index = sim.track_index(t.id).map(|i| i + 1);
        push(
            &mut sim,
            &mut ops,
            Op::AddTrack {
                kind: TrackKind::Audio,
                name: name.chars().take(32).collect(),
                plugin: None,
                index,
            },
        )?;
        let id = sim
            .tracks
            .iter()
            .map(|x| x.id)
            .find(|id| before.track(*id).is_none())
            .ok_or("no new track")?;
        let set = |sim: &mut Project, ops: &mut Vec<Op>, field: TrackField| {
            push(sim, ops, Op::SetTrack { id, field })
        };
        set(&mut sim, &mut ops, TrackField::Monitor(Monitor::Off))?;
        // Stereo, as the render is (a mono track would pan it again).
        set(&mut sim, &mut ops, TrackField::Input(Input::of(vec![0, 1])))?;
        set(&mut sim, &mut ops, TrackField::Color(t.color))?;
        set(&mut sim, &mut ops, TrackField::Volume(t.volume_db))?;
        set(&mut sim, &mut ops, TrackField::Pan(t.pan))?;
        if t.output.is_some() && t.output != t.x.parent {
            set(&mut sim, &mut ops, TrackField::Output(t.output))?;
        }
        for s in &t.sends {
            push(
                &mut sim,
                &mut ops,
                Op::AddSend {
                    track: id,
                    to: s.to,
                    level_db: s.level_db,
                    pre: s.pre,
                },
            )?;
        }
        if let Some(f) = t.x.parent {
            if sim.track(id).is_some_and(|x| x.x.parent != Some(f)) {
                let index = sim.track_index(id);
                push(
                    &mut sim,
                    &mut ops,
                    Op::SetParent {
                        id,
                        parent: Some(f),
                        index,
                    },
                )?;
            }
        }
        // Before the effects: they go on playing, on the audio track.
        if !fx {
            for s in t.fx.iter() {
                push(
                    &mut sim,
                    &mut ops,
                    Op::AddSlot {
                        track: id,
                        plugin: s.plugin.clone(),
                        instrument: false,
                        index: None,
                        state: s.state.clone(),
                    },
                )?;
            }
        }
        let before = sim.clone();
        push(
            &mut sim,
            &mut ops,
            Op::AddClip {
                track: id,
                clip: audio_clip(&name, r),
            },
        )?;
        let clip = new_clip(&before, &sim).ok_or("no clip")?;
        push(
            &mut sim,
            &mut ops,
            Op::SetTrack {
                id: t.id,
                field: TrackField::Mute(true),
            },
        )?;
        push(
            &mut sim,
            &mut ops,
            Op::SetTrack {
                id: t.id,
                field: TrackField::Hide(HIDE_RECORD | HIDE_MIX),
            },
        )?;
        push(
            &mut sim,
            &mut ops,
            Op::SetTrack {
                id,
                field: TrackField::Baked(Some(Baked {
                    clips: vec![clip],
                    source: Some(t.id),
                    source_mute: t.mute,
                    source_hide: t.x.hide,
                    feel,
                    ..Default::default()
                })),
            },
        )?;
    }
    if ops.is_empty() {
        return Err("nothing to bake".into());
    }
    Ok(Op::Batch { ops })
}

/// The one undo step of UNBAKE for tracks `ids` (baked ones): the
/// instrument output or the piece track plays again, the audio goes.
pub fn unbake_ops(p: &Project, ids: &[u32]) -> Result<Op, String> {
    let mut ops: Vec<Op> = Vec::new();
    for &id in ids {
        let t = p.track(id).ok_or("no such track")?;
        let b =
            t.x.baked
                .clone()
                .ok_or_else(|| format!("{} is not baked", t.name))?;
        match b.source {
            Some(src) => {
                ops.push(Op::RemoveTrack { id });
                if p.track(src).is_some() {
                    ops.push(Op::SetTrack {
                        id: src,
                        field: TrackField::Mute(b.source_mute),
                    });
                    ops.push(Op::SetTrack {
                        id: src,
                        field: TrackField::Hide(b.source_hide),
                    });
                }
            }
            None => {
                let have: Vec<u32> = b
                    .clips
                    .iter()
                    .copied()
                    .filter(|c| t.clips.iter().any(|x| x.id == *c))
                    .collect();
                if !have.is_empty() {
                    ops.push(Op::RemoveClips { ids: have });
                }
                if b.aux_from.is_some_and(|a| p.track(a.track).is_some()) {
                    ops.push(Op::SetTrack {
                        id,
                        field: TrackField::AuxFrom(b.aux_from),
                    });
                }
                for (s, on) in &b.fx {
                    if p.slot(*s).is_some() {
                        ops.push(Op::BypassSlot { id: *s, on: *on });
                    }
                }
                ops.push(Op::SetTrack {
                    id,
                    field: TrackField::Baked(None),
                });
            }
        }
    }
    if ops.is_empty() {
        return Err("nothing to unbake".into());
    }
    Ok(Op::Batch { ops })
}

#[cfg(test)]
mod tests;

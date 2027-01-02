//! 1.19 mix: picked tracks act together (REAPER's selected tracks).
//!
//! While several tracks are picked (Ctrl+click, Shift+click on their
//! names), moving one's fader moves the others' by as many dB (their
//! differences stay), its pan moves theirs by as much, and its mute,
//! solo or arm sets theirs the same, in every view: one op for all, one
//! undo step. Alt held on the control: only that track.
//!
//! SEND PICKED TO (the track menu): every picked track sends to a new
//! return (with NIRUVERB) or to a return there is, in one undo step.
use crate::model::{Project, TrackKind};
use crate::ops::{Op, TrackField};

/// `op` for every picked track when it moves one of them (`picked`: the
/// picked tracks, two or more), or as it is. `alone`: Alt was held.
pub fn expand(p: &Project, picked: &[u32], op: Op, alone: bool) -> Op {
    let Op::SetTrack { id, field } = &op else {
        return op;
    };
    if alone || picked.len() < 2 || !picked.contains(id) {
        return op;
    }
    let Some(me) = p.track(*id) else {
        return op;
    };
    let others = picked
        .iter()
        .filter(|o| **o != *id)
        .filter_map(|o| p.track(*o));
    let mut ops = vec![op.clone()];
    match field {
        TrackField::Volume(v) => {
            // Relative: the same dB; a track at -inf stays there.
            let d = v - me.volume_db.max(-144.0);
            if d == 0.0 {
                return op;
            }
            for t in others {
                if t.volume_db <= -144.0 {
                    continue;
                }
                ops.push(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Volume((t.volume_db + d).clamp(-144.0, 6.0)),
                });
            }
        }
        TrackField::Pan(v) => {
            let d = v - me.pan;
            if d == 0.0 {
                return op;
            }
            for t in others.filter(|t| t.kind != TrackKind::Vca) {
                ops.push(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Pan((t.pan + d).clamp(-1.0, 1.0)),
                });
            }
        }
        TrackField::Mute(on) => {
            for t in others.filter(|t| t.mute != *on) {
                ops.push(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Mute(*on),
                });
            }
        }
        TrackField::Solo(on) => {
            for t in others.filter(|t| t.solo != *on) {
                ops.push(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Solo(*on),
                });
            }
        }
        TrackField::Arm(on) => {
            // Only what can record: no busses, VCA faders or record-safe
            // tracks (which would refuse the whole step).
            for t in others.filter(|t| {
                t.arm != *on
                    && matches!(t.kind, TrackKind::Audio | TrackKind::Instrument)
                    && !(*on && t.x.rec_safe)
            }) {
                ops.push(Op::SetTrack {
                    id: t.id,
                    field: TrackField::Arm(*on),
                });
            }
        }
        _ => return op,
    }
    if ops.len() == 1 {
        return op;
    }
    Op::Batch { ops }
}

/// SEND PICKED TO > NEW RETURN: a reverb return (NIRUVERB) and a send
/// at -12 dB from each of `tracks`, one undo step; the return's name.
pub fn send_to_new_return(p: &Project, tracks: &[u32]) -> Option<(Op, String)> {
    let from: Vec<u32> = sources(p, tracks, None);
    let first = *from.first()?;
    let (op, bus, _) = super::inserts::new_return(p, first, super::inserts::ReturnKind::Reverb);
    let Op::Batch { mut ops } = op else {
        return None;
    };
    for t in from.iter().skip(1) {
        ops.push(Op::AddSend {
            track: *t,
            to: bus,
            level_db: -12.0,
            pre: false,
        });
    }
    let name = match ops.first() {
        Some(Op::AddTrack { name, .. }) => name.clone(),
        _ => "RETURN".into(),
    };
    Some((Op::Batch { ops }, name))
}

/// SEND PICKED TO > a return there is: a send at -12 dB from each of
/// `tracks` that has none to it yet (one undo step).
pub fn send_to(p: &Project, tracks: &[u32], bus: u32) -> Option<Op> {
    let ops: Vec<Op> = sources(p, tracks, Some(bus))
        .into_iter()
        .map(|t| Op::AddSend {
            track: t,
            to: bus,
            level_db: -12.0,
            pre: false,
        })
        .collect();
    (!ops.is_empty()).then_some(Op::Batch { ops })
}

/// The tracks of `tracks` that can send (to `bus`: not yet sending to
/// it, not the bus itself or what it feeds).
fn sources(p: &Project, tracks: &[u32], bus: Option<u32>) -> Vec<u32> {
    p.tracks
        .iter()
        .filter(|t| tracks.contains(&t.id) && t.kind != TrackKind::Vca)
        .filter(|t| match bus {
            Some(b) => {
                t.id != b
                    && !t.sends.iter().any(|s| s.to == b)
                    && p.track(b).is_some_and(|bt| {
                        super::inserts::send_targets(p, t)
                            .iter()
                            .any(|x| x.id == bt.id)
                    })
            }
            None => true,
        })
        .map(|t| t.id)
        .collect()
}

/// The returns SEND PICKED TO offers (busses with the RETURN plate).
pub fn returns(p: &Project) -> Vec<(u32, String)> {
    p.tracks
        .iter()
        .filter(|t| super::mixlook::role(p, t) == Some(super::mixlook::Role::Return))
        .map(|t| (t.id, super::widgets::track_name(t)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::apply;

    fn project() -> (Project, Vec<u32>) {
        let mut p = Project::new("G");
        for n in ["A", "B", "C"] {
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
        let ids: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
        apply(
            &mut p,
            &Op::SetTrack {
                id: ids[1],
                field: TrackField::Volume(-6.0),
            },
        )
        .unwrap();
        (p, ids)
    }

    #[test]
    fn picked_faders_move_by_the_same_db_and_buttons_together() {
        let (mut p, ids) = project();
        let picked = vec![ids[0], ids[1]];
        let op = Op::SetTrack {
            id: ids[0],
            field: TrackField::Volume(-3.0),
        };
        let g = expand(&p, &picked, op.clone(), false);
        apply(&mut p, &g).unwrap();
        assert_eq!(p.tracks[0].volume_db, -3.0);
        assert_eq!(p.tracks[1].volume_db, -9.0);
        assert_eq!(p.tracks[2].volume_db, 0.0, "not picked: untouched");
        // A drag's steps merge into one undo step.
        let k = g.merge_key().unwrap();
        let g2 = expand(
            &p,
            &picked,
            Op::SetTrack {
                id: ids[0],
                field: TrackField::Volume(-4.0),
            },
            false,
        );
        assert_eq!(g2.merge_key().unwrap(), k);
        // Alt: only this one.
        assert_eq!(expand(&p, &picked, op.clone(), true), op);
        // Not one of the picked: only it.
        let lone = Op::SetTrack {
            id: ids[2],
            field: TrackField::Mute(true),
        };
        assert_eq!(expand(&p, &picked, lone.clone(), false), lone);
        // Mute, solo, arm: the same for all; arming is no undo step.
        let arm = expand(
            &p,
            &picked,
            Op::SetTrack {
                id: ids[1],
                field: TrackField::Arm(true),
            },
            false,
        );
        assert!(!arm.undoable());
        apply(&mut p, &arm).unwrap();
        assert!(p.tracks[0].arm && p.tracks[1].arm && !p.tracks[2].arm);
        let pan = expand(
            &p,
            &picked,
            Op::SetTrack {
                id: ids[0],
                field: TrackField::Pan(-0.5),
            },
            false,
        );
        apply(&mut p, &pan).unwrap();
        assert_eq!(p.tracks[1].pan, -0.5);
    }

    #[test]
    fn send_picked_to_a_new_or_an_existing_return() {
        let (mut p, ids) = project();
        let (op, name) = send_to_new_return(&p, &ids[..2]).unwrap();
        apply(&mut p, &op).unwrap();
        let bus = p.tracks.iter().find(|t| t.name == name).unwrap().id;
        assert_eq!(bus, p.tracks.last().unwrap().id);
        assert!(p.tracks[0].sends.iter().any(|s| s.to == bus));
        assert!(p.tracks[1].sends.iter().any(|s| s.to == bus));
        assert!(p
            .track(bus)
            .unwrap()
            .fx
            .iter()
            .any(|s| s.plugin == "niruverb"));
        assert_eq!(
            returns(&p),
            vec![(bus, crate::ui::widgets::track_name(p.track(bus).unwrap()))]
        );
        // To the return there is: only the tracks not sending yet.
        let op = send_to(&p, &ids, bus).unwrap();
        let Op::Batch { ops } = &op else { panic!() };
        assert_eq!(ops.len(), 1);
        apply(&mut p, &op).unwrap();
        assert!(p.tracks[2].sends.iter().any(|s| s.to == bus));
        assert!(send_to(&p, &ids, bus).is_none());
    }
}

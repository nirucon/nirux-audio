//! 1.16 drums2, 1.17: FIT TO KIT after a kit change. When the kit a drum
//! track plays changes (a NIRUDRUMS pack, kit map or character, a
//! NIRUDRUMS 2.0 kit, or the piece of one of its KIT TO TRACKS piece
//! tracks) and some of its notes have no sound in the new kit, the
//! engine says so (`notice`: "N notes have no sound in this kit: FIT TO
//! KIT?"). Nothing moves by itself (1.17; 1.16 fitted at once): a click
//! on the notice runs FIT TO KIT (`fit_track`), every hit to the same
//! role on the new kit, as one undo step. Roles the new kit lacks keep
//! their notes, and the message names them. FIT TO KIT in the DRUMMER
//! menu stays for the clip being edited.
use super::{kit_of, retarget_report, written_kit, Slot};
use crate::model::{ClipData, DrumView, Project, Track};
use crate::ops::{Op, TrackField};
use std::collections::BTreeMap;
use std::path::Path;

/// What the kit change becomes.
#[derive(Debug)]
pub struct Fit {
    /// The kit change and the moved clips as one undo step (the op as it
    /// was when no hit moved).
    pub op: Op,
    /// Hits moved to the new kit's keys.
    pub moved: usize,
    /// Drums the new kit has no key for: (slot, the key its hits stay on,
    /// how many).
    pub kept: Vec<(Slot, u8, usize)>,
}

impl Fit {
    /// The status line: "Moved 12 hits to the new kit (Ctrl+Z undoes);
    /// no china in this kit: 4 hits kept on key 52".
    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.moved > 0 {
            parts.push(format!(
                "Moved {} hit{} to the new kit (Ctrl+Z undoes)",
                self.moved,
                if self.moved == 1 { "" } else { "s" }
            ));
        }
        for (s, key, n) in &self.kept {
            parts.push(format!(
                "no {} in this kit: {n} hit{} kept on key {key}",
                s.label().to_lowercase(),
                if *n == 1 { "" } else { "s" }
            ));
        }
        parts.join("; ")
    }
}

/// The track whose part follows when plugin slot `slot` changes: the
/// track it is the instrument of, or the MIDI track a piece track plays
/// from (KIT TO TRACKS, ONE MIDI TRACK).
fn part_track(p: &Project, slot: u32) -> Option<u32> {
    let owner = p
        .tracks
        .iter()
        .find(|t| t.instrument.as_ref().is_some_and(|s| s.id == slot))?;
    Some(owner.x.midi_from.unwrap_or(owner.id))
}

/// What FIT TO KIT would make of a plugin state change `op`
/// (`SetSlotState`, `SetPreset`) on a DRUMMER part, in one step with it:
/// None when the op changes no kit a DRUMMER part is written for, or
/// when it changes nothing the part plays. (1.16 applied it at once; the
/// engine now asks first, `notice`.)
pub fn hook(p: &Project, op: &Op, dir: &Path) -> Option<Fit> {
    let slot = match op {
        Op::SetSlotState { id, .. } | Op::SetPreset { id, .. } => *id,
        _ => return None,
    };
    let id = part_track(p, slot)?;
    let t = p.track(id)?;
    // Only parts DRUMMER wrote or fitted know their roles.
    if t.drum.roles.is_empty() {
        return None;
    }
    let mut post = p.clone();
    crate::ops::apply(&mut post, op).ok()?;
    let before = kit_of(p, t, dir);
    let after = kit_of(&post, post.track(id)?, dir);
    if before == after {
        return None;
    }
    let from = written_kit(t);
    let (ops, moved, kept) = refit(t, id, &from, &after, vec![op.clone()]);
    if moved == 0 {
        // The used roles keep their keys: the kit change alone.
        return (!kept.is_empty()).then(|| Fit {
            op: op.clone(),
            moved,
            kept,
        });
    }
    Some(Fit {
        op: Op::Batch { ops },
        moved,
        kept,
    })
}

/// The clips of track `t` (id `id`) moved from kit `from` to kit `to`,
/// after the ops `ops` (the kit change, or nothing): the ops, hits moved
/// and the roles `to` lacks. The track's roles follow when hits moved.
fn refit(
    t: &Track,
    id: u32,
    from: &super::KitKeys,
    after: &super::KitKeys,
    mut ops: Vec<Op>,
) -> (Vec<Op>, usize, Vec<(Slot, u8, usize)>) {
    let mut moved = 0;
    let mut kept: Vec<(Slot, u8, usize)> = Vec::new();
    for c in &t.clips {
        if !matches!(c.data, ClipData::Midi { .. }) {
            continue;
        }
        let mut nc = (**c).clone();
        let mut changed = false;
        if let ClipData::Midi { takes, .. } = &mut nc.data {
            for take in takes.iter_mut() {
                let (notes, miss) = retarget_report(&take.notes, from, after);
                let n = notes
                    .iter()
                    .zip(&take.notes)
                    .filter(|(a, b)| a.2 != b.2)
                    .count();
                if n > 0 {
                    moved += n;
                    take.notes = notes;
                    changed = true;
                }
                for (s, k, n) in miss {
                    match kept.iter_mut().find(|m| m.0 == s && m.1 == k) {
                        Some(m) => m.2 += n,
                        None => kept.push((s, k, n)),
                    }
                }
            }
        }
        if changed {
            ops.push(Op::SetClip { clip: nc });
        }
    }
    if moved > 0 {
        let roles = after.roles();
        if t.drum.roles != roles {
            ops.push(Op::SetTrack {
                id,
                field: TrackField::Drum(DrumView {
                    roles,
                    ..t.drum.clone()
                }),
            });
        }
    }
    (ops, moved, kept)
}

// 1.17 drums
/// A kit change that leaves notes without a sound: the track whose part
/// it is, how many notes, and the kit it had (its roles) for FIT TO KIT.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub track: u32,
    pub silent: usize,
    pub from: BTreeMap<u8, String>,
}

impl Notice {
    /// "4 notes have no sound in this kit: FIT TO KIT?"
    pub fn text(&self) -> String {
        format!(
            "{} note{} no sound in this kit: FIT TO KIT? (click FIT TO KIT in the status line)",
            self.silent,
            if self.silent == 1 { " has" } else { "s have" }
        )
    }
}

/// The notice for a plugin state change `op` (`SetSlotState`,
/// `SetPreset`): None when no drum track's kit changes, or when every
/// note it plays still sounds.
pub fn notice(p: &Project, op: &Op, dir: &Path) -> Option<Notice> {
    let slot = match op {
        Op::SetSlotState { id, .. } | Op::SetPreset { id, .. } => *id,
        _ => return None,
    };
    let id = part_track(p, slot)?;
    let t = p.track(id)?;
    if !t.clips.iter().any(|c| c.is_midi()) {
        return None;
    }
    let mut post = p.clone();
    crate::ops::apply(&mut post, op).ok()?;
    let before = kit_of(p, t, dir);
    let after = kit_of(&post, post.track(id)?, dir);
    if before == after {
        return None;
    }
    let mut silent = 0;
    for c in t.clips.iter().filter(|c| !c.mute) {
        if let ClipData::Midi { takes, .. } = &c.data {
            if let Some(take) = takes.get(c.take).or(takes.first()) {
                silent += take
                    .notes
                    .iter()
                    .filter(|n| before.slot(n.2).is_some() && after.slot(n.2).is_none())
                    .count();
            }
        }
    }
    if silent == 0 {
        return None;
    }
    let from = if t.drum.roles.is_empty() {
        before.roles()
    } else {
        t.drum.roles.clone()
    };
    Some(Notice {
        track: id,
        silent,
        from,
    })
}

/// FIT TO KIT for the whole part of track `id` (every MIDI clip), from
/// the kit `from` (roles) it was written for to the kit it plays now:
/// one undo step. None: no hit would move.
pub fn fit_track(p: &Project, id: u32, from: &BTreeMap<u8, String>, dir: &Path) -> Option<Fit> {
    let t = p.track(id)?;
    let from = super::KitKeys::of_roles(from).unwrap_or_else(|| written_kit(t));
    let to = kit_of(p, t, dir);
    let (ops, moved, kept) = refit(t, id, &from, &to, Vec::new());
    (moved > 0).then_some(Fit {
        op: Op::Batch { ops },
        moved,
        kept,
    })
}

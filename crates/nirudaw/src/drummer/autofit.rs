//! 1.16 drums2: FIT TO KIT by itself. When the kit a DRUMMER track plays
//! changes (a NIRUDRUMS pack, kit map or character, a NIRUDRUMS 2.0 kit,
//! or the piece of one of its KIT TO TRACKS piece tracks), every hit
//! moves to the same role on the new kit, in the same undo step as the
//! kit change. Nothing is touched when the roles the part uses keep their
//! keys. Roles the new kit lacks keep their notes, and the message names
//! them. FIT TO KIT in the DRUMMER menu stays for kits changed otherwise.
use super::{kit_of, retarget_report, written_kit, Slot};
use crate::model::{ClipData, DrumView, Project};
use crate::ops::{Op, TrackField};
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

/// FIT TO KIT for a plugin state change `op` (`SetSlotState`,
/// `SetPreset`): None when the op changes no kit a DRUMMER part is
/// written for, or when it changes nothing the part plays.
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
    let mut ops = vec![op.clone()];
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
                let (notes, miss) = retarget_report(&take.notes, &from, &after);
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
    if moved == 0 {
        // The used roles keep their keys: the kit change alone.
        return (!kept.is_empty()).then(|| Fit {
            op: op.clone(),
            moved,
            kept,
        });
    }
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
    Some(Fit {
        op: Op::Batch { ops },
        moved,
        kept,
    })
}

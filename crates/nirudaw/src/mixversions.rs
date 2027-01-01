//! 1.17 mix: named mix versions (A, B, C), the project's mix hints and
//! its SESSION STATUS steps marked done (`session`).
//!
//! A mix version keeps the mixer as it was when it was stored: every
//! channel's fader, pan, trim, mute, solo, phase and send levels, its
//! effects' settings and bypass, and the master's fader and effects.
//! The instruments and the clips are not in it (a version is a mix of
//! the same song). Each version has a name ("LOUDER VOCALS") and a short
//! note. RECALL puts a version back as one undo step; EXPORT can render
//! every version, one file each named after it (`nirudaw export DIR
//! --versions all`).
//!
//! Projects from before 1.17 have no `mixing` and load as before.
use crate::model::*;
use crate::ops::{MasterField, Op, TrackField};
use serde::{Deserialize, Serialize};

/// How many versions a project keeps (A, B, C).
pub const SLOTS: u8 = 3;

/// A slot's letter: 0 is A.
pub fn letter(slot: u8) -> char {
    (b'A' + slot.min(25)) as char
}

/// The slot of a letter or a number ("b", "2"): 0 is A.
pub fn parse_slot(s: &str) -> Option<u8> {
    let s = s.trim();
    if let Ok(n) = s.parse::<u8>() {
        return (1..=SLOTS).contains(&n).then(|| n - 1);
    }
    let mut ch = s.chars();
    let c = ch.next()?.to_ascii_uppercase();
    if ch.next().is_some() || !c.is_ascii_uppercase() {
        return None;
    }
    let k = c as u8 - b'A';
    (k < SLOTS).then_some(k)
}

/// One channel as a version keeps it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VerTrack {
    pub id: u32,
    pub volume_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solo: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phase: bool,
    /// Send levels (dB) in the track's send order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<f32>,
}

/// An effect as a version keeps it: (slot id, state, bypass).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VerSlot {
    pub id: u32,
    #[serde(default)]
    pub state: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bypass: bool,
}

/// A stored mix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MixVersion {
    /// 0 is A.
    pub slot: u8,
    /// "LOUDER VOCALS" (empty: "MIX A").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// A short note ("more vocal, less guitar").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default)]
    pub tracks: Vec<VerTrack>,
    /// Effects of the channels and of the master.
    #[serde(default)]
    pub slots: Vec<VerSlot>,
    #[serde(default)]
    pub master_db: f32,
}

impl MixVersion {
    /// The name shown ("LOUDER VOCALS", or "MIX B" without one).
    pub fn title(&self) -> String {
        let n = self.name.trim();
        if n.is_empty() {
            format!("MIX {}", letter(self.slot))
        } else {
            n.to_string()
        }
    }

    /// A file name for its export: "Song - B LOUDER VOCALS".
    pub fn file_stem(&self, project: &str) -> String {
        let n = self.name.trim();
        let tail = if n.is_empty() {
            format!("MIX {}", letter(self.slot))
        } else {
            format!("{} {n}", letter(self.slot))
        };
        let base = project.trim();
        if base.is_empty() {
            tail
        } else {
            format!("{base} - {tail}")
        }
    }
}

/// The project's mix things (1.17): versions and hints.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mixing {
    /// The stored versions, by slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<MixVersion>,
    /// The version recalled or stored last (it is lit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<u8>,
    /// The MIX LEVEL hint was dismissed for this project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hint_off: bool,
    /// SESSION STATUS steps marked done by hand (`session::Step::key`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<String>,
}

impl Mixing {
    pub fn version(&self, slot: u8) -> Option<&MixVersion> {
        self.versions.iter().find(|v| v.slot == slot)
    }

    pub fn is_empty(&self) -> bool {
        self.versions.is_empty() && self.current.is_none() && !self.hint_off && self.done.is_empty()
    }

    /// Versions in slot order.
    pub fn sorted(&self) -> Vec<&MixVersion> {
        let mut v: Vec<&MixVersion> = self.versions.iter().collect();
        v.sort_by_key(|v| v.slot);
        v
    }
}

/// The project's mixing (empty when it has none).
pub fn of(p: &Project) -> Mixing {
    p.mixing.as_deref().cloned().unwrap_or_default()
}

/// The Op that makes `m` the project's mixing.
pub fn set_op(m: Mixing) -> Op {
    Op::SetMixing {
        mixing: if m.is_empty() { None } else { Some(m) },
    }
}

/// The mixer of `p` as it is now, as version `slot` (the name and note
/// given). The plugin states must be current (the engine flushes them
/// first).
pub fn capture(p: &Project, slot: u8, name: &str, note: &str) -> MixVersion {
    let mut v = MixVersion {
        slot,
        name: name.trim().chars().take(40).collect(),
        note: note.trim().chars().take(120).collect(),
        master_db: p.master.volume_db,
        ..Default::default()
    };
    for t in &p.tracks {
        if t.kind == TrackKind::Vca {
            // A VCA fader's level moves its members: it is a channel too.
            v.tracks.push(VerTrack {
                id: t.id,
                volume_db: t.volume_db,
                mute: t.mute,
                solo: t.solo,
                ..Default::default()
            });
            continue;
        }
        v.tracks.push(VerTrack {
            id: t.id,
            volume_db: t.volume_db,
            pan: t.pan,
            gain_db: t.gain_db,
            mute: t.mute,
            solo: t.solo,
            phase: t.phase,
            sends: t.sends.iter().map(|s| s.level_db).collect(),
        });
        for s in &t.fx {
            v.slots.push(VerSlot {
                id: s.id,
                state: s.state.clone(),
                bypass: s.bypass,
            });
        }
    }
    for s in &p.master.fx {
        v.slots.push(VerSlot {
            id: s.id,
            state: s.state.clone(),
            bypass: s.bypass,
        });
    }
    v
}

/// The ops that put version `v` back on `p` (only what differs; tracks
/// and effects made or removed since are left as they are).
pub fn recall_ops(p: &Project, v: &MixVersion) -> Vec<Op> {
    let mut ops = Vec::new();
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    for vt in &v.tracks {
        let Some(t) = p.track(vt.id) else {
            continue;
        };
        let mut set = |field: TrackField| {
            ops.push(Op::SetTrack { id: t.id, field });
        };
        if !near(t.volume_db, vt.volume_db) {
            set(TrackField::Volume(vt.volume_db));
        }
        if t.kind != TrackKind::Vca {
            if !near(t.pan, vt.pan) {
                set(TrackField::Pan(vt.pan));
            }
            if !near(t.gain_db, vt.gain_db) {
                set(TrackField::Gain(vt.gain_db));
            }
            if t.phase != vt.phase {
                set(TrackField::Phase(vt.phase));
            }
        }
        if t.mute != vt.mute {
            set(TrackField::Mute(vt.mute));
        }
        if t.solo != vt.solo {
            set(TrackField::Solo(vt.solo));
        }
        for (i, (s, db)) in t.sends.iter().zip(&vt.sends).enumerate() {
            if !near(s.level_db, *db) {
                ops.push(Op::SetSend {
                    track: t.id,
                    index: i,
                    level_db: *db,
                    pre: s.pre,
                });
            }
        }
    }
    for vs in &v.slots {
        let Some(s) = p.slot(vs.id) else {
            continue;
        };
        if s.state != vs.state {
            ops.push(Op::SetSlotState {
                id: vs.id,
                state: vs.state.clone(),
            });
        }
        if s.bypass != vs.bypass {
            ops.push(Op::BypassSlot {
                id: vs.id,
                on: vs.bypass,
            });
        }
    }
    if !near(p.master.volume_db, v.master_db) {
        ops.push(Op::SetMaster {
            field: MasterField::Volume(v.master_db),
        });
    }
    ops
}

/// RECALL version `slot` as one undo step (it becomes the lit one).
pub fn recall_op(p: &Project, slot: u8) -> Result<Op, String> {
    let m = of(p);
    let v = m
        .version(slot)
        .ok_or_else(|| format!("MIX {} is empty: store a mix there first", letter(slot)))?;
    let mut ops = recall_ops(p, v);
    let mut m2 = m.clone();
    m2.current = Some(slot);
    ops.push(set_op(m2));
    Ok(Op::Batch { ops })
}

/// STORE: the mix as version `slot` (kept name and note unless given).
pub fn store_op(p: &Project, slot: u8, name: Option<&str>, note: Option<&str>) -> Op {
    let mut m = of(p);
    let old = m.version(slot).cloned();
    let name = name
        .map(str::to_string)
        .or_else(|| old.as_ref().map(|o| o.name.clone()))
        .unwrap_or_default();
    let note = note
        .map(str::to_string)
        .or_else(|| old.as_ref().map(|o| o.note.clone()))
        .unwrap_or_default();
    let v = capture(p, slot, &name, &note);
    m.versions.retain(|x| x.slot != slot);
    m.versions.push(v);
    m.versions.sort_by_key(|v| v.slot);
    m.current = Some(slot);
    set_op(m)
}

/// A version's name and note changed (the mix in it stays).
pub fn rename_op(p: &Project, slot: u8, name: Option<&str>, note: Option<&str>) -> Option<Op> {
    let mut m = of(p);
    let v = m.versions.iter_mut().find(|v| v.slot == slot)?;
    if let Some(n) = name {
        v.name = n.trim().chars().take(40).collect();
    }
    if let Some(n) = note {
        v.note = n.trim().chars().take(120).collect();
    }
    Some(set_op(m))
}

/// CLEAR: version `slot` forgotten.
pub fn clear_op(p: &Project, slot: u8) -> Option<Op> {
    let mut m = of(p);
    let n = m.versions.len();
    m.versions.retain(|v| v.slot != slot);
    if m.versions.len() == n {
        return None;
    }
    if m.current == Some(slot) {
        m.current = None;
    }
    Some(set_op(m))
}

/// The project with version `v` put back (for EXPORT of every version).
pub fn with_version(p: &Project, v: &MixVersion) -> Result<Project, String> {
    let mut q = p.clone();
    for op in recall_ops(p, v) {
        crate::ops::apply(&mut q, &op)?;
    }
    Ok(q)
}

/// The versions `arg` names ("all", "a,c", "1,2"), in slot order.
pub fn pick(p: &Project, arg: &str) -> Result<Vec<u8>, String> {
    let m = of(p);
    let have: Vec<u8> = m.sorted().iter().map(|v| v.slot).collect();
    if have.is_empty() {
        return Err(
            "the project has no mix versions (store one with A, B or C on the master)".into(),
        );
    }
    if arg.trim().eq_ignore_ascii_case("all") {
        return Ok(have);
    }
    let mut out = Vec::new();
    for w in arg.split(',').filter(|w| !w.trim().is_empty()) {
        let s = parse_slot(w).ok_or_else(|| format!("--versions: {w}? (all, or A,B,C)"))?;
        if !have.contains(&s) {
            return Err(format!("--versions: MIX {} is empty", letter(s)));
        }
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out.sort();
    if out.is_empty() {
        return Err("--versions: none chosen".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn project() -> Project {
        let mut p = Project::new("Song");
        for name in ["VOX", "GTR"] {
            crate::ops::apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: name.into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
        }
        p
    }

    #[test]
    fn a_stored_version_comes_back_as_one_step_and_names_its_file() {
        let mut p = project();
        let vox = p.tracks[0].id;
        let op = store_op(&p, 1, Some("louder vocals"), Some("vox +3"));
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(of(&p).current, Some(1));
        // The mix moves on.
        Arc::make_mut(&mut p.tracks[0]).volume_db = -9.0;
        Arc::make_mut(&mut p.tracks[1]).pan = 0.5;
        p.master.volume_db = -2.0;
        let op = recall_op(&p, 1).unwrap();
        assert!(matches!(op, Op::Batch { .. }));
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(p.track(vox).unwrap().volume_db, 0.0);
        assert_eq!(p.tracks[1].pan, 0.0);
        assert_eq!(p.master.volume_db, 0.0);
        let v = of(&p).version(1).cloned().unwrap();
        assert_eq!(v.title(), "louder vocals");
        assert_eq!(v.file_stem("Song"), "Song - B louder vocals");
        assert!(recall_op(&p, 0).is_err(), "MIX A is empty");
        // A rename keeps the mix, a clear forgets it.
        let op = rename_op(&p, 1, Some("LOUD"), None).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(of(&p).version(1).unwrap().note, "vox +3");
        assert_eq!(of(&p).version(1).unwrap().tracks, v.tracks);
        let op = clear_op(&p, 1).unwrap();
        crate::ops::apply(&mut p, &op).unwrap();
        assert!(p.mixing.is_none(), "nothing left: the field goes");
    }

    #[test]
    fn export_of_every_version_gets_each_mix_and_old_projects_load() {
        let mut p = project();
        let op = store_op(&p, 0, Some("QUIET"), None);
        crate::ops::apply(&mut p, &op).unwrap();
        Arc::make_mut(&mut p.tracks[0]).volume_db = 4.0;
        let op = store_op(&p, 2, None, None);
        crate::ops::apply(&mut p, &op).unwrap();
        assert_eq!(pick(&p, "all").unwrap(), vec![0, 2]);
        assert_eq!(pick(&p, "c,a").unwrap(), vec![0, 2]);
        assert!(pick(&p, "b").is_err());
        let a = with_version(&p, of(&p).version(0).unwrap()).unwrap();
        assert_eq!(a.tracks[0].volume_db, 0.0);
        assert_eq!(of(&p).version(2).unwrap().title(), "MIX C");
        // A project written before 1.17 has no "mixing".
        let mut j = serde_json::to_value(Project::new("old")).unwrap();
        j.as_object_mut().unwrap().remove("mixing");
        let old: Project = serde_json::from_value(j).unwrap();
        assert!(old.mixing.is_none());
        let text = serde_json::to_string(&old).unwrap();
        assert!(!text.contains("mixing"), "nothing written for none");
    }

    #[test]
    fn slots_read_as_letters_or_numbers() {
        assert_eq!(parse_slot("a"), Some(0));
        assert_eq!(parse_slot("C"), Some(2));
        assert_eq!(parse_slot("2"), Some(1));
        assert_eq!(parse_slot("d"), None);
        assert_eq!(parse_slot("4"), None);
        assert_eq!(letter(1), 'B');
    }
}

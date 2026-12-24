//! Cue (headphone) mixes (1.6.1 outs): up to `MAX_CUES` mixes of the
//! tracks' signal before their faders, each to a pair of device outputs,
//! so a player hears more of what they need without touching the main
//! mix. Cue mixes never reach an export, a render or a freeze.
//!
//! A cue lists a level and a pan per track; a track it does not list is
//! silent in it. COPY MAIN MIX fills a cue from the faders and pans as
//! they stand (tracks that go to a bus are heard through the bus), MORE
//! ME raises the armed tracks.
use crate::model::{Project, TrackKind};
use serde::{Deserialize, Serialize};

/// Cue mixes a project has at most (CUE 1 uses the device's cue pair,
/// CUE 2 to 4 the aux pairs `cue2` to `cue4`).
pub const MAX_CUES: usize = 4;

/// The level that means "not in this cue" (and the floor of a cue fader).
pub const CUE_OFF_DB: f32 = -144.0;

/// One cue mix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    /// It plays (off: CUE 1's outputs carry the main mix as before, CUE
    /// 2 to 4 are silent).
    #[serde(default)]
    pub on: bool,
    /// The cue's own level, dB (the whole headphone mix up or down).
    #[serde(default)]
    pub db: f32,
    /// The click (and voice cues) go into this cue.
    #[serde(default = "yes")]
    pub click: bool,
    /// The tracks in it.
    #[serde(default)]
    pub levels: Vec<CueLevel>,
}

fn yes() -> bool {
    true
}

impl Default for Cue {
    fn default() -> Self {
        Cue {
            on: false,
            db: 0.0,
            click: true,
            levels: Vec::new(),
        }
    }
}

/// A track's level and pan in a cue.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CueLevel {
    pub track: u32,
    pub db: f32,
    #[serde(default)]
    pub pan: f32,
}

impl Cue {
    /// Track `id`'s level and pan here (None: not in this cue).
    pub fn level(&self, id: u32) -> Option<(f32, f32)> {
        self.levels
            .iter()
            .find(|l| l.track == id)
            .filter(|l| l.db > CUE_OFF_DB)
            .map(|l| (l.db, l.pan))
    }

    fn entry(&mut self, id: u32, dflt: (f32, f32)) -> &mut CueLevel {
        if let Some(i) = self.levels.iter().position(|l| l.track == id) {
            return &mut self.levels[i];
        }
        self.levels.push(CueLevel {
            track: id,
            db: dflt.0,
            pan: dflt.1,
        });
        self.levels.last_mut().expect("just pushed")
    }
}

/// What a `SetCueMix` op changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueField {
    On(bool),
    /// The cue's own level, dB.
    Level(f32),
    Click(bool),
    /// A track's level, dB (`CUE_OFF_DB` or less: out of the cue).
    Track {
        id: u32,
        db: f32,
    },
    /// A track's pan (-1..1).
    Pan {
        id: u32,
        pan: f32,
    },
    /// The faders and pans as they stand (and the cue on).
    CopyMain,
    /// The armed tracks `db` louder (they come in at their fader level
    /// when they are not in the cue yet).
    MoreMe(f32),
    /// Every track out, the level back to 0 dB (the cue stays on or off).
    Clear,
}

impl CueField {
    pub fn describe(&self, cue: u8) -> String {
        let n = cue + 1;
        match self {
            CueField::On(true) => format!("Cue {n} on"),
            CueField::On(false) => format!("Cue {n} off"),
            CueField::Level(_) => format!("Cue {n} level"),
            CueField::Click(_) => format!("Cue {n} click"),
            CueField::Track { .. } => format!("Cue {n} fader"),
            CueField::Pan { .. } => format!("Cue {n} pan"),
            CueField::CopyMain => format!("Cue {n} from the main mix"),
            CueField::MoreMe(_) => format!("Cue {n} more me"),
            CueField::Clear => format!("Cue {n} cleared"),
        }
    }

    /// The merge key of a fader or pan drag.
    pub fn merge_key(&self, cue: u8) -> Option<String> {
        match self {
            CueField::Level(_) => Some(format!("cue:{cue}:level")),
            CueField::Track { id, .. } => Some(format!("cue:{cue}:{id}:db")),
            CueField::Pan { id, .. } => Some(format!("cue:{cue}:{id}:pan")),
            _ => None,
        }
    }
}

/// Apply a cue change to `p` (cue 0..MAX_CUES).
pub fn apply(p: &mut Project, cue: u8, field: &CueField) -> Result<(), String> {
    let k = cue as usize;
    if k >= MAX_CUES {
        return Err(format!("There are cue mixes 1 to {MAX_CUES} only"));
    }
    while p.cues.len() <= k {
        p.cues.push(Cue::default());
    }
    let fader = |p: &Project, id: u32| {
        p.track(id)
            .map(|t| (t.volume_db, t.pan))
            .unwrap_or((0.0, 0.0))
    };
    match field {
        CueField::On(v) => p.cues[k].on = *v,
        CueField::Level(db) => p.cues[k].db = db.clamp(CUE_OFF_DB, 12.0),
        CueField::Click(v) => p.cues[k].click = *v,
        CueField::Track { id, db } => {
            if p.track(*id).is_none() {
                return Err("No such track".into());
            }
            if is_vca(p, *id) {
                return Err(VCA_NOT_IN_CUE.into());
            }
            let d = fader(p, *id);
            let e = p.cues[k].entry(*id, d);
            e.db = db.clamp(CUE_OFF_DB, 12.0);
        }
        CueField::Pan { id, pan } => {
            if p.track(*id).is_none() {
                return Err("No such track".into());
            }
            if is_vca(p, *id) {
                return Err(VCA_NOT_IN_CUE.into());
            }
            let d = fader(p, *id);
            let e = p.cues[k].entry(*id, d);
            e.pan = pan.clamp(-1.0, 1.0);
        }
        CueField::CopyMain => {
            let levels = p
                .tracks
                .iter()
                .filter(|t| t.output.is_none() && t.kind != TrackKind::Vca)
                .map(|t| {
                    // What the main mix plays: the fader plus its VCA
                    // faders (1.6.1), silent when it or a VCA is muted.
                    let vcas =
                        t.x.vcas
                            .iter()
                            .filter_map(|v| p.track(*v))
                            .filter(|v| v.kind == TrackKind::Vca);
                    let vmute = vcas.clone().any(|v| v.mute);
                    let vdb: f32 = vcas.map(|v| v.volume_db).sum();
                    CueLevel {
                        track: t.id,
                        db: if t.mute || vmute {
                            CUE_OFF_DB
                        } else {
                            (t.volume_db + vdb).clamp(CUE_OFF_DB, 12.0)
                        },
                        pan: t.pan,
                    }
                })
                .collect();
            let c = &mut p.cues[k];
            c.levels = levels;
            c.on = true;
        }
        CueField::MoreMe(db) => {
            let armed: Vec<(u32, (f32, f32))> = p
                .tracks
                .iter()
                .filter(|t| t.arm && t.kind != TrackKind::Bus)
                .map(|t| (t.id, (t.volume_db, t.pan)))
                .collect();
            if armed.is_empty() {
                return Err("Arm the track to raise in the cue".into());
            }
            for (id, d) in armed {
                let e = p.cues[k].entry(id, d);
                let from = if e.db <= CUE_OFF_DB { d.0 } else { e.db };
                e.db = (from + db).clamp(CUE_OFF_DB, 12.0);
            }
        }
        CueField::Clear => {
            let c = &mut p.cues[k];
            c.levels.clear();
            c.db = 0.0;
        }
    }
    // Nothing left to say: no cues at all (older files stay as they were).
    while p.cues.last().is_some_and(|c| *c == Cue::default()) {
        p.cues.pop();
    }
    Ok(())
}

/// A VCA fader has no sound of its own, so no level in a cue mix.
const VCA_NOT_IN_CUE: &str = "A VCA fader moves the main mix only: set its tracks in the cue mix";

fn is_vca(p: &Project, id: u32) -> bool {
    p.track(id).is_some_and(|t| t.kind == TrackKind::Vca)
}

/// Drop the levels of tracks that are gone (after a delete).
pub fn tidy(p: &mut Project) {
    if p.cues.is_empty() {
        return;
    }
    let ids: Vec<u32> = p.tracks.iter().map(|t| t.id).collect();
    for c in p.cues.iter_mut() {
        c.levels.retain(|l| ids.contains(&l.track));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Track;
    use std::sync::Arc;

    fn project() -> Project {
        let mut p = Project::new("cues");
        for (id, kind) in [
            (1, TrackKind::Audio),
            (2, TrackKind::Audio),
            (3, TrackKind::Bus),
        ] {
            let mut t = Track::new(id, &format!("T{id}"), kind);
            t.volume_db = -(id as f32);
            t.pan = 0.1 * id as f32;
            p.tracks.push(Arc::new(t));
        }
        // Track 2 goes to the bus: heard through it.
        Arc::make_mut(&mut p.tracks[1]).output = Some(3);
        p.next_id = 3;
        p
    }

    #[test]
    fn copy_main_takes_the_faders_and_the_busses() {
        let mut p = project();
        apply(&mut p, 1, &CueField::CopyMain).unwrap();
        assert_eq!(p.cues.len(), 2);
        let c = &p.cues[1];
        assert!(c.on);
        assert_eq!(c.level(1), Some((-1.0, 0.1)));
        assert_eq!(c.level(2), None);
        assert_eq!(c.level(3), Some((-3.0, 0.3)));
        assert!(!p.cues[0].on);
    }

    #[test]
    fn more_me_raises_the_armed_tracks_from_their_fader() {
        let mut p = project();
        assert!(apply(&mut p, 0, &CueField::MoreMe(3.0)).is_err());
        Arc::make_mut(&mut p.tracks[0]).arm = true;
        apply(&mut p, 0, &CueField::MoreMe(3.0)).unwrap();
        assert_eq!(p.cues[0].level(1), Some((2.0, 0.1)));
        apply(&mut p, 0, &CueField::MoreMe(3.0)).unwrap();
        assert_eq!(p.cues[0].level(1), Some((5.0, 0.1)));
    }

    #[test]
    fn levels_clamp_and_a_plain_cue_list_empties() {
        let mut p = project();
        apply(&mut p, 0, &CueField::Track { id: 1, db: 40.0 }).unwrap();
        assert_eq!(p.cues[0].level(1), Some((12.0, 0.1)));
        apply(&mut p, 0, &CueField::Pan { id: 1, pan: -3.0 }).unwrap();
        assert_eq!(p.cues[0].level(1), Some((12.0, -1.0)));
        assert!(apply(&mut p, 0, &CueField::Track { id: 9, db: 0.0 }).is_err());
        assert!(apply(&mut p, 4, &CueField::On(true)).is_err());
        apply(&mut p, 0, &CueField::Clear).unwrap();
        assert!(p.cues.is_empty());
    }

    #[test]
    fn deleted_tracks_leave_the_cues() {
        let mut p = project();
        apply(&mut p, 0, &CueField::CopyMain).unwrap();
        p.tracks.remove(0);
        tidy(&mut p);
        assert_eq!(p.cues[0].level(1), None);
        assert_eq!(p.cues[0].levels.len(), 1);
    }
}

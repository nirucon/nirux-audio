//! Track templates: a track's instrument (with its sound), its effects,
//! colour, height, volume and pan, kept as `NAME.json` in
//! `config_dir()/templates/` (`$NIRUDAW_CONFIG/templates` in tests), plus a
//! few that ship with NIRUDAW. A new track from a template is one undo
//! step (an `Op::Batch`).
use crate::ipc::TemplateInfo;
use crate::model::*;
use crate::ops::{apply, Op, TrackField};
use crate::project::preset_state;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A plugin in a template.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TSlot {
    pub plugin: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub bypass: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackTemplate {
    /// The template's name (also its file name).
    pub name: String,
    /// The name new tracks get.
    pub track_name: String,
    pub kind: TrackKind,
    #[serde(default)]
    pub color: u8,
    #[serde(default = "default_height")]
    pub height: u16,
    #[serde(default)]
    pub volume_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub instrument: Option<TSlot>,
    #[serde(default)]
    pub fx: Vec<TSlot>,
    /// Audio tracks: the device inputs.
    #[serde(default)]
    pub input: Vec<u16>,
}

fn default_height() -> u16 {
    64
}

fn slot(s: &Slot) -> TSlot {
    TSlot {
        plugin: s.plugin.clone(),
        state: s.state.clone(),
        bypass: s.bypass,
    }
}

impl TrackTemplate {
    /// A template of track `t`.
    pub fn of(t: &Track, name: &str) -> TrackTemplate {
        TrackTemplate {
            name: name.trim().to_string(),
            track_name: t.name.clone(),
            kind: t.kind,
            color: t.color,
            height: t.height,
            volume_db: t.volume_db,
            pan: t.pan,
            instrument: t.instrument.as_ref().map(slot),
            fx: t.fx.iter().map(slot).collect(),
            input: if t.kind == TrackKind::Audio {
                t.input.audio.clone()
            } else {
                Vec::new()
            },
        }
    }

    /// What it holds, for the list ("NIRUSAMPLE + NIRUSTRIP").
    pub fn desc(&self) -> String {
        let name = |p: &str| {
            crate::plugins::find(p)
                .map(|e| e.name.to_string())
                .unwrap_or_else(|| p.to_uppercase())
        };
        let mut parts: Vec<String> = Vec::new();
        match self.kind {
            TrackKind::Audio => parts.push("audio track".into()),
            TrackKind::Bus => parts.push("bus".into()),
            TrackKind::Vca => parts.push("VCA fader".into()),
            TrackKind::Instrument => {}
        }
        if let Some(i) = &self.instrument {
            let preset = crate::ui::presets::state_preset(&i.state).0;
            parts.push(format!("{} ({preset})", name(&i.plugin)));
        }
        for f in &self.fx {
            parts.push(name(&f.plugin));
        }
        parts.join(" + ")
    }

    /// The Ops that add this as a new track to `p` (named `track_name`
    /// when not empty): one Batch, or None when a plugin is unknown.
    pub fn ops(&self, p: &Project, track_name: &str) -> Option<Op> {
        if let Some(i) = &self.instrument {
            crate::plugins::find(&i.plugin)?;
        }
        for f in &self.fx {
            crate::plugins::find(&f.plugin)?;
        }
        let name = if track_name.trim().is_empty() {
            self.track_name.clone()
        } else {
            track_name.trim().to_uppercase()
        };
        // The ids the engine will hand out: apply to a copy as we go.
        let mut q = p.clone();
        let mut ops = Vec::new();
        let mut push = |q: &mut Project, o: Op| -> Option<()> {
            apply(q, &o).ok()?;
            ops.push(o);
            Some(())
        };
        let add = Op::AddTrack {
            kind: self.kind,
            name: name.clone(),
            plugin: self.instrument.as_ref().map(|i| i.plugin.clone()),
            index: None,
        };
        let before: Vec<u32> = q.tracks.iter().map(|t| t.id).collect();
        push(&mut q, add)?;
        let id = q
            .tracks
            .iter()
            .map(|t| t.id)
            .find(|i| !before.contains(i))?;
        if let Some(i) = &self.instrument {
            let sid = q.track(id)?.instrument.as_ref()?.id;
            if !i.state.is_empty() {
                push(
                    &mut q,
                    Op::SetSlotState {
                        id: sid,
                        state: i.state.clone(),
                    },
                )?;
            }
            if i.bypass {
                push(&mut q, Op::BypassSlot { id: sid, on: true })?;
            }
        }
        for f in &self.fx {
            push(
                &mut q,
                Op::AddSlot {
                    track: id,
                    plugin: f.plugin.clone(),
                    instrument: false,
                    index: None,
                    state: f.state.clone(),
                },
            )?;
            if f.bypass {
                let sid = q.track(id)?.fx.last()?.id;
                push(&mut q, Op::BypassSlot { id: sid, on: true })?;
            }
        }
        let mut fields = vec![
            TrackField::Color(self.color),
            TrackField::Height(self.height),
        ];
        if self.volume_db != 0.0 {
            fields.push(TrackField::Volume(self.volume_db));
        }
        if self.pan != 0.0 {
            fields.push(TrackField::Pan(self.pan));
        }
        if self.kind == TrackKind::Audio && !self.input.is_empty() {
            fields.push(TrackField::Input(Input {
                audio: self.input.clone(),
            }));
        }
        for field in fields {
            push(&mut q, Op::SetTrack { id, field })?;
        }
        Some(Op::Batch { ops })
    }
}

/// `config_dir()/templates`.
pub fn dir() -> PathBuf {
    crate::devices::config_dir().join("templates")
}

/// A file name for a template name.
fn file_of(name: &str) -> PathBuf {
    dir().join(format!("{}.json", crate::project::folder_name(name)))
}

/// The templates shipped with NIRUDAW.
pub fn builtin() -> Vec<TrackTemplate> {
    let inst = |name: &str, track: &str, plugin: &str, state: String, color: u8| TrackTemplate {
        name: name.into(),
        track_name: track.into(),
        kind: TrackKind::Instrument,
        color,
        height: 64,
        volume_db: 0.0,
        pan: 0.0,
        instrument: Some(TSlot {
            plugin: plugin.into(),
            state,
            bypass: false,
        }),
        fx: Vec::new(),
        input: Vec::new(),
    };
    let mut kick = inst(
        "Kick (NIRUSAMPLE)",
        "KICK",
        "nirusample",
        drum_sample_state(),
        1,
    );
    kick.height = 48;
    let mut snare = kick.clone();
    snare.name = "Snare (NIRUSAMPLE)".into();
    snare.track_name = "SNARE".into();
    snare.color = 2;
    let mut hat = kick.clone();
    hat.name = "Hat (NIRUSAMPLE)".into();
    hat.track_name = "HAT".into();
    hat.color = 3;
    let mut drone = inst(
        "Drone bass",
        "DRONE BASS",
        "nirudrone",
        preset_state::<nirudrone::NiruDrone>("Sunless Deep", false),
        5,
    );
    drone.volume_db = -4.0;
    let pad = inst(
        "Dark pad",
        "PAD",
        "nirusynth",
        preset_state::<nirusynth::NiruSynth>("Mourning Veil", false),
        6,
    );
    let vocal = TrackTemplate {
        name: "Vocal (NIRUSTRIP + NIRUVERB)".into(),
        track_name: "VOCAL".into(),
        kind: TrackKind::Audio,
        color: 4,
        height: 64,
        volume_db: 0.0,
        pan: 0.0,
        instrument: None,
        fx: vec![
            TSlot {
                plugin: "nirustrip".into(),
                state: String::new(),
                bypass: false,
            },
            TSlot {
                plugin: "niruverb".into(),
                state: String::new(),
                bypass: false,
            },
        ],
        input: vec![0],
    };
    vec![kick, snare, hat, drone, pad, vocal]
}

/// NIRUSAMPLE with preset Init played as a drum (trigger Drum: every key
/// plays the whole sample at its own pitch), ready for one sample per
/// track as in REAPER.
pub fn drum_sample_state() -> String {
    use niruaudio::plugin::{load_state, new_shared, save_state};
    type S = nirusample::NiruSample;
    let text = preset_state::<S>("Init", false);
    let shared = new_shared::<S>();
    load_state::<S>(&shared, &text);
    if let Some(i) = niruaudio::param::find(nirusample::PARAMS.as_slice(), "trigger") {
        shared.set_normalized(i, 1.0);
    }
    save_state::<S>(&shared)
}

/// The user's templates (sorted by name).
pub fn user() -> Vec<TrackTemplate> {
    let Ok(rd) = std::fs::read_dir(dir()) else {
        return Vec::new();
    };
    let mut v: Vec<TrackTemplate> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect();
    v.sort_by_key(|a| a.name.to_lowercase());
    v
}

/// Every template: the user's first, then the built-in ones (a user
/// template of the same name hides the built-in one).
pub fn all() -> Vec<(TrackTemplate, bool)> {
    let user = user();
    let mut v: Vec<(TrackTemplate, bool)> = user.iter().cloned().map(|t| (t, false)).collect();
    for b in builtin() {
        if !user.iter().any(|u| u.name.eq_ignore_ascii_case(&b.name)) {
            v.push((b, true));
        }
    }
    v
}

pub fn list() -> Vec<TemplateInfo> {
    all()
        .into_iter()
        .map(|(t, builtin)| TemplateInfo {
            desc: t.desc(),
            name: t.name,
            builtin,
        })
        .collect()
}

pub fn find(name: &str) -> Option<TrackTemplate> {
    all()
        .into_iter()
        .map(|x| x.0)
        .find(|t| t.name.eq_ignore_ascii_case(name.trim()))
}

/// Keep `t` (written atomically; a template of the same name is replaced).
pub fn save(t: &TrackTemplate) -> Result<PathBuf, String> {
    if t.name.trim().is_empty() {
        return Err("a template needs a name".into());
    }
    let text = serde_json::to_vec_pretty(t).map_err(|e| e.to_string())?;
    let f = file_of(&t.name);
    crate::devices::write_atomic(&f, &text)?;
    Ok(f)
}

/// Delete the user's template `name` (built-in ones stay).
pub fn delete(name: &str) -> Result<(), String> {
    let t = user()
        .into_iter()
        .find(|t| t.name.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| format!("no template {name} of yours"))?;
    std::fs::remove_file(file_of(&t.name)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn builtin_templates_add_one_undoable_track_each() {
        let mut p = Project::new("t");
        let mut h = crate::ops::History::default();
        for t in builtin() {
            let n = p.tracks.len();
            let op = t.ops(&p, "").expect("known plugins");
            h.apply(&mut p, &op).unwrap();
            assert_eq!(p.tracks.len(), n + 1, "{}", t.name);
            let tr = p.tracks.iter().find(|x| x.name == t.track_name).unwrap();
            assert_eq!(tr.color, t.color);
            assert_eq!(tr.fx.len(), t.fx.len());
            if let Some(i) = &t.instrument {
                assert_eq!(tr.instrument.as_ref().unwrap().plugin, i.plugin);
            }
        }
        // The kick plays as a drum, from Init; the presets were found.
        let k = builtin().remove(0);
        let st = &k.instrument.as_ref().unwrap().state;
        assert!(st.contains("trigger = \"Drum\""), "{st}");
        assert!(st.contains("preset = \"Init\""), "{st}");
        let d = &builtin()[3];
        assert!(d.desc().contains("Sunless Deep"), "{}", d.desc());
        let pad = &builtin()[4];
        assert!(pad.desc().contains("Mourning Veil"), "{}", pad.desc());
        // One undo takes a whole template back.
        let n = p.tracks.len();
        h.undo(&mut p).unwrap();
        assert_eq!(p.tracks.len(), n - 1);
    }

    #[test]
    fn a_track_saved_as_a_template_comes_back_the_same() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("nirudaw-tpl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::env::set_var("NIRUDAW_CONFIG", &d);
        let mut p = Project::new("t");
        let k = &builtin()[0];
        let op = k.ops(&p, "").unwrap();
        apply(&mut p, &op).unwrap();
        let fx = Op::AddSlot {
            track: p.tracks[0].id,
            plugin: "nirustrip".into(),
            instrument: false,
            index: None,
            state: String::new(),
        };
        apply(&mut p, &fx).unwrap();
        let t = TrackTemplate::of(&p.tracks[0], "My kick");
        save(&t).unwrap();
        let back = find("my kick").unwrap();
        assert_eq!(back, t);
        assert!(list().iter().any(|i| i.name == "My kick" && !i.builtin));
        let mut q = Project::new("u");
        let op = back.ops(&q, "boom").unwrap();
        apply(&mut q, &op).unwrap();
        let tr = &q.tracks[0];
        assert_eq!(tr.name, "BOOM");
        assert_eq!(tr.fx.len(), 1);
        assert_eq!(
            tr.instrument.as_ref().unwrap().state,
            p.tracks[0].instrument.as_ref().unwrap().state
        );
        delete("My kick").unwrap();
        assert!(find("my kick").is_none());
        assert!(delete("Kick (NIRUSAMPLE)").is_err(), "built-in stays");
        std::env::remove_var("NIRUDAW_CONFIG");
        let _ = std::fs::remove_dir_all(d);
    }
}

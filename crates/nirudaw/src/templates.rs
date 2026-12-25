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
    // 1.6.2 folders
    /// A folder (a bus) with these tracks in it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub folder: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TrackTemplate>,
}

fn is_false(v: &bool) -> bool {
    !*v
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
            folder: false,
            children: Vec::new(),
        }
    }

    // 1.6.2 folders
    /// A template of track `t` of `p`: a folder with its tracks.
    pub fn of_in(p: &Project, t: &Track, name: &str) -> TrackTemplate {
        let mut out = TrackTemplate::of(t, name);
        if t.x.folder {
            out.folder = true;
            out.children = p
                .children(t.id)
                .into_iter()
                .filter_map(|c| p.track(c))
                .map(|c| TrackTemplate::of_in(p, c, &c.name))
                .collect();
        }
        out
    }

    /// What it holds, for the list ("NIRUSAMPLE + NIRUSTRIP").
    pub fn desc(&self) -> String {
        if self.folder {
            let names: Vec<String> = self.children.iter().map(|c| c.track_name.clone()).collect();
            return format!("folder: {}", names.join(", "));
        }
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
        if self.folder {
            return self.folder_ops(p, &name);
        }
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

impl TrackTemplate {
    // 1.6.2 folders
    /// A folder template: its tracks, then the folder around them with
    /// its effects and levels (one Batch).
    fn folder_ops(&self, p: &Project, name: &str) -> Option<Op> {
        let mut q = p.clone();
        let mut ops = Vec::new();
        let mut ids = Vec::new();
        for c in &self.children {
            let before: Vec<u32> = q.tracks.iter().map(|t| t.id).collect();
            let op = c.ops(&q, "")?;
            apply(&mut q, &op).ok()?;
            ops.push(op);
            ids.extend(
                q.tracks
                    .iter()
                    .filter(|t| !before.contains(&t.id) && t.x.parent.is_none())
                    .map(|t| t.id),
            );
        }
        let before: Vec<u32> = q.tracks.iter().map(|t| t.id).collect();
        let nf = Op::NewFolder {
            ids,
            name: name.to_string(),
            index: None,
        };
        apply(&mut q, &nf).ok()?;
        ops.push(nf);
        let id = q
            .tracks
            .iter()
            .map(|t| t.id)
            .find(|i| !before.contains(i))?;
        for f in &self.fx {
            crate::plugins::find(&f.plugin)?;
            let o = Op::AddSlot {
                track: id,
                plugin: f.plugin.clone(),
                instrument: false,
                index: None,
                state: f.state.clone(),
            };
            apply(&mut q, &o).ok()?;
            ops.push(o);
        }
        let mut fields = vec![TrackField::Color(self.color)];
        if self.volume_db != 0.0 {
            fields.push(TrackField::Volume(self.volume_db));
        }
        if self.pan != 0.0 {
            fields.push(TrackField::Pan(self.pan));
        }
        for field in fields {
            let o = Op::SetTrack { id, field };
            apply(&mut q, &o).ok()?;
            ops.push(o);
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
        folder: false,
        children: Vec::new(),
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
        folder: false,
        children: Vec::new(),
    };
    let mut v = vec![kick, snare, hat, drone, pad, vocal];
    v.extend(folder_builtins());
    v
}

// 1.6.2 folders
/// The folder templates: DRUMS, GUITARS and VOCALS, audio tracks on the
/// device inputs in a common order.
fn folder_builtins() -> Vec<TrackTemplate> {
    let audio = |track: &str, input: Vec<u16>, color: u8| TrackTemplate {
        name: track.into(),
        track_name: track.into(),
        kind: TrackKind::Audio,
        color,
        height: 64,
        volume_db: 0.0,
        pan: 0.0,
        instrument: None,
        fx: Vec::new(),
        input,
        folder: false,
        children: Vec::new(),
    };
    let tslot = |plugin: &str| TSlot {
        plugin: plugin.into(),
        state: String::new(),
        bypass: false,
    };
    let folder = |name: &str, track: &str, color: u8, children: Vec<TrackTemplate>| TrackTemplate {
        name: name.into(),
        track_name: track.into(),
        kind: TrackKind::Bus,
        color,
        height: 64,
        volume_db: 0.0,
        pan: 0.0,
        instrument: None,
        fx: Vec::new(),
        input: Vec::new(),
        folder: true,
        children,
    };
    let mut drums = folder(
        "Drums folder",
        "DRUMS",
        1,
        vec![
            audio("KICK", vec![0], 1),
            audio("SNARE", vec![1], 1),
            audio("TOMS", vec![2], 1),
            audio("OH", vec![3, 4], 1),
            audio("ROOM", vec![5], 1),
        ],
    );
    drums.fx = vec![tslot("nirucomp")];
    let mut gl = audio("GTR L", vec![0], 3);
    gl.pan = -0.8;
    let mut gr = audio("GTR R", vec![0], 3);
    gr.pan = 0.8;
    let guitars = folder(
        "Guitars folder",
        "GUITARS",
        3,
        vec![gl, gr, audio("DI", vec![1], 3)],
    );
    let mut lead = audio("LEAD", vec![0], 4);
    lead.fx = vec![tslot("nirustrip")];
    let mut double = audio("DOUBLE", vec![0], 4);
    double.volume_db = -4.0;
    let mut harmony = audio("HARMONY", vec![0], 4);
    harmony.volume_db = -6.0;
    let vocals = folder("Vocals folder", "VOCALS", 4, vec![lead, double, harmony]);
    vec![drums, guitars, vocals]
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
            assert_eq!(p.tracks.len(), n + 1 + t.children.len(), "{}", t.name);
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
        let last = builtin().pop().unwrap();
        assert_eq!(p.tracks.len(), n - 1 - last.children.len());
    }

    // 1.6.2 folders
    #[test]
    fn a_folder_template_makes_a_routed_folder_in_one_undo_step() {
        let mut p = Project::new("t");
        let mut h = crate::ops::History::default();
        let d = builtin()
            .into_iter()
            .find(|t| t.track_name == "DRUMS")
            .unwrap();
        assert_eq!(d.desc(), "folder: KICK, SNARE, TOMS, OH, ROOM");
        let op = d.ops(&p, "").unwrap();
        h.apply(&mut p, &op).unwrap();
        let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["DRUMS", "KICK", "SNARE", "TOMS", "OH", "ROOM"]);
        let f = p.tracks[0].id;
        assert!(p.tracks[0].x.folder);
        assert_eq!(p.tracks[0].fx[0].plugin, "nirucomp");
        for t in &p.tracks[1..] {
            assert_eq!(t.output, Some(f));
            assert_eq!(t.x.parent, Some(f));
        }
        assert_eq!(p.tracks[4].input.audio, vec![3, 4]);
        // Saved back, it is the same folder.
        let back = TrackTemplate::of_in(&p, &p.tracks[0], "Drums folder");
        assert!(back.folder);
        assert_eq!(back.children.len(), 5);
        assert_eq!(back.children[3].input, vec![3, 4]);
        h.undo(&mut p).unwrap();
        assert!(p.tracks.is_empty());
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

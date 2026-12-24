//! The tool interface: what a model may call, the same for every provider
//! (the adapters translate it; `nirudaw mcp` serves it). Versioned with
//! [`niruai::SCHEMA_VERSION`].
//!
//! A model never edits the project directly. It proposes ops in the
//! [`Proposal`] schema; [`Proposal::validate`] rejects anything unknown,
//! out of range or aimed at a track or slot that does not exist, and only
//! the ops on the allow-list map to real [`Op`]s ([`ProposedOp::plan`]).
use crate::model::{Project, TrackKind};
use crate::ops::{MasterField, Op, TrackField};
use niruai::ToolSpec;
use serde::{Deserialize, Serialize};

pub use niruai::SCHEMA_VERSION;

/// The most ops one proposal may hold.
pub const MAX_OPS: usize = 200;

/// The tool names, in the order they are offered.
pub const TOOL_NAMES: [&str; 6] = [
    "read_project",
    "measure",
    "get_plugin_params",
    "propose_ops",
    "render_preview",
    "compare_versions",
];

fn spec(name: &str, description: &str, schema: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        description: description.into(),
        input_schema: schema.into(),
    }
}

/// Every tool with its JSON Schema.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        spec(
            "read_project",
            "The project as numbers: tracks (id, kind, levels, pan, sends, plugins), the master, the tempo. Call this first: every level is the current absolute value. Names, plugin settings and lyrics only when the user allowed them.",
            r#"{"type":"object","properties":{},"additionalProperties":false}"#,
        ),
        spec(
            "measure",
            "Measure tracks or the mix over a range: loudness (LUFS), peak, crest, eight-band spectrum, masking between tracks.",
            r#"{"type":"object","properties":{"tracks":{"type":"array","items":{"type":"integer"},"description":"track ids; empty: the mix"},"from_beat":{"type":"number"},"to_beat":{"type":"number"}},"additionalProperties":false}"#,
        ),
        spec(
            "get_plugin_params",
            "A plugin slot's parameters: key, name, range, unit and current value.",
            r#"{"type":"object","properties":{"slot":{"type":"integer"}},"required":["slot"],"additionalProperties":false}"#,
        ),
        spec(
            "propose_ops",
            "Propose changes as a list of ops with a reason. set_volume, set_gain, set_send and set_master_volume take the ABSOLUTE new value in dB, not a change: read_project first. To turn something up or down by an amount use change_volume, change_gain, change_send or change_master_volume with delta_db (negative is quieter). They are validated and shown to the user as action cards; nothing changes until the user applies them, in an AI version of the project, and each applied card is measured again.",
            PROPOSAL_SCHEMA,
        ),
        spec(
            "render_preview",
            "Render a short before/after preview of a proposal (level matched) and return its measurements.",
            r#"{"type":"object","properties":{"proposal":{"type":"integer"},"from_beat":{"type":"number"},"to_beat":{"type":"number"}},"required":["proposal"],"additionalProperties":false}"#,
        ),
        spec(
            "compare_versions",
            "Compare two project versions by their measurements (for example the user's mix and an AI mix).",
            r#"{"type":"object","properties":{"a":{"type":"string"},"b":{"type":"string"}},"required":["a","b"],"additionalProperties":false}"#,
        ),
    ]
}

/// The JSON Schema of a proposal (propose_ops' input).
pub const PROPOSAL_SCHEMA: &str = r#"{"type":"object","required":["schema_version","reason","ops"],"additionalProperties":false,"properties":{
"schema_version":{"const":1},
"reason":{"type":"string"},
"ops":{"type":"array","maxItems":200,"items":{"type":"object","required":["op"],"properties":{"op":{"enum":["set_volume","set_gain","set_pan","set_mute","set_phase","add_plugin","bypass_plugin","remove_plugin","set_plugin_param","add_send","set_send","set_master_volume","set_master_ceiling","set_master_limiter","change_volume","change_gain","change_send","change_master_volume"]}}}}}}"#;

/// One proposed change. Only these exist; anything else is rejected
/// when it is read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProposedOp {
    SetVolume {
        track: u32,
        db: f32,
    },
    SetGain {
        track: u32,
        db: f32,
    },
    SetPan {
        track: u32,
        pan: f32,
    },
    SetMute {
        track: u32,
        on: bool,
    },
    SetPhase {
        track: u32,
        on: bool,
    },
    /// An effect into track `track` (0: the master) at `index` (none: the
    /// end).
    AddPlugin {
        track: u32,
        plugin: String,
        #[serde(default)]
        index: Option<usize>,
        /// Parameter values it starts with (key: plain value), on top of
        /// the plugin's defaults (1.6.0 assist-tools).
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        params: std::collections::BTreeMap<String, f32>,
    },
    BypassPlugin {
        slot: u32,
        on: bool,
    },
    RemovePlugin {
        slot: u32,
    },
    SetPluginParam {
        slot: u32,
        param: String,
        value: f32,
    },
    AddSend {
        track: u32,
        to: u32,
        db: f32,
        #[serde(default)]
        pre: bool,
    },
    SetSend {
        track: u32,
        index: usize,
        db: f32,
        #[serde(default)]
        pre: bool,
    },
    SetMasterVolume {
        db: f32,
    },
    SetMasterCeiling {
        db: f32,
    },
    SetMasterLimiter {
        on: bool,
    },
    /// 1.6.0: a relative change: the track's volume moves by `delta_db`
    /// from what it is now (the set_* ops are absolute values).
    ChangeVolume {
        track: u32,
        delta_db: f32,
    },
    ChangeGain {
        track: u32,
        delta_db: f32,
    },
    ChangeSend {
        track: u32,
        index: usize,
        delta_db: f32,
    },
    ChangeMasterVolume {
        delta_db: f32,
    },
}

/// How far one relative change may move a level.
pub const MAX_DELTA_DB: f32 = 24.0;

/// A whole proposal: what `propose_ops` takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub schema_version: u32,
    pub reason: String,
    pub ops: Vec<ProposedOp>,
}

/// What a valid proposed op becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum Planned {
    /// A project op (undoable like any edit).
    Op(Box<Op>),
    /// A plugin parameter, set through the engine's plugin state.
    Param { slot: u32, key: String, value: f32 },
}

fn range(errs: &mut Vec<String>, what: &str, v: f32, lo: f32, hi: f32) {
    if !v.is_finite() || v < lo || v > hi {
        errs.push(format!("{what} {v} is outside {lo}..{hi}"));
    }
}

impl ProposedOp {
    /// Why it cannot be applied to `p` (empty: it can).
    pub fn check(&self, p: &Project) -> Vec<String> {
        let mut e = Vec::new();
        let track = |e: &mut Vec<String>, id: u32| {
            if p.track(id).is_none() {
                e.push(format!("no track {id}"));
            }
        };
        let fx_slot = |e: &mut Vec<String>, id: u32| {
            if p.slot(id).is_none() {
                e.push(format!("no plugin slot {id}"));
            } else if p
                .tracks
                .iter()
                .any(|t| t.instrument.as_ref().is_some_and(|s| s.id == id))
            {
                e.push(format!("slot {id} is an instrument"));
            }
        };
        match self {
            ProposedOp::SetVolume { track: t, db } => {
                track(&mut e, *t);
                range(&mut e, "volume", *db, -144.0, 12.0);
            }
            ProposedOp::SetGain { track: t, db } => {
                track(&mut e, *t);
                range(&mut e, "gain", *db, -24.0, 24.0);
            }
            ProposedOp::SetPan { track: t, pan } => {
                track(&mut e, *t);
                range(&mut e, "pan", *pan, -1.0, 1.0);
            }
            ProposedOp::SetMute { track: t, .. } | ProposedOp::SetPhase { track: t, .. } => {
                track(&mut e, *t)
            }
            ProposedOp::AddPlugin {
                track: t,
                plugin,
                params,
                ..
            } => {
                if *t != 0 {
                    track(&mut e, *t);
                }
                match crate::plugins::find(plugin) {
                    None => e.push(format!("no plugin {plugin:?}")),
                    Some(en) if en.kind != niruaudio::plugin::PluginKind::Effect => {
                        e.push(format!("{plugin} is not an effect"))
                    }
                    Some(en) => {
                        for (k, v) in params {
                            match en.params.iter().find(|q| q.key == k) {
                                None => e.push(format!("{plugin} has no parameter {k:?}")),
                                Some(q) => range(&mut e, k, *v, q.min, q.max),
                            }
                        }
                    }
                }
            }
            ProposedOp::BypassPlugin { slot, .. } | ProposedOp::RemovePlugin { slot } => {
                fx_slot(&mut e, *slot)
            }
            ProposedOp::SetPluginParam { slot, param, value } => match p.slot(*slot) {
                None => e.push(format!("no plugin slot {slot}")),
                Some(s) => match crate::plugins::find(&s.plugin)
                    .and_then(|en| en.params.iter().find(|q| q.key == param))
                {
                    None => e.push(format!("{} has no parameter {param:?}", s.plugin)),
                    Some(q) => range(&mut e, param, *value, q.min, q.max),
                },
            },
            ProposedOp::AddSend {
                track: t, to, db, ..
            } => {
                track(&mut e, *t);
                match p.track(*to) {
                    None => e.push(format!("no track {to}")),
                    Some(b) if b.kind != TrackKind::Bus => {
                        e.push(format!("track {to} is not a bus"))
                    }
                    _ if to == t => e.push("a track cannot send to itself".into()),
                    _ => {}
                }
                range(&mut e, "send", *db, -144.0, 6.0);
            }
            ProposedOp::SetSend {
                track: t,
                index,
                db,
                ..
            } => {
                match p.track(*t) {
                    None => e.push(format!("no track {t}")),
                    Some(tr) if *index >= tr.sends.len() => {
                        e.push(format!("track {t} has no send {index}"))
                    }
                    _ => {}
                }
                range(&mut e, "send", *db, -144.0, 6.0);
            }
            ProposedOp::SetMasterVolume { db } => range(&mut e, "master volume", *db, -144.0, 12.0),
            ProposedOp::SetMasterCeiling { db } => range(&mut e, "ceiling", *db, -12.0, 0.0),
            ProposedOp::SetMasterLimiter { .. } => {}
            ProposedOp::ChangeVolume { track: t, delta_db } => {
                range(
                    &mut e,
                    "volume change",
                    *delta_db,
                    -MAX_DELTA_DB,
                    MAX_DELTA_DB,
                );
                match p.track(*t) {
                    None => e.push(format!("no track {t}")),
                    Some(tr) => range(
                        &mut e,
                        "volume after",
                        tr.volume_db + delta_db,
                        -144.0,
                        12.0,
                    ),
                }
            }
            ProposedOp::ChangeGain { track: t, delta_db } => {
                range(
                    &mut e,
                    "gain change",
                    *delta_db,
                    -MAX_DELTA_DB,
                    MAX_DELTA_DB,
                );
                match p.track(*t) {
                    None => e.push(format!("no track {t}")),
                    Some(tr) => range(&mut e, "gain after", tr.gain_db + delta_db, -24.0, 24.0),
                }
            }
            ProposedOp::ChangeSend {
                track: t,
                index,
                delta_db,
            } => {
                range(
                    &mut e,
                    "send change",
                    *delta_db,
                    -MAX_DELTA_DB,
                    MAX_DELTA_DB,
                );
                match p.track(*t) {
                    None => e.push(format!("no track {t}")),
                    Some(tr) => match tr.sends.get(*index) {
                        None => e.push(format!("track {t} has no send {index}")),
                        Some(s) => range(&mut e, "send after", s.level_db + delta_db, -144.0, 6.0),
                    },
                }
            }
            ProposedOp::ChangeMasterVolume { delta_db } => {
                range(
                    &mut e,
                    "master volume change",
                    *delta_db,
                    -MAX_DELTA_DB,
                    MAX_DELTA_DB,
                );
                range(
                    &mut e,
                    "master volume after",
                    p.master.volume_db + delta_db,
                    -144.0,
                    12.0,
                );
            }
        }
        e
    }

    /// The real change on `p`, through the allow-list above (relative
    /// changes are made absolute from `p`). Check first.
    pub fn plan(&self, p: &Project) -> Planned {
        let set = |id: u32, field: TrackField| Planned::Op(Box::new(Op::SetTrack { id, field }));
        match self.clone() {
            ProposedOp::SetVolume { track, db } => set(track, TrackField::Volume(db)),
            ProposedOp::SetGain { track, db } => set(track, TrackField::Gain(db)),
            ProposedOp::SetPan { track, pan } => set(track, TrackField::Pan(pan)),
            ProposedOp::SetMute { track, on } => set(track, TrackField::Mute(on)),
            ProposedOp::SetPhase { track, on } => set(track, TrackField::Phase(on)),
            ProposedOp::AddPlugin {
                track,
                plugin,
                index,
                params,
            } => {
                let state = match crate::plugins::find(&plugin) {
                    Some(en) if !params.is_empty() => en.with_values(&en.default_state(), |v| {
                        let mut v = v.to_vec();
                        for (k, x) in &params {
                            if let Some(i) = en.param(k).filter(|i| *i < v.len()) {
                                v[i] = *x;
                            }
                        }
                        v
                    }),
                    _ => String::new(),
                };
                Planned::Op(Box::new(Op::AddSlot {
                    track,
                    plugin,
                    instrument: false,
                    index,
                    state,
                }))
            }
            ProposedOp::BypassPlugin { slot, on } => {
                Planned::Op(Box::new(Op::BypassSlot { id: slot, on }))
            }
            ProposedOp::RemovePlugin { slot } => Planned::Op(Box::new(Op::RemoveSlot { id: slot })),
            ProposedOp::SetPluginParam { slot, param, value } => Planned::Param {
                slot,
                key: param,
                value,
            },
            ProposedOp::AddSend { track, to, db, pre } => Planned::Op(Box::new(Op::AddSend {
                track,
                to,
                level_db: db,
                pre,
            })),
            ProposedOp::SetSend {
                track,
                index,
                db,
                pre,
            } => Planned::Op(Box::new(Op::SetSend {
                track,
                index,
                level_db: db,
                pre,
            })),
            ProposedOp::SetMasterVolume { db } => Planned::Op(Box::new(Op::SetMaster {
                field: MasterField::Volume(db),
            })),
            ProposedOp::SetMasterCeiling { db } => Planned::Op(Box::new(Op::SetMaster {
                field: MasterField::Ceiling(db),
            })),
            ProposedOp::SetMasterLimiter { on } => Planned::Op(Box::new(Op::SetMaster {
                field: MasterField::Limiter(on),
            })),
            ProposedOp::ChangeVolume { track, delta_db } => {
                let now = p.track(track).map(|t| t.volume_db).unwrap_or(0.0);
                set(track, TrackField::Volume(now + delta_db))
            }
            ProposedOp::ChangeGain { track, delta_db } => {
                let now = p.track(track).map(|t| t.gain_db).unwrap_or(0.0);
                set(track, TrackField::Gain(now + delta_db))
            }
            ProposedOp::ChangeSend {
                track,
                index,
                delta_db,
            } => {
                let s = p.track(track).and_then(|t| t.sends.get(index));
                Planned::Op(Box::new(Op::SetSend {
                    track,
                    index,
                    level_db: s.map(|s| s.level_db).unwrap_or(0.0) + delta_db,
                    pre: s.is_some_and(|s| s.pre),
                }))
            }
            ProposedOp::ChangeMasterVolume { delta_db } => Planned::Op(Box::new(Op::SetMaster {
                field: MasterField::Volume(p.master.volume_db + delta_db),
            })),
        }
    }
}

impl Proposal {
    /// Read a proposal; unknown ops, unknown fields and other schema
    /// versions are errors.
    pub fn parse(json: &str) -> Result<Proposal, String> {
        let p: Proposal = serde_json::from_str(json).map_err(|e| format!("not a proposal: {e}"))?;
        if p.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "proposal schema {} (this build reads {SCHEMA_VERSION})",
                p.schema_version
            ));
        }
        Ok(p)
    }

    /// Every reason it cannot be applied to `project`, by op number.
    pub fn validate(&self, project: &Project) -> Vec<String> {
        let mut e = Vec::new();
        if self.ops.is_empty() {
            e.push("no ops".into());
        }
        if self.ops.len() > MAX_OPS {
            e.push(format!("{} ops (at most {MAX_OPS})", self.ops.len()));
        }
        for (i, op) in self.ops.iter().enumerate() {
            e.extend(
                op.check(project)
                    .into_iter()
                    .map(|m| format!("op {}: {m}", i + 1)),
            );
        }
        e
    }

    /// The planned changes when the whole proposal is valid.
    pub fn plan(&self, project: &Project) -> Result<Vec<Planned>, Vec<String>> {
        let e = self.validate(project);
        if e.is_empty() {
            // Relative changes add up over the proposal: each is planned on
            // the project as the ops before it left it.
            let mut scratch = project.clone();
            let mut out = Vec::with_capacity(self.ops.len());
            for o in &self.ops {
                let pl = o.plan(&scratch);
                if let Planned::Op(op) = &pl {
                    let _ = crate::ops::apply(&mut scratch, op);
                }
                out.push(pl);
            }
            Ok(out)
        } else {
            Err(e)
        }
    }
}

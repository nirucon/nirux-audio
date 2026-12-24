//! Action cards and AI versions (1.6.0).
//!
//! A proposal from a model becomes a card: its reason, its ops, and
//! (after APPLY) the numbers before and after. Cards are applied one by
//! one into an AI version of the project: the first APPLY keeps the
//! user's mix as a version, then every applied card is one undo step and
//! the project after it is written as `versions/ai-mix-N-STAMP.json`
//! ("AI mix N"). Nothing changes the user's mix silently: undo, or
//! restoring the version kept before, brings it back exactly.
use super::measure::Measurement;
use super::tools::{Planned, Proposal};
use crate::model::Project;
use crate::ops::Op;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Where a card stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardState {
    /// Proposed, waiting for the user.
    #[default]
    Pending,
    /// Applied into the AI version.
    Applied,
    /// Turned down.
    Dismissed,
    /// It no longer fits the project (a track or slot is gone).
    Stale,
}

/// One action card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: u32,
    pub reason: String,
    pub proposal: Proposal,
    pub state: CardState,
    /// Who proposed it: "assist" (the panel), "mcp" (an agent program).
    pub source: String,
    /// The model entry's name, when known.
    #[serde(default)]
    pub model: String,
    /// Plain lines, one per op ("Vox: volume -3.0 dB").
    pub lines: Vec<String>,
    /// The AI version it was applied into ("ai-mix-1-STAMP.json").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The numbers before and after APPLY (filled when measured).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Measurement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Measurement>,
    /// `measure::diff(before, after)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<serde_json::Value>,
    /// Where the meters disagree with what the card meant to do
    /// (`meter_check`); empty: they agree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check: Vec<String>,
}

impl Default for Proposal {
    fn default() -> Self {
        Proposal {
            schema_version: super::tools::SCHEMA_VERSION,
            reason: String::new(),
            ops: Vec::new(),
        }
    }
}

/// The cards of the open project (kept by the engine, shown by the UI).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cards {
    pub list: Vec<Card>,
    next: u32,
    /// The AI version being built ("AI mix N"), once a card was applied.
    pub ai_mix: Option<u32>,
}

impl Cards {
    /// Keep a validated proposal as a pending card: its id.
    pub fn add(&mut self, p: &Project, proposal: Proposal, source: &str, model: &str) -> u32 {
        self.next += 1;
        let id = self.next;
        self.list.push(Card {
            id,
            reason: proposal.reason.clone(),
            lines: describe(p, &proposal),
            proposal,
            source: source.into(),
            model: model.into(),
            ..Card::default()
        });
        id
    }

    pub fn get(&self, id: u32) -> Option<&Card> {
        self.list.iter().find(|c| c.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Card> {
        self.list.iter_mut().find(|c| c.id == id)
    }

    /// A new project: no cards, no AI version.
    pub fn clear(&mut self) {
        *self = Cards::default();
    }

    /// Pending cards that no longer validate become stale.
    pub fn revalidate(&mut self, p: &Project) {
        for c in self.list.iter_mut() {
            if c.state == CardState::Pending && resolve(&c.proposal, p).is_err() {
                c.state = CardState::Stale;
            }
        }
    }
}

/// One plain line per op, with track names (for the card; never sent).
/// Absolute values say what they replace ("to -10.0 dB (now -8.5)").
pub fn describe(p: &Project, proposal: &Proposal) -> Vec<String> {
    use super::tools::ProposedOp as P;
    let now = |v: Option<f32>| v.map(|v| format!(" (now {v:.1})")).unwrap_or_default();
    let name = |id: u32| {
        if id == 0 {
            "Master".to_string()
        } else {
            p.track(id)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| format!("track {id}"))
        }
    };
    let slot = |id: u32| {
        let owner = p
            .tracks
            .iter()
            .find(|t| t.slots().any(|s| s.id == id))
            .map(|t| t.name.clone())
            .unwrap_or_else(|| "Master".into());
        let plug = p
            .slot(id)
            .and_then(|s| crate::plugins::find(&s.plugin))
            .map(|e| e.name.to_string())
            .unwrap_or_else(|| format!("slot {id}"));
        format!("{owner} {plug}")
    };
    proposal
        .ops
        .iter()
        .map(|o| match o {
            P::SetVolume { track, db } => format!(
                "{}: volume to {db:.1} dB{}",
                name(*track),
                now(p.track(*track).map(|t| t.volume_db))
            ),
            P::SetGain { track, db } => format!(
                "{}: gain to {db:.1} dB{}",
                name(*track),
                now(p.track(*track).map(|t| t.gain_db))
            ),
            P::ChangeVolume { track, delta_db } => {
                format!("{}: volume {delta_db:+.1} dB", name(*track))
            }
            P::ChangeGain { track, delta_db } => {
                format!("{}: gain {delta_db:+.1} dB", name(*track))
            }
            P::ChangeSend {
                track,
                index,
                delta_db,
            } => format!("{}: send {} {delta_db:+.1} dB", name(*track), index + 1),
            P::ChangeMasterVolume { delta_db } => format!("Master: volume {delta_db:+.1} dB"),
            P::SetPan { track, pan } => format!("{}: pan {:+.0}", name(*track), pan * 100.0),
            P::SetMute { track, on } => {
                format!("{}: {}", name(*track), if *on { "mute" } else { "unmute" })
            }
            P::SetPhase { track, on } => format!(
                "{}: phase {}",
                name(*track),
                if *on { "inverted" } else { "normal" }
            ),
            P::AddPlugin { track, plugin, .. } => format!(
                "{}: add {}",
                name(*track),
                crate::plugins::find(plugin)
                    .map(|e| e.name)
                    .unwrap_or(plugin.as_str())
            ),
            P::BypassPlugin { slot: s, on } => {
                format!("{}: {}", slot(*s), if *on { "bypass" } else { "on" })
            }
            P::RemovePlugin { slot: s } => format!("{}: remove", slot(*s)),
            P::SetPluginParam {
                slot: s,
                param,
                value,
            } => format!("{}: {param} {value}", slot(*s)),
            P::AddSend { track, to, db, .. } => {
                format!("{}: send to {} at {db:+.1} dB", name(*track), name(*to))
            }
            P::SetSend {
                track, index, db, ..
            } => format!("{}: send {} to {db:.1} dB", name(*track), index + 1),
            P::SetMasterVolume { db } => format!(
                "Master: volume to {db:.1} dB{}",
                now(Some(p.master.volume_db))
            ),
            P::SetMasterCeiling { db } => format!("Master: ceiling {db:.1} dBTP"),
            P::SetMasterLimiter { on } => {
                format!("Master: limiter {}", if *on { "on" } else { "off" })
            }
        })
        .collect()
}

/// The real ops of a proposal on `p`, and the project after them (a
/// scratch copy: plugin parameters are set on the slot's state as it is
/// after the ops before, so several changes to one plugin add up).
pub fn resolve(proposal: &Proposal, p: &Project) -> Result<(Vec<Op>, Project), Vec<String>> {
    let planned = proposal.plan(p)?;
    let mut scratch = p.clone();
    let mut ops = Vec::with_capacity(planned.len());
    for (i, pl) in planned.into_iter().enumerate() {
        let op = match pl {
            Planned::Op(op) => *op,
            Planned::Param { slot, key, value } => {
                let s = scratch
                    .slot(slot)
                    .ok_or_else(|| vec![format!("op {}: no plugin slot {slot}", i + 1)])?;
                let e = crate::plugins::find(&s.plugin)
                    .ok_or_else(|| vec![format!("op {}: unknown plugin", i + 1)])?;
                let k = e
                    .param(&key)
                    .ok_or_else(|| vec![format!("op {}: no parameter {key}", i + 1)])?;
                let state = e.with_values(&s.state, |v| {
                    let mut v = v.to_vec();
                    if k < v.len() {
                        v[k] = value;
                    }
                    v
                });
                Op::SetSlotState { id: slot, state }
            }
        };
        crate::ops::apply(&mut scratch, &op).map_err(|e| vec![format!("op {}: {e}", i + 1)])?;
        ops.push(op);
    }
    Ok((ops, scratch))
}

/// How far a track's measured level may miss the level change a card
/// made (dB) before the card says so.
pub const METER_TOLERANCE_DB: f32 = 1.5;

/// Compare the level change each touched track was meant to get (fader
/// and gain, from the projects before and after) with what its stem
/// measured. A miss bigger than `METER_TOLERANCE_DB`, or a change the
/// other way, becomes a line on the card.
pub fn meter_check(
    before_p: &Project,
    after_p: &Project,
    before: &Measurement,
    after: &Measurement,
) -> Vec<String> {
    let mut out = Vec::new();
    for tb in &before.tracks {
        let Some(ta) = after.tracks.iter().find(|t| t.track == tb.track) else {
            continue;
        };
        let (Some(pb), Some(pa)) = (before_p.track(tb.track), after_p.track(tb.track)) else {
            continue;
        };
        let meant = (pa.volume_db + pa.gain_db) - (pb.volume_db + pb.gain_db);
        if !meant.is_finite() || meant.abs() < 0.5 {
            continue;
        }
        let got = ta.stats.lufs - tb.stats.lufs;
        if !got.is_finite() {
            continue;
        }
        let other_way = meant.signum() != got.signum() && got.abs() >= 0.5;
        if other_way || (got - meant).abs() > METER_TOLERANCE_DB {
            out.push(format!(
                "{}: meant {meant:+.1} dB, measured {got:+.1} dB",
                pa.name
            ));
        }
    }
    out
}

/// The undo step's name of an applied card: the card follows undo and
/// redo by it (`control::assist_engine`).
pub fn undo_label(id: u32) -> String {
    format!("ASSIST card {id}")
}

/// After undo or redo: an applied card whose step is no longer in the
/// undo list is pending again; one whose step came back is applied.
/// `in_undo` tells whether a step name is in the undo list. Whether
/// anything changed.
pub fn follow_history(cards: &mut Cards, in_undo: &dyn Fn(&str) -> bool) -> bool {
    let mut changed = false;
    for c in cards.list.iter_mut() {
        let present = in_undo(&undo_label(c.id));
        match c.state {
            CardState::Applied if !present => {
                c.state = CardState::Pending;
                changed = true;
            }
            CardState::Pending if c.version.is_some() && present => {
                c.state = CardState::Applied;
                changed = true;
            }
            _ => {}
        }
    }
    changed
}

/// The AI version file prefix.
pub const PREFIX: &str = "ai-mix-";

/// "AI mix N" for an AI version's file name.
pub fn ai_label(file: &str) -> Option<String> {
    ai_number(file).map(|n| format!("AI mix {n}"))
}

/// N of `ai-mix-N-STAMP.json`.
pub fn ai_number(file: &str) -> Option<u32> {
    file.strip_prefix(PREFIX)?
        .strip_suffix(".json")?
        .split('-')
        .next()?
        .parse()
        .ok()
}

/// The next free AI mix number in `dir/versions`.
pub fn next_ai_mix(dir: &Path) -> u32 {
    std::fs::read_dir(dir.join("versions"))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| ai_number(&e.file_name().to_string_lossy()))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0)
        + 1
}

/// Write the project as it is now as AI mix `n`: the file name.
pub fn write_ai_version(dir: &Path, n: u32, p: &Project) -> Result<String, String> {
    let text = serde_json::to_vec(p).map_err(|e| e.to_string())?;
    let vdir = dir.join("versions");
    let mut name = format!("{PREFIX}{n}-{}.json", crate::project::stamp());
    let mut k = 2;
    while vdir.join(&name).exists() {
        name = format!("{PREFIX}{n}-{}-{k}.json", crate::project::stamp());
        k += 1;
    }
    crate::devices::write_atomic(&vdir.join(&name), &text)?;
    Ok(name)
}

/// The newest file of AI mix `n`.
pub fn ai_version_file(dir: &Path, n: u32) -> Option<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir.join("versions"))
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| ai_number(f) == Some(n))
        .collect();
    v.sort();
    v.pop()
}

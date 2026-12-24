//! ASSIST (1.6.0): the optional AI module for usage help, mixing and
//! mastering. See docs/NIRUDAW-DESIGN.md, "ASSIST (1.6.0) architecture".
//!
//! Off by default. While it is off (or on MANUAL) nothing here makes a
//! network call or starts a program: [`send`] is the only way out and it
//! refuses first. Everything that leaves the machine is built by
//! [`outgoing`], the privacy gate, which sends numbers only unless the
//! user opted in to names, plugin settings or lyrics. Keys stay in their
//! own 0600 files (niruai), never in settings, projects, logs or argv.
pub mod cards;
pub mod excerpt;
pub mod mcp;
pub mod measure;
pub mod recipes;
pub mod request;
pub mod run;
pub mod style;
pub mod tools;
pub mod wire;

use crate::model::Project;
use niruai::{Caps, Client, Error, ErrorKind, Exchange, ModelEntry, ModelList, Provider, Reply};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How much ASSIST does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Old school: nothing is offered or sent.
    #[default]
    Manual,
    /// Help with single tasks (a recipe, a question, one action card).
    Step,
    /// A whole mix setup proposed as a set of action cards.
    Full,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Manual, Level::Step, Level::Full];

    pub fn label(self) -> &'static str {
        match self {
            Level::Manual => "MANUAL",
            Level::Step => "STEP",
            Level::Full => "FULL",
        }
    }
}

/// What a request may carry beyond the numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Levels, pans, sends, plugin slugs, measurements: always.
    Numbers,
    /// Track, part and marker names.
    Names,
    /// Plugin settings (state texts).
    PluginSettings,
    /// The lyrics.
    Lyrics,
    /// Audio excerpts: approved per request, audio-capable models only.
    Audio,
}

impl Scope {
    pub fn parse(s: &str) -> Option<Scope> {
        Some(match s.trim() {
            "numbers" => Scope::Numbers,
            "names" => Scope::Names,
            "plugin_settings" | "plugin-settings" => Scope::PluginSettings,
            "lyrics" => Scope::Lyrics,
            "audio" => Scope::Audio,
            _ => return None,
        })
    }
}

/// settings.json `assist` (absent: off, MANUAL, numbers only).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AssistSettings {
    /// The module is on (the ASSIST panel and menu rows exist).
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub level: Level,
    /// Opt-ins beyond numbers that every request may carry. Audio is
    /// never kept here: it is asked for on each request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<Scope>,
    /// The most ASSIST may spend in a calendar month (USD); None: no cap
    /// set yet (API models then ask before each request).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_cap: Option<f64>,
}

impl AssistSettings {
    pub fn is_default(&self) -> bool {
        *self == AssistSettings::default()
    }

    /// Whether anything may be offered or sent.
    pub fn active(&self) -> bool {
        self.enabled && self.level != Level::Manual
    }

    /// The scopes a request carries: numbers, the opt-ins, and `extra`
    /// (a recipe's, approved for this one request).
    pub fn scopes(&self, extra: &[Scope]) -> Vec<Scope> {
        let mut v = vec![Scope::Numbers];
        v.extend(self.allow.iter().copied().filter(|s| *s != Scope::Audio));
        v.extend_from_slice(extra);
        v.sort();
        v.dedup();
        v
    }
}

/// `$NIRUDAW_CONFIG/assist`.
pub fn dir() -> PathBuf {
    crate::devices::config_dir().join("assist")
}

pub fn models_path() -> PathBuf {
    dir().join("models.toml")
}

/// The shipped model list (data, not logic: ids change with the years).
pub const DEFAULT_MODELS: &str = include_str!("../../assist/models.default.toml");

/// The user's model list, or the shipped one while there is none.
pub fn load_models() -> Result<ModelList, String> {
    let p = models_path();
    if p.exists() {
        ModelList::load(&p)
    } else {
        ModelList::parse(DEFAULT_MODELS)
    }
}

/// What a request would send, for the "what will be sent" preview.
#[derive(Clone, Debug, PartialEq)]
pub struct Outgoing {
    /// The project data that goes with the request (JSON text).
    pub text: String,
    pub bytes: usize,
    /// One line for the preview: size and what is in it.
    pub preview_text: String,
    /// The cost estimate (USD) when the model's price is known; the
    /// answer's length is guessed as `Budget::max_output_tokens / 4`.
    pub est_cost: Option<f64>,
}

/// The privacy gate: the one function that turns a project into what may
/// leave the machine. Numbers always; names, plugin settings and lyrics
/// only when `scopes` has them. Audio is never put in the text (a request
/// with `Scope::Audio` attaches approved excerpts separately).
pub fn outgoing(scopes: &[Scope], project: &Project, caps: &Caps) -> Outgoing {
    use serde_json::{json, Value};
    let names = scopes.contains(&Scope::Names);
    let states = scopes.contains(&Scope::PluginSettings);
    let slot = |s: &crate::model::Slot| {
        let mut v = json!({"slot": s.id, "plugin": s.plugin, "bypass": s.bypass});
        if states && !s.state.is_empty() {
            v["state"] = Value::String(s.state.clone());
        }
        v
    };
    let tracks: Vec<Value> = project
        .tracks
        .iter()
        .map(|t| {
            let mut v = json!({
                "track": t.id,
                "kind": t.kind,
                "gain_db": t.gain_db,
                "volume_db": t.volume_db,
                "pan": t.pan,
                "mute": t.mute,
                "phase": t.phase,
                "output": t.output,
                "sends": t.sends.iter().map(|s| json!({"to": s.to, "level_db": s.level_db, "pre": s.pre})).collect::<Vec<_>>(),
                "instrument": t.instrument.as_ref().map(slot),
                "fx": t.fx.iter().map(slot).collect::<Vec<_>>(),
                "clips": t.clips.len(),
            });
            if names {
                v["name"] = Value::String(t.name.clone());
            }
            v
        })
        .collect();
    let mut doc = json!({
        "schema_version": niruai::SCHEMA_VERSION,
        "sample_rate": project.sample_rate,
        "tempo": project.time.tempo.first().map(|t| t.bpm),
        "tracks": tracks,
        "master": {
            "volume_db": project.master.volume_db,
            "limiter": project.master.limiter,
            "ceiling_db": project.master.ceiling_db,
            "fx": project.master.fx.iter().map(slot).collect::<Vec<_>>(),
        },
    });
    if names {
        doc["project"] = Value::String(project.name.clone());
    }
    if scopes.contains(&Scope::Lyrics) && !project.lyrics.is_empty() {
        doc["lyrics"] = project
            .lyrics
            .iter()
            .map(|l| json!({"beat": l.beat, "text": l.text}))
            .collect();
    }
    let text = doc.to_string();
    let bytes = text.len();
    let mut what = vec![format!(
        "{} tracks, levels, pans, sends, plugins",
        project.tracks.len()
    )];
    what.push(if names {
        "names".into()
    } else {
        "no names".into()
    });
    what.push(if states {
        "plugin settings".into()
    } else {
        "no plugin settings".into()
    });
    if scopes.contains(&Scope::Lyrics) {
        what.push("lyrics".into());
    }
    what.push(if scopes.contains(&Scope::Audio) {
        "audio excerpts you approve".into()
    } else {
        "no audio".into()
    });
    let budget = niruai::Budget::default();
    let est_cost = caps.cost(niruai::Usage {
        input_tokens: (bytes / 4) as u32,
        output_tokens: budget.max_output_tokens / 4,
    });
    Outgoing {
        preview_text: format!("{:.1} KB: {}", bytes as f64 / 1024.0, what.join(", ")),
        text,
        bytes,
        est_cost,
    }
}

// 1.6.0 core
/// The MCP server command agent programs get: this very binary with
/// `mcp` (so the agent drives the NIRUDAW that asked it).
pub fn mcp_command() -> Vec<String> {
    let exe = std::env::current_exe()
        .ok()
        .filter(|p| p.is_file())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "nirudaw".to_string());
    vec![exe, "mcp".to_string()]
}

/// The adapter for a model list entry: an HTTP API (the key read from its
/// 0600 file now, kept only in the client), an AGENT CLI program with
/// `nirudaw mcp` attached, or the mock.
pub fn client_for(entry: &ModelEntry) -> Result<Box<dyn Client>, Error> {
    niruai::client(entry, &dir(), &mcp_command())
}

/// The model list entries that can be offered now (an AGENT CLI only
/// when its program is installed).
pub fn available_models(list: &ModelList) -> Vec<&ModelEntry> {
    list.models.iter().filter(|m| m.available()).collect()
}

/// The monthly spend ledger (`$NIRUDAW_CONFIG/assist/spend.tsv`).
pub fn ledger() -> niruai::Ledger {
    niruai::Ledger::open(&dir())
}

/// Whether requests to this entry are paid per request (counted against
/// the monthly cap): API models; not agent programs (the subscription
/// pays) or the mock.
pub fn is_paid(entry: &ModelEntry) -> bool {
    entry.provider.api().is_some()
}

/// What this month has cost so far (USD) and the cap.
pub fn month_spend(settings: &AssistSettings) -> (f64, Option<f64>) {
    (
        ledger().total(&niruai::ledger::this_month()),
        settings.monthly_cap,
    )
}

/// The only way a request leaves NIRUDAW: refused while the module is
/// off or on MANUAL, before any adapter is made. A paid request is
/// checked against the monthly cap first (its estimate), and its cost is
/// counted afterwards.
pub fn send(settings: &AssistSettings, entry: &ModelEntry, ex: &Exchange) -> Result<Reply, Error> {
    if !settings.active() {
        return Err(Error::new(ErrorKind::Off, "ASSIST is off"));
    }
    let missing = entry.caps.missing(&ex.needs());
    if !missing.is_empty() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!("{} has no {}", entry.name, missing.join(", ")),
        ));
    }
    send_counted(settings, entry, ex)
}

fn send_counted(
    settings: &AssistSettings,
    entry: &ModelEntry,
    ex: &Exchange,
) -> Result<Reply, Error> {
    send_with(settings, entry, ex, &ledger(), || client_for(entry))
}

/// [`send`] after its checks, with the ledger and the adapter given (so
/// tests use their own).
pub(crate) fn send_with(
    settings: &AssistSettings,
    entry: &ModelEntry,
    ex: &Exchange,
    ledger: &niruai::Ledger,
    make: impl FnOnce() -> Result<Box<dyn Client>, Error>,
) -> Result<Reply, Error> {
    let month = niruai::ledger::this_month();
    let paid = is_paid(entry);
    if paid {
        // Before the adapter is made: no key is read for a request the
        // cap refuses.
        ledger.check(
            settings.monthly_cap,
            niruai::chat::estimate_cost(&entry.caps, ex),
            &month,
        )?;
    }
    let reply = make()?.send(ex)?;
    if paid {
        if let Some(c) = reply.cost {
            // A failed write must not lose the answer; the next check
            // reads what is there.
            let _ = ledger.record(&month, c, &entry.name, &ex.task);
        }
    }
    Ok(reply)
}

/// "Test this model": a tiny fixed request (answer, time, tool calls).
/// Needs the module on (any level: it is the user's own action in
/// Settings); a paid model is held to the monthly cap like any request.
pub fn test_model(
    settings: &AssistSettings,
    entry: &ModelEntry,
) -> Result<niruai::ProbeReport, Error> {
    test_model_in(settings, entry, &dir())
}

/// [`test_model`] with the config folder given (the panel's own; tests).
pub fn test_model_in(
    settings: &AssistSettings,
    entry: &ModelEntry,
    base: &std::path::Path,
) -> Result<niruai::ProbeReport, Error> {
    if !settings.enabled {
        return Err(Error::new(ErrorKind::Off, "ASSIST is off"));
    }
    let month = niruai::ledger::this_month();
    let client = niruai::client(entry, base, &request::panel_mcp_command(&entry.name))?;
    let ledger = niruai::Ledger::open(base);
    if is_paid(entry) {
        let ex = niruai::probe::probe_exchange(client.via_mcp(), entry.caps.tools);
        ledger.check(
            settings.monthly_cap,
            niruai::chat::estimate_cost(&entry.caps, &ex),
            &month,
        )?;
    }
    let r = niruai::test_model(client.as_ref());
    if is_paid(entry) {
        if let Some(c) = r.cost {
            let _ = ledger.record(&month, c, &entry.name, "test");
        }
    }
    Ok(r)
}

/// "Fetch models" for an entry: the provider's models added to the
/// user's list (`models.toml`, created from the shipped list the first
/// time) as new entries; existing entries are left as they are. Returns
/// how many were added.
pub fn fetch_models(settings: &AssistSettings, name: &str) -> Result<usize, String> {
    fetch_models_in(settings, name, &dir())
}

/// [`fetch_models`] with the config folder given (the panel's own; tests).
pub fn fetch_models_in(
    settings: &AssistSettings,
    name: &str,
    base: &std::path::Path,
) -> Result<usize, String> {
    if !settings.enabled {
        return Err("ASSIST is off".into());
    }
    let path = base.join("models.toml");
    let mut list = if path.exists() {
        ModelList::load(&path)?
    } else {
        ModelList::parse(DEFAULT_MODELS)?
    };
    let entry = list
        .get(name)
        .cloned()
        .ok_or_else(|| format!("no model called {name:?}"))?;
    if !niruai::fetch::can_fetch(&entry) {
        return Err(format!(
            "{name} has no model list to fetch: type a model id"
        ));
    }
    let new = niruai::fetch_models(&entry, base)?;
    let added = niruai::fetch::merge(&mut list, new);
    if added > 0 {
        std::fs::create_dir_all(base).map_err(|e| e.to_string())?;
        list.save(&path).map_err(|e| e.to_string())?;
    }
    Ok(added)
}

pub mod cli;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tools_tests;

//! AI ASSIST (0.60): optional AI help for a mastering job, built on the
//! suite's shared client (`niruai`) as NIRUDAW's ASSIST is.
//!
//! Off by default. While it is off (or on MANUAL) nothing here sends
//! anything or starts a program: [`send`] refuses first, through the
//! shared gate. What a request carries is built by [`payload`], the
//! privacy gate: measurements (loudness over time, band levels, problem
//! spots, check results), the track list and times, and the text the
//! user typed or pasted. Track and album names only when the user allows
//! names. Audio is never sent: no excerpt, no file, no samples.
//!
//! The answers become action cards ([`cards`]) of commands
//! ([`crate::command`]) the user accepts or rejects one by one; nothing
//! changes without OK. Times a client wrote are refined by the audio
//! first ([`refine`]).
pub mod cards;
pub mod measure;
pub mod payload;
pub mod refine;
pub mod tasks;

use niruai::{Client, Error, Exchange, ModelEntry, ModelList, Reply};
use std::path::{Path, PathBuf};

/// How much AI ASSIST does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// Old school: nothing is offered or sent.
    #[default]
    Manual,
    /// One task at a time: a brief, a feedback, a question, a reply.
    Step,
    /// The same, and APPLY ALL takes every card not skipped at once (each
    /// still its own undo step).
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

    pub fn parse(s: &str) -> Level {
        match s.trim().to_ascii_lowercase().as_str() {
            "step" => Level::Step,
            "full" => Level::Full,
            _ => Level::Manual,
        }
    }
}

/// The user's AI ASSIST settings (not a project's).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The module is on (the page shows its tasks).
    pub enabled: bool,
    pub level: Level,
    /// Requests may carry track, album and artist names (else track
    /// numbers only; text the user typed is always what they typed).
    pub names: bool,
    /// The most a calendar month may cost (USD); None: no cap.
    pub monthly_cap: Option<f64>,
    /// The model chosen for mastering tasks and for explanations (names
    /// in the model list; empty: the list's default for the task).
    pub model_master: String,
    pub model_help: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: false,
            level: Level::Step,
            names: false,
            monthly_cap: Some(5.0),
            model_master: String::new(),
            model_help: String::new(),
        }
    }
}

impl Settings {
    /// Whether anything may be sent.
    pub fn active(&self) -> bool {
        self.enabled && self.level != Level::Manual
    }

    pub fn gate(&self) -> niruai::gate::Gate {
        niruai::gate::Gate {
            active: self.active(),
            monthly_cap: self.monthly_cap,
        }
    }

    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for l in text.lines() {
            let Some((k, v)) = l.split_once('=') else {
                continue;
            };
            let v = v.trim().trim_matches('"').to_string();
            match k.trim() {
                "enabled" => s.enabled = v == "true",
                "level" => s.level = Level::parse(&v),
                "names" => s.names = v == "true",
                "monthly_cap" => s.monthly_cap = v.parse().ok().filter(|x: &f64| *x > 0.0),
                "model_master" => s.model_master = v,
                "model_help" => s.model_help = v,
                _ => {}
            }
        }
        s
    }

    pub fn text(&self) -> String {
        format!(
            "# NIRUMASTERLAB AI ASSIST: your settings (off until you turn it on)\nenabled = {}\nlevel = \"{}\"\nnames = {}\nmonthly_cap = {}\nmodel_master = \"{}\"\nmodel_help = \"{}\"\n",
            self.enabled,
            self.level.label().to_lowercase(),
            self.names,
            self.monthly_cap.map(|c| format!("{c}")).unwrap_or_else(|| "0".into()),
            self.model_master.replace('"', ""),
            self.model_help.replace('"', ""),
        )
    }
}

/// `$XDG_CONFIG_HOME/nirux-audio/nirumasterlab/assist` (or under
/// `~/.config`): the settings, a model list of its own, keys, the spend.
pub fn dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_default();
    base.join("nirux-audio/nirumasterlab/assist")
}

pub fn settings_path() -> PathBuf {
    dir().join("assist.conf")
}

pub fn load_settings() -> Settings {
    std::fs::read_to_string(settings_path())
        .map(|t| Settings::parse(&t))
        .unwrap_or_default()
}

pub fn save_settings(s: &Settings) -> std::io::Result<()> {
    let p = settings_path();
    std::fs::create_dir_all(dir())?;
    let tmp = p.with_extension("conf.part");
    std::fs::write(&tmp, s.text())?;
    std::fs::rename(&tmp, &p)
}

/// NIRUDAW's model list (`$NIRUDAW_CONFIG/assist/models.toml`, else
/// `~/.config/nirudaw/assist/models.toml`): shared, so keys are set up
/// once for both apps.
pub fn nirudaw_models() -> PathBuf {
    let base = std::env::var_os("NIRUDAW_CONFIG")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".config/nirudaw")
        });
    base.join("assist/models.toml")
}

/// The shipped model list (NIRUDAW's: the same models, ids and keys).
pub const DEFAULT_MODELS: &str = include_str!("../../../nirudaw/assist/models.default.toml");

/// The model list in use and where it is (key files are relative to it):
/// NIRUMASTERLAB's own `models.toml` when there is one, else NIRUDAW's,
/// else the shipped list.
pub fn load_models() -> (ModelList, PathBuf, &'static str) {
    let own = dir().join("models.toml");
    // (A missing file reads as an empty list: look for the file first.)
    if let Some(l) = own.is_file().then(|| ModelList::load(&own).ok()).flatten() {
        return (l, dir(), "own list");
    }
    let daw = nirudaw_models();
    if let Some(l) = daw.is_file().then(|| ModelList::load(&daw).ok()).flatten() {
        let base = daw.parent().map(Path::to_path_buf).unwrap_or_default();
        return (l, base, "NIRUDAW's list");
    }
    (
        ModelList::parse(DEFAULT_MODELS).unwrap_or_default(),
        dir(),
        "shipped list",
    )
}

/// The models that can be offered now (an agent program only when it is
/// installed).
pub fn available(list: &ModelList) -> Vec<&ModelEntry> {
    list.models.iter().filter(|m| m.available()).collect()
}

/// The entry for a task: the one chosen in the settings, else the list's
/// default, else the first that has its key or program.
pub fn model_for<'a>(
    list: &'a ModelList,
    base: &Path,
    settings: &Settings,
    task: &str,
) -> Option<&'a ModelEntry> {
    let chosen = if task == "help" {
        &settings.model_help
    } else {
        &settings.model_master
    };
    if let Some(e) = list.get(chosen).filter(|e| e.available()) {
        return Some(e);
    }
    list.suggest(if task == "help" { "help" } else { "master" }, base)
}

/// The adapter for an entry. Agent programs (Claude Code, OpenCode,
/// Codex) answer in text with their own tools off: no MCP server is
/// attached, so they see exactly what the preview showed.
pub fn client_for(entry: &ModelEntry, base: &Path) -> Result<Box<dyn Client>, Error> {
    niruai::client(entry, base, &[])
}

/// The spend ledger (`spend.tsv` in [`dir`]).
pub fn ledger() -> niruai::Ledger {
    niruai::Ledger::open(&dir())
}

/// The only way a request leaves NIRUMASTERLAB: the shared gate (off and
/// MANUAL refuse before any adapter is made; the monthly cap).
pub fn send(
    settings: &Settings,
    entry: &ModelEntry,
    base: &Path,
    ex: &Exchange,
) -> Result<Reply, Error> {
    send_with(settings, entry, ex, &ledger(), || client_for(entry, base))
}

/// [`send`] with the ledger and the adapter given (tests use their own).
pub fn send_with(
    settings: &Settings,
    entry: &ModelEntry,
    ex: &Exchange,
    ledger: &niruai::Ledger,
    make: impl FnOnce() -> Result<Box<dyn Client>, Error>,
) -> Result<Reply, Error> {
    niruai::gate::send(settings.gate(), entry, ex, ledger, make)
}

/// "Test this model": a fixed one-word request, nothing from a project.
pub fn test_model(
    settings: &Settings,
    entry: &ModelEntry,
    base: &Path,
) -> Result<niruai::ProbeReport, Error> {
    if !settings.enabled {
        return Err(Error::new(niruai::ErrorKind::Off, "AI ASSIST is off"));
    }
    let client = client_for(entry, base)?;
    let ledger = ledger();
    let month = niruai::ledger::this_month();
    if niruai::gate::is_paid(entry) {
        let ex = niruai::probe::probe_exchange(false, entry.caps.tools);
        ledger.check(
            settings.monthly_cap,
            niruai::chat::estimate_cost(&entry.caps, &ex),
            &month,
        )?;
    }
    let r = niruai::test_model(client.as_ref());
    if niruai::gate::is_paid(entry) {
        if let Some(c) = r.cost {
            let _ = ledger.record(&month, c, &entry.name, "test");
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests;

//! 1.6.0 ui: ASSIST in the window: Settings > ASSIST and the ASSIST
//! panel (Ctrl+Alt+A). This is the state and the logic, drawn by
//! `panels/assist_page.rs`; it is tested without a window.
//!
//! Off by default: while `settings.enabled` is false nothing here reads
//! the model list, starts a thread or sends anything, and the views are
//! drawn exactly as without ASSIST. Every request is built first and
//! shown in "what will be sent" (the exact text, its size and the cost
//! estimate); only SEND there lets it go, on a thread, through
//! `assist::request` (which refuses on MANUAL and keeps the monthly cap).
//! The model's tool calls go to the engine; a proposal becomes an action
//! card there (`assist::cards`), and the panel shows the engine's cards:
//! A/B (level matched), APPLY into "AI mix N", SKIP, UNDO, USER MIX.
use crate::assist::cards::{self, Card, CardState};
use crate::assist::recipes::{self, Output, Recipe};
use crate::assist::request::{self, Answer};
use crate::assist::tools::{Proposal, ProposedOp};
use crate::assist::wire::{AssistCmd, Inbox};
use crate::assist::{self, AssistSettings, Level, Outgoing, Scope};
use crate::ipc::ToEngine;
use crate::model::Project;
use crate::ops::Op;
use niruai::{Error, Exchange, ModelEntry, ModelList, ProbeReport};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The shipped manual: the help chat answers from it.
pub const MANUAL: &str = include_str!("../../../../docs/NIRUDAW.md");

/// Manual text sent with one help question, at most.
pub const MANUAL_BUDGET: usize = 9000;

/// How long a side of the A/B plays before its loudness counts.
pub const SETTLE: Duration = Duration::from_secs(3);

/// The monthly cap's steps (USD; 0: none).
pub const CAPS: [f64; 8] = [0.0, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];

/// The base of every request's system text.
pub const SYSTEM: &str = "You are ASSIST, the optional helper inside NIRUDAW, a \
digital audio workstation. Answer in English, in short lines. The project is \
given as JSON numbers (track ids, levels in dB, pans -1..1, plugins by slug); \
names are only there when the user allowed them. Read the current values \
first (read_project, measure), then change levels relative to them: use \
change_volume, change_gain, change_send and change_master_volume with \
delta_db, and set_* only for an exact value the user asked for. To change \
the mix, call propose_ops once per change, each with its own short reason \
and schema_version 1; never invent track or slot ids. The user hears every \
change as an A/B before keeping it.";

/// A line of the help chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    You,
    Assist,
    /// What NIRUDAW itself says (sent, applied, an error).
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub who: Who,
    pub text: String,
}

/// The panel's page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Ask,
    Recipes,
    Cards,
}

/// The A/B of one card (kept here: the engine knows nothing of it).
/// B is the card's change applied as one plain undo step, never kept: A
/// takes it back, APPLY takes it back and applies the card for real.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ab {
    pub card: u32,
    /// Hearing B now.
    pub comparing: bool,
    /// Short-term loudness of A (without) and B (with), measured after
    /// `SETTLE` of playing each.
    pub lufs_a: Option<f32>,
    pub lufs_b: Option<f32>,
    /// The master trim B is heard with (level matched), when measured.
    pub trim_db: Option<f32>,
    since: Option<Instant>,
}

/// What a request is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A help question (the chat).
    Ask,
    /// A recipe (its id and output).
    Recipe(String, Output),
}

/// A request built and shown, waiting for SEND or CANCEL.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub entry: ModelEntry,
    pub ex: Exchange,
    pub out: Outgoing,
    pub kind: Kind,
    /// An audio excerpt approved for this one request (audio models
    /// only): its description ("audio excerpt: 12.0 s ...").
    pub audio: Option<String>,
    /// The exact text that leaves the machine (system, then messages).
    pub text: String,
    pub bytes: usize,
}

/// A tool call made for the panel's model (the engine, or a test's own).
pub type ToolFn = Arc<dyn Fn(&str, &Value) -> Result<Value, String> + Send + Sync>;

enum Job {
    Request {
        kind: Kind,
        model: String,
        subscription: bool,
        /// The engine's card count when it was sent (an agent's cards
        /// come through MCP).
        cards_before: usize,
        at: Instant,
        rx: Receiver<Result<Answer, Error>>,
    },
    Test {
        model: String,
        at: Instant,
        rx: Receiver<Result<ProbeReport, Error>>,
    },
    Fetch {
        model: String,
        rx: Receiver<Result<usize, String>>,
    },
}

/// What was spent this calendar month (the ledger, `assist/spend.tsv`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spend {
    pub month: String,
    pub usd: f64,
}

/// What the panel asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Send(ToEngine),
    Op(Op),
    Say(String, bool),
}

fn cmd(c: AssistCmd) -> Out {
    Out::Send(ToEngine::Assist { cmd: c })
}

pub struct AssistUi {
    pub settings: AssistSettings,
    pub models: ModelList,
    pub models_err: Option<String>,
    /// Entries that can be used now (installed agents; API entries).
    pub usable: Vec<bool>,
    pub recipes: Vec<Recipe>,
    pub recipe_errs: Vec<String>,
    loaded: bool,
    pub page: Page,
    pub chat: Vec<Line>,
    pub prepared: Option<Prepared>,
    /// The A/B state of the engine's cards (by card id).
    pub ab: Vec<Ab>,
    /// USER MIX was restored last (the AI MIX button brings it back).
    pub on_user_mix: bool,
    pub spend: Spend,
    job: Option<Job>,
    /// The selected row of the model list (Settings).
    pub sel_model: usize,
    /// The last TEST THIS MODEL or FETCH MODELS result.
    pub test_line: String,
    pub preview_scroll: usize,
    /// The config folder (`$NIRUDAW_CONFIG/assist`), fixed in tests.
    pub dir: PathBuf,
    /// Where the model's tool calls go (None: the running engine).
    pub tool: Option<ToolFn>,
    next_call: u64,
}

impl Default for AssistUi {
    fn default() -> Self {
        Self::new()
    }
}

impl AssistUi {
    /// Off, nothing read (the app calls `load` at start).
    pub fn new() -> AssistUi {
        AssistUi {
            settings: AssistSettings::default(),
            models: ModelList::default(),
            models_err: None,
            usable: Vec::new(),
            recipes: Vec::new(),
            recipe_errs: Vec::new(),
            loaded: false,
            page: Page::Ask,
            chat: Vec::new(),
            prepared: None,
            ab: Vec::new(),
            on_user_mix: false,
            spend: Spend::default(),
            job: None,
            sel_model: 0,
            test_line: String::new(),
            preview_scroll: 0,
            dir: PathBuf::new(),
            tool: None,
            next_call: 1,
        }
    }

    /// settings.json's `assist` (the only thing read while it is off).
    pub fn load(&mut self) {
        self.settings = crate::devices::Settings::load().assist;
        self.dir = assist::dir();
        if self.settings.enabled {
            self.load_lists(None);
        }
    }

    pub fn enabled(&self) -> bool {
        self.settings.enabled
    }

    /// The model list, the recipes and this month's spend (when ASSIST is
    /// turned on or the panel opens).
    pub fn load_lists(&mut self, project_dir: Option<&Path>) {
        let p = self.dir.join("models.toml");
        let list = if p.exists() {
            ModelList::load(&p)
        } else {
            ModelList::parse(assist::DEFAULT_MODELS)
        };
        match list {
            Ok(l) => {
                self.models = l;
                self.models_err = None;
            }
            Err(e) => {
                self.models_err = Some(format!("models.toml: {e}"));
                if self.models.models.is_empty() {
                    self.models = ModelList::parse(assist::DEFAULT_MODELS).unwrap_or_default();
                }
            }
        }
        self.refresh_usable();
        let (r, e) = recipes::load_all(project_dir);
        self.recipes = r;
        self.recipe_errs = e;
        self.refresh_spend();
        self.loaded = true;
    }

    /// This month's spend from the ledger.
    pub fn refresh_spend(&mut self) {
        let month = niruai::ledger::this_month();
        self.spend = Spend {
            usd: niruai::Ledger::open(&self.dir).total(&month),
            month,
        };
    }

    /// Which entries can be used now: an agent program only when it is
    /// installed (file names only, its login is never read).
    pub fn refresh_usable(&mut self) {
        self.usable = self.models.models.iter().map(|m| m.available()).collect();
        self.sel_model = self
            .sel_model
            .min(self.models.models.len().saturating_sub(1));
    }

    /// The entries shown: every API entry, agents only when installed.
    pub fn shown_models(&self) -> Vec<usize> {
        (0..self.models.models.len())
            .filter(|&i| self.usable.get(i).copied().unwrap_or(false))
            .collect()
    }

    /// No API entry has its key file, and an agent program is installed:
    /// that agent (suggested first).
    pub fn agent_suggestion(&self) -> Option<&ModelEntry> {
        let any_key = self
            .models
            .models
            .iter()
            .any(|m| m.provider.api().is_some() && m.has_key(&self.dir));
        if any_key {
            return None;
        }
        self.models
            .models
            .iter()
            .zip(&self.usable)
            .find(|(m, u)| **u && m.provider.is_subscription())
            .map(|(m, _)| m)
    }

    /// The model a task would use now.
    pub fn model_for(&self, task: &str) -> Option<&ModelEntry> {
        self.models.suggest(task, &self.dir)
    }

    // ------------------------------------------------------------ settings

    /// Turn the module on or off (stored in settings.json at once).
    pub fn set_enabled(&mut self, on: bool, project_dir: Option<&Path>) -> Vec<Out> {
        self.settings.enabled = on;
        if on && !self.loaded {
            self.load_lists(project_dir);
        }
        let mut v = Vec::new();
        if !on {
            // Nothing waits or shows once it is off.
            v = self.end_compare();
            self.job = None;
            self.prepared = None;
        }
        v.extend(self.store());
        v
    }

    pub fn set_level(&mut self, l: Level) -> Vec<Out> {
        self.settings.level = l;
        if l == Level::Manual {
            self.prepared = None;
        }
        self.store()
    }

    /// Names, plugin settings or lyrics in or out of every request.
    pub fn toggle_scope(&mut self, s: Scope) -> Vec<Out> {
        if matches!(s, Scope::Numbers | Scope::Audio) {
            return Vec::new();
        }
        if let Some(i) = self.settings.allow.iter().position(|x| *x == s) {
            self.settings.allow.remove(i);
        } else {
            self.settings.allow.push(s);
            self.settings.allow.sort();
        }
        self.store()
    }

    /// The cap one step up or down (`CAPS`).
    pub fn step_cap(&mut self, up: bool) -> Vec<Out> {
        let cur = self.settings.monthly_cap.unwrap_or(0.0);
        let i = CAPS
            .iter()
            .position(|c| (*c - cur).abs() < 1e-9)
            .unwrap_or(0);
        let j = if up {
            (i + 1).min(CAPS.len() - 1)
        } else {
            i.saturating_sub(1)
        };
        self.settings.monthly_cap = (CAPS[j] > 0.0).then_some(CAPS[j]);
        self.store()
    }

    fn store(&mut self) -> Vec<Out> {
        let mut s = crate::devices::Settings::load();
        s.assist = self.settings.clone();
        match s.save() {
            Ok(()) => Vec::new(),
            Err(e) => vec![Out::Say(format!("settings.json: {e}"), true)],
        }
    }

    /// Make entry `name` the default for `task` (models.toml written).
    pub fn set_default(&mut self, task: &str, name: &str) -> Vec<Out> {
        self.models.set_default(task, name);
        let _ = std::fs::create_dir_all(&self.dir);
        match self.models.save(&self.dir.join("models.toml")) {
            Ok(()) => vec![Out::Say(format!("{task}: {name}"), false)],
            Err(e) => vec![Out::Say(format!("models.toml: {e}"), true)],
        }
    }

    /// Use the suggested agent for help, mix and master.
    pub fn use_agent(&mut self) -> Vec<Out> {
        let Some(name) = self.agent_suggestion().map(|m| m.name.clone()) else {
            return Vec::new();
        };
        for t in ["help", "mix", "master"] {
            self.models.set_default(t, &name);
        }
        self.set_default("help", &name)
    }

    // ------------------------------------------------------------ recipes

    /// The file a recipe is edited in: the user's or the project's own;
    /// a built-in one is copied to the user's folder first (it then
    /// replaces the built-in of the same name).
    pub fn recipe_file(&self, i: usize, user_dir: &Path) -> Result<PathBuf, String> {
        let r = self.recipes.get(i).ok_or("no such recipe")?;
        let f = user_dir.join(format!("{}.recipe", r.id));
        if r.source == recipes::Source::Builtin && !f.exists() {
            let text = recipes::BUILTIN
                .iter()
                .find(|(id, _)| *id == r.id)
                .map(|(_, t)| *t)
                .ok_or("the built-in text is missing")?;
            std::fs::create_dir_all(user_dir).map_err(|e| e.to_string())?;
            std::fs::write(&f, text).map_err(|e| e.to_string())?;
        }
        Ok(f)
    }

    /// A new recipe of the user's, from a template: its file.
    pub fn new_recipe(&self, user_dir: &Path) -> Result<PathBuf, String> {
        std::fs::create_dir_all(user_dir).map_err(|e| e.to_string())?;
        let mut n = 1;
        let mut f = user_dir.join("my-recipe.recipe");
        while f.exists() {
            n += 1;
            f = user_dir.join(format!("my-recipe-{n}.recipe"));
        }
        std::fs::write(&f, RECIPE_TEMPLATE).map_err(|e| e.to_string())?;
        Ok(f)
    }

    // ------------------------------------------------------------ requests

    /// Build a request and show it in "what will be sent". Nothing leaves
    /// the machine here.
    pub fn prepare(&mut self, kind: Kind, input: &str, project: &Project) -> Result<(), String> {
        if !self.settings.enabled {
            return Err("ASSIST is off (Settings > ASSIST)".into());
        }
        if self.settings.level == Level::Manual {
            return Err(
                "level MANUAL: ASSIST sends nothing (Settings > ASSIST: STEP or FULL)".into(),
            );
        }
        if self.job.is_some() {
            return Err("ASSIST is waiting for an answer".into());
        }
        let (task, prompt, extra, output) = match &kind {
            Kind::Ask => {
                let q = input.trim();
                if q.is_empty() {
                    return Err("type a question first".into());
                }
                let how = self.recipes.iter().find(|r| r.id == "how-do-i");
                let p = match how {
                    Some(r) => r.fill(&[("question", q)]),
                    None => format!("Answer this question about NIRUDAW: {q}"),
                };
                ("help".to_string(), p, Vec::new(), Output::Answer)
            }
            Kind::Recipe(id, _) => {
                let r = self
                    .recipes
                    .iter()
                    .find(|r| &r.id == id)
                    .ok_or_else(|| format!("no recipe {id}"))?;
                let vars: Vec<(&str, &str)> = r
                    .variables
                    .iter()
                    .map(|v| (v.as_str(), input.trim()))
                    .collect();
                (
                    r.default_task.clone(),
                    r.fill(&vars),
                    r.scope.clone(),
                    r.output,
                )
            }
        };
        let entry = self
            .model_for(&task)
            .cloned()
            .ok_or("no model in the list (Settings > ASSIST)")?;
        let scopes = self.settings.scopes(&extra);
        let out = assist::outgoing(&scopes, project, &entry.caps);
        let mut user = String::new();
        if output == Output::Answer {
            let m = manual_excerpt(&format!("{input} {prompt}"), MANUAL_BUDGET);
            if !m.is_empty() {
                user.push_str("FROM THE NIRUDAW MANUAL:\n");
                user.push_str(&m);
                user.push_str("\n\n");
            }
        }
        user.push_str("THE PROJECT (JSON):\n");
        user.push_str(&out.text);
        user.push_str("\n\n");
        user.push_str(&prompt);
        let mut ex = Exchange::new(&task, SYSTEM).user(&user);
        if output != Output::Answer {
            // Advice reads and measures; actions also propose.
            ex.tools = assist::tools::specs();
        }
        let text = exact_text(&ex);
        let bytes = ex.outgoing_bytes();
        self.preview_scroll = 0;
        self.prepared = Some(Prepared {
            entry,
            ex,
            out,
            kind,
            audio: None,
            text,
            bytes,
        });
        Ok(())
    }

    /// WITH AUDIO EXCERPT in the preview: render a short excerpt of the
    /// mix and attach it to this one request (audio models only), or take
    /// it off again. The preview then shows it and its size.
    pub fn toggle_audio(&mut self, project: &Project, dir: &Path) -> Vec<Out> {
        let Some(p) = self.prepared.as_mut() else {
            return Vec::new();
        };
        if !p.entry.caps.audio_in {
            return vec![Out::Say(format!("{} takes no audio", p.entry.name), true)];
        }
        if p.audio.is_some() {
            for m in p.ex.messages.iter_mut() {
                m.attachments.clear();
            }
            p.audio = None;
        } else {
            // The loop when it is on, else the start (excerpt::render).
            match assist::excerpt::render(project, dir, None, None) {
                Ok(e) => {
                    let what = assist::excerpt::describe(&e);
                    p.ex = std::mem::replace(&mut p.ex, Exchange::new("", ""))
                        .with_audio("audio/wav", e.wav);
                    p.audio = Some(what);
                }
                Err(e) => return vec![Out::Say(format!("audio excerpt: {e}"), true)],
            }
        }
        p.text = exact_text(&p.ex);
        p.bytes = p.ex.outgoing_bytes();
        Vec::new()
    }

    /// The cost estimate of the shown request (None: unknown or a
    /// subscription).
    pub fn estimate(&self) -> Option<f64> {
        let p = self.prepared.as_ref()?;
        if p.entry.provider.is_subscription() {
            return None;
        }
        niruai::chat::estimate_cost(&p.entry.caps, &p.ex)
    }

    /// Why SEND must not go now (the monthly cap), None when it may.
    pub fn blocked(&self) -> Option<String> {
        let p = self.prepared.as_ref()?;
        if !assist::is_paid(&p.entry) {
            return None;
        }
        let cap = self.settings.monthly_cap?;
        let est = self.estimate().unwrap_or(0.0);
        (self.spend.usd + est > cap).then(|| {
            format!(
                "the monthly cap is ${cap:.2}: ${:.2} spent, this would add about ${est:.2}",
                self.spend.usd
            )
        })
    }

    /// SEND: the shown request goes, on a thread. `inbox`: the engine's
    /// cards now.
    pub fn send(&mut self, inbox: &Inbox) -> Vec<Out> {
        if let Some(why) = self.blocked() {
            return vec![Out::Say(why, true)];
        }
        let Some(p) = self.prepared.take() else {
            return Vec::new();
        };
        let (tx, rx) = mpsc::channel();
        let settings = self.settings.clone();
        let entry = p.entry.clone();
        let ex = p.ex.clone();
        let base = self.dir.clone();
        let tool = self.tool.clone();
        std::thread::Builder::new()
            .name("nirudaw-assist".into())
            .spawn(move || {
                let r = request::check(&settings, &entry, &ex).and_then(|()| {
                    let name = entry.name.clone();
                    let mut engine = request::engine_tool(&name);
                    let mut call = |n: &str, a: &Value| match &tool {
                        Some(t) => t(n, a),
                        None => engine(n, a),
                    };
                    request::request_with(
                        &settings,
                        &entry,
                        ex,
                        &niruai::Ledger::open(&base),
                        &mut call,
                        || niruai::client(&entry, &base, &request::panel_mcp_command(&entry.name)),
                    )
                });
                let _ = tx.send(r);
            })
            .ok();
        let what = match &p.kind {
            Kind::Ask => "question".to_string(),
            Kind::Recipe(id, _) => id.clone(),
        };
        self.chat.push(Line {
            who: Who::Note,
            text: format!(
                "sent {what} to {} ({:.1} KB{})",
                p.entry.name,
                p.bytes as f64 / 1024.0,
                if p.audio.is_some() {
                    ", with the audio excerpt"
                } else {
                    ""
                }
            ),
        });
        self.job = Some(Job::Request {
            kind: p.kind,
            model: p.entry.name.clone(),
            subscription: p.entry.provider.is_subscription(),
            cards_before: inbox.cards.len(),
            at: Instant::now(),
            rx,
        });
        Vec::new()
    }

    pub fn cancel(&mut self) {
        if self.prepared.take().is_none() && self.job.take().is_some() {
            self.chat.push(Line {
                who: Who::Note,
                text: "stopped waiting (the answer is ignored)".into(),
            });
        }
    }

    /// Waiting for an answer: what and for how long.
    pub fn waiting(&self) -> Option<(String, Duration)> {
        match self.job.as_ref()? {
            Job::Request { model, at, .. } | Job::Test { model, at, .. } => {
                Some((model.clone(), at.elapsed()))
            }
            Job::Fetch { model, .. } => Some((model.clone(), Duration::ZERO)),
        }
    }

    /// Something to watch (an answer, an A/B measurement): the frame
    /// comes back soon.
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.ab.iter().any(|a| a.since.is_some())
    }

    /// TEST THIS MODEL: a tiny fixed request with nothing from the
    /// project (`assist::test_model`).
    pub fn test_model(&mut self) -> Vec<Out> {
        let Some(e) = self.selected_entry().cloned() else {
            return Vec::new();
        };
        if !self.settings.active() {
            self.test_line = "set the level to STEP or FULL to test (MANUAL sends nothing)".into();
            return Vec::new();
        }
        if self.job.is_some() {
            return Vec::new();
        }
        let (tx, rx) = mpsc::channel();
        let settings = self.settings.clone();
        let entry = e.clone();
        let base = self.dir.clone();
        std::thread::Builder::new()
            .name("nirudaw-assist".into())
            .spawn(move || {
                let _ = tx.send(assist::test_model_in(&settings, &entry, &base));
            })
            .ok();
        self.test_line = format!(
            "testing {} (a fixed one-word test, nothing from the project)...",
            e.name
        );
        self.job = Some(Job::Test {
            model: e.name,
            at: Instant::now(),
            rx,
        });
        Vec::new()
    }

    /// FETCH MODELS: the provider's models added to the list as new
    /// entries (`assist::fetch_models`); the list is read again after.
    pub fn fetch_models(&mut self) -> Vec<Out> {
        let Some(e) = self.selected_entry().cloned() else {
            return Vec::new();
        };
        if self.job.is_some() {
            return Vec::new();
        }
        let (tx, rx) = mpsc::channel();
        let settings = self.settings.clone();
        let base = self.dir.clone();
        let name = e.name.clone();
        std::thread::Builder::new()
            .name("nirudaw-assist".into())
            .spawn(move || {
                let _ = tx.send(assist::fetch_models_in(&settings, &name, &base));
            })
            .ok();
        self.test_line = format!("fetching the model list of {}...", e.name);
        self.job = Some(Job::Fetch { model: e.name, rx });
        Vec::new()
    }

    pub fn selected_entry(&self) -> Option<&ModelEntry> {
        let shown = self.shown_models();
        shown
            .get(self.sel_model.min(shown.len().saturating_sub(1)))
            .and_then(|&i| self.models.models.get(i))
    }

    /// Each frame while busy: an answer arrived, a side of an A/B
    /// settled. True when something changed.
    pub fn poll(
        &mut self,
        project: &Project,
        status: &crate::ipc::Status,
        inbox: &Inbox,
    ) -> (bool, Vec<Out>) {
        let mut changed = false;
        let mut outs = Vec::new();
        if let Some(job) = self.job.take() {
            match job {
                Job::Request {
                    kind,
                    model,
                    subscription,
                    cards_before,
                    at,
                    rx,
                } => match rx.try_recv() {
                    Ok(r) => {
                        outs.extend(self.answer(
                            kind,
                            &model,
                            subscription,
                            at.elapsed(),
                            r,
                            inbox.cards.len() > cards_before,
                        ));
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        self.job = Some(Job::Request {
                            kind,
                            model,
                            subscription,
                            cards_before,
                            at,
                            rx,
                        })
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.chat.push(Line {
                            who: Who::Note,
                            text: format!("{model}: no answer"),
                        });
                        changed = true;
                    }
                },
                Job::Test { model, at, rx } => match rx.try_recv() {
                    Ok(Ok(r)) => {
                        self.test_line = test_text(&model, &r);
                        self.refresh_spend();
                        changed = true;
                    }
                    Ok(Err(e)) => {
                        self.test_line = format!("{model}: {e}");
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => self.job = Some(Job::Test { model, at, rx }),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.test_line = format!("{model}: no answer");
                        changed = true;
                    }
                },
                Job::Fetch { model, rx } => match rx.try_recv() {
                    Ok(Ok(n)) => {
                        self.test_line = if n == 0 {
                            format!("{model}: no new models (the list has them all)")
                        } else {
                            format!(
                                "{model}: {n} new model{} added to the list",
                                if n == 1 { "" } else { "s" }
                            )
                        };
                        let keep = self.selected_entry().map(|m| m.name.clone());
                        self.load_lists(None);
                        if let Some(k) = keep {
                            if let Some(i) = self
                                .shown_models()
                                .iter()
                                .position(|&i| self.models.models[i].name == k)
                            {
                                self.sel_model = i;
                            }
                        }
                        changed = true;
                    }
                    Ok(Err(e)) => {
                        self.test_line = format!("{model}: {e}");
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => self.job = Some(Job::Fetch { model, rx }),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.test_line = format!("{model}: no answer");
                        changed = true;
                    }
                },
            }
        }
        // A/B: the short-term loudness of each side while playing.
        let now = Instant::now();
        let reading = status
            .playing
            .then_some(status.lufs_s)
            .filter(|l| l.is_finite() && *l >= -70.0);
        let mut again = Vec::new();
        for a in self.ab.iter_mut() {
            let Some(since) = a.since else { continue };
            let Some(l) = reading else { continue };
            if now.duration_since(since) < SETTLE {
                continue;
            }
            if a.comparing {
                if a.lufs_b.is_none() && a.trim_db.is_none() {
                    a.lufs_b = Some(l);
                }
            } else if a.lufs_a.is_none() {
                a.lufs_a = Some(l);
            }
            a.since = None;
            changed = true;
            if a.trim_db.is_none() {
                if let (Some(x), Some(y)) = (a.lufs_a, a.lufs_b) {
                    a.trim_db = Some((x - y).clamp(-12.0, 12.0));
                    if a.comparing {
                        again.push(a.card);
                    }
                }
            }
        }
        for id in again {
            // Hear B again, now level matched.
            if let Some(c) = inbox.cards.iter().find(|c| c.id == id) {
                outs.push(Out::Send(ToEngine::UndoSteps { steps: -1 }));
                outs.extend(self.b_side(c, project));
            }
        }
        (changed, outs)
    }

    fn answer(
        &mut self,
        kind: Kind,
        model: &str,
        subscription: bool,
        took: Duration,
        r: Result<Answer, Error>,
        engine_has_new: bool,
    ) -> Vec<Out> {
        let a = match r {
            Ok(a) => a,
            Err(e) => {
                self.chat.push(Line {
                    who: Who::Note,
                    text: format!("{model}: {e}"),
                });
                return Vec::new();
            }
        };
        if !subscription {
            self.refresh_spend();
        }
        let text = a.reply.text.trim().to_string();
        if !text.is_empty() {
            self.chat.push(Line {
                who: Who::Assist,
                text: text.clone(),
            });
        }
        let mut outs = Vec::new();
        let mut n = a
            .steps
            .iter()
            .filter(|s| s.name == "propose_ops" && s.ok)
            .count();
        let tools_used = a.steps.iter().any(|s| s.name == "propose_ops");
        if !tools_used && !engine_has_new {
            // A model that wrote its proposals as text (some agents do):
            // they go to the engine as proposals too, checked the same way.
            for t in json_objects(&text)
                .into_iter()
                .filter(|t| t.contains("\"ops\""))
            {
                let call = self.next_call;
                self.next_call += 1;
                outs.push(cmd(AssistCmd::Tool {
                    call,
                    name: "propose_ops".into(),
                    args: t,
                    source: "assist".into(),
                    model: model.into(),
                }));
                n += 1;
            }
        }
        if n > 0 || engine_has_new {
            self.page = Page::Cards;
            outs.push(cmd(AssistCmd::Cards));
            self.chat.push(Line {
                who: Who::Note,
                text: format!(
                    "{model}: proposed changes are in CARDS ({:.0} s)",
                    took.as_secs_f32()
                ),
            });
        } else if matches!(kind, Kind::Recipe(_, Output::Actions)) {
            self.chat.push(Line {
                who: Who::Note,
                text: format!("{model} proposed no changes"),
            });
        }
        outs
    }

    // ------------------------------------------------------------ cards

    fn ab_of(&mut self, id: u32) -> &mut Ab {
        if let Some(i) = self.ab.iter().position(|a| a.card == id) {
            return &mut self.ab[i];
        }
        self.ab.push(Ab {
            card: id,
            ..Ab::default()
        });
        self.ab.last_mut().expect("just pushed")
    }

    /// The A/B state of card `id`, if it has one.
    pub fn ab_state(&self, id: u32) -> Option<&Ab> {
        self.ab.iter().find(|a| a.card == id)
    }

    /// Card `id` heard as B now.
    pub fn comparing(&self, id: u32) -> bool {
        self.ab_state(id).is_some_and(|a| a.comparing)
    }

    /// B: the card's change (with the level-matching master trim once it
    /// is measured) as one plain step.
    fn b_side(&mut self, c: &Card, project: &Project) -> Vec<Out> {
        let trim = self.ab_state(c.id).and_then(|a| a.trim_db);
        let mut p: Proposal = c.proposal.clone();
        if let Some(t) = trim.filter(|t| t.abs() >= 0.05) {
            p.ops.push(ProposedOp::ChangeMasterVolume { delta_db: t });
        }
        match cards::resolve(&p, project) {
            Ok((ops, _)) => {
                let a = self.ab_of(c.id);
                a.comparing = true;
                a.since = Some(Instant::now());
                vec![Out::Op(Op::Batch { ops })]
            }
            Err(e) => vec![Out::Say(format!("A/B: {}", e.join("; ")), true)],
        }
    }

    /// A/B on card `id`: hear B (its change) or A (without). Only for a
    /// pending card; any other card heard as B goes back to A first.
    pub fn ab(&mut self, id: u32, inbox: &Inbox, project: &Project) -> Vec<Out> {
        let Some(c) = inbox.cards.iter().find(|c| c.id == id).cloned() else {
            return Vec::new();
        };
        if c.state != CardState::Pending {
            return Vec::new();
        }
        if self.comparing(id) {
            let a = self.ab_of(id);
            a.comparing = false;
            a.since = Some(Instant::now());
            return vec![Out::Send(ToEngine::UndoSteps { steps: -1 })];
        }
        let mut v = self.end_compare();
        if self.ab_state(id).is_none_or(|a| a.lufs_a.is_none()) {
            // A is measured first when it has not been yet.
            let a = self.ab_of(id);
            a.since = Some(Instant::now());
        }
        v.extend(self.b_side(&c, project));
        v
    }

    /// APPLY card `id` into the AI version (the engine keeps the user's
    /// mix first): one undo step. A B being heard is taken back first, so
    /// its level match does not stay.
    pub fn apply(&mut self, id: u32) -> Vec<Out> {
        let mut v = self.end_compare();
        v.push(cmd(AssistCmd::Apply { card: id }));
        self.on_user_mix = false;
        v
    }

    /// FULL: every pending card into "AI mix N", in order.
    pub fn apply_all(&mut self) -> Vec<Out> {
        if self.settings.level != Level::Full {
            return Vec::new();
        }
        let mut v = self.end_compare();
        v.push(cmd(AssistCmd::ApplyAll));
        self.on_user_mix = false;
        v
    }

    /// SKIP: turn the card down.
    pub fn skip(&mut self, id: u32) -> Vec<Out> {
        let mut v = Vec::new();
        if self.comparing(id) {
            v = self.end_compare();
        }
        v.push(cmd(AssistCmd::Dismiss { card: id }));
        v
    }

    /// UNDO an applied card (the engine undoes it only while it is the
    /// newest step; Ctrl+Z and Ctrl+Shift+Z move cards too).
    pub fn undo(&mut self, id: u32) -> Vec<Out> {
        vec![cmd(AssistCmd::Undo { card: id })]
    }

    /// USER MIX: back to the mix kept before the first card (an undo
    /// step itself).
    pub fn user_mix(&mut self) -> Vec<Out> {
        let mut v = self.end_compare();
        v.push(cmd(AssistCmd::UserMix));
        self.on_user_mix = true;
        v
    }

    /// AI MIX: back to the newest file of the AI version after USER MIX.
    pub fn ai_mix(&mut self, inbox: &Inbox) -> Vec<Out> {
        let file = inbox
            .cards
            .iter()
            .filter(|c| c.state == CardState::Applied)
            .filter_map(|c| c.version.clone())
            .max();
        match file {
            Some(f) => {
                self.on_user_mix = false;
                vec![Out::Send(ToEngine::RestoreVersion { file: f })]
            }
            None => Vec::new(),
        }
    }

    /// The panel closes (or another card is heard): a card heard as B
    /// goes back to A.
    pub fn end_compare(&mut self) -> Vec<Out> {
        let mut v = Vec::new();
        for a in self.ab.iter_mut() {
            if a.comparing {
                v.push(Out::Send(ToEngine::UndoSteps { steps: -1 }));
                a.comparing = false;
                a.since = None;
            }
        }
        v
    }
}

/// The template of a new recipe.
pub const RECIPE_TEMPLATE: &str = "name = \"My recipe\"
scope = \"numbers\"     # add names, plugin_settings, lyrics to send more
task = \"mix\"          # help, mix or master: which default model answers
output = \"actions\"    # answer, advice or actions (cards)
variables = \"goal\"
---
You are a mixing engineer helping with a song in NIRUDAW. Use read_project
and measure to see the mix. Propose the changes that help most with
propose_ops, each with a short reason.
The user's goal: {goal}
";

/// TEST THIS MODEL's result in one line.
pub fn test_text(model: &str, r: &ProbeReport) -> String {
    if !r.ok {
        return format!("{model}: failed: {}", r.reply);
    }
    let tools = match r.tools_ok {
        Some(true) => ", tools work",
        Some(false) => ", but it made no tool call",
        None => "",
    };
    let cost = r.cost.map(|c| format!(", ${c:.4}")).unwrap_or_default();
    format!(
        "{model}: OK in {:.1} s{tools} ({} in / {} out tokens{cost}): {:?}",
        r.millis as f64 / 1000.0,
        r.input_tokens,
        r.output_tokens,
        r.reply.trim().chars().take(40).collect::<String>()
    )
}

/// What a card's re-measurement says, in one line ("-1.2 LU, peak -0.8
/// dB, masking DRONE/LEAD 6.0 > 2.1 dB").
pub fn change_text(c: &Card, project: &Project) -> Option<String> {
    let ch = c.change.as_ref()?;
    let f = |k: &str| ch.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let mut s = format!("{:+.1} LU, peak {:+.1} dB", f("lufs"), f("true_peak"));
    let worst = ch.get("masking").and_then(Value::as_array).and_then(|m| {
        m.iter().max_by(|a, b| {
            let d = |v: &Value| {
                v.get("before").and_then(Value::as_f64).unwrap_or(0.0)
                    - v.get("after").and_then(Value::as_f64).unwrap_or(0.0)
            };
            d(a).total_cmp(&d(b))
        })
    });
    if let Some(m) = worst {
        let g = |k: &str| m.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let name = |k: &str| {
            let id = m.get(k).and_then(Value::as_u64).unwrap_or(0) as u32;
            project
                .track(id)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| format!("track {id}"))
        };
        s.push_str(&format!(
            ", masking {}/{} {:.1} > {:.1} dB",
            name("a"),
            name("b"),
            g("before"),
            g("after")
        ));
    }
    Some(s)
}

/// The text a request sends, as the preview shows it.
pub fn exact_text(ex: &Exchange) -> String {
    let mut s = format!("SYSTEM:\n{}\n", ex.system);
    for m in &ex.messages {
        s.push_str(&format!(
            "\n{}:\n{}\n",
            m.role.name().to_uppercase(),
            m.content
        ));
        for a in &m.attachments {
            s.push_str(&format!(
                "[ATTACHED: {}, {:.1} KB, approved for this request only]\n",
                a.mime,
                a.data.len() as f64 / 1024.0
            ));
        }
    }
    if !ex.tools.is_empty() {
        s.push_str("\nTOOLS OFFERED: ");
        s.push_str(
            &ex.tools
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        );
        s.push('\n');
    }
    s
}

/// Balanced `{...}` blocks in a text (outside strings).
fn json_objects(text: &str) -> Vec<String> {
    let mut v = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{' {
            let (mut depth, mut j, mut in_str, mut esc) = (0i32, i, false, false);
            while j < b.len() {
                let ch = b[j];
                if in_str {
                    if esc {
                        esc = false;
                    } else if ch == b'\\' {
                        esc = true;
                    } else if ch == b'"' {
                        in_str = false;
                    }
                } else if ch == b'"' {
                    in_str = true;
                } else if ch == b'{' {
                    depth += 1;
                } else if ch == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            if depth == 0 && j < b.len() {
                v.push(text[i..=j].to_string());
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    v
}

/// The manual's sections that best match a question, up to `budget`
/// bytes (whole sections, best first).
pub fn manual_excerpt(question: &str, budget: usize) -> String {
    const STOP: &[&str] = &[
        "the", "and", "how", "what", "can", "does", "with", "for", "this", "that", "into", "from",
        "when", "where", "which", "about", "nirudaw", "answer", "question", "using", "give",
        "keys", "menu", "rows", "use", "step", "short", "lines", "current", "project", "manual",
        "its",
    ];
    let words: Vec<String> = question
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !STOP.contains(w))
        .map(str::to_string)
        .collect();
    if words.is_empty() {
        return String::new();
    }
    // Sections: a "## " or "### " heading and the text up to the next.
    let mut secs: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    let mut pos = 0;
    for line in MANUAL.split_inclusive('\n') {
        if line.starts_with("## ") || line.starts_with("### ") {
            if let Some(s) = start {
                secs.push((s, pos));
            }
            start = Some(pos);
        }
        pos += line.len();
    }
    if let Some(s) = start {
        secs.push((s, MANUAL.len()));
    }
    let lower: Vec<String> = secs
        .iter()
        .map(|(a, b)| MANUAL[*a..*b].to_lowercase())
        .collect();
    // A word few sections have says more ("punch" over "loop").
    let weight: Vec<f32> = words
        .iter()
        .map(|w| {
            let df = lower.iter().filter(|t| t.contains(w.as_str())).count() as f32;
            ((lower.len() as f32 + 1.0) / (df + 1.0)).ln().max(0.1)
        })
        .collect();
    let mut scored: Vec<(f32, usize, usize)> = secs
        .into_iter()
        .zip(&lower)
        .map(|((a, b), t)| {
            let head = t.lines().next().unwrap_or("").to_string();
            let mut s = 0.0;
            for (w, k) in words.iter().zip(&weight) {
                let n = t.matches(w.as_str()).count() as f32;
                s += k * (n.min(8.0) + if head.contains(w.as_str()) { 6.0 } else { 0.0 });
            }
            (s / ((b - a) as f32 / 2000.0).max(1.0).sqrt(), a, b)
        })
        .filter(|(s, _, _)| *s > 0.0)
        .collect();
    scored.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut out = String::new();
    for (_, a, b) in scored {
        let sec = &MANUAL[a..b];
        if out.len() + sec.len() > budget {
            if out.is_empty() {
                let mut cut = budget.min(sec.len());
                while !sec.is_char_boundary(cut) {
                    cut -= 1;
                }
                out.push_str(&sec[..cut]);
            }
            continue;
        }
        out.push_str(sec);
    }
    out
}

#[cfg(test)]
#[path = "assist_ui_tests.rs"]
mod tests;

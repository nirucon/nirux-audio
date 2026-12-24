//! 1.6.0 ui: ASSIST in the window: Settings > ASSIST and the ASSIST
//! panel (Ctrl+Alt+A). This is the state and the logic, drawn by
//! `panels/assist_page.rs`; it is tested without a window.
//!
//! Off by default: while `settings.enabled` is false nothing here reads
//! the model list, starts a thread or sends anything, and the views are
//! drawn exactly as without ASSIST. Every request is built first and
//! shown in "what will be sent" (the exact text, its size and the cost
//! estimate); only SEND there lets it go, through `assist::send` (which
//! refuses on MANUAL). Answers that propose changes become action cards:
//! each is applied on its own (STEP) or all at once into "AI mix N"
//! (FULL), as one undo step, after the mix before it is kept as a version.
use crate::assist::recipes::{self, Output, Recipe};
use crate::assist::tools::{Planned, Proposal, ProposedOp};
use crate::assist::{self, AssistSettings, Level, Outgoing, Scope};
use crate::ipc::{ParamGesture, ToEngine};
use crate::model::Project;
use crate::ops::Op;
use niruai::{Error, Exchange, ModelEntry, ModelList, Provider, Reply};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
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
names are only there when the user allowed them. To change the mix, call \
propose_ops once per change, each with its own short reason and \
schema_version 1; never invent track or slot ids. The user hears every \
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardState {
    Proposed,
    /// Heard as B (applied for the comparison, not kept yet).
    Comparing,
    Applied,
    Skipped,
}

/// Loudness at one moment (from the engine's meters).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub lufs_s: f32,
    pub true_peak: f32,
}

/// One proposed change, with its reason.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub reason: String,
    pub ops: Vec<ProposedOp>,
    pub planned: Vec<Planned>,
    /// Why it cannot be applied (empty: it can).
    pub problems: Vec<String>,
    pub state: CardState,
    /// A/B: short-term loudness of A (without) and B (with), measured
    /// after `SETTLE` of playing each.
    pub lufs_a: Option<f32>,
    pub lufs_b: Option<f32>,
    /// The master trim B is heard with (level matched), when measured.
    pub trim_db: Option<f32>,
    /// Undo steps the change took when applied (ops batch + parameters).
    pub steps: i32,
    /// Before and after applying (re-measured `SETTLE` later).
    pub before: Option<Reading>,
    pub after: Option<Reading>,
    /// Applied with the others into an AI mix (FULL): undone together.
    pub in_mix: bool,
    since: Option<Instant>,
}

impl Card {
    pub fn new(reason: &str, ops: Vec<ProposedOp>, project: &Project) -> Card {
        let p = Proposal {
            schema_version: niruai::SCHEMA_VERSION,
            reason: reason.to_string(),
            ops: ops.clone(),
        };
        let (planned, problems) = match p.plan(project) {
            Ok(v) => (v, Vec::new()),
            Err(e) => (Vec::new(), e),
        };
        Card {
            reason: reason.trim().to_string(),
            ops,
            planned,
            problems,
            state: CardState::Proposed,
            lufs_a: None,
            lufs_b: None,
            trim_db: None,
            steps: 0,
            before: None,
            after: None,
            in_mix: false,
            since: None,
        }
    }

    pub fn can_apply(&self) -> bool {
        self.problems.is_empty() && !self.planned.is_empty()
    }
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
    /// Audio excerpts approved for this one request (audio models only).
    pub audio: bool,
    /// The exact text that leaves the machine (system, then messages).
    pub text: String,
    pub bytes: usize,
}

enum Job {
    Request {
        kind: Kind,
        model: String,
        subscription: bool,
        est: Option<f64>,
        at: Instant,
        rx: Receiver<Result<Reply, Error>>,
    },
    Test {
        model: String,
        at: Instant,
        rx: Receiver<Result<Reply, Error>>,
    },
    Fetch {
        model: String,
        rx: Receiver<Result<Vec<String>, String>>,
    },
}

/// What was spent this calendar month (`assist/spend.txt`: "YYYY-MM USD").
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
    pub cards: Vec<Card>,
    /// The next "AI mix N".
    pub mix_n: u32,
    /// The mix before these cards is kept as a version already.
    pub kept: bool,
    /// The undo steps of the last AI mix (FULL).
    pub mix_steps: Option<i32>,
    pub spend: Spend,
    job: Option<Job>,
    /// The selected row of the model list (Settings).
    pub sel_model: usize,
    /// The last TEST THIS MODEL or FETCH MODELS result.
    pub test_line: String,
    pub preview_scroll: usize,
    /// The config folder (`$NIRUDAW_CONFIG/assist`), fixed in tests.
    pub dir: PathBuf,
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
            cards: Vec::new(),
            mix_n: 1,
            kept: false,
            mix_steps: None,
            spend: Spend::default(),
            job: None,
            sel_model: 0,
            test_line: String::new(),
            preview_scroll: 0,
            dir: PathBuf::new(),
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
        self.spend = read_spend(&self.dir, &month_now());
        self.loaded = true;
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
        if !on {
            // Nothing waits or shows once it is off.
            self.job = None;
            self.prepared = None;
        }
        self.store()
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
        if output == Output::Actions {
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
            audio: false,
            text,
            bytes,
        });
        Ok(())
    }

    /// The cost estimate of the shown request (None: unknown or a
    /// subscription).
    pub fn estimate(&self) -> Option<f64> {
        let p = self.prepared.as_ref()?;
        if p.entry.provider.is_subscription() {
            return None;
        }
        p.entry.caps.cost(niruai::Usage {
            input_tokens: (p.bytes / 4) as u32,
            output_tokens: p.ex.budget.max_output_tokens / 4,
        })
    }

    /// Why SEND must not go now (the monthly cap), None when it may.
    pub fn blocked(&self) -> Option<String> {
        let p = self.prepared.as_ref()?;
        if p.entry.provider.is_subscription() {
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

    /// SEND: the shown request goes, on a thread.
    pub fn send(&mut self) -> Vec<Out> {
        if let Some(why) = self.blocked() {
            return vec![Out::Say(why, true)];
        }
        let est = self.estimate();
        let Some(p) = self.prepared.take() else {
            return Vec::new();
        };
        let (tx, rx) = mpsc::channel();
        let settings = self.settings.clone();
        let entry = p.entry.clone();
        let ex = p.ex.clone();
        std::thread::Builder::new()
            .name("nirudaw-assist".into())
            .spawn(move || {
                let _ = tx.send(assist::send(&settings, &entry, &ex));
            })
            .ok();
        let what = match &p.kind {
            Kind::Ask => "question".to_string(),
            Kind::Recipe(id, _) => id.clone(),
        };
        self.chat.push(Line {
            who: Who::Note,
            text: format!(
                "sent {what} to {} ({:.1} KB)",
                p.entry.name,
                p.bytes as f64 / 1024.0
            ),
        });
        self.job = Some(Job::Request {
            kind: p.kind,
            model: p.entry.name.clone(),
            subscription: p.entry.provider.is_subscription(),
            est,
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
        self.job.is_some()
            || self.cards.iter().any(|c| {
                c.since.is_some() && (c.state == CardState::Comparing || c.after.is_none())
            })
    }

    /// TEST THIS MODEL: a tiny request with nothing from the project.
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
        let ex = Exchange::new("help", "Reply with the single word OK.")
            .user("A test from NIRUDAW ASSIST: reply OK.");
        let (tx, rx) = mpsc::channel();
        let settings = self.settings.clone();
        let entry = e.clone();
        std::thread::Builder::new()
            .name("nirudaw-assist".into())
            .spawn(move || {
                let _ = tx.send(assist::send(&settings, &entry, &ex));
            })
            .ok();
        self.test_line = format!("testing {} (sends only: reply OK)...", e.name);
        self.job = Some(Job::Test {
            model: e.name,
            at: Instant::now(),
            rx,
        });
        Vec::new()
    }

    /// FETCH MODELS: the provider's own list of model ids.
    pub fn fetch_models(&mut self) -> Vec<Out> {
        let Some(e) = self.selected_entry().cloned() else {
            return Vec::new();
        };
        if self.job.is_some() {
            return Vec::new();
        }
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("nirudaw-assist".into())
            .spawn(move || {
                let _ = tx.send(fetch_model_ids(&e));
            })
            .ok();
        self.test_line = "fetching the model list...".into();
        self.job = Some(Job::Fetch {
            model: self
                .selected_entry()
                .map(|m| m.name.clone())
                .unwrap_or_default(),
            rx,
        });
        Vec::new()
    }

    pub fn selected_entry(&self) -> Option<&ModelEntry> {
        let shown = self.shown_models();
        shown
            .get(self.sel_model.min(shown.len().saturating_sub(1)))
            .and_then(|&i| self.models.models.get(i))
    }

    /// Each frame while busy: an answer arrived, a side of an A/B settled,
    /// a change was re-measured. True when something changed.
    pub fn poll(&mut self, project: &Project, status: &crate::ipc::Status) -> (bool, Vec<Out>) {
        let mut changed = false;
        let mut outs = Vec::new();
        if let Some(job) = self.job.take() {
            match job {
                Job::Request {
                    kind,
                    model,
                    subscription,
                    est,
                    at,
                    rx,
                } => match rx.try_recv() {
                    Ok(r) => {
                        self.answer(kind, &model, subscription, est, at.elapsed(), r, project);
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        self.job = Some(Job::Request {
                            kind,
                            model,
                            subscription,
                            est,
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
                        self.test_line = format!(
                            "{model} answered {:?} in {:.1} s",
                            r.text.trim().chars().take(40).collect::<String>(),
                            at.elapsed().as_secs_f32()
                        );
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
                    Ok(Ok(ids)) => {
                        self.test_line = if ids.is_empty() {
                            format!("{model}: the provider listed no models")
                        } else {
                            format!(
                                "{model}: {} models: {}{}",
                                ids.len(),
                                ids.iter().take(6).cloned().collect::<Vec<_>>().join(", "),
                                if ids.len() > 6 { ", ..." } else { "" }
                            )
                        };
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
        // A/B and re-measuring: the short-term loudness while playing.
        let now = Instant::now();
        let reading = status.playing.then_some(Reading {
            lufs_s: status.lufs_s,
            true_peak: status.true_peak,
        });
        for i in 0..self.cards.len() {
            let c = &mut self.cards[i];
            let Some(since) = c.since else { continue };
            let Some(r) = reading else { continue };
            if now.duration_since(since) < SETTLE || !r.lufs_s.is_finite() || r.lufs_s < -70.0 {
                continue;
            }
            match c.state {
                CardState::Comparing if c.lufs_b.is_none() && c.trim_db.is_none() => {
                    c.lufs_b = Some(r.lufs_s);
                    changed = true;
                }
                CardState::Proposed if c.lufs_a.is_none() => {
                    c.lufs_a = Some(r.lufs_s);
                    c.since = None;
                    changed = true;
                }
                CardState::Applied if c.after.is_none() => {
                    c.after = Some(r);
                    c.since = None;
                    changed = true;
                }
                _ => {}
            }
            if c.trim_db.is_none() {
                if let (Some(a), Some(b)) = (c.lufs_a, c.lufs_b) {
                    c.trim_db = Some((a - b).clamp(-12.0, 12.0));
                    if c.state == CardState::Comparing {
                        // Hear B again, now level matched.
                        outs.extend(self.ab_apply(i, project, true));
                    }
                    changed = true;
                }
            }
        }
        (changed, outs)
    }

    #[allow(clippy::too_many_arguments)]
    fn answer(
        &mut self,
        kind: Kind,
        model: &str,
        subscription: bool,
        est: Option<f64>,
        took: Duration,
        r: Result<Reply, Error>,
        project: &Project,
    ) {
        let reply = match r {
            Ok(r) => r,
            Err(e) => {
                self.chat.push(Line {
                    who: Who::Note,
                    text: format!("{model}: {e}"),
                });
                return;
            }
        };
        if !subscription {
            let cost = reply.cost.or(est).unwrap_or(0.0);
            if cost > 0.0 {
                self.spend = read_spend(&self.dir, &month_now());
                self.spend.usd += cost;
                let _ = write_spend(&self.dir, &self.spend);
            }
        }
        if !reply.text.trim().is_empty() {
            self.chat.push(Line {
                who: Who::Assist,
                text: reply.text.trim().to_string(),
            });
        }
        let found = cards_from(&reply, project);
        let n = found.len();
        if n > 0 {
            self.cards = found;
            self.kept = false;
            self.page = Page::Cards;
            self.chat.push(Line {
                who: Who::Note,
                text: format!(
                    "{model}: {n} proposed change{} in CARDS ({:.0} s)",
                    if n == 1 { "" } else { "s" },
                    took.as_secs_f32()
                ),
            });
        } else if matches!(kind, Kind::Recipe(_, Output::Actions)) {
            self.chat.push(Line {
                who: Who::Note,
                text: format!("{model} proposed no changes"),
            });
        }
    }

    // ------------------------------------------------------------ cards

    /// The ops and parameter messages of card `i` (with the A/B trim).
    fn card_outs(&self, i: usize, project: &Project, trim: bool) -> (Vec<Out>, i32) {
        let c = &self.cards[i];
        let mut ops: Vec<Op> = Vec::new();
        let mut params = Vec::new();
        for p in &c.planned {
            match p {
                Planned::Op(op) => ops.push((**op).clone()),
                Planned::Param { slot, key, value } => params.push(Out::Send(ToEngine::SetParam {
                    slot: *slot,
                    param: key.clone(),
                    value: *value,
                    gesture: ParamGesture::Single,
                })),
            }
        }
        if trim {
            if let Some(t) = c.trim_db.filter(|t| t.abs() >= 0.05) {
                let base = c
                    .ops
                    .iter()
                    .rev()
                    .find_map(|o| match o {
                        ProposedOp::SetMasterVolume { db } => Some(*db),
                        _ => None,
                    })
                    .unwrap_or(project.master.volume_db);
                if let Planned::Op(op) =
                    (ProposedOp::SetMasterVolume { db: base + t }).plan(project)
                {
                    ops.push(*op);
                }
            }
        }
        let mut v = Vec::new();
        let mut steps = params.len() as i32;
        if !ops.is_empty() {
            v.push(Out::Op(Op::Batch { ops }));
            steps += 1;
        }
        v.extend(params);
        (v, steps)
    }

    fn reading(status: &crate::ipc::Status) -> Option<Reading> {
        status.playing.then_some(Reading {
            lufs_s: status.lufs_s,
            true_peak: status.true_peak,
        })
    }

    /// The mix before the first applied change is kept as a version.
    fn keep_version(&mut self, v: &mut Vec<Out>) {
        if !self.kept {
            v.push(Out::Send(ToEngine::Save));
            self.kept = true;
        }
    }

    /// APPLY card `i` (STEP and FULL): one undo step (plus one per plugin
    /// parameter).
    pub fn apply(&mut self, i: usize, project: &Project, status: &crate::ipc::Status) -> Vec<Out> {
        let Some(c) = self.cards.get(i) else {
            return Vec::new();
        };
        if !c.can_apply() || c.state == CardState::Applied {
            return Vec::new();
        }
        let mut v = Vec::new();
        if c.state == CardState::Comparing {
            // Heard as B: take the comparison's steps back first (its
            // level match must not stay).
            v.push(Out::Send(ToEngine::UndoSteps { steps: -c.steps }));
        }
        self.keep_version(&mut v);
        let (outs, steps) = self.card_outs(i, project, false);
        v.extend(outs);
        let c = &mut self.cards[i];
        c.steps = steps;
        c.state = CardState::Applied;
        c.before = Self::reading(status).or(c.before);
        c.after = None;
        c.since = Some(Instant::now());
        v
    }

    /// FULL: every card that can be applied, as one step into "AI mix N".
    pub fn apply_all(&mut self, project: &Project, status: &crate::ipc::Status) -> Vec<Out> {
        if self.settings.level != Level::Full {
            return Vec::new();
        }
        let mut v = Vec::new();
        let mut ops = Vec::new();
        let mut params = Vec::new();
        let mut n = 0;
        for i in 0..self.cards.len() {
            let c = &self.cards[i];
            if !c.can_apply() || c.state == CardState::Applied || c.state == CardState::Skipped {
                continue;
            }
            if c.state == CardState::Comparing {
                v.push(Out::Send(ToEngine::UndoSteps { steps: -c.steps }));
            }
            for o in self.card_outs(i, project, false).0 {
                match o {
                    Out::Op(Op::Batch { ops: b }) => ops.extend(b),
                    other => params.push(other),
                }
            }
            n += 1;
        }
        if n == 0 {
            return v;
        }
        self.keep_version(&mut v);
        let steps = params.len() as i32 + i32::from(!ops.is_empty());
        if !ops.is_empty() {
            v.push(Out::Op(Op::Batch { ops }));
        }
        v.extend(params);
        let before = Self::reading(status);
        for c in self.cards.iter_mut() {
            if c.can_apply() && matches!(c.state, CardState::Proposed | CardState::Comparing) {
                c.state = CardState::Applied;
                c.in_mix = true;
                c.steps = 0;
                c.before = before;
                c.after = None;
                c.since = Some(Instant::now());
            }
        }
        self.mix_steps = Some(steps);
        let label = format!("AI mix {}", self.mix_n);
        self.mix_n += 1;
        self.chat.push(Line {
            who: Who::Note,
            text: format!(
                "{label}: {n} change{} applied as one undo step; the mix before it is kept in VERSIONS",
                if n == 1 { "" } else { "s" }
            ),
        });
        v.push(Out::Say(
            format!("{label} applied (Ctrl+Z undoes it)"),
            false,
        ));
        v
    }

    pub fn skip(&mut self, i: usize) -> Vec<Out> {
        let mut v = Vec::new();
        if let Some(c) = self.cards.get_mut(i) {
            if c.state == CardState::Comparing {
                v.push(Out::Send(ToEngine::UndoSteps { steps: -c.steps }));
            }
            if c.state != CardState::Applied {
                c.state = CardState::Skipped;
                c.since = None;
            }
        }
        v
    }

    /// UNDO an applied card (its own steps; FULL: the whole AI mix).
    pub fn undo(&mut self, i: usize) -> Vec<Out> {
        if self.cards.get(i).is_some_and(|c| c.in_mix) {
            // An AI mix: its cards go back together, in one undo.
            let steps = self.mix_steps.take().unwrap_or(1).max(1);
            for c in self.cards.iter_mut().filter(|c| c.in_mix) {
                c.state = CardState::Proposed;
                c.in_mix = false;
                c.steps = 0;
                c.since = None;
            }
            return vec![Out::Send(ToEngine::UndoSteps { steps: -steps })];
        }
        let Some(c) = self.cards.get_mut(i) else {
            return Vec::new();
        };
        if c.state != CardState::Applied {
            return Vec::new();
        }
        let steps = c.steps.max(1);
        c.state = CardState::Proposed;
        c.steps = 0;
        c.since = None;
        vec![Out::Send(ToEngine::UndoSteps { steps: -steps })]
    }

    /// A/B: hear card `i` (B) or the mix without it (A). B is level
    /// matched once both sides were measured while playing.
    pub fn ab(&mut self, i: usize, project: &Project) -> Vec<Out> {
        let Some(c) = self.cards.get(i) else {
            return Vec::new();
        };
        if !c.can_apply() {
            return Vec::new();
        }
        match c.state {
            CardState::Proposed | CardState::Skipped => {
                // Any other card heard as B goes back to A first.
                let mut v = Vec::new();
                for j in 0..self.cards.len() {
                    if j != i && self.cards[j].state == CardState::Comparing {
                        v.push(Out::Send(ToEngine::UndoSteps {
                            steps: -self.cards[j].steps,
                        }));
                        self.cards[j].state = CardState::Proposed;
                        self.cards[j].since = None;
                    }
                }
                v.extend(self.ab_apply(i, project, false));
                v
            }
            CardState::Comparing => {
                let c = &mut self.cards[i];
                c.state = CardState::Proposed;
                c.since = Some(Instant::now());
                vec![Out::Send(ToEngine::UndoSteps { steps: -c.steps })]
            }
            CardState::Applied => Vec::new(),
        }
    }

    /// Hear B (again when `again`: the trim was just measured).
    fn ab_apply(&mut self, i: usize, project: &Project, again: bool) -> Vec<Out> {
        let mut v = Vec::new();
        if again {
            v.push(Out::Send(ToEngine::UndoSteps {
                steps: -self.cards[i].steps,
            }));
        }
        let (outs, steps) = self.card_outs(i, project, true);
        v.extend(outs);
        let c = &mut self.cards[i];
        c.steps = steps;
        c.state = CardState::Comparing;
        c.since = Some(Instant::now());
        v
    }

    /// The panel closes: a card heard as B goes back to A.
    pub fn end_compare(&mut self) -> Vec<Out> {
        let mut v = Vec::new();
        for c in self.cards.iter_mut() {
            if c.state == CardState::Comparing {
                v.push(Out::Send(ToEngine::UndoSteps { steps: -c.steps }));
                c.state = CardState::Proposed;
                c.since = None;
            }
        }
        v
    }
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

/// Action cards from an answer: each `propose_ops` call is a card; an
/// answer in text with a proposal in it (agent programs) also counts.
pub fn cards_from(reply: &Reply, project: &Project) -> Vec<Card> {
    let mut props: Vec<Result<Proposal, String>> = reply
        .tool_calls
        .iter()
        .filter(|c| c.name == "propose_ops")
        .map(|c| Proposal::parse(&c.arguments.to_json()))
        .collect();
    if props.is_empty() {
        props = json_objects(&reply.text)
            .into_iter()
            .filter(|t| t.contains("\"ops\""))
            .map(|t| Proposal::parse(&t))
            .collect();
    }
    let mut cards = Vec::new();
    for p in props {
        match p {
            Ok(p) => {
                // One op per card when a proposal holds many unrelated
                // changes is the model's choice; keep its grouping.
                cards.push(Card::new(&p.reason, p.ops, project));
            }
            Err(e) => {
                let mut c = Card::new("A proposal that could not be read", Vec::new(), project);
                c.problems = vec![e];
                cards.push(c);
            }
        }
    }
    cards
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

/// A change in words, for the card (local only: names are never sent
/// from here).
pub fn describe(op: &ProposedOp, project: &Project) -> String {
    let tname = |id: u32| {
        if id == 0 {
            "Master".to_string()
        } else {
            project
                .track(id)
                .map(|t| {
                    if t.name.is_empty() {
                        format!("track {id}")
                    } else {
                        t.name.clone()
                    }
                })
                .unwrap_or_else(|| format!("track {id}"))
        }
    };
    let slot_name = |slot: u32| {
        for t in &project.tracks {
            if let Some(s) = t.slots().find(|s| s.id == slot) {
                return format!("{} on {}", s.plugin.to_uppercase(), tname(t.id));
            }
        }
        if let Some(s) = project.master.fx.iter().find(|s| s.id == slot) {
            return format!("{} on Master", s.plugin.to_uppercase());
        }
        format!("plugin {slot}")
    };
    match op {
        ProposedOp::SetVolume { track, db } => format!("{}: volume {db:+.1} dB", tname(*track)),
        ProposedOp::SetGain { track, db } => format!("{}: gain {db:+.1} dB", tname(*track)),
        ProposedOp::SetPan { track, pan } => {
            let p = (pan * 100.0).round();
            let side = if p < 0.0 {
                format!("{}L", -p)
            } else if p > 0.0 {
                format!("{p}R")
            } else {
                "centre".into()
            };
            format!("{}: pan {side}", tname(*track))
        }
        ProposedOp::SetMute { track, on } => {
            format!("{}: {}", tname(*track), if *on { "mute" } else { "unmute" })
        }
        ProposedOp::SetPhase { track, on } => format!(
            "{}: phase {}",
            tname(*track),
            if *on { "inverted" } else { "normal" }
        ),
        ProposedOp::AddPlugin { track, plugin, .. } => {
            format!("{}: add {}", tname(*track), plugin.to_uppercase())
        }
        ProposedOp::BypassPlugin { slot, on } => format!(
            "{}: {}",
            slot_name(*slot),
            if *on { "bypass" } else { "on again" }
        ),
        ProposedOp::RemovePlugin { slot } => format!("{}: remove", slot_name(*slot)),
        ProposedOp::SetPluginParam { slot, param, value } => {
            format!("{}: {param} {value}", slot_name(*slot))
        }
        ProposedOp::AddSend { track, to, db, .. } => {
            format!("{}: send to {} at {db:+.1} dB", tname(*track), tname(*to))
        }
        ProposedOp::SetSend {
            track, index, db, ..
        } => format!("{}: send {} at {db:+.1} dB", tname(*track), index + 1),
        ProposedOp::SetMasterVolume { db } => format!("Master: volume {db:+.1} dB"),
        ProposedOp::ChangeVolume { track, delta_db } => {
            format!("{}: volume {delta_db:+.1} dB", tname(*track))
        }
        ProposedOp::ChangeGain { track, delta_db } => {
            format!("{}: gain {delta_db:+.1} dB", tname(*track))
        }
        ProposedOp::ChangeSend {
            track,
            index,
            delta_db,
        } => format!("{}: send {} {delta_db:+.1} dB", tname(*track), index + 1),
        ProposedOp::ChangeMasterVolume { delta_db } => format!("Master: volume {delta_db:+.1} dB"),
        ProposedOp::SetMasterCeiling { db } => format!("Master: ceiling {db:.1} dBTP"),
        ProposedOp::SetMasterLimiter { on } => {
            format!("Master: limiter {}", if *on { "on" } else { "off" })
        }
    }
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

/// The provider's model ids for FETCH MODELS. The provider adapters fill
/// this in (API list endpoints, `opencode models`); until then it says so.
pub fn fetch_model_ids(entry: &ModelEntry) -> Result<Vec<String>, String> {
    match &entry.provider {
        Provider::Mock { .. } => Ok(vec!["mock".into()]),
        _ => Err(format!(
            "{}: fetching the model list is not built in for this provider yet",
            entry.name
        )),
    }
}

/// "YYYY-MM" now (UTC).
pub fn month_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    month_of(secs)
}

/// "YYYY-MM" of a UNIX time (civil from days).
pub fn month_of(secs: u64) -> String {
    let z = (secs / 86400) as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}")
}

/// This month's spend (another month's file: nothing spent yet).
pub fn read_spend(dir: &Path, month: &str) -> Spend {
    let t = std::fs::read_to_string(dir.join("spend.txt")).unwrap_or_default();
    let mut it = t.split_whitespace();
    match (it.next(), it.next().and_then(|v| v.parse::<f64>().ok())) {
        (Some(m), Some(usd)) if m == month && usd.is_finite() && usd >= 0.0 => Spend {
            month: month.to_string(),
            usd,
        },
        _ => Spend {
            month: month.to_string(),
            usd: 0.0,
        },
    }
}

pub fn write_spend(dir: &Path, s: &Spend) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("spend.txt"), format!("{} {:.4}\n", s.month, s.usd))
}

#[cfg(test)]
#[path = "assist_ui_tests.rs"]
mod tests;

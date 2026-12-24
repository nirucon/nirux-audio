//! ASSIST in the engine (1.6.0): tool calls, action cards and the AI
//! version. Nothing here exists until the first `ToEngine::Assist`
//! arrives (`Engine::assist` is None), and every command is refused while
//! ASSIST is off or on MANUAL (settings.json is read at each command, so
//! the panel's switch counts at once). Tools that render run on a thread
//! of their own and answer when done.
use super::*;
use crate::assist::cards::{self, CardState, Cards};
use crate::assist::measure::{self, Measurement};
use crate::assist::run::{self, Ctx};
use crate::assist::wire::{AssistCmd, AssistEvent};
use crate::assist::{AssistSettings, Level};
use serde_json::{json, Value};

/// What a background ASSIST job hands back.
pub enum Done {
    Result {
        client: u64,
        call: u64,
        result: Result<Value, String>,
    },
    Measured {
        card: u32,
        before: Box<Measurement>,
        after: Box<Measurement>,
        check: Vec<String>,
    },
}

/// The engine's ASSIST state for the open project.
pub struct AssistState {
    pub cards: Cards,
    /// The project folder the cards belong to (another project: cleared).
    pub dir: PathBuf,
    /// The version file kept before the first card was applied.
    pub user_mix: Option<String>,
    /// USER MIX is what plays now (its step is in the undo list): the
    /// applied cards show as pending until it is undone or AI MIX.
    pub on_user_mix: bool,
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
}

impl AssistState {
    fn new(dir: &Path) -> AssistState {
        let (tx, rx) = mpsc::channel();
        AssistState {
            cards: Cards::default(),
            dir: dir.to_path_buf(),
            user_mix: None,
            on_user_mix: false,
            tx,
            rx,
        }
    }
}

/// The undo step's name of USER MIX.
pub const USER_MIX_STEP: &str = "ASSIST user mix";

/// ASSIST's settings as saved now (the panel writes settings.json).
fn settings_now() -> AssistSettings {
    Settings::load().assist
}

impl Engine {
    fn assist_state(&mut self) -> &mut AssistState {
        let fresh = self.assist.as_ref().is_none_or(|a| a.dir != self.dir);
        if fresh {
            self.assist = Some(Box::new(AssistState::new(&self.dir)));
        }
        self.assist.as_mut().expect("just made")
    }

    fn assist_reply(&mut self, client: u64, call: u64, result: Result<Value, String>) {
        let (ok, json) = match result {
            Ok(v) => (true, v.to_string()),
            Err(e) => (false, Value::String(e).to_string()),
        };
        self.reply(
            client,
            &FromEngine::Assist {
                ev: AssistEvent::Result { call, ok, json },
            },
        );
    }

    fn assist_cards_event(&mut self) -> FromEngine {
        let st = self.assist_state();
        FromEngine::Assist {
            ev: AssistEvent::Cards {
                list: st.cards.list.clone(),
                ai_mix: st.cards.ai_mix,
                user_mix: st.user_mix.clone(),
            },
        }
    }

    fn assist_broadcast_cards(&mut self) {
        let m = self.assist_cards_event();
        self.broadcast(&m);
    }

    /// One ASSIST command from a client.
    pub(super) fn assist(&mut self, client: u64, cmd: AssistCmd) {
        let s = settings_now();
        if !s.active() {
            let text = "ASSIST is off (turn it on in Settings > ASSIST)";
            match cmd {
                AssistCmd::Tool { call, .. } => self.assist_reply(client, call, Err(text.into())),
                _ => self.message(text, true),
            }
            return;
        }
        match cmd {
            AssistCmd::Tool {
                call,
                name,
                args,
                source,
                model,
            } => self.assist_tool(client, &s, call, &name, &args, &source, &model),
            AssistCmd::Cards => {
                self.flush_states();
                let p = self.project.clone();
                self.assist_state().cards.revalidate(&p);
                let m = self.assist_cards_event();
                self.reply(client, &m);
            }
            AssistCmd::Apply { card } => {
                self.assist_apply(client, card);
            }
            AssistCmd::ApplyAll => {
                let ids: Vec<u32> = self
                    .assist_state()
                    .cards
                    .list
                    .iter()
                    .filter(|c| c.state == CardState::Pending)
                    .map(|c| c.id)
                    .collect();
                for id in ids {
                    self.assist_apply(client, id);
                }
            }
            AssistCmd::Dismiss { card } => {
                if let Some(c) = self.assist_state().cards.get_mut(card) {
                    if c.state == CardState::Pending || c.state == CardState::Stale {
                        c.state = CardState::Dismissed;
                    }
                }
                self.assist_broadcast_cards();
            }
            AssistCmd::Undo { card } => {
                let newest = self.history.names(1).0.pop();
                if newest.as_deref() == Some(cards::undo_label(card).as_str()) {
                    self.undo_steps(client, -1);
                } else {
                    self.message(
                        &format!(
                            "ASSIST: card {card} is not the newest change: undo the newer ones first, or USER MIX"
                        ),
                        true,
                    );
                }
            }
            AssistCmd::UserMix => match self.assist_state().user_mix.clone() {
                Some(f) => {
                    let before = self.history.names(1).0.pop();
                    self.restore_version(client, &f);
                    if self.history.names(1).0.pop() != before {
                        // One step of its own, named, so AI MIX and
                        // undo can find it.
                        self.history.rename_last(USER_MIX_STEP);
                        let st = self.assist_state();
                        st.on_user_mix = true;
                        for c in st.cards.list.iter_mut() {
                            if c.state == CardState::Applied {
                                c.state = CardState::Pending;
                            }
                        }
                        self.assist_broadcast_cards();
                    }
                }
                None => self.message("ASSIST: no AI version yet, this is your mix", false),
            },
            AssistCmd::AiMix => {
                let newest = self.history.names(1).0.pop();
                if newest.as_deref() == Some(USER_MIX_STEP) {
                    // Back over USER MIX: the cards follow.
                    self.undo_steps(client, -1);
                } else {
                    let st = self.assist_state();
                    let file = st
                        .cards
                        .ai_mix
                        .and_then(|n| cards::ai_version_file(&st.dir, n));
                    match file {
                        Some(f) => self.restore_version(client, &f),
                        None => self.message("ASSIST: no AI version yet", false),
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn assist_tool(
        &mut self,
        client: u64,
        s: &AssistSettings,
        call: u64,
        name: &str,
        args: &str,
        source: &str,
        model: &str,
    ) {
        let args: Value = if args.trim().is_empty() {
            Value::Null
        } else {
            match serde_json::from_str(args) {
                Ok(v) => v,
                Err(e) => {
                    return self.assist_reply(client, call, Err(format!("arguments: {e}")));
                }
            }
        };
        self.flush_states();
        let scopes = s.scopes(&[]);
        if name == "propose_ops" {
            let st = self
                .assist
                .get_or_insert_with(|| Box::new(AssistState::new(&self.dir)));
            if st.dir != self.dir {
                **st = AssistState::new(&self.dir);
            }
            let ctx = Ctx {
                project: &self.project,
                dir: &self.dir,
                scopes: &scopes,
            };
            let source = if source.is_empty() { "assist" } else { source };
            match run::propose(&ctx, &args, &mut st.cards, source, model) {
                Ok(id) => {
                    let n = st.cards.get(id).map(|c| c.proposal.ops.len()).unwrap_or(0);
                    // FULL: an agent program's proposals go straight into
                    // the AI version (still one undo step each).
                    let auto = s.level == Level::Full && source == "mcp";
                    self.assist_broadcast_cards();
                    let applied = auto && self.assist_apply(client, id);
                    let state = if applied { "applied" } else { "pending" };
                    self.assist_reply(
                        client,
                        call,
                        Ok(json!({"card": id, "ops": n, "state": state})),
                    );
                }
                Err(e) => self.assist_reply(client, call, Err(e)),
            }
            return;
        }
        let cards = self.assist_state().cards.clone();
        if run::heavy(name) {
            let tx = self.assist_state().tx.clone();
            let (project, dir, name) = (self.project.clone(), self.dir.clone(), name.to_string());
            let spawned = std::thread::Builder::new()
                .name("nirudaw-assist".into())
                .spawn(move || {
                    let ctx = Ctx {
                        project: &project,
                        dir: &dir,
                        scopes: &scopes,
                    };
                    let result = run::call(&ctx, &name, &args, &cards);
                    let _ = tx.send(Done::Result {
                        client,
                        call,
                        result,
                    });
                });
            if spawned.is_err() {
                self.assist_reply(client, call, Err("could not start a thread".into()));
            }
        } else {
            let ctx = Ctx {
                project: &self.project,
                dir: &self.dir,
                scopes: &scopes,
            };
            let r = run::call(&ctx, name, &args, &cards);
            self.assist_reply(client, call, r);
        }
    }

    /// Apply card `id` into the AI version: true when applied.
    pub(super) fn assist_apply(&mut self, client: u64, id: u32) -> bool {
        if self.show {
            self.message(
                "Show mode: ASSIST changes are locked (Ctrl+Shift+L unlocks)",
                true,
            );
            return false;
        }
        self.flush_states();
        let Some(card) = self.assist_state().cards.get(id).cloned() else {
            self.message(&format!("ASSIST: no card {id}"), true);
            return false;
        };
        if card.state != CardState::Pending {
            self.message(&format!("ASSIST: card {id} is not pending"), true);
            return false;
        }
        let ops = match cards::resolve(&card.proposal, &self.project) {
            Ok((ops, _)) => ops,
            Err(e) => {
                if let Some(c) = self.assist_state().cards.get_mut(id) {
                    c.state = CardState::Stale;
                }
                self.message(
                    &format!("ASSIST: card {id} no longer fits: {}", e.join("; ")),
                    true,
                );
                self.assist_broadcast_cards();
                return false;
            }
        };
        if self.assist_state().cards.ai_mix.is_none() {
            // The user's mix is kept first, so it can always come back.
            let text = match serde_json::to_vec(&self.project) {
                Ok(t) => t,
                Err(e) => {
                    self.message(&format!("ASSIST: {e}"), true);
                    return false;
                }
            };
            let kept = match project::write_version(&self.dir, &text, project::now_secs()) {
                Ok(Some(f)) => Some(f),
                Ok(None) => project::versions(&self.dir)
                    .into_iter()
                    .find(|v| cards::ai_number(&v.file).is_none())
                    .map(|v| v.file),
                Err(e) => {
                    self.message(&format!("ASSIST: could not keep your mix first: {e}"), true);
                    return false;
                }
            };
            let n = cards::next_ai_mix(&self.dir);
            let st = self.assist_state();
            st.user_mix = kept;
            st.cards.ai_mix = Some(n);
        }
        let n = self.assist_state().cards.ai_mix.unwrap_or(1);
        let before = self.project.clone();
        if !self.apply(Op::Batch { ops }, Some(client)) {
            return false;
        }
        // One step of its own, named by the card: undo and redo move the
        // card with it (`assist_follow_history`).
        self.history.rename_last(&cards::undo_label(id));
        // Plugin states changed: the engine's instances follow.
        self.need_sync = true;
        let file = match cards::write_ai_version(&self.dir, n, &self.project) {
            Ok(f) => Some(f),
            Err(e) => {
                self.message(&format!("ASSIST: AI mix {n} not written: {e}"), true);
                None
            }
        };
        if let Some(c) = self.assist_state().cards.get_mut(id) {
            c.state = CardState::Applied;
            c.version = file;
        }
        self.message(
            &format!("ASSIST: card {id} applied in AI mix {n} (Ctrl+Z undoes it)"),
            false,
        );
        self.assist_broadcast_cards();
        // Measured again, so the card shows what changed.
        let tracks = run::touched(&card.proposal, &before);
        let after = self.project.clone();
        let dir = self.dir.clone();
        let tx = self.assist_state().tx.clone();
        let _ = std::thread::Builder::new()
            .name("nirudaw-assist".into())
            .spawn(move || {
                let (a, b) = measure::range(&before, None, None);
                let mb = measure::measure(&before, &dir, &tracks, a, b, None);
                let (a2, b2) = measure::range(&after, None, None);
                let ma = measure::measure(&after, &dir, &tracks, a2, b2, None);
                if let (Ok(mb), Ok(ma)) = (mb, ma) {
                    let check = cards::meter_check(&before, &after, &mb, &ma);
                    let _ = tx.send(Done::Measured {
                        card: id,
                        before: Box::new(mb),
                        after: Box::new(ma),
                        check,
                    });
                }
            });
        true
    }

    /// After undo or redo: applied cards follow their undo step.
    pub(super) fn assist_follow_history(&mut self) {
        let Some(st) = self.assist.as_mut() else {
            return;
        };
        let h = &self.history;
        if st.on_user_mix {
            if h.in_undo(USER_MIX_STEP) {
                // The user's mix still plays: the cards stay pending.
                return;
            }
            st.on_user_mix = false;
        }
        if cards::follow_history(&mut st.cards, &|w| h.in_undo(w)) {
            self.assist_broadcast_cards();
        }
    }

    /// Background ASSIST jobs that finished (housekeeping).
    pub(super) fn assist_tick(&mut self) {
        let Some(st) = self.assist.as_mut() else {
            return;
        };
        let mut done = Vec::new();
        while let Ok(d) = st.rx.try_recv() {
            done.push(d);
        }
        let mut changed = false;
        for d in done {
            match d {
                Done::Result {
                    client,
                    call,
                    result,
                } => self.assist_reply(client, call, result),
                Done::Measured {
                    card,
                    before,
                    after,
                    check,
                } => {
                    if !check.is_empty() {
                        self.message(
                            &format!(
                                "ASSIST: card {card}: the meters disagree: {}",
                                check.join("; ")
                            ),
                            true,
                        );
                    }
                    if let Some(c) = self.assist.as_mut().and_then(|s| s.cards.get_mut(card)) {
                        c.check = check;
                        c.change = Some(measure::diff(&before, &after));
                        c.before = Some(*before);
                        c.after = Some(*after);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.assist_broadcast_cards();
        }
    }
}

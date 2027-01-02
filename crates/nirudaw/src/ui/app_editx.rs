//! 1.19 editx: the frame's part of the editing workflow: LOCK refuses
//! edits of locked clips and tracks (every Op from the UI), RIPPLE is
//! added to the Record view's edits, COLOUR RULES colour new and renamed
//! tracks, ACTION CHAINS run from their keys and MIDI controls, and the
//! saved views keep the layout (LAYOUTS).
use super::*;
use crate::editx::{self, RippleMode};
use std::collections::HashMap;
use std::path::PathBuf;

/// What a panel asks of the 1.19 frame.
#[derive(Clone, Debug, PartialEq)]
pub enum ExOut {
    /// Settings > TRACKS: the COLOUR RULES as they are now (empty: off).
    Rules(Vec<editx::ColourRule>),
    /// APPLY TO ALL NOW: every track without a colour chosen by hand.
    RulesNow,
    /// Settings > KEYS: the action chains as they are now (saved).
    Chains(Vec<crate::ui::chains::Chain>),
    /// ADD STEP: COMMANDS opens to pick a step for chain `i`.
    PickStep(usize),
    /// Run chain `i` (its TRY button).
    RunChain(usize),
}

/// The frame's 1.19 state.
#[derive(Default)]
pub struct ExState {
    /// CYCLE chains: the step each runs next (by name).
    cycle: HashMap<String, usize>,
    /// COLOUR RULES: the tracks seen and the project they belong to.
    colours: editx::ColourWatch,
    seen_dir: Option<PathBuf>,
    /// COMMANDS is open to pick a step for this chain.
    pub pick: Option<usize>,
    /// SAVE VIEW: the slot whose layout goes with the next SetViews.
    layout_save: Option<u8>,
    /// A chain is running (a step that is a chain does not start one).
    running: bool,
}

/// The `PanelKind`s a layout can keep (those that need nothing more).
fn panel_name(k: &PanelKind) -> Option<&'static str> {
    Some(match k {
        PanelKind::Tracks => "tracks",
        PanelKind::Moments => "markers",
        PanelKind::Notes { .. } => "notes",
        PanelKind::Setlist => "setlist",
        PanelKind::Disk => "disk",
        PanelKind::Versions => "versions",
        PanelKind::History => "history",
        PanelKind::MasterPresets => "master_presets",
        PanelKind::Mods { track: None } => "modulators",
        _ => return None,
    })
}

fn panel_of(name: &str) -> Option<PanelKind> {
    Some(match name {
        "tracks" => PanelKind::Tracks,
        "markers" => PanelKind::Moments,
        "notes" => PanelKind::Notes { tab: 0 },
        "setlist" => PanelKind::Setlist,
        "disk" => PanelKind::Disk,
        "versions" => PanelKind::Versions,
        "history" => PanelKind::History,
        "master_presets" => PanelKind::MasterPresets,
        "modulators" => PanelKind::Mods { track: None },
        _ => return None,
    })
}

impl App {
    /// The 1.19 settings from ui.json and the chains file.
    pub(super) fn ex_init(&mut self) {
        self.ui.ripple = self.cfg.ripple;
        self.ui.colour_rules = self
            .cfg
            .colour_rules
            .clone()
            .unwrap_or_else(editx::default_rules);
        self.ui.chains = crate::ui::chains::load();
    }

    /// LOCK: whether `op` touches locked material (then it is not sent,
    /// the status line says why).
    pub(super) fn lock_refused(&mut self, op: &Op) -> bool {
        match editx::refusal(&self.conn.st.project, op) {
            Some(why) => {
                self.say(&why, true);
                true
            }
            None => false,
        }
    }

    /// RIPPLE on the Record view's edits (OFF: as they are).
    pub(super) fn with_ripple(&self, out: Vec<Action>) -> Vec<Action> {
        let mode = self.ui.ripple;
        if mode == RippleMode::Off {
            return out;
        }
        let p = &self.conn.st.project;
        let groups_on = !self.conn.st.status.groups_off;
        out.into_iter()
            .map(|a| match a {
                Action::Op(op) => Action::Op(editx::with_ripple(p, op, mode, groups_on)),
                a => a,
            })
            .collect()
    }

    /// SAVE VIEW: the layout goes into the view saved (the SetViews the
    /// Record view sends right after `UiChange::Layout(slot, true)`).
    pub(super) fn with_layout(&mut self, op: Op) -> Op {
        let Some(slot) = self.ex.layout_save.take() else {
            return op;
        };
        let Op::SetViews { mut views } = op else {
            return op;
        };
        let layout = self.layout_now();
        if let Some(v) = views.iter_mut().find(|v| v.slot == slot) {
            v.layout = Some(layout);
        }
        Op::SetViews { views }
    }

    fn layout_now(&self) -> crate::views::Layout {
        let windows: Vec<Placement> = self
            .cfg
            .setups
            .get(&self.setup)
            .map(|l| {
                l.iter()
                    .filter(|p| self.detached(p.view).is_some())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        crate::views::Layout {
            view: self.main_view,
            mix: Some(self.views.mix.mode),
            windows,
            panel: self
                .panels
                .kind()
                .and_then(panel_name)
                .map(|s| s.to_string()),
            split: self.split,
            split_share: self.cfg.split,
        }
    }

    /// VIEW `slot` recalled: its layout (the Record view did its own
    /// part).
    fn recall_layout(&mut self, slot: u8) {
        let Some(l) = self
            .conn
            .st
            .project
            .views
            .iter()
            .find(|v| v.slot == slot)
            .and_then(|v| v.layout.clone())
        else {
            return;
        };
        // Windows: the ones it had open where they were, the others back.
        for v in ViewId::ALL {
            let want = l.windows.iter().find(|p| p.view == v);
            match (want, self.detached(v)) {
                (Some(p), None) => {
                    let list = self.cfg.setups.entry(self.setup.clone()).or_default();
                    list.retain(|x| x.view != v);
                    list.push(p.clone());
                    self.detach(v);
                }
                (None, Some(_)) => self.dock(v),
                _ => {}
            }
        }
        if let Some(m) = l.mix {
            if self.views.mix.mode != m {
                self.act(vec![Action::Ui(UiChange::MixMode(m))]);
            }
        }
        if let Some(share) = l.split_share {
            self.cfg.split = Some(share.clamp(0.2, 0.8));
        }
        self.split = l.split;
        if let Some(v) = l.view.filter(|v| self.detached(*v).is_none()) {
            self.show(v);
        }
        match l.panel.as_deref().and_then(panel_of) {
            Some(k) => {
                if self.panels.kind() != Some(&k) {
                    self.open_panel(k);
                }
            }
            None => {
                if self.panels.is_open() && !self.panels.modal() {
                    self.panels.close();
                }
            }
        }
        self.all_full();
    }

    /// The 1.19 `UiChange`s (true: handled).
    pub(super) fn ex_ui(&mut self, u: &UiChange) -> bool {
        match u {
            UiChange::Ripple(m) => {
                self.ui.ripple = *m;
                if self.cfg.ripple != *m {
                    self.cfg.ripple = *m;
                    let _ = self.cfg.save();
                }
            }
            UiChange::Layout(slot, true) => self.ex.layout_save = Some(*slot),
            UiChange::Layout(slot, false) => self.recall_layout(*slot),
            UiChange::Notes(tab) => self.open_panel(PanelKind::Notes { tab: *tab }),
            _ => return false,
        }
        self.all_full();
        true
    }

    /// COLOUR RULES after the project changed: new tracks, and renamed
    /// ones whose colour was still automatic, get the rule's colour (a
    /// colour chosen by hand stays). A project opened is only looked at.
    pub(super) fn auto_colour(&mut self) {
        let p = &self.conn.st.project;
        let dir = &self.conn.st.dir;
        if self.ex.seen_dir.as_ref() != Some(dir) {
            self.ex.seen_dir = Some(dir.clone());
            self.ex.colours.reset(p);
            return;
        }
        let ids = self.ex.colours.changed(p, &self.ui.colour_rules);
        if ids.is_empty() || self.ui.colour_rules.is_empty() {
            return;
        }
        for op in editx::colour_ops(p, &self.ui.colour_rules, Some(&ids)) {
            self.op(op);
        }
    }

    /// A key bound to an action chain: run it (true: taken).
    pub(super) fn chain_key(&mut self, k: &KeyEvent) -> bool {
        let Some(c) = crate::ui::keymap::Chord::of(k) else {
            return false;
        };
        match crate::ui::chains::bound(&self.ui.chains, &c) {
            Some(i) => {
                self.run_chain(i);
                true
            }
            None => false,
        }
    }

    /// A controller pressed `id` ("chain:NAME", a MIDI-learned chain).
    pub(super) fn chain_learned(&mut self, id: &str) -> bool {
        let Some(name) = id.strip_prefix("chain:") else {
            return false;
        };
        if let Some(i) = self.ui.chains.iter().position(|c| c.name == name) {
            self.run_chain(i);
        }
        true
    }

    /// Run chain `i`: its steps one after the other (CYCLE: the next
    /// one); a step that cannot run now stops it and says why.
    pub(super) fn run_chain(&mut self, i: usize) {
        if self.ex.running {
            return;
        }
        let Some(chain) = self.ui.chains.get(i).cloned() else {
            return;
        };
        if chain.steps.is_empty() {
            self.say(
                &format!(
                    "{} has no steps yet (Settings > KEYS: ADD STEP)",
                    chain.name
                ),
                true,
            );
            return;
        }
        let pos = self.ex.cycle.get(&chain.name).copied().unwrap_or(0);
        let (steps, next) = crate::ui::chains::press(&chain, pos);
        if chain.cycle {
            self.ex.cycle.insert(chain.name.clone(), next);
        }
        self.ex.running = true;
        let n = steps.len();
        for (k, id) in steps.iter().enumerate() {
            let cmds = self.all_cmds();
            let Some(c) = cmds.into_iter().find(|c| &c.id == id) else {
                self.say(
                    &format!(
                        "{}: step {} ({id}) is not a command here",
                        chain.name,
                        k + 1
                    ),
                    true,
                );
                break;
            };
            if let Some(why) = &c.off {
                self.say(
                    &format!("{} stopped at {}: {why}", chain.name, c.label),
                    true,
                );
                break;
            }
            self.run_cmd(c.run);
            if k + 1 == n {
                let step = if chain.cycle {
                    format!(
                        " (step {} of {})",
                        pos % chain.steps.len() + 1,
                        chain.steps.len()
                    )
                } else {
                    String::new()
                };
                self.say(&format!("{}{step}", chain.name), false);
            }
        }
        self.ex.running = false;
        self.all_full();
    }

    /// COMMANDS opened to pick a step for chain `i` (greyed commands can
    /// be picked too: they may run when the chain does).
    pub(super) fn pick_step(&mut self, i: usize) {
        self.ex.pick = Some(i);
        self.open_palette();
        if let Some(p) = self.cmdpal.as_mut() {
            p.pick_all = true;
        }
        self.say("Pick a step for the chain (Esc: none)", false);
    }

    /// A command picked in COMMANDS while picking a chain step.
    pub(super) fn picked_step(&mut self, id: String, label: &str) {
        let Some(i) = self.ex.pick.take() else {
            return;
        };
        if let Some(c) = self.ui.chains.get_mut(i) {
            c.steps.push(id);
            let name = c.name.clone();
            self.save_chains();
            self.say(&format!("{name}: + {label}"), false);
        }
        self.open_panel(PanelKind::Settings);
    }

    fn save_chains(&mut self) {
        if let Err(e) = crate::ui::chains::save(&self.ui.chains) {
            self.say(&format!("action chains: {e}"), true);
        }
    }

    /// A panel's 1.19 ask.
    pub(super) fn ex_out(&mut self, o: ExOut) {
        match o {
            ExOut::Rules(r) => {
                self.ui.colour_rules = r.clone();
                self.cfg.colour_rules = (r != editx::default_rules()).then_some(r);
                let _ = self.cfg.save();
            }
            ExOut::RulesNow => {
                let ops = editx::colour_ops(&self.conn.st.project, &self.ui.colour_rules, None);
                let n = ops.len();
                if n > 0 {
                    self.op(Op::Batch { ops });
                }
                self.say(
                    &if n == 0 {
                        "Every track already has its colour (hand-picked colours stay)".to_string()
                    } else {
                        format!("COLOUR RULES coloured {n} track(s); hand-picked colours stay")
                    },
                    false,
                );
            }
            ExOut::Chains(c) => {
                self.ui.chains = c;
                self.save_chains();
            }
            ExOut::PickStep(i) => self.pick_step(i),
            ExOut::RunChain(i) => self.run_chain(i),
        }
        self.all_full();
    }

    /// Ctrl+Alt+N and the other 1.19 keys of every view (true: taken).
    pub(super) fn ex_global_key(&mut self, k: &KeyEvent) -> bool {
        let ch = k.ch().map(|c| c.to_ascii_lowercase());
        if k.ctrl && k.alt && !k.shift && ch == Some('n') {
            if matches!(self.panels.kind(), Some(PanelKind::Notes { .. })) {
                self.panels.close();
            } else {
                self.open_panel(PanelKind::Notes { tab: 0 });
            }
            self.all_full();
            return true;
        }
        false
    }
}

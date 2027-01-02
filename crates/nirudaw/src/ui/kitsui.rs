//! 1.20 kits: the STRIP KITS panel's state and logic (drawn by
//! `panels/kits_page.rs`, tested without a window).
//!
//! The panel lists the kits (GROUP, GENRE, USER), and for the chosen one
//! the confirm list: every target track with the part its name gives it
//! (the owner changes a row with Left and Right or its arrows; a row
//! left alone stays untouched) and the folders applying would make.
//! APPLY is one undo step; its A/B (the whole kit against what was
//! there, B level matched) is the STRIPS panel's, the same `StripsUi`.
//! BALANCE measures the kit's tracks while the song plays and suggests
//! fader moves toward the kit's balance; ACCEPT makes them one undo
//! step.
use super::panels::PanelOut;
use super::stripsui::StripsUi;
use crate::ipc::{Status, ToEngine};
use crate::kits::{self, Kit, Move, NewBus, Opts, PlanRow};
use crate::mixlevel::Avg;
use crate::model::Project;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The A/B of a kit is on no single track.
pub const KIT_AB: u32 = u32::MAX;

const FRESH: Duration = Duration::from_secs(2);

/// How long BALANCE listens at most before it suggests with what it has.
pub const BALANCE_LISTEN: Duration = Duration::from_secs(12);

/// Which kits the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KSource {
    #[default]
    Group,
    Genre,
    User,
}

impl KSource {
    pub const ALL: [KSource; 3] = [KSource::Group, KSource::Genre, KSource::User];
    pub fn label(self) -> &'static str {
        match self {
            KSource::Group => "GROUP",
            KSource::Genre => "GENRE",
            KSource::User => "USER",
        }
    }
    fn holds(self, k: &Kit) -> bool {
        match self {
            KSource::Group => k.factory && k.category == "GROUP",
            KSource::Genre => k.factory && k.category == "GENRE",
            KSource::User => !k.factory,
        }
    }
}

/// BALANCE listening: the averages so far and since when.
#[derive(Clone, Debug)]
pub struct Listen {
    pub avgs: BTreeMap<u32, Avg>,
    since: Instant,
}

#[derive(Default)]
pub struct KitsUi {
    pub source: KSource,
    list: Vec<Kit>,
    read: Option<Instant>,
    /// The track the panel was opened from and the picked tracks then.
    pub anchor: Option<u32>,
    pub picked: Vec<u32>,
    /// The confirm list, for the kit named `rows_of`.
    pub rows: Vec<PlanRow>,
    rows_of: Option<String>,
    /// The confirm list's row the arrows change.
    pub msel: usize,
    pub opts: Opts,
    /// BALANCE is listening.
    pub listen: Option<Listen>,
    /// BALANCE's suggestion, waiting for ACCEPT.
    pub moves: Vec<Move>,
    /// The kit the last APPLY put on (its BALANCE targets).
    pub applied: Option<String>,
}

impl KitsUi {
    /// The panel opens for `anchor` (the track whose menu opened it) and
    /// the picked tracks.
    pub fn opened(&mut self, anchor: Option<u32>, picked: &[u32]) {
        self.anchor = anchor;
        self.picked = picked.to_vec();
        self.read = None;
        self.rows.clear();
        self.rows_of = None;
        self.msel = 0;
        self.listen = None;
        self.moves.clear();
        self.refresh();
    }

    pub fn refresh(&mut self) {
        if self.read.is_some_and(|at| at.elapsed() < FRESH) {
            return;
        }
        self.list = kits::all();
        self.read = Some(Instant::now());
    }

    /// Read again shortly (a kit is being saved by the engine).
    pub fn refresh_soon(&mut self) {
        self.read = Instant::now()
            .checked_sub(FRESH - Duration::from_millis(300))
            .or(self.read);
    }

    /// For tests: these kits instead of the disk's.
    pub fn set_list(&mut self, list: Vec<Kit>) {
        self.list = list;
        self.read = Some(Instant::now());
        self.rows_of = None;
    }

    /// The kits of the source (indexes into the list).
    pub fn shown(&self) -> Vec<usize> {
        (0..self.list.len())
            .filter(|&i| self.source.holds(&self.list[i]))
            .collect()
    }

    pub fn kit(&self, i: usize) -> Option<&Kit> {
        self.list.get(i)
    }

    /// The kit on row `sel` of the list.
    pub fn kit_at(&self, sel: usize) -> Option<&Kit> {
        self.shown().get(sel).and_then(|&i| self.list.get(i))
    }

    /// The target tracks and the words for them.
    pub fn targets(&self, p: &Project) -> (Vec<u32>, String) {
        kits::targets(p, self.anchor, &self.picked)
    }

    /// The confirm list for the kit on row `sel` (proposed again when the
    /// kit or the tracks changed; the owner's changes stay otherwise).
    pub fn plan(&mut self, p: &Project, sel: usize) -> &[PlanRow] {
        let Some(k) = self.kit_at(sel).cloned() else {
            self.rows.clear();
            self.rows_of = None;
            return &self.rows;
        };
        let (t, _) = self.targets(p);
        let same_tracks =
            self.rows.len() == t.len() && self.rows.iter().zip(&t).all(|(r, id)| r.track == *id);
        if self.rows_of.as_deref() != Some(k.name.as_str()) || !same_tracks {
            self.rows = kits::propose(p, &k, &t);
            self.rows_of = Some(k.name.clone());
            self.msel = self.msel.min(self.rows.len().saturating_sub(1));
            self.moves.clear();
        }
        &self.rows
    }

    /// The folders APPLY would make for the kit on row `sel`.
    pub fn new_busses(&mut self, p: &Project, sel: usize) -> Vec<NewBus> {
        self.plan(p, sel);
        match self.kit_at(sel) {
            Some(k) => kits::new_busses(p, k, &self.rows, self.opts),
            None => Vec::new(),
        }
    }

    /// Row `row`'s part one step on (`d` 1) or back (-1) among the parts
    /// it may get and "untouched".
    pub fn step(&mut self, p: &Project, sel: usize, row: usize, d: i32) -> Option<String> {
        self.plan(p, sel);
        let k = self.kit_at(sel)?.clone();
        let r = self.rows.get_mut(row)?;
        let ch = kits::choices(p, &k, r.track);
        let at = ch.iter().position(|c| *c == r.part).unwrap_or(0) as i32;
        let n = ch.len() as i32;
        r.part = ch[((at + d).rem_euclid(n)) as usize];
        self.msel = row;
        self.moves.clear();
        let name = p
            .track(r.track)
            .map(|t| crate::ui::widgets::track_name(t))
            .unwrap_or_default();
        Some(match r.part {
            Some(i) => format!("{name}: {}", k.parts[i].label()),
            None => format!("{name}: left as it is"),
        })
    }

    /// APPLY the kit on row `sel`: one undo step, its A/B on `ab`.
    pub fn apply(
        &mut self,
        p: &Project,
        sel: usize,
        ab: &mut StripsUi,
        version: u64,
    ) -> Vec<PanelOut> {
        if ab.busy() {
            return Vec::new();
        }
        self.plan(p, sel);
        let Some(k) = self.kit_at(sel).cloned() else {
            return Vec::new();
        };
        match kits::apply_ops(p, &k, &self.rows, self.opts) {
            Ok(a) => {
                self.applied = Some(k.name.clone());
                self.moves.clear();
                self.listen = None;
                ab.start_ab(KIT_AB, &k.name, a.op, a.say, version)
            }
            Err(e) => vec![PanelOut::Say(format!("Kit: {e}"), true)],
        }
    }

    /// BALANCE: listen while the song plays.
    pub fn balance(&mut self, p: &Project, sel: usize) -> Vec<PanelOut> {
        self.plan(p, sel);
        let Some(k) = self.kit_at(sel) else {
            return Vec::new();
        };
        if !k.balances() {
            return vec![PanelOut::Say(
                format!("Kit {}: no balance targets", k.name),
                true,
            )];
        }
        self.moves.clear();
        self.listen = Some(Listen {
            avgs: BTreeMap::new(),
            since: Instant::now(),
        });
        vec![PanelOut::Say(
            "BALANCE listens: play the song (a loud part) for about ten seconds".into(),
            false,
        )]
    }

    /// Each turn while BALANCE listens: the meters of the kit's tracks
    /// while playing; after enough (or `BALANCE_LISTEN` of playing) the
    /// suggestion. Returns whether to draw.
    pub fn poll(&mut self, st: &Status, p: &Project, sel: usize) -> (bool, Vec<PanelOut>) {
        let Some(l) = self.listen.as_mut() else {
            return (false, Vec::new());
        };
        if !st.playing {
            l.since = Instant::now();
            return (false, Vec::new());
        }
        let ids: Vec<u32> = self
            .rows
            .iter()
            .filter(|r| r.part.is_some())
            .map(|r| r.track)
            .collect();
        for m in st.meters.iter().filter(|m| ids.contains(&m.id)) {
            l.avgs.entry(m.id).or_default().add(m.l.max(m.r));
        }
        let heard = l
            .avgs
            .values()
            .filter(|a| a.reads >= crate::mixlevel::STAGE_MIN_READS)
            .count();
        let all = heard >= ids.len().max(2);
        if !all && l.since.elapsed() < BALANCE_LISTEN {
            return (false, Vec::new());
        }
        let avgs = l.avgs.clone();
        self.listen = None;
        let Some(k) = self.kit_at(sel).cloned() else {
            return (true, Vec::new());
        };
        self.moves = kits::balance(p, &k, &self.rows, &|id| avgs.get(&id).copied());
        let say = if self.moves.is_empty() {
            "BALANCE: the faders are already near the kit's balance".to_string()
        } else {
            format!(
                "BALANCE suggests {} fader move(s): ACCEPT or leave them",
                self.moves.len()
            )
        };
        (true, vec![PanelOut::Say(say, false)])
    }

    /// The suggestion in words ("KICK +1.5, VOX -2.0").
    pub fn moves_words(&self, p: &Project) -> String {
        let v: Vec<String> = self
            .moves
            .iter()
            .map(|m| {
                let n = p
                    .track(m.track)
                    .map(|t| crate::ui::widgets::track_name(t))
                    .unwrap_or_default();
                format!("{n} {:+.1}", m.to - m.from)
            })
            .collect();
        v.join(", ")
    }

    /// ACCEPT: the suggested faders, one undo step.
    pub fn accept(&mut self) -> Vec<PanelOut> {
        let Some(op) = kits::balance_op(&self.moves) else {
            return Vec::new();
        };
        let n = self.moves.len();
        self.moves.clear();
        vec![
            PanelOut::Op(op),
            PanelOut::Say(
                format!("BALANCE: {n} fader(s) moved (Ctrl+Z takes it back)"),
                false,
            ),
        ]
    }

    /// SAVE KIT `name`: the target tracks, as the engine has them.
    pub fn save(&mut self, p: &Project, name: &str) -> Vec<PanelOut> {
        let name = kits::clean_name(name);
        let (tracks, _) = self.targets(p);
        if name.is_empty() || tracks.is_empty() {
            return Vec::new();
        }
        self.source = KSource::User;
        self.refresh_soon();
        vec![PanelOut::Send(ToEngine::SaveKit { tracks, name })]
    }

    /// DELETE the user kit on row `sel`.
    pub fn delete(&mut self, sel: usize) -> Vec<PanelOut> {
        let Some(k) = self.kit_at(sel).filter(|k| !k.factory).cloned() else {
            return Vec::new();
        };
        let out = match kits::delete(&k.name) {
            Ok(()) => PanelOut::Say(format!("Kit {} deleted", k.name), false),
            Err(e) => PanelOut::Say(format!("Kit: {e}"), true),
        };
        self.read = None;
        self.refresh();
        vec![out]
    }
}

#[cfg(test)]
#[path = "kitsui_tests.rs"]
mod tests;

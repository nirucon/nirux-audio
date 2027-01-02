//! 1.8.0 strips: the STRIPS picker and the MASTER presets panel, their
//! state and logic (drawn by `panels/strips_page.rs`, tested without a
//! window).
//!
//! The picker lists the strips like the NIRURIG SIMPLE browser: FACTORY,
//! USER and FAVOURITES, categories that fold, a search, a description
//! line, stars. Loading one is one undo step on the track (REPLACE or
//! ADD, remembered). After a load (and after a master preset change) A/B
//! compares with what was there before: A takes the step back, B brings
//! it again, and B is heard level matched (a master trim, not an undo
//! step) once both sides were measured while playing, as ASSIST cards do.
//! The A/B ends with KEEP, the panel closing, another load, or any other
//! change to the project (an undo step that is not its own).
use super::panels::PanelOut;
use crate::ipc::{Status, ToEngine};
use crate::masters;
use crate::model::Project;
use crate::strips::{self, Mode, StripPreset};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// How long a side of the A/B plays before its loudness counts.
pub const SETTLE: Duration = super::assist_ui::SETTLE;

/// The user's strips are read again after this long.
const FRESH: Duration = Duration::from_secs(2);

/// Which strips the picker shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Factory,
    User,
    Favorites,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::Factory, Source::User, Source::Favorites];
    pub fn label(self) -> &'static str {
        match self {
            Source::Factory => "FACTORY",
            Source::User => "USER",
            Source::Favorites => "FAVOURITES",
        }
    }
}

/// A row of the picker.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A category: its name, how many strips, open.
    Cat(String, usize, bool),
    /// A strip (its index in `list`).
    Strip(usize),
}

/// A row of the MASTER panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MRow {
    /// No target preset.
    NoTarget,
    Target(usize),
    Character(usize),
}

/// The A/B of the last load.
#[derive(Clone, Debug, PartialEq)]
pub struct Ab {
    /// The track (0: the master) and what was loaded.
    pub track: u32,
    pub name: String,
    /// Hearing B (the new sound) now.
    pub on_b: bool,
    /// Our own step (or its undo) is on its way: the project version it
    /// had before.
    pub waiting: bool,
    pub version: u64,
    /// Short-term loudness of A and B, measured after `SETTLE` playing.
    pub lufs_a: Option<f32>,
    pub lufs_b: Option<f32>,
    /// The trim B is heard with (dB), once both were measured.
    pub trim: Option<f32>,
    since: Option<Instant>,
}

impl Ab {
    fn new(track: u32, name: &str, version: u64) -> Ab {
        Ab {
            track,
            name: name.to_string(),
            on_b: true,
            waiting: true,
            version,
            lufs_a: None,
            lufs_b: None,
            trim: None,
            since: None,
        }
    }

    /// What the A/B line says.
    pub fn words(&self) -> String {
        let side = if self.on_b {
            format!("B: {}", self.name)
        } else {
            "A: as it was before".to_string()
        };
        let lm = match (self.trim, self.lufs_a, self.lufs_b) {
            (Some(t), _, _) => format!("level matched ({t:+.1} dB on B)"),
            (None, None, _) | (None, _, None) => "play to level match".to_string(),
            _ => String::new(),
        };
        if lm.is_empty() {
            side
        } else {
            format!("{side}  ·  {lm}")
        }
    }
}

pub struct StripsUi {
    pub source: Source,
    folded: BTreeSet<String>,
    pub mode: Mode,
    list: Vec<StripPreset>,
    read: Option<Instant>,
    pub fav: niruaudio::browser::NameList,
    pub ab: Option<Ab>,
    /// SAVE keeps the colour too.
    pub color: bool,
    /// The MASTER panel's chosen row.
    pub msel: usize,
    /// SAVE STRIP AS... opened the panel: the name field gets the
    /// track's name at the first draw.
    pub prefill: bool,
}

impl Default for StripsUi {
    fn default() -> Self {
        StripsUi {
            source: Source::Factory,
            folded: BTreeSet::new(),
            mode: Mode::Replace,
            list: Vec::new(),
            read: None,
            fav: Default::default(),
            ab: None,
            color: false,
            msel: 0,
            prefill: false,
        }
    }
}

/// A search word in a strip (name, category, description, plugins).
fn hit(s: &StripPreset, words: &[String]) -> bool {
    let hay = format!("{} {} {} {}", s.name, s.category, s.description, s.chain()).to_lowercase();
    words.iter().all(|w| hay.contains(w.as_str()))
}

impl StripsUi {
    /// The panel opens: the user's strips, favourites and REPLACE/ADD
    /// read again.
    pub fn opened(&mut self) {
        self.read = None;
        self.refresh();
        self.fav = strips::favorites();
        self.mode = strips::mode();
    }

    /// Read the strips when it is time.
    pub fn refresh(&mut self) {
        if self.read.is_some_and(|at| at.elapsed() < FRESH) {
            return;
        }
        self.list = strips::all();
        self.read = Some(Instant::now());
    }

    /// Read again shortly (a strip is being saved by the engine).
    pub fn refresh_soon(&mut self) {
        self.read = Instant::now()
            .checked_sub(FRESH - Duration::from_millis(300))
            .or(self.read);
    }

    /// For tests: these strips instead of the disk's.
    pub fn set_list(&mut self, list: Vec<StripPreset>) {
        self.list = list;
        self.read = Some(Instant::now());
    }

    pub fn strip(&self, i: usize) -> Option<&StripPreset> {
        self.list.get(i)
    }

    pub fn is_fav(&self, s: &StripPreset) -> bool {
        self.fav.contains(&s.name)
    }

    /// The rows for the source and the search: categories in their order
    /// (the user's after), each with its strips unless folded; a search
    /// opens every category.
    pub fn rows(&self, query: &str) -> Vec<Row> {
        let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
        let shown: Vec<usize> = (0..self.list.len())
            .filter(|&i| {
                let s = &self.list[i];
                let src = match self.source {
                    Source::Factory => s.factory,
                    Source::User => !s.factory,
                    Source::Favorites => self.is_fav(s),
                };
                src && hit(s, &words)
            })
            .collect();
        let mut cats: Vec<String> = strips::CATEGORIES.iter().map(|c| c.to_string()).collect();
        for &i in &shown {
            let c = &self.list[i].category;
            if !cats.contains(c) {
                cats.push(c.clone());
            }
        }
        let mut rows = Vec::new();
        for c in cats {
            let inside: Vec<usize> = shown
                .iter()
                .copied()
                .filter(|&i| self.list[i].category == c)
                .collect();
            if inside.is_empty() {
                continue;
            }
            let open = !words.is_empty() || !self.folded.contains(&c);
            rows.push(Row::Cat(c, inside.len(), open));
            if open {
                rows.extend(inside.into_iter().map(Row::Strip));
            }
        }
        rows
    }

    /// Fold or open category `c`.
    pub fn fold(&mut self, c: &str, open: bool) {
        if open {
            self.folded.remove(c);
        } else {
            self.folded.insert(c.to_string());
        }
    }

    pub fn set_mode(&mut self, m: Mode) {
        self.mode = m;
        strips::set_mode(m);
    }

    /// Star or unstar strip `i`.
    pub fn star(&mut self, i: usize) -> Option<bool> {
        let name = self.list.get(i)?.name.clone();
        self.fav.toggle(&name).ok()
    }

    /// The A/B ends: B stays (back to it when A is heard), no trim.
    pub fn end_ab(&mut self) -> Vec<PanelOut> {
        let mut v = Vec::new();
        if let Some(a) = self.ab.take() {
            if a.trim.is_some() && a.on_b {
                v.push(PanelOut::Send(ToEngine::AbTrim { db: 0.0 }));
            }
            if !a.on_b {
                v.push(PanelOut::Send(ToEngine::UndoSteps { steps: 1 }));
            }
        }
        v
    }

    /// Before a new load: the A/B ends where it is (A heard: the new load
    /// goes on what A is).
    fn end_for_load(&mut self) -> Vec<PanelOut> {
        let mut v = Vec::new();
        if let Some(a) = self.ab.take() {
            if a.trim.is_some() && a.on_b {
                v.push(PanelOut::Send(ToEngine::AbTrim { db: 0.0 }));
            }
        }
        v
    }

    /// An op of ours (a load, a master preset): its A/B starts.
    fn start(
        &mut self,
        track: u32,
        name: &str,
        op: crate::ops::Op,
        say: String,
        version: u64,
    ) -> Vec<PanelOut> {
        let mut v = self.end_for_load();
        v.push(PanelOut::Op(op));
        v.push(PanelOut::Say(say, false));
        self.ab = Some(Ab::new(track, name, version));
        v
    }

    /// 1.20 kits: a kit's APPLY starts its A/B here (track `KIT_AB`).
    pub(crate) fn start_ab(
        &mut self,
        track: u32,
        name: &str,
        op: crate::ops::Op,
        say: String,
        version: u64,
    ) -> Vec<PanelOut> {
        self.start(track, name, op, say, version)
    }

    /// Our last step is still on its way (a load waits for it).
    pub fn busy(&self) -> bool {
        self.ab.as_ref().is_some_and(|a| a.waiting)
    }

    /// Load strip `i` on `track` (None: a new track with it). `version`:
    /// the project's now.
    pub fn load(
        &mut self,
        p: &Project,
        track: Option<u32>,
        i: usize,
        inputs: u16,
        version: u64,
    ) -> Vec<PanelOut> {
        if self.busy() {
            return Vec::new();
        }
        let Some(s) = self.list.get(i).cloned() else {
            return Vec::new();
        };
        match track {
            None => {
                let mut v = self.end_for_load();
                match strips::new_track_ops(p, &s, inputs) {
                    Ok((op, id, say)) => {
                        v.push(PanelOut::Op(op));
                        v.push(PanelOut::Select(id));
                        v.push(PanelOut::Say(say, false));
                    }
                    Err(e) => v.push(PanelOut::Say(format!("Strip: {e}"), true)),
                }
                v
            }
            Some(t) => match strips::apply_ops(p, t, &s, self.mode) {
                Ok(a) => self.start(t, &s.name, a.op, a.say, version),
                Err(e) => vec![PanelOut::Say(format!("Strip: {e}"), true)],
            },
        }
    }

    /// A/B: hear A (before) or B again.
    pub fn toggle_ab(&mut self) -> Vec<PanelOut> {
        let Some(a) = self.ab.as_mut() else {
            return Vec::new();
        };
        if a.waiting {
            return Vec::new();
        }
        a.waiting = true;
        a.since = None;
        let mut v = Vec::new();
        if a.on_b {
            a.on_b = false;
            if a.trim.is_some() {
                v.push(PanelOut::Send(ToEngine::AbTrim { db: 0.0 }));
            }
            v.push(PanelOut::Send(ToEngine::UndoSteps { steps: -1 }));
        } else {
            a.on_b = true;
            v.push(PanelOut::Send(ToEngine::UndoSteps { steps: 1 }));
            if let Some(t) = a.trim {
                v.push(PanelOut::Send(ToEngine::AbTrim { db: t }));
            }
        }
        v
    }

    /// Each turn: our step arrived, a side measured, or someone else
    /// changed the project (the A/B ends). Returns whether to draw.
    pub fn poll(&mut self, st: &Status, version: u64) -> (bool, Vec<PanelOut>) {
        let Some(a) = self.ab.as_mut() else {
            return (false, Vec::new());
        };
        if a.version != version {
            if a.waiting {
                a.waiting = false;
                a.version = version;
                a.since = Some(Instant::now());
                return (true, Vec::new());
            }
            // Not ours: the A/B is over, the project stays as it is.
            let mut v = Vec::new();
            if a.trim.is_some() && a.on_b {
                v.push(PanelOut::Send(ToEngine::AbTrim { db: 0.0 }));
            }
            self.ab = None;
            return (true, v);
        }
        let reading = st
            .playing
            .then_some(st.lufs_s)
            .filter(|l| l.is_finite() && *l >= -70.0);
        let (Some(since), Some(l)) = (a.since, reading) else {
            if !st.playing {
                // Measured only while playing, from the start again.
                if a.since.is_some() && !a.waiting {
                    a.since = Some(Instant::now());
                }
            }
            return (false, Vec::new());
        };
        if since.elapsed() < SETTLE {
            return (false, Vec::new());
        }
        a.since = None;
        if a.on_b {
            if a.lufs_b.is_none() && a.trim.is_none() {
                a.lufs_b = Some(l);
            }
        } else if a.lufs_a.is_none() {
            a.lufs_a = Some(l);
        }
        let mut v = Vec::new();
        if a.trim.is_none() {
            if let (Some(x), Some(y)) = (a.lufs_a, a.lufs_b) {
                let t = (x - y).clamp(-12.0, 12.0);
                a.trim = Some(t);
                if a.on_b {
                    v.push(PanelOut::Send(ToEngine::AbTrim { db: t }));
                }
            }
        }
        (true, v)
    }

    // ------------------------------------------------------------ master

    /// The MASTER panel's rows: NO TARGET, the targets, the characters.
    pub fn master_rows() -> Vec<MRow> {
        let mut v = vec![MRow::NoTarget];
        v.extend((0..masters::TARGETS.len()).map(MRow::Target));
        v.extend((0..masters::CHARACTERS.len()).map(MRow::Character));
        v
    }

    /// Row `r` chosen: a target on (or none), a character on or off.
    pub fn master_pick(&mut self, p: &Project, r: MRow, version: u64) -> Vec<PanelOut> {
        if self.busy() {
            return Vec::new();
        }
        let look = &p.master.look;
        let res = match r {
            MRow::NoTarget if look.target.is_none() => return Vec::new(),
            MRow::NoTarget => masters::target_op(p, None).map(|x| (x, "NO TARGET")),
            MRow::Target(i) => {
                let t = &masters::TARGETS[i];
                if look.target.as_ref().is_some_and(|x| x.name == t.name) {
                    return Vec::new();
                }
                masters::target_op(p, Some(t.name)).map(|x| (x, t.name))
            }
            MRow::Character(i) => {
                let c = &masters::CHARACTERS[i];
                let on = look.characters.iter().any(|x| x.name == c.name);
                masters::character_op(p, c.name, !on).map(|x| (x, c.name))
            }
        };
        match res {
            Ok(((op, say), name)) => self.start(0, name, op, say, version),
            Err(e) => vec![PanelOut::Say(format!("Master: {e}"), true)],
        }
    }

    /// AMOUNT of the character on row `r` moved by `d` (0..1 steps).
    pub fn amount_step(p: &Project, r: MRow, d: f32) -> Option<PanelOut> {
        let MRow::Character(i) = r else {
            return None;
        };
        let name = masters::CHARACTERS[i].name;
        let k = p
            .master
            .look
            .characters
            .iter()
            .position(|c| c.name == name)?;
        let a = p.master.look.characters[k].amount;
        let to = ((a + d) * 100.0).round() / 100.0;
        masters::amount_op(p, k, to.clamp(0.0, 1.0)).map(PanelOut::Op)
    }
}

#[cfg(test)]
#[path = "stripsui_tests.rs"]
mod tests;

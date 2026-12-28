//! Hear it immediately (0.15): auditioning styles, targets and variants
//! while the music plays, level matched in the monitor path, a loop, the
//! delta and the original on a held key, a listening log, listening
//! through every style in turn, starred candidates and blind listening.
//!
//! Every switch of the sound is one undoable step through
//! `App::edit_sound` (the same path as the Assist page). Level matching
//! never touches a render: the auditioner thread measures the loop of the
//! track with each candidate offline (a few seconds of audio, cached) and
//! sets the player's match gain so every candidate plays at the level of
//! the quietest one heard on this loop (nothing is turned up).
//!
//! Locks: `App::listen` is taken alone, never while the app's state is
//! held, and the state is never locked while `listen` is held.
use crate::engine::{LISTEN_DELTA, LISTEN_NORMAL, LISTEN_ORIGINAL};
use crate::lab::app::{lower_priority, sound_key, App, State};
use crate::lab::player::{Clip, Control};
use nirumasterlab_core::audition::{self, LOOP_SECS};
use nirumasterlab_core::chain::Profile;
use nirumasterlab_core::easy::{Target, STYLES};
use nirumasterlab_core::offline::{self, Level};
use nirumasterlab_core::params::*;
use nirumasterlab_core::project::{Match, Snapshot};
use nirumasterlab_core::timeline::Layout;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

/// Variant slots on the Master page (Alt+1 to Alt+4).
pub const SLOTS: usize = 4;
/// The longest a log keeps (the oldest unstarred go first).
const LOG_MAX: usize = 40;
/// On a new loop, the latest this many of the log (and the starred) are
/// measured again for the common level.
const RECENT: usize = 12;

/// A candidate heard: a sound (the master's values) and what is known
/// about listening to it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub label: String,
    pub preset: String,
    /// The master's values (listening settings neutral).
    pub values: Vec<f32>,
    pub key: String,
    /// Seconds listened (while playing).
    pub secs: f64,
    pub star: bool,
    /// The blind name ("A") while blind listening.
    pub blind: Option<String>,
}

impl Entry {
    /// The name to show: the blind letter until revealed.
    pub fn name(&self, hidden: bool) -> String {
        match (&self.blind, hidden) {
            (Some(b), true) => format!("Candidate {b}"),
            _ => self.label.clone(),
        }
    }
}

/// Listening through every style in turn.
#[derive(Clone, Debug)]
pub struct Cycle {
    pub order: Vec<usize>,
    pub pos: usize,
    pub next: Instant,
    pub target: Option<Target>,
}

pub struct Listen {
    pub log: Vec<Entry>,
    /// The log entry heard now and the one before.
    pub current: Option<usize>,
    pub prev: Option<usize>,
    /// The monitor gain in use (dB) and the lines shown.
    pub gain: f32,
    pub line: String,
    pub diff: String,
    pub cycle: Option<Cycle>,
    pub cycle_secs: f32,
    pub blind: bool,
    /// Compare starred: the cursor in the starred entries.
    pub compare_pos: usize,
    /// Candidates measured ahead (variants, every style of a cycle).
    pub prefetch: Vec<(String, String, Vec<f32>)>,
    /// Loudness on the loop: (sound key, place) -> (LUFS, levels used).
    lufs: HashMap<(String, String), (f32, String)>,
    /// Where the loop is now (track content and range).
    pub place: String,
    last_tick: Option<Instant>,
    seed: u64,
}

impl Default for Listen {
    fn default() -> Self {
        Listen {
            log: Vec::new(),
            current: None,
            prev: None,
            gain: 0.0,
            line: String::new(),
            diff: String::new(),
            cycle: None,
            cycle_secs: 8.0,
            blind: false,
            compare_pos: 0,
            prefetch: Vec::new(),
            lufs: HashMap::new(),
            place: String::new(),
            last_tick: None,
            seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(7),
        }
    }
}

impl Listen {
    /// The measured loudness of a sound on the current loop.
    pub fn loudness(&self, key: &str) -> Option<f32> {
        self.lufs
            .get(&(key.to_string(), self.place.clone()))
            .map(|x| x.0)
    }

    /// The common level: the quietest of everything heard or measured
    /// ahead on this loop.
    fn reference(&self) -> Option<f32> {
        let keys = self
            .log
            .iter()
            .map(|e| &e.key)
            .chain(self.prefetch.iter().map(|p| &p.0));
        audition::reference(keys.filter_map(|k| self.loudness(k)))
    }

    /// The starred entries (at most four, for compare starred).
    pub fn starred(&self) -> Vec<usize> {
        (0..self.log.len())
            .filter(|&k| self.log[k].star)
            .take(4)
            .collect()
    }

    /// Whether names are hidden (blind listening, not revealed).
    pub fn hidden(&self) -> bool {
        self.blind && self.log.iter().any(|e| e.blind.is_some())
    }

    fn next_blind(&self) -> String {
        audition::blind_label(self.log.iter().filter(|e| e.blind.is_some()).count())
    }
}

/// The loop of track `i` in seconds from its start: its own, else the
/// loudest 15 seconds of its mix.
pub fn loop_of(st: &State, lay: &Layout, i: usize) -> Option<(f64, f64)> {
    let span = lay.tracks.get(i)?;
    let len = (span.end - span.start).max(0.0);
    if len <= 0.0 {
        return None;
    }
    let t = st.project.tracks.get(i)?;
    if let Some((a, b)) = t.listen_loop {
        let a = a.clamp(0.0, len);
        let b = b.clamp(a, len);
        if b - a >= 1.0 {
            return Some((a, b));
        }
    }
    let curve = st
        .info(i)
        .and_then(|x| x.mix.as_ref())
        .map(|m| m.short_term_curve.as_slice())
        .unwrap_or(&[]);
    Some(audition::loudest_window(curve, len, LOOP_SECS))
}

/// The selected track's loop on the timeline, in frames at the output's
/// rate (for the player).
pub fn loop_frames(st: &State, lay: &Layout) -> Option<(u64, u64)> {
    let i = st.selected;
    let (a, b) = loop_of(st, lay, i)?;
    let s = lay.tracks.get(i)?.start;
    let rate = st.out_rate.max(1) as f64;
    Some((((s + a) * rate) as u64, ((s + b) * rate) as u64))
}

pub fn set_loop(ctl: &Control, lp: Option<(u64, u64)>) {
    let (a, b) = lp.unwrap_or((0, 0));
    ctl.loop_a.store(a, Ordering::Relaxed);
    ctl.loop_b.store(b, Ordering::Relaxed);
}

impl App {
    pub fn listen(&self) -> MutexGuard<'_, Listen> {
        self.listen.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The values heard now, listening settings neutral.
    fn sound_now(&self) -> Vec<f32> {
        let mut v = self.shared.snapshot();
        neutral_listening(&mut v);
        v
    }

    // ------------------------------------------------------------ loop

    pub fn looping(&self) -> bool {
        self.ctl.looping.load(Ordering::Relaxed)
    }

    /// The loop on the timeline (seconds), whether on or not.
    pub fn loop_span(&self) -> Option<(f64, f64)> {
        let st = self.state();
        let lay = st.layout();
        let i = st.selected;
        let (a, b) = loop_of(&st, &lay, i)?;
        let s = lay.tracks.get(i)?.start;
        Some((s + a, s + b))
    }

    /// The loop on or off (L; Shift+L on the Timeline page). On: the
    /// playhead goes to the loop's start.
    pub fn toggle_loop(&self) {
        let on = !self.looping();
        self.set_looping(on);
    }

    pub fn set_looping(&self, on: bool) {
        self.ctl.looping.store(on, Ordering::Relaxed);
        if on {
            let lp = {
                let st = self.state();
                let lay = st.layout();
                loop_frames(&st, &lay)
            };
            set_loop(&self.ctl, lp);
            if let Some((a, _)) = lp {
                self.ctl.seek.store(a, Ordering::Relaxed);
                self.ctl.pos.store(a, Ordering::Relaxed);
            }
            if let Some((a, b)) = self.loop_span() {
                self.status(&format!(
                    "Loop {} to {} (L: loop off; drag on the position bar to change it)",
                    crate::lab::widgets::mmss(a),
                    crate::lab::widgets::mmss(b)
                ));
            }
        } else {
            self.status("Loop off");
        }
        self.changed();
    }

    /// Set the selected track's loop from a timeline range (seconds),
    /// kept with the project; the loop turns on.
    pub fn set_loop_range(&self, x0: f64, x1: f64) {
        let (a, b) = (x0.min(x1), x0.max(x1));
        {
            let mut st = self.state();
            let lay = st.layout();
            // The track the range starts in becomes the selected one.
            let i = lay
                .tracks
                .iter()
                .rposition(|s| a >= s.start)
                .unwrap_or(st.selected);
            let Some(span) = lay.tracks.get(i).cloned() else {
                return;
            };
            let la = (a - span.start).max(0.0);
            let lb = (b - span.start).min(span.end - span.start);
            if lb - la < 1.0 {
                return;
            }
            st.selected = i;
            if let Some(t) = st.project.tracks.get_mut(i) {
                t.listen_loop = Some((la, lb));
            }
            st.dirty = true;
        }
        self.set_looping(true);
        self.push_tone();
    }

    /// Back to the loudest 15 seconds.
    pub fn reset_loop(&self) {
        {
            let mut st = self.state();
            let i = st.selected;
            if let Some(t) = st.project.tracks.get_mut(i) {
                t.listen_loop = None;
            }
            st.dirty = true;
        }
        if self.looping() {
            self.set_looping(true);
        }
        self.push_tone();
    }

    /// Stopped with tracks loaded: play the loop (it turns on).
    pub fn play_audition(&self) {
        if self.ctl.playing.load(Ordering::Relaxed) || self.state().project.tracks.is_empty() {
            return;
        }
        self.set_looping(true);
        self.ctl.playing.store(true, Ordering::Relaxed);
    }

    // ------------------------------------------------------------ auditions

    /// Change the sound as one undoable step and log it as a candidate:
    /// heard at once (it starts playing at the loop when stopped), level
    /// matched, with a line on what changed.
    pub fn audition(
        &self,
        label: &str,
        preset: Option<&str>,
        f: impl FnOnce(&mut nirumasterlab_core::project::Project, &mut Vec<f32>),
    ) {
        let before = self.sound_now();
        self.edit_sound(label, preset, f);
        self.play_audition();
        self.note(label, &before);
    }

    /// Log what plays now as a candidate called `label` (the A of an AI
    /// ASSIST card's A/B), so it is level matched with what comes next.
    pub fn log_sound(&self, label: &str) {
        let now = self.sound_now();
        self.note(label, &now);
    }

    /// Log what plays now as `label` and say what changed from `before`.
    fn note(&self, label: &str, before: &[f32]) {
        let after = self.sound_now();
        let key = sound_key(&after);
        let preset = self.shared.preset_name();
        let diff = audition::describe_change(before, &after);
        let (name, hidden) = {
            let mut l = self.listen();
            let k = match l.log.iter().position(|e| e.key == key) {
                Some(k) => k,
                None => {
                    let blind = l.blind.then(|| l.next_blind());
                    l.log.push(Entry {
                        label: label.to_string(),
                        preset: preset.clone(),
                        values: after.clone(),
                        key: key.clone(),
                        secs: 0.0,
                        star: false,
                        blind,
                    });
                    trim_log(&mut l);
                    l.log.len() - 1
                }
            };
            if l.current != Some(k) {
                l.prev = l.current;
                l.current = Some(k);
            }
            l.diff = diff.clone();
            let hidden = l.hidden();
            (l.log[k].name(hidden), hidden)
        };
        if hidden {
            // Blind: the LCD shows the letter, not the preset.
            if let Ok(mut m) = self.shared.preset.lock() {
                m.name = name.clone();
            }
            self.status(&format!("{name} (blind)"));
        } else {
            self.status(&format!("{name}: {diff}"));
        }
        self.changed();
    }

    /// The values a style gets at a target: the mix-adapted preset (what
    /// MASTER ALBUM applies) when the mixes are measured, else the bare
    /// preset at the target.
    pub fn style_values(&self, style: usize, target: Target) -> (String, Vec<f32>) {
        let s = &STYLES[style.min(STYLES.len() - 1)];
        if let Some(sg) = self.suggestion_for(style, target) {
            return (sg.preset, sg.values);
        }
        let mut v = nirumasterlab_core::presets::factory()
            .into_iter()
            .find(|p| p.name == s.preset)
            .map(|p| p.values)
            .unwrap_or_else(defaults);
        v[LOUDNESS] = s.lufs_of(target);
        (s.preset.to_string(), v)
    }

    /// Hear a style at a target (one undo step): the mix-adapted preset,
    /// an active reference match taken off (it was made for the old
    /// sound; MATCH again to match this one).
    pub fn audition_style(&self, style: usize, target: Target) {
        let style = style.min(STYLES.len() - 1);
        let s = &STYLES[style];
        let (preset, values) = self.style_values(style, target);
        let had_match = self.state().project.matched.active();
        // Between songs: the choice made on the Start page for this
        // style, else the style's default (as MASTER ALBUM and Assist).
        let between = crate::lab::between::start_value(self.state().qs_between, style);
        self.audition(
            &format!("{}, {}", s.name, target.name()),
            Some(&preset),
            |p, m| {
                for (i, v) in values.iter().enumerate().take(COUNT) {
                    if !PARAMS[i].keep {
                        m[i] = *v;
                    }
                }
                m[LEVEL_MATCH] = if between { 1.0 } else { 0.0 };
                p.style = s.category.to_string();
                p.matched = Match::default();
            },
        );
        {
            let mut st = self.state();
            st.qs_style = Some(style);
            st.qs_target = Some(target);
            if had_match {
                st.match_ref = None;
            }
        }
        crate::lab::prefs::update(|x| x.style = s.name.to_string());
        if had_match {
            self.status(&format!(
                "{}, {}: the reference match is off (MATCH again for this style)",
                s.name,
                target.name()
            ));
        }
    }

    /// The target word now, else the style's default (stepping styles
    /// keeps the word).
    pub fn word_now(&self) -> Target {
        let st = self.state().qs_target;
        self.target_now()
            .or(st)
            .unwrap_or(STYLES[self.style_now()].default)
    }

    /// `[` and `]`: the style before or after, at the same target word.
    pub fn step_style(&self, delta: i32) {
        // The quick start steps from the style it shows; elsewhere from
        // the style mastered in.
        let cur = if crate::lab::page(&self.shared) == crate::lab::PAGE_START {
            let q = self.state().qs_style;
            q.or_else(|| self.suggestion().map(|s| s.style))
        } else {
            None
        }
        .unwrap_or_else(|| self.style_now());
        // In the listed order (grouped), as the Start page lists them.
        let k = nirumasterlab_core::easy::step_style(cur, delta);
        let t = self.word_now();
        self.audition_style(k, t);
    }

    /// 1, 2, 3: Dynamic, Balanced, Loud. On the quick start the chosen
    /// style is applied at it (mix adapted); elsewhere only the loudness
    /// moves (the rest of the sound stays as tuned).
    pub fn audition_target(&self, t: Target, whole_style: bool) {
        if whole_style {
            let style = {
                let st = self.state();
                st.qs_style
            }
            .or_else(|| self.suggestion().map(|s| s.style))
            .unwrap_or_else(|| self.style_now());
            self.audition_style(style, t);
            return;
        }
        let s = &STYLES[self.style_now()];
        let v = PARAMS[LOUDNESS].sanitize(s.lufs_of(t));
        self.audition(&format!("{}, {}", s.name, t.name()), None, |_, m| {
            m[LOUDNESS] = v
        });
        self.state().qs_target = Some(t);
    }

    /// The factory presets of a style (its variants).
    pub fn style_presets(style: usize) -> Vec<String> {
        let cat = STYLES[style.min(STYLES.len() - 1)].category;
        nirumasterlab_core::presets::factory()
            .into_iter()
            .filter(|p| p.category == cat)
            .map(|p| p.name)
            .collect()
    }

    /// Hear one of a style's factory presets at the target word now, mix
    /// adapted like the style.
    pub fn audition_preset(&self, style: usize, name: &str) {
        let Some(pr) = nirumasterlab_core::presets::factory()
            .into_iter()
            .find(|p| p.name == name)
        else {
            return;
        };
        let t = self.word_now();
        let s = &STYLES[style.min(STYLES.len() - 1)];
        let lufs = s.lufs_of(t);
        let values = match self.mix_features_now() {
            Some(f) => nirumasterlab_core::suggest::suggest_for(&f, style, &pr.values, t).values,
            None => {
                let mut v = pr.values.clone();
                v[LOUDNESS] = lufs;
                v
            }
        };
        self.audition(&format!("{name}, {}", t.name()), Some(name), |p, m| {
            for (i, v) in values.iter().enumerate().take(COUNT) {
                if !PARAMS[i].keep {
                    m[i] = *v;
                }
            }
            p.style = s.category.to_string();
            p.matched = Match::default();
        });
    }

    /// Recall a log entry (one undo step).
    pub fn recall_entry(&self, k: usize) {
        let Some(e) = self.listen().log.get(k).cloned() else {
            return;
        };
        let factory = nirumasterlab_core::presets::factory()
            .iter()
            .any(|p| p.name == e.preset);
        let label = e.label.clone();
        let style = nirumasterlab_core::easy::style_of_preset(&e.preset);
        self.audition(&label, factory.then_some(e.preset.as_str()), |p, m| {
            for (i, v) in e.values.iter().enumerate().take(COUNT) {
                if !PARAMS[i].keep {
                    m[i] = *v;
                }
            }
            if let Some(k) = style {
                p.style = STYLES[k].category.to_string();
            }
        });
    }

    // ------------------------------------------------------------ variants

    /// Variant `k` (a snapshot: the master and every track chain), one
    /// undo step, level matched to the other variants.
    pub fn recall_variant(&self, k: usize) {
        let Some(s) = self.state().project.snapshots.get(k).cloned() else {
            self.status(&format!(
                "Variant {} is empty: click its slot to keep the sound there",
                k + 1
            ));
            return;
        };
        let factory = nirumasterlab_core::presets::factory()
            .iter()
            .any(|p| p.name == s.preset);
        let style = nirumasterlab_core::easy::style_of_preset(&s.preset);
        self.audition(&s.name, factory.then_some(s.preset.as_str()), |p, m| {
            for (i, v) in s.master.iter().enumerate().take(COUNT) {
                if !PARAMS[i].keep {
                    m[i] = *v;
                }
            }
            // The style follows the variant (Assist shows it).
            if let Some(k) = style {
                p.style = STYLES[k].category.to_string();
            }
            for (t, c) in p.tracks.iter_mut().zip(&s.tracks) {
                t.set_chain(*c);
            }
        });
        self.state().snapshot = Some(k);
    }

    /// Keep the sound in variant slot `k` (one undo step).
    pub fn store_variant(&self, k: usize) {
        let mut master = self.shared.snapshot();
        neutral_listening(&mut master);
        let preset = self.shared.preset_name();
        let cur = {
            let l = self.listen();
            l.current
                .and_then(|c| l.log.get(c))
                .map(|e| e.label.clone())
        };
        let name = cur.unwrap_or_else(|| format!("Variant {}", k + 1));
        self.edit("Keep variant", |p, _| {
            let snap = Snapshot {
                name: name.clone(),
                preset,
                master,
                tracks: p.tracks.iter().map(|t| t.chain()).collect(),
            };
            if k < p.snapshots.len() {
                p.snapshots[k] = snap;
            } else {
                p.snapshots.push(snap);
            }
        });
        {
            let mut st = self.state();
            let n = st.project.snapshots.len();
            st.snapshot = Some(k.min(n.saturating_sub(1)));
        }
        self.prefetch_variants();
        self.status(&format!("Kept in variant {} (Alt+{})", k + 1, k + 1));
    }

    /// The album's features from the measured mixes.
    fn mix_features_now(&self) -> Option<nirumasterlab_core::suggest::Features> {
        let st = self.state();
        let v: Vec<_> = (0..st.project.tracks.len())
            .filter_map(|i| st.info(i).and_then(|x| x.mix.as_ref()))
            .map(nirumasterlab_core::suggest::features)
            .collect();
        nirumasterlab_core::suggest::album_features(&v)
    }

    /// The three variants the mixes suggest: the closest style at its
    /// suggested target, the next closest at the same target, and the
    /// closest at the other end (Loud, or Dynamic when Loud was chosen).
    pub fn variant_plan(&self) -> Option<Vec<(usize, Target)>> {
        let f = self.mix_features_now()?;
        let genre = self.state().project.album.genre.clone();
        let sg = nirumasterlab_core::suggest::suggest(&f, &genre);
        let ranked = nirumasterlab_core::suggest::ranked(&f, &genre);
        let next = ranked
            .iter()
            .map(|r| r.0)
            .find(|&k| k != sg.style)
            .unwrap_or((sg.style + 1) % STYLES.len());
        let other = if sg.target == Target::Loud {
            Target::Dynamic
        } else {
            Target::Loud
        };
        Some(vec![
            (sg.style, sg.target),
            (next, sg.target),
            (sg.style, other),
        ])
    }

    /// MAKE 3 VARIANTS: slots 1 to 3 from the suggestion (one undo step),
    /// measured ahead so they are matched to each other at once.
    pub fn make_variants(&self) {
        let Some(plan) = self.variant_plan() else {
            self.status("Waiting for the mixes to be measured");
            return;
        };
        let snaps: Vec<Snapshot> = plan
            .iter()
            .map(|&(s, t)| {
                let (preset, mut values) = self.style_values(s, t);
                neutral_listening(&mut values);
                Snapshot {
                    name: format!("{}, {}", STYLES[s].name, t.name()),
                    preset,
                    master: values,
                    tracks: Vec::new(),
                }
            })
            .collect();
        self.edit("Make 3 variants", |p, _| {
            for (k, mut s) in snaps.into_iter().enumerate() {
                s.tracks = p.tracks.iter().map(|t| t.chain()).collect();
                if k < p.snapshots.len() {
                    p.snapshots[k] = s;
                } else {
                    p.snapshots.push(s);
                }
            }
        });
        self.prefetch_variants();
        self.recall_variant(0);
        self.status("3 variants: Alt+1, Alt+2, Alt+3 (level matched to each other)");
    }

    /// Measure every variant ahead on the loop.
    fn prefetch_variants(&self) {
        let snaps = self.state().project.snapshots.clone();
        let mut l = self.listen();
        for s in snaps.iter().take(SLOTS) {
            let mut v = s.master.clone();
            neutral_listening(&mut v);
            let key = sound_key(&v);
            if !l.prefetch.iter().any(|p| p.0 == key) {
                l.prefetch.push((key, s.name.clone(), v));
            }
        }
    }

    // ------------------------------------------------------------ cycle

    /// Listen through every style (P): each one in turn every N seconds
    /// over the loop, level matched; again: stop.
    pub fn toggle_cycle(&self) {
        if self.listen().cycle.is_some() {
            self.listen().cycle = None;
            self.status("Stopped listening through the styles");
            self.changed();
            return;
        }
        if self.state().project.tracks.is_empty() {
            self.status("Add the songs first");
            return;
        }
        let t = self.word_now();
        let (blind, seed, secs) = {
            let l = self.listen();
            (l.blind, l.seed, l.cycle_secs)
        };
        let order: Vec<usize> = if blind {
            audition::shuffle(STYLES.len(), seed)
        } else {
            (0..STYLES.len()).collect()
        };
        // Every style measured ahead, so the level is the same from the
        // first switch on.
        let pre: Vec<(String, String, Vec<f32>)> = order
            .iter()
            .map(|&s| {
                let (_, mut v) = self.style_values(s, t);
                neutral_listening(&mut v);
                (sound_key(&v), STYLES[s].name.to_string(), v)
            })
            .collect();
        {
            let mut l = self.listen();
            for p in pre {
                if !l.prefetch.iter().any(|x| x.0 == p.0) {
                    l.prefetch.push(p);
                }
            }
            l.cycle = Some(Cycle {
                order: order.clone(),
                pos: 0,
                next: Instant::now() + Duration::from_secs_f32(secs),
                target: Some(t),
            });
        }
        self.audition_style(order[0], t);
        self.play_audition();
    }

    /// The next style of the cycle (the auditioner calls this).
    fn step_cycle(&self) {
        let next = {
            let mut l = self.listen();
            let secs = l.cycle_secs;
            let Some(c) = l.cycle.as_mut() else { return };
            c.pos = (c.pos + 1) % c.order.len().max(1);
            c.next = Instant::now() + Duration::from_secs_f32(secs);
            (c.order[c.pos], c.target)
        };
        self.audition_style(next.0, next.1.unwrap_or(STYLES[next.0].default));
    }

    pub fn set_cycle_secs(&self, secs: f32) {
        let mut l = self.listen();
        l.cycle_secs = secs.clamp(3.0, 60.0).round();
    }

    // ------------------------------------------------------------ stars, blind

    /// Star (or unstar) what plays now (F).
    pub fn star_current(&self) {
        let msg = {
            let mut l = self.listen();
            let hidden = l.hidden();
            match l.current {
                Some(k) => {
                    let e = &mut l.log[k];
                    e.star = !e.star;
                    format!(
                        "{} {}",
                        e.name(hidden),
                        if e.star { "starred" } else { "unstarred" }
                    )
                }
                None => "Choose a style, target or variant first".into(),
            }
        };
        self.status(&msg);
        self.changed();
    }

    pub fn toggle_star(&self, k: usize) {
        if let Some(e) = self.listen().log.get_mut(k) {
            e.star = !e.star;
        }
        self.changed();
    }

    /// Compare starred (C): the next starred candidate (2 to 4).
    pub fn compare_starred(&self) {
        let k = {
            let mut l = self.listen();
            let s = l.starred();
            if s.len() < 2 {
                None
            } else {
                // From the one playing, the next starred one.
                let at = l
                    .current
                    .and_then(|c| s.iter().position(|&x| x == c))
                    .map(|p| (p + 1) % s.len())
                    .unwrap_or(l.compare_pos % s.len());
                l.compare_pos = at;
                l.cycle = None;
                Some(s[at])
            }
        };
        match k {
            Some(k) => self.recall_entry(k),
            None => self.status("Star two to four candidates first (F stars what plays)"),
        }
    }

    /// Blind listening on or off: names become letters in a shuffled
    /// order (the starred ones first) until REVEAL.
    pub fn toggle_blind(&self) {
        let on = {
            let mut l = self.listen();
            l.blind = !l.blind;
            for e in l.log.iter_mut() {
                e.blind = None;
            }
            if l.blind {
                l.seed = l.seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let n = l.log.len();
                let order = audition::shuffle(n, l.seed);
                for (pos, &k) in order.iter().enumerate() {
                    l.log[k].blind = Some(audition::blind_label(pos));
                }
            }
            l.blind
        };
        self.status(if on {
            "Blind: names hidden until REVEAL"
        } else {
            "Blind off"
        });
        self.changed();
    }

    /// Show the names again (the log keeps the letters beside them).
    pub fn reveal(&self) {
        let line = {
            let mut l = self.listen();
            l.blind = false;
            let v: Vec<String> = l
                .log
                .iter()
                .filter_map(|e| e.blind.as_ref().map(|b| format!("{b} = {}", e.label)))
                .collect();
            v.join(", ")
        };
        // The LCD shows the real preset again.
        let cur = self.listen().current;
        if let Some(e) = cur.and_then(|k| self.listen().log.get(k).cloned()) {
            if let Ok(mut m) = self.shared.preset.lock() {
                m.name = e.preset.clone();
            }
        }
        self.status(if line.is_empty() {
            "Nothing was blind"
        } else {
            &line
        });
        self.changed();
    }

    pub fn clear_log(&self) {
        let mut l = self.listen();
        l.log.clear();
        l.current = None;
        l.prev = None;
        l.prefetch.clear();
        l.cycle = None;
        l.line.clear();
        l.diff.clear();
        drop(l);
        self.ctl.match_gain.set(0.0);
        self.changed();
    }

    // ------------------------------------------------------------ holds

    /// Hold to hear the delta (D) or the original (O); false lets go.
    pub fn hold(&self, mode: u8, on: bool) {
        let now = self.ctl.listen.load(Ordering::Relaxed);
        if on && now != mode {
            self.ctl.listen.store(mode, Ordering::Relaxed);
            self.status(match mode {
                LISTEN_DELTA => "DELTA: what the master adds or takes away (let go: the master)",
                _ => "ORIGINAL: the mix, level matched (let go: the master)",
            });
            self.changed();
        } else if !on && now == mode {
            self.ctl.listen.store(LISTEN_NORMAL, Ordering::Relaxed);
            self.changed();
        }
    }

    pub fn holding(&self) -> u8 {
        self.ctl.listen.load(Ordering::Relaxed)
    }

    /// The level matched toggle (also the snapshots' LEVEL MATCH).
    pub fn level_matched(&self) -> bool {
        self.state().snap_match
    }

    pub fn toggle_level_matched(&self) {
        let on = {
            let mut st = self.state();
            st.snap_match = !st.snap_match;
            st.snap_match
        };
        self.status(if on {
            "Level matched: every candidate at the quietest one's level"
        } else {
            "Level match off: candidates at their own level"
        });
        self.changed();
    }

    /// The LCD's note while listening through the styles.
    pub fn listen_note(&self) -> Option<String> {
        let l = self.listen();
        let c = l.cycle.as_ref()?;
        let left = c
            .next
            .saturating_duration_since(Instant::now())
            .as_secs_f32();
        let name = l
            .current
            .and_then(|k| l.log.get(k))
            .map(|e| e.name(l.hidden()))
            .unwrap_or_default();
        Some(format!(
            "{} {}/{} ({:.0} S)",
            name.to_uppercase(),
            c.pos + 1,
            c.order.len(),
            left.ceil()
        ))
    }
}

fn trim_log(l: &mut Listen) {
    while l.log.len() > LOG_MAX {
        let cur = l.current;
        let Some(k) = (0..l.log.len()).find(|&i| !l.log[i].star && Some(i) != cur) else {
            break;
        };
        l.log.remove(k);
        let fix = |x: Option<usize>| match x {
            Some(i) if i > k => Some(i - 1),
            Some(i) if i == k => None,
            o => o,
        };
        l.current = fix(l.current);
        l.prev = fix(l.prev);
    }
}

/// What the auditioner needs about the loop: its place key, the audio of
/// the loop with a little before it, the track's tone and the levels of
/// what plays now (offline `Level`) with the target they were found for.
struct Place {
    key: String,
    l: Vec<f32>,
    r: Vec<f32>,
    pre: usize,
    rate: u32,
    tone: nirumasterlab_core::chain::TrackTone,
    base: Level,
    base_target: f32,
    offset: f32,
}

fn place_now(app: &App, values: &[f32]) -> Option<Place> {
    let st = app.state();
    let i = st.selected;
    let lay = st.layout();
    let (a, b) = loop_of(&st, &lay, i)?;
    let k = st.keys.get(i)?.clone();
    let clip: Arc<Clip> = st.audio.get(&k)?.clone();
    let rate = st.out_rate.max(1);
    let t = st.project.tracks.get(i)?;
    let inf = st.info(i);
    let manual = values[LEVEL_MODE] >= 0.5;
    let (base, base_target) = match (&st.project.level_lock, manual, inf) {
        (_, true, _) => (Level::Manual, values[LOUDNESS]),
        (Some(lk), false, _) => (
            Level::Fixed {
                auto_in: lk.auto_in,
                drive: lk.drive + t.offset + values[DRIVE],
            },
            values[LOUDNESS],
        ),
        (None, false, Some(x)) if x.master.is_some() => (
            Level::Fixed {
                auto_in: x.auto_in,
                drive: x.auto_drive + values[DRIVE],
            },
            x.measured_target.unwrap_or(values[LOUDNESS]),
        ),
        _ => return None,
    };
    let s0 = ((a * rate as f64) as usize).min(clip.l.len());
    let s1 = ((b * rate as f64) as usize).min(clip.l.len());
    if s1 <= s0 + rate as usize {
        return None;
    }
    let pre = s0.min(3 * rate as usize);
    let key = format!("{k}#{a:.2}-{b:.2}#{:?}", st.project.tone_of(i));
    Some(Place {
        key,
        l: clip.l[s0 - pre..s1].to_vec(),
        r: clip.r[s0 - pre..s1].to_vec(),
        pre,
        rate,
        tone: st.project.tone_of(i),
        base,
        base_target,
        offset: t.offset,
    })
}

/// The levels a candidate plays with right after it is chosen: the
/// measured ones with the drive moved by the target's change (what the
/// player does until the master is measured again).
fn levels_for(p: &Place, values: &[f32]) -> Level {
    match p.base {
        Level::Fixed { auto_in, drive } if values[LEVEL_MODE] < 0.5 => Level::Fixed {
            auto_in,
            drive: drive + (values[LOUDNESS] - p.base_target),
        },
        Level::Fixed { .. } => Level::Manual,
        Level::Manual if values[LEVEL_MODE] < 0.5 => Level::Auto {
            target: values[LOUDNESS] + p.offset,
        },
        l => l,
    }
}

/// The loudness of the loop through `values` at `level` (LUFS).
fn loop_loudness(p: &Place, values: &[f32], level: Level) -> f32 {
    let mut v = values.to_vec();
    neutral_listening(&mut v);
    let (a, b, _) = offline::render_track(&v, Profile::Master, &p.tone, &p.l, &p.r, p.rate, level);
    let n = a.len().min(b.len());
    offline::integrated(&a[p.pre.min(n)..n], &b[p.pre.min(n)..n], p.rate)
}

/// The auditioner thread: time listened, the cycle's switches, the loop
/// kept inside its range, and the level match (measuring candidates on
/// the loop as needed, one at a time, at a low priority).
pub fn auditioner(app: Arc<App>) {
    lower_priority();
    while !app.quit.load(Ordering::Acquire) {
        let worked = audition_tick(&app);
        if !worked {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// One turn; true when it measured something (go again at once).
pub fn audition_tick(app: &App) -> bool {
    let playing = app.ctl.playing.load(Ordering::Relaxed);
    let values = app.sound_now();
    let key = sound_key(&values);
    // What plays now in the log (undo and redo move it too), and the
    // time listened.
    let due = {
        let mut l = app.listen();
        let now = Instant::now();
        let dt = l
            .last_tick
            .map(|t| now.duration_since(t).as_secs_f64())
            .unwrap_or(0.0);
        l.last_tick = Some(now);
        let k = l.log.iter().position(|e| e.key == key);
        if k != l.current {
            if k.is_some() {
                l.prev = l.current;
            }
            l.current = k;
        }
        if playing {
            if let Some(k) = l.current {
                l.log[k].secs += dt.min(1.0);
            }
        }
        playing && l.cycle.as_ref().is_some_and(|c| now >= c.next)
    };
    if due {
        app.step_cycle();
    }
    // The loop: keep the playhead inside it.
    if playing && app.looping() && !app.ctl.reference.load(Ordering::Relaxed) {
        let (a, b) = (
            app.ctl.loop_a.load(Ordering::Relaxed),
            app.ctl.loop_b.load(Ordering::Relaxed),
        );
        let pos = app.ctl.pos.load(Ordering::Relaxed);
        if b > a && (pos + 2400 < a || pos > b + 9600) {
            app.ctl.seek.store(a, Ordering::Relaxed);
            app.ctl.pos.store(a, Ordering::Relaxed);
        }
    }
    let matched = app.level_matched();
    let current = app.listen().current;
    if !matched || current.is_none() {
        let was = app.ctl.match_gain.get();
        if was != 0.0 {
            app.ctl.match_gain.set(0.0);
        }
        let mut l = app.listen();
        l.gain = 0.0;
        l.line = if current.is_none() {
            String::new()
        } else {
            "Level match off: each candidate at its own level".into()
        };
        return false;
    }
    let Some(place) = place_now(app, &values) else {
        return false;
    };
    // The one playing, measured with the levels it plays with.
    let level = levels_for(&place, &values);
    let tag = format!("{level:?}");
    let need = {
        let mut l = app.listen();
        if l.place != place.key {
            l.place = place.key.clone();
        }
        let have = l.lufs.get(&(key.clone(), place.key.clone()));
        if have.is_none_or(|h| h.1 != tag) {
            Some((key.clone(), values.clone(), level, tag))
        } else {
            // Then whatever was heard or prefetched and is not measured
            // on this loop yet (estimated with the levels it would get).
            let n = l.log.len();
            let todo = l
                .log
                .iter()
                .enumerate()
                .filter(|(k, e)| e.star || k + RECENT >= n)
                .map(|(_, e)| (e.key.clone(), e.values.clone()))
                .chain(l.prefetch.iter().map(|p| (p.0.clone(), p.2.clone())))
                .find(|(k, _)| !l.lufs.contains_key(&(k.clone(), place.key.clone())));
            todo.map(|(k, v)| {
                let lv = levels_for(&place, &v);
                (k, v, lv, String::from("estimate"))
            })
        }
    };
    if let Some((k, v, lv, tag)) = need {
        let lufs = loop_loudness(&place, &v, lv);
        app.listen()
            .lufs
            .insert((k, place.key.clone()), (lufs, tag));
        update_gain(app);
        return true;
    }
    update_gain(app);
    false
}

/// The match gain and the line from what is measured.
fn update_gain(app: &App) {
    let (gain, line) = {
        let mut l = app.listen();
        let Some(k) = l.current else { return };
        let hidden = l.hidden();
        let e = &l.log[k];
        let name = e.name(hidden);
        let cur = l.loudness(&e.key);
        let prev = l
            .prev
            .and_then(|p| l.log.get(p))
            .and_then(|p| l.loudness(&p.key).map(|x| (p.name(hidden), x)));
        let r = l.reference();
        let gain = match (r, cur) {
            (Some(r), Some(c)) => audition::compensation(r, c),
            _ => 0.0,
        };
        let line = audition::level_line(
            &name,
            cur.unwrap_or(-100.0),
            prev.as_ref().map(|(n, x)| (n.as_str(), *x)),
            gain,
        );
        l.gain = gain;
        l.line = line.clone();
        (gain, line)
    };
    if (app.ctl.match_gain.get() - gain).abs() > 1e-4 {
        app.ctl.match_gain.set(gain);
        let _ = line;
        app.changed();
    }
}

/// Hold keys and buttons: which listening mode a keysym holds.
pub fn hold_mode(sym: u32) -> Option<u8> {
    match char::from_u32(sym).map(|c| c.to_ascii_lowercase()) {
        Some('d') => Some(LISTEN_DELTA),
        Some('o') => Some(LISTEN_ORIGINAL),
        _ => None,
    }
}

/// A key let go (the kit's `key_up`): ends a held listening mode.
pub fn key_up(sym: u32, _shared: &niruaudio::shared::Shared) {
    let Some(a) = crate::lab::app::app() else {
        return;
    };
    if let Some(m) = hold_mode(sym) {
        a.hold(m, false);
    }
}

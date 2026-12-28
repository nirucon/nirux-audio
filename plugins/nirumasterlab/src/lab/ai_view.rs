//! The AI ASSIST page (0.60, Ctrl+Alt+A or MORE > AI): optional AI help
//! for a job, off until it is turned on here. Four tasks:
//!
//! - CLIENT BRIEF: paste the client's e-mail; the proposed job comes as
//!   action cards (titles, order, song starts refined by the audio,
//!   deliverables, notes for special requests).
//! - FEEDBACK: say what you hear; the places it means and the moves.
//! - EXPLAIN: the checks, a report, a word, in plain language.
//! - REPLY: a draft reply to the client, editable, with COPY.
//!
//! Nothing leaves the machine before WHAT WILL BE SENT was shown and SEND
//! pressed; MANUAL sends nothing. Audio is never sent. Every card is one
//! undo step; a card that changes the sound has A/B, level matched
//! through the listening log (`listen`), so B is judged, not its level.
use crate::lab::app::{app, App};
use crate::lab::fields::{self, scratch, set_scratch, FieldId};
use crate::lab::summary::wrap;
use crate::lab::widgets::{btn, caption, clear_hits, find, fit, ink, panel, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::{Key, KeyEvent};
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;
use nirumasterlab_core::ai::cards::{prepare, Card, State};
use nirumasterlab_core::ai::measure::Profile;
use nirumasterlab_core::ai::payload::{check_lines, outgoing, Input, Outgoing};
use nirumasterlab_core::ai::tasks::{exchange, parse_answer, Task};
use nirumasterlab_core::ai::{self, Level, Settings};
use nirumasterlab_core::project::Project;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::Instant;

pub const ID_AI: u32 = 47;

const TASK: u32 = 1;
const SETTINGS: u32 = 2;
const ASK: u32 = 3;
const PASTE: u32 = 4;
const CLEAR: u32 = 5;
const SEND: u32 = 6;
const CANCEL: u32 = 7;
const APPLY: u32 = 8;
const SKIP: u32 = 9;
const AB: u32 = 10;
const UNDO: u32 = 11;
const APPLY_ALL: u32 = 12;
const COPY: u32 = 13;
const EDIT: u32 = 14;
const ON: u32 = 15;
const LEVEL: u32 = 16;
const NAMES: u32 = 17;
const MODEL: u32 = 18;
const FOR_MASTER: u32 = 19;
const FOR_HELP: u32 = 20;
const TEST: u32 = 21;
const CAP_DOWN: u32 = 22;
const CAP_UP: u32 = 23;
const QUICK: u32 = 24;
const CARDS_AREA: u32 = 25;
const PREVIEW_AREA: u32 = 26;

/// What is being heard on a sound card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

/// A request shown in WHAT WILL BE SENT.
#[derive(Clone)]
pub struct Pending {
    pub task: Task,
    pub ex: niruai::Exchange,
    pub data: Outgoing,
    pub model: String,
    pub cost: Option<f64>,
    pub user_text: String,
}

/// The page's state.
pub struct View {
    pub task: Task,
    pub settings: Settings,
    pub show_settings: bool,
    /// The pasted e-mail (CLIENT BRIEF), as pasted.
    pub brief: String,
    pub preparing: bool,
    pub pending: Option<Pending>,
    /// Waiting for an answer: since when, and the flag that stops waiting.
    pub busy: Option<(Instant, String, Arc<AtomicBool>)>,
    pub say: String,
    pub reply: String,
    pub dropped: Vec<String>,
    pub error: String,
    pub cards: Vec<Card>,
    /// Each card's undo step name ("AI 3: Title 1").
    pub labels: Vec<String>,
    /// Cards that changed nothing when applied (it was so already): no
    /// undo step to follow.
    pub already: std::collections::HashSet<usize>,
    /// The sound card heard (A or B).
    pub hearing: Option<(usize, Side)>,
    pub card_scroll: usize,
    pub preview_scroll: usize,
    pub answer_scroll: usize,
    /// The model row picked in the settings.
    pub model_sel: usize,
    pub test_line: String,
    /// Rows and spots per track by what they were measured from.
    pub profiles: HashMap<String, Profile>,
    /// The reply draft's file while it is edited in an editor (and when
    /// it was last read).
    pub reply_file: Option<(PathBuf, Option<std::time::SystemTime>)>,
}

impl Default for View {
    fn default() -> Self {
        View {
            task: Task::Brief,
            settings: ai::load_settings(),
            show_settings: false,
            brief: String::new(),
            preparing: false,
            pending: None,
            busy: None,
            say: String::new(),
            reply: String::new(),
            dropped: Vec::new(),
            error: String::new(),
            cards: Vec::new(),
            labels: Vec::new(),
            already: Default::default(),
            hearing: None,
            card_scroll: 0,
            preview_scroll: 0,
            answer_scroll: 0,
            model_sel: 0,
            test_line: String::new(),
            profiles: HashMap::new(),
            reply_file: None,
        }
    }
}

static VIEW: LazyLock<Mutex<View>> = LazyLock::new(|| Mutex::new(View::default()));
static GEN: AtomicU64 = AtomicU64::new(1);

pub fn view() -> MutexGuard<'static, View> {
    VIEW.lock().unwrap_or_else(|e| e.into_inner())
}

fn bump() {
    GEN.fetch_add(1, Ordering::Relaxed);
    if let Some(a) = app() {
        a.changed();
    }
}

pub fn look(_shared: &Shared) -> u64 {
    let v = view();
    let secs = v
        .busy
        .as_ref()
        .map(|b| b.0.elapsed().as_secs())
        .unwrap_or(0);
    let applied = app().map(|a| a.state().history.depth() as u64).unwrap_or(0);
    GEN.load(Ordering::Relaxed) ^ secs << 40 ^ applied << 20 ^ (v.preparing as u64) << 60
}

// ------------------------------------------------------------ settings

fn save_settings(s: &Settings) {
    if let Err(e) = ai::save_settings(s) {
        view().error = format!("Settings not saved: {e}");
    }
}

/// The model list, where its key files are, and what list it is.
fn models() -> (niruai::ModelList, PathBuf, &'static str) {
    ai::load_models()
}

/// The model a task would use now, by name ("" when none).
fn model_name(s: &Settings, task: Task) -> String {
    let (list, base, _) = models();
    ai::model_for(&list, &base, s, task.model_task())
        .map(|e| e.name.clone())
        .unwrap_or_default()
}

// ------------------------------------------------------------ requests

/// The project as the request describes it, the master's values and the
/// tracks' lengths.
fn snapshot(a: &App) -> (Project, Vec<f64>) {
    let p = a.project_sound();
    let st = a.state();
    let lay = st.layout();
    (p, lay.tracks.iter().map(|s| s.end - s.start).collect())
}

/// Start a request: measure what is missing (rows over time), then show
/// WHAT WILL BE SENT. Nothing is sent here.
pub fn ask() {
    let Some(a) = app() else { return };
    let (task, text, settings) = {
        let v = view();
        let t = if v.task == Task::Brief {
            v.brief.clone()
        } else {
            scratch(FieldId::AiAsk)
        };
        (v.task, t, v.settings.clone())
    };
    if !settings.enabled {
        view().error = "AI ASSIST is off: turn it on in SETTINGS".into();
        bump();
        return;
    }
    if settings.level == Level::Manual {
        view().error = "MANUAL: AI ASSIST sends nothing. Choose STEP or FULL in SETTINGS".into();
        bump();
        return;
    }
    if task == Task::Brief && text.trim().is_empty() {
        view().error = "Paste the client's e-mail first (PASTE or Ctrl+V)".into();
        bump();
        return;
    }
    if matches!(task, Task::Feedback | Task::Explain) && text.trim().is_empty() {
        view().error = format!(
            "Type what you {} first",
            if task == Task::Feedback {
                "hear"
            } else {
                "want explained"
            }
        );
        bump();
        return;
    }
    {
        let mut v = view();
        v.error.clear();
        v.preparing = true;
        v.pending = None;
    }
    bump();
    let a = a.clone();
    std::thread::spawn(move || {
        crate::lab::app::lower_priority();
        let r = build(&a, task, &text, &settings);
        let mut v = view();
        v.preparing = false;
        match r {
            Ok(p) => {
                v.preview_scroll = 0;
                v.pending = Some(p);
            }
            Err(e) => v.error = e,
        }
        drop(v);
        bump();
    });
}

/// The request for `task` (measuring rows over time where needed).
pub fn build(a: &App, task: Task, text: &str, settings: &Settings) -> Result<Pending, String> {
    let (p, lengths) = snapshot(a);
    // Rows over time from each track's master (the mixes when a track
    // cannot be measured); kept by what they were made from.
    let mut profiles: Vec<Option<Profile>> = Vec::new();
    if task == Task::Feedback || task == Task::Explain {
        for i in 0..p.tracks.len() {
            let key = format!(
                "{}|{}",
                a.state().keys.get(i).cloned().unwrap_or_default(),
                crate::lab::app::sound_key(&p.master)
            );
            let have = view().profiles.get(&key).cloned();
            let pr = match have {
                Some(x) => Some(x),
                None => nirumasterlab_core::mcp::measure_track(&p, i).ok().map(|m| {
                    let pr = m.profile;
                    view().profiles.insert(key.clone(), pr.clone());
                    pr
                }),
            };
            profiles.push(pr);
        }
    } else {
        profiles.resize(p.tracks.len(), None);
    }
    let checks = check_lines(&a.readiness());
    let st = a.state();
    let mixes: Vec<_> = (0..p.tracks.len())
        .map(|i| st.info(i).and_then(|x| x.mix.clone()))
        .collect();
    let masters: Vec<_> = (0..p.tracks.len())
        .map(|i| st.info(i).and_then(|x| x.master.clone()))
        .collect();
    drop(st);
    let data = outgoing(&Input {
        project: &p,
        master: &p.master,
        lengths,
        mixes: mixes.iter().map(Option::as_ref).collect(),
        masters: masters.iter().map(Option::as_ref).collect(),
        profiles: profiles.iter().map(Option::as_ref).collect(),
        checks,
        names: settings.names,
    });
    let (list, base, _) = models();
    let entry = ai::model_for(&list, &base, settings, task.model_task())
        .cloned()
        .ok_or("No model to ask: add a key or install Claude Code or OpenCode (SETTINGS)")?;
    let mut user = text.to_string();
    if task == Task::Reply {
        // The e-mail, when there is one, tells the language and the asks.
        let brief = view().brief.clone();
        if !brief.trim().is_empty() {
            user = format!("{user}\n\nThe client's e-mail:\n{brief}");
        }
    }
    let ex = exchange(task, &data.text, &user);
    let cost = niruai::chat::estimate_cost(&entry.caps, &ex);
    Ok(Pending {
        task,
        ex,
        data,
        model: entry.name.clone(),
        cost,
        user_text: user,
    })
}

/// SEND: the request goes (through the shared gate), the answer comes
/// back as text and cards.
pub fn send() {
    let Some(a) = app() else { return };
    let Some(p) = view().pending.take() else {
        return;
    };
    let settings = view().settings.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    view().busy = Some((Instant::now(), p.model.clone(), cancel.clone()));
    bump();
    let a = a.clone();
    std::thread::spawn(move || {
        let (list, base, _) = models();
        let r = match list.get(&p.model) {
            Some(e) => ai::send(&settings, e, &base, &p.ex).map_err(|e| e.message),
            None => Err(format!("{} is not in the model list", p.model)),
        };
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        match r {
            Ok(reply) => answered(&a, p.task, &reply.text),
            Err(e) => {
                let mut v = view();
                v.busy = None;
                v.error = e;
            }
        }
        bump();
    });
}

/// An answer: its text, and its cards with their times refined by the
/// audio and checked in order.
pub fn answered(a: &App, task: Task, text: &str) {
    let mut ans = parse_answer(task, text);
    let p = a.project_sound();
    let lens = a.state().lengths();
    let audio = |q: &Project, i: usize| nirumasterlab_core::timeline::compose_track(q, i).ok();
    prepare(&mut ans.cards, &p, &lens, &audio);
    let mut v = view();
    v.busy = None;
    v.say = ans.say;
    if task == Task::Reply || !ans.reply.is_empty() {
        v.reply = ans.reply;
        v.reply_file = None;
    }
    v.dropped = ans.dropped;
    let first = v.labels.len();
    v.labels.extend(
        ans.cards
            .iter()
            .enumerate()
            .map(|(k, c)| format!("AI {}: {}", first + k + 1, c.title)),
    );
    v.cards.extend(ans.cards);
    v.card_scroll = first;
    v.answer_scroll = 0;
}

/// CANCEL: drop the preview, or stop waiting.
pub fn cancel() {
    let mut v = view();
    if let Some((_, _, c)) = v.busy.take() {
        c.store(true, Ordering::Relaxed);
        v.error = "Stopped waiting: nothing was applied".into();
    }
    v.pending = None;
    drop(v);
    bump();
}

// ------------------------------------------------------------ cards

/// Whether card `k`'s step is in the history as done.
fn step_done(a: &App, label: &str) -> bool {
    a.state().history.list().iter().any(|(l, done)| {
        *done && (l == label || l.strip_prefix(crate::lab::app::SOUND) == Some(label))
    })
}

/// Cards follow undo and redo: an applied card whose step was undone is
/// pending again, a pending one whose step is done is applied.
fn sync_cards(a: &App) {
    let mut v = view();
    for k in 0..v.cards.len() {
        if v.already.contains(&k) {
            continue;
        }
        let label = v.labels[k].clone();
        let done = step_done(a, &label);
        let hearing_b = v.hearing == Some((k, Side::B));
        match v.cards[k].state {
            State::Applied if !done => v.cards[k].state = State::Pending,
            State::Pending if done && !hearing_b => v.cards[k].state = State::Applied,
            _ => {}
        }
    }
}

fn card_change(k: usize) -> Option<(Card, String)> {
    let v = view();
    Some((v.cards.get(k)?.clone(), v.labels.get(k)?.clone()))
}

/// Make card `k`'s change as one undo step called `label`.
fn make(a: &App, card: &Card, label: &str) -> Result<(), String> {
    let lens = a.state().lengths();
    let mut res = Ok(());
    if card.is_sound() {
        let preset = card.commands.iter().find_map(|c| c.preset());
        a.edit_sound(label, preset, |p, m| {
            p.master = m.clone();
            match card.apply(p, &lens) {
                Ok(_) => *m = p.master.clone(),
                Err(e) => res = Err(e),
            }
        });
    } else {
        a.edit(label, |p, l| {
            if let Err(e) = card.apply(p, l) {
                res = Err(e);
            }
        });
    }
    res
}

/// APPLY: keep the card (one undo step); while B is heard it is kept as
/// it is.
pub fn apply(k: usize) {
    let Some(a) = app() else { return };
    let Some((card, label)) = card_change(k) else {
        return;
    };
    if card.state != State::Pending {
        return;
    }
    let hearing = view().hearing;
    let r = match hearing {
        Some((h, Side::B)) if h == k => Ok(()),
        Some((h, Side::A)) if h == k => {
            a.redo();
            Ok(())
        }
        _ => {
            back_to_a(a);
            let d = a.state().history.depth();
            let r = make(a, &card, &label);
            if r.is_ok() && a.state().history.depth() == d {
                view().already.insert(k);
            }
            r
        }
    };
    let mut v = view();
    v.hearing = None;
    match r {
        Ok(()) => {
            v.cards[k].state = State::Applied;
            drop(v);
            a.status(&format!("Applied: {}", card.title));
        }
        Err(e) => v.cards[k].state = State::Invalid(e),
    }
    bump();
}

/// SKIP: leave it (a B heard goes back to A).
pub fn skip(k: usize) {
    let Some(a) = app() else { return };
    if view().hearing.is_some_and(|h| h.0 == k) {
        back_to_a(a);
    }
    let mut v = view();
    if let Some(c) = v.cards.get_mut(k) {
        if c.state == State::Pending {
            c.state = State::Skipped;
        }
    }
    drop(v);
    bump();
}

/// UNDO on an applied card: works while its step is the newest.
pub fn undo(k: usize) {
    let Some(a) = app() else { return };
    let Some((_, label)) = card_change(k) else {
        return;
    };
    if view().already.remove(&k) {
        // It changed nothing: there is no step to take back.
        if let Some(c) = view().cards.get_mut(k) {
            c.state = State::Pending;
        }
        bump();
        return;
    }
    let newest = a.state().history.undo_label().is_some_and(|l| {
        l == label || l.strip_prefix(crate::lab::app::SOUND) == Some(label.as_str())
    });
    if !newest {
        a.status("Undo the newer changes first (Ctrl+Z)");
        return;
    }
    a.undo();
    if let Some(c) = view().cards.get_mut(k) {
        c.state = State::Pending;
    }
    bump();
}

/// Leave a B heard (its step undone): A again.
fn back_to_a(a: &App) {
    let h = view().hearing.take();
    if let Some((k, Side::B)) = h {
        let label = view().labels.get(k).cloned().unwrap_or_default();
        let newest = a
            .state()
            .history
            .undo_label()
            .is_some_and(|l| l.ends_with(label.as_str()));
        if newest {
            a.undo();
        }
    }
}

/// A/B on a sound card: B is the card's change heard (an undo step that
/// APPLY keeps), A is the sound before; both are in the listening log,
/// so they play level matched.
pub fn ab(k: usize) {
    let Some(a) = app() else { return };
    let Some((card, label)) = card_change(k) else {
        return;
    };
    if !card.is_sound() || card.state != State::Pending {
        return;
    }
    let hearing = view().hearing;
    match hearing {
        Some((h, Side::B)) if h == k => {
            a.undo();
            view().hearing = Some((k, Side::A));
            a.status("HEARING A (before the card), level matched");
        }
        Some((h, Side::A)) if h == k => {
            a.redo();
            view().hearing = Some((k, Side::B));
            a.status("HEARING B (the card), level matched");
        }
        _ => {
            back_to_a(a);
            a.log_sound("Before the AI card");
            let lens = a.state().lengths();
            let preset = card.commands.iter().find_map(|c| c.preset());
            let mut ok = true;
            a.audition(&label, preset, |p, m| {
                p.master = m.clone();
                ok = card.apply(p, &lens).is_ok();
                *m = p.master.clone();
            });
            if ok {
                view().hearing = Some((k, Side::B));
            }
        }
    }
    bump();
}

/// APPLY ALL (FULL): every pending card in order, each its own step.
pub fn apply_all() {
    let n = view().cards.len();
    for k in 0..n {
        let pending = view().cards[k].state == State::Pending;
        if pending {
            apply(k);
        }
    }
}

// ------------------------------------------------------------ reply

// The reply names the version sent: the data carries the versions kept
// (`[[version]]`, with their notes) and the notes, the client's feedback
// among them.

/// EDIT: the draft in the text editor; it is read back when saved.
fn edit_reply() {
    let Some(a) = app() else { return };
    let dir = a
        .state()
        .project
        .path
        .as_ref()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir);
    let file = dir.join("AI reply draft.txt");
    let text = view().reply.clone();
    if std::fs::write(&file, &text).is_err() {
        view().error = format!("Could not write {}", file.display());
        bump();
        return;
    }
    let m = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    view().reply_file = Some((file.clone(), m));
    let _ = std::process::Command::new("xdg-open").arg(&file).spawn();
    a.status(&format!(
        "Editing {}: save it and the draft here follows",
        file.display()
    ));
    bump();
}

/// Read the draft back when the editor saved it.
fn follow_reply() {
    let mut v = view();
    let Some((file, seen)) = v.reply_file.clone() else {
        return;
    };
    let now = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    if now.is_some() && now != seen {
        if let Ok(t) = std::fs::read_to_string(&file) {
            v.reply = t;
        }
        v.reply_file = Some((file, now));
        drop(v);
        GEN.fetch_add(1, Ordering::Relaxed);
    }
}

// ------------------------------------------------------------ drawing

fn line(c: &mut Canvas, x: f32, y: f32, pal: &Palette, a: f32, text: &str) {
    c.text(Face::Sans, 9.5, x, y, Align::Left, ink(pal), a, text);
}

/// A line cut to fit `w`.
#[allow(clippy::too_many_arguments)]
fn fline(c: &mut Canvas, x: f32, y: f32, pal: &Palette, a: f32, text: &str, w: f32) {
    let t = fit(c, text, 9.5, w);
    line(c, x, y, pal, a, &t);
}

/// Text in a box, wrapped, from line `from`; returns the lines there are.
fn text_box(c: &mut Canvas, r: R, pal: &Palette, text: &str, from: usize, mono: bool) -> usize {
    let size = if mono { 8.5 } else { 9.5 };
    let mut lines = Vec::new();
    for para in text.split('\n') {
        if para.trim().is_empty() {
            lines.push(String::new());
            continue;
        }
        if mono {
            // Long JSON lines wrap by width.
            let mut cur = String::new();
            for ch in para.chars() {
                cur.push(ch);
                if c.text_width(Face::Mono, size, &cur, 0.0) > r.w - 12.0 {
                    lines.push(std::mem::take(&mut cur));
                }
            }
            if !cur.is_empty() {
                lines.push(cur);
            }
        } else {
            lines.extend(wrap(c, para, size, r.w - 12.0));
        }
    }
    let lh = size + 4.0;
    let fits = ((r.h - 8.0) / lh).floor().max(1.0) as usize;
    for (k, l) in lines.iter().skip(from).take(fits).enumerate() {
        c.text(
            if mono { Face::Mono } else { Face::Sans },
            size,
            r.x + 6.0,
            r.y + 4.0 + k as f32 * lh,
            Align::Left,
            ink(pal),
            0.9,
            l,
        );
    }
    if lines.len() > fits {
        c.text(
            Face::Sans,
            7.5,
            r.right() - 6.0,
            r.bottom() - 11.0,
            Align::Right,
            ink(pal),
            0.6,
            &format!(
                "{}-{} of {} (wheel)",
                from + 1,
                (from + fits).min(lines.len()),
                lines.len()
            ),
        );
    }
    lines.len()
}

pub fn draw(c: &mut Canvas, rect: R, shared: &Shared, pal: &Palette) {
    let _ = shared;
    clear_hits(ID_AI);
    let Some(a) = app() else { return };
    follow_reply();
    sync_cards(a);
    let x = rect.x + 10.0;
    let w = rect.w - 20.0;
    let (enabled, level, show_settings, task) = {
        let v = view();
        (
            v.settings.enabled,
            v.settings.level,
            v.show_settings,
            v.task,
        )
    };
    // The head: what it is, its level, the model.
    let head = if enabled {
        let s = view().settings.clone();
        let m = model_name(&s, task);
        format!(
            "AI ASSIST  {}  {}",
            level.label(),
            if m.is_empty() {
                "no model yet (SETTINGS)".into()
            } else {
                format!("asks {m}")
            }
        )
    } else {
        "AI ASSIST is off: nothing is sent and nothing starts".into()
    };
    c.text(
        Face::Sans,
        11.0,
        x,
        rect.y + 8.0,
        Align::Left,
        ink(pal),
        0.95,
        &head,
    );
    btn(
        c,
        ID_AI,
        R::new(rect.right() - 110.0, rect.y + 4.0, 100.0, 22.0),
        pal,
        "SETTINGS",
        show_settings || !enabled,
        Act::Cmd(SETTINGS),
        "AI ASSIST on or off, level, names, models, cost cap",
    );
    let body = R::new(x, rect.y + 34.0, w, rect.h - 40.0);
    if show_settings || !enabled {
        draw_settings(c, body, pal);
        return;
    }
    // The tasks.
    let tw = 120.0;
    for (k, t) in Task::ALL.iter().enumerate() {
        btn(
            c,
            ID_AI,
            R::new(x + k as f32 * (tw + 4.0), body.y, tw, 22.0),
            pal,
            t.label(),
            *t == task,
            Act::Pick(TASK, k),
            match t {
                Task::Brief => "Paste the client's e-mail: the job as cards",
                Task::Feedback => "Say what you hear: where it is and what to move",
                Task::Explain => "Checks, reports and settings in plain words",
                Task::Reply => "A draft reply to the client, with COPY",
            },
        );
    }
    let lw = ((w - 12.0) * 0.44).round();
    let left = R::new(x, body.y + 30.0, lw, body.h - 30.0);
    let right = R::new(x + lw + 12.0, body.y, w - lw - 12.0, body.h);
    draw_input(c, left, pal, task);
    draw_right(c, right, pal, level);
}

fn draw_input(c: &mut Canvas, r: R, pal: &Palette, task: Task) {
    let (brief, say, reply, error, preparing, ascroll, dropped) = {
        let v = view();
        (
            v.brief.clone(),
            v.say.clone(),
            v.reply.clone(),
            v.error.clone(),
            v.preparing,
            v.answer_scroll,
            v.dropped.clone(),
        )
    };
    let ask_label = match task {
        Task::Brief => "PROPOSE THE JOB",
        Task::Feedback => "FIND AND FIX",
        Task::Explain => "EXPLAIN",
        Task::Reply => "DRAFT A REPLY",
    };
    let top_h;
    if task == Task::Brief {
        top_h = (r.h * 0.5).round();
        let box_r = R::new(r.x, r.y + 12.0, r.w, top_h - 44.0);
        caption(c, r.x, r.y, pal, "THE CLIENT'S E-MAIL (SWEDISH OR ENGLISH)");
        panel(c, box_r, pal, "");
        if brief.trim().is_empty() {
            line(
                c,
                box_r.x + 8.0,
                box_r.y + 8.0,
                pal,
                0.55,
                Task::Brief.hint(),
            );
        } else {
            text_box(c, box_r, pal, &brief, 0, false);
        }
        let by = box_r.bottom() + 6.0;
        btn(
            c,
            ID_AI,
            R::new(r.x, by, 80.0, 22.0),
            pal,
            "PASTE",
            false,
            Act::Cmd(PASTE),
            "Paste the e-mail from the clipboard (Ctrl+V)",
        );
        btn(
            c,
            ID_AI,
            R::new(r.x + 84.0, by, 70.0, 22.0),
            pal,
            "CLEAR",
            false,
            Act::Cmd(CLEAR),
            "Clear the e-mail",
        );
        btn(
            c,
            ID_AI,
            R::new(r.right() - 150.0, by, 150.0, 22.0),
            pal,
            ask_label,
            preparing,
            Act::Cmd(ASK),
            "Show what will be sent (nothing is sent yet)",
        );
    } else {
        top_h = 88.0;
        caption(
            c,
            r.x,
            r.y,
            pal,
            match task {
                Task::Feedback => "WHAT DO YOU HEAR?",
                Task::Explain => "WHAT SHOULD BE EXPLAINED?",
                _ => "ANYTHING TO SAY IN THE REPLY (OPTIONAL)",
            },
        );
        let fr = R::new(r.x, r.y + 12.0, r.w, 24.0);
        let shown = scratch(FieldId::AiAsk);
        fields::field(
            c,
            ID_AI,
            fr,
            pal,
            "",
            FieldId::AiAsk,
            &shown,
            "Type here; Enter asks (what will be sent is shown first)",
        );
        if shown.is_empty() && fields::editing() != Some(FieldId::AiAsk) {
            fline(
                c,
                fr.x + 8.0,
                fr.y + 6.0,
                pal,
                0.5,
                task.hint(),
                fr.w - 16.0,
            );
        }
        let quick: &[&str] = match task {
            Task::Feedback => &["too harsh", "boomy lows", "louder", "too wide"],
            Task::Explain => &["the checks", "the loudness", "PLR", "true peak"],
            _ => &[],
        };
        let mut qx = r.x;
        for (k, q) in quick.iter().enumerate() {
            let qw = 18.0 + c.text_width(Face::Sans, 8.0, q, 0.7);
            btn(
                c,
                ID_AI,
                R::new(qx, r.y + 42.0, qw.max(50.0), 20.0),
                pal,
                q,
                false,
                Act::Pick(QUICK, k),
                "Use these words",
            );
            qx += qw.max(50.0) + 4.0;
        }
        btn(
            c,
            ID_AI,
            R::new(r.right() - 150.0, r.y + 66.0, 150.0, 22.0),
            pal,
            ask_label,
            preparing,
            Act::Cmd(ASK),
            "Show what will be sent (nothing is sent yet)",
        );
    }
    // The answer.
    let ar = R::new(
        r.x,
        r.y + top_h + 14.0,
        r.w,
        r.bottom() - r.y - top_h - 14.0,
    );
    let showing_reply = task == Task::Reply && !reply.is_empty();
    caption(
        c,
        ar.x,
        ar.y - 11.0,
        pal,
        if showing_reply {
            "THE DRAFT (EDIT, COPY)"
        } else {
            "THE ANSWER"
        },
    );
    let boxr = if showing_reply {
        R::new(ar.x, ar.y, ar.w, ar.h - 28.0)
    } else {
        ar
    };
    panel(c, boxr, pal, "");
    let mut text = if showing_reply {
        reply.clone()
    } else {
        say.clone()
    };
    if !error.is_empty() {
        text = format!("{error}\n\n{text}");
    }
    if preparing {
        text = "Measuring and putting the request together (nothing is sent yet)...".into();
    }
    if !dropped.is_empty() && !showing_reply {
        text.push_str(&format!(
            "\n\nLeft out (not a known change): {}",
            dropped.join("; ")
        ));
    }
    if text.trim().is_empty() {
        line(
            c,
            boxr.x + 8.0,
            boxr.y + 8.0,
            pal,
            0.5,
            "The answer comes here; proposed changes come as cards on the right.",
        );
    } else {
        text_box(c, boxr, pal, &text, ascroll, false);
    }
    if showing_reply {
        let by = boxr.bottom() + 6.0;
        btn(
            c,
            ID_AI,
            R::new(ar.x, by, 80.0, 22.0),
            pal,
            "COPY",
            false,
            Act::Cmd(COPY),
            "Copy the draft to the clipboard",
        );
        btn(
            c,
            ID_AI,
            R::new(ar.x + 84.0, by, 130.0, 22.0),
            pal,
            "EDIT IN EDITOR",
            false,
            Act::Cmd(EDIT),
            "Open the draft in your text editor; saved changes show here",
        );
    }
}

fn draw_right(c: &mut Canvas, r: R, pal: &Palette, level: Level) {
    let (pending, busy, pscroll) = {
        let v = view();
        (
            v.pending.clone(),
            v.busy
                .as_ref()
                .map(|b| (b.0.elapsed().as_secs(), b.1.clone())),
            v.preview_scroll,
        )
    };
    if let Some(p) = pending {
        panel(c, r, pal, "WHAT WILL BE SENT");
        let mut y = r.y + 20.0;
        let cost = match p.cost {
            Some(x) => format!("about ${x:.3}"),
            None => "on your subscription (no cost here)".into(),
        };
        fline(
            c,
            r.x + 8.0,
            y,
            pal,
            0.95,
            &format!(
                "To {}: {:.1} KB, {cost}",
                p.model,
                p.ex.outgoing_bytes() as f64 / 1024.0
            ),
            r.w - 16.0,
        );
        y += 14.0;
        fline(
            c,
            r.x + 8.0,
            y,
            pal,
            0.75,
            &format!("Project data {}; and your text as typed", p.data.summary),
            r.w - 16.0,
        );
        y += 16.0;
        let tr = R::new(r.x + 6.0, y, r.w - 12.0, r.bottom() - y - 34.0);
        c.rrect(tr, 2.0, niruaudio::gui::theme::Rgb::BLACK, 0.25);
        let text = format!("{}\n\n{}", p.ex.system, p.ex.last_user());
        text_box(c, tr, pal, &text, pscroll, true);
        crate::lab::widgets::hit(
            ID_AI,
            tr,
            Act::Area(PREVIEW_AREA),
            "The exact text that will be sent (wheel scrolls)",
        );
        let by = r.bottom() - 28.0;
        btn(
            c,
            ID_AI,
            R::new(r.right() - 216.0, by, 100.0, 22.0),
            pal,
            "SEND",
            true,
            Act::Cmd(SEND),
            "Send it (Ctrl+Enter)",
        );
        btn(
            c,
            ID_AI,
            R::new(r.right() - 110.0, by, 100.0, 22.0),
            pal,
            "CANCEL",
            false,
            Act::Cmd(CANCEL),
            "Send nothing (Escape)",
        );
        return;
    }
    if let Some((secs, model)) = busy {
        panel(
            c,
            R::new(r.x, r.y, r.w, 54.0),
            pal,
            "WAITING FOR THE ANSWER",
        );
        line(
            c,
            r.x + 8.0,
            r.y + 22.0,
            pal,
            0.9,
            &format!("{model} is answering ({secs} s)"),
        );
        btn(
            c,
            ID_AI,
            R::new(r.right() - 110.0, r.y + 24.0, 100.0, 22.0),
            pal,
            "CANCEL",
            false,
            Act::Cmd(CANCEL),
            "Stop waiting (nothing is applied)",
        );
        draw_cards(c, R::new(r.x, r.y + 62.0, r.w, r.h - 62.0), pal, level);
        return;
    }
    draw_cards(c, r, pal, level);
}

fn state_word(c: &Card, k: usize, hearing: Option<(usize, Side)>) -> String {
    match (&c.state, hearing) {
        (State::Pending, Some((h, Side::B))) if h == k => "HEARING B".into(),
        (State::Pending, Some((h, Side::A))) if h == k => "HEARING A".into(),
        (State::Pending, _) => "PROPOSED".into(),
        (State::Applied, _) => "APPLIED".into(),
        (State::Skipped, _) => "SKIPPED".into(),
        (State::Invalid(_), _) => "DOES NOT FIT".into(),
    }
}

const CARD_H: f32 = 78.0;

fn draw_cards(c: &mut Canvas, r: R, pal: &Palette, level: Level) {
    let Some(a) = app() else { return };
    let (cards, hearing, scroll) = {
        let v = view();
        (v.cards.clone(), v.hearing, v.card_scroll)
    };
    let pending = cards.iter().filter(|c| c.state == State::Pending).count();
    panel(c, r, pal, &format!("ACTION CARDS ({pending} to decide)"));
    crate::lab::widgets::hit(ID_AI, r, Act::Area(CARDS_AREA), "");
    if level == Level::Full && pending > 0 {
        btn(
            c,
            ID_AI,
            R::new(r.right() - 116.0, r.y + 3.0, 110.0, 20.0),
            pal,
            "APPLY ALL",
            false,
            Act::Cmd(APPLY_ALL),
            "Apply every card not skipped, in order (each its own undo step)",
        );
    }
    if cards.is_empty() {
        line(
            c,
            r.x + 10.0,
            r.y + 26.0,
            pal,
            0.55,
            "No cards yet. Nothing changes without your OK:",
        );
        line(
            c,
            r.x + 10.0,
            r.y + 40.0,
            pal,
            0.55,
            "each card has APPLY and SKIP, and is one undo step (Ctrl+Z).",
        );
        return;
    }
    let p = a.project_sound();
    let fits = (((r.h - 30.0) / (CARD_H + 6.0)).floor() as usize).max(1);
    let from = scroll.min(cards.len().saturating_sub(fits));
    let gain = a.listen().gain;
    for (row, k) in (from..cards.len()).take(fits).enumerate() {
        let card = &cards[k];
        let cr = R::new(
            r.x + 6.0,
            r.y + 24.0 + row as f32 * (CARD_H + 6.0),
            r.w - 12.0,
            CARD_H,
        );
        let dim = matches!(card.state, State::Skipped | State::Invalid(_));
        c.rrect(
            cr,
            3.0,
            niruaudio::gui::theme::Rgb::BLACK,
            if dim { 0.1 } else { 0.22 },
        );
        if card.state == State::Applied {
            c.rrect(R::new(cr.x, cr.y, 3.0, cr.h), 1.0, pal.led, 0.9);
        }
        let bw = 64.0;
        let tw = cr.w - 2.0 * (bw + 4.0) - 16.0;
        let word = state_word(card, k, hearing);
        let fitted = fit(c, &format!("{}. {}", k + 1, card.title), 10.0, tw - 90.0);
        c.text(
            Face::Sans,
            10.0,
            cr.x + 8.0,
            cr.y + 5.0,
            Align::Left,
            ink(pal),
            if dim { 0.5 } else { 0.95 },
            &fitted,
        );
        c.text(
            Face::Sans,
            7.5,
            cr.x + 8.0 + tw,
            cr.y + 7.0,
            Align::Right,
            if card.state == State::Applied {
                pal.led
            } else {
                ink(pal)
            },
            0.8,
            &word,
        );
        let change = card.lines(&p).join("; ");
        fline(
            c,
            cr.x + 8.0,
            cr.y + 21.0,
            pal,
            if dim { 0.45 } else { 0.85 },
            &change,
            tw,
        );
        if !card.why.is_empty() {
            fline(c, cr.x + 8.0, cr.y + 35.0, pal, 0.6, &card.why, tw);
        }
        let note = match (&card.state, hearing) {
            (State::Invalid(e), _) => e.clone(),
            (State::Pending, Some((h, side))) if h == k => format!(
                "Hearing {}, level matched ({:+.1} dB): A/B switches",
                if side == Side::B {
                    "B, the card"
                } else {
                    "A, before it"
                },
                gain
            ),
            _ if card.needs_earlier && card.state == State::Pending => {
                "Apply the cards above it first".into()
            }
            _ => card.refined.join("; "),
        };
        if !note.is_empty() {
            let fitted = fit(c, &note, 8.5, tw);
            c.text(
                Face::Sans,
                8.5,
                cr.x + 8.0,
                cr.y + 52.0,
                Align::Left,
                ink(pal),
                0.7,
                &fitted,
            );
        }
        let bx = cr.right() - 2.0 * (bw + 4.0) - 4.0;
        match card.state {
            State::Pending => {
                btn(
                    c,
                    ID_AI,
                    R::new(bx, cr.y + 6.0, bw, 20.0),
                    pal,
                    "APPLY",
                    false,
                    Act::Row(APPLY, k),
                    "Keep this change (one undo step)",
                );
                btn(
                    c,
                    ID_AI,
                    R::new(bx + bw + 4.0, cr.y + 6.0, bw, 20.0),
                    pal,
                    "SKIP",
                    false,
                    Act::Row(SKIP, k),
                    "Leave it",
                );
                if card.is_sound() {
                    let lit = hearing.is_some_and(|h| h.0 == k);
                    btn(
                        c,
                        ID_AI,
                        R::new(bx, cr.y + 30.0, bw * 2.0 + 4.0, 20.0),
                        pal,
                        "A/B",
                        lit,
                        Act::Row(AB, k),
                        "Hear the change (B) and before it (A), level matched",
                    );
                }
            }
            State::Applied => {
                btn(
                    c,
                    ID_AI,
                    R::new(bx + bw + 4.0, cr.y + 6.0, bw, 20.0),
                    pal,
                    "UNDO",
                    false,
                    Act::Row(UNDO, k),
                    "Take it back (while it is the newest change)",
                );
            }
            _ => {}
        }
    }
    if cards.len() > fits {
        c.text(
            Face::Sans,
            7.5,
            r.right() - 8.0,
            r.bottom() - 12.0,
            Align::Right,
            ink(pal),
            0.6,
            &format!(
                "cards {}-{} of {} (wheel)",
                from + 1,
                (from + fits).min(cards.len()),
                cards.len()
            ),
        );
    }
}

fn draw_settings(c: &mut Canvas, r: R, pal: &Palette) {
    let (s, sel, test, error) = {
        let v = view();
        (
            v.settings.clone(),
            v.model_sel,
            v.test_line.clone(),
            v.error.clone(),
        )
    };
    let half = (r.w - 12.0) * 0.5;
    let lr = R::new(r.x, r.y, half, r.h);
    panel(c, lr, pal, "AI ASSIST");
    let mut y = lr.y + 22.0;
    let x = lr.x + 10.0;
    btn(
        c,
        ID_AI,
        R::new(x, y, 70.0, 22.0),
        pal,
        if s.enabled { "ON" } else { "OFF" },
        s.enabled,
        Act::Cmd(ON),
        "Turn AI ASSIST on or off (off: nothing is sent, nothing starts)",
    );
    line(
        c,
        x + 80.0,
        y + 5.0,
        pal,
        0.8,
        if s.enabled {
            "On: you see what will be sent before anything goes"
        } else {
            "Off: nothing is sent, no program starts"
        },
    );
    y += 34.0;
    caption(c, x, y, pal, "LEVEL");
    for (k, l) in Level::ALL.iter().enumerate() {
        btn(
            c,
            ID_AI,
            R::new(x + k as f32 * 84.0, y + 11.0, 80.0, 22.0),
            pal,
            l.label(),
            s.level == *l,
            Act::Pick(LEVEL, k),
            match l {
                Level::Manual => "Old school: AI ASSIST sends nothing and offers nothing",
                Level::Step => "One task at a time; each card applied by you",
                Level::Full => "As STEP, and APPLY ALL takes every card at once",
            },
        );
    }
    y += 44.0;
    btn(
        c,
        ID_AI,
        R::new(x, y, 150.0, 22.0),
        pal,
        "SEND NAMES",
        s.names,
        Act::Cmd(NAMES),
        "Requests carry track, album and artist names (else track numbers)",
    );
    line(
        c,
        x + 160.0,
        y + 5.0,
        pal,
        0.75,
        if s.names {
            "Names go with requests"
        } else {
            "Track numbers only, no names"
        },
    );
    y += 34.0;
    caption(c, x, y, pal, "MONTHLY COST CAP (API MODELS)");
    btn(
        c,
        ID_AI,
        R::new(x, y + 11.0, 28.0, 22.0),
        pal,
        "-",
        false,
        Act::Cmd(CAP_DOWN),
        "A lower cap",
    );
    btn(
        c,
        ID_AI,
        R::new(x + 100.0, y + 11.0, 28.0, 22.0),
        pal,
        "+",
        false,
        Act::Cmd(CAP_UP),
        "A higher cap",
    );
    let spent = ai::ledger().total(&niruai::ledger::this_month());
    c.text(
        Face::Sans,
        10.0,
        x + 64.0,
        y + 16.0,
        Align::Center,
        ink(pal),
        0.95,
        &s.monthly_cap
            .map(|x| format!("${x:.0}"))
            .unwrap_or_else(|| "none".into()),
    );
    line(
        c,
        x + 140.0,
        y + 16.0,
        pal,
        0.75,
        &format!("${spent:.2} spent this month"),
    );
    y += 46.0;
    let notes = [
        "What a request carries: loudness and band levels over time, problem spots,",
        "checks, the track list with times, and the text you type or paste.",
        "Audio is never sent. WHAT WILL BE SENT shows every request before SEND.",
        "Changes come as cards: nothing changes until you press APPLY.",
        "",
        "Keys: one per file, chmod 600, e.g. ~/.config/nirudaw/assist/anthropic.key",
        "(shared with NIRUDAW). Claude Code or OpenCode use your own login.",
        "Agents can also run a whole job: nirumasterlab mcp (see Help).",
    ];
    for n in notes {
        line(c, x, y, pal, 0.7, n);
        y += 14.0;
    }
    if !error.is_empty() {
        fline(c, x, y + 6.0, pal, 0.95, &error, half - 20.0);
    }
    // Models.
    let rr = R::new(r.x + half + 12.0, r.y, half, r.h);
    let (list, base, which) = models();
    panel(c, rr, pal, &format!("MODELS ({which})"));
    let avail = ai::available(&list);
    let mut y = rr.y + 22.0;
    for (k, e) in avail.iter().enumerate().take(12) {
        let rowr = R::new(rr.x + 6.0, y, rr.w - 12.0, 20.0);
        if k == sel {
            c.rrect(rowr, 2.0, pal.accent, 0.25);
        }
        let how = if !niruai::gate::is_paid(e) {
            "your subscription".to_string()
        } else if e.has_key(&base) {
            "key file found".into()
        } else {
            "no key file".into()
        };
        let mut uses = Vec::new();
        if model_name(&s, Task::Brief) == e.name {
            uses.push("MASTER");
        }
        if model_name(&s, Task::Explain) == e.name {
            uses.push("HELP");
        }
        fline(
            c,
            rowr.x + 6.0,
            rowr.y + 4.0,
            pal,
            0.9,
            &e.name,
            rowr.w * 0.42,
        );
        fline(
            c,
            rowr.x + rowr.w * 0.45,
            rowr.y + 4.0,
            pal,
            0.7,
            &how,
            rowr.w * 0.3,
        );
        c.text(
            Face::Sans,
            7.5,
            rowr.right() - 6.0,
            rowr.y + 6.0,
            Align::Right,
            pal.led,
            0.9,
            &uses.join(" "),
        );
        crate::lab::widgets::hit(ID_AI, rowr, Act::Row(MODEL, k), "Pick this model");
        y += 22.0;
    }
    let by = y + 8.0;
    btn(
        c,
        ID_AI,
        R::new(rr.x + 8.0, by, 110.0, 22.0),
        pal,
        "FOR MASTER",
        false,
        Act::Cmd(FOR_MASTER),
        "Use the picked model for briefs, feedback and replies",
    );
    btn(
        c,
        ID_AI,
        R::new(rr.x + 122.0, by, 90.0, 22.0),
        pal,
        "FOR HELP",
        false,
        Act::Cmd(FOR_HELP),
        "Use the picked model for explanations",
    );
    btn(
        c,
        ID_AI,
        R::new(rr.x + 216.0, by, 140.0, 22.0),
        pal,
        "TEST THIS MODEL",
        false,
        Act::Cmd(TEST),
        "A fixed one-word test, nothing from the project",
    );
    if !test.is_empty() {
        fline(c, rr.x + 10.0, by + 30.0, pal, 0.85, &test, rr.w - 20.0);
    }
    fline(
        c,
        rr.x + 10.0,
        rr.bottom() - 20.0,
        pal,
        0.6,
        "The list: ~/.config/nirux-audio/nirumasterlab/assist/models.toml, else NIRUDAW's",
        rr.w - 20.0,
    );
}

// ------------------------------------------------------------ input

fn set_settings(f: impl FnOnce(&mut Settings)) {
    let s = {
        let mut v = view();
        f(&mut v.settings);
        v.settings.clone()
    };
    save_settings(&s);
    bump();
}

pub fn mouse(ev: MouseEvent, x: f32, y: f32, _rect: R, shared: &Shared) -> bool {
    if let MouseEvent::Wheel { dy, .. } = ev {
        let step = if dy > 0.0 { -1i64 } else { 1 };
        let area = find(ID_AI, x, y).map(|h| h.1);
        let mut v = view();
        let bump_by = |n: usize| (n as i64 + step * 3).max(0) as usize;
        match area {
            Some(Act::Area(PREVIEW_AREA)) => v.preview_scroll = bump_by(v.preview_scroll),
            Some(Act::Area(CARDS_AREA)) | Some(Act::Row(_, _)) => {
                v.card_scroll = (v.card_scroll as i64 + step).max(0) as usize
            }
            _ => v.answer_scroll = bump_by(v.answer_scroll),
        }
        drop(v);
        bump();
        return true;
    }
    let MouseEvent::Down { button: 1, .. } = ev else {
        return false;
    };
    let Some((_, act, _)) = find(ID_AI, x, y) else {
        return false;
    };
    match act {
        Act::Cmd(SETTINGS) => {
            let mut v = view();
            v.show_settings = !v.show_settings || !v.settings.enabled;
            if !v.settings.enabled {
                v.show_settings = true;
            }
        }
        Act::Pick(TASK, k) => {
            if let Some(a) = app() {
                back_to_a(a);
            }
            let mut v = view();
            v.task = Task::ALL[k.min(3)];
            v.error.clear();
        }
        Act::Cmd(ASK) => ask(),
        Act::Cmd(PASTE) => shared.request_paste(false),
        Act::Cmd(CLEAR) => view().brief.clear(),
        Act::Cmd(SEND) => send(),
        Act::Cmd(CANCEL) => cancel(),
        Act::Row(APPLY, k) => apply(k),
        Act::Row(SKIP, k) => skip(k),
        Act::Row(AB, k) => ab(k),
        Act::Row(UNDO, k) => undo(k),
        Act::Cmd(APPLY_ALL) => apply_all(),
        Act::Cmd(COPY) => {
            let t = view().reply.clone();
            shared.set_clipboard(&t, false);
            if let Some(a) = app() {
                a.status("The draft is on the clipboard");
            }
        }
        Act::Cmd(EDIT) => edit_reply(),
        Act::Pick(QUICK, k) => {
            let task = view().task;
            let words: &[&str] = match task {
                Task::Feedback => &[
                    "too harsh",
                    "the lows get boomy",
                    "it should be louder",
                    "too wide",
                ],
                _ => &[
                    "the checks on the Ready page",
                    "the loudness and the target",
                    "what PLR means here",
                    "true peak and the ceiling",
                ],
            };
            if let Some(w) = words.get(k) {
                set_scratch(FieldId::AiAsk, w);
            }
        }
        Act::Cmd(ON) => {
            // The settings stay in view (SETTINGS closes them).
            view().show_settings = true;
            set_settings(|s| s.enabled = !s.enabled)
        }
        Act::Pick(LEVEL, k) => set_settings(|s| s.level = Level::ALL[k.min(2)]),
        Act::Cmd(NAMES) => set_settings(|s| s.names = !s.names),
        Act::Cmd(CAP_DOWN) => set_settings(|s| {
            s.monthly_cap = match s.monthly_cap {
                Some(c) if c > 1.0 => Some(cap_step(c, -1)),
                _ => None,
            }
        }),
        Act::Cmd(CAP_UP) => set_settings(|s| {
            s.monthly_cap = Some(match s.monthly_cap {
                None => 1.0,
                Some(c) => cap_step(c, 1),
            })
        }),
        Act::Row(MODEL, k) => view().model_sel = k,
        Act::Cmd(FOR_MASTER) | Act::Cmd(FOR_HELP) | Act::Cmd(TEST) => {
            let (list, base, _) = models();
            let sel = view().model_sel;
            let Some(e) = ai::available(&list).get(sel).map(|e| (*e).clone()) else {
                return true;
            };
            match act {
                Act::Cmd(FOR_MASTER) => set_settings(|s| s.model_master = e.name.clone()),
                Act::Cmd(FOR_HELP) => set_settings(|s| s.model_help = e.name.clone()),
                _ => {
                    let s = view().settings.clone();
                    view().test_line = format!("Testing {}...", e.name);
                    std::thread::spawn(move || {
                        let line = match ai::test_model(&s, &e, &base) {
                            Ok(r) if r.ok => {
                                format!("{} answered in {} ms: {}", e.name, r.millis, r.reply)
                            }
                            Ok(r) => format!("{} did not answer: {}", e.name, r.reply),
                            Err(x) => format!("{}: {x}", e.name),
                        };
                        view().test_line = line;
                        bump();
                    });
                }
            }
        }
        _ => return false,
    }
    bump();
    true
}

fn cap_step(c: f64, dir: i32) -> f64 {
    const STEPS: [f64; 8] = [1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 50.0, 100.0];
    let k = STEPS
        .iter()
        .position(|s| *s >= c - 1e-9)
        .unwrap_or(STEPS.len() - 1);
    let k = (k as i32 + dir).clamp(0, STEPS.len() as i32 - 1) as usize;
    STEPS[k]
}

/// Keys on the page: a paste (the e-mail), Ctrl+V, Ctrl+Enter sends,
/// Escape cancels.
pub fn key(ev: &KeyEvent, shared: &Shared) -> bool {
    if let Some(p) = &ev.paste {
        let mut v = view();
        if v.task != Task::Brief {
            // The other tasks have a one-line field: the paste goes there.
            drop(v);
            set_scratch(
                FieldId::AiAsk,
                &p.split_whitespace().collect::<Vec<_>>().join(" "),
            );
            bump();
            return true;
        }
        v.brief = p.replace("\r\n", "\n");
        v.error.clear();
        drop(v);
        bump();
        return true;
    }
    if ev.ctrl && ev.key == Some(Key::Enter) {
        if view().pending.is_some() {
            send();
            return true;
        }
        return false;
    }
    if ev.ctrl
        && !ev.alt
        && ev.ch().map(|c| c.to_ascii_lowercase()) == Some('v')
        && view().task == Task::Brief
    {
        shared.request_paste(false);
        return true;
    }
    if ev.key == Some(Key::Escape) {
        let has = {
            let v = view();
            v.pending.is_some() || v.busy.is_some()
        };
        if has {
            cancel();
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests;

//! 1.13.0 trigger: TRIGGER's dialog (`crate::trigger` does the work;
//! `nirudaw trigger` is the same from a shell).
//!
//! Opened from a track's menu (TRIGGER...), TOOLS > AUDIO, COMMANDS or
//! Ctrl+Alt+Shift+T for the picked audio tracks (one drum or percussion
//! mic, or several recorded together), over the time selection, the
//! selected clips or the whole tracks.
//!
//! On top, the guide's waveform with every hit marked in its slot's
//! colour (taller: harder) and the threshold line (drag it); under it
//! the slots as pads (a click picks and auditions one, + adds one). A
//! click on a hit puts it on the picked slot, a right click leaves it out
//! (again: back in), a click between hits adds one. LEARN (L): clicks on
//! hits are examples for the picked slot, and every hit goes to the slot
//! whose examples it is nearest. AUTO SPLIT (N): the hits in N groups.
//! The wheel zooms, Shift+wheel scrolls.
//!
//! The rows: where the hits are found and how (GUIDE, KEY, SENSITIVITY,
//! THRESHOLD, RETRIGGER, FLAM GUARD, the bleed filter), PRESET, MIX and
//! RESULT on the left; the slots on the right (SLOTS, SLOT and the
//! picked slot's sound, its NIRUDRUMS NOTE, SPLIT). PREVIEW (Space)
//! renders the result as NIRUTRIGGER plays it and plays it, A/B (A)
//! flips to the original. APPLY (Enter) makes the RESULT in one undo
//! step; CANCEL (Esc) leaves everything as it was.
use super::*;
use crate::model::TrackKind;
use crate::trigger::{self as tg, api, Edit, Guide, Job, Settings, SlotSet, Split, Take, To};
use std::sync::Arc;

pub(super) const GUIDE: &str = "GUIDE";
pub(super) const KEY: &str = "KEY (SIDECHAIN)";
pub(super) const PRESET: &str = "PRESET";
pub(super) const SENS: &str = "SENSITIVITY";
pub(super) const THRESH: &str = "THRESHOLD";
pub(super) const RETRIG: &str = "RETRIGGER";
pub(super) const FLAM: &str = "FLAM GUARD";
pub(super) const HP: &str = "BLEED HIGH PASS";
pub(super) const LP: &str = "BLEED LOW PASS";
pub(super) const MIX: &str = "MIX";
pub(super) const RESULT: &str = "RESULT";
pub(super) const SLOTS: &str = "SLOTS";
pub(super) const SLOT: &str = "SLOT";
pub(super) const SOURCE: &str = "SOURCE";
pub(super) const MODE: &str = "MODE";
pub(super) const LEVEL: &str = "LEVEL";
pub(super) const PITCH: &str = "PITCH";
pub(super) const DECAY: &str = "DECAY";
pub(super) const TONE: &str = "TONE";
pub(super) const PAN: &str = "PAN";
pub(super) const NOTE: &str = "NIRUDRUMS NOTE";
pub(super) const SPLIT: &str = "SPLIT";

/// SPLIT's choices: OFF, LEARN, AUTO 2 .. AUTO 8.
const SPLITS: [&str; 9] = [
    "OFF (EVERY SLOT)",
    "LEARN",
    "AUTO 2",
    "AUTO 3",
    "AUTO 4",
    "AUTO 5",
    "AUTO 6",
    "AUTO 7",
    "AUTO 8",
];
const SLOT_NAMES: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];
/// The longest stretch PREVIEW renders and plays (seconds).
const LISTEN_S: f64 = 30.0;
/// Peaks for the waveform every this many samples.
const PEAK_HOP: usize = 128;
/// The pads' strip under the waveform (pixels).
const PADS_H: f32 = 40.0;

/// The tracks and time selection a request is for.
type Want = Option<(Vec<u32>, Option<(f64, f64)>)>;

thread_local! {
    static WANT: std::cell::RefCell<Want> = const { std::cell::RefCell::new(None) };
}

/// Ask for TRIGGER on tracks `tracks` (empty: the picked ones) with the
/// time selection `sel` (beats), shown once the frame takes the request.
pub fn request(tracks: Vec<u32>, sel: Option<(f64, f64)>) {
    WANT.with(|w| *w.borrow_mut() = Some((tracks, sel)));
    REQ.with(|r| {
        *r.borrow_mut() = Some(Req {
            clip: 0,
            tool: Tool::Trigger,
            range: None,
        })
    });
}

/// The time selection for a request made without one (the frame knows
/// the Record view's).
pub fn set_selection(sel: Option<(f64, f64)>) {
    WANT.with(|w| {
        if let Some((_, s @ None)) = w.borrow_mut().as_mut() {
            *s = sel;
        }
    });
}

/// What a read is for: GUIDE, KEY and the detection's rows.
type ReadKey = (usize, usize, [i32; 6]);

/// A read: the guide, its peaks and the hits found before the slots.
pub(super) struct Got {
    read: tg::Read,
    found: Vec<api::Hit>,
    /// (low, high) every `PEAK_HOP` samples.
    peaks: Vec<(f32, f32)>,
}

/// PREVIEW's sound: what it was rendered for, the original and the
/// result (stereo), from the view's start.
pub(super) struct Heard {
    key: String,
    a: (Vec<f32>, Vec<f32>),
    b: (Vec<f32>, Vec<f32>),
}

pub(super) struct State {
    pub take: Take,
    pub guides: Vec<Guide>,
    pub keys: Vec<Option<u32>>,
    /// SOURCE's choices (spec, name).
    pub sources: Vec<(String, String)>,
    pub presets: Vec<api::Preset>,
    pub settings: Settings,
    /// The slot the right column shows.
    pub slot: usize,
    pub learn: bool,
    /// The PRESET the slots were last set from.
    preset: usize,
    got: Option<(ReadKey, Got)>,
    rx: Option<(ReadKey, mpsc::Receiver<Result<Got, String>>)>,
    pub hits: Vec<api::Hit>,
    pub classifier: Option<api::Classifier>,
    pub err: Option<String>,
    heard: Option<Arc<Heard>>,
    hrx: Option<mpsc::Receiver<Heard>>,
    /// The threshold line being dragged.
    thr_drag: bool,
    /// A pad lit (slot, when) after a click.
    lit: Option<(usize, std::time::Instant)>,
}

/// The bottom of the waveform's dB scale (NIRUTRIGGER's hit view).
const BOTTOM_DB: f32 = -66.0;

/// Where `db` is on the waveform, 0 (the middle, -66 dB) to 1 (the edge,
/// 0 dBFS).
fn db_frac(db: f32) -> f32 {
    ((db - BOTTOM_DB) / -BOTTOM_DB).clamp(0.0, 1.0)
}

/// The rows: the left column (where the hits are and the result), then
/// the right (the slots).
pub(super) fn params() -> Vec<Param> {
    let d = tg::Detect::default();
    vec![
        Param::named(GUIDE, vec!["THE SUM".into()]),
        Param::named(KEY, vec!["NONE".into()]),
        Param::named(PRESET, vec!["CUSTOM".into()]),
        Param::new(SENS, "%", 0.0, 100.0, d.sensitivity * 100.0),
        Param::new(THRESH, "dB", -60.0, 0.0, d.threshold_db).steps(1.0, 0.5, 1),
        Param::new(RETRIG, "ms", 5.0, 200.0, d.retrigger_ms).steps(5.0, 1.0, 0),
        Param::new(FLAM, "ms", 0.0, 60.0, d.flam_ms).steps(1.0, 0.5, 1),
        Param::new(HP, "Hz", 20.0, 2000.0, d.hp_hz).steps(10.0, 1.0, 0),
        Param::new(LP, "Hz", 200.0, 20000.0, d.lp_hz).steps(100.0, 10.0, 0),
        Param::new(MIX, "%", 0.0, 100.0, 50.0),
        Param::choice(RESULT, &tg::RESULTS, To::Audio.index()),
        Param::new(SLOTS, "", 1.0, tg::MAX_SLOTS as f32, 1.0),
        Param::choice(SLOT, &SLOT_NAMES, 0),
        Param::named(SOURCE, vec!["SUB".into()]),
        Param::choice(MODE, &tg::MODES, 0),
        Param::new(LEVEL, "dB", -36.0, 12.0, 0.0).steps(1.0, 0.1, 1),
        Param::new(PITCH, "st", -24.0, 24.0, 0.0).steps(1.0, 0.01, 2),
        Param::new(DECAY, "ms", 0.0, 4000.0, 0.0).steps(50.0, 5.0, 0),
        Param::new(TONE, "", -100.0, 100.0, 0.0),
        Param::new(PAN, "", -100.0, 100.0, 0.0),
        Param::named(NOTE, Vec::new()),
        Param::choice(SPLIT, &SPLITS, 0),
    ]
}

/// SOURCE's choices: the SYNTH layers, then the pieces of the NIRUDRUMS
/// kits and the sample folders of the libraries.
fn sources() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = [
        ("synth:sub", "SYNTH SUB"),
        ("synth:noise", "SYNTH NOISE"),
        ("synth:tom", "SYNTH TOM TONE"),
        ("synth:click", "SYNTH CLICK"),
        ("synth:boom", "SYNTH BOOM"),
    ]
    .iter()
    .map(|(a, b)| (api::canon(a), b.to_string()))
    .collect();
    v.extend(tg::library());
    v
}

/// NIRUDRUMS's notes (key, name) for the NOTE row.
fn drum_notes() -> Vec<(u8, String)> {
    crate::plugins::find("nirudrums")
        .map(|e| {
            e.note_names
                .iter()
                .map(|(k, n)| (*k, n.to_uppercase()))
                .collect()
        })
        .unwrap_or_default()
}

/// The dialog (None: no audio track to trigger from).
pub(super) fn open(ctx: &Ctx, out: &mut Vec<Action>) -> Option<Dialog> {
    let p = ctx.project;
    let (tracks, sel) = WANT.with(|w| w.borrow_mut().take()).unwrap_or_default();
    let picked = if tracks.is_empty() {
        ctx.ui.picked()
    } else {
        tracks
    };
    let take = match tg::take_of(p, &picked, ctx.ui.track, &ctx.ui.clips, sel) {
        Ok(t) => t,
        Err(e) => {
            out.push(Action::Say(e));
            return None;
        }
    };
    let name = |id: u32| p.track(id).map(|t| t.name.clone()).unwrap_or_default();
    let names: Vec<String> = take.tracks.iter().map(|t| name(*t)).collect();
    let mut d = Dialog::midi_varispeed(0, "", &names.join(", "), ctx);
    d.tool = Tool::Trigger;
    d.midi = false;
    d.name = names.join(", ");
    d.params = params();
    d.range = (0, take.len() as u64);
    d.view = d.range;
    let mut guides = vec![Guide::Sum];
    let mut gnames = vec![if take.tracks.len() == 1 {
        names[0].clone()
    } else {
        "THE SUM".to_string()
    }];
    if take.tracks.len() > 1 {
        for (t, n) in take.tracks.iter().zip(&names) {
            guides.push(Guide::Track(*t));
            gnames.push(n.clone());
        }
    }
    let mut keys = vec![None];
    let mut knames = vec!["NONE".to_string()];
    for t in p.tracks.iter() {
        if t.kind == TrackKind::Audio && !take.tracks.contains(&t.id) {
            keys.push(Some(t.id));
            knames.push(t.name.clone());
        }
    }
    d.params[0] = Param::named(GUIDE, gnames);
    d.params[1] = Param::named(KEY, knames);
    let presets = api::presets();
    let mut pn = vec!["CUSTOM".to_string()];
    pn.extend(presets.iter().map(|x| x.name.to_string()));
    d.params[2] = Param::named(PRESET, pn);
    let notes = drum_notes();
    d.params[20] = Param::named(NOTE, notes.iter().map(|x| x.1.clone()).collect());
    // A first slot from what the track is: a kick gets SUB, a snare NOISE,
    // the rest TOM TONE.
    let first = match crate::drumsmidi::piece_of_name(&names[0]) {
        Some(crate::drumsmidi::Piece::Kick) => "synth:sub",
        Some(crate::drumsmidi::Piece::Snare) => "synth:noise",
        _ => "synth:tom",
    };
    let settings = Settings {
        slots: vec![SlotSet::new(0, first)],
        ..Default::default()
    };
    d.tg = Some(State {
        take,
        guides,
        keys,
        sources: sources(),
        presets,
        settings,
        slot: 0,
        learn: false,
        preset: 0,
        got: None,
        rx: None,
        hits: Vec::new(),
        classifier: None,
        err: None,
        heard: None,
        hrx: None,
        thr_drag: false,
        lit: None,
    });
    let names: Vec<String> = sources().into_iter().map(|s| s.1).collect();
    let at = d.tg_row(SOURCE);
    d.params[at] = Param::named(SOURCE, names);
    d.tg_rows_from_slot();
    d.tg_update(ctx);
    Some(d)
}

impl Dialog {
    fn tg_v(&self, label: &str) -> f32 {
        self.params
            .iter()
            .find(|p| p.label == label)
            .map(|p| p.value)
            .unwrap_or(0.0)
    }

    fn tg_i(&self, label: &str) -> usize {
        self.tg_v(label).round().max(0.0) as usize
    }

    pub(super) fn tg_set(&mut self, label: &str, v: f32) {
        if let Some(p) = self.params.iter_mut().find(|p| p.label == label) {
            p.set(v);
        }
    }

    fn tg_row(&self, label: &str) -> usize {
        self.params
            .iter()
            .position(|p| p.label == label)
            .unwrap_or(0)
    }

    fn tg_key(&self) -> ReadKey {
        let q = |l: &str| (self.tg_v(l) * 10.0).round() as i32;
        (
            self.tg_i(GUIDE),
            self.tg_i(KEY),
            [q(SENS), q(THRESH), q(RETRIG), q(FLAM), q(HP), q(LP)],
        )
    }

    fn tg_detect(&self) -> tg::Detect {
        tg::Detect {
            sensitivity: self.tg_v(SENS) / 100.0,
            threshold_db: self.tg_v(THRESH),
            retrigger_ms: self.tg_v(RETRIG),
            flam_ms: self.tg_v(FLAM),
            hp_hz: self.tg_v(HP),
            lp_hz: self.tg_v(LP),
        }
    }

    /// The SOURCE row's index of `spec` (added to the choices when it is
    /// not one of them: a preset's or a library's sample).
    fn tg_source_index(&mut self, spec: &str) -> usize {
        let Some(st) = self.tg.as_mut() else { return 0 };
        if let Some(i) = st.sources.iter().position(|s| s.0 == spec) {
            return i;
        }
        let label = api::label_of(spec);
        st.sources.push((spec.to_string(), label));
        let names: Vec<String> = st.sources.iter().map(|s| s.1.clone()).collect();
        let at = self.tg_row(SOURCE);
        let v = self.params[at].value;
        self.params[at] = Param::named(SOURCE, names);
        self.params[at].set(v);
        self.tg.as_ref().map(|s| s.sources.len() - 1).unwrap_or(0)
    }

    /// The right column shows the picked slot.
    fn tg_rows_from_slot(&mut self) {
        let Some(st) = self.tg.as_ref() else { return };
        let n = st.settings.slots.len();
        let k = st.slot.min(n.saturating_sub(1));
        let Some(s) = st.settings.slots.get(k).cloned() else {
            return;
        };
        let split = match &st.settings.split {
            Split::Off => 0,
            Split::Learn(_) => 1,
            Split::Auto(n) => (*n).clamp(2, 8),
        };
        let src = self.tg_source_index(&s.source);
        let notes = drum_notes();
        let note = notes.iter().position(|x| x.0 == s.note).unwrap_or(0);
        let at = self.tg_row(SLOT);
        self.params[at].max = (n.max(2) - 1) as f32;
        self.tg_set(SLOTS, n as f32);
        self.tg_set(SLOT, k as f32);
        self.tg_set(SOURCE, src as f32);
        self.tg_set(MODE, s.mode.index() as f32);
        self.tg_set(LEVEL, s.level_db);
        self.tg_set(PITCH, s.pitch);
        self.tg_set(DECAY, s.decay_ms);
        self.tg_set(TONE, s.tone * 100.0);
        self.tg_set(PAN, s.pan * 100.0);
        self.tg_set(NOTE, note as f32);
        self.tg_set(SPLIT, split as f32);
    }

    /// The rows into the settings: the picked slot's sound, a new SLOT
    /// shown, a new SLOTS count, a new PRESET loaded.
    fn tg_rows_to_settings(&mut self) {
        let preset = self.tg_i(PRESET);
        let want_slot = self.tg_i(SLOT);
        let want_n = self.tg_i(SLOTS).clamp(1, tg::MAX_SLOTS);
        let notes = drum_notes();
        let src = self.tg_i(SOURCE);
        let split_i = self.tg_i(SPLIT);
        let vals = (
            tg::Mode::of(self.tg_i(MODE)),
            self.tg_v(LEVEL),
            self.tg_v(PITCH),
            self.tg_v(DECAY),
            self.tg_v(TONE) / 100.0,
            self.tg_v(PAN) / 100.0,
            notes.get(self.tg_i(NOTE)).map(|x| x.0),
        );
        let detect = self.tg_detect();
        let mix = self.tg_v(MIX) / 100.0;
        let key_i = self.tg_i(KEY);
        let Some(st) = self.tg.as_mut() else { return };
        st.settings.detect = detect;
        st.settings.mix = mix;
        st.settings.key = st.keys.get(key_i).copied().flatten();
        // A preset picked: its slots.
        if preset != st.preset {
            st.preset = preset;
            if let Some(pr) = preset.checked_sub(1).and_then(|i| st.presets.get(i)) {
                st.settings.slots = tg::preset_slots(pr);
                st.settings.split = if pr.split && st.settings.slots.len() > 1 {
                    Split::Auto(st.settings.slots.len())
                } else {
                    Split::Off
                };
                st.settings.edits.clear();
                st.slot = 0;
                self.tg_rows_from_slot();
                return;
            }
        }
        // A new slot shown: its rows.
        if want_slot != st.slot && want_slot < st.settings.slots.len() {
            st.slot = want_slot;
            self.tg_rows_from_slot();
            return;
        }
        // Slots added or taken away (from the end).
        if want_n != st.settings.slots.len() {
            while st.settings.slots.len() < want_n {
                let i = st.settings.slots.len();
                st.settings.slots.push(SlotSet::new(i, "synth:tom"));
            }
            st.settings.slots.truncate(want_n);
            st.slot = st.slot.min(want_n - 1);
            if let Split::Auto(n) = &mut st.settings.split {
                *n = (*n).min(want_n.max(2));
            }
            self.tg_rows_from_slot();
            return;
        }
        let k = st.slot;
        let spec = st.sources.get(src).map(|s| s.0.clone());
        let mut fresh_source = false;
        if let Some(s) = st.settings.slots.get_mut(k) {
            if let Some(spec) = spec {
                if spec != s.source {
                    // A new sound: its name and its NIRUDRUMS note.
                    let fresh = SlotSet::new(k, &spec);
                    s.name = fresh.name;
                    s.note = fresh.note;
                    s.source = spec;
                    fresh_source = true;
                }
            }
            s.mode = vals.0;
            s.level_db = vals.1;
            s.pitch = vals.2;
            s.decay_ms = vals.3;
            s.tone = vals.4;
            s.pan = vals.5;
            if let Some(n) = vals.6.filter(|_| !fresh_source) {
                s.note = n;
            }
        }
        if fresh_source {
            self.tg_rows_from_slot();
            return;
        }
        let n = st.settings.slots.len();
        st.settings.split = match split_i {
            0 => Split::Off,
            1 => match &st.settings.split {
                Split::Learn(ex) => Split::Learn(ex.clone()),
                _ => Split::Learn(Vec::new()),
            },
            k => Split::Auto(k.min(tg::MAX_SLOTS)),
        };
        // AUTO SPLIT N needs N slots.
        if let Split::Auto(m) = st.settings.split {
            if m > n {
                while st.settings.slots.len() < m {
                    let i = st.settings.slots.len();
                    st.settings.slots.push(SlotSet::new(i, "synth:tom"));
                }
                self.tg_rows_from_slot();
            }
        }
    }

    /// A setting changed: read and detect again (on a worker) when the
    /// GUIDE, the KEY or the detection did; sort the hits again for the
    /// rest.
    pub(super) fn tg_update(&mut self, ctx: &Ctx) {
        self.tg_rows_to_settings();
        let key = self.tg_key();
        let Some(st) = self.tg.as_mut() else { return };
        st.take.guide = st.guides.get(key.0).copied().unwrap_or(Guide::Sum);
        if let Guide::Track(g) = st.take.guide {
            st.take.home = g;
        }
        let ok = st.got.as_ref().is_some_and(|g| g.0 == key);
        if !ok {
            if st.rx.as_ref().is_some_and(|r| r.0 == key) {
                return;
            }
            let (dir, p) = (ctx.dir.to_path_buf(), ctx.project.clone());
            let take = st.take.clone();
            let s = st.settings.clone();
            let prog = self.prog.clone();
            prog.store(0, std::sync::atomic::Ordering::Relaxed);
            let (tx, rx) = mpsc::channel();
            st.err = None;
            if std::thread::Builder::new()
                .name("nirudaw-trigger-read".into())
                .spawn(move || {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let read = tg::read(&dir, &p, &take, s.key)?;
                        prog.store(500, std::sync::atomic::Ordering::Relaxed);
                        let found = tg::detect(&read, &s);
                        let peaks: Vec<(f32, f32)> = read
                            .guide
                            .chunks(PEAK_HOP)
                            .map(|c| {
                                c.iter()
                                    .fold((0.0f32, 0.0f32), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
                            })
                            .collect();
                        Ok(Got { read, found, peaks })
                    }))
                    .unwrap_or_else(|_| Err("the tracks could not be read".into()));
                    let _ = tx.send(r);
                })
                .is_ok()
            {
                st.rx = Some((key, rx));
            }
            return;
        }
        let Some((_, g)) = &st.got else { return };
        let (hits, cl) = tg::sorted(&g.read, &g.found, &st.settings);
        let changed = hits != st.hits;
        st.hits = hits;
        st.classifier = cl;
        if changed && self.listen.is_some() {
            self.tg_render(ctx);
        }
    }

    pub(super) fn tg_busy(&self) -> bool {
        self.tg
            .as_ref()
            .is_some_and(|s| s.rx.is_some() || s.hrx.is_some())
    }

    pub(super) fn tg_poll(&mut self, ctx: &Ctx) -> bool {
        let mut redraw = false;
        let mut got = false;
        let mut play = false;
        if let Some(st) = self.tg.as_mut() {
            if let Some((key, rx)) = st.rx.take() {
                match rx.try_recv() {
                    Ok(Ok(g)) => {
                        st.got = Some((key, g));
                        got = true;
                    }
                    Ok(Err(e)) => st.err = Some(e),
                    Err(mpsc::TryRecvError::Empty) => st.rx = Some((key, rx)),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        st.err = Some("the tracks could not be read".into())
                    }
                }
                redraw = true;
            }
            if let Some(rx) = st.hrx.take() {
                match rx.try_recv() {
                    Ok(h) => {
                        st.heard = Some(Arc::new(h));
                        play = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => st.hrx = Some(rx),
                    Err(mpsc::TryRecvError::Disconnected) => {}
                }
                redraw = true;
            }
            if st.lit.is_some_and(|(_, t)| t.elapsed().as_millis() > 250) {
                st.lit = None;
                redraw = true;
            }
        }
        if got {
            self.tg_update(ctx);
        }
        if play {
            self.tg_play(ctx);
        }
        redraw
    }

    pub(super) fn tg_ready(&self) -> bool {
        self.tg
            .as_ref()
            .is_some_and(|s| s.got.is_some() && !s.hits.is_empty())
    }

    fn tg_job(&self) -> Option<Job> {
        let st = self.tg.as_ref()?;
        Some(Job {
            take: st.take.clone(),
            settings: st.settings.clone(),
            to: To::of(self.tg_i(RESULT)),
        })
    }

    /// What PREVIEW renders: from the view's start, at most `LISTEN_S`.
    fn tg_listen_span(&self, rate: u32) -> (usize, usize) {
        let a = self.view.0 as usize;
        let n = (LISTEN_S * rate as f64) as usize;
        (a, (a + n).min(self.range.1 as usize))
    }

    fn tg_heard_key(&self) -> String {
        let Some(st) = self.tg.as_ref() else {
            return String::new();
        };
        format!(
            "{}|{}|{:?}",
            serde_json::to_string(&st.settings).unwrap_or_default(),
            self.view.0,
            st.hits.iter().map(|h| (h.pos, h.class)).collect::<Vec<_>>()
        )
    }

    /// Render PREVIEW's sound as it is now (on a worker).
    fn tg_render(&mut self, _ctx: &Ctx) {
        let key = self.tg_heard_key();
        let Some(st) = self.tg.as_ref() else { return };
        if st.hrx.is_some() {
            return;
        }
        let Some((_, g)) = &st.got else { return };
        let (a, b) = self.tg_listen_span(g.read.rate);
        if b <= a {
            return;
        }
        let rate = g.read.rate;
        let orig: Vec<f32> = g.read.guide[a..b].to_vec();
        let hits: Vec<api::Hit> = st
            .hits
            .iter()
            .filter(|h| h.pos >= a as f64 && h.pos < b as f64)
            .map(|h| {
                let mut x = *h;
                x.pos -= a as f64;
                x
            })
            .collect();
        let settings = st.settings.clone();
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("nirudaw-trigger-preview".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let slots = settings.slots(rate as f32);
                    api::render(
                        &hits,
                        &slots,
                        &[&orig],
                        rate as f32,
                        orig.len(),
                        settings.mix(),
                    )
                }));
                if let Ok(out) = r {
                    let [l, rr] = out.main;
                    let _ = tx.send(Heard {
                        key,
                        a: (orig.clone(), orig),
                        b: (l, rr),
                    });
                }
            })
            .is_ok()
        {
            if let Some(st) = self.tg.as_mut() {
                st.hrx = Some(rx);
            }
        }
    }

    /// The files PREVIEW plays (the result, or the original).
    pub(super) fn tg_listen_path(&self, b: bool) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "nirudaw-listen-{}-trig-{}.wav",
            std::process::id(),
            if b { "b" } else { "a" }
        ))
    }

    /// PREVIEW: the result as rendered (A/B: the original); rendered
    /// first when something changed.
    pub(super) fn tg_play(&mut self, ctx: &Ctx) {
        let Some(with) = self.listen else { return };
        let key = self.tg_heard_key();
        let Some(st) = &self.tg else { return };
        let Some(h) = st.heard.clone().filter(|h| h.key == key) else {
            self.tg_render(ctx);
            return;
        };
        let rate = st.got.as_ref().map(|g| g.1.read.rate).unwrap_or(48_000);
        let (l, r) = if with { &h.b } else { &h.a };
        // Both sides at one level: a loud result is turned down for both.
        let peak =
            h.a.0
                .iter()
                .chain(&h.b.0)
                .chain(&h.b.1)
                .fold(0.0f32, |m, v| m.max(v.abs()));
        let g = if peak > 0.9 { 0.9 / peak } else { 1.0 };
        let l: Vec<f32> = l.iter().map(|v| v * g).collect();
        let r: Vec<f32> = r.iter().map(|v| v * g).collect();
        let path = self.tg_listen_path(with);
        if crate::engine::media::write_wav_f32(&path, rate, &[&l, &r]).is_ok() {
            self.sends
                .push(Action::Send(ToEngine::Audition { path: Some(path) }));
        }
    }

    /// A pad clicked: slot `k` picked and heard alone (a hit at 90 %).
    pub(super) fn tg_pad(&mut self, k: usize) {
        let Some(st) = self.tg.as_mut() else { return };
        if k >= st.settings.slots.len() {
            return;
        }
        st.slot = k;
        st.lit = Some((k, std::time::Instant::now()));
        let rate = st.got.as_ref().map(|g| g.1.read.rate).unwrap_or(48_000);
        let slot = st.settings.slots[k].api(rate as f32);
        self.tg_rows_from_slot();
        let len = (rate as f64 * 1.5) as usize;
        let silence = vec![0.0f32; len];
        let mut hit = api::hit_at(&[&[1.0f32]], rate as f32, 0.0);
        hit.velocity = 0.9;
        hit.class = Some(0);
        let out = api::render(
            &[hit],
            &[slot],
            &[&silence],
            rate as f32,
            len,
            api::Mix {
                mix: 1.0,
                ..Default::default()
            },
        );
        let path = std::env::temp_dir().join(format!(
            "nirudaw-listen-{}-trig-pad.wav",
            std::process::id()
        ));
        let [l, r] = &out.slots[0];
        if crate::engine::media::write_wav_f32(&path, rate, &[l, r]).is_ok() {
            self.sends
                .push(Action::Send(ToEngine::Audition { path: Some(path) }));
        }
    }

    /// LEARN on or off (L): on, clicks on hits are the picked slot's
    /// examples.
    pub(super) fn tg_learn(&mut self, ctx: &Ctx) {
        let Some(st) = self.tg.as_mut() else { return };
        st.learn = !st.learn;
        if st.learn && !matches!(st.settings.split, Split::Learn(_)) {
            st.settings.split = Split::Learn(Vec::new());
        }
        self.tg_rows_from_slot();
        self.tg_update(ctx);
    }

    /// AUTO SPLIT (N): the hits in as many groups as there are slots
    /// (two at least).
    pub(super) fn tg_auto(&mut self, ctx: &Ctx) {
        let Some(st) = self.tg.as_mut() else { return };
        let n = st.settings.slots.len().max(2);
        st.learn = false;
        st.settings.split = Split::Auto(n);
        self.tg_rows_from_slot();
        self.tg_update(ctx);
    }

    /// The waveform's and the pads' rectangles in the preview.
    fn tg_areas(pr: R) -> (R, R) {
        let wave = R::new(pr.x + 4.0, pr.y + 16.0, pr.w - 8.0, pr.h - PADS_H - 22.0);
        let pads = R::new(pr.x + 4.0, pr.bottom() - PADS_H - 2.0, pr.w - 8.0, PADS_H);
        (wave, pads)
    }

    /// The pads: one per slot and + (fewer than eight).
    fn tg_pad_rects(&self, pads: R) -> Vec<R> {
        let n = self
            .tg
            .as_ref()
            .map(|s| s.settings.slots.len())
            .unwrap_or(0);
        let cells = (n + usize::from(n < tg::MAX_SLOTS)).max(1);
        let w = ((pads.w - 6.0 * (tg::MAX_SLOTS as f32 - 1.0)) / tg::MAX_SLOTS as f32).floor();
        (0..cells)
            .map(|i| R::new(pads.x + i as f32 * (w + 6.0), pads.y, w, pads.h))
            .collect()
    }

    /// The threshold line's y in the waveform.
    fn tg_thr_y(&self, wave: R) -> f32 {
        wave.cy() - db_frac(self.tg_v(THRESH)) * wave.h / 2.0
    }

    /// The hit under `x` (within 5 pixels).
    fn tg_hit_at(&self, wave: R, x: f32) -> Option<usize> {
        let st = self.tg.as_ref()?;
        st.hits
            .iter()
            .enumerate()
            .map(|(i, h)| (i, (self.x_of(wave, h.pos.max(0.0) as u64) - x).abs()))
            .filter(|(_, d)| *d <= 5.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    }

    /// A mouse event over TRIGGER's preview and its buttons; Some when it
    /// is TRIGGER's (None: the dialog's own handling goes on).
    pub(super) fn tg_mouse(&mut self, m: &Mouse, l: &Layout, ctx: &Ctx) -> Option<()> {
        let (wave, pads) = Self::tg_areas(l.preview);
        match m.ev {
            MouseEv::Down { button, .. } => {
                if l.report.contains(m.x, m.y) {
                    self.tg_learn(ctx);
                    return Some(());
                }
                if l.save.contains(m.x, m.y) {
                    self.tg_auto(ctx);
                    return Some(());
                }
                if pads.contains(m.x, m.y) {
                    let rects = self.tg_pad_rects(pads);
                    if let Some(i) = rects.iter().position(|r| r.contains(m.x, m.y)) {
                        let n = self.tg.as_ref()?.settings.slots.len();
                        if i == n {
                            self.tg_set(SLOTS, (n + 1) as f32);
                            self.tg_update(ctx);
                            self.tg_set(SLOT, n as f32);
                            self.tg_update(ctx);
                        } else {
                            self.tg_pad(i);
                        }
                    }
                    return Some(());
                }
                if !wave.contains(m.x, m.y) || !self.tg_ready() && button != 1 {
                    return wave.contains(m.x, m.y).then_some(());
                }
                let rate = self
                    .tg
                    .as_ref()?
                    .got
                    .as_ref()
                    .map(|g| g.1.read.rate)
                    .unwrap_or(48_000);
                let hit = self.tg_hit_at(wave, m.x);
                let st = self.tg.as_mut()?;
                let sel = st.slot as u8;
                match (hit, button) {
                    (Some(i), 1) => {
                        let pos = st.hits[i].pos;
                        if st.learn {
                            if let Split::Learn(ex) = &mut st.settings.split {
                                let reach = tg::NEAR_MS * rate as f64 / 1000.0;
                                if let Some(j) = ex
                                    .iter()
                                    .position(|e| (e.0 - pos).abs() <= reach && e.1 == sel)
                                {
                                    ex.remove(j);
                                } else {
                                    ex.retain(|e| (e.0 - pos).abs() > reach);
                                    ex.push((pos, sel));
                                }
                            }
                        } else {
                            st.settings.edits.retain(
                                |e| !matches!(e, Edit::Slot(p, _) if (p - pos).abs() < 1.0),
                            );
                            st.settings.edits.push(Edit::Slot(pos, Some(sel)));
                        }
                        st.lit = Some((st.slot, std::time::Instant::now()));
                    }
                    (Some(i), 3) => {
                        let pos = st.hits[i].pos;
                        let out = st.hits[i].class == Some(api::NONE);
                        let near = |p: f64| (p - pos).abs() < 1.0;
                        st.settings.edits.retain(|e| match e {
                            Edit::Slot(p, _) => !near(*p),
                            Edit::Add(p, _) => !(out && near(*p)),
                        });
                        if !out {
                            st.settings.edits.push(Edit::Slot(pos, None));
                        }
                    }
                    (None, 1) => {
                        let ty = self.tg_thr_y(wave);
                        let below = 2.0 * wave.cy() - ty;
                        if (m.y - ty).abs() <= 4.0 || (m.y - below).abs() <= 4.0 {
                            if let Some(st) = self.tg.as_mut() {
                                st.thr_drag = true;
                            }
                            return Some(());
                        }
                        let f = self.frame_at(wave, m.x) as f64;
                        let st = self.tg.as_mut()?;
                        let k = match st.settings.split {
                            Split::Off => None,
                            _ => Some(sel),
                        };
                        st.settings.edits.push(Edit::Add(f, k));
                    }
                    _ => return Some(()),
                }
                self.tg_update(ctx);
                Some(())
            }
            MouseEv::Drag if self.tg.as_ref().is_some_and(|s| s.thr_drag) => {
                let h = (wave.h / 2.0).max(1.0);
                let f = ((wave.cy() - m.y).abs() / h).clamp(0.0, 1.0);
                self.tg_set(THRESH, (BOTTOM_DB + f * -BOTTOM_DB).round());
                self.tg_update(ctx);
                Some(())
            }
            MouseEv::Up { .. } => {
                if let Some(st) = self.tg.as_mut() {
                    st.thr_drag = false;
                }
                None
            }
            _ => None,
        }
    }

    pub(super) fn tg_summary(&self, ctx: &Ctx) -> String {
        let Some(st) = &self.tg else {
            return String::new();
        };
        if st.rx.is_some() {
            return "Listening for the hits ...".into();
        }
        if let Some(e) = &st.err {
            return e.clone();
        }
        let n = st.settings.slots.len();
        let per = tg::per_slot(&st.hits, n);
        let rate = ctx.project.sample_rate.max(1) as f64;
        let secs = st.take.len() as f64 / rate;
        let mut t = format!("{} hits in {:.1} s", st.hits.len(), secs);
        if !matches!(st.settings.split, Split::Off) || per[n] > 0 {
            for (k, s) in st.settings.slots.iter().enumerate() {
                t.push_str(&format!(" · {} {}", s.name, per[k]));
            }
            t.push_str(&format!(" · none {}", per[n]));
        }
        if st.learn {
            let ex = match &st.settings.split {
                Split::Learn(ex) => ex.iter().filter(|e| e.1 as usize == st.slot).count(),
                _ => 0,
            };
            t.push_str(&format!(
                " · LEARN: click hits of {} ({ex} so far)",
                st.settings
                    .slots
                    .get(st.slot)
                    .map(|s| s.name.as_str())
                    .unwrap_or("")
            ));
        }
        if st.hrx.is_some() {
            t.push_str(" · rendering the preview ...");
        }
        t
    }

    pub(super) fn tg_apply(&mut self, ctx: &Ctx) -> Option<Vec<Action>> {
        if !self.tg_ready() {
            return None;
        }
        let job = self.tg_job()?;
        let st = self.tg.as_ref()?;
        let mut out = Vec::new();
        if self.listen.is_some() {
            out.push(Action::Send(ToEngine::Audition { path: None }));
        }
        if job.to.renders() {
            out.push(Action::Send(ToEngine::Trigger {
                job: Box::new(job.clone()),
            }));
            out.push(Action::Say(format!(
                "Trigger: rendering {} ...",
                job.to.name().to_lowercase()
            )));
            return Some(out);
        }
        let (_, g) = st.got.as_ref()?;
        let f = tg::Found {
            read: g.read.clone(),
            hits: st.hits.clone(),
            classifier: st.classifier,
        };
        match tg::make_found(ctx.dir, ctx.project, &job, &f, &mut |_| {}) {
            Ok((op, say, _)) => {
                out.push(Action::Op(op));
                out.push(Action::Say(format!("{say} (Ctrl+Z undoes)")));
                Some(out)
            }
            Err(e) => {
                if let Some(st) = self.tg.as_mut() {
                    st.err = Some(e);
                }
                None
            }
        }
    }

    pub(super) fn tg_draw_buttons(&self, c: &mut Canvas, l: &Layout, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(st) = &self.tg else { return };
        if self.tg_ready() {
            w::button(
                c,
                l.listen,
                pal,
                if self.listen.is_some() {
                    "STOP"
                } else {
                    "PREVIEW"
                },
                self.hover == Some(Hit::Listen),
                self.listen.is_some(),
            );
            w::button(
                c,
                l.ab,
                pal,
                match self.listen {
                    Some(false) => "A/B: ORIGINAL",
                    _ => "A/B: TRIGGERED",
                },
                self.hover == Some(Hit::Ab),
                self.listen == Some(false),
            );
        }
        w::button(
            c,
            l.report,
            pal,
            "LEARN",
            self.hover == Some(Hit::Report),
            st.learn,
        );
        w::button(
            c,
            l.save,
            pal,
            "AUTO SPLIT",
            self.hover == Some(Hit::Save),
            matches!(st.settings.split, Split::Auto(_)),
        );
    }

    /// The waveform with the hits and the threshold, and the pads.
    pub(super) fn tg_draw(&self, c: &mut Canvas, pr: R, ctx: &Ctx) {
        let pal = ctx.pal;
        let Some(st) = &self.tg else { return };
        let (wave, pads) = Self::tg_areas(pr);
        let col = |k: usize| w::track_color(k as u8, pal);
        w::text_in(
            c,
            R::new(pr.x + 6.0, pr.y + 2.0, pr.w - 12.0, 12.0),
            Face::Sans,
            8.0,
            Align::Left,
            pal.label,
            1.0,
            &match st.take.guide {
                Guide::Sum if st.take.tracks.len() > 1 => {
                    "HITS ON THE SUM (CLICK: TO THE PICKED SLOT · RIGHT CLICK: OUT · BETWEEN: ADD)"
                        .to_string()
                }
                _ => {
                    "HITS (CLICK: TO THE PICKED SLOT · RIGHT CLICK: OUT · BETWEEN: ADD)".to_string()
                }
            },
        );
        if let Some((_, g)) = &st.got {
            // The waveform from the peaks.
            let (a, b) = self.view;
            let cols = wave.w.max(2.0) as usize;
            let span = b.saturating_sub(a).max(1) as f64;
            // On NIRUTRIGGER's scale (dBFS, 0 at the edges, -66 in the
            // middle), so the threshold line is where the detector hears.
            let half = wave.h / 2.0;
            for i in 0..cols {
                let f0 = a as f64 + span * i as f64 / cols as f64;
                let f1 = a as f64 + span * (i + 1) as f64 / cols as f64;
                let k0 = (f0 as usize) / PEAK_HOP;
                let k1 = ((f1 as usize) / PEAK_HOP + 1).min(g.peaks.len());
                if k0 >= k1 {
                    continue;
                }
                let (mut lo, mut hi) = (0.0f32, 0.0f32);
                for p in &g.peaks[k0..k1] {
                    lo = lo.min(p.0);
                    hi = hi.max(p.1);
                }
                let x = wave.x + i as f32 + 0.5;
                let y = db_frac(api::lin_db(hi.max(-lo))) * half;
                c.line(
                    x,
                    wave.cy() - y,
                    x,
                    wave.cy() + y + 0.5,
                    pal.label,
                    0.55,
                    1.0,
                );
            }
            // The threshold (above and below the middle).
            let ty = self.tg_thr_y(wave);
            for y in [ty, 2.0 * wave.cy() - ty] {
                let mut x = wave.x;
                while x < wave.right() {
                    c.line(x, y, (x + 6.0).min(wave.right()), y, pal.warn, 0.8, 1.0);
                    x += 10.0;
                }
            }
            // The hits in their slots' colours.
            let ex: Vec<(f64, u8)> = match &st.settings.split {
                Split::Learn(e) => e.clone(),
                _ => Vec::new(),
            };
            let n = st.settings.slots.len();
            for h in &st.hits {
                if h.pos < a as f64 || h.pos > b as f64 {
                    continue;
                }
                let x = self.x_of(wave, h.pos as u64).round() + 0.5;
                let len = wave.h * (0.25 + 0.75 * h.velocity.clamp(0.0, 1.0));
                let (cl, alpha) = match h.class {
                    None => (pal.text, 0.9),
                    Some(k) if (k as usize) < n => (col(k as usize), 0.95),
                    _ => (pal.edge, 0.6),
                };
                c.line(x, wave.bottom() - len, x, wave.bottom(), cl, alpha, 1.5);
                c.circle(x, wave.bottom() - len, 2.5, cl, alpha);
                if ex.iter().any(|e| (e.0 - h.pos).abs() < 2.0) {
                    c.ring(x, wave.bottom() - len, 5.0, cl, 1.0, 1.2);
                }
            }
        } else if st.rx.is_some() {
            let p = self.prog.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
            let bar = R::new(wave.x + wave.w * 0.25, wave.cy() - 3.0, wave.w * 0.5, 6.0);
            c.rrect(bar, 3.0, pal.chassis_lo, 1.0);
            c.rrect(
                R::new(bar.x, bar.y, bar.w * p.clamp(0.0, 1.0), 6.0),
                3.0,
                pal.accent,
                0.9,
            );
        }
        // The pads.
        let per = tg::per_slot(&st.hits, st.settings.slots.len());
        for (i, r) in self.tg_pad_rects(pads).iter().enumerate() {
            let Some(s) = st.settings.slots.get(i) else {
                c.rrect(*r, 4.0, pal.chassis_lo, 1.0);
                c.rrect_stroke(*r, 4.0, pal.edge, 0.8, 1.0);
                w::text_in(c, *r, Face::Sans, 12.0, Align::Center, pal.label, 1.0, "+");
                continue;
            };
            let k = col(i);
            let picked = i == st.slot;
            let lit = st.lit.is_some_and(|l| l.0 == i);
            c.rrect(*r, 4.0, pal.chassis_lo, 1.0);
            c.rrect(
                *r,
                4.0,
                k,
                if lit {
                    0.65
                } else if picked {
                    0.28
                } else {
                    0.14
                },
            );
            c.rrect(R::new(r.x, r.y, 4.0, r.h), 2.0, k, 1.0);
            c.rrect_stroke(
                *r,
                4.0,
                if picked { k } else { pal.edge },
                if picked { 1.0 } else { 0.8 },
                if picked { 1.5 } else { 1.0 },
            );
            w::text_in(
                c,
                R::new(r.x + 8.0, r.y + 4.0, r.w - 12.0, 13.0),
                Face::Sans,
                9.0,
                Align::Left,
                pal.text,
                1.0,
                &format!("{} {}", i + 1, s.name),
            );
            w::text_in(
                c,
                R::new(r.x + 8.0, r.y + 20.0, r.w - 12.0, 12.0),
                Face::Sans,
                8.0,
                Align::Left,
                pal.label,
                1.0,
                &format!(
                    "{} · {} HITS",
                    s.mode.name(),
                    per.get(i).copied().unwrap_or(0)
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests;

//! 1.13.0 trigger: TRIGGER... beefs up or replaces drums and percussion
//! with samples or NIRUTRIGGER's synth layers, offline and sample exact.
//!
//! It reads the selected audio tracks (one, or several recorded together
//! such as TOM L, TOM R and CONGAS) over the time selection, the selected
//! clips or the whole tracks, finds the hits on a GUIDE track or on their
//! sum (as QUANTIZE AUDIO does), sorts them to slots (LEARN from clicked
//! examples, or AUTO SPLIT into N groups) and then does one of:
//!
//! - **ADD AS PLUGIN**: NIRUTRIGGER on the track with these settings;
//! - **NEW AUDIO TRACK** (or **ONE TRACK PER SLOT**): the slots rendered
//!   into a new file, its clip starting on the very sample the read
//!   started on, placed under the source, named "<track> TRIG <slot>";
//! - **NEW MIDI TRACK WITH NIRUDRUMS**: one note per hit and slot, its
//!   velocity from the hit;
//! - **REPLACE IN PLACE**: every clip of the track gets a new take (the
//!   plugin's output); the recording stays under TAKES.
//!
//! Whatever it does is one `Op::Batch`, so one undo step takes it back.
//!
//! The detection, the classes and the sound are NIRUTRIGGER's own
//! (`api`). What NIRUDAW keeps ([`Settings`]: the slots as source specs,
//! LEARN's examples and the user's clicks as sample positions) is plain
//! data, so the dialog can send a [`Job`] to the engine as it is and the
//! engine finds the very same hits again ([`hits`]): the dialog
//! (`ui/cliptools/trigger.rs`), the engine's render (`ToEngine::Trigger`)
//! and `nirudaw trigger` call the same functions, so they agree hit for
//! hit and sample for sample.
use crate::model::{AudioTake, Clip, ClipData, MidiTake, Note, Project, TrackKind};
use crate::ops::{apply, Op, TrackField};
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub mod api;
pub mod cli;
#[cfg(test)]
pub(crate) mod tests;

/// Slots at most (NIRUTRIGGER's).
pub const MAX_SLOTS: usize = 8;
/// A render goes on this long after the range, so the last hits ring
/// out (seconds).
pub const TAIL_S: f64 = 2.0;
/// NIRUTRIGGER's slug (its plugin id).
pub const SLUG: &str = "nirutrigger";
/// A click this close to a hit (ms) is on it.
pub const NEAR_MS: f64 = 2.0;

// ------------------------------------------------------------------ types

/// What the result is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum To {
    Plugin,
    #[default]
    Audio,
    AudioPerSlot,
    Midi,
    Replace,
}

/// RESULT's names (`To::of`).
pub const RESULTS: [&str; 5] = [
    "ADD AS PLUGIN",
    "NEW AUDIO TRACK",
    "ONE TRACK PER SLOT",
    "NEW MIDI TRACK WITH NIRUDRUMS",
    "REPLACE IN PLACE",
];

impl To {
    pub const ALL: [To; 5] = [
        To::Plugin,
        To::Audio,
        To::AudioPerSlot,
        To::Midi,
        To::Replace,
    ];

    pub fn of(i: usize) -> To {
        To::ALL[i.min(4)]
    }

    pub fn index(self) -> usize {
        To::ALL.iter().position(|t| *t == self).unwrap_or(1)
    }

    pub fn name(self) -> &'static str {
        RESULTS[self.index()]
    }

    /// From `--to`: plugin, audio, audio-per-slot, midi, replace.
    pub fn parse(s: &str) -> Option<To> {
        Some(match s.to_ascii_lowercase().as_str() {
            "plugin" => To::Plugin,
            "audio" | "track" => To::Audio,
            "audio-per-slot" | "per-slot" | "slots" => To::AudioPerSlot,
            "midi" | "nirudrums" => To::Midi,
            "replace" | "take" => To::Replace,
            _ => return None,
        })
    }

    /// Whether it renders audio (on a worker thread, into media/).
    pub fn renders(self) -> bool {
        matches!(self, To::Audio | To::AudioPerSlot | To::Replace)
    }
}

/// A slot's mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The original plus the sample.
    #[default]
    Layer,
    /// The original muted where the slot triggers.
    Replace,
    /// Only hits below a level trigger (ghost notes).
    Fill,
}

/// MODE's names.
pub const MODES: [&str; 3] = ["LAYER", "REPLACE", "FILL"];

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Layer, Mode::Replace, Mode::Fill];

    pub fn of(i: usize) -> Mode {
        Mode::ALL[i.min(2)]
    }

    pub fn index(self) -> usize {
        Mode::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        MODES[self.index()]
    }

    /// From `--mode`: layer, replace, fill.
    pub fn parse(s: &str) -> Option<Mode> {
        Some(match s.to_ascii_lowercase().as_str() {
            "layer" => Mode::Layer,
            "replace" => Mode::Replace,
            "fill" => Mode::Fill,
            _ => return None,
        })
    }

    fn api(self) -> api::Mode {
        match self {
            Mode::Layer => api::Mode::Layer,
            Mode::Replace => api::Mode::Replace,
            Mode::Fill => api::Mode::Fill,
        }
    }
}

/// A slot as NIRUDAW keeps it: its name, NIRUTRIGGER's source text
/// ("synth:sub", "/path/kick.wav", a folder, "kit:KIT#Snare"), the slot's
/// sound and the NIRUDRUMS note it writes in a MIDI result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlotSet {
    pub name: String,
    pub source: String,
    pub mode: Mode,
    pub level_db: f32,
    pub pan: f32,
    /// Semitones (cents as the fraction).
    pub pitch: f32,
    /// DECAY: the time to -60 dB (ms); 0 the sound's own length.
    pub decay_ms: f32,
    /// TONE: -1 dark .. 1 bright.
    pub tone: f32,
    pub invert: bool,
    pub note: u8,
}

impl SlotSet {
    /// Slot `i` playing `source` (a spec), named from it.
    pub fn new(i: usize, source: &str) -> SlotSet {
        let source = api::canon(source);
        let name = if source.is_empty() {
            format!("SLOT {}", i + 1)
        } else {
            api::label_of(&source)
        };
        let note = note_for(&name, i);
        SlotSet {
            name,
            source,
            mode: Mode::Layer,
            level_db: 0.0,
            pan: 0.0,
            pitch: 0.0,
            decay_ms: 0.0,
            tone: 0.0,
            invert: false,
            note,
        }
    }

    /// A NIRUTRIGGER slot from NIRUDAW's, its source loaded at `sr` (one
    /// that cannot load plays nothing).
    pub fn api(&self, sr: f32) -> api::Slot {
        api::Slot {
            name: self.name.clone(),
            source: api::Source::from_text(&self.source, sr),
            mode: self.mode.api(),
            level_db: self.level_db,
            pan: self.pan,
            pitch: self.pitch,
            decay_ms: self.decay_ms,
            tone: self.tone,
            invert: self.invert,
            ..Default::default()
        }
    }

    /// NIRUDAW's slot from a NIRUTRIGGER slot.
    pub fn of_api(i: usize, s: &api::Slot) -> SlotSet {
        let mut x = SlotSet::new(i, &s.source.to_text());
        if !s.name.trim().is_empty() {
            x.name = s.name.trim().to_uppercase();
            x.note = note_for(&x.name, i);
        }
        x.mode = match s.mode {
            api::Mode::Layer => Mode::Layer,
            api::Mode::Replace => Mode::Replace,
            api::Mode::Fill => Mode::Fill,
        };
        x.level_db = s.level_db;
        x.pan = s.pan;
        x.pitch = s.pitch;
        x.decay_ms = s.decay_ms;
        x.tone = s.tone;
        x.invert = s.invert;
        x
    }

    /// The source's short name.
    pub fn label(&self) -> String {
        api::label_of(&self.source)
    }
}

/// The NIRUDRUMS note a slot named `name` (the `i`-th) writes: the piece
/// its name says (KICK, SNARE, TOM 2, FLOOR ...), else a GM note for
/// what it sounds like, else the next of kick, snare and the toms.
pub fn note_for(name: &str, i: usize) -> u8 {
    use crate::drumsmidi::{piece_of_name, Piece};
    let w = name.to_lowercase();
    if let Some(p) = piece_of_name(&w) {
        return p.key();
    }
    let has = |k: &str| w.contains(k);
    if has("sub") || has("boom") {
        return 36;
    }
    if has("noise") || has("clap") {
        return 38;
    }
    if has("cymbal") || has("crash") {
        return 49;
    }
    if has("ride") {
        return 51;
    }
    if has("cowbell") || has("bell") {
        return 56;
    }
    if has("tamb") {
        return 54;
    }
    Piece::ALL[i % Piece::ALL.len()].key()
}

/// A preset's slots as NIRUDAW keeps them.
pub fn preset_slots(pr: &api::Preset) -> Vec<SlotSet> {
    pr.slots
        .iter()
        .enumerate()
        .map(|(i, x)| SlotSet::of_api(i, x))
        .collect()
}

/// Where the hits are found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guide {
    /// The sum of the tracks.
    #[default]
    Sum,
    Track(u32),
}

/// What TRIGGER reads: the tracks (in the project's order), the one the
/// result is for (the plugin's, REPLACE's samples), the guide and the
/// project samples.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub tracks: Vec<u32>,
    pub home: u32,
    pub guide: Guide,
    pub span: (u64, u64),
}

impl Take {
    pub fn len(&self) -> usize {
        self.span.1.saturating_sub(self.span.0) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The tracks the hits are found on.
    pub fn guide_tracks(&self) -> Vec<u32> {
        match self.guide {
            Guide::Sum => self.tracks.clone(),
            Guide::Track(t) => vec![t],
        }
    }
}

/// How the hits go to the slots.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    /// Every hit plays every slot (layers on one sound).
    #[default]
    Off,
    /// AUTO SPLIT: the hits clustered into N groups, slot by slot.
    Auto(usize),
    /// LEARN: example hits clicked per slot (position from the take's
    /// start, slot).
    Learn(Vec<(f64, u8)>),
}

/// The user's own changes to the hits found, by position (samples from
/// the take's start; a click within `NEAR_MS` of a hit is on it).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    /// The hit plays this slot only (`None`: no slot, it is left out).
    Slot(f64, Option<u8>),
    /// A hit added where nothing was found (playing this slot; None:
    /// every slot).
    Add(f64, Option<u8>),
}

/// The detection's settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Detect {
    /// SENSITIVITY 0..1.
    pub sensitivity: f32,
    /// The threshold line (dBFS): nothing quieter is a hit.
    pub threshold_db: f32,
    pub retrigger_ms: f32,
    pub flam_ms: f32,
    /// The detector's bleed filter (Hz; 20 and 20000 are off).
    pub hp_hz: f32,
    pub lp_hz: f32,
}

impl Default for Detect {
    fn default() -> Self {
        let d = api::DetectSettings::default();
        Detect {
            sensitivity: d.sensitivity,
            threshold_db: d.threshold_db,
            retrigger_ms: d.retrigger_ms,
            flam_ms: 12.0,
            hp_hz: HP_OFF,
            lp_hz: LP_OFF,
        }
    }
}

/// The bleed filter's ends, where it is off.
pub const HP_OFF: f32 = 20.0;
pub const LP_OFF: f32 = 20_000.0;

impl Detect {
    /// NIRUTRIGGER's settings; `key`: a sidechain key is given.
    pub fn api(&self, key: bool) -> api::DetectSettings {
        api::DetectSettings {
            sensitivity: self.sensitivity,
            threshold_db: self.threshold_db,
            retrigger_ms: self.retrigger_ms,
            flam_ms: self.flam_ms,
            hp_hz: if self.hp_hz <= HP_OFF {
                0.0
            } else {
                self.hp_hz
            },
            lp_hz: if self.lp_hz >= LP_OFF {
                0.0
            } else {
                self.lp_hz
            },
            key: key.then(api::KeySettings::default),
        }
    }

    /// NIRUDAW's settings from NIRUTRIGGER's.
    pub fn of_api(d: &api::DetectSettings) -> Detect {
        Detect {
            sensitivity: d.sensitivity,
            threshold_db: d.threshold_db,
            retrigger_ms: d.retrigger_ms,
            flam_ms: d.flam_ms,
            hp_hz: if d.hp_hz > 0.0 { d.hp_hz } else { HP_OFF },
            lp_hz: if d.lp_hz > 0.0 { d.lp_hz } else { LP_OFF },
        }
    }
}

/// Every setting of a TRIGGER run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub detect: Detect,
    pub slots: Vec<SlotSet>,
    /// MIX: the original against the samples, 0..1: 0 the original
    /// alone, 0.5 both at full level, 1 the samples alone.
    pub mix: f32,
    pub split: Split,
    /// The sidechain key track (a louder hit there at the same moment is
    /// bleed, not a hit).
    pub key: Option<u32>,
    pub edits: Vec<Edit>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            detect: Default::default(),
            slots: vec![SlotSet::new(0, "synth:sub")],
            mix: 0.5,
            split: Split::Off,
            key: None,
            edits: Vec::new(),
        }
    }
}

impl Settings {
    /// NIRUTRIGGER's slots, the sources loaded at `sr`.
    pub fn slots(&self, sr: f32) -> Vec<api::Slot> {
        self.slots.iter().map(|s| s.api(sr)).collect()
    }

    pub fn mix(&self) -> api::Mix {
        api::Mix {
            mix: self.mix.clamp(0.0, 1.0),
            ..Default::default()
        }
    }

    /// The settings as one NIRUTRIGGER (ADD AS PLUGIN): the slots split
    /// by `classifier` when the hits are split.
    pub fn setup(&self, classifier: Option<&api::Classifier>, sr: f32) -> api::Setup {
        let mut st = api::Setup::new();
        // The name the plugin shows for what TRIGGER set up.
        st.name = "TRIGGER".into();
        st.detect = self.detect.api(self.key.is_some());
        let mut slots = self.slots(sr);
        slots.truncate(api::SLOTS);
        while slots.len() < api::SLOTS {
            slots.push(api::Slot::default());
        }
        st.slots = slots;
        st.mix = self.mix();
        match (classifier, &self.split) {
            (Some(c), Split::Auto(_) | Split::Learn(_)) => {
                let conf = st.classifier.min_confidence;
                st.classifier = *c;
                st.classifier.min_confidence = conf;
                st.split = true;
            }
            _ => st.split = false,
        }
        st.apply_split();
        st
    }

    pub fn notes(&self) -> Vec<u8> {
        self.slots.iter().map(|s| s.note).collect()
    }
}

/// The samples of the libraries for SOURCE (spec, name).
pub fn library() -> Vec<(String, String)> {
    api::library()
}

/// Whether hit `h` plays slot `k`.
pub fn plays(h: &api::Hit, k: usize) -> bool {
    api::plays(h, k)
}

// ---------------------------------------------------------- what is read

fn is_audio(p: &Project, id: u32) -> bool {
    p.track(id).is_some_and(|t| {
        t.kind == TrackKind::Audio
            && t.clips
                .iter()
                .any(|c| matches!(c.data, ClipData::Audio { .. }))
    })
}

/// The audio tracks TRIGGER takes from the picked tracks `picked` and the
/// selected clips `clips`, in the project's order.
pub fn tracks_of(p: &Project, picked: &[u32], clips: &[u32]) -> Vec<u32> {
    let mut want: Vec<u32> = picked.iter().copied().filter(|t| is_audio(p, *t)).collect();
    if want.is_empty() {
        for c in clips {
            if let Some((t, _)) = p.find_clip(*c) {
                if is_audio(p, t.id) && !want.contains(&t.id) {
                    want.push(t.id);
                }
            }
        }
    }
    p.tracks
        .iter()
        .map(|t| t.id)
        .filter(|t| want.contains(t))
        .collect()
}

/// The project samples of clip `c`.
pub fn clip_samples(c: &Clip, tm: &TempoMap) -> Option<(u64, u64)> {
    let ClipData::Audio { frames, .. } = &c.data else {
        return None;
    };
    let s = tm.beat_to_sample(c.start).round().max(0.0) as u64;
    Some((s, s + frames))
}

/// The samples the audio clips of `tracks` cover (the first start to the
/// last end).
pub fn tracks_span(p: &Project, tm: &TempoMap, tracks: &[u32]) -> Option<(u64, u64)> {
    let (mut a, mut b) = (u64::MAX, 0u64);
    for t in p.tracks.iter().filter(|t| tracks.contains(&t.id)) {
        for c in t.clips.iter().filter(|c| !c.mute) {
            if let Some((s, e)) = clip_samples(c, tm) {
                a = a.min(s);
                b = b.max(e);
            }
        }
    }
    (b > a).then_some((a, b))
}

/// What TRIGGER reads for the picked tracks, the selected clips and the
/// time selection `sel` (beats): the selection, else the selected clips,
/// else the whole tracks. `home`: the selected track when it is one of
/// them, else the first.
pub fn take_of(
    p: &Project,
    picked: &[u32],
    selected: Option<u32>,
    clips: &[u32],
    sel: Option<(f64, f64)>,
) -> Result<Take, String> {
    let tracks = tracks_of(p, picked, clips);
    let Some(first) = tracks.first().copied() else {
        return Err("TRIGGER: select an audio track with drums or percussion first".into());
    };
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let all = tracks_span(p, &tm, &tracks).ok_or("TRIGGER: the tracks have no audio")?;
    let span = if let Some((a, b)) = sel.filter(|s| s.1 > s.0 + 1e-9) {
        let s = (
            tm.beat_to_sample(a).round().max(0.0) as u64,
            tm.beat_to_sample(b).round().max(0.0) as u64,
        );
        (s.0.max(all.0), s.1.min(all.1))
    } else {
        let mut cs = (u64::MAX, 0u64);
        for id in clips {
            if let Some((t, c)) = p.find_clip(*id) {
                if tracks.contains(&t.id) {
                    if let Some((a, b)) = clip_samples(c, &tm) {
                        cs = (cs.0.min(a), cs.1.max(b));
                    }
                }
            }
        }
        if cs.1 > cs.0 {
            cs
        } else {
            all
        }
    };
    if span.1 <= span.0 {
        return Err("TRIGGER: no audio in the selection".into());
    }
    let home = selected.filter(|s| tracks.contains(s)).unwrap_or(first);
    Ok(Take {
        tracks,
        home,
        guide: Guide::Sum,
        span,
    })
}

/// What was read: the guide's sound (mono) and the key's, at `rate`,
/// from project sample `take.span.0`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub rate: u32,
    pub guide: Vec<f32>,
    pub key: Option<Vec<f32>>,
}

/// Read the guide (and the key track) over the take.
pub fn read(dir: &Path, p: &Project, take: &Take, key: Option<u32>) -> Result<Read, String> {
    let (s0, s1) = take.span;
    let guide = crate::tempofrom::read_sum(dir, p, &take.guide_tracks(), s0, s1)?;
    let key = match key.filter(|k| !take.guide_tracks().contains(k)) {
        Some(k) => Some(crate::tempofrom::read_sum(dir, p, &[k], s0, s1)?),
        None => None,
    };
    Ok(Read {
        rate: p.sample_rate.max(1),
        guide,
        key,
    })
}

/// The hits NIRUTRIGGER finds in what was read (positions from the
/// take's start), before the slots are chosen.
pub fn detect(r: &Read, s: &Settings) -> Vec<api::Hit> {
    let a: &[&[f32]] = &[&r.guide];
    let key: Option<Vec<&[f32]>> = r.key.as_ref().map(|k| vec![k.as_slice()]);
    api::detect(
        a,
        r.rate as f32,
        &s.detect.api(key.is_some()),
        key.as_deref(),
    )
}

/// The index of the hit within `NEAR_MS` of `pos` (the nearest).
pub fn near(hits: &[api::Hit], pos: f64, rate: u32) -> Option<usize> {
    let reach = NEAR_MS * rate as f64 / 1000.0;
    hits.iter()
        .enumerate()
        .map(|(i, h)| (i, (h.pos - pos).abs()))
        .filter(|(_, d)| *d <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
}

/// The hits as the result plays them: `found` (from `detect`) with the
/// user's added hits, sorted to the slots by `s.split`, then the user's
/// own choices on top. The classifier made, when there is one.
pub fn sorted(
    r: &Read,
    found: &[api::Hit],
    s: &Settings,
) -> (Vec<api::Hit>, Option<api::Classifier>) {
    let a: &[&[f32]] = &[&r.guide];
    let rate = r.rate as f32;
    let mut hits = found.to_vec();
    for e in &s.edits {
        if let Edit::Add(pos, _) = e {
            if near(&hits, *pos, r.rate).is_none() && *pos >= 0.0 && (*pos as usize) < r.guide.len()
            {
                hits.push(api::hit_at(a, rate, *pos));
            }
        }
    }
    hits.sort_by(|x, y| x.pos.total_cmp(&y.pos));
    let n = s.slots.len().max(1);
    let cl = match &s.split {
        Split::Off => {
            for h in hits.iter_mut() {
                h.class = None;
            }
            None
        }
        Split::Auto(k) => {
            let c = api::Classifier::auto(&hits, (*k).clamp(1, n));
            c.classify(&mut hits);
            Some(c)
        }
        Split::Learn(ex) => {
            let ex: Vec<(api::Features, u8)> = ex
                .iter()
                .filter(|e| (e.1 as usize) < n)
                .map(|(pos, k)| {
                    let f = near(&hits, *pos, r.rate)
                        .map(|i| hits[i].features)
                        .unwrap_or_else(|| api::features_at(a, rate, *pos));
                    (f, *k)
                })
                .collect();
            if ex.is_empty() {
                for h in hits.iter_mut() {
                    h.class = None;
                }
                None
            } else {
                let c = api::Classifier::learn(&ex);
                c.classify(&mut hits);
                Some(c)
            }
        }
    };
    // Under a split a hit the classifier is not sure of plays none.
    if cl.is_some() {
        for h in hits.iter_mut() {
            if h.class.is_none() {
                h.class = Some(api::NONE);
            }
        }
    }
    // The examples play their own slot.
    if let Split::Learn(ex) = &s.split {
        for (pos, k) in ex {
            if let Some(i) = near(&hits, *pos, r.rate) {
                hits[i].class = Some(*k);
            }
        }
    }
    for e in &s.edits {
        match *e {
            Edit::Slot(pos, k) | Edit::Add(pos, k) => {
                if let Some(i) = near(&hits, pos, r.rate) {
                    hits[i].class = match (e, k) {
                        (Edit::Add(..), None) if s.split == Split::Off => None,
                        (_, Some(k)) => Some(k),
                        (_, None) => Some(api::NONE),
                    };
                }
            }
        }
    }
    (hits, cl)
}

/// Read, detect and sort: the hits of a take as the dialog showed them.
pub fn hits(
    dir: &Path,
    p: &Project,
    take: &Take,
    s: &Settings,
) -> Result<(Read, Vec<api::Hit>, Option<api::Classifier>), String> {
    let r = read(dir, p, take, s.key)?;
    let found = detect(&r, s);
    let (h, c) = sorted(&r, &found, s);
    Ok((r, h, c))
}

/// The hits per slot (and those that play none, last).
pub fn per_slot(hits: &[api::Hit], slots: usize) -> Vec<usize> {
    let mut v = vec![0usize; slots + 1];
    for h in hits {
        let mut any = false;
        for (k, n) in v.iter_mut().enumerate().take(slots) {
            if plays(h, k) {
                *n += 1;
                any = true;
            }
        }
        if !any {
            v[slots] += 1;
        }
    }
    v
}

// ------------------------------------------------------------- results

/// A TRIGGER result to make: what is read, every setting (with the
/// user's clicks) and the result. Plain data: the engine gets it as it
/// is (`ToEngine::Trigger`) and finds the same hits again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub take: Take,
    pub settings: Settings,
    pub to: To,
}

/// What a job found: the guide read, the hits as they play, the
/// classifier.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub read: Read,
    pub hits: Vec<api::Hit>,
    pub classifier: Option<api::Classifier>,
}

impl Found {
    pub fn of(dir: &Path, p: &Project, job: &Job) -> Result<Found, String> {
        let (read, hits, classifier) = hits(dir, p, &job.take, &job.settings)?;
        Ok(Found {
            read,
            hits,
            classifier,
        })
    }
}

/// The ops of a result as they are made, applied to a copy as they go
/// (the ids the engine will hand out).
struct Build {
    q: Project,
    ops: Vec<Op>,
}

impl Build {
    fn push(&mut self, o: Op) -> Result<(), String> {
        apply(&mut self.q, &o)?;
        self.ops.push(o);
        Ok(())
    }

    /// A new track; its id.
    fn track(
        &mut self,
        kind: TrackKind,
        name: &str,
        plugin: Option<&str>,
        index: usize,
    ) -> Result<u32, String> {
        let before: Vec<u32> = self.q.tracks.iter().map(|t| t.id).collect();
        self.push(Op::AddTrack {
            kind,
            name: name.to_string(),
            plugin: plugin.map(|s| s.to_string()),
            index: Some(index),
        })?;
        self.q
            .tracks
            .iter()
            .map(|t| t.id)
            .find(|i| !before.contains(i))
            .ok_or_else(|| "TRIGGER: the new track is missing".into())
    }
}

/// Where new tracks go: right under the last of the take's tracks.
fn under(p: &Project, take: &Take) -> usize {
    p.tracks
        .iter()
        .rposition(|t| take.tracks.contains(&t.id))
        .map(|i| i + 1)
        .unwrap_or(p.tracks.len())
}

fn home_name(p: &Project, take: &Take) -> String {
    p.track(take.home)
        .map(|t| t.name.clone())
        .unwrap_or_else(|| "TRACK".into())
}

/// A new track's name: "<track> TRIG <slot>" ("<track> TRIG" for several).
pub fn trig_name(track: &str, slot: Option<&str>) -> String {
    match slot {
        Some(s) if !s.is_empty() => format!("{track} TRIG {s}"),
        _ => format!("{track} TRIG"),
    }
}

/// An audio clip of `file` (`frames` long) from project sample `s0`.
fn audio_clip(tm: &TempoMap, s0: u64, file: String, frames: u64, name: &str) -> Clip {
    Clip {
        color: None,
        comp: Vec::new(),
        x: Default::default(),
        id: 0,
        start: tm.sample_to_beat(s0 as f64),
        name: name.to_string(),
        mute: false,
        take: 0,
        data: ClipData::Audio {
            frames,
            takes: vec![AudioTake { file, src: 0 }],
            fade_in: 0,
            fade_out: 0,
            gain_db: 0.0,
            fade_curve: 0,
            looped: None,
            ext: Default::default(),
        },
    }
}

/// ADD AS PLUGIN: NIRUTRIGGER after the home track's effects with the
/// job's settings (and its key, when there is one).
pub fn plugin_op(p: &Project, job: &Job, f: &Found) -> Result<(Op, String), String> {
    let e = crate::plugins::find(SLUG).ok_or("TRIGGER: NIRUTRIGGER is not in this NIRUDAW")?;
    let state = plugin_state(e, job, f);
    let mut b = Build {
        q: p.clone(),
        ops: Vec::new(),
    };
    let before: Vec<u32> = slot_ids(&b.q, job.take.home);
    b.push(Op::AddSlot {
        track: job.take.home,
        plugin: SLUG.into(),
        instrument: false,
        index: None,
        state,
    })?;
    if let Some(k) = job.settings.key {
        if let Some(id) = slot_ids(&b.q, job.take.home)
            .into_iter()
            .find(|i| !before.contains(i))
        {
            b.push(Op::SetKey {
                slot: id,
                from: Some(k),
            })?;
        }
    }
    let say = format!(
        "Trigger: NIRUTRIGGER on {} with {} {}",
        home_name(p, &job.take),
        job.settings.slots.len(),
        if job.settings.slots.len() == 1 {
            "slot"
        } else {
            "slots"
        }
    );
    Ok((Op::Batch { ops: b.ops }, say))
}

fn slot_ids(p: &Project, track: u32) -> Vec<u32> {
    p.track(track)
        .map(|t| t.fx.iter().map(|s| s.id).collect())
        .unwrap_or_default()
}

/// NIRUTRIGGER's state for the job's settings (the classes it learned
/// with them).
pub fn plugin_state(_e: &crate::plugins::Entry, job: &Job, f: &Found) -> String {
    job.settings
        .setup(f.classifier.as_ref(), f.read.rate as f32)
        .to_state()
}

/// NEW MIDI TRACK WITH NIRUDRUMS: a NIRUDRUMS track under the source with
/// one MIDI clip over the take: a note per hit and slot (the slot's note,
/// the hit's velocity), as played (no humanize).
pub fn midi_op(p: &Project, job: &Job, f: &Found) -> Result<(Op, String), String> {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let (s0, s1) = job.take.span;
    let start = tm.sample_to_beat(s0 as f64);
    let len = tm.sample_to_beat(s1 as f64) - start;
    let mut midi = api::to_midi(&f.hits, &job.settings.notes(), f.read.rate as f32);
    midi.sort_by(|a, b| a.pos.total_cmp(&b.pos).then(a.key.cmp(&b.key)));
    let beat = |pos: f64| tm.sample_to_beat(s0 as f64 + pos) - start;
    let mut notes: Vec<Note> = Vec::new();
    for (i, m) in midi.iter().enumerate() {
        let b = beat(m.pos);
        if b < 0.0 || b >= len {
            continue;
        }
        let next = midi[i + 1..]
            .iter()
            .find(|n| n.key == m.key)
            .map(|n| beat(n.pos))
            .unwrap_or(len);
        let l = (next - b).clamp(1.0 / 256.0, 0.25);
        notes.push(Note(b, l, m.key, m.velocity.clamp(1, 127), 9));
    }
    if notes.is_empty() {
        return Err("TRIGGER: no hits to write".into());
    }
    let mut b = Build {
        q: p.clone(),
        ops: Vec::new(),
    };
    let name = format!("{} MIDI", trig_name(&home_name(p, &job.take), None));
    let id = b.track(
        TrackKind::Instrument,
        &name,
        Some("nirudrums"),
        under(p, &job.take),
    )?;
    // The hits as played: no humanize (the timing is the drummer's).
    if let (Some(slot), Some(e)) = (
        b.q.track(id).and_then(|t| t.instrument.clone()),
        crate::plugins::find("nirudrums"),
    ) {
        if let Some(hz) = e.param("humanize") {
            let state = e.with_values(&slot.state, |v| {
                let mut v = v.to_vec();
                if let Some(x) = v.get_mut(hz) {
                    *x = 0.0;
                }
                v
            });
            b.push(Op::SetSlotState { id: slot.id, state })?;
        }
    }
    let n = notes.len();
    b.push(Op::AddClip {
        track: id,
        clip: Clip {
            id: 0,
            start,
            name: "TRIGGER".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                len,
                takes: vec![MidiTake {
                    notes,
                    cc: Vec::new(),
                }],
                looped: None,
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        },
    })?;
    Ok((
        Op::Batch { ops: b.ops },
        format!("Trigger: {n} notes on a new NIRUDRUMS track ({name})"),
    ))
}

/// The renders of an audio result, as written: (track name, file,
/// frames).
pub type Written = Vec<(String, String, u64)>;

/// Render the job's audio results into media/ (the files' names are
/// taken as they are made) and make the ops: NEW AUDIO TRACK, ONE TRACK
/// PER SLOT or REPLACE IN PLACE. The plugin and MIDI results need no
/// render: they are made here too, so one call does every result.
pub fn make(
    dir: &Path,
    p: &Project,
    job: &Job,
    progress: &mut dyn FnMut(f32),
) -> Result<(Op, String, Vec<String>), String> {
    let f = Found::of(dir, p, job)?;
    progress(0.2);
    make_found(dir, p, job, &f, progress)
}

/// `make` with the hits already found.
pub fn make_found(
    dir: &Path,
    p: &Project,
    job: &Job,
    f: &Found,
    progress: &mut dyn FnMut(f32),
) -> Result<(Op, String, Vec<String>), String> {
    match job.to {
        To::Plugin => plugin_op(p, job, f).map(|(o, s)| (o, s, Vec::new())),
        To::Midi => midi_op(p, job, f).map(|(o, s)| (o, s, Vec::new())),
        To::Audio | To::AudioPerSlot => audio_ops(dir, p, job, f, progress),
        To::Replace => replace_ops(dir, p, job, f, progress),
    }
}

/// The render of the take: the slots alone and the main out, over the
/// take and `TAIL_S` after it. `original`: what the plugin hears.
pub fn render_take(f: &Found, job: &Job) -> api::Rendered {
    let r = &f.read;
    let tail = (TAIL_S * r.rate as f64) as usize;
    let len = job.take.len() + tail;
    let mut o = r.guide.clone();
    o.resize(len, 0.0);
    api::render(
        &f.hits,
        &job.settings.slots(r.rate as f32),
        &[&o],
        r.rate as f32,
        len,
        job.settings.mix(),
    )
}

fn audio_ops(
    dir: &Path,
    p: &Project,
    job: &Job,
    f: &Found,
    progress: &mut dyn FnMut(f32),
) -> Result<(Op, String, Vec<String>), String> {
    if f.hits.is_empty() {
        return Err("TRIGGER: no hits to render".into());
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let r = &f.read;
    progress(0.3);
    let out = render_take(f, job);
    progress(0.7);
    let track = home_name(p, &job.take);
    let mut b = Build {
        q: p.clone(),
        ops: Vec::new(),
    };
    let mut index = under(p, &job.take);
    let mut files = Vec::new();
    let mut made: Vec<(String, Vec<Vec<f32>>)> = Vec::new();
    let slots = &job.settings.slots;
    if job.to == To::AudioPerSlot && slots.len() > 1 {
        for (k, s) in slots.iter().enumerate() {
            if !f.hits.iter().any(|h| plays(h, k)) {
                continue;
            }
            made.push((trig_name(&track, Some(&s.name)), out.slots[k].to_vec()));
        }
    } else {
        // The trigger alone: every slot (and the room), no original.
        let sum = out.samples.to_vec();
        let name = if slots.len() == 1 {
            trig_name(&track, Some(&slots[0].name))
        } else {
            trig_name(&track, None)
        };
        made.push((name, sum));
    }
    let tag = "trig";
    for (name, chans) in made {
        let (file, frames) =
            crate::control::write_take(dir, &format!("{name}.wav"), tag, r.rate, &chans)?;
        let id = b.track(TrackKind::Audio, &name, None, index)?;
        index += 1;
        b.push(Op::SetTrack {
            id,
            field: TrackField::Input(crate::model::Input::of(vec![0, 1])),
        })
        .ok();
        b.push(Op::AddClip {
            track: id,
            clip: audio_clip(&tm, job.take.span.0, file.clone(), frames, &name),
        })?;
        files.push(file);
    }
    progress(1.0);
    let n = files.len();
    let say = format!(
        "Trigger: {} hits on {n} new {} under {track}",
        f.hits.len(),
        if n == 1 { "track" } else { "tracks" }
    );
    Ok((Op::Batch { ops: b.ops }, say, files))
}

/// REPLACE IN PLACE: every unmuted clip of the take's tracks over the
/// take gets a new take that plays. The home track's is NIRUTRIGGER's
/// main out (its sound with the slots); the other tracks' only change
/// where a slot in REPLACE mode ducks them (else they are left alone).
fn replace_ops(
    dir: &Path,
    p: &Project,
    job: &Job,
    f: &Found,
    progress: &mut dyn FnMut(f32),
) -> Result<(Op, String, Vec<String>), String> {
    use crate::engine::media::Media;
    if f.hits.is_empty() {
        return Err("TRIGGER: no hits to render".into());
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let ducks = job.settings.slots.iter().any(|s| s.mode == Mode::Replace);
    let (s0, s1) = job.take.span;
    let mut clips: Vec<(u32, Clip)> = Vec::new();
    for t in p.tracks.iter().filter(|t| job.take.tracks.contains(&t.id)) {
        if t.id != job.take.home && !ducks {
            continue;
        }
        for c in t.clips.iter().filter(|c| !c.mute) {
            let Some((a, b)) = clip_samples(c, &tm) else {
                continue;
            };
            if b <= s0 || a >= s1 {
                continue;
            }
            if !c.comp.is_empty() || crate::audioedit::audio_loop(c).is_some() {
                return Err(
                    "TRIGGER: flatten the comp or unloop the clip first (RENDER CLIP)".into(),
                );
            }
            clips.push((t.id, (**c).clone()));
        }
    }
    let mut ops = Vec::new();
    let mut files = Vec::new();
    let k = clips.len().max(1) as f32;
    for (i, (tid, mut c)) in clips.into_iter().enumerate() {
        let (a, _) = clip_samples(&c, &tm).unwrap_or((0, 0));
        let (ClipData::Audio { frames, .. }, Some(take)) = (&c.data, c.audio().cloned()) else {
            continue;
        };
        let frames = *frames;
        let m = Media::open(&dir.join(&take.file))?;
        let chans: Vec<Vec<f32>> = (0..m.channels.clamp(1, 2))
            .map(|ch| {
                (0..frames)
                    .map(|f| {
                        let v = if take.src + f < m.frames {
                            m.sample(take.src + f, ch)
                        } else {
                            0.0
                        };
                        if v.is_finite() {
                            v
                        } else {
                            0.0
                        }
                    })
                    .collect()
            })
            .collect();
        // The hits inside this clip and the take, from the clip's start.
        let hits: Vec<api::Hit> = f
            .hits
            .iter()
            .filter_map(|h| {
                let at = s0 as f64 + h.pos;
                (at >= a as f64 && at < (a + frames) as f64 && at < s1 as f64).then(|| {
                    let mut x = *h;
                    x.pos = at - a as f64;
                    x
                })
            })
            .collect();
        if hits.is_empty() {
            continue;
        }
        let refs: Vec<&[f32]> = chans.iter().map(|c| c.as_slice()).collect();
        let slots = job.settings.slots(p.sample_rate as f32);
        let out = api::render(
            &hits,
            &slots,
            &refs,
            p.sample_rate as f32,
            frames as usize,
            job.settings.mix(),
        );
        let n_ch = chans.len().max(1);
        // The home track plays NIRUTRIGGER's main out; another track only
        // its own sound with the REPLACE duck.
        let rendered: Vec<Vec<f32>> = match (tid == job.take.home, n_ch) {
            (true, _) => out.main.to_vec(),
            (false, 1) => vec![out.original[0].clone()],
            (false, _) => out.original.to_vec(),
        };
        let (file, _) = crate::control::write_take(dir, &take.file, "trig", m.rate, &rendered)?;
        if let ClipData::Audio { takes, .. } = &mut c.data {
            takes.push(AudioTake {
                file: file.clone(),
                src: 0,
            });
            c.take = takes.len() - 1;
        }
        ops.push(Op::SetClip { clip: c });
        files.push(file);
        progress((i + 1) as f32 / k);
    }
    if ops.is_empty() {
        return Err("TRIGGER: no clip to replace in".into());
    }
    let n = ops.len();
    Ok((
        Op::Batch { ops },
        format!(
            "Trigger: a new take on {n} {} (the recording stays under TAKES)",
            if n == 1 { "clip" } else { "clips" }
        ),
        files,
    ))
}

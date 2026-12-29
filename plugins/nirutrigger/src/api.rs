//! The shared API of NIRUTRIGGER, for NIRUDAW's TRIGGER dialog, its CLI
//! and tests. Everything here is plain Rust on buffers in memory: no
//! threads, no plugin host, no files except the samples a source names.
//! The real-time plugin runs the same detector and voices in streaming
//! form, so a render here and a bounce of the plugin agree.
//!
//! A typical use, offline and sample exact:
//!
//! ```no_run
//! use nirutrigger::api::*;
//! let sr = 48000.0;
//! let track: Vec<f32> = vec![0.0; 48000];
//! let mut setup = Setup::factory("Doom Kick Sub", sr).unwrap();
//! let hits = setup.find_hits(&[&track], sr, None);
//! let out = setup.render(&hits, &[&track], sr, track.len());
//! // out.main: what the plugin would play; out.samples: the trigger
//! // alone; out.slots[i]: slot i alone; to_midi for NIRUDRUMS:
//! let notes = to_midi(&hits, &setup.notes(), sr);
//! // Hand the setup to a NIRUTRIGGER on the track:
//! let state = setup.to_state();
//! # let _ = (out, notes, state, &mut setup);
//! ```
//!
//! Stability: this module only grows. Types keep their fields (new ones
//! may be added, with `Default` filling them), functions keep their
//! signatures.
pub use crate::classify::{ClassStat, Classifier, CLASSES, OUTLIER, WORDS as CLASS_WORDS};
pub use crate::detect::{
    db_lin, detect, lin_db, own_onset, rise_db, velocity_of, DetectSettings, Detector, Hit,
    KeySettings, Wait, ONSET_FRACTION, PEAK_MS, VELOCITY_RANGE_DB,
};
pub use crate::features::{extract as features_of, Features, DIMS, FEATURE_MS};
pub use crate::midi::{gm_note, to_midi, to_smf, MidiNote};
pub use crate::render::{duck_targets, render, Rendered};
pub use crate::samples::{kit_pieces, kits, kits_dir, library_roots, Layer, Sample, SampleSet};
pub use crate::slot::{bend, mix_gains, vel_gain, Mix, Mode, Out, RoundRobin, Slot, Source, SLOTS};
pub use crate::synth::{SynthKind, SynthVoice};
pub use crate::view::{
    background as draw_view_background, draw as draw_view, marker_at, none_color, slot_color,
    HitView, Marker,
};

use crate::params::{self, *};
use crate::NiruTrigger;
use niruaudio::plugin::{load_state, new_shared, save_state};

/// A whole NIRUTRIGGER setup: what the plugin's parameters, sample texts
/// and learned classes hold, as plain values.
#[derive(Clone, Debug)]
pub struct Setup {
    pub detect: DetectSettings,
    /// Always `SLOTS` long, in slot order.
    pub slots: Vec<Slot>,
    /// SPLIT: each hit goes to the slot of its class (slot `i` plays
    /// class `i`); off, every slot plays every hit.
    pub split: bool,
    pub classifier: Classifier,
    pub mix: Mix,
    /// The plugin's LOOKAHEAD (ms; one of 0, 3, 5, 10, 30). Offline
    /// renders are exact whatever it is.
    pub lookahead_ms: f32,
    /// The preset name the plugin shows ("Init" when empty).
    pub name: String,
}

impl Default for Setup {
    fn default() -> Self {
        Setup::from_values(&params::defaults(), &[], &[], 48000.0)
    }
}

impl Setup {
    /// The plugin's defaults (slot 1 SUB, the rest off).
    pub fn new() -> Setup {
        Setup::default()
    }

    /// A setup from the plugin's values (`params::PARAMS` order), its
    /// sample texts (one per slot) and data words (the classes). Sample
    /// sources load at `sr`; one that cannot load is `Source::Missing`.
    pub fn from_values(values: &[f32], strings: &[String], data: &[u32], sr: f32) -> Setup {
        let mut v = params::defaults();
        for (i, x) in values.iter().enumerate().take(v.len()) {
            v[i] = PARAMS[i].sanitize(*x);
        }
        let split = v[SPLIT] >= 0.5;
        let mut slots = Vec::with_capacity(SLOTS);
        for i in 0..SLOTS {
            let mut s = Slot::default();
            slot_into(&v, i, split, &mut s);
            let src = v[sp(i, S_SOURCE)].max(0.0) as usize;
            s.source = if src == SRC_SAMPLE {
                let t = strings.get(i).map(String::as_str).unwrap_or("");
                if t.trim().is_empty() {
                    Source::Missing {
                        spec: String::new(),
                        why: "no sample chosen".into(),
                    }
                } else {
                    Source::from_text(t, sr)
                }
            } else {
                synth_of(src).map(Source::Synth).unwrap_or(Source::Off)
            };
            s.name = slot_name(&s.source, i);
            slots.push(s);
        }
        let mut classifier = Classifier::from_words(data).unwrap_or_default();
        classifier.min_confidence = v[CONFIDENCE] * 0.01;
        Setup {
            detect: detect_settings(&v),
            slots,
            split,
            classifier,
            mix: mix_of(&v),
            lookahead_ms: lookahead_ms(&v),
            name: String::new(),
        }
    }

    /// The plugin's values, sample texts and data words for this setup.
    pub fn to_values(&self) -> (Vec<f32>, Vec<String>, Vec<u32>) {
        let mut v = params::defaults();
        let d = &self.detect;
        let mut set = |i: usize, x: f32| v[i] = PARAMS[i].sanitize(x);
        set(SENSITIVITY, d.sensitivity * 100.0);
        set(THRESHOLD, d.threshold_db);
        set(RETRIGGER, d.retrigger_ms);
        set(FLAM, d.flam_ms);
        set(
            DET_HP,
            if d.hp_hz > 0.0 {
                d.hp_hz
            } else {
                PARAMS[DET_HP].min
            },
        );
        set(
            DET_LP,
            if d.lp_hz > 0.0 {
                d.lp_hz
            } else {
                PARAMS[DET_LP].max
            },
        );
        set(KEY_ON, d.key.is_some() as u8 as f32);
        set(KEY_MARGIN, d.key.unwrap_or_default().margin_db);
        let look = LOOKAHEAD_MS
            .iter()
            .enumerate()
            .min_by(|a, b| {
                (a.1 - self.lookahead_ms)
                    .abs()
                    .total_cmp(&(b.1 - self.lookahead_ms).abs())
            })
            .map(|(i, _)| i)
            .unwrap_or(2);
        set(LOOKAHEAD, look as f32);
        set(MIX, self.mix.mix * 100.0);
        set(DUCK, self.mix.duck_ms);
        set(SPLIT, self.split as u8 as f32);
        set(CONFIDENCE, self.classifier.min_confidence * 100.0);
        set(ROOM_SIZE, self.mix.room_size * 100.0);
        set(OUTPUT, self.mix.output_db);
        let mut strings = vec![String::new(); SLOTS];
        for (i, s) in self.slots.iter().enumerate().take(SLOTS) {
            slot_values(s, i, &mut v);
            let src = match &s.source {
                Source::Off => SRC_OFF,
                Source::Synth(k) => source_of(*k),
                Source::Samples(_) | Source::Missing { .. } => {
                    strings[i] = s.source.to_text();
                    SRC_SAMPLE
                }
            };
            v[sp(i, S_SOURCE)] = src as f32;
        }
        (v, strings, self.classifier.to_words().to_vec())
    }

    /// A setup from a NIRUTRIGGER state text (`to_state`, or what a host
    /// saved with `niruaudio::plugin::save_state`). None when the text is
    /// not NIRUTRIGGER's.
    pub fn from_state(text: &str, sr: f32) -> Option<Setup> {
        let shared = new_shared::<NiruTrigger>();
        if !load_state::<NiruTrigger>(&shared, text) {
            return None;
        }
        let v = shared.snapshot();
        let strings = shared.strings();
        let data: Vec<u32> = (0..crate::classify::WORDS)
            .map(|i| shared.data_get(i))
            .collect();
        let mut s = Setup::from_values(&v, &strings, &data, sr);
        s.name = shared.preset_name();
        Some(s)
    }

    /// The setup as a NIRUTRIGGER state text, for NIRUDAW's ADD AS PLUGIN
    /// (load it into the plugin's instance with
    /// `niruaudio::plugin::load_state`).
    pub fn to_state(&self) -> String {
        let shared = new_shared::<NiruTrigger>();
        let (v, strings, data) = self.to_values();
        let name = if self.name.is_empty() {
            "Init"
        } else {
            &self.name
        };
        shared.apply(&v, name, false);
        for (i, s) in strings.iter().enumerate() {
            shared.set_string(i, s);
        }
        for (i, w) in data.iter().enumerate() {
            shared.data_set(i, *w);
        }
        save_state::<NiruTrigger>(&shared)
    }

    /// The factory presets' names, in menu order.
    pub fn factory_names() -> Vec<String> {
        crate::FACTORY
            .iter()
            .filter_map(|t| preset_name(t))
            .collect()
    }

    /// A factory preset by name (any case), its samples loaded at `sr`.
    pub fn factory(name: &str, sr: f32) -> Option<Setup> {
        let text = crate::FACTORY
            .iter()
            .find(|t| preset_name(t).is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))?;
        let p = niruaudio::preset::parse_preset(&PARAMS, text, true);
        let strings: Vec<String> = STRING_KEYS
            .iter()
            .map(|k| {
                p.strings
                    .iter()
                    .find(|(kk, _)| kk == k)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default()
            })
            .collect();
        let mut s = Setup::from_values(&p.values, &strings, &[], sr);
        s.name = p.name;
        Some(s)
    }

    /// Find the hits on `audio` (summed to mono) and, under SPLIT, give
    /// each its class. `key`: the sidechain key track, used when
    /// `detect.key` is set.
    pub fn find_hits(&self, audio: &[&[f32]], sr: f32, key: Option<&[&[f32]]>) -> Vec<Hit> {
        let mut hits = detect(audio, sr, &self.detect, key);
        if self.split {
            self.classifier.classify(&mut hits);
        }
        hits
    }

    /// Render the slots for `hits` over `original` (sample exact).
    pub fn render(&self, hits: &[Hit], original: &[&[f32]], sr: f32, len: usize) -> Rendered {
        render(hits, &self.slots, original, sr, len, self.mix)
    }

    /// A MIDI note per slot (General MIDI drum keys from the slot names).
    pub fn notes(&self) -> Vec<u8> {
        self.slots
            .iter()
            .enumerate()
            .map(|(i, s)| gm_note(&s.name, i))
            .collect()
    }

    /// The slots that play something.
    pub fn active_slots(&self) -> Vec<usize> {
        (0..self.slots.len())
            .filter(|&i| self.slots[i].source.is_on())
            .collect()
    }

    /// Learn: add the hit's features as an example of slot `slot`'s class
    /// (and turn SPLIT on).
    pub fn learn(&mut self, hit: &Hit, slot: usize) {
        self.classifier.add(&hit.features, slot as u8);
        self.split = true;
        self.apply_split();
    }

    /// AUTO SPLIT: find `n` classes in `hits`, slots 1 to `n` play them
    /// (SPLIT on). Classify the hits again afterwards (`Classifier::classify`).
    pub fn auto_split(&mut self, hits: &[Hit], n: usize) {
        let conf = self.classifier.min_confidence;
        self.classifier = Classifier::auto(hits, n);
        self.classifier.min_confidence = conf;
        self.split = true;
        self.apply_split();
    }

    /// Set each slot's class from `split` (slot i plays class i, or every
    /// hit).
    pub fn apply_split(&mut self) {
        for (i, s) in self.slots.iter_mut().enumerate() {
            s.class = self.split.then_some(i as u8);
        }
    }
}

/// A slot's default name from its source ("SUB", a sample's name, "SLOT 3").
pub fn slot_name(src: &Source, i: usize) -> String {
    match src {
        Source::Off => format!("SLOT {}", i + 1),
        Source::Missing { spec, .. } if spec.is_empty() => format!("SLOT {}", i + 1),
        s => s.label(),
    }
}

fn preset_name(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let l = l.trim();
        let rest = l.strip_prefix("name")?.trim_start().strip_prefix('=')?;
        Some(rest.trim().trim_matches('"').to_string())
    })
}

/// The parameter table, for hosts that show it.
pub fn params() -> &'static [niruaudio::param::ParamInfo] {
    &PARAMS
}

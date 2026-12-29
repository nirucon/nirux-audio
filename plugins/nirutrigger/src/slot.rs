//! A slot: one sound the hits trigger, with its mode, level, pitch,
//! envelope, tone and routing. Shared by the offline render and the
//! real-time plugin.
use crate::detect::{db_lin, Hit};
use crate::samples::SampleSet;
use crate::synth::SynthKind;
use std::sync::Arc;

/// The most slots.
pub const SLOTS: usize = 8;

/// How a slot meets the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// The original plus the slot (the default).
    #[default]
    Layer,
    /// The original is muted where this slot triggers (a short crossfade
    /// before each hit, `Mix::duck_ms`).
    Replace,
    /// Only hits under `Slot::fill_below_db` trigger (lift ghost notes);
    /// the original stays.
    Fill,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Layer, Mode::Replace, Mode::Fill];
    pub fn name(self) -> &'static str {
        match self {
            Mode::Layer => "LAYER",
            Mode::Replace => "REPLACE",
            Mode::Fill => "FILL",
        }
    }
}

/// Where a slot plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Out {
    /// The main output.
    #[default]
    Main,
    /// Its own stereo output (slot 1 on "Slot 1", ...), not the main one.
    Own,
}

/// How a slot with several samples in a layer picks one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RoundRobin {
    /// Always the first.
    Off,
    /// In turn (the default).
    #[default]
    Cycle,
    /// At random, never the same twice in a row (seeded: renders repeat).
    Random,
}

/// What a slot plays.
#[derive(Clone, Debug, Default)]
pub enum Source {
    /// Nothing: the slot is off.
    #[default]
    Off,
    /// A synthetic layer (no samples).
    Synth(SynthKind),
    /// A loaded sample, folder, SFZ or kit piece.
    Samples(Arc<SampleSet>),
    /// A sample source that could not be loaded: its text and why. Plays
    /// nothing; kept so a setup saves and loads unchanged.
    Missing { spec: String, why: String },
}

impl Source {
    /// Load a source from its text: "synth:sub" (or any `SynthKind`
    /// name), "" for off, else a sample text (`samples` module docs).
    /// A sample that cannot be loaded gives `Missing`, never an error.
    pub fn from_text(text: &str, sr: f32) -> Source {
        let t = text.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("off") {
            return Source::Off;
        }
        if let Some(k) = t.strip_prefix("synth:").and_then(SynthKind::parse) {
            return Source::Synth(k);
        }
        match SampleSet::load(t, sr) {
            Ok(s) => Source::Samples(Arc::new(s)),
            Err(why) => Source::Missing {
                spec: t.to_string(),
                why,
            },
        }
    }

    /// The text that loads this source again (`from_text`).
    pub fn to_text(&self) -> String {
        match self {
            Source::Off => String::new(),
            Source::Synth(k) => format!("synth:{}", k.name().to_ascii_lowercase().replace(' ', "")),
            Source::Samples(s) => s.spec.clone(),
            Source::Missing { spec, .. } => spec.clone(),
        }
    }

    /// A short name for a pad.
    pub fn label(&self) -> String {
        match self {
            Source::Off => "EMPTY".into(),
            Source::Synth(k) => k.name().into(),
            Source::Samples(s) => s.name.clone(),
            Source::Missing { spec, .. } => {
                let n = std::path::Path::new(spec)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| spec.clone());
                format!("MISSING {n}")
            }
        }
    }

    pub fn is_on(&self) -> bool {
        matches!(self, Source::Synth(_) | Source::Samples(_))
    }
}

/// One slot.
#[derive(Clone, Debug)]
pub struct Slot {
    /// The slot's name ("KICK", "SUB"): track names and MIDI note names.
    pub name: String,
    pub source: Source,
    pub mode: Mode,
    /// The class of hits it plays (`Hit::class`), None for every hit.
    pub class: Option<u8>,
    /// Level (dB).
    pub level_db: f32,
    /// Pan, -1 (left) .. 1 (right).
    pub pan: f32,
    /// Pitch in semitones (cents as hundredths: 0.25 is 25 cents).
    pub pitch: f32,
    /// The fade-out: the time to -60 dB after the onset (ms); 0 is off
    /// (the sample's or the layer's own length).
    pub decay_ms: f32,
    /// A tilt around 800 Hz, -1 (dark, -6 dB highs) .. 1 (bright).
    pub tone: f32,
    /// Phase (polarity) invert.
    pub invert: bool,
    /// Nudge each hit within ±2 ms so the low end sums with the original
    /// (correlation below 200 Hz). Offline, and live with the 30 ms
    /// look-ahead (shorter ones play the hit unnudged).
    pub phase_align: bool,
    /// The send to the room (0..1).
    pub room: f32,
    /// The velocity curve, -1 (soft hits come up) .. 1 (only hard hits
    /// are loud); 0 linear.
    pub vel_curve: f32,
    /// The dynamics range (dB): how far the softest hit is under the
    /// hardest. 48 follows the original one to one; 0 plays every hit at
    /// the same level.
    pub dyn_range_db: f32,
    pub round_robin: RoundRobin,
    /// Level every sample to the same peak, so with the default dynamics a
    /// hit's sample peaks where the original hit peaked.
    pub auto_gain: bool,
    /// FILL: only hits whose peak is under this (dBFS) trigger.
    pub fill_below_db: f32,
    /// TOM TONE follows each hit's detected pitch (else its own pitch).
    pub follow_pitch: bool,
    pub out: Out,
}

impl Default for Slot {
    fn default() -> Self {
        Slot {
            name: String::new(),
            source: Source::Off,
            mode: Mode::Layer,
            class: None,
            level_db: 0.0,
            pan: 0.0,
            pitch: 0.0,
            decay_ms: 0.0,
            tone: 0.0,
            invert: false,
            phase_align: false,
            room: 0.0,
            vel_curve: 0.0,
            dyn_range_db: 48.0,
            round_robin: RoundRobin::Cycle,
            auto_gain: true,
            fill_below_db: -24.0,
            follow_pitch: true,
            out: Out::Main,
        }
    }
}

impl Slot {
    /// A slot playing `source` on every hit.
    pub fn new(name: &str, source: Source) -> Slot {
        Slot {
            name: name.to_string(),
            source,
            ..Default::default()
        }
    }

    /// Whether `hit` triggers this slot.
    pub fn triggers(&self, hit: &Hit) -> bool {
        self.source.is_on() && self.accepts(hit)
    }

    /// Whether the slot's class and FILL rules let `hit` through (its
    /// source aside).
    pub fn accepts(&self, hit: &Hit) -> bool {
        if let Some(c) = self.class {
            if hit.class != Some(c) {
                return false;
            }
        }
        !(self.mode == Mode::Fill && hit.peak_db() >= self.fill_below_db)
    }

    /// The hit's gain from its velocity (linear): the curve, then the
    /// dynamics range under 0 dB.
    pub fn velocity_gain(&self, velocity: f32) -> f32 {
        vel_gain(velocity, self.vel_curve, self.dyn_range_db)
    }
}

/// The velocity curve: `v` bent by `curve` (-1..1).
pub fn bend(v: f32, curve: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    let e = 2f32.powf(curve.clamp(-1.0, 1.0) * 1.5);
    v.powf(e)
}

/// A hit's gain (linear) from its velocity, curve and range.
pub fn vel_gain(velocity: f32, curve: f32, range_db: f32) -> f32 {
    let v = bend(velocity, curve);
    db_lin((v - 1.0) * range_db.clamp(0.0, 96.0))
}

/// The global mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    /// The original against the slots, 0..1: 0 the original alone, 0.5
    /// both at full level (the default), 1 the slots alone.
    pub mix: f32,
    /// The crossfade before a replaced hit (ms).
    pub duck_ms: f32,
    /// The room's size, 0..1 (about 0.3 to 2.5 s).
    pub room_size: f32,
    /// The output level (dB).
    pub output_db: f32,
}

impl Default for Mix {
    fn default() -> Self {
        Mix {
            mix: 0.5,
            duck_ms: 2.0,
            room_size: 0.4,
            output_db: 0.0,
        }
    }
}

impl Mix {
    /// The original's and the slots' gains (linear).
    pub fn gains(&self) -> (f32, f32) {
        mix_gains(self.mix)
    }
}

pub fn mix_gains(mix: f32) -> (f32, f32) {
    let m = mix.clamp(0.0, 1.0);
    ((2.0 * (1.0 - m)).min(1.0), (2.0 * m).min(1.0))
}

/// Pan gains: a constant power curve held to 0 dB, so the middle and the
/// near side stay at full level and the far side falls.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let p = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * std::f32::consts::PI;
    let (l, r) = (p.cos(), p.sin());
    (
        (l * std::f32::consts::SQRT_2).min(1.0),
        (r * std::f32::consts::SQRT_2).min(1.0),
    )
}

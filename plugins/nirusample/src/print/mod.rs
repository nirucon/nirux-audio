//! Effects printed ("burned") into the sample: offline, on the worker
//! thread, applied to the selection or the whole sample. Each effect is a
//! pure function from its settings and the input audio to new audio.
//!
//! `tone.rs` holds the tone, dynamics, colour and modulation-free effects
//! (EQ and filters, compressor, limiter, drive, tape, lo-fi, bitcrush,
//! ring modulation, volume envelope, pan and width, stutter); `space.rs`
//! the time-based ones (chorus, flanger, phaser, delay, echo, reverbs,
//! reverse reverb, convolution, pitch shift, time stretch, granular
//! freeze and smear, formant shift, resonator).
use crate::audio::{Audio, Job};

pub mod space;
pub mod tone;

/// One setting of an effect (drawn as a knob, or as a selector when it
/// has `choices`).
#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// "dB", "Hz", "ms", "s", "%", "st" (semitones), "ct" (cents), "x"
    /// (a factor), "bpm" or "" (plain number).
    pub unit: &'static str,
    /// Logarithmic knob travel (frequencies, times).
    pub log: bool,
    /// A selector: the value is the index (0..choices.len()).
    pub choices: &'static [&'static str],
}

impl Knob {
    pub const fn new(
        name: &'static str,
        min: f32,
        max: f32,
        default: f32,
        unit: &'static str,
    ) -> Knob {
        Knob {
            name,
            min,
            max,
            default,
            unit,
            log: false,
            choices: &[],
        }
    }

    pub const fn log(mut self) -> Knob {
        self.log = true;
        self
    }

    pub const fn choice(
        name: &'static str,
        choices: &'static [&'static str],
        default: usize,
    ) -> Knob {
        Knob {
            name,
            min: 0.0,
            max: (choices.len() - 1) as f32,
            default: default as f32,
            unit: "",
            log: false,
            choices,
        }
    }
}

/// The most settings an effect has (the FX page has room for six).
pub const MAX_KNOBS: usize = 6;

/// `render(values, input, job)`: `values` has one entry per knob (plain
/// values, selectors as their index). The output has the input's rate and
/// channel count (or two channels where the effect makes stereo out of
/// mono: width, pan, stereo delays and reverbs). Its length is the
/// input's, except for effects with `tail` (they append their decay, at
/// most `MAX_TAIL_S`, trimmed where it falls below -90 dB) and effects
/// that change the length (time stretch).
pub type RenderFn = fn(&[f32], &Audio, &Job) -> Audio;

pub struct Effect {
    pub name: &'static str,
    /// The group in the effect list ("Filter", "Dynamics", "Colour",
    /// "Lo-Fi", "Modulation", "Space", "Pitch", "Time", "Texture").
    pub group: &'static str,
    /// One short line of help (English).
    pub help: &'static str,
    pub knobs: &'static [Knob],
    /// The effect rings on after the input ends (reverb, delay).
    pub tail: bool,
    pub render: RenderFn,
}

/// The longest tail an effect appends, in seconds.
pub const MAX_TAIL_S: f32 = 12.0;

/// Every effect, in the order of the list.
pub fn effects() -> impl Iterator<Item = &'static Effect> {
    tone::EFFECTS.iter().chain(space::EFFECTS.iter())
}

pub fn count() -> usize {
    tone::EFFECTS.len() + space::EFFECTS.len()
}

pub fn get(i: usize) -> Option<&'static Effect> {
    effects().nth(i)
}

/// The default values of an effect.
pub fn defaults(e: &Effect) -> Vec<f32> {
    e.knobs.iter().map(|k| k.default).collect()
}

/// Cut a tail where it stays below -90 dBFS to the end (keeps at least
/// `min_len` frames, at most `min_len + MAX_TAIL_S` seconds).
pub fn trim_tail(mut a: Audio, min_len: usize) -> Audio {
    let max = min_len + (MAX_TAIL_S * a.rate) as usize;
    let n = a.len().min(max);
    let floor = 3.2e-5f32;
    let mut end = n;
    while end > min_len && a.ch.iter().all(|c| c[end - 1].abs() < floor) {
        end -= 1;
    }
    for c in a.ch.iter_mut() {
        c.truncate(end);
    }
    a
}

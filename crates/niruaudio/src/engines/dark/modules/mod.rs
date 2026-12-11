//! The eleven modules a slot can hold. Each one turns a sub-block (at most
//! `util::SUB` samples) of stereo input into its wet output in place; the
//! slot does the dry/wet mix and the crossfade when the module changes.
pub mod abyss;
pub mod catacomb;
pub mod grain;
pub mod metal;
pub mod reverse;
pub mod rust;
pub mod smear;
pub mod spectral;
pub mod statics;
pub mod tremor;
pub mod voice;

use crate::engines::dark::params::*;

/// The host tempo for synced rates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tempo {
    /// Quarter notes per second.
    pub bps: f64,
    /// The song position in quarter notes at the start of this sub-block,
    /// while the host plays.
    pub pos: Option<f64>,
}

impl Tempo {
    /// A synced LFO: the rate (Hz) for a note value of `beats` quarter
    /// notes, and the phase correction (added to the phase now) that
    /// pulls `phase` toward the song position over about 50 ms.
    pub fn lfo(&self, beats: f64, phase: f32, len: usize, sr: f32) -> (f32, f32) {
        let rate = (self.bps / beats) as f32;
        let Some(pos) = self.pos else {
            return (rate, 0.0);
        };
        let want = (pos / beats).rem_euclid(1.0) as f32;
        let mut err = want - phase;
        err -= err.round();
        (rate, err * (len as f32 / (0.05 * sr)).min(1.0))
    }
}

/// The controls a module sees, all 0..1 (A..D smoothed by the slot).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ctl {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    /// The global Darkness macro.
    pub dark: f32,
    /// Tempo Sync is on: the host tempo.
    pub tempo: Option<Tempo>,
    /// Samples in the sub-block these controls are for.
    pub len: usize,
}

pub trait Module: Send {
    /// New controls for the next sub-block.
    fn set(&mut self, c: &Ctl);
    /// Make the wet signal from `l` and `r` in place (at most `SUB` samples).
    fn process(&mut self, l: &mut [f32], r: &mut [f32]);
    /// Forget the small state (filters, phases) and take the next `set`
    /// without gliding. Big buffers are cleared by `clear`.
    fn reset(&mut self);
    /// Zero the big buffers, `budget` samples at a time (see
    /// `util::clear_some`); true when done.
    fn clear(&mut self, _pos: &mut usize, _budget: usize) -> bool {
        true
    }
    /// How long the module rings on after its input stops, in seconds
    /// (infinite for a frozen cloud).
    fn tail(&self) -> f32 {
        0.0
    }
}

/// Every module for one slot, by index (`params::MODULES`; 0 is Off).
pub fn all(sr: f32, seed: u32) -> Vec<Box<dyn Module>> {
    let mut v: Vec<Box<dyn Module>> = Vec::with_capacity(MODULE_COUNT);
    v.push(Box::new(Thru));
    v.push(Box::new(grain::GrainCloud::new(sr, seed)));
    v.push(Box::new(smear::Smear::new(sr)));
    v.push(Box::new(abyss::Abyss::new(sr, seed)));
    v.push(Box::new(metal::Metal::new(sr)));
    v.push(Box::new(catacomb::Catacomb::new(sr)));
    v.push(Box::new(rust::Rust::new(sr, seed)));
    v.push(Box::new(voice::Voice::new(sr)));
    v.push(Box::new(reverse::Reverse::new(sr, seed)));
    v.push(Box::new(statics::Static::new(sr, seed)));
    v.push(Box::new(tremor::Tremor::new(sr, seed)));
    v.push(Box::new(spectral::Spectral::new(sr, seed)));
    debug_assert_eq!(v.len(), MODULE_COUNT);
    v
}

/// The empty slot: the input is the output.
pub struct Thru;

impl Module for Thru {
    fn set(&mut self, _c: &Ctl) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32]) {}
    fn reset(&mut self) {}
}

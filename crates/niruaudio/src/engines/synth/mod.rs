//! NIRUSYNTH's synthesizer (owner: plugins/nirusynth): wavetables, FM,
//! sub, filters, LFOs, the arpeggiator, the sweep and its effects. Reads
//! `params::PARAMS`.
pub mod arp;
pub mod dsp;
pub mod fx;
pub mod params;
pub mod sweep;
#[allow(clippy::module_inception)]
pub mod synth;
pub mod tables;
pub mod voice;

//! NIRUKEYS' keyboard engine (owner: plugins/nirukeys): modelled and
//! sampled pianos, tine and reed EPs, organ, tape voices and their effects.
//! Reads `params::PARAMS`.
pub mod dsp;
pub mod engine;
pub mod flac;
pub mod fx;
pub mod organ;
pub mod params;
pub mod piano;
pub mod voice;

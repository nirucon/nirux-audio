//! Drums: NIRUBEAT's building blocks and step clock, and PULSE (NIRUDAMB's
//! rhythm channel) built on them.
//!
//! - `inst`: one synthesised drum hit (body, click, noise, modal bank,
//!   squares, events, sample playback); recipes tune it.
//! - `clock`: sample-accurate steps from the song position, with swing,
//!   humanize, probability and ratchets.
//! - `pulse`: PULSE's eight dark voices (ritual, industrial, noir).
//! - `pulse_fx`: PULSE's lo-fi and vintage drum bus.
//! - `kitfile`: the user samples of a NIRUBEAT kit, for importing.
pub mod clock;
pub mod inst;

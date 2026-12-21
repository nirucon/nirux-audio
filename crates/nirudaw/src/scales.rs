//! Scales for the piano roll's highlight and lock. (Owner: the offline
//! work.)

/// A scale: semitone steps from the root that belong to it (0 first).
#[derive(Debug, PartialEq, Eq)]
pub struct Scale {
    pub name: &'static str,
    pub steps: &'static [u8],
}

/// Every scale, the common ones first (major, minor, ... phrygian,
/// locrian, harmonic minor, whole tone, ...).
pub fn all() -> &'static [Scale] {
    unimplemented!("scales::all")
}

pub fn find(_name: &str) -> Option<&'static Scale> {
    unimplemented!("scales::find")
}

/// Whether `key` (0..127) is in the scale on `root` (0..11, 0 = C).
pub fn contains(_s: &Scale, _root: u8, _key: u8) -> bool {
    unimplemented!("scales::contains")
}

/// The nearest key in the scale: `dir` > 0 searches up first, < 0 down
/// first, 0 the nearest (down on a tie).
pub fn snap(_s: &Scale, _root: u8, _key: u8, _dir: i32) -> u8 {
    unimplemented!("scales::snap")
}

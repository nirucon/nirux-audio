//! MIDI editing functions on a take: quantize (with strength), humanize,
//! transpose, legato, split and join notes, velocity and controller lines.
//! Pure functions, used by the Edit view. (Owner: the offline work.)
//!
//! Notes are addressed by their index in `MidiTake::notes`. Every function
//! that changes notes keeps the take sorted (`MidiTake::sort`) and returns
//! the indices the selected notes have afterwards.
use crate::model::MidiTake;
use crate::scales::Scale;

/// Move note starts (and with `ends` also the ends) toward the grid
/// (`grid` in beats) by `strength` 0..1.
pub fn quantize(
    _t: &mut MidiTake,
    _sel: &[usize],
    _grid: f64,
    _strength: f32,
    _ends: bool,
) -> Vec<usize> {
    unimplemented!("midiedit::quantize")
}

/// Random small changes: start up to +-`time` beats, velocity up to
/// +-`vel`; the same `seed` gives the same result.
pub fn humanize(_t: &mut MidiTake, _sel: &[usize], _time: f64, _vel: u8, _seed: u64) -> Vec<usize> {
    unimplemented!("midiedit::humanize")
}

/// Transpose by `semis`; with a scale (root 0..11) the result is moved
/// to the nearest key in the scale (in the direction of the move).
pub fn transpose(
    _t: &mut MidiTake,
    _sel: &[usize],
    _semis: i32,
    _scale: Option<(u8, &Scale)>,
) -> Vec<usize> {
    unimplemented!("midiedit::transpose")
}

/// Each selected note lasts until the next selected note starts (chords
/// stay chords).
pub fn legato(_t: &mut MidiTake, _sel: &[usize]) -> Vec<usize> {
    unimplemented!("midiedit::legato")
}

/// Cut the selected notes that cross `at` (beats from the clip start).
pub fn split_notes(_t: &mut MidiTake, _sel: &[usize], _at: f64) -> Vec<usize> {
    unimplemented!("midiedit::split_notes")
}

/// Join selected notes of the same key that touch or overlap into one.
pub fn join_notes(_t: &mut MidiTake, _sel: &[usize]) -> Vec<usize> {
    unimplemented!("midiedit::join_notes")
}

/// Move selected notes by `beats` and `keys` (clamped to 0..127 and to
/// start >= 0).
pub fn nudge(_t: &mut MidiTake, _sel: &[usize], _beats: f64, _keys: i32) -> Vec<usize> {
    unimplemented!("midiedit::nudge")
}

/// Change the length of selected notes by `beats` (at least `min`).
pub fn resize(_t: &mut MidiTake, _sel: &[usize], _beats: f64, _min: f64) -> Vec<usize> {
    unimplemented!("midiedit::resize")
}

/// Velocities of the selected notes along a straight line from
/// (beat, velocity) `a` to `b` (notes outside the span keep theirs).
pub fn velocity_line(_t: &mut MidiTake, _sel: &[usize], _a: (f64, u8), _b: (f64, u8)) {
    unimplemented!("midiedit::velocity_line")
}

/// A controller line from `a` to `b` (beat, value) in steps of `step`
/// beats, replacing the lane's points in that span. `cc` as in `CcLane`.
pub fn cc_line(_t: &mut MidiTake, _cc: u8, _a: (f64, f32), _b: (f64, f32), _step: f64) {
    unimplemented!("midiedit::cc_line")
}

/// Remove a controller lane's points from `start` to `end` (beats).
pub fn cc_erase(_t: &mut MidiTake, _cc: u8, _start: f64, _end: f64) {
    unimplemented!("midiedit::cc_erase")
}

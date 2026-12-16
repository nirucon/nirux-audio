//! The standalone app's pages: LIVE (readable at a distance) and SETUP
//! (audio, MIDI, recording). PLACEHOLDER until the app is built.
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

pub const BASE: u32 = 1000;
pub const LIVE: u32 = BASE;
pub const SETUP: u32 = BASE + 1;

pub fn draw_background(_id: u32, _c: &mut Canvas, _r: R, _pal: &Palette) {}
pub fn draw(_id: u32, _c: &mut Canvas, _r: R, _shared: &Shared, _pal: &Palette) {}
pub fn look(_id: u32, _shared: &Shared) -> u64 {
    0
}
pub fn mouse(_id: u32, _ev: MouseEvent, _x: f32, _y: f32, _r: R, _shared: &Shared) -> bool {
    false
}
pub fn help(_id: u32, _x: f32, _y: f32, _r: R, _shared: &Shared) -> Option<String> {
    None
}

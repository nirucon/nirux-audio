//! The editor's own drawing: the DECK console and the pages' displays.
//! PLACEHOLDER: a plain panel until the console is drawn.
use niruaudio::gui::canvas::{Canvas, R};
use niruaudio::gui::editor::MouseEvent;
use niruaudio::gui::keys::KeyEvent;
use niruaudio::gui::theme::Palette;
use niruaudio::shared::Shared;

/// Display ids 1..999 are the editor's; 1000.. the app's (`ui_app`).
pub const DECK: u32 = 1;

pub fn draw_background(id: u32, c: &mut Canvas, r: R, pal: &Palette) {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::draw_background(id, c, r, pal);
    }
}

pub fn draw(id: u32, c: &mut Canvas, r: R, shared: &Shared, pal: &Palette) {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::draw(id, c, r, shared, pal);
    }
}

pub fn look(id: u32, shared: &Shared) -> u64 {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::look(id, shared);
    }
    0
}

pub fn mouse(id: u32, ev: MouseEvent, x: f32, y: f32, r: R, shared: &Shared) -> bool {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::mouse(id, ev, x, y, r, shared);
    }
    false
}

pub fn key(_ev: &KeyEvent, _shared: &Shared) -> bool {
    false
}

pub fn help(id: u32, x: f32, y: f32, r: R, shared: &Shared) -> Option<String> {
    if id >= crate::ui_app::BASE {
        return crate::ui_app::help(id, x, y, r, shared);
    }
    None
}

pub fn frame_rate(_shared: &Shared) -> u32 {
    0
}

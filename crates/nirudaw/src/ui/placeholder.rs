//! A stand-in for a view that is not built into this binary yet.
use super::view::*;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::keys::KeyEvent;

pub struct Placeholder {
    id: ViewId,
}

impl Placeholder {
    pub fn new(id: ViewId) -> Placeholder {
        Placeholder { id }
    }
}

impl View for Placeholder {
    fn draw(&mut self, c: &mut Canvas, r: R, ctx: &Ctx) {
        let pal = ctx.pal;
        c.rect(r, pal.chassis_lo, 1.0);
        super::widgets::group(c, r.shrink(12.0), pal, self.id.name());
        let what = match self.id {
            ViewId::Edit => match ctx.ui.edit_clip {
                Some(id) => format!(
                    "Clip {id}: the piano roll and the audio editor come with the Edit view."
                ),
                None => "Select a clip and press E to edit it.".to_string(),
            },
            _ => "The Live view comes with the editor package.".to_string(),
        };
        c.text(
            Face::Sans,
            12.0,
            r.cx(),
            r.cy() - 8.0,
            Align::Center,
            pal.label,
            1.0,
            &what,
        );
    }

    fn mouse(&mut self, _m: &Mouse, _r: R, _ctx: &Ctx, _out: &mut Vec<Action>) -> bool {
        false
    }

    fn key(&mut self, _k: &KeyEvent, _ctx: &Ctx, _out: &mut Vec<Action>) -> bool {
        false
    }
}

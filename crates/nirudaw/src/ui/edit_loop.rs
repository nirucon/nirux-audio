//! 1.17 loop ghosts: what plays around the notes the Edit view edits.
//!
//! A looped MIDI clip (its loop handle pulled past the source) plays its
//! source again and again; the editor draws those repeats as dimmed,
//! read-only copies with "LOOP 2 OF 4" over each, lit while the playhead
//! is in it. The same track's other clips beside the shown one are drawn
//! the same way with their names, so a page turned by FOLLOW past the
//! clip's end is not empty. Repeats are not edited in place: a click on
//! one goes to the same place in the source (the edit then shows in every
//! repeat), and a click on another clip opens that clip.
use super::EditView;
use crate::model::{clip_end, Clip};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;

use super::super::view::{Action, Ctx, Mouse, MouseEv};

/// One pass of a looped clip: pass `k` of `of` (1 is the source), from
/// and to in absolute beats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub k: usize,
    pub of: usize,
    pub from: f64,
    pub to: f64,
}

/// The passes of a looped MIDI clip (empty when it does not loop).
pub fn passes(c: &Clip) -> Vec<Pass> {
    let (Some(src), crate::model::ClipData::Midi { len, .. }) = (c.loop_len(), &c.data) else {
        return Vec::new();
    };
    let of = ((len / src) - 1e-9).ceil().max(1.0) as usize;
    (0..of)
        .map(|i| Pass {
            k: i + 1,
            of,
            from: c.start + i as f64 * src,
            to: (c.start + (i + 1) as f64 * src).min(c.start + len),
        })
        .collect()
}

/// The pass `beat` is in (None outside the clip or when it does not loop).
pub fn pass_at(c: &Clip, beat: f64) -> Option<Pass> {
    passes(c)
        .into_iter()
        .find(|p| beat >= p.from - 1e-9 && beat < p.to - 1e-9)
}

/// "LOOP 2 OF 4".
pub fn pass_label(p: &Pass) -> String {
    format!("LOOP {} OF {}", p.k, p.of)
}

/// The same track's other MIDI clips that `[b0, b1)` shows.
pub(crate) fn neighbours<'a>(ed: &EditView, ctx: &Ctx<'a>, b0: f64, b1: f64) -> Vec<&'a Clip> {
    let (Some(t), Some(shown)) = (ed.track(ctx), ed.clip(ctx)) else {
        return Vec::new();
    };
    t.clips
        .iter()
        .filter(|c| c.id != shown.id && c.is_midi())
        .filter(|c| c.start < b1 && clip_end(c, ctx.tm) > b0)
        .map(|c| c.as_ref())
        .collect()
}

impl EditView {
    /// The labels over the repeats and the neighbours (both modes).
    pub(crate) fn draw_loop_labels(&self, c: &mut Canvas, ctx: &Ctx, shown: &Clip) {
        let roll = self.geo.roll;
        let pal: &Palette = ctx.pal;
        let beat = ctx.status.beat;
        let keep = c.clip;
        c.clip = Some(roll);
        let playing = ctx.status.playing;
        for p in passes(shown).iter().filter(|p| p.k > 1) {
            let x = self.x_of(p.from).floor();
            let xe = self.x_of(p.to);
            if xe < roll.x || x > roll.right() {
                continue;
            }
            let here = playing && beat >= p.from && beat < p.to;
            fast(c, R::new(x, roll.y, 1.0, roll.h), pal.accent, 0.7);
            if xe - x > 60.0 {
                let lx = x.max(roll.x) + 6.0;
                let t = pass_label(p);
                let w = c.text_width(Face::Sans, 9.0, &t, 0.0) + 10.0;
                c.rrect(
                    R::new(lx - 5.0, roll.y + 3.0, w, 14.0),
                    3.0,
                    if here { pal.accent } else { pal.inset },
                    if here { 0.95 } else { 0.8 },
                );
                c.text(
                    Face::Sans,
                    9.0,
                    lx,
                    roll.y + 4.5,
                    Align::Left,
                    if here { pal.panel } else { pal.accent },
                    1.0,
                    &t,
                );
            }
        }
        let (b0, b1) = (self.beat_at(roll.x), self.beat_at(roll.right()));
        for n in neighbours(self, ctx, b0, b1) {
            let x = self.x_of(n.start).floor();
            let xe = self.x_of(clip_end(n, ctx.tm));
            fast(c, R::new(x, roll.y, 1.0, roll.h), pal.label, 0.6);
            if xe - x.max(roll.x) > 80.0 {
                let name = if n.name.is_empty() {
                    "MIDI CLIP"
                } else {
                    &n.name
                };
                let t = format!("{name}: CLICK TO EDIT");
                c.text(
                    Face::Sans,
                    9.0,
                    x.max(roll.x) + 6.0,
                    roll.y + 4.5,
                    Align::Left,
                    pal.label,
                    0.9,
                    &t,
                );
            }
        }
        c.clip = keep;
    }

    /// A press in the roll on a repeat goes to the source, on another
    /// clip of the track opens it (Some: taken).
    pub(crate) fn loop_mouse(
        &mut self,
        m: &Mouse,
        ctx: &Ctx,
        out: &mut Vec<Action>,
    ) -> Option<bool> {
        let MouseEv::Down { button: 1, .. } = m.ev else {
            return None;
        };
        if !self.geo.roll.contains(m.x, m.y) || m.mods.ctrl || m.mods.alt || m.mods.shift {
            return None;
        }
        let beat = self.beat_at(m.x);
        let shown = self.clip(ctx)?.clone();
        if let Some(p) = pass_at(&shown, beat).filter(|p| p.k > 1) {
            let back = p.from - shown.start;
            self.scroll_b -= back;
            self.hand_scrolled(ctx);
            out.push(Action::Say(format!(
                "{}: the repeats play the source; edit it here",
                pass_label(&p)
            )));
            out.push(Action::Redraw);
            return Some(true);
        }
        if beat >= shown.start && beat < clip_end(&shown, ctx.tm) {
            return None;
        }
        let (b0, b1) = (beat, beat + 1e-6);
        let hit = neighbours(self, ctx, b0, b1).first().map(|c| c.id)?;
        out.push(Action::EditClip(Some(hit)));
        out.push(Action::Redraw);
        Some(true)
    }
}

fn fast(c: &mut Canvas, r: R, col: niruaudio::gui::theme::Rgb, a: f32) {
    if let Some(r) = super::super::edit_draw::cut(r, c.clip.unwrap_or(r)) {
        super::super::edit_draw::fast_rect(c, r, col, a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipData, MidiTake, Note};

    fn looped(start: f64, src: f64, len: f64) -> Clip {
        Clip {
            color: None,
            comp: Vec::new(),
            x: Default::default(),
            id: 5,
            start,
            name: "KICK T1".into(),
            mute: false,
            take: 0,
            data: ClipData::Midi {
                looped: Some(src),
                len,
                takes: vec![MidiTake {
                    notes: vec![Note(0.0, 0.25, 36, 100, 0)],
                    cc: Vec::new(),
                }],
            },
        }
    }

    /// The owner's case: 4 bars at bar 5 (beat 16) looped to 16 bars.
    #[test]
    fn a_looped_clip_has_numbered_passes() {
        let c = looped(16.0, 16.0, 64.0);
        let p = passes(&c);
        assert_eq!(p.len(), 4);
        assert_eq!((p[1].from, p[1].to), (32.0, 48.0));
        assert_eq!(pass_label(&p[1]), "LOOP 2 OF 4");
        // Bar 9 (beat 32) is the second pass.
        assert_eq!(pass_at(&c, 33.0).map(|p| p.k), Some(2));
        assert_eq!(pass_at(&c, 15.0), None);
        assert_eq!(pass_at(&c, 80.0), None);
        // A part pass at the end counts.
        let c = looped(0.0, 4.0, 10.0);
        let p = passes(&c);
        assert_eq!(p.len(), 3);
        assert_eq!(p[2].to, 10.0);
        // No loop: no passes.
        let mut c = looped(0.0, 4.0, 4.0);
        assert!(passes(&c).is_empty());
        c.data = ClipData::Midi {
            looped: None,
            len: 8.0,
            takes: Vec::new(),
        };
        assert!(passes(&c).is_empty());
    }
}

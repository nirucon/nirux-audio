//! 1.17 session: the SESSION line in the status corner, left of the
//! chips: what is left of the session (ARM, RECORD, COMP 2, TUNE, EDIT,
//! MIX, MASTER), small and quiet, never blinking. A click on a step goes
//! to its view and says what it means; a right click marks it done for
//! the project. Settings > TIME: SESSION LINE hides it.
use crate::session::Step;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;

/// The hits' prefix (the step's key follows).
pub const PREFIX: &str = "SESSION:";

const SIZE: f32 = 8.0;

/// A step's words on the line.
pub fn word(s: Step, n: usize) -> String {
    if n > 0 && matches!(s, Step::Comp | Step::Tune) {
        format!("{} {n}", s.word())
    } else {
        s.word().to_string()
    }
}

/// The line ending at `right` in the status corner `r`; as many steps
/// as fit, the next ones first. The hits: (place, PREFIX + key).
pub fn draw(
    c: &mut Canvas,
    r: R,
    right: f32,
    steps: &[(Step, usize)],
    pal: &Palette,
) -> Vec<(R, String)> {
    let mut hits = Vec::new();
    if steps.is_empty() {
        return hits;
    }
    let label = "LEFT";
    let lw = c.text_width(Face::Sans, SIZE, label, 0.6) + 8.0;
    let sep = c.text_width(Face::Sans, SIZE, "·", 0.0) + 8.0;
    let words: Vec<String> = steps.iter().map(|(s, n)| word(*s, *n)).collect();
    let widths: Vec<f32> = words
        .iter()
        .map(|w| c.text_width(Face::Sans, SIZE, w, 0.3))
        .collect();
    let room = right - 10.0 - (r.x + 8.0) - lw;
    // As many as fit, in order.
    let mut n = 0;
    let mut used = 0.0;
    for (k, w) in widths.iter().enumerate() {
        let add = w + if k > 0 { sep } else { 0.0 };
        if used + add > room {
            break;
        }
        used += add;
        n += 1;
    }
    if n == 0 {
        return hits;
    }
    let ty = r.y + (r.h - SIZE * 1.2) * 0.5;
    let mut x = right - 10.0 - used - lw;
    c.text_spaced(
        Face::Sans,
        SIZE,
        x,
        ty,
        Align::Left,
        pal.label,
        0.6,
        label,
        0.6,
    );
    x += lw;
    for k in 0..n {
        if k > 0 {
            c.text(
                Face::Sans,
                SIZE,
                x + sep * 0.5,
                ty,
                Align::Center,
                pal.label,
                0.5,
                "·",
            );
            x += sep;
        }
        let (s, _) = steps[k];
        // The next step a little brighter than the rest.
        let col = if k == 0 { pal.text } else { pal.label };
        c.text_spaced(
            Face::Sans,
            SIZE,
            x,
            ty,
            Align::Left,
            col,
            0.9,
            &words[k],
            0.3,
        );
        let hr = R::new(x - 3.0, r.y + 3.0, widths[k] + 6.0, r.h - 6.0);
        hits.push((hr, format!("{PREFIX}{}", s.key())));
        x += widths[k];
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counted_steps_carry_their_count() {
        assert_eq!(word(Step::Comp, 2), "COMP 2");
        assert_eq!(word(Step::Tune, 1), "TUNE 1");
        assert_eq!(word(Step::Mix, 0), "MIX");
        assert_eq!(word(Step::Master, 3), "MASTER");
    }
}

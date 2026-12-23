//! A comp boundary's crossfade box (1.4.1 in Record's comp lanes, 1.5.0
//! also in Edit's comp strip): the two fades as curves in a box as long
//! as the crossfade, the boundary line, a grab tab at the bottom and the
//! length in ms once there is room.
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};

/// One crossfade box at boundary `x` with half width `hw` (px) over
/// `area`; `hot` while it is dragged.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    c: &mut Canvas,
    pal: &Palette,
    x: f32,
    hw: f32,
    area: R,
    ms: f32,
    curve: u8,
    hot: bool,
    ink: Rgb,
) {
    let r = R::new(x - hw, area.y, 2.0 * hw, area.h);
    c.rect(r, pal.accent, if hot { 0.30 } else { 0.14 });
    if hw >= 4.0 {
        let n = 12;
        let pts = |rising: bool| -> Vec<(f32, f32)> {
            (0..=n)
                .map(|k| {
                    let t = k as f32 / n as f32;
                    let g = if rising {
                        crate::model::fade_gain(curve, t)
                    } else {
                        crate::model::fade_gain(curve, 1.0 - t)
                    };
                    (r.x + t * r.w, r.bottom() - 1.0 - g * (r.h - 2.0))
                })
                .collect()
        };
        c.polyline(&pts(false), ink, 0.8, 1.0);
        c.polyline(&pts(true), pal.accent, 0.95, 1.2);
    }
    c.rect(R::new(x - 0.5, area.y, 1.0, area.h), pal.accent, 0.9);
    c.rect(
        R::new(x - 3.0, area.bottom() - 6.0, 6.0, 6.0),
        pal.accent,
        1.0,
    );
    if hot || hw > 16.0 {
        c.text(
            Face::Mono,
            7.5,
            x + hw.max(4.0) + 2.0,
            area.bottom() - 10.0,
            Align::Left,
            ink,
            0.9,
            &format!("{ms:.0} MS"),
        );
    }
}

/// Which part of a box is under `x`, the last drawn first: (index in
/// `marks`, mode 0 move the boundary or 1 its length, the edge -1/1).
/// `marks` are (comp index, x, half width, ms, curve).
pub fn hit(marks: &[(usize, f32, f32, f32, u8)], x: f32) -> Option<(usize, u8, f32)> {
    for &(i, xc, hw, _, _) in marks.iter().rev() {
        if hw >= 5.0 {
            if (x - (xc - hw)).abs() < 3.0 {
                return Some((i, 1, -1.0));
            }
            if (x - (xc + hw)).abs() < 3.0 {
                return Some((i, 1, 1.0));
            }
        }
        if (x - xc).abs() < hw.max(4.0) {
            return Some((i, 0, 1.0));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_move_the_length_and_the_middle_the_boundary() {
        let m = [(1, 100.0, 10.0, 20.0, 1), (2, 300.0, 2.0, 5.0, 1)];
        assert_eq!(hit(&m, 90.5), Some((1, 1, -1.0)));
        assert_eq!(hit(&m, 109.0), Some((1, 1, 1.0)));
        assert_eq!(hit(&m, 101.0), Some((1, 0, 1.0)));
        // A narrow box: the whole of it (and 4 px) moves the boundary.
        assert_eq!(hit(&m, 303.0), Some((2, 0, 1.0)));
        assert_eq!(hit(&m, 200.0), None);
    }
}

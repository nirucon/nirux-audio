//! Seven-segment LCD figures drawn as smooth paths: the transport LCD and
//! the master's loudness read-outs. Every digit has its own shape (a 0 is
//! never read as an 8), unlit segments glow faintly like real glass, and
//! the figures stay sharp at every size and scale.
use niruaudio::gui::canvas::Canvas;
use niruaudio::gui::theme::Rgb;

// Segment bits: a top, b top right, c bottom right, d bottom, e bottom
// left, f top left, g middle.
const A: u8 = 1;
const B: u8 = 2;
const C: u8 = 4;
const D: u8 = 8;
const E: u8 = 16;
const F: u8 = 32;
const G: u8 = 64;

/// The lit segments of a character; None for the narrow marks (. : /
/// and space), which are drawn apart.
fn segments(ch: char) -> Option<u8> {
    Some(match ch {
        '0' | 'O' | 'D' => A | B | C | D | E | F,
        '1' | 'I' => B | C,
        '2' | 'Z' => A | B | D | E | G,
        '3' => A | B | C | D | G,
        '4' => B | C | F | G,
        '5' | 'S' | 's' => A | C | D | F | G,
        '6' => A | C | D | E | F | G,
        '7' => A | B | C,
        '8' | 'B' => A | B | C | D | E | F | G,
        '9' => A | B | C | D | F | G,
        '-' => G,
        '_' => D,
        'A' | 'a' => A | B | C | E | F | G,
        'b' => C | D | E | F | G,
        'C' => A | D | E | F,
        'c' => D | E | G,
        'd' => B | C | D | E | G,
        'E' | 'e' => A | D | E | F | G,
        'F' | 'f' => A | E | F | G,
        'G' | 'g' => A | C | D | E | F,
        'H' | 'h' => B | C | E | F | G,
        'J' | 'j' => B | C | D | E,
        'L' | 'l' => D | E | F,
        'N' | 'n' => C | E | G,
        'o' => C | D | E | G,
        'P' | 'p' => A | B | E | F | G,
        'R' | 'r' => E | G,
        'T' | 't' => D | E | F | G,
        'U' => B | C | D | E | F,
        'u' | 'V' | 'v' => C | D | E,
        'Y' | 'y' => B | C | D | F | G,
        _ => return None,
    })
}

/// Whether `text` is figures (digits and . : / - and spaces): words read
/// better in letters than in segments.
pub fn can_draw(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit())
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ".:/- ".contains(c))
}

/// The slant of the figures (x per unit of height).
const SLANT: f32 = 0.07;

/// How wide a character is at height `h`.
fn advance(ch: char, h: f32) -> f32 {
    match ch {
        '.' | ':' => h * 0.26,
        '/' => h * 0.42,
        ' ' => h * 0.5,
        _ => h * 0.52 + h * 0.17,
    }
}

/// The width of `text` at height `h` (logical pixels).
pub fn width(text: &str, h: f32) -> f32 {
    text.chars().map(|c| advance(c, h)).sum::<f32>() - h * 0.12
}

/// Draw `text` with its top left at (x, y), `h` tall, in `on`; unlit
/// segments in `ghost` when set. Returns the width.
pub fn text(
    c: &mut Canvas,
    x: f32,
    y: f32,
    h: f32,
    on: Rgb,
    ghost: Option<(Rgb, f32)>,
    text: &str,
) -> f32 {
    let mut pen = x;
    let w = h * 0.52;
    let t = (h * 0.15).max(1.6);
    let gap = (t * 0.12).max(0.3);
    let sk = |px: f32, py: f32| (px + (y + h - py) * SLANT, py);
    // 1.5.2 perf-ui: the segments are gathered per colour and filled as
    // three paths, not one fill per segment (the LCD runs at the frame
    // rate while playing: about 50 fills a frame were most of its cost).
    let mut lit_p: Vec<[(f32, f32); 6]> = Vec::new();
    let mut ghost_p: Vec<[(f32, f32); 6]> = Vec::new();
    let mut other_p: Vec<[(f32, f32); 6]> = Vec::new();
    let skew = |pts: [(f32, f32); 6]| pts.map(|(px, py)| sk(px, py));
    for ch in text.chars() {
        match ch {
            '.' => {
                let s = t * 1.05;
                let (cx, cy) = sk(pen + h * 0.06 + s * 0.5, y + h - s * 0.5);
                c.rrect(
                    niruaudio::gui::canvas::R::new(cx - s * 0.5, cy - s * 0.5, s, s),
                    s * 0.2,
                    on,
                    1.0,
                );
            }
            ':' => {
                let s = t * 1.05;
                for fy in [0.3f32, 0.72] {
                    let (cx, cy) = sk(pen + h * 0.06 + s * 0.5, y + h * fy);
                    c.rrect(
                        niruaudio::gui::canvas::R::new(cx - s * 0.5, cy - s * 0.5, s, s),
                        s * 0.2,
                        on,
                        1.0,
                    );
                }
            }
            '/' => {
                let x0 = pen + h * 0.02;
                let x1 = pen + h * 0.34;
                let pts = [sk(x0, y + h), sk(x0 + t, y + h), sk(x1, y), sk(x1 - t, y)];
                c.polygon(&pts, on, 1.0);
            }
            _ => {
                if let Some(bits) = segments(ch) {
                    for (k, bit) in [A, B, C, D, E, F, G].iter().enumerate() {
                        let lit = bits & bit != 0;
                        if lit {
                            lit_p.push(skew(segment(k, pen, y, w, h, t, gap)));
                        } else if ghost.is_some() {
                            ghost_p.push(skew(segment(k, pen, y, w, h, t, gap)));
                        }
                    }
                } else if ch != ' ' {
                    // Anything else: the middle bar, so nothing is blank.
                    other_p.push(skew(segment(6, pen, y, w, h, t, gap)));
                }
            }
        }
        pen += advance(ch, h);
    }
    if let Some((g, ga)) = ghost {
        c.polygons(&ghost_p, g, ga);
    }
    c.polygons(&lit_p, on, 1.0);
    c.polygons(&other_p, on, 0.6);
    pen - x - h * 0.12
}

/// The six corners of segment `k` (0 = a ... 6 = g) of a figure `w` wide
/// and `h` tall at (x, y), `t` thick, with `gap` between segments.
fn segment(k: usize, x: f32, y: f32, w: f32, h: f32, t: f32, gap: f32) -> [(f32, f32); 6] {
    let ht = t * 0.5;
    let horiz = |yc: f32| {
        let (x0, x1) = (x + ht + gap, x + w - ht - gap);
        [
            (x0, yc),
            (x0 + ht, yc - ht),
            (x1 - ht, yc - ht),
            (x1, yc),
            (x1 - ht, yc + ht),
            (x0 + ht, yc + ht),
        ]
    };
    let vert = |xc: f32, y0: f32, y1: f32| {
        let (y0, y1) = (y0 + gap, y1 - gap);
        [
            (xc, y0),
            (xc + ht, y0 + ht),
            (xc + ht, y1 - ht),
            (xc, y1),
            (xc - ht, y1 - ht),
            (xc - ht, y0 + ht),
        ]
    };
    let (top, mid, bot) = (y + ht, y + h * 0.5, y + h - ht);
    let (left, right) = (x + ht, x + w - ht);
    match k {
        0 => horiz(top),
        1 => vert(right, top, mid),
        2 => vert(right, mid, bot),
        3 => horiz(bot),
        4 => vert(left, mid, bot),
        5 => vert(left, top, mid),
        _ => horiz(mid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_digit_has_its_own_shape() {
        let mut seen = std::collections::HashSet::new();
        for d in '0'..='9' {
            assert!(seen.insert(segments(d).unwrap()), "{d}");
        }
        // The two the old dot font mixed up.
        assert_ne!(segments('0'), segments('8'));
        assert_eq!(segments('0').unwrap() & G, 0);
    }

    #[test]
    fn the_lcd_texts_all_have_shapes() {
        for t in [
            "OFF", "ON", "FREE", "REC", "-12.5", "1.4.356", "0:05", "4/4",
        ] {
            for ch in t.chars() {
                assert!(segments(ch).is_some() || ".:/ ".contains(ch), "{ch} in {t}");
            }
        }
        assert!(width("70", 12.0) > width("1", 12.0));
        assert!(can_draw("-12.5") && can_draw("4/4") && !can_draw("OFF") && !can_draw("-"));
    }
}

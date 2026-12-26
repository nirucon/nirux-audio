//! The LYRICS & CHORDS lane of the Record view (under the parts) and the
//! teleprompter of the Live view.
//!
//! The lane has two rows: chords on top (in the accent colour), the lyric
//! lines under them. Every item sits at a beat. Double-click writes a new
//! one (the chord row makes a chord), double-click an item edits it, drag
//! moves it on the grid, right-click for the menu. In a new line " / "
//! spreads the text one line per bar. The teleprompter groups the items
//! into lines (a lyric line and the chords up to the next line) and
//! scrolls them with the playhead.
use super::widgets as w;
use crate::model::{LyricItem, LyricKind, Project};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};
use std::cell::RefCell;

// 1.5.2 lyrics
/// A synced line's word times after its text changed: the same when the
/// count of words stayed, else spread over the span the old ones took
/// (one word: not synced any more).
pub fn words_after_edit(old: &[f64], old_text: &str, new_text: &str) -> Vec<f64> {
    let (n0, n1) = (
        old_text.split_whitespace().count(),
        new_text.split_whitespace().count(),
    );
    if old.is_empty() || n1 < 2 {
        return Vec::new();
    }
    if n0 == n1 && old.len() == n1 {
        return old.to_vec();
    }
    let span =
        old.last().copied().unwrap_or(0.0) * old.len() as f64 / (old.len() - 1).max(1) as f64;
    (0..n1).map(|k| span * k as f64 / n1 as f64).collect()
}

/// The lane's height with something in it, and empty (one row with a
/// hint).
pub const FULL_H: f32 = 34.0;
pub const EMPTY_H: f32 = 18.0;
/// The hint of the empty lane (1.6.5 tracks: its tooltip while thin).
pub const HINT: &str =
    "LYRICS & CHORDS: double-click to write lyrics or chords (Shift: a chord, \" / \" a new bar)";
/// The chord row's height (the top of the full lane).
const CHORD_H: f32 = 14.0;

/// How tall the lane is for this project.
pub fn height(p: &Project) -> f32 {
    if p.lyrics.is_empty() {
        EMPTY_H
    } else {
        FULL_H
    }
}

/// What a point of the lane is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Item(u32),
    // 1.5.2 lyrics
    /// A synced line's word (not its first: that one is the line).
    Word(u32, usize),
    /// Empty lane: the row (a chord or a lyric line goes there).
    Empty(LyricKind),
}

/// The lane: drawing and hit-testing. It keeps the boxes it drew last.
#[derive(Default)]
pub struct Lane {
    boxes: RefCell<Vec<(u32, R)>>,
    // 1.5.2 lyrics
    /// The words of synced lines drawn last (line, word, box).
    word_boxes: RefCell<Vec<(u32, usize, R)>>,
    /// A word being dragged: line, word and its beat now.
    pub word_moving: std::cell::Cell<Option<(u32, usize, f64)>>,
}

/// An item being dragged (its id and beat now).
pub type Moving = Option<(u32, f64)>;

impl Lane {
    /// The row at height `y` of lane `r`.
    pub fn row_at(r: R, p: &Project, y: f32) -> LyricKind {
        if !p.lyrics.is_empty() && y < r.y + CHORD_H {
            LyricKind::Chord
        } else {
            LyricKind::Lyric
        }
    }

    pub fn hit(&self, r: R, p: &Project, x: f32, y: f32) -> Option<Hit> {
        if !r.contains(x, y) {
            return None;
        }
        // 1.5.2 lyrics: a synced word first.
        if let Some((id, k, _)) = self
            .word_boxes
            .borrow()
            .iter()
            .find(|(_, _, b)| b.contains(x, y))
        {
            return Some(Hit::Word(*id, *k));
        }
        let boxes = self.boxes.borrow();
        if let Some((id, _)) = boxes.iter().rev().find(|(_, b)| b.contains(x, y)) {
            return Some(Hit::Item(*id));
        }
        Some(Hit::Empty(Self::row_at(r, p, y)))
    }

    /// Where an item's text field goes (editing it in place).
    pub fn field_rect(r: R, p: &Project, kind: LyricKind, x: f32) -> R {
        let (y, h) = row_rect(r, p, kind);
        R::new(x, y, 220.0, h)
    }

    /// The lane in `r`; `x_of` turns a beat into x, `beat` is the
    /// playhead (the item it is in lights up).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        c: &mut Canvas,
        r: R,
        pal: &Palette,
        p: &Project,
        x_of: &dyn Fn(f64) -> f32,
        beat: f64,
        moving: Moving,
        editing: Option<u32>,
    ) {
        c.rect(r, pal.inset, 1.0);
        c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.4);
        let mut boxes = self.boxes.borrow_mut();
        boxes.clear();
        // 1.5.2 lyrics
        let mut word_boxes = self.word_boxes.borrow_mut();
        word_boxes.clear();
        let word_moving = self.word_moving.get();
        if p.lyrics.is_empty() {
            // 1.6.5 tracks: a thin row says it in its tooltip.
            if r.h < EMPTY_H {
                return;
            }
            c.text(
                Face::Sans,
                8.5,
                r.x + 8.0,
                r.y + 4.0,
                Align::Left,
                pal.label,
                0.7,
                "Double-click to write lyrics or chords (Shift: a chord, \" / \" a new bar)",
            );
            return;
        }
        // A faint line between the rows.
        c.rect(R::new(r.x, r.y + CHORD_H, r.w, 1.0), Rgb::BLACK, 0.18);
        let at = |l: &LyricItem| match moving {
            Some((id, b)) if id == l.id => b,
            _ => l.beat,
        };
        for kind in [LyricKind::Chord, LyricKind::Lyric] {
            let (ry, rh) = row_rect(r, p, kind);
            let items: Vec<&LyricItem> = p.lyrics.iter().filter(|l| l.kind == kind).collect();
            // The one the playhead is in.
            let lit = items
                .iter()
                .rposition(|l| at(l) <= beat + 1e-9)
                .map(|i| items[i].id);
            for (i, l) in items.iter().enumerate() {
                let x = x_of(at(l)).round();
                let next_x = items
                    .get(i + 1)
                    .map(|n| x_of(at(n)).round())
                    .unwrap_or(f32::MAX);
                if x > r.right() || next_x < r.x {
                    continue;
                }
                let room = (next_x - x - 6.0).min(r.right() - x - 4.0);
                if room < 6.0 {
                    // No room: only the tick.
                    c.rect(R::new(x, ry + 2.0, 1.0, rh - 4.0), pal.label, 0.6);
                    continue;
                }
                let on = lit == Some(l.id);
                let moving_this = moving.is_some_and(|(id, _)| id == l.id);
                let (size, face, col) = match kind {
                    LyricKind::Chord => (9.0, Face::Sans, pal.accent),
                    LyricKind::Lyric => (10.0, Face::Sans, pal.text),
                };
                let text = w::fit(c, face, size, room, &l.text);
                let tw = c.text_width(face, size, &text, 0.0);
                let bx = R::new(x, ry + 1.0, (tw + 6.0).min(room + 4.0), rh - 2.0);
                if on || moving_this {
                    c.rrect(bx, 2.0, col, if moving_this { 0.28 } else { 0.14 });
                }
                c.rect(R::new(x, ry + 2.0, 1.0, rh - 4.0), col, 0.8);
                // 1.5.2 lyrics: a synced line shows each word at its time
                // (when they all fit; else the line as one text).
                if kind == LyricKind::Lyric && editing != Some(l.id) && !l.words.is_empty() {
                    let ws: Vec<&str> = l.text.split_whitespace().collect();
                    let xs: Vec<f32> = (0..ws.len())
                        .map(|k| {
                            let b = match word_moving {
                                Some((id, wk, b)) if id == l.id && wk == k => b,
                                _ => at(l) + l.words.get(k).copied().unwrap_or(0.0),
                            };
                            if k == 0 {
                                x
                            } else {
                                x_of(b).round()
                            }
                        })
                        .collect();
                    let widths: Vec<f32> = ws
                        .iter()
                        .map(|t| c.text_width(face, size, t, 0.0))
                        .collect();
                    let fits = ws.len() == l.words.len()
                        && (0..ws.len()).all(|k| {
                            let end = xs.get(k + 1).copied().unwrap_or(next_x.min(r.right()));
                            xs[k] + 3.0 + widths[k] <= end - 2.0
                        });
                    if fits {
                        for k in 0..ws.len() {
                            let wx = xs[k];
                            if k > 0 {
                                c.rect(R::new(wx, ry + rh - 6.0, 1.0, 4.0), col, 0.55);
                                let hb = R::new(wx - 2.0, ry + 1.0, widths[k] + 6.0, rh - 2.0);
                                if word_moving.is_some_and(|(id, wk, _)| id == l.id && wk == k) {
                                    c.rrect(hb, 2.0, col, 0.28);
                                }
                                word_boxes.push((l.id, k, hb));
                            }
                            c.text(
                                face,
                                size,
                                wx + if k == 0 { 4.0 } else { 2.0 },
                                ry + (rh - size) * 0.5 - 1.0,
                                Align::Left,
                                col,
                                if on { 1.0 } else { 0.85 },
                                ws[k],
                            );
                        }
                        let first = R::new(x, ry + 1.0, widths[0] + 6.0, rh - 2.0);
                        boxes.push((l.id, first));
                        continue;
                    }
                }
                if editing != Some(l.id) {
                    c.text(
                        face,
                        size,
                        x + 4.0,
                        ry + (rh - size) * 0.5 - 1.0,
                        Align::Left,
                        col,
                        if on { 1.0 } else { 0.85 },
                        &text,
                    );
                }
                boxes.push((l.id, bx));
            }
        }
    }

    /// The tool column's label beside the lane.
    pub fn draw_label(c: &mut Canvas, x: f32, r: R, pal: &Palette, p: &Project) {
        let label = if p.lyrics.is_empty() {
            "LYRICS"
        } else {
            "CHORDS"
        };
        let thin = r.h < EMPTY_H;
        c.text_spaced(
            Face::Sans,
            if thin { 6.5 } else { 7.5 },
            x,
            if thin {
                r.y + (r.h - 8.0) * 0.5
            } else {
                r.y + 4.0
            },
            Align::Left,
            pal.label,
            1.0,
            label,
            1.2,
        );
        if !p.lyrics.is_empty() {
            c.text_spaced(
                Face::Sans,
                7.5,
                x,
                r.y + CHORD_H + 5.0,
                Align::Left,
                pal.label,
                1.0,
                "LYRICS",
                1.2,
            );
        }
    }
}

/// The row of `kind` in lane `r`: top and height.
fn row_rect(r: R, p: &Project, kind: LyricKind) -> (f32, f32) {
    if p.lyrics.is_empty() {
        return (r.y, r.h);
    }
    match kind {
        LyricKind::Chord => (r.y, CHORD_H),
        LyricKind::Lyric => (r.y + CHORD_H, r.h - CHORD_H),
    }
}

/// New items from a typed line: " / " spreads it one line per bar from
/// `beat` (`bar_at(beat)` gives the next bar line after a beat).
pub fn new_items(
    text: &str,
    beat: f64,
    kind: LyricKind,
    bar_after: &dyn Fn(f64) -> f64,
) -> Vec<LyricItem> {
    let mut out = Vec::new();
    let mut b = beat;
    for (i, part) in text.split(" / ").enumerate() {
        let t = part.trim();
        if i > 0 {
            b = bar_after(b);
        }
        if t.is_empty() {
            continue;
        }
        out.push(LyricItem {
            id: 0,
            beat: b,
            kind,
            text: t.to_string(),
            words: Vec::new(),
        });
    }
    out
}

// ------------------------------------------------------------ teleprompter

/// A teleprompter line: a lyric line (or chords alone) and the chords
/// sung in it, each at its fraction of the line's time.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub beat: f64,
    pub end: f64,
    pub words: String,
    pub chords: Vec<(f32, String)>,
}

/// The lines of a project: every lyric starts a line; chords belong to
/// the line they fall in (chords before the first words make a line of
/// their own).
pub fn lines(p: &Project) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let starts: Vec<f64> = p
        .lyrics
        .iter()
        .filter(|l| l.kind == LyricKind::Lyric)
        .map(|l| l.beat)
        .collect();
    let first = starts.first().copied().unwrap_or(f64::MAX);
    let chords_before: Vec<&LyricItem> = p
        .lyrics
        .iter()
        .filter(|l| l.kind == LyricKind::Chord && l.beat < first - 1e-9)
        .collect();
    if let Some(c0) = chords_before.first() {
        out.push(Line {
            beat: c0.beat,
            end: first,
            words: String::new(),
            chords: Vec::new(),
        });
    }
    for l in p.lyrics.iter().filter(|l| l.kind == LyricKind::Lyric) {
        out.push(Line {
            beat: l.beat,
            end: f64::MAX,
            words: l.text.clone(),
            chords: Vec::new(),
        });
    }
    // Each line ends where the next begins; the last one a bar or two on
    // (4 beats, or its last chord + 4).
    for i in 0..out.len() {
        if let Some(n) = out.get(i + 1).map(|n| n.beat) {
            out[i].end = n;
        }
    }
    for ch in p.lyrics.iter().filter(|l| l.kind == LyricKind::Chord) {
        if let Some(line) = out
            .iter_mut()
            .rev()
            .find(|line| ch.beat >= line.beat - 1e-9)
        {
            line.chords.push((ch.beat as f32, ch.text.clone()));
        }
    }
    for line in out.iter_mut() {
        if line.end == f64::MAX {
            let last = line
                .chords
                .last()
                .map(|c| c.0 as f64)
                .unwrap_or(line.beat)
                .max(line.beat);
            line.end = last + 4.0;
        }
        let (b, len) = (line.beat, (line.end - line.beat).max(1e-9));
        for c in line.chords.iter_mut() {
            c.0 = ((c.0 as f64 - b) / len).clamp(0.0, 1.0) as f32;
        }
    }
    out
}

/// The line being sung at `beat` and how far the prompter has scrolled
/// (the line index plus a glide into the next one over the last eighth
/// of the line). None before the first line.
pub fn scroll_at(lines: &[Line], beat: f64) -> Option<(usize, f32)> {
    let i = lines.iter().rposition(|l| l.beat <= beat + 1e-9)?;
    let l = &lines[i];
    let mut s = i as f32;
    if i + 1 < lines.len() {
        let f = ((beat - l.beat) / (l.end - l.beat).max(1e-9)).clamp(0.0, 1.0) as f32;
        let g = ((f - 0.875) / 0.125).clamp(0.0, 1.0);
        s += g * g * (3.0 - 2.0 * g);
    }
    Some((i, s))
}

/// The teleprompter in `r`: the line being sung large and bright at a
/// third of the height, the next ones under it smaller and dimmer, the
/// one before faint above; chords above their words.
pub fn draw_prompter(c: &mut Canvas, r: R, p: &Project, beat: f64, fg: Rgb, dim: Rgb, accent: Rgb) {
    let ls = lines(p);
    if ls.is_empty() || r.h < 40.0 {
        return;
    }
    let (cur, s) = scroll_at(&ls, beat).unwrap_or((0, -0.6));
    let big = (r.h * 0.2).clamp(22.0, 110.0);
    let pitch = big * 1.8;
    let anchor = r.y + r.h * 0.32;
    let label = (big * 0.24).clamp(9.0, 14.0);
    c.text_spaced(
        Face::Sans,
        label,
        r.x,
        r.y,
        Align::Left,
        dim,
        1.0,
        "LYRICS",
        2.0,
    );
    // Nothing goes over the label.
    let top = r.y + label * 1.8;
    let lo = cur.saturating_sub(2);
    for (k, l) in ls.iter().enumerate().skip(lo).take(8) {
        let d = k as f32 - s;
        let y = anchor + d * pitch;
        let near = (1.0 - d.abs().min(1.0) * 0.4).max(0.6);
        let size = big * near;
        let cs = size * 0.5;
        if y - cs * 1.2 < top || y + size > r.bottom() {
            continue;
        }
        let (col, a) = if d.abs() < 0.5 {
            (fg, 1.0)
        } else if d < 0.0 {
            (dim, 0.45)
        } else {
            (fg.mix(dim, 0.55), 0.9)
        };
        if l.words.is_empty() {
            // Chords alone (an intro, a solo): the chords are the line.
            let mut x = r.x;
            let ch = size * 0.8;
            for (_, name) in &l.chords {
                if x > r.right() - ch {
                    break;
                }
                c.text(Face::Sans, ch, x, y, Align::Left, accent, a, name);
                x += c.text_width(Face::Sans, ch, name, 0.0) + ch * 1.2;
            }
            continue;
        }
        let text = w::fit(c, Face::Sans, size, r.w, &l.words);
        let tw = c.text_width(Face::Sans, size, &text, 0.0).max(size * 4.0);
        // Chords over the words, at their place in the line's time.
        let mut last_end = f32::MIN;
        for (f, name) in &l.chords {
            let x = (r.x + f * tw).max(last_end + cs * 0.4);
            if x > r.right() - cs {
                break;
            }
            last_end = x + c.text_width(Face::Sans, cs, name, 0.0);
            c.text(
                Face::Sans,
                cs,
                x,
                y - cs * 1.15,
                Align::Left,
                accent,
                a,
                name,
            );
        }
        c.text(Face::Sans, size, r.x, y, Align::Left, col, a, &text);
    }
}

/// A hash of what the prompter shows at `beat` (the Live overlay draws
/// again when it changes): the line and, while it glides, its step.
pub fn prompter_look(p: &Project, beat: f64) -> u64 {
    if p.lyrics.is_empty() {
        return 0;
    }
    let ls = lines(p);
    match scroll_at(&ls, beat) {
        Some((i, s)) => (i as u64) << 8 | ((s - i as f32) * 32.0) as u64,
        None => 1 << 40,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(beat: f64, kind: LyricKind, text: &str) -> LyricItem {
        LyricItem {
            id: (beat * 10.0) as u32 + 1,
            beat,
            kind,
            text: text.into(),
            words: Vec::new(),
        }
    }

    fn song() -> Project {
        let mut p = Project::new("t");
        p.lyrics = vec![
            item(0.0, LyricKind::Chord, "Am"),
            item(4.0, LyricKind::Chord, "F"),
            item(4.0, LyricKind::Lyric, "the first line"),
            item(6.0, LyricKind::Chord, "C"),
            item(8.0, LyricKind::Lyric, "the second line"),
            item(10.0, LyricKind::Chord, "G"),
        ];
        p
    }

    #[test]
    fn the_prompter_groups_chords_into_the_lines_they_fall_in() {
        let ls = lines(&song());
        assert_eq!(ls.len(), 3);
        // Chords before the words: a line of their own.
        assert_eq!(ls[0].words, "");
        assert_eq!(ls[0].chords, vec![(0.0, "Am".to_string())]);
        assert_eq!((ls[0].beat, ls[0].end), (0.0, 4.0));
        assert_eq!(ls[1].words, "the first line");
        assert_eq!(
            ls[1].chords,
            vec![(0.0, "F".to_string()), (0.5, "C".to_string())]
        );
        // The last line lasts to its last chord + 4 beats.
        assert_eq!((ls[2].beat, ls[2].end), (8.0, 14.0));
        assert_eq!(ls[2].chords[0].1, "G");
    }

    #[test]
    fn the_prompter_picks_the_line_by_beat_and_glides_at_its_end() {
        let ls = lines(&song());
        assert_eq!(scroll_at(&ls, -1.0), None);
        assert_eq!(scroll_at(&ls, 0.0), Some((0, 0.0)));
        assert_eq!(scroll_at(&ls, 4.0), Some((1, 1.0)));
        assert_eq!(scroll_at(&ls, 5.0), Some((1, 1.0)));
        // In the last eighth of the line it glides on.
        let (i, s) = scroll_at(&ls, 7.75).unwrap();
        assert_eq!(i, 1);
        assert!(s > 1.4 && s < 1.6, "{s}");
        assert_eq!(scroll_at(&ls, 8.0), Some((2, 2.0)));
        // The last line never glides past itself.
        assert_eq!(scroll_at(&ls, 100.0), Some((2, 2.0)));
        assert_ne!(prompter_look(&song(), 5.0), prompter_look(&song(), 8.0));
    }

    #[test]
    fn a_slash_spreads_a_line_one_per_bar() {
        let v = new_items("one / two /  / three", 2.0, LyricKind::Lyric, &|b| {
            (b / 4.0).floor() * 4.0 + 4.0
        });
        let got: Vec<(f64, &str)> = v.iter().map(|l| (l.beat, l.text.as_str())).collect();
        assert_eq!(got, vec![(2.0, "one"), (4.0, "two"), (12.0, "three")]);
    }
}

//! Record's TEMPO row: the tempo map as a line (steps, or ramps that
//! glide to the next point) with its points, and the meter changes as
//! small tags on their bar lines. Drawing and hit tests only; record.rs
//! owns the drag (`Drag::Tempo`) and sends one `Op::Retime` when a drag
//! ends, so each edit is one undo step.
use super::lanes::Tl;
use crate::model::{MeterPoint, TempoPoint, Time};
use crate::tempo::TempoMap;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::{Palette, Rgb};

/// What is under the mouse in the row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum THit {
    /// A tempo point (index in `Time::tempo`).
    Point(usize),
    /// A meter tag (index in `Time::meter`).
    Meter(usize),
    /// The line from tempo point `i` to the next (a step or a ramp):
    /// dragged up or down it moves that stretch's tempo.
    Line(usize),
    Empty,
}

/// Meters the menus offer.
pub const METERS: [(u32, u32); 9] = [
    (2, 4),
    (3, 4),
    (4, 4),
    (5, 4),
    (6, 4),
    (6, 8),
    (7, 8),
    (9, 8),
    (12, 8),
];

/// The BPM the row's height spans: the map's range with room around it.
pub fn bpm_range(time: &Time) -> (f64, f64) {
    let lo = time.tempo.iter().map(|p| p.bpm).fold(f64::MAX, f64::min);
    let hi = time.tempo.iter().map(|p| p.bpm).fold(f64::MIN, f64::max);
    if !lo.is_finite() || !hi.is_finite() {
        return (60.0, 180.0);
    }
    let mid = (lo + hi) * 0.5;
    let half = ((hi - lo) * 0.5 + 8.0).max(20.0);
    (mid - half, mid + half)
}

fn y_of(r: R, range: (f64, f64), bpm: f64) -> f32 {
    let f = ((bpm - range.0) / (range.1 - range.0).max(1e-6)).clamp(0.0, 1.0) as f32;
    r.bottom() - 4.0 - f * (r.h - 8.0)
}

/// Where a meter tag sits (its change lands on a bar line).
fn meter_x(tl: &Tl, tm: &TempoMap, m: &MeterPoint) -> f32 {
    tl.x(tm.next_bar_line(m.beat.max(0.0))).floor()
}

fn meter_tag(x: f32, r: R, m: &MeterPoint) -> R {
    // Mono 8 px: about 5 px a character.
    let t = format!("{}/{}", m.num, m.den);
    let w = t.len() as f32 * 5.0 + 6.0;
    R::new(x + 1.0, r.bottom() - 10.0, w, 9.0)
}

/// The thing under (x, y).
pub fn hit(r: R, tl: &Tl, time: &Time, tm: &TempoMap, x: f32, y: f32) -> THit {
    if !r.contains(x, y) {
        return THit::Empty;
    }
    let range = bpm_range(time);
    // Tempo points first (the nearest within 6 px).
    let mut best: Option<(f32, usize)> = None;
    for (i, p) in time.tempo.iter().enumerate() {
        let dx = (tl.x(p.beat) - x).abs();
        let dy = (y_of(r, range, p.bpm) - y).abs();
        if dx <= 6.0 && dy <= 9.0 && best.is_none_or(|b| dx < b.0) {
            best = Some((dx, i));
        }
    }
    if let Some((_, i)) = best {
        return THit::Point(i);
    }
    for (i, m) in time.meter.iter().enumerate() {
        let tag = meter_tag(meter_x(tl, tm, m), r, m);
        if tag.grow(2.0).contains(x, y) {
            return THit::Meter(i);
        }
    }
    // The line between points (away from them).
    for (i, p) in time.tempo.iter().enumerate() {
        let (x0, y0) = (tl.x(p.beat), y_of(r, range, p.bpm));
        let (x1, y1) = match time.tempo.get(i + 1) {
            Some(q) if p.ramp => (tl.x(q.beat), y_of(r, range, q.bpm)),
            Some(q) => (tl.x(q.beat), y0),
            None => (r.right() + 1.0, y0),
        };
        if x > x0 + 6.0 && x < x1 - 6.0 {
            let ly = y0 + (y1 - y0) * (x - x0) / (x1 - x0).max(1e-3);
            if (ly - y).abs() <= 4.0 {
                return THit::Line(i);
            }
        }
    }
    THit::Empty
}

/// The stretch after point `i` moved by `d` BPM: the point, and the
/// next one too when it ramps there (the ramp keeps its slope).
pub fn shift_line(time: &Time, i: usize, d: f64) -> Time {
    let mut t = time.clone();
    let ramp = t.tempo.get(i).is_some_and(|p| p.ramp) && i + 1 < t.tempo.len();
    let ends: &[usize] = if ramp { &[i, i + 1] } else { &[i] };
    for &k in ends {
        if let Some(p) = t.tempo.get_mut(k) {
            p.bpm = (p.bpm + d).clamp(20.0, 300.0);
        }
    }
    t
}

/// A segment from (x0, y0) to (x1, y1) cut to x0c..x1c.
fn cut(x0: f32, y0: f32, x1: f32, y1: f32, lo: f32, hi: f32) -> Option<(f32, f32, f32, f32)> {
    if x1 < lo || x0 > hi || x1 <= x0 {
        return None;
    }
    let at = |x: f32| y0 + (y1 - y0) * (x - x0) / (x1 - x0);
    let (a, b) = (x0.max(lo), x1.min(hi));
    Some((a, at(a), b, at(b)))
}

/// Draw the row. `hot` is what the mouse is on (or what is dragged).
pub fn draw(c: &mut Canvas, r: R, tl: &Tl, time: &Time, tm: &TempoMap, pal: &Palette, hot: THit) {
    c.rect(r, pal.inset, 1.0);
    c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.4);
    if time.tempo.is_empty() {
        return;
    }
    let range = bpm_range(time);
    let line = pal.lcd_on;
    let (lo, hi) = (r.x, r.right());
    // The line: steady steps, ramps as slopes; the area under it tinted.
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(time.tempo.len() * 2 + 2);
    let n = time.tempo.len();
    let mut hot_seg = None;
    for i in 0..n {
        let p = &time.tempo[i];
        let x0 = tl.x(p.beat);
        let y0 = y_of(r, range, p.bpm);
        let (x1, y1) = match time.tempo.get(i + 1) {
            Some(q) => {
                let x1 = tl.x(q.beat);
                let y1 = if p.ramp { y_of(r, range, q.bpm) } else { y0 };
                (x1, y1)
            }
            None => (hi + 1.0, y0),
        };
        if let Some((a, ya, b, yb)) = cut(x0, y0, x1, y1, lo, hi) {
            // From the last end (a step up or down at a point).
            pts.push((a, ya));
            pts.push((b, yb));
            if hot == THit::Line(i) {
                hot_seg = Some([(a, ya), (b, yb)]);
            }
        }
    }
    if pts.len() >= 2 {
        let mut poly = pts.clone();
        poly.push((pts[pts.len() - 1].0, r.bottom() - 1.0));
        poly.push((pts[0].0, r.bottom() - 1.0));
        c.polygon(&poly, line, 0.10);
        c.polyline(&pts, line, 0.9, 1.4);
    }
    if let Some(seg) = hot_seg {
        c.polyline(&seg, pal.accent, 0.95, 2.5);
    }
    // Meter tags on their bar lines.
    for (i, m) in time.meter.iter().enumerate() {
        let x = meter_x(tl, tm, m);
        if x < lo - 30.0 || x > hi {
            continue;
        }
        let tag = meter_tag(x, r, m);
        if tag.x < lo || tag.right() > hi {
            continue;
        }
        let on = hot == THit::Meter(i);
        c.rect(R::new(x, r.y + 2.0, 1.0, r.h - 3.0), pal.label, 0.5);
        c.rrect(tag, 2.0, pal.chassis_hi, if on { 1.0 } else { 0.85 });
        if on {
            c.rrect_stroke(tag, 2.0, pal.accent, 1.0, 1.0);
        }
        c.text(
            Face::Mono,
            8.0,
            tag.cx(),
            tag.y,
            Align::Center,
            pal.text,
            1.0,
            &format!("{}/{}", m.num, m.den),
        );
    }
    // The points, each with its BPM beside it when there is room.
    for (i, p) in time.tempo.iter().enumerate() {
        let x = tl.x(p.beat).floor() + 0.5;
        if x < lo - 2.0 || x > hi + 2.0 {
            continue;
        }
        let y = y_of(r, range, p.bpm);
        let on = hot == THit::Point(i);
        let s = if on { 7.0 } else { 5.0 };
        c.rect(R::new(x - s * 0.5, y - s * 0.5, s, s), line, 1.0);
        if on {
            c.rrect_stroke(
                R::new(x - 5.5, y - 5.5, 11.0, 11.0),
                2.0,
                pal.accent,
                1.0,
                1.0,
            );
        }
        let room = time
            .tempo
            .get(i + 1)
            .map(|q| tl.x(q.beat) - x)
            .unwrap_or(hi - x);
        let label = bpm_text(p.bpm);
        let tw = c.text_width(Face::Mono, 8.0, &label, 0.0);
        if room > tw + 12.0 && x + 5.0 + tw < hi {
            // Above the line when it sits low, else below it.
            let ty = if y > r.cy() {
                r.y + 1.0
            } else {
                r.bottom() - 11.0
            };
            c.text(
                Face::Mono,
                8.0,
                x + 5.0,
                ty,
                Align::Left,
                if on { pal.text } else { pal.label },
                1.0,
                &label,
            );
        }
    }
}

/// "120" or "92.5".
pub fn bpm_text(bpm: f64) -> String {
    if (bpm - bpm.round()).abs() < 0.05 {
        format!("{bpm:.0}")
    } else {
        format!("{bpm:.1}")
    }
}

/// A tempo point at `beat` with the tempo heard there (a point already
/// there stays). Returns the new map and the point's index.
pub fn add_point(time: &Time, tm: &TempoMap, beat: f64) -> (Time, usize) {
    let mut t = time.clone();
    if let Some(i) = t.tempo.iter().position(|p| (p.beat - beat).abs() < 1e-6) {
        return (t, i);
    }
    let bpm = (tm.bpm_at(beat) * 10.0).round() / 10.0;
    t.tempo.push(TempoPoint {
        beat,
        bpm,
        ramp: false,
    });
    t.tempo.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let i = t
        .tempo
        .iter()
        .position(|p| (p.beat - beat).abs() < 1e-6)
        .unwrap_or(0);
    (t, i)
}

/// A new tempo change at `beat` with `bpm` (1.5.0): the point, and with
/// `ramp` the tempo before it glides there instead of jumping.
pub fn new_change(time: &Time, tm: &TempoMap, beat: f64, bpm: f64, ramp: bool) -> Time {
    let (mut t, i) = add_point(time, tm, beat.max(0.0));
    if let Some(p) = t.tempo.get_mut(i) {
        p.bpm = bpm.clamp(20.0, 300.0);
    }
    if ramp && i > 0 {
        t.tempo[i - 1].ramp = true;
    }
    t
}

/// Point `i` moved to `beat` (kept between its neighbours; the first
/// stays at 0) with `bpm` (20 to 300).
pub fn move_point(time: &Time, i: usize, beat: f64, bpm: f64) -> Time {
    let mut t = time.clone();
    let lo = if i == 0 {
        0.0
    } else {
        t.tempo[i - 1].beat + 1e-3
    };
    let hi = t
        .tempo
        .get(i + 1)
        .map(|p| p.beat - 1e-3)
        .unwrap_or(f64::MAX);
    if let Some(p) = t.tempo.get_mut(i) {
        p.beat = if i == 0 {
            0.0
        } else {
            beat.clamp(lo, hi.max(lo))
        };
        p.bpm = bpm.clamp(20.0, 300.0);
    }
    t
}

/// A meter from the bar line at or before `beat` (one already there
/// changes).
pub fn set_meter(time: &Time, tm: &TempoMap, beat: f64, num: u32, den: u32) -> Time {
    let mut t = time.clone();
    let at = tm.bar_start(tm.bar_of(beat.max(0.0)).0);
    match t
        .meter
        .iter_mut()
        .find(|m| (tm.next_bar_line(m.beat.max(0.0)) - at).abs() < 1e-6)
    {
        Some(m) => {
            m.num = num;
            m.den = den;
        }
        None => t.meter.push(MeterPoint { beat: at, num, den }),
    }
    t.meter.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    t
}

/// "7/8" typed: the meter, if it is one NIRUDAW plays.
pub fn parse_meter(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once('/')?;
    let (n, d) = (a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?);
    ((1..=32).contains(&n) && [1, 2, 4, 8, 16].contains(&d)).then_some((n, d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_and_meters_are_added_moved_and_kept_in_order() {
        let t0 = Time::default();
        let tm = TempoMap::new(&t0, 48000);
        let (t, i) = add_point(&t0, &tm, 16.0);
        assert_eq!(i, 1);
        assert_eq!(t.tempo[1].bpm, 120.0);
        // Moved past its neighbour: it stays after the first point.
        let t2 = move_point(&t, 1, -5.0, 90.0);
        assert!(t2.tempo[1].beat > 0.0);
        assert_eq!(t2.tempo[1].bpm, 90.0);
        // The first never leaves beat 0; BPM is kept to 20..300.
        let t3 = move_point(&t, 0, 7.0, 999.0);
        assert_eq!((t3.tempo[0].beat, t3.tempo[0].bpm), (0.0, 300.0));
        // A meter lands on the bar line at or before the beat.
        let tm = TempoMap::new(&t, 48000);
        let m = set_meter(&t, &tm, 9.5, 7, 8);
        assert_eq!(m.meter.len(), 2);
        assert_eq!(
            (m.meter[1].beat, m.meter[1].num, m.meter[1].den),
            (8.0, 7, 8)
        );
        let tm = TempoMap::new(&m, 48000);
        let m2 = set_meter(&m, &tm, 8.0, 3, 4);
        assert_eq!(m2.meter.len(), 2);
        assert_eq!(m2.meter[1].num, 3);
        assert_eq!(parse_meter(" 6 / 8"), Some((6, 8)));
        assert_eq!(parse_meter("5/3"), None);
        assert_eq!(bpm_text(92.5), "92.5");
        assert_eq!(bpm_text(120.0), "120");
    }
}

//! The SONGS row of the Record view (docs/NIRUDAW.md, "Songs"): the songs
//! of a tape-reel session as long tape-coloured blocks above the parts,
//! each with its name, tempo, meter and key. The Record view owns the
//! row's place (`Geo::songs`) and the mouse; this module draws it and
//! says what is where, so the row can sit in any stack of rows.
use super::view::Ctx;
use super::widgets as w;
use crate::model::Song;
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Rgb;

/// The row's height.
pub const H: f32 = 16.0;

/// How close to an end a press grabs the end (pixels).
const EDGE: f32 = 6.0;

/// What a press on the row is on: song index and the grab (0 the whole
/// song, 1 its start, 2 its end).
pub fn hit(songs: &[Song], x: f32, x_of: &dyn Fn(f64) -> f32) -> Option<(usize, u8)> {
    songs.iter().enumerate().find_map(|(i, s)| {
        let (x0, x1) = (x_of(s.start), x_of(s.end));
        if x < x0 - 2.0 || x >= x1 + 2.0 {
            return None;
        }
        let mode = if x - x0 < EDGE && x1 - x0 > 3.0 * EDGE {
            1
        } else if x1 - x < EDGE {
            2
        } else {
            0
        };
        Some((i, mode))
    })
}

/// The lowest and highest tempo heard in `start..end` (`bpm` at the
/// start): every change in it, and where ramps arrive.
fn song_range(
    t: &crate::model::Time,
    tm: &crate::tempo::TempoMap,
    start: f64,
    end: f64,
    bpm: f64,
) -> (f64, f64) {
    const E: f64 = 1e-6;
    let mut at: Vec<f64> = vec![(end - E).max(start)];
    for p in t
        .tempo
        .iter()
        .filter(|p| p.beat > start + E && p.beat < end - E)
    {
        at.push(p.beat);
        at.push(p.beat - E);
    }
    at.into_iter()
        .map(|b| tm.bpm_at(b))
        .fold((bpm, bpm), |(lo, hi), b| (lo.min(b), hi.max(b)))
}

/// The small text after a song's name: "120 · 4/4 · D MINOR".
pub fn info(ctx: &Ctx, s: &Song) -> String {
    if ctx.project.free_time() {
        return s.key.to_uppercase();
    }
    let t = &ctx.project.time;
    let bpm = crate::songs::tempo_of(t, s.start);
    let (n, d) = crate::songs::meter_of(t, s.start);
    let txt = |bpm: f64| {
        if (bpm - bpm.round()).abs() < 0.05 {
            format!("{:.0}", bpm)
        } else {
            format!("{:.1}", bpm)
        }
    };
    // A tempo that changes (or ramps) inside the song: its range, with
    // the tempo a ramp reaches at the song's end or at a change.
    let (lo, hi) = song_range(t, ctx.tm, s.start, s.end, bpm);
    let bpm = if hi - lo > 0.05 {
        format!("{}-{}", txt(lo), txt(hi))
    } else {
        txt(bpm)
    };
    let mut v = format!("{bpm} BPM · {n}/{d}");
    if !s.key.trim().is_empty() {
        v.push_str(" · ");
        v.push_str(&s.key.trim().to_uppercase());
    }
    v
}

/// Draw the row in `r` (the timeline's width). `songs` is what to show
/// (the project's, or a drag's preview); `x_of` places beats.
pub fn draw(c: &mut Canvas, r: R, ctx: &Ctx, songs: &[Song], x_of: &dyn Fn(f64) -> f32) {
    let pal = ctx.pal;
    c.rect(r, pal.inset, 1.0);
    c.rect(R::new(r.x, r.bottom() - 1.0, r.w, 1.0), Rgb::BLACK, 0.4);
    if songs.is_empty() {
        // 1.6.5 tracks: a thin row says it in its tooltip.
        if r.h < H {
            return;
        }
        let hint = "double-click: a song here  ·  right-click: a song from the loop or the parts";
        c.text(
            Face::Sans,
            8.0,
            r.x + 8.0,
            r.y + 3.5,
            Align::Left,
            pal.label,
            0.55,
            hint,
        );
        return;
    }
    let now = ctx.project.song_at(ctx.status.beat);
    for (i, s) in songs.iter().enumerate() {
        let (x0, x1) = (x_of(s.start), x_of(s.end));
        if x1 < r.x || x0 > r.right() {
            continue;
        }
        let (px0, px1) = (x0.max(r.x).round(), x1.min(r.right()).round());
        let sr = R::new(px0, r.y + 1.0, px1 - px0 - 1.0, r.h - 3.0);
        if sr.w <= 1.0 {
            continue;
        }
        let col = w::track_color(s.color, pal);
        // Tape: a dark band with the song's colour as its edge and leader.
        c.rrect(sr, 2.0, col.mix(Rgb::BLACK, 0.55), 0.92);
        c.rect(R::new(sr.x, sr.y, sr.w, 2.0), col, 0.95);
        if x0 >= r.x {
            c.rect(R::new(sr.x, sr.y, 3.0, sr.h), col, 1.0);
        }
        let ink = if now == Some(i) {
            Rgb::WHITE
        } else {
            Rgb(226, 220, 208)
        };
        // The name sticks to the left edge of the view while scrolled.
        let tx = sr.x + 7.0;
        let room = (sr.right() - tx - 4.0).max(0.0);
        let label = format!("{}  {}", i + 1, s.name.to_uppercase());
        let name = w::fit(c, Face::Sans, 8.5, room, &label);
        let nw = c.text_spaced(
            Face::Sans,
            8.5,
            tx,
            sr.y + 2.5,
            Align::Left,
            ink,
            1.0,
            &name,
            0.6,
        );
        let extra = info(ctx, s);
        let left = sr.right() - (tx + nw + 12.0) - 4.0;
        if name == label && left > 30.0 && !extra.is_empty() {
            let e = w::fit(c, Face::Sans, 7.5, left, &extra);
            c.text(
                Face::Sans,
                7.5,
                tx + nw + 12.0,
                sr.y + 3.5,
                Align::Left,
                ink,
                0.6,
                &e,
            );
        }
    }
}

/// The hint of the empty row (1.6.5 tracks: its tooltip while thin).
pub const HINT: &str =
    "SONGS: double-click: a song here  ·  right-click: a song from the loop or the parts";

/// The row's name in the tool column at the left (`row`: the row).
pub fn label(c: &mut Canvas, tool: R, row: R, ctx: &Ctx) {
    let y = if row.h < H {
        row.y + (row.h - 8.0) * 0.5
    } else {
        row.y + 3.5
    };
    c.text_spaced(
        Face::Sans,
        if row.h < H { 6.5 } else { 7.5 },
        tool.x + 8.0,
        y,
        Align::Left,
        ctx.pal.label,
        1.0,
        "SONGS",
        1.2,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TempoPoint, Time};
    use crate::tempo::TempoMap;

    /// A song whose tempo ramps up to its end shows the whole range, not
    /// only the tempo it starts with (1.5.0).
    #[test]
    fn a_ramping_song_shows_its_tempo_range() {
        let t = Time {
            tempo: vec![
                TempoPoint {
                    beat: 0.0,
                    bpm: 80.0,
                    ramp: true,
                },
                TempoPoint {
                    beat: 32.0,
                    bpm: 120.0,
                    ramp: false,
                },
            ],
            ..Time::default()
        };
        let tm = TempoMap::new(&t, 48_000);
        let (lo, hi) = song_range(&t, &tm, 0.0, 32.0, 80.0);
        assert_eq!(lo, 80.0);
        assert!((hi - 120.0).abs() < 0.01, "{hi}");
        // Half way: it has reached 100.
        let (lo, hi) = song_range(&t, &tm, 0.0, 16.0, 80.0);
        assert!(
            (lo - 80.0).abs() < 1e-9 && (hi - 100.0).abs() < 0.01,
            "{lo} {hi}"
        );
        // A steady song: one tempo.
        let s = Time::default();
        let tm = TempoMap::new(&s, 48_000);
        assert_eq!(song_range(&s, &tm, 0.0, 16.0, 120.0), (120.0, 120.0));
    }
}

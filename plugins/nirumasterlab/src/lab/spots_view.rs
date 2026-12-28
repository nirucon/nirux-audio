//! PROBLEM SPOTS (0.60): the places in the mixes that need a mastering
//! decision (lows piling up, a harsh top, sibilance, out of phase moments,
//! level jumps, quiet passages, clipping), found on each mix without its
//! spot fixes, as big rows on the Ready page: PLAY loops the place (B for
//! before and after at equal loudness), FIX aims a fix at that place only
//! (one undo step), UNDO takes it away again. The places also show on the
//! timeline's scan lane.
use crate::lab::app::{raw_key, App};
use crate::lab::summary::{colour, lamp, wrap};
use crate::lab::widgets::{btn, caption, fit, hit, ink, Act};
use niruaudio::gui::canvas::{Align, Canvas, Face, R};
use niruaudio::gui::theme::Palette;
use nirumasterlab_core::checks::{clock, Level};
use nirumasterlab_core::spots::{Spot, SpotFix, SpotKind};
use std::cell::Cell;
use std::sync::atomic::Ordering;

/// `ready_kind` for the PROBLEM SPOTS entry of the Ready page.
pub const KIND: usize = usize::MAX - 1;

pub const PLAY: u32 = 40;
pub const FIX: u32 = 41;
pub const UNDO: u32 = 42;
pub const FIX_ALL: u32 = 43;
pub const UNDO_ALL: u32 = 44;
pub const SCROLL: u32 = 45;

const ROW_H: f32 = 58.0;

thread_local! {
    static TOP: Cell<usize> = const { Cell::new(0) };
}

/// One row: a spot of a track and the fix made for it.
#[derive(Clone, Debug)]
pub struct Row {
    pub track: usize,
    pub name: String,
    pub spot: Spot,
    pub fixed: Option<SpotFix>,
    /// With the fix: the value still found there (None: gone).
    pub now: Option<f32>,
}

impl Row {
    pub fn level(&self) -> Level {
        if self.fixed.is_some() {
            return Level::Pass;
        }
        match self.spot.kind {
            SpotKind::Clipping => Level::Fail,
            SpotKind::Phase if self.spot.value < -0.5 => Level::Fail,
            SpotKind::Jump | SpotKind::Quiet => Level::Info,
            _ => Level::Warn,
        }
    }
}

impl App {
    /// Every problem spot of the album, most important first; None while
    /// a mix is not measured yet.
    pub fn spot_rows(&self) -> Option<Vec<Row>> {
        let st = self.state();
        let mut v = Vec::new();
        for (i, t) in st.project.tracks.iter().enumerate() {
            let spots = st
                .store
                .get(&raw_key(&st.project, t))
                .and_then(|x| x.spots.as_ref())?;
            let after = st.info(i).and_then(|x| x.spots.as_ref());
            for s in spots {
                let fixed = t.spot_fixes.iter().find(|f| f.covers(s)).cloned();
                let now = fixed.as_ref().and_then(|_| {
                    after?
                        .iter()
                        .filter(|x| x.kind == s.kind && x.start < s.end && s.start < x.end)
                        .map(|x| x.value)
                        .reduce(|a, b| {
                            if s.kind == SpotKind::Phase {
                                a.min(b)
                            } else {
                                a.max(b)
                            }
                        })
                });
                v.push(Row {
                    track: i,
                    name: t.name(),
                    spot: s.clone(),
                    fixed,
                    now,
                });
            }
        }
        v.sort_by(|a, b| b.spot.score.total_cmp(&a.spot.score));
        Some(v)
    }

    /// Loop a place of track `i` (its own seconds) and play it: a short
    /// place gets a little air around it.
    pub fn play_place(&self, i: usize, a: f64, b: f64) {
        let (mut a, mut b) = (a.min(b), a.max(b));
        if b - a < 3.0 {
            let c = 0.5 * (a + b);
            a = c - 1.5;
            b = c + 1.5;
        }
        let (start, len, name) = {
            let st = self.state();
            let lay = st.layout();
            let Some(s) = lay.tracks.get(i) else { return };
            let name = st
                .project
                .tracks
                .get(i)
                .map(|t| t.name())
                .unwrap_or_default();
            (s.start, s.end - s.start, name)
        };
        let a = a.clamp(0.0, (len - 1.0).max(0.0));
        let b = b.clamp(a + 1.0, len.max(a + 1.0));
        self.set_loop_range(start + a, start + b);
        self.seek_time(start + a);
        self.ctl.playing.store(true, Ordering::Relaxed);
        self.status(&format!(
            "Looping {} to {} in {name}: B for before and after (equal loudness)",
            clock(a),
            clock(b)
        ));
        self.changed();
    }

    /// Aim the suggested fix at this place (one undo step) and play it.
    pub fn fix_spot(&self, i: usize, s: &Spot) {
        let Some(f) = s.fix() else { return };
        self.edit(&format!("Spot fix: {}", f.label()), |p, _| {
            if let Some(t) = p.tracks.get_mut(i) {
                t.spot_fixes.retain(|x| !x.covers(s));
                t.spot_fixes.push(f.clone());
            }
        });
        self.push_tone();
        self.play_place(i, s.start, s.end);
        self.status(&format!(
            "Fixed here: {} (UNDO or Ctrl+Z takes it away; B compares the mix)",
            f.line()
        ));
    }

    /// Take the fix of this place away (one undo step).
    pub fn unfix_spot(&self, i: usize, s: &Spot) {
        self.edit("Spot fix: taken away", |p, _| {
            if let Some(t) = p.tracks.get_mut(i) {
                t.spot_fixes.retain(|x| !x.covers(s));
            }
        });
        self.push_tone();
        self.status("Spot fix taken away");
    }

    /// Fix every place not fixed yet (one undo step); returns how many.
    pub fn fix_all_spots(&self) -> usize {
        let Some(rows) = self.spot_rows() else {
            self.status("Still measuring the mixes");
            return 0;
        };
        let todo: Vec<(usize, SpotFix)> = rows
            .iter()
            .filter(|r| r.fixed.is_none())
            .filter_map(|r| r.spot.fix().map(|f| (r.track, f)))
            .collect();
        let n = todo.len();
        if n > 0 {
            self.edit(&format!("Spot fix: {n} places"), |p, _| {
                for (i, f) in todo {
                    if let Some(t) = p.tracks.get_mut(i) {
                        t.spot_fixes.push(f);
                    }
                }
            });
            self.push_tone();
        }
        self.status(&if n == 0 {
            "Nothing left to fix here".to_string()
        } else {
            format!("Fixed {n} places, only where they are (Ctrl+Z undoes it)")
        });
        n
    }

    /// Take every spot fix away (one undo step).
    pub fn unfix_all_spots(&self) {
        self.edit("Spot fix: all taken away", |p, _| {
            for t in p.tracks.iter_mut() {
                t.spot_fixes.clear();
            }
        });
        self.push_tone();
        self.status("Every spot fix taken away");
    }
}

/// The value still found at a fixed place, with its unit.
fn now_text(kind: SpotKind, v: f32) -> String {
    match kind {
        SpotKind::Phase => format!("correlation {v:.2}"),
        SpotKind::Clipping => format!("{v:.0} samples"),
        _ => format!("{v:.1} dB"),
    }
}

/// The Ready page's entry: (lamp level, sub line).
pub fn entry(a: &App) -> (Level, String) {
    match a.spot_rows() {
        None if a.state().project.tracks.is_empty() => (Level::Pass, "no songs yet".into()),
        None => (Level::Info, "measuring the mixes...".into()),
        Some(v) if v.is_empty() => (Level::Pass, "none found".into()),
        Some(v) => {
            let fixed = v.iter().filter(|r| r.fixed.is_some()).count();
            let worst = v.iter().map(|r| r.level()).max().unwrap_or(Level::Pass);
            (
                worst.min(Level::Warn),
                if fixed > 0 {
                    format!("{} places, {fixed} fixed", v.len())
                } else {
                    format!("{} places to listen to", v.len())
                },
            )
        }
    }
}

/// The panel (the Ready page's right side).
pub fn draw(c: &mut Canvas, id: u32, right: R, pal: &Palette, a: &App) {
    caption(
        c,
        right.x,
        right.y,
        pal,
        "PROBLEM SPOTS: PLACES IN THE MIXES THAT NEED A DECISION",
    );
    let rows = a.spot_rows();
    let any_fixed = rows
        .as_ref()
        .is_some_and(|v| v.iter().any(|r| r.fixed.is_some()));
    let todo = rows.as_ref().map_or(0, |v| {
        v.iter()
            .filter(|r| r.fixed.is_none() && r.spot.fix().is_some())
            .count()
    });
    let mut bx = right.right();
    if any_fixed {
        bx -= 110.0;
        btn(
            c,
            id,
            R::new(bx, right.y - 4.0, 110.0, 22.0),
            pal,
            "UNDO ALL",
            false,
            Act::Cmd(UNDO_ALL),
            "Take every spot fix away (one step)",
        );
        bx -= 6.0;
    }
    if todo > 0 {
        bx -= 110.0;
        btn(
            c,
            id,
            R::new(bx, right.y - 4.0, 110.0, 22.0),
            pal,
            &format!("FIX ALL {todo}"),
            false,
            Act::Cmd(FIX_ALL),
            "Fix every place, only where it is (one step; Ctrl+Z undoes it)",
        );
    }
    let mut y = right.y + 18.0;
    let intro = fit(
        c,
        "PLAY loops the place (B: before and after at equal loudness). FIX works only there, the rest of the song stays as it is.",
        9.0,
        right.w,
    );
    c.text(
        Face::Sans,
        9.0,
        right.x,
        y,
        Align::Left,
        ink(pal),
        0.7,
        &intro,
    );
    y += 20.0;
    let Some(rows) = rows else {
        let t = if a.state().project.tracks.is_empty() {
            "Add the mixes first."
        } else {
            "Listening through the mixes..."
        };
        c.text(Face::Sans, 11.0, right.x, y, Align::Left, ink(pal), 0.9, t);
        return;
    };
    if rows.is_empty() {
        c.text(
            Face::Sans,
            11.0,
            right.x,
            y,
            Align::Left,
            ink(pal),
            0.9,
            "No problem spots: nothing in the mixes stands out over the songs' own balance.",
        );
        return;
    }
    let area = R::new(right.x, y, right.w, right.bottom() - y);
    hit(id, area, Act::Area(SCROLL), "Scroll with the wheel");
    let fit_rows = ((area.h / ROW_H).floor() as usize).max(1);
    let top = TOP.with(|t| {
        let v = t.get().min(rows.len().saturating_sub(fit_rows));
        t.set(v);
        v
    });
    let tw = right.w - 200.0;
    for (k, r) in rows.iter().enumerate().skip(top).take(fit_rows) {
        let rr = R::new(right.x, y, right.w, ROW_H - 6.0);
        c.rrect(rr, 3.0, ink(pal), 0.05);
        lamp(c, rr.x + 12.0, rr.y + 13.0, colour(r.level()));
        let s = &r.spot;
        let head = format!(
            "{}   {} to {}   {}",
            s.kind.title(),
            clock(s.start),
            clock(s.end),
            r.name
        );
        let head = fit(c, &head, 11.0, tw);
        c.text(
            Face::Sans,
            11.0,
            rr.x + 26.0,
            rr.y + 5.0,
            Align::Left,
            ink(pal),
            1.0,
            &head,
        );
        let what = wrap(c, &s.what(), 9.0, tw);
        if let Some(l) = what.first() {
            c.text(
                Face::Sans,
                9.0,
                rr.x + 26.0,
                rr.y + 21.0,
                Align::Left,
                ink(pal),
                0.85,
                l,
            );
        }
        let third = match (&r.fixed, r.now) {
            (Some(f), Some(v)) => format!("FIXED: {} (now {})", f.label(), now_text(s.kind, v)),
            (Some(f), None) => format!("FIXED: {} (not found there any more)", f.label()),
            (None, _) => format!("Suggested: {}", s.advice()),
        };
        let third = fit(c, &third, 8.5, tw);
        c.text(
            Face::Sans,
            8.5,
            rr.x + 26.0,
            rr.y + 35.0,
            Align::Left,
            ink(pal),
            0.65,
            &third,
        );
        let by = rr.y + (rr.h - 26.0) * 0.5;
        btn(
            c,
            id,
            R::new(rr.right() - 186.0, by, 80.0, 26.0),
            pal,
            "PLAY",
            false,
            Act::Pick(PLAY, k),
            "Loop this place (B: before and after at equal loudness)",
        );
        if r.fixed.is_some() {
            btn(
                c,
                id,
                R::new(rr.right() - 100.0, by, 92.0, 26.0),
                pal,
                "UNDO",
                true,
                Act::Pick(UNDO, k),
                "Take the fix of this place away (one step)",
            );
        } else if s.fix().is_some() {
            btn(
                c,
                id,
                R::new(rr.right() - 100.0, by, 92.0, 26.0),
                pal,
                "FIX",
                false,
                Act::Pick(FIX, k),
                "Fix it only here (one step; Ctrl+Z undoes it)",
            );
        }
        y += ROW_H;
    }
    if rows.len() > fit_rows {
        c.text(
            Face::Sans,
            8.5,
            right.right(),
            right.bottom() - 10.0,
            Align::Right,
            ink(pal),
            0.6,
            &format!(
                "{} to {} of {} (wheel scrolls)",
                top + 1,
                (top + fit_rows).min(rows.len()),
                rows.len()
            ),
        );
    }
}

/// A click on the panel.
pub fn click(a: &App, act: Act) -> bool {
    let row = |k: usize| a.spot_rows().and_then(|v| v.get(k).cloned());
    match act {
        Act::Pick(PLAY, k) => {
            if let Some(r) = row(k) {
                a.play_place(r.track, r.spot.start, r.spot.end);
            }
        }
        Act::Pick(FIX, k) => {
            if let Some(r) = row(k) {
                a.fix_spot(r.track, &r.spot);
            }
        }
        Act::Pick(UNDO, k) => {
            if let Some(r) = row(k) {
                a.unfix_spot(r.track, &r.spot);
            }
        }
        Act::Cmd(FIX_ALL) => {
            a.fix_all_spots();
        }
        Act::Cmd(UNDO_ALL) => a.unfix_all_spots(),
        _ => return false,
    }
    a.changed();
    true
}

/// The wheel over the rows.
pub fn scroll(dy: f32) {
    TOP.with(|t| {
        let v = t.get() as i64 + if dy > 0.0 { -1 } else { 1 };
        t.set(v.max(0) as usize);
    });
}

#[cfg(test)]
#[path = "spots_view_tests.rs"]
mod tests;

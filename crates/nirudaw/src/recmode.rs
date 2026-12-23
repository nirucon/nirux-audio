//! Record modes (1.5.0): where a recording starts and what it keeps.
//!
//! - FROM CURSOR (the default): recording starts at the play position.
//!   The count-in (`Click::count_in` bars, the song playing along with
//!   `Click::pre_roll`) is recorded too, as hidden handles: the clip
//!   starts at the cursor, and its left edge drags out earlier when the
//!   player came in early.
//! - PUNCH RANGE: the punch range on the ruler (`Project::punch`), with
//!   `Click::punch_pre` bars of pre-roll and `Click::punch_post` bars of
//!   post-roll, tape style (1.4.1).
//! - PUNCH CLIP: the span of the selected clips is the punch range (like
//!   REAPER's auto-punch selected items), with the same pre- and
//!   post-roll.
//!
//! The mode lives in `Click::record_mode`. Projects from before 1.5 have
//! none: an active punch range means PUNCH RANGE, as 1.4 recorded them.
//! Every way of setting a punch range here also switches to PUNCH RANGE,
//! so a range that is set is a range that is used.
use crate::model::{clip_end, Project, Range};
use crate::ops::Op;
use crate::tempo::TempoMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecMode {
    Cursor,
    Range,
    Clip,
}

impl RecMode {
    pub const ALL: [RecMode; 3] = [RecMode::Cursor, RecMode::Range, RecMode::Clip];

    pub fn index(self) -> u8 {
        match self {
            RecMode::Cursor => 0,
            RecMode::Range => 1,
            RecMode::Clip => 2,
        }
    }

    pub fn from_index(i: u8) -> RecMode {
        match i {
            1 => RecMode::Range,
            2 => RecMode::Clip,
            _ => RecMode::Cursor,
        }
    }

    /// The mode's name in menus and messages.
    pub fn name(self) -> &'static str {
        match self {
            RecMode::Cursor => "FROM CURSOR",
            RecMode::Range => "PUNCH RANGE",
            RecMode::Clip => "PUNCH CLIP",
        }
    }

    /// The word on the transport's mode chip.
    pub fn short(self) -> &'static str {
        match self {
            RecMode::Cursor => "CURSOR",
            RecMode::Range => "PUNCH",
            RecMode::Clip => "CLIP",
        }
    }

    /// What the REC button and the status line say.
    pub fn rec_label(self) -> &'static str {
        match self {
            RecMode::Cursor => "REC",
            RecMode::Range => "REC PUNCH",
            RecMode::Clip => "REC CLIP",
        }
    }

    /// The mode punches (a range with pre- and post-roll).
    pub fn punches(self) -> bool {
        self != RecMode::Cursor
    }

    /// The next mode (or the one before with `back`).
    pub fn cycled(self, back: bool) -> RecMode {
        let i = self.index() as usize;
        let n = if back { (i + 2) % 3 } else { (i + 1) % 3 };
        RecMode::ALL[n]
    }
}

/// The punch range is set and on.
pub fn range_on(p: &Project) -> bool {
    p.punch.on && p.punch.end > p.punch.start
}

/// The project's record mode.
pub fn mode(p: &Project) -> RecMode {
    match p.click.record_mode {
        Some(m) => RecMode::from_index(m),
        None if range_on(p) => RecMode::Range,
        None => RecMode::Cursor,
    }
}

/// The span (beats) of the clips `ids` that are in the project.
pub fn clips_span(p: &Project, ids: &[u32], tm: &TempoMap) -> Option<(f64, f64)> {
    let mut span: Option<(f64, f64)> = None;
    for id in ids {
        if let Some((_, c)) = p.find_clip(*id) {
            let (a, b) = (c.start, clip_end(c, tm));
            span = Some(match span {
                Some((s, e)) => (s.min(a), e.max(b)),
                None => (a, b),
            });
        }
    }
    span.filter(|(a, b)| b > a)
}

/// The punch range a recording in the project's mode uses (beats):
/// None from the cursor, or why it cannot punch.
pub fn punch_span(
    p: &Project,
    sel: &[u32],
    tm: &TempoMap,
) -> Result<Option<(f64, f64)>, &'static str> {
    match mode(p) {
        RecMode::Cursor => Ok(None),
        RecMode::Range if range_on(p) => Ok(Some((p.punch.start, p.punch.end))),
        RecMode::Range => {
            Err("PUNCH RANGE has no range: Alt+drag on the ruler, or right-click the ruler")
        }
        RecMode::Clip => clips_span(p, sel, tm)
            .map(Some)
            .ok_or("PUNCH CLIP: select the clips to punch first"),
    }
}

fn click_with(p: &Project, m: RecMode) -> Op {
    let mut click = p.click.clone();
    click.record_mode = Some(m.index());
    Op::SetClick { click }
}

fn one(mut ops: Vec<Op>) -> Option<Op> {
    match ops.len() {
        0 => None,
        1 => ops.pop(),
        _ => Some(Op::Batch { ops }),
    }
}

/// Switch to mode `m` (one undo step). PUNCH RANGE turns a kept range
/// that was off on again.
pub fn set_mode_op(p: &Project, m: RecMode) -> Option<Op> {
    let mut ops = Vec::new();
    if m == RecMode::Range && !p.punch.on && p.punch.end > p.punch.start {
        let mut range = p.punch;
        range.on = true;
        ops.push(Op::SetPunch { range });
    }
    if mode(p) != m || p.click.record_mode.is_none() && !ops.is_empty() {
        ops.push(click_with(p, m));
    }
    one(ops)
}

/// The punch range set to `start..end` (beats), switching to PUNCH RANGE
/// when another mode is on (one undo step). None for an empty range.
pub fn set_range_op(p: &Project, start: f64, end: f64) -> Option<Op> {
    let (s, e) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    if e - s < 1e-6 {
        return None;
    }
    let range = Range {
        on: true,
        start: s.max(0.0),
        end: e,
    };
    let mut ops = vec![Op::SetPunch { range }];
    // With no mode stored, an active range already means PUNCH RANGE.
    if p.click
        .record_mode
        .is_some_and(|m| m != RecMode::Range.index())
    {
        ops.push(click_with(p, RecMode::Range));
    }
    one(ops)
}

/// The punch range removed (kept off); PUNCH RANGE goes back to FROM
/// CURSOR. None when there is none.
pub fn clear_range_op(p: &Project) -> Option<Op> {
    if !range_on(p) {
        return None;
    }
    let mut range = p.punch;
    range.on = false;
    let mut ops = vec![Op::SetPunch { range }];
    if p.click.record_mode == Some(RecMode::Range.index()) {
        ops.push(click_with(p, RecMode::Cursor));
    }
    one(ops)
}

/// PUNCH IN (`inn`) or PUNCH OUT at `beat`: that edge of the range
/// moves there. With no range, or when the other edge would be on the
/// wrong side, the range is one bar from (or up to) there.
pub fn punch_edge_op(p: &Project, beat: f64, inn: bool, tm: &TempoMap) -> Option<Op> {
    let beat = beat.max(0.0);
    let bar = if tm.free { 4.0 } else { tm.bar_len(beat) };
    let on = range_on(p);
    let (s, e) = match (inn, on) {
        (true, true) if beat < p.punch.end => (beat, p.punch.end),
        (false, true) if beat > p.punch.start => (p.punch.start, beat),
        (true, _) => (beat, beat + bar),
        (false, _) => ((beat - bar).max(0.0), beat),
    };
    set_range_op(p, s, e)
}

/// The pre-roll of mode `m` in bars (FROM CURSOR: the count-in).
pub fn pre_bars(p: &Project, m: RecMode) -> u32 {
    match m {
        RecMode::Cursor => p.click.count_in,
        _ => p.click.punch_pre as u32,
    }
}

/// The punch pre-roll's next step (bars 0, 1, 2, 4).
pub fn step_pre(n: u8, back: bool) -> u8 {
    const S: [u8; 4] = [0, 1, 2, 4];
    let i = S.iter().position(|v| *v == n).unwrap_or(2);
    S[if back { (i + 3) % 4 } else { (i + 1) % 4 }]
}

/// The punch post-roll's next step (bars 0, 1, 2).
pub fn step_post(n: u8, back: bool) -> u8 {
    let n = n.min(2);
    if back {
        (n + 2) % 3
    } else {
        (n + 1) % 3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tm(p: &Project) -> TempoMap {
        TempoMap::new(&p.time, p.sample_rate)
    }

    fn apply(p: &mut Project, f: impl FnOnce(&Project) -> Option<Op>) {
        if let Some(op) = f(p) {
            crate::ops::apply(p, &op).expect("applies");
        }
    }

    #[test]
    fn old_projects_keep_their_mode() {
        let mut p = Project::new("t");
        assert_eq!(mode(&p), RecMode::Cursor);
        p.punch = Range {
            on: true,
            start: 4.0,
            end: 8.0,
        };
        // A 1.4 project with its punch range on punches as it did.
        assert_eq!(mode(&p), RecMode::Range);
        p.punch.on = false;
        assert_eq!(mode(&p), RecMode::Cursor);
        // And it saves as it was: no mode written.
        let j = serde_json::to_string(&p.click).expect("json");
        assert!(
            !j.contains("record_mode") && !j.contains("auto_review"),
            "{j}"
        );
    }

    #[test]
    fn setting_a_range_switches_to_punch_range_and_removing_it_back() {
        let mut p = Project::new("t");
        apply(&mut p, |p| set_mode_op(p, RecMode::Clip));
        assert_eq!(mode(&p), RecMode::Clip);
        apply(&mut p, |p| set_range_op(p, 8.0, 4.0));
        assert_eq!(mode(&p), RecMode::Range);
        assert_eq!((p.punch.start, p.punch.end, p.punch.on), (4.0, 8.0, true));
        apply(&mut p, clear_range_op);
        assert!(!p.punch.on);
        assert_eq!(mode(&p), RecMode::Cursor);
        // The range is kept: PUNCH RANGE turns it on again.
        apply(&mut p, |p| set_mode_op(p, RecMode::Range));
        assert!(p.punch.on);
        assert_eq!(mode(&p), RecMode::Range);
        assert!(set_range_op(&p, 3.0, 3.0).is_none());
    }

    #[test]
    fn punch_in_and_out_move_one_edge() {
        let mut p = Project::new("t");
        let t = tm(&p);
        apply(&mut p, |p| punch_edge_op(p, 8.0, true, &t));
        assert_eq!((p.punch.start, p.punch.end), (8.0, 12.0));
        apply(&mut p, |p| punch_edge_op(p, 20.0, false, &t));
        assert_eq!((p.punch.start, p.punch.end), (8.0, 20.0));
        apply(&mut p, |p| punch_edge_op(p, 10.0, true, &t));
        assert_eq!((p.punch.start, p.punch.end), (10.0, 20.0));
        // In after the out: a bar from there.
        apply(&mut p, |p| punch_edge_op(p, 24.0, true, &t));
        assert_eq!((p.punch.start, p.punch.end), (24.0, 28.0));
    }

    #[test]
    fn modes_cycle_and_punch_clip_needs_clips() {
        assert_eq!(RecMode::Cursor.cycled(false), RecMode::Range);
        assert_eq!(RecMode::Clip.cycled(false), RecMode::Cursor);
        assert_eq!(RecMode::Cursor.cycled(true), RecMode::Clip);
        let mut p = Project::new("t");
        let t = tm(&p);
        apply(&mut p, |p| set_mode_op(p, RecMode::Clip));
        assert!(punch_span(&p, &[], &t).is_err());
        apply(&mut p, |p| set_mode_op(p, RecMode::Range));
        assert!(punch_span(&p, &[], &t).is_err());
        apply(&mut p, |p| set_mode_op(p, RecMode::Cursor));
        assert_eq!(punch_span(&p, &[], &t), Ok(None));
    }
}

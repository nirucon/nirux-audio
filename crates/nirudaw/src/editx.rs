//! 1.19 editx: the editing workflow of the Record view that works on the
//! project itself, so the engine and every client apply it the same way.
//!
//! - RIPPLE (`RippleMode`, `Op::Ripple`, `with_ripple`): a delete, a move
//!   or a trim of the end moves what comes later on the same track
//!   (TRACK) or on every track with the markers, automation, parts and
//!   tempo changes (ALL), as Delete bars does. One undo step.
//! - RAZOR (`Op::Razor`, `razor`): time ranges over tracks (Ctrl+drag,
//!   Ctrl+Shift+drag adds one): their clips of any kind and the open
//!   automation lanes of their tracks deleted, moved or copied.
//! - LOCK (`refusal`): a locked clip, or every clip of a locked track, is
//!   never moved, trimmed, nudged, split, deleted, razored or rippled; the
//!   edit is refused with a line that says why.
//! - Marker spans (`marker_spans`, `marker_step`): the stretches between
//!   markers, for the markers keys and for Export's BETWEEN MARKERS.
//! - COLOUR RULES (`ColourRule`, `rule_colour`, `colour_ops`): a track
//!   whose name holds a word gets that colour, unless its colour was
//!   chosen by hand.
//!
//! None of this runs on the audio thread: the Ops change the project and
//! the engine builds its program from it as for any other edit.
use crate::model::*;
use crate::ops::{split_clip, Op, TrackField};
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const EPS: f64 = 1e-6;

// ------------------------------------------------------------ ripple

/// RIPPLE, the chip next to SNAP in Record (`UiState::ripple`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RippleMode {
    /// Edits move only what they touch.
    #[default]
    Off,
    /// Later clips on the same track (and its edit group) follow.
    Track,
    /// Everything later follows: every track, markers, automation, parts,
    /// songs, lyrics and tempo.
    All,
}

impl RippleMode {
    pub const ALL_MODES: [RippleMode; 3] = [RippleMode::Off, RippleMode::Track, RippleMode::All];

    pub fn label(self) -> &'static str {
        match self {
            RippleMode::Off => "OFF",
            RippleMode::Track => "TRACK",
            RippleMode::All => "ALL",
        }
    }

    /// The next mode (click, the key), or the one before (right click).
    pub fn step(self, back: bool) -> RippleMode {
        let i = Self::ALL_MODES.iter().position(|m| *m == self).unwrap_or(0);
        let n = Self::ALL_MODES.len();
        Self::ALL_MODES[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }

    /// The status line for the mode.
    pub fn say(self) -> &'static str {
        match self {
            RippleMode::Off => "RIPPLE OFF: edits move only what they touch",
            RippleMode::Track => {
                "RIPPLE TRACK: delete, move and trim move the later clips of the track"
            }
            RippleMode::All => {
                "RIPPLE ALL: delete, move and trim move everything later (tracks, markers, automation, parts, tempo)"
            }
        }
    }
}

fn shift_lane(points: &mut Vec<(f64, f32)>, from: f64, by: f64) {
    if by > 0.0 {
        crate::arrange::lane_insert(points, from, by);
    } else {
        let start = (from + by).max(0.0);
        if points.iter().any(|q| q.0 > start + EPS) {
            crate::arrange::lane_delete(points, start, from);
        }
    }
}

/// `Op::Ripple`: what starts at or after `from` moves by `by` beats.
/// `tracks` empty: every track plus the song's own things (markers,
/// lyrics, parts, songs, the loop and punch, tempo and meter, the
/// master's automation). Clips in `keep` stay where they are; nothing
/// moves before the song's start.
pub fn shift_later(p: &mut Project, from: f64, by: f64, tracks: &[u32], keep: &[u32]) {
    if by.abs() <= EPS || !from.is_finite() || !by.is_finite() {
        return;
    }
    let all = tracks.is_empty();
    for ti in 0..p.tracks.len() {
        if !all && !tracks.contains(&p.tracks[ti].id) {
            continue;
        }
        let moves = p.tracks[ti]
            .clips
            .iter()
            .any(|c| c.start >= from - EPS && !keep.contains(&c.id));
        let lanes = p.tracks[ti]
            .automation
            .iter()
            .any(|l| l.points.iter().any(|q| q.0 >= from + by.min(0.0) - EPS));
        if !moves && !lanes {
            continue;
        }
        let t = Arc::make_mut(&mut p.tracks[ti]);
        for c in t.clips.iter_mut() {
            if c.start >= from - EPS && !keep.contains(&c.id) {
                let n = Arc::make_mut(c);
                n.start = (n.start + by).max(0.0);
            }
        }
        t.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        for l in t.automation.iter_mut() {
            shift_lane(&mut l.points, from, by);
        }
    }
    if !all {
        return;
    }
    for l in p.master.automation.iter_mut() {
        shift_lane(&mut l.points, from, by);
    }
    let mv = |b: &mut f64| {
        if *b >= from - EPS {
            *b = (*b + by).max(0.0);
        }
    };
    for m in p.markers.iter_mut() {
        mv(&mut m.beat);
    }
    p.markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    for l in p.lyrics.iter_mut() {
        mv(&mut l.beat);
    }
    p.lyrics.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let span = |s: &mut f64, e: &mut f64| {
        if *s >= from - EPS {
            *s = (*s + by).max(0.0);
            *e = (*e + by).max(0.0);
        } else if *e > from + EPS {
            *e = (*e + by).max(*s);
        }
    };
    for q in p.parts.iter_mut() {
        span(&mut q.start, &mut q.end);
    }
    p.parts.retain(|q| q.end > q.start + EPS);
    for q in p.songs.iter_mut() {
        span(&mut q.start, &mut q.end);
    }
    p.songs.retain(|q| q.end > q.start + EPS);
    for r in [&mut p.looping, &mut p.punch] {
        span(&mut r.start, &mut r.end);
        if r.end <= r.start + EPS {
            r.on = false;
        }
    }
    // Tempo and meter changes after the edit follow it; the ones an
    // earlier move lands on give way.
    let gap = (from + by.min(0.0), from);
    p.time
        .tempo
        .retain(|q| q.beat <= EPS || !(q.beat > gap.0 + EPS && q.beat < gap.1 - EPS));
    p.time
        .meter
        .retain(|q| q.beat <= EPS || !(q.beat > gap.0 + EPS && q.beat < gap.1 - EPS));
    for q in p.time.tempo.iter_mut() {
        if q.beat > EPS {
            mv(&mut q.beat);
        }
    }
    for q in p.time.meter.iter_mut() {
        if q.beat > EPS {
            mv(&mut q.beat);
        }
    }
    p.time.tempo.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    p.time.meter.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    p.time.tempo.dedup_by(|a, b| (a.beat - b.beat).abs() <= EPS);
    p.time.meter.dedup_by(|a, b| (a.beat - b.beat).abs() <= EPS);
}

/// Spans merged where they touch or overlap, in time order.
fn merge(mut v: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (s, e) in v {
        match out.last_mut() {
            Some(l) if s <= l.1 + EPS => l.1 = l.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// The tracks an edit on track `t` ripples in TRACK mode: it and its
/// edit group (unless group editing is off).
fn ripple_tracks(p: &Project, t: u32, groups_on: bool) -> Vec<u32> {
    let mut v = vec![t];
    if groups_on {
        for m in crate::groups::mates(p, t) {
            if !v.contains(&m) {
                v.push(m);
            }
        }
    }
    v
}

/// The Record view's edit `op` with RIPPLE `mode`: a delete of clips, a
/// move of clips along time and a trim of a clip's end (a `SetClip` with
/// the same start and another end), and a razor delete, with the ripple
/// in the same batch (one undo step). Anything else comes back as it was.
pub fn with_ripple(p: &Project, op: Op, mode: RippleMode, groups_on: bool) -> Op {
    if mode == RippleMode::Off {
        return op;
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    // (track, start, end) of clips.
    let spans_of = |ids: &[u32]| -> Vec<(u32, f64, f64)> {
        let mut v = Vec::new();
        for t in &p.tracks {
            for c in t.clips.iter().filter(|c| ids.contains(&c.id)) {
                v.push((t.id, c.start, clip_end(c, &tm)));
            }
        }
        v
    };
    // Per track (TRACK) or for the whole song (ALL): the spans to close,
    // as Ripple ops from the last one back (so earlier ones stay right).
    let closes = |spans: Vec<(u32, f64, f64)>| -> Vec<Op> {
        let mut out = Vec::new();
        match mode {
            RippleMode::All => {
                let m = merge(spans.iter().map(|s| (s.1, s.2)).collect());
                for (s, e) in m.into_iter().rev() {
                    out.push(Op::Ripple {
                        from: e,
                        by: -(e - s),
                        tracks: Vec::new(),
                        keep: Vec::new(),
                    });
                }
            }
            _ => {
                let mut per: Vec<(u32, Vec<(f64, f64)>)> = Vec::new();
                for (t, s, e) in &spans {
                    for r in ripple_tracks(p, *t, groups_on) {
                        match per.iter_mut().find(|x| x.0 == r) {
                            Some(x) => x.1.push((*s, *e)),
                            None => per.push((r, vec![(*s, *e)])),
                        }
                    }
                }
                for (t, v) in per {
                    for (s, e) in merge(v).into_iter().rev() {
                        out.push(Op::Ripple {
                            from: e,
                            by: -(e - s),
                            tracks: vec![t],
                            keep: Vec::new(),
                        });
                    }
                }
            }
        }
        out
    };
    match &op {
        Op::RemoveClips { ids } => {
            let rip = closes(spans_of(ids));
            if rip.is_empty() {
                return op;
            }
            let mut ops = vec![op.clone()];
            ops.extend(rip);
            Op::Batch { ops }
        }
        Op::MoveClips { ids, beats, tracks } if *tracks == 0 && beats.abs() > EPS => {
            let spans = spans_of(ids);
            if spans.is_empty() {
                return op;
            }
            // The later material moves first (so the moved clips, and
            // their group partners, are not moved twice).
            let mut ops = Vec::new();
            match mode {
                RippleMode::All => {
                    let end = spans.iter().map(|s| s.2).fold(f64::MIN, f64::max);
                    ops.push(Op::Ripple {
                        from: end,
                        by: *beats,
                        tracks: Vec::new(),
                        keep: ids.clone(),
                    });
                }
                _ => {
                    let mut per: Vec<(u32, f64)> = Vec::new();
                    for (t, _, e) in &spans {
                        for r in ripple_tracks(p, *t, groups_on) {
                            match per.iter_mut().find(|x| x.0 == r) {
                                Some(x) => x.1 = x.1.max(*e),
                                None => per.push((r, *e)),
                            }
                        }
                    }
                    for (t, end) in per {
                        ops.push(Op::Ripple {
                            from: end,
                            by: *beats,
                            tracks: vec![t],
                            keep: ids.clone(),
                        });
                    }
                }
            }
            ops.push(op.clone());
            Op::Batch { ops }
        }
        Op::SetClip { clip } => {
            let Some((t, old)) = p.find_clip(clip.id) else {
                return op;
            };
            let (e0, e1) = (clip_end(old, &tm), clip_end(clip, &tm));
            if (old.start - clip.start).abs() > EPS || (e0 - e1).abs() <= EPS {
                return op;
            }
            let tracks = if mode == RippleMode::All {
                Vec::new()
            } else {
                ripple_tracks(p, t.id, groups_on)
            };
            Op::Batch {
                ops: vec![
                    op.clone(),
                    Op::Ripple {
                        from: e0,
                        by: e1 - e0,
                        tracks,
                        keep: vec![clip.id],
                    },
                ],
            }
        }
        Op::Razor {
            ranges,
            by,
            copy: false,
        } if by.abs() <= EPS => {
            let mut spans = Vec::new();
            for r in ranges {
                for t in &r.tracks {
                    spans.push((*t, r.start, r.end));
                }
            }
            let rip = closes(spans);
            if rip.is_empty() {
                return op;
            }
            let mut ops = vec![op.clone()];
            ops.extend(rip);
            Op::Batch { ops }
        }
        _ => op,
    }
}

// ------------------------------------------------------------ razor

/// A razor range: `start..end` beats over `tracks`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub start: f64,
    pub end: f64,
    pub tracks: Vec<u32>,
}

/// Track `ti`'s clips with `s..e` cut out (pieces outside stay, with new
/// ids for the right-hand ones), and the pieces that were inside (ids
/// kept for a clip wholly inside).
fn cut_clips(p: &mut Project, ti: usize, s: f64, e: f64, tm: &TempoMap) -> Vec<Clip> {
    let clips = p.tracks[ti].clips.clone();
    let mut keep: Vec<Arc<Clip>> = Vec::with_capacity(clips.len() + 1);
    let mut inside = Vec::new();
    let mut touched = false;
    for c in clips {
        let (cs, ce) = (c.start, clip_end(&c, tm));
        if ce <= s + EPS || cs >= e - EPS {
            keep.push(c);
            continue;
        }
        touched = true;
        // The left piece keeps the clip's id.
        let mut rest = (*c).clone();
        if cs < s - EPS {
            let rid = p.new_id();
            let (l, r) = split_clip(&rest, s, rid, tm);
            keep.push(Arc::new(l));
            rest = r;
        }
        if ce > e + EPS {
            let rid = p.new_id();
            let (m, r) = split_clip(&rest, e, rid, tm);
            keep.push(Arc::new(r));
            rest = m;
        }
        inside.push(rest);
    }
    if touched {
        keep.sort_by(|a, b| a.start.total_cmp(&b.start));
        Arc::make_mut(&mut p.tracks[ti]).clips = keep;
    }
    inside
}

/// The points of `points` in `s..e` (with the values at the edges), and
/// the lane with them taken out (the values at the edges kept, so the
/// rest of the lane does not change).
fn cut_points(points: &mut Vec<(f64, f32)>, s: f64, e: f64) -> Vec<(f64, f32)> {
    if points.is_empty() {
        return Vec::new();
    }
    let vs = value_at(points, s).unwrap_or(0.0);
    let ve = value_at(points, e).unwrap_or(0.0);
    let mut inside = vec![(s, vs)];
    inside.extend(
        points
            .iter()
            .filter(|q| q.0 > s + EPS && q.0 < e - EPS)
            .copied(),
    );
    inside.push((e, ve));
    let before = points.iter().any(|q| q.0 < s - EPS);
    let after = points.iter().any(|q| q.0 > e + EPS);
    points.retain(|q| q.0 < s - EPS || q.0 > e + EPS);
    if before || !after {
        points.push((s, vs));
    }
    if after || !before {
        points.push((e, ve));
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points.dedup_by(|a, b| (a.0 - b.0).abs() <= EPS);
    inside
}

/// `Op::Razor`: each range's contents on its tracks (clips cut at the
/// edges, and the automation of the tracks whose lanes are open in
/// Record) deleted (`by` 0, no `copy`), moved `by` beats (what was at the
/// place it lands is replaced) or copied there.
pub fn razor(p: &mut Project, ranges: &[Span], by: f64, copy: bool) {
    let moving = by.abs() > EPS;
    if copy && !moving {
        return;
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    for r in ranges {
        let (s, e) = (r.start.max(0.0), r.end);
        if e <= s + EPS {
            continue;
        }
        let by = if moving { by.max(-s) } else { 0.0 };
        for &tid in &r.tracks {
            let Some(ti) = p.track_index(tid) else {
                continue;
            };
            let lanes_open = p.tracks[ti].x.auto_open;
            // What is in the range.
            let pieces: Vec<Clip> = if copy {
                let mut q = p.clone();
                cut_clips(&mut q, ti, s, e, &tm)
            } else {
                cut_clips(p, ti, s, e, &tm)
            };
            let mut lane_pieces: Vec<(usize, Vec<(f64, f32)>)> = Vec::new();
            if lanes_open {
                let t = Arc::make_mut(&mut p.tracks[ti]);
                for (li, l) in t.automation.iter_mut().enumerate() {
                    if l.points.is_empty() {
                        continue;
                    }
                    let inside = if copy {
                        let mut pts = l.points.clone();
                        cut_points(&mut pts, s, e)
                    } else {
                        cut_points(&mut l.points, s, e)
                    };
                    lane_pieces.push((li, inside));
                }
            }
            if !moving {
                continue;
            }
            // Where it lands is cleared, then the pieces go there.
            let (ds, de) = (s + by, e + by);
            let _ = cut_clips(p, ti, ds, de, &tm);
            let mut placed: Vec<Arc<Clip>> = Vec::new();
            for mut c in pieces {
                if copy || placed.iter().any(|x| x.id == c.id) {
                    c.id = p.new_id();
                }
                c.start += by;
                placed.push(Arc::new(c));
            }
            let t = Arc::make_mut(&mut p.tracks[ti]);
            t.clips.extend(placed);
            t.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
            for (li, inside) in lane_pieces {
                let Some(l) = t.automation.get_mut(li) else {
                    continue;
                };
                let _ = cut_points(&mut l.points, ds, de);
                l.points.retain(|q| q.0 < ds - EPS || q.0 > de + EPS);
                l.points
                    .extend(inside.into_iter().map(|(b, v)| (b + by, v)));
                l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
                l.points.dedup_by(|a, b| (a.0 - b.0).abs() <= EPS);
            }
        }
    }
}

// ------------------------------------------------------------ lock

/// Whether clip `id` is locked (its own LOCK or its track's).
pub fn clip_locked(p: &Project, id: u32) -> bool {
    p.find_clip(id).is_some_and(|(t, c)| c.x.lock || t.x.lock)
}

fn track_locked(p: &Project, id: u32) -> bool {
    p.track(id).is_some_and(|t| t.x.lock)
}

fn lock_say(p: &Project, id: u32) -> String {
    match p.find_clip(id) {
        Some((t, _)) if t.x.lock => {
            format!("{} is locked (unlock it in its track menu, Ctrl+L)", t.name)
        }
        Some((_, c)) if !c.name.is_empty() => {
            format!("{} is locked (unlock it in its clip menu, Ctrl+L)", c.name)
        }
        _ => "The clip is locked (unlock it in its clip menu, Ctrl+L)".into(),
    }
}

/// A clip edit that leaves the clip where and as long as it was and
/// changes only what a lock allows (name, colour, mute, notes, the lock).
fn lock_allows(old: &Clip, new: &Clip) -> bool {
    let mut a = old.clone();
    a.name = new.name.clone();
    a.color = new.color;
    a.mute = new.mute;
    a.x.notes = new.x.notes.clone();
    a.x.lock = new.x.lock;
    a == *new
}

/// What LOCK refuses of `op` (None: allowed): the line says what is
/// locked.
pub fn refusal(p: &Project, op: &Op) -> Option<String> {
    let any_locked = p
        .tracks
        .iter()
        .any(|t| t.x.lock || t.clips.iter().any(|c| c.x.lock));
    if !any_locked {
        return None;
    }
    let first = |ids: &[u32]| ids.iter().copied().find(|id| clip_locked(p, *id));
    match op {
        Op::RemoveClips { ids }
        | Op::SplitClips { ids, .. }
        | Op::JoinClips { ids }
        | Op::DuplicateClips { ids } => first(ids).map(|id| lock_say(p, id)),
        Op::MoveClips { ids, tracks, .. } => {
            if let Some(id) = first(ids) {
                return Some(lock_say(p, id));
            }
            if *tracks != 0 {
                for id in ids {
                    let Some((t, _)) = p.find_clip(*id) else {
                        continue;
                    };
                    let i = p.track_index(t.id).unwrap_or(0) as i64 + *tracks as i64;
                    if let Some(to) = p.tracks.get(i.max(0) as usize) {
                        if to.x.lock {
                            return Some(format!("{} is locked", to.name));
                        }
                    }
                }
            }
            None
        }
        Op::SetClip { clip } => {
            let (t, old) = p.find_clip(clip.id)?;
            ((old.x.lock || t.x.lock) && !lock_allows(old, clip)).then(|| lock_say(p, clip.id))
        }
        Op::SetGainEnv { clip, .. } => clip_locked(p, *clip).then(|| lock_say(p, *clip)),
        Op::AddClip { track, .. } => track_locked(p, *track).then(|| {
            format!(
                "{} is locked",
                p.track(*track).map(|t| t.name.clone()).unwrap_or_default()
            )
        }),
        Op::Ripple {
            from,
            by,
            tracks,
            keep,
        } => {
            let all = tracks.is_empty();
            p.tracks
                .iter()
                .filter(|t| all || tracks.contains(&t.id))
                .flat_map(|t| t.clips.iter().map(move |c| (t, c)))
                .find(|(t, c)| {
                    (t.x.lock || c.x.lock) && c.start >= from - EPS && !keep.contains(&c.id)
                })
                .map(|(_, c)| {
                    let _ = by;
                    format!("RIPPLE would move locked material: {}", lock_say(p, c.id))
                })
        }
        Op::Razor { ranges, by, .. } => {
            let tm = TempoMap::new(&p.time, p.sample_rate);
            for r in ranges {
                for &tid in &r.tracks {
                    let Some(t) = p.track(tid) else {
                        continue;
                    };
                    if t.x.lock {
                        return Some(format!("{} is locked", t.name));
                    }
                    // The range itself and where it lands.
                    let spans = [(r.start, r.end), (r.start + by, r.end + by)];
                    for c in t.clips.iter().filter(|c| c.x.lock) {
                        let (cs, ce) = (c.start, clip_end(c, &tm));
                        if spans.iter().any(|(s, e)| ce > s + EPS && cs < e - EPS) {
                            return Some(lock_say(p, c.id));
                        }
                    }
                }
            }
            None
        }
        Op::Batch { ops } => ops.iter().find_map(|o| refusal(p, o)),
        _ => None,
    }
}

// ------------------------------------------------------------ markers

/// A stretch between markers: from a marker to the next one (the last
/// one to `end`, the end of the song), with the first marker's name.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkerSpan {
    pub name: String,
    pub start: f64,
    pub end: f64,
    /// The marker it starts at (id).
    pub marker: u32,
}

/// BETWEEN MARKERS: the stretches from each marker to the next (GOOD
/// moments left out: they mark takes, not the form), the last one to
/// the song's end (`Project::end_beat` when `end` is None; Export passes
/// its end with the tail). Empty ones
/// are skipped. This is the API Export uses for a file per stretch.
pub fn marker_spans(p: &Project, end: Option<f64>) -> Vec<MarkerSpan> {
    let mut ms: Vec<&Marker> = p
        .markers
        .iter()
        .filter(|m| !m.name.starts_with("GOOD "))
        .collect();
    ms.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let song_end = end.unwrap_or_else(|| p.end_beat(&TempoMap::new(&p.time, p.sample_rate)));
    let mut out = Vec::new();
    for (i, m) in ms.iter().enumerate() {
        let e = ms.get(i + 1).map(|n| n.beat).unwrap_or(song_end);
        if e > m.beat + EPS {
            out.push(MarkerSpan {
                name: m.name.clone(),
                start: m.beat,
                end: e,
                marker: m.id,
            });
        }
    }
    out
}

/// The marker after `beat` (or before it, `forward` false), GOOD ones
/// included: previous/next marker (Alt+Left/Right).
pub fn marker_step(p: &Project, beat: f64, forward: bool) -> Option<&Marker> {
    if forward {
        p.markers
            .iter()
            .filter(|m| m.beat > beat + 1e-4)
            .min_by(|a, b| a.beat.total_cmp(&b.beat))
    } else {
        p.markers
            .iter()
            .filter(|m| m.beat < beat - 1e-4)
            .max_by(|a, b| a.beat.total_cmp(&b.beat))
    }
}

/// A new marker at `beat` named M1, M2... (the id as Record gives one);
/// the markers with it, in time order, and its id.
pub fn add_marker(p: &Project, beat: f64) -> (Vec<Marker>, u32) {
    let mut markers = p.markers.clone();
    let mut id = p.next_id + 1000 + markers.len() as u32;
    while markers.iter().any(|m| m.id == id) {
        id += 1;
    }
    let mut n = markers.len() + 1;
    while markers.iter().any(|m| m.name == format!("M{n}")) {
        n += 1;
    }
    markers.push(Marker {
        id,
        name: format!("M{n}"),
        beat: beat.max(0.0),
        color: None,
    });
    markers.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    (markers, id)
}

// ------------------------------------------------------------ colours

/// A COLOUR RULE: a track whose name holds one of `words` (any case) gets
/// palette colour `color`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColourRule {
    pub words: Vec<String>,
    pub color: u8,
}

/// The palette index of a colour name (`ui::edit::PALETTE`).
pub fn pal(name: &str) -> u8 {
    crate::ui::edit::PALETTE
        .iter()
        .position(|(n, _)| *n == name)
        .unwrap_or(0) as u8
}

/// The rules a new setup starts with: drums in BLOOD, guitars in RUST,
/// bass in NAVY, voices in BONE, synths and drones in PLUM, shaman drums
/// and percussion in MOSS.
pub fn default_rules() -> Vec<ColourRule> {
    let r = |w: &[&str], c: &str| ColourRule {
        words: w.iter().map(|s| s.to_string()).collect(),
        color: pal(c),
    };
    vec![
        r(&["KICK", "SNARE", "OH", "ROOM", "DRUM"], "BLOOD"),
        r(&["GTR", "GUIT", "DI"], "RUST"),
        r(&["BASS"], "NAVY"),
        r(&["VOC", "VOX"], "BONE"),
        r(&["SYNTH", "DRONE", "PAD"], "PLUM"),
        r(&["SHAMAN", "PERC", "FRAME"], "MOSS"),
    ]
}

/// Whether `word` is in `name`: as a whole word for words of two letters
/// or fewer (OH, DI: not in "JOHN" or "AUDIO"), else anywhere ("GUIT" in
/// "GUITAR L").
fn holds(name: &str, word: &str) -> bool {
    let w = word.trim().to_uppercase();
    if w.is_empty() {
        return false;
    }
    let n = name.to_uppercase();
    if w.chars().count() > 2 {
        return n.contains(&w);
    }
    n.split(|c: char| !c.is_alphanumeric()).any(|part| {
        part == w
            || part
                .strip_prefix(&w)
                .is_some_and(|r| r.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The colour the rules give `name`: the rule with the longest word in
/// it ("SHAMAN DRUM" is SHAMAN, "BASS DI" is BASS), the first one on a
/// tie.
pub fn rule_colour(rules: &[ColourRule], name: &str) -> Option<u8> {
    let mut best: Option<(usize, u8)> = None;
    for r in rules {
        for w in r.words.iter().filter(|w| holds(name, w)) {
            let n = w.trim().chars().count();
            if best.is_none_or(|(b, _)| n > b) {
                best = Some((n, r.color));
            }
        }
    }
    best.map(|b| b.1)
}

/// COLOUR RULES as the project changes: which tracks are new (an id
/// above the highest seen) and which were renamed while their colour
/// still came from a rule. A project opened is only looked at.
#[derive(Clone, Debug, Default)]
pub struct ColourWatch {
    /// id: the name seen and whether its colour is still automatic.
    seen: std::collections::HashMap<u32, (String, bool)>,
    max_id: u32,
}

impl ColourWatch {
    /// A project opened: everything in it is as it was chosen.
    pub fn reset(&mut self, p: &Project) {
        self.seen = p
            .tracks
            .iter()
            .map(|t| (t.id, (t.name.clone(), false)))
            .collect();
        self.max_id = p.next_id;
    }

    /// The tracks the rules should colour now.
    pub fn changed(&mut self, p: &Project, rules: &[ColourRule]) -> Vec<u32> {
        let mut ids = Vec::new();
        for t in &p.tracks {
            match self.seen.get_mut(&t.id) {
                None => {
                    let new = t.id > self.max_id;
                    if new {
                        ids.push(t.id);
                    }
                    self.seen.insert(t.id, (t.name.clone(), new));
                }
                Some((name, auto)) if *name != t.name => {
                    if *auto || rule_colour(rules, name) == Some(t.color) {
                        ids.push(t.id);
                        *auto = true;
                    }
                    *name = t.name.clone();
                }
                _ => {}
            }
        }
        self.max_id = self.max_id.max(p.next_id);
        ids
    }
}

/// The ops that colour tracks by the rules: `ids` (None: every track),
/// never a track whose colour was chosen by hand, a VCA or one already
/// in its colour.
pub fn colour_ops(p: &Project, rules: &[ColourRule], ids: Option<&[u32]>) -> Vec<Op> {
    p.tracks
        .iter()
        .filter(|t| ids.is_none_or(|v| v.contains(&t.id)))
        .filter(|t| !t.x.color_set && t.kind != TrackKind::Vca)
        .filter_map(|t| {
            let c = rule_colour(rules, &t.name)?;
            (c != t.color).then_some(Op::SetTrack {
                id: t.id,
                field: TrackField::AutoColor(c),
            })
        })
        .collect()
}

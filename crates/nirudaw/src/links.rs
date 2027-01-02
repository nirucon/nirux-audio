//! Linked parts (1.5.0): parts that share their music. An edit inside one
//! linked part (its clips, notes, takes, automation) is made in every other
//! part of its link set in the same undo step (`hook`, called by the engine
//! before an edit is applied).
//!
//! The rules, so music is never overwritten without being asked:
//! - Only parts with the same length, tempo and meter can be linked, and the
//!   pieces of clips across their edges must be the same.
//! - Linking a part whose music differs replaces its music only when the
//!   menu says so (LINK ... REPLACE ITS MUSIC, one undo step).
//! - An edit is mirrored only when it changed one linked part (or several in
//!   the same way). An edit that changes linked parts in different ways, or
//!   changes a clip across a linked part's edge, is refused with a message.
//! - Recording and written automation are never mirrored: the part recorded
//!   into is unlinked (its music stays), with a message.
//! - Time edits (insert, delete, move, copy bars), tempo and meter changes
//!   and track edits are never mirrored; afterwards a part that no longer
//!   matches its set (length, tempo, music) is unlinked, with a message.
//! - UNLINK keeps the music; a set left with one part is no set.
use crate::model::*;
use crate::ops::{split_clip, Op};
use crate::tempo::TempoMap;

const EPS: f64 = 1e-6;

/// A lane's points inside a part: (track, 0 for the master; target;
/// points from the part start).
pub type LanePiece = (u32, Target, Vec<(f64, f32)>);

/// One part's music, from its start, for comparing parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    /// Clips wholly inside: (track, clip with id 0, start from the part).
    pub inside: Vec<(u32, Clip)>,
    /// The pieces inside the part of clips across its edges (id 0).
    pub edges: Vec<(u32, Clip)>,
    /// Automation points inside, between the edges (`start < beat <
    /// end`; a point on an edge belongs to the edge: time edits put held
    /// values there), lanes with none left out.
    pub lanes: Vec<LanePiece>,
}

/// A part's length, tempo and meter: parts must have the same to link.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub len: f64,
    pub bpm: (f64, f64),
    pub tempo: Vec<(f64, f64, bool)>,
    pub meter: (u32, u32),
    pub meters: Vec<(f64, u32, u32)>,
}

fn overlaps(a: &Part, b: &Part) -> bool {
    a.start < b.end - EPS && b.start < a.end - EPS
}

fn rel(x: f64, start: f64) -> f64 {
    ((x - start) * 1e6).round() / 1e6
}

/// The link set of part `id` (0: none).
pub fn set_of(p: &Project, id: u32) -> u32 {
    p.links.iter().find(|l| l.0 == id).map(|l| l.1).unwrap_or(0)
}

/// The parts linked with part `id` (itself included), in song order;
/// empty when it is not linked.
pub fn members(p: &Project, id: u32) -> Vec<&Part> {
    let s = set_of(p, id);
    if s == 0 {
        return Vec::new();
    }
    let mut v: Vec<&Part> = p.parts.iter().filter(|q| set_of(p, q.id) == s).collect();
    v.sort_by(|a, b| a.start.total_cmp(&b.start));
    v
}

/// The link sets: each a list of part indexes in song order (two or more).
pub fn sets(p: &Project) -> Vec<Vec<usize>> {
    let mut keys: Vec<u32> = p.links.iter().map(|l| l.1).filter(|&s| s != 0).collect();
    keys.sort_unstable();
    keys.dedup();
    let mut out = Vec::new();
    for k in keys {
        let mut v: Vec<usize> = (0..p.parts.len())
            .filter(|&i| set_of(p, p.parts[i].id) == k)
            .collect();
        v.sort_by(|&a, &b| p.parts[a].start.total_cmp(&p.parts[b].start));
        if v.len() >= 2 {
            out.push(v);
        }
    }
    out
}

/// Links to parts that are gone go, and a set of one part is no set.
pub fn tidy(p: &mut Project) {
    if p.links.is_empty() {
        return;
    }
    let ids: Vec<u32> = p.parts.iter().map(|q| q.id).collect();
    let mut seen = Vec::new();
    p.links.retain(|l| {
        l.1 != 0 && ids.contains(&l.0) && !seen.contains(&l.0) && {
            seen.push(l.0);
            true
        }
    });
    let counts: Vec<(u32, usize)> = p
        .links
        .iter()
        .map(|l| (l.1, p.links.iter().filter(|m| m.1 == l.1).count()))
        .collect();
    p.links
        .retain(|l| counts.iter().any(|c| c.0 == l.1 && c.1 >= 2));
    p.links.sort_unstable();
}

pub fn shape(p: &Project, tm: &TempoMap, part: &Part) -> Shape {
    let (s, e) = (part.start, part.end);
    Shape {
        len: rel(e, s),
        bpm: (
            (tm.bpm_at(s) * 1e6).round(),
            (tm.bpm_at((e - EPS).max(s)) * 1e6).round(),
        ),
        tempo: p
            .time
            .tempo
            .iter()
            .filter(|t| t.beat > s + EPS && t.beat < e - EPS)
            .map(|t| (rel(t.beat, s), t.bpm, t.ramp))
            .collect(),
        meter: tm.meter_at(s),
        meters: p
            .time
            .meter
            .iter()
            .filter(|m| m.beat > s + EPS && m.beat < e - EPS)
            .map(|m| (rel(m.beat, s), m.num, m.den))
            .collect(),
    }
}

/// Part `part`'s music, and the ids of the clips wholly inside it (in
/// the order of `Content::inside`).
pub fn content(p: &Project, tm: &TempoMap, part: &Part) -> (Content, Vec<u32>) {
    let (s, e) = (part.start, part.end);
    let mut inside = Vec::new();
    let mut edges = Vec::new();
    let mut ids = Vec::new();
    for t in &p.tracks {
        for c in &t.clips {
            let ce = clip_end(c, tm);
            if ce <= s + EPS || c.start >= e - EPS {
                continue;
            }
            if c.start >= s - EPS && ce <= e + EPS {
                let mut k = (**c).clone();
                ids.push(k.id);
                k.id = 0;
                k.start = rel(k.start, s);
                inside.push((t.id, k));
            } else {
                let mut k = (**c).clone();
                if k.start < s - EPS {
                    k = split_clip(&k, s, 0, tm).1;
                }
                if clip_end(&k, tm) > e + EPS {
                    k = split_clip(&k, e, 0, tm).0;
                }
                k.id = 0;
                k.start = rel(k.start, s);
                edges.push((t.id, k));
            }
        }
    }
    let mut lanes = Vec::new();
    let all = p
        .tracks
        .iter()
        .flat_map(|t| t.automation.iter().map(move |l| (t.id, l)))
        .chain(p.master.automation.iter().map(|l| (0, l)));
    for (id, l) in all {
        let pts: Vec<(f64, f32)> = l
            .points
            .iter()
            .filter(|q| q.0 > s + EPS && q.0 < e - EPS)
            .map(|q| (rel(q.0, s), q.1))
            .collect();
        if !pts.is_empty() {
            lanes.push((id, l.target.clone(), pts));
        }
    }
    (
        Content {
            inside,
            edges,
            lanes,
        },
        ids,
    )
}

/// The splits that make part `part` hold whole clips: clips across its end
/// are split there first (the left piece keeps its id), then clips across
/// its start. Empty when no clip runs across its edges.
pub fn edge_splits(p: &Project, part: &Part) -> Vec<Op> {
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let across = |at: f64| -> Vec<u32> {
        p.tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.start < at - EPS && clip_end(c, &tm) > at + EPS)
            .map(|c| c.id)
            .collect()
    };
    let mut ops = Vec::new();
    for at in [part.end, part.start] {
        let ids = across(at);
        if !ids.is_empty() {
            ops.push(Op::SplitClips { ids, at });
        }
    }
    ops
}

/// The ops that link part `to` with part `from` (clips across either's
/// edges split there first), and whether `to`'s music is replaced
/// (Ok(true): it is the same already).
pub fn link_ops(p: &Project, from: u32, to: u32) -> Result<(Vec<Op>, bool), String> {
    let mut sim = p.clone();
    let mut ops = Vec::new();
    for id in [from, to] {
        let part = sim
            .parts
            .iter()
            .find(|q| q.id == id)
            .cloned()
            .ok_or("the part is gone")?;
        for op in edge_splits(&sim, &part) {
            crate::ops::apply(&mut sim, &op)?;
            ops.push(op);
        }
    }
    let a = sim.parts.iter().find(|q| q.id == from).cloned();
    let b = sim.parts.iter().find(|q| q.id == to).cloned();
    let (Some(a), Some(b)) = (a, b) else {
        return Err("the part is gone".into());
    };
    let same = can_link(&sim, &a, &b)?;
    ops.push(Op::LinkParts {
        from,
        starts: vec![b.start],
    });
    Ok((ops, same))
}

/// Whether part `b` can be linked with part `a`: Ok(true) when it holds
/// the same music already, Ok(false) when linking would replace its music.
pub fn can_link(p: &Project, a: &Part, b: &Part) -> Result<bool, String> {
    if a.id == b.id {
        return Err(format!("{} is that part", b.name));
    }
    if overlaps(a, b) {
        return Err(format!("{} and {} overlap", a.name, b.name));
    }
    let sa_set = set_of(p, a.id);
    for q in &p.parts {
        if q.id == a.id || q.id == b.id || set_of(p, q.id) == 0 {
            continue;
        }
        // Linked parts never overlap (an edit in one would be an edit in
        // the other's set too).
        if overlaps(q, b) || (overlaps(q, a) && set_of(p, q.id) != sa_set) {
            return Err(format!("{} overlaps the linked part {}", b.name, q.name));
        }
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    let (sa, sb) = (shape(p, &tm, a), shape(p, &tm, b));
    if sa.len != sb.len {
        return Err(format!("{} is not as long as {}", b.name, a.name));
    }
    if sa != sb {
        return Err(format!(
            "{} has another tempo or meter than {}",
            b.name, a.name
        ));
    }
    let (ca, _) = content(p, &tm, a);
    let (cb, _) = content(p, &tm, b);
    if ca.edges != cb.edges {
        return Err(format!(
            "a clip across the edge of {} or {} differs: split it at the part's edges first",
            a.name, b.name
        ));
    }
    Ok(ca == cb)
}

/// The edit that makes part `to` hold `src`'s music (the music `src`
/// has in `p`): `to`'s clips wholly inside and automation points inside
/// are replaced. `keep` maps ids of `src`'s clips to ids `to`'s copies
/// keep; other copies get ids from `next` on.
pub fn fill(
    p: &Project,
    tm: &TempoMap,
    src: &Part,
    to: &Part,
    keep: &[(u32, u32)],
    next: &mut u32,
) -> Op {
    let (c, ids) = content(p, tm, src);
    let (old, old_ids) = content(p, tm, to);
    let add = c
        .inside
        .iter()
        .zip(&ids)
        .map(|((track, k), id)| {
            let mut k = k.clone();
            k.id = match keep.iter().find(|m| m.0 == *id) {
                Some(m) => m.1,
                None => {
                    *next += 1;
                    *next
                }
            };
            k.start += to.start;
            (*track, k)
        })
        .collect();
    // Lanes with points in either part: the copy's points (or none).
    let mut lanes: Vec<LanePiece> = Vec::new();
    for (track, target, _) in c.lanes.iter().chain(old.lanes.iter()) {
        if lanes.iter().any(|l| l.0 == *track && l.1 == *target) {
            continue;
        }
        let src_pts = c
            .lanes
            .iter()
            .find(|l| l.0 == *track && l.1 == *target)
            .map(|l| l.2.clone())
            .unwrap_or_default();
        lanes.push((
            *track,
            target.clone(),
            src_pts.iter().map(|q| (to.start + q.0, q.1)).collect(),
        ));
    }
    Op::FillPart {
        start: to.start,
        end: to.end,
        remove: old_ids,
        add,
        lanes,
    }
}

/// `Op::FillPart` applied.
pub fn apply_fill(
    p: &mut Project,
    start: f64,
    end: f64,
    remove: &[u32],
    add: &[(u32, Clip)],
    lanes: &[LanePiece],
) -> Result<(), String> {
    for t in p.tracks.iter_mut() {
        if t.clips.iter().any(|c| remove.contains(&c.id)) {
            std::sync::Arc::make_mut(t)
                .clips
                .retain(|c| !remove.contains(&c.id));
        }
    }
    let mut max = p.next_id;
    for (track, c) in add {
        if p.tracks
            .iter()
            .any(|t| t.clips.iter().any(|x| x.id == c.id))
        {
            return Err(format!("linked part: clip {} is there already", c.id));
        }
        let Some(t) = p.track_mut(*track) else {
            return Err("linked part: the track is gone".into());
        };
        let at = t.clips.partition_point(|x| x.start <= c.start);
        t.clips.insert(at, std::sync::Arc::new(c.clone()));
        max = max.max(c.id);
    }
    p.next_id = max;
    for (track, target, pts) in lanes {
        let list = if *track == 0 {
            &mut p.master.automation
        } else {
            match p.track_mut(*track) {
                Some(t) => &mut t.automation,
                None => continue,
            }
        };
        if let Some(l) = list.iter_mut().find(|l| l.target == *target) {
            l.points.retain(|q| q.0 <= start + EPS || q.0 >= end - EPS);
            l.points.extend(pts.iter().copied());
            l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
    }
    Ok(())
}

/// Part `to`'s automation points made `src`'s (a linked copy made by
/// copying bars: the copy got points at its edges to hold the values it
/// had, which its set does not have).
pub fn same_lanes(p: &mut Project, src: &Part, to: &Part) {
    let (s, e, ts, te) = (src.start, src.end, to.start, to.end);
    let fix = |l: &mut Lane| {
        let pts: Vec<(f64, f32)> = l
            .points
            .iter()
            .filter(|q| q.0 > s + EPS && q.0 < e - EPS)
            .map(|q| (q.0 - s + ts, q.1))
            .collect();
        l.points.retain(|q| q.0 <= ts + EPS || q.0 >= te - EPS);
        l.points.extend(pts);
        l.points.sort_by(|a, b| a.0.total_cmp(&b.0));
    };
    for t in p.tracks.iter_mut() {
        if !t.automation.is_empty() {
            std::sync::Arc::make_mut(t)
                .automation
                .iter_mut()
                .for_each(fix);
        }
    }
    p.master.automation.iter_mut().for_each(fix);
}

/// `Op::LinkParts` applied: the parts starting at `starts` join part
/// `from`'s set (their music replaced by `from`'s where it differs), or
/// with `from` 0 leave their sets.
pub fn apply_link(p: &mut Project, from: u32, starts: &[f64]) -> Result<(), String> {
    let targets: Vec<Part> = starts
        .iter()
        .filter_map(|s| p.parts.iter().find(|q| (q.start - s).abs() <= EPS).cloned())
        .collect();
    if targets.len() != starts.len() {
        return Err("link: no part starts there".into());
    }
    if from == 0 {
        p.links.retain(|l| !targets.iter().any(|t| t.id == l.0));
        tidy(p);
        return Ok(());
    }
    let src = p
        .parts
        .iter()
        .find(|q| q.id == from)
        .cloned()
        .ok_or("link: the part is gone")?;
    let mut set = set_of(p, src.id);
    if set == 0 {
        set = src.id;
        p.links.push((src.id, set));
    }
    for t in &targets {
        if set_of(p, t.id) == set {
            continue;
        }
        let same = can_link(p, &src, t)?;
        if !same {
            let tm = TempoMap::new(&p.time, p.sample_rate);
            let mut next = p.next_id;
            if let Op::FillPart {
                start,
                end,
                remove,
                add,
                lanes,
            } = fill(p, &tm, &src, t, &[], &mut next)
            {
                apply_fill(p, start, end, &remove, &add, &lanes)?;
            }
        }
        p.links.retain(|l| l.0 != t.id);
        p.links.push((t.id, set));
    }
    tidy(p);
    Ok(())
}

/// What the engine does with an edit when parts are linked.
#[derive(Debug)]
pub enum Hook {
    /// Apply it as it is.
    Keep,
    /// Apply it with these (one undo step); a message to show (or "").
    Also(Vec<Op>, String),
    /// Refuse it: why.
    Refuse(String),
}

/// Whether `op` can change music inside parts (clips, notes, takes,
/// automation) without changing parts, time or tracks.
fn edits_music(op: &Op) -> bool {
    match op {
        Op::AddClip { .. }
        | Op::RemoveClips { .. }
        | Op::MoveClips { .. }
        | Op::SetClip { .. }
        // 1.5.2 toms
        | Op::SetGainEnv { .. }
        | Op::SplitClips { .. }
        | Op::JoinClips { .. }
        | Op::DuplicateClips { .. }
        | Op::SetLane { .. }
        | Op::RemoveLane { .. }
        // 1.19 editx
        | Op::Razor { .. } => true,
        Op::Ripple { tracks, .. } => !tracks.is_empty(),
        Op::Batch { ops } => ops.iter().any(edits_music),
        _ => false,
    }
}

// 1.5.2 integ
/// Whether the only part, time or track edits in `op` are new tracks
/// (always empty) next to music edits, like DRUMS TO MIDI's NEW TRACK
/// and its notes: that is a music edit, mirrored into the linked parts,
/// not a form edit that unlinks them.
fn new_tracks_with_music(op: &Op) -> bool {
    fn form_only_new_tracks(op: &Op) -> bool {
        match op {
            Op::AddTrack { .. } => true,
            Op::Batch { ops } => ops.iter().all(form_only_new_tracks),
            o => !edits_form(o),
        }
    }
    matches!(op, Op::Batch { .. }) && form_only_new_tracks(op) && edits_music(op)
}

/// Whether `op` changes parts, time or tracks (afterwards the sets are
/// checked and a part that no longer matches is unlinked).
fn edits_form(op: &Op) -> bool {
    match op {
        Op::AddTrack { .. }
        | Op::RemoveTrack { .. }
        | Op::DuplicateTrack { .. }
        | Op::TakesToTracks { .. }
        | Op::SetTime { .. }
        | Op::Retime { .. }
        | Op::FollowTempo { .. }
        | Op::SetParts { .. }
        | Op::InsertTime { .. }
        | Op::DeleteTime { .. }
        | Op::CopyTime { .. }
        | Op::PasteSection { .. }
        | Op::MoveTime { .. } => true,
        // 1.19 editx: a ripple over every track moves parts and time.
        Op::Ripple { tracks, .. } => tracks.is_empty(),
        Op::Batch { ops } => ops.iter().any(edits_form),
        _ => false,
    }
}

fn names(p: &Project, idx: &[usize]) -> String {
    let v: Vec<&str> = idx.iter().map(|&i| p.parts[i].name.as_str()).collect();
    v.join(", ")
}

/// The parts of `post`'s sets that no longer match their set (length,
/// tempo, music): the biggest matching group of a set stays linked.
fn misfits(post: &Project) -> Vec<usize> {
    let tm = TempoMap::new(&post.time, post.sample_rate);
    let mut out = Vec::new();
    // Linked parts that came to overlap (a part's edge dragged).
    let linked: Vec<usize> = (0..post.parts.len())
        .filter(|&i| set_of(post, post.parts[i].id) != 0)
        .collect();
    for &i in &linked {
        if linked
            .iter()
            .any(|&j| j != i && overlaps(&post.parts[i], &post.parts[j]))
        {
            out.push(i);
        }
    }
    if !out.is_empty() {
        return out;
    }
    for set in sets(post) {
        let sigs: Vec<(Shape, Content)> = set
            .iter()
            .map(|&i| {
                let q = &post.parts[i];
                (shape(post, &tm, q), content(post, &tm, q).0)
            })
            .collect();
        let mut best = 0;
        let mut best_n = 0;
        for k in 0..sigs.len() {
            let n = sigs.iter().filter(|s| **s == sigs[k]).count();
            if n > best_n {
                best = k;
                best_n = n;
            }
        }
        for k in 0..sigs.len() {
            if sigs[k] != sigs[best] {
                out.push(set[k]);
            }
        }
    }
    out
}

fn unlink_op(p: &Project, idx: &[usize]) -> Op {
    Op::LinkParts {
        from: 0,
        starts: idx.iter().map(|&i| p.parts[i].start).collect(),
    }
}

/// What to do with `op` on `pre` (`post` is `pre` with `op` applied):
/// mirror it into the other linked parts, refuse it, or unlink parts
/// that no longer match. `live`: a recording or written automation
/// (never mirrored; the parts it changed are unlinked).
pub fn hook(pre: &Project, post: &Project, op: &Op, live: bool) -> Hook {
    if pre.links.is_empty() && post.links.is_empty() {
        return Hook::Keep;
    }
    if matches!(op, Op::LinkParts { .. } | Op::FillPart { .. }) {
        return Hook::Keep;
    }
    if edits_form(op) && !new_tracks_with_music(op) {
        let bad = misfits(post);
        if bad.is_empty() {
            return Hook::Keep;
        }
        return Hook::Also(
            vec![unlink_op(post, &bad)],
            format!(
                "Unlinked {}: no longer the same as the parts it was linked with",
                names(post, &bad)
            ),
        );
    }
    if !edits_music(op) {
        return Hook::Keep;
    }
    let tm0 = TempoMap::new(&pre.time, pre.sample_rate);
    let tm1 = TempoMap::new(&post.time, post.sample_rate);
    let mut extra = Vec::new();
    let mut unlink = Vec::new();
    let mut mirrored: Vec<String> = Vec::new();
    let mut next = post.next_id;
    for set in sets(pre) {
        let before: Vec<(Content, Vec<u32>)> = set
            .iter()
            .map(|&i| content(pre, &tm0, &pre.parts[i]))
            .collect();
        let after: Vec<Content> = set
            .iter()
            .map(|&i| content(post, &tm1, &pre.parts[i]).0)
            .collect();
        let changed: Vec<usize> = (0..set.len())
            .filter(|&k| after[k] != before[k].0)
            .collect();
        if changed.is_empty() {
            continue;
        }
        let same_before = before.iter().all(|b| b.0 == before[0].0);
        if live || !same_before {
            // A recording (or a set that was not the same any more):
            // what changed leaves the set, nothing is copied.
            let k: Vec<usize> = changed.iter().map(|&k| set[k]).collect();
            unlink.extend(k);
            continue;
        }
        if let Some(&k) = changed
            .iter()
            .find(|&&k| after[k].edges != before[k].0.edges)
        {
            return Hook::Refuse(format!(
                "This edit changes a clip across the edge of the linked part {}: split it at the part's edges first, or unlink the part",
                pre.parts[set[k]].name
            ));
        }
        let src = changed[0];
        if changed.iter().any(|&k| after[k] != after[src]) {
            let idx: Vec<usize> = changed.iter().map(|&k| set[k]).collect();
            return Hook::Refuse(format!(
                "This edit changes the linked parts {} in different ways: edit one of them, or unlink first",
                names(pre, &idx)
            ));
        }
        if changed.len() == set.len() {
            continue;
        }
        let sp = &pre.parts[set[src]];
        let mut to_names = Vec::new();
        for k in 0..set.len() {
            if changed.contains(&k) {
                continue;
            }
            let tp = &pre.parts[set[k]];
            let keep: Vec<(u32, u32)> = before[src]
                .1
                .iter()
                .copied()
                .zip(before[k].1.iter().copied())
                .collect();
            extra.push(fill(post, &tm1, sp, tp, &keep, &mut next));
            to_names.push(tp.name.clone());
        }
        mirrored.push(format!("{} into {}", sp.name, to_names.join(", ")));
    }
    if !unlink.is_empty() {
        unlink.sort_unstable();
        unlink.dedup();
        let what = names(pre, &unlink);
        extra.push(unlink_op(pre, &unlink));
        return Hook::Also(
            extra,
            if live {
                format!("Unlinked {what}: recorded into (its music stays)")
            } else {
                format!("Unlinked {what}: no longer the same as its linked parts")
            },
        );
    }
    if extra.is_empty() {
        return Hook::Keep;
    }
    Hook::Also(extra, format!("Linked: also {}", mirrored.join("; ")))
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;

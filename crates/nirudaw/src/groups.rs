//! Edit groups: tracks that are edited as one (several mics on one
//! guitar, a drum kit). A track's group is `Track::x.group`. An edit made
//! on a clip of a grouped track (a comp swipe, a take, a split, a trim, a
//! move, a nudge, a slip, a range edit, a fade, a delete) is made on the
//! matching clip of every other track of the group too, in the same undo
//! step (`expand`), so the boundaries land on the same frames on every
//! track and nothing smears the phase between the mics.
//!
//! Which clips match (`partner`): a clip with the same start and the same
//! length on a track of the group (what recording the tracks together
//! makes). Splits, moves and deletes also take a clip that covers nearly
//! the same time (90 % both ways). An edit that rewrites a clip
//! (`Op::SetClip`, the pieces of a range edit) is carried over to the
//! partner with its own audio files, its own level offset, polarity and
//! channel mode (`follow`). Group editing can be turned off for a while
//! (Ctrl+Alt+G); edits then touch one track only.
//!
//! The UI's ops come in with ids it worked out from its copy of the
//! project; the partner ops take ids too, so later ops of a batch are
//! renumbered (`expand` runs the batch twice, with and without the
//! partners, and maps the new ids).
use crate::model::*;
use crate::ops::{apply, Op, TrackField};
use crate::tempo::TempoMap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// What the track menu does to a track's group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupCmd {
    /// A group of this track and the next one (or the next one's group).
    WithNext,
    /// A group of this track and every armed track.
    WithArmed,
    /// Into group `n`.
    Join(u32),
    /// Out of its group (a group of one is no group).
    Leave,
    /// Every track of its group out.
    Dissolve,
}

/// The groups in use, in order.
pub fn groups(p: &Project) -> Vec<u32> {
    let mut v: Vec<u32> = p.tracks.iter().filter_map(|t| t.x.group).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The tracks of group `g`, in track order.
pub fn members(p: &Project, g: u32) -> Vec<u32> {
    p.tracks
        .iter()
        .filter(|t| t.x.group == Some(g))
        .map(|t| t.id)
        .collect()
}

/// The other tracks of track `id`'s group (none when it has no group).
pub fn mates(p: &Project, id: u32) -> Vec<u32> {
    match p.track(id).and_then(|t| t.x.group) {
        Some(g) => p
            .tracks
            .iter()
            .filter(|t| t.id != id && t.x.group == Some(g) && t.kind != TrackKind::Bus)
            .map(|t| t.id)
            .collect(),
        None => Vec::new(),
    }
}

/// The group's short name ("G1").
pub fn tag(g: u32) -> String {
    format!("G{g}")
}

/// The group's colour (a palette index): far apart for 1, 2, 3 ...
pub fn color(g: u32) -> u8 {
    ((g.wrapping_mul(5) + 2) % 16) as u8
}

fn set(id: u32, g: Option<u32>) -> Op {
    Op::SetTrack {
        id,
        field: TrackField::Group(g),
    }
}

/// The ops (one batch, empty when nothing changes) of `cmd` on track
/// `id`.
pub fn group_ops(p: &Project, id: u32, cmd: GroupCmd) -> Vec<Op> {
    let Some(t) = p.track(id) else {
        return Vec::new();
    };
    if t.kind == TrackKind::Bus {
        return Vec::new();
    }
    let new = groups(p).last().copied().unwrap_or(0) + 1;
    let mut ops = Vec::new();
    match cmd {
        GroupCmd::WithNext => {
            let i = p.tracks.iter().position(|x| x.id == id).unwrap_or(0);
            let Some(n) = p.tracks[i + 1..].iter().find(|x| x.kind != TrackKind::Bus) else {
                return Vec::new();
            };
            let g = t.x.group.or(n.x.group).unwrap_or(new);
            for k in [t, n] {
                if k.x.group != Some(g) {
                    ops.push(set(k.id, Some(g)));
                }
            }
        }
        GroupCmd::WithArmed => {
            let g = t.x.group.unwrap_or(new);
            for k in p.tracks.iter() {
                if (k.id == id || k.arm) && k.kind != TrackKind::Bus && k.x.group != Some(g) {
                    ops.push(set(k.id, Some(g)));
                }
            }
        }
        GroupCmd::Join(g) => {
            if t.x.group != Some(g) {
                ops.push(set(id, Some(g)));
            }
        }
        GroupCmd::Leave => {
            if let Some(g) = t.x.group {
                ops.push(set(id, None));
                let rest = members(p, g);
                if rest.len() == 2 {
                    ops.extend(rest.iter().filter(|k| **k != id).map(|k| set(*k, None)));
                }
            }
        }
        GroupCmd::Dissolve => {
            if let Some(g) = t.x.group {
                ops.extend(members(p, g).into_iter().map(|k| set(k, None)));
            }
        }
    }
    if ops.len() > 1 {
        vec![Op::Batch { ops }]
    } else {
        ops
    }
}

// ------------------------------------------------------------ partners

fn same_kind(a: &Clip, b: &Clip) -> bool {
    a.is_midi() == b.is_midi()
}

/// Same start and same length (what recording together makes).
pub fn exact(a: &Clip, b: &Clip) -> bool {
    if !same_kind(a, b) || (a.start - b.start).abs() > 1e-6 {
        return false;
    }
    match (&a.data, &b.data) {
        (ClipData::Audio { frames: x, .. }, ClipData::Audio { frames: y, .. }) => x == y,
        (ClipData::Midi { len: x, .. }, ClipData::Midi { len: y, .. }) => (x - y).abs() < 1e-6,
        _ => false,
    }
}

/// Nearly the same time: each covers 90 % of the other.
fn covers(a: &Clip, b: &Clip, tm: &TempoMap) -> bool {
    if !same_kind(a, b) {
        return false;
    }
    let (a0, a1) = (a.start, clip_end(a, tm));
    let (b0, b1) = (b.start, clip_end(b, tm));
    let o = a1.min(b1) - a0.max(b0);
    o > 0.0 && o >= 0.9 * (a1 - a0) && o >= 0.9 * (b1 - b0)
}

/// The clip on track `on` that goes with `c`: the exact one, else (when
/// `near`) one covering nearly the same time.
pub fn partner(p: &Project, c: &Clip, on: u32, near: bool) -> Option<Arc<Clip>> {
    let t = p.track(on)?;
    if let Some(x) = t.clips.iter().find(|x| exact(c, x)) {
        return Some(x.clone());
    }
    if !near {
        return None;
    }
    let tm = TempoMap::new(&p.time, p.sample_rate);
    t.clips.iter().find(|x| covers(c, x, &tm)).cloned()
}

fn files(c: &Clip) -> Vec<&str> {
    match &c.data {
        ClipData::Audio { takes, .. } => takes.iter().map(|t| t.file.as_str()).collect(),
        _ => Vec::new(),
    }
}

/// Clip `d` (an edit of `c`, or a piece of it) made for `p`, the partner
/// of `c` on another track: the same place, length, fades, comp, take and
/// crossfades (so every boundary lands on the same frame), with `p`'s own
/// audio files (moved by as much as `d`'s moved inside `c`'s), its own
/// level offset, polarity and channel mode. None when they do not go
/// together (different take counts or loops; a MIDI clip whose notes
/// changed).
pub fn follow(c: &Clip, d: &Clip, p: &Clip) -> Option<Clip> {
    let mut n = d.clone();
    n.id = if d.id == c.id { p.id } else { d.id };
    n.name = p.name.clone();
    if d.color == c.color {
        n.color = p.color;
    }
    // Take info: ratings and colours follow, the clip marks are the
    // partner's own input.
    for (k, i) in n.x.info.iter_mut().enumerate() {
        i.clips = p.x.info.get(k).map(|o| o.clips.clone()).unwrap_or_default();
    }
    match (&c.data, &d.data, &p.data, &mut n.data) {
        (
            ClipData::Audio {
                takes: ct,
                gain_db: cg,
                looped: cl,
                ext: cx,
                ..
            },
            ClipData::Audio {
                takes: dt,
                gain_db: dg,
                ext: dx,
                ..
            },
            ClipData::Audio {
                takes: pt,
                gain_db: pg,
                looped: pl,
                ext: px,
                ..
            },
            ClipData::Audio {
                takes: nt,
                gain_db: ng,
                ext: nx,
                frames: nf,
                ..
            },
        ) => {
            if ct.len() != pt.len() || dt.len() != ct.len() || cl != pl {
                return None;
            }
            // 1.10.0 quant: a warp is rendered for every track of its
            // own (one undo step of their own), never followed; the
            // partner keeps its warps.
            if dx.warps != cx.warps {
                return None;
            }
            nx.warps = px.warps.clone();
            for (k, t) in nt.iter_mut().enumerate() {
                let moved = dt[k].src as i64 - ct[k].src as i64;
                t.file = pt[k].file.clone();
                t.src = (pt[k].src as i64 + moved).max(0) as u64;
            }
            *ng = (*pg + (*dg - *cg)).clamp(-144.0, 24.0);
            nx.stereo = px.stereo;
            nx.flip = px.flip;
            // A gain envelope drawn on the clip is drawn on the partner
            // too; one only on the partner stays and moves with it.
            if cx.env != px.env {
                if dx.env == cx.env {
                    nx.env = px.env.clone();
                } else {
                    let moved = dt
                        .first()
                        .zip(ct.first())
                        .map(|(a, b)| a.src as i64 - b.src as i64)
                        .unwrap_or(0);
                    let mut e = px.env.clone();
                    shift_env(&mut e, moved);
                    e.retain(|q| q.0 <= *nf);
                    nx.env = e;
                }
            }
        }
        (
            ClipData::Midi { takes: ct, .. },
            ClipData::Midi { takes: dt, .. },
            ClipData::Midi { takes: pt, .. },
            ClipData::Midi { takes: nt, .. },
        ) => {
            // Notes are each track's own: only a take, a comp, a move or
            // a mute follows.
            if ct != dt || ct.len() != pt.len() {
                return None;
            }
            *nt = pt.clone();
            if let (ClipData::Midi { len: cl, .. }, ClipData::Midi { len: dl, .. }) =
                (&c.data, &d.data)
            {
                if (cl - dl).abs() > 1e-9 {
                    return None;
                }
            }
        }
        _ => return None,
    }
    Some(n)
}

/// The clip on track `track` in `p` that `d` (a new clip) was made from:
/// one with the same audio files, the one around it first.
fn origin(p: &Project, track: u32, d: &Clip) -> Option<Arc<Clip>> {
    let t = p.track(track)?;
    let f = files(d);
    if f.is_empty() {
        return None;
    }
    let same: Vec<&Arc<Clip>> = t.clips.iter().filter(|c| files(c) == f).collect();
    let tm = TempoMap::new(&p.time, p.sample_rate);
    same.iter()
        .find(|c| c.start <= d.start + 1e-9 && clip_end(c, &tm) >= clip_end(d, &tm) - 1e-9)
        .or_else(|| {
            same.iter().min_by(|a, b| {
                (a.start - d.start)
                    .abs()
                    .total_cmp(&(b.start - d.start).abs())
            })
        })
        .map(|c| (*c).clone())
}

// ------------------------------------------------------------ expand

fn flatten(op: Op, out: &mut Vec<Op>) {
    match op {
        Op::Batch { ops } => ops.into_iter().for_each(|o| flatten(o, out)),
        o => out.push(o),
    }
}

/// Ops a group edit can be made of (the rest give out ids the renumbering
/// does not follow, or are not clip edits).
fn allowed(o: &Op) -> bool {
    matches!(
        o,
        Op::AddClip { .. }
            | Op::RemoveClips { .. }
            | Op::MoveClips { .. }
            | Op::SetClip { .. }
            | Op::SplitClips { .. }
            | Op::JoinClips { .. }
            | Op::DuplicateClips { .. }
            | Op::SetTrack { .. }
            | Op::SetLoop { .. }
            | Op::SetPunch { .. }
            | Op::SetXFades { .. }
            | Op::SetLane { .. }
            // 1.19 editx: a ripple with a grouped delete or move (the UI
            // names the group's tracks; no partner op of its own).
            | Op::Ripple { .. }
    )
}

fn clip_ids(o: &Op) -> Vec<u32> {
    match o {
        Op::RemoveClips { ids }
        | Op::MoveClips { ids, .. }
        | Op::SplitClips { ids, .. }
        | Op::JoinClips { ids }
        | Op::DuplicateClips { ids } => ids.clone(),
        Op::SetClip { clip } => vec![clip.id],
        _ => Vec::new(),
    }
}

fn remap(o: &Op, map: &HashMap<u32, u32>) -> Op {
    let m = |ids: &[u32]| -> Vec<u32> { ids.iter().map(|i| *map.get(i).unwrap_or(i)).collect() };
    match o {
        Op::RemoveClips { ids } => Op::RemoveClips { ids: m(ids) },
        Op::MoveClips { ids, beats, tracks } => Op::MoveClips {
            ids: m(ids),
            beats: *beats,
            tracks: *tracks,
        },
        Op::SplitClips { ids, at } => Op::SplitClips {
            ids: m(ids),
            at: *at,
        },
        Op::JoinClips { ids } => Op::JoinClips { ids: m(ids) },
        Op::DuplicateClips { ids } => Op::DuplicateClips { ids: m(ids) },
        Op::SetClip { clip } => {
            let mut c = clip.clone();
            c.id = *map.get(&c.id).unwrap_or(&c.id);
            Op::SetClip { clip: c }
        }
        o => o.clone(),
    }
}

fn grouped(p: &Project, track: u32) -> bool {
    p.track(track).is_some_and(|t| t.x.group.is_some())
}

/// Whether `o` edits a clip of a grouped track.
fn touches(p: &Project, o: &Op) -> bool {
    match o {
        Op::AddClip { track, .. } => grouped(p, *track),
        _ => clip_ids(o)
            .iter()
            .any(|id| p.find_clip(*id).is_some_and(|(t, _)| t.x.group.is_some())),
    }
}

/// Partner ids of `ids` (in `real`), each once, none already in `ids`.
fn partner_ids(
    plain: &Project,
    real: &Project,
    ids: &[u32],
    real_ids: &[u32],
    near: bool,
) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for id in ids {
        let Some((t, c)) = plain.find_clip(*id) else {
            continue;
        };
        for m in mates(real, t.id) {
            if let Some(x) = partner(real, c, m, near) {
                if !real_ids.contains(&x.id) && !out.iter().any(|(_, i)| *i == x.id) {
                    out.push((m, x.id));
                }
            }
        }
    }
    out
}

/// The partner ops of `o` (`o_real`: with the ids of `real`).
fn partner_ops(pre: &Project, plain: &Project, real: &Project, o: &Op, o_real: &Op) -> Vec<Op> {
    let real_ids = clip_ids(o_real);
    let ids_of = |near: bool| -> Vec<u32> {
        partner_ids(plain, real, &clip_ids(o), &real_ids, near)
            .into_iter()
            .map(|(_, i)| i)
            .collect()
    };
    let mut out = Vec::new();
    match o {
        Op::SetClip { clip: d } => {
            let Some((t, c)) = plain.find_clip(d.id) else {
                return out;
            };
            for m in mates(real, t.id) {
                if let Some(x) = partner(real, c, m, false) {
                    if real_ids.contains(&x.id) {
                        continue;
                    }
                    if let Some(n) = follow(c, d, &x) {
                        out.push(Op::SetClip { clip: n });
                    }
                }
            }
        }
        Op::AddClip { track, clip: d } => {
            let Some(c) = origin(pre, *track, d) else {
                return out;
            };
            for m in mates(pre, *track) {
                if let Some(x) = partner(pre, &c, m, false) {
                    if let Some(mut n) = follow(&c, d, &x) {
                        n.id = 0;
                        out.push(Op::AddClip { track: m, clip: n });
                    }
                }
            }
        }
        Op::RemoveClips { .. } => {
            let ids = ids_of(true);
            if !ids.is_empty() {
                out.push(Op::RemoveClips { ids });
            }
        }
        Op::MoveClips { beats, tracks, .. } if *tracks == 0 => {
            let ids = ids_of(true);
            if !ids.is_empty() {
                out.push(Op::MoveClips {
                    ids,
                    beats: *beats,
                    tracks: 0,
                });
            }
        }
        Op::SplitClips { ids, at } => {
            let tm = TempoMap::new(&real.time, real.sample_rate);
            let hit: Vec<u32> = partner_ids(plain, real, ids, &real_ids, true)
                .into_iter()
                .filter(|(_, i)| {
                    real.find_clip(*i)
                        .is_some_and(|(_, c)| c.start < *at && clip_end(c, &tm) > *at)
                })
                .map(|(_, i)| i)
                .collect();
            if !hit.is_empty() {
                out.push(Op::SplitClips { ids: hit, at: *at });
            }
        }
        Op::JoinClips { ids } => {
            let mut per: Vec<(u32, Vec<u32>)> = Vec::new();
            for (m, i) in partner_ids(plain, real, ids, &real_ids, false) {
                match per.iter_mut().find(|(t, _)| *t == m) {
                    Some((_, v)) => v.push(i),
                    None => per.push((m, vec![i])),
                }
            }
            for (_, v) in per {
                if v.len() >= 2 {
                    out.push(Op::JoinClips { ids: v });
                }
            }
        }
        Op::DuplicateClips { ids } => {
            // Per track, and only where the partners span the same time
            // (the copies go after the selection by its length).
            let tm = TempoMap::new(&plain.time, plain.sample_rate);
            let span = |p: &Project, v: &[u32]| -> Option<(f64, f64)> {
                let cs: Vec<Arc<Clip>> = v
                    .iter()
                    .filter_map(|i| p.find_clip(*i).map(|x| x.1.clone()))
                    .collect();
                if cs.is_empty() {
                    return None;
                }
                Some((
                    cs.iter().map(|c| c.start).fold(f64::MAX, f64::min),
                    cs.iter().map(|c| clip_end(c, &tm)).fold(f64::MIN, f64::max),
                ))
            };
            let Some(want) = span(plain, ids) else {
                return out;
            };
            let mut per: Vec<(u32, Vec<u32>)> = Vec::new();
            for (m, i) in partner_ids(plain, real, ids, &real_ids, false) {
                match per.iter_mut().find(|(t, _)| *t == m) {
                    Some((_, v)) => v.push(i),
                    None => per.push((m, vec![i])),
                }
            }
            for (_, v) in per {
                if span(real, &v)
                    .is_some_and(|s| (s.0 - want.0).abs() < 1e-6 && (s.1 - want.1).abs() < 1e-6)
                {
                    out.push(Op::DuplicateClips { ids: v });
                }
            }
        }
        _ => {}
    }
    out
}

/// `op` from a client, with the same edit on every grouped partner: one
/// op as it came (no group involved), or one `Op::Batch` (one undo
/// step). Arming a grouped track arms the group (ops of their own, not
/// undo steps).
pub fn expand(p: &Project, op: Op) -> Vec<Op> {
    if !p.tracks.iter().any(|t| t.x.group.is_some()) {
        return vec![op];
    }
    if let Op::SetTrack {
        id,
        field: TrackField::Arm(on),
    } = &op
    {
        let mut v = vec![op.clone()];
        for m in mates(p, *id) {
            if let Some(t) = p.track(m) {
                if t.arm != *on && !(*on && t.x.rec_safe) {
                    v.push(Op::SetTrack {
                        id: m,
                        field: TrackField::Arm(*on),
                    });
                }
            }
        }
        return v;
    }
    let mut flat = Vec::new();
    flatten(op.clone(), &mut flat);
    if !flat.iter().all(allowed) || !flat.iter().any(|o| touches(p, o)) {
        return vec![op];
    }
    // 1.5.2 integ: notes written from one mic (DRUMS TO MIDI: a MIDI clip
    // added or rewritten on a track outside the groups, the mic's own
    // clip split and muted) are that mic's edit only: each close mic is
    // converted on its own, the group's other mics keep their sound.
    let midi_out = |o: &Op| match o {
        Op::AddClip { track, clip } => clip.is_midi() && !grouped(p, *track),
        Op::SetClip { clip } => {
            clip.is_midi()
                && p.find_clip(clip.id)
                    .is_some_and(|(t, _)| t.x.group.is_none())
        }
        _ => false,
    };
    let adds_grouped = flat
        .iter()
        .any(|o| matches!(o, Op::AddClip { track, .. } if grouped(p, *track)));
    if flat.iter().any(midi_out) && !adds_grouped {
        return vec![op];
    }
    let pre = p;
    let mut plain = p.clone();
    let mut real = p.clone();
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut out = Vec::with_capacity(flat.len() * 2);
    let mut added = 0;
    for o in &flat {
        let o_real = remap(o, &map);
        let more = partner_ops(pre, &plain, &real, o, &o_real);
        let (a0, b0) = (plain.next_id, real.next_id);
        if apply(&mut plain, o).is_err() || apply(&mut real, &o_real).is_err() {
            return vec![op];
        }
        for i in 1..=plain.next_id.saturating_sub(a0) {
            if a0 + i != b0 + i {
                map.insert(a0 + i, b0 + i);
            }
        }
        out.push(o_real);
        for m in more {
            if apply(&mut real, &m).is_err() {
                return vec![op];
            }
            out.push(m);
            added += 1;
        }
    }
    if added == 0 {
        return vec![op];
    }
    vec![Op::Batch { ops: out }]
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn audio(file: &str, start: f64, frames: u64, takes: usize) -> Clip {
        Clip {
            id: 0,
            start,
            name: String::new(),
            mute: false,
            take: takes.saturating_sub(1),
            data: ClipData::Audio {
                frames,
                takes: (0..takes.max(1))
                    .map(|k| AudioTake {
                        file: format!("media/{file}-{k}.wav"),
                        src: 0,
                    })
                    .collect(),
                fade_in: 0,
                fade_out: 0,
                gain_db: 0.0,
                fade_curve: 0,
                looped: None,
                ext: Default::default(),
            },
            color: None,
            comp: Vec::new(),
            x: Default::default(),
        }
    }

    /// Two audio tracks (GTR DI, GTR MIC) grouped, one clip each recorded
    /// together (two takes), and an ungrouped third track.
    pub fn grouped() -> (Project, [u32; 3]) {
        let mut p = Project::new("g");
        let mut ids = [0; 3];
        for (k, name) in ["DI", "MIC", "OTHER"].iter().enumerate() {
            apply(
                &mut p,
                &Op::AddTrack {
                    kind: TrackKind::Audio,
                    name: (*name).into(),
                    plugin: None,
                    index: None,
                },
            )
            .unwrap();
            ids[k] = p.tracks.last().unwrap().id;
        }
        for o in group_ops(&p, ids[0], GroupCmd::WithNext) {
            apply(&mut p, &o).unwrap();
        }
        for (k, t) in ids.iter().enumerate() {
            apply(
                &mut p,
                &Op::AddClip {
                    track: *t,
                    clip: audio(&format!("t{k}"), 4.0, 96_000, 2),
                },
            )
            .unwrap();
        }
        (p, ids)
    }

    fn clip(p: &Project, t: u32) -> Clip {
        (*p.track(t).unwrap().clips[0]).clone()
    }

    fn run(p: &mut Project, op: Op) -> usize {
        let v = expand(p, op);
        let n = v.len();
        for o in v {
            apply(p, &o).unwrap();
        }
        n
    }

    #[test]
    fn group_rows_make_and_end_groups() {
        let (mut p, [a, b, c]) = grouped();
        assert_eq!(members(&p, 1), vec![a, b]);
        assert_eq!(mates(&p, a), vec![b]);
        // The third joins, leaves; a group of one is no group.
        for o in group_ops(&p, c, GroupCmd::Join(1)) {
            apply(&mut p, &o).unwrap();
        }
        assert_eq!(members(&p, 1), vec![a, b, c]);
        for o in group_ops(&p, c, GroupCmd::Leave) {
            apply(&mut p, &o).unwrap();
        }
        for o in group_ops(&p, b, GroupCmd::Leave) {
            apply(&mut p, &o).unwrap();
        }
        assert!(groups(&p).is_empty(), "a lone track is no group");
        // Armed tracks.
        apply(
            &mut p,
            &Op::SetTrack {
                id: c,
                field: TrackField::Arm(true),
            },
        )
        .unwrap();
        for o in group_ops(&p, a, GroupCmd::WithArmed) {
            apply(&mut p, &o).unwrap();
        }
        assert_eq!(members(&p, 1), vec![a, c]);
        for o in group_ops(&p, c, GroupCmd::Dissolve) {
            apply(&mut p, &o).unwrap();
        }
        assert!(groups(&p).is_empty());
        assert_eq!(tag(2), "G2");
        assert_ne!(color(1), color(2));
    }

    #[test]
    fn a_comp_crossfade_drag_follows_on_the_grouped_track() {
        let (mut p, [a, b, _c]) = grouped();
        let mut d = clip(&p, a);
        crate::comp::upgrade(&mut d);
        crate::comp::swipe(&mut d, 30_000.0, 50_000.0, 0);
        run(&mut p, Op::SetClip { clip: d });
        // The Record comp-lane drag: a longer, slow crossfade on the
        // first boundary, then the boundary moved.
        let mut d = clip(&p, a);
        let at = crate::comp::boundaries(&d)[0];
        crate::comp::set_xf(&mut d, at, 120.0, 3);
        crate::comp::move_boundary(&mut d, 1, at + 900.0, 96.0);
        let n = run(&mut p, Op::SetClip { clip: d });
        assert_eq!(n, 1, "one undo step");
        let (x, y) = (clip(&p, a), clip(&p, b));
        assert!(!x.x.xf.is_empty());
        assert_eq!(x.comp, y.comp, "the boundary moved on both");
        assert_eq!(x.x.xf, y.x.xf, "the same crossfades");
        super::testkit::same_boundaries(&p, a, b);
    }

    #[test]
    fn a_comp_swipe_and_a_trim_follow_on_the_grouped_track_only() {
        let (mut p, [a, b, c]) = grouped();
        let mut d = clip(&p, a);
        crate::comp::swipe(&mut d, 30_000.0, 50_000.0, 0);
        // A left trim too: the start moves, the files with it.
        let n = run(&mut p, Op::SetClip { clip: d.clone() });
        assert_eq!(n, 1, "one undo step");
        let (x, y, z) = (clip(&p, a), clip(&p, b), clip(&p, c));
        assert_eq!(x.comp, y.comp);
        assert_eq!(x.take, y.take);
        assert!(z.comp.is_empty(), "the ungrouped track keeps its clip");
        let ClipData::Audio { takes, .. } = &y.data else {
            panic!()
        };
        assert_eq!(takes[0].file, "media/t1-0.wav", "its own files");
        // Trim: 1000 frames off the start.
        let mut d = clip(&p, a);
        let tm = TempoMap::new(&p.time, p.sample_rate);
        d.start = tm.sample_to_beat(tm.beat_to_sample(d.start) + 1000.0);
        crate::comp::shift(&mut d, 1000.0);
        if let ClipData::Audio { frames, takes, .. } = &mut d.data {
            *frames -= 1000;
            for t in takes.iter_mut() {
                t.src += 1000;
            }
        }
        run(&mut p, Op::SetClip { clip: d });
        let (x, y) = (clip(&p, a), clip(&p, b));
        assert!(exact(&x, &y));
        assert_eq!(x.comp, y.comp);
        let (ClipData::Audio { takes: xt, .. }, ClipData::Audio { takes: yt, .. }) =
            (&x.data, &y.data)
        else {
            panic!()
        };
        assert_eq!(xt[1].src, yt[1].src);
    }

    #[test]
    fn a_range_edit_batch_cuts_the_partner_with_the_same_pieces() {
        let (mut p, [a, b, _]) = grouped();
        let tm = TempoMap::new(&p.time, p.sample_rate);
        let c = clip(&p, a);
        let ops = crate::audioedit::range_ops(
            a,
            &c,
            20_000,
            40_000,
            crate::audioedit::RangeEdit::Delete,
            &tm,
        );
        run(&mut p, Op::Batch { ops });
        let ta = p.track(a).unwrap().clips.clone();
        let tb = p.track(b).unwrap().clips.clone();
        assert_eq!(ta.len(), 2);
        assert_eq!(tb.len(), 2);
        for (x, y) in ta.iter().zip(tb.iter()) {
            assert!(exact(x, y), "{x:?} {y:?}");
            assert_ne!(files(x), files(y));
        }
        // Two splits and a delete in one batch: the partner's split takes
        // an id, so the ids the UI worked out are renumbered and still
        // point at its own clips.
        let (mut p, [a, b, _]) = grouped();
        let c = clip(&p, a);
        let (r1, r2) = (p.next_id + 1, p.next_id + 2);
        run(
            &mut p,
            Op::Batch {
                ops: vec![
                    Op::SplitClips {
                        ids: vec![c.id],
                        at: c.start + 1.0,
                    },
                    Op::SplitClips {
                        ids: vec![r1],
                        at: c.start + 2.0,
                    },
                    Op::RemoveClips { ids: vec![r2] },
                ],
            },
        );
        for t in [a, b] {
            let v = &p.track(t).unwrap().clips;
            assert_eq!(v.len(), 2, "left and middle stay");
            assert_eq!((v[0].start, v[1].start), (c.start, c.start + 1.0));
        }
        let (ta, tb) = (&p.track(a).unwrap().clips, &p.track(b).unwrap().clips);
        assert!(exact(&ta[1], &tb[1]));
    }

    #[test]
    fn moves_splits_and_deletes_follow_and_group_editing_off_is_one_track() {
        let (mut p, [a, b, c]) = grouped();
        let id = clip(&p, a).id;
        run(
            &mut p,
            Op::MoveClips {
                ids: vec![id],
                beats: 2.0,
                tracks: 0,
            },
        );
        assert_eq!(clip(&p, b).start, 6.0);
        assert_eq!(clip(&p, c).start, 4.0);
        // Both selected: moved once.
        let ids = vec![clip(&p, a).id, clip(&p, b).id];
        run(
            &mut p,
            Op::MoveClips {
                ids,
                beats: 1.0,
                tracks: 0,
            },
        );
        assert_eq!((clip(&p, a).start, clip(&p, b).start), (7.0, 7.0));
        let idb = clip(&p, b).id;
        run(
            &mut p,
            Op::SplitClips {
                ids: vec![idb],
                at: 8.0,
            },
        );
        assert_eq!(p.track(a).unwrap().clips.len(), 2);
        let ida = p.track(a).unwrap().clips[1].id;
        run(&mut p, Op::RemoveClips { ids: vec![ida] });
        assert_eq!(p.track(b).unwrap().clips.len(), 1);
        // Arming one arms the group, not a record-safe track.
        let v = expand(
            &p,
            Op::SetTrack {
                id: a,
                field: TrackField::Arm(true),
            },
        );
        assert_eq!(v.len(), 2);
        assert!(!v.iter().any(|o| matches!(o, Op::Batch { .. })));
    }

    #[test]
    fn a_paste_or_copy_of_a_grouped_clip_copies_the_partner_and_a_midi_note_edit_does_not() {
        let (mut p, [a, b, _]) = grouped();
        let mut d = clip(&p, a);
        d.id = 0;
        d.start = 20.0;
        run(&mut p, Op::AddClip { track: a, clip: d });
        let tb = p.track(b).unwrap().clips.clone();
        assert_eq!(tb.len(), 2);
        assert_eq!(tb[1].start, 20.0);
        assert_eq!(files(&tb[1]), vec!["media/t1-0.wav", "media/t1-1.wav"]);
        // MIDI: notes are each track's own.
        let c = Clip {
            data: ClipData::Midi {
                len: 4.0,
                takes: vec![Default::default()],
                looped: None,
            },
            ..audio("m", 0.0, 1, 1)
        };
        let mut e = c.clone();
        e.midi_mut().unwrap().notes.push(Note(0.0, 1.0, 60, 100, 0));
        let mut q = c.clone();
        q.id = 9;
        assert!(follow(&c, &e, &q).is_none());
        let mut m = c.clone();
        m.mute = true;
        assert!(follow(&c, &m, &q).unwrap().mute);
    }

    #[test]
    fn the_partner_keeps_its_own_level_polarity_and_files() {
        let (p, [a, b, _]) = grouped();
        let c = clip(&p, a);
        let mut q = clip(&p, b);
        if let ClipData::Audio { gain_db, ext, .. } = &mut q.data {
            *gain_db = -3.0;
            ext.flip = true;
        }
        let mut d = c.clone();
        if let ClipData::Audio {
            gain_db, fade_in, ..
        } = &mut d.data
        {
            *gain_db = 2.0;
            *fade_in = 480;
        }
        let n = follow(&c, &d, &q).unwrap();
        let ClipData::Audio {
            gain_db,
            fade_in,
            ext,
            takes,
            ..
        } = &n.data
        else {
            panic!()
        };
        assert_eq!((*gain_db, *fade_in, ext.flip), (-1.0, 480, true));
        assert_eq!(takes[0].file, "media/t1-0.wav");
        assert_eq!(n.id, q.id);
    }
}

/// Test helpers for the merged punch test (a grouped punch must be
/// sample-identical on every track of the group): the grouped project of
/// the unit tests and a check that two tracks' clips share every
/// boundary.
#[cfg(test)]
pub mod testkit {
    pub use super::tests::{audio, grouped};
    use crate::model::*;

    /// Every clip of track `a` has an exact partner on track `b` with the
    /// same comp, take, fades and crossfade fields (the boundaries land on
    /// the same frames); panics with what differs.
    pub fn same_boundaries(p: &Project, a: u32, b: u32) {
        let ta = &p.track(a).unwrap().clips;
        let tb = &p.track(b).unwrap().clips;
        assert_eq!(ta.len(), tb.len(), "clip counts");
        for (x, y) in ta.iter().zip(tb.iter()) {
            assert!(super::exact(x, y), "place/length: {x:?} vs {y:?}");
            assert_eq!(x.comp, y.comp, "comp");
            assert_eq!(x.take, y.take, "take");
            assert_eq!(x.takes(), y.takes(), "take count");
            if let (
                ClipData::Audio {
                    fade_in: a0,
                    fade_out: a1,
                    fade_curve: ac,
                    ext: ax,
                    ..
                },
                ClipData::Audio {
                    fade_in: b0,
                    fade_out: b1,
                    fade_curve: bc,
                    ext: bx,
                    ..
                },
            ) = (&x.data, &y.data)
            {
                assert_eq!((a0, a1, ac), (b0, b1, bc), "fades");
                assert_eq!((ax.xfade, ax.xcurve), (bx.xfade, bx.xcurve), "crossfade");
            }
            let strip = |c: &Clip| {
                let mut v = c.x.clone();
                for i in v.info.iter_mut() {
                    i.clips.clear();
                }
                v
            };
            assert_eq!(strip(x), strip(y), "take lanes / comp crossfades");
        }
    }
}
